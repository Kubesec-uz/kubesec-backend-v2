//! Transactional outbox and idempotent consumers (spec §6).
//!
//! A use case writes its change and an outbox row in one transaction (`enqueue`). The worker's
//! [`Relay`] polls every producing schema, hands each event to the handlers that subscribe to its
//! type, and marks it published when all of them succeed. Delivery is at-least-once: a handler
//! that fails makes the whole event retry, so handlers must be idempotent. [`claim`] gives them a
//! per-schema `inbox` table to dedupe by event id inside their own transaction.
//!
//! Every writing schema has the same two tables (created by that module's first migration):
//!
//! ```sql
//! CREATE TABLE <schema>.outbox (
//!     id uuid PRIMARY KEY, aggregate text NOT NULL, type text NOT NULL, version int NOT NULL,
//!     payload jsonb NOT NULL, created_at timestamptz NOT NULL DEFAULT now(),
//!     available_at timestamptz NOT NULL DEFAULT now(), published_at timestamptz,
//!     failed_at timestamptz, attempts int NOT NULL DEFAULT 0, last_error text);
//! CREATE TABLE <schema>.inbox (
//!     consumer text NOT NULL, event_id uuid NOT NULL,
//!     processed_at timestamptz NOT NULL DEFAULT now(), PRIMARY KEY (consumer, event_id));
//! ```
//!
//! Table names are built from [`Schema`] values, which only accept `[a-z_]` identifiers known at
//! compile time; this is the one place that uses runtime-checked SQL instead of `query!`.

use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, PgConnection, PgPool, Row};
use time::OffsetDateTime;
use uuid::Uuid;

/// A module's PostgreSQL schema name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Schema(&'static str);

impl Schema {
    /// A schema name. Only lowercase ASCII letters and `_` are allowed.
    pub const fn new(name: &'static str) -> Self {
        Self(name)
    }

    /// The name.
    pub fn name(&self) -> &'static str {
        self.0
    }

    fn checked(&self) -> anyhow::Result<&'static str> {
        let ok = !self.0.is_empty() && self.0.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
        anyhow::ensure!(ok, "invalid schema name {:?}", self.0);
        Ok(self.0)
    }
}

/// Who caused an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Actor {
    /// A signed-in user.
    User {
        /// Keycloak user id.
        id: Uuid,
    },
    /// A payment provider callback.
    Provider {
        /// `payme` or `click`.
        name: String,
    },
    /// The platform itself (jobs, consumers).
    System,
}

/// Event envelope `{ id, type, version, occurredAt, actor, data }` (spec §6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventEnvelope {
    /// Event id (UUIDv7); consumers dedupe by it.
    pub id: Uuid,
    /// Event type, e.g. `lesson.completed`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Payload schema version.
    pub version: u32,
    /// When the change happened.
    #[serde(with = "time::serde::rfc3339")]
    pub occurred_at: OffsetDateTime,
    /// Who caused it.
    pub actor: Actor,
    /// Payload.
    pub data: serde_json::Value,
}

impl EventEnvelope {
    /// Decodes the payload of an event of type `E`.
    pub fn decode<E: DomainEvent>(&self) -> anyhow::Result<E> {
        anyhow::ensure!(
            self.kind == E::TYPE,
            "expected event {}, got {}",
            E::TYPE,
            self.kind
        );
        Ok(serde_json::from_value(self.data.clone())?)
    }
}

/// A domain event payload.
pub trait DomainEvent: Serialize + DeserializeOwned {
    /// Event type, e.g. `lesson.completed`.
    const TYPE: &'static str;
    /// Payload schema version.
    const VERSION: u32 = 1;
    /// Aggregate the event belongs to, e.g. `lesson:<id>`.
    fn aggregate(&self) -> String;
}

/// Writes an event to `<schema>.outbox` on the caller's connection (use the use case's
/// transaction). Returns the event id.
pub async fn enqueue<E: DomainEvent>(
    conn: &mut PgConnection,
    schema: Schema,
    actor: Actor,
    event: &E,
) -> anyhow::Result<Uuid> {
    let envelope = EventEnvelope {
        id: Uuid::now_v7(),
        kind: E::TYPE.to_owned(),
        version: E::VERSION,
        occurred_at: OffsetDateTime::now_utc(),
        actor,
        data: serde_json::to_value(event)?,
    };
    let sql = format!(
        "INSERT INTO {}.outbox (id, aggregate, type, version, payload) VALUES ($1, $2, $3, $4, $5)",
        schema.checked()?
    );
    sqlx::query(AssertSqlSafe(sql))
        .bind(envelope.id)
        .bind(event.aggregate())
        .bind(E::TYPE)
        .bind(i32::try_from(E::VERSION)?)
        .bind(serde_json::to_value(&envelope)?)
        .execute(conn)
        .await?;
    Ok(envelope.id)
}

