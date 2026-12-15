//! The audit log.

use std::future::Future;

use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

/// One audit entry.
#[derive(Debug, Clone, PartialEq)]
pub struct AuditRow {
    /// Id (UUIDv7).
    pub id: Uuid,
    /// Admin who acted.
    pub actor_id: Uuid,
    /// Action, e.g. `user.block`.
    pub action: String,
    /// What it acted on, e.g. `user:<id>`.
    pub target: String,
    /// Extra facts (reason, …).
    pub details: serde_json::Value,
    /// When.
    pub at: OffsetDateTime,
}

/// Storage of the admin module.
#[derive(Debug, Clone)]
pub struct PgAdmin {
    pool: PgPool,
}

/// The transaction of one admin change. It can only be committed together with the audit entry
/// that describes the change; dropping it rolls everything back. The change itself is made by the
/// module that owns the data, through its admin trait, on [`AuditTx::conn`].
#[derive(Debug)]
pub(crate) struct AuditTx {
    tx: Transaction<'static, Postgres>,
    actor: Uuid,
}

impl AuditTx {
    /// Connection of the transaction, for the module that makes the change.
    pub(crate) fn conn(&mut self) -> &mut PgConnection {
        &mut self.tx
    }

    /// Writes the audit entry and commits it with the change.
    pub(crate) async fn commit(
        mut self,
        action: &str,
        target: String,
        details: serde_json::Value,
    ) -> anyhow::Result<()> {
        sqlx::query!(
            "INSERT INTO admin.audit_log (id, actor_id, action, target, details)
             VALUES ($1, $2, $3, $4, $5)",
            Uuid::now_v7(),
            self.actor,
            action,
            target,
            details
        )
        .execute(&mut *self.tx)
        .await?;
        self.tx.commit().await?;
        Ok(())
    }
}

impl PgAdmin {
    /// Storage over a pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Opens the transaction of a change made by `actor`.
    pub(crate) async fn change(&self, actor: Uuid) -> anyhow::Result<AuditTx> {
        Ok(AuditTx {
            tx: self.pool.begin().await?,
            actor,
        })
    }

    /// Runs `change` and records it. The audit row is written first in a transaction that is
    /// committed only when `change` reports a change; if it fails or changes nothing, there is
    /// no row. (The change itself lives in another module's schema, so the two cannot share one
    /// transaction; a failure between the change and the commit loses only the audit row.)
    pub async fn audited<F, Fut>(
        &self,
        actor: Uuid,
        action: &str,
        target: String,
        details: serde_json::Value,
        change: F,
    ) -> anyhow::Result<bool>
    where
        F: FnOnce() -> Fut + Send,
        Fut: Future<Output = anyhow::Result<bool>> + Send,
    {
        let mut tx = self.pool.begin().await?;
        sqlx::query!(
            "INSERT INTO admin.audit_log (id, actor_id, action, target, details)
             VALUES ($1, $2, $3, $4, $5)",
            Uuid::now_v7(),
            actor,
            action,
            target,
            details
        )
        .execute(&mut *tx)
        .await?;
        let changed = change().await?;
        if changed {
            tx.commit().await?;
        }
        Ok(changed)
    }

    /// Entries, newest first, older than `before`.
    pub async fn audit_page(
        &self,
        before: Option<Uuid>,
        fetch: i64,
    ) -> anyhow::Result<Vec<AuditRow>> {
        let rows = sqlx::query_as!(
            AuditRow,
            r#"
            SELECT id, actor_id, action, target, details, at
            FROM admin.audit_log
            WHERE ($1::uuid IS NULL OR id < $1)
            ORDER BY id DESC
            LIMIT $2
            "#,
            before,
            fetch
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }
}
