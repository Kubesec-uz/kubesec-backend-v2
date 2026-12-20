//! PostgreSQL access to the `community` schema.

use platform::outbox::{Actor, enqueue};
use platform::vocab::decode;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::SCHEMA;
use crate::app::{CommunityModeration, CommunityQueries, ThreadReplied};
use crate::domain::{COMMENTS_PER_HOUR, EventKind, THREADS_PER_HOUR, Target};

/// A thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadRow {
    /// Id.
    pub id: Uuid,
    /// Author.
    pub author_id: Uuid,
    /// Title.
    pub title: String,
    /// Tag without `#`.
    pub tag: String,
    /// Body (empty in lists).
    pub body: String,
    /// Visible replies.
    pub replies: i64,
    /// Creation time.
    pub created_at: OffsetDateTime,
    /// Hidden by a moderator (only its author reads it then).
    pub hidden: bool,
}

/// A comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentRow {
    /// Id.
    pub id: Uuid,
    /// Author.
    pub author_id: Uuid,
    /// Text.
    pub text: String,
    /// Creation time.
    pub created_at: OffsetDateTime,
    /// Hidden by a moderator (only its author reads it then).
    pub hidden: bool,
}

/// An event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventRow {
    /// Id.
    pub id: Uuid,
    /// Kind.
    pub kind: EventKind,
    /// Title.
    pub title: String,
    /// Description.
    pub description: String,
    /// Start time.
    pub starts_at: OffsetDateTime,
    /// Place (city and venue, or "online").
    pub place: String,
}

/// Result of a post: stored, or refused because the user posts too often.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Posted<T> {
    /// Stored.
    Stored(T),
    /// Over the hourly limit.
    RateLimited,
}

/// Storage of the community module.
#[derive(Debug, Clone)]
pub struct PgCommunity {
    pub(crate) pool: PgPool,
}

