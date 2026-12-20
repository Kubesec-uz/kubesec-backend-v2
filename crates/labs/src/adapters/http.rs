//! The learner's lab routes (step 13 contract). Every handler is a stub that answers 501 until W1
//! (sessions, limits, events, terminal tickets) and W2 (checks) build it; the paths, bodies and
//! answers below are the contract.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use platform::auth::AuthUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::checks::CheckRuns;
use crate::app::LabsConfig;
use crate::check::{CheckRequest, CheckRun};
use crate::events::LabEvent;
use crate::session::{LabSession, SessionTask, StartSession, TerminalTicket};
use crate::template::EnvironmentKind;

const PROBLEM: &str = "application/problem+json";

/// State of the lab routes.
#[derive(Debug, Clone)]
pub struct LabsState {
    /// Configuration.
    pub config: Arc<LabsConfig>,
    /// Check runs (W2); `None` until wired (those routes then answer 503).
    pub checks: Option<CheckRuns>,
}

impl LabsState {
    /// State over the configuration (the workers add storage and Redis).
    pub fn new(config: LabsConfig) -> Self {
        Self {
            config: Arc::new(config),
            checks: None,
        }
    }

    /// Adds the check runs over the database and Redis (`KUBESEC_REDIS_PREFIX`).
    #[must_use]
    pub fn with_checks(
        mut self,
        pool: sqlx::PgPool,
        redis: redis::aio::ConnectionManager,
        redis_prefix: &str,
    ) -> Self {
        let per_minute = self.config.defaults.check_runs_per_minute;
        self.checks = Some(CheckRuns::new(pool, redis, redis_prefix, per_minute));
        self
    }

    fn checks(&self) -> ApiResult<&CheckRuns> {
        self.checks
            .as_ref()
            .ok_or_else(|| ApiError::Unavailable("lab checks are not configured".to_owned()))
    }
}

/// The lab routes (OpenAPI-annotated).
pub fn router() -> OpenApiRouter<LabsState> {
    OpenApiRouter::new()
        .routes(routes!(lesson_labs))
        .routes(routes!(lab_playgrounds))
        .routes(routes!(start_lab_session))
        .routes(routes!(my_lab_sessions))
        .routes(routes!(lab_session))
        .routes(routes!(lab_session_events))
        .routes(routes!(extend_lab_session))
        .routes(routes!(stop_lab_session))
        .routes(routes!(run_lab_checks, lab_check_history))
        .routes(routes!(lab_terminal_ticket))
}

fn not_built(what: &str) -> ApiError {
    ApiError::NotImplemented(format!("{what}: step 13 (labs) is being built"))
}

/// A lab of a lesson, before or with a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabCard {
    /// Template id (start a session with it).
    pub template_id: String,
    /// Published version.
    pub template_version: u32,
    /// Title (Uzbek).
    pub title: String,
    /// Description (Uzbek).
    pub description: String,
    /// Environment kind.
    pub kind: EnvironmentKind,
    /// Lowest plan that may start it.
    pub plan: Plan,
    /// Minutes a session lasts before extensions.
    pub ttl_minutes: u32,
    /// Sum of the checks' points.
    pub max_points: u32,
    /// Points needed to pass.
    pub pass_points: u32,
    /// Tasks with their checks (statuses `pending`).
    pub tasks: Vec<SessionTask>,
    /// The caller's live session of this lab, else their latest one.
    pub session: Option<LabSession>,
    /// The lesson is verified by a passed session of this lab.
    pub passed: bool,
}

/// A playground on `/play`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaygroundCard {
    /// Template id.
    pub template_id: String,
    /// Title.
    pub title: String,
    /// Description.
    pub description: String,
    /// Kind (`linux` ones are the board's "servers").
    pub kind: EnvironmentKind,
    /// Filter group ("Kubernetes", "Xavfsizlik", …).
    pub category: Option<String>,
    /// Lowest plan that may start it.
    pub plan: Plan,
    /// Minutes a session lasts before extensions.
    pub ttl_minutes: u32,
}

