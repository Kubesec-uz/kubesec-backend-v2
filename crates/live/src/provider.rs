//! The interface to a video provider, and the set of providers that a server has.

use std::sync::Arc;

use platform::config::{Config, parse_or};
use platform::error::ApiError;
use uuid::Uuid;

use secrecy::SecretString;

use crate::domain::{LiveAccess, LiveProviderKind, VideoPrivacy};
use crate::providers::bbb::{BbbCallbacks, BbbConfig, BbbProvider};
use crate::providers::youtube::{YoutubeAccount, YoutubeConfig};

/// What a provider needs to know to create a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRequest {
    /// Our lesson id. Providers that let the caller choose the session id should use it.
    pub lecture: Uuid,
    /// Title shown to viewers.
    pub title: String,
    /// Planned start.
    pub starts_at: time::OffsetDateTime,
    /// Planned length in minutes.
    pub duration_min: i32,
    /// Description shown to viewers, if any.
    pub description: Option<String>,
    /// Who may watch on our page. YouTube cannot enforce it on its own site: every broadcast is
    /// `unlisted` there, whatever this says (D-270).
    pub access: LiveAccess,
    /// Whether the provider should record.
    pub record: bool,
}

/// Where a teacher's streaming software (OBS) sends the picture, for providers that take a stream.
#[derive(Clone)]
pub struct Ingest {
    /// Server address, e.g. an `rtmps://` URL.
    pub server_url: String,
    /// Backup server address, if the provider has one.
    pub backup_server_url: Option<String>,
    /// The stream key. Secret: never logged, stored only sealed.
    pub stream_key: SecretString,
}

/// [`Ingest`] without its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestAddress {
    /// Server address, e.g. an `rtmps://` URL.
    pub server_url: String,
    /// Backup server address, if the provider has one.
    pub backup_server_url: Option<String>,
}

impl std::fmt::Debug for Ingest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ingest")
            .field("server_url", &self.server_url)
            .field("backup_server_url", &self.backup_server_url)
            .finish_non_exhaustive()
    }
}

/// Who wants to enter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Participant {
    /// Our user id.
    pub user: Uuid,
    /// Name shown to the others.
    pub name: String,
    /// The teacher of the lesson, with the rights of a moderator.
    pub host: bool,
}

platform::string_enum! {
    /// How the browser uses the address.
    pub enum JoinKind {
        /// Show it in a frame on our page.
        Embed = "embed",
        /// Open it as a page of its own.
        Redirect = "redirect",
    }
}

/// How one participant gets into a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Join {
    /// Embed or redirect.
    pub kind: JoinKind,
    /// The address. It may be personal (BigBlueButton), so it must not be cached or shared.
    pub url: String,
}

/// What the provider says about a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionStatus {
    /// Created, nothing is broadcast yet.
    Created,
    /// On air.
    Live,
    /// Over.
    Ended,
}

