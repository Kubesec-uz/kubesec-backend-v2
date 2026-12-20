//! The terminal socket against the fake driver (step 13, W3): tickets, attach, bytes both ways,
//! control messages, idle, per-user limit across instances, ended sessions, the Origin check.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::{SinkExt as _, StreamExt as _};
use labs::app::LabSettings;
use labs::driver::{
    DriverError, EnvironmentDriver, EnvironmentHandle, EnvironmentStatus, ExecOutput, ExecRequest,
    PoolStatus, ProvisionRequest, Terminal, TerminalSize,
};
use labs::events::{LabEventKind, LabNudge};
use labs::fake::FakeDriver;
use labs::keys::RedisKeys;
use labs::template::EnvironmentKind;
use labs::terminal::{TerminalServerMessage, TicketClaims};
use platform::testing::{TestDb, test_db};
use terminal_gateway::{Gateway, Settings, router};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use uuid::Uuid;

const WEB_ORIGIN: &str = "http://localhost:3000";

/// Every caller is on the free plan (the ticket route does not ask).
struct Free;

#[async_trait::async_trait]
impl learning::app::Entitlements for Free {
    async fn plan(&self, _user: Uuid) -> anyhow::Result<platform::vocab::Plan> {
        Ok(platform::vocab::Plan::Free)
    }
}

/// The token's claim decides (the identity provider is not part of these tests).
struct FromToken;

#[async_trait::async_trait]
impl learning::app::ConfirmedEmail for FromToken {
    async fn confirmed(&self, user: &platform::auth::AuthUser) -> platform::error::ApiResult<bool> {
        Ok(user.email_verified)
    }
}

/// The lab routes' state over the test database and Redis.
async fn lab_state(
    config: labs::app::LabsConfig,
    pool: &sqlx::PgPool,
    prefix: &str,
) -> labs::LabsState {
    labs::LabsState::new(
        config,
        pool.clone(),
        labs::LabsRedis {
            connection: platform::testing::redis().await,
            client: redis::Client::open(platform::testing::redis_url().await).unwrap(),
            prefix: prefix.to_owned(),
        },
        labs::LabsPorts {
            catalog: std::sync::Arc::new(catalog::PgCatalog::new(pool.clone())),
            learning: std::sync::Arc::new(learning::PgLearning::new(pool.clone())),
            entitlements: std::sync::Arc::new(Free),
            email: std::sync::Arc::new(FromToken),
        },
        "kubesec-admin",
    )
}
const PROMPT: &[u8] = b"student@lab:~$ ";

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// The fake driver, with the terminal sizes it was sent recorded.
#[derive(Debug, Clone)]
struct Recording {
    fake: FakeDriver,
    sizes: Arc<Mutex<Vec<TerminalSize>>>,
}

#[async_trait]
impl EnvironmentDriver for Recording {
    fn name(&self) -> &'static str {
        self.fake.name()
    }
    fn kind(&self) -> EnvironmentKind {
        self.fake.kind()
    }
    async fn provision(&self, r: &ProvisionRequest) -> Result<EnvironmentHandle, DriverError> {
        self.fake.provision(r).await
    }
    async fn status(&self, env: &EnvironmentHandle) -> Result<EnvironmentStatus, DriverError> {
        self.fake.status(env).await
    }
    async fn exec_for_checker(
        &self,
        env: &EnvironmentHandle,
        r: &ExecRequest,
    ) -> Result<ExecOutput, DriverError> {
        self.fake.exec_for_checker(env, r).await
    }
    async fn attach_terminal(
        &self,
        env: &EnvironmentHandle,
        size: TerminalSize,
    ) -> Result<Terminal, DriverError> {
        let mut terminal = self.fake.attach_terminal(env, size).await?;
        let (resize, mut sizes) = mpsc::channel::<TerminalSize>(8);
        terminal.resize = resize;
        let seen = Arc::clone(&self.sizes);
        tokio::spawn(async move {
            while let Some(size) = sizes.recv().await {
                seen.lock().unwrap().push(size);
            }
        });
        Ok(terminal)
    }
    async fn destroy(&self, env: &EnvironmentHandle) -> Result<(), DriverError> {
        self.fake.destroy(env).await
    }
    async fn list(&self) -> Result<Vec<EnvironmentHandle>, DriverError> {
        self.fake.list().await
    }
    async fn pools(&self) -> Result<Vec<PoolStatus>, DriverError> {
        self.fake.pools().await
    }
}

