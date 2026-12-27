//! Rate limits and counters in Redis (step 20 contract, 3.4 and 3.6): a sliding window over the
//! flag submissions, and fixed windows that count wrong codes and wrong
//! flags.

use std::sync::LazyLock;

use platform::limits::Window;
use redis::aio::ConnectionManager;
use uuid::Uuid;

/// Flag submissions a user may make in [`SUBMIT_WINDOW_MS`], over all challenges.
pub const SUBMITS_PER_MINUTE: u32 = 10;
/// Flag submissions a user may make to one challenge in [`SUBMIT_WINDOW_MS`].
pub const SUBMITS_PER_CHALLENGE: u32 = 5;
/// Window of the submission limits, in milliseconds.
pub const SUBMIT_WINDOW_MS: u64 = 60_000;
/// Wrong invite or team codes after which a user waits until the window ends.
pub const WRONG_CODES_MAX: i64 = 10;
/// Window of the wrong codes, in seconds.
pub const WRONG_CODES_WINDOW_SECS: u64 = 600;
/// Wrong flags of one user in [`WRONG_BURST_WINDOW_SECS`] that make one `wrong_burst` incident.
pub const WRONG_BURST: i64 = 15;
/// Window of the wrong flags, in seconds.
pub const WRONG_BURST_WINDOW_SECS: u64 = 300;

/// Counts one more in a fixed window that starts with its first entry; returns the count.
const COUNT_SCRIPT: &str = r"
local n = redis.call('INCR', KEYS[1])
if n == 1 then redis.call('EXPIRE', KEYS[1], tonumber(ARGV[1])) end
return n
";

static COUNT: LazyLock<redis::Script> = LazyLock::new(|| redis::Script::new(COUNT_SCRIPT));

/// The module's limits over Redis.
#[derive(Clone)]
pub(crate) struct Limits {
    redis: ConnectionManager,
    prefix: String,
}

impl std::fmt::Debug for Limits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Limits")
            .field("prefix", &self.prefix)
            .finish_non_exhaustive()
    }
}

impl Limits {
    pub(crate) fn new(redis: ConnectionManager, prefix: impl Into<String>) -> Self {
        Self {
            redis,
            prefix: prefix.into(),
        }
    }

    fn key(&self, name: &str) -> String {
        format!("{}:ctf:{name}", self.prefix)
    }

    /// Takes one submission of `user` to `challenge`: `None` when it may be evaluated, else the
    /// milliseconds to wait (the try then counts nowhere).
    pub(crate) async fn submission(
        &self,
        user: Uuid,
        challenge: Uuid,
    ) -> anyhow::Result<Option<u64>> {
        let window = |name: String, max| Window {
            key: self.key(&name),
            millis: SUBMIT_WINDOW_MS,
            max,
        };
        platform::limits::take(
            &self.redis,
            [
                window(format!("rl:submit:{user}"), SUBMITS_PER_MINUTE),
                window(
                    format!("rl:submit:{user}:{challenge}"),
                    SUBMITS_PER_CHALLENGE,
                ),
            ],
        )
        .await
    }

    /// Seconds a user who typed too many wrong codes still waits; `None` when they may try.
    pub(crate) async fn wrong_codes_wait(&self, user: Uuid) -> anyhow::Result<Option<u64>> {
        let key = self.key(&format!("wrong-codes:{user}"));
        let mut redis = self.redis.clone();
        let wrong: Option<i64> = redis::cmd("GET").arg(&key).query_async(&mut redis).await?;
        if wrong.unwrap_or(0) < WRONG_CODES_MAX {
            return Ok(None);
        }
        let ttl: i64 = redis::cmd("TTL").arg(&key).query_async(&mut redis).await?;
        Ok(Some(u64::try_from(ttl).unwrap_or(0).max(1)))
    }

    /// Counts a wrong invite or team code.
    pub(crate) async fn wrong_code(&self, user: Uuid) -> anyhow::Result<()> {
        let _: i64 = COUNT
            .key(self.key(&format!("wrong-codes:{user}")))
            .arg(WRONG_CODES_WINDOW_SECS)
            .invoke_async(&mut self.redis.clone())
            .await?;
        Ok(())
    }

    /// Counts a wrong flag of `user` in `event`; `true` exactly when it is the one that makes a
    /// burst (once per window).
    pub(crate) async fn wrong_flag(&self, event: Uuid, user: Uuid) -> anyhow::Result<bool> {
        let count: i64 = COUNT
            .key(self.key(&format!("wrong-flags:{event}:{user}")))
            .arg(WRONG_BURST_WINDOW_SECS)
            .invoke_async(&mut self.redis.clone())
            .await?;
        Ok(count == WRONG_BURST)
    }
}
