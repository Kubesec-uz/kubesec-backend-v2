//! The audit log.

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
    /// `done`, or for actions outside the database also `pending` and `failed`.
    pub outcome: String,
}

/// How an action outside the database ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Done,
    Failed,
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

/// The committed `pending` audit entry of an action outside the database. If the process dies
/// before it is settled, the entry stays `pending`: somebody has to check the other system.
#[derive(Debug)]
#[must_use = "settle the entry once the outcome is known"]
pub(crate) struct AuditIntent {
    id: Uuid,
    pool: PgPool,
}

impl AuditIntent {
    /// Stores the outcome.
    pub(crate) async fn settle(self, outcome: Outcome) -> anyhow::Result<()> {
        let mut conn = self.pool.acquire().await?;
        settle(&mut conn, self.id, outcome, None).await
    }

    /// Opens the transaction of the change in our database that follows the action. Committing it
    /// also settles the entry as done.
    pub(crate) async fn follow_up(self) -> anyhow::Result<FollowUpTx> {
        Ok(FollowUpTx {
            tx: self.pool.begin().await?,
            id: self.id,
        })
    }
}

/// See [`AuditIntent::follow_up`].
#[derive(Debug)]
pub(crate) struct FollowUpTx {
    tx: Transaction<'static, Postgres>,
    id: Uuid,
}

impl FollowUpTx {
    /// Connection of the transaction, for the module that makes the change.
    pub(crate) fn conn(&mut self) -> &mut PgConnection {
        &mut self.tx
    }

    /// Settles the audit entry as done, with a better target if one is known now, and commits.
    pub(crate) async fn commit(mut self, target: Option<String>) -> anyhow::Result<()> {
        settle(&mut self.tx, self.id, Outcome::Done, target).await?;
        self.tx.commit().await?;
        Ok(())
    }
}

async fn settle(
    conn: &mut PgConnection,
    id: Uuid,
    outcome: Outcome,
    target: Option<String>,
) -> anyhow::Result<()> {
    let outcome = match outcome {
        Outcome::Done => "done",
        Outcome::Failed => "failed",
    };
    sqlx::query!(
        "UPDATE admin.audit_log
         SET outcome = $2, finished_at = now(), target = coalesce($3, target)
         WHERE id = $1 AND outcome = 'pending'",
        id,
        outcome,
        target
    )
    .execute(conn)
    .await?;
    Ok(())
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

    /// Commits a `pending` entry for an action outside the database that is about to start.
    pub(crate) async fn intent(
        &self,
        actor: Uuid,
        action: &str,
        target: String,
        details: serde_json::Value,
    ) -> anyhow::Result<AuditIntent> {
        let id = Uuid::now_v7();
        sqlx::query!(
            "INSERT INTO admin.audit_log (id, actor_id, action, target, details, outcome)
             VALUES ($1, $2, $3, $4, $5, 'pending')",
            id,
            actor,
            action,
            target,
            details
        )
        .execute(&self.pool)
        .await?;
        Ok(AuditIntent {
            id,
            pool: self.pool.clone(),
        })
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
            SELECT id, actor_id, action, target, details, at, outcome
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
