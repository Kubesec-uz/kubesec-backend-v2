//! Learning endpoints, the progress state machine, events and `LearningQueries`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use catalog::PgCatalog;
use catalog::app::CatalogQueries;
use catalog::domain::{ContentStatus, LessonKind};
use catalog::testing::{CreatedCourse, NewCourse, insert_course};
use learning::app::{
    CertificateCounter, Entitlements, LearningQueries, LessonVerification, Verification,
};
use learning::domain::Verifier;
use learning::{LearningState, PgLearning};
use platform::outbox::Actor;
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

/// Believes the token, as the real check does when no identity provider is configured.
struct TokenSays;

#[async_trait::async_trait]
impl learning::app::ConfirmedEmail for TokenSays {
    async fn confirmed(&self, user: &platform::auth::AuthUser) -> platform::error::ApiResult<bool> {
        Ok(user.email_verified)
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

    /// Confirms a completion the way the quiz, the lab checker or an admin does.
    async fn verify(&self, course: &CreatedCourse, lesson: Uuid, by: Verifier) -> Verification {
        let outline = PgCatalog::new(self.db.pool.clone())
            .course_by_id(course.id)
            .await
            .unwrap()
            .unwrap();
        let mut tx = self.db.pool.begin().await.unwrap();
        let outcome = PgLearning::new(self.db.pool.clone())
            .verify(
                &mut tx,
                Actor::User { id: self.user },
                self.user,
                &outline,
                lesson,
                by,
            )
            .await
            .unwrap();
        tx.commit().await.unwrap();
        outcome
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
        Arc::new(TokenSays),
    )
    .with_reader(Arc::new(content(&db.pool).await));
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

/// The lessons' texts (step 21), as `core-api` wires them.
async fn content(pool: &sqlx::PgPool) -> catalog::Content {
    catalog::Content::new(
        pool.clone(),
        platform::testing::redis().await,
        format!("t{}", Uuid::new_v4().simple()),
    )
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
        json!({"lessonId": video, "status": "started", "secondsWatched": 40, "positionSeconds": 40, "completedAt": null, "verified": false})
    );
    let res = ctx
        .progress(video, json!({"status": "completed", "secondsWatched": 30}))
        .await;
    assert_eq!(res.json["status"], "completed");
    assert_eq!(res.json["verified"], true, "a video needs no other proof");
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
    assert_eq!(
        ctx.verify(&c, lab, Verifier::Lab).await,
        Verification::Verified
    );
    let store = PgLearning::new(ctx.db.pool.clone());
    assert!(!store.course_completed(ctx.user, c.id).await.unwrap());
    assert_eq!(
        ctx.verify(&c, quiz, Verifier::Quiz).await,
        Verification::Verified
    );
    assert_eq!(
        ctx.verify(&c, quiz, Verifier::Quiz).await,
        Verification::AlreadyVerified
    );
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

/// A forged report of a lab or quiz is stored but has no effect: no event (so no points, no
/// achievement, no certificate), no progress, no course completion.
#[tokio::test]
async fn reported_labs_and_quizzes_do_not_count() {
    let ctx = setup().await;
    let c = course(&ctx, NewCourse::sample("c1")).await;
    let [video, text, lab, quiz] = c.lesson_ids[..] else {
        panic!()
    };
    ctx.enroll("c1").await;
    // The client cannot claim verification or a result: unknown fields are refused.
    for forged in [
        json!({"status": "completed", "verified": true}),
        json!({"status": "completed", "score": 100}),
        json!({"status": "completed", "passed": true}),
        json!({"status": "completed", "verifiedBy": "quiz"}),
        json!({"status": "verified"}),
    ] {
        let res = ctx.progress(quiz, forged.clone()).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{forged}");
    }
    assert_eq!(
        ctx.get("/api/v1/me/learning/courses/c1").await.json["modules"][1]["items"][1]["pending"],
        false,
        "refused reports store nothing"
    );

    for lesson in [lab, quiz, lab, quiz] {
        let res = ctx
            .progress(
                lesson,
                json!({"status": "completed", "secondsWatched": 600}),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK);
        assert_eq!(res.json["status"], "completed");
        assert_eq!(res.json["verified"], false);
    }
    assert!(ctx.events().await.is_empty());
    let store = PgLearning::new(ctx.db.pool.clone());
    let all = [video, text, lab, quiz];
    assert!(
        store
            .lesson_completions(&[ctx.user], &all)
            .await
            .unwrap()
            .is_empty(),
        "reported completions are not verified completions"
    );
    let page = ctx.get("/api/v1/me/learning/courses/c1").await.json;
    assert_eq!(page["progress"], 0);
    for item in page["modules"][1]["items"].as_array().unwrap() {
        assert_eq!(
            (&item["done"], &item["pending"]),
            (&json!(false), &json!(true))
        );
    }

    // Finishing everything else does not finish the course either.
    ctx.complete(video).await;
    ctx.complete(text).await;
    assert!(!store.course_completed(ctx.user, c.id).await.unwrap());
    assert_eq!(store.totals(ctx.user).await.unwrap().labs_completed, 0);
    let dashboard = ctx.get("/api/v1/me/learning").await.json;
    assert_eq!(dashboard["active"][0]["progress"], 50);
    assert_eq!(dashboard["done"], json!([]));
    assert_eq!(dashboard["next"]["lessonSlug"], "lab-01");
    let events = ctx.events().await;
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|e| e["data"]["courseCompleted"] == false));

