//! Integration tests of `core-api`, linked as one test binary instead of one per file (fewer
//! link steps and less disk in CI). Run one module with
//! `cargo test -p core-api --test it e2e::`.

mod e2e;
mod i18n;
mod openapi;
mod teacher;
