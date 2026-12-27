//! What the admin module does with the messages.

use axum::body::Bytes;
use catalog::pages::ImageKind;
use platform::error::ApiResult;
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::domain::{FeedbackSender, FeedbackStatus};

/// Which messages a list has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeedbackFilter {
    /// Only open ones, or only done ones.
    pub status: Option<FeedbackStatus>,
    /// Only from accounts, or only from visitors.
    pub sender: Option<FeedbackSender>,
    /// Text in the message or in the page's path (case-insensitive).
    pub q: Option<String>,
}

/// A screenshot's facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenshotInfo {
    /// Its type.
    pub kind: ImageKind,
    /// Size in bytes.
    pub size_bytes: i32,
    /// Width in pixels.
    pub width: i32,
    /// Height in pixels.
    pub height: i32,
    /// Whether the file arrived in storage. `false`: sending was cut off, there is no picture.
    pub stored: bool,
}

/// One message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedbackMessage {
    /// Id (UUIDv7).
    pub id: Uuid,
    /// Who sent it; `None`: signed out.
    pub user_id: Option<Uuid>,
    /// The text, as typed: plain text, never markup.
    pub text: String,
    /// Path of the page it is about.
    pub page: String,
    /// The screenshot, if one was attached.
    pub screenshot: Option<ScreenshotInfo>,
    /// When it was sent.
    pub created_at: OffsetDateTime,
    /// When it was marked done, and by whom.
    pub done: Option<(OffsetDateTime, Uuid)>,
}

/// The messages, for administrators. Changes run on the caller's transaction, so that they commit
/// with their audit entry.
#[async_trait::async_trait]
pub trait FeedbackAdmin: Send + Sync + 'static {
    /// Messages, newest first, older than `before`.
    async fn messages(
        &self,
        filter: &FeedbackFilter,
        before: Option<Uuid>,
        fetch: i64,
    ) -> anyhow::Result<Vec<FeedbackMessage>>;
    /// One message.
    async fn message(&self, id: Uuid) -> anyhow::Result<Option<FeedbackMessage>>;
    /// Marks a message done by `by`, or open again; `false` when there is no such message.
    async fn set_status(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        status: FeedbackStatus,
        by: Uuid,
    ) -> anyhow::Result<bool>;
    /// The screenshot of a message; `None` when it has none.
    async fn screenshot(&self, id: Uuid) -> ApiResult<Option<(ImageKind, Bytes)>>;
    /// Deletes a message with its screenshot; `false` when there is no such message. The file goes
    /// first: when storage refuses, this is an error and the message stays, so that the file is
    /// never forgotten.
    async fn delete(&self, conn: &mut PgConnection, id: Uuid) -> ApiResult<bool>;
}