struct Ctx {
    db: TestDb,
    prefix: String,
    sizes: Arc<Mutex<Vec<TerminalSize>>>,
    /// Addresses of the gateway instances (they share Postgres and Redis).
    addrs: Vec<std::net::SocketAddr>,
}

async fn setup(instances: usize, idle: Option<Duration>) -> Ctx {
    let db = test_db(&[&labs::MIGRATOR]).await;
    sqlx::query(
        "INSERT INTO labs.templates (id, version, status, kind, title, source, spec)
         VALUES ('logs-find-crash', 1, 'published', 'linux', 'Logs', 'id: x', '{}')",
    )
    .execute(&db.pool)
    .await
    .unwrap();
    let prefix = format!("t{}", Uuid::now_v7().simple());
    let sizes = Arc::new(Mutex::new(Vec::new()));
    let mut addrs = Vec::new();
    for _ in 0..instances {
        let recording = Recording {
            fake: FakeDriver::new(EnvironmentKind::Linux, 10),
            sizes: Arc::clone(&sizes),
        };
        let mut settings = Settings::new(
            &[WEB_ORIGIN.to_owned()],
            "https://kubesec.test",
            &prefix,
            LabSettings::conservative(),
        );
        settings.idle_override = idle;
        settings.idle_warning = Duration::from_secs(1);
        settings.heartbeat = Duration::from_millis(300);
        let gateway = Gateway::new(
            db.pool.clone(),
            platform::testing::redis().await,
            redis::Client::open(platform::testing::redis_url().await).unwrap(),
            vec![Arc::new(recording)],
            settings,
        );
        gateway.start(std::future::pending()).await.unwrap();
        let app = router(gateway, axum::Router::new());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        addrs.push(listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
    }
    Ctx {
        db,
        prefix,
        sizes,
        addrs,
    }
}

impl Ctx {
    async fn session(&self, user: Uuid) -> Uuid {
        let id = Uuid::now_v7();
        let handle = EnvironmentHandle {
            driver: "fake".to_owned(),
            environment_id: Uuid::now_v7(),
            pool: "fake-pool".to_owned(),
            data: serde_json::Value::Null,
        };
        sqlx::query(
            "INSERT INTO labs.sessions (id, user_id, template_id, template_version, purpose, kind,
                                        state, environment)
             VALUES ($1, $2, 'logs-find-crash', 1, 'playground', 'linux', 'ready', $3)",
        )
        .bind(id)
        .bind(user)
        .bind(serde_json::to_value(&handle).unwrap())
        .execute(&self.db.pool)
        .await
        .unwrap();
        id
    }

    async fn end(&self, session: Uuid) {
        sqlx::query("UPDATE labs.sessions SET state = 'stopped', ended_at = now(), end_reason = 'stopped' WHERE id = $1")
            .bind(session)
            .execute(&self.db.pool)
            .await
            .unwrap();
    }

    /// Stores claims as core-api does and returns the ticket.
    async fn ticket(&self, session: Uuid, user: Uuid, read_only: bool) -> String {
        let ticket = format!("{:032x}{:032x}", rand_u128(), rand_u128());
        let claims = TicketClaims {
            session_id: session,
            user_id: user,
            read_only,
            expires_at: time::OffsetDateTime::now_utc().unix_timestamp() + 60,
        };
        let _: () = redis::cmd("SET")
            .arg(RedisKeys::new(&self.prefix).terminal_ticket(&ticket))
            .arg(serde_json::to_string(&claims).unwrap())
            .arg("EX")
            .arg(60)
            .query_async(&mut platform::testing::redis().await)
            .await
            .unwrap();
        ticket
    }

    async fn connect(
        &self,
        instance: usize,
        session: Uuid,
        ticket: &str,
        origin: Option<&str>,
    ) -> Result<Socket, WsError> {
        let url = format!(
            "ws://{}/terminal/v1/sessions/{session}?ticket={ticket}",
            self.addrs[instance]
        );
        let mut request = url.into_client_request().unwrap();
        if let Some(origin) = origin {
            request
                .headers_mut()
                .insert("origin", origin.parse().unwrap());
        }
        tokio_tungstenite::connect_async(request)
            .await
            .map(|(socket, _)| socket)
    }

    /// Opens a terminal and reads `ready` and the prompt.
    async fn open(&self, instance: usize, session: Uuid, user: Uuid, read_only: bool) -> Socket {
        let ticket = self.ticket(session, user, read_only).await;
        let mut socket = self
            .connect(instance, session, &ticket, Some(WEB_ORIGIN))
            .await
            .unwrap();
        match server_message(&mut socket).await {
            TerminalServerMessage::Ready { read_only: ro, .. } => assert_eq!(ro, read_only),
            other => panic!("expected ready, got {other:?}"),
        }
        assert_eq!(read_bytes(&mut socket, PROMPT.len()).await, PROMPT);
        socket
    }
}

