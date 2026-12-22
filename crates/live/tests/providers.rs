//! The YouTube and BigBlueButton adapters against a local mock server that serves the fixtures in
//! `tests/fixtures` (built from the providers' documentation, see its README), and the
//! BigBlueButton recording-ready callback.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use aws_lc_rs::digest;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use live::domain::{LiveAccess, LiveProviderKind};
use live::provider::{
    JoinKind, LiveProvider, LiveProviderError, LiveProviders, Participant, SessionRequest,
    SessionStatus,
};
use live::providers::bbb::{BbbConfig, BbbProvider, ChecksumAlgorithm};
use live::providers::youtube::{
    GoogleEndpoints, YoutubeAccount, YoutubeConfig, YoutubeProvider, youtube,
};
use live::{LiveState, PgLive};
use platform::sealer::LocalSealer;
use platform::testing::{TestClient, TestDb, test_db};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

// ---------------------------------------------------------------------------------------------
// The mock server
// ---------------------------------------------------------------------------------------------

/// One request that reached the mock.
#[derive(Debug, Clone)]
struct Seen {
    key: String,
    query: String,
    headers: HeaderMap,
    body: String,
}

fn pairs(encoded: &str) -> Vec<(String, String)> {
    serde_urlencoded::from_str(encoded).unwrap()
}

fn find(pairs: &[(String, String)], name: &str) -> Option<String> {
    pairs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.clone())
}

impl Seen {
    fn param(&self, name: &str) -> Option<String> {
        find(&pairs(&self.query), name)
    }

    fn form(&self, name: &str) -> Option<String> {
        find(&pairs(&self.body), name)
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }

    fn bearer(&self) -> Option<&str> {
        self.headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
    }
}

type Answer = (u16, &'static str, String);

/// A local HTTP server that answers from fixtures and remembers what it was asked. It runs on
/// the test's runtime and stops with the test.
#[derive(Clone, Default)]
struct Mock {
    seen: Arc<Mutex<Vec<Seen>>>,
    answers: Arc<Mutex<HashMap<String, VecDeque<Answer>>>>,
}

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap_or_else(|e| panic!("fixture {name}: {e}"))
}

