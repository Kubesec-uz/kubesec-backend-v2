//! Visual lessons (step 21, D-250 to D-254): the administrator's routes of the editor and the
//! audit trail. The catalog module owns the visual lessons. Only an administrator calls these
//! routes; teachers have their own in `teach_visual`, moderators and content editors none.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use catalog::app::visual::{
    NewVisual, VisualActor, VisualCheck, VisualDetail, VisualDraft, VisualExport, VisualFormat,
    VisualImport, VisualProblem, VisualReturn, VisualReviewItem, VisualRevision, VisualSummary,
    VisualValidation,
};
use platform::auth::AdminUser;
use platform::error::{ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::i18n::RequestLocale;
use serde::Deserialize;
use serde_json::json;
use utoipa::IntoParams;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::http::{AdminState, PROBLEM};
use super::pages::NoFields;

/// The visual lesson routes.
pub(super) fn router() -> OpenApiRouter<AdminState> {
    OpenApiRouter::new()
        .routes(routes!(list_visual_lessons, create_visual_lesson))
        .routes(routes!(visual_lesson_schema))
        .routes(routes!(visual_review_queue))
        .routes(routes!(validate_visual_lesson))
        .routes(routes!(import_visual_lesson))
        .routes(routes!(visual_lesson_detail))
        .routes(routes!(save_visual_draft, discard_visual_draft))
        .routes(routes!(submit_visual_lesson))
        .routes(routes!(return_visual_lesson))
        .routes(routes!(publish_visual_lesson))
        .routes(routes!(visual_revision))
        .routes(routes!(restore_visual_revision))
        .routes(routes!(export_visual_lesson))
}

fn target(id: Uuid) -> String {
    format!("visual:{id}")
}

/// The audit details of a change; a teacher's say so (`as: "teacher"`), as for lessons (D-242).
fn details(actor: VisualActor, mut details: serde_json::Value) -> serde_json::Value {
    if !actor.is_administrator() {
        details["as"] = json!("teacher");
    }
    details
}

/// Creates a visual lesson as `actor`, with its audit entry.
pub(super) async fn create(
    state: &AdminState,
    body: &NewVisual,
    actor: VisualActor,
) -> ApiResult<(StatusCode, Json<VisualDetail>)> {
    let visuals = state.visuals()?;
    let mut change = state.db.change(actor.id()).await?;
    let id = visuals.create(change.conn(), body, actor).await?;
    change
        .commit(
            "visual.create",
            target(id),
            details(
                actor,
                json!({ "slug": body.slug.trim(), "draft": body.data.is_some() }),
            ),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(visuals.visual(id).await?)))
}

/// What a check of a document without saving it says, in the request's language.
pub(super) fn validate(body: &VisualCheck, locale: platform::i18n::Locale) -> VisualValidation {
    match catalog::visual::check(&body.data) {
        Ok(data) => VisualValidation {
            valid: true,
            errors: Vec::new(),
            languages: Some(data.languages()),
        },
        Err(problems) => VisualValidation {
            valid: false,
            errors: problems
                .into_iter()
                .map(|problem| VisualProblem {
                    message: problem.message.render(locale),
                    field: problem.field,
                    code: problem.code,
                })
                .collect(),
            languages: None,
        },
    }
}

/// Saves the working copy as `actor`, with its audit entry.
pub(super) async fn save_draft(
    state: &AdminState,
    id: Uuid,
    body: &VisualDraft,
    actor: VisualActor,
) -> ApiResult<Json<VisualRevision>> {
    let visuals = state.visuals()?;
    let mut change = state.db.change(actor.id()).await?;
    let draft = visuals.save_draft(change.conn(), id, body, actor).await?;
    change
        .commit(
            "visual.draft_save",
            target(id),
            details(actor, json!({ "revision": draft.id, "state": draft.state })),
        )
        .await?;
    Ok(Json(draft))
}

