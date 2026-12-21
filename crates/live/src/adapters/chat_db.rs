//! Chat messages, questions, mutes and the moderation log of a lesson in PostgreSQL. They stay
//! after the lesson ends.

use platform::error::{ApiError, ApiResult};
use platform::time_fmt::rfc3339;
use serde_json::{Value, json};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use super::db::PgLive;
use crate::chat::{ChatAuthor, ChatMessage, ChatQuestion, ChatRole, QuestionStatus};

#[derive(sqlx::FromRow)]
struct MessageRow {
    id: Uuid,
    author_id: Uuid,
    author_name: String,
    author_role: String,
    body: String,
    sent_at: OffsetDateTime,
}

impl TryFrom<MessageRow> for ChatMessage {
    type Error = anyhow::Error;

    fn try_from(row: MessageRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id,
            author: ChatAuthor {
                id: row.author_id,
                name: row.author_name,
                role: row.author_role.parse()?,
            },
            text: row.body,
            sent_at: rfc3339(row.sent_at),
        })
    }
}

#[derive(sqlx::FromRow)]
struct QuestionRow {
    id: Uuid,
    author_id: Uuid,
    author_name: String,
    author_role: String,
    body: String,
    asked_at: OffsetDateTime,
    status: String,
    votes: i32,
    voted: bool,
}

impl TryFrom<QuestionRow> for ChatQuestion {
    type Error = anyhow::Error;

    fn try_from(row: QuestionRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id,
            author: ChatAuthor {
                id: row.author_id,
                name: row.author_name,
                role: row.author_role.parse()?,
            },
            text: row.body,
            asked_at: rfc3339(row.asked_at),
            status: row.status.parse()?,
            votes: row.votes,
            voted: row.voted,
        })
    }
}

const MESSAGE: &str = "SELECT id, author_id, author_name, author_role, body, sent_at
    FROM live.chat_messages";

/// `$3`: the receiving user (for `voted`), may be NULL.
const QUESTION: &str = "SELECT q.id, q.author_id, q.author_name, q.author_role, q.body,
    q.asked_at, q.status, q.votes,
    EXISTS (SELECT 1 FROM live.question_votes v WHERE v.question_id = q.id AND v.user_id = $3)
        AS voted
    FROM live.questions q";

fn messages(rows: Vec<MessageRow>) -> anyhow::Result<Vec<ChatMessage>> {
    rows.into_iter().map(ChatMessage::try_from).collect()
}

/// Whether a receiver sees a question: visible ones, and pending or hidden ones to their author
/// and moderators.
pub(crate) fn sees(
    question: &ChatQuestion,
    status: QuestionStatus,
    viewer: Option<Uuid>,
    moderator: bool,
) -> bool {
    moderator
        || matches!(status, QuestionStatus::Approved | QuestionStatus::Answered)
        || viewer == Some(question.author.id)
}

async fn log(
    conn: &mut PgConnection,
    lecture: Uuid,
    actor: Uuid,
    action: &str,
    target: String,
    details: Value,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO live.moderation_log (id, lecture_id, actor_id, action, target, details)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::now_v7())
    .bind(lecture)
    .bind(actor)
    .bind(action)
    .bind(target)
    .bind(details)
    .execute(conn)
    .await?;
    Ok(())
}

/// What deleting a message changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Deletion {
    /// It was deleted now (not before).
    pub deleted: bool,
    /// It was the pinned message and is unpinned now.
    pub unpinned: bool,
}

impl PgLive {
    /// Stores a chat message.
    pub(crate) async fn post_message(
        &self,
        lecture: Uuid,
        author: &ChatAuthor,
        text: &str,
    ) -> anyhow::Result<ChatMessage> {
        let row: MessageRow = sqlx::query_as(
            "INSERT INTO live.chat_messages (id, lecture_id, author_id, author_name, author_role, body)
             VALUES ($1, $2, $3, $4, $5, $6)
             RETURNING id, author_id, author_name, author_role, body, sent_at",
        )
        .bind(Uuid::now_v7())
        .bind(lecture)
        .bind(author.id)
        .bind(&author.name)
        .bind(author.role.as_str())
        .bind(text)
        .fetch_one(&self.pool)
        .await?;
        ChatMessage::try_from(row)
    }

