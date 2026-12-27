//! Feedback module (step 22): what people send from the web app's feedback button. Anybody can
//! send, signed in or not, within limits; only administrators read, through the admin module and
//! [`app::FeedbackAdmin`]. A screenshot stays private: it has no public address.
#![forbid(unsafe_code)]

pub mod app;
pub mod domain;
pub mod texts;

mod adapters;

pub use adapters::db::PgFeedback;
pub use adapters::http::{FEEDBACK_BODY_LIMIT, FeedbackState, router};
pub use adapters::limits::{
    FeedbackLimits, PER_ACCOUNT_DAY, PER_ACCOUNT_HOUR, PER_VISITOR_HOUR, SIGNED_OUT_DAY,
    SIGNED_OUT_HOUR, UNVOUCHED_HOUR,
};

/// Schema of this module.
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("feedback");

/// Migrations of the `feedback` schema (tracked in `feedback._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
