//! Lab sessions on core-api (step 13, W1): access, the limits of D-121 (403, 409, 429, 503) with
//! their codes (D-165), extend, stop, the admin interface and the event stream. No environment is
//! touched here: the orchestrator's part is played by updating rows.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use catalog::PgCatalog;
use catalog::testing::{CreatedCourse, NewCourse, insert_course};
use http_body_util::BodyExt as _;
use labs::app::{LabSettings, LabsAdmin, LabsConfig};
use labs::events::{LabEventKind, LabNudge};
use labs::keys::RedisKeys;
use labs::session::SessionState;
use labs::{LabsPorts, LabsRedis, LabsState};
use learning::PgLearning;
use learning::app::{ConfirmedEmail, Entitlements};
use platform::auth::AuthUser;
use platform::error::ApiResult;
use platform::testing::{TestClient, TestDb, TestIssuer, TestResponse, test_db};
use platform::vocab::Plan;
use serde_json::{Value, json};
use tower::ServiceExt as _;
use uuid::Uuid;

struct Pro;

#[async_trait::async_trait]
impl Entitlements for Pro {
    async fn plan(&self, _user: Uuid) -> anyhow::Result<Plan> {
        Ok(Plan::Pro)
    }
}

/// The token's claim decides (the identity provider is not part of these tests).
struct FromToken;

#[async_trait::async_trait]
impl ConfirmedEmail for FromToken {
    async fn confirmed(&self, user: &AuthUser) -> ApiResult<bool> {
        Ok(user.email_verified)
    }
}

fn lab_spec(id: &str) -> Value {
    json!({
        "id": id, "version": 1, "title": "Xizmat nega qulagan?", "kind": "linux",
        "description": "[TAVSIF]",
        "resources": {"cpu": "1", "memory": "1Gi", "ttl_minutes": 45, "extend_minutes": 15,
                      "max_extends": 2},
        "seed": {"error_id": "ERR-{rand:5}"},
        "setup": [{"stop_service": "payment-api"}],
        "tasks": [
            {"id": "t1", "text": "[VAZIFA 1]", "checks": ["found-cause"]},
            {"id": "t2", "text": "[VAZIFA 2]", "checks": ["fixed"]}
        ],
        "checks": [
            {"id": "found-cause", "type": "answer", "prompt": "Xato ID",
             "expect": "{error_id}", "points": 40},
            {"id": "fixed", "type": "service", "unit": "payment-api",
             "expect": {"active": true}, "points": 60}
        ],
        "hints": ["[MASLAHAT]"],
        "pass_points": 80
    })
}

fn playground_spec(id: &str) -> Value {
    json!({
        "id": id, "version": 1, "title": "Kubernetes maydoni", "kind": "k8s", "playground": true,
        "category": "Kubernetes",
        "resources": {"cpu": "1", "memory": "1Gi", "ttl_minutes": 30}
    })
}

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    router: axum::Router,
    state: LabsState,
    keys: RedisKeys,
    redis: redis::aio::ConnectionManager,
    user: Uuid,
    token: String,
    course: CreatedCourse,
    lesson: Uuid,
}

async fn setup() -> Ctx {
    let db = test_db(&[&catalog::MIGRATOR, &learning::MIGRATOR, &labs::MIGRATOR]).await;
    let redis = platform::testing::redis().await;
    let prefix = format!("t{}", Uuid::new_v4().simple());
    let state = LabsState::new(
        LabsConfig::default(),
        db.pool.clone(),
        LabsRedis {
            connection: redis.clone(),
            client: redis::Client::open(platform::testing::redis_url().await).unwrap(),
            prefix: prefix.clone(),
        },
        LabsPorts {
            catalog: Arc::new(PgCatalog::new(db.pool.clone())),
            learning: Arc::new(PgLearning::new(db.pool.clone())),
            entitlements: Arc::new(Pro),
            email: Arc::new(FromToken),
        },
        "kubesec-admin",
    );
    let issuer = TestIssuer::default();
    let (router, _) = labs::router().with_state(state.clone()).split_for_parts();
    let router = router.layer(platform::auth::layer(issuer.authenticator()));
    let client = TestClient::new(router.clone());
    let user = Uuid::now_v7();
    let token = issuer.token(user, &["student"]);
    let course = insert_course(&db.pool, &NewCourse::sample("labs-course")).await;
    // The sample course's third lesson is its lab.
    let lesson = course.lesson_ids[2];
    sqlx::query("UPDATE catalog.lessons SET lab_template = 'logs-find-crash' WHERE id = $1")
        .bind(lesson)
        .execute(&db.pool)
        .await
        .unwrap();
    for (id, spec, playground) in [
        ("logs-find-crash", lab_spec("logs-find-crash"), false),
        ("k8s-play", playground_spec("k8s-play"), true),
    ] {
        sqlx::query(
            "INSERT INTO labs.templates (id, version, status, kind, title, playground, source, \
             spec, published_at) VALUES ($1, 1, 'published', $2, $3, $4, '', $5, now())",
        )
        .bind(id)
        .bind(spec["kind"].as_str().unwrap())
        .bind(spec["title"].as_str().unwrap())
        .bind(playground)
        .bind(&spec)
        .execute(&db.pool)
        .await
        .unwrap();
    }
    Ctx {
        db,
        issuer,
        client,
        router,
        state,
        keys: RedisKeys::new(prefix),
        redis,
        user,
        token,
        course,
        lesson,
    }
}

