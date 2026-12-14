//! Learning endpoints, the progress state machine, events and `LearningQueries`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use catalog::PgCatalog;
use catalog::domain::ContentStatus;
use catalog::testing::{CreatedCourse, NewCourse, insert_course};
use learning::app::{CertificateCounter, Entitlements, LearningQueries};
use learning::{LearningState, PgLearning};
use platform::testing::{TestClient, TestDb, TestIssuer, test_db};
use platform::vocab::Plan;
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Default, Clone)]
struct FakePlans(Arc<Mutex<HashMap<Uuid, Plan>>>);

impl FakePlans {
    fn set(&self, user: Uuid, plan: Plan) {
        self.0.lock().unwrap().insert(user, plan);
    }
}

#[async_trait::async_trait]
impl Entitlements for FakePlans {
    async fn plan(&self, user: Uuid) -> anyhow::Result<Plan> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .get(&user)
            .copied()
            .unwrap_or(Plan::Free))
    }
}

struct TwoCertificates;

#[async_trait::async_trait]
impl CertificateCounter for TwoCertificates {
    async fn count(&self, _user: Uuid) -> anyhow::Result<i64> {
        Ok(2)
    }
}

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    plans: FakePlans,
    user: Uuid,
    token: String,
}

impl Ctx {
    async fn get(&self, uri: &str) -> platform::testing::TestResponse {
        self.client.get(uri, Some(&self.token)).await
    }

    async fn send(
        &self,
        method: Method,
        uri: &str,
        body: Value,
    ) -> platform::testing::TestResponse {
        self.client
            .json(method, uri, Some(&self.token), Some(body))
            .await
    }

    async fn enroll(&self, slug: &str) -> platform::testing::TestResponse {
        self.send(
            Method::POST,
            "/api/v1/enrollments",
            json!({"courseSlug": slug}),
        )
        .await
    }

    async fn progress(&self, lesson: Uuid, body: Value) -> platform::testing::TestResponse {
        self.send(
            Method::PUT,
            &format!("/api/v1/lessons/{lesson}/progress"),
            body,
        )
        .await
    }

    async fn complete(&self, lesson: Uuid) {
        let res = self.progress(lesson, json!({"status": "completed"})).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.json);
    }

    async fn events(&self) -> Vec<Value> {
        let rows: Vec<(Value,)> =
            sqlx::query_as("SELECT payload FROM learning.outbox ORDER BY created_at, id")
                .fetch_all(&self.db.pool)
                .await
                .unwrap();
        rows.into_iter().map(|(p,)| p).collect()
    }
}

async fn setup() -> Ctx {
    let db = test_db(&[&catalog::MIGRATOR, &learning::MIGRATOR]).await;
    let issuer = TestIssuer::default();
    let plans = FakePlans::default();
    let state = LearningState::new(
        PgLearning::new(db.pool.clone()),
        Arc::new(PgCatalog::new(db.pool.clone())),
        Arc::new(plans.clone()),
        Arc::new(TwoCertificates),
    );
    let (router, _) = learning::router().with_state(state).split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    let user = Uuid::now_v7();
    let token = issuer.token(user, &["student"]);
    Ctx {
        db,
        issuer,
        client,
        plans,
        user,
        token,
    }
}

async fn course(ctx: &Ctx, course: NewCourse) -> CreatedCourse {
    insert_course(&ctx.db.pool, &course).await
}

