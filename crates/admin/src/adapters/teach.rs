//! The teacher's content routes (step 21, D-242): a user with the `teacher` realm role writes
//! the lessons of the courses an administrator assigned them to, and sends them for review. They
//! live in this module, under a guard of their own, because every change here commits with its
//! audit entry. A teacher never publishes, never returns, and never writes to a copy that waits
//! for review; docs are the administrator's.

use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use catalog::app::content::{
    Actor, ContentDetail, ContentDraft, LessonContentSummary, LessonMetaPatch, NewTeacherLesson,
    Owner, Revision, TeacherContent,
};
use catalog::app::pages::{ImageBytes, Media};
use catalog::pages::IMAGE_MAX_BYTES;
use platform::auth::AuthUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, BodyLimit};
use platform::i18n::Locale;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use utoipa_axum::router::{OpenApiRouter, UtoipaMethodRouterExt as _};
use utoipa_axum::routes;
use uuid::Uuid;

use super::content::{self, ImportRequest, lesson_not_found};
use super::http::{AdminState, PROBLEM};
use super::pages::store_upload;
use super::uploads::UploadSlot;

/// The realm role of teachers.
const TEACHER_ROLE: &str = "teacher";

/// The teacher's upload route takes bodies up to the largest image.
pub const TEACH_MEDIA_BODY_LIMIT: BodyLimit =
    BodyLimit::post("/api/v1/teach/media", IMAGE_MAX_BYTES);

/// The teacher's routes.
pub(super) fn router() -> OpenApiRouter<AdminState> {
    OpenApiRouter::new()
        .routes(routes!(teacher_content))
        .routes(routes!(teacher_create_lesson))
        .routes(routes!(teacher_lesson))
        .routes(routes!(teacher_update_meta))
        .routes(routes!(teacher_detail))
        .routes(routes!(teacher_save_draft, teacher_discard_draft))
        .routes(routes!(teacher_submit))
        .routes(routes!(teacher_revision))
        .routes(routes!(teacher_restore))
        .routes(routes!(teacher_export))
        .routes(routes!(teacher_import))
        .routes(routes!(teacher_upload_media).layer(DefaultBodyLimit::max(IMAGE_MAX_BYTES + 1)))
}

/// A signed-in user with the `teacher` realm role; everyone else gets 403 (moderators, content
/// editors and administrators without the role too).
pub(crate) struct Teacher(pub(super) AuthUser);

impl<S: Send + Sync> FromRequestParts<S> for Teacher {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        if !user.has_role(TEACHER_ROLE) {
            return Err(ApiError::Forbidden);
        }
        Ok(Self(user))
    }
}

impl Teacher {
    /// The teacher's user id.
    pub(crate) fn id(&self) -> Uuid {
        self.0.id
    }

    fn actor(&self) -> Actor {
        Actor {
            id: self.0.id,
            admin: false,
        }
    }

    /// The lesson as the owner of a text, when the teacher is assigned to its course; else 404,
    /// as for a lesson that does not exist.
    async fn lesson(&self, state: &AdminState, lesson: Uuid) -> ApiResult<Owner> {
        state
            .content()?
            .taught_course_of_lesson(self.0.id, lesson)
            .await?
            .ok_or_else(lesson_not_found)?;
        Ok(Owner::lesson(lesson))
    }
}

/// The courses the caller teaches, with every lesson's state in each language, and the caller's
/// working copies with their review state.
#[utoipa::path(
    get, path = "/api/v1/teach/content", tag = "teach",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Courses and drafts", body = TeacherContent),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_content(
    State(state): State<AdminState>,
    teacher: Teacher,
) -> ApiResult<Json<TeacherContent>> {
    Ok(Json(state.content()?.teacher_content(teacher.0.id).await?))
}

/// The id of a new lesson.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatedLesson {
    /// Lesson id.
    pub id: Uuid,
}