/// Records that `consumer` processed `event_id` in `<schema>.inbox`. Returns `false` when it was
/// already processed: the caller should then skip its side effects. Call it inside the same
/// transaction as the side effects.
pub async fn claim(
    conn: &mut PgConnection,
    schema: Schema,
    consumer: &str,
    event_id: Uuid,
) -> anyhow::Result<bool> {
    let sql = format!(
        "INSERT INTO {}.inbox (consumer, event_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        schema.checked()?
    );
    let result = sqlx::query(AssertSqlSafe(sql))
        .bind(consumer)
        .bind(event_id)
        .execute(conn)
        .await?;
    Ok(result.rows_affected() == 1)
}

/// Reacts to events. Implementations must be idempotent.
pub trait EventHandler: Send + Sync + 'static {
    /// Stable consumer name (used in logs and as the inbox key).
    fn name(&self) -> &'static str;
    /// Event types this handler wants.
    fn event_types(&self) -> &'static [&'static str];
    /// Handles one event.
    fn handle<'a>(&'a self, event: &'a EventEnvelope) -> BoxFuture<'a, anyhow::Result<()>>;
}

/// Relay settings.
#[derive(Debug, Clone)]
pub struct RelayConfig {
    /// Events taken per schema and poll.
    pub batch_size: i64,
    /// Sleep when a poll found nothing.
    pub idle_interval: Duration,
    /// After this many failed attempts an event is parked (`failed_at` set) for a human.
    pub max_attempts: i32,
}

impl Default for RelayConfig {
    fn default() -> Self {
        Self {
            batch_size: 50,
            idle_interval: Duration::from_millis(500),
            max_attempts: 10,
        }
    }
}

/// Outcome of one poll over all schemas.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PollStats {
    /// Events delivered to all their handlers.
    pub published: usize,
    /// Events that failed and will be retried.
    pub retried: usize,
    /// Events parked after `max_attempts`.
    pub parked: usize,
}

/// Delivers outbox events to handlers.
#[derive(Clone)]
pub struct Relay {
    pool: PgPool,
    schemas: Vec<Schema>,
    handlers: Vec<Arc<dyn EventHandler>>,
    config: RelayConfig,
}

