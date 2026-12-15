//! Lesson quizzes, graded on the server. The client sends answers; passing verifies the lesson in
//! the same transaction.

use axum::Json;
use axum::extract::State;
use learning::app::{LessonVerification, Verification};
use learning::domain::Verifier;
use platform::auth::AuthUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath};
use platform::outbox::Actor;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use catalog::app::CourseOutline;
use catalog::domain::LessonKind;

use super::db::PgAssessment;
use super::http::{AssessmentState, AttemptQuestion, PROBLEM};
use crate::domain::{
    Grade, InvalidAnswers, KeyedQuestion, QUIZ_ATTEMPTS_PER_HOUR, check_answers, grade,
};

/// A quiz.
#[derive(Debug, Clone, Copy)]
pub(crate) struct QuizRow {
    pub id: Uuid,
    pub pass_mark: i32,
}

/// Result of a quiz submission.
#[derive(Debug)]
pub(crate) enum Submission {
    /// Graded; the per-question outcome is in quiz order.
    Graded {
        attempt: Uuid,
        grade: Grade,
        review: Vec<(Uuid, bool)>,
    },
    /// The answers do not fit the quiz; nothing is stored.
    Invalid(InvalidAnswers),
    /// Too many submissions in the last hour.
    TooMany,
}

impl PgAssessment {
    pub(crate) async fn quiz_for_lesson(&self, lesson: Uuid) -> anyhow::Result<Option<QuizRow>> {
        Ok(sqlx::query_as!(
            QuizRow,
            "SELECT id, pass_mark FROM assessment.quizzes WHERE lesson_id = $1",
            lesson
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Submissions so far, whether one passed, and the best score.
    async fn quiz_standing(
        &self,
        user: Uuid,
        quiz: Uuid,
    ) -> anyhow::Result<(i64, bool, Option<i32>)> {
        let r = sqlx::query!(
            r#"
            SELECT count(*) AS "n!", coalesce(bool_or(passed), false) AS "passed!",
                   max(score_percent) AS best
            FROM assessment.quiz_attempts WHERE user_id = $1 AND quiz_id = $2
            "#,
            user,
            quiz
        )
        .fetch_one(&self.pool)
        .await?;
        Ok((r.n, r.passed, r.best))
    }

    /// Grades and stores a submission; a pass verifies the lesson in the same transaction.
    async fn submit_quiz(
        &self,
        user: Uuid,
        course: &CourseOutline,
        lesson: Uuid,
        quiz: QuizRow,
        answers: &[(Uuid, Uuid)],
        verification: &dyn LessonVerification,
    ) -> anyhow::Result<Submission> {
        let mut tx = self.pool.begin().await?;
        // Serialize submissions of one user for one quiz (the hourly limit below).
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended($1::text, 0))",
            format!("assessment:quiz:{user}:{}", quiz.id)
        )
        .execute(&mut *tx)
        .await?;
        let recent = sqlx::query_scalar!(
            r#"
            SELECT count(*) AS "n!" FROM assessment.quiz_attempts
            WHERE user_id = $1 AND quiz_id = $2 AND submitted_at > now() - interval '1 hour'
            "#,
            user,
            quiz.id
        )
        .fetch_one(&mut *tx)
        .await?;
        if recent >= QUIZ_ATTEMPTS_PER_HOUR {
            return Ok(Submission::TooMany);
        }
        let rows = sqlx::query!(
            r#"
            SELECT q.id, o.id AS "option_id?", o.is_correct AS "is_correct?"
            FROM assessment.questions q
            LEFT JOIN assessment.options o ON o.question_id = q.id
            WHERE q.quiz_id = $1
            ORDER BY q.position, q.id
            "#,
            quiz.id
        )
        .fetch_all(&mut *tx)
        .await?;
        let mut questions: Vec<KeyedQuestion> = Vec::new();
        for r in rows {
            if questions.last().is_none_or(|q| q.id != r.id) {
                questions.push(KeyedQuestion {
                    id: r.id,
                    options: Vec::new(),
                });
            }
            if let (Some(id), Some(correct), Some(q)) =
                (r.option_id, r.is_correct, questions.last_mut())
            {
                q.options.push((id, correct));
            }
        }
        let review = match check_answers(&questions, answers) {
            Ok(review) => review,
            Err(e) => return Ok(Submission::Invalid(e)),
        };
        let correct = review.iter().filter(|(_, right)| *right).count();
        let g = grade(
            i32::try_from(correct)?,
            i32::try_from(review.len())?,
            quiz.pass_mark,
        );
        let attempt = Uuid::now_v7();
        let sent: serde_json::Map<String, serde_json::Value> = answers
            .iter()
            .map(|(q, o)| (q.to_string(), serde_json::json!(o)))
            .collect();
        sqlx::query!(
            r#"
            INSERT INTO assessment.quiz_attempts
              (id, user_id, quiz_id, answers, correct, total, score_percent, passed)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
            attempt,
            user,
            quiz.id,
            serde_json::Value::Object(sent),
            g.correct,
            g.total,
            g.score_percent,
            g.passed
        )
        .execute(&mut *tx)
        .await?;
        if g.passed {
            let outcome = verification
                .verify(
                    &mut tx,
                    Actor::User { id: user },
                    user,
                    course,
                    lesson,
                    Verifier::Quiz,
                )
                .await?;
            anyhow::ensure!(
                matches!(
                    outcome,
                    Verification::Verified | Verification::AlreadyVerified
                ),
                "the passed quiz could not be verified: {outcome:?}"
            );
        }
        tx.commit().await?;
        Ok(Submission::Graded {
            attempt,
            grade: g,
            review,
        })
    }
}

/// The quiz of a lesson the caller may open.
async fn open_quiz(
    state: &AssessmentState,
    user: Uuid,
    lesson: Uuid,
) -> ApiResult<(CourseOutline, QuizRow)> {
    let missing = || ApiError::not_found("quiz");
    let course_id = state
        .catalog
        .course_of_lesson(lesson)
        .await?
        .ok_or_else(missing)?;
    let course = state
        .catalog
        .course_by_id(course_id)
        .await?
        .filter(CourseOutline::is_published)
        .filter(|c| {
            c.lessons()
                .any(|(_, l)| l.id == lesson && l.kind == LessonKind::Quiz)
        })
        .ok_or_else(missing)?;
    state.check_access(user, &course).await?;
    let quiz = state
        .db
        .quiz_for_lesson(lesson)
        .await?
        .ok_or_else(missing)?;
    Ok((course, quiz))
}

/// A lesson's quiz for the caller (without the answers).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Quiz {
    /// Lesson id.
    pub lesson_id: Uuid,
    /// Pass mark in percent.
    pub pass_mark: i32,
    /// Questions in order.
    pub questions: Vec<AttemptQuestion>,
    /// Submissions of the caller so far.
    pub attempts: i64,
    /// Whether the caller passed.
    pub passed: bool,
    /// The caller's best score in percent.
    pub best_score: Option<i32>,
}

