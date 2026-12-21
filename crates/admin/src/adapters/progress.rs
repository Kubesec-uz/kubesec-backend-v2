//! Learner progress: the single-lesson override.

use axum::extract::State;
use axum::http::StatusCode;
use learning::app::Verification;
use learning::domain::Verifier;
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath};
use platform::outbox::Actor;
use serde_json::json;
use uuid::Uuid;

use super::http::{AdminState, PROBLEM, Reason, clean_reason};

/// Marks one lesson of one learner completed and verified, with the same effects as finishing it
/// (points, course completion, certificate). For labs the checker cannot judge yet and for
/// support cases. The reason goes to the audit log.
#[utoipa::path(
    post, path = "/api/v1/admin/users/{id}/lessons/{lesson_id}/complete", tag = "admin",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "User id"),
        ("lesson_id" = Uuid, Path, description = "Lesson id"),
    ),
    request_body = Reason,
    responses(
        (status = 204, description = "Completed"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson, or the user is not enrolled in its course", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The lesson already counts as finished", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Missing reason", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn complete_lesson(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath((user, lesson)): ApiPath<(Uuid, Uuid)>,
    ApiJson(body): ApiJson<Reason>,
) -> ApiResult<StatusCode> {
    let reason = clean_reason(&body.reason)?;
    let courses = &state.ports.courses;
    let course_id = courses
        .course_of_lesson(lesson)
        .await?
        .ok_or_else(|| ApiError::not_found(crate::texts::lesson_not_found()))?;
    let course = courses
        .course_by_id(course_id)
        .await?
        .ok_or_else(|| ApiError::not_found(crate::texts::lesson_not_found()))?;
    let mut change = state.db.change(admin.id).await?;
    let outcome = state
        .ports
        .verification
        .verify(
            change.conn(),
            Actor::User { id: admin.id },
            user,
            &course,
            lesson,
            Verifier::Override,
        )
        .await?;
    match outcome {
        Verification::Verified => {
            change
                .commit(
                    "lesson.override",
                    format!("user:{user}"),
                    json!({ "lessonId": lesson, "courseId": course.id, "reason": reason }),
                )
                .await?;
            Ok(StatusCode::NO_CONTENT)
        }
        Verification::AlreadyVerified => {
            Err(ApiError::Conflict(crate::texts::lesson_finished_already()))
        }
        Verification::NotEnrolled => Err(ApiError::not_found(crate::texts::enrollment_not_found())),
        Verification::LessonNotFound => Err(ApiError::not_found(crate::texts::lesson_not_found())),
    }
}
