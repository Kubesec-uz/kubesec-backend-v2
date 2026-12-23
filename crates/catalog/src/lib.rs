//! Catalog module (spec §4.1): courses, modules, lessons, learning paths, docs pages, articles and
//! the editable pages of the site (step 20).
//!
//! Other modules use [`app`] only. The composition root (`core-api`) uses the items re-exported
//! here to build storage, routes and migrations.
#![forbid(unsafe_code)]

pub mod app;
pub mod domain;
pub mod pages;
pub mod texts;

mod adapters;

#[cfg(feature = "test-support")]
pub mod testing;

pub use adapters::db::PgCatalog;
pub use adapters::http::{CatalogState, router};
pub use adapters::pages::{Pages, pages_router};

/// Schema of this module.
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("catalog");

/// Migrations of the `catalog` schema (tracked in `catalog._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
