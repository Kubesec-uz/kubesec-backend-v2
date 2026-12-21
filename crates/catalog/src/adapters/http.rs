//! Public catalog endpoints: courses, learning paths, docs and articles.

use axum::Json;
use axum::extract::State;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiPath, ApiQuery};
use platform::i18n::{Locale, RequestLocale};
use platform::pagination::{Page, PageQuery, bad_cursor};
use platform::time_fmt::{parse_rfc3339, rfc3339};
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::db::{CardRow, CourseFilter, PgCatalog};
use crate::app::{Author, ModuleOutline};
use crate::domain::{
    ArticleBlock, ArticleTag, CourseStats, CourseTag, Cover, DocBlock, LessonFacts, PathKind,
    neighbours,
};
use crate::texts;

/// Longest search text.
const SEARCH_MAX: usize = 100;

/// State of the catalog routes.
#[derive(Debug, Clone)]
pub struct CatalogState {
    pub(crate) db: PgCatalog,
}

impl CatalogState {
    /// State over the given storage.
    pub fn new(db: PgCatalog) -> Self {
        Self { db }
    }
}

/// The catalog routes (OpenAPI-annotated).
pub fn router() -> OpenApiRouter<CatalogState> {
    OpenApiRouter::new()
        .routes(routes!(list_courses))
        .routes(routes!(get_course))
        .routes(routes!(list_paths))
        .routes(routes!(list_docs))
        .routes(routes!(get_doc))
        .routes(routes!(list_articles))
        .routes(routes!(get_article))
}

/// Course card of the catalog and home page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CourseCard {
    /// Course id.
    pub id: Uuid,
    /// URL slug.
    pub slug: String,
    /// Course code (`POD-210`).
    pub code: String,
    /// Title.
    pub title: String,
    /// Level 1–3.
    #[schema(minimum = 1, maximum = 3)]
    pub level: u8,
    /// Badge key.
    pub tag: CourseTag,
    /// Cover token.
    pub cover: Cover,
    /// Short card text.
    pub description: String,
    /// Plan needed to open the course.
    pub plan: Plan,
    /// First author; `null` when none is set.
    pub author: Option<String>,
    /// Length of all videos together.
    pub video_seconds: i64,
    /// Language of `title`, `description` and `author` (D-211): the request's (`Accept-Language`)
    /// when the course has a reviewed translation into it, else `uz`.
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
}

impl From<CardRow> for CourseCard {
    fn from(r: CardRow) -> Self {
        Self {
            id: r.id,
            slug: r.slug,
            code: r.code,
            title: r.title,
            level: r.level,
            tag: r.tag,
            cover: r.cover,
            description: r.blurb,
            plan: r.plan,
            author: r.author,
            video_seconds: r.video_seconds,
            locale: r.text.locale,
            locale_fallback: r.text.fallback,
        }
    }
}

/// Query of `GET /courses`.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CourseQuery {
    /// Level 1–3.
    #[param(minimum = 1, maximum = 3)]
    pub level: Option<u8>,
    /// Badge key.
    #[param(value_type = Option<CourseTag>)]
    pub tag: Option<CourseTag>,
    /// Plan needed.
    #[param(value_type = Option<Plan>)]
    pub plan: Option<Plan>,
    /// Career track facet.
    pub track: Option<String>,
    /// Certification facet.
    pub cert: Option<String>,
    /// Text search in the title (Uzbek, or the reviewed translation the reader gets) and the code
    /// (1–100 characters).
    pub q: Option<String>,
    /// Only featured courses (home page "top" tab), in featured order.
    pub featured: Option<bool>,
    /// Cursor from the previous page.
    pub cursor: Option<String>,
    /// Page size, 1–100 (default 20).
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

