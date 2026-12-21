//! Community module (spec §4.1): forum threads, comments on articles, docs pages and threads, and
//! community events. Posting needs a token and is rate-limited; reading is public. Admins hide
//! content through [`app::CommunityModeration`].
#![forbid(unsafe_code)]

pub mod app;
pub mod domain;
pub mod texts;

mod adapters;

#[cfg(feature = "test-support")]
pub mod testing;

pub use adapters::db::{CommentRow, EventRow, PgCommunity, Posted, ThreadRow};
pub use adapters::http::{CommunityState, router};

/// Schema of this module.
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("community");

/// Migrations of the `community` schema (tracked in `community._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
