//! What other modules use: the events this module emits and moderation for the admin module.

use platform::outbox::DomainEvent;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// `thread.replied`: someone other than the thread's author commented on a thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThreadReplied {
    /// Thread id.
    pub thread_id: Uuid,
    /// Author of the thread (to be notified).
    pub thread_author_id: Uuid,
    /// The new comment.
    pub comment_id: Uuid,
    /// Author of the comment.
    pub replier_id: Uuid,
}

impl DomainEvent for ThreadReplied {
    const TYPE: &'static str = "thread.replied";
    fn aggregate(&self) -> String {
        format!("thread:{}", self.thread_id)
    }
}

/// A thread's title, for notification texts.
#[async_trait::async_trait]
pub trait CommunityQueries: Send + Sync + 'static {
    /// Title of a thread (hidden threads included).
    async fn thread_title(&self, id: Uuid) -> anyhow::Result<Option<String>>;
}

/// Hiding content (admin moderation). Hidden content disappears from every public list; only
/// its author still reads it, marked hidden.
#[async_trait::async_trait]
pub trait CommunityModeration: Send + Sync + 'static {
    /// What a comment is attached to (hidden comments included); `None` if there is no such
    /// comment. Who may hide it depends on this (D-117).
    async fn comment_target(&self, id: Uuid) -> anyhow::Result<Option<crate::domain::Target>>;
    /// Hides a thread. `false` if there is no such thread or it is already hidden.
    /// Runs in the caller's transaction (the admin module commits it with its audit entry).
    async fn hide_thread(
        &self,
        conn: &mut sqlx::PgConnection,
        id: Uuid,
        by: Uuid,
    ) -> anyhow::Result<bool>;
    /// Hides a comment. `false` if there is no such comment or it is already hidden.
    /// Runs in the caller's transaction (the admin module commits it with its audit entry).
    async fn hide_comment(
        &self,
        conn: &mut sqlx::PgConnection,
        id: Uuid,
        by: Uuid,
    ) -> anyhow::Result<bool>;
}