#[tokio::test]
async fn enrolment_rules() {
    let ctx = setup().await;
    course(&ctx, NewCourse::sample("free")).await;
    course(&ctx, NewCourse::sample("pro").plan(Plan::Pro)).await;
    course(
        &ctx,
        NewCourse::sample("draft").status(ContentStatus::Draft),
    )
    .await;

    let first = ctx.enroll("free").await;
    assert_eq!(first.status, StatusCode::CREATED);
    assert_eq!(first.json["courseSlug"], "free");
    assert_eq!(first.json["completedAt"], Value::Null);
    let again = ctx.enroll("free").await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.json["startedAt"], first.json["startedAt"]);

    for slug in ["draft", "missing"] {
        assert_eq!(
            ctx.enroll(slug).await.status,
            StatusCode::NOT_FOUND,
            "{slug}"
        );
    }
    let pro = ctx.enroll("pro").await;
    assert_eq!(pro.status, StatusCode::PAYMENT_REQUIRED);
    assert_eq!(pro.json["code"], "plan-required");
    ctx.plans.set(ctx.user, Plan::Team);
    assert_eq!(ctx.enroll("pro").await.status, StatusCode::CREATED);

    let anonymous = ctx
        .client
        .json(
            Method::POST,
            "/api/v1/enrollments",
            None,
            Some(json!({"courseSlug": "free"})),
        )
        .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let bad = ctx
        .send(Method::POST, "/api/v1/enrollments", json!({"slug": "free"}))
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn progress_state_machine_events_and_course_completion() {
    let ctx = setup().await;
    let c = course(&ctx, NewCourse::sample("c1")).await;
    let [video, text, lab, quiz] = c.lesson_ids[..] else {
        panic!()
    };

    // Not enrolled yet.
    let res = ctx.progress(video, json!({"status": "started"})).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    ctx.enroll("c1").await;

    let res = ctx
        .progress(
            video,
            json!({"status": "started", "secondsWatched": 40, "positionSeconds": 40}),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.json,
        json!({"lessonId": video, "status": "started", "secondsWatched": 40, "positionSeconds": 40, "completedAt": null})
    );
    let res = ctx
        .progress(video, json!({"status": "completed", "secondsWatched": 30}))
        .await;
    assert_eq!(res.json["status"], "completed");
    assert_eq!(
        res.json["secondsWatched"], 40,
        "watched time never decreases"
    );
    assert_eq!(res.json["positionSeconds"], 40);
    let completed_at = res.json["completedAt"].clone();
    assert!(completed_at.is_string());
    // Completed is final; repeating does not emit again.
    let res = ctx
        .progress(video, json!({"status": "started", "positionSeconds": 5}))
        .await;
    assert_eq!(res.json["status"], "completed");
    assert_eq!(res.json["completedAt"], completed_at);
    assert_eq!(res.json["positionSeconds"], 5);
    ctx.complete(video).await;
    assert_eq!(ctx.events().await.len(), 1);

    ctx.complete(text).await;
    ctx.complete(lab).await;
    let store = PgLearning::new(ctx.db.pool.clone());
    assert!(!store.course_completed(ctx.user, c.id).await.unwrap());
    ctx.complete(quiz).await;
    assert!(store.course_completed(ctx.user, c.id).await.unwrap());

    let events = ctx.events().await;
    assert_eq!(events.len(), 4);
    for e in &events {
        assert_eq!(e["type"], "lesson.completed");
        assert_eq!(e["version"], 1);
        assert_eq!(e["data"]["userId"], ctx.user.to_string());
        assert_eq!(e["data"]["courseId"], c.id.to_string());
    }
    let kinds: Vec<&str> = events
        .iter()
        .map(|e| e["data"]["lessonKind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["video", "text", "lab", "quiz"]);
    let completed: Vec<bool> = events
        .iter()
        .map(|e| e["data"]["courseCompleted"].as_bool().unwrap())
        .collect();
    assert_eq!(completed, [false, false, false, true]);

    let totals = store.totals(ctx.user).await.unwrap();
    assert_eq!(
        (
            totals.courses_enrolled,
            totals.courses_completed,
            totals.labs_completed
        ),
        (1, 1, 1)
    );
    assert_eq!(
        store
            .enrollment_counts(&[c.id, Uuid::now_v7()])
            .await
            .unwrap(),
        [(c.id, 1)]
    );
}

#[tokio::test]
async fn concurrent_last_lessons_complete_the_course_exactly_once() {
    let ctx = setup().await;
    let c = course(&ctx, NewCourse::sample("c1")).await;
    ctx.enroll("c1").await;
    let mut tasks = Vec::new();
    for lesson in c.lesson_ids.clone() {
        let client = ctx.client.clone();
        let token = ctx.token.clone();
        tasks.push(tokio::spawn(async move {
            client
                .json(
                    Method::PUT,
                    &format!("/api/v1/lessons/{lesson}/progress"),
                    Some(&token),
                    Some(json!({"status": "completed"})),
                )
                .await
                .status
        }));
    }
    for task in tasks {
        assert_eq!(task.await.unwrap(), StatusCode::OK);
    }
    let events = ctx.events().await;
    assert_eq!(events.len(), 4);
    let finishing = events
        .iter()
        .filter(|e| e["data"]["courseCompleted"] == true)
        .count();
    assert_eq!(finishing, 1);
}

#[tokio::test]
async fn progress_input_and_access_checks() {
    let ctx = setup().await;
    let c = course(&ctx, NewCourse::sample("c1")).await;
    let pro = course(&ctx, NewCourse::sample("pro").plan(Plan::Pro)).await;
    ctx.enroll("c1").await;

    for body in [
        json!({"status": "done"}),
        json!({"status": "started", "secondsWatched": -1}),
        json!({"status": "started", "positionSeconds": 86401}),
        json!({"status": "started", "extra": 1}),
    ] {
        let res = ctx.progress(c.lesson_ids[0], body.clone()).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
    let unknown = ctx
        .progress(Uuid::now_v7(), json!({"status": "started"}))
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    let bad_id = ctx
        .send(
            Method::PUT,
            "/api/v1/lessons/not-a-uuid/progress",
            json!({"status": "started"}),
        )
        .await;
    assert_eq!(bad_id.status, StatusCode::BAD_REQUEST);

    // Enrolled on a paid plan, then downgraded: progress and lessons need the plan again.
    ctx.plans.set(ctx.user, Plan::Pro);
    ctx.enroll("pro").await;
    ctx.plans.set(ctx.user, Plan::Free);
    let res = ctx
        .progress(pro.lesson_ids[0], json!({"status": "started"}))
        .await;
    assert_eq!(res.status, StatusCode::PAYMENT_REQUIRED);
    assert_eq!(
        ctx.get("/api/v1/me/learning/courses/pro").await.status,
        StatusCode::PAYMENT_REQUIRED
    );

    // Another user's token sees nothing of this user's enrolment.
    let other = ctx.issuer.token(Uuid::now_v7(), &["student"]);
    let res = ctx
        .client
        .get("/api/v1/me/learning/courses/c1", Some(&other))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn learn_page_and_lesson_view() {
    let ctx = setup().await;
    let c = course(&ctx, NewCourse::sample("c1")).await;
    assert_eq!(
        ctx.get("/api/v1/me/learning/courses/c1").await.status,
        StatusCode::NOT_FOUND
    );
    ctx.enroll("c1").await;
    ctx.complete(c.lesson_ids[0]).await;

    let page = ctx.get("/api/v1/me/learning/courses/c1").await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.json["progress"], 25);
    let m = &page.json["modules"];
    assert_eq!(
        (m[0]["progress"].clone(), m[0]["started"].clone()),
        (json!(50), json!(true))
    );
    assert_eq!(
        (m[1]["progress"].clone(), m[1]["started"].clone()),
        (json!(0), json!(false))
    );
    assert_eq!(m[0]["items"][0]["done"], true);
    assert_eq!(m[0]["items"][1]["done"], false);
    assert_eq!(m[0]["items"][0]["id"], c.lesson_ids[0].to_string());

    ctx.progress(
        c.lesson_ids[1],
        json!({"status": "started", "positionSeconds": 12}),
    )
    .await;
    let view = ctx
        .get("/api/v1/me/learning/courses/c1/lessons/reading")
        .await;
    assert_eq!(view.status, StatusCode::OK);
    assert_eq!(view.json["lesson"]["kind"], "text");
    assert_eq!(view.json["previous"]["slug"], "intro");
    assert_eq!(view.json["previous"]["done"], true);
    assert_eq!(view.json["next"]["slug"], "lab-01");
    assert_eq!(view.json["positionSeconds"], 12);
    assert_eq!(view.json["playback"], Value::Null);
    assert_eq!(view.json["blocks"].as_array().unwrap().len(), 2);
    assert_eq!(view.json["module"]["id"], c.module_ids[0].to_string());

    let first = ctx
        .get("/api/v1/me/learning/courses/c1/lessons/intro")
        .await;
    assert_eq!(first.json["previous"], Value::Null);
    assert_eq!(first.json["blocks"], json!([]));
    let last = ctx
        .get("/api/v1/me/learning/courses/c1/lessons/quiz-01")
        .await;
    assert_eq!(last.json["next"], Value::Null);
    assert_eq!(
        ctx.get("/api/v1/me/learning/courses/c1/lessons/nope")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn dashboard_bookmarks_and_next_lesson() {
    let ctx = setup().await;
    let a = course(&ctx, NewCourse::sample("a")).await;
    let b = course(&ctx, NewCourse::sample("b")).await;
    course(&ctx, NewCourse::sample("saved").plan(Plan::Pro).level(2)).await;

    let empty = ctx.get("/api/v1/me/learning").await;
    assert_eq!(
        empty.json,
        json!({"active": [], "done": [], "saved": [], "next": null,
               "stats": {"videoSeconds": 0, "labSeconds": 0, "certificates": 2, "courses": 0}})
    );

    ctx.enroll("a").await;
    ctx.enroll("b").await;
    for lesson in &b.lesson_ids {
        ctx.complete(*lesson).await;
    }
    ctx.progress(
        a.lesson_ids[0],
        json!({"status": "completed", "secondsWatched": 90}),
    )
    .await;
    assert_eq!(
        ctx.client
            .json(
                Method::PUT,
                "/api/v1/me/bookmarks/saved",
                Some(&ctx.token),
                None
            )
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    // Idempotent.
    ctx.client
        .json(
            Method::PUT,
            "/api/v1/me/bookmarks/saved",
            Some(&ctx.token),
            None,
        )
        .await;
    assert_eq!(
        ctx.client
            .json(
                Method::PUT,
                "/api/v1/me/bookmarks/missing",
                Some(&ctx.token),
                None
            )
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    let d = ctx.get("/api/v1/me/learning").await.json;
    assert_eq!(d["active"].as_array().unwrap().len(), 1);
    assert_eq!(d["active"][0]["slug"], "a");
    assert_eq!(d["active"][0]["progress"], 25);
    assert_eq!(d["done"][0]["slug"], "b");
    assert_eq!(d["done"][0]["progress"], 100);
    assert_eq!(
        d["saved"],
        json!([{"slug": "saved", "plan": "pro", "title": "[KURS] saved", "level": 2, "progress": 0}])
    );
    assert_eq!(
        d["next"],
        json!({"courseSlug": "a", "lessonSlug": "reading", "title": "[DARS] reading", "moduleTitle": "[MODUL] 1"})
    );
    assert_eq!(d["stats"]["courses"], 2);
    assert_eq!(d["stats"]["videoSeconds"], 90);

    for _ in 0..2 {
        let res = ctx
            .client
            .json(
                Method::DELETE,
                "/api/v1/me/bookmarks/saved",
                Some(&ctx.token),
                None,
            )
            .await;
        assert_eq!(res.status, StatusCode::NO_CONTENT);
    }
    assert_eq!(
        ctx.get("/api/v1/me/learning").await.json["saved"],
        json!([])
    );
}

#[tokio::test]
async fn recommendations_follow_the_level_rule() {
    let ctx = setup().await;
    course(&ctx, NewCourse::sample("l1-a").level(1)).await;
    course(&ctx, NewCourse::sample("l1-b").level(1)).await;
    course(&ctx, NewCourse::sample("l2-a").level(2)).await;
    course(&ctx, NewCourse::sample("l3-a").level(3)).await;
    course(
        &ctx,
        NewCourse::sample("l2-draft")
            .level(2)
            .status(ContentStatus::Draft),
    )
    .await;

    let slugs = |v: &Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|r| r["slug"].as_str().unwrap().to_owned())
            .collect()
    };
    let fresh = ctx.get("/api/v1/me/recommendations").await.json;
    assert_eq!(slugs(&fresh), ["l1-a", "l1-b", "l2-a"]);
    assert_eq!(fresh[0]["kind"], "course");

    ctx.enroll("l2-a").await;
    assert_eq!(
        slugs(&ctx.get("/api/v1/me/recommendations").await.json),
        ["l3-a"]
    );
}

#[tokio::test]
async fn activity_counts_starts_and_completions_per_day() {
    let ctx = setup().await;
    let c = course(&ctx, NewCourse::sample("c1")).await;
    ctx.enroll("c1").await;
    ctx.progress(c.lesson_ids[0], json!({"status": "started"}))
        .await; // +1
    ctx.complete(c.lesson_ids[0]).await; // +1
    ctx.complete(c.lesson_ids[1]).await; // +2 (start and completion)
    ctx.complete(c.lesson_ids[1]).await; // +0

    let days = ctx.get("/api/v1/me/activity").await;
    assert_eq!(days.status, StatusCode::OK);
    let days = days.json.as_array().unwrap().clone();
    assert_eq!(days.len(), 30);
    let today = days.last().unwrap();
    assert_eq!(today["count"], 4);
    assert_eq!(today["level"], 2);
    assert_eq!(days[0]["count"], 0);
    assert_eq!(days[0]["level"], 0);

    let range = ctx
        .get("/api/v1/me/activity?from=2026-01-30&to=2026-02-02")
        .await
        .json;
    let dates: Vec<&str> = range
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["date"].as_str().unwrap())
        .collect();
    assert_eq!(
        dates,
        ["2026-01-30", "2026-01-31", "2026-02-01", "2026-02-02"]
    );

    for (q, field) in [
        ("from=2026-13-01", "from"),
        ("to=yesterday", "to"),
        ("from=2026-02-02&to=2026-02-01", "from"),
        ("from=2024-01-01&to=2025-06-01", "from"),
    ] {
        let res = ctx.get(&format!("/api/v1/me/activity?{q}")).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{q}");
        assert_eq!(res.json["errors"][0]["field"], field, "{q}");
    }
}

#[tokio::test]
async fn lab_content_needs_enrolment() {
    let ctx = setup().await;
    course(&ctx, NewCourse::sample("c1")).await;
    assert_eq!(
        ctx.get("/api/v1/courses/c1/labs/lab-01").await.status,
        StatusCode::NOT_FOUND
    );
    ctx.enroll("c1").await;
    let lab = ctx.get("/api/v1/courses/c1/labs/lab-01").await;
    assert_eq!(lab.status, StatusCode::OK);
    assert_eq!(lab.json["courseCode"].as_str().unwrap().len(), 12);
    assert_eq!(
        lab.json["steps"][0],
        json!({"text": "[QADAM]", "command": "kubectl get pods"})
    );
    assert_eq!(lab.json["template"], "pod-security");
    assert_eq!(
        ctx.get("/api/v1/courses/c1/labs/intro").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        ctx.client
            .get("/api/v1/courses/c1/labs/lab-01", None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}
