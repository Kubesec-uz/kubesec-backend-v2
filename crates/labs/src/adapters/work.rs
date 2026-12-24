//! What learners did in the labs, for the modules that follow their work (classes, step 21).

use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::app::{LabAttempt, LabWork};

/// [`LabWork`] over the labs schema.
#[derive(Debug, Clone)]
pub struct PgLabWork {
    pool: PgPool,
}

impl PgLabWork {
    /// Reads over the shared pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait::async_trait]
impl LabWork for PgLabWork {
    async fn published(&self, ids: &[String]) -> anyhow::Result<Vec<(String, String)>> {
        Ok(sqlx::query_as(
            "SELECT id, title FROM labs.templates
             WHERE id = ANY($1) AND status = 'published' ORDER BY id",
        )
        .bind(ids)
        .fetch_all(&self.pool)
        .await?)
    }

    async fn attempts(
        &self,
        users: &[Uuid],
        templates: &[String],
    ) -> anyhow::Result<Vec<LabAttempt>> {
        let rows: Vec<(Uuid, String, OffsetDateTime, Option<OffsetDateTime>)> = sqlx::query_as(
            "SELECT user_id, template_id, queued_at, passed_at FROM labs.sessions
             WHERE user_id = ANY($1) AND template_id = ANY($2) AND purpose <> 'test_run'
             ORDER BY queued_at",
        )
        .bind(users)
        .bind(templates)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(user_id, template_id, started_at, passed_at)| LabAttempt {
                user_id,
                template_id,
                started_at,
                passed_at,
            })
            .collect())
    }

    async fn last_activity(&self, users: &[Uuid]) -> anyhow::Result<Vec<(Uuid, OffsetDateTime)>> {
        Ok(sqlx::query_as(
            "SELECT user_id, max(greatest(queued_at, coalesce(passed_at, queued_at)))
             FROM labs.sessions
             WHERE user_id = ANY($1) AND purpose <> 'test_run' GROUP BY user_id",
        )
        .bind(users)
        .fetch_all(&self.pool)
        .await?)
    }
}
