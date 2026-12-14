//! Exam endpoints, grading, attempt limits, deadlines and events.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use assessment::app::{AssessmentQueries, ExamRequirement, PointsLookup};
use assessment::testing::{CreatedExam, insert_exam};
use assessment::{AssessmentState, PgAssessment};
use axum::http::{Method, StatusCode};
use catalog::PgCatalog;
use catalog::testing::{CreatedCourse, NewCourse, insert_course};
use learning::PgLearning;
use learning::app::Entitlements;
use platform::testing::{TestClient, TestDb, TestIssuer, TestResponse, test_db};
use platform::vocab::Plan;
use serde_json::{Value, json};
use uuid::Uuid;

struct ProOnly;

#[async_trait::async_trait]
impl Entitlements for ProOnly {
    async fn plan(&self, _user: Uuid) -> anyhow::Result<Plan> {
        Ok(Plan::Pro)
    }
}

/// Points: 50 for any event.
struct FiftyPoints;

#[async_trait::async_trait]
impl PointsLookup for FiftyPoints {
    async fn awarded_for(&self, _event: Uuid) -> anyhow::Result<Option<i64>> {
        Ok(Some(50))
    }
}

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    user: Uuid,
    token: String,
}

impl Ctx {
    async fn post(&self, uri: &str) -> TestResponse {
        self.client
            .json(Method::POST, uri, Some(&self.token), None)
            .await
    }

    async fn answer(&self, attempt: &str, (question, option): (Uuid, Uuid)) -> TestResponse {
        self.client
            .json(
                Method::PUT,
                &format!("/api/v1/attempts/{attempt}/answers/{question}"),
                Some(&self.token),
                Some(json!({"optionId": option})),
            )
            .await
    }

    async fn enroll(&self, course: Uuid) {
        sqlx::query("INSERT INTO learning.enrollments (user_id, course_id) VALUES ($1, $2)")
            .bind(self.user)
            .bind(course)
            .execute(&self.db.pool)
            .await
            .unwrap();
    }

    async fn events(&self) -> Vec<(String, Value)> {
        sqlx::query_as("SELECT type, payload FROM assessment.outbox ORDER BY created_at, id")
            .fetch_all(&self.db.pool)
            .await
            .unwrap()
    }

    async fn start(&self, exam: &CreatedExam) -> TestResponse {
        self.post(&format!("/api/v1/exams/{}/attempts", exam.id))
            .await
    }
}

async fn setup() -> Ctx {
    let db = test_db(&[
        &catalog::MIGRATOR,
        &learning::MIGRATOR,
        &assessment::MIGRATOR,
    ])
    .await;
    let issuer = TestIssuer::default();
    let state = AssessmentState::new(
        PgAssessment::new(db.pool.clone()),
        Arc::new(PgCatalog::new(db.pool.clone())),
        Arc::new(PgLearning::new(db.pool.clone())),
        Arc::new(ProOnly),
        Arc::new(FiftyPoints),
    );
    let (router, _) = assessment::router().with_state(state).split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    let user = Uuid::now_v7();
    let token = issuer.token(user, &["student"]);
    Ctx {
        db,
        issuer,
        client,
        user,
        token,
    }
}

async fn course_with_exam(
    ctx: &Ctx,
    slug: &str,
    allowed: Option<i32>,
) -> (CreatedCourse, CreatedExam) {
    let course = insert_course(&ctx.db.pool, &NewCourse::sample(slug)).await;
    let exam = insert_exam(&ctx.db.pool, course.id, 3, 60, allowed, 600).await;
    (course, exam)
}

