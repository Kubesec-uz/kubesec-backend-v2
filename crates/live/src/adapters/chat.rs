//! Chat of a live lesson: history, the socket ticket, the socket, and moderation (step 12
//! contract). The messages on the socket are in [`crate::chat`].

// Step 12 contract: the handlers are stubs that do not read their inputs yet.
#![allow(dead_code)]

use axum::Json;
use axum::http::StatusCode;
use platform::auth::{AuthUser, MaybeUser};
use platform::error::{ApiError, ApiResult, Problem};
use platform::pagination::PageQuery;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::http::LiveState;
use crate::chat::{
    ChatClientMessage, ChatMessage, ChatQuestion, ChatServerMessage, QuestionStatus,
};

const PROBLEM: &str = "application/problem+json";

/// The chat routes.
pub fn router() -> OpenApiRouter<LiveState> {
    OpenApiRouter::new()
        .routes(routes!(history))
        .routes(routes!(questions))
        .routes(routes!(ticket))
        .routes(routes!(socket))
        .routes(routes!(delete_message))
        .routes(routes!(pin, unpin))
        .routes(routes!(mute, unmute))
        .routes(routes!(question_status))
}

fn not_built<T>() -> ApiResult<T> {
    Err(ApiError::NotImplemented("live chat".to_owned()))
}

/// One page of chat history.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChatPage {
    /// Messages, newest first.
    pub items: Vec<ChatMessage>,
    /// Cursor of the next (older) page; `null` at the end.
    pub next_cursor: Option<String>,
}

/// The chat of a lesson, during and after it (same access rule as watching).
#[utoipa::path(
    get, path = "/api/v1/live/{id}/chat", tag = "live", operation_id = "list_live_chat",
    security((), ("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id"), PageQuery),
    responses(
        (status = 200, description = "One page", body = ChatPage),
        (status = 401, description = "Invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "The access rule does not let the caller in", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
    )
)]
async fn history(_user: MaybeUser) -> ApiResult<Json<ChatPage>> {
    not_built()
}

/// The questions the caller may see: approved and answered ones, plus the caller's own; teachers
/// and administrators see all. Most votes first.
#[utoipa::path(
    get, path = "/api/v1/live/{id}/questions", tag = "live", operation_id = "list_live_questions",
    security((), ("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "Questions", body = Vec<ChatQuestion>),
        (status = 401, description = "Invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "The access rule does not let the caller in", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
    )
)]
async fn questions(_user: MaybeUser) -> ApiResult<Json<Vec<ChatQuestion>>> {
    not_built()
}

/// A ticket for the chat socket.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChatTicket {
    /// The socket address with the ticket, `wss://…/api/v1/live/{id}/chat/ws?ticket=…`.
    pub url: String,
    /// When the ticket expires unused (RFC 3339; 60 s).
    pub expires_at: String,
}

/// A single-use ticket for the chat socket. Signed-out callers get a read-only ticket for `public`
/// lessons.
#[utoipa::path(
    post, path = "/api/v1/live/{id}/chat/ticket", tag = "live", operation_id = "create_live_chat_ticket",
    security((), ("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "The ticket", body = ChatTicket),
        (status = 401, description = "Invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "The access rule does not let the caller in", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The chat is off, or the lesson was cancelled", body = Problem, content_type = PROBLEM),
    )
)]
async fn ticket(_user: MaybeUser) -> ApiResult<Json<ChatTicket>> {
    not_built()
}

/// The socket's query.
#[derive(Debug, Clone, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SocketQuery {
    /// The ticket from `POST /api/v1/live/{id}/chat/ticket`.
    pub ticket: String,
}

/// The chat socket (WebSocket upgrade). The browser sends `ChatClientMessage` frames and receives
/// `ChatServerMessage` frames (JSON text). Close codes are in the description of
/// `ChatServerMessage`'s module (`crates/live/src/chat.rs`).
#[utoipa::path(
    get, path = "/api/v1/live/{id}/chat/ws", tag = "live", operation_id = "open_live_chat_socket",
    params(("id" = Uuid, Path, description = "Live lesson id"), SocketQuery),
    request_body(content = ChatClientMessage, description = "Frames from the browser"),
    responses(
        (status = 101, description = "Switching protocols; frames from the server", body = ChatServerMessage),
        (status = 400, description = "Not a WebSocket request", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Origin not allowed", body = Problem, content_type = PROBLEM),
    )
)]
async fn socket() -> ApiResult<StatusCode> {
    not_built()
}