fn rand_u128() -> u128 {
    let a = Uuid::new_v4().as_u128();
    let b = Uuid::new_v4().as_u128();
    a ^ b.rotate_left(64)
}

async fn next(socket: &mut Socket) -> Message {
    tokio::time::timeout(Duration::from_secs(10), socket.next())
        .await
        .expect("a frame within 10 s")
        .expect("socket open")
        .expect("frame")
}

async fn server_message(socket: &mut Socket) -> TerminalServerMessage {
    loop {
        match next(socket).await {
            Message::Text(body) => return serde_json::from_str(body.as_str()).unwrap(),
            Message::Ping(_) | Message::Pong(_) => {}
            other => panic!("expected a text frame, got {other:?}"),
        }
    }
}

async fn read_bytes(socket: &mut Socket, at_least: usize) -> Vec<u8> {
    let mut got = Vec::new();
    while got.len() < at_least {
        match next(socket).await {
            Message::Binary(bytes) => got.extend_from_slice(&bytes),
            other => panic!("expected terminal bytes, got {other:?}"),
        }
    }
    got
}

/// The close code the server sent.
async fn close_code(socket: &mut Socket) -> u16 {
    loop {
        match next(socket).await {
            Message::Close(Some(frame)) => return u16::from(frame.code),
            Message::Close(None) => panic!("closed without a code"),
            _ => {}
        }
    }
}

/// Text frames before the close, and the close code.
async fn closing_then_code(socket: &mut Socket) -> (Vec<TerminalServerMessage>, u16) {
    let mut texts = Vec::new();
    loop {
        match next(socket).await {
            Message::Text(body) => texts.push(serde_json::from_str(body.as_str()).unwrap()),
            Message::Close(Some(frame)) => return (texts, u16::from(frame.code)),
            Message::Close(None) => panic!("closed without a code"),
            _ => {}
        }
    }
}

