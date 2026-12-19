//! The chat hub of one core-api instance: the sockets of this instance by lesson, Redis pub/sub
//! to reach the sockets of every instance, single-use tickets, rate limits and viewer counts.
//!
//! Redis names (all after the configured prefix `P`): channel `P:live:chat` (every chat event of
//! every lesson), `P:live:ticket:<ticket>` (socket tickets, 60 s), `P:live:join:<ticket>` (join
//! links of personal rooms, 60 s), `P:live:viewers:<lesson>` (hash: instance → `count:expiry`),
//! `P:live:rl:<rule>:<user>` (sliding windows).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use futures::StreamExt;
use platform::config::{Config, ConfigError};
use redis::aio::ConnectionManager;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use tokio::sync::{OnceCell, mpsc, oneshot, watch};
use uuid::Uuid;

use super::db::PgLive;
use crate::chat::{ChatMessage, ChatQuestion, QuestionStatus};
use crate::domain::LectureState;

/// Sockets of one user in one lesson on one instance.
const MAX_SOCKETS_PER_USER: usize = 5;
/// Pushes waiting for a slow socket before it is dropped.
const SOCKET_BUFFER: usize = 256;

/// Settings of the chat.
#[derive(Debug, Clone)]
pub struct ChatSettings {
    /// Base of the socket address in tickets (`KUBESEC_PUBLIC_API_URL`, default
    /// `http://localhost:8080`; `https` becomes `wss`).
    pub public_api_url: String,
    /// Origins a socket may come from: the CORS origins and the public web URL.
    pub allowed_origins: Vec<String>,
    /// Prefix of Redis keys and channels.
    pub redis_prefix: String,
    /// How often viewer counts are refreshed and sent (5 s).
    pub viewers_every: Duration,
    /// How long a ticket or join link stays valid unused (60 s).
    pub ticket_ttl: Duration,
    /// Public web origin: a join link that cannot be used sends the browser back to the lesson's
    /// page there (`KUBESEC_PUBLIC_WEB_URL`; default `http://localhost:3000`).
    pub public_web_url: String,
}

impl ChatSettings {
    /// Settings with the default timings.
    pub fn new(
        public_api_url: impl Into<String>,
        allowed_origins: Vec<String>,
        redis_prefix: impl Into<String>,
    ) -> Self {
        Self {
            public_api_url: public_api_url.into().trim_end_matches('/').to_owned(),
            allowed_origins: allowed_origins
                .into_iter()
                .map(|o| o.trim_end_matches('/').to_owned())
                .collect(),
            redis_prefix: redis_prefix.into(),
            viewers_every: Duration::from_secs(5),
            ticket_ttl: Duration::from_secs(60),
            public_web_url: "http://localhost:3000".to_owned(),
        }
    }

    /// From the shared settings and `KUBESEC_PUBLIC_API_URL`.
    pub fn from_env(config: &Config) -> Result<Self, ConfigError> {
        let api = platform::config::var("KUBESEC_PUBLIC_API_URL")?
            .unwrap_or_else(|| "http://localhost:8080".to_owned());
        let mut origins = config.cors_allowed_origins.clone();
        origins.push(config.public_web_url.clone());
        Ok(Self::new(api, origins, config.redis_prefix.clone())
            .with_public_web_url(&config.public_web_url))
    }

    /// Another public web origin.
    #[must_use]
    pub fn with_public_web_url(mut self, url: &str) -> Self {
        self.public_web_url = url.trim_end_matches('/').to_owned();
        self
    }

    /// Other timings (tests).
    #[must_use]
    pub fn with_timings(mut self, viewers_every: Duration, ticket_ttl: Duration) -> Self {
        self.viewers_every = viewers_every;
        self.ticket_ttl = ticket_ttl;
        self
    }

    fn key(&self, rest: &str) -> String {
        format!("{}:live:{rest}", self.redis_prefix)
    }
}

/// Who a ticket is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Ticket {
    pub lecture: Uuid,
    /// `None`: signed out (read-only).
    pub user: Option<TicketUser>,
    pub admin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TicketUser {
    pub id: Uuid,
    pub name: String,
}

/// Who a join link of a personal room (BigBlueButton) was made for. The access rule was checked
/// when it was made and is checked again when it is opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct JoinTicket {
    pub lecture: Uuid,
    /// `None`: signed out (a guest of a public lesson).
    pub user: Option<Uuid>,
    /// Name shown in the room.
    pub name: String,
    pub admin: bool,
}

