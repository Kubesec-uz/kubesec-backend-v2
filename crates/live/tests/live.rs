//! Live lessons: planning, going on air, joining, rights, and failures of the provider.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use live::app::LiveAdmin as _;
use live::domain::{LiveProviderKind, Transition};
use live::fake::FakeLiveProvider;
use live::provider::{LiveProviderError, LiveProviders};
use live::{LiveState, PgLive};
use platform::testing::{TestClient, TestDb, TestIssuer, TestResponse, test_db};
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

const LIVE: &str = "/api/v1/live";

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    live: PgLive,
    youtube: Arc<FakeLiveProvider>,
    bbb: Arc<FakeLiveProvider>,
    teacher: Uuid,
    learner: Uuid,
}

async fn setup() -> Ctx {
    let youtube = Arc::new(FakeLiveProvider::new(LiveProviderKind::Youtube));
    let bbb = Arc::new(FakeLiveProvider::new(LiveProviderKind::Bbb));
    let providers = LiveProviders::default()
        .with(LiveProviderKind::Youtube, youtube.clone())
        .with(LiveProviderKind::Bbb, bbb.clone());
    setup_with(providers, youtube, bbb).await
}

async fn setup_with(
    providers: LiveProviders,
    youtube: Arc<FakeLiveProvider>,
    bbb: Arc<FakeLiveProvider>,
) -> Ctx {
    let db = test_db(&[&accounts::MIGRATOR, &live::MIGRATOR]).await;
    let store = PgLive::new(db.pool.clone(), providers);
    let accounts = Arc::new(accounts::PgAccounts::new(db.pool.clone()));
    let issuer = TestIssuer::default();
    let (router, _) = live::router()
        .with_state(LiveState::new(
            store.clone(),
            accounts,
            Arc::new(classroom::PgClassroom::new(db.pool.clone())),
        ))
        .split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    Ctx {
        teacher: profile(&db, "[OʻQITUVCHI]").await,
        learner: profile(&db, "[TALABA]").await,
        db,
        issuer,
        client,
        live: store,
        youtube,
        bbb,
    }
}

async fn profile(db: &TestDb, name: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO accounts.profiles (id, display_name) VALUES ($1, $2)")
        .bind(id)
        .bind(name)
        .execute(&db.pool)
        .await
        .unwrap();
    id
}

fn in_days(days: i64) -> String {
    platform::time_fmt::rfc3339(OffsetDateTime::now_utc() + Duration::days(days))
}

fn draft(provider: &str) -> Value {
    json!({"title": " [JONLI DARS] ", "startsAt": in_days(2), "durationMin": 90, "provider": provider})
}

impl Ctx {
    async fn teacher(&self, method: Method, uri: &str, body: Option<Value>) -> TestResponse {
        let token = self.issuer.token(self.teacher, &["teacher"]);
        self.client.json(method, uri, Some(&token), body).await
    }

    async fn learner(&self, uri: &str) -> TestResponse {
        let token = self.issuer.token(self.learner, &["student"]);
        self.client.get(uri, Some(&token)).await
    }

    /// Plans a lesson and returns its address.
    async fn planned(&self, provider: &str) -> String {
        let made = self
            .teacher(Method::POST, LIVE, Some(draft(provider)))
            .await;
        assert_eq!(made.status, StatusCode::CREATED, "{}", made.json);
        format!("{LIVE}/{}", made.json["id"].as_str().unwrap())
    }

    async fn post(&self, uri: &str) -> TestResponse {
        self.teacher(Method::POST, uri, None).await
    }
}

