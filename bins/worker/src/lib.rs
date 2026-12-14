//! Worker wiring: which schemas the relay polls, which handlers consume which events, and the
//! periodic jobs. The binary is in `main.rs`.
#![forbid(unsafe_code)]

use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use platform::outbox::{EventHandler, Schema};
use sqlx::PgPool;

/// Connections the handlers and jobs use.
#[derive(Clone)]
pub struct Deps {
    /// PostgreSQL pool.
    pub pool: PgPool,
    /// Redis connection.
    pub redis: redis::aio::ConnectionManager,
    /// Public web origin for links in emails and certificates.
    pub public_web_url: String,
    /// Prefix of Redis keys.
    pub redis_prefix: String,
}

impl std::fmt::Debug for Deps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Deps").finish_non_exhaustive()
    }
}

/// Schemas whose outbox the relay polls (every module that produces events).
pub fn producer_schemas() -> Vec<Schema> {
    vec![accounts::SCHEMA, learning::SCHEMA, assessment::SCHEMA]
}

fn leaderboard(deps: &Deps) -> gamification::Leaderboard {
    gamification::Leaderboard::new(deps.redis.clone(), deps.redis_prefix.clone())
}

/// Event consumers.
pub fn handlers(deps: &Deps) -> anyhow::Result<Vec<Arc<dyn EventHandler>>> {
    Ok(vec![Arc::new(gamification::PointsConsumer::new(
        gamification::PgGamification::new(deps.pool.clone()),
        leaderboard(deps),
    ))])
}

/// A job that runs every `every`.
pub struct Job {
    /// Name for logs.
    pub name: &'static str,
    /// Interval.
    pub every: Duration,
    /// One run.
    pub run: Arc<dyn Fn() -> BoxFuture<'static, anyhow::Result<()>> + Send + Sync>,
}

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Job")
            .field("name", &self.name)
            .field("every", &self.every)
            .finish()
    }
}

/// Periodic jobs.
pub fn jobs(deps: &Deps) -> anyhow::Result<Vec<Job>> {
    let board = leaderboard(deps);
    let pool = deps.pool.clone();
    Ok(vec![Job {
        name: "leaderboard-rebuild",
        every: Duration::from_secs(600),
        run: Arc::new(move || {
            let board = board.clone();
            let pool = pool.clone();
            Box::pin(async move { board.rebuild(&pool).await })
        }),
    }])
}
