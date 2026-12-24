//! The teacher's routes for visual lessons (step 21, D-252): a user with the `teacher` realm role
//! creates visual lessons, edits the drafts of the ones they created and sends them for review.
//! A teacher never publishes or returns, never writes to a copy that waits for review, and does
//! not see a visual lesson someone else created (404). Every change commits with its audit entry
//! (`details.as` is `teacher`).

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use catalog::app::visual::{
    NewVisual, VisualActor, VisualCheck, VisualDetail, VisualDraft, VisualExport, VisualFormat,
    VisualRevision, VisualSummary, VisualValidation,
};
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::i18n::RequestLocale;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::http::{AdminState, PROBLEM};
use super::pages::NoFields;
use super::teach::Teacher;
use super::visual::{self, ExportQuery};

/// The teacher's visual lesson routes.
pub(super) fn router() -> OpenApiRouter<AdminState> {
    OpenApiRouter::new()
        .routes(routes!(teacher_visual_lessons, teacher_create_visual))
        .routes(routes!(teacher_visual_schema))
        .routes(routes!(teacher_validate_visual))
        .routes(routes!(teacher_visual_detail))
        .routes(routes!(teacher_save_visual, teacher_discard_visual))
        .routes(routes!(teacher_submit_visual))
        .routes(routes!(teacher_visual_revision))
        .routes(routes!(teacher_restore_visual))
        .routes(routes!(teacher_export_visual))
}

/// The teacher as the author of the visual lesson they created; 404 for any other visual
/// lesson, as for one that does not exist.
async fn author(state: &AdminState, teacher: &Teacher, id: Uuid) -> ApiResult<VisualActor> {
    let user = teacher.id();
    if state.visuals()?.author(id).await? != Some(user) {
        return Err(ApiError::not_found(catalog::texts::visual_not_found()));
    }
    Ok(VisualActor::Author(user))
}

/// The visual lessons the caller created, with the state of their working copies.
#[utoipa::path(
    get, path = "/api/v1/teach/visual-lessons", tag = "teach",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The caller's visual lessons, by slug", body = Vec<VisualSummary>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_visual_lessons(
    State(state): State<AdminState>,
    teacher: Teacher,
) -> ApiResult<Json<Vec<VisualSummary>>> {
    Ok(Json(state.visuals()?.visuals_of(teacher.id()).await?))
}

