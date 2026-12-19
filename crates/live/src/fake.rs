//! A provider without any video, for tests and development. It keeps its sessions in memory, makes
//! no network calls, and its addresses lead nowhere (`.invalid`, RFC 2606).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::domain::LiveProviderKind;
use secrecy::SecretString;

use crate::provider::{
    Ingest, Join, JoinKind, LiveProvider, LiveProviderError, LiveProviders, Participant,
    SessionRequest, SessionStatus,
};

/// Where the fake's streams go: nowhere (`.invalid`).
const FAKE_INGEST: &str = "rtmps://fake.invalid/live";
const FAKE_BACKUP_INGEST: &str = "rtmps://backup.fake.invalid/live";

/// See the module documentation. It stands in for one kind of provider, so that its answers have
/// the same form: an embedded player and a stream for YouTube, a page of its own for
/// BigBlueButton. Stream keys are random and lead nowhere.
pub struct FakeLiveProvider {
    kind: LiveProviderKind,
    sessions: Mutex<HashMap<String, SessionStatus>>,
    keys: Mutex<HashMap<String, String>>,
    calls: Mutex<Vec<&'static str>>,
    next_error: Mutex<Option<LiveProviderError>>,
}

impl FakeLiveProvider {
    /// A fake of this kind without sessions.
    pub fn new(kind: LiveProviderKind) -> Self {
        Self {
            kind,
            sessions: Mutex::default(),
            keys: Mutex::default(),
            calls: Mutex::default(),
            next_error: Mutex::default(),
        }
    }

    /// Fakes for every kind.
    pub fn all() -> LiveProviders {
        LiveProviderKind::ALL
            .iter()
            .fold(LiveProviders::default(), |providers, kind| {
                providers.with(*kind, Arc::new(Self::new(*kind)))
            })
    }

    /// Makes the next call fail, without any effect.
    pub fn fail_next(&self, error: LiveProviderError) {
        *lock(&self.next_error) = Some(error);
    }

    /// Names of the calls so far, oldest first.
    pub fn calls(&self) -> Vec<&'static str> {
        lock(&self.calls).clone()
    }

    fn call(&self, name: &'static str) -> Result<(), LiveProviderError> {
        lock(&self.calls).push(name);
        lock(&self.next_error).take().map_or(Ok(()), Err)
    }

    fn prefix(&self) -> String {
        format!("fake-{}-", self.kind)
    }

    /// Status of a session. One with our prefix that is not in memory was made before a restart.
    fn find(&self, session: &str) -> Result<SessionStatus, LiveProviderError> {
        match lock(&self.sessions).get(session) {
            Some(status) => Ok(*status),
            None if session.starts_with(&self.prefix()) => Ok(SessionStatus::Created),
            None => Err(LiveProviderError::NotFound),
        }
    }

    fn set(&self, session: &str, status: SessionStatus) -> Result<(), LiveProviderError> {
        self.find(session)?;
        lock(&self.sessions).insert(session.to_owned(), status);
        Ok(())
    }
}

impl std::fmt::Debug for FakeLiveProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeLiveProvider")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl FakeLiveProvider {
    /// The ingest of a session; `rotate` makes a new key.
    fn stream(&self, session: &str, rotate: bool) -> Result<Option<Ingest>, LiveProviderError> {
        self.find(session)?;
        if self.kind != LiveProviderKind::Youtube {
            return Ok(None);
        }
        let mut keys = lock(&self.keys);
        if rotate {
            keys.remove(session);
        }
        let key = keys
            .entry(session.to_owned())
            .or_insert_with(|| format!("fake-key-{:032x}", rand::random::<u128>()))
            .clone();
        Ok(Some(Ingest {
            server_url: FAKE_INGEST.to_owned(),
            backup_server_url: Some(FAKE_BACKUP_INGEST.to_owned()),
            stream_key: SecretString::from(key),
        }))
    }
}

/// The data stays usable after a panic elsewhere.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[async_trait::async_trait]
impl LiveProvider for FakeLiveProvider {
    async fn create(&self, request: &SessionRequest) -> Result<String, LiveProviderError> {
        self.call("create")?;
        let session = format!("{}{}", self.prefix(), request.lecture);
        lock(&self.sessions)
            .entry(session.clone())
            .or_insert(SessionStatus::Created);
        Ok(session)
    }

    async fn start(&self, session: &str) -> Result<(), LiveProviderError> {
        self.call("start")?;
        self.set(session, SessionStatus::Live)
    }

    async fn end(&self, session: &str) -> Result<(), LiveProviderError> {
        self.call("end")?;
        self.set(session, SessionStatus::Ended)
    }

    async fn join(
        &self,
        session: &str,
        participant: &Participant,
    ) -> Result<Join, LiveProviderError> {
        self.call("join")?;
        self.find(session)?;
        Ok(match self.kind {
            LiveProviderKind::Youtube => Join {
                kind: JoinKind::Embed,
                url: format!("https://live.invalid/embed/{session}"),
            },
            LiveProviderKind::Bbb => Join {
                kind: JoinKind::Redirect,
                url: format!(
                    "https://live.invalid/meeting/{session}/{}/{}",
                    if participant.host { "host" } else { "viewer" },
                    participant.user
                ),
            },
        })
    }

    fn personal_join(&self) -> bool {
        self.kind == LiveProviderKind::Bbb
    }

    async fn status(&self, session: &str) -> Result<SessionStatus, LiveProviderError> {
        self.call("status")?;
        self.find(session)
    }

    async fn recording(&self, session: &str) -> Result<Option<String>, LiveProviderError> {
        self.call("recording")?;
        let ended = self.find(session)? == SessionStatus::Ended;
        Ok(ended.then(|| format!("https://live.invalid/recording/{session}")))
    }

    async fn update(
        &self,
        session: &str,
        _request: &SessionRequest,
    ) -> Result<(), LiveProviderError> {
        self.call("update")?;
        self.find(session).map(|_| ())
    }

    async fn ingest(&self, session: &str) -> Result<Option<Ingest>, LiveProviderError> {
        self.call("ingest")?;
        self.stream(session, false)
    }

    async fn rotate_ingest(&self, session: &str) -> Result<Option<Ingest>, LiveProviderError> {
        self.call("rotate_ingest")?;
        self.stream(session, true)
    }
}
