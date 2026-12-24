//! The learner's pages in their language (step 19, D-211): course, module and lesson texts come
//! from reviewed translations where they exist, else in Uzbek, each with `locale` and
//! `localeFallback`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use catalog::PgCatalog;
use catalog::testing::{CreatedCourse, NewCourse, insert_course};
use learning::app::{CertificateCounter, ConfirmedEmail, Entitlements};
use learning::{LearningState, PgLearning};
use platform::auth::AuthUser;
use platform::error::ApiResult;
use platform::testing::{TestClient, TestDb, TestIssuer, test_db};
use platform::vocab::Plan;
use serde_json::{Value, json};
use uuid::Uuid;

struct Free;

#[async_trait::async_trait]
impl Entitlements for Free {
    async fn plan(&self, _user: Uuid) -> anyhow::Result<Plan> {
        Ok(Plan::Free)
    }
}

struct NoCertificates;

#[async_trait::async_trait]
impl CertificateCounter for NoCertificates {
    async fn count(&self, _user: Uuid) -> anyhow::Result<i64> {
        Ok(0)
    }
}

struct Confirmed;

#[async_trait::async_trait]
impl ConfirmedEmail for Confirmed {
    async fn confirmed(&self, _user: &AuthUser) -> ApiResult<bool> {
        Ok(true)
    }
}

struct Ctx {
    _db: TestDb,
    client: TestClient,
    token: String,
}

impl Ctx {
    async fn get(&self, uri: &str, language: Option<&str>) -> Value {
        let mut request =
            Request::get(uri).header(header::AUTHORIZATION, format!("Bearer {}", self.token));
        if let Some(language) = language {
            request = request.header(header::ACCEPT_LANGUAGE, language);
        }
        let got = self.client.send(request.body(Body::empty()).unwrap()).await;
        assert_eq!(got.status, StatusCode::OK, "{uri}: {}", got.json);
        got.json
    }
}

/// A learner enrolled in a course whose own texts, first module and text lesson have reviewed
/// Russian translations; its lab lesson's Russian text is a draft.
async fn setup() -> (Ctx, CreatedCourse) {
    let db = test_db(&[&catalog::MIGRATOR, &learning::MIGRATOR]).await;
    let pool = &db.pool;
    let course = insert_course(pool, &NewCourse::sample("c1")).await;
    sqlx::query(
        "INSERT INTO catalog.course_translations (course_id, locale, status, title, authors) \
         VALUES ($1, 'ru', 'reviewed', '[COURSE ru]', '[{\"name\": \"[AUTHOR]\", \"role\": \"\"}]')",
    )
    .bind(course.id)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO catalog.module_translations (module_id, locale, status, title) \
         VALUES ($1, 'ru', 'reviewed', '[MODULE ru]')",
    )
    .bind(course.module_ids[0])
    .execute(pool)
    .await
    .unwrap();
    let lessons = [
        (
            course.lesson_ids[1],
            "reviewed",
            json!({"blocks": [{"type": "p", "content": ["[TEXT ru]"]}]}),
        ),
        (
            course.lesson_ids[2],
            "draft",
            json!({"name": "[LAB ru]", "description": "", "steps": [], "hint": "", "files": []}),
        ),
    ];
    for (lesson, status, body) in lessons {
        sqlx::query(
            "INSERT INTO catalog.lesson_translations (lesson_id, locale, status, title, body) \
             VALUES ($1, 'ru', $2, '[LESSON ru]', $3)",
        )
        .bind(lesson)
        .bind(status)
        .bind(body)
        .execute(pool)
        .await
        .unwrap();
    }
    // Step 19 wrote these the old way; readers get them through the revisions (D-240).
    sqlx::query("SELECT catalog.migrate_legacy_content()")
        .execute(pool)
        .await
        .unwrap();
    let issuer = TestIssuer::default();
    let state = LearningState::new(
        PgLearning::new(pool.clone()),
        Arc::new(PgCatalog::new(pool.clone())),
        Arc::new(Free),
        Arc::new(NoCertificates),
        Arc::new(Confirmed),
    );
    let (router, _) = learning::router().with_state(state).split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    let user = Uuid::now_v7();
    sqlx::query("INSERT INTO learning.enrollments (user_id, course_id) VALUES ($1, $2)")
        .bind(user)
        .bind(course.id)
        .execute(pool)
        .await
        .unwrap();
    let token = issuer.token(user, &["student"]);
    let ctx = Ctx {
        _db: db,
        client,
        token,
    };
    (ctx, course)
}

fn served(value: &Value) -> (&str, bool) {
    (
        value["locale"].as_str().unwrap(),
        value["localeFallback"].as_bool().unwrap(),
    )
}

#[tokio::test]
async fn a_lesson_page_comes_in_the_reviewed_language_with_its_body() {
    let (ctx, _) = setup().await;
    let uri = "/api/v1/me/learning/courses/c1/lessons/reading";
    let ru = ctx.get(uri, Some("ru")).await;
    assert_eq!(ru["lesson"]["title"], "[LESSON ru]");
    assert_eq!(served(&ru["lesson"]), ("ru", false));
    assert_eq!(
        ru["blocks"],
        json!([{"type": "p", "content": ["[TEXT ru]"]}])
    );
    assert_eq!(ru["module"]["title"], "[MODULE ru]");
    assert_eq!(served(&ru["module"]), ("ru", false));
    assert_eq!(ru["previous"]["title"], "[DARS] intro");
    assert_eq!(served(&ru["previous"]), ("uz", true));
    assert_eq!(ru["next"]["title"], "[DARS] lab-01", "a draft is not shown");

    let en = ctx.get(uri, Some("en")).await;
    assert_eq!(en["lesson"]["title"], "[DARS] reading");
    assert_eq!(en["blocks"][0]["text"], "[SARLAVHA]");
    assert_eq!(served(&en["lesson"]), ("uz", true));
    let uz = ctx.get(uri, None).await;
    assert_eq!(served(&uz["lesson"]), ("uz", false));
    assert_eq!(served(&uz["module"]), ("uz", false));
}

#[tokio::test]
async fn the_learn_page_dashboard_and_lab_say_the_language_of_each_text() {
    let (ctx, _) = setup().await;
    let learn = ctx.get("/api/v1/me/learning/courses/c1", Some("ru")).await;
    assert_eq!(learn["title"], "[COURSE ru]");
    assert_eq!(served(&learn), ("ru", false));
    assert_eq!(served(&learn["modules"][0]), ("ru", false));
    assert_eq!(served(&learn["modules"][1]), ("uz", true));
    assert_eq!(served(&learn["modules"][0]["items"][1]), ("ru", false));

    let dashboard = ctx.get("/api/v1/me/learning", Some("ru")).await;
    let active = &dashboard["active"][0];
    assert_eq!(active["title"], "[COURSE ru]");
    assert_eq!(active["author"], "[AUTHOR]");
    assert_eq!(served(active), ("ru", false));
    let next = &dashboard["next"];
    assert_eq!(next["title"], "[DARS] intro");
    assert_eq!(served(next), ("uz", true));
    assert_eq!(next["moduleTitle"], "[MODULE ru]");
    assert_eq!(next["moduleLocale"], "ru");
    let dashboard = ctx.get("/api/v1/me/learning", Some("en")).await;
    assert_eq!(served(&dashboard["active"][0]), ("uz", true));

    let lab = ctx.get("/api/v1/courses/c1/labs/lab-01", Some("ru")).await;
    assert_eq!(lab["name"], "[LAB]", "the draft translation is not shown");
    assert_eq!(served(&lab), ("uz", true));
}
