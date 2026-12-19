//! The platform's YouTube channel in the admin app: connecting with OAuth (state bound to the
//! administrator), the sealed refresh token, disconnecting with revocation, and the audit log.
//! Google is a local mock server that answers from `crates/live/tests/fixtures/youtube`.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use live::providers::youtube::{GoogleEndpoints, YoutubeConfig, youtube};
use platform::sealer::LocalSealer;
use secrecy::SecretString;
use serde_json::json;
use uuid::Uuid;

use crate::common::{ADMIN_ROLE, Ctx, audit_outcomes, setup, setup_with_youtube};

const CHANNEL: &str = "/api/v1/admin/live/youtube";
const CONNECT: &str = "/api/v1/admin/live/youtube/connect";
const CALLBACK: &str = "/api/v1/admin/live/youtube/callback";
const REDIRECT: &str = "http://localhost:3001/live/youtube/callback";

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

/// Status and body, queued per `"METHOD /path"`.
type Answers = HashMap<String, VecDeque<(u16, String)>>;

/// Google in miniature: answers queued per `"METHOD /path"` (used once each, the last stays).
#[derive(Clone, Default)]
struct Google {
    seen: Arc<Mutex<Vec<Seen>>>,
    answers: Arc<Mutex<Answers>>,
}

impl Google {
    async fn start() -> (Self, String) {
        let google = Self::default();
        let app = axum::Router::new()
            .fallback(answer)
            .with_state(google.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        (google, format!("http://{address}"))
    }

    fn on(&self, key: &str, status: u16, fixture: &str) {
        let body = if fixture.is_empty() {
            String::new()
        } else {
            std::fs::read_to_string(format!(
                "{}/../live/tests/fixtures/youtube/{fixture}",
                env!("CARGO_MANIFEST_DIR")
            ))
            .unwrap()
        };
        self.answers
            .lock()
            .unwrap()
            .entry(key.to_owned())
            .or_default()
            .push_back((status, body));
    }

    fn calls(&self, key: &str) -> Vec<Seen> {
        let seen = self.seen.lock().unwrap();
        seen.iter().filter(|s| s.key == key).cloned().collect()
    }
}

async fn answer(State(google): State<Google>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let body = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    let key = format!("{} {}", parts.method, parts.uri.path());
    google.seen.lock().unwrap().push(Seen {
        key: key.clone(),
        query: parts.uri.query().unwrap_or("").to_owned(),
        headers: parts.headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    });
    let next = {
        let mut answers = google.answers.lock().unwrap();
        match answers.get_mut(&key) {
            Some(queue) if queue.len() > 1 => queue.pop_front(),
            Some(queue) => queue.front().cloned(),
            None => None,
        }
    };
    match next {
        Some((status, body)) => (
            StatusCode::from_u16(status).unwrap(),
            [(header::CONTENT_TYPE, "application/json")],
            body,
        )
            .into_response(),
        None => (StatusCode::IM_A_TEAPOT, format!("no answer for {key}")).into_response(),
    }
}

/// The admin app with YouTube configured against the mock.
async fn with_youtube() -> (Ctx, Google) {
    let (google, base) = Google::start().await;
    let redis = platform::testing::redis().await;
    let prefix = format!("test-{}", Uuid::now_v7().simple());
    let config = YoutubeConfig {
        client_id: "fake-client-id.apps.example.invalid".to_owned(),
        client_secret: SecretString::from("fake-client-secret".to_owned()),
        redirect_uri: REDIRECT.to_owned(),
        endpoints: GoogleEndpoints {
            authorize: format!("{base}/o/oauth2/v2/auth"),
            token: format!("{base}/token"),
            revoke: format!("{base}/revoke"),
            api: format!("{base}/youtube/v3"),
        },
    };
    let ctx = setup_with_youtube(move |pool| {
        let sealer = Arc::new(LocalSealer::new(&[42; 32]).unwrap());
        let (_, account) = youtube(config, pool.clone(), sealer, redis, &prefix).unwrap();
        Some(account)
    })
    .await;
    (ctx, google)
}

/// Asks for the authorization address and returns its `state`.
async fn connect(ctx: &Ctx) -> String {
    let response = ctx.post(CONNECT, None).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.json);
    let url = response.json["authorizeUrl"].as_str().unwrap().to_owned();
    let (_, query) = url.split_once('?').unwrap();
    find(&pairs(query), "state").unwrap()
}

