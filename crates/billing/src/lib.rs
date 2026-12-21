//! Billing module (spec §4.1, §7): plans and prices, checkout, orders, the subscription derived
//! from paid orders, and the provider webhooks — Payme Merchant API (JSON-RPC) and Click SHOP API
//! (Prepare/Complete). Only a performed provider transaction grants access.
#![forbid(unsafe_code)]

pub mod app;
pub mod config;
pub mod domain;
pub mod texts;

mod adapters;

#[cfg(feature = "test-support")]
pub mod testing;

pub use adapters::db::PgBilling;
pub use adapters::http::{BillingState, read_router, router};

/// Schema of this module.
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("billing");

/// Migrations of the `billing` schema (tracked in `billing._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