/// Filter of the caller's sessions.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MySessionsQuery {
    /// Only live sessions (`queued` to `failed`).
    #[serde(default)]
    pub live: bool,
}

/// The labs of a lesson (a lab lesson has one; the list leaves room for more).
#[utoipa::path(
    get, path = "/api/v1/lessons/{id}/labs", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Lesson id")),
    responses(
        (status = 200, description = "Labs of the lesson", body = Vec<LabCard>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 402, description = "The caller's plan does not include the course", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson, or not enrolled in its course", body = Problem, content_type = PROBLEM),
    )
)]
async fn lesson_labs(
    State(_state): State<LabsState>,
    _user: AuthUser,
    ApiPath(_id): ApiPath<Uuid>,
) -> ApiResult<Json<Vec<LabCard>>> {
    Err(not_built("lesson labs"))
}

/// The playgrounds the caller may start (published playground templates).
#[utoipa::path(
    get, path = "/api/v1/labs/playgrounds", tag = "labs",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Playgrounds", body = Vec<PlaygroundCard>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
async fn lab_playgrounds(
    State(_state): State<LabsState>,
    _user: AuthUser,
) -> ApiResult<Json<Vec<PlaygroundCard>>> {
    Err(not_built("playgrounds"))
}

/// Starts a session: `provisioning` at once (or from the warm pool), `queued` when every pool is
/// full. Needs a confirmed e-mail address.
#[utoipa::path(
    post, path = "/api/v1/labs/sessions", tag = "labs",
    security(("bearer" = [])),
    request_body = StartSession,
    responses(
        (status = 201, description = "Session created (state `provisioning` or `queued`)", body = LabSession),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 402, description = "The caller's plan does not include the template or the course", body = Problem, content_type = PROBLEM),
        (status = 403, description = "The caller's e-mail is not confirmed (`email-unverified`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such published template or lab lesson, or not enrolled", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The caller already has a live session (GET /me/labs/sessions?live=true)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "The lesson's lab is another template, or a lesson is missing", body = Problem, content_type = PROBLEM),
        (status = 429, description = "The caller's lab minutes for today are used up", body = Problem, content_type = PROBLEM),
        (status = 503, description = "New sessions are paused, or the queue is full", body = Problem, content_type = PROBLEM),
    )
)]
async fn start_lab_session(
    State(_state): State<LabsState>,
    _user: AuthUser,
    ApiJson(_body): ApiJson<StartSession>,
) -> ApiResult<(StatusCode, Json<LabSession>)> {
    Err(not_built("start a session"))
}

/// The caller's sessions, newest first (at most 50).
#[utoipa::path(
    get, path = "/api/v1/me/labs/sessions", tag = "labs",
    security(("bearer" = [])),
    params(MySessionsQuery),
    responses(
        (status = 200, description = "Sessions", body = Vec<LabSession>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
async fn my_lab_sessions(
    State(_state): State<LabsState>,
    _user: AuthUser,
    ApiQuery(_query): ApiQuery<MySessionsQuery>,
) -> ApiResult<Json<Vec<LabSession>>> {
    Err(not_built("my sessions"))
}

/// A session of the caller (administrators: any).
#[utoipa::path(
    get, path = "/api/v1/labs/sessions/{id}", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Session id")),
    responses(
        (status = 200, description = "Session", body = LabSession),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such session of the caller", body = Problem, content_type = PROBLEM),
    )
)]
async fn lab_session(
    State(_state): State<LabsState>,
    _user: AuthUser,
    ApiPath(_id): ApiPath<Uuid>,
) -> ApiResult<Json<LabSession>> {
    Err(not_built("a session"))
}

