//! Assessment module (spec §4.1): course exams, attempts, grading.
//!
//! Needs `catalog::app::CatalogQueries`, `learning::app::{LearningQueries, Entitlements}` and the
//! [`app::PointsLookup`] port (gamification), wired by `core-api`.
#![forbid(unsafe_code)]

pub mod app;
pub mod domain;
pub mod texts;

mod adapters;

#[cfg(feature = "test-support")]
pub mod testing;

pub use adapters::db::PgAssessment;
pub use adapters::http::{AssessmentState, router};

/// Schema of this module.
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("assessment");

/// Migrations of the `assessment` schema (tracked in `assessment._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