/// Adds a text or visual lesson at the end of a module, with an Uzbek draft that has the title.
/// A `visual` lesson names the visual lesson it shows (`visualId`): one the caller created, or a
/// published one. Learners do not see the lesson until an administrator publishes its Uzbek
/// text, and for a visual lesson that needs the visual lesson published first.
#[utoipa::path(
    post, path = "/api/v1/teach/content/courses/{course_id}/lessons", tag = "teach",
    security(("bearer" = [])),
    params(("course_id" = Uuid, Path, description = "Course id")),
    request_body = NewTeacherLesson,
    responses(
        (status = 201, description = "Created", body = CreatedLesson),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such course or module, or the caller does not teach the course", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The slug is taken in the course", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid title or slug, a kind other than `text` and `visual`, or a `visualId` that is missing or names no visual lesson the caller may use", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_create_lesson(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath(course): ApiPath<Uuid>,
    ApiJson(body): ApiJson<NewTeacherLesson>,
) -> ApiResult<(StatusCode, Json<CreatedLesson>)> {
    let content = state.content()?;
    if !state.teachers()?.teaches(teacher.0.id, course).await? {
        return Err(ApiError::not_found(catalog::texts::course_not_found()));
    }
    let mut change = state.db.change(teacher.0.id).await?;
    let id = content
        .create_lesson(change.conn(), course, &body, teacher.0.id)
        .await?;
    change
        .commit(
            "content.lesson_create",
            format!("lesson:{id}"),
            json!({ "course": course, "module": body.module_id, "as": "teacher" }),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(CreatedLesson { id })))
}

/// A lesson of a course the caller teaches: where it is, its shared metadata, its state per
/// language.
#[utoipa::path(
    get, path = "/api/v1/teach/content/lessons/{id}", tag = "teach",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Lesson id")),
    responses(
        (status = 200, description = "The lesson", body = LessonContentSummary),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson, or the caller does not teach its course", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_lesson(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LessonContentSummary>> {
    teacher.lesson(&state, id).await?;
    Ok(Json(state.content()?.lesson(id).await?))
}

/// Changes the shared metadata of a lesson, while nothing of the lesson is published.
#[utoipa::path(
    patch, path = "/api/v1/teach/content/lessons/{id}/meta", tag = "teach",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Lesson id")),
    request_body = LessonMetaPatch,
    responses(
        (status = 200, description = "The lesson", body = LessonContentSummary),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson, or the caller does not teach its course", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The lesson's Uzbek text is published: an administrator changes this (`lesson-published`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_update_meta(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<LessonMetaPatch>,
) -> ApiResult<Json<LessonContentSummary>> {
    teacher.lesson(&state, id).await?;
    content::update_meta(&state, id, &body, teacher.actor()).await
}

/// A lesson in one language: the working copy, what is published, the history.
#[utoipa::path(
    get, path = "/api/v1/teach/content/lessons/{id}/{locale}", tag = "teach",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Lesson id"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    responses(
        (status = 200, description = "The text", body = ContentDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson, or the caller does not teach its course", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_detail(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath((id, locale)): ApiPath<(Uuid, Locale)>,
) -> ApiResult<Json<ContentDetail>> {
    let owner = teacher.lesson(&state, id).await?;
    Ok(Json(state.content()?.detail(owner, locale).await?))
}

