//! The limit of the upload routes (D-265): images of administrators and teachers, files of CTF
//! challenges. It counts per account, over all three routes, whatever address, session or
//! instance the uploads come through.

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::response::{IntoResponse as _, Response};
use platform::auth::AuthUser;
use platform::error::ApiError;
use platform::limits::{Window, rate_limited, take};
use redis::aio::ConnectionManager;

use super::http::AdminState;

/// Uploads one account may make in a minute: a lesson's images dropped on the editor at once.
pub const UPLOADS_PER_MINUTE: u32 = 30;
/// Uploads one account may make in an hour.
pub const UPLOADS_PER_HOUR: u32 = 300;

/// The counts, in Redis.
#[derive(Clone)]
pub struct UploadLimit {
    redis: ConnectionManager,
    prefix: String,
}

impl UploadLimit {
    /// The counts under `prefix` (`KUBESEC_REDIS_PREFIX`).
    pub fn new(redis: ConnectionManager, prefix: impl Into<String>) -> Self {
        Self {
            redis,
            prefix: prefix.into(),
        }
    }
}

impl std::fmt::Debug for UploadLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UploadLimit")
            .field("prefix", &self.prefix)
            .finish_non_exhaustive()
    }
}

/// One upload of the caller, taken before the body is read. Over the limit: 429 with
/// `Retry-After`, and the try counts nowhere. In a handler it comes after the extractor that
/// checks the role, so that a caller without it gets 403 and uses up nothing.
pub(crate) struct UploadSlot;

impl FromRequestParts<AdminState> for UploadSlot {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AdminState,
    ) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state)
            .await
            .map_err(axum::response::IntoResponse::into_response)?;
        let failed = |error: anyhow::Error| ApiError::Internal(error).into_response();
        let limit = state
            .uploads
            .as_ref()
            .ok_or_else(|| failed(anyhow::anyhow!("the upload limit is not wired")))?;
        let window = |name: &str, millis, max| Window {
            key: format!("{}:uploads:{name}:{}", limit.prefix, user.id),
            millis,
            max,
        };
        let wait = take(
            &limit.redis,
            [
                window("minute", 60_000, UPLOADS_PER_MINUTE),
                window("hour", 3_600_000, UPLOADS_PER_HOUR),
            ],
        )
        .await
        .map_err(failed)?;
        match wait {
            None => Ok(Self),
            Some(millis) => Err(rate_limited(millis.div_ceil(1000))),
        }
    }
}
