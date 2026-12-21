//! Chat of a live lesson: history, the socket ticket, the socket, and moderation (step 12
//! contract). The messages on the socket are in [`crate::chat`].

use axum::Json;
use axum::extract::State;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::pagination::{Page, PageQuery};
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::http::{Caller, LiveState, Signed};
use super::hub::{BusEvent, Ticket, TicketUser};
use super::socket::mute_shown_until;
use crate::chat::{
    ChatClientMessage, ChatMessage, ChatQuestion, ChatServerMessage, QuestionStatus,
};
use crate::domain::LectureState;
use crate::texts;

/// Largest chat frame from the browser (a 500-character message fits many times).
const MAX_FRAME: usize = 16 * 1024;

const PROBLEM: &str = "application/problem+json";

/// Shortest and longest chat mute, in minutes (a day).
const MUTE_MINUTES_MIN: i32 = 1;
const MUTE_MINUTES_MAX: i32 = 1440;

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
async fn history(
    State(state): State<LiveState>,
    caller: Caller,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(page): ApiQuery<PageQuery>,
) -> ApiResult<Json<ChatPage>> {
    let lecture = state.lecture(id).await?;
    state.check_watch(&lecture, &caller).await?;
    let limit = page.limit()?;
    let rows = state
        .db
        .message_page(id, page.after_id()?, page.fetch_limit()?)
        .await?;
    let page = Page::from_rows(rows, limit, |m| vec![m.id.to_string()]);
    Ok(Json(ChatPage {
        items: page.items,
        next_cursor: page.next_cursor,
    }))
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
async fn questions(
    State(state): State<LiveState>,
    caller: Caller,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<Vec<ChatQuestion>>> {
    let lecture = state.lecture(id).await?;
    state.check_watch(&lecture, &caller).await?;
    let user = caller.user.as_ref().map(|u| u.id);
    let moderator = caller.admin || user == Some(lecture.teacher_id);
    Ok(Json(state.db.questions_for(id, user, moderator).await?))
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
async fn ticket(
    State(state): State<LiveState>,
    caller: Caller,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<ChatTicket>> {
    let lecture = state.lecture(id).await?;
    if lecture.state == LectureState::Cancelled {
        return Err(ApiError::Conflict(texts::lesson_cancelled()));
    }
    if !lecture.chat {
        return Err(ApiError::Conflict(texts::no_chat()));
    }
    state.check_watch(&lecture, &caller).await?;
    let user = match &caller.user {
        Some(user) => Some(TicketUser {
            id: user.id,
            name: state
                .names(vec![user.id])
                .await?
                .remove(&user.id)
                .or(user.name.clone())
                .unwrap_or_default(),
        }),
        None => None,
    };
    let ticket = Ticket {
        lecture: id,
        user,
        admin: caller.admin,
    };
    let (token, expires) = state.chat.issue(&ticket).await?;
    Ok(Json(ChatTicket {
        url: state.chat.socket_url(id, &token),
        expires_at: rfc3339(expires),
    }))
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
async fn socket(
    State(state): State<LiveState>,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(query): ApiQuery<SocketQuery>,
    headers: HeaderMap,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> ApiResult<Response> {
    let upgrade =
        upgrade.map_err(|e| ApiError::BadRequest(texts::socket_refused(e.to_string())))?;
    let origin = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok());
    if !state.chat.origin_allowed(origin) {
        return Err(ApiError::Forbidden);
    }
    Ok(upgrade
        .max_message_size(MAX_FRAME)
        .on_upgrade(move |socket| super::socket::run(socket, state, id, query.ticket)))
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
async fn delete_message(
    State(state): State<LiveState>,
    caller: Signed,
    ApiPath((id, message_id)): ApiPath<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    state.moderated(id, &caller).await?;
    let done = state
        .db
        .delete_message(id, message_id, caller.user.id)
        .await?;
    if done.deleted {
        state
            .chat
            .announce(BusEvent::Deleted {
                lecture: id,
                message_id,
            })
            .await;
    }
    if done.unpinned {
        state
            .chat
            .announce(BusEvent::Pinned {
                lecture: id,
                message: None,
            })
            .await;
    }
    Ok(StatusCode::NO_CONTENT)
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
async fn pin(
    State(state): State<LiveState>,
    caller: Signed,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<PinRequest>,
) -> ApiResult<StatusCode> {
    state.moderated(id, &caller).await?;
    let message = state.db.pin(id, body.message_id, caller.user.id).await?;
    state
        .chat
        .announce(BusEvent::Pinned {
            lecture: id,
            message: Some(message),
        })
        .await;
    Ok(StatusCode::NO_CONTENT)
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
async fn unpin(
    State(state): State<LiveState>,
    caller: Signed,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    state.moderated(id, &caller).await?;
    if state.db.unpin(id, caller.user.id).await? {
        state
            .chat
            .announce(BusEvent::Pinned {
                lecture: id,
                message: None,
            })
            .await;
    }
    Ok(StatusCode::NO_CONTENT)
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
async fn mute(
    State(state): State<LiveState>,
    caller: Signed,
    ApiPath((id, user_id)): ApiPath<(Uuid, Uuid)>,
    ApiJson(body): ApiJson<MuteRequest>,
) -> ApiResult<Json<ChatMute>> {
    let lecture = state.moderated(id, &caller).await?;
    if user_id == lecture.teacher_id || user_id == caller.user.id {
        return Err(ApiError::Conflict(texts::cannot_mute_moderator()));
    }
    if let Some(minutes) = body.minutes
        && !(MUTE_MINUTES_MIN..=MUTE_MINUTES_MAX).contains(&minutes)
    {
        return Err(ApiError::field(
            "minutes",
            "range",
            platform::texts::between(MUTE_MINUTES_MIN, MUTE_MINUTES_MAX),
        ));
    }
    // Whole seconds: the same value in the answer, the database and every socket.
    let until = body.minutes.map(|m| {
        let at = OffsetDateTime::now_utc() + time::Duration::minutes(i64::from(m));
        at.replace_nanosecond(0).unwrap_or(at)
    });
    state.db.mute(id, user_id, until, caller.user.id).await?;
    state
        .chat
        .announce(BusEvent::Muted {
            lecture: id,
            user: user_id,
            until: Some(mute_shown_until(&lecture, until)),
        })
        .await;
    Ok(Json(ChatMute {
        user_id,
        until: until.map(rfc3339),
    }))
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
async fn unmute(
    State(state): State<LiveState>,
    caller: Signed,
    ApiPath((id, user_id)): ApiPath<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    state.moderated(id, &caller).await?;
    if state.db.unmute(id, user_id, caller.user.id).await? {
        state
            .chat
            .announce(BusEvent::Muted {
                lecture: id,
                user: user_id,
                until: None,
            })
            .await;
    }
    Ok(StatusCode::NO_CONTENT)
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
async fn question_status(
    State(state): State<LiveState>,
    caller: Signed,
    ApiPath((id, question_id)): ApiPath<(Uuid, Uuid)>,
    ApiJson(body): ApiJson<QuestionStatusChange>,
) -> ApiResult<Json<ChatQuestion>> {
    state.moderated(id, &caller).await?;
    if body.status == QuestionStatus::Pending {
        return Err(ApiError::field(
            "status",
            "invalid",
            texts::question_not_back_to_pending(),
        ));
    }
    let (previous, question) = state
        .db
        .set_question_status(id, question_id, body.status, caller.user.id)
        .await?;
    state
        .chat
        .announce(BusEvent::Question {
            lecture: id,
            question: question.clone(),
            previous: Some(previous),
            voter: None,
        })
        .await;
    Ok(Json(question))
}