/// Saves the working copy of a lesson. A copy that waits for review cannot be changed until an
/// administrator returns it.
#[utoipa::path(
    put, path = "/api/v1/teach/content/lessons/{id}/{locale}/draft", tag = "teach",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Lesson id"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    request_body = ContentDraft,
    responses(
        (status = 200, description = "The working copy", body = Revision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson, or the caller does not teach its course", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The working copy was saved by someone since `baseUpdatedAt` (`stale-draft`), or it waits for review (`submitted`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid content; `errors[].field` is the JSON pointer of the value", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_save_draft(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath((id, locale)): ApiPath<(Uuid, Locale)>,
    ApiJson(body): ApiJson<ContentDraft>,
) -> ApiResult<Json<Revision>> {
    let owner = teacher.lesson(&state, id).await?;
    content::save_draft(&state, owner, locale, &body, teacher.actor()).await
}

/// Throws the working copy away, unless it waits for review.
#[utoipa::path(
    delete, path = "/api/v1/teach/content/lessons/{id}/{locale}/draft", tag = "teach",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Lesson id"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    responses(
        (status = 204, description = "Discarded"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson, or the caller does not teach its course", body = Problem, content_type = PROBLEM),
        (status = 409, description = "There is no working copy (`no-draft`), or it waits for review (`submitted`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_discard_draft(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath((id, locale)): ApiPath<(Uuid, Locale)>,
) -> ApiResult<StatusCode> {
    let owner = teacher.lesson(&state, id).await?;
    content::discard_draft(&state, owner, locale, teacher.actor()).await
}

/// Sends the draft for review. An administrator publishes it or returns it with a note.
#[utoipa::path(
    post, path = "/api/v1/teach/content/lessons/{id}/{locale}/submit", tag = "teach",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Lesson id"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    responses(
        (status = 200, description = "The submitted copy", body = Revision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson, or the caller does not teach its course", body = Problem, content_type = PROBLEM),
        (status = 409, description = "There is no working copy (`no-draft`), or it is submitted already (`submitted`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The text is empty, or a block points at something that does not exist", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_submit(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath((id, locale)): ApiPath<(Uuid, Locale)>,
) -> ApiResult<Json<Revision>> {
    let owner = teacher.lesson(&state, id).await?;
    content::submit(&state, owner, locale, teacher.actor()).await
}

/// One revision of a lesson, with its blocks.
#[utoipa::path(
    get, path = "/api/v1/teach/content/lessons/{id}/{locale}/revisions/{rev}", tag = "teach",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Lesson id"),
        ("locale" = Locale, Path, description = "Language"),
        ("rev" = Uuid, Path, description = "Revision id"),
    ),
    responses(
        (status = 200, description = "The revision", body = Revision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such revision, or the caller does not teach the course", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_revision(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath((id, locale, rev)): ApiPath<(Uuid, Locale, Uuid)>,
) -> ApiResult<Json<Revision>> {
    let owner = teacher.lesson(&state, id).await?;
    Ok(Json(state.content()?.revision(owner, locale, rev).await?))
}

/// Copies a revision the caller wrote into the working copy.
#[utoipa::path(
    post, path = "/api/v1/teach/content/lessons/{id}/{locale}/revisions/{rev}/restore", tag = "teach",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Lesson id"),
        ("locale" = Locale, Path, description = "Language"),
        ("rev" = Uuid, Path, description = "Revision id"),
    ),
    responses(
        (status = 200, description = "The working copy", body = Revision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher, or the revision is someone else's work", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such revision, or the caller does not teach the course", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The working copy waits for review (`submitted`)", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_restore(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath((id, locale, rev)): ApiPath<(Uuid, Locale, Uuid)>,
) -> ApiResult<Json<Revision>> {
    let owner = teacher.lesson(&state, id).await?;
    content::restore(&state, owner, locale, rev, teacher.actor()).await
}

/// The working copy (else the published revision) as Markdown with front matter.
#[utoipa::path(
    get, path = "/api/v1/teach/content/lessons/{id}/{locale}/export", tag = "teach",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Lesson id"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    responses(
        (status = 200, description = "The file", body = String, content_type = "text/markdown"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson, nothing written in this language, or the caller does not teach the course", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_export(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath((id, locale)): ApiPath<(Uuid, Locale)>,
) -> ApiResult<impl IntoResponse + use<>> {
    let owner = teacher.lesson(&state, id).await?;
    content::export(state.content()?.as_ref(), owner, locale).await
}

/// Reads Markdown with front matter and saves it as the working copy.
#[utoipa::path(
    post, path = "/api/v1/teach/content/lessons/{id}/{locale}/import", tag = "teach",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Lesson id"),
        ("locale" = Locale, Path, description = "Language"),
    ),
    request_body = ImportRequest,
    responses(
        (status = 200, description = "The working copy", body = Revision),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson, or the caller does not teach its course", body = Problem, content_type = PROBLEM),
        (status = 409, description = "As for saving a draft", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The file cannot be read, or its content is invalid", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_import(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiPath((id, locale)): ApiPath<(Uuid, Locale)>,
    ApiJson(body): ApiJson<ImportRequest>,
) -> ApiResult<Json<Revision>> {
    let owner = teacher.lesson(&state, id).await?;
    content::import(&state, owner, locale, &body.source, teacher.actor()).await
}

/// Uploads an image for a lesson. The body is the file itself, with the limits of the
/// administrator's upload: PNG, JPEG or WebP, at most 2 MiB and 4000 pixels a side.
#[utoipa::path(
    post, path = "/api/v1/teach/media", tag = "teach",
    security(("bearer" = [])),
    request_body(content = ImageBytes, content_type = "image/*", description = "The file: `image/png`, `image/jpeg` or `image/webp`"),
    responses(
        (status = 201, description = "Stored", body = Media),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 413, description = "Larger than 2 MiB", body = Problem, content_type = PROBLEM),
        (status = 415, description = "Not a PNG, JPEG or WebP file, or `Content-Type` names another type than the file is", body = Problem, content_type = PROBLEM),
        (status = 422, description = "More than 4000 pixels a side, or no readable size", body = Problem, content_type = PROBLEM),
        (status = 429, description = "More than 30 uploads a minute or 300 an hour by this account, over all upload routes (`rate-limited`, with `Retry-After`)", body = Problem, content_type = PROBLEM),
        (status = 503, description = "No object storage (`storage-off`), or it does not answer", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_upload_media(
    State(state): State<AdminState>,
    teacher: Teacher,
    _slot: UploadSlot,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<(StatusCode, Json<Media>)> {
    store_upload(&state, teacher.0.id, "teacher", &headers, body).await
}
