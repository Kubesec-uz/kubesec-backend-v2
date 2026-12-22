//! The platform's YouTube channel in the admin app: connecting with OAuth (D-219: Google returns
//! to core-api's sessionless callback with a sealed, single-use state and PKCE), the sealed
//! refresh token, disconnecting with revocation, and the audit log. Google is a local mock server
//! that answers from `crates/live/tests/fixtures/youtube`.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use aws_lc_rs::digest;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use live::providers::youtube::{CALLBACK_PATH, GoogleEndpoints, YoutubeConfig, youtube};
use platform::sealer::{LocalSealer, Sealed, SecretSealer};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::common::{Ctx, audit_outcomes, setup, setup_with_youtube};

const CHANNEL: &str = "/api/v1/admin/live/youtube";
const CONNECT: &str = "/api/v1/admin/live/youtube/connect";
const OLD_CALLBACK: &str = "/api/v1/admin/live/youtube/callback";
const REDIRECT: &str = "http://localhost:8000/api/v1/youtube/oauth/callback";
const RETURN_TO: &str = "http://admin.kubesec.localhost:8000/live";
const SEALER_KEY: [u8; 32] = [42; 32];
const STATE_CONTEXT: &str = "live.youtube.oauth_state";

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

/// The admin app with YouTube configured against the mock; the administrator has an active
/// profile.
async fn with_youtube() -> (Ctx, Google) {
    let (google, base) = Google::start().await;
    let redis = platform::testing::redis().await;
    let prefix = format!("test-{}", Uuid::now_v7().simple());
    let config = YoutubeConfig {
        client_id: "fake-client-id.apps.example.invalid".to_owned(),
        client_secret: SecretString::from("fake-client-secret".to_owned()),
        redirect_uri: REDIRECT.to_owned(),
        return_to: RETURN_TO.to_owned(),
        endpoints: GoogleEndpoints {
            authorize: format!("{base}/o/oauth2/v2/auth"),
            token: format!("{base}/token"),
            revoke: format!("{base}/revoke"),
            api: format!("{base}/youtube/v3"),
        },
    };
    let ctx = setup_with_youtube(move |pool| {
        let sealer = Arc::new(LocalSealer::new(&SEALER_KEY).unwrap());
        let (_, account) = youtube(config, pool.clone(), sealer, redis, &prefix).unwrap();
        Some(account)
    })
    .await;
    sqlx::query("INSERT INTO accounts.profiles (id, display_name, email) VALUES ($1, $2, $3)")
        .bind(ctx.admin)
        .bind("Fake Admin")
        .bind("fake-admin@example.invalid")
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    (ctx, google)
}

/// Asks for the authorization address (as the administrator) and returns it.
async fn connect(ctx: &Ctx) -> String {
    let response = ctx.post(CONNECT, None).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.json);
    response.json["authorizeUrl"].as_str().unwrap().to_owned()
}

fn param(address: &str, name: &str) -> String {
    let (_, query) = address.split_once('?').unwrap();
    find(&pairs(query), name).unwrap()
}

/// Google's return after consent, with the extra parameters Google adds.
fn consent(address: &str) -> String {
    returned(&param(address, "state"))
}

fn returned(state: &str) -> String {
    let query = serde_urlencoded::to_string([
        ("state", state),
        ("code", "fake-code"),
        ("scope", "https://www.googleapis.com/auth/youtube"),
        ("authuser", "0"),
        ("prompt", "consent"),
    ])
    .unwrap();
    format!("{CALLBACK_PATH}?{query}")
}

