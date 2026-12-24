//! Courses: list, editor, modules, lessons. The catalog owns them; the questions of quiz lessons
//! are in the assessment module, and both change in one transaction with the audit entry.

use std::collections::HashMap;

use assessment::app::QuestionDraft;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use catalog::app::{Author, CourseDraft, CoursePatch, LessonDraft, LessonPatch, ModuleOrder};
use catalog::domain::{
    ContentStatus, CourseTag, Cover, DocBlock, LabBody, LabFile, LabStep, LessonContent, LessonKind,
};
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::pagination::{Page, PageQuery};
use platform::time_fmt::rfc3339;
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::http::{AdminState, PROBLEM};

/// Pass mark of a quiz nobody has written yet.
const DEFAULT_PASS_MARK: i32 = 70;

/// A course in the admin list.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminCourse {
    /// Id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Code.
    pub code: String,
    /// Level 1–3.
    pub level: u8,
    /// Enrolled learners.
    pub students: i64,
    /// Status.
    pub status: ContentStatus,
    /// Last change (RFC 3339).
    pub updated_at: String,
}

/// Course list filters.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CourseQuery {
    /// Status.
    #[param(value_type = Option<ContentStatus>)]
    pub status: Option<ContentStatus>,
    /// Cursor from the previous page.
    pub cursor: Option<String>,
    /// Page size, 1–100 (default 20).
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

/// Every course (all statuses), newest first.
#[utoipa::path(
    get, path = "/api/v1/admin/courses", tag = "admin", operation_id = "admin_list_courses",
    security(("bearer" = [])),
    params(CourseQuery),
    responses(
        (status = 200, description = "A page of courses", body = Page<AdminCourse>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid filter or cursor", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn list_courses(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiQuery(query): ApiQuery<CourseQuery>,
) -> ApiResult<Json<Page<AdminCourse>>> {
    let page = PageQuery {
        cursor: query.cursor,
        limit: query.limit,
    };
    let limit = page.limit()?;
    let rows = state
        .ports
        .catalog
        .admin_courses(query.status, page.after_id()?, page.fetch_limit()?)
        .await?;
    let rows = Page::from_rows(rows, limit, |c| vec![c.id.to_string()]);
    let ids: Vec<Uuid> = rows.items.iter().map(|c| c.id).collect();
    let students: HashMap<Uuid, i64> = state
        .ports
        .learning
        .enrollment_counts(&ids)
        .await?
        .into_iter()
        .collect();
    Ok(Json(rows.map(|c| AdminCourse {
        students: students.get(&c.id).copied().unwrap_or(0),
        id: c.id,
        slug: c.slug,
        title: c.title,
        code: c.code,
        level: c.level,
        status: c.status,
        updated_at: rfc3339(c.updated_at),
    })))
}

/// A lesson in the course editor.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminLesson {
    /// Id.
    pub id: Uuid,
    /// Slug, unique within the course.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Short name for links, if set.
    pub short_title: Option<String>,
    /// Kind.
    pub kind: LessonKind,
    /// Video length in seconds (video lessons).
    pub duration_seconds: Option<i32>,
    /// Number of questions (quiz lessons).
    pub question_count: Option<i32>,
}

/// A module in the course editor.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminModule {
    /// Id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Lessons in order.
    pub lessons: Vec<AdminLesson>,
}

/// A course with its outline (course editor).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminCourseDetail {
    /// Id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Code.
    pub code: String,
    /// Level 1–3.
    pub level: u8,
    /// Enrolled learners.
    pub students: i64,
    /// Status.
    pub status: ContentStatus,
    /// Last change (RFC 3339).
    pub updated_at: String,
    /// Plan needed to open it.
    pub plan: Plan,
    /// Badge.
    pub tag: CourseTag,
    /// Cover token.
    pub cover: Cover,
    /// Short text on catalog cards.
    pub blurb: String,
    /// Lead of the course page.
    pub summary: String,
    /// "About" text.
    pub description: String,
    /// Topics.
    pub topics: Vec<String>,
    /// Outcomes.
    pub outcomes: Vec<String>,
    /// Authors.
    pub authors: Vec<Author>,
    /// Whether finishing the course earns a certificate.
    pub has_certificate: bool,
    /// Place among the featured courses; `null`: not featured.
    pub featured_rank: Option<i32>,
    /// First publication (RFC 3339); the slug is fixed from then on.
    pub published_at: Option<String>,
    /// Modules in order.
    pub modules: Vec<AdminModule>,
}