/// What travels between instances.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum BusEvent {
    Message {
        lecture: Uuid,
        message: ChatMessage,
    },
    Deleted {
        lecture: Uuid,
        message_id: Uuid,
    },
    Pinned {
        lecture: Uuid,
        message: Option<ChatMessage>,
    },
    /// `question.voted` is the voter's (when `voter` is set).
    Question {
        lecture: Uuid,
        question: ChatQuestion,
        previous: Option<QuestionStatus>,
        voter: Option<Uuid>,
    },
    Muted {
        lecture: Uuid,
        user: Uuid,
        until: Option<String>,
    },
    State {
        lecture: Uuid,
        state: LectureState,
    },
}

impl BusEvent {
    fn lecture(&self) -> Uuid {
        match self {
            Self::Message { lecture, .. }
            | Self::Deleted { lecture, .. }
            | Self::Pinned { lecture, .. }
            | Self::Question { lecture, .. }
            | Self::Muted { lecture, .. }
            | Self::State { lecture, .. } => *lecture,
        }
    }
}

/// What the hub hands to one socket.
#[derive(Debug, Clone)]
pub(crate) enum Push {
    Event(Arc<BusEvent>),
    Viewers(i32),
    State(LectureState),
    /// Close with this code.
    Close(u16),
}

/// The rate-limited actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Limit {
    /// 1 per second and 10 per 30 seconds.
    Send,
    /// 3 per minute.
    Ask,
}

impl Limit {
    fn windows(self) -> &'static [(&'static str, u64, u32)] {
        match self {
            Self::Send => &[("send1", 1_000, 1), ("send30", 30_000, 10)],
            Self::Ask => &[("ask60", 60_000, 3)],
        }
    }
}

/// Why a socket could not join.
#[derive(Debug)]
pub(crate) enum JoinError {
    TooMany,
    Unavailable(anyhow::Error),
}

struct Peer {
    user: Option<Uuid>,
    tx: mpsc::Sender<Push>,
}

struct Room {
    peers: HashMap<u64, Peer>,
    state: LectureState,
    sent_viewers: Option<i32>,
    peak: i32,
    watch_ms: u128,
    counted_at: Instant,
}

struct HubInner {
    instance: Uuid,
    client: redis::Client,
    redis: ConnectionManager,
    db: PgLive,
    settings: ChatSettings,
    rooms: Mutex<HashMap<Uuid, Room>>,
    next_peer: AtomicU64,
    started: OnceCell<()>,
    stop: watch::Sender<()>,
}

/// See the module documentation. Cheap to clone.
#[derive(Clone)]
pub struct ChatHub {
    inner: Arc<HubInner>,
}

impl std::fmt::Debug for ChatHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatHub")
            .field("instance", &self.inner.instance)
            .finish_non_exhaustive()
    }
}

/// A socket's place in its room; leaving the room when dropped.
pub(crate) struct Seat {
    hub: Weak<HubInner>,
    lecture: Uuid,
    id: u64,
}

