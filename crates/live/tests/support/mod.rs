//! Shared harness of the live tests: the router over a fresh database, a fake classroom, fake
//! providers, chat hubs over the shared Redis (a prefix per test) and real servers for sockets.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::{HeaderValue, Method, StatusCode};
use classroom::app::{ClassRef, ClassroomQueries};
use classroom::domain::MemberRole;
use futures::{SinkExt, StreamExt};
use live::app::{AuditEntry, LiveAudit};
use live::domain::LiveProviderKind;
use live::fake::FakeLiveProvider;
use live::provider::LiveProviders;
use live::providers::video::VideoChanges;
use live::{ChatHub, ChatSettings, LiveState, PgLive};
use platform::testing::{TestClient, TestDb, TestIssuer, TestResponse, test_db};
use serde_json::{Value, json};
use time::{Duration as Span, OffsetDateTime};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use uuid::Uuid;

pub const LIVE: &str = "/api/v1/live";
pub const ADMIN_ROLE: &str = "kubesec-admin";
pub const WEB_ORIGIN: &str = "http://localhost:3000";

/// Classes in memory: names and roles.
#[derive(Debug, Default)]
pub struct FakeClassroom {
    names: Mutex<HashMap<Uuid, String>>,
    roles: Mutex<HashMap<(Uuid, Uuid), MemberRole>>,
}

impl FakeClassroom {
    pub fn class(&self, name: &str) -> Uuid {
        let id = Uuid::now_v7();
        self.names.lock().unwrap().insert(id, name.to_owned());
        id
    }

    pub fn add(&self, class: Uuid, user: Uuid, role: MemberRole) {
        self.roles.lock().unwrap().insert((class, user), role);
    }

    pub fn remove(&self, class: Uuid, user: Uuid) {
        self.roles.lock().unwrap().remove(&(class, user));
    }
}

#[async_trait::async_trait]
impl ClassroomQueries for FakeClassroom {
    async fn role(&self, class: Uuid, user: Uuid) -> anyhow::Result<Option<MemberRole>> {
        Ok(self.roles.lock().unwrap().get(&(class, user)).copied())
    }

    async fn classes_of(&self, user: Uuid) -> anyhow::Result<Vec<ClassRef>> {
        let names = self.names.lock().unwrap();
        Ok(self
            .roles
            .lock()
            .unwrap()
            .iter()
            .filter(|((_, u), _)| *u == user)
            .map(|((class, _), role)| ClassRef {
                id: *class,
                name: names.get(class).cloned().unwrap_or_default(),
                role: *role,
            })
            .collect())
    }

    async fn class_names(&self, ids: &[Uuid]) -> anyhow::Result<Vec<(Uuid, String)>> {
        let names = self.names.lock().unwrap();
        Ok(ids
            .iter()
            .filter_map(|id| names.get(id).map(|n| (*id, n.clone())))
            .collect())
    }

    async fn students(&self, class: Uuid) -> anyhow::Result<Vec<Uuid>> {
        Ok(self
            .roles
            .lock()
            .unwrap()
            .iter()
            .filter(|((c, _), role)| *c == class && **role == MemberRole::Student)
            .map(|((_, user), _)| *user)
            .collect())
    }

    async fn teaches_lesson(&self, _: Uuid, _: Uuid, _: Uuid) -> anyhow::Result<bool> {
        Ok(false)
    }
}

/// The audit log in memory. It is written on the change's transaction, so an entry of a change
/// that was rolled back would show here: the tests look at both.
#[derive(Debug, Default)]
pub struct FakeAudit(pub Mutex<Vec<AuditEntry>>);

impl FakeAudit {
    /// The entries' actions with their actors and whether they were given up.
    pub fn actions(&self) -> Vec<(&'static str, Option<Uuid>, bool)> {
        let entries = self.0.lock().unwrap();
        entries
            .iter()
            .map(|e| (e.action, e.actor, e.failed))
            .collect()
    }
}

#[async_trait::async_trait]
impl LiveAudit for FakeAudit {
    async fn write(
        &self,
        _conn: &mut sqlx::PgConnection,
        entry: &AuditEntry,
    ) -> anyhow::Result<()> {
        self.0.lock().unwrap().push(entry.clone());
        Ok(())
    }
}

pub struct Ctx {
    pub db: TestDb,
    pub issuer: TestIssuer,
    pub client: TestClient,
    pub live: PgLive,
    pub audit: Arc<FakeAudit>,
    pub worker: VideoChanges,
    pub state: LiveState,
    pub youtube: Arc<FakeLiveProvider>,
    pub bbb: Arc<FakeLiveProvider>,
    pub classroom: Arc<FakeClassroom>,
    pub prefix: String,
    pub settings: ChatSettings,
    pub teacher: Uuid,
    pub learner: Uuid,
}