/// One course with modules and lessons (any status).
#[utoipa::path(
    get, path = "/api/v1/admin/courses/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Course id")),
    responses(
        (status = 200, description = "The course", body = AdminCourseDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such course", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn course_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminCourseDetail>> {
    detail(&state, id).await.map(Json)
}

async fn detail(state: &AdminState, id: Uuid) -> ApiResult<AdminCourseDetail> {
    let not_found = || ApiError::not_found(crate::texts::course_not_found());
    let row = state
        .ports
        .catalog
        .admin_course(id)
        .await?
        .ok_or_else(not_found)?;
    let texts = state
        .ports
        .catalog
        .admin_course_texts(id)
        .await?
        .ok_or_else(not_found)?;
    let outline = state
        .ports
        .courses
        .course_for_editing(id)
        .await?
        .ok_or_else(not_found)?;
    let students = state
        .ports
        .learning
        .enrollment_counts(&[id])
        .await?
        .into_iter()
        .find_map(|(course, n)| (course == id).then_some(n))
        .unwrap_or(0);
    Ok(AdminCourseDetail {
        id: row.id,
        slug: row.slug,
        title: row.title,
        code: row.code,
        level: row.level,
        students,
        status: row.status,
        updated_at: rfc3339(row.updated_at),
        plan: row.plan,
        tag: texts.tag,
        cover: texts.cover,
        blurb: texts.blurb,
        summary: texts.summary,
        description: row.description,
        topics: texts.topics,
        outcomes: texts.outcomes,
        authors: texts.authors,
        has_certificate: texts.has_certificate,
        featured_rank: texts.featured_rank,
        published_at: texts.published_at.map(rfc3339),
        modules: outline
            .modules
            .into_iter()
            .map(|m| AdminModule {
                id: m.id,
                title: m.title,
                lessons: m
                    .lessons
                    .into_iter()
                    .map(|l| AdminLesson {
                        id: l.id,
                        slug: l.slug,
                        title: l.title,
                        short_title: l.short,
                        kind: l.kind,
                        duration_seconds: l.duration_seconds,
                        question_count: l.question_count,
                    })
                    .collect(),
            })
            .collect(),
    })
}

/// Creates a draft course without modules.
#[utoipa::path(
    post, path = "/api/v1/admin/courses", tag = "admin",
    security(("bearer" = [])),
    request_body = CourseDraft,
    responses(
        (status = 201, description = "Created", body = AdminCourseDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Another course has this code or slug", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn create_course(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiJson(body): ApiJson<CourseDraft>,
) -> ApiResult<(StatusCode, Json<AdminCourseDetail>)> {
    let mut change = state.db.change(admin.id).await?;
    let editor = &state.ports.course_editor;
    let id = editor.create_course(change.conn(), &body).await?;
    change
        .commit(
            "course.create",
            format!("course:{id}"),
            json!({ "code": body.code }),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(detail(&state, id).await?)))
}

/// Changes a course: texts, plan, status. Publishing needs at least one lesson, and every lesson
/// must have its content. Learners no longer see a published course that is set back to draft.
#[utoipa::path(
    patch, path = "/api/v1/admin/courses/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Course id")),
    request_body = CoursePatch,
    responses(
        (status = 200, description = "Changed", body = AdminCourseDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such course", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The code or slug is taken, or the slug is fixed", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field, or the course is not ready to publish", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn update_course(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<CoursePatch>,
) -> ApiResult<Json<AdminCourseDetail>> {
    let mut change = state.db.change(admin.id).await?;
    let editor = &state.ports.course_editor;
    editor.update_course(change.conn(), id, &body).await?;
    change
        .commit(
            "course.update",
            format!("course:{id}"),
            json!({ "fields": body.changed(), "status": body.status }),
        )
        .await?;
    detail(&state, id).await.map(Json)
}

/// Body of `PUT /admin/courses/{id}/outline`.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CourseOrder {
    /// Every module with every lesson of the course, in the wanted order.
    pub modules: Vec<ModuleOrder>,
}

