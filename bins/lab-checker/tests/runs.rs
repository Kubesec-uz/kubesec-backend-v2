//! Check runs end to end on the fake driver (step 13, W2): the learner's route queues a run, the
//! checker grades it and stores the results, a pass verifies the lesson and cuts the expiry; and
//! the three seed labs, each solved two ways and once wrongly.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use catalog::testing::{NewCourse, insert_course};
use lab_checker::grade::PROBE_WAIT;
use lab_checker::{Checker, Metrics};
use labs::app::LabsConfig;
use labs::driver::{EnvironmentDriver, EnvironmentHandle, ExecOutput};
use labs::fake::{FakeDriver, failed, ok};
use labs::template::EnvironmentKind;
use platform::testing::{TestClient, TestDb, TestIssuer, test_db};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

/// Every learner has the plan (plans are not part of these tests).
struct Pro;

#[async_trait::async_trait]
impl learning::app::Entitlements for Pro {
    async fn plan(&self, _user: Uuid) -> anyhow::Result<platform::vocab::Plan> {
        Ok(platform::vocab::Plan::Pro)
    }
}

/// The token's claim decides (the identity provider is not part of these tests).
struct FromToken;

#[async_trait::async_trait]
impl learning::app::ConfirmedEmail for FromToken {
    async fn confirmed(&self, user: &platform::auth::AuthUser) -> platform::error::ApiResult<bool> {
        Ok(user.email_verified)
    }
}

struct World {
    db: TestDb,
    client: TestClient,
    issuer: TestIssuer,
    learner: Uuid,
    lesson: Uuid,
    course: Uuid,
    linux: FakeDriver,
    k8s: FakeDriver,
    checker: Checker,
    metrics: Arc<Metrics>,
}

async fn world() -> World {
    let db = test_db(&[&catalog::MIGRATOR, &learning::MIGRATOR, &labs::MIGRATOR]).await;
    let pool = db.pool.clone();
    labs::import_seed_labs(&pool, true).await.unwrap();
    let course = insert_course(&pool, &NewCourse::sample("lab-kursi")).await;
    let learner = Uuid::now_v7();
    sqlx::query("INSERT INTO learning.enrollments (user_id, course_id) VALUES ($1, $2)")
        .bind(learner)
        .bind(course.id)
        .execute(&pool)
        .await
        .unwrap();
    let prefix = format!("t{}", Uuid::now_v7().simple());
    let redis = platform::testing::redis().await;
    let state = labs::LabsState::new(
        LabsConfig::default(),
        pool.clone(),
        labs::LabsRedis {
            connection: redis.clone(),
            client: redis::Client::open(platform::testing::redis_url().await).unwrap(),
            prefix: prefix.clone(),
        },
        labs::LabsPorts {
            catalog: Arc::new(catalog::PgCatalog::new(pool.clone())),
            learning: Arc::new(learning::PgLearning::new(pool.clone())),
            entitlements: Arc::new(Pro),
            email: Arc::new(FromToken),
        },
        "kubesec-admin",
    )
    .with_checks(pool.clone(), redis.clone(), &prefix);
    let issuer = TestIssuer::default();
    let (router, _) = labs::router().with_state(state).split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    let linux = FakeDriver::new(EnvironmentKind::Linux, 4);
    let k8s = FakeDriver::new(EnvironmentKind::K8s, 4);
    let metrics = Arc::new(Metrics::default());
    let checker = Checker::new(
        pool.clone(),
        Some(redis),
        &prefix,
        vec![
            Arc::new(k8s.clone()) as Arc<dyn EnvironmentDriver>,
            Arc::new(linux.clone()),
        ],
        "registry.lab:5000".to_owned(),
        Arc::new(learning::PgLearning::new(pool.clone())),
        Arc::new(catalog::PgCatalog::new(pool.clone())),
        Arc::clone(&metrics),
    );
    World {
        db,
        client,
        issuer,
        learner,
        lesson: course.lesson_ids[2],
        course: course.id,
        linux,
        k8s,
        checker,
        metrics,
    }
}

