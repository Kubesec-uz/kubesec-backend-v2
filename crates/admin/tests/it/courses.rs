//! The course editor: drafts, modules, lessons of every kind, publishing, reordering.

use axum::http::{Method, StatusCode};
use catalog::app::CatalogQueries as _;
use catalog::testing::{NewCourse, insert_course};
use platform::testing::TestResponse;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::common::{Ctx, audit_actions, setup};

fn id_of(res: &TestResponse) -> String {
    res.json["id"].as_str().unwrap().to_owned()
}

/// A draft course with one module: `(course, module)`.
async fn draft(ctx: &Ctx) -> (String, String) {
    let body = json!({"title": "Pod xavfsizligi", "code": "POD-210", "level": 2});
    let course = ctx.post("/api/v1/admin/courses", Some(body)).await;
    assert_eq!(course.status, StatusCode::CREATED);
    let course = id_of(&course);
    let module = ctx
        .post(
            &format!("/api/v1/admin/courses/{course}/modules"),
            Some(json!({"title": "1. Kirish"})),
        )
        .await;
    assert_eq!(module.status, StatusCode::CREATED);
    (course, id_of(&module))
}

async fn add_lesson(ctx: &Ctx, module: &str, title: &str, content: Value) -> TestResponse {
    let uri = format!("/api/v1/admin/modules/{module}/lessons");
    ctx.post(&uri, Some(json!({"title": title, "content": content})))
        .await
}

fn video() -> Value {
    json!({"kind": "video", "durationSeconds": 300})
}

fn question(correct: usize) -> Value {
    json!({"text": "[SAVOL]", "hint": null, "options": ["a", "b", "c"], "correctIndex": correct})
}