    // Verification of a reported lesson counts it, once, and a later report cannot undo it.
    assert_eq!(
        ctx.verify(&c, quiz, Verifier::Quiz).await,
        Verification::Verified
    );
    let res = ctx.progress(quiz, json!({"status": "started"})).await;
    assert_eq!(
        (&res.json["status"], &res.json["verified"]),
        (&json!("completed"), &json!(true))
    );
    assert_eq!(ctx.events().await.len(), 3);
    let done = store
        .lesson_completions(&[ctx.user, Uuid::now_v7()], &all)
        .await
        .unwrap();
    let mut lessons: Vec<Uuid> = done
        .iter()
        .map(|(u, l, _)| {
            assert_eq!(*u, ctx.user);
            *l
        })
        .collect();
    lessons.sort();
    let mut want = vec![video, text, quiz];
    want.sort();
    assert_eq!(
        lessons, want,
        "the verified lessons only, not the reported lab"
    );
}

#[tokio::test]
async fn verification_needs_enrolment_and_leaves_the_learners_activity_alone() {
    let ctx = setup().await;
    let c = course(&ctx, NewCourse::sample("c1")).await;
    let lab = c.lesson_ids[2];
    assert_eq!(
        ctx.verify(&c, lab, Verifier::Override).await,
        Verification::NotEnrolled
    );
    ctx.enroll("c1").await;
    assert_eq!(
        ctx.verify(&c, Uuid::now_v7(), Verifier::Override).await,
        Verification::LessonNotFound
    );
    assert!(ctx.events().await.is_empty());
    assert_eq!(
        ctx.verify(&c, lab, Verifier::Override).await,
        Verification::Verified
    );
    let days = ctx.get("/api/v1/me/activity").await.json;
    assert_eq!(days.as_array().unwrap().last().unwrap()["count"], 0);
    assert_eq!(ctx.events().await.len(), 1);
}

