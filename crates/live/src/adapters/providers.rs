//! Callbacks from the video providers (step 12 contract). They carry no bearer token: each one
//! is verified as the provider's documentation says.

use axum::extract::State;
use axum::http::StatusCode;
use platform::error::{ApiError, ApiResult, Problem};
use serde::Deserialize;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::http::LiveState;
use crate::domain::LiveProviderKind;

const PROBLEM: &str = "application/problem+json";

/// The callback routes.
pub fn router() -> OpenApiRouter<LiveState> {
    OpenApiRouter::new().routes(routes!(bbb_recording_ready))
}

/// The form that BigBlueButton posts.
#[derive(Deserialize)]
struct RecordingReadyForm {
    signed_parameters: String,
}

/// BigBlueButton's "recording ready" callback, registered on `create`. The body is verified with
/// the shared secret (`BBB_SECRET`) as the BigBlueButton documentation describes ("Recording ready
/// callback URL", <https://docs.bigbluebutton.org/development/api/#recording-ready-callback-url>)
/// before anything is looked up; the lesson becomes `recording_ready`.
#[utoipa::path(
    post, path = "/api/v1/live/callbacks/bbb/recording-ready", tag = "live",
    operation_id = "bbb_recording_ready",
    request_body(content = String, content_type = "application/x-www-form-urlencoded",
        description = "As sent by BigBlueButton"),
    responses(
        (status = 204, description = "Accepted"),
        (status = 401, description = "Signature does not verify", body = Problem, content_type = PROBLEM),
        (status = 404, description = "BigBlueButton is not configured", body = Problem, content_type = PROBLEM),
        (status = 410, description = "No lesson has this meeting; BigBlueButton stops retrying", body = Problem, content_type = PROBLEM),
    )
)]
async fn bbb_recording_ready(
    State(state): State<LiveState>,
    body: String,
) -> ApiResult<StatusCode> {
    let live = state.db();
    let Some(callbacks) = live.providers().bbb_callbacks() else {
        return Err(ApiError::not_found("BigBlueButton"));
    };
    // The form has one field, `signed_parameters`: a JWT, HS256 with the shared secret. Unsigned,
    // wrongly signed and malformed calls stop here with 401, before any lookup.
    let form: RecordingReadyForm =
        serde_urlencoded::from_str(&body).map_err(|_| ApiError::Unauthorized)?;
    let ready = callbacks
        .verify(&form.signed_parameters)
        .map_err(|_| ApiError::Unauthorized)?;
    let Some(lecture) = live
        .lecture_by_session(LiveProviderKind::Bbb, &ready.meeting_id)
        .await?
    else {
        // 410 is the documented answer for a meeting the application no longer has (D-110).
        return Err(ApiError::Gone("no lesson has this meeting".to_owned()));
    };
    let provider = live.provider(LiveProviderKind::Bbb)?;
    // The notice names the recording; its playback address comes from getRecordings. Should the
    // list not show it yet, the answer is 503 (transient, as the docs say). BigBlueButton 4.0 does
    // not send the notice again: the worker's recording poll picks the recording up (D-107).
    let Some(url) = provider.recording(&ready.meeting_id).await? else {
        return Err(ApiError::Unavailable(
            "BigBlueButton does not list the recording yet".to_owned(),
        ));
    };
    if live.recording_ready(lecture, &url).await? {
        tracing::info!(%lecture, record = %ready.record_id, "BigBlueButton recording ready");
    } else {
        tracing::info!(%lecture, record = %ready.record_id, "BigBlueButton recording ready for a lesson that is not ended; left as it is");
    }
    Ok(StatusCode::NO_CONTENT)
}
