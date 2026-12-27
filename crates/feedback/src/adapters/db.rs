//! Messages in PostgreSQL and their screenshots in object storage.
//!
//! The two cannot change together, so the order says what a failure leaves behind: a message is
//! written before its file and deleted after it. Whatever is cut off, a file always has a message
//! that names it, which an administrator sees and can delete.

use std::sync::Arc;

use axum::body::Bytes;
use catalog::pages::{CheckedImage, ImageKind};
use platform::error::{ApiError, ApiResult};
use platform::objects::{ObjectError, ObjectStore};
use platform::vocab::decode;
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::app::{FeedbackAdmin, FeedbackFilter, FeedbackMessage, ScreenshotInfo};
use crate::domain::{FeedbackSender, FeedbackStatus};
use crate::texts;

/// Prefix of the screenshots' keys in object storage. The bucket is private; `GET
/// /api/v1/media/{id}` serves only what `catalog.media` names, under another prefix.
const PREFIX: &str = "feedback/";

/// Storage of the feedback module.
#[derive(Clone)]
pub struct PgFeedback {
    pool: PgPool,
    store: Option<Arc<dyn ObjectStore>>,
}

impl std::fmt::Debug for PgFeedback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PgFeedback")
            .field("store", &self.store.is_some())
            .finish_non_exhaustive()
    }
}

/// A message to store.
#[derive(Clone)]
pub(crate) struct NewFeedback {
    pub(crate) user: Option<Uuid>,
    pub(crate) text: String,
    pub(crate) page: String,
    pub(crate) screenshot: Option<(CheckedImage, Bytes)>,
}

struct Row {
    id: Uuid,
    user_id: Option<Uuid>,
    body: String,
    page: String,
    image_type: Option<String>,
    image_bytes: Option<i32>,
    image_width: Option<i32>,
    image_height: Option<i32>,
    image_stored: bool,
    created_at: OffsetDateTime,
    done_at: Option<OffsetDateTime>,
    done_by: Option<Uuid>,
}

impl TryFrom<Row> for FeedbackMessage {
    type Error = anyhow::Error;

    fn try_from(row: Row) -> anyhow::Result<Self> {
        let screenshot = match (
            row.image_type,
            row.image_bytes,
            row.image_width,
            row.image_height,
        ) {
            (Some(kind), Some(size_bytes), Some(width), Some(height)) => Some(ScreenshotInfo {
                kind: decode(&kind)?,
                size_bytes,
                width,
                height,
                stored: row.image_stored,
            }),
            _ => None,
        };
        Ok(Self {
            id: row.id,
            user_id: row.user_id,
            text: row.body,
            page: row.page,
            screenshot,
            created_at: row.created_at,
            done: row.done_at.zip(row.done_by),
        })
    }
}

impl PgFeedback {
    /// Messages in `pool`, screenshots in `store`; without a store a message with a screenshot is
    /// answered 503 and the rest works.
    pub fn new(pool: PgPool, store: Option<Arc<dyn ObjectStore>>) -> Self {
        Self { pool, store }
    }

    /// Whether screenshots have somewhere to go.
    pub(crate) fn takes_screenshots(&self) -> bool {
        self.store.is_some()
    }

    /// Stores a message, and its screenshot after it.
    pub(crate) async fn add(&self, new: NewFeedback) -> ApiResult<()> {
        let id = Uuid::now_v7();
        let image = new.screenshot.as_ref().map(|(image, _)| *image);
        let key = image.map(|_| format!("{PREFIX}{id}"));
        sqlx::query!(
            "INSERT INTO feedback.messages
               (id, user_id, body, page, image_key, image_type, image_bytes, image_width, image_height)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            id,
            new.user,
            new.text,
            new.page,
            key,
            image.map(|image| image.kind.as_str()),
            image.map(|image| image.size_bytes),
            image.map(|image| image.width),
            image.map(|image| image.height),
        )
        .execute(&self.pool)
        .await?;
        let (Some((image, bytes)), Some(key)) = (new.screenshot, key) else {
            return Ok(());
        };
        let store = self.store.as_ref().ok_or_else(storage_off)?;
        let stored = async {
            store.put(&key, image.kind.as_str(), bytes).await?;
            let updated = sqlx::query!(
                "UPDATE feedback.messages SET image_stored = true WHERE id = $1",
                id
            )
            .execute(&self.pool)
            .await?;
            // Deleted by an administrator in between: the file must go too.
            anyhow::ensure!(updated.rows_affected() == 1, "the message is gone");
            anyhow::Ok(())
        }
        .await;
        let Err(error) = stored else {
            return Ok(());
        };
        tracing::error!(feedback = %id, error = %format!("{error:#}"), "feedback: the screenshot was not stored");
        if let Err(error) = self.forget(store.as_ref(), id, &key).await {
            tracing::error!(
                feedback = %id,
                error = %format!("{error:#}"),
                "feedback: a message without its screenshot stays in the admin app's list; delete it there"
            );
        }
        Err(ApiError::Unavailable(texts::screenshot_not_stored()).with_code("storage-unavailable"))
    }

