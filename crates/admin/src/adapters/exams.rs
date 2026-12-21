//! Exams and their questions (exam builder). The assessment module owns them; every change is one
//! transaction with its audit entry.

use std::collections::HashMap;

use assessment::app::{AdminQuestion, ExamDraft, ExamPatch, QuestionDraft};
use assessment::domain::ExamStatus;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use uuid::Uuid;

use super::http::{AdminState, PROBLEM};

/// An exam in the admin list.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminExamItem {
    /// Id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Course id.
    pub course_id: Uuid,
    /// Course code; `null` if the course is gone.
    pub course_code: Option<String>,
    /// Number of questions.
    pub questions: i64,
    /// Pass mark in percent.
    pub pass_mark: i32,
    /// Status.
    pub status: ExamStatus,
}

/// Every exam, by title.
#[utoipa::path(
    get, path = "/api/v1/admin/exams", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Exams", body = Vec<AdminExamItem>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn list_exams(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<Vec<AdminExamItem>>> {
    let exams = state.ports.assessment.admin_exams().await?;
    let course_ids: Vec<Uuid> = exams.iter().map(|e| e.course_id).collect();
    let codes: HashMap<Uuid, String> = state
        .ports
        .courses
        .course_summaries(&course_ids)
        .await?
        .into_iter()
        .map(|c| (c.id, c.code))
        .collect();
    Ok(Json(
        exams
            .into_iter()
            .map(|e| AdminExamItem {
                course_code: codes.get(&e.course_id).cloned(),
                id: e.id,
                title: e.title,
                course_id: e.course_id,
                questions: e.questions,
                pass_mark: e.pass_mark,
                status: e.status,
            })
            .collect(),
    ))
}

/// Exam settings.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExamSettings {
    /// Time limit in seconds.
    pub time_limit_seconds: i32,
    /// Pass mark in percent.
    pub pass_mark: i32,
    /// Attempts allowed; `null`: unlimited.
    pub attempts_allowed: Option<i32>,
}

/// A question with its answer key.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminQuestionItem {
    /// Id.
    pub id: Uuid,
    /// Text.
    pub text: String,
    /// Hint.
    pub hint: Option<String>,
    /// Option texts in order.
    pub options: Vec<String>,
    /// Index of the correct option; `null` if none is marked.
    pub correct_index: Option<usize>,
}

impl From<AdminQuestion> for AdminQuestionItem {
    fn from(q: AdminQuestion) -> Self {
        Self {
            id: q.id,
            text: q.text,
            hint: q.hint,
            options: q.options,
            correct_index: q.correct_index,
        }
    }
}

/// An exam with questions and answers (exam builder).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminExamDetail {
    /// Id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Course id.
    pub course_id: Uuid,
    /// Status.
    pub status: ExamStatus,
    /// Settings.
    pub settings: ExamSettings,
    /// Questions in order.
    pub questions: Vec<AdminQuestionItem>,
}

