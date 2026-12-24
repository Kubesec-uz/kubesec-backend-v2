//! Catalog module (spec §4.1): courses, modules, lessons, learning paths, docs pages, articles,
//! the editable pages of the site (step 20) and visual lessons (step 21).
//!
//! Other modules use [`app`] only. The composition root (`core-api`) uses the items re-exported
//! here to build storage, routes and migrations.
#![forbid(unsafe_code)]

pub mod app;
pub mod blocks;
pub mod domain;
pub mod markdown;
pub mod pages;
pub mod texts;
pub mod visual;

mod adapters;

#[cfg(feature = "test-support")]
pub mod testing;

pub use adapters::content::Content;
pub use adapters::db::PgCatalog;
pub use adapters::docs::{
    DOC_LEVELS_MAX, DocAlternates, DocHistoryEntry, DocNeighbour, DocPage, DocPageView,
    DocSearchHit, DocTreeNode, SEARCHES_PER_WINDOW, docs_router,
};
pub use adapters::http::{CatalogState, router};
pub use adapters::import::{ImportLine, ImportOutcome, ImportReport};
pub use adapters::pages::{Pages, pages_router};
pub use adapters::visual::{VisualName, Visuals, visual_exists, visual_router};

/// Schema of this module.
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("catalog");

/// Migrations of the `catalog` schema (tracked in `catalog._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
