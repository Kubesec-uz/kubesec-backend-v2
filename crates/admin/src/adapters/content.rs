//! Lessons and docs (step 21): the administrator's routes over their revisions, the docs tree,
//! the review queue and the teachers of a course. The catalog module owns the content; here are
//! the routes and the audit trail. The teacher's routes are in [`teach`](super::teach) and share
//! the functions of this file, so that both write the same audit entries (D-242).

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use catalog::app::content::{
    Actor, AdminDocNode, ContentDetail, ContentDraft, ContentEditor, ContentReviewItem,
    DocNodePatch, LessonContentSummary, LessonMetaPatch, NewDocNode, Owner, Revision, SectionName,
};
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath};
use platform::i18n::Locale;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::http::{AdminState, PROBLEM};

/// The content routes of the administrator.
pub(super) fn router() -> OpenApiRouter<AdminState> {
    OpenApiRouter::new()
        .routes(routes!(lesson_summary))
        .routes(routes!(update_lesson_meta))
        .routes(routes!(content_detail))
        .routes(routes!(save_content_draft, discard_content_draft))
        .routes(routes!(submit_content))
        .routes(routes!(return_content))
        .routes(routes!(publish_content))
        .routes(routes!(content_revision))
        .routes(routes!(restore_content_revision))
        .routes(routes!(export_content))
        .routes(routes!(import_content))
        .routes(routes!(review_queue))
        .routes(routes!(course_teachers, set_course_teachers))
        .routes(routes!(docs_tree))
        .routes(routes!(create_doc_node))
        .routes(routes!(move_doc_node, delete_doc_node))
        .routes(routes!(name_doc_section))
}

/// What a content route edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ContentKind {
    /// A lesson.
    Lessons,
    /// A docs page.
    Docs,
}

impl ContentKind {
    fn owner(self, id: Uuid) -> Owner {
        match self {
            Self::Lessons => Owner::lesson(id),
            Self::Docs => Owner::doc(id),
        }
    }
}

/// Who makes a change, for the audit entry (`details.as`).
fn role(by: Actor) -> &'static str {
    if by.admin { "administrator" } else { "teacher" }
}

/// Writes the audit entry of a change made outside the routes (the `content import` command of
/// `core-api`), on the transaction of the change.
pub async fn audit_entry(
    conn: &mut PgConnection,
    actor: Uuid,
    action: &str,
    target: &str,
    details: serde_json::Value,
) -> anyhow::Result<()> {
    sqlx::query!(
        "INSERT INTO admin.audit_log (id, actor_id, action, target, details)
         VALUES ($1, $2, $3, $4, $5)",
        Uuid::now_v7(),
        actor,
        action,
        target,
        details
    )
    .execute(conn)
    .await?;
    Ok(())
}

pub(super) async fn save_draft(
    state: &AdminState,
    owner: Owner,
    locale: Locale,
    body: &ContentDraft,
    by: Actor,
) -> ApiResult<Json<Revision>> {
    let content = state.content()?;
    let mut change = state.db.change(by.id).await?;
    let draft = content
        .save_draft(change.conn(), owner, locale, body, by)
        .await?;
    change
        .commit(
            "content.draft_save",
            owner.target(locale),
            json!({ "revision": draft.id, "as": role(by) }),
        )
        .await?;
    Ok(Json(draft))
}

