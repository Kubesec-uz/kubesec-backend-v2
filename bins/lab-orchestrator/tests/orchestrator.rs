//! lab-orchestrator on the fake driver (step 13, W1): queued → ready → expired, the queue when the
//! pool is full, setup failures, the 10/5/1-minute notices, the reaper and the warm pool.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt as _;
use lab_orchestrator::{Orchestrator, Settings};
use labs::app::LabSettings;
use labs::driver::{EnvironmentDriver, ProvisionRequest};
use labs::events::LabNudge;
use labs::fake::{FakeDriver, failed};
use labs::keys::RedisKeys;
use labs::session::{EndReason, SessionPurpose};
use labs::store::{NewSession, PgLabs, SessionRow};
use labs::template::{EnvironmentKind, EnvironmentOptions, Resources};
use platform::testing::{TestDb, test_db};
use serde_json::{Value, json};
use uuid::Uuid;

fn linux_lab(warm_pool: u32) -> Value {
    json!({
        "id": "logs-find-crash", "version": 1, "title": "Xizmat nega qulagan?", "kind": "linux",
        "access": {"plan": "free", "warm_pool": warm_pool},
        "resources": {"cpu": "1", "memory": "1Gi", "ttl_minutes": 45, "extend_minutes": 15,
                      "max_extends": 2},
        "seed": {"error_id": "ERR-{rand:5}"},
        "setup": [
            {"write_log": {"unit": "payment-api", "journald": true,
                           "file": "/var/log/payment/app.log",
                           "line": "FATAL db connection refused id={error_id}"}},
            {"stop_service": "payment-api"}
        ],
        "tasks": [{"id": "t1", "text": "[VAZIFA]", "checks": ["found-cause"]}],
        "checks": [{"id": "found-cause", "type": "answer", "prompt": "Xato ID",
                    "expect": "{error_id}", "points": 100}],
        "pass_points": 100
    })
}

struct Ctx {
    db: TestDb,
    store: PgLabs,
    fake: FakeDriver,
    orchestrator: Orchestrator,
    keys: RedisKeys,
}

async fn setup(capacity: u32, warm_pool: u32) -> Ctx {
    let db = test_db(&[&labs::MIGRATOR]).await;
    let spec = linux_lab(warm_pool);
    sqlx::query(
        "INSERT INTO labs.templates (id, version, status, kind, title, source, spec, published_at) \
         VALUES ('logs-find-crash', 1, 'published', 'linux', 'x', '', $1, now())",
    )
    .bind(&spec)
    .execute(&db.pool)
    .await
    .unwrap();
    let fake = FakeDriver::new(EnvironmentKind::Linux, capacity);
    // As `lab_drivers::build("fake")` gives them: a k8s fake first, then the linux one. Both are
    // named "fake", so the orchestrator must tell them apart by kind.
    let k8s = FakeDriver::new(EnvironmentKind::K8s, capacity);
    let keys = RedisKeys::new(format!("t{}", Uuid::new_v4().simple()));
    let orchestrator = Orchestrator::new(
        db.pool.clone(),
        platform::testing::redis().await,
        keys.clone(),
        vec![
            Arc::new(k8s) as Arc<dyn EnvironmentDriver>,
            Arc::new(fake.clone()) as Arc<dyn EnvironmentDriver>,
        ],
        LabSettings::conservative(),
        Settings {
            registry: "registry.invalid:5000".to_owned(),
            shell_image: None,
            provision_timeout: Duration::from_secs(5),
            status_every: Duration::from_millis(10),
        },
    );
    Ctx {
        store: PgLabs::new(db.pool.clone(), LabSettings::conservative()),
        db,
        fake,
        orchestrator,
        keys,
    }
}

impl Ctx {
    async fn queue(&self, purpose: SessionPurpose) -> SessionRow {
        self.store
            .start(
                &NewSession {
                    user: Uuid::now_v7(),
                    template_id: "logs-find-crash".to_owned(),
                    template_version: 1,
                    kind: EnvironmentKind::Linux,
                    purpose,
                    lesson_id: None,
                    course_id: None,
                },
                false,
            )
            .await
            .unwrap()
            .unwrap()
    }

