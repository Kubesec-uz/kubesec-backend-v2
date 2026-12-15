//! Integration tests of `billing`, linked as one test binary instead of one per file (fewer
//! link steps and less disk in CI). Run one module with
//! `cargo test -p billing --test it checkout::`.

mod checkout;
mod click;
mod common;
mod payme;
mod unverified;
