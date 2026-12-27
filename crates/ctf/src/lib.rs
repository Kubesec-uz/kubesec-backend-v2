//! CTF module (step 20, `docs/step20-contract.md` section 3): challenges with hashed flags,
//! events with derived states, solo and team scoring with a freeze, hints, rate limits, the
//! scoreboard's stream, and instance challenges through the labs module. Learners use
//! [`router`]; the admin crate reaches everything else through [`app::CtfAdmin`].
#![forbid(unsafe_code)]

pub mod app;
pub mod domain;
pub mod flags;
pub mod texts;
pub mod yaml;

mod adapters;

pub use adapters::admin::MAX_ATTACHMENT_BYTES;
pub use adapters::learner::router;
pub use adapters::limits::{
    SUBMITS_PER_CHALLENGE, SUBMITS_PER_MINUTE, WRONG_BURST, WRONG_CODES_MAX,
};
pub use adapters::state::{CtfPorts, CtfRedis, CtfState};
pub use adapters::stream::channel as event_channel;
pub use flags::{FlagKey, FlagKeys};

/// Event schema of this module (`ctf.outbox`).
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("ctf");

/// Migrations of the `ctf` schema (tracked in `ctf._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