pub(super) async fn discard_draft(
    state: &AdminState,
    owner: Owner,
    locale: Locale,
    by: Actor,
) -> ApiResult<StatusCode> {
    let content = state.content()?;
    let mut change = state.db.change(by.id).await?;
    let revision = content
        .discard_draft(change.conn(), owner, locale, by)
        .await?;
    change
        .commit(
            "content.draft_discard",
            owner.target(locale),
            json!({ "revision": revision, "as": role(by) }),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn submit(
    state: &AdminState,
    owner: Owner,
    locale: Locale,
    by: Actor,
) -> ApiResult<Json<Revision>> {
    let content = state.content()?;
    let mut change = state.db.change(by.id).await?;
    let revision = content.submit(change.conn(), owner, locale, by).await?;
    change
        .commit(
            "content.submit",
            owner.target(locale),
            json!({ "revision": revision.id, "as": role(by) }),
        )
        .await?;
    Ok(Json(revision))
}

pub(super) async fn restore(
    state: &AdminState,
    owner: Owner,
    locale: Locale,
    id: Uuid,
    by: Actor,
) -> ApiResult<Json<Revision>> {
    let content = state.content()?;
    let mut change = state.db.change(by.id).await?;
    let (draft, number) = content
        .restore(change.conn(), owner, locale, id, by)
        .await?;
    change
        .commit(
            "content.restore",
            owner.target(locale),
            json!({ "revision": id, "number": number, "draft": draft.id, "as": role(by) }),
        )
        .await?;
    Ok(Json(draft))
}

pub(super) async fn import(
    state: &AdminState,
    owner: Owner,
    locale: Locale,
    source: &str,
    by: Actor,
) -> ApiResult<Json<Revision>> {
    let content = state.content()?;
    let mut change = state.db.change(by.id).await?;
    let draft = content
        .import(change.conn(), owner, locale, source, by)
        .await?;
    change
        .commit(
            "content.import",
            owner.target(locale),
            json!({ "revision": draft.id, "bytes": source.len(), "as": role(by) }),
        )
        .await?;
    Ok(Json(draft))
}

pub(super) async fn update_meta(
    state: &AdminState,
    id: Uuid,
    patch: &LessonMetaPatch,
    by: Actor,
) -> ApiResult<Json<LessonContentSummary>> {
    let content = state.content()?;
    let mut change = state.db.change(by.id).await?;
    content
        .update_lesson_meta(change.conn(), id, patch, by.admin)
        .await?;
    change
        .commit(
            "content.meta_update",
            format!("lesson:{id}"),
            json!({ "fields": patch.changed(), "as": role(by) }),
        )
        .await?;
    Ok(Json(content.lesson(id).await?))
}

pub(super) async fn export(
    content: &dyn ContentEditor,
    owner: Owner,
    locale: Locale,
) -> ApiResult<impl IntoResponse + use<>> {
    let source = content.export(owner, locale).await?;
    Ok((
        [(header::CONTENT_TYPE, "text/markdown; charset=utf-8")],
        source,
    ))
}

/// Body of the import routes.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportRequest {
    /// The file: YAML front matter between `---` lines, then Markdown (at most 600 KiB).
    pub source: String,
}

/// Body of `POST …/return`.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReturnRequest {
    /// What the author should change (1 to 2000 characters).
    pub note: String,
}

/// The teachers of a course.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CourseTeachersBody {
    /// User ids (at most 50).
    pub user_ids: Vec<Uuid>,
}

fn admin(user: &platform::auth::AuthUser) -> Actor {
    Actor {
        id: user.id,
        admin: true,
    }
}

