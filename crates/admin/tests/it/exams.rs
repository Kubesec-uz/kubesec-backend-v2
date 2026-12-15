//! The exam builder: drafts, settings, questions with their answer key, publishing.

use axum::http::{Method, StatusCode};
use catalog::testing::{NewCourse, insert_course};
use platform::testing::TestResponse;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::{Ctx, audit_actions, setup};

const EXAMS: &str = "/api/v1/admin/exams";

fn new_exam(course: Uuid) -> Value {
    json!({"courseId": course, "title": "Yakuniy imtihon", "timeLimitSeconds": 1800,
           "passMark": 70, "attemptsAllowed": 3})
}

fn question(text: &str, correct: usize) -> Value {
    json!({"text": text, "hint": "[MASLAHAT]", "options": ["a", "b", "c"],
           "correctIndex": correct})
}

async fn draft(ctx: &Ctx) -> String {
    let course = insert_course(&ctx.db.pool, &NewCourse::sample("kurs")).await;
    let res = ctx.post(EXAMS, Some(new_exam(course.id))).await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(res.json["status"], "draft");
    format!("{EXAMS}/{}", res.json["id"].as_str().unwrap())
}

async fn add(ctx: &Ctx, exam: &str, body: Value) -> TestResponse {
    ctx.post(&format!("{exam}/questions"), Some(body)).await
}

async fn patch(ctx: &Ctx, uri: &str, body: Value) -> TestResponse {
    ctx.send(Method::PATCH, uri, Some(body)).await
}