/// Rows written before completions were verified: videos and texts are kept, labs and quizzes
/// become unverified and their courses are open again.
#[tokio::test]
async fn migration_backfills_only_provable_completions() {
    let (db, migrator) = (test_db(&[&catalog::MIGRATOR]).await, &learning::MIGRATOR);
    let pool = &db.pool;
    let mut conn = pool.acquire().await.unwrap();
    migrator.run_to(1, &mut *conn).await.unwrap();
    let user = Uuid::now_v7();
    let (clean, mixed) = (Uuid::now_v7(), Uuid::now_v7());
    for (course, kinds) in [(clean, ["video", "text"]), (mixed, ["video", "lab"])] {
        sqlx::query(
            "INSERT INTO learning.enrollments (user_id, course_id, completed_at) \
             VALUES ($1, $2, now())",
        )
        .bind(user)
        .bind(course)
        .execute(pool)
        .await
        .unwrap();
        for kind in kinds {
            sqlx::query(
                "INSERT INTO learning.lesson_progress \
                 (user_id, lesson_id, course_id, lesson_kind, status, completed_at) \
                 VALUES ($1, $2, $3, $4, 'completed', now())",
            )
            .bind(user)
            .bind(Uuid::now_v7())
            .bind(course)
            .bind(kind)
            .execute(pool)
            .await
            .unwrap();
        }
    }
    migrator.run(&mut *conn).await.unwrap();
    let store = PgLearning::new(pool.clone());
    assert!(store.course_completed(user, clean).await.unwrap());
    assert!(!store.course_completed(user, mixed).await.unwrap());
    let verified: Vec<(String, bool)> = sqlx::query_as(
        "SELECT lesson_kind, bool_and(verified_at IS NOT NULL) FROM learning.lesson_progress \
         GROUP BY lesson_kind ORDER BY lesson_kind",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(
        verified,
        [
            ("lab".to_owned(), false),
            ("text".to_owned(), true),
            ("video".to_owned(), true)
        ]
    );
}

#[tokio::test]
async fn concurrent_last_lessons_complete_the_course_exactly_once() {
    let ctx = setup().await;
    let mut sample = NewCourse::sample("c1");
    for lesson in &mut sample.modules[1] {
        lesson.kind = LessonKind::Text;
    }
    let c = course(&ctx, sample).await;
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
    for lesson in &b.lesson_ids[2..] {
        ctx.verify(&b, *lesson, Verifier::Override).await;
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
    assert_eq!(d["active"][0]["author"], "[MUALLIF]");
    assert_eq!(d["active"].as_array().unwrap().len(), 1);
    assert_eq!(d["active"][0]["slug"], "a");
    assert_eq!(d["active"][0]["progress"], 25);
    assert_eq!(d["done"][0]["slug"], "b");
    assert_eq!(d["done"][0]["progress"], 100);
    assert_eq!(
        d["saved"],
        json!([{"slug": "saved", "plan": "pro", "title": "[KURS] saved", "level": 2, "author": "[MUALLIF]", "progress": 0, "locale": "uz", "localeFallback": false}])
    );
    assert_eq!(
        d["next"],
        json!({"courseSlug": "a", "lessonSlug": "reading", "title": "[DARS] reading", "moduleTitle": "[MODUL] 1", "locale": "uz", "localeFallback": false, "moduleLocale": "uz"})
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

#[tokio::test]
async fn lab_needs_a_confirmed_email() {
    let mut ctx = setup().await;
    course(&ctx, NewCourse::sample("c1")).await;
    ctx.enroll("c1").await;

    // The same person with a token that says the address is not confirmed.
    let mut claims = ctx.issuer.claims(ctx.user, &["student"]);
    claims["email_verified"] = json!(false);
    let confirmed = std::mem::replace(&mut ctx.token, ctx.issuer.sign(&claims));

    let refused = ctx.get("/api/v1/courses/c1/labs/lab-01").await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.json);
    assert_eq!(refused.json["code"], "email-unverified");
    assert_eq!(
        refused.json["type"],
        "https://kubesec.uz/problems/email-unverified"
    );
    // Everything else stays open: lessons and the dashboard do not need the confirmation.
    assert_eq!(ctx.get("/api/v1/me/learning").await.status, StatusCode::OK);
    assert_eq!(
        ctx.get("/api/v1/me/learning/courses/c1").await.status,
        StatusCode::OK
    );
    // A token without the claim counts as not confirmed.
    claims.as_object_mut().unwrap().remove("email_verified");
    ctx.token = ctx.issuer.sign(&claims);
    assert_eq!(
        ctx.get("/api/v1/courses/c1/labs/lab-01").await.status,
        StatusCode::FORBIDDEN
    );

    ctx.token = confirmed;
    assert_eq!(
        ctx.get("/api/v1/courses/c1/labs/lab-01").await.status,
        StatusCode::OK
    );
}

/// Saves and publishes a lesson's text in one language, as an administrator does: the save names
/// the working copy the lesson has, if any.
async fn publish_text(ctx: &Ctx, lesson: Uuid, locale: platform::i18n::Locale, mut draft: Value) {
    use catalog::app::content::{Actor as Author, ContentEditor, Owner};
    let content = content(&ctx.db.pool).await;
    let by = Author {
        id: Uuid::now_v7(),
        admin: true,
    };
    let text = content.detail(Owner::lesson(lesson), locale).await.unwrap();
    draft["baseUpdatedAt"] = json!(text.working.map(|working| working.updated_at));
    let draft = serde_json::from_value(draft).unwrap();
    let mut tx = ctx.db.pool.begin().await.unwrap();
    content
        .save_draft(&mut tx, Owner::lesson(lesson), locale, &draft, by)
        .await
        .unwrap();
    content
        .publish(&mut tx, Owner::lesson(lesson), locale, by.id)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn lesson_view_answers_the_new_content_the_time_left_and_the_anchor() {
    use catalog::app::content::{ContentEditor, LessonMetaPatch, NewTeacherLesson};
    use platform::i18n::Locale;
    let ctx = setup().await;
    let c = course(&ctx, NewCourse::sample("c1")).await;
    ctx.enroll("c1").await;
    let (intro, reading) = (c.lesson_ids[0], c.lesson_ids[1]);
    let view_uri = "/api/v1/me/learning/courses/c1/lessons/reading";

    // The migrated lesson reads as before, and also as the new blocks.
    let old = ctx.get(view_uri).await;
    assert_eq!(old.status, StatusCode::OK, "{}", old.json);
    assert_eq!(
        old.json["blocks"],
        json!([{"type": "h2", "id": "a", "text": "[SARLAVHA]"}, {"type": "p", "content": ["[MATN]"]}])
    );
    assert_eq!(
        old.json["content"][0],
        json!({"type": "heading", "level": 2, "text": "[SARLAVHA]", "id": "a"})
    );
    assert_eq!(old.json["locale"], "uz");
    assert_eq!(old.json["level"], 1);
    assert_eq!(old.json["goals"], json!([]));
    assert_eq!(old.json["anchor"], Value::Null);

    // 400 words with the heading and the table: two minutes of reading.
    let words = vec!["soz"; 397].join(" ");
    let blocks = json!([
        {"type": "heading", "level": 2, "text": "Kirish", "id": "kirish"},
        {"type": "richText", "nodes": [{"kind": "p", "content": [words]}]},
        {"type": "table", "header": [["a"]], "rows": [[["b"]]]},
    ]);
    publish_text(
        &ctx,
        reading,
        Locale::Uz,
        json!({ "title": "[YANGI]", "summary": "[XULOSA]", "goals": ["[MAQSAD]"], "blocks": blocks }),
    )
    .await;
    let content = content(&ctx.db.pool).await;
    let patch: LessonMetaPatch = serde_json::from_value(json!({
        "level": 3, "prerequisiteLessons": [intro], "lastChecked": "2026-12-23",
        "sources": [{"title": "[MANBA]", "url": "https://kubernetes.io/docs/"}],
        "toolVersions": [{"tool": "kubectl", "version": "1.36.8"}],
    }))
    .unwrap();
    let mut tx = ctx.db.pool.begin().await.unwrap();
    content
        .update_lesson_meta(&mut tx, reading, &patch, true)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let view = ctx.get(view_uri).await;
    assert_eq!(view.status, StatusCode::OK, "{}", view.json);
    assert_eq!(view.json["lesson"]["title"], "[YANGI]");
    assert_eq!(view.json["summary"], "[XULOSA]");
    assert_eq!(view.json["goals"], json!(["[MAQSAD]"]));
    assert_eq!(view.json["level"], 3);
    assert_eq!(view.json["lastChecked"], "2026-12-23");
    assert_eq!(
        view.json["sources"][0]["url"],
        "https://kubernetes.io/docs/"
    );
    assert_eq!(view.json["toolVersions"][0]["tool"], "kubectl");
    assert_eq!(view.json["relatedLabs"], json!([]));
    assert_eq!(view.json["content"].as_array().unwrap().len(), 3);
    assert_eq!(view.json["content"][2]["type"], "table");
    // The old blocks say it with the four types the web app of step 19 knows.
    for block in view.json["blocks"].as_array().unwrap() {
        let kind = block["type"].as_str().unwrap();
        assert!(["h2", "p", "code", "callout"].contains(&kind), "{kind}");
    }
    assert_eq!(view.json["blocks"][0]["id"], "kirish");
    let first = &view.json["prerequisites"][0];
    assert_eq!(first["id"], intro.to_string());
    assert_eq!(first["slug"], "intro");
    assert_eq!(first["done"], false);

    // The time left: every lesson that is not done; the text counts 200 words a minute.
    let left = |page: &Value| page["remainingSeconds"].as_i64().unwrap();
    let before = left(&ctx.get("/api/v1/me/learning/courses/c1").await.json);
    ctx.complete(reading).await;
    let after = left(&ctx.get("/api/v1/me/learning/courses/c1").await.json);
    assert_eq!(before - after, 120);
    ctx.complete(intro).await;
    let done = ctx.get(view_uri).await;
    assert_eq!(done.json["prerequisites"][0]["done"], true);
    let video: i64 = sqlx::query_scalar(
        "SELECT coalesce(duration_seconds, 0)::bigint FROM catalog.lessons WHERE id = $1",
    )
    .bind(intro)
    .fetch_one(&ctx.db.pool)
    .await
    .unwrap();
    let last = left(&ctx.get("/api/v1/me/learning/courses/c1").await.json);
    assert_eq!(after - last, video);

    // Where the reader stopped: a heading of the text.
    let bad = ctx
        .progress(
            reading,
            json!({"status": "started", "anchor": "Not An Anchor"}),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let kept = ctx
        .progress(reading, json!({"status": "started", "anchor": "kirish"}))
        .await;
    assert_eq!(kept.status, StatusCode::OK, "{}", kept.json);
    assert_eq!(kept.json["anchor"], "kirish");
    assert_eq!(ctx.get(view_uri).await.json["anchor"], "kirish");
    ctx.progress(
        reading,
        json!({"status": "started", "anchor": "no-such-heading"}),
    )
    .await;
    assert_eq!(ctx.get(view_uri).await.json["anchor"], Value::Null);

    // Another language: Uzbek until its text is published, then its own.
    let russian = ctx.client.in_language("ru");
    let fallback = russian.get(view_uri, Some(&ctx.token)).await;
    assert_eq!(fallback.json["locale"], "uz");
    assert_eq!(fallback.json["localeFallback"], true);
    assert_eq!(fallback.json["lesson"]["localeFallback"], true);
    publish_text(
        &ctx,
        reading,
        Locale::Ru,
        json!({ "title": "[RU]", "goals": ["[ЦЕЛЬ]"], "blocks": [
            {"type": "richText", "nodes": [{"kind": "p", "content": ["[ТЕКСТ]"]}]}] }),
    )
    .await;
    let own = russian.get(view_uri, Some(&ctx.token)).await;
    assert_eq!(own.json["locale"], "ru");
    assert_eq!(own.json["localeFallback"], false);
    assert_eq!(own.json["lesson"]["title"], "[RU]");
    assert_eq!(own.json["goals"], json!(["[ЦЕЛЬ]"]));
    assert_eq!(own.json["content"].as_array().unwrap().len(), 1);
    assert_eq!(ctx.get(view_uri).await.json["lesson"]["title"], "[YANGI]");

    // A lesson a teacher added is not there for learners until it is published.
    let new: NewTeacherLesson = serde_json::from_value(json!({
        "moduleId": c.module_ids[0], "kind": "text", "title": "Yangi dars",
    }))
    .unwrap();
    let mut tx = ctx.db.pool.begin().await.unwrap();
    let added = content
        .create_lesson(&mut tx, c.id, &new, Uuid::now_v7())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let page = ctx.get("/api/v1/me/learning/courses/c1").await;
    assert_eq!(
        page.json["modules"][0]["items"].as_array().unwrap().len(),
        2
    );
    assert_eq!(page.json["progress"], 50);
    let hidden = ctx
        .get("/api/v1/me/learning/courses/c1/lessons/yangi-dars")
        .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
    let unknown = ctx.progress(added, json!({"status": "started"})).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    publish_text(
        &ctx,
        added,
        Locale::Uz,
        json!({ "title": "Yangi dars", "blocks": [
            {"type": "richText", "nodes": [{"kind": "p", "content": ["[MATN]"]}]}] }),
    )
    .await;
    let shown = ctx
        .get("/api/v1/me/learning/courses/c1/lessons/yangi-dars")
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.json);
}
