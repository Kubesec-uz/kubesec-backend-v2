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
}

impl std::fmt::Debug for Deps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Deps").finish_non_exhaustive()
    }
}

/// Schemas whose outbox the relay polls (every module that produces events).
pub fn producer_schemas() -> Vec<Schema> {
    Vec::new()
}

/// Event consumers.
pub fn handlers(_deps: &Deps) -> anyhow::Result<Vec<Arc<dyn EventHandler>>> {
    Ok(Vec::new())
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
pub fn jobs(_deps: &Deps) -> anyhow::Result<Vec<Job>> {
    Ok(Vec::new())
}
