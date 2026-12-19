//! The platform's one YouTube channel: connecting it with OAuth, and disconnecting it (step 12
//! contract). The refresh token is stored sealed and never logged. Every change is audited.
//!
//! The flow: the admin page asks `connect` for Google's authorization address and sends the
//! browser there; Google sends the browser back to the admin app's callback page, which posts
//! `code` and `state` to `callback` with the administrator's token.

// Step 12 contract: the handlers are stubs that do not read their inputs yet.
#![allow(dead_code)]

use axum::Json;
use axum::http::StatusCode;
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::http::PROBLEM;

fn not_built<T>() -> ApiResult<T> {
    Err(ApiError::NotImplemented("YouTube channel".to_owned()))
}

/// The platform's YouTube channel.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct YoutubeChannel {
    /// Whether the server has `YOUTUBE_CLIENT_ID` and `YOUTUBE_CLIENT_SECRET`.
    pub configured: bool,
    /// Whether a channel is connected (a refresh token is stored).
    pub connected: bool,
    /// The channel's id.
    pub channel_id: Option<String>,
    /// The channel's title.
    pub channel_title: Option<String>,
    /// When it was connected (RFC 3339).
    pub connected_at: Option<String>,
}

/// Where to send the administrator's browser.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct YoutubeAuthorization {
    /// Google's authorization address (with `state`; valid for 10 minutes).
    pub authorize_url: String,
}

/// What Google sent back to the callback page.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct YoutubeCallback {
    /// The authorization code.
    pub code: String,
    /// The `state` from the authorization address.
    pub state: String,
}

/// The YouTube channel and whether it is connected.
#[utoipa::path(
    get, path = "/api/v1/admin/live/youtube", tag = "admin", operation_id = "admin_youtube_channel",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The channel", body = YoutubeChannel),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn youtube_channel(_admin: AdminUser) -> ApiResult<Json<YoutubeChannel>> {
    not_built()
}

/// Starts connecting the channel: Google's authorization address.
#[utoipa::path(
    post, path = "/api/v1/admin/live/youtube/connect", tag = "admin", operation_id = "admin_youtube_connect",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Where to send the browser", body = YoutubeAuthorization),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 409, description = "YouTube is not configured on this server", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn youtube_connect(_admin: AdminUser) -> ApiResult<Json<YoutubeAuthorization>> {
    not_built()
}

/// Finishes connecting: exchanges the code, seals the refresh token, reads the channel.
#[utoipa::path(
    post, path = "/api/v1/admin/live/youtube/callback", tag = "admin", operation_id = "admin_youtube_callback",
    security(("bearer" = [])),
    request_body = YoutubeCallback,
    responses(
        (status = 200, description = "Connected", body = YoutubeChannel),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator, or another administrator's state", body = Problem, content_type = PROBLEM),
        (status = 409, description = "YouTube is not configured on this server", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Unknown or expired state, or Google refused the code", body = Problem, content_type = PROBLEM),
        (status = 503, description = "Google is not reachable", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn youtube_callback(_admin: AdminUser) -> ApiResult<Json<YoutubeChannel>> {
    not_built()
}

/// Disconnects the channel: revokes the token at Google and forgets it. Scheduled YouTube lessons
/// keep their broadcasts but cannot be started until a channel is connected again.
#[utoipa::path(
    delete, path = "/api/v1/admin/live/youtube", tag = "admin", operation_id = "admin_youtube_disconnect",
    security(("bearer" = [])),
    responses(
        (status = 204, description = "Disconnected (or was not connected)"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn youtube_disconnect(_admin: AdminUser) -> ApiResult<StatusCode> {
    not_built()
}