pub async fn setup() -> Ctx {
    let youtube = Arc::new(FakeLiveProvider::new(LiveProviderKind::Youtube));
    let bbb = Arc::new(FakeLiveProvider::new(LiveProviderKind::Bbb));
    let providers = LiveProviders::default()
        .with(LiveProviderKind::Youtube, youtube.clone())
        .with(LiveProviderKind::Bbb, bbb.clone());
    setup_with(providers, youtube, bbb, Duration::from_secs(60)).await
}

pub fn settings(prefix: &str, ticket_ttl: Duration) -> ChatSettings {
    ChatSettings::new(API_ORIGIN, vec![WEB_ORIGIN.to_owned()], prefix)
        .with_timings(Duration::from_millis(150), ticket_ttl)
        .with_public_web_url(WEB_ORIGIN)
}

/// Origin of the API in join links and socket tickets.
pub const API_ORIGIN: &str = "https://api.kubesec.test";

pub async fn setup_with(
    providers: LiveProviders,
    youtube: Arc<FakeLiveProvider>,
    bbb: Arc<FakeLiveProvider>,
    ticket_ttl: Duration,
) -> Ctx {
    let db = test_db(&[&accounts::MIGRATOR, &live::MIGRATOR]).await;
    let audit = Arc::new(FakeAudit::default());
    let worker = VideoChanges::new(db.pool.clone(), providers.clone(), audit.clone());
    let live = PgLive::new(db.pool.clone(), providers).with_audit(audit.clone());
    let classroom = Arc::new(FakeClassroom::default());
    let prefix = format!("t{}", Uuid::now_v7().simple());
    let settings = settings(&prefix, ticket_ttl);
    let issuer = TestIssuer::default();
    let state = instance(&db, &live, &classroom, &settings).await;
    let (router, _) = live::router().with_state(state.clone()).split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    Ctx {
        teacher: profile(&db, "[OʻQITUVCHI]").await,
        learner: profile(&db, "[TALABA]").await,
        db,
        issuer,
        client,
        live,
        audit,
        worker,
        state,
        youtube,
        bbb,
        classroom,
        prefix,
        settings,
    }
}

/// The routes' state of one core-api instance: its own chat hub over the shared Redis.
pub async fn instance(
    db: &TestDb,
    live: &PgLive,
    classroom: &Arc<FakeClassroom>,
    settings: &ChatSettings,
) -> LiveState {
    let redis_url = platform::testing::redis_url().await;
    let hub = ChatHub::new(
        redis::Client::open(redis_url).unwrap(),
        platform::testing::redis().await,
        live.clone(),
        settings.clone(),
    );
    LiveState::new(
        live.clone(),
        Arc::new(accounts::PgAccounts::new(db.pool.clone())),
        classroom.clone(),
        hub,
    )
}

pub async fn profile(db: &TestDb, name: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO accounts.profiles (id, display_name) VALUES ($1, $2)")
        .bind(id)
        .bind(name)
        .execute(&db.pool)
        .await
        .unwrap();
    id
}

pub fn in_days(days: i64) -> String {
    platform::time_fmt::rfc3339(OffsetDateTime::now_utc() + Span::days(days))
}

pub fn in_minutes(minutes: i64) -> String {
    platform::time_fmt::rfc3339(OffsetDateTime::now_utc() + Span::minutes(minutes))
}

pub fn draft(provider: &str) -> Value {
    json!({"title": " [JONLI DARS] ", "startsAt": in_days(2), "durationMin": 90, "provider": provider})
}

pub fn id_of(uri: &str) -> Uuid {
    uri.rsplit('/').next().unwrap().parse().unwrap()
}

impl Ctx {
    pub fn token(&self, user: Uuid, roles: &[&str]) -> String {
        self.issuer.token(user, roles)
    }