impl World {
    fn pool(&self) -> &PgPool {
        &self.db.pool
    }

    /// A `ready` lesson session of `template`'s newest version on the fake, with its seeds.
    async fn session(&self, template: &str, kind: &str, seed: Value) -> Uuid {
        let id = self.session_for(template, kind, seed).await;
        sqlx::query("UPDATE labs.sessions SET purpose = 'lesson', lesson_id = $2, course_id = $3 WHERE id = $1")
            .bind(id)
            .bind(self.lesson)
            .bind(self.course)
            .execute(self.pool())
            .await
            .unwrap();
        id
    }

    /// A `ready` catalogue session (no lesson, D-191) of `template`'s newest version on the fake.
    async fn session_for(&self, template: &str, kind: &str, seed: Value) -> Uuid {
        let id = Uuid::now_v7();
        let env = EnvironmentHandle {
            driver: "fake".to_owned(),
            environment_id: Uuid::now_v7(),
            pool: "fake-pool".to_owned(),
            data: Value::Null,
        };
        sqlx::query(
            "INSERT INTO labs.sessions (id, user_id, template_id, template_version, purpose,
                 lesson_id, course_id, kind, state, environment, pool, simulated, ready_at,
                 expires_at)
             VALUES ($1, $2, $3, (SELECT max(version) FROM labs.templates WHERE id = $3),
                     'catalogue', NULL, NULL, $4, 'ready', $5, 'fake-pool', true, now(),
                     now() + interval '45 minutes')",
        )
        .bind(id)
        .bind(self.learner)
        .bind(template)
        .bind(kind)
        .bind(serde_json::to_value(&env).unwrap())
        .execute(self.pool())
        .await
        .unwrap();
        sqlx::query("INSERT INTO labs.session_seeds (session_id, seed) VALUES ($1, $2)")
            .bind(id)
            .bind(seed)
            .execute(self.pool())
            .await
            .unwrap();
        id
    }

    fn token(&self) -> String {
        self.issuer.token(self.learner, &[])
    }

    async fn check(&self, session: Uuid, answers: Value) -> platform::testing::TestResponse {
        self.client
            .json(
                Method::POST,
                &format!("/api/v1/labs/sessions/{session}/checks"),
                Some(&self.token()),
                Some(json!({ "answers": answers })),
            )
            .await
    }

    /// Queues a run and lets the checker grade it; returns the run.
    async fn graded(&self, session: Uuid, answers: Value) -> Value {
        let queued = self.check(session, answers).await;
        assert_eq!(queued.status, StatusCode::ACCEPTED, "{}", queued.json);
        assert_eq!(queued.json["state"], "queued");
        assert_eq!(self.state(session).await, "checking");
        assert_eq!(self.checker.drain().await.unwrap(), 1);
        let history = self
            .client
            .get(
                &format!("/api/v1/labs/sessions/{session}/checks"),
                Some(&self.token()),
            )
            .await;
        assert_eq!(history.status, StatusCode::OK);
        history.json[0].clone()
    }

    async fn state(&self, session: Uuid) -> String {
        sqlx::query_scalar("SELECT state FROM labs.sessions WHERE id = $1")
            .bind(session)
            .fetch_one(self.pool())
            .await
            .unwrap()
    }

    async fn verified(&self) -> Option<String> {
        sqlx::query_scalar(
            "SELECT verified_by FROM learning.lesson_progress WHERE user_id = $1 AND lesson_id = $2",
        )
        .bind(self.learner)
        .bind(self.lesson)
        .fetch_optional(self.pool())
        .await
        .unwrap()
        .flatten()
    }
}