impl Drop for Seat {
    fn drop(&mut self) {
        if let Some(hub) = self.hub.upgrade()
            && let Some(room) = lock(&hub.rooms).get_mut(&self.lecture)
        {
            room.peers.remove(&self.id);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sets this instance's count (`ARGV[2]`; `-1` only reads) and returns the total of every
/// instance whose count has not expired.
const VIEWERS_SCRIPT: &str = r"
local t = redis.call('TIME')
local now = tonumber(t[1]) * 1000 + math.floor(tonumber(t[2]) / 1000)
local count = tonumber(ARGV[2])
local ttl = tonumber(ARGV[3])
if count > 0 then
  redis.call('HSET', KEYS[1], ARGV[1], count .. ':' .. (now + ttl))
  redis.call('PEXPIRE', KEYS[1], ttl)
elseif count == 0 then
  redis.call('HDEL', KEYS[1], ARGV[1])
end
local total = 0
local all = redis.call('HGETALL', KEYS[1])
for i = 1, #all, 2 do
  local n, expires = string.match(all[i + 1], '^(%d+):(%d+)$')
  if n and tonumber(expires) > now then
    total = total + tonumber(n)
  else
    redis.call('HDEL', KEYS[1], all[i])
  end
end
return total
";

/// Sliding windows: `KEYS[i]` allows `ARGV[2i+1]` entries per `ARGV[2i]` ms. Returns 0 and
/// records `ARGV[1]` in every window, or the milliseconds until the fullest window has room.
const LIMIT_SCRIPT: &str = r"
local t = redis.call('TIME')
local now = tonumber(t[1]) * 1000 + math.floor(tonumber(t[2]) / 1000)
local wait = 0
for i, key in ipairs(KEYS) do
  local window = tonumber(ARGV[2 * i])
  local limit = tonumber(ARGV[2 * i + 1])
  redis.call('ZREMRANGEBYSCORE', key, '-inf', now - window)
  if redis.call('ZCARD', key) >= limit then
    local oldest = redis.call('ZRANGE', key, 0, 0, 'WITHSCORES')
    local left = tonumber(oldest[2]) + window - now
    if left > wait then wait = left end
  end
end
if wait > 0 then return wait end
for i, key in ipairs(KEYS) do
  redis.call('ZADD', key, now, ARGV[1])
  redis.call('PEXPIRE', key, tonumber(ARGV[2 * i]))
end
return 0
";

static VIEWERS: LazyLock<redis::Script> = LazyLock::new(|| redis::Script::new(VIEWERS_SCRIPT));
static LIMITS: LazyLock<redis::Script> = LazyLock::new(|| redis::Script::new(LIMIT_SCRIPT));

impl ChatHub {
    /// A hub over Redis (`client` opens the pub/sub connection) and the schedule. Its background
    /// work starts with the first socket and stops when the last clone is dropped.
    pub fn new(
        client: redis::Client,
        redis: ConnectionManager,
        db: PgLive,
        settings: ChatSettings,
    ) -> Self {
        let (stop, _) = watch::channel(());
        Self {
            inner: Arc::new(HubInner {
                instance: Uuid::now_v7(),
                client,
                redis,
                db,
                settings,
                rooms: Mutex::default(),
                next_peer: AtomicU64::new(1),
                started: OnceCell::new(),
                stop,
            }),
        }
    }

    /// [`ChatHub::new`] with the pub/sub connection to `redis_url`.
    pub fn open(
        redis_url: &secrecy::SecretString,
        redis: ConnectionManager,
        db: PgLive,
        settings: ChatSettings,
    ) -> anyhow::Result<Self> {
        use secrecy::ExposeSecret as _;
        let client = redis::Client::open(redis_url.expose_secret())?;
        Ok(Self::new(client, redis, db, settings))
    }

    /// Stores a ticket; returns it and when it expires.
    pub(crate) async fn issue(&self, ticket: &Ticket) -> anyhow::Result<(String, OffsetDateTime)> {
        self.store("ticket", ticket).await
    }

    /// Takes a ticket (single use); `None` when it is unknown, used or expired.
    pub(crate) async fn redeem(&self, token: &str) -> anyhow::Result<Option<Ticket>> {
        self.take("ticket", token).await
    }

    /// Stores a join link's ticket; returns it and when it expires.
    pub(crate) async fn issue_join(
        &self,
        ticket: &JoinTicket,
    ) -> anyhow::Result<(String, OffsetDateTime)> {
        self.store("join", ticket).await
    }

    /// Takes a join link's ticket (single use); `None` when it is unknown, used or expired.
    pub(crate) async fn redeem_join(&self, token: &str) -> anyhow::Result<Option<JoinTicket>> {
        self.take("join", token).await
    }

    /// Stores `value` under a new random token for the ticket lifetime (`SET … PX`).
    async fn store<T: Serialize>(
        &self,
        kind: &str,
        value: &T,
    ) -> anyhow::Result<(String, OffsetDateTime)> {
        let token = format!(
            "{:032x}{:032x}",
            rand::random::<u128>(),
            rand::random::<u128>()
        );
        let ttl = self.inner.settings.ticket_ttl;
        let expires = OffsetDateTime::now_utc() + ttl;
        let millis = u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX).max(1);
        let _: () = redis::cmd("SET")
            .arg(self.inner.settings.key(&format!("{kind}:{token}")))
            .arg(serde_json::to_string(value)?)
            .arg("PX")
            .arg(millis)
            .query_async(&mut self.inner.redis.clone())
            .await?;
        Ok((token, expires))
    }

    /// Takes what `token` stands for (`GETDEL`: a second call finds nothing).
    async fn take<T: serde::de::DeserializeOwned>(
        &self,
        kind: &str,
        token: &str,
    ) -> anyhow::Result<Option<T>> {
        if token.is_empty() || token.len() > 128 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(None);
        }
        let stored: Option<String> = redis::cmd("GETDEL")
            .arg(self.inner.settings.key(&format!("{kind}:{token}")))
            .query_async(&mut self.inner.redis.clone())
            .await?;
        Ok(stored.and_then(|s| serde_json::from_str(&s).ok()))
    }

    /// The join link of a personal room.
    pub(crate) fn room_url(&self, lecture: Uuid, token: &str) -> String {
        format!(
            "{}/api/v1/live/{lecture}/room?ticket={token}",
            self.inner.settings.public_api_url
        )
    }

    /// The lesson's page on the web, with `join` saying why the room did not open.
    pub(crate) fn lesson_page(&self, lecture: Uuid, join: &str) -> String {
        format!(
            "{}/live/{lecture}?join={join}",
            self.inner.settings.public_web_url
        )
    }

    /// The socket address for a ticket.
    pub(crate) fn socket_url(&self, lecture: Uuid, token: &str) -> String {
        let api = &self.inner.settings.public_api_url;
        let base = if let Some(rest) = api.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = api.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            api.clone()
        };
        format!("{base}/api/v1/live/{lecture}/chat/ws?ticket={token}")
    }

