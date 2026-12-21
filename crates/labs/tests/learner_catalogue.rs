//! The learners' lab catalogue (step 15, D-191, D-192): `GET /api/v1/labs/catalogue` lists the
//! published catalogue labs by track with the caller's status, a catalogue lab starts without a
//! lesson, and its first pass earns KUBE points once (`labs.awards`, `lab.passed`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use catalog::PgCatalog;
use catalog::testing::{CreatedCourse, NewCourse, insert_course};
use labs::app::LabsConfig;
use labs::template::LabTemplate;
use labs::{LabsPorts, LabsRedis, LabsState};
use learning::PgLearning;
use learning::app::{ConfirmedEmail, Entitlements};
use platform::auth::AuthUser;
use platform::error::ApiResult;
use platform::testing::{TestClient, TestDb, TestIssuer, TestResponse, test_db};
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

struct FromToken;

#[async_trait::async_trait]
impl ConfirmedEmail for FromToken {
    async fn confirmed(&self, user: &AuthUser) -> ApiResult<bool> {
        Ok(user.email_verified)
    }
}

/// A `k8s` template; `catalogue` is `(track, difficulty, minutes)`, `None` for a lesson-only lab.
fn spec(id: &str, catalogue: Option<(&str, &str, u32)>, plan: &str) -> Value {
    let mut spec = json!({
        "id": id, "version": 1, "title": format!("[LAB] {id}"), "kind": "k8s",
        "description": "[TAVSIF]",
        "access": {"plan": plan},
        "resources": {"cpu": "1", "memory": "1Gi", "ttl_minutes": 30},
        "tasks": [{"id": "t1", "text": "[VAZIFA]", "checks": ["done"]}],
        "checks": [{"id": "done", "type": "answer", "prompt": "?", "expect": "x", "points": 100}],
        "pass_points": 100
    });
    if let Some((track, difficulty, minutes)) = catalogue {
        spec["catalogue"] = json!({"track": track, "difficulty": difficulty,
                                   "estimated_minutes": minutes, "tags": ["tag"],
                                   "status": "ready"});
    }
    spec
}

struct Ctx {
    db: TestDb,
    client: TestClient,
    user: Uuid,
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
            entitlements: Arc::new(Free),
            email: Arc::new(FromToken),
        },
        "kubesec-admin",
    );
    let issuer = TestIssuer::default();
    let (router, _) = labs::router().with_state(state).split_for_parts();
    let router = router.layer(platform::auth::layer(issuer.authenticator()));
    let client = TestClient::new(router);
    let user = Uuid::now_v7();
    let token = issuer.token(user, &["student"]);
    // The course's lab lesson runs `pods`, so the k8s-basics track links the course.
    let course = insert_course(&db.pool, &NewCourse::sample("pods-course")).await;
    sqlx::query("UPDATE catalog.lessons SET lab_template = 'pods' WHERE id = $1")
        .bind(course.lesson_ids[2])
        .execute(&db.pool)
        .await
        .unwrap();
    let templates = [
        (
            "git-hard",
            spec("git-hard", Some(("git", "hard", 30)), "free"),
            "published",
            false,
        ),
        (
            "git-easy",
            spec("git-easy", Some(("git", "easy", 10)), "free"),
            "published",
            false,
        ),
        (
            "git-pro",
            spec("git-pro", Some(("git", "medium", 20)), "pro"),
            "published",
            false,
        ),
        (
            "pods",
            spec("pods", Some(("k8s-basics", "medium", 20)), "free"),
            "published",
            false,
        ),
        // Not in the catalogue: a draft, a lesson-only lab, a playground.
        (
            "git-draft",
            spec("git-draft", Some(("git", "easy", 10)), "free"),
            "draft",
            false,
        ),
        // A track with no published lab: "Tez orada", with its one draft "tayyorlanmoqda".
        (
            "bash-draft",
            spec("bash-draft", Some(("bash-scripting", "easy", 10)), "free"),
            "draft",
            false,
        ),
        // Disabled by an admin: not coming either.
        (
            "tofu-off",
            spec("tofu-off", Some(("opentofu", "easy", 10)), "free"),
            "disabled",
            false,
        ),
        (
            "lesson-only",
            spec("lesson-only", None, "free"),
            "published",
            false,
        ),
        (
            "play",
            spec("play", Some(("git", "easy", 10)), "free"),
            "published",
            true,
        ),
    ];
    for (id, spec, status, playground) in templates {
        sqlx::query(
            "INSERT INTO labs.templates (id, version, status, kind, title, playground, source, \
             spec, published_at) VALUES ($1, 1, $2, 'k8s', $3, $4, '', $5, now())",
        )
        .bind(id)
        .bind(status)
        .bind(spec["title"].as_str().unwrap())
        .bind(playground)
        .bind(&spec)
        .execute(&db.pool)
        .await
        .unwrap();
    }
    Ctx {
        db,
        client,
        user,
        token,
        course,
    }
}

