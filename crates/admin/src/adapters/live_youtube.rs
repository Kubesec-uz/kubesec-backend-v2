//! The platform's one YouTube channel: connecting it with OAuth, and disconnecting it (step 12
//! contract). The refresh token is stored sealed and never logged. Every change is audited.
//!
//! The flow: the admin page asks `connect` for Google's authorization address and sends the
//! browser there; Google sends the browser back to the admin app's callback page, which posts
//! `code` and `state` to `callback` with the administrator's token (D-79). The `state` lives in
//! Redis for 10 minutes, bound to the administrator who asked for it.

use ::live::providers::youtube::{ConnectError, ConnectedChannel, YoutubeAccount};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::ApiJson;
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use super::db::Outcome;
use super::http::{AdminState, PROBLEM};

/// The channel's administration, or 409 when YouTube is not configured on this server.
fn configured(state: &AdminState) -> ApiResult<&YoutubeAccount> {
    state
        .youtube
        .as_ref()
        .ok_or_else(|| ApiError::Conflict(crate::texts::youtube_off()))
}

fn channel_view(configured: bool, channel: Option<ConnectedChannel>) -> YoutubeChannel {
    YoutubeChannel {
        configured,
        connected: channel.is_some(),
        channel_id: channel.as_ref().map(|c| c.channel_id.clone()),
        channel_title: channel.as_ref().map(|c| c.channel_title.clone()),
        connected_at: channel.map(|c| rfc3339(c.connected_at)),
    }
}

fn connect_error(error: ConnectError) -> ApiError {
    match error {
        ConnectError::UnknownState => {
            ApiError::Unprocessable(crate::texts::youtube_authorization_expired())
        }
        ConnectError::Refused(reason) => {
            ApiError::Unprocessable(crate::texts::youtube_connect_refused(reason))
        }
        ConnectError::OtherAdministrator => ApiError::Forbidden,
        ConnectError::Unavailable(cause) => {
            tracing::error!(error = %format!("{cause:#}"), "a call to Google failed");
            ApiError::Unavailable(crate::texts::google_unreachable())
        }
    }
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
pub(super) async fn youtube_channel(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<YoutubeChannel>> {
    let Some(youtube) = &state.youtube else {
        return Ok(Json(channel_view(false, None)));
    };
    Ok(Json(channel_view(true, youtube.channel().await?)))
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
pub(super) async fn youtube_connect(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
) -> ApiResult<Json<YoutubeAuthorization>> {
    let youtube = configured(&state)?;
    Ok(Json(YoutubeAuthorization {
        authorize_url: youtube.authorize_url(admin.id).await?,
    }))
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
pub(super) async fn youtube_callback(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiJson(body): ApiJson<YoutubeCallback>,
) -> ApiResult<Json<YoutubeChannel>> {
    let youtube = configured(&state)?;
    youtube
        .take_state(admin.id, &body.state)
        .await
        .map_err(connect_error)?;
    let intent = state
        .db
        .intent(
            admin.id,
            "live.youtube_connect",
            "youtube:channel".to_owned(),
            json!({}),
        )
        .await?;
    let authorization = match youtube.authorize(&body.code).await {
        Ok(authorization) => authorization,
        Err(error) => {
            intent.settle(Outcome::Failed).await?;
            return Err(connect_error(error));
        }
    };
    let mut follow_up = intent.follow_up().await?;
    let channel = youtube
        .store(follow_up.conn(), admin.id, &authorization)
        .await?;
    follow_up
        .commit(Some(format!("youtube:{}", channel.channel_id)))
        .await?;
    youtube.reset();
    Ok(Json(channel_view(true, Some(channel))))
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
pub(super) async fn youtube_disconnect(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
) -> ApiResult<StatusCode> {
    let Some(youtube) = &state.youtube else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let Some(channel) = youtube.channel().await? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let intent = state
        .db
        .intent(
            admin.id,
            "live.youtube_disconnect",
            format!("youtube:{}", channel.channel_id),
            json!({ "channelTitle": channel.channel_title }),
        )
        .await?;
    if let Err(error) = youtube.revoke().await {
        intent.settle(Outcome::Failed).await?;
        return Err(connect_error(error));
    }
    let mut follow_up = intent.follow_up().await?;
    youtube.forget(follow_up.conn()).await?;
    follow_up.commit(None).await?;
    youtube.reset();
    Ok(StatusCode::NO_CONTENT)
}