impl Ctx {
    async fn enroll(&self, user: Uuid) {
        sqlx::query("INSERT INTO learning.enrollments (user_id, course_id) VALUES ($1, $2)")
            .bind(user)
            .bind(self.course.id)
            .execute(&self.db.pool)
            .await
            .unwrap();
    }

    async fn start_as(&self, token: &str, body: Value) -> TestResponse {
        self.client
            .json(
                Method::POST,
                "/api/v1/labs/sessions",
                Some(token),
                Some(body),
            )
            .await
    }

    async fn start(&self) -> TestResponse {
        self.start_as(
            &self.token,
            json!({"templateId": "logs-find-crash", "lessonId": self.lesson}),
        )
        .await
    }

    async fn post(&self, uri: &str) -> TestResponse {
        self.client
            .json(Method::POST, uri, Some(&self.token), None)
            .await
    }

    /// Plays the orchestrator: the session is ready and expires in `minutes`.
    async fn make_ready(&self, id: &str, minutes: i64) {
        sqlx::query(
            "UPDATE labs.sessions SET state = 'ready', provisioning_at = now(), \
             ready_at = now(), expires_at = now() + make_interval(mins => $2::int) \
             WHERE id = $1::uuid",
        )
        .bind(id)
        .bind(minutes)
        .execute(&self.db.pool)
        .await
        .unwrap();
    }

    async fn sql(&self, query: &'static str) {
        sqlx::query(query).execute(&self.db.pool).await.unwrap();
    }

