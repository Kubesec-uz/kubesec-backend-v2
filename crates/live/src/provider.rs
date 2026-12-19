//! The interface to a video provider, and the set of providers that a server has.

use std::sync::Arc;

use platform::config::{ConfigError, parse_or};
use platform::error::ApiError;
use uuid::Uuid;

use secrecy::SecretString;

use crate::domain::{LiveAccess, LiveProviderKind};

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
    /// Who may watch on our page. YouTube cannot enforce it on its own site: a provider that
    /// cannot keep a `class` lesson private there must say so in its documentation.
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
    /// The provider is unreachable or misconfigured. The call may have had an effect.
    #[error("the video provider is unavailable")]
    Unavailable(#[source] anyhow::Error),
}

impl From<LiveProviderError> for ApiError {
    fn from(error: LiveProviderError) -> Self {
        match &error {
            LiveProviderError::NotFound | LiveProviderError::Rejected(_) => {
                Self::Conflict(error.to_string())
            }
            LiveProviderError::Unavailable(cause) => {
                tracing::error!(error = %format!("{cause:#}"), "a video provider call failed");
                Self::Unavailable(error.to_string())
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
    /// Where the teacher sends the stream; `None` for a provider without a stream (BigBlueButton
    /// runs in the browser). Default: `None`.
    async fn ingest(&self, _session: &str) -> Result<Option<Ingest>, LiveProviderError> {
        Ok(None)
    }
    /// Replaces the stream key (the old one stops working) and returns the new ingest.
    /// Default: `None`.
    async fn rotate_ingest(&self, _session: &str) -> Result<Option<Ingest>, LiveProviderError> {
        Ok(None)
    }
}

/// The providers that this server can use.
#[derive(Clone, Default)]
pub struct LiveProviders {
    youtube: Option<Arc<dyn LiveProvider>>,
    bbb: Option<Arc<dyn LiveProvider>>,
}

impl std::fmt::Debug for LiveProviders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.available()).finish()
    }
}

impl LiveProviders {
    /// The providers from the environment. YouTube and BigBlueButton come with their own
    /// specification; until then there is only `KUBESEC_LIVE_FAKE=true`, which puts a
    /// [`FakeLiveProvider`] in the place of each.
    ///
    /// [`FakeLiveProvider`]: crate::fake::FakeLiveProvider
    pub fn from_env() -> Result<Self, ConfigError> {
        if !parse_or("KUBESEC_LIVE_FAKE", false)? {
            return Ok(Self::default());
        }
        tracing::warn!("KUBESEC_LIVE_FAKE is on: live lessons have no video (development only)");
        Ok(crate::fake::FakeLiveProvider::all())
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
