//! Gamification module (spec §4.1): KUBE points ledger, achievements and Redis leaderboards
//! rebuilt from the ledger. Points are granted by [`PointsConsumer`] in the worker.
#![forbid(unsafe_code)]

pub mod app;
pub mod domain;

mod adapters;

pub use adapters::db::{PgGamification, PointsConsumer};
pub use adapters::http::{GamificationState, router};
pub use adapters::leaderboard::Leaderboard;

/// Schema of this module.
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("gamification");

/// Migrations of the `gamification` schema (tracked in `gamification._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
