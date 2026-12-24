//! The content translation counters of "Tarjimalar" (step 19, D-214).

use axum::http::StatusCode;
use catalog::testing::{NewCourse, insert_course};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::setup;

const SUMMARY: &str = "/api/v1/admin/translations/summary";

async fn translate(pool: &PgPool, table: &str, key: &str, id: Uuid, locale: &str, status: &str) {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO catalog.{table} ({key}, locale, status, title) VALUES ($1, $2, $3, '[T]')"
    )))
    .bind(id)
    .bind(locale)
    .bind(status)
    .execute(pool)
    .await
    .unwrap();
}

async fn template(pool: &PgPool, id: &str, version: i32, status: &str) {
    let spec = json!({"id": id, "version": version, "title": "[LAB]", "kind": "k8s",
        "resources": {"cpu": "1", "memory": "1Gi", "ttl_minutes": 30}});
    sqlx::query(
        "INSERT INTO labs.templates (id, version, status, kind, title, source, spec) \
         VALUES ($1, $2, $3, 'k8s', '[LAB]', '', $4)",
    )
    .bind(id)
    .bind(version)
    .bind(status)
    .bind(spec)
    .execute(pool)
    .await
    .unwrap();
}

async fn template_text(pool: &PgPool, id: &str, version: i32, locale: &str, status: &str) {
    sqlx::query(
        "INSERT INTO labs.template_translations (template_id, locale, status, version, title) \
         VALUES ($1, $2, $3, $4, '[T]')",
    )
    .bind(id)
    .bind(locale)
    .bind(status)
    .bind(version)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn the_counters_say_how_much_is_translated_and_reviewed() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let empty = ctx.get(SUMMARY).await;
    assert_eq!(empty.status, StatusCode::OK, "{}", empty.json);
    let zero = json!({"missing": 0, "draft": 0, "reviewed": 0});
    for (item, kind) in empty.json["items"].as_array().unwrap().iter().zip([
        "course",
        "module",
        "lesson",
        "labTemplate",
    ]) {
        assert_eq!(
            item,
            &json!({"kind": kind, "total": 0, "locales": {"ru": zero, "en": zero}})
        );
    }

    // Two courses (a draft counts too), each with two modules and four lessons.
    let a = insert_course(pool, &NewCourse::sample("course-a")).await;
    let b = insert_course(
        pool,
        &NewCourse::sample("course-b").status(catalog::domain::ContentStatus::Draft),
    )
    .await;
    translate(
        pool,
        "course_translations",
        "course_id",
        a.id,
        "ru",
        "reviewed",
    )
    .await;
    translate(
        pool,
        "course_translations",
        "course_id",
        a.id,
        "en",
        "draft",
    )
    .await;
    translate(
        pool,
        "course_translations",
        "course_id",
        b.id,
        "ru",
        "draft",
    )
    .await;
    let module = a.module_ids[0];
    translate(
        pool,
        "module_translations",
        "module_id",
        module,
        "ru",
        "reviewed",
    )
    .await;
    let lesson = b.lesson_ids[3];
    translate(
        pool,
        "lesson_translations",
        "lesson_id",
        lesson,
        "en",
        "reviewed",
    )
    .await;
    // Lesson texts are counted from the revisions: the rows written above are carried over.
    catalog::testing::migrate_legacy_content(pool).await;
    // `one` is published at version 1 with a newer draft; `two` has a draft only.
    template(pool, "one", 1, "published").await;
    template(pool, "one", 2, "draft").await;
    template(pool, "two", 1, "draft").await;
    template_text(pool, "one", 1, "ru", "reviewed").await;
    // Reviewed for version 2, which learners do not start yet: a draft for the counters.
    template_text(pool, "one", 2, "en", "reviewed").await;
    template_text(pool, "two", 1, "ru", "draft").await;

    let counts = |missing, draft, reviewed| json!({"missing": missing, "draft": draft, "reviewed": reviewed});
    let got = ctx.get(SUMMARY).await;
    assert_eq!(got.status, StatusCode::OK);
    assert_eq!(
        got.json,
        json!({"items": [
            {"kind": "course", "total": 2,
             "locales": {"ru": counts(0, 1, 1), "en": counts(1, 1, 0)}},
            {"kind": "module", "total": 4,
             "locales": {"ru": counts(3, 0, 1), "en": counts(4, 0, 0)}},
            {"kind": "lesson", "total": 8,
             "locales": {"ru": counts(8, 0, 0), "en": counts(7, 0, 1)}},
            {"kind": "labTemplate", "total": 2,
             "locales": {"ru": counts(0, 1, 1), "en": counts(1, 1, 0)}},
        ]})
    );

    // Administrators only, like the course editor (`content-editor` opens no route yet).
    let editor = ctx.issuer.token(Uuid::now_v7(), &["content-editor"]);
    let refused = ctx.client.get(SUMMARY, Some(&editor)).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let anonymous = ctx.client.get(SUMMARY, None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
}