async fn still_open(socket: &mut Socket) {
    socket
        .send(Message::Text(r#"{"type":"ping"}"#.into()))
        .await
        .unwrap();
    assert_eq!(server_message(socket).await, TerminalServerMessage::Pong);
}

#[tokio::test]
async fn keystrokes_come_back_from_the_shell_and_ping_gets_pong() {
    let ctx = setup(1, None).await;
    let user = Uuid::now_v7();
    let session = ctx.session(user).await;
    let mut socket = ctx.open(0, session, user, false).await;

    socket
        .send(Message::Binary(b"echo salom\n".to_vec().into()))
        .await
        .unwrap();
    assert_eq!(read_bytes(&mut socket, 11).await, b"echo salom\n");
    still_open(&mut socket).await;

    let metrics = reqwest_metrics(ctx.addrs[0]).await;
    assert!(metrics.contains("kubesec_lab_terminals 1"), "{metrics}");
    socket.close(None).await.unwrap();
}

#[tokio::test]
async fn an_administrator_watches_without_typing() {
    let ctx = setup(1, None).await;
    let session = ctx.session(Uuid::now_v7()).await;
    let admin = Uuid::now_v7();
    let mut socket = ctx.open(0, session, admin, true).await;
    socket
        .send(Message::Binary(b"rm -rf /\n".to_vec().into()))
        .await
        .unwrap();
    still_open(&mut socket).await;
    let quiet = tokio::time::timeout(Duration::from_millis(300), socket.next()).await;
    assert!(quiet.is_err(), "input is dropped: {quiet:?}");
}

#[tokio::test]
async fn resize_reaches_the_driver_and_bad_sizes_do_not() {
    let ctx = setup(1, None).await;
    let user = Uuid::now_v7();
    let session = ctx.session(user).await;
    let mut socket = ctx.open(0, session, user, false).await;
    for body in [
        r#"{"type":"resize","cols":120,"rows":40}"#,
        r#"{"type":"resize","cols":5,"rows":40}"#,
        r#"{"type":"resize","cols":120,"rows":900}"#,
        r#"{"type":"nonsense"}"#,
        r#"{"type":"resize","cols":200,"rows":50}"#,
    ] {
        socket.send(Message::Text(body.into())).await.unwrap();
    }
    still_open(&mut socket).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        *ctx.sizes.lock().unwrap(),
        [
            TerminalSize {
                cols: 120,
                rows: 40
            },
            TerminalSize {
                cols: 200,
                rows: 50
            }
        ]
    );
}

#[tokio::test]
async fn an_idle_terminal_is_warned_then_closed_with_4408() {
    let ctx = setup(1, Some(Duration::from_secs(2))).await;
    let user = Uuid::now_v7();
    let session = ctx.session(user).await;
    let mut socket = ctx.open(0, session, user, false).await;
    // Pings keep the connection but are not input.
    still_open(&mut socket).await;
    let started = std::time::Instant::now();
    let (texts, code) = closing_then_code(&mut socket).await;
    assert_eq!(
        texts,
        [TerminalServerMessage::Closing {
            reason: "idle".to_owned(),
            in_seconds: 1
        }]
    );
    assert_eq!(code, 4408);
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[tokio::test]
async fn input_postpones_the_idle_close() {
    let ctx = setup(1, Some(Duration::from_secs(2))).await;
    let user = Uuid::now_v7();
    let session = ctx.session(user).await;
    let mut socket = ctx.open(0, session, user, false).await;
    for _ in 0..3 {
        tokio::time::sleep(Duration::from_millis(800)).await;
        socket
            .send(Message::Binary(b"x".to_vec().into()))
            .await
            .unwrap();
        assert_eq!(read_bytes(&mut socket, 1).await, b"x");
    }
    still_open(&mut socket).await;
}

#[tokio::test]
async fn a_used_or_unknown_ticket_closes_with_4401() {
    let ctx = setup(1, None).await;
    let user = Uuid::now_v7();
    let session = ctx.session(user).await;
    let ticket = ctx.ticket(session, user, false).await;
    let mut first = ctx
        .connect(0, session, &ticket, Some(WEB_ORIGIN))
        .await
        .unwrap();
    assert!(matches!(
        server_message(&mut first).await,
        TerminalServerMessage::Ready { .. }
    ));
    let mut again = ctx
        .connect(0, session, &ticket, Some(WEB_ORIGIN))
        .await
        .unwrap();
    assert_eq!(close_code(&mut again).await, 4401);
    let mut made_up = ctx
        .connect(0, session, &"ab".repeat(32), Some(WEB_ORIGIN))
        .await
        .unwrap();
    assert_eq!(close_code(&mut made_up).await, 4401);
    let mut none = ctx.connect(0, session, "", Some(WEB_ORIGIN)).await.unwrap();
    assert_eq!(close_code(&mut none).await, 4401);
}

#[tokio::test]
async fn a_ticket_of_another_session_closes_with_4403() {
    let ctx = setup(1, None).await;
    let user = Uuid::now_v7();
    let mine = ctx.session(user).await;
    let other = ctx.session(Uuid::now_v7()).await;
    let ticket = ctx.ticket(mine, user, false).await;
    let mut socket = ctx
        .connect(0, other, &ticket, Some(WEB_ORIGIN))
        .await
        .unwrap();
    assert_eq!(close_code(&mut socket).await, 4403);
    let mut reused = ctx
        .connect(0, mine, &ticket, Some(WEB_ORIGIN))
        .await
        .unwrap();
    assert_eq!(
        close_code(&mut reused).await,
        4401,
        "taken by the first try"
    );
}

#[tokio::test]
async fn an_ended_session_closes_its_terminals_with_4410() {
    let ctx = setup(1, None).await;
    let user = Uuid::now_v7();
    let session = ctx.session(user).await;
    let mut socket = ctx.open(0, session, user, false).await;

    ctx.end(session).await;
    let nudge = LabNudge {
        kind: LabEventKind::Ended,
        session_id: session,
        check_run_id: None,
        minutes_left: None,
    };
    labs::events::publish(
        &mut platform::testing::redis().await,
        &RedisKeys::new(&ctx.prefix),
        &nudge,
    )
    .await
    .unwrap();
    let (texts, code) = closing_then_code(&mut socket).await;
    assert_eq!(
        texts,
        [TerminalServerMessage::Closing {
            reason: "session_ended".to_owned(),
            in_seconds: 0
        }]
    );
    assert_eq!(code, 4410);

    let ticket = ctx.ticket(session, user, false).await;
    let mut late = ctx
        .connect(0, session, &ticket, Some(WEB_ORIGIN))
        .await
        .unwrap();
    assert_eq!(close_code(&mut late).await, 4410);

    let missing = Uuid::now_v7();
    let ticket = ctx.ticket(missing, user, false).await;
    let mut socket = ctx
        .connect(0, missing, &ticket, Some(WEB_ORIGIN))
        .await
        .unwrap();
    assert_eq!(close_code(&mut socket).await, 4404);
}

#[tokio::test]
async fn an_ended_session_without_a_nudge_closes_at_the_next_heartbeat() {
    let ctx = setup(1, None).await;
    let user = Uuid::now_v7();
    let session = ctx.session(user).await;
    let mut socket = ctx.open(0, session, user, false).await;
    ctx.end(session).await;
    let (_, code) = closing_then_code(&mut socket).await;
    assert_eq!(code, 4410);
}

#[tokio::test]
async fn beyond_the_limit_the_oldest_terminal_closes_with_4409_on_any_instance() {
    let ctx = setup(2, None).await;
    let user = Uuid::now_v7();
    let session = ctx.session(user).await;
    let other = ctx.session(user).await;
    // The default limit is 2 terminals per user (D-126).
    let mut first = ctx.open(0, session, user, false).await;
    let mut second = ctx.open(1, session, user, false).await;
    still_open(&mut first).await;
    let mut third = ctx.open(1, other, user, false).await;
    assert_eq!(
        close_code(&mut first).await,
        4409,
        "the oldest, on the other instance"
    );
    still_open(&mut second).await;
    still_open(&mut third).await;

    // Another user's terminals do not count.
    let stranger = Uuid::now_v7();
    let theirs = ctx.session(stranger).await;
    let mut fourth = ctx.open(0, theirs, stranger, false).await;
    still_open(&mut second).await;
    still_open(&mut fourth).await;

    // An administrator's setting applies to the next terminal.
    sqlx::query("UPDATE labs.settings SET terminals_per_user = 1")
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    let mut fifth = ctx.open(0, session, user, false).await;
    assert_eq!(close_code(&mut second).await, 4409);
    assert_eq!(close_code(&mut third).await, 4409);
    still_open(&mut fifth).await;
}

#[tokio::test]
async fn a_foreign_or_missing_origin_is_refused_before_the_upgrade() {
    let ctx = setup(1, None).await;
    let user = Uuid::now_v7();
    let session = ctx.session(user).await;
    for origin in [Some("https://evil.example"), Some("null"), None] {
        let ticket = ctx.ticket(session, user, false).await;
        match ctx.connect(0, session, &ticket, origin).await {
            Err(WsError::Http(response)) => assert_eq!(response.status(), 403, "{origin:?}"),
            other => panic!("{origin:?}: expected 403, got {:?}", other.map(|_| ())),
        }
        // The ticket was not taken: the right origin may still use it.
        let mut socket = ctx
            .connect(0, session, &ticket, Some(WEB_ORIGIN))
            .await
            .unwrap();
        assert!(matches!(
            server_message(&mut socket).await,
            TerminalServerMessage::Ready { .. }
        ));
        socket.close(Some(close_frame())).await.unwrap();
    }
}

fn close_frame() -> tokio_tungstenite::tungstenite::protocol::CloseFrame {
    tokio_tungstenite::tungstenite::protocol::CloseFrame {
        code: CloseCode::Normal,
        reason: "".into(),
    }
}

/// `GET /metrics` with a bare HTTP/1.1 request.
async fn reqwest_metrics(addr: std::net::SocketAddr) -> String {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /metrics HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut body = String::new();
    stream.read_to_string(&mut body).await.unwrap();
    body
}

#[tokio::test]
async fn a_ticket_from_the_route_opens_the_terminal_once() {
    let ctx = setup(1, None).await;
    let config = labs::app::LabsConfig {
        terminal_public_url: format!("ws://{}", ctx.addrs[0]),
        ..labs::app::LabsConfig::default()
    };
    let state = lab_state(config, &ctx.db.pool, &ctx.prefix)
        .await
        .with_terminal(labs::TerminalTickets::new(
            ctx.db.pool.clone(),
            platform::testing::redis().await,
            &ctx.prefix,
        ));
    let issuer = platform::testing::TestIssuer::default();
    let (routes, _) = labs::router().with_state(state).split_for_parts();
    let api = platform::testing::TestClient::new(
        routes.layer(platform::auth::layer(issuer.authenticator())),
    );
    let user = Uuid::now_v7();
    let session = ctx.session(user).await;
    let token = issuer.token(user, &["student"]);
    let answer = api
        .json(
            axum::http::Method::POST,
            &format!("/api/v1/labs/sessions/{session}/terminal"),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(answer.status, 200, "{:?}", answer.json);
    let url = answer.json["url"].as_str().unwrap().to_owned();

    let open = |url: String| async move {
        let mut request = url.into_client_request().unwrap();
        request
            .headers_mut()
            .insert("origin", WEB_ORIGIN.parse().unwrap());
        tokio_tungstenite::connect_async(request).await.unwrap().0
    };
    let mut socket = open(url.clone()).await;
    assert_eq!(
        server_message(&mut socket).await,
        TerminalServerMessage::Ready {
            idle_timeout_seconds: 900,
            read_only: false
        }
    );
    assert_eq!(read_bytes(&mut socket, PROMPT.len()).await, PROMPT);
    let mut replay = open(url).await;
    assert_eq!(close_code(&mut replay).await, 4401, "single use");
    still_open(&mut socket).await;
}