    async fn round(&self) {
        self.orchestrator.tick().await.unwrap();
        self.orchestrator.idle().await;
    }

    async fn row(&self, id: Uuid) -> SessionRow {
        self.store.session(id).await.unwrap().unwrap()
    }

    async fn sql(&self, query: &'static str, id: Uuid) {
        sqlx::query(query)
            .bind(id)
            .execute(&self.db.pool)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_session_goes_from_queued_to_ready_to_expired_and_leaves_nothing() {
    let ctx = setup(4, 0).await;
    let session = ctx.queue(SessionPurpose::Playground).await;

    ctx.round().await;
    let ready = ctx.row(session.id).await;
    assert_eq!(ready.state, "ready");
    assert!(ready.simulated, "the fake driver says so");
    assert_eq!(
        ready.provisioning,
        json!([{"key": "environment", "state": "done"}, {"key": "network", "state": "done"},
               {"key": "setup", "state": "done"}, {"key": "terminal", "state": "done"}])
    );
    let ttl = ready.expires_at.unwrap() - ready.ready_at.unwrap();
    assert_eq!(ttl.whole_minutes(), 45);
    assert_eq!(ctx.fake.environments(), vec![session.id]);

    // The setup ran with the session's seed, which is stored and never in the session row.
    let seed: Value =
        sqlx::query_scalar("SELECT seed FROM labs.session_seeds WHERE session_id = $1")
            .bind(session.id)
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    let error_id = seed["error_id"].as_str().unwrap();
    assert!(error_id.starts_with("ERR-") && error_id.len() == 9);
    let commands = ctx.fake.commands();
    assert_eq!(commands[0], ["systemd-cat", "-t", "payment-api"]);
    assert_eq!(commands[2], ["systemctl", "stop", "--", "payment-api"]);
    assert!(
        !commands.concat().iter().any(|a| a.contains(error_id)),
        "seeds go on stdin, not in arguments"
    );

    // A second round changes nothing.
    ctx.round().await;
    assert_eq!(ctx.fake.commands().len(), 3);

    // Time is up.
    ctx.sql(
        "UPDATE labs.sessions SET ready_at = now() - interval '45 minutes', \
         expires_at = now() - interval '1 second' WHERE id = $1",
        session.id,
    )
    .await;
    ctx.round().await;
    let ended = ctx.row(session.id).await;
    assert_eq!(ended.state, "expired");
    assert_eq!(ended.end_reason.as_deref(), Some("expired"));
    assert!(ended.destroyed_at.is_some());
    assert!(ctx.fake.environments().is_empty(), "environment removed");
    let used: i32 = sqlx::query_scalar("SELECT sum(seconds)::int FROM labs.usage")
        .fetch_one(&ctx.db.pool)
        .await
        .unwrap();
    assert!((2700..2710).contains(&used), "{used}");

    let metrics = ctx.orchestrator.metrics().await.unwrap();
    assert!(
        metrics.contains("kubesec_lab_provisioning_seconds_count{kind=\"linux\"} 1"),
        "{metrics}"
    );
    assert!(metrics.contains("kubesec_lab_capacity{pool=\"fake-linux\"} 4"));
    assert!(metrics.contains("kubesec_lab_capacity{pool=\"fake-k8s\"} 4"));
}

#[tokio::test]
async fn a_full_pool_keeps_sessions_queued_oldest_first() {
    let ctx = setup(1, 0).await;
    let first = ctx.queue(SessionPurpose::Playground).await;
    let second = ctx.queue(SessionPurpose::Playground).await;
    let third = ctx.queue(SessionPurpose::Playground).await;

    ctx.round().await;
    assert_eq!(ctx.row(first.id).await.state, "ready");
    assert_eq!(ctx.row(second.id).await.state, "queued");
    assert_eq!(
        ctx.store
            .queue_position(&ctx.row(third.id).await)
            .await
            .unwrap(),
        2
    );

    // The learner stops: the place goes to the oldest waiting session.
    ctx.store.stop(first.id, EndReason::Stopped).await.unwrap();
    ctx.round().await;
    assert!(ctx.row(first.id).await.destroyed_at.is_some());
    // The place freed during this round; the next one hands it on.
    ctx.round().await;
    assert_eq!(ctx.row(second.id).await.state, "ready");
    assert_eq!(ctx.row(third.id).await.state, "queued");
    assert_eq!(
        ctx.store
            .queue_position(&ctx.row(third.id).await)
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn a_failing_setup_ends_in_error_and_removes_the_environment() {
    let ctx = setup(2, 0).await;
    ctx.fake.answer(
        &["systemctl", "stop"],
        failed(5, "Unit payment-api.service not loaded."),
    );
    let session = ctx.queue(SessionPurpose::TestRun).await;
    ctx.round().await;
    let row = ctx.row(session.id).await;
    assert_eq!(row.state, "error");
    assert_eq!(row.error_code.as_deref(), Some("LAB-SETUP"));
    assert_eq!(
        row.provisioning[2],
        json!({"key": "setup", "state": "failed"})
    );
    assert!(row.destroyed_at.is_some());
    assert!(ctx.fake.environments().is_empty());
}

#[tokio::test]
async fn the_last_minutes_are_announced_once_each() {
    let ctx = setup(2, 0).await;
    let session = ctx.queue(SessionPurpose::Playground).await;
    ctx.round().await;

    let client = redis::Client::open(platform::testing::redis_url().await).unwrap();
    let mut pubsub = client.get_async_pubsub().await.unwrap();
    pubsub
        .subscribe(ctx.keys.session(session.id))
        .await
        .unwrap();
    let mut messages = pubsub.into_on_message();

    ctx.sql(
        "UPDATE labs.sessions SET expires_at = now() + interval '4 minutes' WHERE id = $1",
        session.id,
    )
    .await;
    ctx.round().await;
    ctx.round().await;
    let message = tokio::time::timeout(Duration::from_secs(5), messages.next())
        .await
        .unwrap()
        .unwrap();
    let nudge: LabNudge = serde_json::from_slice(message.get_payload_bytes()).unwrap();
    assert_eq!(nudge.kind.as_str(), "expiring");
    assert_eq!(
        nudge.minutes_left,
        Some(5),
        "the 10-minute notice is skipped"
    );
    assert_eq!(ctx.row(session.id).await.expiring_sent, Some(5));
    assert!(
        tokio::time::timeout(Duration::from_millis(300), messages.next())
            .await
            .is_err(),
        "once"
    );

    ctx.sql(
        "UPDATE labs.sessions SET expires_at = now() + interval '50 seconds' WHERE id = $1",
        session.id,
    )
    .await;
    ctx.round().await;
    let message = tokio::time::timeout(Duration::from_secs(5), messages.next())
        .await
        .unwrap()
        .unwrap();
    let nudge: LabNudge = serde_json::from_slice(message.get_payload_bytes()).unwrap();
    assert_eq!(nudge.minutes_left, Some(1));
}

#[tokio::test]
async fn a_pool_no_driver_reports_is_forgotten() {
    let ctx = setup(4, 0).await;
    // A pool of an earlier configuration (renamed, or its driver gone) is still in the table, and
    // the queue's limit would count its capacity.
    sqlx::query(
        "INSERT INTO labs.pools (name, kind, healthy, environments, capacity) \
         VALUES ('fake-pool', 'linux', true, 0, 10)",
    )
    .execute(&ctx.db.pool)
    .await
    .unwrap();

    ctx.round().await;
    let pools: Vec<(String, String, i32)> =
        sqlx::query_as("SELECT name, kind, capacity FROM labs.pools ORDER BY name")
            .fetch_all(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(
        pools,
        [
            ("fake-k8s".to_owned(), "k8s".to_owned(), 4),
            ("fake-linux".to_owned(), "linux".to_owned(), 4)
        ]
    );
    let metrics = ctx.orchestrator.metrics().await.unwrap();
    assert!(!metrics.contains("fake-pool"), "{metrics}");
}

#[tokio::test]
async fn the_reaper_removes_what_no_live_session_holds() {
    let ctx = setup(4, 0).await;
    let session = ctx.queue(SessionPurpose::Playground).await;
    ctx.round().await;
    // An environment left behind by a crash: in the driver, in no session.
    let leftover = Uuid::now_v7();
    ctx.fake
        .provision(&ProvisionRequest {
            environment_id: leftover,
            kind: EnvironmentKind::Linux,
            template_id: "logs-find-crash".to_owned(),
            template_version: 1,
            resources: Resources {
                cpu: "1".to_owned(),
                memory: "1Gi".to_owned(),
                ttl_minutes: 45,
                extend_minutes: 0,
                max_extends: 0,
            },
            options: EnvironmentOptions::default(),
            outside_ports: Vec::new(),
        })
        .await
        .unwrap();
    assert_eq!(ctx.fake.environments().len(), 2);
    assert_eq!(ctx.orchestrator.reap().await.unwrap(), 1);
    assert_eq!(ctx.fake.environments(), vec![session.id]);
    assert_eq!(ctx.orchestrator.reap().await.unwrap(), 0);
}

#[tokio::test]
async fn a_warm_environment_is_kept_ready_and_taken_by_the_next_session() {
    let ctx = setup(4, 1).await;
    ctx.round().await;
    let warm: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, state FROM labs.warm_environments")
        .fetch_all(&ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(warm.len(), 1);
    assert_eq!(warm[0].1, "ready");
    assert_eq!(ctx.fake.environments(), vec![warm[0].0]);

    let session = ctx.queue(SessionPurpose::Playground).await;
    ctx.round().await;
    let row = ctx.row(session.id).await;
    assert_eq!(row.state, "ready");
    assert_eq!(
        row.environment.as_ref().unwrap()["environmentId"],
        json!(warm[0].0),
        "the warm environment"
    );
    // The setup ran on it, and a new warm environment replaces it.
    assert_eq!(ctx.fake.commands().len(), 3);
    let states: Vec<String> =
        sqlx::query_scalar("SELECT state FROM labs.warm_environments ORDER BY created_at")
            .fetch_all(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(states, ["claimed", "ready"]);

    // Ending the session removes its environment and the claimed row.
    ctx.store
        .stop(session.id, EndReason::Stopped)
        .await
        .unwrap();
    ctx.round().await;
    assert_eq!(ctx.fake.environments().len(), 1);
    let states: Vec<String> = sqlx::query_scalar("SELECT state FROM labs.warm_environments")
        .fetch_all(&ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(states, ["ready"]);

    // Withdrawing the version withdraws its warm environments.
    sqlx::query("UPDATE labs.templates SET status = 'disabled'")
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    ctx.round().await;
    ctx.round().await;
    assert!(ctx.fake.environments().is_empty());
}

/// A CTF instance (D-231): the value stored with the session when it was queued is the one the
/// setup gets; the template's other seeds are drawn beside it.
#[tokio::test]
async fn a_seed_stored_with_the_session_is_kept() {
    let ctx = setup(4, 0).await;
    sqlx::query(
        "UPDATE labs.templates SET spec = jsonb_set(spec, '{seed,flag}', '\"{rand:8}\"') \
         WHERE id = 'logs-find-crash'",
    )
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    let given = std::collections::BTreeMap::from([(
        "flag".to_owned(),
        "KUBESEC{0123456789abcdef0123456789abcdef}".to_owned(),
    )]);
    let session = ctx
        .store
        .start_seeded(
            &NewSession {
                user: Uuid::now_v7(),
                template_id: "logs-find-crash".to_owned(),
                template_version: 1,
                kind: EnvironmentKind::Linux,
                purpose: SessionPurpose::Ctf,
                lesson_id: None,
                course_id: None,
            },
            false,
            Some(&given),
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(session.purpose, "ctf");

    ctx.round().await;
    assert_eq!(ctx.row(session.id).await.state, "ready");
    let seed: Value =
        sqlx::query_scalar("SELECT seed FROM labs.session_seeds WHERE session_id = $1")
            .bind(session.id)
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(seed["flag"], "KUBESEC{0123456789abcdef0123456789abcdef}");
    assert!(seed["error_id"].as_str().unwrap().starts_with("ERR-"));
    assert!(
        !ctx.fake
            .commands()
            .concat()
            .iter()
            .any(|a| a.contains("KUBESEC{")),
        "the flag goes on stdin, not in arguments"
    );
}
