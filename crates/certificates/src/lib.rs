//! Certificates module (spec §4.1): issues a certificate when a learner completes a course that
//! has one (and passes its exam, if it has one), renders the PDF with typst in the worker, and
//! serves the learner's list and the public verification endpoint.
#![forbid(unsafe_code)]

pub mod app;
pub mod domain;
pub mod texts;

mod adapters;

#[cfg(feature = "test-support")]
pub mod testing;

pub use adapters::db::{IssueConsumer, PgCertificates};
pub use adapters::http::{CertificatesState, router};
pub use adapters::pdf::{CertificateText, PdfConsumer, Renderer};
pub use adapters::storage::S3PdfStore;

/// Schema of this module.
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("certificates");

/// Migrations of the `certificates` schema (tracked in `certificates._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
