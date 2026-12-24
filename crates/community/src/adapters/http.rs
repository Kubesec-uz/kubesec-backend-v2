//! Forum threads, comments and events.

use std::collections::HashMap;
use std::sync::Arc;

use accounts::app::AccountsQueries;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use catalog::app::CatalogQueries;
use platform::auth::{AuthUser, MaybeUser};
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::pagination::{Page, PageQuery};
use platform::time_fmt::{parse_rfc3339, rfc3339};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::db::{PgCommunity, Posted};
use crate::domain::{
    BODY_LEN, COMMENT_LEN, EventKind, TAG_LEN, TITLE_LEN, Target, clean_text, normalize_tag,
};
use crate::texts;

/// State of the community routes.
#[derive(Clone)]
pub struct CommunityState {
    pub(crate) db: PgCommunity,
    pub(crate) accounts: Arc<dyn AccountsQueries>,
    pub(crate) catalog: Arc<dyn CatalogQueries>,
}

impl std::fmt::Debug for CommunityState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CommunityState").finish_non_exhaustive()
    }
}

impl CommunityState {
    /// State over storage, author names (accounts) and comment targets (catalog).
    pub fn new(
        db: PgCommunity,
        accounts: Arc<dyn AccountsQueries>,
        catalog: Arc<dyn CatalogQueries>,
    ) -> Self {
        Self {
            db,
            accounts,
            catalog,
        }
    }

    async fn names(
        &self,
        ids: impl Iterator<Item = Uuid>,
    ) -> anyhow::Result<HashMap<Uuid, String>> {
        let mut ids: Vec<Uuid> = ids.collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        Ok(self
            .accounts
            .profiles(&ids)
            .await?
            .into_iter()
            .map(|p| (p.id, p.display_name))
            .collect())
    }
}

/// The community routes (OpenAPI-annotated).
pub fn router() -> OpenApiRouter<CommunityState> {
    OpenApiRouter::new()
        .routes(routes!(list_threads, create_thread))
        .routes(routes!(get_thread))
        .routes(routes!(list_comments, create_comment))
        .routes(routes!(list_events))
}

const PROBLEM: &str = "application/problem+json";
/// Most events in one answer.
const EVENTS_MAX: i64 = 50;

/// A thread in a list.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThreadCard {
    /// Id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Tag without `#`.
    pub tag: String,
    /// Author's display name; `null` if the profile is gone.
    pub author_name: Option<String>,
    /// Visible replies.
    pub replies: i64,
    /// Creation time (RFC 3339).
    pub created_at: String,
}

/// A thread with its text. Replies are its comments (`GET /comments?target=thread:{id}`).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThreadDetail {
    /// Id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Tag without `#`.
    pub tag: String,
    /// Text (plain text; the frontend must not render it as HTML).
    pub body: String,
    /// Author's display name; `null` if the profile is gone.
    pub author_name: Option<String>,
    /// Visible replies.
    pub replies: i64,
    /// Creation time (RFC 3339).
    pub created_at: String,
    /// Hidden by a moderator. Only its author still gets a hidden thread, and nobody can reply.
    pub hidden: bool,
}

/// Thread list filters.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ThreadQuery {
    /// Only this tag (`#` optional).
    pub tag: Option<String>,
    /// Cursor from the previous page.
    pub cursor: Option<String>,
    /// Page size, 1–100 (default 20).
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

/// Forum threads, newest first.
#[utoipa::path(
    get, path = "/api/v1/threads", tag = "community",
    params(ThreadQuery),
    responses(
        (status = 200, description = "A page of threads", body = Page<ThreadCard>),
        (status = 422, description = "Invalid tag, cursor or limit", body = Problem, content_type = PROBLEM),
    )
)]
async fn list_threads(
    State(state): State<CommunityState>,
    ApiQuery(query): ApiQuery<ThreadQuery>,
) -> ApiResult<Json<Page<ThreadCard>>> {
    let page = PageQuery {
        cursor: query.cursor,
        limit: query.limit,
    };
    let tag = match query.tag.as_deref() {
        None => None,
        Some(raw) => Some(
            normalize_tag(raw).ok_or_else(|| ApiError::field("tag", "format", tag_invalid()))?,
        ),
    };
    let limit = page.limit()?;
    let rows = state
        .db
        .threads(tag.as_deref(), page.after_id()?, page.fetch_limit()?)
        .await?;
    let rows = Page::from_rows(rows, limit, |r| vec![r.id.to_string()]);
    let names = state.names(rows.items.iter().map(|r| r.author_id)).await?;
    Ok(Json(rows.map(|r| ThreadCard {
        author_name: names.get(&r.author_id).cloned(),
        id: r.id,
        title: r.title,
        tag: r.tag,
        replies: r.replies,
        created_at: rfc3339(r.created_at),
    })))
}

/// A new thread.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewThread {
    /// Title, 5–200 characters.
    pub title: String,
    /// Text, 1–10 000 characters.
    pub body: String,
    /// Tag, `#` optional: 2–30 of `a-z`, `0-9`, `-`.
    pub tag: String,
}