/// Errors of a provider.
#[derive(Debug, thiserror::Error)]
pub enum LiveProviderError {
    /// The provider does not know the session (any more).
    #[error("the video provider does not know this session")]
    NotFound,
    /// The provider refused the request.
    #[error("the video provider refused the request: {0}")]
    Rejected(String),
    /// The video is not `unlisted`, so its stream key is not handed out; what it is, when the
    /// provider said something we know.
    #[error("the video is {} at the provider, not unlisted", .0.map_or("of unknown privacy", |privacy| privacy.as_str()))]
    NotUnlisted(Option<VideoPrivacy>),
    /// The provider is unreachable or misconfigured. The call may have had an effect.
    #[error("the video provider is unavailable")]
    Unavailable(#[source] anyhow::Error),
}

impl From<LiveProviderError> for ApiError {
    fn from(error: LiveProviderError) -> Self {
        match error {
            LiveProviderError::NotFound => Self::Conflict(crate::texts::provider_session_unknown()),
            LiveProviderError::Rejected(reason) => {
                Self::Conflict(crate::texts::provider_refused(reason))
            }
            LiveProviderError::NotUnlisted(_) => {
                Self::Conflict(crate::texts::video_not_unlisted()).with_code("video-not-unlisted")
            }
            LiveProviderError::Unavailable(cause) => {
                tracing::error!(error = %format!("{cause:#}"), "a video provider call failed");
                Self::Unavailable(crate::texts::provider_unavailable())
            }
        }
    }
}

/// A place where live lessons are broadcast. One implementation per [`LiveProviderKind`].
///
/// Every call can be repeated: after a lost answer the caller asks for the [`status`] and goes on
/// from there.
///
/// [`status`]: LiveProvider::status
#[async_trait::async_trait]
pub trait LiveProvider: Send + Sync + 'static {
    /// Creates the session and returns the provider's id for it. Calling it again for the same
    /// lesson must return the same session if the provider makes that possible.
    async fn create(&self, request: &SessionRequest) -> Result<String, LiveProviderError>;
    /// Goes on air.
    async fn start(&self, session: &str) -> Result<(), LiveProviderError>;
    /// Ends the session for everybody. Also called for a session that never went on air, when its
    /// lesson is cancelled.
    async fn end(&self, session: &str) -> Result<(), LiveProviderError>;
    /// How this participant gets in.
    async fn join(
        &self,
        session: &str,
        participant: &Participant,
    ) -> Result<Join, LiveProviderError>;
    /// What the provider says about the session now.
    async fn status(&self, session: &str) -> Result<SessionStatus, LiveProviderError>;
    /// Address of the recording; `None` while there is none (yet).
    async fn recording(&self, session: &str) -> Result<Option<String>, LiveProviderError>;
    /// Changes the planned title, description, start or length of a session that has not
    /// started. Default: the provider keeps nothing that could change.
    async fn update(
        &self,
        _session: &str,
        _request: &SessionRequest,
    ) -> Result<(), LiveProviderError> {
        Ok(())
    }
    /// Whether [`join`] addresses are personal (they let one person in, as host or not): the API
    /// then hands out a single-use link of its own instead and asks for the address only when
    /// that link is opened, after checking access again. Default: `false` (one address for all).
    ///
    /// [`join`]: LiveProvider::join
    fn personal_join(&self) -> bool {
        false
    }
    /// Where the teacher sends the stream, without the key: from what we stored, no question to
    /// the provider. `None` for a provider without a stream. Default: `None`.
    async fn ingest_address(
        &self,
        _session: &str,
    ) -> Result<Option<IngestAddress>, LiveProviderError> {
        Ok(None)
    }
    /// Where the teacher sends the stream, with the key; `None` for a provider without a stream
    /// (BigBlueButton runs in the browser). A provider whose videos have a privacy reads it first
    /// and refuses with [`LiveProviderError::NotUnlisted`]. Default: `None`.
    async fn ingest(&self, _session: &str) -> Result<Option<Ingest>, LiveProviderError> {
        Ok(None)
    }
    /// Replaces the stream key (the old one stops working) and returns the new ingest.
    /// Default: `None`.
    async fn rotate_ingest(&self, _session: &str) -> Result<Option<Ingest>, LiveProviderError> {
        Ok(None)
    }
    /// Who can see the session's video at the provider, asked there now; `None` for a provider
    /// whose videos have no such thing (BigBlueButton). Default: `None`.
    async fn privacy(&self, _session: &str) -> Result<Option<VideoPrivacy>, LiveProviderError> {
        Ok(None)
    }
    /// Changes who can see the video and reads it back; an error when the video then still has
    /// another privacy. Default: refused.
    async fn set_privacy(
        &self,
        _session: &str,
        _privacy: VideoPrivacy,
    ) -> Result<(), LiveProviderError> {
        Err(LiveProviderError::Rejected(
            "this video provider has no video privacy".to_owned(),
        ))
    }
    /// Whether the video is only played at (the development fake): its privacy is made up.
    fn simulated(&self) -> bool {
        false
    }
}

/// The providers that this server can use.
#[derive(Clone, Default)]
pub struct LiveProviders {
    youtube: Option<Arc<dyn LiveProvider>>,
    bbb: Option<Arc<dyn LiveProvider>>,
    youtube_account: Option<YoutubeAccount>,
    bbb_callbacks: Option<BbbCallbacks>,
}

impl std::fmt::Debug for LiveProviders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.available()).finish()
    }
}

