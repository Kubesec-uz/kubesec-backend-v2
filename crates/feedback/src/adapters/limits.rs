//! How much feedback is taken (D-296): per account, and from visitors who are signed out per
//! address and in total.

use axum::http::HeaderMap;
use platform::limits::{Window, take};
use platform::visitor::visitor;
use redis::aio::ConnectionManager;
use secrecy::SecretString;
use uuid::Uuid;

const HOUR_MS: u64 = 3_600_000;
const DAY_MS: u64 = 24 * HOUR_MS;

/// Messages of one account in an hour.
pub const PER_ACCOUNT_HOUR: u32 = 10;
/// Messages of one account in a day.
pub const PER_ACCOUNT_DAY: u32 = 30;
/// Messages from one visitor's address in an hour.
pub const PER_VISITOR_HOUR: u32 = 10;
/// Messages in an hour of everybody whose address the web app did not vouch for, together:
/// requests sent to core-api itself, whatever their headers say. Below [`SIGNED_OUT_HOUR`], so
/// they cannot use up what the web app's visitors have.
pub const UNVOUCHED_HOUR: u32 = 20;
/// Messages of all signed-out visitors in an hour.
pub const SIGNED_OUT_HOUR: u32 = 60;
/// Messages of all signed-out visitors in a day: with the largest screenshots, 400 MiB.
pub const SIGNED_OUT_DAY: u32 = 200;

/// The counts, in Redis, and the secret the web app vouches with.
#[derive(Clone)]
pub struct FeedbackLimits {
    redis: ConnectionManager,
    prefix: String,
    web_secret: Option<SecretString>,
}

impl std::fmt::Debug for FeedbackLimits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FeedbackLimits")
            .field("prefix", &self.prefix)
            .field("vouched", &self.web_secret.is_some())
            .finish_non_exhaustive()
    }
}

impl FeedbackLimits {
    /// The counts under `prefix` (`KUBESEC_REDIS_PREFIX`). Without a `web_secret` nobody can vouch
    /// for an address, and all signed-out visitors share [`UNVOUCHED_HOUR`].
    pub fn new(
        redis: ConnectionManager,
        prefix: impl Into<String>,
        web_secret: Option<SecretString>,
    ) -> Self {
        Self {
            redis,
            prefix: prefix.into(),
            web_secret,
        }
    }

    /// Takes one message of `user`, or of the visitor of `headers`: `None` when it may go on, else
    /// the milliseconds to wait.
    pub(crate) async fn take(
        &self,
        user: Option<Uuid>,
        headers: &HeaderMap,
    ) -> anyhow::Result<Option<u64>> {
        let window = |name: String, millis, max| Window {
            key: format!("{}:feedback:{name}", self.prefix),
            millis,
            max,
        };
        let windows = match user {
            Some(id) => vec![
                window(format!("hour:{id}"), HOUR_MS, PER_ACCOUNT_HOUR),
                window(format!("day:{id}"), DAY_MS, PER_ACCOUNT_DAY),
            ],
            None => vec![
                match visitor(headers, self.web_secret.as_ref()) {
                    Some(address) => {
                        window(format!("visitor:{address}"), HOUR_MS, PER_VISITOR_HOUR)
                    }
                    None => window("unvouched".to_owned(), HOUR_MS, UNVOUCHED_HOUR),
                },
                window("signed-out:hour".to_owned(), HOUR_MS, SIGNED_OUT_HOUR),
                window("signed-out:day".to_owned(), DAY_MS, SIGNED_OUT_DAY),
            ],
        };
        take(&self.redis, windows).await
    }
}