    /// Whether a socket may come from this origin.
    pub(crate) fn origin_allowed(&self, origin: Option<&str>) -> bool {
        origin.is_some_and(|origin| {
            let origin = origin.trim_end_matches('/');
            self.inner
                .settings
                .allowed_origins
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(origin))
        })
    }

    /// `None` when the user may act now, else the milliseconds to wait.
    pub(crate) async fn limit(&self, limit: Limit, user: Uuid) -> anyhow::Result<Option<i64>> {
        let mut call = LIMITS.prepare_invoke();
        call.arg(Uuid::now_v7().to_string());
        for (name, window, max) in limit.windows() {
            call.key(self.inner.settings.key(&format!("rl:{name}:{user}")))
                .arg(*window)
                .arg(*max);
        }
        let wait: i64 = call.invoke_async(&mut self.inner.redis.clone()).await?;
        Ok((wait > 0).then_some(wait))
    }

    /// Sends an event to the sockets of the lesson on every instance.
    pub(crate) async fn publish(&self, event: &BusEvent) -> anyhow::Result<()> {
        let _: i64 = redis::cmd("PUBLISH")
            .arg(self.inner.settings.key("chat"))
            .arg(serde_json::to_string(event)?)
            .query_async(&mut self.inner.redis.clone())
            .await?;
        Ok(())
    }

    /// Publishes, logging a failure (the change is stored; sockets see it after reconnecting).
    pub(crate) async fn announce(&self, event: BusEvent) {
        if let Err(error) = self.publish(&event).await {
            tracing::warn!(error = %format!("{error:#}"), "live chat: publish failed");
        }
    }

    /// Sockets connected to the lesson on every instance.
    pub(crate) async fn viewers(&self, lecture: Uuid) -> anyhow::Result<i32> {
        self.inner.count(lecture, -1).await
    }

    /// Adds a socket to its room. The hub's background work starts with the first one.
    pub(crate) async fn join(
        &self,
        lecture: Uuid,
        user: Option<Uuid>,
        state: LectureState,
    ) -> Result<(Seat, mpsc::Receiver<Push>, i32), JoinError> {
        self.start().await.map_err(JoinError::Unavailable)?;
        let (tx, rx) = mpsc::channel(SOCKET_BUFFER);
        let id = self.inner.next_peer.fetch_add(1, Ordering::Relaxed);
        let local = {
            let mut rooms = lock(&self.inner.rooms);
            let room = rooms.entry(lecture).or_insert_with(|| Room {
                peers: HashMap::new(),
                state,
                sent_viewers: None,
                peak: 0,
                watch_ms: 0,
                counted_at: Instant::now(),
            });
            if let Some(user) = user {
                let own = room.peers.values().filter(|p| p.user == Some(user)).count();
                if own >= MAX_SOCKETS_PER_USER {
                    return Err(JoinError::TooMany);
                }
            }
            room.peers.insert(id, Peer { user, tx });
            room.peers.len()
        };
        let seat = Seat {
            hub: Arc::downgrade(&self.inner),
            lecture,
            id,
        };
        let local = i64::try_from(local).unwrap_or(i64::MAX);
        let viewers = self
            .inner
            .count(lecture, local)
            .await
            .map_err(JoinError::Unavailable)?;
        Ok((seat, rx, viewers))
    }

    /// Hands a state change to this instance's sockets of the lesson right away (the other
    /// instances get it from the bus or from their next count).
    pub(crate) fn local_state(&self, lecture: Uuid, state: LectureState) {
        self.inner.set_state(lecture, state);
    }

    async fn start(&self) -> anyhow::Result<()> {
        self.inner
            .started
            .get_or_try_init(|| async {
                let (ready_tx, ready_rx) = oneshot::channel();
                tokio::spawn(listen(
                    Arc::downgrade(&self.inner),
                    self.inner.client.clone(),
                    self.inner.settings.key("chat"),
                    ready_tx,
                    self.inner.stop.subscribe(),
                ));
                match tokio::time::timeout(Duration::from_secs(5), ready_rx).await {
                    Ok(Ok(Ok(()))) => {}
                    Ok(Ok(Err(error))) => return Err(error),
                    Ok(Err(_)) | Err(_) => anyhow::bail!("live chat: Redis subscription timed out"),
                }
                tokio::spawn(tick_loop(
                    Arc::downgrade(&self.inner),
                    self.inner.settings.viewers_every,
                    self.inner.stop.subscribe(),
                ));
                Ok(())
            })
            .await
            .map(|_| ())
    }
}