/// Puts modules and lessons in a new order. Lessons may move to another module.
#[utoipa::path(
    put, path = "/api/v1/admin/courses/{id}/outline", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Course id")),
    request_body = CourseOrder,
    responses(
        (status = 200, description = "Reordered", body = AdminCourseDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such course", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The order misses, repeats or adds a module or lesson", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn reorder_course(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<CourseOrder>,
) -> ApiResult<Json<AdminCourseDetail>> {
    let mut change = state.db.change(admin.id).await?;
    let editor = &state.ports.course_editor;
    editor.reorder(change.conn(), id, &body.modules).await?;
    change
        .commit("course.reorder", format!("course:{id}"), json!({}))
        .await?;
    detail(&state, id).await.map(Json)
}

/// A module's title.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModuleTitle {
    /// Title (1–200 characters).
    pub title: String,
}

/// Adds an empty module at the end of a course.
#[utoipa::path(
    post, path = "/api/v1/admin/courses/{id}/modules", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Course id")),
    request_body = ModuleTitle,
    responses(
        (status = 201, description = "Created", body = AdminModule),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such course", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid title", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn add_module(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(course): ApiPath<Uuid>,
    ApiJson(body): ApiJson<ModuleTitle>,
) -> ApiResult<(StatusCode, Json<AdminModule>)> {
    let mut change = state.db.change(admin.id).await?;
    let editor = &state.ports.course_editor;
    let id = editor
        .add_module(change.conn(), course, &body.title)
        .await?;
    change
        .commit(
            "module.create",
            format!("module:{id}"),
            json!({ "courseId": course }),
        )
        .await?;
    let module = AdminModule {
        id,
        title: body.title.trim().to_owned(),
        lessons: Vec::new(),
    };
    Ok((StatusCode::CREATED, Json(module)))
}

/// Renames a module.
#[utoipa::path(
    patch, path = "/api/v1/admin/modules/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Module id")),
    request_body = ModuleTitle,
    responses(
        (status = 204, description = "Renamed"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such module", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid title", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn rename_module(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<ModuleTitle>,
) -> ApiResult<StatusCode> {
    let mut change = state.db.change(admin.id).await?;
    let editor = &state.ports.course_editor;
    editor.rename_module(change.conn(), id, &body.title).await?;
    change
        .commit("module.rename", format!("module:{id}"), json!({}))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes a module with its lessons. Not possible while the course is published.
#[utoipa::path(
    delete, path = "/api/v1/admin/modules/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Module id")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such module", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The course is published", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn delete_module(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let mut change = state.db.change(admin.id).await?;
    let ports = &state.ports;
    let lessons = ports.course_editor.delete_module(change.conn(), id).await?;
    ports
        .assessment_editor
        .delete_quizzes(change.conn(), &lessons)
        .await?;
    change
        .commit(
            "module.delete",
            format!("module:{id}"),
            json!({ "lessons": lessons }),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A video. Uploading is not built yet, so only the length is stored.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdminVideoContent {
    /// Length in seconds.
    pub duration_seconds: Option<i32>,
}

/// A text.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdminTextContent {
    /// Blocks in order.
    pub blocks: Vec<DocBlock>,
}

/// A lab.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdminLabContent {
    /// Template the lab orchestrator starts, e.g. `pod-security`.
    #[serde(default)]
    pub template: Option<String>,
    /// Breadcrumb name.
    #[serde(default)]
    pub name: String,
    /// Task.
    #[serde(default)]
    pub description: String,
    /// Steps.
    #[serde(default)]
    pub steps: Vec<LabStep>,
    /// Hint.
    #[serde(default)]
    pub hint: String,
    /// Files opened in the editor.
    #[serde(default)]
    pub files: Vec<LabFile>,
}

/// A quiz with its answer key.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdminQuizContent {
    /// Pass mark in percent.
    pub pass_mark: i32,
    /// Questions in order.
    pub questions: Vec<QuestionDraft>,
}

/// Content of a visual lesson: the visual lesson it shows.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdminVisualContent {
    /// Id of the visual lesson (`/api/v1/admin/visual-lessons`); `null` until one is chosen. A
    /// published course needs one with a published revision.
    #[serde(default)]
    pub visual_id: Option<Uuid>,
}