#[tokio::test]
async fn a_lesson_goes_on_air_and_ends() {
    let ctx = setup().await;
    let options = ctx
        .teacher(Method::GET, &format!("{LIVE}/providers"), None)
        .await;
    assert_eq!(
        options.json,
        json!([{"provider": "youtube", "available": true}, {"provider": "bbb", "available": true}])
    );

    let uri = ctx.planned("bbb").await;
    assert!(ctx.bbb.calls().is_empty(), "planning stays in our database");
    let seen = ctx.learner(LIVE).await.json;
    assert_eq!(seen.as_array().unwrap().len(), 1);
    assert_eq!(seen[0]["title"], "[JONLI DARS]");
    assert_eq!(seen[0]["provider"], "bbb");
    assert_eq!(seen[0]["state"], "scheduled");
    assert_eq!(seen[0]["teacherName"], "[OʻQITUVCHI]");
    assert_eq!(seen[0]["mine"], false);
    let early = ctx.learner(&format!("{uri}/join")).await;
    assert_eq!(early.status, StatusCode::CONFLICT);

    let started = ctx.post(&format!("{uri}/start")).await;
    assert_eq!(started.status, StatusCode::OK, "{}", started.json);
    assert_eq!(started.json["state"], "live");
    assert!(started.json["startedAt"].is_string());
    assert_eq!(started.json["mine"], true);
    assert_eq!(ctx.bbb.calls(), ["create", "status", "start"]);
    assert!(ctx.youtube.calls().is_empty());
    let twice = ctx.post(&format!("{uri}/start")).await;
    assert_eq!(twice.status, StatusCode::CONFLICT);

    let viewer = ctx.learner(&format!("{uri}/join")).await.json;
    assert_eq!(viewer["kind"], "redirect");
    let host = ctx.teacher(Method::GET, &format!("{uri}/join"), None).await;
    let (viewer, host) = (
        viewer["url"].as_str().unwrap(),
        host.json["url"].as_str().unwrap(),
    );
    assert!(viewer.ends_with(&format!("/viewer/{}", ctx.learner)));
    assert!(host.ends_with(&format!("/host/{}", ctx.teacher)));
    let unfinished = ctx.learner(&format!("{uri}/recording")).await;
    assert_eq!(unfinished.status, StatusCode::CONFLICT);

    let ended = ctx.post(&format!("{uri}/end")).await;
    assert_eq!(ended.json["state"], "ended");
    let late = ctx.learner(&format!("{uri}/join")).await;
    assert_eq!(late.status, StatusCode::CONFLICT);
    let recording = ctx.learner(&format!("{uri}/recording")).await;
    assert!(recording.json["url"].is_string());
    for step in ["start", "end", "cancel"] {
        let again = ctx.post(&format!("{uri}/{step}")).await;
        assert_eq!(again.status, StatusCode::CONFLICT, "{step}");
    }
}

#[tokio::test]
async fn youtube_lessons_are_embedded() {
    let ctx = setup().await;
    let uri = ctx.planned("youtube").await;
    ctx.post(&format!("{uri}/start")).await;
    let join = ctx.learner(&format!("{uri}/join")).await;
    assert_eq!(join.json["kind"], "embed");
    assert!(ctx.bbb.calls().is_empty());
}

