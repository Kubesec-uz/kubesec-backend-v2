//! HTTP adapters.

pub mod http;

// Sessions, limits, the session view and the event stream (W1).
pub(crate) mod admin;
pub mod db;
pub(crate) mod stream;
pub(crate) mod view;
