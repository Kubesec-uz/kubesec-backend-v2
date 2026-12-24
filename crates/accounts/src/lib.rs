//! Accounts module (spec §4.1): profile data and settings. Identity itself (passwords, 2FA,
//! sessions, roles) lives in Keycloak.
//!
//! Other modules use [`app`] only; `core-api` uses the re-exports to wire storage and routes.
#![forbid(unsafe_code)]

pub mod app;
pub mod domain;
pub mod identity;
pub mod texts;

mod adapters;

pub use adapters::db::{AccountGate, PgAccounts};
pub use adapters::http::{AccountsState, router};
pub use adapters::teacher_profiles::PgTeacherProfiles;
pub use adapters::verification::{
    EmailVerification, RESEND_AFTER_SECONDS, VerificationMail, VerifyEmailConsumer,
};

/// Schema of this module.
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("accounts");

/// Migrations of the `accounts` schema (tracked in `accounts._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
