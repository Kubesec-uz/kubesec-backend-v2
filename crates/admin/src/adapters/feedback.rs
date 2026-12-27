//! Messages of the web app's feedback button (step 22, D-294): read, mark done, open again,
//! delete. The feedback module keeps them. Administrators only: a text or a screenshot can show
//! somebody's personal data. The audit log names a message by its id, never by what it says.

use ::feedback::app::{FeedbackFilter, FeedbackMessage, ScreenshotInfo};
use ::feedback::domain::{FeedbackSender, FeedbackStatus};
use accounts::app::ProfileSummary;
use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use catalog::app::pages::ImageBytes;
use catalog::pages::ImageKind;
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::pagination::{Page, PageQuery};
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::http::{AdminState, PROBLEM};
use crate::texts;

/// Longest search text.
const SEARCH_MAX: usize = 100;

pub(super) fn router() -> OpenApiRouter<AdminState> {
    OpenApiRouter::new()
        .routes(routes!(list_feedback))
        .routes(routes!(
            feedback_detail,
            set_feedback_status,
            delete_feedback
        ))
        .routes(routes!(feedback_screenshot))
}

/// Who sent a message.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminFeedbackUser {
    /// Keycloak user id.
    pub id: Uuid,
    /// Display name; `null` when the account has no profile any more.
    pub display_name: Option<String>,
    /// E-mail.
    pub email: Option<String>,
}

/// The facts of an attached screenshot; the picture is at `/admin/feedback/{id}/screenshot`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminFeedbackScreenshot {
    /// Media type, decided from the file itself.
    pub content_type: ImageKind,
    /// Size in bytes.
    pub size_bytes: i32,
    /// Width in pixels.
    pub width: i32,
    /// Height in pixels.
    pub height: i32,
    /// Whether there is a picture to load: `false` when sending it was cut off.
    pub available: bool,
}

impl From<ScreenshotInfo> for AdminFeedbackScreenshot {
    fn from(image: ScreenshotInfo) -> Self {
        Self {
            content_type: image.kind,
            size_bytes: image.size_bytes,
            width: image.width,
            height: image.height,
            available: image.stored,
        }
    }
}

/// A message from the feedback button.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminFeedback {
    /// Id.
    pub id: Uuid,
    /// What the person wrote: plain text, to be shown as text.
    pub text: String,
    /// Path of the page it is about, without query string and fragment. `…` stands for a code
    /// that was left out.
    pub page: String,
    /// Who sent it; `null`: a visitor who was not signed in.
    pub user: Option<AdminFeedbackUser>,
    /// The screenshot, if one was attached.
    pub screenshot: Option<AdminFeedbackScreenshot>,
    /// Open or done.
    pub status: FeedbackStatus,
    /// When it was sent (RFC 3339).
    pub created_at: String,
    /// When it was marked done (RFC 3339).
    pub done_at: Option<String>,
    /// The administrator who marked it done; `null` when open or when the account is unknown.
    pub done_by: Option<String>,
}

/// The messages with the names of their senders and of who marked them done.
async fn named(
    state: &AdminState,
    messages: Vec<FeedbackMessage>,
) -> anyhow::Result<Vec<AdminFeedback>> {
    let mut ids: Vec<Uuid> = messages
        .iter()
        .flat_map(|m| [m.user_id, m.done.map(|(_, by)| by)])
        .flatten()
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let profiles = if ids.is_empty() {
        Vec::new()
    } else {
        state.ports.profiles.profiles(&ids).await?
    };
    let profile = |id: Uuid| -> Option<&ProfileSummary> { profiles.iter().find(|p| p.id == id) };
    Ok(messages
        .into_iter()
        .map(|m| AdminFeedback {
            user: m.user_id.map(|id| AdminFeedbackUser {
                id,
                display_name: profile(id).map(|p| p.display_name.clone()),
                email: profile(id).and_then(|p| p.email.clone()),
            }),
            screenshot: m.screenshot.map(Into::into),
            status: match m.done {
                Some(_) => FeedbackStatus::Done,
                None => FeedbackStatus::Open,
            },
            created_at: rfc3339(m.created_at),
            done_at: m.done.map(|(at, _)| rfc3339(at)),
            done_by: m
                .done
                .and_then(|(_, by)| profile(by))
                .map(|p| p.display_name.clone()),
            id: m.id,
            text: m.text,
            page: m.page,
        })
        .collect())
}

async fn one(state: &AdminState, id: Uuid) -> ApiResult<AdminFeedback> {
    let message = state.feedback()?.message(id).await?;
    let found = named(state, message.into_iter().collect()).await?;
    found.into_iter().next().ok_or_else(not_found)
}

fn not_found() -> ApiError {
    ApiError::not_found(texts::feedback_not_found())
}

fn target(id: Uuid) -> String {
    format!("feedback:{id}")
}

