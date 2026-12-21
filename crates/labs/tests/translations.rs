//! Lab templates in the reader's language (step 19, D-213): the catalogue, the playgrounds, a
//! lesson's lab card and a session give a reviewed translation of the version they show, else
//! the Uzbek texts, and say which.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use catalog::PgCatalog;
use catalog::testing::{CreatedCourse, NewCourse, insert_course};
use labs::app::LabsConfig;
use labs::{LabsPorts, LabsRedis, LabsState};
use learning::PgLearning;
use learning::app::{ConfirmedEmail, Entitlements};
use platform::auth::AuthUser;
use platform::error::ApiResult;
use platform::testing::{TestClient, TestDb, TestIssuer, TestResponse, test_db};
use platform::vocab::Plan;
use serde_json::{Value, json};
use uuid::Uuid;

struct Team;

#[async_trait::async_trait]
impl Entitlements for Team {
    async fn plan(&self, _user: Uuid) -> anyhow::Result<Plan> {
        Ok(Plan::Team)
    }
}

struct Confirmed;

#[async_trait::async_trait]
impl ConfirmedEmail for Confirmed {
    async fn confirmed(&self, _user: &AuthUser) -> ApiResult<bool> {
        Ok(true)
    }
}

fn spec(id: &str, version: u32, playground: bool) -> Value {
    let mut spec = json!({
        "id": id, "version": version, "title": format!("[LAB] {id}"), "kind": "k8s",
        "description": "[TAVSIF]", "playground": playground,
        "resources": {"cpu": "1", "memory": "1Gi", "ttl_minutes": 30},
        "tasks": [{"id": "t1", "text": "[VAZIFA]", "checks": ["done"]}],
        "checks": [{"id": "done", "type": "answer", "prompt": "[SAVOL]", "expect": "x",
                    "points": 100}],
        "hints": ["[MASLAHAT]"],
        "pass_points": 100
    });
    if !playground {
        spec["catalogue"] = json!({"track": "k8s-basics", "difficulty": "easy",
                                   "estimated_minutes": 10, "status": "ready"});
    }
    spec
}

struct Ctx {
    db: TestDb,
    client: TestClient,
    token: String,
    course: CreatedCourse,
}

async fn setup() -> Ctx {
    let db = test_db(&[&catalog::MIGRATOR, &learning::MIGRATOR, &labs::MIGRATOR]).await;
    let redis = platform::testing::redis().await;
    let state = LabsState::new(
        LabsConfig::default(),
        db.pool.clone(),
        LabsRedis {
            connection: redis.clone(),
            client: redis::Client::open(platform::testing::redis_url().await).unwrap(),
            prefix: format!("t{}", Uuid::new_v4().simple()),
        },
        LabsPorts {
            catalog: Arc::new(PgCatalog::new(db.pool.clone())),
            learning: Arc::new(PgLearning::new(db.pool.clone())),
            entitlements: Arc::new(Team),
            email: Arc::new(Confirmed),
        },
        "kubesec-admin",
    );
    let issuer = TestIssuer::default();
    let (router, _) = labs::router().with_state(state).split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    let user = Uuid::now_v7();
    let token = issuer.token(user, &["student"]);
    // `pods` has a published version 2 (version 1 was disabled); `other` and `play` version 1.
    let templates = [
        ("pods", 1, "disabled", false),
        ("pods", 2, "published", false),
        ("other", 1, "published", false),
        ("play", 1, "published", true),
    ];
    for (id, version, status, playground) in templates {
        let spec = spec(id, version, playground);
        sqlx::query(
            "INSERT INTO labs.templates (id, version, status, kind, title, playground, source, \
             spec, published_at) VALUES ($1, $2, $3, 'k8s', $4, $5, '', $6, now())",
        )
        .bind(id)
        .bind(i32::try_from(version).unwrap())
        .bind(status)
        .bind(spec["title"].as_str().unwrap())
        .bind(playground)
        .bind(&spec)
        .execute(&db.pool)
        .await
        .unwrap();
    }
    // The course's lab lesson runs `pods`, and the learner is enrolled.
    let course = insert_course(&db.pool, &NewCourse::sample("pods-course")).await;
    sqlx::query("UPDATE catalog.lessons SET lab_template = 'pods' WHERE id = $1")
        .bind(course.lesson_ids[2])
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO learning.enrollments (user_id, course_id) VALUES ($1, $2)")
        .bind(user)
        .bind(course.id)
        .execute(&db.pool)
        .await
        .unwrap();
    Ctx {
        db,
        client,
        token,
        course,
    }
}

