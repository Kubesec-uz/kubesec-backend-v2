//! HTTP adapters.

pub mod checks;
pub mod http;

// Sessions, limits, the session view and the event stream (W1).
pub(crate) mod admin;
pub(crate) mod catalogue;
pub mod db;
pub(crate) mod instances;
pub(crate) mod stream;
pub mod templates;
pub mod terminal_ticket;
pub(crate) mod translations;
pub(crate) mod view;
pub(crate) mod work;