/// Follows Google's return without any session and returns the admin app's query
/// (`youtube=…`).
async fn back(ctx: &Ctx, callback: &str) -> String {
    let response = ctx.client.get(callback, None).await;
    assert_eq!(response.status, StatusCode::SEE_OTHER, "{callback}");
    let header = |name| {
        response
            .headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    assert_eq!(header(header::CACHE_CONTROL), "no-store");
    assert_eq!(header(header::REFERRER_POLICY), "no-referrer");
    let location = header(header::LOCATION);
    let Some(query) = location.strip_prefix(&format!("{RETURN_TO}?")) else {
        panic!("not back to the admin app: {location}");
    };
    query.to_owned()
}

/// The state's claims, opened with the test key (as only the server can).
async fn open(state: &str) -> Value {
    let sealer = LocalSealer::new(&SEALER_KEY).unwrap();
    let plain = sealer
        .open(&Sealed(state.to_owned()), STATE_CONTEXT)
        .await
        .unwrap();
    serde_json::from_str(plain.expose_secret()).unwrap()
}

/// Seals `claims` as the server would (a forger who holds the key).
async fn seal(claims: &Value) -> String {
    let sealer = LocalSealer::new(&SEALER_KEY).unwrap();
    sealer
        .seal(&SecretString::from(claims.to_string()), STATE_CONTEXT)
        .await
        .unwrap()
        .0
}

async fn stored_channels(ctx: &Ctx) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM live.provider_accounts")
        .fetch_one(&ctx.db.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn without_youtube_settings_the_channel_is_not_configured() {
    let ctx = setup().await;
    let response = ctx.get(CHANNEL).await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.json["configured"], false);
    assert_eq!(response.json["connected"], false);
    assert_eq!(ctx.post(CONNECT, None).await.status, StatusCode::CONFLICT);
    let callback = ctx.client.get(&returned("fake-state"), None).await;
    assert_eq!(callback.status, StatusCode::NOT_FOUND);
    assert_eq!(
        ctx.send(Method::DELETE, CHANNEL, None).await.status,
        StatusCode::NO_CONTENT
    );
    assert!(audit_outcomes(&ctx.db.pool).await.is_empty());
}

#[tokio::test]
async fn the_authorization_address_asks_for_offline_youtube_access_with_pkce() {
    let (ctx, _google) = with_youtube().await;
    let response = ctx.get(CHANNEL).await;
    assert_eq!(response.json["configured"], true);
    assert_eq!(response.json["connected"], false);

    let url = connect(&ctx).await;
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
    assert_eq!(
        find(&params, "code_challenge_method").as_deref(),
        Some("S256")
    );
    assert!(find(&params, "client_secret").is_none());

    // The state is sealed: who started, the PKCE verifier and a nonce are not readable in it.
    let state = find(&params, "state").unwrap();
    assert!(state.starts_with("local:v1:"), "{state}");
    let claims = open(&state).await;
    assert_eq!(claims["admin"], ctx.admin.to_string());
    let verifier = claims["verifier"].as_str().unwrap();
    assert_eq!(verifier.len(), 43);
    assert!(!state.contains(verifier));
    assert!(!state.contains(&ctx.admin.to_string()));
    let challenge = URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, verifier.as_bytes()));
    assert_eq!(find(&params, "code_challenge"), Some(challenge));
    let expires = claims["expires"].as_i64().unwrap();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    assert!((now + 590..=now + 610).contains(&expires), "{expires}");
}

#[tokio::test]
async fn connecting_needs_no_session_and_stores_the_channel_with_its_refresh_token_sealed() {
    let (ctx, google) = with_youtube().await;
    google.on("POST /token", 200, "token-exchange.json");
    google.on("GET /youtube/v3/channels", 200, "channels-mine.json");
    let address = connect(&ctx).await;
    assert_eq!(back(&ctx, &consent(&address)).await, "youtube=connected");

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
    let verifier = find(&form, "code_verifier").unwrap();
    assert_eq!(
        URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, verifier.as_bytes())),
        param(&address, "code_challenge"),
        "the verifier answers the challenge of the same authorization"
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
    let (actor, details): (Uuid, Value) =
        sqlx::query_as("SELECT actor_id, details FROM admin.audit_log")
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(actor, ctx.admin, "audited as the administrator who started");
    assert!(!details.to_string().contains("fake-"));

    let response = ctx.get(CHANNEL).await;
    assert_eq!(response.json["connected"], true);
    assert_eq!(response.json["channelId"], "UCfakeChannel0001");
    assert_eq!(response.json["channelTitle"], "KubeSec fake channel");
    assert!(response.json["connectedAt"].is_string());
}

