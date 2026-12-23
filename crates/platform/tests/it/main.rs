//! Integration tests of `platform`, linked as one test binary instead of one per file (fewer
//! link steps and less disk in CI). Run one module with
//! `cargo test -p platform --test it auth::`.

mod auth;
mod keycloak_live;
mod objects_live;
mod outbox;
