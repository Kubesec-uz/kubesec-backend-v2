//! Exam endpoints: exam info, attempts, answers, submission and results.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use platform::auth::AuthUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath};
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use catalog::app::{CatalogQueries, CourseOutline};
use learning::app::{Entitlements, LearningQueries, LessonVerification};

use super::db::{Answer, AttemptRow, ExamRow, PgAssessment, QuestionRow, Start};
use super::quiz;
use crate::app::PointsLookup;

/// State of the assessment routes.
#[derive(Clone)]
pub struct AssessmentState {
    pub(crate) db: PgAssessment,
    pub(crate) catalog: Arc<dyn CatalogQueries>,
    pub(crate) learning: Arc<dyn LearningQueries>,
    pub(crate) verification: Arc<dyn LessonVerification>,
    pub(crate) entitlements: Arc<dyn Entitlements>,
    pub(crate) points: Arc<dyn PointsLookup>,
}

impl std::fmt::Debug for AssessmentState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssessmentState").finish_non_exhaustive()
    }
}

impl AssessmentState {
    /// State over storage and the ports this module needs.
    pub fn new(
        db: PgAssessment,
        catalog: Arc<dyn CatalogQueries>,
        learning: Arc<dyn LearningQueries>,
        verification: Arc<dyn LessonVerification>,
        entitlements: Arc<dyn Entitlements>,
        points: Arc<dyn PointsLookup>,
    ) -> Self {
        Self {
            db,
            catalog,
            learning,
            verification,
            entitlements,
            points,
        }
    }

    /// A published exam of a published course.
    async fn visible_exam(&self, exam: Option<ExamRow>) -> ApiResult<(ExamRow, CourseOutline)> {
        let exam = exam
            .filter(ExamRow::is_published)
            .ok_or_else(|| ApiError::not_found("exam"))?;
        let course = self
            .catalog
            .course_by_id(exam.course_id)
            .await?
            .filter(CourseOutline::is_published)
            .ok_or_else(|| ApiError::not_found("exam"))?;
        Ok((exam, course))
    }

    /// The caller is enrolled in the course and on a plan that includes it.
    pub(crate) async fn check_access(&self, user: Uuid, course: &CourseOutline) -> ApiResult<()> {
        if !self.learning.is_enrolled(user, course.id).await? {
            return Err(ApiError::not_found("enrollment"));
        }
        if !self.entitlements.plan(user).await?.includes(course.plan) {
            return Err(ApiError::PaymentRequired(format!(
                "this course needs the {} plan",
                course.plan
            )));
        }
        Ok(())
    }

    /// The caller's own attempt with its exam.
    async fn own_attempt(&self, user: Uuid, id: Uuid) -> ApiResult<(AttemptRow, ExamRow)> {
        let attempt = self
            .db
            .attempt(id)
            .await?
            .filter(|a| a.user_id == user)
            .ok_or_else(|| ApiError::not_found("attempt"))?;
        let exam = self
            .db
            .exam(attempt.exam_id)
            .await?
            .ok_or_else(|| ApiError::not_found("attempt"))?;
        Ok((attempt, exam))
    }
}

/// The assessment routes (OpenAPI-annotated).
pub fn router() -> OpenApiRouter<AssessmentState> {
    OpenApiRouter::new()
        .routes(routes!(exam_info))
        .routes(routes!(start_attempt))
        .routes(routes!(answer))
        .routes(routes!(submit))
        .routes(routes!(result))
        .routes(routes!(quiz::quiz))
        .routes(routes!(quiz::submit_quiz))
}

pub(super) const PROBLEM: &str = "application/problem+json";

/// A course's exam for the caller.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExamInfo {
    /// Exam id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Course slug.
    pub course_slug: String,
    /// Time limit.
    pub time_limit_seconds: i32,
    /// Number of questions.
    pub question_count: i64,
    /// Pass mark in percent.
    pub pass_mark: i32,
    /// Attempts allowed; `null` means unlimited.
    pub attempts_allowed: Option<i32>,
    /// Attempts the caller used.
    pub attempts_used: i64,
    /// The caller's running attempt.
    pub open_attempt_id: Option<Uuid>,
    /// Whether the caller passed.
    pub passed: bool,
}

