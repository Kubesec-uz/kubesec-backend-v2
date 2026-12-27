//! A provider without any video, for tests and development. It keeps its sessions in memory, makes
//! no network calls, and its addresses lead nowhere (`.invalid`, RFC 2606). The privacy of its
//! "YouTube" videos is kept in memory too, per process, and says that it is simulated.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::domain::{LiveProviderKind, VideoPrivacy};
use secrecy::SecretString;

use crate::provider::{
    Ingest, IngestAddress, Join, JoinKind, LiveProvider, LiveProviderError, LiveProviders,
    Participant, SessionRequest, SessionStatus,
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
    privacy: Mutex<HashMap<String, VideoPrivacy>>,
    removed: Mutex<HashSet<String>>,
    videos_down: AtomicBool,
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
            privacy: Mutex::default(),
            removed: Mutex::default(),
            videos_down: AtomicBool::new(false),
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

    /// The video's privacy becomes `privacy` behind our back, as if changed at YouTube.
    pub fn changed_elsewhere(&self, session: &str, privacy: VideoPrivacy) {
        lock(&self.privacy).insert(session.to_owned(), privacy);
    }

    /// While `down`, everything about videos (their privacy, ending and deleting them) fails as if
    /// the provider did not answer.
    pub fn videos_down(&self, down: bool) {
        self.videos_down.store(down, Ordering::SeqCst);
    }

    fn videos_up(&self) -> Result<(), LiveProviderError> {
        if self.videos_down.load(Ordering::SeqCst) {
            let outage = std::io::Error::other("the fake is down");
            return Err(LiveProviderError::Unavailable(outage.into()));
        }
        Ok(())
    }

    /// A session's privacy: `unlisted` until changed, as every broadcast is made.
    fn video(&self, session: &str) -> Result<VideoPrivacy, LiveProviderError> {
        self.videos_up()?;
        self.find(session)?;
        if lock(&self.removed).contains(session) {
            return Err(LiveProviderError::NotFound);
        }
        Ok(lock(&self.privacy)
            .get(session)
            .copied()
            .unwrap_or(VideoPrivacy::Unlisted))
    }

    /// The stream key only of an unlisted video, as the real provider does.
    fn check_unlisted(&self, session: &str) -> Result<(), LiveProviderError> {
        match (self.kind, self.video(session)?) {
            (LiveProviderKind::Youtube, VideoPrivacy::Unlisted) | (LiveProviderKind::Bbb, _) => {
                Ok(())
            }
            (LiveProviderKind::Youtube, other) => Err(LiveProviderError::NotUnlisted(Some(other))),
        }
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
        self.videos_up()?;
        // A session that never went on air is deleted, as at YouTube (D-103). One that is not in
        // memory (made before a restart, or by the other process) may have been on air.
        if lock(&self.sessions).get(session) == Some(&SessionStatus::Created) {
            lock(&self.removed).insert(session.to_owned());
        }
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
        self.find(session)?;
        // Asked only about lessons that have ended; the worker's fake has not seen them.
        let over = !matches!(
            lock(&self.sessions).get(session),
            Some(SessionStatus::Created | SessionStatus::Live)
        );
        let watchable = over && self.video(session)? != VideoPrivacy::Private;
        Ok(watchable.then(|| format!("https://live.invalid/recording/{session}")))
    }

    async fn update(
        &self,
        session: &str,
        _request: &SessionRequest,
    ) -> Result<(), LiveProviderError> {
        self.call("update")?;
        self.find(session)?;
        lock(&self.privacy).insert(session.to_owned(), VideoPrivacy::Unlisted);
        Ok(())
    }

    async fn ingest_address(
        &self,
        session: &str,
    ) -> Result<Option<IngestAddress>, LiveProviderError> {
        self.find(session)?;
        Ok(
            (self.kind == LiveProviderKind::Youtube).then(|| IngestAddress {
                server_url: FAKE_INGEST.to_owned(),
                backup_server_url: Some(FAKE_BACKUP_INGEST.to_owned()),
            }),
        )
    }

    async fn ingest(&self, session: &str) -> Result<Option<Ingest>, LiveProviderError> {
        self.call("ingest")?;
        self.check_unlisted(session)?;
        self.stream(session, false)
    }

    async fn rotate_ingest(&self, session: &str) -> Result<Option<Ingest>, LiveProviderError> {
        self.call("rotate_ingest")?;
        self.check_unlisted(session)?;
        self.stream(session, true)
    }

    async fn privacy(&self, session: &str) -> Result<Option<VideoPrivacy>, LiveProviderError> {
        if self.kind != LiveProviderKind::Youtube {
            return Ok(None);
        }
        self.call("privacy")?;
        self.video(session).map(Some)
    }

    async fn set_privacy(
        &self,
        session: &str,
        privacy: VideoPrivacy,
    ) -> Result<(), LiveProviderError> {
        self.call("set_privacy")?;
        self.video(session)?;
        lock(&self.privacy).insert(session.to_owned(), privacy);
        Ok(())
    }

    fn simulated(&self) -> bool {
        true
    }
}