#[tokio::test]
async fn without_youtube_settings_the_channel_is_not_configured() {
    let ctx = setup().await;
    let response = ctx.get(CHANNEL).await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.json["configured"], false);
    assert_eq!(response.json["connected"], false);
    assert_eq!(ctx.post(CONNECT, None).await.status, StatusCode::CONFLICT);
    let callback = ctx
        .post(
            CALLBACK,
            Some(json!({ "code": "fake-code", "state": "fake-state" })),
        )
        .await;
    assert_eq!(callback.status, StatusCode::CONFLICT);
    assert_eq!(
        ctx.send(Method::DELETE, CHANNEL, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert!(audit_outcomes(&ctx.db.pool).await.is_empty());
}

#[tokio::test]
async fn the_authorization_address_asks_for_offline_youtube_access() {
    let (ctx, _google) = with_youtube().await;
    let response = ctx.get(CHANNEL).await;
    assert_eq!(response.json["configured"], true);
    assert_eq!(response.json["connected"], false);

    let response = ctx.post(CONNECT, None).await;
    assert_eq!(response.status, StatusCode::OK);
    let url = response.json["authorizeUrl"].as_str().unwrap();
    let (address, query) = url.split_once('?').unwrap();
    assert!(address.ends_with("/o/oauth2/v2/auth"), "{address}");
    let params = pairs(query);
    assert_eq!(
        find(&params, "client_id").as_deref(),
        Some("fake-client-id.apps.example.invalid")
    );
    assert_eq!(find(&params, "redirect_uri").as_deref(), Some(REDIRECT));
    assert_eq!(find(&params, "response_type").as_deref(), Some("code"));
    assert_eq!(
        find(&params, "scope").as_deref(),
        Some("https://www.googleapis.com/auth/youtube")
    );
    assert_eq!(find(&params, "access_type").as_deref(), Some("offline"));
    assert_eq!(find(&params, "prompt").as_deref(), Some("consent"));
    assert_eq!(find(&params, "state").unwrap().len(), 43);
    assert!(find(&params, "client_secret").is_none());
}

#[tokio::test]
async fn connecting_stores_the_channel_with_its_refresh_token_sealed() {
    let (ctx, google) = with_youtube().await;
    google.on("POST /token", 200, "token-exchange.json");
    google.on("GET /youtube/v3/channels", 200, "channels-mine.json");
    let state = connect(&ctx).await;
    let response = ctx
        .post(
            CALLBACK,
            Some(json!({ "code": "fake-code", "state": state })),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.json);
    assert_eq!(response.json["connected"], true);
    assert_eq!(response.json["channelId"], "UCfakeChannel0001");
    assert_eq!(response.json["channelTitle"], "KubeSec fake channel");
    assert!(response.json["connectedAt"].is_string());

    let exchange = &google.calls("POST /token")[0];
    let form = pairs(&exchange.body);
    assert_eq!(find(&form, "code").as_deref(), Some("fake-code"));
    assert_eq!(
        find(&form, "grant_type").as_deref(),
        Some("authorization_code")
    );
    assert_eq!(find(&form, "redirect_uri").as_deref(), Some(REDIRECT));
    assert_eq!(
        find(&form, "client_secret").as_deref(),
        Some("fake-client-secret")
    );
    let channels = &google.calls("GET /youtube/v3/channels")[0];
    assert_eq!(
        find(&pairs(&channels.query), "mine").as_deref(),
        Some("true")
    );
    assert_eq!(
        channels
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok()),
        Some("Bearer fake-access-token-from-code")
    );

    let (sealed, connected_by): (String, Uuid) = sqlx::query_as(
        "SELECT refresh_token_sealed, connected_by FROM live.provider_accounts \
         WHERE provider = 'youtube'",
    )
    .fetch_one(&ctx.db.pool)
    .await
    .unwrap();
    assert!(sealed.starts_with("local:v1:"));
    assert!(!sealed.contains("fake-refresh-token"));
    assert_eq!(connected_by, ctx.admin);
    assert_eq!(
        audit_outcomes(&ctx.db.pool).await,
        [(
            "live.youtube_connect".to_owned(),
            "youtube:UCfakeChannel0001".to_owned(),
            "done".to_owned()
        )]
    );
    let details: serde_json::Value = sqlx::query_scalar("SELECT details FROM admin.audit_log")
        .fetch_one(&ctx.db.pool)
        .await
        .unwrap();
    assert!(!details.to_string().contains("fake-"));

    let response = ctx.get(CHANNEL).await;
    assert_eq!(response.json["connected"], true);
    assert_eq!(response.json["channelId"], "UCfakeChannel0001");

    // The state works once.
    let again = ctx
        .post(
            CALLBACK,
            Some(json!({ "code": "fake-code", "state": state })),
        )
        .await;
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn the_state_belongs_to_the_administrator_who_asked_for_it() {
    let (ctx, google) = with_youtube().await;
    google.on("POST /token", 200, "token-exchange.json");
    let state = connect(&ctx).await;
    let other = ctx.issuer.token(Uuid::now_v7(), &[ADMIN_ROLE]);
    let response = ctx
        .client
        .json(
            Method::POST,
            CALLBACK,
            Some(&other),
            Some(json!({ "code": "fake-code", "state": state })),
        )
        .await;
    assert_eq!(response.status, StatusCode::FORBIDDEN);
    let unknown = ctx
        .post(
            CALLBACK,
            Some(json!({ "code": "fake-code", "state": "fake-unknown-state" })),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
    let strange = ctx
        .post(
            CALLBACK,
            Some(json!({ "code": "fake-code", "state": "a:b c" })),
        )
        .await;
    assert_eq!(strange.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        google.calls("POST /token").is_empty(),
        "no code was exchanged"
    );
    assert!(audit_outcomes(&ctx.db.pool).await.is_empty());
}

#[tokio::test]
async fn a_refused_authorization_is_audited_as_failed() {
    let (ctx, google) = with_youtube().await;
    google.on("POST /token", 400, "token-invalid-grant.json");
    let state = connect(&ctx).await;
    let response = ctx
        .post(
            CALLBACK,
            Some(json!({ "code": "fake-code", "state": state })),
        )
        .await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        response.json["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("invalid_grant"),
        "{}",
        response.json
    );

    // Consent without the YouTube permission.
    let (ctx2, google2) = with_youtube().await;
    google2.on("POST /token", 200, "token-exchange-no-scope.json");
    let state = connect(&ctx2).await;
    let response = ctx2
        .post(
            CALLBACK,
            Some(json!({ "code": "fake-code", "state": state })),
        )
        .await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);

    // A Google account without a channel.
    let (ctx3, google3) = with_youtube().await;
    google3.on("POST /token", 200, "token-exchange.json");
    google3.on("GET /youtube/v3/channels", 200, "channels-none.json");
    let state = connect(&ctx3).await;
    let response = ctx3
        .post(
            CALLBACK,
            Some(json!({ "code": "fake-code", "state": state })),
        )
        .await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);

    for ctx in [&ctx, &ctx2, &ctx3] {
        assert_eq!(
            audit_outcomes(&ctx.db.pool).await,
            [(
                "live.youtube_connect".to_owned(),
                "youtube:channel".to_owned(),
                "failed".to_owned()
            )]
        );
        let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM live.provider_accounts")
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
        assert_eq!(stored, 0);
    }
}