/// Published courses: featured first, then in creation order.
///
/// Texts come in the request's language (`Accept-Language`) when the course has a reviewed
/// translation into it, else in Uzbek; `locale` says which.
#[utoipa::path(
    get, path = "/api/v1/courses", tag = "catalog",
    params(CourseQuery),
    responses(
        (status = 200, description = "A page of courses", body = Page<CourseCard>),
        (status = 400, description = "Malformed query", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid filter or cursor", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn list_courses(
    State(state): State<CatalogState>,
    RequestLocale(locale): RequestLocale,
    ApiQuery(query): ApiQuery<CourseQuery>,
) -> ApiResult<Json<Page<CourseCard>>> {
    let page = PageQuery {
        cursor: query.cursor.clone(),
        limit: query.limit,
    };
    let limit = page.limit()?;
    if let Some(level) = query.level
        && !crate::domain::LEVELS.contains(&level)
    {
        return Err(ApiError::field("level", "range", texts::level_range()));
    }
    let q = query.q.as_deref().map(str::trim).filter(|q| !q.is_empty());
    if q.is_some_and(|q| q.chars().count() > SEARCH_MAX) {
        return Err(ApiError::field(
            "q",
            "length",
            platform::texts::at_most_chars(SEARCH_MAX),
        ));
    }
    let after = match page.cursor_parts()? {
        None => None,
        Some(parts) => match parts.as_slice() {
            [rank, id] => Some((
                rank.parse::<i32>().map_err(|_| bad_cursor())?,
                Uuid::parse_str(id).map_err(|_| bad_cursor())?,
            )),
            _ => return Err(bad_cursor()),
        },
    };
    let filter = CourseFilter {
        level: query.level.map(i16::from),
        tag: query.tag,
        plan: query.plan,
        track: query.track,
        cert: query.cert,
        q: q.map(str::to_owned),
        featured: query.featured.unwrap_or(false),
        after,
        fetch: page.fetch_limit()?,
        locale,
    };
    let rows = state.db.list_cards(&filter).await?;
    let page = Page::from_rows(rows, limit, |r| vec![r.rank.to_string(), r.id.to_string()]);
    Ok(Json(page.map(CourseCard::from)))
}

/// Course page.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CourseDetail {
    /// Course id.
    pub id: Uuid,
    /// URL slug.
    pub slug: String,
    /// Course code.
    pub code: String,
    /// Title.
    pub title: String,
    /// Level 1–3.
    #[schema(minimum = 1, maximum = 3)]
    pub level: u8,
    /// Badge key.
    pub tag: CourseTag,
    /// Cover token.
    pub cover: Cover,
    /// Plan needed.
    pub plan: Plan,
    /// Topic chips.
    pub topics: Vec<String>,
    /// Lead paragraph.
    pub summary: String,
    /// "About the course" text.
    pub description: String,
    /// Authors.
    pub authors: Vec<Author>,
    /// What the learner will be able to do.
    pub outcomes: Vec<String>,
    /// Modules and lessons.
    pub modules: Vec<ModuleOutline>,
    /// Counts for the "includes" tiles.
    pub stats: CourseStats,
    /// Whether finishing the course earns a certificate.
    pub has_certificate: bool,
    /// Language of the course's own texts (D-211); each module and lesson says its own.
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
}

/// A published course with its outline.
///
/// Texts come in the request's language (`Accept-Language`) where a reviewed translation exists,
/// else in Uzbek; `locale` says which, for the course and for each module and lesson.
#[utoipa::path(
    get, path = "/api/v1/courses/{slug}", tag = "catalog",
    params(("slug" = String, Path, description = "Course slug")),
    responses(
        (status = 200, description = "The course", body = CourseDetail),
        (status = 404, description = "No published course with this slug", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn get_course(
    State(state): State<CatalogState>,
    RequestLocale(locale): RequestLocale,
    ApiPath(slug): ApiPath<String>,
) -> ApiResult<Json<CourseDetail>> {
    let page = state
        .db
        .course_page(&slug, locale)
        .await?
        .filter(|p| p.outline.is_published())
        .ok_or_else(|| ApiError::not_found(texts::course_not_found()))?;
    let facts: Vec<LessonFacts> = page
        .outline
        .lessons()
        .map(|(_, l)| LessonFacts {
            kind: l.kind,
            duration_seconds: l.duration_seconds,
        })
        .collect();
    let stats = CourseStats::count(page.outline.modules.len(), &facts);
    let authors: Vec<Author> = serde_json::from_value(page.authors).map_err(anyhow::Error::from)?;
    let o = page.outline;
    Ok(Json(CourseDetail {
        id: o.id,
        slug: o.slug,
        code: o.code,
        title: o.title,
        level: o.level,
        tag: page.tag,
        cover: o.cover,
        plan: o.plan,
        topics: page.topics,
        summary: page.summary,
        description: page.description,
        authors,
        outcomes: page.outcomes,
        modules: o.modules,
        stats,
        has_certificate: o.has_certificate,
        locale: o.text.locale,
        locale_fallback: o.text.fallback,
    }))
}

/// Learning path card (home page career / paths / cert tabs).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PathCard {
    /// Path id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Kind (home page tab).
    pub kind: PathKind,
    /// Title.
    pub title: String,
    /// Level 1–3.
    #[schema(minimum = 1, maximum = 3)]
    pub level: u8,
    /// Card text.
    pub description: String,
    /// First published course of the path, which the card opens.
    pub course_slug: Option<String>,
}

/// Query of `GET /paths`.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PathQuery {
    /// Only paths of this kind.
    #[param(value_type = Option<PathKind>)]
    pub kind: Option<PathKind>,
}