    /// Takes back a message whose screenshot failed: whoever sent it is told to try again.
    async fn forget(&self, store: &dyn ObjectStore, id: Uuid, key: &str) -> anyhow::Result<()> {
        // A `put` that failed for us may have arrived.
        store.delete(key).await?;
        sqlx::query!("DELETE FROM feedback.messages WHERE id = $1", id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// 503: screenshots have nowhere to go.
pub(crate) fn storage_off() -> ApiError {
    ApiError::Unavailable(texts::storage_off()).with_code("storage-off")
}

fn log_storage(id: Uuid, error: ObjectError) {
    tracing::error!(feedback = %id, error = %format!("{:#}", anyhow::Error::from(error)), "feedback: object storage failed");
}

/// `%text%` for ILIKE, with `\`, `%` and `_` escaped.
fn like_pattern(text: &str) -> String {
    let mut pattern = String::from("%");
    for c in text.chars() {
        if matches!(c, '\\' | '%' | '_') {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    pattern.push('%');
    pattern
}

#[async_trait::async_trait]
impl FeedbackAdmin for PgFeedback {
    async fn messages(
        &self,
        filter: &FeedbackFilter,
        before: Option<Uuid>,
        fetch: i64,
    ) -> anyhow::Result<Vec<FeedbackMessage>> {
        let done = filter.status.map(|status| status == FeedbackStatus::Done);
        let account = filter
            .sender
            .map(|sender| sender == FeedbackSender::Account);
        sqlx::query_as!(
            Row,
            r#"
            SELECT id, user_id, body, page, image_type, image_bytes, image_width, image_height,
                   image_stored, created_at, done_at, done_by
            FROM feedback.messages
            WHERE ($1::uuid IS NULL OR id < $1)
              AND ($2::boolean IS NULL OR (done_at IS NOT NULL) = $2)
              AND ($3::boolean IS NULL OR (user_id IS NOT NULL) = $3)
              AND ($4::text IS NULL OR body ILIKE $4 OR page ILIKE $4)
            ORDER BY id DESC
            LIMIT $5
            "#,
            before,
            done,
            account,
            filter.q.as_deref().map(like_pattern),
            fetch
        )
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(FeedbackMessage::try_from)
        .collect()
    }

    async fn message(&self, id: Uuid) -> anyhow::Result<Option<FeedbackMessage>> {
        sqlx::query_as!(
            Row,
            r#"
            SELECT id, user_id, body, page, image_type, image_bytes, image_width, image_height,
                   image_stored, created_at, done_at, done_by
            FROM feedback.messages WHERE id = $1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?
        .map(FeedbackMessage::try_from)
        .transpose()
    }

    async fn set_status(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        status: FeedbackStatus,
        by: Uuid,
    ) -> anyhow::Result<bool> {
        // Marked done twice, it keeps the first time and name.
        let changed = sqlx::query!(
            "UPDATE feedback.messages
             SET done_at = CASE WHEN $2 THEN coalesce(done_at, now()) END,
                 done_by = CASE WHEN $2 THEN coalesce(done_by, $3) END
             WHERE id = $1",
            id,
            status == FeedbackStatus::Done,
            by
        )
        .execute(conn)
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    async fn screenshot(&self, id: Uuid) -> ApiResult<Option<(ImageKind, Bytes)>> {
        let row = sqlx::query!(
            "SELECT image_key, image_type FROM feedback.messages WHERE id = $1",
            id
        )
        .fetch_optional(&self.pool)
        .await?;
        let Some((key, kind)) = row.and_then(|row| row.image_key.zip(row.image_type)) else {
            return Ok(None);
        };
        let store = self.store.as_ref().ok_or_else(storage_off)?;
        let object = store.get(&key).await.map_err(|error| {
            log_storage(id, error);
            ApiError::Unavailable(texts::storage_unavailable()).with_code("storage-unavailable")
        })?;
        let kind = decode(&kind)?;
        Ok(object.map(|object| (kind, object.bytes)))
    }

    async fn delete(&self, conn: &mut PgConnection, id: Uuid) -> ApiResult<bool> {
        let row = sqlx::query!(
            "SELECT image_key FROM feedback.messages WHERE id = $1 FOR UPDATE",
            id
        )
        .fetch_optional(&mut *conn)
        .await?;
        let Some(row) = row else {
            return Ok(false);
        };
        if let Some(key) = row.image_key {
            let refused = || {
                ApiError::Unavailable(texts::screenshot_not_deleted())
                    .with_code("screenshot-not-deleted")
            };
            let store = self.store.as_ref().ok_or_else(refused)?;
            store.delete(&key).await.map_err(|error| {
                log_storage(id, error);
                refused()
            })?;
        }
        sqlx::query!("DELETE FROM feedback.messages WHERE id = $1", id)
            .execute(conn)
            .await?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::like_pattern;

    #[test]
    fn like_patterns_escape_wildcards() {
        assert_eq!(like_pattern("50%_a\\b"), "%50\\%\\_a\\\\b%");
    }
}
