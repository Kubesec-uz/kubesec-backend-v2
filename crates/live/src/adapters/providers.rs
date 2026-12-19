//! Callbacks from the video providers (step 12 contract). They carry no bearer token: each one
//! is verified as the provider's documentation says.

use axum::http::StatusCode;
use platform::error::{ApiError, ApiResult, Problem};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::http::LiveState;

const PROBLEM: &str = "application/problem+json";

/// The callback routes.
pub fn router() -> OpenApiRouter<LiveState> {
    OpenApiRouter::new().routes(routes!(bbb_recording_ready))
}

/// BigBlueButton's "recording ready" callback, registered on `create`. The body is verified with
/// the shared secret as the BigBlueButton documentation describes; the lesson becomes
/// `recording_ready`.
#[utoipa::path(
    post, path = "/api/v1/live/callbacks/bbb/recording-ready", tag = "live",
    operation_id = "bbb_recording_ready",
    request_body(content = String, content_type = "application/x-www-form-urlencoded",
        description = "As sent by BigBlueButton"),
    responses(
        (status = 204, description = "Accepted"),
        (status = 401, description = "Signature does not verify", body = Problem, content_type = PROBLEM),
        (status = 404, description = "BigBlueButton is not configured, or no such meeting", body = Problem, content_type = PROBLEM),
    )
)]
async fn bbb_recording_ready() -> ApiResult<StatusCode> {
    Err(ApiError::NotImplemented(
        "BigBlueButton callbacks".to_owned(),
    ))
}
