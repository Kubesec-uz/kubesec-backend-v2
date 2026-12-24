//! Editable pages (step 20): storage of revisions and images, the public routes, and the cache
//! of the public answer (D-227 to D-229).

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use platform::error::{ApiError, ApiResult, InvalidField, Problem};
use platform::http::ApiPath;
use platform::i18n::{Locale, RequestLocale};
use platform::objects::ObjectStore;
use platform::time_fmt::rfc3339;
use platform::vocab::decode;
use sha2::{Digest as _, Sha256};
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::app::pages::{
    ImageBytes, Media, PageContent, PageDetail, PageEditor, PageLocaleState, PageLocaleSummary,
    PageLocales, PageRevision, PageSummary, PublicPage, RevisionInfo, StoredImage,
};
use crate::pages::{
    IMAGE_MAX_BYTES, IMAGE_MAX_SIDE, ImageKind, PageBlock, clean_page, media_url, with_media_urls,
};
use crate::texts;

/// How long a cached public answer lives when nothing drops it: the safety net of D-229.
const CACHE_SECONDS: u64 = 60;
/// Prefix of the images' keys in object storage.
const MEDIA_PREFIX: &str = "media/";
const PROBLEM: &str = "application/problem+json";

/// Pages and their images: PostgreSQL, the Redis cache of the public answers and object storage.
/// It is the state of the public routes ([`pages_router`]) and the admin module's [`PageEditor`].
#[derive(Clone)]
pub struct Pages {
    pool: PgPool,
    redis: redis::aio::ConnectionManager,
    redis_prefix: String,
    store: Option<Arc<dyn ObjectStore>>,
}

impl std::fmt::Debug for Pages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pages")
            .field("storage", &self.store.is_some())
            .finish_non_exhaustive()
    }
}

struct RevisionRow {
    id: Uuid,
    state: String,
    number: Option<i32>,
    title: String,
    description: String,
    blocks: serde_json::Value,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
    published_at: Option<OffsetDateTime>,
    published_by: Option<Uuid>,
}

fn stored_blocks(blocks: serde_json::Value) -> anyhow::Result<Vec<PageBlock>> {
    Ok(with_media_urls(serde_json::from_value(blocks)?))
}

impl RevisionRow {
    fn into_revision(self) -> anyhow::Result<PageRevision> {
        Ok(PageRevision {
            id: self.id,
            state: decode(&self.state)?,
            number: self.number,
            title: self.title,
            description: self.description,
            blocks: stored_blocks(self.blocks)?,
            created_at: rfc3339(self.created_at),
            updated_at: rfc3339(self.updated_at),
            published_at: self.published_at.map(rfc3339),
            published_by: self.published_by,
        })
    }
}

fn page_not_found() -> ApiError {
    ApiError::not_found(texts::page_not_found())
}

fn no_draft() -> ApiError {
    ApiError::Conflict(texts::page_no_draft()).with_code("no-draft")
}

fn storage_off() -> ApiError {
    ApiError::Unavailable(texts::storage_off()).with_code("storage-off")
}