#[tokio::test]
async fn a_replayed_state_is_refused() {
    let (ctx, google) = with_youtube().await;
    google.on("POST /token", 200, "token-exchange.json");
    google.on("GET /youtube/v3/channels", 200, "channels-mine.json");
    let address = connect(&ctx).await;
    assert_eq!(back(&ctx, &consent(&address)).await, "youtube=connected");
    assert_eq!(back(&ctx, &consent(&address)).await, "youtube=expired");
    assert_eq!(google.calls("POST /token").len(), 1, "one code exchange");
    assert_eq!(audit_outcomes(&ctx.db.pool).await.len(), 1);
}

#[tokio::test]
async fn a_changed_or_foreign_state_is_refused_and_the_real_one_still_works() {
    let (ctx, google) = with_youtube().await;
    google.on("POST /token", 200, "token-exchange.json");
    google.on("GET /youtube/v3/channels", 200, "channels-mine.json");
    let address = connect(&ctx).await;
    let state = param(&address, "state");

    // One character of the sealed text changed, in the middle and at the end.
    for at in [state.len() / 2, state.len() - 1] {
        let mut changed = state.clone().into_bytes();
        changed[at] = if changed[at] == b'A' { b'B' } else { b'A' };
        let changed = String::from_utf8(changed).unwrap();
        assert_eq!(back(&ctx, &returned(&changed)).await, "youtube=expired");
    }
    // Sealed with another key, or for another purpose with ours.
    let claims = open(&state).await;
    let other_key = LocalSealer::new(&[7; 32]).unwrap();
    let foreign = other_key
        .seal(&SecretString::from(claims.to_string()), STATE_CONTEXT)
        .await
        .unwrap()
        .0;
    assert_eq!(back(&ctx, &returned(&foreign)).await, "youtube=expired");
    let ours = LocalSealer::new(&SEALER_KEY).unwrap();
    let other_purpose = ours
        .seal(
            &SecretString::from(claims.to_string()),
            "live.provider_accounts:youtube",
        )
        .await
        .unwrap()
        .0;
    assert_eq!(
        back(&ctx, &returned(&other_purpose)).await,
        "youtube=expired"
    );
    // Not a state at all, and far too long.
    assert_eq!(back(&ctx, &returned("a:b c")).await, "youtube=expired");
    let long = "A".repeat(5000);
    assert_eq!(back(&ctx, &returned(&long)).await, "youtube=expired");
    assert_eq!(
        back(&ctx, &format!("{CALLBACK_PATH}?code=fake-code")).await,
        "youtube=expired"
    );
    assert!(
        google.calls("POST /token").is_empty(),
        "no code was exchanged"
    );
    assert!(audit_outcomes(&ctx.db.pool).await.is_empty());

    // The attempts did not spend the real state.
    assert_eq!(back(&ctx, &consent(&address)).await, "youtube=connected");
}

#[tokio::test]
async fn a_state_resealed_with_other_claims_is_refused() {
    // Even with the server's key, a state is only good with its own nonce, administrator and
    // expiry.
    let (ctx, google) = with_youtube().await;
    let address = connect(&ctx).await;
    let claims = open(&param(&address, "state")).await;

    let mut late = claims.clone();
    late["expires"] = json!(time::OffsetDateTime::now_utc().unix_timestamp() - 1);
    assert_eq!(
        back(&ctx, &returned(&seal(&late).await)).await,
        "youtube=expired"
    );
    // The late attempt spent the nonce: the real state is gone too.
    assert_eq!(back(&ctx, &consent(&address)).await, "youtube=expired");

    let address = connect(&ctx).await;
    let claims = open(&param(&address, "state")).await;
    let mut unknown_nonce = claims.clone();
    unknown_nonce["nonce"] = json!("fake-nonce-never-issued");
    assert_eq!(
        back(&ctx, &returned(&seal(&unknown_nonce).await)).await,
        "youtube=expired"
    );
    let mut other_admin = claims.clone();
    other_admin["admin"] = json!(Uuid::now_v7().to_string());
    assert_eq!(
        back(&ctx, &returned(&seal(&other_admin).await)).await,
        "youtube=expired"
    );
    assert!(google.calls("POST /token").is_empty());
    assert!(audit_outcomes(&ctx.db.pool).await.is_empty());
}

