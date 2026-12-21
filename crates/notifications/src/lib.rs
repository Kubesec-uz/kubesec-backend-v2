//! Notifications module (spec §4.1): turns domain events into in-app notifications, queues
//! e-mail according to the user's switches, and sends it from the worker. Telegram switches are
//! stored; Telegram sending comes later.
#![forbid(unsafe_code)]

pub mod app;
pub mod config;
pub mod domain;
pub mod texts;

mod adapters;

#[cfg(feature = "test-support")]
pub mod testing;

pub use adapters::db::{
    EmailSender, MAX_EMAIL_ATTEMPTS, NotificationRow, NotifyConsumer, PgNotifications, SendStats,
};
pub use adapters::http::{NotificationsState, router};
pub use adapters::mail::SmtpMailer;

/// Schema of this module.
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("notifications");

/// Migrations of the `notifications` schema (tracked in `notifications._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