/// The published exam of a published course.
#[utoipa::path(
    get, path = "/api/v1/courses/{slug}/exam", tag = "assessment",
    security(("bearer" = [])),
    params(("slug" = String, Path, description = "Course slug")),
    responses(
        (status = 200, description = "Exam", body = ExamInfo),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such course, or it has no published exam", body = Problem, content_type = PROBLEM),
    )
)]
async fn exam_info(
    State(state): State<AssessmentState>,
    user: AuthUser,
    ApiPath(slug): ApiPath<String>,
) -> ApiResult<Json<ExamInfo>> {
    let course = state
        .catalog
        .course_by_slug(&slug)
        .await?
        .filter(CourseOutline::is_published)
        .ok_or_else(|| ApiError::not_found("exam"))?;
    let (exam, course) = state
        .visible_exam(state.db.exam_for_course(course.id).await?)
        .await?;
    let (used, passed, open) = state.db.standing(user.id, exam.id).await?;
    Ok(Json(ExamInfo {
        id: exam.id,
        title: exam.title,
        course_slug: course.slug,
        time_limit_seconds: exam.time_limit_seconds,
        question_count: state.db.question_count(exam.id).await?,
        pass_mark: exam.pass_mark,
        attempts_allowed: exam.attempts_allowed,
        attempts_used: used,
        open_attempt_id: open,
        passed,
    }))
}

/// An answer option.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AttemptOption {
    /// Option id.
    pub id: Uuid,
    /// Text.
    pub text: String,
}

/// A question of an attempt (without the correct answer).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AttemptQuestion {
    /// Question id.
    pub id: Uuid,
    /// Position, from 0.
    pub position: i32,
    /// Text.
    pub text: String,
    /// Options.
    pub options: Vec<AttemptOption>,
    /// Hint.
    pub hint: Option<String>,
}

/// A saved answer.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AttemptAnswer {
    /// Question.
    pub question_id: Uuid,
    /// Chosen option.
    pub option_id: Uuid,
}

/// An exam attempt.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    /// Attempt id.
    pub id: Uuid,
    /// Exam id.
    pub exam_id: Uuid,
    /// Start (RFC 3339).
    pub started_at: String,
    /// Answers are accepted until this time (RFC 3339).
    pub deadline_at: String,
    /// Questions in order.
    pub questions: Vec<AttemptQuestion>,
    /// Answers given so far.
    pub answers: Vec<AttemptAnswer>,
    /// Submission time.
    pub submitted_at: Option<String>,
}

impl From<QuestionRow> for AttemptQuestion {
    fn from(q: QuestionRow) -> Self {
        Self {
            id: q.id,
            position: q.position,
            text: q.text,
            options: q
                .options
                .into_iter()
                .map(|(id, text)| AttemptOption { id, text })
                .collect(),
            hint: q.hint,
        }
    }
}

async fn attempt_body(state: &AssessmentState, row: &AttemptRow) -> ApiResult<Attempt> {
    let questions = state
        .db
        .questions(row.exam_id)
        .await?
        .into_iter()
        .map(AttemptQuestion::from)
        .collect();
    let answers = state
        .db
        .answers(row.id)
        .await?
        .into_iter()
        .map(|(question_id, option_id)| AttemptAnswer {
            question_id,
            option_id,
        })
        .collect();
    Ok(Attempt {
        id: row.id,
        exam_id: row.exam_id,
        started_at: rfc3339(row.started_at),
        deadline_at: rfc3339(row.deadline_at),
        questions,
        answers,
        submitted_at: row.submitted_at.map(rfc3339),
    })
}

/// Starts an attempt (`201`) or returns the caller's running one (`200`). Needs enrolment in the
/// course and a plan that includes it.
#[utoipa::path(
    post, path = "/api/v1/exams/{id}/attempts", tag = "assessment",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Exam id")),
    responses(
        (status = 201, description = "New attempt", body = Attempt),
        (status = 200, description = "The running attempt", body = Attempt),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 402, description = "The caller's plan does not include the course", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such exam, or not enrolled", body = Problem, content_type = PROBLEM),
        (status = 409, description = "No attempts left", body = Problem, content_type = PROBLEM),
    )
)]
async fn start_attempt(
    State(state): State<AssessmentState>,
    user: AuthUser,
    ApiPath(exam_id): ApiPath<Uuid>,
) -> ApiResult<Response> {
    let (exam, course) = state.visible_exam(state.db.exam(exam_id).await?).await?;
    state.check_access(user.id, &course).await?;
    let (row, status) = match state.db.start(user.id, &exam).await? {
        Start::Created(row) => (row, StatusCode::CREATED),
        Start::Resumed(row) => (row, StatusCode::OK),
        Start::NoAttemptsLeft => {
            return Err(ApiError::Conflict(
                "no attempts left for this exam".to_owned(),
            ));
        }
    };
    Ok((status, Json(attempt_body(&state, &row).await?)).into_response())
}

/// Body of `PUT /attempts/{id}/answers/{questionId}`.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnswerRequest {
    /// Chosen option.
    pub option_id: Uuid,
}

