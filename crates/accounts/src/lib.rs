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

pub use adapters::db::{AccountGate, InviteOnly, PgAccounts};
pub use adapters::http::{AccountsState, router};
pub use adapters::invites::record_invite_only;
pub use adapters::sign_up::{
    SIGN_UPS_PER_VISITOR, SIGN_UPS_TOTAL, SIGN_UPS_UNVOUCHED, SignUpLimits, SignUpState,
    sign_up_router,
};
pub use adapters::teacher_profiles::PgTeacherProfiles;
pub use adapters::verification::{
    EmailVerification, RESEND_AFTER_SECONDS, VerificationMail, VerifyEmailConsumer,
};

/// Schema of this module.
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("accounts");

/// Migrations of the `accounts` schema (tracked in `accounts._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