/// The quiz of a quiz lesson.
#[utoipa::path(
    get, path = "/api/v1/lessons/{id}/quiz", tag = "assessment",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Lesson id")),
    responses(
        (status = 200, description = "Quiz", body = Quiz),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 402, description = "The caller's plan does not include the course", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such quiz lesson, it has no quiz yet, or not enrolled", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn quiz(
    State(state): State<AssessmentState>,
    user: AuthUser,
    ApiPath(lesson): ApiPath<Uuid>,
) -> ApiResult<Json<Quiz>> {
    let (_, quiz) = open_quiz(&state, user.id, lesson).await?;
    let (attempts, passed, best_score) = state.db.quiz_standing(user.id, quiz.id).await?;
    Ok(Json(Quiz {
        lesson_id: lesson,
        pass_mark: quiz.pass_mark,
        questions: state
            .db
            .questions(quiz.id)
            .await?
            .into_iter()
            .map(AttemptQuestion::from)
            .collect(),
        attempts,
        passed,
        best_score,
    }))
}

/// The answer to one quiz question.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QuizAnswer {
    /// Question.
    pub question_id: Uuid,
    /// Chosen option.
    pub option_id: Uuid,
}

/// Body of `POST /lessons/{id}/quiz/attempts`: answers only. The server computes the score; any
/// other field is refused.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QuizSubmission {
    /// One entry per answered question. Unanswered questions count as wrong.
    pub answers: Vec<QuizAnswer>,
}