/// Deletes a chat message (its teacher, administrators). Everyone gets `deleted`.
#[utoipa::path(
    delete, path = "/api/v1/live/{id}/chat/messages/{message_id}", tag = "live",
    operation_id = "delete_live_chat_message",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Live lesson id"),
        ("message_id" = Uuid, Path, description = "Message id"),
    ),
    responses(
        (status = 204, description = "Deleted (or was)"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a moderator of this lesson", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson or message", body = Problem, content_type = PROBLEM),
    )
)]
async fn delete_message(_user: AuthUser) -> ApiResult<StatusCode> {
    not_built()
}

/// Which message to pin.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PinRequest {
    /// Message id (a message of this lesson).
    pub message_id: Uuid,
}

/// Pins a message (moderators). Everyone gets `pinned`.
#[utoipa::path(
    put, path = "/api/v1/live/{id}/chat/pin", tag = "live", operation_id = "pin_live_chat_message",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    request_body = PinRequest,
    responses(
        (status = 204, description = "Pinned"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a moderator of this lesson", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson or message", body = Problem, content_type = PROBLEM),
    )
)]
async fn pin(_user: AuthUser) -> ApiResult<StatusCode> {
    not_built()
}

/// Unpins (moderators).
#[utoipa::path(
    delete, path = "/api/v1/live/{id}/chat/pin", tag = "live", operation_id = "unpin_live_chat_message",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 204, description = "Unpinned (or nothing was pinned)"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a moderator of this lesson", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
    )
)]
async fn unpin(_user: AuthUser) -> ApiResult<StatusCode> {
    not_built()
}

/// How long to mute.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MuteRequest {
    /// Minutes, 1–1440; absent or `null` for the rest of the lesson.
    #[serde(default)]
    #[schema(minimum = 1, maximum = 1440)]
    pub minutes: Option<i32>,
}

/// A muted user.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChatMute {
    /// User id.
    pub user_id: Uuid,
    /// Until when (RFC 3339); `null` for the rest of the lesson.
    pub until: Option<String>,
}

/// Mutes a user in this lesson's chat and questions (moderators; not the teacher). Audited.
#[utoipa::path(
    put, path = "/api/v1/live/{id}/chat/mutes/{user_id}", tag = "live", operation_id = "mute_live_chat_user",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Live lesson id"),
        ("user_id" = Uuid, Path, description = "User to mute"),
    ),
    request_body = MuteRequest,
    responses(
        (status = 200, description = "Muted", body = ChatMute),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a moderator of this lesson", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The teacher or a moderator cannot be muted", body = Problem, content_type = PROBLEM),
    )
)]
async fn mute(_user: AuthUser) -> ApiResult<Json<ChatMute>> {
    not_built()
}

/// Unmutes a user (moderators).
#[utoipa::path(
    delete, path = "/api/v1/live/{id}/chat/mutes/{user_id}", tag = "live", operation_id = "unmute_live_chat_user",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Live lesson id"),
        ("user_id" = Uuid, Path, description = "User to unmute"),
    ),
    responses(
        (status = 204, description = "Unmuted (or was not muted)"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a moderator of this lesson", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
    )
)]
async fn unmute(_user: AuthUser) -> ApiResult<StatusCode> {
    not_built()
}

/// A question's new status.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QuestionStatusChange {
    /// `approved`, `answered` or `hidden` (not `pending`).
    pub status: QuestionStatus,
}

/// Approves, answers or hides a question (moderators). Receivers get `question` or
/// `questionRemoved`.
#[utoipa::path(
    put, path = "/api/v1/live/{id}/questions/{question_id}/status", tag = "live",
    operation_id = "set_live_question_status",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Live lesson id"),
        ("question_id" = Uuid, Path, description = "Question id"),
    ),
    request_body = QuestionStatusChange,
    responses(
        (status = 200, description = "Changed", body = ChatQuestion),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a moderator of this lesson", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson or question", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`pending` is not a target", body = Problem, content_type = PROBLEM),
    )
)]
async fn question_status(_user: AuthUser) -> ApiResult<Json<ChatQuestion>> {
    not_built()
}
