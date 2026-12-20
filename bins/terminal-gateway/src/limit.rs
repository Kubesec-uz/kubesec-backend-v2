//! Terminals per user across gateway instances (D-156). Each open terminal is a member of the
//! user's sorted set in Redis (score: when it opened) and has a liveness key that its instance
//! renews; a terminal whose instance died drops out when its liveness key expires. Opening one
//! beyond the limit evicts the oldest: their ids go out on the eviction channel and the instance
//! holding each closes it with 4409.

use std::sync::LazyLock;
use std::time::Duration;

use uuid::Uuid;

use crate::Gateway;

/// Registers a terminal and returns the ids to evict (oldest first). `KEYS[1]`: the user's set;
/// `ARGV`: the terminal's id, now in milliseconds, the limit, the prefix of liveness keys, and the
/// liveness time in seconds.
pub const LIMIT_SCRIPT: &str = r"
local set = KEYS[1]
local id, now, limit, live, ttl = ARGV[1], tonumber(ARGV[2]), tonumber(ARGV[3]), ARGV[4], tonumber(ARGV[5])
redis.call('SET', live .. id, '1', 'EX', ttl)
redis.call('ZADD', set, now, id)
local open = {}
for _, member in ipairs(redis.call('ZRANGE', set, 0, -1)) do
  if redis.call('EXISTS', live .. member) == 1 then
    table.insert(open, member)
  else
    redis.call('ZREM', set, member)
  end
end
local evicted = {}
for i = 1, #open - limit do
  table.insert(evicted, open[i])
  redis.call('ZREM', set, open[i])
end
redis.call('EXPIRE', set, 86400)
return evicted
";

static LIMIT: LazyLock<redis::Script> = LazyLock::new(|| redis::Script::new(LIMIT_SCRIPT));

/// Names of the registry (under the prefix, next to `labs::keys::RedisKeys`).
fn user_set(prefix: &str, user: Uuid) -> String {
    format!("{prefix}:labs:terminals:{user}")
}

fn live_prefix(prefix: &str) -> String {
    format!("{prefix}:labs:terminal-live:")
}

/// The channel whose messages are ids of terminals to close with 4409.
pub(crate) fn evict_channel(prefix: &str) -> String {
    format!("{prefix}:labs:terminal-evict")
}

/// How long a liveness key lasts without renewal: three heartbeats.
fn liveness(heartbeat: Duration) -> u64 {
    (heartbeat.as_secs() * 3).max(3)
}

impl Gateway {
    /// Adds `connection` to the user's terminals and evicts the oldest beyond `limit` on every
    /// instance.
    pub(crate) async fn admit(
        &self,
        user: Uuid,
        connection: Uuid,
        limit: u32,
    ) -> anyhow::Result<()> {
        let prefix = &self.settings().redis_prefix;
        let now = time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000;
        let evicted: Vec<String> = LIMIT
            .key(user_set(prefix, user))
            .arg(connection.to_string())
            .arg(i64::try_from(now).unwrap_or(i64::MAX))
            .arg(limit)
            .arg(live_prefix(prefix))
            .arg(liveness(self.settings().heartbeat))
            .invoke_async(&mut self.redis())
            .await?;
        for id in evicted {
            let _: i64 = redis::cmd("PUBLISH")
                .arg(evict_channel(prefix))
                .arg(&id)
                .query_async(&mut self.redis())
                .await?;
        }
        Ok(())
    }

    /// Renews the terminal's liveness key.
    pub(crate) async fn renew(&self, connection: Uuid) -> anyhow::Result<()> {
        let prefix = &self.settings().redis_prefix;
        let _: bool = redis::cmd("EXPIRE")
            .arg(format!("{}{connection}", live_prefix(prefix)))
            .arg(liveness(self.settings().heartbeat))
            .query_async(&mut self.redis())
            .await?;
        Ok(())
    }

    /// Removes the terminal from the user's set.
    pub(crate) async fn leave(&self, user: Uuid, connection: Uuid) -> anyhow::Result<()> {
        let prefix = &self.settings().redis_prefix;
        let _: () = redis::pipe()
            .cmd("ZREM")
            .arg(user_set(prefix, user))
            .arg(connection.to_string())
            .ignore()
            .cmd("DEL")
            .arg(format!("{}{connection}", live_prefix(prefix)))
            .ignore()
            .query_async(&mut self.redis())
            .await?;
        Ok(())
    }
}
