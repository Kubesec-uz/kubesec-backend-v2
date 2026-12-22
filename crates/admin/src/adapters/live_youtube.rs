//! The platform's one YouTube channel: connecting it with OAuth, and disconnecting it (step 12
//! contract). The refresh token is stored sealed and never logged. Every change is audited.
//!
//! The flow (D-219): the admin page asks `connect` for Google's authorization address and sends
//! the browser there; Google sends the browser back to core-api's
//! `/api/v1/youtube/oauth/callback` (`live::providers::youtube::CALLBACK_PATH`), which needs
//! no session (Google accepts plain HTTP only for `localhost`, where the admin app's cookies do
//! not exist). The sealed, single-use `state` says which administrator started and holds the PKCE
//! verifier. The callback then sends the browser to the admin app's live page with
//! `?youtube=<outcome>`.

use ::live::providers::youtube::{
    ConnectError, ConnectedChannel, Refusal, StartedBy, YoutubeAccount,
};
use accounts::domain::AccountStatus;
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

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

/// Disconnecting failed: Google is unreachable (revoking refuses nothing else).
fn revoke_error(error: ConnectError) -> ApiError {
    tracing::error!(error = %format!("{error:#}"), "revoking the YouTube token failed");
    ApiError::Unavailable(crate::texts::google_unreachable())
}

/// How connecting ended, for the admin app (`/live?youtube=<outcome>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConnectOutcome {
    Connected,
    /// The administrator declined on Google's consent page.
    Denied,
    /// The state is not ours, older than 10 minutes, or used already: start again.
    Expired,
    /// Google or the account refused (`&reason=`).
    Refused(Refusal),
    /// Google is unreachable.
    Unavailable,
    /// Anything else (logged).
    Failed,
}

impl ConnectOutcome {
    fn query(self) -> String {
        match self {
            Self::Connected => "youtube=connected".into(),
            Self::Denied => "youtube=denied".into(),
            Self::Expired => "youtube=expired".into(),
            Self::Refused(reason) => format!("youtube=refused&reason={}", reason.as_str()),
            Self::Unavailable => "youtube=unavailable".into(),
            Self::Failed => "youtube=failed".into(),
        }
    }
}

impl From<ConnectError> for ConnectOutcome {
    fn from(error: ConnectError) -> Self {
        match error {
            ConnectError::UnknownState => Self::Expired,
            ConnectError::Refused { reason, detail } => {
                tracing::warn!(reason = reason.as_str(), detail = %detail, "connecting YouTube was refused");
                Self::Refused(reason)
            }
            ConnectError::Unavailable(cause) => {
                tracing::error!(error = %format!("{cause:#}"), "a call to Google failed");
                Self::Unavailable
            }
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

/// Google's return from the YouTube consent page (D-219).
///
/// No session: the sealed `state` says who started. Exchanges the code with the state's PKCE
/// verifier, seals the refresh token, reads the channel, then sends the
/// browser to the admin app's live page with `?youtube=connected`, or `denied`, `expired`,
/// `refused&reason=<code|scope|no-refresh-token|no-channel|api>`, `unavailable` or `failed`.
/// Google adds other parameters (`scope`, `authuser`, `prompt`…): they are ignored. Not served
/// (404) when YouTube is not configured.
#[utoipa::path(
    get, path = "/api/v1/youtube/oauth/callback", tag = "admin", operation_id = "youtube_oauth_callback",
    params(
        ("code" = Option<String>, Query, description = "The authorization code (on consent)"),
        ("state" = Option<String>, Query, description = "The sealed state from the authorization address"),
        ("error" = Option<String>, Query, description = "Google's error, e.g. `access_denied`"),
    ),
    responses(
        (status = 303, description = "To `<KUBESEC_ADMIN_URL>/live?youtube=<outcome>`"),
        (status = 404, description = "YouTube is not configured on this server"),
    )
)]
pub(super) async fn youtube_oauth_callback(
    State(state): State<AdminState>,
    Query(pairs): Query<Vec<(String, String)>>,
) -> Response {
    let Some(youtube) = &state.youtube else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let first = |name: &str| {
        pairs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    let outcome = match (first("error"), first("state"), first("code")) {
        (Some(error), state_text, _) => {
            // The state is spent either way, so the address cannot be replayed.
            if let Some(state_text) = state_text {
                let _ = youtube.take_state(state_text).await;
            }
            if error == "access_denied" {
                ConnectOutcome::Denied
            } else {
                tracing::warn!(error = %truncate(error), "Google returned an error");
                ConnectOutcome::Failed
            }
        }
        (None, Some(state_text), Some(code)) => match youtube.take_state(state_text).await {
            Ok(started) => connect(&state, youtube, code, &started).await,
            Err(error) => error.into(),
        },
        (None, _, _) => ConnectOutcome::Expired,
    };
    let to = format!("{}?{}", youtube.return_to(), outcome.query());
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        Redirect::to(&to),
    )
        .into_response()
}

/// At most 64 characters of Google's text, for the log.
fn truncate(text: &str) -> String {
    text.chars().take(64).collect()
}

/// Exchanges the code for the administrator who started (still active), audited as theirs.
async fn connect(
    state: &AdminState,
    youtube: &YoutubeAccount,
    code: &str,
    started: &StartedBy,
) -> ConnectOutcome {
    match connect_audited(state, youtube, code, started).await {
        Ok(outcome) => outcome,
        Err(error) => {
            tracing::error!(error = %format!("{error:#}"), "connecting YouTube failed");
            ConnectOutcome::Failed
        }
    }
}

async fn connect_audited(
    state: &AdminState,
    youtube: &YoutubeAccount,
    code: &str,
    started: &StartedBy,
) -> anyhow::Result<ConnectOutcome> {
    let active = state
        .ports
        .profiles
        .profile(started.admin)
        .await?
        .is_some_and(|profile| profile.status == AccountStatus::Active);
    if !active {
        tracing::warn!(admin = %started.admin, "a YouTube authorization of an account that is no longer active");
        return Ok(ConnectOutcome::Failed);
    }
    let intent = state
        .db
        .intent(
            started.admin,
            "live.youtube_connect",
            "youtube:channel".to_owned(),
            json!({}),
        )
        .await?;
    let authorization = match youtube.authorize(code, started).await {
        Ok(authorization) => authorization,
        Err(error) => {
            intent.settle(super::db::Outcome::Failed).await?;
            return Ok(error.into());
        }
    };
    let mut follow_up = intent.follow_up().await?;
    let channel = youtube
        .store(follow_up.conn(), started.admin, &authorization)
        .await?;
    follow_up
        .commit(Some(format!("youtube:{}", channel.channel_id)))
        .await?;
    youtube.reset();
    tracing::info!(admin = %started.admin, channel = %channel.channel_id, "the YouTube channel is connected");
    Ok(ConnectOutcome::Connected)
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
        intent.settle(super::db::Outcome::Failed).await?;
        return Err(revoke_error(error));
    }
    let mut follow_up = intent.follow_up().await?;
    youtube.forget(follow_up.conn()).await?;
    follow_up.commit(None).await?;
    youtube.reset();
    Ok(StatusCode::NO_CONTENT)
}
