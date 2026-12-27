//! YouTube Live over the YouTube Data API v3, on one channel that belongs to the platform.
//!
//! - The channel is connected once by an administrator ([`YoutubeAccount`], OAuth 2.0 for web
//!   server applications with offline access and PKCE). Google returns to core-api's own
//!   [`CALLBACK_PATH`], which needs no session: the sealed, single-use `state` says who started
//!   (D-219). Its refresh token is stored sealed in `live.provider_accounts`; access tokens live
//!   only in memory.
//! - [`YoutubeProvider::create`] makes the lesson's broadcast (so the link exists before the
//!   lesson) and its own stream, binds them and stores the stream key sealed in
//!   `live.stream_keys`. Monitor stream off, so going on air is one transition to `live`;
//!   ending is the transition to `complete` (or deleting a broadcast that never went on air).
//! - Every broadcast is `unlisted`, whatever the lesson's access rule (docs/decisions.md D-270):
//!   it is asked for on every insert and update, read back before the stream key is stored, and
//!   read again each time the key is handed out. YouTube cannot enforce our `class` or `signed_in`
//!   rule: anyone with the link can watch an `unlisted` broadcast there.
//! - After the lesson the worker sets the video's privacy ([`YoutubeProvider::set_privacy`]).
//!
//! Facts and links: `docs/providers-notes.md`.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aws_lc_rs::digest;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use platform::config::{ConfigError, var};
use platform::sealer::{Sealed, SecretSealer};
use redis::AsyncCommands;
use reqwest::{Method, StatusCode};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{http_client, plain_id, truncate, unavailable};
use crate::adapters::video::queue_leftover;
use crate::domain::{LiveProviderKind, VideoPrivacy};
use crate::provider::{
    Ingest, IngestAddress, Join, JoinKind, LiveProvider, LiveProviderError, Participant,
    SessionRequest, SessionStatus,
};

/// The one scope asked for: every call used here accepts it.
pub const SCOPE: &str = "https://www.googleapis.com/auth/youtube";
/// Sealing context of the channel's refresh token.
const ACCOUNT_CONTEXT: &str = "live.provider_accounts:youtube";
/// Sealing context of an authorization's `state` (D-219).
const STATE_CONTEXT: &str = "live.youtube.oauth_state";
/// How long an authorization address (its `state`) stays valid.
const STATE_TTL_SECS: u64 = 600;
/// A `state` longer than this is not ours (ours are about 300 characters).
const STATE_MAX_LEN: usize = 2048;
/// Where Google returns the browser: core-api's route, behind the address registered at Google
/// (`KUBESEC_YOUTUBE_REDIRECT_URI`, whose path must be this one).
pub const CALLBACK_PATH: &str = "/api/v1/youtube/oauth/callback";
/// The redirect address when `KUBESEC_YOUTUBE_REDIRECT_URI` is not set: the local stack's
/// proxy, which serves only this path on `localhost` (Google accepts plain HTTP for `localhost`
/// alone, not for `*.localhost`).
pub const LOCAL_REDIRECT_URI: &str = "http://localhost:8000/api/v1/youtube/oauth/callback";
/// Embedded player of a video; a broadcast's id is its video's id.
const EMBED: &str = "https://www.youtube.com/embed/";
/// An access token is renewed this long before Google says it expires.
const TOKEN_MARGIN: Duration = Duration::from_secs(60);

/// Google's addresses. [`Default`] is production; tests point them at a local server.
#[derive(Debug, Clone)]
pub struct GoogleEndpoints {
    /// OAuth authorization page.
    pub authorize: String,
    /// OAuth token endpoint (code exchange and refresh).
    pub token: String,
    /// OAuth revocation endpoint.
    pub revoke: String,
    /// YouTube Data API v3 base, without a trailing slash.
    pub api: String,
}

impl Default for GoogleEndpoints {
    fn default() -> Self {
        Self {
            authorize: "https://accounts.google.com/o/oauth2/v2/auth".to_owned(),
            token: "https://oauth2.googleapis.com/token".to_owned(),
            revoke: "https://oauth2.googleapis.com/revoke".to_owned(),
            api: "https://youtube.googleapis.com/youtube/v3".to_owned(),
        }
    }
}

/// The platform's OAuth client (a "Web application" client of its Google Cloud project).
#[derive(Clone)]
pub struct YoutubeConfig {
    /// `YOUTUBE_CLIENT_ID`.
    pub client_id: String,
    /// `YOUTUBE_CLIENT_SECRET`.
    pub client_secret: SecretString,
    /// Where Google sends the administrator back (`KUBESEC_YOUTUBE_REDIRECT_URI`): an address
    /// that leads to core-api's [`CALLBACK_PATH`]. It must be registered on the client exactly
    /// (scheme, host, port, path, no trailing slash).
    pub redirect_uri: String,
    /// Where the callback sends the administrator afterwards, with `?youtube=<outcome>`: the
    /// admin app's live page (`<KUBESEC_ADMIN_URL>/live`).
    pub return_to: String,
    /// Google's addresses.
    pub endpoints: GoogleEndpoints,
}

impl std::fmt::Debug for YoutubeConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("YoutubeConfig")
            .field("client_id", &self.client_id)
            .field("redirect_uri", &self.redirect_uri)
            .field("return_to", &self.return_to)
            .field("endpoints", &self.endpoints)
            .finish_non_exhaustive()
    }
}

impl YoutubeConfig {
    /// From `YOUTUBE_CLIENT_ID` and `YOUTUBE_CLIENT_SECRET`: `None` when both are empty (YouTube
    /// is then disabled), an error when only one is set. The redirect address is
    /// `KUBESEC_YOUTUBE_REDIRECT_URI` (default [`LOCAL_REDIRECT_URI`]), checked by
    /// [`check_redirect_uri`]; the administrator returns to `<KUBESEC_ADMIN_URL>/live` (default
    /// `http://localhost:3001`).
    pub fn from_env() -> Result<Option<Self>, ConfigError> {
        let id = var("YOUTUBE_CLIENT_ID")?;
        let secret = var("YOUTUBE_CLIENT_SECRET")?;
        let (client_id, client_secret) = match (id, secret) {
            (None, None) => return Ok(None),
            (Some(id), Some(secret)) => (id, SecretString::from(secret)),
            (Some(_), None) => return Err(ConfigError::Missing("YOUTUBE_CLIENT_SECRET".into())),
            (None, Some(_)) => return Err(ConfigError::Missing("YOUTUBE_CLIENT_ID".into())),
        };
        let admin = var("KUBESEC_ADMIN_URL")?.unwrap_or_else(|| "http://localhost:3001".into());
        let redirect_uri =
            var("KUBESEC_YOUTUBE_REDIRECT_URI")?.unwrap_or_else(|| LOCAL_REDIRECT_URI.into());
        check_redirect_uri(&redirect_uri).map_err(|reason| ConfigError::Invalid {
            name: "KUBESEC_YOUTUBE_REDIRECT_URI".into(),
            reason,
        })?;
        Ok(Some(Self {
            client_id,
            client_secret,
            redirect_uri,
            return_to: format!("{}/live", admin.trim_end_matches('/')),
            endpoints: GoogleEndpoints::default(),
        }))
    }
}