#[tokio::test]
async fn only_teachers_plan_and_only_their_own_lessons_change() {
    let ctx = setup().await;
    let uri = ctx.planned("bbb").await;
    assert_eq!(
        ctx.client.get(LIVE, None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let student = ctx.issuer.token(ctx.learner, &["student"]);
    let colleague = ctx.issuer.token(ctx.learner, &["teacher"]);
    let plan = ctx
        .client
        .json(Method::POST, LIVE, Some(&student), Some(draft("bbb")))
        .await;
    assert_eq!(plan.status, StatusCode::FORBIDDEN);
    for token in [&student, &colleague] {
        let patch = json!({"title": "Boshqa"});
        let changed = ctx
            .client
            .json(Method::PATCH, &uri, Some(token), Some(patch))
            .await;
        assert_eq!(changed.status, StatusCode::FORBIDDEN);
        for step in ["start", "end", "cancel"] {
            let uri = format!("{uri}/{step}");
            let done = ctx.client.json(Method::POST, &uri, Some(token), None).await;
            assert_eq!(done.status, StatusCode::FORBIDDEN, "{step}");
        }
    }
    assert!(ctx.bbb.calls().is_empty());
}

#[tokio::test]
async fn a_planned_lesson_can_change_its_provider() {
    let ctx = setup().await;
    let uri = ctx.planned("bbb").await;
    let patch = async |body: Value| ctx.teacher(Method::PATCH, &uri, Some(body)).await;
    let changed = patch(json!({"provider": "youtube", "title": "Yangi", "durationMin": 45})).await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.json);
    assert_eq!(changed.json["provider"], "youtube");
    assert_eq!(changed.json["title"], "Yangi");
    assert_eq!(changed.json["durationMin"], 45);

    for (field, value) in [
        ("title", json!("  ")),
        ("title", json!("a".repeat(201))),
        ("startsAt", json!(in_days(-1))),
        ("durationMin", json!(4)),
        ("durationMin", json!(601)),
    ] {
        let refused = patch(json!({ field: value })).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(refused.json["errors"][0]["field"], field);
        let mut body = draft("bbb");
        body[field] = value;
        let refused = ctx.teacher(Method::POST, LIVE, Some(body)).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let unknown = ctx
        .teacher(Method::POST, LIVE, Some(draft("zoom")))
        .await
        .status;
    assert!(unknown.is_client_error());

    // The start fails after the session was made: from then on the provider is fixed.
    ctx.youtube
        .fail_next(LiveProviderError::Rejected("quota".to_owned()));
    let refused = ctx.post(&format!("{uri}/start")).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    let moved = patch(json!({"provider": "bbb"})).await;
    assert_eq!(moved.status, StatusCode::OK, "nothing was created yet");
    let id: Uuid = uri.rsplit('/').next().unwrap().parse().unwrap();
    ctx.live.at_provider(id, Transition::Start).await.unwrap();
    let moved = patch(json!({"provider": "youtube"})).await;
    assert_eq!(moved.status, StatusCode::CONFLICT);
    assert_eq!(
        patch(json!({"provider": "bbb"})).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_failed_start_can_be_repeated() {
    let ctx = setup().await;
    let uri = ctx.planned("bbb").await;
    let outage = || LiveProviderError::Unavailable(std::io::Error::other("down").into());
    let start = format!("{uri}/start");
    ctx.bbb.fail_next(outage());
    assert_eq!(
        ctx.post(&start).await.status,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(ctx.learner(&uri).await.json["state"], "scheduled");

    // The provider went on air, but the process died before it recorded that.
    let id: Uuid = uri.rsplit('/').next().unwrap().parse().unwrap();
    ctx.live.at_provider(id, Transition::Start).await.unwrap();
    assert_eq!(ctx.learner(&uri).await.json["state"], "scheduled");
    assert_eq!(ctx.post(&start).await.json["state"], "live");
    let calls = ctx.bbb.calls();
    let count = |name| calls.iter().filter(|call| **call == name).count();
    assert_eq!((count("create"), count("start")), (2, 1), "{calls:?}");

    ctx.bbb.fail_next(outage());
    let end = format!("{uri}/end");
    assert_eq!(ctx.post(&end).await.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(ctx.learner(&uri).await.json["state"], "live");
    // The provider has forgotten the session: then there is nothing left to end.
    ctx.bbb.fail_next(LiveProviderError::NotFound);
    assert_eq!(ctx.post(&end).await.json["state"], "ended");
}

#[tokio::test]
async fn cancelled_lessons_are_shown_to_their_teacher_only() {
    let ctx = setup().await;
    let uri = ctx.planned("bbb").await;
    assert_eq!(
        ctx.post(&format!("{uri}/cancel")).await.json["state"],
        "cancelled"
    );
    assert!(ctx.bbb.calls().is_empty(), "there was no session to end");
    assert_eq!(ctx.learner(LIVE).await.json, json!([]));
    let own = ctx.teacher(Method::GET, LIVE, None).await.json;
    assert_eq!(own[0]["state"], "cancelled");

    // With a session, cancelling ends it at the provider too.
    let uri = ctx.planned("bbb").await;
    let id: Uuid = uri.rsplit('/').next().unwrap().parse().unwrap();
    ctx.live.at_provider(id, Transition::Start).await.unwrap();
    ctx.post(&format!("{uri}/cancel")).await;
    assert_eq!(ctx.bbb.calls().last(), Some(&"end"));
}

#[tokio::test]
async fn a_provider_that_the_server_does_not_have_is_refused() {
    let fake = |kind| Arc::new(FakeLiveProvider::new(kind));
    let (youtube, bbb) = (fake(LiveProviderKind::Youtube), fake(LiveProviderKind::Bbb));
    let only_bbb = LiveProviders::default().with(LiveProviderKind::Bbb, bbb.clone());
    let ctx = setup_with(only_bbb, youtube, bbb).await;
    let options = ctx
        .teacher(Method::GET, &format!("{LIVE}/providers"), None)
        .await;
    assert_eq!(
        options.json[0],
        json!({"provider": "youtube", "available": false})
    );
    let refused = ctx
        .teacher(Method::POST, LIVE, Some(draft("youtube")))
        .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(refused.json["errors"][0]["field"], "provider");
    assert_eq!(refused.json["errors"][0]["code"], "unavailable");

    // Planned while the provider was set up, started after it was removed.
    let uri = ctx.planned("bbb").await;
    sqlx::query("UPDATE live.lectures SET provider = 'youtube'")
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    let start = ctx.post(&format!("{uri}/start")).await;
    assert_eq!(start.status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn the_schedule_shows_a_period() {
    let ctx = setup().await;
    ctx.planned("bbb").await;
    let list = async |query: String| ctx.learner(&format!("{LIVE}?{query}")).await;
    let count = async |query: String| list(query).await.json.as_array().unwrap().len();
    assert_eq!(
        count(format!("from={}&to={}", in_days(1), in_days(3))).await,
        1
    );
    assert_eq!(
        count(format!("from={}&to={}", in_days(3), in_days(5))).await,
        0
    );
    assert_eq!(count(format!("to={}", in_days(1))).await, 0);
    for query in [
        format!("from={}&to={}", in_days(3), in_days(1)),
        format!("from={}&to={}", in_days(0), in_days(400)),
    ] {
        assert_eq!(list(query).await.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    assert_eq!(
        list("from=ertaga".to_owned()).await.status,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn a_recording_is_marked_ready_once_and_found_by_session() {
    let ctx = setup().await;
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO live.lectures
             (id, title, teacher_id, starts_at, duration_min, state, provider,
              provider_session_id, started_at, ended_at)
         VALUES ($1, 'Yozuv', $2, now(), 60, 'ended', 'bbb', 'bbb-session-1', now(), now())",
    )
    .bind(id)
    .bind(ctx.teacher)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    let found = ctx
        .live
        .lecture_by_session(LiveProviderKind::Bbb, "bbb-session-1")
        .await
        .unwrap();
    assert_eq!(found, Some(id));
    let none = ctx
        .live
        .lecture_by_session(LiveProviderKind::Youtube, "bbb-session-1")
        .await
        .unwrap();
    assert_eq!(none, None);
    assert!(
        ctx.live
            .recording_ready(id, "https://example.test/r/1")
            .await
            .unwrap()
    );
    assert!(
        !ctx.live
            .recording_ready(id, "https://example.test/r/2")
            .await
            .unwrap()
    );
    let (state, url): (String, Option<String>) =
        sqlx::query_as("SELECT state, recording_url FROM live.lectures WHERE id = $1")
            .bind(id)
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(state, "recording_ready");
    assert_eq!(url.as_deref(), Some("https://example.test/r/1"));
}