#[tokio::test]
async fn a_course_is_written_step_by_step_and_published() {
    let ctx = setup().await;
    let (course, module) = draft(&ctx).await;
    let uri = format!("/api/v1/admin/courses/{course}");
    let publish = || Some(json!({"status": "published"}));

    // Empty courses and unfinished lessons are not published.
    let empty = ctx.send(Method::PATCH, &uri, publish()).await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
    let text = add_lesson(
        &ctx,
        &module,
        "Nazariya",
        json!({"kind": "text", "blocks": []}),
    )
    .await;
    assert_eq!(text.status, StatusCode::CREATED);
    let unfinished = ctx.send(Method::PATCH, &uri, publish()).await;
    assert_eq!(unfinished.status, StatusCode::UNPROCESSABLE_ENTITY);
    let detail = unfinished.json["detail"].as_str().unwrap();
    assert!(detail.contains("Nazariya"), "{detail}");

    let text = format!("/api/v1/admin/lessons/{}", id_of(&text));
    let blocks = json!([
        {"type": "h2", "id": "kirish", "text": "Kirish"},
        {"type": "p", "content": ["Matn ", {"code": "kubectl"}, {"text": "hujjat", "href": "/docs"}]},
    ]);
    let content = json!({"kind": "text", "blocks": blocks});
    let saved = ctx
        .send(Method::PATCH, &text, Some(json!({ "content": content })))
        .await;
    assert_eq!(saved.status, StatusCode::OK);
    assert_eq!(
        saved.json["content"], content,
        "what is read can be sent back"
    );

    assert_eq!(
        add_lesson(&ctx, &module, "Video dars", video())
            .await
            .status,
        StatusCode::CREATED
    );
    let lab = json!({
        "kind": "lab", "template": "pod-security", "name": "Lab 01", "description": "[VAZIFA]",
        "steps": [{"text": "[QADAM]", "command": "kubectl get pods"}], "hint": "",
        "files": [{"name": "pod.yaml", "content": "apiVersion: v1\n"}],
    });
    let made = add_lesson(&ctx, &module, "Lab", lab.clone()).await;
    assert_eq!(made.json["content"], lab);
    let quiz = json!({"kind": "quiz", "passMark": 60, "questions": [question(1), question(0)]});
    let quizzes = [
        add_lesson(&ctx, &module, "Modul testi", quiz.clone()).await,
        add_lesson(&ctx, &module, "Modul testi", quiz.clone()).await,
    ];
    assert_eq!(quizzes[0].json["content"], quiz);
    let slugs = quizzes.each_ref().map(|q| q.json["slug"].clone());
    assert_eq!(slugs, ["modul-testi", "modul-testi-2"], "slugs stay unique");

    let fields = json!({
        "blurb": "[QISQA]", "topics": ["PSA", "securityContext"], "featuredRank": 1, "plan": "pro",
        "authors": [{"name": "[MUALLIF]", "role": "[LAVOZIM]"}], "status": "published",
    });
    let published = ctx.send(Method::PATCH, &uri, Some(fields)).await;
    assert_eq!(published.status, StatusCode::OK, "{}", published.json);
    assert_eq!(published.json["status"], "published");
    assert_eq!(published.json["slug"], "pod-xavfsizligi");
    assert_eq!(published.json["title"], "Pod xavfsizligi", "kept");
    assert!(published.json["publishedAt"].is_string());
    let lessons = published.json["modules"][0]["lessons"].as_array().unwrap();
    let kinds: Vec<&str> = lessons
        .iter()
        .map(|l| l["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["text", "video", "lab", "quiz", "quiz"]);
    assert_eq!(lessons[3]["questionCount"], 2);

    // Learners see the same course.
    let catalog = catalog::PgCatalog::new(ctx.db.pool.clone());
    let public = catalog
        .course_by_slug("pod-xavfsizligi")
        .await
        .unwrap()
        .unwrap();
    assert!(public.is_published());
    assert_eq!(public.lesson_count(), 5);
    let unfeatured = ctx
        .send(Method::PATCH, &uri, Some(json!({"featuredRank": null})))
        .await;
    assert_eq!(unfeatured.json["featuredRank"], Value::Null);

    let actions: Vec<String> = audit_actions(&ctx.db.pool)
        .await
        .into_iter()
        .map(|(action, _)| action)
        .collect();
    assert_eq!(
        actions,
        [
            "course.create",
            "module.create",
            "lesson.create",
            "lesson.update",
            "lesson.create",
            "lesson.create",
            "lesson.create",
            "lesson.create",
            "course.update",
            "course.update",
        ],
        "refused requests leave no entry"
    );
}

#[tokio::test]
async fn a_published_course_keeps_its_parts_and_addresses() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let course = insert_course(pool, &NewCourse::sample("ochiq")).await;
    let quiz = course.lesson_ids[3];
    assessment::testing::insert_quiz(pool, quiz, 2, 50).await;
    let uri = format!("/api/v1/admin/courses/{}", course.id);
    let module = format!("/api/v1/admin/modules/{}", course.module_ids[1]);
    let lesson = format!("/api/v1/admin/lessons/{quiz}");

    for target in [&module, &lesson] {
        let refused = ctx.send(Method::DELETE, target, None).await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{target}");
    }
    for target in [&uri, &lesson] {
        let refused = ctx
            .send(Method::PATCH, target, Some(json!({"slug": "boshqa"})))
            .await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{target}");
    }
    let empty = json!({"content": {"kind": "quiz", "passMark": 50, "questions": []}});
    let refused = ctx.send(Method::PATCH, &lesson, Some(empty)).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    let first = course.module_ids[0].to_string();
    let refused = add_lesson(&ctx, &first, "Yangi", json!({"kind": "text", "blocks": []})).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    // Finished content is accepted.
    let content = json!({"content": {"kind": "quiz", "passMark": 80, "questions": [question(2)]}});
    let saved = ctx.send(Method::PATCH, &lesson, Some(content)).await;
    assert_eq!(saved.status, StatusCode::OK);
    assert_eq!(saved.json["content"]["passMark"], 80);
    let added = add_lesson(&ctx, &first, "Yangi", video()).await;
    assert_eq!(added.status, StatusCode::CREATED);

    // Back to draft: parts can be deleted, and the quiz goes with its lesson.
    let back = ctx
        .send(Method::PATCH, &uri, Some(json!({"status": "draft"})))
        .await;
    assert_eq!(back.json["status"], "draft");
    let gone = ctx.send(Method::DELETE, &module, None).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM assessment.quizzes) \
         + (SELECT count(*) FROM assessment.questions) \
         + (SELECT count(*) FROM catalog.lessons WHERE module_id = $1)",
    )
    .bind(course.module_ids[1])
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
    let gone = ctx
        .send(
            Method::DELETE,
            &format!("/api/v1/admin/lessons/{}", id_of(&added)),
            None,
        )
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    for target in [&module, &lesson] {
        let again = ctx.send(Method::DELETE, target, None).await;
        assert_eq!(again.status, StatusCode::NOT_FOUND, "{target}");
    }
}