/// Whether Google will take `uri` as a redirect address and it reaches [`CALLBACK_PATH`]. Google's
/// rules ("Redirect URI validation rules", OAuth 2.0 for Web Server Applications): HTTPS, except
/// for `localhost` and its IP addresses; no user info, no fragment. Plain HTTP on another name
/// (`kubesec.localhost` among them) is refused here, before Google refuses it.
pub fn check_redirect_uri(uri: &str) -> Result<(), String> {
    let url = reqwest::Url::parse(uri).map_err(|e| format!("not an address ({e})"))?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    match url.scheme() {
        "https" => {}
        "http" if local => {}
        "http" => {
            return Err(
                "plain http is allowed only for localhost, 127.0.0.1 or [::1]; use https".into(),
            );
        }
        other => return Err(format!("scheme {other} is not http or https")),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("no user info is allowed".into());
    }
    if url.fragment().is_some() || url.query().is_some() {
        return Err("no query and no fragment are allowed".into());
    }
    if url.path() != CALLBACK_PATH {
        return Err(format!("the path must be {CALLBACK_PATH}"));
    }
    Ok(())
}

/// The YouTube adapter: the provider and the channel's administration share one of these.
struct Shared {
    http: reqwest::Client,
    config: YoutubeConfig,
    pool: PgPool,
    sealer: Arc<dyn SecretSealer>,
    token: Mutex<Option<AccessToken>>,
}

struct AccessToken {
    value: SecretString,
    renew_at: Instant,
}

/// Builds the provider and the administration of its channel.
pub fn youtube(
    config: YoutubeConfig,
    pool: PgPool,
    sealer: Arc<dyn SecretSealer>,
    redis: redis::aio::ConnectionManager,
    redis_prefix: &str,
) -> anyhow::Result<(YoutubeProvider, YoutubeAccount)> {
    let shared = Arc::new(Shared {
        http: http_client()?,
        config,
        pool,
        sealer,
        token: Mutex::new(None),
    });
    Ok((
        YoutubeProvider {
            shared: shared.clone(),
        },
        YoutubeAccount {
            shared,
            redis,
            prefix: redis_prefix.to_owned(),
        },
    ))
}

/// Answer of Google's token endpoint.
#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: Option<u64>,
    refresh_token: Option<String>,
    scope: Option<String>,
}

/// Error answer of the token endpoint (RFC 6749 §5.2).
#[derive(Deserialize)]
struct TokenErrorResponse {
    error: String,
}

enum TokenError {
    /// Google refused the grant (`invalid_grant` and the like).
    Refused(String),
    Unavailable(anyhow::Error),
}

impl Shared {
    fn cached_token(&self) -> Option<SecretString> {
        let token = self.token.lock().ok()?;
        token
            .as_ref()
            .filter(|token| Instant::now() < token.renew_at)
            .map(|token| token.value.clone())
    }

    fn remember(&self, value: &str, expires_in: Option<u64>) {
        let lifetime = Duration::from_secs(expires_in.unwrap_or(0)).saturating_sub(TOKEN_MARGIN);
        if let Ok(mut token) = self.token.lock() {
            *token = Some(AccessToken {
                value: SecretString::from(value.to_owned()),
                renew_at: Instant::now() + lifetime,
            });
        }
    }

    fn forget_token(&self) {
        if let Ok(mut token) = self.token.lock() {
            *token = None;
        }
    }

    async fn token_request(&self, form: &[(&str, &str)]) -> Result<TokenResponse, TokenError> {
        let response = self
            .http
            .post(&self.config.endpoints.token)
            .form(form)
            .send()
            .await
            .map_err(|e| TokenError::Unavailable(e.into()))?;
        let status = response.status();
        let body = response
            .bytes()
            .await
            .map_err(|e| TokenError::Unavailable(e.into()))?;
        if status.is_success() {
            return serde_json::from_slice(&body).map_err(|e| TokenError::Unavailable(e.into()));
        }
        if status.is_client_error() {
            let code = serde_json::from_slice::<TokenErrorResponse>(&body)
                .map(|e| e.error)
                .unwrap_or_else(|_| status.as_str().to_owned());
            return Err(TokenError::Refused(code));
        }
        Err(TokenError::Unavailable(anyhow::anyhow!(
            "Google's token endpoint answered {status}"
        )))
    }

    /// The channel's refresh token, opened; `None` when no channel is connected.
    async fn refresh_token(&self) -> anyhow::Result<Option<SecretString>> {
        let sealed: Option<String> = sqlx::query_scalar(
            "SELECT refresh_token_sealed FROM live.provider_accounts WHERE provider = 'youtube'",
        )
        .fetch_optional(&self.pool)
        .await?;
        match sealed {
            None => Ok(None),
            Some(sealed) => Ok(Some(
                self.sealer.open(&Sealed(sealed), ACCOUNT_CONTEXT).await?,
            )),
        }
    }