/// Whether one question was answered correctly (the correct option is not revealed).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct QuizReviewItem {
    /// Question id.
    pub question_id: Uuid,
    /// Answered correctly.
    pub correct: bool,
}

/// A graded quiz submission.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct QuizResult {
    /// Submission id.
    pub attempt_id: Uuid,
    /// Score in percent.
    pub score: i32,
    /// Correct answers.
    pub correct: i32,
    /// Number of questions.
    pub total: i32,
    /// Pass mark in percent.
    pub pass_mark: i32,
    /// Passed. The first pass completes the lesson.
    pub passed: bool,
    /// Per question, in order.
    pub review: Vec<QuizReviewItem>,
}

fn invalid_answers(e: InvalidAnswers) -> ApiError {
    let message = match e {
        InvalidAnswers::Duplicate(q) => format!("question {q} is answered twice"),
        InvalidAnswers::UnknownQuestion(q) => format!("question {q} is not part of this quiz"),
        InvalidAnswers::UnknownOption(o) => {
            format!("option {o} does not belong to the question")
        }
    };
    ApiError::field("answers", "invalid", message)
}

/// Grades the caller's answers. A pass completes and verifies the lesson (`lesson.completed`, once).
/// Repeating a quiz is allowed, up to 10 submissions an hour.
#[utoipa::path(
    post, path = "/api/v1/lessons/{id}/quiz/attempts", tag = "assessment",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Lesson id")),
    request_body = QuizSubmission,
    responses(
        (status = 200, description = "Graded", body = QuizResult),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 402, description = "The caller's plan does not include the course", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such quiz lesson, it has no quiz yet, or not enrolled", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Unknown fields, or answers that do not fit the quiz", body = Problem, content_type = PROBLEM),
        (status = 429, description = "More than 10 submissions in an hour", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn submit_quiz(
    State(state): State<AssessmentState>,
    user: AuthUser,
    ApiPath(lesson): ApiPath<Uuid>,
    ApiJson(body): ApiJson<QuizSubmission>,
) -> ApiResult<Json<QuizResult>> {
    let (course, quiz) = open_quiz(&state, user.id, lesson).await?;
    let answers: Vec<(Uuid, Uuid)> = body
        .answers
        .iter()
        .map(|a| (a.question_id, a.option_id))
        .collect();
    let submission = state
        .db
        .submit_quiz(
            user.id,
            &course,
            lesson,
            quiz,
            &answers,
            state.verification.as_ref(),
        )
        .await?;
    match submission {
        Submission::Graded {
            attempt,
            grade,
            review,
        } => Ok(Json(QuizResult {
            attempt_id: attempt,
            score: grade.score_percent,
            correct: grade.correct,
            total: grade.total,
            pass_mark: quiz.pass_mark,
            passed: grade.passed,
            review: review
                .into_iter()
                .map(|(question_id, correct)| QuizReviewItem {
                    question_id,
                    correct,
                })
                .collect(),
        })),
        Submission::Invalid(e) => Err(invalid_answers(e)),
        Submission::TooMany => Err(ApiError::TooManyRequests),
    }
}
