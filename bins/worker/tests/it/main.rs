//! Integration tests of `worker`, linked as one test binary instead of one per file (fewer
//! link steps and less disk in CI). Run one module with
//! `cargo test -p worker --test it event_schemas::`.

mod event_schemas;
mod pipeline;