/// Creates a visual lesson of the caller; with `data` that document is its first draft. Nothing
/// is published: an administrator does that after a review.
#[utoipa::path(
    post, path = "/api/v1/teach/visual-lessons", tag = "teach",
    security(("bearer" = [])),
    request_body = NewVisual,
    responses(
        (status = 201, description = "Created", body = VisualDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Another visual lesson has this slug (`slug-taken`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid slug, or an invalid document (as `PUT …/draft`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_create_visual(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiJson(body): ApiJson<NewVisual>,
) -> ApiResult<(StatusCode, Json<VisualDetail>)> {
    visual::create(&state, &body, VisualActor::Author(teacher.id())).await
}

/// The format of a visual lesson's document as JSON Schema, for the editor.
#[utoipa::path(
    get, path = "/api/v1/teach/visual-lessons/schema", tag = "teach",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "JSON Schema (draft-07)", body = Object),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_visual_schema(
    State(_state): State<AdminState>,
    _teacher: Teacher,
) -> ApiResult<Json<serde_json::Value>> {
    Ok(Json(catalog::visual::schema().clone()))
}

/// Checks a document without saving it, as the administrator's route does.
#[utoipa::path(
    post, path = "/api/v1/teach/visual-lessons/validate", tag = "teach",
    security(("bearer" = [])),
    request_body = VisualCheck,
    responses(
        (status = 200, description = "Whether the document can be saved, and every problem with the JSON pointer of its value", body = VisualValidation),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_validate_visual(
    State(_state): State<AdminState>,
    _teacher: Teacher,
    RequestLocale(locale): RequestLocale,
    ApiJson(body): ApiJson<VisualCheck>,
) -> ApiResult<Json<VisualValidation>> {
    Ok(Json(visual::validate(&body, locale)))
}

/// A visual lesson the caller created: its working copy, what is published, the history.
#[utoipa::path(
    get, path = "/api/v1/teach/visual-lessons/{id}", tag = "teach",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Visual lesson id")),
    responses(
        (status = 200, description = "The visual lesson", body = VisualDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such visual lesson, or someone else created it", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_visual_detail(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<VisualDetail>> {
    author(&state, &teacher, id).await?;
    Ok(Json(state.visuals()?.visual(id).await?))
}

/// Saves the working copy. A copy that waits for review cannot be changed until an
/// administrator returns it.
#[utoipa::path(
    put, path = "/api/v1/teach/visual-lessons/{id}/draft", tag = "teach",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Visual lesson id")),
    request_body = VisualDraft,
    responses(
        (status = 200, description = "The working copy", body = VisualRevision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such visual lesson, or someone else created it", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The working copy changed since the editor loaded it (`stale-draft`), or it waits for review (`submitted`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid document; `errors[].field` is the JSON pointer of the value", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_save_visual(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<VisualDraft>,
) -> ApiResult<Json<VisualRevision>> {
    let actor = author(&state, &teacher, id).await?;
    visual::save_draft(&state, id, &body, actor).await
}

/// Throws the working copy away, unless it waits for review.
#[utoipa::path(
    delete, path = "/api/v1/teach/visual-lessons/{id}/draft", tag = "teach",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Visual lesson id")),
    responses(
        (status = 204, description = "Discarded"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such visual lesson, or someone else created it", body = Problem, content_type = PROBLEM),
        (status = 409, description = "There is no working copy (`no-draft`), or it waits for review (`submitted`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_discard_visual(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let actor = author(&state, &teacher, id).await?;
    visual::discard_draft(&state, id, actor).await
}

/// Sends the draft for review. An administrator publishes it or returns it with a note.
#[utoipa::path(
    post, path = "/api/v1/teach/visual-lessons/{id}/submit", tag = "teach",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Visual lesson id")),
    request_body = NoFields,
    responses(
        (status = 200, description = "The submitted working copy", body = VisualRevision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such visual lesson, or someone else created it", body = Problem, content_type = PROBLEM),
        (status = 409, description = "There is no working copy (`no-draft`), or it is already in review (`submitted`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The document names a lab template that does not exist (`/data/labTemplate`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_submit_visual(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(NoFields {}): ApiJson<NoFields>,
) -> ApiResult<Json<VisualRevision>> {
    let actor = author(&state, &teacher, id).await?;
    visual::submit(&state, id, actor).await
}

/// One revision of a visual lesson the caller created.
#[utoipa::path(
    get, path = "/api/v1/teach/visual-lessons/{id}/revisions/{revision}", tag = "teach",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Visual lesson id"),
        ("revision" = Uuid, Path, description = "Revision id"),
    ),
    responses(
        (status = 200, description = "The revision", body = VisualRevision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such revision, or someone else created the visual lesson", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_visual_revision(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath((id, revision)): ApiPath<(Uuid, Uuid)>,
) -> ApiResult<Json<VisualRevision>> {
    author(&state, &teacher, id).await?;
    Ok(Json(state.visuals()?.revision(id, revision).await?))
}

/// Copies an earlier revision the caller wrote into the working copy (a draft).
#[utoipa::path(
    post, path = "/api/v1/teach/visual-lessons/{id}/revisions/{revision}/restore", tag = "teach",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Visual lesson id"),
        ("revision" = Uuid, Path, description = "Id of a published or superseded revision"),
    ),
    responses(
        (status = 200, description = "The draft", body = VisualRevision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher, or the revision is someone else's work", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such published revision, or someone else created the visual lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The working copy waits for review (`submitted`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_restore_visual(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath((id, revision)): ApiPath<(Uuid, Uuid)>,
) -> ApiResult<Json<VisualRevision>> {
    let actor = author(&state, &teacher, id).await?;
    visual::restore(&state, id, revision, actor).await
}

/// A visual lesson the caller created as a file: its working copy, else the published revision.
#[utoipa::path(
    get, path = "/api/v1/teach/visual-lessons/{id}/export", tag = "teach",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Visual lesson id"), ExportQuery),
    responses(
        (status = 200, description = "The file", body = VisualExport),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such visual lesson, or someone else created it", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Nothing is written yet (`no-draft`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_export_visual(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(query): ApiQuery<ExportQuery>,
) -> ApiResult<Json<VisualExport>> {
    author(&state, &teacher, id).await?;
    let format = query.format.unwrap_or(VisualFormat::Yaml);
    Ok(Json(state.visuals()?.export(id, format).await?))
}