/// True for a slug a page can have (the check of `catalog.pages.slug`): what may go into a
/// cache key.
fn is_page_slug(slug: &str) -> bool {
    let mut bytes = slug.bytes();
    (2..=41).contains(&slug.len())
        && bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Locks the page's row for the transaction, so that two changes of one page run one after the
/// other; 404 when there is no such page.
async fn lock_page(conn: &mut PgConnection, slug: &str) -> ApiResult<()> {
    sqlx::query!(
        "SELECT slug FROM catalog.pages WHERE slug = $1 FOR UPDATE",
        slug
    )
    .fetch_optional(conn)
    .await?
    .map(|_| ())
    .ok_or_else(page_not_found)
}

/// Writes the draft of (slug, locale): a new row, or the texts of the one there is.
async fn write_draft(
    conn: &mut PgConnection,
    (slug, locale): (&str, Locale),
    (title, description): (&str, &str),
    blocks: serde_json::Value,
    by: Uuid,
) -> ApiResult<PageRevision> {
    let row = sqlx::query_as!(
        RevisionRow,
        "INSERT INTO catalog.page_revisions
           (id, slug, locale, state, title, description, blocks, created_by)
         VALUES ($1, $2, $3, 'draft', $4, $5, $6, $7)
         ON CONFLICT (slug, locale) WHERE state = 'draft' DO UPDATE SET
           title = EXCLUDED.title,
           description = EXCLUDED.description,
           blocks = EXCLUDED.blocks,
           created_by = EXCLUDED.created_by,
           updated_at = now()
         RETURNING id, state, number, title, description, blocks, created_at, updated_at,
                   published_at, published_by",
        Uuid::now_v7(),
        slug,
        locale.as_str(),
        title,
        description,
        blocks,
        by
    )
    .fetch_one(conn)
    .await?;
    Ok(row.into_revision()?)
}

impl Pages {
    /// Pages over the shared pool and Redis connection. `store` is the object storage of the
    /// images; without it uploads answer 503 and the rest works.
    pub fn new(
        pool: PgPool,
        redis: redis::aio::ConnectionManager,
        redis_prefix: impl Into<String>,
        store: Option<Arc<dyn ObjectStore>>,
    ) -> Self {
        Self {
            pool,
            redis,
            redis_prefix: redis_prefix.into(),
            store,
        }
    }

    fn cache_key(&self, slug: &str, locale: Locale) -> String {
        format!("{}:pages:{slug}:{locale}", self.redis_prefix)
    }

    /// The cached answer of the public route. A Redis that does not answer is no cache, not an
    /// error: the page is then read from the database.
    async fn cached(&self, key: &str) -> Option<String> {
        let mut redis = self.redis.clone();
        match redis::cmd("GET").arg(key).query_async(&mut redis).await {
            Ok(body) => body,
            Err(error) => {
                tracing::warn!(%error, "pages: the cache does not answer");
                None
            }
        }
    }

    async fn cache(&self, key: &str, body: &str) {
        let mut redis = self.redis.clone();
        let set: redis::RedisResult<()> = redis::cmd("SET")
            .arg(key)
            .arg(body)
            .arg("EX")
            .arg(CACHE_SECONDS)
            .query_async(&mut redis)
            .await;
        if let Err(error) = set {
            tracing::warn!(%error, "pages: the answer was not cached");
        }
    }

    /// The page as a reader asking for `locale` gets it: in that language when it is published
    /// there, else the Uzbek one.
    async fn published(&self, slug: &str, locale: Locale) -> anyhow::Result<Option<PublicPage>> {
        let row = sqlx::query!(
            "SELECT locale, title, description, blocks, published_at
             FROM catalog.page_revisions
             WHERE slug = $1 AND state = 'published' AND locale IN ($2, 'uz')
             ORDER BY (locale = $2) DESC
             LIMIT 1",
            slug,
            locale.as_str()
        )
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let found: Locale = decode(&row.locale)?;
        Ok(Some(PublicPage {
            slug: slug.to_owned(),
            locale: found,
            locale_fallback: found != locale,
            title: row.title,
            description: row.description,
            blocks: stored_blocks(row.blocks)?,
            published_at: row.published_at.map(rfc3339).unwrap_or_default(),
        }))
    }

    /// Refuses a page that names an image nobody uploaded.
    async fn check_media(conn: &mut PgConnection, media: &[(String, Uuid)]) -> ApiResult<()> {
        if media.is_empty() {
            return Ok(());
        }
        let ids: Vec<Uuid> = media.iter().map(|(_, id)| *id).collect();
        let known = sqlx::query_scalar!("SELECT id FROM catalog.media WHERE id = ANY($1)", &ids)
            .fetch_all(conn)
            .await?;
        let missing: Vec<InvalidField> = media
            .iter()
            .filter(|(_, id)| !known.contains(id))
            .map(|(at, _)| InvalidField::new(at, "media", texts::page_media_not_found()))
            .collect();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(ApiError::Validation(missing))
        }
    }
}

#[async_trait::async_trait]
impl PageEditor for Pages {
    async fn pages(&self) -> anyhow::Result<Vec<PageSummary>> {
        let rows = sqlx::query!(
            r#"
            SELECT p.slug, r.locale AS "locale?", r.state AS "state?", r.number, r.published_at
            FROM catalog.pages p
            LEFT JOIN catalog.page_revisions r
              ON r.slug = p.slug AND r.state IN ('draft', 'published')
            ORDER BY p.slug
            "#
        )
        .fetch_all(&self.pool)
        .await?;
        let mut pages: Vec<PageSummary> = Vec::new();
        for row in rows {
            if pages.last().is_none_or(|page| page.slug != row.slug) {
                pages.push(PageSummary {
                    slug: row.slug,
                    locales: PageLocales {
                        uz: PageLocaleSummary::MISSING,
                        ru: PageLocaleSummary::MISSING,
                        en: PageLocaleSummary::MISSING,
                    },
                });
            }
            let (Some(locale), Some(state), Some(page)) = (row.locale, row.state, pages.last_mut())
            else {
                continue;
            };
            let summary = match decode::<Locale>(&locale)? {
                Locale::Uz => &mut page.locales.uz,
                Locale::Ru => &mut page.locales.ru,
                Locale::En => &mut page.locales.en,
            };
            if state == "draft" {
                summary.has_draft = true;
                if summary.state == PageLocaleState::Missing {
                    summary.state = PageLocaleState::Draft;
                }
            } else {
                summary.state = PageLocaleState::Published;
                summary.published_number = row.number;
                summary.published_at = row.published_at.map(rfc3339);
            }
        }
        Ok(pages)
    }