    /// A valid access token of the channel, refreshed when needed.
    async fn access_token(&self) -> Result<SecretString, LiveProviderError> {
        if let Some(token) = self.cached_token() {
            return Ok(token);
        }
        let Some(refresh) = self.refresh_token().await.map_err(unavailable)? else {
            return Err(LiveProviderError::Rejected(
                "no YouTube channel is connected: an administrator connects it on the admin live \
                 page"
                    .to_owned(),
            ));
        };
        let form = [
            ("client_id", self.config.client_id.as_str()),
            ("client_secret", self.config.client_secret.expose_secret()),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.expose_secret()),
        ];
        match self.token_request(&form).await {
            Ok(grant) => {
                self.remember(&grant.access_token, grant.expires_in);
                Ok(SecretString::from(grant.access_token))
            }
            Err(TokenError::Refused(code)) => Err(LiveProviderError::Rejected(format!(
                "Google no longer accepts the YouTube channel's authorization ({code}): an \
                 administrator must connect the channel again"
            ))),
            Err(TokenError::Unavailable(error)) => Err(unavailable(error)),
        }
    }

    /// One call to the Data API with the channel's token; `None` for an empty answer (204). A
    /// 401 renews the token once.
    async fn api(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
    ) -> Result<Option<Value>, LiveProviderError> {
        let url = format!("{}{path}", self.config.endpoints.api);
        for attempt in 0..2 {
            let token = self.access_token().await?;
            let mut request = self
                .http
                .request(method.clone(), &url)
                .query(query)
                .bearer_auth(token.expose_secret());
            if let Some(body) = body {
                request = request.json(body);
            }
            let response = request.send().await.map_err(unavailable)?;
            let status = response.status();
            if status == StatusCode::UNAUTHORIZED && attempt == 0 {
                self.forget_token();
                continue;
            }
            if status == StatusCode::NO_CONTENT {
                return Ok(None);
            }
            let text = response.text().await.map_err(unavailable)?;
            if status.is_success() {
                if text.trim().is_empty() {
                    return Ok(None);
                }
                return serde_json::from_str(&text).map(Some).map_err(unavailable);
            }
            return Err(api_error(path, status, &text));
        }
        Err(unavailable(anyhow::anyhow!(
            "YouTube refused a freshly renewed access token"
        )))
    }

    async fn broadcast(&self, id: &str) -> Result<Broadcast, LiveProviderError> {
        if !plain_id(id) {
            return Err(LiveProviderError::NotFound);
        }
        let list = self
            .api(
                Method::GET,
                "/liveBroadcasts",
                &[("id", id), ("part", "id,snippet,status,contentDetails")],
                None,
            )
            .await?;
        first_item(list)
    }

    async fn stream(&self, id: &str) -> Result<Stream, LiveProviderError> {
        let list = self
            .api(
                Method::GET,
                "/liveStreams",
                &[("id", id), ("part", "id,cdn,status")],
                None,
            )
            .await?;
        first_item(list)
    }

    /// A new stream for `lecture` (not reusable: it serves this one broadcast).
    async fn insert_stream(&self, lecture: Uuid) -> Result<Stream, LiveProviderError> {
        let body = json!({
            "snippet": { "title": format!("KubeSec {lecture}") },
            "cdn": { "ingestionType": "rtmp", "resolution": "variable", "frameRate": "variable" },
            "contentDetails": { "isReusable": false },
        });
        let stream = self
            .api(
                Method::POST,
                "/liveStreams",
                &[("part", "id,snippet,cdn,contentDetails,status")],
                Some(&body),
            )
            .await?;
        let stream: Stream = parse(stream)?;
        if stream.snippet.is_default_stream || stream.content_details.is_reusable == Some(true) {
            return Err(LiveProviderError::Rejected(
                "YouTube gave the channel's default or a reusable stream; a lesson needs its own"
                    .to_owned(),
            ));
        }
        Ok(stream)
    }

    /// The broadcast just made, as YouTube shows it to others: read again, because the answer to
    /// the insert only repeats what was asked. A new broadcast may take a moment to be listed.
    async fn read_back(&self, id: &str) -> Result<Broadcast, LiveProviderError> {
        for _ in 1..READ_BACK_ATTEMPTS {
            match self.broadcast(id).await {
                Err(LiveProviderError::NotFound) => tokio::time::sleep(READ_BACK_PAUSE).await,
                other => return other,
            }
        }
        self.broadcast(id).await
    }

    /// Sets only `status.privacyStatus` of the broadcast; a part that is not named stays as it
    /// is. YouTube may refuse to change a broadcast in some states (`MODIFICATION_NOT_ALLOWED`):
    /// then the same field is changed on its video.
    async fn put_privacy(&self, id: &str, privacy: VideoPrivacy) -> Result<(), LiveProviderError> {
        let body = json!({ "id": id, "status": { "privacyStatus": privacy.as_str() } });
        let refused = match self
            .api(
                Method::PUT,
                "/liveBroadcasts",
                &[("part", "id,status")],
                Some(&body),
            )
            .await
        {
            Ok(_) => return Ok(()),
            Err(LiveProviderError::Rejected(reason)) => reason,
            Err(error) => return Err(error),
        };
        self.put_video_privacy(id, privacy)
            .await
            .map_err(|error| match error {
                LiveProviderError::Rejected(video) => {
                    LiveProviderError::Rejected(format!("{refused}; {video}"))
                }
                other => other,
            })
    }

    /// `videos.update` clears what its `status` part leaves out (embedding among it), so the
    /// current values are read and sent back. 51 quota units instead of 1.
    async fn put_video_privacy(
        &self,
        id: &str,
        privacy: VideoPrivacy,
    ) -> Result<(), LiveProviderError> {
        let list = self
            .api(
                Method::GET,
                "/videos",
                &[("id", id), ("part", "id,status")],
                None,
            )
            .await?;
        let video: Value = first_item(list)?;
        let mut status = serde_json::Map::new();
        for field in [
            "embeddable",
            "license",
            "publicStatsViewable",
            "selfDeclaredMadeForKids",
        ] {
            if let Some(value) = video.pointer(&format!("/status/{field}")) {
                status.insert(field.to_owned(), value.clone());
            }
        }
        status.insert("privacyStatus".to_owned(), json!(privacy.as_str()));
        self.api(
            Method::PUT,
            "/videos",
            &[("part", "id,status")],
            Some(&json!({ "id": id, "status": status })),
        )
        .await?;
        Ok(())
    }

    /// Brings the video to `privacy` and proves it by reading it again.
    async fn change_privacy(
        &self,
        id: &str,
        privacy: VideoPrivacy,
    ) -> Result<(), LiveProviderError> {
        if self.broadcast(id).await?.privacy() == Some(privacy) {
            return Ok(());
        }
        self.put_privacy(id, privacy).await?;
        let now = self.broadcast(id).await?.status.privacy_status;
        if now == privacy.as_str() {
            return Ok(());
        }
        Err(LiveProviderError::Rejected(format!(
            "YouTube took the change to {privacy}, but the video is still {now:?}"
        )))
    }

    /// Removes a broadcast that could not be finished, so that nothing of it stays on the
    /// channel. What cannot be deleted now is left to the worker, which deletes it or makes it
    /// private, and tells the administrators when it cannot.
    async fn discard(&self, lecture: Uuid, broadcast: &str, stream: Option<&str>) {
        if let Err(error) = self.delete("/liveBroadcasts", broadcast).await {
            tracing::warn!(%error, %lecture, broadcast, "an unfinished YouTube broadcast was not deleted: the worker will");
            if let Err(error) =
                queue_leftover(&self.pool, LiveProviderKind::Youtube, broadcast, lecture).await
            {
                tracing::error!(error = %format!("{error:#}"), %lecture, broadcast, "an unfinished YouTube broadcast stays on the channel: delete it in YouTube Studio");
            }
        }
        if let Some(stream) = stream
            && let Err(error) = self.delete("/liveStreams", stream).await
        {
            tracing::warn!(%error, %lecture, "the stream of an unfinished YouTube broadcast was not deleted");
        }
    }

    async fn bind(&self, broadcast: &str, stream: &str) -> Result<(), LiveProviderError> {
        self.api(
            Method::POST,
            "/liveBroadcasts/bind",
            &[
                ("id", broadcast),
                ("streamId", stream),
                ("part", "id,contentDetails"),
            ],
            None,
        )
        .await?;
        Ok(())
    }

    async fn transition(&self, broadcast: &str, to: &str) -> Result<(), LiveProviderError> {
        self.api(
            Method::POST,
            "/liveBroadcasts/transition",
            &[
                ("id", broadcast),
                ("broadcastStatus", to),
                ("part", "id,status"),
            ],
            None,
        )
        .await?;
        Ok(())
    }

    async fn delete(&self, path: &str, id: &str) -> Result<(), LiveProviderError> {
        match self.api(Method::DELETE, path, &[("id", id)], None).await {
            Ok(_) | Err(LiveProviderError::NotFound) => Ok(()),
            Err(error) => Err(error),
        }
    }

    async fn stored_stream(&self, session: &str) -> Result<StoredStream, LiveProviderError> {
        let row: Option<(Uuid, String, String, Option<String>, String)> = sqlx::query_as(
            "SELECT lecture_id, provider_stream_id, server_url, backup_server_url,
                    stream_key_sealed
             FROM live.stream_keys WHERE provider = 'youtube' AND provider_session_id = $1",
        )
        .bind(session)
        .fetch_optional(&self.pool)
        .await
        .map_err(unavailable)?;
        let (lecture, stream_id, server_url, backup_server_url, sealed) =
            row.ok_or(LiveProviderError::NotFound)?;
        Ok(StoredStream {
            lecture,
            stream_id,
            server_url,
            backup_server_url,
            sealed: Sealed(sealed),
        })
    }

    async fn open_ingest(&self, stored: &StoredStream) -> Result<Ingest, LiveProviderError> {
        let stream_key = self
            .sealer
            .open(&stored.sealed, &stream_context(stored.lecture))
            .await
            .map_err(unavailable)?;
        Ok(Ingest {
            server_url: stored.server_url.clone(),
            backup_server_url: stored.backup_server_url.clone(),
            stream_key,
        })
    }
}