/// Starts a thread. At most 5 per user and hour.
#[utoipa::path(
    post, path = "/api/v1/threads", tag = "community",
    security(("bearer" = [])),
    request_body = NewThread,
    responses(
        (status = 201, description = "Created", body = ThreadDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid title, text or tag", body = Problem, content_type = PROBLEM),
        (status = 429, description = "Too many threads", body = Problem, content_type = PROBLEM),
    )
)]
async fn create_thread(
    State(state): State<CommunityState>,
    user: AuthUser,
    ApiJson(body): ApiJson<NewThread>,
) -> ApiResult<(StatusCode, Json<ThreadDetail>)> {
    let title = clean_text(&body.title, &TITLE_LEN)
        .ok_or_else(|| ApiError::field("title", "length", length(&TITLE_LEN)))?;
    let text = clean_text(&body.body, &BODY_LEN)
        .ok_or_else(|| ApiError::field("body", "length", length(&BODY_LEN)))?;
    let tag =
        normalize_tag(&body.tag).ok_or_else(|| ApiError::field("tag", "format", tag_invalid()))?;
    let row = match state.db.create_thread(user.id, &title, &text, &tag).await? {
        Posted::Stored(row) => row,
        Posted::RateLimited => return Err(ApiError::TooManyRequests),
    };
    let names = state.names(std::iter::once(user.id)).await?;
    Ok((
        StatusCode::CREATED,
        Json(ThreadDetail {
            author_name: names.get(&user.id).cloned(),
            id: row.id,
            title: row.title,
            tag: row.tag,
            body: row.body,
            replies: row.replies,
            created_at: rfc3339(row.created_at),
            hidden: row.hidden,
        }),
    ))
}

/// One thread. Its author also gets it after a moderator hid it (`hidden`).
#[utoipa::path(
    get, path = "/api/v1/threads/{id}", tag = "community",
    security((), ("bearer" = [])),
    params(("id" = Uuid, Path, description = "Thread id")),
    responses(
        (status = 200, description = "The thread", body = ThreadDetail),
        (status = 401, description = "Invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such thread, or hidden and not the caller's", body = Problem, content_type = PROBLEM),
    )
)]
async fn get_thread(
    State(state): State<CommunityState>,
    MaybeUser(viewer): MaybeUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<ThreadDetail>> {
    let row = state
        .db
        .thread(id, viewer.map(|v| v.id))
        .await?
        .ok_or_else(|| ApiError::not_found(texts::thread_not_found()))?;
    let names = state.names(std::iter::once(row.author_id)).await?;
    Ok(Json(ThreadDetail {
        author_name: names.get(&row.author_id).cloned(),
        id: row.id,
        title: row.title,
        tag: row.tag,
        body: row.body,
        replies: row.replies,
        created_at: rfc3339(row.created_at),
        hidden: row.hidden,
    }))
}

/// A comment.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    /// Id.
    pub id: Uuid,
    /// Author's display name; `null` if the profile is gone.
    pub author_name: Option<String>,
    /// Text (plain text).
    pub text: String,
    /// Creation time (RFC 3339).
    pub created_at: String,
    /// Hidden by a moderator: only its author still gets it, so the page can say so.
    pub hidden: bool,
}

/// Comment list query.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CommentQuery {
    /// `article:{slug}`, `doc:{group}/{slug}`, `thread:{id}` or `lesson:{id}`.
    pub target: String,
    /// Cursor from the previous page.
    pub cursor: Option<String>,
    /// Page size, 1–100 (default 20).
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

/// The field message for a tag that [`normalize_tag`] refuses.
fn tag_invalid() -> platform::text::Msg {
    texts::tag_invalid(*TAG_LEN.start(), *TAG_LEN.end())
}

/// The field message for a text outside `range` characters.
fn length(range: &std::ops::RangeInclusive<usize>) -> platform::text::Msg {
    platform::texts::length_between(*range.start(), *range.end())
}

fn parse_target(raw: &str) -> Result<Target, ApiError> {
    Target::parse(raw).ok_or_else(|| ApiError::field("target", "format", texts::target_format()))
}

/// Comments on an article, docs page, thread or lesson, oldest first. An unknown target has none.
/// Comments a moderator hid are left out, except the caller's own (`hidden`).
#[utoipa::path(
    get, path = "/api/v1/comments", tag = "community",
    security((), ("bearer" = [])),
    params(CommentQuery),
    responses(
        (status = 200, description = "A page of comments", body = Page<Comment>),
        (status = 400, description = "Missing target", body = Problem, content_type = PROBLEM),
        (status = 401, description = "Invalid token", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid target, cursor or limit", body = Problem, content_type = PROBLEM),
    )
)]
async fn list_comments(
    State(state): State<CommunityState>,
    MaybeUser(viewer): MaybeUser,
    ApiQuery(query): ApiQuery<CommentQuery>,
) -> ApiResult<Json<Page<Comment>>> {
    let target = parse_target(&query.target)?;
    let page = PageQuery {
        cursor: query.cursor,
        limit: query.limit,
    };
    let limit = page.limit()?;
    let rows = state
        .db
        .comments(
            &target,
            page.after_id()?,
            page.fetch_limit()?,
            viewer.map(|v| v.id),
        )
        .await?;
    let rows = Page::from_rows(rows, limit, |r| vec![r.id.to_string()]);
    let names = state.names(rows.items.iter().map(|r| r.author_id)).await?;
    Ok(Json(rows.map(|r| Comment {
        author_name: names.get(&r.author_id).cloned(),
        id: r.id,
        text: r.text,
        created_at: rfc3339(r.created_at),
        hidden: r.hidden,
    })))
}