    /// The last `limit` messages that are not deleted, oldest first.
    pub(crate) async fn recent_messages(
        &self,
        lecture: Uuid,
        limit: i64,
    ) -> anyhow::Result<Vec<ChatMessage>> {
        let mut page = self.message_page(lecture, None, limit).await?;
        page.reverse();
        Ok(page)
    }

    /// Messages that are not deleted, newest first, older than `before`.
    pub(crate) async fn message_page(
        &self,
        lecture: Uuid,
        before: Option<Uuid>,
        fetch: i64,
    ) -> anyhow::Result<Vec<ChatMessage>> {
        let rows: Vec<MessageRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{MESSAGE} WHERE lecture_id = $1 AND deleted_at IS NULL
               AND ($2::uuid IS NULL OR id < $2)
             ORDER BY id DESC LIMIT $3"
        )))
        .bind(lecture)
        .bind(before)
        .bind(fetch)
        .fetch_all(&self.pool)
        .await?;
        messages(rows)
    }

    /// The pinned message.
    pub(crate) async fn pinned(&self, lecture: Uuid) -> anyhow::Result<Option<ChatMessage>> {
        let row: Option<MessageRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{MESSAGE} WHERE id = (SELECT pinned_message_id FROM live.lectures WHERE id = $1)
               AND deleted_at IS NULL"
        )))
        .bind(lecture)
        .fetch_optional(&self.pool)
        .await?;
        row.map(ChatMessage::try_from).transpose()
    }

    /// Deletes a message of the lesson (404 when there is none) and unpins it.
    pub(crate) async fn delete_message(
        &self,
        lecture: Uuid,
        message: Uuid,
        actor: Uuid,
    ) -> ApiResult<Deletion> {
        let mut tx = self.pool.begin().await?;
        let was_deleted: Option<bool> = sqlx::query_scalar(
            "SELECT deleted_at IS NOT NULL FROM live.chat_messages
             WHERE id = $1 AND lecture_id = $2 FOR UPDATE",
        )
        .bind(message)
        .bind(lecture)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(was_deleted) = was_deleted else {
            return Err(ApiError::not_found(crate::texts::chat_message_not_found()));
        };
        if was_deleted {
            return Ok(Deletion {
                deleted: false,
                unpinned: false,
            });
        }
        sqlx::query(
            "UPDATE live.chat_messages SET deleted_at = now(), deleted_by = $2 WHERE id = $1",
        )
        .bind(message)
        .bind(actor)
        .execute(&mut *tx)
        .await?;
        let unpinned = sqlx::query(
            "UPDATE live.lectures SET pinned_message_id = NULL
             WHERE id = $1 AND pinned_message_id = $2",
        )
        .bind(lecture)
        .bind(message)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        log(
            &mut tx,
            lecture,
            actor,
            "message_deleted",
            message.to_string(),
            json!({}),
        )
        .await?;
        tx.commit().await?;
        Ok(Deletion {
            deleted: true,
            unpinned,
        })
    }

    /// Pins a message of the lesson that is not deleted (404 otherwise).
    pub(crate) async fn pin(
        &self,
        lecture: Uuid,
        message: Uuid,
        actor: Uuid,
    ) -> ApiResult<ChatMessage> {
        let mut tx = self.pool.begin().await?;
        let row: Option<MessageRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{MESSAGE} WHERE id = $1 AND lecture_id = $2 AND deleted_at IS NULL"
        )))
        .bind(message)
        .bind(lecture)
        .fetch_optional(&mut *tx)
        .await?;
        let pinned = row
            .map(ChatMessage::try_from)
            .transpose()?
            .ok_or_else(|| ApiError::not_found(crate::texts::chat_message_not_found()))?;
        sqlx::query("UPDATE live.lectures SET pinned_message_id = $2 WHERE id = $1")
            .bind(lecture)
            .bind(message)
            .execute(&mut *tx)
            .await?;
        log(
            &mut tx,
            lecture,
            actor,
            "message_pinned",
            message.to_string(),
            json!({}),
        )
        .await?;
        tx.commit().await?;
        Ok(pinned)
    }

    /// Unpins; `false` when nothing was pinned.
    pub(crate) async fn unpin(&self, lecture: Uuid, actor: Uuid) -> ApiResult<bool> {
        let mut tx = self.pool.begin().await?;
        let old: Option<Option<Uuid>> = sqlx::query_scalar(
            "SELECT pinned_message_id FROM live.lectures WHERE id = $1 FOR UPDATE",
        )
        .bind(lecture)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(Some(message)) = old else {
            return Ok(false);
        };
        sqlx::query("UPDATE live.lectures SET pinned_message_id = NULL WHERE id = $1")
            .bind(lecture)
            .execute(&mut *tx)
            .await?;
        log(
            &mut tx,
            lecture,
            actor,
            "message_unpinned",
            message.to_string(),
            json!({}),
        )
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Mutes a user in the lesson until `until` (`None`: the rest of the lesson).
    pub(crate) async fn mute(
        &self,
        lecture: Uuid,
        user: Uuid,
        until: Option<OffsetDateTime>,
        actor: Uuid,
    ) -> ApiResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO live.mutes (lecture_id, user_id, until, muted_by) VALUES ($1, $2, $3, $4)
             ON CONFLICT (lecture_id, user_id)
             DO UPDATE SET until = EXCLUDED.until, muted_by = EXCLUDED.muted_by, created_at = now()",
        )
        .bind(lecture)
        .bind(user)
        .bind(until)
        .bind(actor)
        .execute(&mut *tx)
        .await?;
        let details = json!({ "until": until.map(rfc3339) });
        log(
            &mut tx,
            lecture,
            actor,
            "user_muted",
            user.to_string(),
            details,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Unmutes; `false` when the user was not muted.
    pub(crate) async fn unmute(&self, lecture: Uuid, user: Uuid, actor: Uuid) -> ApiResult<bool> {
        let mut tx = self.pool.begin().await?;
        let removed = sqlx::query("DELETE FROM live.mutes WHERE lecture_id = $1 AND user_id = $2")
            .bind(lecture)
            .bind(user)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if removed == 0 {
            return Ok(false);
        }
        log(
            &mut tx,
            lecture,
            actor,
            "user_unmuted",
            user.to_string(),
            json!({}),
        )
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// `Some(until)` when the user is muted now (`until` `None`: for the rest of the lesson).
    pub(crate) async fn muted(
        &self,
        lecture: Uuid,
        user: Uuid,
    ) -> anyhow::Result<Option<Option<OffsetDateTime>>> {
        Ok(sqlx::query_scalar(
            "SELECT until FROM live.mutes
             WHERE lecture_id = $1 AND user_id = $2 AND (until IS NULL OR until > now())",
        )
        .bind(lecture)
        .bind(user)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Stores a question.
    pub(crate) async fn ask(
        &self,
        lecture: Uuid,
        author: &ChatAuthor,
        text: &str,
        status: QuestionStatus,
    ) -> anyhow::Result<ChatQuestion> {
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO live.questions (id, lecture_id, author_id, author_name, author_role, body, status)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(id)
        .bind(lecture)
        .bind(author.id)
        .bind(&author.name)
        .bind(author.role.as_str())
        .bind(text)
        .bind(status.as_str())
        .execute(&self.pool)
        .await?;
        self.question(lecture, id, Some(author.id))
            .await?
            .ok_or_else(|| anyhow::anyhow!("the new question is gone"))
    }

    /// The questions a receiver sees, most votes first.
    pub(crate) async fn questions_for(
        &self,
        lecture: Uuid,
        viewer: Option<Uuid>,
        moderator: bool,
    ) -> anyhow::Result<Vec<ChatQuestion>> {
        let rows: Vec<QuestionRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{QUESTION} WHERE q.lecture_id = $1
               AND ($2 OR q.status IN ('approved', 'answered') OR q.author_id = $3)
             ORDER BY q.votes DESC, q.id"
        )))
        .bind(lecture)
        .bind(moderator)
        .bind(viewer)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(ChatQuestion::try_from).collect()
    }

    /// One question of the lesson as `viewer` sees its vote (visibility is the caller's check).
    pub(crate) async fn question(
        &self,
        lecture: Uuid,
        id: Uuid,
        viewer: Option<Uuid>,
    ) -> anyhow::Result<Option<ChatQuestion>> {
        let row: Option<QuestionRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{QUESTION} WHERE q.lecture_id = $1 AND q.id = $2"
        )))
        .bind(lecture)
        .bind(id)
        .bind(viewer)
        .fetch_optional(&self.pool)
        .await?;
        row.map(ChatQuestion::try_from).transpose()
    }

    /// Adds the user's upvote, or takes it back. Returns the question as the user sees it.
    pub(crate) async fn toggle_vote(
        &self,
        lecture: Uuid,
        question: Uuid,
        user: Uuid,
    ) -> anyhow::Result<Option<ChatQuestion>> {
        let mut tx = self.pool.begin().await?;
        let exists: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM live.questions WHERE id = $1 AND lecture_id = $2 FOR UPDATE",
        )
        .bind(question)
        .bind(lecture)
        .fetch_optional(&mut *tx)
        .await?;
        if exists.is_none() {
            return Ok(None);
        }
        let added = sqlx::query(
            "INSERT INTO live.question_votes (question_id, user_id) VALUES ($1, $2)
             ON CONFLICT DO NOTHING",
        )
        .bind(question)
        .bind(user)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if !added {
            sqlx::query("DELETE FROM live.question_votes WHERE question_id = $1 AND user_id = $2")
                .bind(question)
                .bind(user)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query(
            "UPDATE live.questions SET votes = votes + $2, updated_at = now() WHERE id = $1",
        )
        .bind(question)
        .bind(if added { 1 } else { -1 })
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.question(lecture, question, Some(user)).await
    }

    /// Changes a question's status (404 when the lesson has no such question). Returns the old
    /// status and the question as the moderator sees it.
    pub(crate) async fn set_question_status(
        &self,
        lecture: Uuid,
        question: Uuid,
        status: QuestionStatus,
        actor: Uuid,
    ) -> ApiResult<(QuestionStatus, ChatQuestion)> {
        let mut tx = self.pool.begin().await?;
        let old: Option<String> = sqlx::query_scalar(
            "SELECT status FROM live.questions WHERE id = $1 AND lecture_id = $2 FOR UPDATE",
        )
        .bind(question)
        .bind(lecture)
        .fetch_optional(&mut *tx)
        .await?;
        let old: QuestionStatus = old
            .ok_or_else(|| ApiError::not_found(crate::texts::question_not_found()))?
            .parse()
            .map_err(anyhow::Error::from)?;
        sqlx::query("UPDATE live.questions SET status = $2, updated_at = now() WHERE id = $1")
            .bind(question)
            .bind(status.as_str())
            .execute(&mut *tx)
            .await?;
        let details = json!({ "from": old.as_str(), "to": status.as_str() });
        log(
            &mut tx,
            lecture,
            actor,
            "question_status",
            question.to_string(),
            details,
        )
        .await?;
        tx.commit().await?;
        let changed = self
            .question(lecture, question, Some(actor))
            .await?
            .ok_or_else(|| ApiError::not_found(crate::texts::question_not_found()))?;
        Ok((old, changed))
    }

    /// Questions asked, and those waiting for approval.
    pub(crate) async fn question_counts(&self, lecture: Uuid) -> anyhow::Result<(i64, i64)> {
        Ok(sqlx::query_as(
            "SELECT count(*), count(*) FILTER (WHERE status = 'pending')
             FROM live.questions WHERE lecture_id = $1",
        )
        .bind(lecture)
        .fetch_one(&self.pool)
        .await?)
    }
}

/// The role of a participant: the lesson's teacher, an administrator, or a viewer.
pub(crate) fn role(teacher: bool, admin: bool) -> ChatRole {
    if teacher {
        ChatRole::Teacher
    } else if admin {
        ChatRole::Moderator
    } else {
        ChatRole::Viewer
    }
}