/// The session's events (Server-Sent Events; `crate::events` has the wire format). The body
/// schema is one event's `data`.
#[utoipa::path(
    get, path = "/api/v1/labs/sessions/{id}/events", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Session id")),
    responses(
        (status = 200, description = "Event stream: `event: <kind>`, `data: <LabEvent>`", body = LabEvent, content_type = "text/event-stream"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such session of the caller", body = Problem, content_type = PROBLEM),
    )
)]
async fn lab_session_events(
    State(_state): State<LabsState>,
    _user: AuthUser,
    ApiPath(_id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    Err(not_built("session events"))
}

/// Adds the template's `extend_minutes` to the expiry (up to `max_extends` times and the caller's
/// daily minutes). A passed session cannot be extended (D-127).
#[utoipa::path(
    post, path = "/api/v1/labs/sessions/{id}/extend", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Session id")),
    responses(
        (status = 200, description = "Session with the new expiry", body = LabSession),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such session of the caller", body = Problem, content_type = PROBLEM),
        (status = 409, description = "No extensions left, the session passed, or it is not usable", body = Problem, content_type = PROBLEM),
        (status = 429, description = "The caller's lab minutes for today are used up", body = Problem, content_type = PROBLEM),
    )
)]
async fn extend_lab_session(
    State(_state): State<LabsState>,
    _user: AuthUser,
    ApiPath(_id): ApiPath<Uuid>,
) -> ApiResult<Json<LabSession>> {
    Err(not_built("extend"))
}

/// Stops the session and removes its environment (a queued one leaves the queue). Stopping an
/// ended session answers it unchanged.
#[utoipa::path(
    post, path = "/api/v1/labs/sessions/{id}/stop", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Session id")),
    responses(
        (status = 200, description = "Session (`stopped`, or as it ended)", body = LabSession),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such session of the caller", body = Problem, content_type = PROBLEM),
    )
)]
async fn stop_lab_session(
    State(_state): State<LabsState>,
    _user: AuthUser,
    ApiPath(_id): ApiPath<Uuid>,
) -> ApiResult<Json<LabSession>> {
    Err(not_built("stop"))
}

/// Runs every check of the session (state `ready` or `failed`). Results arrive as events and in
/// the run; a pass verifies the lesson (`lesson.completed`, `verified: true`).
#[utoipa::path(
    post, path = "/api/v1/labs/sessions/{id}/checks", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Session id")),
    request_body = CheckRequest,
    responses(
        (status = 202, description = "Run queued", body = CheckRun),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such session of the caller", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Not `ready` or `failed` (a run is going on, passed, or ended), or a playground", body = Problem, content_type = PROBLEM),
        (status = 422, description = "An answer for an unknown check, or longer than 500 characters", body = Problem, content_type = PROBLEM),
        (status = 429, description = "Too many runs this minute", body = Problem, content_type = PROBLEM),
    )
)]
async fn run_lab_checks(
    State(state): State<LabsState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<CheckRequest>,
) -> ApiResult<(StatusCode, Json<CheckRun>)> {
    let run = state.checks()?.queue(user.id, id, body.answers).await?;
    Ok((StatusCode::ACCEPTED, Json(run)))
}

/// The session's check runs, newest first.
#[utoipa::path(
    get, path = "/api/v1/labs/sessions/{id}/checks", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Session id")),
    responses(
        (status = 200, description = "Check runs", body = Vec<CheckRun>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such session of the caller", body = Problem, content_type = PROBLEM),
    )
)]
async fn lab_check_history(
    State(state): State<LabsState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<Vec<CheckRun>>> {
    let runs = state.checks()?.history(user.id, id).await?;
    runs.map(Json)
        .ok_or_else(|| ApiError::not_found("lab session"))
}

/// A single-use ticket for the terminal socket (60 s; `crate::terminal` has the protocol).
/// Administrators get a read-only ticket for any session.
#[utoipa::path(
    post, path = "/api/v1/labs/sessions/{id}/terminal", tag = "labs",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Session id")),
    responses(
        (status = 200, description = "Ticket", body = TerminalTicket),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such session of the caller", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The session is not usable (not ready yet, or ended)", body = Problem, content_type = PROBLEM),
        (status = 429, description = "Too many terminal tickets this minute", body = Problem, content_type = PROBLEM),
    )
)]
async fn lab_terminal_ticket(
    State(_state): State<LabsState>,
    _user: AuthUser,
    ApiPath(_id): ApiPath<Uuid>,
) -> ApiResult<Json<TerminalTicket>> {
    Err(not_built("terminal ticket"))
}