/// Reads of a broadcast that was just made, and the pause between them.
const READ_BACK_ATTEMPTS: usize = 3;
const READ_BACK_PAUSE: Duration = Duration::from_millis(500);

struct StoredStream {
    lecture: Uuid,
    stream_id: String,
    server_url: String,
    backup_server_url: Option<String>,
    sealed: Sealed,
}

fn stream_context(lecture: Uuid) -> String {
    format!("live.stream_keys:{lecture}")
}

/// An unsuccessful answer of the Data API. The method pages document the statuses and reasons
/// but not the shape of the body, so the reason is read only when the body has the usual Google
/// shape (`error.errors[0].reason`).
fn api_error(path: &str, status: StatusCode, body: &str) -> LiveProviderError {
    let reason = serde_json::from_str::<Value>(body).ok().and_then(|v| {
        v.pointer("/error/errors/0/reason")
            .and_then(Value::as_str)
            .map(str::to_owned)
    });
    let what = match &reason {
        Some(reason) => format!("{} {reason}", status.as_u16()),
        None => status.as_u16().to_string(),
    };
    match status {
        StatusCode::NOT_FOUND => LiveProviderError::NotFound,
        s if s.is_server_error() || s == StatusCode::TOO_MANY_REQUESTS => {
            unavailable(anyhow::anyhow!("YouTube answered {what} to {path}"))
        }
        _ => LiveProviderError::Rejected(format!("YouTube refused {path} ({what})")),
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: Option<Value>) -> Result<T, LiveProviderError> {
    let value = value.ok_or_else(|| unavailable(anyhow::anyhow!("YouTube sent no body")))?;
    serde_json::from_value(value).map_err(unavailable)
}

fn first_item<T: serde::de::DeserializeOwned>(list: Option<Value>) -> Result<T, LiveProviderError> {
    let list: List<T> = parse(list)?;
    list.items
        .into_iter()
        .next()
        .ok_or(LiveProviderError::NotFound)
}

#[derive(Deserialize)]
struct List<T> {
    #[serde(default = "Vec::new")]
    items: Vec<T>,
}

#[derive(Deserialize)]
struct Broadcast {
    id: String,
    #[serde(default)]
    snippet: BroadcastSnippet,
    #[serde(default)]
    status: BroadcastStatus,
    #[serde(default, rename = "contentDetails")]
    content_details: BroadcastDetails,
}

impl Broadcast {
    /// Its privacy; `None` for a value we do not know.
    fn privacy(&self) -> Option<VideoPrivacy> {
        self.status.privacy_status.parse().ok()
    }

    /// Whether the stream key may go to a teacher: the lesson's own broadcast, and `unlisted`.
    fn check_own(&self) -> Result<(), LiveProviderError> {
        if self.snippet.is_default_broadcast {
            return Err(LiveProviderError::Rejected(
                "this is the channel's default broadcast; a lesson needs its own".to_owned(),
            ));
        }
        match self.privacy() {
            Some(VideoPrivacy::Unlisted) => Ok(()),
            other => Err(LiveProviderError::NotUnlisted(other)),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct BroadcastSnippet {
    #[serde(default)]
    is_default_broadcast: bool,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct BroadcastStatus {
    #[serde(default)]
    privacy_status: String,
    #[serde(default)]
    life_cycle_status: String,
    #[serde(default)]
    recording_status: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct BroadcastDetails {
    bound_stream_id: Option<String>,
}

#[derive(Deserialize)]
struct Stream {
    id: String,
    #[serde(default)]
    snippet: StreamSnippet,
    #[serde(default, rename = "contentDetails")]
    content_details: StreamDetails,
    #[serde(default)]
    cdn: Cdn,
    #[serde(default)]
    status: StreamStatus,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct StreamSnippet {
    #[serde(default)]
    is_default_stream: bool,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct StreamDetails {
    is_reusable: Option<bool>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Cdn {
    #[serde(default)]
    ingestion_info: IngestionInfo,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct IngestionInfo {
    stream_name: Option<String>,
    ingestion_address: Option<String>,
    backup_ingestion_address: Option<String>,
    rtmps_ingestion_address: Option<String>,
    rtmps_backup_ingestion_address: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct StreamStatus {
    #[serde(default)]
    stream_status: String,
}

impl Stream {
    /// Server, backup server (RTMPS when YouTube offers it) and the key.
    fn ingest(&self) -> Result<(String, Option<String>, SecretString), LiveProviderError> {
        let info = &self.cdn.ingestion_info;
        let server = info
            .rtmps_ingestion_address
            .clone()
            .or_else(|| info.ingestion_address.clone());
        let backup = info
            .rtmps_backup_ingestion_address
            .clone()
            .or_else(|| info.backup_ingestion_address.clone());
        match (server, &info.stream_name) {
            (Some(server), Some(key)) => Ok((server, backup, SecretString::from(key.clone()))),
            _ => Err(unavailable(anyhow::anyhow!(
                "YouTube sent a stream without ingestion info"
            ))),
        }
    }
}

/// Every broadcast, before and during its lesson (D-270): `unlisted` is visible to anyone with the
/// link, `private` only to invited Google accounts, which our viewers are not.
const BROADCAST_PRIVACY: VideoPrivacy = VideoPrivacy::Unlisted;

/// The broadcast's snippet: YouTube refuses a start time in the past, so a lesson planned for now
/// is scheduled a minute ahead.
fn snippet(request: &SessionRequest) -> Value {
    let earliest = OffsetDateTime::now_utc() + time::Duration::minutes(1);
    let start = request.starts_at.max(earliest);
    let end = start + time::Duration::minutes(i64::from(request.duration_min.max(1)));
    json!({
        "title": truncate(&request.title, 100),
        "description": truncate(request.description.as_deref().unwrap_or(""), 5000),
        "scheduledStartTime": platform::time_fmt::rfc3339(start),
        "scheduledEndTime": platform::time_fmt::rfc3339(end),
    })
}

/// Settings of the broadcast's content (D-101).
fn content_details(record: bool) -> Value {
    json!({
        "monitorStream": { "enableMonitorStream": false },
        "enableEmbed": true,
        "enableDvr": true,
        "recordFromStart": record,
        "enableAutoStart": false,
        "enableAutoStop": false,
        "latencyPreference": "low",
    })
}

/// The YouTube [`LiveProvider`].
#[derive(Clone)]
pub struct YoutubeProvider {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for YoutubeProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("YoutubeProvider")
            .field("config", &self.shared.config)
            .finish_non_exhaustive()
    }
}

impl YoutubeProvider {
    /// Makes the lesson's broadcast and stream. When a step fails, or the broadcast is not what
    /// was asked for, it is removed again and no key is stored.
    async fn make(&self, request: &SessionRequest) -> Result<String, LiveProviderError> {
        let shared = &self.shared;
        let body = json!({
            "snippet": snippet(request),
            "status": {
                "privacyStatus": BROADCAST_PRIVACY.as_str(),
                "selfDeclaredMadeForKids": false,
            },
            "contentDetails": content_details(request.record),
        });
        let broadcast: Broadcast = parse(
            shared
                .api(
                    Method::POST,
                    "/liveBroadcasts",
                    &[("part", "id,snippet,status,contentDetails")],
                    Some(&body),
                )
                .await?,
        )?;
        let lecture = request.lecture;
        let mut stream = None;
        match self.finish(lecture, &broadcast.id, &mut stream).await {
            Ok(session) => {
                if session == broadcast.id {
                    tracing::info!(%lecture, broadcast = %broadcast.id, "YouTube broadcast created");
                } else {
                    // Two requests at once: the other one was first.
                    shared
                        .discard(lecture, &broadcast.id, stream.as_deref())
                        .await;
                }
                Ok(session)
            }
            Err(error) => {
                shared
                    .discard(lecture, &broadcast.id, stream.as_deref())
                    .await;
                Err(error)
            }
        }
    }

    /// Checks the new broadcast, gives it a stream and stores the sealed key. Returns the
    /// lesson's session: another one when a request at the same time stored its own first.
    /// `made` names the stream as soon as there is one.
    async fn finish(
        &self,
        lecture: Uuid,
        broadcast: &str,
        made: &mut Option<String>,
    ) -> Result<String, LiveProviderError> {
        let shared = &self.shared;
        shared.read_back(broadcast).await?.check_own()?;
        let stream = shared.insert_stream(lecture).await?;
        *made = Some(stream.id.clone());
        shared.bind(broadcast, &stream.id).await?;
        let (server_url, backup_server_url, key) = stream.ingest()?;
        let sealed = shared
            .sealer
            .seal(&key, &stream_context(lecture))
            .await
            .map_err(unavailable)?;
        sqlx::query_scalar(
            "INSERT INTO live.stream_keys
               (lecture_id, provider, provider_session_id, provider_stream_id, server_url,
                backup_server_url, stream_key_sealed)
             VALUES ($1, 'youtube', $2, $3, $4, $5, $6)
             ON CONFLICT (lecture_id) DO UPDATE SET lecture_id = excluded.lecture_id
             RETURNING provider_session_id",
        )
        .bind(lecture)
        .bind(broadcast)
        .bind(&stream.id)
        .bind(&server_url)
        .bind(&backup_server_url)
        .bind(&sealed.0)
        .fetch_one(&shared.pool)
        .await
        .map_err(unavailable)
    }
}

#[async_trait::async_trait]
impl LiveProvider for YoutubeProvider {
    async fn create(&self, request: &SessionRequest) -> Result<String, LiveProviderError> {
        let shared = &self.shared;
        let existing: Option<String> = sqlx::query_scalar(
            "SELECT provider_session_id FROM live.stream_keys WHERE lecture_id = $1",
        )
        .bind(request.lecture)
        .fetch_optional(&shared.pool)
        .await
        .map_err(unavailable)?;
        if let Some(session) = existing {
            return Ok(session);
        }
        // A task of its own: a browser that leaves drops the request, and a broadcast that YouTube
        // has made must be finished or removed all the same.
        let (provider, request) = (self.clone(), request.clone());
        tokio::spawn(async move { provider.make(&request).await })
            .await
            .map_err(unavailable)?
    }

    async fn update(
        &self,
        session: &str,
        request: &SessionRequest,
    ) -> Result<(), LiveProviderError> {
        if !plain_id(session) {
            return Err(LiveProviderError::NotFound);
        }
        let body = json!({
            "id": session,
            "snippet": snippet(request),
            "status": { "privacyStatus": BROADCAST_PRIVACY.as_str() },
            "contentDetails": content_details(request.record),
        });
        self.shared
            .api(
                Method::PUT,
                "/liveBroadcasts",
                &[("part", "id,snippet,status,contentDetails")],
                Some(&body),
            )
            .await?;
        Ok(())
    }

    async fn start(&self, session: &str) -> Result<(), LiveProviderError> {
        let shared = &self.shared;
        let broadcast = shared.broadcast(session).await?;
        match broadcast.status.life_cycle_status.as_str() {
            "live" | "liveStarting" => return Ok(()),
            "complete" | "revoked" => {
                return Err(LiveProviderError::Rejected(
                    "the YouTube broadcast is already over".to_owned(),
                ));
            }
            _ => {}
        }
        // A broadcast made before D-270, or changed in YouTube Studio: never on air as it is.
        if let Err(error) = broadcast.check_own() {
            let LiveProviderError::NotUnlisted(_) = error else {
                return Err(error);
            };
            shared.change_privacy(session, BROADCAST_PRIVACY).await?;
        }
        let stream_id = match broadcast.content_details.bound_stream_id {
            Some(id) => id,
            None => shared.stored_stream(session).await?.stream_id,
        };
        let stream = shared.stream(&stream_id).await?;
        if stream.status.stream_status != "active" {
            return Err(LiveProviderError::Rejected(
                "YouTube is not receiving the stream yet: start streaming from OBS, then go on air"
                    .to_owned(),
            ));
        }
        shared.transition(session, "live").await
    }

    async fn end(&self, session: &str) -> Result<(), LiveProviderError> {
        let shared = &self.shared;
        let broadcast = shared.broadcast(session).await?;
        match broadcast.status.life_cycle_status.as_str() {
            "complete" | "revoked" => Ok(()),
            // Never on air (the lesson is cancelled): remove it from the channel's schedule.
            "created" | "ready" => {
                shared.delete("/liveBroadcasts", session).await?;
                if let Ok(stored) = shared.stored_stream(session).await {
                    shared.delete("/liveStreams", &stored.stream_id).await?;
                }
                Ok(())
            }
            _ => shared.transition(session, "complete").await,
        }
    }

    async fn join(
        &self,
        session: &str,
        _participant: &Participant,
    ) -> Result<Join, LiveProviderError> {
        if !plain_id(session) {
            return Err(LiveProviderError::NotFound);
        }
        Ok(Join {
            kind: JoinKind::Embed,
            url: format!("{EMBED}{session}"),
        })
    }

    async fn status(&self, session: &str) -> Result<SessionStatus, LiveProviderError> {
        let broadcast = self.shared.broadcast(session).await?;
        Ok(match broadcast.status.life_cycle_status.as_str() {
            "live" | "liveStarting" => SessionStatus::Live,
            "complete" | "revoked" => SessionStatus::Ended,
            _ => SessionStatus::Created,
        })
    }

    async fn recording(&self, session: &str) -> Result<Option<String>, LiveProviderError> {
        let broadcast = self.shared.broadcast(session).await?;
        let done = broadcast.status.life_cycle_status == "complete"
            && broadcast.status.recording_status == "recorded"
            // A private video does not play on our page.
            && broadcast.privacy() != Some(VideoPrivacy::Private);
        Ok(done.then(|| format!("{EMBED}{}", broadcast.id)))
    }

    async fn ingest_address(
        &self,
        session: &str,
    ) -> Result<Option<IngestAddress>, LiveProviderError> {
        let stored = self.shared.stored_stream(session).await?;
        Ok(Some(IngestAddress {
            server_url: stored.server_url,
            backup_server_url: stored.backup_server_url,
        }))
    }

    async fn ingest(&self, session: &str) -> Result<Option<Ingest>, LiveProviderError> {
        let stored = self.shared.stored_stream(session).await?;
        self.shared.broadcast(session).await?.check_own()?;
        Ok(Some(self.shared.open_ingest(&stored).await?))
    }

    async fn rotate_ingest(&self, session: &str) -> Result<Option<Ingest>, LiveProviderError> {
        let shared = &self.shared;
        let stored = shared.stored_stream(session).await?;
        let broadcast = shared.broadcast(session).await?;
        if !matches!(
            broadcast.status.life_cycle_status.as_str(),
            "created" | "ready"
        ) {
            return Err(LiveProviderError::Rejected(
                "the stream key can be replaced only before the lesson goes on air".to_owned(),
            ));
        }
        broadcast.check_own()?;
        let stream = shared.insert_stream(stored.lecture).await?;
        shared.bind(session, &stream.id).await?;
        let (server_url, backup_server_url, key) = stream.ingest()?;
        let sealed = shared
            .sealer
            .seal(&key, &stream_context(stored.lecture))
            .await
            .map_err(unavailable)?;
        sqlx::query(
            "UPDATE live.stream_keys
             SET provider_stream_id = $2, server_url = $3, backup_server_url = $4,
                 stream_key_sealed = $5, rotated_at = now()
             WHERE lecture_id = $1",
        )
        .bind(stored.lecture)
        .bind(&stream.id)
        .bind(&server_url)
        .bind(&backup_server_url)
        .bind(&sealed.0)
        .execute(&shared.pool)
        .await
        .map_err(unavailable)?;
        // The old stream is no longer bound, so nothing sent to it reaches viewers; deleting it
        // also retires its key.
        if let Err(error) = shared.delete("/liveStreams", &stored.stream_id).await {
            tracing::warn!(error = %error, lecture = %stored.lecture, "the replaced YouTube stream was not deleted");
        }
        Ok(Some(Ingest {
            server_url,
            backup_server_url,
            stream_key: key,
        }))
    }

    async fn privacy(&self, session: &str) -> Result<Option<VideoPrivacy>, LiveProviderError> {
        let broadcast = self.shared.broadcast(session).await?;
        broadcast.privacy().map(Some).ok_or_else(|| {
            LiveProviderError::Rejected(format!(
                "YouTube says a privacy we do not know: {:?}",
                broadcast.status.privacy_status
            ))
        })
    }

    async fn set_privacy(
        &self,
        session: &str,
        privacy: VideoPrivacy,
    ) -> Result<(), LiveProviderError> {
        self.shared.change_privacy(session, privacy).await
    }
}

/// The connected channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectedChannel {
    /// YouTube's channel id.
    pub channel_id: String,
    /// The channel's title.
    pub channel_title: String,
    /// When it was connected.
    pub connected_at: OffsetDateTime,
}

/// What a completed authorization gives: the channel and its tokens.
pub struct Authorization {
    /// The channel of the Google account that consented.
    pub channel_id: String,
    /// Its title.
    pub channel_title: String,
    refresh_token: SecretString,
}

impl std::fmt::Debug for Authorization {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Authorization")
            .field("channel_id", &self.channel_id)
            .field("channel_title", &self.channel_title)
            .finish_non_exhaustive()
    }
}

/// Why connecting failed.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    /// The `state` is not one of ours (changed, or sealed for something else), older than 10
    /// minutes, or used already.
    #[error("the authorization is unknown or expired: start connecting again")]
    UnknownState,
    /// Google refused, or the account cannot be used: why, and the details for the log (Google's
    /// error code or message, never a token).
    #[error("connecting was refused ({}): {detail}", .reason.as_str())]
    Refused {
        /// Why, for the administrator.
        reason: Refusal,
        /// Details for the log.
        detail: String,
    },
    /// Google is unreachable.
    #[error("Google is not reachable")]
    Unavailable(#[source] anyhow::Error),
}

/// Why connecting the channel was refused; the admin page explains each (D-219).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Google refused the authorization code (used already, too old, made for another client or
    /// redirect address, or the PKCE verifier did not match).
    Code,
    /// The YouTube permission was not granted on Google's consent page.
    Scope,
    /// Google sent no refresh token (KubeSec's earlier access is still in the Google account).
    NoRefreshToken,
    /// The Google account has no YouTube channel.
    NoChannel,
    /// YouTube's API refused reading the channel.
    Api,
}

impl Refusal {
    /// Its name in the admin app's address (`?youtube=refused&reason=<name>`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Scope => "scope",
            Self::NoRefreshToken => "no-refresh-token",
            Self::NoChannel => "no-channel",
            Self::Api => "api",
        }
    }
}

fn refused(reason: Refusal, detail: impl Into<String>) -> ConnectError {
    ConnectError::Refused {
        reason,
        detail: detail.into(),
    }
}

/// The administration of the platform's channel: connecting it with OAuth, its status,
/// disconnecting it.
#[derive(Clone)]
pub struct YoutubeAccount {
    shared: Arc<Shared>,
    redis: redis::aio::ConnectionManager,
    prefix: String,
}

impl std::fmt::Debug for YoutubeAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("YoutubeAccount")
            .field("config", &self.shared.config)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct Channel {
    id: String,
    #[serde(default)]
    snippet: ChannelSnippet,
}

#[derive(Deserialize, Default)]
struct ChannelSnippet {
    #[serde(default)]
    title: String,
}

/// What an authorization's `state` carries, sealed (D-219): who started it, the PKCE verifier,
/// the nonce that makes it single-use, and when it expires (Unix seconds).
#[derive(Serialize, Deserialize)]
struct StateClaims {
    admin: Uuid,
    verifier: String,
    nonce: String,
    expires: i64,
}

/// A `state` that was ours, unused and in time: who started connecting, and the PKCE verifier
/// for the code exchange.
pub struct StartedBy {
    /// The administrator who asked for the authorization address.
    pub admin: Uuid,
    verifier: SecretString,
}

impl std::fmt::Debug for StartedBy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StartedBy")
            .field("admin", &self.admin)
            .finish_non_exhaustive()
    }
}

fn random_text(bytes: usize) -> anyhow::Result<String> {
    let mut buffer = vec![0u8; bytes];
    aws_lc_rs::rand::fill(&mut buffer).map_err(|_| anyhow::anyhow!("no randomness"))?;
    Ok(URL_SAFE_NO_PAD.encode(buffer))
}

impl YoutubeAccount {
    fn nonce_key(&self, nonce: &str) -> String {
        format!("{}:live:youtube:oauth-nonce:{nonce}", self.prefix)
    }

    /// Where the administrator goes after the callback (the admin app's live page).
    pub fn return_to(&self) -> &str {
        &self.shared.config.return_to
    }

    /// The connected channel, if any.
    pub async fn channel(&self) -> anyhow::Result<Option<ConnectedChannel>> {
        let row: Option<(String, String, OffsetDateTime)> = sqlx::query_as(
            "SELECT channel_id, channel_title, connected_at
             FROM live.provider_accounts WHERE provider = 'youtube'",
        )
        .fetch_optional(&self.shared.pool)
        .await?;
        Ok(row.map(
            |(channel_id, channel_title, connected_at)| ConnectedChannel {
                channel_id,
                channel_title,
                connected_at,
            },
        ))
    }

    /// Google's authorization address for `admin` (D-219). Its `state` is sealed with the
    /// platform's sealer: the administrator, a PKCE verifier (RFC 7636, S256), a nonce and the
    /// expiry, 10 minutes ahead. The nonce is kept in Redis for those 10 minutes, so the state
    /// works once; sealing keeps the verifier secret and the state unchangeable.
    pub async fn authorize_url(&self, admin: Uuid) -> anyhow::Result<String> {
        let verifier = random_text(32)?;
        let challenge =
            URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, verifier.as_bytes()));
        let nonce = random_text(16)?;
        let ttl = i64::try_from(STATE_TTL_SECS)?;
        let claims = StateClaims {
            admin,
            verifier,
            nonce,
            expires: OffsetDateTime::now_utc().unix_timestamp() + ttl,
        };
        let sealed = self
            .shared
            .sealer
            .seal(
                &SecretString::from(serde_json::to_string(&claims)?),
                STATE_CONTEXT,
            )
            .await?;
        let mut redis = self.redis.clone();
        let _: () = redis
            .set_ex(
                self.nonce_key(&claims.nonce),
                admin.to_string(),
                STATE_TTL_SECS,
            )
            .await?;
        let config = &self.shared.config;
        let query = serde_urlencoded::to_string([
            ("client_id", config.client_id.as_str()),
            ("redirect_uri", config.redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", SCOPE),
            ("access_type", "offline"),
            ("prompt", "consent"),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("state", sealed.0.as_str()),
        ])?;
        Ok(format!("{}?{query}", config.endpoints.authorize))
    }

    /// Consumes `state` (D-219): it must open with the platform's sealer for this purpose, be in
    /// time, and its nonce must still be in Redis, which this removes. A changed, foreign, late or
    /// repeated state is [`ConnectError::UnknownState`]; why is logged.
    pub async fn take_state(&self, state: &str) -> Result<StartedBy, ConnectError> {
        let refuse = |why: &str| {
            tracing::warn!(reason = why, "a YouTube authorization state was refused");
            ConnectError::UnknownState
        };
        if state.is_empty() || state.len() > STATE_MAX_LEN {
            return Err(refuse("size"));
        }
        let opened = self
            .shared
            .sealer
            .open(&Sealed(state.to_owned()), STATE_CONTEXT)
            .await
            .map_err(|_| refuse("not sealed by us"))?;
        let claims: StateClaims =
            serde_json::from_str(opened.expose_secret()).map_err(|_| refuse("content"))?;
        let mut redis = self.redis.clone();
        let owner: Option<String> = redis
            .get_del(self.nonce_key(&claims.nonce))
            .await
            .map_err(|e| ConnectError::Unavailable(e.into()))?;
        if claims.expires < OffsetDateTime::now_utc().unix_timestamp() {
            return Err(refuse("expired"));
        }
        match owner {
            Some(owner) if owner == claims.admin.to_string() => Ok(StartedBy {
                admin: claims.admin,
                verifier: SecretString::from(claims.verifier),
            }),
            Some(_) => Err(refuse("nonce of another administrator")),
            None => Err(refuse("used or expired")),
        }
    }

    /// Exchanges the code (offline access, with the PKCE verifier of its state) and reads the
    /// channel of the account that consented.
    pub async fn authorize(
        &self,
        code: &str,
        started: &StartedBy,
    ) -> Result<Authorization, ConnectError> {
        let shared = &self.shared;
        let config = &shared.config;
        let form = [
            ("code", code),
            ("client_id", config.client_id.as_str()),
            ("client_secret", config.client_secret.expose_secret()),
            ("redirect_uri", config.redirect_uri.as_str()),
            ("grant_type", "authorization_code"),
            ("code_verifier", started.verifier.expose_secret()),
        ];
        let grant = match shared.token_request(&form).await {
            Ok(grant) => grant,
            Err(TokenError::Refused(code)) => {
                return Err(refused(
                    Refusal::Code,
                    format!("Google refused the authorization code ({code})"),
                ));
            }
            Err(TokenError::Unavailable(error)) => return Err(ConnectError::Unavailable(error)),
        };
        let granted = grant
            .scope
            .as_deref()
            .is_some_and(|scope| scope.split(' ').any(|s| s == SCOPE));
        if !granted {
            return Err(refused(
                Refusal::Scope,
                "the YouTube permission was not granted on Google's consent page",
            ));
        }
        let Some(refresh_token) = grant.refresh_token else {
            return Err(refused(
                Refusal::NoRefreshToken,
                "Google sent no refresh token: remove KubeSec's access in the Google account and \
                 connect again",
            ));
        };
        let response = shared
            .http
            .get(format!("{}/channels", config.endpoints.api))
            .query(&[("part", "snippet"), ("mine", "true")])
            .bearer_auth(&grant.access_token)
            .send()
            .await
            .map_err(|e| ConnectError::Unavailable(e.into()))?;
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| ConnectError::Unavailable(e.into()))?;
        if !status.is_success() {
            return Err(match api_error("/channels", status, &text) {
                LiveProviderError::Unavailable(error) => ConnectError::Unavailable(error),
                other => refused(Refusal::Api, other.to_string()),
            });
        }
        let list: List<Channel> =
            serde_json::from_str(&text).map_err(|e| ConnectError::Unavailable(e.into()))?;
        let Some(channel) = list.items.into_iter().next() else {
            return Err(refused(
                Refusal::NoChannel,
                "this Google account has no YouTube channel",
            ));
        };
        Ok(Authorization {
            channel_id: channel.id,
            channel_title: channel.snippet.title,
            refresh_token: SecretString::from(refresh_token),
        })
    }

    /// Stores the authorization (refresh token sealed), replacing an earlier channel, on `conn`
    /// (the caller's audited transaction). Call [`YoutubeAccount::reset`] after the commit.
    pub async fn store(
        &self,
        conn: &mut PgConnection,
        admin: Uuid,
        authorization: &Authorization,
    ) -> anyhow::Result<ConnectedChannel> {
        let sealed = self
            .shared
            .sealer
            .seal(&authorization.refresh_token, ACCOUNT_CONTEXT)
            .await?;
        let connected_at: OffsetDateTime = sqlx::query_scalar(
            "INSERT INTO live.provider_accounts
               (provider, channel_id, channel_title, refresh_token_sealed, connected_by)
             VALUES ('youtube', $1, $2, $3, $4)
             ON CONFLICT (provider) DO UPDATE SET
               channel_id = excluded.channel_id, channel_title = excluded.channel_title,
               refresh_token_sealed = excluded.refresh_token_sealed,
               connected_by = excluded.connected_by, connected_at = now(), updated_at = now()
             RETURNING connected_at",
        )
        .bind(&authorization.channel_id)
        .bind(&authorization.channel_title)
        .bind(&sealed.0)
        .bind(admin)
        .fetch_one(conn)
        .await?;
        Ok(ConnectedChannel {
            channel_id: authorization.channel_id.clone(),
            channel_title: authorization.channel_title.clone(),
            connected_at,
        })
    }

    /// Revokes the stored refresh token at Google (which also ends its access tokens). `false`
    /// when there is none. Google answering 400 means the token no longer works there either,
    /// which is the goal; it is logged and counts as revoked.
    pub async fn revoke(&self) -> Result<bool, ConnectError> {
        let shared = &self.shared;
        let Some(token) = shared
            .refresh_token()
            .await
            .map_err(ConnectError::Unavailable)?
        else {
            return Ok(false);
        };
        let response = shared
            .http
            .post(&shared.config.endpoints.revoke)
            .query(&[("token", token.expose_secret())])
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .send()
            .await
            .map_err(|e| ConnectError::Unavailable(e.into()))?;
        let status = response.status();
        if status == StatusCode::BAD_REQUEST {
            tracing::warn!("Google did not accept the revocation: the token was no longer valid");
        } else if !status.is_success() {
            return Err(ConnectError::Unavailable(anyhow::anyhow!(
                "Google's revocation endpoint answered {status}"
            )));
        }
        Ok(true)
    }

    /// Forgets the channel on `conn` (the caller's audited transaction); `false` when none was
    /// connected. Call [`YoutubeAccount::reset`] after the commit.
    pub async fn forget(&self, conn: &mut PgConnection) -> anyhow::Result<bool> {
        let deleted = sqlx::query("DELETE FROM live.provider_accounts WHERE provider = 'youtube'")
            .execute(conn)
            .await?
            .rows_affected();
        Ok(deleted > 0)
    }

    /// Drops the access token in memory, after the channel changed.
    pub fn reset(&self) {
        self.shared.forget_token();
    }
}

#[cfg(test)]
mod tests {
    use super::{CALLBACK_PATH, LOCAL_REDIRECT_URI, check_redirect_uri};

    #[test]
    fn google_takes_plain_http_only_on_localhost() {
        assert_eq!(
            LOCAL_REDIRECT_URI,
            format!("http://localhost:8000{CALLBACK_PATH}")
        );
        for good in [
            LOCAL_REDIRECT_URI,
            "http://127.0.0.1:8000/api/v1/youtube/oauth/callback",
            "http://[::1]:8000/api/v1/youtube/oauth/callback",
            "https://kubesec.example.invalid/api/v1/youtube/oauth/callback",
            "https://api.kubesec.example.invalid:8443/api/v1/youtube/oauth/callback",
        ] {
            assert_eq!(check_redirect_uri(good), Ok(()), "{good}");
        }
        for bad in [
            // `.localhost` is not a public suffix: Google refuses it over plain HTTP.
            "http://kubesec.localhost:8000/api/v1/youtube/oauth/callback",
            "http://kubesec.example.invalid/api/v1/youtube/oauth/callback",
            "ftp://localhost/api/v1/youtube/oauth/callback",
            "http://user:pass@localhost:8000/api/v1/youtube/oauth/callback",
            "http://localhost:8000/api/v1/youtube/oauth/callback?x=1",
            "http://localhost:8000/api/v1/youtube/oauth/callback#top",
            "http://localhost:8000/api/v1/youtube/oauth/callback/",
            "http://localhost:3001/live/youtube/callback",
            "https://api.kubesec.example.invalid/api/v1/youtube/oauth/callback?",
            "localhost:8000/api/v1/youtube/oauth/callback",
        ] {
            assert!(check_redirect_uri(bad).is_err(), "{bad}");
        }
    }
}