impl Mock {
    async fn start() -> (Self, String) {
        let mock = Self::default();
        let app = axum::Router::new()
            .fallback(answer)
            .with_state(mock.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        (mock, format!("http://{address}"))
    }

    /// Queues an answer for `key` (`"METHOD /path"`). Queued answers are used once each, in
    /// order; the last one stays.
    fn on(&self, key: &str, status: u16, file: &str) {
        let content_type = if file.ends_with(".xml") {
            "text/xml"
        } else {
            "application/json"
        };
        self.push(key, (status, content_type, fixture(file)));
    }

    fn on_empty(&self, key: &str, status: u16) {
        self.push(key, (status, "text/plain", String::new()));
    }

    fn push(&self, key: &str, answer: Answer) {
        self.answers
            .lock()
            .unwrap()
            .entry(key.to_owned())
            .or_default()
            .push_back(answer);
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    fn keys(&self) -> Vec<String> {
        self.seen().into_iter().map(|s| s.key).collect()
    }

    fn calls(&self, key: &str) -> Vec<Seen> {
        self.seen().into_iter().filter(|s| s.key == key).collect()
    }

    fn forget(&self) {
        self.seen.lock().unwrap().clear();
        self.answers.lock().unwrap().clear();
    }
}

async fn answer(State(mock): State<Mock>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let body = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    let key = format!("{} {}", parts.method, parts.uri.path());
    mock.seen.lock().unwrap().push(Seen {
        key: key.clone(),
        query: parts.uri.query().unwrap_or("").to_owned(),
        headers: parts.headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    });
    let next = {
        let mut answers = mock.answers.lock().unwrap();
        match answers.get_mut(&key) {
            Some(queue) if queue.len() > 1 => queue.pop_front(),
            Some(queue) => queue.front().cloned(),
            None => None,
        }
    };
    match next {
        Some((status, content_type, body)) => (
            StatusCode::from_u16(status).unwrap(),
            [(header::CONTENT_TYPE, content_type)],
            body,
        )
            .into_response(),
        None => (StatusCode::IM_A_TEAPOT, format!("no answer for {key}")).into_response(),
    }
}

fn request(lecture: Uuid, access: LiveAccess, record: bool) -> SessionRequest {
    SessionRequest {
        lecture,
        title: "Kubernetes RBAC amaliyoti".to_owned(),
        starts_at: OffsetDateTime::now_utc() + Duration::days(2),
        duration_min: 90,
        description: Some("Rollar va bog'lanishlar".to_owned()),
        access,
        record,
    }
}

// ---------------------------------------------------------------------------------------------
// YouTube
// ---------------------------------------------------------------------------------------------

const API: &str = "/youtube/v3";

struct Yt {
    db: TestDb,
    mock: Mock,
    provider: YoutubeProvider,
    account: YoutubeAccount,
}

async fn yt() -> Yt {
    let db = test_db(&[&accounts::MIGRATOR, &live::MIGRATOR]).await;
    let (mock, base) = Mock::start().await;
    let config = YoutubeConfig {
        client_id: "fake-client-id.apps.example.invalid".to_owned(),
        client_secret: SecretString::from("fake-client-secret".to_owned()),
        redirect_uri: "http://localhost:8000/api/v1/youtube/oauth/callback".to_owned(),
        return_to: "http://localhost:3001/live".to_owned(),
        endpoints: GoogleEndpoints {
            authorize: format!("{base}/o/oauth2/v2/auth"),
            token: format!("{base}/token"),
            revoke: format!("{base}/revoke"),
            api: format!("{base}{API}"),
        },
    };
    let sealer = Arc::new(LocalSealer::new(&[42; 32]).unwrap());
    let prefix = format!("test-{}", Uuid::now_v7().simple());
    let (provider, account) = youtube(
        config,
        db.pool.clone(),
        sealer,
        platform::testing::redis().await,
        &prefix,
    )
    .unwrap();
    Yt {
        db,
        mock,
        provider,
        account,
    }
}

/// A connected channel: the code exchange and the channel read, then a clean log.
async fn connected() -> Yt {
    let yt = yt().await;
    yt.mock
        .on("POST /token", 200, "youtube/token-exchange.json");
    yt.mock.on(
        &format!("GET {API}/channels"),
        200,
        "youtube/channels-mine.json",
    );
    let admin = Uuid::now_v7();
    let address = yt.account.authorize_url(admin).await.unwrap();
    let (_, query) = address.split_once('?').unwrap();
    let state = find(&pairs(query), "state").unwrap();
    let started = yt.account.take_state(&state).await.unwrap();
    let authorization = yt.account.authorize("fake-code", &started).await.unwrap();
    let mut conn = yt.db.pool.acquire().await.unwrap();
    yt.account
        .store(&mut conn, admin, &authorization)
        .await
        .unwrap();
    yt.mock.forget();
    yt.mock.on("POST /token", 200, "youtube/token-refresh.json");
    yt
}

/// Scripts the answers of a successful `create`.
fn script_create(mock: &Mock) {
    mock.on(
        &format!("POST {API}/liveBroadcasts"),
        200,
        "youtube/broadcast-insert.json",
    );
    mock.on(
        &format!("POST {API}/liveStreams"),
        200,
        "youtube/stream-insert.json",
    );
    mock.on(
        &format!("POST {API}/liveBroadcasts/bind"),
        200,
        "youtube/broadcast-bind.json",
    );
}

#[tokio::test]
async fn youtube_create_makes_a_bound_broadcast_and_seals_the_stream_key() {
    let yt = connected().await;
    script_create(&yt.mock);
    let lecture = Uuid::now_v7();
    let session = yt
        .provider
        .create(&request(lecture, LiveAccess::Class, true))
        .await
        .unwrap();
    assert_eq!(session, "fakeBroadcast01");
    assert_eq!(
        yt.mock.keys(),
        [
            "POST /token",
            "POST /youtube/v3/liveBroadcasts",
            "POST /youtube/v3/liveStreams",
            "POST /youtube/v3/liveBroadcasts/bind",
        ]
    );

    // The access token comes from the sealed refresh token.
    let token = &yt.mock.calls("POST /token")[0];
    assert_eq!(token.form("grant_type").as_deref(), Some("refresh_token"));
    assert_eq!(
        token.form("refresh_token").as_deref(),
        Some("fake-refresh-token-from-code")
    );
    assert_eq!(
        token.form("client_id").as_deref(),
        Some("fake-client-id.apps.example.invalid")
    );
    assert_eq!(
        token.form("client_secret").as_deref(),
        Some("fake-client-secret")
    );

    let insert = &yt.mock.calls("POST /youtube/v3/liveBroadcasts")[0];
    assert_eq!(insert.bearer(), Some("Bearer fake-access-token-1"));
    assert_eq!(
        insert.param("part").as_deref(),
        Some("id,snippet,status,contentDetails")
    );
    let body = insert.json();
    assert_eq!(body["status"]["privacyStatus"], "unlisted");
    assert_eq!(body["status"]["selfDeclaredMadeForKids"], false);
    assert_eq!(body["snippet"]["title"], "Kubernetes RBAC amaliyoti");
    assert_eq!(
        body["contentDetails"]["monitorStream"]["enableMonitorStream"],
        false
    );
    assert_eq!(body["contentDetails"]["recordFromStart"], true);
    assert_eq!(body["contentDetails"]["enableEmbed"], true);

    let stream = yt.mock.calls("POST /youtube/v3/liveStreams")[0].json();
    assert_eq!(stream["cdn"]["ingestionType"], "rtmp");
    assert_eq!(stream["contentDetails"]["isReusable"], false);
    let bind = &yt.mock.calls("POST /youtube/v3/liveBroadcasts/bind")[0];
    assert_eq!(bind.param("id").as_deref(), Some("fakeBroadcast01"));
    assert_eq!(bind.param("streamId").as_deref(), Some("fakeStream01"));

    // The key is stored sealed and opens again for the teacher.
    let sealed: String =
        sqlx::query_scalar("SELECT stream_key_sealed FROM live.stream_keys WHERE lecture_id = $1")
            .bind(lecture)
            .fetch_one(&yt.db.pool)
            .await
            .unwrap();
    assert!(sealed.starts_with("local:v1:"));
    assert!(!sealed.contains("fake-stream-key-0001"));
    let ingest = yt.provider.ingest(&session).await.unwrap().unwrap();
    assert_eq!(ingest.stream_key.expose_secret(), "fake-stream-key-0001");
    assert_eq!(
        ingest.server_url,
        "rtmps://ingest.example.invalid:443/live2"
    );
    assert_eq!(
        ingest.backup_server_url.as_deref(),
        Some("rtmps://backup.ingest.example.invalid:443/live2?backup=1")
    );
    assert!(!format!("{ingest:?}").contains("fake-stream-key"));

    // Asked again for the same lesson: the same broadcast, nothing new at YouTube.
    let calls = yt.mock.seen().len();
    let again = yt
        .provider
        .create(&request(lecture, LiveAccess::Class, true))
        .await
        .unwrap();
    assert_eq!(again, session);
    assert_eq!(yt.mock.seen().len(), calls);
}

#[tokio::test]
async fn youtube_refresh_token_is_stored_sealed() {
    let yt = connected().await;
    let sealed: String = sqlx::query_scalar(
        "SELECT refresh_token_sealed FROM live.provider_accounts WHERE provider = 'youtube'",
    )
    .fetch_one(&yt.db.pool)
    .await
    .unwrap();
    assert!(sealed.starts_with("local:v1:"));
    assert!(!sealed.contains("fake-refresh-token"));
    let channel = yt.account.channel().await.unwrap().unwrap();
    assert_eq!(channel.channel_id, "UCfakeChannel0001");
    assert_eq!(channel.channel_title, "KubeSec fake channel");
}

#[tokio::test]
async fn youtube_update_maps_access_to_privacy() {
    let yt = connected().await;
    yt.mock.on(
        "PUT /youtube/v3/liveBroadcasts",
        200,
        "youtube/broadcast-bind.json",
    );
    yt.provider
        .update(
            "fakeBroadcast01",
            &request(Uuid::now_v7(), LiveAccess::Public, false),
        )
        .await
        .unwrap();
    yt.provider
        .update(
            "fakeBroadcast01",
            &request(Uuid::now_v7(), LiveAccess::SignedIn, true),
        )
        .await
        .unwrap();
    let puts = yt.mock.calls("PUT /youtube/v3/liveBroadcasts");
    let public = puts[0].json();
    assert_eq!(public["id"], "fakeBroadcast01");
    assert_eq!(public["status"]["privacyStatus"], "public");
    assert_eq!(public["contentDetails"]["recordFromStart"], false);
    assert!(public["snippet"]["scheduledStartTime"].is_string());
    assert_eq!(puts[1].json()["status"]["privacyStatus"], "unlisted");
}

#[tokio::test]
async fn youtube_access_token_is_reused_and_renewed_after_a_401() {
    let yt = connected().await;
    let list = format!("GET {API}/liveBroadcasts");
    yt.mock.on(&list, 200, "youtube/broadcasts-ready.json");
    assert_eq!(
        yt.provider.status("fakeBroadcast01").await.unwrap(),
        SessionStatus::Created
    );
    assert_eq!(
        yt.provider.status("fakeBroadcast01").await.unwrap(),
        SessionStatus::Created
    );
    assert_eq!(yt.mock.calls("POST /token").len(), 1);

    yt.mock.forget();
    yt.mock.on("POST /token", 200, "youtube/token-refresh.json");
    yt.mock.on_empty(&list, 401);
    yt.mock.on(&list, 200, "youtube/broadcasts-live.json");
    assert_eq!(
        yt.provider.status("fakeBroadcast01").await.unwrap(),
        SessionStatus::Live
    );
    assert_eq!(yt.mock.calls("POST /token").len(), 1);
    assert_eq!(yt.mock.calls(&list).len(), 2);
}

#[tokio::test]
async fn youtube_without_a_working_authorization_is_refused() {
    let yt = yt().await;
    let error = yt.provider.status("fakeBroadcast01").await.unwrap_err();
    assert!(
        matches!(&error, LiveProviderError::Rejected(m) if m.contains("no YouTube channel")),
        "{error:?}"
    );

    let yt = connected().await;
    yt.mock.forget();
    yt.mock
        .on("POST /token", 400, "youtube/token-invalid-grant.json");
    let error = yt.provider.status("fakeBroadcast01").await.unwrap_err();
    assert!(
        matches!(&error, LiveProviderError::Rejected(m) if m.contains("invalid_grant") && m.contains("connect the channel again")),
        "{error:?}"
    );
}

#[tokio::test]
async fn youtube_goes_on_air_only_with_an_active_stream() {
    let yt = connected().await;
    yt.mock.on(
        &format!("GET {API}/liveBroadcasts"),
        200,
        "youtube/broadcasts-ready.json",
    );
    yt.mock.on(
        &format!("GET {API}/liveStreams"),
        200,
        "youtube/streams-inactive.json",
    );
    yt.mock.on(
        &format!("GET {API}/liveStreams"),
        200,
        "youtube/streams-active.json",
    );
    yt.mock.on(
        &format!("POST {API}/liveBroadcasts/transition"),
        200,
        "youtube/broadcast-transition-live.json",
    );
    let error = yt.provider.start("fakeBroadcast01").await.unwrap_err();
    assert!(
        matches!(&error, LiveProviderError::Rejected(m) if m.contains("OBS")),
        "{error:?}"
    );
    assert!(
        yt.mock
            .calls("POST /youtube/v3/liveBroadcasts/transition")
            .is_empty()
    );

    yt.provider.start("fakeBroadcast01").await.unwrap();
    let streams = yt.mock.calls("GET /youtube/v3/liveStreams");
    assert_eq!(streams[0].param("id").as_deref(), Some("fakeStream01"));
    let transition = &yt.mock.calls("POST /youtube/v3/liveBroadcasts/transition")[0];
    assert_eq!(transition.param("id").as_deref(), Some("fakeBroadcast01"));
    assert_eq!(transition.param("broadcastStatus").as_deref(), Some("live"));

    // Already on air: nothing more to do.
    yt.mock.forget();
    yt.mock.on("POST /token", 200, "youtube/token-refresh.json");
    yt.mock.on(
        &format!("GET {API}/liveBroadcasts"),
        200,
        "youtube/broadcasts-live.json",
    );
    yt.provider.start("fakeBroadcast01").await.unwrap();
    assert_eq!(yt.mock.keys(), ["GET /youtube/v3/liveBroadcasts"]);
}

#[tokio::test]
async fn youtube_end_completes_an_aired_broadcast_and_deletes_one_that_never_aired() {
    let yt = connected().await;
    yt.mock.on(
        &format!("GET {API}/liveBroadcasts"),
        200,
        "youtube/broadcasts-live.json",
    );
    yt.mock.on(
        &format!("POST {API}/liveBroadcasts/transition"),
        200,
        "youtube/broadcast-transition-complete.json",
    );
    yt.provider.end("fakeBroadcast01").await.unwrap();
    let transition = &yt.mock.calls("POST /youtube/v3/liveBroadcasts/transition")[0];
    assert_eq!(
        transition.param("broadcastStatus").as_deref(),
        Some("complete")
    );

    // A cancelled lesson: its scheduled broadcast and its stream go away.
    let yt = connected().await;
    script_create(&yt.mock);
    let session = yt
        .provider
        .create(&request(Uuid::now_v7(), LiveAccess::Public, true))
        .await
        .unwrap();
    yt.mock.on(
        &format!("GET {API}/liveBroadcasts"),
        200,
        "youtube/broadcasts-ready.json",
    );
    yt.mock
        .on_empty(&format!("DELETE {API}/liveBroadcasts"), 204);
    yt.mock.on_empty(&format!("DELETE {API}/liveStreams"), 204);
    yt.provider.end(&session).await.unwrap();
    assert_eq!(
        yt.mock.calls("DELETE /youtube/v3/liveBroadcasts")[0]
            .param("id")
            .as_deref(),
        Some("fakeBroadcast01")
    );
    assert_eq!(
        yt.mock.calls("DELETE /youtube/v3/liveStreams")[0]
            .param("id")
            .as_deref(),
        Some("fakeStream01")
    );
}

#[tokio::test]
async fn youtube_status_recording_and_join() {
    let yt = connected().await;
    let list = format!("GET {API}/liveBroadcasts");
    yt.mock.on(&list, 200, "youtube/broadcasts-live.json");
    yt.mock.on(&list, 200, "youtube/broadcasts-live.json");
    yt.mock.on(&list, 200, "youtube/broadcasts-complete.json");
    assert_eq!(
        yt.provider.status("fakeBroadcast01").await.unwrap(),
        SessionStatus::Live
    );
    assert_eq!(
        yt.provider.recording("fakeBroadcast01").await.unwrap(),
        None
    );
    assert_eq!(
        yt.provider.status("fakeBroadcast01").await.unwrap(),
        SessionStatus::Ended
    );
    assert_eq!(
        yt.provider
            .recording("fakeBroadcast01")
            .await
            .unwrap()
            .as_deref(),
        Some("https://www.youtube.com/embed/fakeBroadcast01")
    );
    assert_eq!(
        yt.mock.calls(&list)[0].param("id").as_deref(),
        Some("fakeBroadcast01")
    );

    yt.mock.forget();
    yt.mock.on(&list, 200, "youtube/broadcasts-none.json");
    assert!(matches!(
        yt.provider.status("fakeBroadcast01").await,
        Err(LiveProviderError::NotFound)
    ));

    // Joining is the embedded player; it costs no call.
    yt.mock.forget();
    let participant = Participant {
        user: Uuid::now_v7(),
        name: "Talaba".to_owned(),
        host: false,
    };
    let join = yt
        .provider
        .join("fakeBroadcast01", &participant)
        .await
        .unwrap();
    assert_eq!(join.kind, JoinKind::Embed);
    assert_eq!(join.url, "https://www.youtube.com/embed/fakeBroadcast01");
    assert!(yt.mock.seen().is_empty());
    assert!(matches!(
        yt.provider.join("x/../y", &participant).await,
        Err(LiveProviderError::NotFound)
    ));
}

#[tokio::test]
async fn youtube_refusals_and_outages_are_told_apart() {
    let yt = connected().await;
    let list = format!("GET {API}/liveBroadcasts");
    yt.mock.on_empty(&list, 403);
    assert!(matches!(
        yt.provider.status("fakeBroadcast01").await,
        Err(LiveProviderError::Rejected(_))
    ));
    yt.mock.forget();
    yt.mock.on_empty(&list, 503);
    assert!(matches!(
        yt.provider.status("fakeBroadcast01").await,
        Err(LiveProviderError::Unavailable(_))
    ));
}

#[tokio::test]
async fn youtube_rotation_replaces_the_stream_before_the_lesson_only() {
    let yt = connected().await;
    script_create(&yt.mock);
    let lecture = Uuid::now_v7();
    let session = yt
        .provider
        .create(&request(lecture, LiveAccess::SignedIn, true))
        .await
        .unwrap();
    yt.mock.forget();
    yt.mock.on(
        &format!("GET {API}/liveBroadcasts"),
        200,
        "youtube/broadcasts-ready.json",
    );
    yt.mock.on(
        &format!("POST {API}/liveStreams"),
        200,
        "youtube/stream-insert-2.json",
    );
    yt.mock.on(
        &format!("POST {API}/liveBroadcasts/bind"),
        200,
        "youtube/broadcast-bind.json",
    );
    yt.mock.on_empty(&format!("DELETE {API}/liveStreams"), 204);
    let ingest = yt.provider.rotate_ingest(&session).await.unwrap().unwrap();
    assert_eq!(ingest.stream_key.expose_secret(), "fake-stream-key-0002");
    let binds = yt.mock.calls("POST /youtube/v3/liveBroadcasts/bind");
    assert_eq!(
        binds.last().unwrap().param("streamId").as_deref(),
        Some("fakeStream02")
    );
    assert_eq!(
        yt.mock.calls("DELETE /youtube/v3/liveStreams")[0]
            .param("id")
            .as_deref(),
        Some("fakeStream01")
    );
    let stored = yt.provider.ingest(&session).await.unwrap().unwrap();
    assert_eq!(stored.stream_key.expose_secret(), "fake-stream-key-0002");
    let rotated: Option<OffsetDateTime> =
        sqlx::query_scalar("SELECT rotated_at FROM live.stream_keys WHERE lecture_id = $1")
            .bind(lecture)
            .fetch_one(&yt.db.pool)
            .await
            .unwrap();
    assert!(rotated.is_some());

    yt.mock.forget();
    yt.mock.on("POST /token", 200, "youtube/token-refresh.json");
    yt.mock.on(
        &format!("GET {API}/liveBroadcasts"),
        200,
        "youtube/broadcasts-live.json",
    );
    assert!(matches!(
        yt.provider.rotate_ingest(&session).await,
        Err(LiveProviderError::Rejected(_))
    ));
}

// ---------------------------------------------------------------------------------------------
// BigBlueButton
// ---------------------------------------------------------------------------------------------

const BBB_SECRET: &str = "fake-bbb-shared-secret-0000";
const BBB_API: &str = "/bigbluebutton/api/";

async fn bbb() -> (TestDb, Mock, BbbProvider) {
    let db = test_db(&[&accounts::MIGRATOR, &live::MIGRATOR]).await;
    let (mock, base) = Mock::start().await;
    let provider = BbbProvider::new(
        BbbConfig {
            api_url: format!("{base}{BBB_API}"),
            secret: SecretString::from(BBB_SECRET.to_owned()),
            checksum: ChecksumAlgorithm::Sha256,
            public_web_url: "https://web.example.invalid".to_owned(),
            public_api_url: "https://api.example.invalid".to_owned(),
        },
        db.pool.clone(),
    )
    .unwrap();
    (db, mock, provider)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Checks the checksum of a BigBlueButton call independently of the adapter: SHA-256 of call
/// name, query without the checksum, and secret.
fn assert_checksum(call: &str, query: &str) {
    let (rest, sum) = query.rsplit_once("&checksum=").unwrap_or_else(|| {
        let sum = query.strip_prefix("checksum=").expect("a checksum");
        ("", sum)
    });
    let expected = hex(digest::digest(
        &digest::SHA256,
        format!("{call}{rest}{BBB_SECRET}").as_bytes(),
    )
    .as_ref());
    assert_eq!(sum, expected, "checksum of {call}?{query}");
}

fn bbb_calls(mock: &Mock, call: &str) -> Vec<Seen> {
    let calls = mock.calls(&format!("GET {BBB_API}{call}"));
    for seen in &calls {
        assert_checksum(call, &seen.query);
    }
    calls
}

#[tokio::test]
async fn bbb_create_stores_the_meeting_and_start_creates_it_with_a_checksum() {
    let (db, mock, provider) = bbb().await;
    let lecture = Uuid::now_v7();
    let session = provider
        .create(&request(lecture, LiveAccess::Class, true))
        .await
        .unwrap();
    assert_eq!(session, lecture.to_string());
    assert!(
        mock.seen().is_empty(),
        "nothing is created at BigBlueButton yet"
    );
    let (name, record): (String, bool) =
        sqlx::query_as("SELECT name, record FROM live.bbb_meetings WHERE meeting_id = $1")
            .bind(&session)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!((name.as_str(), record), ("Kubernetes RBAC amaliyoti", true));

    mock.on(&format!("GET {BBB_API}create"), 200, "bbb/create.xml");
    provider.start(&session).await.unwrap();
    let create = &bbb_calls(&mock, "create")[0];
    assert_eq!(create.param("meetingID"), Some(session.clone()));
    assert_eq!(
        create.param("name").as_deref(),
        Some("Kubernetes RBAC amaliyoti")
    );
    assert_eq!(create.param("record").as_deref(), Some("true"));
    assert_eq!(create.param("autoStartRecording").as_deref(), Some("true"));
    assert_eq!(
        create.param("logoutURL"),
        Some(format!("https://web.example.invalid/live/{session}"))
    );
    assert_eq!(
        create.param("meta_bbb-recording-ready-url").as_deref(),
        Some("https://api.example.invalid/api/v1/live/callbacks/bbb/recording-ready")
    );
    assert!(create.param("moderatorPW").is_none());

    // A changed lesson changes what the next create sends.
    let mut changed = request(lecture, LiveAccess::Class, false);
    changed.title = "Yangi nom".to_owned();
    provider.update(&session, &changed).await.unwrap();
    provider.start(&session).await.unwrap();
    let create = &bbb_calls(&mock, "create")[1];
    assert_eq!(create.param("name").as_deref(), Some("Yangi nom"));
    assert_eq!(create.param("record").as_deref(), Some("false"));
}

#[tokio::test]
async fn bbb_join_links_are_personal_and_bound_to_the_meeting_instance() {
    let (_db, mock, provider) = bbb().await;
    let session = provider
        .create(&request(Uuid::now_v7(), LiveAccess::SignedIn, true))
        .await
        .unwrap();
    mock.on(&format!("GET {BBB_API}create"), 200, "bbb/create.xml");
    let teacher = Participant {
        user: Uuid::now_v7(),
        name: "[O'QITUVCHI] Aziz".to_owned(),
        host: true,
    };
    let student = Participant {
        user: Uuid::now_v7(),
        name: "Talaba & Co".to_owned(),
        host: false,
    };
    for (participant, role) in [(&teacher, "MODERATOR"), (&student, "VIEWER")] {
        let join = provider.join(&session, participant).await.unwrap();
        assert_eq!(join.kind, JoinKind::Redirect);
        let (address, query) = join.url.split_once('?').unwrap();
        assert!(address.ends_with("/bigbluebutton/api/join"), "{address}");
        assert_checksum("join", query);
        let params = pairs(query);
        assert_eq!(find(&params, "role").as_deref(), Some(role));
        assert_eq!(find(&params, "fullName"), Some(participant.name.clone()));
        assert_eq!(find(&params, "userID"), Some(participant.user.to_string()));
        assert_eq!(find(&params, "meetingID"), Some(session.clone()));
        // From the create answer: the link works only for this instance of the meeting.
        assert_eq!(
            find(&params, "createTime").as_deref(),
            Some("1531155809613")
        );
        assert!(find(&params, "password").is_none());
    }
    // Every join makes sure the meeting exists (create is idempotent).
    assert_eq!(bbb_calls(&mock, "create").len(), 2);
}

#[tokio::test]
async fn bbb_status_end_and_recording() {
    let (_db, mock, provider) = bbb().await;
    let session = Uuid::now_v7().to_string();
    let running = format!("GET {BBB_API}isMeetingRunning");
    mock.on(&running, 200, "bbb/isMeetingRunning-true.xml");
    mock.on(&running, 200, "bbb/isMeetingRunning-false.xml");
    assert_eq!(
        provider.status(&session).await.unwrap(),
        SessionStatus::Live
    );
    assert_eq!(
        provider.status(&session).await.unwrap(),
        SessionStatus::Created
    );
    assert_eq!(
        bbb_calls(&mock, "isMeetingRunning")[0].param("meetingID"),
        Some(session.clone())
    );

    let end = format!("GET {BBB_API}end");
    mock.on(&end, 200, "bbb/end.xml");
    mock.on(&end, 200, "bbb/invalidMeetingIdentifier.xml");
    provider.end(&session).await.unwrap();
    assert!(matches!(
        provider.end(&session).await,
        Err(LiveProviderError::NotFound)
    ));
    assert_eq!(bbb_calls(&mock, "end").len(), 2);

    let recordings = format!("GET {BBB_API}getRecordings");
    mock.on(&recordings, 200, "bbb/getRecordings.xml");
    mock.on(&recordings, 200, "bbb/getRecordings-none.xml");
    assert_eq!(
        provider.recording(&session).await.unwrap().as_deref(),
        Some(
            "https://demo.bigbluebutton.org/playback/presentation/2.0/playback.html?meetingId=ffbfc4cc24428694e8b53a4e144f414052431693-1530718721124"
        )
    );
    assert_eq!(provider.recording(&session).await.unwrap(), None);
    assert_eq!(
        bbb_calls(&mock, "getRecordings")[0].param("meetingID"),
        Some(session)
    );
}

#[tokio::test]
async fn bbb_errors() {
    let (_db, mock, provider) = bbb().await;
    let session = provider
        .create(&request(Uuid::now_v7(), LiveAccess::Public, true))
        .await
        .unwrap();
    mock.on(
        &format!("GET {BBB_API}create"),
        200,
        "bbb/checksumError.xml",
    );
    let error = provider.start(&session).await.unwrap_err();
    assert!(
        matches!(&error, LiveProviderError::Unavailable(e) if e.to_string().contains("BBB_SECRET")),
        "{error:?}"
    );
    // A meeting we never planned.
    assert!(matches!(
        provider.start(&Uuid::now_v7().to_string()).await,
        Err(LiveProviderError::NotFound)
    ));
    mock.forget();
    mock.on_empty(&format!("GET {BBB_API}isMeetingRunning"), 502);
    assert!(matches!(
        provider.status(&session).await,
        Err(LiveProviderError::Unavailable(_))
    ));
    // Debug output never shows the secret.
    assert!(!format!("{provider:?} {:?}", provider.callbacks()).contains(BBB_SECRET));
}

// ---------------------------------------------------------------------------------------------
// The recording-ready callback
// ---------------------------------------------------------------------------------------------

const CALLBACK: &str = "/api/v1/live/callbacks/bbb/recording-ready";

async fn callback_app(with_bbb: bool) -> (TestDb, Mock, TestClient) {
    let (db, mock, provider) = bbb().await;
    let providers = if with_bbb {
        LiveProviders::default()
            .with_bbb_callbacks(provider.callbacks())
            .with(LiveProviderKind::Bbb, Arc::new(provider))
    } else {
        LiveProviders::default()
    };
    let live = PgLive::new(db.pool.clone(), providers);
    let hub = live::ChatHub::new(
        redis::Client::open(platform::testing::redis_url().await).unwrap(),
        platform::testing::redis().await,
        live.clone(),
        live::ChatSettings::new("http://localhost:8080", Vec::new(), "t:providers"),
    );
    let state = LiveState::new(
        live,
        Arc::new(accounts::PgAccounts::new(db.pool.clone())),
        Arc::new(classroom::PgClassroom::new(db.pool.clone())),
        hub,
    );
    let (router, _) = live::router().with_state(state).split_for_parts();
    (db, mock, TestClient::new(router))
}

async fn ended_bbb_lecture(db: &TestDb) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO live.lectures
           (id, title, teacher_id, starts_at, duration_min, state, provider, provider_session_id,
            started_at, ended_at)
         VALUES ($1, 'Fake lesson', $2, now() - interval '2 hours', 60, 'ended', 'bbb', $3,
                 now() - interval '2 hours', now() - interval '1 hour')",
    )
    .bind(id)
    .bind(Uuid::now_v7())
    .bind(id.to_string())
    .execute(&db.pool)
    .await
    .unwrap();
    id
}

fn signed(meeting: &str, secret: &str) -> String {
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &serde_json::json!({ "meeting_id": meeting, "record_id": "fake-record-0001" }),
        &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()).unwrap(),
    )
    .unwrap()
}

