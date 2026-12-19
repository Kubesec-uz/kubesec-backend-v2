//! Chat and questions of a live lesson: the WebSocket messages (step 12 contract).
//!
//! The socket is `GET /api/v1/live/{id}/chat/ws?ticket=…`; the ticket comes from
//! `POST /api/v1/live/{id}/chat/ticket` (single use, 60 s). Every frame is one JSON text message:
//! the client sends [`ChatClientMessage`], the server sends [`ChatServerMessage`]. Close codes:
//! 4401 bad or used ticket, 4403 no access (any more), 4404 no such lesson, 4410 the lesson was
//! cancelled, 4429 too many sockets of this user, 1001 server shutting down (reconnect with a new
//! ticket). Messages reach every core-api instance through Redis pub/sub.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::LectureState;

platform::string_enum! {
    /// Role of a chat participant.
    pub enum ChatRole {
        /// The lesson's teacher.
        Teacher = "teacher",
        /// An administrator (moderates like the teacher).
        Moderator = "moderator",
        /// Everyone else.
        Viewer = "viewer",
    }
}

platform::string_enum! {
    /// Where a question is.
    pub enum QuestionStatus {
        /// Waiting for the teacher (seen by its author, the teacher and moderators only).
        Pending = "pending",
        /// Visible to everyone.
        Approved = "approved",
        /// Visible to everyone, marked as answered.
        Answered = "answered",
        /// Hidden by a moderator (seen by its author, the teacher and moderators only).
        Hidden = "hidden",
    }
}

platform::string_enum! {
    /// Why the server refused a client message.
    pub enum ChatErrorCode {
        /// Too many messages; wait `retryAfterMs`.
        RateLimited = "rate_limited",
        /// The caller is muted until `mutedUntil`.
        Muted = "muted",
        /// Empty, or longer than allowed (chat 500, question 300 characters).
        InvalidText = "invalid_text",
        /// Not allowed: signed out, chat off, lesson not on air, or not a member any more.
        NotAllowed = "not_allowed",
        /// Unknown question.
        NotFound = "not_found",
        /// Not a valid client message.
        BadMessage = "bad_message",
    }
}

/// Who wrote something.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChatAuthor {
    /// User id.
    pub id: Uuid,
    /// Display name.
    pub name: String,
    /// Role in this lesson.
    pub role: ChatRole,
}

/// A chat message. Stored with the lesson and readable after it ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    /// Id (UUIDv7: sorts by time).
    pub id: Uuid,
    /// Author.
    pub author: ChatAuthor,
    /// Plain text, 1–500 characters.
    pub text: String,
    /// When it was sent (RFC 3339).
    pub sent_at: String,
}

/// A question to the teacher.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChatQuestion {
    /// Id (UUIDv7).
    pub id: Uuid,
    /// Author.
    pub author: ChatAuthor,
    /// Plain text, 1–300 characters.
    pub text: String,
    /// When it was asked (RFC 3339).
    pub asked_at: String,
    /// Status.
    pub status: QuestionStatus,
    /// Upvotes.
    pub votes: i32,
    /// Whether the receiving user upvoted it.
    pub voted: bool,
}

/// A message from the browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatClientMessage {
    /// Sends a chat message. The server answers with `ack` (and broadcasts `message`) or `error`.
    Send {
        /// The client's id for this message (1–64 characters), echoed in `ack` or `error`.
        #[serde(rename = "clientId")]
        client_id: String,
        /// 1–500 characters.
        text: String,
    },
    /// Asks a question. The server answers with `ack` and sends `question` to whoever may see it.
    Ask {
        /// The client's id, echoed back.
        #[serde(rename = "clientId")]
        client_id: String,
        /// 1–300 characters.
        text: String,
    },
    /// Upvotes a visible question, or takes the upvote back if there is one.
    Vote {
        /// Question id.
        #[serde(rename = "questionId")]
        question_id: Uuid,
    },
    /// Keeps the socket open; answered with `pong`. Send one every 25 s.
    Ping,
}

/// A message from the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatServerMessage {
    /// First message after connecting.
    Welcome {
        /// The caller; `null` when signed out (read-only).
        you: Option<ChatAuthor>,
        /// Whether the caller may send and ask now.
        #[serde(rename = "canPost")]
        can_post: bool,
        /// Whether the caller may moderate (teacher, administrator).
        #[serde(rename = "canModerate")]
        can_moderate: bool,
        /// Until when the caller is muted (RFC 3339); `null` when not muted.
        #[serde(rename = "mutedUntil")]
        muted_until: Option<String>,
        /// Lesson state.
        state: LectureState,
        /// Sockets connected to this lesson now.
        viewers: i32,
        /// The pinned message.
        pinned: Option<ChatMessage>,
        /// The last 50 messages, oldest first.
        history: Vec<ChatMessage>,
        /// Questions this caller may see, most votes first.
        questions: Vec<ChatQuestion>,
    },
    /// Confirms the caller's `send` or `ask`.
    Ack {
        /// The client's id.
        #[serde(rename = "clientId")]
        client_id: String,
        /// The stored id.
        id: Uuid,
    },
    /// A new chat message.
    Message {
        /// The message.
        message: ChatMessage,
    },
    /// A message was deleted by a moderator.
    Deleted {
        /// Message id.
        #[serde(rename = "messageId")]
        message_id: Uuid,
    },
    /// The pinned message changed.
    Pinned {
        /// The pinned message; `null` when unpinned.
        message: Option<ChatMessage>,
    },
    /// A question is new or changed (status, votes) for this receiver.
    Question {
        /// The question as this receiver sees it.
        question: ChatQuestion,
    },
    /// A question is no longer visible to this receiver.
    QuestionRemoved {
        /// Question id.
        #[serde(rename = "questionId")]
        question_id: Uuid,
    },
    /// The caller was muted or unmuted.
    Muted {
        /// Until when (RFC 3339); `null` when unmuted.
        until: Option<String>,
    },
    /// The number of viewers changed (at most one of these every 5 s).
    Viewers {
        /// Sockets connected to this lesson now.
        count: i32,
    },
    /// The lesson's state changed.
    State {
        /// The new state.
        state: LectureState,
    },
    /// The caller's last message was refused.
    Error {
        /// Why.
        code: ChatErrorCode,
        /// The client's id of the refused message, if it had one.
        #[serde(rename = "clientId")]
        client_id: Option<String>,
        /// For `rate_limited`: when to try again.
        #[serde(rename = "retryAfterMs")]
        retry_after_ms: Option<i64>,
    },
    /// Answer to `ping`.
    Pong,
}
