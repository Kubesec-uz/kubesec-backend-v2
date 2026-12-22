//! Lab administration (step 13, W1): overview with names, sessions, stop, test runs and the
//! settings with the kill switch, each change with its audit row.

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use learning::app::{ConfirmedEmail, Entitlements};
use platform::auth::AuthUser;
use platform::error::ApiResult;
use platform::testing::{TestClient, TestDb, TestIssuer, test_db};
use platform::vocab::Plan;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::common::{ADMIN_ROLE, app_with_labs, audit_outcomes, profile};

struct Free;

#[async_trait::async_trait]
impl Entitlements for Free {
    async fn plan(&self, _user: Uuid) -> anyhow::Result<Plan> {
        Ok(Plan::Free)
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
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    admin: Uuid,
}

impl Ctx {
    async fn send(&self, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let token = self.issuer.token(self.admin, &[ADMIN_ROLE]);
        let res = self.client.json(method, uri, Some(&token), body).await;
        (res.status, res.json)
    }

    /// `send` with `Accept-Language: <language>`.
    async fn send_in(&self, language: &str, method: Method, uri: &str) -> (StatusCode, Value) {
        let token = self.issuer.token(self.admin, &[ADMIN_ROLE]);
        let res = self
            .client
            .in_language(language)
            .json(method, uri, Some(&token), None)
            .await;
        (res.status, res.json)
    }
}

async fn setup() -> Ctx {
    let db = test_db(&[
        &accounts::MIGRATOR,
        &catalog::MIGRATOR,
        &learning::MIGRATOR,
        &labs::MIGRATOR,
        &admin::MIGRATOR,
    ])
    .await;
    let labs = labs::LabsState::new(
        labs::app::LabsConfig::default(),
        db.pool.clone(),
        labs::LabsRedis::open(
            &secrecy::SecretString::from(platform::testing::redis_url().await),
            platform::testing::redis().await,
            format!("t{}", Uuid::new_v4().simple()),
        )
        .unwrap(),
        labs::LabsPorts {
            catalog: Arc::new(catalog::PgCatalog::new(db.pool.clone())),
            learning: Arc::new(learning::PgLearning::new(db.pool.clone())),
            entitlements: Arc::new(Free),
            email: Arc::new(Confirmed),
        },
        ADMIN_ROLE,
    );
    let (issuer, client) = app_with_labs(&db.pool, Arc::new(labs));
    let admin = profile(&db.pool, "[ADMIN]", "admin@example.test").await;
    let spec = json!({
        "id": "k8s-play", "version": 1, "title": "Kubernetes maydoni", "kind": "k8s",
        "playground": true, "resources": {"cpu": "1", "memory": "1Gi", "ttl_minutes": 30}
    });
    sqlx::query(
        "INSERT INTO labs.templates (id, version, status, kind, title, playground, source, spec) \
         VALUES ('k8s-play', 1, 'draft', 'k8s', 'Kubernetes maydoni', true, '', $1)",
    )
    .bind(spec)
    .execute(&db.pool)
    .await
    .unwrap();
    Ctx {
        db,
        issuer,
        client,
        admin,
    }
}

#[tokio::test]
async fn test_runs_sessions_and_stop_are_audited() {
    let ctx = setup().await;
    // The session answers in the administrator's language: k8s-play has no English text, so
    // the Uzbek source comes with `localeFallback`.
    let (status, run) = ctx
        .send_in(
            "en",
            Method::POST,
            "/api/v1/admin/labs/templates/k8s-play/versions/1/test-runs",
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{run}");
    assert_eq!(run["purpose"], "test_run");
    assert_eq!(run["state"], "queued");
    assert_eq!(
        (&run["locale"], &run["localeFallback"]),
        (&json!("uz"), &json!(true))
    );
    let (status, refused) = ctx
        .send(
            Method::POST,
            "/api/v1/admin/labs/templates/k8s-play/versions/1/test-runs",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "one live session");
    assert_eq!(refused["code"], "lab-active-exists");
    let (status, _) = ctx
        .send(
            Method::POST,
            "/api/v1/admin/labs/templates/k8s-play/versions/7/test-runs",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, overview) = ctx.send(Method::GET, "/api/v1/admin/labs", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(overview["activeSessions"][0]["userName"], "[ADMIN]");
    assert_eq!(overview["settings"]["maxQueue"], 20);
    let (_, listed) = ctx
        .send(
            Method::GET,
            "/api/v1/admin/labs/sessions?state=queued",
            None,
        )
        .await;
    assert_eq!(listed.as_array().unwrap().len(), 1);

    let id = run["id"].as_str().unwrap();
    let stop = format!("/api/v1/admin/labs/sessions/{id}/stop");
    let (status, stopped) = ctx.send_in("ru", Method::POST, &stop).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stopped["endReason"], "admin");
    assert_eq!(stopped["localeFallback"], true, "asked in Russian");
    let (status, _) = ctx.send(Method::POST, &stop, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "no longer live");

    let audit = audit_outcomes(&ctx.db.pool).await;
    let row = |action: &str, target: &str, outcome: &str| {
        (action.to_owned(), target.to_owned(), outcome.to_owned())
    };
    assert_eq!(
        audit,
        vec![
            row("lab.template_test_run", "lab_template:k8s-play@1", "done"),
            row("lab.template_test_run", "lab_template:k8s-play@1", "failed"),
            row("lab.template_test_run", "lab_template:k8s-play@7", "failed"),
            row("lab.session_stop", &format!("lab_session:{id}"), "done"),
            row("lab.session_stop", &format!("lab_session:{id}"), "failed"),
        ]
    );
}

#[tokio::test]
async fn settings_are_validated_audited_and_pause_the_queue() {
    let ctx = setup().await;
    let (_, run) = ctx
        .send(
            Method::POST,
            "/api/v1/admin/labs/templates/k8s-play/versions/1/test-runs",
            None,
        )
        .await;
    let (status, settings) = ctx
        .send(Method::GET, "/api/v1/admin/labs/settings", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(settings["dailyMinutesPerUser"], 90);

    let mut bad = settings.clone();
    bad["terminalsPerUser"] = json!(0);
    let (status, _) = ctx
        .send(Method::PUT, "/api/v1/admin/labs/settings", Some(bad))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let mut paused = settings.clone();
    paused["paused"] = json!(true);
    paused["dailyMinutesPerUser"] = json!(60);
    let (status, saved) = ctx
        .send(
            Method::PUT,
            "/api/v1/admin/labs/settings",
            Some(paused.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(saved, paused);
    let state: String =
        sqlx::query_scalar("SELECT end_reason FROM labs.sessions WHERE id = $1::uuid")
            .bind(run["id"].as_str().unwrap())
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(state, "paused");
    let actions: Vec<String> = audit_outcomes(&ctx.db.pool)
        .await
        .into_iter()
        .map(|(action, _, outcome)| format!("{action}:{outcome}"))
        .collect();
    assert_eq!(
        actions,
        [
            "lab.template_test_run:done",
            "lab.settings:failed",
            "lab.settings:done"
        ]
    );
}

/// The overview's and the template list's figures count the ended lesson and catalogue sessions
/// of the last 30 days: one passed 30 minutes after it was ready, one did not. A playground
/// session and one of 40 days ago are left out. (The overview's pass rate was a `numeric` and
/// failed to decode as soon as one counted session had ended.)
#[tokio::test]
async fn the_template_figures_count_ended_lesson_and_catalogue_sessions() {
    let ctx = setup().await;
    let user = profile(&ctx.db.pool, "Learner", "learner@example.test").await;
    let ended = |purpose: &'static str, lesson: Option<Uuid>, passed: bool, days_ago: i32| {
        sqlx::query(
            "INSERT INTO labs.sessions (id, user_id, template_id, template_version, purpose, \
                 lesson_id, kind, state, queued_at, ready_at, passed_at, ended_at, end_reason) \
             VALUES ($1, $2, 'k8s-play', 1, $3, $4, 'k8s', 'stopped', \
                 now() - make_interval(days => $5, hours => 3), \
                 now() - make_interval(days => $5, hours => 2), \
                 CASE WHEN $6 THEN now() - make_interval(days => $5, hours => 2) \
                     + interval '30 minutes' END, \
                 now() - make_interval(days => $5, hours => 1), 'stopped')",
        )
        .bind(Uuid::new_v4())
        .bind(user)
        .bind(purpose)
        .bind(lesson)
        .bind(days_ago)
        .bind(passed)
        .execute(&ctx.db.pool)
    };
    ended("lesson", Some(Uuid::new_v4()), true, 0)
        .await
        .unwrap();
    ended("catalogue", None, false, 0).await.unwrap();
    ended("playground", None, false, 0).await.unwrap();
    ended("lesson", Some(Uuid::new_v4()), false, 40)
        .await
        .unwrap();

    let (status, overview) = ctx.send(Method::GET, "/api/v1/admin/labs", None).await;
    assert_eq!(status, StatusCode::OK, "{overview}");
    let (status, listed) = ctx
        .send(Method::GET, "/api/v1/admin/labs/templates", None)
        .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    for template in [&overview["templates"][0], &listed[0]] {
        assert_eq!(template["id"], "k8s-play");
        assert_eq!(template["passRate"], 50, "{template}");
        assert_eq!(template["medianMinutes"], 30, "{template}");
    }
}
