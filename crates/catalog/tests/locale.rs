//! Courses, modules and lessons in the reader's language (step 19, D-210 to D-212): a reviewed
//! translation is served, a draft or missing one falls back to Uzbek, and `locale` and
//! `localeFallback` say which, per entity.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use catalog::app::CatalogQueries;
use catalog::testing::{CreatedCourse, NewCourse, insert_course};
use catalog::{CatalogState, PgCatalog};
use platform::i18n::Locale;
use platform::testing::{TestClient, TestDb, TestResponse, test_db};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn setup() -> (TestDb, TestClient) {
    let db = test_db(&[&catalog::MIGRATOR]).await;
    let (router, _) = catalog::router()
        .with_state(CatalogState::new(PgCatalog::new(db.pool.clone())))
        .split_for_parts();
    (db, TestClient::new(router))
}

async fn get(client: &TestClient, uri: &str, accept_language: Option<&str>) -> TestResponse {
    let mut request = Request::get(uri);
    if let Some(value) = accept_language {
        request = request.header(header::ACCEPT_LANGUAGE, value);
    }
    let got = client.send(request.body(Body::empty()).unwrap()).await;
    assert_eq!(got.status, StatusCode::OK, "{uri}: {}", got.json);
    got
}

async fn course_text(pool: &PgPool, course: Uuid, locale: &str, status: &str) {
    sqlx::query(
        "INSERT INTO catalog.course_translations (course_id, locale, status, title, blurb, \
         summary, description, topics, outcomes, authors) \
         VALUES ($1, $2, $3, $4, $5, '[SUMMARY]', '[ABOUT]', ARRAY['[TOPIC]'], \
         ARRAY['[OUTCOME]'], $6)",
    )
    .bind(course)
    .bind(locale)
    .bind(status)
    .bind(format!("[COURSE {locale}]"))
    .bind(format!("[BLURB {locale}]"))
    .bind(json!([{"name": "[AUTHOR]", "role": "[ROLE]"}]))
    .execute(pool)
    .await
    .unwrap();
}

async fn module_text(pool: &PgPool, module: Uuid, locale: &str, status: &str) {
    sqlx::query(
        "INSERT INTO catalog.module_translations (module_id, locale, status, title) \
         VALUES ($1, $2, $3, $4)",
    )
    .bind(module)
    .bind(locale)
    .bind(status)
    .bind(format!("[MODULE {locale}]"))
    .execute(pool)
    .await
    .unwrap();
}