    pub async fn as_user(
        &self,
        user: Uuid,
        roles: &[&str],
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> TestResponse {
        let token = self.token(user, roles);
        self.client.json(method, uri, Some(&token), body).await
    }

    pub async fn teacher(&self, method: Method, uri: &str, body: Option<Value>) -> TestResponse {
        self.as_user(self.teacher, &["teacher"], method, uri, body)
            .await
    }

    pub async fn learner(&self, uri: &str) -> TestResponse {
        self.as_user(self.learner, &["student"], Method::GET, uri, None)
            .await
    }

    pub async fn anonymous(&self, method: Method, uri: &str) -> TestResponse {
        self.client.json(method, uri, None, None).await
    }

    /// Opens the link of a `/join` answer as a browser does (no token) and returns where it is
    /// sent (303).
    pub async fn open_room(&self, join: &Value) -> String {
        let link = join["url"].as_str().expect("a join link");
        let path = link.strip_prefix(API_ORIGIN).expect("a link to our API");
        let opened = self.client.get(path, None).await;
        assert_eq!(opened.status, StatusCode::SEE_OTHER, "{link}");
        assert_eq!(opened.headers["cache-control"], "no-store");
        assert_eq!(opened.headers["referrer-policy"], "no-referrer");
        opened.headers["location"].to_str().unwrap().to_owned()
    }

    /// Plans a lesson and returns its address.
    pub async fn planned(&self, provider: &str) -> String {
        self.planned_with(draft(provider)).await
    }

    pub async fn planned_with(&self, body: Value) -> String {
        let made = self.teacher(Method::POST, LIVE, Some(body)).await;
        assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
        format!("{LIVE}/{}", made.json["id"].as_str().unwrap())
    }

    /// Plans a lesson with these extra fields and puts it on air.
    pub async fn on_air(&self, extra: Value) -> String {
        let mut body = draft("youtube");
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        let uri = self.planned_with(body).await;
        let started = self.post(&format!("{uri}/start")).await;
        assert_eq!(started.status, StatusCode::OK, "{}", started.json);
        uri
    }

    pub async fn post(&self, uri: &str) -> TestResponse {
        self.teacher(Method::POST, uri, None).await
    }

    /// A chat ticket's socket path (`/api/v1/…?ticket=…`) for this token (`None`: signed out).
    pub async fn ticket(&self, uri: &str, token: Option<&str>) -> String {
        let made = self
            .client
            .json(Method::POST, &format!("{uri}/chat/ticket"), token, None)
            .await;
        assert_eq!(made.status, StatusCode::OK, "{}", made.json);
        let url = made.json["url"].as_str().unwrap();
        let path = url.strip_prefix("wss://api.kubesec.test").unwrap();
        path.to_owned()
    }
}

/// A core-api instance on a real port, stopped when dropped.
pub struct Server {
    pub addr: SocketAddr,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub async fn serve(state: LiveState, issuer: &TestIssuer) -> Server {
    let (router, _) = live::router().with_state(state).split_for_parts();
    let router = router.layer(platform::auth::layer(issuer.authenticator()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    Server { addr, task }
}

pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// A browser's chat socket.
pub struct Ws {
    socket: Socket,
    /// The count of the last `viewers` message, also when [`Ws::next_of`] skipped it: the hub
    /// sends a count only when it changes, so a skipped one does not come again.
    viewers: Option<i64>,
}

/// Opens a socket at `path` (from [`Ctx::ticket`]) with the web app's origin.
pub async fn connect(server: &Server, path: &str) -> Ws {
    connect_from(server, path, WEB_ORIGIN).await.unwrap()
}

pub async fn connect_from(
    server: &Server,
    path: &str,
    origin: &str,
) -> Result<Ws, tokio_tungstenite::tungstenite::Error> {
    let mut request = format!("ws://{}{path}", server.addr)
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("origin", HeaderValue::from_str(origin).unwrap());
    let (socket, _) = tokio_tungstenite::connect_async(request).await?;
    Ok(Ws {
        socket,
        viewers: None,
    })
}

const WAIT: Duration = Duration::from_secs(5);

impl Ws {
    pub async fn send(&mut self, message: Value) {
        self.socket
            .send(Message::Text(message.to_string().into()))
            .await
            .unwrap();
    }

    /// The next frame: a JSON message, or `{"closed": code}`.
    pub async fn next(&mut self) -> Value {
        loop {
            let frame = tokio::time::timeout(WAIT, self.socket.next())
                .await
                .expect("a frame in time");
            match frame {
                Some(Ok(Message::Text(text))) => {
                    let message: Value = serde_json::from_str(&text).unwrap();
                    if message["type"] == "viewers" {
                        self.viewers = message["count"].as_i64();
                    }
                    return message;
                }
                Some(Ok(Message::Close(frame))) => {
                    return json!({"closed": frame.map(|f| u16::from(f.code))});
                }
                Some(Ok(_)) => {}
                Some(Err(error)) => return json!({"closed": null, "error": error.to_string()}),
                None => return json!({"closed": null}),
            }
        }
    }

    /// The next message of this type, skipping others (`viewers` come at any time).
    pub async fn next_of(&mut self, kind: &str) -> Value {
        loop {
            let message = self.next().await;
            if message["type"] == kind {
                return message;
            }
            assert!(message.get("closed").is_none(), "closed: {message}");
        }
    }

    /// Waits until the last `viewers` message, seen or skipped, says `count`.
    pub async fn viewers(&mut self, count: i64) {
        while self.viewers != Some(count) {
            self.next_of("viewers").await;
        }
    }

    /// The close code, skipping messages before it.
    pub async fn closed(&mut self) -> Option<u16> {
        loop {
            let message = self.next().await;
            if let Some(code) = message.get("closed") {
                return code.as_u64().map(|c| u16::try_from(c).unwrap());
            }
        }
    }

    /// Whether a message of this type arrives within `wait` (others are skipped).
    pub async fn gets_within(&mut self, kind: &str, wait: Duration) -> bool {
        tokio::time::timeout(wait, async {
            loop {
                let frame = self.socket.next().await;
                match frame {
                    Some(Ok(Message::Text(text))) => {
                        let message: Value = serde_json::from_str(&text).unwrap();
                        if message["type"] == kind {
                            return true;
                        }
                    }
                    Some(Ok(_)) => {}
                    _ => return false,
                }
            }
        })
        .await
        .unwrap_or(false)
    }
}