/// A new comment.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewComment {
    /// `article:{slug}`, `doc:{group}/{slug}`, `thread:{id}` or `lesson:{id}`.
    pub target: String,
    /// Text, 1–5 000 characters.
    pub text: String,
}

/// Comments on a published article, a published docs page, a visible thread or a lesson of a
/// published course. At most 30 per user and hour. A reply to someone else's thread notifies its
/// author.
#[utoipa::path(
    post, path = "/api/v1/comments", tag = "community",
    security(("bearer" = [])),
    request_body = NewComment,
    responses(
        (status = 201, description = "Created", body = Comment),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such article, page, thread or lesson", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid target or text", body = Problem, content_type = PROBLEM),
        (status = 429, description = "Too many comments", body = Problem, content_type = PROBLEM),
    )
)]
async fn create_comment(
    State(state): State<CommunityState>,
    user: AuthUser,
    ApiJson(body): ApiJson<NewComment>,
) -> ApiResult<(StatusCode, Json<Comment>)> {
    let target = parse_target(&body.target)?;
    let text = clean_text(&body.text, &COMMENT_LEN)
        .ok_or_else(|| ApiError::field("text", "length", length(&COMMENT_LEN)))?;
    let thread_author = match &target {
        Target::Article(slug) => {
            if !state.catalog.article_visible(slug).await? {
                return Err(ApiError::not_found(texts::article_not_found()));
            }
            None
        }
        Target::Doc { group, slug } => {
            if !state.catalog.doc_visible(group, slug).await? {
                return Err(ApiError::not_found(texts::docs_page_not_found()));
            }
            None
        }
        Target::DocPage(id) => {
            let key = id.hyphenated().to_string();
            if !state.catalog.doc_key_visible(&key).await? {
                return Err(ApiError::not_found(texts::docs_page_not_found()));
            }
            None
        }
        Target::Lesson(id) => {
            if !state.catalog.lesson_visible(*id).await? {
                return Err(ApiError::not_found(texts::lesson_not_found()));
            }
            None
        }
        Target::Thread(id) => Some(
            state
                .db
                .thread_author(*id)
                .await?
                .ok_or_else(|| ApiError::not_found(texts::thread_not_found()))?,
        ),
    };
    let row = match state
        .db
        .create_comment(user.id, &target, thread_author, &text)
        .await?
    {
        Posted::Stored(row) => row,
        Posted::RateLimited => return Err(ApiError::TooManyRequests),
    };
    let names = state.names(std::iter::once(user.id)).await?;
    Ok((
        StatusCode::CREATED,
        Json(Comment {
            author_name: names.get(&user.id).cloned(),
            id: row.id,
            text: row.text,
            created_at: rfc3339(row.created_at),
            hidden: row.hidden,
        }),
    ))
}

/// A community event.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CommunityEvent {
    /// Id.
    pub id: Uuid,
    /// Kind.
    pub kind: EventKind,
    /// Title.
    pub title: String,
    /// Description.
    pub description: String,
    /// Start time (RFC 3339).
    pub starts_at: String,
    /// Place.
    pub place: String,
}

/// Event list query.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EventQuery {
    /// Earliest start time (RFC 3339); default now.
    pub from: Option<String>,
}

/// Upcoming events, soonest first (at most 50).
#[utoipa::path(
    get, path = "/api/v1/events", tag = "community",
    params(EventQuery),
    responses(
        (status = 200, description = "Events", body = Vec<CommunityEvent>),
        (status = 422, description = "Invalid time", body = Problem, content_type = PROBLEM),
    )
)]
async fn list_events(
    State(state): State<CommunityState>,
    ApiQuery(query): ApiQuery<EventQuery>,
) -> ApiResult<Json<Vec<CommunityEvent>>> {
    let from = match query.from.as_deref() {
        None => OffsetDateTime::now_utc(),
        Some(raw) => parse_rfc3339(raw).ok_or_else(|| {
            ApiError::field("from", "format", platform::texts::rfc3339_expected())
        })?,
    };
    let rows = state.db.events(from, EVENTS_MAX).await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| CommunityEvent {
                id: r.id,
                kind: r.kind,
                title: r.title,
                description: r.description,
                starts_at: rfc3339(r.starts_at),
                place: r.place,
            })
            .collect(),
    ))
}