    async fn publish(&self, kind: LabEventKind, session: Uuid) {
        let nudge = LabNudge {
            kind,
            session_id: session,
            check_run_id: None,
            minutes_left: None,
        };
        labs::events::publish(&mut self.redis.clone(), &self.keys, &nudge)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_lesson_lab_starts_queued_and_shows_on_the_lesson() {
    let ctx = setup().await;
    let cards = ctx
        .client
        .get(
            &format!("/api/v1/lessons/{}/labs", ctx.lesson),
            Some(&ctx.token),
        )
        .await;
    assert_eq!(cards.status, StatusCode::NOT_FOUND, "not enrolled");
    ctx.enroll(ctx.user).await;

    let cards = ctx
        .client
        .get(
            &format!("/api/v1/lessons/{}/labs", ctx.lesson),
            Some(&ctx.token),
        )
        .await;
    assert_eq!(cards.status, StatusCode::OK);
    assert_eq!(cards.json[0]["templateId"], "logs-find-crash");
    assert_eq!(cards.json[0]["maxPoints"], 100);
    assert_eq!(cards.json[0]["session"], Value::Null);
    assert_eq!(cards.json[0]["tasks"][0]["checks"][0]["prompt"], "Xato ID");
    // A check without a title is named for its type, in the request's language (Uzbek without
    // one); an answer check is named by its prompt, as written.
    assert_eq!(
        cards.json[0]["tasks"][1]["checks"][0]["title"],
        "payment-api xizmati holati"
    );
    let russian = ctx
        .client
        .in_language("ru")
        .get(
            &format!("/api/v1/lessons/{}/labs", ctx.lesson),
            Some(&ctx.token),
        )
        .await;
    assert_eq!(
        russian.json[0]["tasks"][1]["checks"][0]["title"],
        "Состояние службы payment-api"
    );
    assert_eq!(russian.json[0]["tasks"][0]["checks"][0]["title"], "Xato ID");

    let started = ctx.start().await;
    assert_eq!(started.status, StatusCode::CREATED, "{}", started.json);
    let session = &started.json;
    assert_eq!(session["state"], "queued");
    assert_eq!(session["queuePosition"], 1);
    assert_eq!(session["purpose"], "lesson");
    assert_eq!(session["lessonId"], json!(ctx.lesson));
    assert_eq!(session["passPoints"], 80);
    assert_eq!(session["tasks"][1]["checks"][0]["status"], "pending");
    let text = session.to_string();
    for secret in [
        "{error_id}",
        "ERR-",
        "payment-api\",\"expect",
        "environment",
        "pool",
    ] {
        assert!(!text.contains(secret), "{secret} leaked: {text}");
    }

    let cards = ctx
        .client
        .get(
            &format!("/api/v1/lessons/{}/labs", ctx.lesson),
            Some(&ctx.token),
        )
        .await;
    assert_eq!(cards.json[0]["session"]["id"], session["id"]);
    let mine = ctx
        .client
        .get("/api/v1/me/labs/sessions?live=true", Some(&ctx.token))
        .await;
    assert_eq!(mine.json.as_array().unwrap().len(), 1);

    // Another learner neither sees it nor stops it.
    let other = ctx.issuer.token(Uuid::now_v7(), &["student"]);
    let id = session["id"].as_str().unwrap();
    for (method, uri) in [
        (Method::GET, format!("/api/v1/labs/sessions/{id}")),
        (Method::POST, format!("/api/v1/labs/sessions/{id}/stop")),
        (Method::POST, format!("/api/v1/labs/sessions/{id}/extend")),
    ] {
        let res = ctx.client.json(method, &uri, Some(&other), None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{uri}");
    }
    // An administrator reads it.
    let admin = ctx.issuer.token(Uuid::now_v7(), &["kubesec-admin"]);
    let res = ctx
        .client
        .get(&format!("/api/v1/labs/sessions/{id}"), Some(&admin))
        .await;
    assert_eq!(res.status, StatusCode::OK);
}

/// A refusal with its status and its specific code (D-165), which the problem's `type` ends in.
#[track_caller]
fn refused(res: &TestResponse, status: StatusCode, code: &str) {
    assert_eq!(res.status, status, "{code}: {}", res.json);
    assert_eq!(res.json["code"], code, "{}", res.json);
    let kind = res.json["type"].as_str().unwrap();
    assert!(kind.ends_with(&format!("/{code}")), "{kind}");
}

#[tokio::test]
async fn the_limits_answer_403_404_409_422_429_and_503_with_their_codes() {
    let ctx = setup().await;
    ctx.enroll(ctx.user).await;

    let mut claims = ctx.issuer.claims(ctx.user, &["student"]);
    claims["email_verified"] = json!(false);
    let unverified = ctx.issuer.sign(&claims);
    let res = ctx
        .start_as(
            &unverified,
            json!({"templateId": "logs-find-crash", "lessonId": ctx.lesson}),
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    assert_eq!(res.json["code"], "email-unverified");

    let res = ctx
        .start_as(&ctx.token, json!({"templateId": "logs-find-crash"}))
        .await;
    refused(
        &res,
        StatusCode::UNPROCESSABLE_ENTITY,
        "lab-lesson-required",
    );
    let res = ctx
        .start_as(
            &ctx.token,
            json!({"templateId": "k8s-play", "lessonId": ctx.lesson}),
        )
        .await;
    refused(
        &res,
        StatusCode::UNPROCESSABLE_ENTITY,
        "lab-lesson-mismatch",
    );
    let res = ctx
        .start_as(&ctx.token, json!({"templateId": "no-such-lab"}))
        .await;
    refused(&res, StatusCode::NOT_FOUND, "not-found");
    // A template with a draft only (an import an administrator has not published yet).
    sqlx::query(
        "INSERT INTO labs.templates (id, version, status, kind, title, playground, source, spec) \
         VALUES ('draft-play', 1, 'draft', 'k8s', 'Qoralama', true, '', $1)",
    )
    .bind(playground_spec("draft-play"))
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    let res = ctx
        .start_as(&ctx.token, json!({"templateId": "draft-play"}))
        .await;
    refused(&res, StatusCode::NOT_FOUND, "lab-template-unpublished");

    assert_eq!(ctx.start().await.status, StatusCode::CREATED);
    let res = ctx.start().await;
    refused(&res, StatusCode::CONFLICT, "lab-active-exists");

    // Daily minutes: another learner who used 90 minutes today.
    let tired = Uuid::now_v7();
    ctx.enroll(tired).await;
    sqlx::query(
        "INSERT INTO labs.usage (user_id, day, seconds) \
         VALUES ($1, (now() AT TIME ZONE 'UTC')::date, 5400)",
    )
    .bind(tired)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    let res = ctx
        .start_as(
            &ctx.issuer.token(tired, &["student"]),
            json!({"templateId": "k8s-play"}),
        )
        .await;
    refused(&res, StatusCode::TOO_MANY_REQUESTS, "lab-daily-limit");

    // The queue: one queued session already, a queue of one, no pool capacity known.
    let settings = LabSettings {
        max_queue: 1,
        ..LabSettings::conservative()
    };
    ctx.state.update_settings(settings.clone()).await.unwrap();
    let fresh = ctx.issuer.token(Uuid::now_v7(), &["student"]);
    let res = ctx
        .start_as(&fresh, json!({"templateId": "k8s-play"}))
        .await;
    refused(&res, StatusCode::SERVICE_UNAVAILABLE, "lab-queue-full");
    // A pool with room lets it through (the orchestrator takes it at once).
    ctx.sql(
        "INSERT INTO labs.pools (name, kind, healthy, environments, capacity) \
         VALUES ('fake-pool', 'k8s', true, 0, 4)",
    )
    .await;
    let res = ctx
        .start_as(&fresh, json!({"templateId": "k8s-play"}))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.json);
    assert_eq!(res.json["purpose"], "playground");

    // The kill switch: new sessions 503, queued ones stopped with reason `paused`.
    ctx.state
        .update_settings(LabSettings {
            paused: true,
            ..settings
        })
        .await
        .unwrap();
    let res = ctx
        .start_as(
            &ctx.issuer.token(Uuid::now_v7(), &["student"]),
            json!({"templateId": "k8s-play"}),
        )
        .await;
    refused(&res, StatusCode::SERVICE_UNAVAILABLE, "lab-paused");
    let reasons: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT state, end_reason FROM labs.sessions ORDER BY queued_at")
            .fetch_all(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(
        reasons,
        vec![("stopped".to_owned(), Some("paused".to_owned())); 2]
    );
}

#[tokio::test]
async fn extend_adds_minutes_until_none_are_left_and_never_after_a_pass() {
    let ctx = setup().await;
    ctx.enroll(ctx.user).await;
    let started = ctx.start().await;
    let id = started.json["id"].as_str().unwrap().to_owned();
    let extend = format!("/api/v1/labs/sessions/{id}/extend");
    refused(
        &ctx.post(&extend).await,
        StatusCode::CONFLICT,
        "lab-not-usable",
    );

    ctx.make_ready(&id, 30).await;
    let before = ctx
        .client
        .get(&format!("/api/v1/labs/sessions/{id}"), Some(&ctx.token))
        .await;
    assert_eq!(before.json["extendsLeft"], 2);
    let res = ctx.post(&extend).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.json);
    assert_eq!(res.json["extendsLeft"], 1);
    let parse = |v: &Value| {
        time::OffsetDateTime::parse(
            v.as_str().unwrap(),
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap()
    };
    let added = parse(&res.json["expiresAt"]) - parse(&before.json["expiresAt"]);
    assert_eq!(added.whole_minutes(), 15);

    // 90 daily minutes, 60 of them used by an earlier session: the next extension is cut to the
    // 30 minutes left, which this session (30 + 15 minutes) already holds.
    sqlx::query(
        "INSERT INTO labs.usage (user_id, day, seconds) \
         VALUES ($1, (now() AT TIME ZONE 'UTC')::date, 3600)",
    )
    .bind(ctx.user)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    refused(
        &ctx.post(&extend).await,
        StatusCode::TOO_MANY_REQUESTS,
        "lab-daily-limit",
    );
    ctx.sql("DELETE FROM labs.usage").await;
    assert_eq!(ctx.post(&extend).await.status, StatusCode::OK);
    refused(
        &ctx.post(&extend).await,
        StatusCode::CONFLICT,
        "lab-no-extensions",
    );

    sqlx::query("UPDATE labs.sessions SET state = 'passed', passed_at = now() WHERE id = $1::uuid")
        .bind(&id)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    let res = ctx.post(&extend).await;
    refused(&res, StatusCode::CONFLICT, "lab-passed");
    let detail = labs::texts::passed_cannot_extend().render(platform::i18n::Locale::Uz);
    assert_eq!(res.json["detail"], detail.as_str());
}

#[tokio::test]
async fn stop_ends_the_session_once_and_counts_its_minutes() {
    let ctx = setup().await;
    ctx.enroll(ctx.user).await;
    let started = ctx.start().await;
    let id = started.json["id"].as_str().unwrap().to_owned();
    ctx.make_ready(&id, 45).await;
    sqlx::query(
        "UPDATE labs.sessions SET ready_at = now() - interval '10 minutes' WHERE id = $1::uuid",
    )
    .bind(&id)
    .execute(&ctx.db.pool)
    .await
    .unwrap();

    let stop = format!("/api/v1/labs/sessions/{id}/stop");
    let res = ctx.post(&stop).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json["state"], "stopped");
    assert_eq!(res.json["endReason"], "stopped");
    assert_eq!(res.json["expiresAt"], Value::Null);
    let again = ctx.post(&stop).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.json["endedAt"], res.json["endedAt"], "unchanged");

    let seconds: i32 =
        sqlx::query_scalar("SELECT sum(seconds)::int FROM labs.usage WHERE user_id = $1")
            .bind(ctx.user)
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    assert!((600..610).contains(&seconds), "{seconds}");
    // The live-session limit is free again.
    assert_eq!(ctx.start().await.status, StatusCode::CREATED);
}

#[tokio::test]
async fn admin_interface_lists_stops_test_runs_and_pauses() {
    let ctx = setup().await;
    ctx.enroll(ctx.user).await;
    let started = ctx.start().await;
    let id: Uuid = started.json["id"].as_str().unwrap().parse().unwrap();

    let overview = ctx.state.overview().await.unwrap();
    assert_eq!(overview.settings, LabSettings::conservative());
    let queued = overview
        .sessions_by_state
        .iter()
        .find(|c| c.state == SessionState::Queued)
        .unwrap();
    assert_eq!(queued.count, 1);
    assert_eq!(overview.active_sessions[0].id, id);
    assert_eq!(overview.active_sessions[0].title, "Xizmat nega qulagan?");
    assert_eq!(overview.templates.len(), 2);

    let listed = ctx
        .state
        .sessions(Some(SessionState::Queued))
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert!(
        ctx.state
            .sessions(Some(SessionState::Ready))
            .await
            .unwrap()
            .is_empty()
    );

    let stopped = ctx
        .state
        .stop(id, platform::i18n::Locale::Uz)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stopped.state, SessionState::Stopped);
    assert!(
        ctx.state
            .stop(id, platform::i18n::Locale::Uz)
            .await
            .unwrap()
            .is_none(),
        "not live"
    );

    // A test run skips the daily minutes, not the live-session limit.
    let admin = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO labs.usage (user_id, day, seconds) \
         VALUES ($1, (now() AT TIME ZONE 'UTC')::date, 999999)",
    )
    .bind(admin)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    let run = ctx
        .state
        .test_run("logs-find-crash", 1, admin, platform::i18n::Locale::Uz)
        .await
        .unwrap();
    assert_eq!(run.purpose.as_str(), "test_run");
    let again = ctx
        .state
        .test_run("logs-find-crash", 1, admin, platform::i18n::Locale::Uz)
        .await
        .unwrap_err();
    let again = again.downcast_ref::<platform::error::ApiError>().unwrap();
    assert_eq!(
        (again.status(), again.code()),
        (StatusCode::CONFLICT, "lab-active-exists")
    );
    let missing = ctx
        .state
        .test_run("logs-find-crash", 9, admin, platform::i18n::Locale::Uz)
        .await
        .unwrap_err();
    assert!(matches!(
        missing.downcast_ref::<platform::error::ApiError>(),
        Some(platform::error::ApiError::NotFound(_))
    ));
    let bad = ctx
        .state
        .update_settings(LabSettings {
            max_active_per_user: 0,
            ..LabSettings::conservative()
        })
        .await
        .unwrap_err();
    assert!(matches!(
        bad.downcast_ref::<platform::error::ApiError>(),
        Some(platform::error::ApiError::Validation(_))
    ));
}

