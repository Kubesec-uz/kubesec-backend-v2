//! Rate limits: sliding windows in Redis, shared by every instance of a service, and the answer to
//! a request over one.

use std::sync::LazyLock;

use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse as _, Response};
use redis::aio::ConnectionManager;
use uuid::Uuid;

use crate::error::ApiError;

/// At most `max` entries under `key` in any `millis` milliseconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    /// Redis key, with the prefix and what is limited (a user's id).
    pub key: String,
    /// Length of the window, in milliseconds.
    pub millis: u64,
    /// Entries it allows.
    pub max: u32,
}

/// Sliding windows: `KEYS[i]` allows `ARGV[2i+1]` entries per `ARGV[2i]` ms. Returns 0 and
/// records `ARGV[1]` in every window, or the milliseconds until the fullest window has room
/// (then nothing is recorded).
const LIMIT_SCRIPT: &str = r"
local t = redis.call('TIME')
local now = tonumber(t[1]) * 1000 + math.floor(tonumber(t[2]) / 1000)
local wait = 0
for i, key in ipairs(KEYS) do
  local window = tonumber(ARGV[2 * i])
  local limit = tonumber(ARGV[2 * i + 1])
  redis.call('ZREMRANGEBYSCORE', key, '-inf', now - window)
  if redis.call('ZCARD', key) >= limit then
    local oldest = redis.call('ZRANGE', key, 0, 0, 'WITHSCORES')
    local left = tonumber(oldest[2]) + window - now
    if left > wait then wait = left end
  end
end
if wait > 0 then return wait end
for i, key in ipairs(KEYS) do
  redis.call('ZADD', key, now, ARGV[1])
  redis.call('PEXPIRE', key, tonumber(ARGV[2 * i]))
end
return 0
";

static LIMITS: LazyLock<redis::Script> = LazyLock::new(|| redis::Script::new(LIMIT_SCRIPT));

/// Takes one entry in every window: `None` when all had room, else the milliseconds to wait (the
/// try then counts nowhere).
pub async fn take(
    redis: &ConnectionManager,
    windows: impl IntoIterator<Item = Window>,
) -> anyhow::Result<Option<u64>> {
    let mut call = LIMITS.prepare_invoke();
    call.arg(Uuid::now_v7().to_string());
    for window in windows {
        call.key(window.key).arg(window.millis).arg(window.max);
    }
    let wait: i64 = call.invoke_async(&mut redis.clone()).await?;
    Ok(u64::try_from(wait).ok().filter(|wait| *wait > 0))
}

/// A 429 `rate-limited` that says when to try again (`Retry-After`, at least one second).
pub fn rate_limited(wait_seconds: u64) -> Response {
    let mut response = ApiError::TooManyRequests.into_response();
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(wait_seconds.max(1)));
    response
}