#[tokio::test]
async fn disconnecting_revokes_the_token_and_forgets_the_channel() {
    let (ctx, google) = with_youtube().await;
    google.on("POST /token", 200, "token-exchange.json");
    google.on("GET /youtube/v3/channels", 200, "channels-mine.json");
    let state = connect(&ctx).await;
    let response = ctx
        .post(
            CALLBACK,
            Some(json!({ "code": "fake-code", "state": state })),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK);

    // Google is down: nothing is forgotten, the attempt is in the log.
    google.on("POST /revoke", 503, "");
    google.on("POST /revoke", 200, "");
    let response = ctx.send(Method::DELETE, CHANNEL, None).await;
    assert_eq!(response.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(ctx.get(CHANNEL).await.json["connected"], true);

    let response = ctx.send(Method::DELETE, CHANNEL, None).await;
    assert_eq!(response.status, StatusCode::NO_CONTENT);
    let revoke = google.calls("POST /revoke").pop().unwrap();
    assert_eq!(
        find(&pairs(&revoke.query), "token").as_deref(),
        Some("fake-refresh-token-from-code")
    );
    assert_eq!(
        revoke
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/x-www-form-urlencoded")
    );
    let response = ctx.get(CHANNEL).await;
    assert_eq!(response.json["configured"], true);
    assert_eq!(response.json["connected"], false);
    assert_eq!(
        audit_outcomes(&ctx.db.pool).await,
        [
            (
                "live.youtube_connect".to_owned(),
                "youtube:UCfakeChannel0001".to_owned(),
                "done".to_owned()
            ),
            (
                "live.youtube_disconnect".to_owned(),
                "youtube:UCfakeChannel0001".to_owned(),
                "failed".to_owned()
            ),
            (
                "live.youtube_disconnect".to_owned(),
                "youtube:UCfakeChannel0001".to_owned(),
                "done".to_owned()
            ),
        ]
    );

    // Nothing left to disconnect.
    let revocations = google.calls("POST /revoke").len();
    let response = ctx.send(Method::DELETE, CHANNEL, None).await;
    assert_eq!(response.status, StatusCode::NO_CONTENT);
    assert_eq!(google.calls("POST /revoke").len(), revocations);
}

#[tokio::test]
async fn only_administrators_reach_the_channel() {
    let (ctx, _google) = with_youtube().await;
    let learner = ctx.issuer.token(Uuid::now_v7(), &[]);
    let response = ctx.client.get(CHANNEL, Some(&learner)).await;
    assert_eq!(response.status, StatusCode::FORBIDDEN);
    let response = ctx
        .client
        .json(Method::POST, CONNECT, Some(&learner), None)
        .await;
    assert_eq!(response.status, StatusCode::FORBIDDEN);
    assert_eq!(
        ctx.client.get(CHANNEL, None).await.status,
        StatusCode::UNAUTHORIZED
    );
}
