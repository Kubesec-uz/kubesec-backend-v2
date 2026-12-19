//! Outbox delivery against a real PostgreSQL (testcontainers).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures::future::BoxFuture;
use platform::outbox::{
    self, Actor, DomainEvent, EventEnvelope, EventHandler, Relay, RelayConfig, Schema,
};
use platform::testing::{TestDb, test_db};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

const SCHEMA: Schema = Schema::new("probe");

#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct Pinged {
    n: i32,
}

impl DomainEvent for Pinged {
    const TYPE: &'static str = "probe.pinged";
    fn aggregate(&self) -> String {
        format!("probe:{}", self.n)
    }
}

/// A database with the probe tables. Keep it while the test runs: dropping it drops the database.
async fn setup() -> TestDb {
    let db = test_db(&[]).await;
    for sql in [
        "CREATE SCHEMA probe",
        "CREATE TABLE probe.outbox (id uuid PRIMARY KEY, aggregate text NOT NULL, type text NOT NULL, \
         version int NOT NULL, payload jsonb NOT NULL, created_at timestamptz NOT NULL DEFAULT now(), \
         available_at timestamptz NOT NULL DEFAULT now(), published_at timestamptz, failed_at timestamptz, \
         attempts int NOT NULL DEFAULT 0, last_error text)",
        "CREATE TABLE probe.inbox (consumer text NOT NULL, event_id uuid NOT NULL, \
         processed_at timestamptz NOT NULL DEFAULT now(), PRIMARY KEY (consumer, event_id))",
        "CREATE TABLE probe.effects (event_id uuid NOT NULL, n int NOT NULL)",
    ] {
        sqlx::query(sql).execute(&db.pool).await.unwrap();
    }
    db
}

/// Records each event once (inbox) and can be told to fail the first N calls.
struct Recorder {
    pool: PgPool,
    fail_first: AtomicUsize,
    calls: AtomicUsize,
}

impl EventHandler for Recorder {
    fn name(&self) -> &'static str {
        "probe.recorder"
    }
    fn event_types(&self) -> &'static [&'static str] {
        &[Pinged::TYPE]
    }
    fn handle<'a>(&'a self, event: &'a EventEnvelope) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.fail_first.load(Ordering::SeqCst) > 0 {
                self.fail_first.fetch_sub(1, Ordering::SeqCst);
                anyhow::bail!("simulated failure");
            }
            let ping: Pinged = event.decode()?;
            let mut tx = self.pool.begin().await?;
            if outbox::claim(&mut tx, SCHEMA, self.name(), event.id).await? {
                sqlx::query("INSERT INTO probe.effects (event_id, n) VALUES ($1, $2)")
                    .bind(event.id)
                    .bind(ping.n)
                    .execute(&mut *tx)
                    .await?;
            }
            tx.commit().await?;
            Ok(())
        })
    }
}

async fn enqueue(pool: &PgPool, n: i32) -> Uuid {
    let mut tx = pool.begin().await.unwrap();
    let id = outbox::enqueue(&mut tx, SCHEMA, Actor::System, &Pinged { n })
        .await
        .unwrap();
    tx.commit().await.unwrap();
    id
}

fn relay(pool: &PgPool, handler: Arc<Recorder>, max_attempts: i32) -> Relay {
    Relay::new(
        pool.clone(),
        vec![SCHEMA],
        vec![handler],
        RelayConfig {
            max_attempts,
            ..RelayConfig::default()
        },
    )
}

async fn effects(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM probe.effects")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn delivers_and_marks_published() {
    let db = setup().await;
    let pool = db.pool.clone();
    let handler = Arc::new(Recorder {
        pool: pool.clone(),
        fail_first: AtomicUsize::new(0),
        calls: AtomicUsize::new(0),
    });
    let id = enqueue(&pool, 7).await;
    let stats = relay(&pool, handler.clone(), 5).poll_once().await.unwrap();
    assert_eq!(stats.published, 1);
    assert_eq!(effects(&pool).await, 1);
    let published: bool =
        sqlx::query_scalar("SELECT published_at IS NOT NULL FROM probe.outbox WHERE id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(published);
    // Nothing left to deliver.
    let stats = relay(&pool, handler, 5).poll_once().await.unwrap();
    assert_eq!(stats.published, 0);
}

#[tokio::test]
async fn rolled_back_use_case_emits_nothing() {
    let db = setup().await;
    let pool = db.pool.clone();
    let mut tx = pool.begin().await.unwrap();
    outbox::enqueue(&mut tx, SCHEMA, Actor::System, &Pinged { n: 1 })
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM probe.outbox")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn failures_retry_with_backoff_then_park() {
    let db = setup().await;
    let pool = db.pool.clone();
    let handler = Arc::new(Recorder {
        pool: pool.clone(),
        fail_first: AtomicUsize::new(100),
        calls: AtomicUsize::new(0),
    });
    let id = enqueue(&pool, 1).await;
    let r = relay(&pool, handler.clone(), 2);

    let stats = r.poll_once().await.unwrap();
    assert_eq!(stats.retried, 1);
    let (attempts, delayed): (i32, bool) =
        sqlx::query_as("SELECT attempts, available_at > now() FROM probe.outbox WHERE id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(attempts, 1);
    assert!(delayed, "retry must wait for the backoff");

    // Not due yet: nothing happens.
    assert_eq!(r.poll_once().await.unwrap(), Default::default());

    // Make it due; the second failure parks it (max_attempts = 2).
    sqlx::query("UPDATE probe.outbox SET available_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    let stats = r.poll_once().await.unwrap();
    assert_eq!(stats.parked, 1);
    let (failed, error): (bool, Option<String>) =
        sqlx::query_as("SELECT failed_at IS NOT NULL, last_error FROM probe.outbox WHERE id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(failed);
    assert!(error.unwrap_or_default().contains("simulated failure"));
    assert_eq!(effects(&pool).await, 0);
}

#[tokio::test]
async fn redelivery_is_deduplicated_by_the_inbox() {
    let db = setup().await;
    let pool = db.pool.clone();
    let handler = Recorder {
        pool: pool.clone(),
        fail_first: AtomicUsize::new(0),
        calls: AtomicUsize::new(0),
    };
    let id = enqueue(&pool, 3).await;
    let payload: serde_json::Value =
        sqlx::query_scalar("SELECT payload FROM probe.outbox WHERE id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let event: EventEnvelope = serde_json::from_value(payload).unwrap();
    handler.handle(&event).await.unwrap();
    handler.handle(&event).await.unwrap();
    assert_eq!(handler.calls.load(Ordering::SeqCst), 2);
    assert_eq!(effects(&pool).await, 1, "side effect applied once");
}
