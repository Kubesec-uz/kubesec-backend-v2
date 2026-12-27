//! Editable pages (step 20): the editor of `about` and of the pages that follow it, and the image
//! upload. The catalog module owns them; here are the administrator's routes and the audit trail.
//! Only an administrator edits pages: there is no route for moderators, teachers or content
//! editors.

use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode, header};
use catalog::app::pages::{ImageBytes, Media, PageContent, PageDetail, PageRevision, PageSummary};
use catalog::pages::IMAGE_MAX_BYTES;
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, BodyLimit};
use platform::i18n::Locale;
use serde::Deserialize;
use serde_json::json;
use utoipa::ToSchema;
use utoipa_axum::router::{OpenApiRouter, UtoipaMethodRouterExt as _};
use utoipa_axum::routes;
use uuid::Uuid;

use super::http::{AdminState, PROBLEM};
use super::uploads::UploadSlot;

/// The upload route takes bodies up to the largest image; every other route keeps the server's
/// limit (`platform::http::HttpSettings::body_limits`).
pub const MEDIA_BODY_LIMIT: BodyLimit = BodyLimit::post("/api/v1/admin/media", IMAGE_MAX_BYTES);

/// The page and media routes.
pub(super) fn router() -> OpenApiRouter<AdminState> {
    OpenApiRouter::new()
        .routes(routes!(list_pages))
        .routes(routes!(page_detail))
        .routes(routes!(save_page_draft, discard_page_draft))
        .routes(routes!(publish_page))
        .routes(routes!(page_revision))
        .routes(routes!(restore_page_revision))
        // One byte more than the largest image, so that a larger one reaches the handler's own
        // check and gets its message.
        .routes(routes!(upload_media).layer(DefaultBodyLimit::max(IMAGE_MAX_BYTES + 1)))
}

fn target(slug: &str, locale: Locale) -> String {
    format!("page:{slug}:{locale}")
}

/// Every page with its state in each language.
#[utoipa::path(
    get, path = "/api/v1/admin/pages", tag = "admin", operation_id = "admin_list_pages",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Pages; a language nothing is written in is `missing`", body = Vec<PageSummary>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn list_pages(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<Vec<PageSummary>>> {
    Ok(Json(state.pages()?.pages().await?))
}