impl std::fmt::Debug for Relay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Relay")
            .field("schemas", &self.schemas)
            .field(
                "handlers",
                &self.handlers.iter().map(|h| h.name()).collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

/// Backoff before retry `attempt` (1-based): 2^attempt seconds, capped at 15 minutes.
pub fn backoff(attempt: i32) -> Duration {
    let exp = u32::try_from(attempt.clamp(1, 10)).unwrap_or(10);
    Duration::from_secs(2u64.saturating_pow(exp).min(900))
}

impl Relay {
    /// A relay over `schemas` with `handlers`.
    pub fn new(
        pool: PgPool,
        schemas: Vec<Schema>,
        handlers: Vec<Arc<dyn EventHandler>>,
        config: RelayConfig,
    ) -> Self {
        Self {
            pool,
            schemas,
            handlers,
            config,
        }
    }

    /// Polls every schema once.
    pub async fn poll_once(&self) -> anyhow::Result<PollStats> {
        let mut stats = PollStats::default();
        for schema in &self.schemas {
            let s = self.poll_schema(*schema).await?;
            stats.published += s.published;
            stats.retried += s.retried;
            stats.parked += s.parked;
        }
        Ok(stats)
    }

    async fn poll_schema(&self, schema: Schema) -> anyhow::Result<PollStats> {
        let name = schema.checked()?;
        let mut stats = PollStats::default();
        let mut tx = self.pool.begin().await?;
        let select = format!(
            "SELECT id, payload, attempts FROM {name}.outbox \
             WHERE published_at IS NULL AND failed_at IS NULL AND available_at <= now() \
             ORDER BY created_at, id LIMIT $1 FOR UPDATE SKIP LOCKED"
        );
        let rows = sqlx::query(AssertSqlSafe(select))
            .bind(self.config.batch_size)
            .fetch_all(&mut *tx)
            .await?;
        for row in rows {
            let id: Uuid = row.try_get("id")?;
            let attempts: i32 = row.try_get("attempts")?;
            let payload: serde_json::Value = row.try_get("payload")?;
            let result = match serde_json::from_value::<EventEnvelope>(payload) {
                Ok(event) => self.dispatch(&event).await,
                Err(e) => Err(anyhow::anyhow!("undecodable envelope: {e}")),
            };
            match result {
                Ok(()) => {
                    let sql = format!(
                        "UPDATE {name}.outbox SET published_at = now(), attempts = attempts + 1 \
                         WHERE id = $1"
                    );
                    sqlx::query(AssertSqlSafe(sql))
                        .bind(id)
                        .execute(&mut *tx)
                        .await?;
                    stats.published += 1;
                }
                Err(e) => {
                    let attempt = attempts + 1;
                    let park = attempt >= self.config.max_attempts;
                    tracing::warn!(schema = name, event_id = %id, attempt, park, error = %e, "event delivery failed");
                    let delay = backoff(attempt);
                    let sql = format!(
                        "UPDATE {name}.outbox SET attempts = $2, last_error = $3, \
                         available_at = now() + make_interval(secs => $4), \
                         failed_at = CASE WHEN $5 THEN now() ELSE NULL END WHERE id = $1"
                    );
                    sqlx::query(AssertSqlSafe(sql))
                        .bind(id)
                        .bind(attempt)
                        .bind(format!("{e:#}"))
                        .bind(delay.as_secs_f64())
                        .bind(park)
                        .execute(&mut *tx)
                        .await?;
                    if park {
                        stats.parked += 1;
                    } else {
                        stats.retried += 1;
                    }
                }
            }
        }
        tx.commit().await?;
        Ok(stats)
    }

    async fn dispatch(&self, event: &EventEnvelope) -> anyhow::Result<()> {
        let mut errors = Vec::new();
        for handler in &self.handlers {
            if !handler.event_types().contains(&event.kind.as_str()) {
                continue;
            }
            if let Err(e) = handler.handle(event).await {
                errors.push(format!("{}: {e:#}", handler.name()));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(anyhow::anyhow!(errors.join("; ")))
        }
    }

    /// Polls until `shutdown` resolves. Sleeps `idle_interval` when nothing was delivered.
    pub async fn run(self, shutdown: impl std::future::Future<Output = ()>) {
        tokio::pin!(shutdown);
        loop {
            let idle = match self.poll_once().await {
                Ok(stats) => stats.published + stats.retried + stats.parked == 0,
                Err(e) => {
                    tracing::error!(error = %e, "outbox poll failed");
                    true
                }
            };
            let pause = if idle {
                self.config.idle_interval
            } else {
                Duration::ZERO
            };
            tokio::select! {
                () = &mut shutdown => break,
                () = tokio::time::sleep(pause) => {}
            }
        }
        tracing::info!("outbox relay stopped");
    }

    /// Oldest unpublished event age per schema (outbox lag, for health and alerts).
    pub async fn lag(&self) -> anyhow::Result<Vec<(&'static str, Option<f64>)>> {
        let mut out = Vec::new();
        for schema in &self.schemas {
            let name = schema.checked()?;
            let sql = format!(
                "SELECT EXTRACT(EPOCH FROM (now() - min(created_at)))::float8 AS lag \
                 FROM {name}.outbox WHERE published_at IS NULL AND failed_at IS NULL"
            );
            let row = sqlx::query(AssertSqlSafe(sql))
                .fetch_one(&self.pool)
                .await?;
            out.push((name, row.try_get::<Option<f64>, _>("lag")?));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(backoff(1), Duration::from_secs(2));
        assert_eq!(backoff(3), Duration::from_secs(8));
        assert_eq!(backoff(50), Duration::from_secs(900));
        assert_eq!(backoff(0), Duration::from_secs(2));
    }

    #[test]
    fn schema_names_are_checked() {
        assert!(Schema::new("catalog").checked().is_ok());
        assert!(Schema::new("cat; DROP").checked().is_err());
        assert!(Schema::new("").checked().is_err());
    }

    #[test]
    fn envelope_uses_spec_field_names() {
        let envelope = EventEnvelope {
            id: Uuid::nil(),
            kind: "lesson.completed".into(),
            version: 1,
            occurred_at: OffsetDateTime::UNIX_EPOCH,
            actor: Actor::System,
            data: serde_json::json!({"a": 1}),
        };
        let json = serde_json::to_value(&envelope).unwrap_or_default();
        for key in ["id", "type", "version", "occurredAt", "actor", "data"] {
            assert!(json.get(key).is_some(), "missing {key}");
        }
        assert_eq!(json["actor"]["kind"], "system");
    }
}
