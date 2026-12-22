//! Exam endpoints, grading, attempt limits, deadlines and events.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use assessment::app::{AssessmentQueries, ExamRequirement, PointsLookup};
use assessment::testing::{CreatedExam, insert_exam, insert_quiz};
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

    async fn submit_quiz(&self, lesson: Uuid, body: Value) -> TestResponse {
        self.client
            .json(
                Method::POST,
                &format!("/api/v1/lessons/{lesson}/quiz/attempts"),
                Some(&self.token),
                Some(body),
            )
            .await
    }

    /// `lesson.completed` events of the learning module.
    async fn completions(&self) -> Vec<Value> {
        sqlx::query_scalar("SELECT payload->'data' FROM learning.outbox ORDER BY created_at, id")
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

fn answers(pairs: &[(Uuid, Uuid)]) -> Value {
    let list: Vec<Value> = pairs
        .iter()
        .map(|(q, o)| json!({"questionId": q, "optionId": o}))
        .collect();
    json!({ "answers": list })
}

/// A course whose only open lesson is its quiz lesson (index 3).
async fn course_with_quiz(ctx: &Ctx, questions: usize, pass_mark: i32) -> (Uuid, CreatedExam) {
    let course = insert_course(&ctx.db.pool, &NewCourse::sample("quiz")).await;
    ctx.enroll(course.id).await;
    let lesson = course.lesson_ids[3];
    let quiz = insert_quiz(&ctx.db.pool, lesson, questions, pass_mark).await;
    (lesson, quiz)
}

#[tokio::test]
async fn a_quiz_is_graded_by_the_server_and_completes_the_lesson_once() {
    let ctx = setup().await;
    let (lesson, quiz) = course_with_quiz(&ctx, 3, 60).await;

    let shown = ctx
        .client
        .get(&format!("/api/v1/lessons/{lesson}/quiz"), Some(&ctx.token))
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.json);
    assert_eq!(shown.json["passMark"], 60);
    assert_eq!(shown.json["questions"].as_array().unwrap().len(), 3);
    assert_eq!(shown.json["attempts"], 0);
    assert_eq!(shown.json["bestScore"], Value::Null);
    assert!(
        !String::from_utf8_lossy(&shown.body).contains("orrect"),
        "the key is not sent"
    );

    // One of three (the second question is unanswered): 33 %, failed, no completion.
    let failed = ctx
        .submit_quiz(lesson, answers(&[quiz.right(2), quiz.wrong(0)]))
        .await;
    assert_eq!(failed.status, StatusCode::OK, "{}", failed.json);
    assert_eq!(failed.json["score"], 33);
    assert_eq!(failed.json["passed"], false);
    assert_eq!(
        failed.json["review"],
        json!([
            {"questionId": quiz.questions[0].0, "correct": false},
            {"questionId": quiz.questions[1].0, "correct": false},
            {"questionId": quiz.questions[2].0, "correct": true},
        ])
    );
    assert!(ctx.completions().await.is_empty());

    // Two of three: 66 % passes 60 %.
    let passed = ctx
        .submit_quiz(
            lesson,
            answers(&[quiz.right(0), quiz.right(1), quiz.wrong(2)]),
        )
        .await;
    assert_eq!(passed.json["score"], 66);
    assert_eq!(
        (&passed.json["correct"], &passed.json["total"]),
        (&json!(2), &json!(3))
    );
    assert_eq!(passed.json["passed"], true);
    let completions = ctx.completions().await;
    assert_eq!(completions.len(), 1);
    assert_eq!(completions[0]["lessonId"], lesson.to_string());
    assert_eq!(completions[0]["lessonKind"], "quiz");

    // Passing again changes nothing; failing later does not take the pass away.
    ctx.submit_quiz(
        lesson,
        answers(&[quiz.right(0), quiz.right(1), quiz.right(2)]),
    )
    .await;
    ctx.submit_quiz(lesson, answers(&[])).await;
    assert_eq!(ctx.completions().await.len(), 1);
    let shown = ctx
        .client
        .get(&format!("/api/v1/lessons/{lesson}/quiz"), Some(&ctx.token))
        .await;
    assert_eq!(shown.json["attempts"], 4);
    assert_eq!(shown.json["passed"], true);
    assert_eq!(shown.json["bestScore"], 100);
    let verified_by: String =
        sqlx::query_scalar("SELECT verified_by FROM learning.lesson_progress WHERE lesson_id = $1")
            .bind(lesson)
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(verified_by, "quiz");
}