async fn lesson_text(pool: &PgPool, lesson: Uuid, locale: &str, status: &str, body: Value) {
    sqlx::query(
        "INSERT INTO catalog.lesson_translations (lesson_id, locale, status, title, body) \
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(lesson)
    .bind(locale)
    .bind(status)
    .bind(format!("[LESSON {locale}]"))
    .bind(body)
    .execute(pool)
    .await
    .unwrap();
}

/// A published course with a reviewed Russian and a draft English translation of its own texts,
/// a reviewed Russian title of its first module, and Russian texts of its text and lab lessons
/// (reviewed) and of its video lesson (draft).
async fn translated_course(pool: &PgPool) -> CreatedCourse {
    let course = insert_course(pool, &NewCourse::sample("course-a")).await;
    course_text(pool, course.id, "ru", "reviewed").await;
    course_text(pool, course.id, "en", "draft").await;
    module_text(pool, course.module_ids[0], "ru", "reviewed").await;
    module_text(pool, course.module_ids[1], "ru", "draft").await;
    let [video, text, lab, _quiz] = course.lesson_ids[..] else {
        panic!("four lessons");
    };
    lesson_text(pool, video, "ru", "draft", Value::Null).await;
    let blocks = json!({"blocks": [{"type": "p", "content": ["[TEXT ru]"]}]});
    lesson_text(pool, text, "ru", "reviewed", blocks).await;
    let lab_body = json!({"name": "[LAB ru]", "description": "[TASK ru]",
        "steps": [{"text": "[STEP ru]", "command": "kubectl get pods"}], "hint": "[HINT ru]",
        "files": []});
    lesson_text(pool, lab, "ru", "reviewed", lab_body).await;
    // Step 19 wrote these the old way; readers get them through the revisions (D-240).
    sqlx::query("SELECT catalog.migrate_legacy_content()")
        .execute(pool)
        .await
        .unwrap();
    course
}

fn served(value: &Value) -> (String, bool) {
    (
        value["locale"].as_str().unwrap().to_owned(),
        value["localeFallback"].as_bool().unwrap(),
    )
}

#[tokio::test]
async fn course_cards_come_in_the_reviewed_language_or_in_uzbek() {
    let (db, client) = setup().await;
    translated_course(&db.pool).await;

    let ru = get(&client, "/api/v1/courses", Some("ru-RU,ru;q=0.9,en;q=0.8")).await;
    let card = &ru.json["items"][0];
    assert_eq!(card["title"], "[COURSE ru]");
    assert_eq!(card["description"], "[BLURB ru]");
    assert_eq!(served(card), ("ru".to_owned(), false));

    // The English translation is a draft: learners get Uzbek, and are told so.
    let en = get(&client, "/api/v1/courses", Some("en")).await;
    let card = &en.json["items"][0];
    assert_eq!(card["title"], "[KURS] course-a");
    assert_eq!(card["description"], "[TAVSIF]");
    assert_eq!(served(card), ("uz".to_owned(), true));

    // No Accept-Language: Uzbek, which is what was asked for.
    let none = get(&client, "/api/v1/courses", None).await;
    assert_eq!(served(&none.json["items"][0]), ("uz".to_owned(), false));
    let uz = get(&client, "/api/v1/courses", Some("uz")).await;
    assert_eq!(served(&uz.json["items"][0]), ("uz".to_owned(), false));

    // Search finds the course by the title the reader gets, and by the Uzbek one.
    for (q, language) in [("COURSE%20ru", "ru"), ("KURS", "ru"), ("KURS", "en")] {
        let uri = format!("/api/v1/courses?q={q}");
        let found = get(&client, &uri, Some(language)).await;
        assert_eq!(found.json["items"].as_array().unwrap().len(), 1, "{uri}");
    }
}

#[tokio::test]
async fn a_course_page_says_the_language_of_each_module_and_lesson() {
    let (db, client) = setup().await;
    translated_course(&db.pool).await;

    let ru = get(&client, "/api/v1/courses/course-a", Some("ru"))
        .await
        .json;
    assert_eq!(ru["title"], "[COURSE ru]");
    assert_eq!(ru["summary"], "[SUMMARY]");
    assert_eq!(ru["topics"], json!(["[TOPIC]"]));
    assert_eq!(ru["authors"][0]["role"], "[ROLE]");
    assert_eq!(served(&ru), ("ru".to_owned(), false));
    let modules = ru["modules"].as_array().unwrap();
    assert_eq!(modules[0]["title"], "[MODULE ru]");
    assert_eq!(served(&modules[0]), ("ru".to_owned(), false));
    assert_eq!(modules[1]["title"], "[MODUL] 2", "a draft is not shown");
    assert_eq!(served(&modules[1]), ("uz".to_owned(), true));
    let lessons = &modules[0]["lessons"];
    assert_eq!(lessons[0]["title"], "[DARS] intro");
    assert_eq!(served(&lessons[0]), ("uz".to_owned(), true));
    assert_eq!(lessons[1]["title"], "[LESSON ru]");
    assert_eq!(served(&lessons[1]), ("ru".to_owned(), false));

    let en = get(&client, "/api/v1/courses/course-a", Some("en"))
        .await
        .json;
    assert_eq!(en["title"], "[KURS] course-a");
    assert_eq!(served(&en), ("uz".to_owned(), true));
    assert_eq!(served(&en["modules"][0]), ("uz".to_owned(), true));
    assert_eq!(
        served(&en["modules"][0]["lessons"][1]),
        ("uz".to_owned(), true)
    );

    let uz = get(&client, "/api/v1/courses/course-a", None).await.json;
    assert_eq!(uz["description"], "[MATN]");
    assert_eq!(served(&uz), ("uz".to_owned(), false));
    assert_eq!(
        served(&uz["modules"][1]["lessons"][0]),
        ("uz".to_owned(), false)
    );
}

#[tokio::test]
async fn other_modules_read_bodies_in_the_language_of_their_titles() {
    let (db, _) = setup().await;
    let course = translated_course(&db.pool).await;
    let catalog = PgCatalog::new(db.pool.clone());

    let text = catalog
        .lesson_body_in(course.lesson_ids[1], Locale::Ru)
        .await
        .unwrap();
    assert_eq!(text.text.locale, Locale::Ru);
    assert_eq!(
        serde_json::to_value(&text.blocks).unwrap(),
        json!([{"type": "p", "content": ["[TEXT ru]"]}])
    );
    let source = catalog.lesson_body(course.lesson_ids[1]).await.unwrap();
    assert_eq!(source.text.locale, Locale::Uz);
    assert_eq!(source.blocks.len(), 2);
    let en = catalog
        .lesson_body_in(course.lesson_ids[1], Locale::En)
        .await
        .unwrap();
    assert!(en.text.fallback);
    assert_eq!(en.blocks, source.blocks);

    let lab = catalog
        .lab_in("course-a", "lab-01", Locale::Ru)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (lab.title.as_str(), lab.name.as_str(), lab.hint.as_str()),
        ("[LESSON ru]", "[LAB ru]", "[HINT ru]")
    );
    assert_eq!(lab.steps[0].command, "kubectl get pods");
    assert_eq!((lab.locale, lab.locale_fallback), (Locale::Ru, false));
    assert_eq!(lab.template.as_deref(), Some("pod-security"));
    let lab = catalog.lab("course-a", "lab-01").await.unwrap().unwrap();
    assert_eq!((lab.name.as_str(), lab.locale), ("[LAB]", Locale::Uz));

    let summaries = catalog
        .course_summaries_in(&[course.id], Locale::Ru)
        .await
        .unwrap();
    assert_eq!(summaries[0].title, "[COURSE ru]");
    assert_eq!(summaries[0].author.as_deref(), Some("[AUTHOR]"));
    let published = catalog.published_courses_in(10, Locale::En).await.unwrap();
    assert_eq!(published[0].title, "[KURS] course-a");
    assert!(published[0].text.fallback);
    let labs = catalog.published_course_labs_in(Locale::Ru).await.unwrap();
    assert_eq!(labs[0].course_title, "[COURSE ru]");
    // Uzbek source reads are as before.
    let outline = catalog.course_by_id(course.id).await.unwrap().unwrap();
    assert_eq!(outline.title, "[KURS] course-a");
    assert!(!outline.text.fallback);
}

#[tokio::test]
async fn translations_are_checked_and_go_with_their_entity() {
    let (db, _) = setup().await;
    let course = translated_course(&db.pool).await;
    let insert = |locale: &'static str, title: &'static str| {
        sqlx::query(
            "INSERT INTO catalog.module_translations (module_id, locale, title) VALUES ($1, $2, $3)",
        )
        .bind(course.module_ids[1])
        .bind(locale)
        .bind(title)
        .execute(&db.pool)
    };
    assert!(insert("uz", "[X]").await.is_err(), "Uzbek is the source");
    assert!(insert("de", "[X]").await.is_err());
    assert!(insert("en", " ").await.is_err(), "a title is required");
    assert!(insert("ru", "[X]").await.is_err(), "one per language");
    assert!(insert("en", "[X]").await.is_ok());
    sqlx::query("DELETE FROM catalog.courses WHERE id = $1")
        .bind(course.id)
        .execute(&db.pool)
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM catalog.course_translations) \
         + (SELECT count(*) FROM catalog.module_translations) \
         + (SELECT count(*) FROM catalog.lesson_translations)",
    )
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
}
