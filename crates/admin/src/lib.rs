//! Admin module (spec §4.1, §9): the admin app's API. It reads and changes the other modules only
//! through their admin traits (`accounts::app::AccountsAdmin`, `billing::app::BillingAdmin`, …),
//! requires the `kubesec-admin` realm role on every route, and writes every mutation to
//! `admin.audit_log`. CSV exports are made by the worker through [`Exporter`].
#![forbid(unsafe_code)]

pub mod bootstrap;
pub mod settings;
pub mod texts;

mod adapters;

pub use adapters::content::audit_entry;
pub use adapters::ctf::CTF_ATTACHMENT_BODY_LIMIT;
pub use adapters::db::{AuditRow, PgAdmin};
pub use adapters::exports::Exporter;
pub use adapters::http::{AdminPorts, AdminState, router};
pub use adapters::invites::{CreateInviteCode, create_invite_code_as};
pub use adapters::pages::MEDIA_BODY_LIMIT;
pub use adapters::teach::TEACH_MEDIA_BODY_LIMIT;
pub use adapters::uploads::{UPLOADS_PER_HOUR, UPLOADS_PER_MINUTE, UploadLimit};
pub use bootstrap::{Bootstrap, BootstrapAdmin, BootstrapOutcome};
pub use settings::{AdminSettings, Toggle};

/// Schema of this module.
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("admin");

/// Migrations of the `admin` schema (tracked in `admin._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
