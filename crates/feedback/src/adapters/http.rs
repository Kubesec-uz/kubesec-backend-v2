//! `POST /api/v1/feedback`: what the web app's feedback button sends.

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse as _, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use catalog::pages::{CheckedImage, IMAGE_MAX_BYTES, check_image};
use platform::auth::MaybeUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, BodyLimit};
use platform::limits::rate_limited;
use serde::Deserialize;
use url::Url;
use utoipa::ToSchema;
use utoipa_axum::router::{OpenApiRouter, UtoipaMethodRouterExt as _};
use utoipa_axum::routes;

use super::db::{NewFeedback, PgFeedback, storage_off};
use super::limits::FeedbackLimits;
use crate::domain::{TEXT_MAX, clean_text, page_path};
use crate::texts;

const PROBLEM: &str = "application/problem+json";

/// Room for the largest screenshot in base64, one byte over it (so that it gets the message about
/// images), and the rest of the JSON.
const BODY_MAX: usize = (IMAGE_MAX_BYTES + 1).div_ceil(3) * 4 + 64 * 1024;
/// The route's body limit; every other route keeps the server's
/// (`platform::http::HttpSettings::body_limits`).
pub const FEEDBACK_BODY_LIMIT: BodyLimit = BodyLimit::post("/api/v1/feedback", BODY_MAX);

/// State of the feedback route.
#[derive(Debug, Clone)]
pub struct FeedbackState {
    db: PgFeedback,
    limits: FeedbackLimits,
    site: Url,
}

impl FeedbackState {
    /// State over the messages and the limits. `public_web_url`: the web app's address; pages of
    /// any other site are refused.
    pub fn new(
        db: PgFeedback,
        limits: FeedbackLimits,
        public_web_url: &str,
    ) -> anyhow::Result<Self> {
        Ok(Self {
            db,
            limits,
            site: Url::parse(public_web_url)?,
        })
    }
}

/// The feedback route (OpenAPI-annotated).
pub fn router() -> OpenApiRouter<FeedbackState> {
    OpenApiRouter::new().routes(routes!(send_feedback).layer(DefaultBodyLimit::max(BODY_MAX)))
}

/// Feedback about a page.
#[derive(Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SendFeedback {
    /// What the person has to say (1–2000 characters, plain text).
    pub text: String,
    /// The page it is about: a path, or a whole address on this site. Kept without its query
    /// string, its fragment and the code of a class or a certificate.
    pub page: String,
    /// A screenshot the person attached.
    #[serde(default)]
    pub screenshot: Option<Screenshot>,
}

/// An attached image.
#[derive(Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Screenshot {
    /// `image/png`, `image/jpeg` or `image/webp`; the file has to be of this type.
    pub content_type: String,
    /// The file in base64 (RFC 4648 with padding), at most 2 MiB before encoding.
    pub data: String,
}

fn checked(screenshot: &Screenshot) -> ApiResult<(CheckedImage, Bytes)> {
    let bytes = STANDARD.decode(&screenshot.data).map_err(|_| {
        ApiError::field("screenshot.data", "invalid", texts::screenshot_unreadable())
    })?;
    let image = check_image(Some(&screenshot.content_type), &bytes)?;
    Ok((image, bytes.into()))
}

/// Sends feedback about a page.
///
/// Open to everybody. Signed in, the message has the sender's account; signed out, it has nothing
/// that names the visitor. A screenshot is an image as `POST /admin/media` takes them, but private:
/// only administrators can load it.
#[utoipa::path(
    post, path = "/api/v1/feedback", tag = "feedback",
    security((), ("bearer" = [])),
    request_body = SendFeedback,
    responses(
        (status = 204, description = "Stored"),
        (status = 400, description = "Malformed JSON", body = Problem, content_type = PROBLEM),
        (status = 401, description = "An invalid token", body = Problem, content_type = PROBLEM),
        (status = 413, description = "The image is larger than 2 MiB", body = Problem, content_type = PROBLEM),
        (status = 415, description = "The image is not a PNG, JPEG or WebP file, or `contentType` names another type than the file is", body = Problem, content_type = PROBLEM),
        (status = 422, description = "No text or too long a one, a page of another site, or an image of more than 4000 pixels a side", body = Problem, content_type = PROBLEM),
        (status = 429, description = "Too many messages by this account, from this address or by all signed-out visitors (`rate-limited`, with `Retry-After`)", body = Problem, content_type = PROBLEM),
        (status = 503, description = "With a screenshot: no object storage (`storage-off`), or it does not answer (`storage-unavailable`)", body = Problem, content_type = PROBLEM),
    )
)]
async fn send_feedback(
    State(state): State<FeedbackState>,
    MaybeUser(user): MaybeUser,
    headers: HeaderMap,
    ApiJson(body): ApiJson<SendFeedback>,
) -> ApiResult<Response> {
    let text = platform::input::text("text", &clean_text(&body.text), TEXT_MAX)?;
    let page = page_path(&body.page, &state.site)
        .ok_or_else(|| ApiError::field("page", "elsewhere", texts::page_elsewhere()))?;
    let screenshot = body.screenshot.as_ref().map(checked).transpose()?;
    if screenshot.is_some() && !state.db.takes_screenshots() {
        return Err(storage_off());
    }
    let user = user.map(|user| user.id);
    if let Some(wait) = state.limits.take(user, &headers).await? {
        return Ok(rate_limited(wait.div_ceil(1000)));
    }
    let new = NewFeedback {
        user,
        text,
        page,
        screenshot,
    };
    // A task of its own: a visitor who closes the page, or the request's timeout, does not cut the
    // work off between the database and the storage.
    let work = tokio::spawn(async move { state.db.add(new).await });
    work.await
        .map_err(|error| ApiError::Internal(error.into()))??;
    Ok(StatusCode::NO_CONTENT.into_response())
}
