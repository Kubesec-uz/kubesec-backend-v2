//! Shared platform code for `core-api` and `worker`: configuration, telemetry, database and Redis
//! connections, Keycloak authentication, problem+json errors, pagination, HTTP middleware and the
//! transactional outbox; the texts people read, in three languages (`text`, `texts`).
#![forbid(unsafe_code)]

pub mod auth;
pub mod cache;
pub mod codes;
pub mod config;
pub mod db;
pub mod error;
pub mod http;
pub mod i18n;
pub mod input;
pub mod limits;
pub mod objects;
pub mod outbox;
pub mod pagination;
pub mod patch;
pub mod sealer;
pub mod telemetry;
pub mod text;
pub mod texts;
pub mod time_fmt;
pub mod visitor;
pub mod vocab;

#[cfg(feature = "test-support")]
pub mod testing;

pub use error::{ApiError, ApiResult};
