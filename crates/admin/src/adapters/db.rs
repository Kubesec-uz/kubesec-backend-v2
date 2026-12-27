//! The audit log.

use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::bootstrap::SYSTEM_ACTOR;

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

/// An export without its content.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ExportRow {
    pub(crate) id: Uuid,
    pub(crate) spec: serde_json::Value,
    pub(crate) status: String,
    pub(crate) rows: Option<i32>,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) finished_at: Option<OffsetDateTime>,
}

/// An export the worker took. `attempt` tells its claim apart from a later one.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ExportJob {
    pub(crate) id: Uuid,
    pub(crate) spec: serde_json::Value,
    /// The administrator who asked for it: the file's headers are in their language.
    pub(crate) requested_by: Uuid,
    attempt: i32,
}

/// The key of the advisory lock that lets one core-api instance at a time create the first
/// administrator (`bootstrap`): "ks-boot" in ASCII.
const BOOTSTRAP_LOCK: i64 = 0x006b_732d_626f_6f74;

/// Attempts before an export is given up.
const EXPORT_ATTEMPTS: i32 = 3;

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

    /// Names what the action created, while the entry stays `pending`.
    pub(crate) async fn retarget(&self, target: String) -> anyhow::Result<()> {
        sqlx::query!(
            "UPDATE admin.audit_log SET target = $2 WHERE id = $1 AND outcome = 'pending'",
            self.id,
            target
        )
        .execute(&self.pool)
        .await?;
        Ok(())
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

/// The bootstrap's advisory lock, held by an open transaction; dropping it releases the lock too.
#[derive(Debug)]
#[must_use = "the lock is released when this is dropped"]
pub(crate) struct BootstrapLock(Transaction<'static, Postgres>);

impl BootstrapLock {
    /// Releases the lock.
    pub(crate) async fn release(self) -> anyhow::Result<()> {
        self.0.commit().await?;
        Ok(())
    }
}

/// The live module's entries: what teachers and administrators do with a lesson's video, and what
/// the worker made of it (the server itself: [`SYSTEM_ACTOR`]).
#[async_trait::async_trait]
impl ::live::app::LiveAudit for PgAdmin {
    async fn write(
        &self,
        conn: &mut PgConnection,
        entry: &::live::app::AuditEntry,
    ) -> anyhow::Result<()> {
        let outcome = if entry.failed { "failed" } else { "done" };
        sqlx::query(
            "INSERT INTO admin.audit_log (id, actor_id, action, target, details, outcome)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(Uuid::now_v7())
        .bind(entry.actor.unwrap_or(SYSTEM_ACTOR))
        .bind(entry.action)
        .bind(format!("live:{}", entry.lecture))
        .bind(&entry.details)
        .bind(outcome)
        .execute(conn)
        .await?;
        Ok(())
    }
}

/// Sign-ups with an invite code (the closed beta): the server's own entries. They name the code by
/// its id and the account by its id, never the code or the address.
#[async_trait::async_trait]
impl accounts::app::SignUpAudit for PgAdmin {
    async fn begin(&self, conn: &mut PgConnection, entry: Uuid, code: Uuid) -> anyhow::Result<()> {
        sqlx::query!(
            "INSERT INTO admin.audit_log (id, actor_id, action, target, details, outcome)
             VALUES ($1, $2, 'user.sign_up', 'user:new', $3, 'pending')",
            entry,
            SYSTEM_ACTOR,
            serde_json::json!({ "invite": code }),
        )
        .execute(conn)
        .await?;
        Ok(())
    }

    async fn end(
        &self,
        conn: &mut PgConnection,
        entry: Uuid,
        user: Option<Uuid>,
    ) -> anyhow::Result<()> {
        let outcome = match user {
            Some(_) => Outcome::Done,
            None => Outcome::Failed,
        };
        settle(conn, entry, outcome, user.map(|id| format!("user:{id}"))).await
    }

    async fn mailed(&self, user: Uuid, sent: bool) -> anyhow::Result<()> {
        let outcome = if sent { Outcome::Done } else { Outcome::Failed };
        self.intent(
            SYSTEM_ACTOR,
            "user.invite",
            format!("user:{user}"),
            serde_json::json!({}),
        )
        .await?
        .settle(outcome)
        .await
    }
}

impl PgAdmin {
    /// Waits until no other instance creates the first administrator, then holds the lock.
    pub(crate) async fn bootstrap_lock(&self) -> anyhow::Result<BootstrapLock> {
        let mut tx = self.pool.begin().await?;
        // `pg_advisory_xact_lock` returns void, which the `query!` macro cannot describe.
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(BOOTSTRAP_LOCK)
            .execute(&mut *tx)
            .await?;
        Ok(BootstrapLock(tx))
    }

    /// The newest `pending` bootstrap entry that names an account: a start stopped after
    /// Keycloak created it.
    pub(crate) async fn unfinished_bootstrap(&self) -> anyhow::Result<Option<(AuditIntent, Uuid)>> {
        let rows = sqlx::query!(
            "SELECT id, target FROM admin.audit_log
             WHERE action = 'admin.bootstrap' AND outcome = 'pending' AND target LIKE 'user:%'
             ORDER BY id DESC"
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().find_map(|row| {
            let account = row.target.strip_prefix("user:")?.parse().ok()?;
            let intent = AuditIntent {
                id: row.id,
                pool: self.pool.clone(),
            };
            Some((intent, account))
        }))
    }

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

    /// Queues an export.
    pub(crate) async fn add_export(
        conn: &mut PgConnection,
        admin: Uuid,
        spec: &serde_json::Value,
    ) -> anyhow::Result<ExportRow> {
        Ok(sqlx::query_as!(
            ExportRow,
            "INSERT INTO admin.exports (id, spec, requested_by) VALUES ($1, $2, $3)
             RETURNING id, spec, status, rows, created_at, finished_at",
            Uuid::now_v7(),
            spec,
            admin
        )
        .fetch_one(conn)
        .await?)
    }

    /// The latest exports of one administrator.
    pub(crate) async fn exports_of(
        &self,
        admin: Uuid,
        limit: i64,
    ) -> anyhow::Result<Vec<ExportRow>> {
        Ok(sqlx::query_as!(
            ExportRow,
            "SELECT id, spec, status, rows, created_at, finished_at FROM admin.exports
             WHERE requested_by = $1 ORDER BY id DESC LIMIT $2",
            admin,
            limit
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// One export of the administrator.
    pub(crate) async fn export_of(
        &self,
        admin: Uuid,
        id: Uuid,
    ) -> anyhow::Result<Option<ExportRow>> {
        Ok(sqlx::query_as!(
            ExportRow,
            "SELECT id, spec, status, rows, created_at, finished_at FROM admin.exports
             WHERE requested_by = $1 AND id = $2",
            admin,
            id
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    /// The file of an export; `None` until it is done.
    pub(crate) async fn export_content(
        &self,
        admin: Uuid,
        id: Uuid,
    ) -> anyhow::Result<Option<String>> {
        Ok(sqlx::query_scalar!(
            "SELECT content FROM admin.exports WHERE requested_by = $1 AND id = $2",
            admin,
            id
        )
        .fetch_optional(&self.pool)
        .await?
        .flatten())
    }

    /// Takes the oldest export that waits, or that a worker left behind ten minutes ago. One that
    /// was left behind on its last attempt is given up.
    pub(crate) async fn claim_export(&self) -> anyhow::Result<Option<ExportJob>> {
        sqlx::query!(
            "UPDATE admin.exports SET status = 'failed', finished_at = now()
             WHERE status = 'running' AND attempts >= $1
               AND started_at < now() - interval '10 minutes'",
            EXPORT_ATTEMPTS
        )
        .execute(&self.pool)
        .await?;
        Ok(sqlx::query_as!(
            ExportJob,
            r#"
            UPDATE admin.exports
            SET status = 'running', started_at = now(), attempts = attempts + 1
            WHERE id = (
                SELECT id FROM admin.exports
                WHERE status = 'queued'
                   OR (status = 'running' AND started_at < now() - interval '10 minutes')
                ORDER BY id LIMIT 1
                FOR UPDATE SKIP LOCKED
            )
            RETURNING id, spec, requested_by, attempts AS attempt
            "#
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Stores the file, unless another worker has taken the export over.
    pub(crate) async fn finish_export(
        &self,
        job: &ExportJob,
        rows: i32,
        content: &str,
    ) -> anyhow::Result<()> {
        sqlx::query!(
            "UPDATE admin.exports
             SET status = 'done', finished_at = now(), rows = $3, content = $4
             WHERE id = $1 AND status = 'running' AND attempts = $2",
            job.id,
            job.attempt,
            rows,
            content
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Puts the export back, or gives it up after the last attempt.
    pub(crate) async fn fail_export(&self, job: &ExportJob) -> anyhow::Result<()> {
        let last = job.attempt >= EXPORT_ATTEMPTS;
        sqlx::query!(
            "UPDATE admin.exports
             SET status = CASE WHEN $3 THEN 'failed' ELSE 'queued' END,
                 finished_at = CASE WHEN $3 THEN now() END
             WHERE id = $1 AND status = 'running' AND attempts = $2",
            job.id,
            job.attempt,
            last
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Deletes exports requested before `limit`.
    pub(crate) async fn delete_exports_before(&self, limit: OffsetDateTime) -> anyhow::Result<u64> {
        let done = sqlx::query!("DELETE FROM admin.exports WHERE created_at < $1", limit)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected())
    }
}