#[tokio::test]
async fn forged_and_malformed_quiz_submissions_are_refused() {
    let ctx = setup().await;
    let (lesson, quiz) = course_with_quiz(&ctx, 2, 50).await;
    let other = insert_course(&ctx.db.pool, &NewCourse::sample("other")).await;
    let foreign = insert_quiz(&ctx.db.pool, other.lesson_ids[3], 1, 50).await;
    let (q0, right0) = quiz.right(0);

    let mut forged = vec![
        json!({"answers": [], "score": 100}),
        json!({"answers": [], "passed": true}),
        json!({"answers": [], "correct": 2}),
        json!({"answers": [{"questionId": q0, "optionId": right0, "correct": true}]}),
        json!({"score": 100}),
        json!({"answers": [{"questionId": q0}]}),
        json!({"answers": {}}),
        // The same question twice, a question of another quiz, options of another question or quiz.
        answers(&[quiz.right(0), quiz.right(0)]),
        answers(&[quiz.right(0), quiz.wrong(0)]),
        answers(&[foreign.right(0)]),
        answers(&[(q0, quiz.right(1).1)]),
        answers(&[(q0, foreign.right(0).1)]),
        answers(&[(Uuid::now_v7(), right0)]),
    ];
    // Right answers do not hide a bad one.
    forged.push(answers(&[quiz.right(0), quiz.right(1), foreign.right(0)]));
    for body in forged {
        let res = ctx.submit_quiz(lesson, body.clone()).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
    // Questions go by their number in the quiz, never by id.
    for (body, said) in [
        (
            answers(&[quiz.right(1), quiz.right(1)]),
            "2-savolga ikki marta javob berilgan.",
        ),
        (
            answers(&[(q0, quiz.right(1).1)]),
            "1-savolga berilgan javob uning variantlaridan emas.",
        ),
        (
            answers(&[foreign.right(0)]),
            "Javoblardan biri bu testda yoʻq savolga berilgan.",
        ),
    ] {
        let res = ctx.submit_quiz(lesson, body).await;
        assert_eq!(res.json["errors"][0]["field"], "answers");
        assert_eq!(res.json["errors"][0]["message"], said);
    }
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM assessment.quiz_attempts")
        .fetch_one(&ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(stored, 0, "refused submissions are not attempts");
    assert!(ctx.completions().await.is_empty());
}

#[tokio::test]
async fn quiz_access_and_empty_quizzes() {
    let ctx = setup().await;
    let course = insert_course(&ctx.db.pool, &NewCourse::sample("c")).await;
    let [video, _, _, quiz_lesson] = course.lesson_ids[..] else {
        panic!()
    };
    let uri = format!("/api/v1/lessons/{quiz_lesson}/quiz");
    let c = &ctx;
    let get = |uri: String| async move { c.client.get(&uri, Some(&c.token)).await.status };
    assert_eq!(
        get(uri.clone()).await,
        StatusCode::NOT_FOUND,
        "not enrolled"
    );
    ctx.enroll(course.id).await;
    assert_eq!(get(uri.clone()).await, StatusCode::NOT_FOUND, "no quiz yet");
    insert_quiz(&ctx.db.pool, quiz_lesson, 0, 1).await;
    assert_eq!(get(uri.clone()).await, StatusCode::OK);
    assert_eq!(
        get(format!("/api/v1/lessons/{video}/quiz")).await,
        StatusCode::NOT_FOUND,
        "not a quiz lesson"
    );
    assert_eq!(
        ctx.client.get(&uri, None).await.status,
        StatusCode::UNAUTHORIZED
    );
    // A quiz without questions is never passed.
    let empty = ctx.submit_quiz(quiz_lesson, answers(&[])).await;
    assert_eq!(
        (&empty.json["passed"], &empty.json["total"]),
        (&json!(false), &json!(0))
    );
    // An unpublished course is closed.
    sqlx::query("UPDATE catalog.courses SET status = 'draft' WHERE id = $1")
        .bind(course.id)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(
        ctx.submit_quiz(quiz_lesson, answers(&[])).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn quiz_submissions_are_limited_per_hour_and_passes_count_once_under_load() {
    let ctx = setup().await;
    let (lesson, quiz) = course_with_quiz(&ctx, 1, 100).await;
    let mut tasks = Vec::new();
    for _ in 0..12 {
        let (client, token) = (ctx.client.clone(), ctx.token.clone());
        let body = answers(&[quiz.right(0)]);
        tasks.push(tokio::spawn(async move {
            client
                .json(
                    Method::POST,
                    &format!("/api/v1/lessons/{lesson}/quiz/attempts"),
                    Some(&token),
                    Some(body),
                )
                .await
                .status
        }));
    }
    let mut statuses = Vec::new();
    for task in tasks {
        statuses.push(task.await.unwrap());
    }
    let count = |s: StatusCode| statuses.iter().filter(|x| **x == s).count();
    assert_eq!(count(StatusCode::OK), 10);
    assert_eq!(count(StatusCode::TOO_MANY_REQUESTS), 2);
    assert_eq!(ctx.completions().await.len(), 1);
    // Old submissions do not count against the limit.
    sqlx::query(
        "UPDATE assessment.quiz_attempts SET submitted_at = submitted_at - interval '61 minutes'",
    )
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(
        ctx.submit_quiz(lesson, answers(&[])).await.status,
        StatusCode::OK
    );
}