#[tokio::test]
async fn playgrounds_are_listed_and_start_without_a_lesson() {
    let ctx = setup().await;
    let res = ctx
        .client
        .get("/api/v1/labs/playgrounds", Some(&ctx.token))
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.json,
        json!([{"templateId": "k8s-play", "title": "Kubernetes maydoni", "description": "",
                "kind": "k8s", "category": "Kubernetes", "plan": "free", "ttlMinutes": 30,
                "locale": "uz", "localeFallback": false}])
    );
    let res = ctx
        .start_as(&ctx.token, json!({"templateId": "k8s-play"}))
        .await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(res.json["tasks"], json!([]));
}

/// Reads the next server-sent event (or comment) from a streaming body.
async fn next_event(body: &mut Body, buffer: &mut String) -> Option<(String, Value)> {
    loop {
        if let Some(end) = buffer.find("\n\n") {
            let block: String = buffer.drain(..end + 2).collect();
            let mut kind = String::new();
            let mut data = String::new();
            for line in block.lines() {
                if let Some(v) = line.strip_prefix("event: ") {
                    kind = v.to_owned();
                } else if let Some(v) = line.strip_prefix("data: ") {
                    data.push_str(v);
                }
            }
            if kind.is_empty() {
                continue; // a keep-alive comment
            }
            return Some((kind, serde_json::from_str(&data).unwrap()));
        }
        let frame = tokio::time::timeout(Duration::from_secs(5), body.frame())
            .await
            .expect("an event within 5 s")?
            .unwrap();
        if let Ok(data) = frame.into_data() {
            buffer.push_str(std::str::from_utf8(&data).unwrap());
        }
    }
}