/// Content of a lesson; `kind` says which.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum AdminLessonContent {
    /// Video.
    Video(AdminVideoContent),
    /// Text.
    Text(AdminTextContent),
    /// Lab.
    Lab(AdminLabContent),
    /// Quiz.
    Quiz(AdminQuizContent),
    /// Visual lesson.
    Visual(AdminVisualContent),
}

impl AdminLessonContent {
    /// The catalog's part of the content, and the quiz for the assessment module.
    fn split(self) -> ApiResult<(LessonContent, Option<AdminQuizContent>)> {
        Ok(match self {
            Self::Video(v) => {
                let duration_seconds = v.duration_seconds;
                (LessonContent::Video { duration_seconds }, None)
            }
            Self::Text(t) => (LessonContent::Text { blocks: t.blocks }, None),
            Self::Lab(l) => {
                let body = LabBody {
                    name: l.name,
                    description: l.description,
                    steps: l.steps,
                    hint: l.hint,
                    files: l.files,
                };
                let template = l.template;
                (LessonContent::Lab { template, body }, None)
            }
            Self::Quiz(quiz) => {
                let questions = i32::try_from(quiz.questions.len()).map_err(anyhow::Error::from)?;
                (LessonContent::Quiz { questions }, Some(quiz))
            }
            Self::Visual(v) => {
                let visual_id = v.visual_id;
                (LessonContent::Visual { visual_id }, None)
            }
        })
    }
}

/// A lesson with its content.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminLessonDetail {
    /// Id.
    pub id: Uuid,
    /// Course.
    pub course_id: Uuid,
    /// Module.
    pub module_id: Uuid,
    /// Slug, unique within the course.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Short name for links, if set.
    pub short_title: Option<String>,
    /// Content.
    pub content: AdminLessonContent,
}

async fn lesson(state: &AdminState, id: Uuid) -> ApiResult<AdminLessonDetail> {
    let row = state
        .ports
        .catalog
        .admin_lesson(id)
        .await?
        .ok_or_else(|| ApiError::not_found(crate::texts::lesson_not_found()))?;
    let content = match row.content {
        LessonContent::Video { duration_seconds } => {
            AdminLessonContent::Video(AdminVideoContent { duration_seconds })
        }
        LessonContent::Text { blocks } => AdminLessonContent::Text(AdminTextContent { blocks }),
        LessonContent::Lab { template, body } => AdminLessonContent::Lab(AdminLabContent {
            template,
            name: body.name,
            description: body.description,
            steps: body.steps,
            hint: body.hint,
            files: body.files,
        }),
        LessonContent::Quiz { .. } => {
            let (pass_mark, questions) = state
                .ports
                .assessment
                .admin_quiz(id)
                .await?
                .unwrap_or((DEFAULT_PASS_MARK, Vec::new()));
            AdminLessonContent::Quiz(AdminQuizContent {
                pass_mark,
                questions: questions.into_iter().map(QuestionDraft::from).collect(),
            })
        }
        LessonContent::Visual { visual_id } => {
            AdminLessonContent::Visual(AdminVisualContent { visual_id })
        }
    };
    Ok(AdminLessonDetail {
        id: row.id,
        course_id: row.course_id,
        module_id: row.module_id,
        slug: row.slug,
        title: row.title,
        short_title: row.short_title,
        content,
    })
}