/// A lesson for the content editor: where it is, its shared metadata, its state per language.
#[utoipa::path(
    get, path = "/api/v1/admin/content/lessons/{id}", tag = "admin",
    operation_id = "admin_content_lesson",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Lesson id")),
    responses(
        (status = 200, description = "The lesson", body = LessonContentSummary),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn lesson_summary(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LessonContentSummary>> {
    Ok(Json(state.content()?.lesson(id).await?))
}

/// Changes the metadata of a lesson that is the same in every language.
#[utoipa::path(
    patch, path = "/api/v1/admin/content/lessons/{id}/meta", tag = "admin",
    operation_id = "admin_content_lesson_meta",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Lesson id")),
    request_body = LessonMetaPatch,
    responses(
        (status = 200, description = "The lesson", body = LessonContentSummary),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field: a source that is not `https://`, a lesson of another course, a lab that does not exist, a wrong date", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn update_lesson_meta(
    State(state): State<AdminState>,
    AdminUser(user): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<LessonMetaPatch>,
) -> ApiResult<Json<LessonContentSummary>> {
    update_meta(&state, id, &body, admin(&user)).await
}

/// A lesson or docs page in one language: the working copy, what is published, the history.
#[utoipa::path(
    get, path = "/api/v1/admin/content/{kind}/{id}/{locale}", tag = "admin",
    operation_id = "admin_content_detail",
    security(("bearer" = [])),
    params(
        ("kind" = String, Path, description = "`lessons` or `docs`"),
        ("id" = Uuid, Path, description = "Lesson id or docs page id"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    responses(
        (status = 200, description = "The text", body = ContentDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson or page", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The id is a docs section's", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn content_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath((kind, id, locale)): ApiPath<(ContentKind, Uuid, Locale)>,
) -> ApiResult<Json<ContentDetail>> {
    Ok(Json(state.content()?.detail(kind.owner(id), locale).await?))
}

/// Saves the working copy, replacing the one there was. Readers see nothing of it until it is
/// published. A copy that waits for review stays submitted.
#[utoipa::path(
    put, path = "/api/v1/admin/content/{kind}/{id}/{locale}/draft", tag = "admin",
    operation_id = "admin_content_save_draft",
    security(("bearer" = [])),
    params(
        ("kind" = String, Path, description = "`lessons` or `docs`"),
        ("id" = Uuid, Path, description = "Lesson id or docs page id"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    request_body = ContentDraft,
    responses(
        (status = 200, description = "The working copy", body = Revision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson or page", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The working copy was saved by someone since `baseUpdatedAt` (`stale-draft`); another page of the section has the slug (`slug-taken`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid content: an unknown field or block type, an unsafe link, a code language that is not listed, a table row of another length, tabs in tabs, a video with both or neither source. `errors[].field` is the JSON pointer of the value", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn save_content_draft(
    State(state): State<AdminState>,
    AdminUser(user): AdminUser,
    ApiPath((kind, id, locale)): ApiPath<(ContentKind, Uuid, Locale)>,
    ApiJson(body): ApiJson<ContentDraft>,
) -> ApiResult<Json<Revision>> {
    save_draft(&state, kind.owner(id), locale, &body, admin(&user)).await
}

/// Throws the working copy away. What is published stays.
#[utoipa::path(
    delete, path = "/api/v1/admin/content/{kind}/{id}/{locale}/draft", tag = "admin",
    operation_id = "admin_content_discard_draft",
    security(("bearer" = [])),
    params(
        ("kind" = String, Path, description = "`lessons` or `docs`"),
        ("id" = Uuid, Path, description = "Lesson id or docs page id"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    responses(
        (status = 204, description = "Discarded"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson or page", body = Problem, content_type = PROBLEM),
        (status = 409, description = "There is no working copy (`no-draft`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn discard_content_draft(
    State(state): State<AdminState>,
    AdminUser(user): AdminUser,
    ApiPath((kind, id, locale)): ApiPath<(ContentKind, Uuid, Locale)>,
) -> ApiResult<StatusCode> {
    discard_draft(&state, kind.owner(id), locale, admin(&user)).await
}

/// Sends the draft for review.
#[utoipa::path(
    post, path = "/api/v1/admin/content/{kind}/{id}/{locale}/submit", tag = "admin",
    operation_id = "admin_content_submit",
    security(("bearer" = [])),
    params(
        ("kind" = String, Path, description = "`lessons` or `docs`"),
        ("id" = Uuid, Path, description = "Lesson id or docs page id"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    responses(
        (status = 200, description = "The submitted copy", body = Revision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson or page", body = Problem, content_type = PROBLEM),
        (status = 409, description = "There is no working copy (`no-draft`), or it is submitted already (`submitted`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The text is empty, or a block points at an image, quiz, lab, visual lesson or recording that does not exist (`errors[].field` is its JSON pointer)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn submit_content(
    State(state): State<AdminState>,
    AdminUser(user): AdminUser,
    ApiPath((kind, id, locale)): ApiPath<(ContentKind, Uuid, Locale)>,
) -> ApiResult<Json<Revision>> {
    submit(&state, kind.owner(id), locale, admin(&user)).await
}

/// Returns a submitted copy to its author with a note; it is a draft again.
#[utoipa::path(
    post, path = "/api/v1/admin/content/{kind}/{id}/{locale}/return", tag = "admin",
    operation_id = "admin_content_return",
    security(("bearer" = [])),
    params(
        ("kind" = String, Path, description = "`lessons` or `docs`"),
        ("id" = Uuid, Path, description = "Lesson id or docs page id"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    request_body = ReturnRequest,
    responses(
        (status = 200, description = "The draft", body = Revision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson or page", body = Problem, content_type = PROBLEM),
        (status = 409, description = "There is no working copy (`no-draft`), or it is not submitted (`not-submitted`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The note is empty or too long", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn return_content(
    State(state): State<AdminState>,
    AdminUser(user): AdminUser,
    ApiPath((kind, id, locale)): ApiPath<(ContentKind, Uuid, Locale)>,
    ApiJson(body): ApiJson<ReturnRequest>,
) -> ApiResult<Json<Revision>> {
    let owner = kind.owner(id);
    let content = state.content()?;
    let mut change = state.db.change(user.id).await?;
    let revision = content
        .return_draft(change.conn(), owner, locale, &body.note, user.id)
        .await?;
    change
        .commit(
            "content.return",
            owner.target(locale),
            json!({ "revision": revision.id, "author": revision.submitted_by }),
        )
        .await?;
    Ok(Json(revision))
}

/// Publishes the working copy (a draft or a submitted one): it becomes the revision readers get
/// and the one before it is kept in the history.
#[utoipa::path(
    post, path = "/api/v1/admin/content/{kind}/{id}/{locale}/publish", tag = "admin",
    operation_id = "admin_content_publish",
    security(("bearer" = [])),
    params(
        ("kind" = String, Path, description = "`lessons` or `docs`"),
        ("id" = Uuid, Path, description = "Lesson id or docs page id"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    responses(
        (status = 200, description = "The published revision", body = Revision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson or page", body = Problem, content_type = PROBLEM),
        (status = 409, description = "There is no working copy (`no-draft`); a docs page's address is or was another page's (`path-taken`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The text is empty, a block points at something that does not exist, or a docs section above the page has no Uzbek name", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn publish_content(
    State(state): State<AdminState>,
    AdminUser(user): AdminUser,
    ApiPath((kind, id, locale)): ApiPath<(ContentKind, Uuid, Locale)>,
) -> ApiResult<Json<Revision>> {
    let owner = kind.owner(id);
    let content = state.content()?;
    let mut change = state.db.change(user.id).await?;
    let revision = content
        .publish(change.conn(), owner, locale, user.id)
        .await?;
    change
        .commit(
            "content.publish",
            owner.target(locale),
            json!({
                "revision": revision.id,
                "number": revision.number,
                "author": revision.created_by,
            }),
        )
        .await?;
    Ok(Json(revision))
}

/// One revision of a lesson or docs page, with its blocks.
#[utoipa::path(
    get, path = "/api/v1/admin/content/{kind}/{id}/{locale}/revisions/{rev}", tag = "admin",
    operation_id = "admin_content_revision",
    security(("bearer" = [])),
    params(
        ("kind" = String, Path, description = "`lessons` or `docs`"),
        ("id" = Uuid, Path, description = "Lesson id or docs page id"),
        ("locale" = Locale, Path, description = "Language"),
        ("rev" = Uuid, Path, description = "Revision id"),
    ),
    responses(
        (status = 200, description = "The revision", body = Revision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such revision of this text", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn content_revision(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath((kind, id, locale, rev)): ApiPath<(ContentKind, Uuid, Locale, Uuid)>,
) -> ApiResult<Json<Revision>> {
    let content = state.content()?;
    Ok(Json(content.revision(kind.owner(id), locale, rev).await?))
}

/// Copies a published or superseded revision into the working copy. Nothing changes for readers
/// until it is published.
#[utoipa::path(
    post, path = "/api/v1/admin/content/{kind}/{id}/{locale}/revisions/{rev}/restore", tag = "admin",
    operation_id = "admin_content_restore",
    security(("bearer" = [])),
    params(
        ("kind" = String, Path, description = "`lessons` or `docs`"),
        ("id" = Uuid, Path, description = "Lesson id or docs page id"),
        ("locale" = Locale, Path, description = "Language"),
        ("rev" = Uuid, Path, description = "Revision id"),
    ),
    responses(
        (status = 200, description = "The working copy", body = Revision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such published or superseded revision of this text", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn restore_content_revision(
    State(state): State<AdminState>,
    AdminUser(user): AdminUser,
    ApiPath((kind, id, locale, rev)): ApiPath<(ContentKind, Uuid, Locale, Uuid)>,
) -> ApiResult<Json<Revision>> {
    restore(&state, kind.owner(id), locale, rev, admin(&user)).await
}

/// The working copy (else the published revision) as Markdown with front matter.
#[utoipa::path(
    get, path = "/api/v1/admin/content/{kind}/{id}/{locale}/export", tag = "admin",
    operation_id = "admin_content_export",
    security(("bearer" = [])),
    params(
        ("kind" = String, Path, description = "`lessons` or `docs`"),
        ("id" = Uuid, Path, description = "Lesson id or docs page id"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    responses(
        (status = 200, description = "The file", body = String, content_type = "text/markdown"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson or page, or nothing written in this language", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn export_content(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath((kind, id, locale)): ApiPath<(ContentKind, Uuid, Locale)>,
) -> ApiResult<impl IntoResponse + use<>> {
    export(state.content()?.as_ref(), kind.owner(id), locale).await
}

/// Reads Markdown with front matter and saves it as the working copy. It is never published by
/// this route.
#[utoipa::path(
    post, path = "/api/v1/admin/content/{kind}/{id}/{locale}/import", tag = "admin",
    operation_id = "admin_content_import",
    security(("bearer" = [])),
    params(
        ("kind" = String, Path, description = "`lessons` or `docs`"),
        ("id" = Uuid, Path, description = "Lesson id or docs page id"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    request_body = ImportRequest,
    responses(
        (status = 200, description = "The working copy", body = Revision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson or page", body = Problem, content_type = PROBLEM),
        (status = 409, description = "As for saving a draft", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The file cannot be read (`errors[].field` is `/source`, the message names the line), or its content is invalid as for saving a draft", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn import_content(
    State(state): State<AdminState>,
    AdminUser(user): AdminUser,
    ApiPath((kind, id, locale)): ApiPath<(ContentKind, Uuid, Locale)>,
    ApiJson(body): ApiJson<ImportRequest>,
) -> ApiResult<Json<Revision>> {
    import(&state, kind.owner(id), locale, &body.source, admin(&user)).await
}

/// The working copies that wait for review, the oldest first.
#[utoipa::path(
    get, path = "/api/v1/admin/content/review", tag = "admin",
    operation_id = "admin_content_review",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The queue", body = Vec<ContentReviewItem>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn review_queue(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<Vec<ContentReviewItem>>> {
    Ok(Json(state.content()?.review_queue().await?))
}

/// The teachers who may write the lessons of a course.
#[utoipa::path(
    get, path = "/api/v1/admin/courses/{id}/teachers", tag = "admin",
    operation_id = "admin_course_teachers",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Course id")),
    responses(
        (status = 200, description = "The teachers", body = CourseTeachersBody),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such course", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn course_teachers(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<CourseTeachersBody>> {
    Ok(Json(CourseTeachersBody {
        user_ids: state.content()?.course_teachers(id).await?,
    }))
}

/// Replaces the teachers of a course. A user writes lessons only with the `teacher` realm role;
/// this list says for which courses.
#[utoipa::path(
    put, path = "/api/v1/admin/courses/{id}/teachers", tag = "admin",
    operation_id = "admin_set_course_teachers",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Course id")),
    request_body = CourseTeachersBody,
    responses(
        (status = 200, description = "The teachers", body = CourseTeachersBody),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such course", body = Problem, content_type = PROBLEM),
        (status = 422, description = "More than 50 users", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn set_course_teachers(
    State(state): State<AdminState>,
    AdminUser(user): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<CourseTeachersBody>,
) -> ApiResult<Json<CourseTeachersBody>> {
    let content = state.content()?;
    let mut change = state.db.change(user.id).await?;
    content
        .set_course_teachers(change.conn(), id, &body.user_ids, user.id)
        .await?;
    change
        .commit(
            "course.teachers_set",
            format!("course:{id}"),
            json!({ "userIds": body.user_ids }),
        )
        .await?;
    Ok(Json(CourseTeachersBody {
        user_ids: content.course_teachers(id).await?,
    }))
}

/// The whole docs tree: sections with their names, pages with their state in each language.
#[utoipa::path(
    get, path = "/api/v1/admin/content/docs", tag = "admin",
    operation_id = "admin_docs_tree",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The tree", body = Vec<AdminDocNode>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn docs_tree(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<Vec<AdminDocNode>>> {
    Ok(Json(state.content()?.docs_tree().await?))
}

/// The id of a new docs node.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatedDocNode {
    /// Id: of the section to name, or of the page whose draft to write.
    pub id: Uuid,
}

/// Adds a section or page at the end of a section (or of the top level). The tree has at most
/// four levels.
#[utoipa::path(
    post, path = "/api/v1/admin/content/docs/nodes", tag = "admin",
    operation_id = "admin_create_doc_node",
    security(("bearer" = [])),
    request_body = NewDocNode,
    responses(
        (status = 201, description = "Created", body = CreatedDocNode),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such parent", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The parent is a page, or the tree would have more than four levels", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn create_doc_node(
    State(state): State<AdminState>,
    AdminUser(user): AdminUser,
    ApiJson(body): ApiJson<NewDocNode>,
) -> ApiResult<(StatusCode, Json<CreatedDocNode>)> {
    let content = state.content()?;
    let mut change = state.db.change(user.id).await?;
    let id = content.create_doc_node(change.conn(), &body).await?;
    change
        .commit(
            "docs.node_create",
            format!("doc:{id}"),
            json!({ "kind": body.kind, "parentId": body.parent_id }),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(CreatedDocNode { id })))
}

/// Moves a section or page: into another section, to another place, or both. The addresses of
/// the published pages follow; the old ones keep answering as redirects.
#[utoipa::path(
    patch, path = "/api/v1/admin/content/docs/nodes/{id}", tag = "admin",
    operation_id = "admin_move_doc_node",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Node id")),
    request_body = DocNodePatch,
    responses(
        (status = 204, description = "Moved"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such node or parent", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The new section has a node with the same slug (`slug-taken`), or a page's new address is or was another page's (`path-taken`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The parent is a page, the node itself or under it, or the tree would have more than four levels", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn move_doc_node(
    State(state): State<AdminState>,
    AdminUser(user): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<DocNodePatch>,
) -> ApiResult<StatusCode> {
    let content = state.content()?;
    let mut change = state.db.change(user.id).await?;
    content.move_doc_node(change.conn(), id, &body).await?;
    let mut details = serde_json::Map::new();
    if let Some(parent) = body.parent_id {
        details.insert("parentId".to_owned(), json!(parent));
    }
    if let Some(position) = body.position {
        details.insert("position".to_owned(), json!(position));
    }
    change
        .commit("docs.node_move", format!("doc:{id}"), details.into())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes a section with nothing in it, or a page that was never published.
#[utoipa::path(
    delete, path = "/api/v1/admin/content/docs/nodes/{id}", tag = "admin",
    operation_id = "admin_delete_doc_node",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Node id")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such node", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The section is not empty (`not-empty`), or the page has been published (`published`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn delete_doc_node(
    State(state): State<AdminState>,
    AdminUser(user): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let content = state.content()?;
    let mut change = state.db.change(user.id).await?;
    content.delete_doc_node(change.conn(), id).await?;
    change
        .commit("docs.node_delete", format!("doc:{id}"), json!({}))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Names a section in one language (title and slug). The Uzbek name comes first; a language
/// without a name uses it. The addresses of the published pages under it follow.
#[utoipa::path(
    put, path = "/api/v1/admin/content/docs/nodes/{id}/names/{locale}", tag = "admin",
    operation_id = "admin_name_doc_section",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Section id"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    request_body = SectionName,
    responses(
        (status = 204, description = "Named"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such node", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Another node of the same section has the slug (`slug-taken`), or a page's new address is or was another page's (`path-taken`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The node is a page, the title or slug is invalid, or the section has no Uzbek name yet", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn name_doc_section(
    State(state): State<AdminState>,
    AdminUser(user): AdminUser,
    ApiPath((id, locale)): ApiPath<(Uuid, Locale)>,
    ApiJson(body): ApiJson<SectionName>,
) -> ApiResult<StatusCode> {
    let content = state.content()?;
    let mut change = state.db.change(user.id).await?;
    content
        .name_doc_section(change.conn(), id, locale, &body)
        .await?;
    change
        .commit(
            "docs.section_name",
            format!("doc:{id}:{locale}"),
            json!({ "slug": body.slug }),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// 404 for a route of lessons called with an unknown lesson, as the catalog says it.
pub(super) fn lesson_not_found() -> ApiError {
    ApiError::not_found(catalog::texts::lesson_not_found())
}