/// Saves or changes the answer to a question while the attempt is open.
#[utoipa::path(
    put, path = "/api/v1/attempts/{id}/answers/{question_id}", tag = "assessment",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Attempt id"),
        ("question_id" = Uuid, Path, description = "Question id"),
    ),
    request_body = AnswerRequest,
    responses(
        (status = 204, description = "Saved"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such attempt of the caller", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The attempt is submitted or its time is over", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The option does not belong to the question", body = Problem, content_type = PROBLEM),
    )
)]
async fn answer(
    State(state): State<AssessmentState>,
    user: AuthUser,
    ApiPath((attempt_id, question_id)): ApiPath<(Uuid, Uuid)>,
    ApiJson(body): ApiJson<AnswerRequest>,
) -> ApiResult<StatusCode> {
    let (attempt, _) = state.own_attempt(user.id, attempt_id).await?;
    match state
        .db
        .save_answer(&attempt, question_id, body.option_id)
        .await?
    {
        Answer::Saved => Ok(StatusCode::NO_CONTENT),
        Answer::Closed => Err(ApiError::Conflict(
            "the attempt is submitted or its time is over".to_owned(),
        )),
        Answer::Invalid => Err(ApiError::field(
            "optionId",
            "invalid",
            "the option does not belong to this question of the exam",
        )),
    }
}

/// One question in the result.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReviewItem {
    /// Question id.
    pub question_id: Uuid,
    /// Question text.
    pub text: String,
    /// Whether the caller's answer was correct (correct options are not revealed).
    pub correct: bool,
}

/// Result of a submitted attempt.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AttemptResult {
    /// Attempt id.
    pub attempt_id: Uuid,
    /// Exam title.
    pub exam_title: String,
    /// Score in percent.
    pub score: i32,
    /// Number of questions.
    pub total: i32,
    /// Pass mark in percent.
    pub pass_mark: i32,
    /// Passed.
    pub passed: bool,
    /// Correct answers.
    pub correct: i32,
    /// Wrong or missing answers.
    pub wrong: i32,
    /// Time used.
    pub duration_seconds: i64,
    /// Per question.
    pub review: Vec<ReviewItem>,
    /// KUBE points for this attempt: `null` while pending, `0` when it earns none.
    pub kube_awarded: Option<i64>,
}

async fn result_body(
    state: &AssessmentState,
    attempt: &AttemptRow,
    exam: &ExamRow,
) -> ApiResult<AttemptResult> {
    let (Some(submitted_at), Some(score), Some(total), Some(correct), Some(passed)) = (
        attempt.submitted_at,
        attempt.score_percent,
        attempt.total,
        attempt.correct,
        attempt.passed,
    ) else {
        return Err(ApiError::Conflict(
            "the attempt is not submitted".to_owned(),
        ));
    };
    let kube_awarded = match attempt.passed_event_id {
        Some(event) => state.points.awarded_for(event).await?,
        None => Some(0),
    };
    Ok(AttemptResult {
        attempt_id: attempt.id,
        exam_title: exam.title.clone(),
        score,
        total,
        pass_mark: exam.pass_mark,
        passed,
        correct,
        wrong: total - correct,
        duration_seconds: (submitted_at - attempt.started_at).whole_seconds().max(0),
        review: state
            .db
            .review(attempt)
            .await?
            .into_iter()
            .map(|(question_id, text, correct)| ReviewItem {
                question_id,
                text,
                correct,
            })
            .collect(),
        kube_awarded,
    })
}

/// Grades the attempt (idempotent). Emits `exam.submitted`, and `exam.passed` on the first pass.
#[utoipa::path(
    post, path = "/api/v1/attempts/{id}/submit", tag = "assessment",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Attempt id")),
    responses(
        (status = 200, description = "Result", body = AttemptResult),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such attempt of the caller", body = Problem, content_type = PROBLEM),
    )
)]
async fn submit(
    State(state): State<AssessmentState>,
    user: AuthUser,
    ApiPath(attempt_id): ApiPath<Uuid>,
) -> ApiResult<Json<AttemptResult>> {
    let (_, exam) = state.own_attempt(user.id, attempt_id).await?;
    let attempt = state.db.submit(attempt_id, &exam).await?;
    Ok(Json(result_body(&state, &attempt, &exam).await?))
}

/// Result of a submitted attempt.
#[utoipa::path(
    get, path = "/api/v1/attempts/{id}/result", tag = "assessment",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Attempt id")),
    responses(
        (status = 200, description = "Result", body = AttemptResult),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such attempt of the caller", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Not submitted yet", body = Problem, content_type = PROBLEM),
    )
)]
async fn result(
    State(state): State<AssessmentState>,
    user: AuthUser,
    ApiPath(attempt_id): ApiPath<Uuid>,
) -> ApiResult<Json<AttemptResult>> {
    let (attempt, exam) = state.own_attempt(user.id, attempt_id).await?;
    Ok(Json(result_body(&state, &attempt, &exam).await?))
}