/// One exam with its answer key. Answers are only ever served here.
#[utoipa::path(
    get, path = "/api/v1/admin/exams/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Exam id")),
    responses(
        (status = 200, description = "The exam", body = AdminExamDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such exam", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn exam_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminExamDetail>> {
    detail(&state, id).await.map(Json)
}

async fn detail(state: &AdminState, id: Uuid) -> ApiResult<AdminExamDetail> {
    let (exam, questions) = state
        .ports
        .assessment
        .admin_exam(id)
        .await?
        .ok_or_else(|| ApiError::not_found(crate::texts::exam_not_found()))?;
    Ok(AdminExamDetail {
        id: exam.id,
        title: exam.title,
        course_id: exam.course_id,
        status: exam.status,
        settings: ExamSettings {
            time_limit_seconds: exam.time_limit_seconds,
            pass_mark: exam.pass_mark,
            attempts_allowed: exam.attempts_allowed,
        },
        questions: questions.into_iter().map(AdminQuestionItem::from).collect(),
    })
}

/// Creates a draft exam for a course.
#[utoipa::path(
    post, path = "/api/v1/admin/exams", tag = "admin",
    security(("bearer" = [])),
    request_body = ExamDraft,
    responses(
        (status = 201, description = "Created", body = AdminExamDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The course has an exam", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field or unknown course", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn create_exam(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiJson(body): ApiJson<ExamDraft>,
) -> ApiResult<(StatusCode, Json<AdminExamDetail>)> {
    let course = state.ports.courses.course_by_id(body.course_id).await?;
    if course.is_none() {
        return Err(ApiError::field(
            "courseId",
            "unknown",
            crate::texts::no_such_course(),
        ));
    }
    let mut change = state.db.change(admin.id).await?;
    let editor = &state.ports.assessment_editor;
    let id = editor.create_exam(change.conn(), &body).await?;
    change
        .commit(
            "exam.create",
            format!("exam:{id}"),
            json!({ "courseId": body.course_id }),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(detail(&state, id).await?)))
}

/// Changes an exam: title, settings, status. Publishing needs at least one question. Learners
/// cannot continue a running attempt while the exam is a draft.
#[utoipa::path(
    patch, path = "/api/v1/admin/exams/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Exam id")),
    request_body = ExamPatch,
    responses(
        (status = 200, description = "Changed", body = AdminExamDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such exam", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field, or the exam is not ready to publish", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn update_exam(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<ExamPatch>,
) -> ApiResult<Json<AdminExamDetail>> {
    let mut change = state.db.change(admin.id).await?;
    let editor = &state.ports.assessment_editor;
    editor.update_exam(change.conn(), id, &body).await?;
    change
        .commit(
            "exam.update",
            format!("exam:{id}"),
            json!({ "fields": body.changed(), "status": body.status }),
        )
        .await?;
    detail(&state, id).await.map(Json)
}

/// The question with this id, as stored.
async fn question(state: &AdminState, exam: Uuid, id: Uuid) -> ApiResult<AdminQuestionItem> {
    detail(state, exam)
        .await?
        .questions
        .into_iter()
        .find(|q| q.id == id)
        .ok_or_else(|| ApiError::not_found(crate::texts::question_not_found()))
}

/// Adds a question at the end of a draft exam.
#[utoipa::path(
    post, path = "/api/v1/admin/exams/{id}/questions", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Exam id")),
    request_body = QuestionDraft,
    responses(
        (status = 201, description = "Created", body = AdminQuestionItem),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such exam", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The exam is published", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid question", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn add_question(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(exam): ApiPath<Uuid>,
    ApiJson(body): ApiJson<QuestionDraft>,
) -> ApiResult<(StatusCode, Json<AdminQuestionItem>)> {
    let mut change = state.db.change(admin.id).await?;
    let editor = &state.ports.assessment_editor;
    let id = editor.add_question(change.conn(), exam, &body).await?;
    change
        .commit(
            "question.create",
            format!("exam:{exam}"),
            json!({ "questionId": id }),
        )
        .await?;
    let created = question(&state, exam, id).await?;
    Ok((StatusCode::CREATED, Json(created)))
}

/// Replaces a question. In a published exam, texts and the right answer can be corrected but the
/// number of options stays. Learners' saved answers stay with the option at the same place, so do
/// not reorder options there. Finished attempts are not graded again.
#[utoipa::path(
    put, path = "/api/v1/admin/exams/{id}/questions/{qid}", tag = "admin",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Exam id"),
        ("qid" = Uuid, Path, description = "Question id"),
    ),
    request_body = QuestionDraft,
    responses(
        (status = 200, description = "Changed", body = AdminQuestionItem),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such exam or question", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The exam is published and the number of options differs", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid question", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn update_question(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath((exam, id)): ApiPath<(Uuid, Uuid)>,
    ApiJson(body): ApiJson<QuestionDraft>,
) -> ApiResult<Json<AdminQuestionItem>> {
    let mut change = state.db.change(admin.id).await?;
    let editor = &state.ports.assessment_editor;
    editor
        .update_question(change.conn(), exam, id, &body)
        .await?;
    change
        .commit(
            "question.update",
            format!("exam:{exam}"),
            json!({ "questionId": id }),
        )
        .await?;
    question(&state, exam, id).await.map(Json)
}

/// Deletes a question of a draft exam.
#[utoipa::path(
    delete, path = "/api/v1/admin/exams/{id}/questions/{qid}", tag = "admin",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Exam id"),
        ("qid" = Uuid, Path, description = "Question id"),
    ),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such exam or question", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The exam is published", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn delete_question(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath((exam, id)): ApiPath<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let mut change = state.db.change(admin.id).await?;
    let editor = &state.ports.assessment_editor;
    editor.delete_question(change.conn(), exam, id).await?;
    change
        .commit(
            "question.delete",
            format!("exam:{exam}"),
            json!({ "questionId": id }),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Body of `PUT /admin/exams/{id}/question-order`.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QuestionOrder {
    /// Every question of the exam, in the wanted order.
    pub question_ids: Vec<Uuid>,
}

/// Puts the questions of an exam in a new order.
#[utoipa::path(
    put, path = "/api/v1/admin/exams/{id}/question-order", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Exam id")),
    request_body = QuestionOrder,
    responses(
        (status = 200, description = "Reordered", body = AdminExamDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such exam", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The order misses, repeats or adds a question", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn order_questions(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<QuestionOrder>,
) -> ApiResult<Json<AdminExamDetail>> {
    let mut change = state.db.change(admin.id).await?;
    let editor = &state.ports.assessment_editor;
    editor
        .order_questions(change.conn(), id, &body.question_ids)
        .await?;
    change
        .commit("exam.reorder", format!("exam:{id}"), json!({}))
        .await?;
    detail(&state, id).await.map(Json)
}