impl Ctx {
    async fn catalogue(&self) -> Value {
        let got = self
            .client
            .get("/api/v1/labs/catalogue", Some(&self.token))
            .await;
        assert_eq!(got.status, StatusCode::OK, "{}", got.json);
        got.json
    }

    async fn start(&self, template: &str) -> TestResponse {
        self.client
            .json(
                Method::POST,
                "/api/v1/labs/sessions",
                Some(&self.token),
                Some(json!({"templateId": template})),
            )
            .await
    }

    async fn template(&self, id: &str) -> LabTemplate {
        let spec: Value =
            sqlx::query_scalar("SELECT spec FROM labs.templates WHERE id = $1 AND version = 1")
                .bind(id)
                .fetch_one(&self.db.pool)
                .await
                .unwrap();
        serde_json::from_value(spec).unwrap()
    }

    async fn award(&self, session: Uuid, template: &str) -> Option<labs::app::LabPassed> {
        let template = self.template(template).await;
        let mut tx = self.db.pool.begin().await.unwrap();
        let awarded = labs::store::award_first_pass(&mut tx, session, self.user, &template)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        awarded
    }
}

fn lab<'a>(catalogue: &'a Value, track: usize, id: &str) -> &'a Value {
    catalogue["tracks"][track]["labs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|lab| lab["templateId"] == id)
        .unwrap_or_else(|| panic!("no {id} in track {track}: {catalogue}"))
}