impl HubInner {
    async fn count(&self, lecture: Uuid, local: i64) -> anyhow::Result<i32> {
        let ttl = self
            .settings
            .viewers_every
            .saturating_mul(3)
            .max(Duration::from_secs(3));
        let total: i64 = VIEWERS
            .key(self.settings.key(&format!("viewers:{lecture}")))
            .arg(self.instance.to_string())
            .arg(local)
            .arg(u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX))
            .invoke_async(&mut self.redis.clone())
            .await?;
        Ok(i32::try_from(total).unwrap_or(i32::MAX))
    }

    /// Fans an event from the bus out to the local sockets of its lesson.
    fn dispatch(&self, event: BusEvent) {
        if let BusEvent::State { lecture, state } = event {
            self.set_state(lecture, state);
            return;
        }
        let event = Arc::new(event);
        self.push_all(event.lecture(), &Push::Event(event.clone()));
    }

    fn set_state(&self, lecture: Uuid, state: LectureState) {
        let changed = match lock(&self.rooms).get_mut(&lecture) {
            Some(room) if room.state != state => {
                room.state = state;
                true
            }
            _ => false,
        };
        if changed {
            self.push_all(lecture, &Push::State(state));
        }
    }

    fn push_all(&self, lecture: Uuid, push: &Push) {
        let mut rooms = lock(&self.rooms);
        let Some(room) = rooms.get_mut(&lecture) else {
            return;
        };
        // A socket that cannot keep up is dropped; its task then closes it.
        room.peers
            .retain(|_, peer| peer.tx.try_send(push.clone()).is_ok());
    }

    fn close_all(&self, code: u16) {
        let lectures: Vec<Uuid> = lock(&self.rooms).keys().copied().collect();
        for lecture in lectures {
            self.push_all(lecture, &Push::Close(code));
        }
    }

    /// One round: counts, `viewers` messages, peaks, minutes watched and states.
    async fn tick(&self) {
        let snapshot: Vec<(Uuid, usize, LectureState, u128)> = {
            let mut rooms = lock(&self.rooms);
            let now = Instant::now();
            rooms
                .iter_mut()
                .map(|(id, room)| {
                    let elapsed = now.duration_since(room.counted_at).as_millis();
                    room.counted_at = now;
                    if room.state == LectureState::Live {
                        let sockets = u128::try_from(room.peers.len()).unwrap_or(0);
                        room.watch_ms += elapsed * sockets;
                    }
                    (*id, room.peers.len(), room.state, room.watch_ms)
                })
                .collect()
        };
        let ids: Vec<Uuid> = snapshot.iter().map(|(id, ..)| *id).collect();
        let states = match self.db.states(&ids).await {
            Ok(states) => Some(states),
            Err(error) => {
                tracing::warn!(error = %format!("{error:#}"), "live chat: reading states failed");
                None
            }
        };
        for (lecture, local, state, watch_ms) in snapshot {
            let total = match self
                .count(lecture, i64::try_from(local).unwrap_or(i64::MAX))
                .await
            {
                Ok(total) => total,
                Err(error) => {
                    tracing::warn!(error = %format!("{error:#}"), "live chat: counting failed");
                    continue;
                }
            };
            if local == 0 {
                let mut rooms = lock(&self.rooms);
                if rooms
                    .get(&lecture)
                    .is_some_and(|room| room.peers.is_empty())
                {
                    rooms.remove(&lecture);
                }
                continue;
            }
            let minutes = watch_ms / 60_000;
            if minutes > 0
                && self
                    .db
                    .add_watch_minutes(lecture, i64::try_from(minutes).unwrap_or(i64::MAX))
                    .await
                    .is_ok()
                && let Some(room) = lock(&self.rooms).get_mut(&lecture)
            {
                room.watch_ms = room.watch_ms.saturating_sub(minutes * 60_000);
            }
            let (send, raise) = match lock(&self.rooms).get_mut(&lecture) {
                Some(room) => {
                    let send = room.sent_viewers != Some(total);
                    room.sent_viewers = Some(total);
                    let raise = state == LectureState::Live && total > room.peak;
                    if raise {
                        room.peak = total;
                    }
                    (send, raise)
                }
                None => (false, false),
            };
            if raise && let Err(error) = self.db.raise_peak(lecture, total).await {
                tracing::warn!(error = %format!("{error:#}"), "live chat: peak not stored");
            }
            if send {
                self.push_all(lecture, &Push::Viewers(total));
            }
            match states.as_ref().map(|s| s.get(&lecture)) {
                Some(Some(state)) => self.set_state(lecture, *state),
                Some(None) => self.push_all(lecture, &Push::Close(4404)),
                None => {}
            }
        }
    }
}

