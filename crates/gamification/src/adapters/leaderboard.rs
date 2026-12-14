//! Redis sorted-set leaderboards (week, month, all time), always derived from the ledger.

use redis::aio::ConnectionManager;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::domain::Period;

/// Leaderboards in Redis under `<prefix>:lb:*`.
#[derive(Clone)]
pub struct Leaderboard {
    redis: ConnectionManager,
    prefix: String,
}

impl std::fmt::Debug for Leaderboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Leaderboard")
            .field("prefix", &self.prefix)
            .finish_non_exhaustive()
    }
}

const PERIODS: [Period; 3] = [Period::All, Period::Month, Period::Week];

impl Leaderboard {
    /// Leaderboards on `redis` with key prefix `prefix`.
    pub fn new(redis: ConnectionManager, prefix: impl Into<String>) -> Self {
        Self {
            redis,
            prefix: prefix.into(),
        }
    }

    fn key(&self, period: Period, now: OffsetDateTime) -> String {
        period.key(&self.prefix, now)
    }

    /// Sets the user's score in every current period from the ledger (idempotent).
    pub async fn sync_user(&self, pool: &PgPool, user: Uuid) -> anyhow::Result<()> {
        let now = OffsetDateTime::now_utc();
        let r = sqlx::query!(
            r#"
            SELECT coalesce(sum(amount), 0)::bigint AS "all!",
                   coalesce(sum(amount) FILTER (WHERE created_at >= $2), 0)::bigint AS "month!",
                   coalesce(sum(amount) FILTER (WHERE created_at >= $3), 0)::bigint AS "week!"
            FROM gamification.points_ledger WHERE user_id = $1
            "#,
            user,
            Period::Month.start(now),
            Period::Week.start(now),
        )
        .fetch_one(pool)
        .await?;
        let member = user.to_string();
        let mut pipe = redis::pipe();
        for (period, score) in [
            (Period::All, r.all),
            (Period::Month, r.month),
            (Period::Week, r.week),
        ] {
            let key = self.key(period, now);
            if score > 0 {
                pipe.cmd("ZADD").arg(&key).arg(score).arg(&member).ignore();
            } else {
                pipe.cmd("ZREM").arg(&key).arg(&member).ignore();
            }
            if let Some(ttl) = period.ttl_seconds() {
                pipe.cmd("EXPIRE").arg(&key).arg(ttl).ignore();
            }
        }
        let mut conn = self.redis.clone();
        pipe.query_async::<()>(&mut conn).await?;
        Ok(())
    }

    /// Rebuilds every current period from the ledger: written to a temporary key, then renamed
    /// over the live key in one step.
    pub async fn rebuild(&self, pool: &PgPool) -> anyhow::Result<()> {
        let now = OffsetDateTime::now_utc();
        let mut conn = self.redis.clone();
        for period in PERIODS {
            let rows = sqlx::query!(
                r#"
                SELECT user_id, sum(amount)::bigint AS "score!"
                FROM gamification.points_ledger
                WHERE $1::timestamptz IS NULL OR created_at >= $1
                GROUP BY user_id
                "#,
                period.start(now)
            )
            .fetch_all(pool)
            .await?;
            let key = self.key(period, now);
            if rows.is_empty() {
                redis::cmd("DEL")
                    .arg(&key)
                    .query_async::<()>(&mut conn)
                    .await?;
                continue;
            }
            let temp = format!("{key}:rebuild:{}", Uuid::now_v7().simple());
            for chunk in rows.chunks(500) {
                let mut cmd = redis::cmd("ZADD");
                cmd.arg(&temp);
                for row in chunk {
                    cmd.arg(row.score).arg(row.user_id.to_string());
                }
                cmd.query_async::<()>(&mut conn).await?;
            }
            let mut pipe = redis::pipe();
            pipe.atomic().cmd("RENAME").arg(&temp).arg(&key).ignore();
            if let Some(ttl) = period.ttl_seconds() {
                pipe.cmd("EXPIRE").arg(&key).arg(ttl).ignore();
            }
            pipe.query_async::<()>(&mut conn).await?;
        }
        Ok(())
    }

    /// A page of the period's board (highest first) and the number of ranked users.
    pub(crate) async fn page(
        &self,
        period: Period,
        offset: u64,
        limit: u32,
    ) -> anyhow::Result<(Vec<(Uuid, i64)>, u64)> {
        let key = self.key(period, OffsetDateTime::now_utc());
        let mut conn = self.redis.clone();
        let stop = offset + u64::from(limit.max(1)) - 1;
        let (rows, count): (Vec<(String, f64)>, u64) = redis::pipe()
            .cmd("ZRANGE")
            .arg(&key)
            .arg(offset)
            .arg(stop)
            .arg("REV")
            .arg("WITHSCORES")
            .cmd("ZCARD")
            .arg(&key)
            .query_async(&mut conn)
            .await?;
        let items = rows
            .into_iter()
            .filter_map(|(member, score)| {
                Uuid::parse_str(&member)
                    .ok()
                    .map(|id| (id, score_to_i64(score)))
            })
            .collect();
        Ok((items, count))
    }

    /// The user's rank (from 1) and score in the period; no rank without points.
    pub(crate) async fn standing(
        &self,
        period: Period,
        user: Uuid,
    ) -> anyhow::Result<(Option<u64>, i64)> {
        let key = self.key(period, OffsetDateTime::now_utc());
        let member = user.to_string();
        let mut conn = self.redis.clone();
        let (rank, score): (Option<u64>, Option<f64>) = redis::pipe()
            .cmd("ZREVRANK")
            .arg(&key)
            .arg(&member)
            .cmd("ZSCORE")
            .arg(&key)
            .arg(&member)
            .query_async(&mut conn)
            .await?;
        Ok((rank.map(|r| r + 1), score.map_or(0, score_to_i64)))
    }
}

#[allow(clippy::cast_possible_truncation)]
fn score_to_i64(score: f64) -> i64 {
    // Scores are sums of integer points, far below 2^53.
    score.round() as i64
}
