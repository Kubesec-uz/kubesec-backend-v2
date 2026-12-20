//! Labs module (step 13): versioned lab templates, sessions in isolated environments, checks that
//! grade outcomes (never typed commands), and the environment driver interface the orchestrator,
//! the checker and the terminal gateway share. `docs/step13-contract.md` lists where each part of
//! the contract is and who owns it.
#![forbid(unsafe_code)]

pub mod app;
pub mod check;
pub mod driver;
pub mod events;
pub mod fake;
pub mod keys;
pub mod seed;
pub mod session;
pub mod template;
pub mod terminal;
pub mod validate;

mod adapters;

/// Sessions and limits in the database, shared by core-api and lab-orchestrator (W1).
pub use adapters::checks::CheckRuns;
pub use adapters::db as store;
pub use adapters::http::{LabCard, LabsState, MySessionsQuery, PlaygroundCard, router};
pub use adapters::http::{LabsPorts, LabsRedis};
pub use adapters::templates::{
    PgLabTemplates, SEED_LABS, TemplateRefusal, can_become as template_can_become, import_seed_labs,
};
pub use adapters::terminal_ticket::{TICKETS_PER_MINUTE, TerminalTickets};

/// The terminal socket's control messages. The socket is terminal-gateway's, not core-api's, so no
/// route carries them; they are added to the API document for the browser's types.
#[derive(utoipa::OpenApi)]
#[openapi(components(schemas(terminal::TerminalClientMessage, terminal::TerminalServerMessage)))]
struct TerminalProtocol;

/// This module's part of the API document: the routes and the terminal protocol.
pub fn api_doc() -> utoipa::openapi::OpenApi {
    use utoipa::OpenApi as _;
    let mut doc = router().split_for_parts().1;
    doc.merge(TerminalProtocol::openapi());
    doc
}

/// Event schema of this module (`labs.outbox`).
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("labs");

/// Migrations of the `labs` schema (tracked in `labs._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