#[tokio::test]
async fn modules_and_lessons_are_reordered() {
    let ctx = setup().await;
    let course = insert_course(&ctx.db.pool, &NewCourse::sample("kurs")).await;
    let other = insert_course(&ctx.db.pool, &NewCourse::sample("boshqa")).await;
    let uri = format!("/api/v1/admin/courses/{}/outline", course.id);
    let (m, l) = (&course.module_ids, &course.lesson_ids);
    let send = |order: Value| ctx.send(Method::PUT, &uri, Some(json!({ "modules": order })));

    let moved = send(json!([
        {"id": m[1], "lessons": [l[3]]},
        {"id": m[0], "lessons": [l[2], l[1], l[0]]},
    ]))
    .await;
    assert_eq!(moved.status, StatusCode::OK);
    let modules = moved.json["modules"].as_array().unwrap();
    let ids = |v: &Value| -> Vec<Value> {
        v["lessons"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["id"].clone())
            .collect()
    };
    assert_eq!(modules[0]["id"], json!(m[1]));
    assert_eq!(ids(&modules[0]), [json!(l[3])]);
    assert_eq!(ids(&modules[1]), [json!(l[2]), json!(l[1]), json!(l[0])]);

    for (why, order) in [
        (
            "a lesson is missing",
            json!([
            {"id": m[0], "lessons": [l[0], l[1]]}, {"id": m[1], "lessons": [l[2]]}]),
        ),
        (
            "a lesson is there twice",
            json!([
            {"id": m[0], "lessons": [l[0], l[1], l[2]]}, {"id": m[1], "lessons": [l[2], l[3]]}]),
        ),
        (
            "a module is missing",
            json!([{"id": m[0], "lessons": [l[0], l[1], l[2], l[3]]}]),
        ),
        (
            "a lesson of another course",
            json!([
            {"id": m[0], "lessons": [l[0], l[1], l[2]]},
            {"id": m[1], "lessons": [other.lesson_ids[0]]}]),
        ),
    ] {
        assert_eq!(
            send(order).await.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{why}"
        );
    }
    let after = ctx
        .get(&format!("/api/v1/admin/courses/{}", course.id))
        .await;
    assert_eq!(
        after.json["modules"], moved.json["modules"],
        "refused orders change nothing"
    );
}

#[tokio::test]
async fn invalid_course_data_is_refused() {
    let ctx = setup().await;
    let (course, module) = draft(&ctx).await;
    let before = audit_actions(&ctx.db.pool).await.len();
    let courses = "/api/v1/admin/courses";
    let new = |key: &str, value: Value| {
        let mut body = json!({"title": "Kurs", "code": "NEW-1", "level": 1});
        body[key] = value;
        Some(body)
    };
    for (body, status) in [
        (new("title", json!(" ")), StatusCode::UNPROCESSABLE_ENTITY),
        (
            new("title", json!("Курс")),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            new("code", json!("new-1")),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (new("level", json!(4)), StatusCode::UNPROCESSABLE_ENTITY),
        (
            new("slug", json!("Katta Harf")),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (new("plan", json!("gold")), StatusCode::UNPROCESSABLE_ENTITY),
        (
            new("status", json!("published")),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (new("code", json!("POD-210")), StatusCode::CONFLICT),
        (new("slug", json!("pod-xavfsizligi")), StatusCode::CONFLICT),
    ] {
        let res = ctx.post(courses, body.clone()).await;
        assert_eq!(res.status, status, "{body:?}");
    }
    let uri = format!("{courses}/{course}");
    for body in [
        json!({"blurb": "x".repeat(301)}),
        json!({"topics": ["a", ""]}),
        json!({"authors": [{"name": "", "role": "x"}]}),
        json!({"price": 100}),
    ] {
        let res = ctx.send(Method::PATCH, &uri, Some(body.clone())).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
    let link = |href: &str| {
        json!({"kind": "text", "blocks":
            [{"type": "p", "content": [{"text": "bosing", "href": href}]}]})
    };
    let mut two_keys = question(0);
    two_keys["isCorrect"] = json!([true, true]);
    for content in [
        json!({"kind": "podcast"}),
        json!({"kind": "video", "durationSeconds": -1}),
        json!({"kind": "video", "durationSeconds": 60, "blocks": []}),
        link("javascript:alert(1)"),
        json!({"kind": "text", "blocks": [{"type": "h2", "id": "a b", "text": "x"}]}),
        json!({"kind": "lab", "files": [{"name": "../etc/passwd", "content": ""}]}),
        json!({"kind": "quiz", "passMark": 0, "questions": []}),
        json!({"kind": "quiz", "passMark": 50, "questions": [question(3)]}),
        json!({"kind": "quiz", "passMark": 50, "questions": [two_keys]}),
    ] {
        let res = add_lesson(&ctx, &module, "Dars", content.clone()).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{content}");
    }
    let stranger = Uuid::now_v7().to_string();
    let res = add_lesson(&ctx, &stranger, "Dars", video()).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert_eq!(audit_actions(&ctx.db.pool).await.len(), before);

    let lesson = add_lesson(&ctx, &module, "Dars", video()).await;
    let lesson = format!("/api/v1/admin/lessons/{}", id_of(&lesson));
    let other_kind = json!({"content": {"kind": "text", "blocks": []}});
    let res = ctx.send(Method::PATCH, &lesson, Some(other_kind)).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "the kind is fixed");
    let quiz_over_video = json!({"title": "Yangi nom",
        "content": {"kind": "quiz", "passMark": 50, "questions": [question(0)]}});
    let res = ctx
        .send(Method::PATCH, &lesson, Some(quiz_over_video))
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(
        ctx.get(&lesson).await.json["title"],
        "Dars",
        "rolled back as a whole"
    );
}