#[tokio::test]
async fn the_event_stream_sends_a_snapshot_then_each_change_until_the_end() {
    let ctx = setup().await;
    ctx.enroll(ctx.user).await;
    let started = ctx.start().await;
    let id: Uuid = started.json["id"].as_str().unwrap().parse().unwrap();

    let other = ctx.issuer.token(Uuid::now_v7(), &["student"]);
    let res = ctx
        .client
        .get(&format!("/api/v1/labs/sessions/{id}/events"), Some(&other))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    let request = Request::builder()
        .uri(format!("/api/v1/labs/sessions/{id}/events"))
        .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
        .body(Body::empty())
        .unwrap();
    let response = ctx.router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/event-stream")
    );
    let mut body = response.into_body();
    let mut buffer = String::new();

    let (kind, event) = next_event(&mut body, &mut buffer).await.unwrap();
    assert_eq!(kind, "snapshot");
    assert_eq!(event["session"]["state"], "queued");
    assert!(buffer.is_empty() || !buffer.contains("error_id"));

    // The orchestrator moves it on and nudges; another session's nudge is not sent here.
    ctx.publish(LabEventKind::State, Uuid::now_v7()).await;
    ctx.make_ready(&id.to_string(), 45).await;
    ctx.publish(LabEventKind::State, id).await;
    let (kind, event) = next_event(&mut body, &mut buffer).await.unwrap();
    assert_eq!(kind, "state");
    assert_eq!(event["kind"], "state");
    assert_eq!(event["session"]["state"], "ready");
    assert!(event["session"]["expiresAt"].is_string());

    // Extending through the API nudges by itself.
    let res = ctx
        .post(&format!("/api/v1/labs/sessions/{id}/extend"))
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let (kind, _) = next_event(&mut body, &mut buffer).await.unwrap();
    assert_eq!(kind, "extended");

    // Stopping ends the stream after the `ended` event.
    ctx.post(&format!("/api/v1/labs/sessions/{id}/stop")).await;
    let (kind, event) = next_event(&mut body, &mut buffer).await.unwrap();
    assert_eq!(kind, "ended");
    assert_eq!(event["session"]["state"], "stopped");
    assert!(next_event(&mut body, &mut buffer).await.is_none(), "closed");
}
