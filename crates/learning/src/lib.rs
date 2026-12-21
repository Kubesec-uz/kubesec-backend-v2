//! Learning module (spec §4.1): enrolments, lesson progress, bookmarks, dashboard, activity.
//!
//! Needs the catalog (`catalog::app::CatalogQueries`) and two ports wired by `core-api`:
//! [`app::Entitlements`] (billing) and [`app::CertificateCounter`] (certificates).
#![forbid(unsafe_code)]

pub mod app;
pub mod domain;
pub mod texts;

mod adapters;

pub use adapters::db::PgLearning;
pub use adapters::http::{LearningState, router};

/// Schema of this module.
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("learning");

/// Migrations of the `learning` schema (tracked in `learning._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