#[tokio::test]
async fn exam_info_and_visibility() {
    let ctx = setup().await;
    let (_, exam) = course_with_exam(&ctx, "c1", Some(2)).await;
    insert_course(&ctx.db.pool, &NewCourse::sample("no-exam")).await;
    let draft = insert_course(&ctx.db.pool, &NewCourse::sample("draft-exam")).await;
    let e = insert_exam(&ctx.db.pool, draft.id, 1, 50, None, 600).await;
    sqlx::query("UPDATE assessment.exams SET status = 'draft' WHERE id = $1")
        .bind(e.id)
        .execute(&ctx.db.pool)
        .await
        .unwrap();

    let info = ctx
        .client
        .get("/api/v1/courses/c1/exam", Some(&ctx.token))
        .await;
    assert_eq!(info.status, StatusCode::OK);
    assert_eq!(
        info.json,
        json!({"id": exam.id, "title": "[IMTIHON]", "courseSlug": "c1", "timeLimitSeconds": 600,
               "questionCount": 3, "passMark": 60, "attemptsAllowed": 2, "attemptsUsed": 0,
               "openAttemptId": null, "passed": false})
    );
    for slug in ["no-exam", "draft-exam", "missing"] {
        let res = ctx
            .client
            .get(&format!("/api/v1/courses/{slug}/exam"), Some(&ctx.token))
            .await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{slug}");
    }
    assert_eq!(
        ctx.client.get("/api/v1/courses/c1/exam", None).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn start_needs_enrolment_and_resumes_the_open_attempt() {
    let ctx = setup().await;
    let (course, exam) = course_with_exam(&ctx, "c1", None).await;
    assert_eq!(ctx.start(&exam).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        ctx.post(&format!("/api/v1/exams/{}/attempts", Uuid::now_v7()))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    ctx.enroll(course.id).await;

    let first = ctx.start(&exam).await;
    assert_eq!(first.status, StatusCode::CREATED);
    let questions = first.json["questions"].as_array().unwrap();
    assert_eq!(questions.len(), 3);
    assert_eq!(questions[0]["options"].as_array().unwrap().len(), 3);
    assert!(questions[0]["options"][0].get("isCorrect").is_none());
    assert!(questions[0]["options"][0].get("is_correct").is_none());
    assert_eq!(questions[0]["hint"], "[MASLAHAT]");
    assert_eq!(first.json["submittedAt"], Value::Null);

    let id = first.json["id"].as_str().unwrap();
    assert_eq!(
        ctx.answer(id, exam.right(0)).await.status,
        StatusCode::NO_CONTENT
    );
    let again = ctx.start(&exam).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.json["id"], first.json["id"]);
    assert_eq!(
        again.json["answers"],
        json!([{"questionId": exam.right(0).0, "optionId": exam.right(0).1}])
    );
    let info = ctx
        .client
        .get("/api/v1/courses/c1/exam", Some(&ctx.token))
        .await;
    assert_eq!(info.json["openAttemptId"], first.json["id"]);
    assert_eq!(info.json["attemptsUsed"], 1);
}

#[tokio::test]
async fn concurrent_starts_create_one_attempt() {
    let ctx = setup().await;
    let (course, exam) = course_with_exam(&ctx, "c1", Some(1)).await;
    ctx.enroll(course.id).await;
    let mut tasks = Vec::new();
    for _ in 0..5 {
        let client = ctx.client.clone();
        let token = ctx.token.clone();
        let uri = format!("/api/v1/exams/{}/attempts", exam.id);
        tasks.push(tokio::spawn(async move {
            client.json(Method::POST, &uri, Some(&token), None).await
        }));
    }
    let mut ids = Vec::new();
    let mut created = 0;
    for t in tasks {
        let res = t.await.unwrap();
        assert!(res.status.is_success(), "{}", res.json);
        created += usize::from(res.status == StatusCode::CREATED);
        ids.push(res.json["id"].clone());
    }
    assert_eq!(created, 1);
    ids.dedup();
    assert_eq!(ids.len(), 1);
}

#[tokio::test]
async fn answers_are_validated_and_owned() {
    let ctx = setup().await;
    let (course, exam) = course_with_exam(&ctx, "c1", None).await;
    let (other_course, other_exam) = course_with_exam(&ctx, "c2", None).await;
    ctx.enroll(course.id).await;
    ctx.enroll(other_course.id).await;
    let attempt = ctx.start(&exam).await.json["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Option of another question, and a question of another exam.
    let res = ctx
        .answer(&attempt, (exam.questions[0].0, exam.questions[1].1[0]))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json["errors"][0]["field"], "optionId");
    let res = ctx.answer(&attempt, other_exam.right(0)).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Change of mind replaces the answer.
    ctx.answer(&attempt, exam.wrong(0)).await;
    ctx.answer(&attempt, exam.right(0)).await;
    let resumed = ctx.start(&exam).await;
    assert_eq!(resumed.json["answers"].as_array().unwrap().len(), 1);
    assert_eq!(
        resumed.json["answers"][0]["optionId"],
        exam.right(0).1.to_string()
    );

    // Another user cannot see or touch the attempt.
    let stranger = ctx.issuer.token(Uuid::now_v7(), &["student"]);
    let res = ctx
        .client
        .json(
            Method::PUT,
            &format!("/api/v1/attempts/{attempt}/answers/{}", exam.right(1).0),
            Some(&stranger),
            Some(json!({"optionId": exam.right(1).1})),
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    for uri in [
        format!("/api/v1/attempts/{attempt}/result"),
        format!("/api/v1/attempts/{}/result", Uuid::now_v7()),
    ] {
        assert_eq!(
            ctx.client.get(&uri, Some(&stranger)).await.status,
            StatusCode::NOT_FOUND
        );
    }
    let res = ctx
        .client
        .json(
            Method::POST,
            &format!("/api/v1/attempts/{attempt}/submit"),
            Some(&stranger),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn submit_grades_once_and_emits_events() {
    let ctx = setup().await;
    let (course, exam) = course_with_exam(&ctx, "c1", None).await;
    ctx.enroll(course.id).await;
    let attempt = ctx.start(&exam).await.json["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        ctx.client
            .get(
                &format!("/api/v1/attempts/{attempt}/result"),
                Some(&ctx.token)
            )
            .await
            .status,
        StatusCode::CONFLICT
    );
    ctx.answer(&attempt, exam.right(0)).await;
    ctx.answer(&attempt, exam.right(1)).await;
    ctx.answer(&attempt, exam.wrong(2)).await;

    let result = ctx
        .post(&format!("/api/v1/attempts/{attempt}/submit"))
        .await;
    assert_eq!(result.status, StatusCode::OK);
    let r = &result.json;
    assert_eq!(
        (
            r["score"].clone(),
            r["total"].clone(),
            r["passMark"].clone()
        ),
        (json!(66), json!(3), json!(60))
    );
    assert_eq!(
        (
            r["passed"].clone(),
            r["correct"].clone(),
            r["wrong"].clone()
        ),
        (json!(true), json!(2), json!(1))
    );
    assert_eq!(r["kubeAwarded"], 50);
    let review: Vec<bool> = r["review"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["correct"].as_bool().unwrap())
        .collect();
    assert_eq!(review, [true, true, false]);

    // Idempotent: same result, no new events; answers are closed.
    let again = ctx
        .post(&format!("/api/v1/attempts/{attempt}/submit"))
        .await;
    assert_eq!(again.json, result.json);
    let fetched = ctx
        .client
        .get(
            &format!("/api/v1/attempts/{attempt}/result"),
            Some(&ctx.token),
        )
        .await;
    assert_eq!(fetched.json, result.json);
    assert_eq!(
        ctx.answer(&attempt, exam.right(2)).await.status,
        StatusCode::CONFLICT
    );
    let events = ctx.events().await;
    let types: Vec<&str> = events.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(types, ["exam.submitted", "exam.passed"]);
    assert_eq!(events[1].1["data"]["userId"], ctx.user.to_string());
    assert_eq!(events[1].1["data"]["courseId"], course.id.to_string());
    assert_eq!(events[1].1["data"]["scorePercent"], 66);

    // A second pass is graded but does not pass "again".
    let second = ctx.start(&exam).await.json["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for i in 0..3 {
        ctx.answer(&second, exam.right(i)).await;
    }
    let r2 = ctx
        .post(&format!("/api/v1/attempts/{second}/submit"))
        .await
        .json;
    assert_eq!(r2["score"], 100);
    assert_eq!(r2["kubeAwarded"], 0);
    let types: Vec<String> = ctx.events().await.into_iter().map(|(t, _)| t).collect();
    assert_eq!(types, ["exam.submitted", "exam.passed", "exam.submitted"]);

    let store = PgAssessment::new(ctx.db.pool.clone());
    assert_eq!(
        store.requirement(ctx.user, course.id).await.unwrap(),
        ExamRequirement::Passed
    );
    assert_eq!(
        store.requirement(Uuid::now_v7(), course.id).await.unwrap(),
        ExamRequirement::NotPassed
    );
    let plain = insert_course(&ctx.db.pool, &NewCourse::sample("plain")).await;
    assert_eq!(
        store.requirement(ctx.user, plain.id).await.unwrap(),
        ExamRequirement::None
    );
}

#[tokio::test]
async fn failing_attempt_and_attempt_limit() {
    let ctx = setup().await;
    let (course, exam) = course_with_exam(&ctx, "c1", Some(1)).await;
    ctx.enroll(course.id).await;
    let attempt = ctx.start(&exam).await.json["id"]
        .as_str()
        .unwrap()
        .to_owned();
    ctx.answer(&attempt, exam.right(0)).await;
    let r = ctx
        .post(&format!("/api/v1/attempts/{attempt}/submit"))
        .await
        .json;
    assert_eq!(
        (r["score"].clone(), r["passed"].clone()),
        (json!(33), json!(false))
    );
    assert_eq!(r["wrong"], 2, "unanswered questions count as wrong");
    assert_eq!(r["kubeAwarded"], 0);
    let types: Vec<String> = ctx.events().await.into_iter().map(|(t, _)| t).collect();
    assert_eq!(types, ["exam.submitted"]);

    let res = ctx.start(&exam).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.json["code"], "conflict");
}

#[tokio::test]
async fn expired_attempts_close_and_are_graded_on_next_start() {
    let ctx = setup().await;
    let (course, exam) = course_with_exam(&ctx, "c1", Some(2)).await;
    ctx.enroll(course.id).await;
    let attempt = ctx.start(&exam).await.json["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for i in 0..3 {
        ctx.answer(&attempt, exam.right(i)).await;
    }
    sqlx::query(
        "UPDATE assessment.attempts SET started_at = now() - interval '20 minutes', \
         deadline_at = now() - interval '10 minutes' WHERE id = $1::uuid",
    )
    .bind(&attempt)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(
        ctx.answer(&attempt, exam.wrong(0)).await.status,
        StatusCode::CONFLICT
    );

    let next = ctx.start(&exam).await;
    assert_eq!(next.status, StatusCode::CREATED);
    assert_ne!(next.json["id"].as_str().unwrap(), attempt);
    let old = ctx
        .client
        .get(
            &format!("/api/v1/attempts/{attempt}/result"),
            Some(&ctx.token),
        )
        .await;
    assert_eq!(old.status, StatusCode::OK);
    assert_eq!(old.json["score"], 100);
    assert_eq!(old.json["durationSeconds"], 600, "closed at the deadline");
    // Both attempts used.
    let id = next.json["id"].as_str().unwrap();
    ctx.post(&format!("/api/v1/attempts/{id}/submit")).await;
    assert_eq!(ctx.start(&exam).await.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn paid_course_exam_needs_the_plan() {
    let ctx = setup().await;
    let course = insert_course(&ctx.db.pool, &NewCourse::sample("team").plan(Plan::Team)).await;
    let exam = insert_exam(&ctx.db.pool, course.id, 1, 50, None, 600).await;
    ctx.enroll(course.id).await;
    let res = ctx.start(&exam).await;
    assert_eq!(res.status, StatusCode::PAYMENT_REQUIRED);
}