    async fn page(&self, slug: &str, locale: Locale) -> ApiResult<PageDetail> {
        let known = sqlx::query_scalar!("SELECT slug FROM catalog.pages WHERE slug = $1", slug)
            .fetch_optional(&self.pool)
            .await?;
        if known.is_none() {
            return Err(page_not_found());
        }
        let rows = sqlx::query_as!(
            RevisionRow,
            "SELECT id, state, number, title, description, blocks, created_at, updated_at,
                    published_at, published_by
             FROM catalog.page_revisions
             WHERE slug = $1 AND locale = $2
             ORDER BY number DESC NULLS FIRST",
            slug,
            locale.as_str()
        )
        .fetch_all(&self.pool)
        .await?;
        let mut detail = PageDetail {
            slug: slug.to_owned(),
            locale,
            draft: None,
            published: None,
            revisions: Vec::new(),
        };
        for row in rows {
            if let (Some(number), Some(published_at)) = (row.number, row.published_at) {
                detail.revisions.push(RevisionInfo {
                    id: row.id,
                    number,
                    state: decode(&row.state)?,
                    published_at: rfc3339(published_at),
                    published_by: row.published_by,
                });
            }
            match row.state.as_str() {
                "draft" => detail.draft = Some(row.into_revision()?),
                "published" => detail.published = Some(row.into_revision()?),
                _ => {}
            }
        }
        Ok(detail)
    }