/// A page in one language: its draft, what is published, and the history.
#[utoipa::path(
    get, path = "/api/v1/admin/pages/{slug}/{locale}", tag = "admin",
    security(("bearer" = [])),
    params(
        ("slug" = String, Path, description = "Page slug"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    responses(
        (status = 200, description = "The page", body = PageDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such page", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn page_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath((slug, locale)): ApiPath<(String, Locale)>,
) -> ApiResult<Json<PageDetail>> {
    Ok(Json(state.pages()?.page(&slug, locale).await?))
}

/// Saves the draft of a page in one language, replacing the draft there was. Readers see
/// nothing of it until it is published.
#[utoipa::path(
    put, path = "/api/v1/admin/pages/{slug}/{locale}/draft", tag = "admin",
    security(("bearer" = [])),
    params(
        ("slug" = String, Path, description = "Page slug"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    request_body = PageContent,
    responses(
        (status = 200, description = "The draft", body = PageRevision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such page", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid content: an unknown field or block type, an unsafe link, a missing `alt`, an image that was not uploaded, a text of the wrong length. `errors[].field` is the JSON pointer of the value", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn save_page_draft(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath((slug, locale)): ApiPath<(String, Locale)>,
    ApiJson(body): ApiJson<PageContent>,
) -> ApiResult<Json<PageRevision>> {
    let pages = state.pages()?;
    let mut change = state.db.change(admin.id).await?;
    let draft = pages
        .save_draft(change.conn(), &slug, locale, &body, admin.id)
        .await?;
    change
        .commit(
            "page.draft_save",
            target(&slug, locale),
            json!({ "revision": draft.id, "number": draft.number }),
        )
        .await?;
    Ok(Json(draft))
}

/// Throws the draft away. What is published stays.
#[utoipa::path(
    delete, path = "/api/v1/admin/pages/{slug}/{locale}/draft", tag = "admin",
    security(("bearer" = [])),
    params(
        ("slug" = String, Path, description = "Page slug"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    responses(
        (status = 204, description = "Discarded"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such page", body = Problem, content_type = PROBLEM),
        (status = 409, description = "There is no draft (`no-draft`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn discard_page_draft(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath((slug, locale)): ApiPath<(String, Locale)>,
) -> ApiResult<StatusCode> {
    let pages = state.pages()?;
    let mut change = state.db.change(admin.id).await?;
    let draft = pages.discard_draft(change.conn(), &slug, locale).await?;
    change
        .commit(
            "page.draft_discard",
            target(&slug, locale),
            json!({ "revision": draft, "number": null }),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The body of a request that takes no fields.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NoFields {}

/// Publishes the draft: it gets the next revision number and readers get it at once; the
/// revision that was published stays in the history.
#[utoipa::path(
    post, path = "/api/v1/admin/pages/{slug}/{locale}/publish", tag = "admin",
    security(("bearer" = [])),
    params(
        ("slug" = String, Path, description = "Page slug"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    request_body = NoFields,
    responses(
        (status = 200, description = "The published revision", body = PageRevision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such page", body = Problem, content_type = PROBLEM),
        (status = 409, description = "There is no draft (`no-draft`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The draft has no blocks", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn publish_page(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath((slug, locale)): ApiPath<(String, Locale)>,
    ApiJson(NoFields {}): ApiJson<NoFields>,
) -> ApiResult<Json<PageRevision>> {
    let pages = state.pages()?;
    let mut change = state.db.change(admin.id).await?;
    let published = pages
        .publish(change.conn(), &slug, locale, admin.id)
        .await?;
    change
        .commit(
            "page.publish",
            target(&slug, locale),
            json!({ "revision": published.id, "number": published.number }),
        )
        .await?;
    pages.forget_published(&slug).await;
    Ok(Json(published))
}

/// One revision of a page with its content.
#[utoipa::path(
    get, path = "/api/v1/admin/pages/{slug}/{locale}/revisions/{id}", tag = "admin",
    security(("bearer" = [])),
    params(
        ("slug" = String, Path, description = "Page slug"),
        ("locale" = Locale, Path, description = "Language"),
        ("id" = Uuid, Path, description = "Revision id"),
    ),
    responses(
        (status = 200, description = "The revision", body = PageRevision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such revision of this page in this language", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn page_revision(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath((slug, locale, id)): ApiPath<(String, Locale, Uuid)>,
) -> ApiResult<Json<PageRevision>> {
    Ok(Json(state.pages()?.revision(&slug, locale, id).await?))
}

/// Copies an earlier revision into the draft, replacing the draft there was. Nothing is
/// published: that is a step of its own.
#[utoipa::path(
    post, path = "/api/v1/admin/pages/{slug}/{locale}/revisions/{id}/restore", tag = "admin",
    security(("bearer" = [])),
    params(
        ("slug" = String, Path, description = "Page slug"),
        ("locale" = Locale, Path, description = "Language"),
        ("id" = Uuid, Path, description = "Id of a published or superseded revision"),
    ),
    responses(
        (status = 200, description = "The draft", body = PageRevision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such page, or no such published revision of it in this language", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn restore_page_revision(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath((slug, locale, id)): ApiPath<(String, Locale, Uuid)>,
) -> ApiResult<Json<PageRevision>> {
    let pages = state.pages()?;
    let mut change = state.db.change(admin.id).await?;
    let (draft, number) = pages
        .restore(change.conn(), &slug, locale, id, admin.id)
        .await?;
    change
        .commit(
            "page.restore",
            target(&slug, locale),
            json!({ "revision": id, "number": number, "draft": draft.id }),
        )
        .await?;
    Ok(Json(draft))
}

/// Uploads an image for a page. The body is the file itself.
///
/// PNG, JPEG or WebP, at most 2 MiB and 4000 pixels a side. The type is read from the file;
/// `Content-Type` has to name the same one.
#[utoipa::path(
    post, path = "/api/v1/admin/media", tag = "admin",
    security(("bearer" = [])),
    request_body(content = ImageBytes, content_type = "image/*", description = "The file: `image/png`, `image/jpeg` or `image/webp`"),
    responses(
        (status = 201, description = "Stored", body = Media),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 413, description = "Larger than 2 MiB", body = Problem, content_type = PROBLEM),
        (status = 415, description = "Not a PNG, JPEG or WebP file, or `Content-Type` names another type than the file is", body = Problem, content_type = PROBLEM),
        (status = 422, description = "More than 4000 pixels a side, or no readable size", body = Problem, content_type = PROBLEM),
        (status = 429, description = "More than 30 uploads a minute or 300 an hour by this account, over all upload routes (`rate-limited`, with `Retry-After`)", body = Problem, content_type = PROBLEM),
        (status = 503, description = "No object storage (`storage-off`), or it does not answer", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn upload_media(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    _slot: UploadSlot,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<(StatusCode, Json<Media>)> {
    store_upload(&state, admin.id, "administrator", &headers, body).await
}

/// Stores an uploaded image for `actor` (an administrator, or a teacher: step 21) and records it
/// with its audit entry.
pub(super) async fn store_upload(
    state: &AdminState,
    actor: Uuid,
    role: &str,
    headers: &HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<(StatusCode, Json<Media>)> {
    let pages = state.pages()?;
    let too_large = || ApiError::PayloadTooLarge(catalog::texts::image_too_large(IMAGE_MAX_BYTES));
    // The only way reading a body fails here is its size.
    let body = body.map_err(|_| too_large())?;
    let declared = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok());
    let image = pages.store_image(declared, body).await?;
    let recorded = async {
        let mut change = state.db.change(actor).await?;
        let media = pages.record_image(change.conn(), &image, actor).await?;
        let details = json!({
            "contentType": media.content_type,
            "sizeBytes": media.size_bytes,
            "sha256": image.sha256,
            "as": role,
        });
        change
            .commit("media.upload", format!("media:{}", media.id), details)
            .await?;
        ApiResult::Ok(media)
    }
    .await;
    match recorded {
        Ok(media) => Ok((StatusCode::CREATED, Json(media))),
        Err(error) => {
            pages.drop_image(&image).await;
            Err(error)
        }
    }
}
