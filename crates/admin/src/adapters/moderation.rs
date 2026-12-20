//! Hiding forum threads and comments (D-117, a correction to D-115). Administrators and the realm
//! role `moderator` hide any thread, reply or comment. A teacher hides only comments on a lesson
//! that is assigned to a class they teach, or whose whole course is. Hiding is audited with the
//! right it used. Every other route of the admin API stays administrator-only.

use axum::Json;
use axum::extract::{FromRequestParts, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use community::domain::Target;
use platform::auth::{AuthUser, Authenticator};
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiPath, ApiQuery};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::http::{AdminState, PROBLEM};

/// The realm role that hides any thread, reply or comment, as administrators do.
const MODERATOR_ROLE: &str = "moderator";
/// The realm role of teachers, who hide comments on the lessons of their classes only.
const TEACHER_ROLE: &str = "teacher";

/// What allows a caller to hide something; the audit entry keeps it (`details.as`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Right {
    /// The administrator role (`kubesec-admin` by default).
    Administrator,
    /// The `moderator` realm role.
    Moderator,
    /// A teacher of a class the lesson, or its course, is assigned to.
    ClassTeacher,
}

impl Right {
    fn as_str(self) -> &'static str {
        match self {
            Self::Administrator => "administrator",
            Self::Moderator => "moderator",
            Self::ClassTeacher => "class-teacher",
        }
    }
}

/// A signed-in caller and the realm roles that moderation looks at.
pub(crate) struct Caller {
    user: AuthUser,
    /// Administrator or moderator: may hide anything.
    anything: Option<Right>,
    /// Has the `teacher` realm role (class membership is checked per comment).
    teacher: bool,
}

impl<S: Send + Sync> FromRequestParts<S> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        let admin = parts
            .extensions
            .get::<Authenticator>()
            .map(Authenticator::admin_role)
            .is_some_and(|role| !role.is_empty() && user.has_role(role));
        let anything = if admin {
            Some(Right::Administrator)
        } else if user.has_role(MODERATOR_ROLE) {
            Some(Right::Moderator)
        } else {
            None
        };
        let teacher = user.has_role(TEACHER_ROLE);
        Ok(Self {
            user,
            anything,
            teacher,
        })
    }
}

/// The caller's right to hide comments on `target`, if any.
async fn comment_right(
    state: &AdminState,
    caller: &Caller,
    target: &Target,
) -> anyhow::Result<Option<Right>> {
    if caller.anything.is_some() {
        return Ok(caller.anything);
    }
    let Target::Lesson(lesson) = target else {
        return Ok(None);
    };
    if !caller.teacher {
        return Ok(None);
    }
    let Some(course) = state.ports.courses.course_of_lesson(*lesson).await? else {
        return Ok(None);
    };
    let teaches = state
        .ports
        .classroom
        .teaches_lesson(caller.user.id, course, *lesson)
        .await?;
    Ok(teaches.then_some(Right::ClassTeacher))
}

fn parse_target(raw: &str) -> Result<Target, ApiError> {
    Target::parse(raw).ok_or_else(|| {
        ApiError::field(
            "target",
            "format",
            "target must be article:{slug}, doc:{group}/{slug}, thread:{id} or lesson:{id}",
        )
    })
}

/// Hides a forum thread (moderators and administrators).
#[utoipa::path(
    post, path = "/api/v1/admin/threads/{id}/hide", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Thread id")),
    responses(
        (status = 204, description = "Hidden"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Neither a moderator nor an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such thread, or already hidden", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn hide_thread(
    State(state): State<AdminState>,
    caller: Caller,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let right = caller.anything.ok_or(ApiError::Forbidden)?;
    let mut change = state.db.change(caller.user.id).await?;
    let changed = state
        .ports
        .community
        .hide_thread(change.conn(), id, caller.user.id)
        .await?;
    if !changed {
        return Err(ApiError::not_found("thread"));
    }
    change
        .commit(
            "thread.hide",
            format!("thread:{id}"),
            json!({ "as": right.as_str() }),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Hides a comment: a thread's reply or a comment on an article, docs page or lesson. Moderators
/// and administrators hide any; a teacher only those on a lesson assigned to a class they teach
/// (the lesson itself or its whole course; archived classes do not count).
#[utoipa::path(
    post, path = "/api/v1/admin/comments/{id}/hide", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Comment id")),
    responses(
        (status = 204, description = "Hidden"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not allowed to hide this comment", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such comment, or already hidden", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn hide_comment(
    State(state): State<AdminState>,
    caller: Caller,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    // Callers without any moderating role learn nothing about the comment.
    if caller.anything.is_none() && !caller.teacher {
        return Err(ApiError::Forbidden);
    }
    let target = state
        .ports
        .community
        .comment_target(id)
        .await?
        .ok_or_else(|| ApiError::not_found("comment"))?;
    let right = comment_right(&state, &caller, &target)
        .await?
        .ok_or(ApiError::Forbidden)?;
    let mut change = state.db.change(caller.user.id).await?;
    let changed = state
        .ports
        .community
        .hide_comment(change.conn(), id, caller.user.id)
        .await?;
    if !changed {
        return Err(ApiError::not_found("comment"));
    }
    change
        .commit(
            "comment.hide",
            format!("comment:{id}"),
            json!({
                "as": right.as_str(),
                "on": format!("{}:{}", target.kind(), target.key()),
            }),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Whose comments to ask about.
#[derive(Debug, Clone, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RightsQuery {
    /// `article:{slug}`, `doc:{group}/{slug}`, `thread:{id}` or `lesson:{id}`.
    pub target: String,
}

/// What the caller may do with the comments on a target.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CommentRights {
    /// Whether `POST /api/v1/admin/comments/{id}/hide` would accept the caller for them.
    pub hide: bool,
}

/// Whether the caller may hide the comments on a target, so that pages show "hide" only where it
/// works. Any signed-in user may ask.
#[utoipa::path(
    get, path = "/api/v1/admin/comments/rights", tag = "admin",
    security(("bearer" = [])),
    params(RightsQuery),
    responses(
        (status = 200, description = "The caller's rights", body = CommentRights),
        (status = 400, description = "Missing target", body = Problem, content_type = PROBLEM),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid target", body = Problem, content_type = PROBLEM),
    )
)]
pub(crate) async fn comment_rights(
    State(state): State<AdminState>,
    caller: Caller,
    ApiQuery(query): ApiQuery<RightsQuery>,
) -> ApiResult<Json<CommentRights>> {
    let target = parse_target(&query.target)?;
    let hide = comment_right(&state, &caller, &target).await?.is_some();
    Ok(Json(CommentRights { hide }))
}