async fn post_callback(client: &TestClient, body: String) -> StatusCode {
    let request = axum::http::Request::builder()
        .method(Method::POST)
        .uri(CALLBACK)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(body))
        .unwrap();
    client.send(request).await.status
}

fn form(token: &str) -> String {
    serde_urlencoded::to_string([("signed_parameters", token)]).unwrap()
}

#[tokio::test]
async fn bbb_callback_with_a_good_signature_marks_the_recording_ready() {
    let (db, mock, client) = callback_app(true).await;
    let lecture = ended_bbb_lecture(&db).await;
    mock.on(
        &format!("GET {BBB_API}getRecordings"),
        200,
        "bbb/getRecordings.xml",
    );
    let status = post_callback(&client, form(&signed(&lecture.to_string(), BBB_SECRET))).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (state, url): (String, Option<String>) =
        sqlx::query_as("SELECT state, recording_url FROM live.lectures WHERE id = $1")
            .bind(lecture)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!(state, "recording_ready");
    assert!(url.unwrap().contains("/playback/presentation/"));
    assert_eq!(
        bbb_calls(&mock, "getRecordings")[0].param("meetingID"),
        Some(lecture.to_string())
    );
    // Sent again (a replay, or a server re-running the script): still fine.
    let status = post_callback(&client, form(&signed(&lecture.to_string(), BBB_SECRET))).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn bbb_callback_with_a_bad_signature_is_refused() {
    let (db, mock, client) = callback_app(true).await;
    let lecture = ended_bbb_lecture(&db).await;
    let wrong = signed(&lecture.to_string(), "another-fake-secret");
    assert_eq!(
        post_callback(&client, form(&wrong)).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        post_callback(&client, "signed_parameters=not-a-jwt".to_owned()).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        post_callback(&client, String::new()).await,
        StatusCode::UNAUTHORIZED
    );
    // An unsigned token ("alg": "none") does not pass either.
    let unsigned = format!(
        "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.{}.",
        base64_url(&format!(r#"{{"meeting_id":"{lecture}","record_id":"x"}}"#))
    );
    assert_eq!(
        post_callback(&client, form(&unsigned)).await,
        StatusCode::UNAUTHORIZED
    );
    // For a meeting that no lesson has, a call that does not verify is 401 too, not 410: it is
    // refused before anything is looked up.
    let stranger = Uuid::now_v7().to_string();
    assert_eq!(
        post_callback(&client, form(&signed(&stranger, "another-fake-secret"))).await,
        StatusCode::UNAUTHORIZED
    );
    let unsigned = format!(
        "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.{}.",
        base64_url(&format!(r#"{{"meeting_id":"{stranger}","record_id":"x"}}"#))
    );
    assert_eq!(
        post_callback(&client, form(&unsigned)).await,
        StatusCode::UNAUTHORIZED
    );
    assert!(mock.seen().is_empty());
    let state: String = sqlx::query_scalar("SELECT state FROM live.lectures WHERE id = $1")
        .bind(lecture)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(state, "ended");
}

fn base64_url(text: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(text)
}

#[tokio::test]
async fn bbb_callback_for_an_unknown_meeting_is_410_and_without_bigbluebutton_404() {
    let (_db, mock, client) = callback_app(true).await;
    let token = signed(&Uuid::now_v7().to_string(), BBB_SECRET);
    // 410: "deleted in the application", in the documentation's table of answers.
    assert_eq!(post_callback(&client, form(&token)).await, StatusCode::GONE);
    assert!(mock.seen().is_empty());

    let (_db, _mock, client) = callback_app(false).await;
    assert_eq!(
        post_callback(&client, form(&token)).await,
        StatusCode::NOT_FOUND
    );
}

// ---------------------------------------------------------------------------------------------
// The worker's recording poll

/// An ended lesson at `provider` whose session id is its own id.
async fn ended_lecture(db: &TestDb, provider: &str, ended_hours_ago: i32, record: bool) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO live.lectures
           (id, title, teacher_id, starts_at, duration_min, state, provider, provider_session_id,
            started_at, ended_at, record)
         VALUES ($1, 'Fake lesson', $2, now() - make_interval(hours => $4 + 1), 60, 'ended', $3,
                 $1::text, now() - make_interval(hours => $4 + 1),
                 now() - make_interval(hours => $4), $5)",
    )
    .bind(id)
    .bind(Uuid::now_v7())
    .bind(provider)
    .bind(ended_hours_ago)
    .bind(record)
    .execute(&db.pool)
    .await
    .unwrap();
    id
}

async fn lecture_state(db: &TestDb, lecture: Uuid) -> (String, Option<String>) {
    sqlx::query_as("SELECT state, recording_url FROM live.lectures WHERE id = $1")
        .bind(lecture)
        .fetch_one(&db.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn recording_poll_asks_only_about_recent_recorded_lessons_of_configured_providers() {
    let (db, mock, provider) = bbb().await;
    let poll = live::providers::recordings::RecordingPoll::new(
        db.pool.clone(),
        LiveProviders::default().with(LiveProviderKind::Bbb, Arc::new(provider)),
    );
    let waiting = ended_lecture(&db, "bbb", 1, true).await;
    let unrecorded = ended_lecture(&db, "bbb", 1, false).await;
    let old = ended_lecture(&db, "bbb", 72, true).await;
    let elsewhere = ended_lecture(&db, "youtube", 1, true).await;
    let recordings = format!("GET {BBB_API}getRecordings");

    // Not listed yet: nothing changes.
    mock.on(&recordings, 200, "bbb/getRecordings-none.xml");
    assert_eq!(poll.run(50).await.unwrap(), 0);
    assert_eq!(
        lecture_state(&db, waiting).await,
        ("ended".to_owned(), None)
    );
    let asked: Vec<_> = bbb_calls(&mock, "getRecordings")
        .iter()
        .map(|seen| seen.param("meetingID"))
        .collect();
    assert_eq!(asked, [Some(waiting.to_string())]);

    // A provider error is logged and the lesson stays as it is.
    mock.forget();
    mock.on(&recordings, 200, "bbb/checksumError.xml");
    assert_eq!(poll.run(50).await.unwrap(), 0);
    assert_eq!(lecture_state(&db, waiting).await.0, "ended");

    // Listed: the lesson gets its recording, and the next round does not ask again.
    mock.forget();
    mock.on(&recordings, 200, "bbb/getRecordings.xml");
    assert_eq!(poll.run(50).await.unwrap(), 1);
    let (state, url) = lecture_state(&db, waiting).await;
    assert_eq!(state, "recording_ready");
    assert!(url.unwrap().contains("/playback/presentation/"));
    assert_eq!(poll.run(50).await.unwrap(), 0);
    assert_eq!(bbb_calls(&mock, "getRecordings").len(), 1);
    for lecture in [unrecorded, old, elsewhere] {
        assert_eq!(
            lecture_state(&db, lecture).await,
            ("ended".to_owned(), None)
        );
    }
}
