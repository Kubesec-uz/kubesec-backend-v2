//! Live module (spec §4.7), the foundation: the schedule of live lessons, and the interface to the
//! video providers ([`provider::LiveProvider`]). Each lesson names its provider, YouTube or
//! BigBlueButton. Their implementations come with their own spec; until then only the fake one
//! exists ([`fake::FakeLiveProvider`], for tests and development). Teachers manage their own lessons
//! here; administrators manage all of them through [`app::LiveAdmin`].
#![forbid(unsafe_code)]

pub mod app;
pub mod chat;
pub mod domain;
pub mod fake;
pub mod provider;
pub mod providers;
pub mod texts;

mod adapters;

pub use adapters::db::PgLive;
pub use adapters::http::{LiveProviderOption, LiveState, provider_options, router};
pub use adapters::hub::{ChatHub, ChatSettings};

/// Outbox schema of this module (`live.outbox`).
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("live");

/// Migrations of the `live` schema (tracked in `live._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