impl Ctx {
    /// Stores `locale` texts of a template version.
    async fn translate(&self, id: &str, version: i32, locale: &str, status: &str) {
        let tag = format!("{locale} v{version}");
        sqlx::query(
            "INSERT INTO labs.template_translations (template_id, locale, status, version, \
             title, description, tasks, checks, hints) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(id)
        .bind(locale)
        .bind(status)
        .bind(version)
        .bind(format!("[LAB {tag}]"))
        .bind(format!("[DESC {tag}]"))
        .bind(json!({"t1": format!("[TASK {tag}]")}))
        .bind(json!({"done": {"title": format!("[CHECK {tag}]"), "prompt": "[Q]"}}))
        .bind(vec![format!("[HINT {tag}]")])
        .execute(&self.db.pool)
        .await
        .unwrap();
    }

    async fn send(&self, method: Method, uri: &str, language: &str, body: Value) -> TestResponse {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header(header::ACCEPT_LANGUAGE, language)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        self.client.send(request).await
    }

    async fn get(&self, uri: &str, language: &str) -> Value {
        let got = self.send(Method::GET, uri, language, Value::Null).await;
        assert_eq!(got.status, StatusCode::OK, "{uri}: {}", got.json);
        got.json
    }
}

fn lab<'a>(track: &'a Value, id: &str) -> &'a Value {
    track["labs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|lab| lab["templateId"] == id)
        .unwrap()
}

fn served(value: &Value) -> (&str, bool) {
    (
        value["locale"].as_str().unwrap(),
        value["localeFallback"].as_bool().unwrap(),
    )
}

#[tokio::test]
async fn the_catalogue_and_playgrounds_give_reviewed_translations_of_the_published_version() {
    let ctx = setup().await;
    ctx.translate("pods", 2, "ru", "reviewed").await;
    // Reviewed, but for a version learners no longer start: not shown.
    ctx.translate("pods", 1, "en", "reviewed").await;
    ctx.translate("other", 1, "ru", "draft").await;
    ctx.translate("play", 1, "ru", "draft").await;
    sqlx::query(
        "INSERT INTO catalog.course_translations (course_id, locale, status, title) \
         VALUES ($1, 'ru', 'reviewed', '[COURSE ru]')",
    )
    .bind(ctx.course.id)
    .execute(&ctx.db.pool)
    .await
    .unwrap();

    let ru = ctx.get("/api/v1/labs/catalogue", "ru").await;
    let track = &ru["tracks"][0];
    assert_eq!(track["course"]["title"], "[COURSE ru]");
    assert_eq!(served(&track["course"]), ("ru", false));
    let pods = lab(track, "pods");
    assert_eq!(pods["title"], "[LAB ru v2]");
    assert_eq!(pods["description"], "[DESC ru v2]");
    assert_eq!(served(pods), ("ru", false));
    let other = lab(track, "other");
    assert_eq!(other["title"], "[LAB] other", "a draft is not shown");
    assert_eq!(served(other), ("uz", true));

    let en = ctx.get("/api/v1/labs/catalogue", "en").await;
    let pods = lab(&en["tracks"][0], "pods");
    assert_eq!(
        pods["title"], "[LAB] pods",
        "version 1's texts are not shown"
    );
    assert_eq!(served(pods), ("uz", true));
    assert_eq!(served(&en["tracks"][0]["course"]), ("uz", true));

    let play = ctx.get("/api/v1/labs/playgrounds", "ru").await;
    assert_eq!(play[0]["title"], "[LAB] play");
    assert_eq!(served(&play[0]), ("uz", true));
    let play = ctx.get("/api/v1/labs/playgrounds", "uz").await;
    assert_eq!(served(&play[0]), ("uz", false));
}

#[tokio::test]
async fn a_lesson_lab_and_its_session_come_in_the_reviewed_language() {
    let ctx = setup().await;
    ctx.translate("pods", 2, "ru", "reviewed").await;
    let lesson = ctx.course.lesson_ids[2];

    let cards = ctx
        .get(&format!("/api/v1/lessons/{lesson}/labs"), "ru")
        .await;
    let card = &cards[0];
    assert_eq!(card["title"], "[LAB ru v2]");
    assert_eq!(card["tasks"][0]["text"], "[TASK ru v2]");
    assert_eq!(card["tasks"][0]["checks"][0]["title"], "[CHECK ru v2]");
    assert_eq!(card["tasks"][0]["checks"][0]["prompt"], "[Q]");
    assert_eq!(served(card), ("ru", false));
    let cards = ctx
        .get(&format!("/api/v1/lessons/{lesson}/labs"), "en")
        .await;
    assert_eq!(cards[0]["tasks"][0]["text"], "[VAZIFA]");
    assert_eq!(served(&cards[0]), ("uz", true));

    let started = ctx
        .send(
            Method::POST,
            "/api/v1/labs/sessions",
            "ru",
            json!({"templateId": "pods", "lessonId": lesson}),
        )
        .await;
    assert_eq!(started.status, StatusCode::CREATED, "{}", started.json);
    assert_eq!(started.json["title"], "[LAB ru v2]");
    assert_eq!(started.json["hints"], json!(["[HINT ru v2]"]));
    assert_eq!(served(&started.json), ("ru", false));
    let id = started.json["id"].as_str().unwrap();
    let session = ctx.get(&format!("/api/v1/labs/sessions/{id}"), "en").await;
    assert_eq!(session["title"], "[LAB] pods");
    assert_eq!(session["hints"], json!(["[MASLAHAT]"]));
    assert_eq!(served(&session), ("uz", true));
    let mine = ctx.get("/api/v1/me/labs/sessions", "ru").await;
    assert_eq!(mine[0]["tasks"][0]["text"], "[TASK ru v2]");
    assert_eq!(served(&mine[0]), ("ru", false));
}