fn statuses(run: &Value) -> Vec<(String, String)> {
    run["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["checkId"].as_str().unwrap().to_owned(),
                r["status"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn message(run: &Value, check: &str) -> String {
    run["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["checkId"] == check)
        .map(|r| r["message"].as_str().unwrap().to_owned())
        .unwrap()
}

// --- the route ------------------------------------------------------------------------------------

#[tokio::test]
async fn the_route_queues_one_run_at_a_time_within_the_limits() {
    let w = world().await;
    let session = w
        .session("logs-find-crash", "linux", json!({"error_id": "ERR-AB12C"}))
        .await;
    let stranger = w.issuer.token(Uuid::now_v7(), &[]);
    let other = w
        .client
        .json(
            Method::POST,
            &format!("/api/v1/labs/sessions/{session}/checks"),
            Some(&stranger),
            Some(json!({})),
        )
        .await;
    assert_eq!(
        other.status,
        StatusCode::NOT_FOUND,
        "another learner's session"
    );

    let unknown = w.check(session, json!({"fixed": "x"})).await;
    assert_eq!(
        unknown.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "not an answer check"
    );
    let long = w
        .check(session, json!({"found-cause": "x".repeat(501)}))
        .await;
    assert_eq!(long.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        w.state(session).await,
        "ready",
        "refused runs change nothing"
    );

    let queued = w.check(session, json!({"found-cause": "ERR-AB12C"})).await;
    assert_eq!(queued.status, StatusCode::ACCEPTED, "{}", queued.json);
    assert_eq!(queued.json["maxPoints"], 100);
    assert_eq!(queued.json["results"], json!([]));
    let again = w.check(session, json!({})).await;
    assert_eq!(again.status, StatusCode::CONFLICT, "one open run");
    assert_eq!(again.json["code"], "lab-check-running");

    sqlx::query("UPDATE labs.settings SET check_runs_per_minute = 1")
        .execute(w.pool())
        .await
        .unwrap();
    w.checker.drain().await.unwrap();
    assert_eq!(
        w.state(session).await,
        "failed",
        "the fake's machine is not fixed"
    );
    let limited = w.check(session, json!({})).await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(limited.json["code"], "lab-check-rate-limit");

    let none = w
        .client
        .get(
            &format!("/api/v1/labs/sessions/{}/checks", Uuid::now_v7()),
            Some(&w.token()),
        )
        .await;
    assert_eq!(none.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn refused_runs_say_why_in_their_code() {
    let w = world().await;
    let session = w
        .session("logs-find-crash", "linux", json!({"error_id": "ERR-AB12C"}))
        .await;
    for (change, status, code) in [
        (
            "UPDATE labs.sessions SET state = 'queued' WHERE id = $1",
            StatusCode::CONFLICT,
            "lab-not-usable",
        ),
        (
            "UPDATE labs.sessions SET state = 'checking' WHERE id = $1",
            StatusCode::CONFLICT,
            "lab-check-running",
        ),
        (
            "UPDATE labs.sessions SET state = 'passed', passed_at = now() WHERE id = $1",
            StatusCode::CONFLICT,
            "lab-passed",
        ),
        (
            "UPDATE labs.sessions SET state = 'stopped', ended_at = now(), end_reason = 'stopped' \
             WHERE id = $1",
            StatusCode::CONFLICT,
            "lab-not-usable",
        ),
        (
            "UPDATE labs.sessions SET state = 'ready', ended_at = NULL, end_reason = NULL, \
             purpose = 'playground', lesson_id = NULL, course_id = NULL WHERE id = $1",
            StatusCode::CONFLICT,
            "lab-no-checks",
        ),
    ] {
        sqlx::query(change)
            .bind(session)
            .execute(w.pool())
            .await
            .unwrap();
        let res = w.check(session, json!({})).await;
        assert_eq!(
            (res.status, res.json["code"].clone()),
            (status, json!(code))
        );
        let kind = res.json["type"].as_str().unwrap();
        assert!(kind.ends_with(&format!("/{code}")), "{kind}");
    }
}

#[tokio::test]
async fn a_gone_environment_ends_the_run_in_error_without_points() {
    let w = world().await;
    let session = w
        .session("logs-find-crash", "linux", json!({"error_id": "ERR-AB12C"}))
        .await;
    let env: EnvironmentHandle = serde_json::from_value(
        sqlx::query_scalar("SELECT environment FROM labs.sessions WHERE id = $1")
            .bind(session)
            .fetch_one(w.pool())
            .await
            .unwrap(),
    )
    .unwrap();
    w.linux.destroy(&env).await.unwrap();
    let run = w.graded(session, json!({})).await;
    assert_eq!(run["state"], "error");
    assert_eq!(run["points"], 0);
    assert_eq!(
        w.state(session).await,
        "ready",
        "back to the state before the run"
    );
    assert!(w.metrics.render().contains("result=\"error\"} 1"));
}

#[tokio::test]
async fn stale_and_broken_runs_end_once_and_free_the_session() {
    let w = world().await;
    let session = w
        .session("logs-find-crash", "linux", json!({"error_id": "ERR-AB12C"}))
        .await;
    let stale = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO labs.check_runs (id, session_id, state, answers, max_points, started_at)
         VALUES ($1, $2, 'running', '{}', 100, now() - interval '31 minutes')",
    )
    .bind(stale)
    .bind(session)
    .execute(w.pool())
    .await
    .unwrap();
    sqlx::query("UPDATE labs.sessions SET state = 'checking' WHERE id = $1")
        .bind(session)
        .execute(w.pool())
        .await
        .unwrap();
    // Two checkers recovering at once: one ends the run, the other finds nothing.
    let (a, b) = tokio::join!(w.checker.recover(), w.checker.recover());
    a.unwrap();
    b.unwrap();
    let (state, code): (String, Option<String>) =
        sqlx::query_as("SELECT state, error_code FROM labs.check_runs WHERE id = $1")
            .bind(stale)
            .fetch_one(w.pool())
            .await
            .unwrap();
    assert_eq!(
        (state.as_str(), code.as_deref()),
        ("error", Some("LAB-CHK-STALE"))
    );
    assert_eq!(w.state(session).await, "ready");
    assert!(w.metrics.render().contains("result=\"error\"} 1"));

    // A run whose stored answers do not decode still ends, and frees the session.
    let broken = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO labs.check_runs (id, session_id, state, answers, max_points)
         VALUES ($1, $2, 'queued', '\"not a map\"', 100)",
    )
    .bind(broken)
    .bind(session)
    .execute(w.pool())
    .await
    .unwrap();
    sqlx::query("UPDATE labs.sessions SET state = 'checking' WHERE id = $1")
        .bind(session)
        .execute(w.pool())
        .await
        .unwrap();
    assert_eq!(w.checker.drain().await.unwrap(), 1);
    let code: Option<String> =
        sqlx::query_scalar("SELECT error_code FROM labs.check_runs WHERE id = $1")
            .bind(broken)
            .fetch_one(w.pool())
            .await
            .unwrap();
    assert_eq!(code.as_deref(), Some("LAB-CHK-FAILED"));
    assert_eq!(w.state(session).await, "ready");
}

// --- logs-find-crash (linux) ----------------------------------------------------------------------

/// The machine after the learner brought payment-api back: systemd says so, and /health answers
/// on port 8080 from outside the machine (as python3 -m http.server does).
fn fixed_machine(driver: &FakeDriver, enabled: bool) {
    driver.answer(&["systemctl", "is-active", "payment-api"], ok("active\n"));
    driver.answer(
        &["systemctl", "is-enabled", "payment-api"],
        ok(if enabled { "enabled\n" } else { "disabled\n" }),
    );
    driver.listen(
        8080,
        "HTTP/1.0 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 3\r\n\r\nok\n",
    );
}

#[tokio::test]
async fn logs_find_crash_passes_two_ways_and_verifies_the_lesson() {
    let w = world().await;
    let seed = json!({"error_id": "ERR-7Q2ZK"});

    // Way 1: the id read with journalctl, typed as is; `systemctl restart payment-api`.
    let first = w.session("logs-find-crash", "linux", seed.clone()).await;
    fixed_machine(&w.linux, false);
    let run = w.graded(first, json!({"found-cause": "ERR-7Q2ZK"})).await;
    assert_eq!(run["state"], "done");
    assert_eq!(run["points"], 100);
    assert_eq!(run["passed"], true);
    assert_eq!(w.state(first).await, "passed");
    assert_eq!(
        w.verified().await.as_deref(),
        Some("lab"),
        "the lesson is verified"
    );
    let left: f64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM expires_at - now())::float8 FROM labs.sessions WHERE id = $1",
    )
    .bind(first)
    .fetch_one(w.pool())
    .await
    .unwrap();
    assert!(
        left <= 600.0 && left > 500.0,
        "the expiry is cut to 10 minutes: {left}"
    );
    assert!(
        w.linux
            .commands()
            .iter()
            .all(|c| c[0] != "bash" || c[1] != "-i")
    );

    // Way 2: the id copied from /var/log/payment/app.log with a trailing newline;
    // `systemctl enable --now payment-api`.
    sqlx::query("UPDATE labs.sessions SET state = 'stopped', ended_at = now() WHERE id = $1")
        .bind(first)
        .execute(w.pool())
        .await
        .unwrap();
    let second = w.session("logs-find-crash", "linux", seed).await;
    fixed_machine(&w.linux, true);
    let run = w
        .graded(second, json!({"found-cause": "ERR-7Q2ZK\n"}))
        .await;
    assert_eq!(run["passed"], true, "{run}");
    assert!(w.metrics.render().contains("result=\"passed\"} 2"));
}

#[tokio::test]
async fn logs_find_crash_fails_with_a_wrong_id_and_says_so() {
    let w = world().await;
    let session = w
        .session("logs-find-crash", "linux", json!({"error_id": "ERR-7Q2ZK"}))
        .await;
    fixed_machine(&w.linux, false);
    // Another session's id (shared answers do not work).
    let run = w.graded(session, json!({"found-cause": "ERR-AAAAA"})).await;
    assert_eq!(run["points"], 60);
    assert_eq!(run["passed"], false);
    assert_eq!(
        statuses(&run),
        [
            ("found-cause".to_owned(), "failed".to_owned()),
            ("fixed".to_owned(), "passed".to_owned()),
            ("responds".to_owned(), "passed".to_owned())
        ]
    );
    let said = message(&run, "found-cause");
    assert_eq!(
        said,
        "«Xato ID» uchun javob notoʻgʻri. Qayta tekshirib koʻring."
    );
    assert!(!said.contains("7Q2ZK"));
    assert_eq!(w.state(session).await, "failed");
    assert_eq!(w.verified().await, None);
}

#[tokio::test]
async fn logs_find_crash_is_not_passed_by_a_machine_that_lies() {
    let w = world().await;
    let session = w
        .session("logs-find-crash", "linux", json!({"error_id": "ERR-7Q2ZK"}))
        .await;
    // Root made everything the checker runs in the machine say "fixed" (a fake systemctl, a
    // fake curl), but payment-api does not answer on the network.
    w.linux
        .answer(&["systemctl", "is-active", "payment-api"], ok("active\n"));
    w.linux.answer(&["curl"], ok("ok\n200"));
    let run = w.graded(session, json!({"found-cause": "ERR-7Q2ZK"})).await;
    assert_eq!(run["points"], 50, "{run}");
    assert_eq!(run["passed"], false);
    assert_eq!(
        statuses(&run),
        [
            ("found-cause".to_owned(), "passed".to_owned()),
            ("fixed".to_owned(), "passed".to_owned()),
            ("responds".to_owned(), "failed".to_owned())
        ]
    );
    assert_eq!(
        message(&run, "responds"),
        "http://machine:8080/health manzili javob bermadi."
    );
    assert!(
        w.linux.commands().iter().all(|c| c[0] != "curl"),
        "the outside check runs nothing in the machine"
    );
    assert_eq!(w.state(session).await, "failed");
    assert_eq!(w.verified().await, None);
}

#[tokio::test]
async fn a_run_reads_in_the_readers_language() {
    let w = world().await;
    let session = w
        .session("logs-find-crash", "linux", json!({"error_id": "ERR-7Q2ZK"}))
        .await;
    w.linux
        .answer(&["systemctl", "is-active", "payment-api"], ok("active\n"));
    // Uzbek without Accept-Language (`graded` sends none).
    let run = w.graded(session, json!({"found-cause": "ERR-AAAAA"})).await;
    assert_eq!(
        message(&run, "responds"),
        "http://machine:8080/health manzili javob bermadi."
    );
    let checks = format!("/api/v1/labs/sessions/{session}/checks");
    let view = format!("/api/v1/labs/sessions/{session}");
    for (language, wrong, silent, service, http) in [
        (
            "ru",
            "Неверный ответ на «Xato ID». Проверьте и попробуйте ещё раз.",
            "Адрес http://machine:8080/health не ответил.",
            "Состояние службы payment-api",
            "HTTP отвечает",
        ),
        (
            "en-US,en;q=0.9",
            "The answer to “Xato ID” is wrong. Check it and try again.",
            "http://machine:8080/health did not respond.",
            "State of the payment-api service",
            "HTTP responds",
        ),
    ] {
        let client = w.client.in_language(language);
        let history = client.get(&checks, Some(&w.token())).await;
        assert_eq!(history.status, StatusCode::OK);
        assert_eq!(
            message(&history.json[0], "found-cause"),
            wrong,
            "{language}"
        );
        assert_eq!(message(&history.json[0], "responds"), silent, "{language}");
        let results = history.json[0]["results"].as_array().unwrap();
        assert!(
            results.iter().all(|r| r.get("text").is_none()),
            "stored only"
        );

        let read = client.get(&view, Some(&w.token())).await;
        assert_eq!(read.status, StatusCode::OK);
        let session = &read.json;
        // The template's own words (its title, an answer's prompt) stay as written.
        assert_eq!(session["title"], "Xizmat nega qulagan?");
        assert_eq!(session["tasks"][0]["checks"][0]["title"], "Xato ID");
        assert_eq!(
            session["tasks"][0]["checks"][0]["message"], wrong,
            "{language}"
        );
        assert_eq!(
            session["tasks"][1]["checks"][0]["title"], service,
            "{language}"
        );
        assert_eq!(
            session["tasks"][1]["checks"][1]["title"], http,
            "{language}"
        );
        assert_eq!(
            session["tasks"][1]["checks"][1]["message"], silent,
            "{language}"
        );
        assert_eq!(message(&session["lastCheck"], "responds"), silent);
        let results = session["lastCheck"]["results"].as_array().unwrap();
        assert!(
            results.iter().all(|r| r.get("text").is_none()),
            "stored only"
        );
    }
}

// --- pss-fix-privileged (k8s) ---------------------------------------------------------------------

const REFUSED: &str = "Error from server (Forbidden): error when creating \"STDIN\": pods \
    \"probe\" is forbidden: violates PodSecurity \"baseline:latest\": privileged (container \
    \"probe\" must not set securityContext.privileged=true)";

fn team_a_pods(driver: &FakeDriver, privileged: Option<bool>) -> ExecOutput {
    let security = match privileged {
        Some(flag) => json!({"privileged": flag}),
        None => json!({}),
    };
    let pod = json!({"apiVersion": "v1", "kind": "Pod",
                     "metadata": {"name": "debug", "namespace": "team-a"},
                     "spec": {"containers": [{"name": "debug", "securityContext": security}]},
                     "status": {"phase": "Running"}});
    driver.answer(
        &["kubectl", "get", "pod", "-n", "team-a", "debug"],
        ok(&pod.to_string()),
    );
    let list = ok(&json!({"kind": "List", "items": [pod]}).to_string());
    driver.answer(
        &["kubectl", "get", "pod", "-n", "team-a", "-o"],
        list.clone(),
    );
    list
}

#[tokio::test]
async fn pss_fix_privileged_passes_two_ways() {
    let w = world().await;
    for (way, privileged) in [
        // Way 1: the field deleted from the manifest, `kubectl apply -f`.
        ("deleted", None),
        // Way 2: `privileged: false` set with `kubectl edit` on a re-created pod.
        ("false", Some(false)),
    ] {
        let session = w.session("pss-fix-privileged", "k8s", json!({})).await;
        w.k8s.answer(&["kubectl", "create"], failed(1, REFUSED));
        team_a_pods(&w.k8s, privileged);
        let run = w.graded(session, json!({})).await;
        assert_eq!(run["passed"], true, "{way}: {run}");
        assert_eq!(run["points"], 100);
        sqlx::query("UPDATE labs.sessions SET state = 'stopped', ended_at = now() WHERE id = $1")
            .bind(session)
            .execute(w.pool())
            .await
            .unwrap();
    }
    let probes: Vec<_> = w
        .k8s
        .commands()
        .into_iter()
        .filter(|c| c[1] == "create")
        .collect();
    assert_eq!(
        probes.len(),
        2,
        "the probe is created as the learner each run"
    );
}

#[tokio::test]
async fn a_catalogue_lab_earns_its_kube_points_on_the_first_pass_only() {
    let w = world().await;
    for _ in 0..2 {
        let session = w.session_for("pss-fix-privileged", "k8s", json!({})).await;
        w.k8s.answer(&["kubectl", "create"], failed(1, REFUSED));
        team_a_pods(&w.k8s, None);
        let run = w.graded(session, json!({})).await;
        assert_eq!(run["passed"], true, "{run}");
        assert_eq!(w.state(session).await, "passed");
        sqlx::query("UPDATE labs.sessions SET state = 'stopped', ended_at = now() WHERE id = $1")
            .bind(session)
            .execute(w.pool())
            .await
            .unwrap();
    }
    let awards: Vec<(String, i32)> =
        sqlx::query_as("SELECT template_id, points FROM labs.awards WHERE user_id = $1")
            .bind(w.learner)
            .fetch_all(w.pool())
            .await
            .unwrap();
    assert_eq!(
        awards,
        [("pss-fix-privileged".to_owned(), 20)],
        "easy: 20 KUBE"
    );
    let events: Vec<serde_json::Value> =
        sqlx::query_scalar("SELECT payload FROM labs.outbox WHERE type = 'lab.passed'")
            .fetch_all(w.pool())
            .await
            .unwrap();
    assert_eq!(events.len(), 1, "one event for two passes");
    assert_eq!(events[0]["data"]["track"], "k8s-security");
    assert_eq!(w.verified().await, None, "no lesson is involved");
}

#[tokio::test]
async fn pss_fix_privileged_fails_when_the_namespace_is_opened() {
    let w = world().await;
    let session = w.session("pss-fix-privileged", "k8s", json!({})).await;
    // Wrong: the enforce label removed, so the privileged pod runs.
    w.k8s
        .answer(&["kubectl", "create"], ok("pod/probe created"));
    team_a_pods(&w.k8s, Some(true));
    let run = w.graded(session, json!({})).await;
    assert_eq!(run["passed"], false);
    assert_eq!(run["points"], 40);
    assert_eq!(
        message(&run, "still-enforced"),
        "team-a endi privileged podlarni qabul qilyapti: namespace himoyasini o'chirmang."
    );
    assert_eq!(
        message(&run, "no-privileged"),
        "team-a dagi podlardan birida hali ham privileged konteyner bor."
    );
    assert!(
        w.k8s
            .commands()
            .iter()
            .any(|c| c[..2] == ["kubectl".to_owned(), "delete".to_owned()]),
        "the probe that got in is removed"
    );
}

// --- netpol-default-deny (k8s) --------------------------------------------------------------------

fn team_a(driver: &FakeDriver, policies: usize, traffic_open: bool, dns_works: bool) {
    let items: Vec<Value> = (0..policies)
        .map(|i| json!({"kind": "NetworkPolicy", "metadata": {"name": format!("p{i}")}}))
        .collect();
    driver.answer(
        &["kubectl", "get", "networkpolicy.v1.networking.k8s.io"],
        ok(&json!({"kind": "List", "items": items}).to_string()),
    );
    driver.answer(
        &["kubectl", "get", "pod", "test"],
        ok(&json!({"metadata": {"labels": {"app": "test"}}}).to_string()),
    );
    driver.answer(
        &["sh", "-c", PROBE_WAIT, "sh", "timeout", "6", "nc"],
        if traffic_open { ok("") } else { failed(1, "") },
    );
    driver.answer(
        &["sh", "-c", PROBE_WAIT, "sh", "timeout", "6", "nslookup"],
        if dns_works {
            ok("Server:\t\t10.96.0.10\nAddress:\t10.96.0.10:53\n\nName:\tkubernetes.default.svc.cluster.local\nAddress: 10.96.0.1\n")
        } else {
            failed(1, ";; connection timed out; no servers could be reached")
        },
    );
}

#[tokio::test]
async fn netpol_default_deny_passes_two_ways_and_fails_without_dns() {
    let w = world().await;
    // Way 1: one policy, Ingress and Egress denied, egress to kube-dns on 53 allowed.
    let one = w.session("netpol-default-deny", "k8s", json!({})).await;
    team_a(&w.k8s, 1, false, true);
    let run = w.graded(one, json!({})).await;
    assert_eq!(run["passed"], true, "{run}");
    sqlx::query("UPDATE labs.sessions SET state = 'stopped', ended_at = now() WHERE id = $1")
        .bind(one)
        .execute(w.pool())
        .await
        .unwrap();

    // Way 2: two policies, `default-deny-all` and `allow-dns`.
    let two = w.session("netpol-default-deny", "k8s", json!({})).await;
    team_a(&w.k8s, 2, false, true);
    assert_eq!(w.graded(two, json!({})).await["passed"], true);
    sqlx::query("UPDATE labs.sessions SET state = 'stopped', ended_at = now() WHERE id = $1")
        .bind(two)
        .execute(w.pool())
        .await
        .unwrap();

    // Wrong: egress denied entirely, DNS included.
    let wrong = w.session("netpol-default-deny", "k8s", json!({})).await;
    team_a(&w.k8s, 1, false, false);
    let run = w.graded(wrong, json!({})).await;
    assert_eq!(run["passed"], false);
    assert_eq!(run["points"], 70);
    assert_eq!(
        message(&run, "dns-allowed"),
        "team-a podlaridan DNS so'rovlari javobsiz qolyapti."
    );
    let probe = w
        .k8s
        .commands()
        .into_iter()
        .find(|c| c.iter().any(|p| p == "nc"))
        .unwrap();
    assert_eq!(
        probe,
        [
            "sh",
            "-c",
            PROBE_WAIT,
            "sh",
            "timeout",
            "6",
            "nc",
            "-z",
            "-w",
            "5",
            "web.team-a",
            "80"
        ]
    );
}