/// Published learning paths in display order.
#[utoipa::path(
    get, path = "/api/v1/paths", tag = "catalog",
    params(PathQuery),
    responses(
        (status = 200, description = "Paths", body = Vec<PathCard>),
        (status = 400, description = "Unknown kind", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn list_paths(
    State(state): State<CatalogState>,
    ApiQuery(query): ApiQuery<PathQuery>,
) -> ApiResult<Json<Vec<PathCard>>> {
    let rows = state.db.paths(query.kind).await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| PathCard {
                id: r.id,
                slug: r.slug,
                kind: r.kind,
                title: r.title,
                level: r.level,
                description: r.description,
                course_slug: r.course_slug,
            })
            .collect(),
    ))
}

/// A docs page in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct DocItem {
    /// Page slug.
    pub slug: String,
    /// Sidebar label.
    pub label: String,
}

/// A docs sidebar group.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DocGroup {
    /// Group slug.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Pages in order.
    pub items: Vec<DocItem>,
}

/// Link to a neighbouring docs page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct DocLink {
    /// Group slug.
    pub group: String,
    /// Page slug.
    pub slug: String,
    /// Label.
    pub label: String,
}

/// A docs page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DocPage {
    /// Group slug.
    pub group: String,
    /// Page slug.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Lead paragraph.
    pub lead: String,
    /// Content.
    pub blocks: Vec<DocBlock>,
    /// Previous page in reading order.
    pub prev: Option<DocLink>,
    /// Next page in reading order.
    pub next: Option<DocLink>,
}

/// The docs sidebar: published pages by group.
#[utoipa::path(
    get, path = "/api/v1/docs", tag = "catalog",
    responses((status = 200, description = "Docs groups", body = Vec<DocGroup>))
)]
async fn list_docs(State(state): State<CatalogState>) -> ApiResult<Json<Vec<DocGroup>>> {
    let rows = state.db.docs_index().await?;
    let mut groups: Vec<DocGroup> = Vec::new();
    for row in rows {
        let item = DocItem {
            slug: row.slug,
            label: row.label,
        };
        match groups.last_mut() {
            Some(group) if group.slug == row.group_slug => group.items.push(item),
            _ => groups.push(DocGroup {
                slug: row.group_slug,
                title: row.group_title,
                items: vec![item],
            }),
        }
    }
    Ok(Json(groups))
}