/// One lesson with its content; quizzes include the answer key.
#[utoipa::path(
    get, path = "/api/v1/admin/lessons/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Lesson id")),
    responses(
        (status = 200, description = "The lesson", body = AdminLessonDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn lesson_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminLessonDetail>> {
    lesson(&state, id).await.map(Json)
}

/// Body of `POST /admin/modules/{id}/lessons`.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewLesson {
    /// Title (1–200 characters).
    pub title: String,
    /// Slug, unique within the course; made from the title when absent.
    pub slug: Option<String>,
    /// Short name for links (1–50 characters).
    pub short_title: Option<String>,
    /// Content; its `kind` cannot change later. In an unpublished course it may be incomplete.
    pub content: AdminLessonContent,
}

/// Adds a lesson at the end of a module.
#[utoipa::path(
    post, path = "/api/v1/admin/modules/{id}/lessons", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Module id")),
    request_body = NewLesson,
    responses(
        (status = 201, description = "Created", body = AdminLessonDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such module", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Another lesson of the course has this slug", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field, or incomplete content in a published course", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn add_lesson(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(module): ApiPath<Uuid>,
    ApiJson(body): ApiJson<NewLesson>,
) -> ApiResult<(StatusCode, Json<AdminLessonDetail>)> {
    let (content, quiz) = body.content.split()?;
    let kind = content.kind();
    let new = LessonDraft {
        title: body.title,
        slug: body.slug,
        short_title: body.short_title,
        content,
    };
    let mut change = state.db.change(admin.id).await?;
    let ports = &state.ports;
    let id = ports
        .course_editor
        .add_lesson(change.conn(), module, &new)
        .await?;
    if let Some(quiz) = quiz {
        ports
            .assessment_editor
            .put_quiz(change.conn(), id, quiz.pass_mark, &quiz.questions)
            .await?;
    }
    change
        .commit(
            "lesson.create",
            format!("lesson:{id}"),
            json!({ "moduleId": module, "kind": kind }),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(lesson(&state, id).await?)))
}

/// Body of `PATCH /admin/lessons/{id}`; absent fields stay as they are.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateLesson {
    /// Title (1–200 characters).
    pub title: Option<String>,
    /// Slug; fixed once the course has been published.
    pub slug: Option<String>,
    /// Short name for links; `null` removes it.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<String>)]
    pub short_title: Option<Option<String>>,
    /// New content of the same kind; it replaces the old content as a whole.
    pub content: Option<AdminLessonContent>,
}

/// Changes a lesson.
#[utoipa::path(
    patch, path = "/api/v1/admin/lessons/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Lesson id")),
    request_body = UpdateLesson,
    responses(
        (status = 200, description = "Changed", body = AdminLessonDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Another kind of content, or the slug is taken or fixed", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field, or incomplete content in a published course", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn update_lesson(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<UpdateLesson>,
) -> ApiResult<Json<AdminLessonDetail>> {
    let fields: Vec<&str> = [
        ("title", body.title.is_some()),
        ("slug", body.slug.is_some()),
        ("shortTitle", body.short_title.is_some()),
        ("content", body.content.is_some()),
    ]
    .into_iter()
    .filter_map(|(name, set)| set.then_some(name))
    .collect();
    let (content, quiz) = match body.content {
        Some(content) => {
            let (content, quiz) = content.split()?;
            (Some(content), quiz)
        }
        None => (None, None),
    };
    let patch = LessonPatch {
        title: body.title,
        slug: body.slug,
        short_title: body.short_title,
        content,
    };
    let mut change = state.db.change(admin.id).await?;
    let ports = &state.ports;
    ports
        .course_editor
        .update_lesson(change.conn(), id, &patch)
        .await?;
    if let Some(quiz) = quiz {
        ports
            .assessment_editor
            .put_quiz(change.conn(), id, quiz.pass_mark, &quiz.questions)
            .await?;
    }
    change
        .commit(
            "lesson.update",
            format!("lesson:{id}"),
            json!({ "fields": fields }),
        )
        .await?;
    lesson(&state, id).await.map(Json)
}

/// Deletes a lesson. Not possible while the course is published.
#[utoipa::path(
    delete, path = "/api/v1/admin/lessons/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Lesson id")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The course is published", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn delete_lesson(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let mut change = state.db.change(admin.id).await?;
    let ports = &state.ports;
    ports.course_editor.delete_lesson(change.conn(), id).await?;
    ports
        .assessment_editor
        .delete_quizzes(change.conn(), &[id])
        .await?;
    change
        .commit("lesson.delete", format!("lesson:{id}"), json!({}))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