/// `(option id, is correct)` in order.
async fn options(pool: &PgPool, question: &str) -> Vec<(Uuid, bool)> {
    sqlx::query_as(
        "SELECT id, is_correct FROM assessment.options WHERE question_id = $1::uuid ORDER BY position",
    )
    .bind(question)
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn an_exam_is_built_published_and_corrected() {
    let ctx = setup().await;
    let exam = draft(&ctx).await;
    let empty = patch(&ctx, &exam, json!({"status": "published"})).await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);

    let mut ids = Vec::new();
    for (text, correct) in [("birinchi", 0), ("ikkinchi", 1), ("uchinchi", 2)] {
        let res = add(&ctx, &exam, question(text, correct)).await;
        assert_eq!(res.status, StatusCode::CREATED);
        assert_eq!(res.json["correctIndex"], correct);
        assert_eq!(res.json["hint"], "[MASLAHAT]");
        ids.push(res.json["id"].as_str().unwrap().to_owned());
    }
    let order = |ids: &[&String]| Some(json!({ "questionIds": ids }));
    let uri = format!("{exam}/question-order");
    let moved = ctx
        .send(Method::PUT, &uri, order(&[&ids[2], &ids[0], &ids[1]]))
        .await;
    let texts: Vec<&str> = moved.json["questions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|q| q["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["uchinchi", "birinchi", "ikkinchi"]);
    for bad in [
        order(&[&ids[0], &ids[1]]),
        order(&[&ids[0], &ids[0], &ids[1]]),
    ] {
        let res = ctx.send(Method::PUT, &uri, bad).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let first = format!("{exam}/questions/{}", ids[0]);
    let mut fewer = question("birinchi", 1);
    fewer["options"] = json!(["ha", "yoʻq"]);
    let res = ctx.send(Method::PUT, &first, Some(fewer)).await;
    assert_eq!(res.status, StatusCode::OK, "a draft may change its options");
    assert_eq!(res.json["options"], json!(["ha", "yoʻq"]));

    let settings = json!({"passMark": 80, "attemptsAllowed": null, "status": "published"});
    let published = patch(&ctx, &exam, settings).await;
    assert_eq!(published.status, StatusCode::OK);
    assert_eq!(published.json["status"], "published");
    assert_eq!(
        published.json["settings"],
        json!({"timeLimitSeconds": 1800, "passMark": 80, "attemptsAllowed": null})
    );

    // Published: texts and the key can be corrected, the structure stays.
    let pool = &ctx.db.pool;
    let second = format!("{exam}/questions/{}", ids[1]);
    let before = options(pool, &ids[1]).await;
    let res = ctx
        .send(Method::PUT, &second, Some(question("tuzatilgan", 0)))
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json["correctIndex"], 0);
    let after = options(pool, &ids[1]).await;
    let only_ids = |o: &[(Uuid, bool)]| o.iter().map(|(id, _)| *id).collect::<Vec<_>>();
    assert_eq!(
        only_ids(&before),
        only_ids(&after),
        "saved answers stay valid"
    );
    assert_eq!(after.iter().filter(|(_, right)| *right).count(), 1);
    let mut more = question("tuzatilgan", 0);
    more["options"] = json!(["a", "b", "c", "d"]);
    for (method, uri, body) in [
        (Method::PUT, second.clone(), Some(more)),
        (Method::DELETE, second.clone(), None),
        (
            Method::POST,
            format!("{exam}/questions"),
            Some(question("yana", 0)),
        ),
    ] {
        let res = ctx.send(method.clone(), &uri, body).await;
        assert_eq!(res.status, StatusCode::CONFLICT, "{method} {uri}");
    }
    patch(&ctx, &exam, json!({"status": "draft"})).await;
    let res = ctx.send(Method::DELETE, &second, None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let res = ctx.send(Method::DELETE, &second, None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert_eq!(
        ctx.get(&exam).await.json["questions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn invalid_exam_data_is_refused() {
    let ctx = setup().await;
    let exam = draft(&ctx).await;
    let course = insert_course(&ctx.db.pool, &NewCourse::sample("boshqa")).await;
    let with = |mut body: Value, key: &str, value: Value| {
        body[key] = value;
        body
    };
    let entries = audit_actions(&ctx.db.pool).await.len();
    for body in [
        new_exam(Uuid::now_v7()),
        with(new_exam(course.id), "title", json!(" ")),
        with(new_exam(course.id), "timeLimitSeconds", json!(59)),
        with(new_exam(course.id), "passMark", json!(101)),
        with(new_exam(course.id), "attemptsAllowed", json!(0)),
        with(new_exam(course.id), "status", json!("published")),
    ] {
        let res = ctx.post(EXAMS, Some(body.clone())).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
    let taken = ctx.get(&exam).await.json["courseId"].clone();
    let res = ctx
        .post(EXAMS, Some(with(new_exam(course.id), "courseId", taken)))
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "one exam per course");
    for body in [
        with(question("x", 0), "text", json!("")),
        with(question("x", 0), "correctIndex", Value::Null),
        with(question("x", 0), "correctIndex", json!(3)),
        with(question("x", 0), "options", json!(["a"])),
        with(question("x", 0), "options", json!(["a", "a"])),
        with(question("x", 0), "isCorrect", json!(true)),
    ] {
        let res = add(&ctx, &exam, body.clone()).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
    for body in [
        json!({"passMark": 0}),
        json!({"timeLimitSeconds": 90_000}),
        json!({"x": 1}),
    ] {
        let res = patch(&ctx, &exam, body.clone()).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
    // A question is only reachable through its own exam.
    let other = ctx.post(EXAMS, Some(new_exam(course.id))).await;
    let other = format!("{EXAMS}/{}", other.json["id"].as_str().unwrap());
    let mine = add(&ctx, &exam, question("x", 0)).await;
    let crossed = format!("{other}/questions/{}", mine.json["id"].as_str().unwrap());
    let res = ctx
        .send(Method::PUT, &crossed, Some(question("y", 1)))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = ctx.send(Method::DELETE, &crossed, None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let stranger = format!("{EXAMS}/{}", Uuid::now_v7());
    assert_eq!(
        add(&ctx, &stranger, question("x", 0)).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(audit_actions(&ctx.db.pool).await.len(), entries + 2);
}
