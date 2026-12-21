//! Articles: list and editor. The catalog module owns them.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use catalog::app::{AdminArticleRow, ArticleDraft, ArticlePatch};
use catalog::domain::{ArticleBlock, ArticleStatus, ArticleTag};
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath};
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use uuid::Uuid;

use super::http::{AdminState, PROBLEM};

/// An article in the admin list.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminArticle {
    /// Id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Tag.
    pub tag: ArticleTag,
    /// Author's name as printed.
    pub author_name: String,
    /// Status.
    pub status: ArticleStatus,
    /// Views; `null` (not counted in Phase 1).
    pub views: Option<i64>,
    /// Publication time (RFC 3339), if set.
    pub published_at: Option<String>,
}

impl From<AdminArticleRow> for AdminArticle {
    fn from(a: AdminArticleRow) -> Self {
        Self {
            id: a.id,
            slug: a.slug,
            title: a.title,
            tag: a.tag,
            author_name: a.author_name,
            status: a.status,
            views: None,
            published_at: a.published_at.map(rfc3339),
        }
    }
}

/// Every article (all statuses), newest first.
#[utoipa::path(
    get, path = "/api/v1/admin/articles", tag = "admin", operation_id = "admin_list_articles",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Articles", body = Vec<AdminArticle>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn list_articles(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<Vec<AdminArticle>>> {
    let rows = state.ports.catalog.admin_articles().await?;
    Ok(Json(rows.into_iter().map(AdminArticle::from).collect()))
}

/// An article with its content (article editor).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminArticleDetail {
    /// The article, as in the list.
    pub article: AdminArticle,
    /// Short text on cards.
    pub excerpt: String,
    /// Blocks in order.
    pub blocks: Vec<ArticleBlock>,
    /// Reading time in minutes, computed from the text.
    pub read_minutes: i32,
}

async fn detail(state: &AdminState, id: Uuid) -> ApiResult<AdminArticleDetail> {
    let row = state
        .ports
        .catalog
        .admin_article(id)
        .await?
        .ok_or_else(|| ApiError::not_found(crate::texts::article_not_found()))?;
    Ok(AdminArticleDetail {
        article: row.article.into(),
        excerpt: row.excerpt,
        blocks: row.blocks,
        read_minutes: row.read_minutes,
    })
}

/// One article with its content (any status).
#[utoipa::path(
    get, path = "/api/v1/admin/articles/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Article id")),
    responses(
        (status = 200, description = "The article", body = AdminArticleDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such article", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn article_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminArticleDetail>> {
    detail(&state, id).await.map(Json)
}

/// Creates a draft article.
#[utoipa::path(
    post, path = "/api/v1/admin/articles", tag = "admin",
    security(("bearer" = [])),
    request_body = ArticleDraft,
    responses(
        (status = 201, description = "Created", body = AdminArticleDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Another article has this slug", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn create_article(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiJson(body): ApiJson<ArticleDraft>,
) -> ApiResult<(StatusCode, Json<AdminArticleDetail>)> {
    let mut change = state.db.change(admin.id).await?;
    let editor = &state.ports.article_editor;
    let id = editor.create_article(change.conn(), &body).await?;
    change
        .commit("article.create", format!("article:{id}"), json!({}))
        .await?;
    Ok((StatusCode::CREATED, Json(detail(&state, id).await?)))
}

/// Changes an article: content, publish now, schedule, or back to draft.
#[utoipa::path(
    patch, path = "/api/v1/admin/articles/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Article id")),
    request_body = ArticlePatch,
    responses(
        (status = 200, description = "Changed", body = AdminArticleDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such article", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The slug is taken or fixed", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field, no text to publish, or a time that is not in the future", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn update_article(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<ArticlePatch>,
) -> ApiResult<Json<AdminArticleDetail>> {
    let mut change = state.db.change(admin.id).await?;
    let editor = &state.ports.article_editor;
    editor.update_article(change.conn(), id, &body).await?;
    change
        .commit(
            "article.update",
            format!("article:{id}"),
            json!({ "fields": body.changed(), "status": body.status }),
        )
        .await?;
    detail(&state, id).await.map(Json)
}