/// Receives the bus and dispatches it until the hub is gone.
async fn listen(
    hub: Weak<HubInner>,
    client: redis::Client,
    channel: String,
    ready: oneshot::Sender<anyhow::Result<()>>,
    mut stop: watch::Receiver<()>,
) {
    let mut ready = Some(ready);
    let mut backoff = Duration::from_millis(200);
    loop {
        let subscribed = async {
            let mut pubsub = client.get_async_pubsub().await?;
            pubsub.subscribe(&channel).await?;
            anyhow::Ok(pubsub)
        }
        .await;
        let pubsub = match subscribed {
            Ok(pubsub) => pubsub,
            Err(error) => {
                if let Some(ready) = ready.take() {
                    let _ = ready.send(Err(error));
                    return;
                }
                tracing::warn!(error = %format!("{error:#}"), "live chat: resubscribing failed");
                tokio::select! {
                    () = tokio::time::sleep(backoff) => {}
                    _ = stop.changed() => return,
                }
                backoff = (backoff * 2).min(Duration::from_secs(10));
                continue;
            }
        };
        if let Some(ready) = ready.take() {
            let _ = ready.send(Ok(()));
        }
        backoff = Duration::from_millis(200);
        let mut messages = pubsub.into_on_message();
        loop {
            tokio::select! {
                message = messages.next() => {
                    let Some(message) = message else { break };
                    let Some(hub) = hub.upgrade() else { return };
                    match serde_json::from_slice::<BusEvent>(message.get_payload_bytes()) {
                        Ok(event) => hub.dispatch(event),
                        Err(error) => tracing::warn!(%error, "live chat: undecodable bus event"),
                    }
                }
                _ = stop.changed() => return,
            }
        }
        tracing::warn!("live chat: Redis subscription lost; resubscribing");
    }
}

/// Counts every `every` until the hub is gone; on shutdown closes every socket with 1001.
async fn tick_loop(hub: Weak<HubInner>, every: Duration, mut stop: watch::Receiver<()>) {
    let mut interval = tokio::time::interval(every);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let shutdown = platform::telemetry::shutdown_signal();
    tokio::pin!(shutdown);
    loop {
        tokio::select! {
            _ = interval.tick() => {
                let Some(hub) = hub.upgrade() else { return };
                hub.tick().await;
            }
            () = &mut shutdown => {
                if let Some(hub) = hub.upgrade() {
                    hub.close_all(1001);
                }
                return;
            }
            _ = stop.changed() => return,
        }
    }
}