/// Filters of the list.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FeedbackQuery {
    /// Only open messages, or only done ones.
    pub status: Option<FeedbackStatus>,
    /// Only messages from accounts, or only from visitors who were not signed in.
    #[param(inline)]
    pub sender: Option<FeedbackSender>,
    /// Text in the message or in the page's path (at most 100 characters).
    pub q: Option<String>,
}

/// Messages of the feedback button, newest first.
#[utoipa::path(
    get, path = "/api/v1/admin/feedback", tag = "admin",
    security(("bearer" = [])),
    params(FeedbackQuery, PageQuery),
    responses(
        (status = 200, description = "A page of messages", body = Page<AdminFeedback>),
        (status = 400, description = "Unknown filter value", body = Problem, content_type = PROBLEM),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid cursor, or too long a search text", body = Problem, content_type = PROBLEM),
    )
)]
async fn list_feedback(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiQuery(query): ApiQuery<FeedbackQuery>,
    ApiQuery(page): ApiQuery<PageQuery>,
) -> ApiResult<Json<Page<AdminFeedback>>> {
    let limit = page.limit()?;
    let q = platform::input::optional_text("q", query.q.as_deref().unwrap_or(""), SEARCH_MAX)?;
    let filter = FeedbackFilter {
        status: query.status,
        sender: query.sender,
        q: Some(q.replace('\0', "")).filter(|q| !q.is_empty()),
    };
    let rows = state
        .feedback()?
        .messages(&filter, page.after_id()?, page.fetch_limit()?)
        .await?;
    let page = Page::from_rows(rows, limit, |m| vec![m.id.to_string()]);
    Ok(Json(Page {
        items: named(&state, page.items).await?,
        next_cursor: page.next_cursor,
    }))
}

/// One message.
#[utoipa::path(
    get, path = "/api/v1/admin/feedback/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Message id")),
    responses(
        (status = 200, description = "The message", body = AdminFeedback),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such message", body = Problem, content_type = PROBLEM),
    )
)]
async fn feedback_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminFeedback>> {
    one(&state, id).await.map(Json)
}

/// Body of `PATCH /admin/feedback/{id}`.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetFeedbackStatus {
    /// `done`, or `open` to open it again.
    pub status: FeedbackStatus,
}

/// Marks a message done, or opens it again.
#[utoipa::path(
    patch, path = "/api/v1/admin/feedback/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Message id")),
    request_body = SetFeedbackStatus,
    responses(
        (status = 200, description = "The message", body = AdminFeedback),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such message", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Unknown status", body = Problem, content_type = PROBLEM),
    )
)]
async fn set_feedback_status(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<SetFeedbackStatus>,
) -> ApiResult<Json<AdminFeedback>> {
    let mut change = state.db.change(admin.id).await?;
    let found = state
        .feedback()?
        .set_status(change.conn(), id, body.status, admin.id)
        .await?;
    if !found {
        return Err(not_found());
    }
    let action = match body.status {
        FeedbackStatus::Done => "feedback.done",
        FeedbackStatus::Open => "feedback.reopen",
    };
    change.commit(action, target(id), json!({})).await?;
    one(&state, id).await.map(Json)
}

/// Deletes a message with its screenshot.
///
/// When the storage does not delete the screenshot, nothing is deleted: the message stays and can
/// be deleted again.
#[utoipa::path(
    delete, path = "/api/v1/admin/feedback/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Message id")),
    responses(
        (status = 204, description = "Deleted, the screenshot too"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such message", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The storage did not delete the screenshot (`screenshot-not-deleted`); the message is still there", body = Problem, content_type = PROBLEM),
    )
)]
async fn delete_feedback(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let mut change = state.db.change(admin.id).await?;
    if !state.feedback()?.delete(change.conn(), id).await? {
        return Err(not_found());
    }
    change
        .commit("feedback.delete", target(id), json!({}))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The screenshot of a message. It has no other address.
#[utoipa::path(
    get, path = "/api/v1/admin/feedback/{id}/screenshot", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Message id")),
    responses(
        (status = 200, description = "The image (`image/png`, `image/jpeg` or `image/webp`)", body = ImageBytes, content_type = "image/*"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such message, or it has no image", body = Problem, content_type = PROBLEM),
        (status = 503, description = "No object storage (`storage-off`), or it does not answer (`storage-unavailable`)", body = Problem, content_type = PROBLEM),
    )
)]
async fn feedback_screenshot(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Response> {
    let (kind, bytes) = state
        .feedback()?
        .screenshot(id)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::feedback_without_screenshot()))?;
    let headers = [
        (header::CONTENT_TYPE, kind.as_str()),
        // Personal data: no cache keeps it, and a deleted one is gone.
        (header::CACHE_CONTROL, "private, no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        ),
    ];
    Ok((headers, bytes).into_response())
}