/// Throws the working copy away as `actor`, with its audit entry.
pub(super) async fn discard_draft(
    state: &AdminState,
    id: Uuid,
    actor: VisualActor,
) -> ApiResult<StatusCode> {
    let visuals = state.visuals()?;
    let mut change = state.db.change(actor.id()).await?;
    let draft = visuals.discard_draft(change.conn(), id, actor).await?;
    change
        .commit(
            "visual.draft_discard",
            target(id),
            details(actor, json!({ "revision": draft })),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sends the draft to review as `actor`, with its audit entry.
pub(super) async fn submit(
    state: &AdminState,
    id: Uuid,
    actor: VisualActor,
) -> ApiResult<Json<VisualRevision>> {
    let visuals = state.visuals()?;
    let mut change = state.db.change(actor.id()).await?;
    let submitted = visuals.submit(change.conn(), id, actor).await?;
    change
        .commit(
            "visual.submit",
            target(id),
            details(actor, json!({ "revision": submitted.id })),
        )
        .await?;
    Ok(Json(submitted))
}

/// Copies an earlier revision into the working copy as `actor`, with its audit entry.
pub(super) async fn restore(
    state: &AdminState,
    id: Uuid,
    revision: Uuid,
    actor: VisualActor,
) -> ApiResult<Json<VisualRevision>> {
    let visuals = state.visuals()?;
    let mut change = state.db.change(actor.id()).await?;
    let (draft, number) = visuals.restore(change.conn(), id, revision, actor).await?;
    change
        .commit(
            "visual.restore",
            target(id),
            details(
                actor,
                json!({ "revision": revision, "number": number, "draft": draft.id }),
            ),
        )
        .await?;
    Ok(Json(draft))
}

/// Every visual lesson with the state of its working copy and of what is published.
#[utoipa::path(
    get, path = "/api/v1/admin/visual-lessons", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Visual lessons, by slug", body = Vec<VisualSummary>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn list_visual_lessons(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<Vec<VisualSummary>>> {
    Ok(Json(state.visuals()?.visuals().await?))
}

/// Creates a visual lesson; with `data` that document is its first draft. Nothing is published.
#[utoipa::path(
    post, path = "/api/v1/admin/visual-lessons", tag = "admin",
    security(("bearer" = [])),
    request_body = NewVisual,
    responses(
        (status = 201, description = "Created", body = VisualDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Another visual lesson has this slug (`slug-taken`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid slug, or an invalid document (as `PUT …/draft`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn create_visual_lesson(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiJson(body): ApiJson<NewVisual>,
) -> ApiResult<(StatusCode, Json<VisualDetail>)> {
    create(&state, &body, VisualActor::Administrator(admin.id)).await
}

/// The working copies of visual lessons that wait for review, the oldest first. The lessons and
/// docs that wait are in `GET /api/v1/admin/content/review`.
#[utoipa::path(
    get, path = "/api/v1/admin/visual-lessons/review", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Submitted working copies", body = Vec<VisualReviewItem>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn visual_review_queue(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<Vec<VisualReviewItem>>> {
    Ok(Json(state.visuals()?.review_queue().await?))
}

/// The format of a visual lesson's document as JSON Schema (`api/visual-lesson.schema.json`),
/// for the editor.
#[utoipa::path(
    get, path = "/api/v1/admin/visual-lessons/schema", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "JSON Schema (draft-07)", body = Object),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn visual_lesson_schema(
    State(_state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<serde_json::Value>> {
    Ok(Json(catalog::visual::schema().clone()))
}

/// Checks a document without saving it: the schema and the rules a schema cannot state (unique
/// ids, links between existing nodes, steps that name things of the scene, places inside the
/// grid, a description of every step in each of its languages, safe links).
#[utoipa::path(
    post, path = "/api/v1/admin/visual-lessons/validate", tag = "admin",
    security(("bearer" = [])),
    request_body = VisualCheck,
    responses(
        (status = 200, description = "Whether the document can be saved, and every problem with the JSON pointer of its value", body = VisualValidation),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn validate_visual_lesson(
    State(_state): State<AdminState>,
    _admin: AdminUser,
    RequestLocale(locale): RequestLocale,
    ApiJson(body): ApiJson<VisualCheck>,
) -> ApiResult<Json<VisualValidation>> {
    Ok(Json(validate(&body, locale)))
}

/// Imports a file (YAML or JSON with `slug` and `data`, as an export writes it): its document
/// becomes the draft of the visual lesson with that slug, which is created when there is none.
/// Nothing is published.
#[utoipa::path(
    post, path = "/api/v1/admin/visual-lessons/import", tag = "admin",
    security(("bearer" = [])),
    request_body = VisualImport,
    responses(
        (status = 200, description = "The draft of an existing visual lesson was replaced", body = VisualDetail),
        (status = 201, description = "A visual lesson was created with this draft", body = VisualDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Not a readable file, or an invalid document (as `PUT …/draft`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn import_visual_lesson(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiJson(body): ApiJson<VisualImport>,
) -> ApiResult<(StatusCode, Json<VisualDetail>)> {
    let visuals = state.visuals()?;
    let mut change = state.db.change(admin.id).await?;
    let (id, created) = visuals
        .import(
            change.conn(),
            &body.source,
            VisualActor::Administrator(admin.id),
        )
        .await?;
    change
        .commit("visual.import", target(id), json!({ "created": created }))
        .await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(visuals.visual(id).await?)))
}

/// A visual lesson: its working copy, what is published, and the history.
#[utoipa::path(
    get, path = "/api/v1/admin/visual-lessons/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Visual lesson id")),
    responses(
        (status = 200, description = "The visual lesson", body = VisualDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such visual lesson", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn visual_lesson_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<VisualDetail>> {
    Ok(Json(state.visuals()?.visual(id).await?))
}

/// Saves the working copy. Readers see nothing of it until it is published.
///
/// `baseUpdatedAt` is the `updatedAt` of the working copy the editor loaded (absent when there
/// was none). When someone else saved, discarded or published it meanwhile, the save is refused
/// with 409 `stale-draft` and nothing is lost.
#[utoipa::path(
    put, path = "/api/v1/admin/visual-lessons/{id}/draft", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Visual lesson id")),
    request_body = VisualDraft,
    responses(
        (status = 200, description = "The working copy", body = VisualRevision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such visual lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The working copy changed since the editor loaded it (`stale-draft`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid document: an unknown field, an id that names nothing, a place outside the grid, a missing description, an unsafe link, a text of the wrong length. `errors[].field` is the JSON pointer of the value", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn save_visual_draft(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<VisualDraft>,
) -> ApiResult<Json<VisualRevision>> {
    save_draft(&state, id, &body, VisualActor::Administrator(admin.id)).await
}

/// Throws the working copy away. What is published stays.
#[utoipa::path(
    delete, path = "/api/v1/admin/visual-lessons/{id}/draft", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Visual lesson id")),
    responses(
        (status = 204, description = "Discarded"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such visual lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "There is no working copy (`no-draft`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn discard_visual_draft(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    discard_draft(&state, id, VisualActor::Administrator(admin.id)).await
}

/// Sends the draft to review: it becomes `submitted`, and its author can no longer change it.
#[utoipa::path(
    post, path = "/api/v1/admin/visual-lessons/{id}/submit", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Visual lesson id")),
    request_body = NoFields,
    responses(
        (status = 200, description = "The submitted working copy", body = VisualRevision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such visual lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "There is no working copy (`no-draft`), or it is already in review (`submitted`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The document names a lab template that does not exist (`/data/labTemplate`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn submit_visual_lesson(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(NoFields {}): ApiJson<NoFields>,
) -> ApiResult<Json<VisualRevision>> {
    submit(&state, id, VisualActor::Administrator(admin.id)).await
}

/// Returns a submitted working copy to its author with a note: it is a draft again.
#[utoipa::path(
    post, path = "/api/v1/admin/visual-lessons/{id}/return", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Visual lesson id")),
    request_body = VisualReturn,
    responses(
        (status = 200, description = "The draft, with `reviewNote`", body = VisualRevision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such visual lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "There is no working copy (`no-draft`), or it is not in review (`not-submitted`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The note is empty or longer than 1000 characters", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn return_visual_lesson(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<VisualReturn>,
) -> ApiResult<Json<VisualRevision>> {
    let visuals = state.visuals()?;
    let mut change = state.db.change(admin.id).await?;
    let returned = visuals
        .return_draft(change.conn(), id, &body.note, admin.id)
        .await?;
    change
        .commit(
            "visual.return",
            target(id),
            json!({ "revision": returned.id, "note": returned.review_note }),
        )
        .await?;
    Ok(Json(returned))
}

/// Publishes the working copy (a draft or a submitted one): it gets the next revision number and
/// readers get it at once; the revision that was published stays in the history.
#[utoipa::path(
    post, path = "/api/v1/admin/visual-lessons/{id}/publish", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Visual lesson id")),
    request_body = NoFields,
    responses(
        (status = 200, description = "The published revision", body = VisualRevision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such visual lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "There is no working copy (`no-draft`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The document names a lab template that does not exist (`/data/labTemplate`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn publish_visual_lesson(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(NoFields {}): ApiJson<NoFields>,
) -> ApiResult<Json<VisualRevision>> {
    let visuals = state.visuals()?;
    let mut change = state.db.change(admin.id).await?;
    let published = visuals.publish(change.conn(), id, admin.id).await?;
    change
        .commit(
            "visual.publish",
            target(id),
            json!({ "revision": published.id, "number": published.number }),
        )
        .await?;
    Ok(Json(published))
}

/// One revision of a visual lesson with its document.
#[utoipa::path(
    get, path = "/api/v1/admin/visual-lessons/{id}/revisions/{revision}", tag = "admin",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Visual lesson id"),
        ("revision" = Uuid, Path, description = "Revision id"),
    ),
    responses(
        (status = 200, description = "The revision", body = VisualRevision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such revision of this visual lesson", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn visual_revision(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath((id, revision)): ApiPath<(Uuid, Uuid)>,
) -> ApiResult<Json<VisualRevision>> {
    Ok(Json(state.visuals()?.revision(id, revision).await?))
}

/// Copies an earlier revision into the working copy (a draft), replacing the one there was.
/// Nothing is published: that is a step of its own.
#[utoipa::path(
    post, path = "/api/v1/admin/visual-lessons/{id}/revisions/{revision}/restore", tag = "admin",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Visual lesson id"),
        ("revision" = Uuid, Path, description = "Id of a published or superseded revision"),
    ),
    responses(
        (status = 200, description = "The draft", body = VisualRevision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such visual lesson, or no such published revision of it", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn restore_visual_revision(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath((id, revision)): ApiPath<(Uuid, Uuid)>,
) -> ApiResult<Json<VisualRevision>> {
    restore(&state, id, revision, VisualActor::Administrator(admin.id)).await
}

/// Query of `GET …/export`.
#[derive(Debug, Clone, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct ExportQuery {
    /// `yaml` (the default) or `json`.
    #[param(inline)]
    pub format: Option<VisualFormat>,
}

/// A visual lesson as a file: its working copy, else the published revision, with all
/// languages. `POST /api/v1/admin/visual-lessons/import` reads it back.
#[utoipa::path(
    get, path = "/api/v1/admin/visual-lessons/{id}/export", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Visual lesson id"), ExportQuery),
    responses(
        (status = 200, description = "The file", body = VisualExport),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such visual lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Nothing is written yet (`no-draft`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn export_visual_lesson(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(query): ApiQuery<ExportQuery>,
) -> ApiResult<Json<VisualExport>> {
    let format = query.format.unwrap_or(VisualFormat::Yaml);
    Ok(Json(state.visuals()?.export(id, format).await?))
}