impl PgCommunity {
    /// Storage over a pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Up to `fetch` visible threads, newest first, older than `before`, with `tag` if given.
    pub async fn threads(
        &self,
        tag: Option<&str>,
        before: Option<Uuid>,
        fetch: i64,
    ) -> anyhow::Result<Vec<ThreadRow>> {
        let rows = sqlx::query!(
            r#"
            SELECT t.id, t.author_id, t.title, t.tag, t.created_at,
                   (SELECT count(*) FROM community.comments c
                    WHERE c.target_kind = 'thread' AND c.target_key = t.id::text
                      AND c.hidden_at IS NULL) AS "replies!"
            FROM community.threads t
            WHERE t.hidden_at IS NULL
              AND ($1::text IS NULL OR t.tag = $1)
              AND ($2::uuid IS NULL OR t.id < $2)
            ORDER BY t.id DESC
            LIMIT $3
            "#,
            tag,
            before,
            fetch
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| ThreadRow {
                id: r.id,
                author_id: r.author_id,
                title: r.title,
                tag: r.tag,
                body: String::new(),
                replies: r.replies,
                created_at: r.created_at,
                hidden: false,
            })
            .collect())
    }

    /// A thread with its body: a visible one, or a hidden one when `viewer` is its author.
    pub async fn thread(
        &self,
        id: Uuid,
        viewer: Option<Uuid>,
    ) -> anyhow::Result<Option<ThreadRow>> {
        let row = sqlx::query!(
            r#"
            SELECT t.id, t.author_id, t.title, t.tag, t.body, t.created_at,
                   t.hidden_at IS NOT NULL AS "hidden!",
                   (SELECT count(*) FROM community.comments c
                    WHERE c.target_kind = 'thread' AND c.target_key = t.id::text
                      AND c.hidden_at IS NULL) AS "replies!"
            FROM community.threads t
            WHERE t.id = $1 AND (t.hidden_at IS NULL OR t.author_id = $2)
            "#,
            id,
            viewer
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| ThreadRow {
            id: r.id,
            author_id: r.author_id,
            title: r.title,
            tag: r.tag,
            body: r.body,
            replies: r.replies,
            created_at: r.created_at,
            hidden: r.hidden,
        }))
    }

    /// Starts a thread.
    pub async fn create_thread(
        &self,
        author: Uuid,
        title: &str,
        body: &str,
        tag: &str,
    ) -> anyhow::Result<Posted<ThreadRow>> {
        let mut tx = self.pool.begin().await?;
        // Serializes one author's posts so the hourly count cannot be raced.
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
            format!("community:{author}")
        )
        .execute(&mut *tx)
        .await?;
        let recent = sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM community.threads
               WHERE author_id = $1 AND created_at > now() - interval '1 hour'"#,
            author
        )
        .fetch_one(&mut *tx)
        .await?;
        if recent >= THREADS_PER_HOUR {
            return Ok(Posted::RateLimited);
        }
        let row = sqlx::query!(
            r#"
            INSERT INTO community.threads (id, author_id, title, body, tag)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id, created_at
            "#,
            Uuid::now_v7(),
            author,
            title,
            body,
            tag
        )
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Posted::Stored(ThreadRow {
            id: row.id,
            author_id: author,
            title: title.to_owned(),
            tag: tag.to_owned(),
            body: body.to_owned(),
            replies: 0,
            created_at: row.created_at,
            hidden: false,
        }))
    }

    /// Author of a visible thread.
    pub async fn thread_author(&self, id: Uuid) -> anyhow::Result<Option<Uuid>> {
        let author = sqlx::query_scalar!(
            "SELECT author_id FROM community.threads WHERE id = $1 AND hidden_at IS NULL",
            id
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(author)
    }

    /// Up to `fetch` comments on `target`, oldest first, newer than `after`: the visible ones and
    /// the hidden ones of `viewer`.
    pub async fn comments(
        &self,
        target: &Target,
        after: Option<Uuid>,
        fetch: i64,
        viewer: Option<Uuid>,
    ) -> anyhow::Result<Vec<CommentRow>> {
        let rows = sqlx::query_as!(
            CommentRow,
            r#"
            SELECT id, author_id, text, created_at, hidden_at IS NOT NULL AS "hidden!"
            FROM community.comments
            WHERE target_kind = $1 AND target_key = $2
              AND (hidden_at IS NULL OR author_id = $5)
              AND ($3::uuid IS NULL OR id > $3)
            ORDER BY id
            LIMIT $4
            "#,
            target.kind(),
            target.key(),
            after,
            fetch,
            viewer
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    /// Posts a comment. On a thread whose author is someone else, emits `thread.replied`.
    /// `thread_author` is the thread's author when the target is a thread.
    pub async fn create_comment(
        &self,
        author: Uuid,
        target: &Target,
        thread_author: Option<Uuid>,
        text: &str,
    ) -> anyhow::Result<Posted<CommentRow>> {
        let mut tx = self.pool.begin().await?;
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
            format!("community:{author}")
        )
        .execute(&mut *tx)
        .await?;
        let recent = sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM community.comments
               WHERE author_id = $1 AND created_at > now() - interval '1 hour'"#,
            author
        )
        .fetch_one(&mut *tx)
        .await?;
        if recent >= COMMENTS_PER_HOUR {
            return Ok(Posted::RateLimited);
        }
        let row = sqlx::query_as!(
            CommentRow,
            r#"
            INSERT INTO community.comments (id, target_kind, target_key, author_id, text)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id, author_id, text, created_at, false AS "hidden!"
            "#,
            Uuid::now_v7(),
            target.kind(),
            target.key(),
            author,
            text
        )
        .fetch_one(&mut *tx)
        .await?;
        if let (Target::Thread(thread_id), Some(thread_author)) = (target, thread_author)
            && thread_author != author
        {
            enqueue(
                &mut tx,
                SCHEMA,
                Actor::User { id: author },
                &ThreadReplied {
                    thread_id: *thread_id,
                    thread_author_id: thread_author,
                    comment_id: row.id,
                    replier_id: author,
                },
            )
            .await?;
        }
        tx.commit().await?;
        Ok(Posted::Stored(row))
    }

    /// Up to `limit` events starting at or after `from`, soonest first.
    pub async fn events(&self, from: OffsetDateTime, limit: i64) -> anyhow::Result<Vec<EventRow>> {
        let rows = sqlx::query!(
            r#"
            SELECT id, kind, title, description, starts_at, place
            FROM community.events
            WHERE starts_at >= $1
            ORDER BY starts_at, id
            LIMIT $2
            "#,
            from,
            limit
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(EventRow {
                    id: r.id,
                    kind: decode(&r.kind)?,
                    title: r.title,
                    description: r.description,
                    starts_at: r.starts_at,
                    place: r.place,
                })
            })
            .collect()
    }
}

#[async_trait::async_trait]
impl CommunityQueries for PgCommunity {
    async fn thread_title(&self, id: Uuid) -> anyhow::Result<Option<String>> {
        let title = sqlx::query_scalar!("SELECT title FROM community.threads WHERE id = $1", id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(title)
    }
}

#[async_trait::async_trait]
impl CommunityModeration for PgCommunity {
    async fn comment_target(&self, id: Uuid) -> anyhow::Result<Option<Target>> {
        let row = sqlx::query!(
            "SELECT target_kind, target_key FROM community.comments WHERE id = $1",
            id
        )
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| {
            Target::parse(&format!("{}:{}", r.target_kind, r.target_key))
                .ok_or_else(|| anyhow::anyhow!("comment {id} has a target that does not parse"))
        })
        .transpose()
    }

    async fn hide_thread(
        &self,
        conn: &mut sqlx::PgConnection,
        id: Uuid,
        by: Uuid,
    ) -> anyhow::Result<bool> {
        let result = sqlx::query!(
            "UPDATE community.threads SET hidden_at = now(), hidden_by = $2
             WHERE id = $1 AND hidden_at IS NULL",
            id,
            by
        )
        .execute(conn)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    async fn hide_comment(
        &self,
        conn: &mut sqlx::PgConnection,
        id: Uuid,
        by: Uuid,
    ) -> anyhow::Result<bool> {
        let result = sqlx::query!(
            "UPDATE community.comments SET hidden_at = now(), hidden_by = $2
             WHERE id = $1 AND hidden_at IS NULL",
            id,
            by
        )
        .execute(conn)
        .await?;
        Ok(result.rows_affected() == 1)
    }
}