#[tokio::test]
async fn a_denial_on_google_spends_the_state() {
    let (ctx, google) = with_youtube().await;
    google.on("POST /token", 200, "token-exchange.json");
    let address = connect(&ctx).await;
    let state = param(&address, "state");
    let denied = format!(
        "{CALLBACK_PATH}?{}",
        serde_urlencoded::to_string([("error", "access_denied"), ("state", state.as_str())])
            .unwrap()
    );
    assert_eq!(back(&ctx, &denied).await, "youtube=denied");
    assert_eq!(back(&ctx, &consent(&address)).await, "youtube=expired");
    let other_error = format!("{CALLBACK_PATH}?error=invalid_request");
    assert_eq!(back(&ctx, &other_error).await, "youtube=failed");
    assert!(google.calls("POST /token").is_empty());
    assert!(audit_outcomes(&ctx.db.pool).await.is_empty());
}

#[tokio::test]
async fn a_blocked_administrator_cannot_finish_connecting() {
    let (ctx, google) = with_youtube().await;
    google.on("POST /token", 200, "token-exchange.json");
    let address = connect(&ctx).await;
    sqlx::query("UPDATE accounts.profiles SET blocked_at = now() WHERE id = $1")
        .bind(ctx.admin)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(back(&ctx, &consent(&address)).await, "youtube=failed");
    assert!(google.calls("POST /token").is_empty());
    assert_eq!(stored_channels(&ctx).await, 0);
}

/// One answer of the mock: `"METHOD /path"`, status, fixture.
type Scripted = (&'static str, u16, &'static str);

#[tokio::test]
async fn a_refused_authorization_is_audited_as_failed_with_its_reason() {
    let cases: [(&[Scripted], &str); 4] = [
        (
            &[("POST /token", 400, "token-invalid-grant.json")],
            "youtube=refused&reason=code",
        ),
        (
            &[("POST /token", 200, "token-exchange-no-scope.json")],
            "youtube=refused&reason=scope",
        ),
        (
            &[
                ("POST /token", 200, "token-exchange.json"),
                ("GET /youtube/v3/channels", 200, "channels-none.json"),
            ],
            "youtube=refused&reason=no-channel",
        ),
        (&[("POST /token", 503, "")], "youtube=unavailable"),
    ];
    for (answers, expected) in cases {
        let (ctx, google) = with_youtube().await;
        for (key, status, fixture) in answers {
            google.on(key, *status, fixture);
        }
        let address = connect(&ctx).await;
        assert_eq!(back(&ctx, &consent(&address)).await, expected);
        assert_eq!(
            audit_outcomes(&ctx.db.pool).await,
            [(
                "live.youtube_connect".to_owned(),
                "youtube:channel".to_owned(),
                "failed".to_owned()
            )],
            "{expected}"
        );
        assert_eq!(stored_channels(&ctx).await, 0);
    }
}

#[tokio::test]
async fn disconnecting_revokes_the_token_and_forgets_the_channel() {
    let (ctx, google) = with_youtube().await;
    google.on("POST /token", 200, "token-exchange.json");
    google.on("GET /youtube/v3/channels", 200, "channels-mine.json");
    let address = connect(&ctx).await;
    assert_eq!(back(&ctx, &consent(&address)).await, "youtube=connected");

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
    // The admin app's old callback (D-79) is gone.
    let old = ctx
        .post(
            OLD_CALLBACK,
            Some(json!({ "code": "fake-code", "state": "fake-state" })),
        )
        .await;
    assert!(
        matches!(
            old.status,
            StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED
        ),
        "{}",
        old.status
    );
}
