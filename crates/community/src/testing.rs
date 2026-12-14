//! Test helpers (feature `test-support`).
#![allow(clippy::expect_used)]

use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

/// Inserts an event; returns its id.
pub async fn insert_event(
    pool: &PgPool,
    kind: &str,
    title: &str,
    starts_at: OffsetDateTime,
) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO community.events (id, kind, title, description, starts_at, place) \
         VALUES ($1, $2, $3, '[TAVSIF]', $4, '[JOY]')",
    )
    .bind(id)
    .bind(kind)
    .bind(title)
    .bind(starts_at)
    .execute(pool)
    .await
    .expect("insert event");
    id
}