/// A published docs page with its neighbours.
#[utoipa::path(
    get, path = "/api/v1/docs/{group}/{slug}", tag = "catalog",
    params(
        ("group" = String, Path, description = "Group slug"),
        ("slug" = String, Path, description = "Page slug"),
    ),
    responses(
        (status = 200, description = "The page", body = DocPage),
        (status = 404, description = "No such published page", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn get_doc(
    State(state): State<CatalogState>,
    ApiPath((group, slug)): ApiPath<(String, String)>,
) -> ApiResult<Json<DocPage>> {
    let page = state
        .db
        .doc_page(&group, &slug)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::docs_page_not_found()))?;
    let index: Vec<DocLink> = state
        .db
        .docs_index()
        .await?
        .into_iter()
        .map(|r| DocLink {
            group: r.group_slug,
            slug: r.slug,
            label: r.label,
        })
        .collect();
    let (prev, next) = index
        .iter()
        .position(|l| l.group == group && l.slug == slug)
        .map_or((None, None), |i| neighbours(&index, i));
    Ok(Json(DocPage {
        group,
        slug,
        title: page.title,
        lead: page.lead,
        blocks: page.blocks,
        prev,
        next,
    }))
}

/// Article card of the blog list.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArticleCard {
    /// Slug.
    pub slug: String,
    /// Topic.
    pub tag: ArticleTag,
    /// Title.
    pub title: String,
    /// Excerpt.
    pub excerpt: String,
    /// Byline.
    pub author_name: String,
    /// Publication time (RFC 3339).
    pub published_at: String,
}

/// An article.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Article {
    /// Slug.
    pub slug: String,
    /// Topic.
    pub tag: ArticleTag,
    /// Title.
    pub title: String,
    /// Excerpt.
    pub excerpt: String,
    /// Byline.
    pub author_name: String,
    /// Publication time (RFC 3339).
    pub published_at: String,
    /// Reading time in minutes.
    pub read_minutes: i32,
    /// Content.
    pub blocks: Vec<ArticleBlock>,
}

/// Query of `GET /articles`.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ArticleQuery {
    /// Only articles with this topic.
    #[param(value_type = Option<ArticleTag>)]
    pub tag: Option<ArticleTag>,
    /// Cursor from the previous page.
    pub cursor: Option<String>,
    /// Page size, 1–100 (default 20).
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

/// Published articles, newest first.
#[utoipa::path(
    get, path = "/api/v1/articles", tag = "catalog",
    params(ArticleQuery),
    responses(
        (status = 200, description = "A page of articles", body = Page<ArticleCard>),
        (status = 400, description = "Malformed query", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid cursor", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn list_articles(
    State(state): State<CatalogState>,
    ApiQuery(query): ApiQuery<ArticleQuery>,
) -> ApiResult<Json<Page<ArticleCard>>> {
    let page = PageQuery {
        cursor: query.cursor,
        limit: query.limit,
    };
    let limit = page.limit()?;
    let after = match page.cursor_parts()? {
        None => None,
        Some(parts) => match parts.as_slice() {
            [at, id] => Some((
                parse_rfc3339(at).ok_or_else(bad_cursor)?,
                Uuid::parse_str(id).map_err(|_| bad_cursor())?,
            )),
            _ => return Err(bad_cursor()),
        },
    };
    let rows = state
        .db
        .article_cards(query.tag, after, page.fetch_limit()?)
        .await?;
    let page = Page::from_rows(rows, limit, |r| {
        vec![rfc3339(r.published_at), r.id.to_string()]
    });
    Ok(Json(page.map(|r| ArticleCard {
        slug: r.slug,
        tag: r.tag,
        title: r.title,
        excerpt: r.excerpt,
        author_name: r.author_name,
        published_at: rfc3339(r.published_at),
    })))
}

/// A published article.
#[utoipa::path(
    get, path = "/api/v1/articles/{slug}", tag = "catalog",
    params(("slug" = String, Path, description = "Article slug")),
    responses(
        (status = 200, description = "The article", body = Article),
        (status = 404, description = "No published article with this slug", body = Problem, content_type = "application/problem+json"),
    )
)]
async fn get_article(
    State(state): State<CatalogState>,
    ApiPath(slug): ApiPath<String>,
) -> ApiResult<Json<Article>> {
    let r = state
        .db
        .article(&slug)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::article_not_found()))?;
    Ok(Json(Article {
        slug: r.slug,
        tag: r.tag,
        title: r.title,
        excerpt: r.excerpt,
        author_name: r.author_name,
        published_at: rfc3339(r.published_at),
        read_minutes: r.read_minutes,
        blocks: r.blocks,
    }))
}