#[tokio::test]
async fn the_catalogue_lists_published_labs_by_track() {
    let ctx = setup().await;
    let anonymous = ctx.client.get("/api/v1/labs/catalogue", None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);

    let got = ctx.catalogue().await;
    assert_eq!(
        got["stats"],
        json!({"passed": 0, "total": 4, "inProgress": 0, "points": 0, "monthPoints": 0,
               "dailyMinutes": 90, "minutesLeftToday": 90})
    );
    assert_eq!(got["active"], Value::Null);
    let tracks: Vec<&str> = got["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["track"].as_str().unwrap())
        .collect();
    assert_eq!(tracks, ["git", "k8s-basics"], "track order (D-181)");
    let git = &got["tracks"][0];
    let ids: Vec<&str> = git["labs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["templateId"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["git-easy", "git-pro", "git-hard"], "easiest first");
    assert_eq!((&git["passed"], &git["total"]), (&json!(0), &json!(3)));
    assert_eq!(git["course"], Value::Null);
    assert_eq!(
        lab(&got, 0, "git-easy"),
        &json!({"templateId": "git-easy", "title": "[LAB] git-easy", "description": "[TAVSIF]",
                "track": "git", "difficulty": "easy", "environment": "container",
                "estimatedMinutes": 10, "points": 20, "plan": "free", "locked": false,
                "status": "new", "sessionId": null, "tags": ["tag"],
                "locale": "uz", "localeFallback": false})
    );
    assert_eq!(lab(&got, 0, "git-pro")["locked"], true);
    assert_eq!(lab(&got, 0, "git-hard")["points"], 50);
    let pods = &got["tracks"][1];
    assert_eq!(pods["labs"][0]["environment"], "kubernetes");
    assert_eq!(
        pods["course"],
        json!({"slug": "pods-course", "title": "[KURS] pods-course", "locale": "uz",
               "localeFallback": false})
    );
    let upcoming = got["upcoming"].as_array().unwrap();
    assert_eq!(upcoming.len(), 8);
    assert_eq!(
        upcoming[0],
        json!({"track": "linux-basics", "preparing": 0})
    );
    assert_eq!(
        upcoming[1],
        json!({"track": "bash-scripting", "preparing": 1}),
        "the draft is being prepared"
    );
    assert_eq!(
        upcoming[6],
        json!({"track": "opentofu", "preparing": 0}),
        "a disabled lab is not being prepared"
    );
    assert!(upcoming.iter().all(|u| u["track"] != "git"));

    // A course that is not published links nothing.
    sqlx::query("UPDATE catalog.courses SET status = 'draft' WHERE id = $1")
        .bind(ctx.course.id)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(ctx.catalogue().await["tracks"][1]["course"], Value::Null);
}

#[tokio::test]
async fn a_catalogue_lab_starts_without_a_lesson() {
    let ctx = setup().await;
    let lesson_only = ctx.start("lesson-only").await;
    assert_eq!(lesson_only.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(lesson_only.json["code"], "lab-lesson-required");
    let pro = ctx.start("git-pro").await;
    assert_eq!(pro.status, StatusCode::PAYMENT_REQUIRED, "{}", pro.json);
    let draft = ctx.start("git-draft").await;
    assert_eq!(draft.status, StatusCode::NOT_FOUND);

    let started = ctx.start("git-easy").await;
    assert_eq!(started.status, StatusCode::CREATED, "{}", started.json);
    assert_eq!(started.json["purpose"], "catalogue");
    assert_eq!(started.json["lessonId"], Value::Null);
    let id = started.json["id"].clone();

    let got = ctx.catalogue().await;
    assert_eq!(got["active"]["id"], id);
    assert_eq!(got["stats"]["inProgress"], 1);
    let easy = lab(&got, 0, "git-easy");
    assert_eq!(easy["status"], "in_progress");
    assert_eq!(easy["sessionId"], id);

    // Ended, it is still in progress, with nothing to continue.
    sqlx::query(
        "UPDATE labs.sessions SET state = 'stopped', ended_at = now(), end_reason = 'stopped' \
         WHERE id = $1::uuid",
    )
    .bind(id.as_str().unwrap())
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    let got = ctx.catalogue().await;
    assert_eq!(got["active"], Value::Null);
    let easy = lab(&got, 0, "git-easy");
    assert_eq!(easy["status"], "in_progress");
    assert_eq!(easy["sessionId"], Value::Null);
}

#[tokio::test]
async fn the_first_pass_earns_kube_points_once() {
    let ctx = setup().await;
    let started = ctx.start("git-hard").await;
    assert_eq!(started.status, StatusCode::CREATED, "{}", started.json);
    let session: Uuid = serde_json::from_value(started.json["id"].clone()).unwrap();
    sqlx::query(
        "UPDATE labs.sessions SET state = 'passed', ready_at = now(), passed_at = now(), \
         expires_at = now() + interval '5 minutes', points = 100 WHERE id = $1",
    )
    .bind(session)
    .execute(&ctx.db.pool)
    .await
    .unwrap();

    let event = ctx.award(session, "git-hard").await.expect("first pass");
    assert_eq!(event.points, 50);
    assert_eq!(event.template_id, "git-hard");
    assert!(
        ctx.award(Uuid::now_v7(), "git-hard").await.is_none(),
        "a second pass earns nothing"
    );
    assert!(
        ctx.award(session, "lesson-only").await.is_none(),
        "not a catalogue lab"
    );
    let events: Vec<(String, Value)> =
        sqlx::query_as("SELECT type, payload FROM labs.outbox ORDER BY created_at")
            .fetch_all(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, "lab.passed");
    assert_eq!(events[0].1["data"]["points"], 50);
    assert_eq!(events[0].1["data"]["difficulty"], "hard");
    assert_eq!(
        events[0].1["actor"],
        json!({"kind": "user", "id": ctx.user})
    );

    let got = ctx.catalogue().await;
    assert_eq!(got["stats"]["passed"], 1);
    assert_eq!(got["stats"]["points"], 50);
    assert_eq!(got["stats"]["monthPoints"], 50);
    assert_eq!(got["tracks"][0]["passed"], 1);
    assert_eq!(lab(&got, 0, "git-hard")["status"], "passed");

    // Points from an earlier month do not count for this one.
    sqlx::query("UPDATE labs.awards SET awarded_at = now() - interval '40 days'")
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    let got = ctx.catalogue().await;
    assert_eq!(got["stats"]["monthPoints"], 0);
    assert_eq!(got["stats"]["points"], 50, "the total keeps them");
}