impl LiveProviders {
    /// The providers from the environment (D-109):
    ///
    /// - `KUBESEC_LIVE_FAKE=true`: a [`FakeLiveProvider`] in the place of each, for development
    ///   and tests; the real settings below are then ignored.
    /// - YouTube when `YOUTUBE_CLIENT_ID` and `YOUTUBE_CLIENT_SECRET` are set; it needs
    ///   `KUBESEC_SEALER_KEY` (the channel's refresh token and the stream keys are sealed) and
    ///   Redis (the nonce of the OAuth flow's `state`). Google sends the administrator back to
    ///   `KUBESEC_YOUTUBE_REDIRECT_URI` (core-api's callback, D-219), which sends them on to
    ///   `<KUBESEC_ADMIN_URL>/live`.
    /// - BigBlueButton when `BBB_URL` and `BBB_SECRET` are set (`BBB_CHECKSUM_ALGORITHM`,
    ///   default `sha256`; callbacks to `<KUBESEC_PUBLIC_API_URL>`, default
    ///   `http://localhost:8080`).
    ///
    /// A provider whose settings are empty is disabled: it is missing from the list, so the UI
    /// hides it. Half a setting (one of a pair) is an error.
    ///
    /// [`FakeLiveProvider`]: crate::fake::FakeLiveProvider
    pub fn from_env(
        config: &Config,
        pool: &sqlx::PgPool,
        redis: &redis::aio::ConnectionManager,
    ) -> anyhow::Result<Self> {
        let youtube = YoutubeConfig::from_env()?;
        let bbb = BbbConfig::from_env(&config.public_web_url)?;
        if parse_or("KUBESEC_LIVE_FAKE", false)? {
            tracing::warn!(
                "KUBESEC_LIVE_FAKE is on: live lessons have no video (development only)"
            );
            if youtube.is_some() || bbb.is_some() {
                tracing::warn!(
                    "KUBESEC_LIVE_FAKE overrides the YouTube and BigBlueButton settings"
                );
            }
            return Ok(crate::fake::FakeLiveProvider::all());
        }
        let mut providers = Self::default();
        if let Some(youtube) = youtube {
            let Some(sealer) = platform::sealer::from_env()? else {
                anyhow::bail!(
                    "YouTube is configured, but {} is not set: its secrets are stored sealed",
                    platform::sealer::SEALER_KEY_VAR
                );
            };
            tracing::info!(
                redirect_uri = %youtube.redirect_uri,
                "YouTube: register this redirect address on the Google OAuth client"
            );
            let (provider, account) = crate::providers::youtube::youtube(
                youtube,
                pool.clone(),
                sealer,
                redis.clone(),
                &config.redis_prefix,
            )?;
            providers = providers
                .with(LiveProviderKind::Youtube, Arc::new(provider))
                .with_youtube_account(account);
            tracing::info!("live lessons: YouTube is enabled");
        }
        if let Some(bbb) = bbb {
            let provider = BbbProvider::new(bbb, pool.clone())?;
            providers = providers
                .with_bbb_callbacks(provider.callbacks())
                .with(LiveProviderKind::Bbb, Arc::new(provider));
            tracing::info!("live lessons: BigBlueButton is enabled");
        }
        Ok(providers)
    }

    /// Adds the administration of the YouTube channel (comes with the YouTube provider).
    #[must_use]
    pub fn with_youtube_account(mut self, account: YoutubeAccount) -> Self {
        self.youtube_account = Some(account);
        self
    }

    /// Adds the verifier of BigBlueButton's callbacks (comes with the BigBlueButton provider).
    #[must_use]
    pub fn with_bbb_callbacks(mut self, callbacks: BbbCallbacks) -> Self {
        self.bbb_callbacks = Some(callbacks);
        self
    }

    /// The administration of the YouTube channel, when YouTube is configured.
    pub fn youtube_account(&self) -> Option<&YoutubeAccount> {
        self.youtube_account.as_ref()
    }

    /// The verifier of BigBlueButton's callbacks, when BigBlueButton is configured.
    pub fn bbb_callbacks(&self) -> Option<&BbbCallbacks> {
        self.bbb_callbacks.as_ref()
    }

    /// Adds a provider, or replaces the one of this kind.
    #[must_use]
    pub fn with(mut self, kind: LiveProviderKind, provider: Arc<dyn LiveProvider>) -> Self {
        match kind {
            LiveProviderKind::Youtube => self.youtube = Some(provider),
            LiveProviderKind::Bbb => self.bbb = Some(provider),
        }
        self
    }

    /// The provider, if this server has it.
    pub fn get(&self, kind: LiveProviderKind) -> Option<&Arc<dyn LiveProvider>> {
        match kind {
            LiveProviderKind::Youtube => self.youtube.as_ref(),
            LiveProviderKind::Bbb => self.bbb.as_ref(),
        }
    }

    /// The kinds that this server has.
    pub fn available(&self) -> impl Iterator<Item = LiveProviderKind> + '_ {
        LiveProviderKind::ALL
            .iter()
            .copied()
            .filter(|kind| self.get(*kind).is_some())
    }
}