    async fn revision(&self, slug: &str, locale: Locale, id: Uuid) -> ApiResult<PageRevision> {
        let row = sqlx::query_as!(
            RevisionRow,
            "SELECT id, state, number, title, description, blocks, created_at, updated_at,
                    published_at, published_by
             FROM catalog.page_revisions
             WHERE id = $1 AND slug = $2 AND locale = $3",
            id,
            slug,
            locale.as_str()
        )
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::page_revision_not_found()))?;
        Ok(row.into_revision()?)
    }

    async fn save_draft(
        &self,
        conn: &mut PgConnection,
        slug: &str,
        locale: Locale,
        content: &PageContent,
        by: Uuid,
    ) -> ApiResult<PageRevision> {
        let page = clean_page(&content.title, &content.description, &content.blocks)
            .map_err(ApiError::Validation)?;
        lock_page(conn, slug).await?;
        Self::check_media(conn, &page.media).await?;
        write_draft(
            conn,
            (slug, locale),
            (&page.title, &page.description),
            serde_json::json!(page.blocks),
            by,
        )
        .await
    }

    async fn discard_draft(
        &self,
        conn: &mut PgConnection,
        slug: &str,
        locale: Locale,
    ) -> ApiResult<Uuid> {
        lock_page(conn, slug).await?;
        sqlx::query_scalar!(
            "DELETE FROM catalog.page_revisions
             WHERE slug = $1 AND locale = $2 AND state = 'draft'
             RETURNING id",
            slug,
            locale.as_str()
        )
        .fetch_optional(conn)
        .await?
        .ok_or_else(no_draft)
    }

    async fn publish(
        &self,
        conn: &mut PgConnection,
        slug: &str,
        locale: Locale,
        by: Uuid,
    ) -> ApiResult<PageRevision> {
        lock_page(conn, slug).await?;
        let draft = sqlx::query!(
            r#"
            SELECT id, blocks = '[]'::jsonb AS "empty!"
            FROM catalog.page_revisions
            WHERE slug = $1 AND locale = $2 AND state = 'draft'
            "#,
            slug,
            locale.as_str()
        )
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(no_draft)?;
        if draft.empty {
            return Err(ApiError::Unprocessable(texts::page_empty()));
        }
        // The old revision first: one published row per language at any moment.
        sqlx::query!(
            "UPDATE catalog.page_revisions SET state = 'superseded'
             WHERE slug = $1 AND locale = $2 AND state = 'published'",
            slug,
            locale.as_str()
        )
        .execute(&mut *conn)
        .await?;
        let row = sqlx::query_as!(
            RevisionRow,
            "UPDATE catalog.page_revisions SET
               state = 'published',
               number = (SELECT coalesce(max(number), 0) + 1 FROM catalog.page_revisions
                         WHERE slug = $2 AND locale = $3),
               published_by = $4,
               published_at = now(),
               updated_at = now()
             WHERE id = $1
             RETURNING id, state, number, title, description, blocks, created_at, updated_at,
                       published_at, published_by",
            draft.id,
            slug,
            locale.as_str(),
            by
        )
        .fetch_one(conn)
        .await?;
        Ok(row.into_revision()?)
    }

    async fn restore(
        &self,
        conn: &mut PgConnection,
        slug: &str,
        locale: Locale,
        id: Uuid,
        by: Uuid,
    ) -> ApiResult<(PageRevision, i32)> {
        lock_page(conn, slug).await?;
        let source = sqlx::query!(
            r#"
            SELECT number AS "number!", title, description, blocks
            FROM catalog.page_revisions
            WHERE id = $1 AND slug = $2 AND locale = $3 AND state <> 'draft'
            "#,
            id,
            slug,
            locale.as_str()
        )
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::page_revision_not_found()))?;
        let draft = write_draft(
            conn,
            (slug, locale),
            (&source.title, &source.description),
            source.blocks,
            by,
        )
        .await?;
        Ok((draft, source.number))
    }

    async fn forget_published(&self, slug: &str) {
        let keys: Vec<String> = Locale::ALL
            .iter()
            .map(|locale| self.cache_key(slug, *locale))
            .collect();
        let mut redis = self.redis.clone();
        let deleted: redis::RedisResult<i64> =
            redis::cmd("DEL").arg(&keys).query_async(&mut redis).await;
        if let Err(error) = deleted {
            // Readers then get the old page until the keys expire.
            tracing::error!(%error, slug, "pages: the cached answers were not dropped");
        }
    }

    async fn store_image(&self, declared: Option<&str>, bytes: Bytes) -> ApiResult<StoredImage> {
        let store = self.store.as_ref().ok_or_else(storage_off)?;
        if bytes.len() > IMAGE_MAX_BYTES {
            return Err(ApiError::PayloadTooLarge(texts::image_too_large(
                IMAGE_MAX_BYTES,
            )));
        }
        let wrong_type = || ApiError::UnsupportedMediaType(texts::image_type());
        let kind = ImageKind::sniff(&bytes).ok_or_else(wrong_type)?;
        let declared = declared
            .and_then(|value| value.split(';').next())
            .map(|value| value.trim().to_ascii_lowercase());
        if declared.as_deref() != Some(kind.as_str()) {
            return Err(wrong_type());
        }
        let side = |pixels: u32| {
            i32::try_from(pixels)
                .ok()
                .filter(|_| (1..=IMAGE_MAX_SIDE).contains(&pixels))
        };
        let (width, height) = kind
            .dimensions(&bytes)
            .and_then(|(width, height)| Some((side(width)?, side(height)?)))
            .ok_or_else(|| ApiError::Unprocessable(texts::image_dimensions(IMAGE_MAX_SIDE)))?;
        let id = Uuid::now_v7();
        let image = StoredImage {
            id,
            kind,
            size_bytes: i32::try_from(bytes.len()).map_err(anyhow::Error::from)?,
            width,
            height,
            object_key: format!("{MEDIA_PREFIX}{id}"),
            sha256: hex::encode(Sha256::digest(&bytes)),
        };
        store
            .put(&image.object_key, kind.as_str(), bytes)
            .await
            .map_err(storage_error)?;
        Ok(image)
    }

    async fn record_image(
        &self,
        conn: &mut PgConnection,
        image: &StoredImage,
        by: Uuid,
    ) -> ApiResult<Media> {
        sqlx::query!(
            "INSERT INTO catalog.media
               (id, content_type, size_bytes, width, height, object_key, sha256, created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            image.id,
            image.kind.as_str(),
            image.size_bytes,
            image.width,
            image.height,
            image.object_key,
            image.sha256,
            by
        )
        .execute(conn)
        .await?;
        Ok(Media {
            id: image.id,
            url: media_url(image.id),
            content_type: image.kind,
            size_bytes: image.size_bytes,
            width: image.width,
            height: image.height,
        })
    }

    async fn drop_image(&self, image: &StoredImage) {
        let Some(store) = &self.store else {
            return;
        };
        if let Err(error) = store.delete(&image.object_key).await {
            tracing::warn!(%error, key = %image.object_key, "pages: an unused image stays in storage");
        }
    }

    async fn image_exists(&self, id: Uuid) -> anyhow::Result<bool> {
        Ok(
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM catalog.media WHERE id = $1)")
                .bind(id)
                .fetch_one(&self.pool)
                .await?,
        )
    }
}

fn storage_error(error: platform::objects::ObjectError) -> ApiError {
    tracing::error!(error = %format!("{:#}", anyhow::Error::from(error)), "object storage failed");
    ApiError::Unavailable(texts::storage_unavailable()).with_code("storage-unavailable")
}

/// The public routes of pages and their images (OpenAPI-annotated).
pub fn pages_router() -> OpenApiRouter<Pages> {
    OpenApiRouter::new()
        .routes(routes!(get_page))
        .routes(routes!(get_media))
}

/// A page such as `about`, as readers get it.
///
/// The texts come in the request's language (`Accept-Language`) when the page is published in
/// it, else in Uzbek with `localeFallback: true`. The answer is cached for up to a minute;
/// publishing drops the cache.
#[utoipa::path(
    get, path = "/api/v1/pages/{slug}", tag = "catalog",
    params(("slug" = String, Path, description = "Page slug, such as `about`")),
    responses(
        (status = 200, description = "The page", body = PublicPage),
        (status = 404, description = "No such page, or nothing of it is published", body = Problem, content_type = PROBLEM),
    )
)]
async fn get_page(
    State(pages): State<Pages>,
    RequestLocale(locale): RequestLocale,
    ApiPath(slug): ApiPath<String>,
) -> ApiResult<Response> {
    if !is_page_slug(&slug) {
        return Err(page_not_found());
    }
    let key = pages.cache_key(&slug, locale);
    let body = match pages.cached(&key).await {
        Some(body) => body,
        None => {
            let page = pages
                .published(&slug, locale)
                .await?
                .ok_or_else(page_not_found)?;
            let body = serde_json::to_string(&page).map_err(anyhow::Error::from)?;
            pages.cache(&key, &body).await;
            body
        }
    };
    let json = HeaderValue::from_static("application/json");
    Ok(([(header::CONTENT_TYPE, json)], body).into_response())
}

/// An uploaded image.
///
/// The bytes as they were uploaded, with the type the server found in the file. An id never
/// changes its content, so the answer may be cached for good.
#[utoipa::path(
    get, path = "/api/v1/media/{id}", tag = "catalog",
    params(("id" = Uuid, Path, description = "Image id")),
    responses(
        (status = 200, description = "The image (`image/png`, `image/jpeg` or `image/webp`)", body = ImageBytes, content_type = "image/*"),
        (status = 404, description = "No such image", body = Problem, content_type = PROBLEM),
        (status = 503, description = "No object storage (`storage-off`), or it does not answer", body = Problem, content_type = PROBLEM),
    )
)]
async fn get_media(State(pages): State<Pages>, ApiPath(id): ApiPath<Uuid>) -> ApiResult<Response> {
    let not_found = || ApiError::not_found(texts::media_not_found());
    let row = sqlx::query!(
        "SELECT content_type, object_key FROM catalog.media WHERE id = $1",
        id
    )
    .fetch_optional(&pages.pool)
    .await?
    .ok_or_else(not_found)?;
    let store = pages.store.as_ref().ok_or_else(storage_off)?;
    let object = store
        .get(&row.object_key)
        .await
        .map_err(storage_error)?
        .ok_or_else(not_found)?;
    let kind: ImageKind = decode(&row.content_type)?;
    let headers = [
        (header::CONTENT_TYPE, kind.as_str()),
        (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        // The bytes are an administrator's upload: a browser that opens the address itself
        // gets an image and nothing that could run.
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        ),
    ];
    Ok((headers, object.bytes).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_page_slugs_reach_the_cache() {
        for slug in ["about", "terms-2", "ab"] {
            assert!(is_page_slug(slug), "{slug}");
        }
        let long = "a".repeat(42);
        for slug in ["", "a", "About", "1about", "a:b", "a b", "a*", "oʻz", &long] {
            assert!(!is_page_slug(slug), "{slug}");
        }
    }
}
