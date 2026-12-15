//! Live lessons for learners, and for teachers their own ones. Administrators use
//! `/admin/live` (admin module), where every change is audited.

use std::collections::HashMap;
use std::sync::Arc;

use accounts::app::AccountsQueries;
use axum::Json;
use axum::extract::{FromRequestParts, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use platform::auth::AuthUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::db::PgLive;
use crate::app::{Lecture, LectureDraft, LecturePatch, LiveAdmin, Period};
use crate::domain::{LectureState, LiveProviderKind, Transition};
use crate::provider::{JoinKind, Participant};

const PROBLEM: &str = "application/problem+json";
/// Realm role that may plan live lessons.
const TEACHER_ROLE: &str = "teacher";

/// State of the live routes.
#[derive(Clone)]
pub struct LiveState {
    db: PgLive,
    accounts: Arc<dyn AccountsQueries>,
}

impl std::fmt::Debug for LiveState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveState").finish_non_exhaustive()
    }
}

impl LiveState {
    /// State over the schedule and the teachers' names (accounts).
    pub fn new(db: PgLive, accounts: Arc<dyn AccountsQueries>) -> Self {
        Self { db, accounts }
    }

    async fn names(&self, mut ids: Vec<Uuid>) -> anyhow::Result<HashMap<Uuid, String>> {
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let profiles = self.accounts.profiles(&ids).await?;
        Ok(profiles
            .into_iter()
            .map(|p| (p.id, p.display_name))
            .collect())
    }

    async fn lecture(&self, id: Uuid) -> ApiResult<Lecture> {
        self.db
            .lecture(id)
            .await?
            .ok_or_else(|| ApiError::not_found("live lesson"))
    }

    /// The lesson, if it belongs to this teacher.
    async fn own(&self, teacher: &Teacher, id: Uuid) -> ApiResult<Lecture> {
        let lecture = self.lecture(id).await?;
        if lecture.teacher_id != teacher.0.id {
            return Err(ApiError::Forbidden);
        }
        Ok(lecture)
    }

    async fn shown(&self, id: Uuid, viewer: Uuid) -> ApiResult<Json<LiveLesson>> {
        let lecture = self.lecture(id).await?;
        let names = self.names(vec![lecture.teacher_id]).await?;
        Ok(Json(LiveLesson::new(lecture, viewer, &names)))
    }
}

/// A caller with the realm role `teacher`.
struct Teacher(AuthUser);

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

/// The live routes (OpenAPI-annotated).
pub fn router() -> OpenApiRouter<LiveState> {
    OpenApiRouter::new()
        .routes(routes!(schedule, plan))
        .routes(routes!(providers))
        .routes(routes!(lesson, change))
        .routes(routes!(start))
        .routes(routes!(end))
        .routes(routes!(cancel))
        .routes(routes!(join))
        .routes(routes!(recording))
}

/// A live lesson.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LiveLesson {
    /// Id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// The teacher's display name; `null` if the profile is gone.
    pub teacher_name: Option<String>,
    /// Whether the caller is its teacher.
    pub mine: bool,
    /// Planned start (RFC 3339).
    pub starts_at: String,
    /// Planned length in minutes.
    pub duration_min: i32,
    /// State.
    pub state: LectureState,
    /// Where it is broadcast.
    pub provider: LiveProviderKind,
    /// When it went on air (RFC 3339).
    pub started_at: Option<String>,
    /// When it ended (RFC 3339).
    pub ended_at: Option<String>,
}

impl LiveLesson {
    fn new(lecture: Lecture, viewer: Uuid, names: &HashMap<Uuid, String>) -> Self {
        Self {
            id: lecture.id,
            title: lecture.title,
            teacher_name: names.get(&lecture.teacher_id).cloned(),
            mine: lecture.teacher_id == viewer,
            starts_at: rfc3339(lecture.starts_at),
            duration_min: lecture.duration_min,
            state: lecture.state,
            provider: lecture.provider,
            started_at: lecture.started_at.map(rfc3339),
            ended_at: lecture.ended_at.map(rfc3339),
        }
    }
}

/// Which part of the schedule.
#[derive(Debug, Clone, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ScheduleQuery {
    /// First start time (RFC 3339; default: yesterday).
    #[serde(default, with = "time::serde::rfc3339::option")]
    #[param(value_type = Option<String>, format = DateTime)]
    pub from: Option<OffsetDateTime>,
    /// Start times before this one (RFC 3339; default: 31 days ahead; at most 366 days after
    /// `from`).
    #[serde(default, with = "time::serde::rfc3339::option")]
    #[param(value_type = Option<String>, format = DateTime)]
    pub to: Option<OffsetDateTime>,
}

/// The schedule, earliest first. Cancelled lessons are shown to their teacher only.
#[utoipa::path(
    get, path = "/api/v1/live", tag = "live", operation_id = "list_live_lessons",
    security(("bearer" = [])),
    params(ScheduleQuery),
    responses(
        (status = 200, description = "Live lessons", body = Vec<LiveLesson>),
        (status = 400, description = "Malformed time", body = Problem, content_type = PROBLEM),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid period", body = Problem, content_type = PROBLEM),
    )
)]
async fn schedule(
    State(state): State<LiveState>,
    user: AuthUser,
    ApiQuery(query): ApiQuery<ScheduleQuery>,
) -> ApiResult<Json<Vec<LiveLesson>>> {
    let period = Period::new(query.from, query.to, 1, 31)?;
    let mut lectures = state.db.lectures(period).await?;
    lectures.retain(|l| l.state != LectureState::Cancelled || l.teacher_id == user.id);
    let names = state
        .names(lectures.iter().map(|l| l.teacher_id).collect())
        .await?;
    Ok(Json(
        lectures
            .into_iter()
            .map(|l| LiveLesson::new(l, user.id, &names))
            .collect(),
    ))
}

/// One live lesson.
#[utoipa::path(
    get, path = "/api/v1/live/{id}", tag = "live", operation_id = "get_live_lesson",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "The lesson", body = LiveLesson),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
    )
)]
async fn lesson(
    State(state): State<LiveState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LiveLesson>> {
    state.shown(id, user.id).await
}

/// How to get into a live lesson.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LiveJoin {
    /// Show the address in a frame, or open it as a page.
    pub kind: JoinKind,
    /// The address. It may be personal: do not store or share it.
    pub url: String,
}

/// How the caller gets into a lesson that is on air. Its teacher gets in as the host.
#[utoipa::path(
    get, path = "/api/v1/live/{id}/join", tag = "live", operation_id = "join_live_lesson",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "The address for this caller", body = LiveJoin),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The lesson is not on air", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The provider is not available", body = Problem, content_type = PROBLEM),
    )
)]
async fn join(
    State(state): State<LiveState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LiveJoin>> {
    let lecture = state.lecture(id).await?;
    let (LectureState::Live, Some(session)) = (lecture.state, &lecture.provider_session_id) else {
        return Err(ApiError::Conflict("the lesson is not on air".to_owned()));
    };
    let name = state.names(vec![user.id]).await?.remove(&user.id);
    let participant = Participant {
        user: user.id,
        name: name.or(user.name).unwrap_or_default(),
        host: lecture.teacher_id == user.id,
    };
    let provider = state.db.provider(lecture.provider)?;
    let join = provider.join(session, &participant).await?;
    Ok(Json(LiveJoin {
        kind: join.kind,
        url: join.url,
    }))
}

/// The recording of a live lesson.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LiveRecording {
    /// Its address; `null` while the provider has none.
    pub url: Option<String>,
}

/// The recording of a lesson that has ended.
#[utoipa::path(
    get, path = "/api/v1/live/{id}/recording", tag = "live",
    operation_id = "get_live_recording",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "The recording, if there is one", body = LiveRecording),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The lesson has not ended", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The provider is not available", body = Problem, content_type = PROBLEM),
    )
)]
async fn recording(
    State(state): State<LiveState>,
    _user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LiveRecording>> {
    let lecture = state.lecture(id).await?;
    let (LectureState::Ended, Some(session)) = (lecture.state, &lecture.provider_session_id) else {
        return Err(ApiError::Conflict("the lesson has not ended".to_owned()));
    };
    let url = state
        .db
        .provider(lecture.provider)?
        .recording(session)
        .await?;
    Ok(Json(LiveRecording { url }))
}

/// A provider that a teacher can choose.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LiveProviderOption {
    /// The provider.
    pub provider: LiveProviderKind,
    /// Whether this server can use it.
    pub available: bool,
}

/// Every provider, and whether this server can use it.
pub fn provider_options(live: &dyn LiveAdmin) -> Vec<LiveProviderOption> {
    let available = live.providers();
    LiveProviderKind::ALL
        .iter()
        .map(|provider| LiveProviderOption {
            provider: *provider,
            available: available.contains(provider),
        })
        .collect()
}

/// The providers to choose from (teachers).
#[utoipa::path(
    get, path = "/api/v1/live/providers", tag = "live", operation_id = "list_live_providers",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Providers", body = Vec<LiveProviderOption>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
    )
)]
async fn providers(
    State(state): State<LiveState>,
    _teacher: Teacher,
) -> Json<Vec<LiveProviderOption>> {
    Json(provider_options(&state.db))
}

/// Plans a live lesson of the calling teacher.
#[utoipa::path(
    post, path = "/api/v1/live", tag = "live", operation_id = "create_live_lesson",
    security(("bearer" = [])),
    request_body = LectureDraft,
    responses(
        (status = 201, description = "Planned", body = LiveLesson),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field, or a provider that this server does not have", body = Problem, content_type = PROBLEM),
    )
)]
async fn plan(
    State(state): State<LiveState>,
    Teacher(teacher): Teacher,
    ApiJson(body): ApiJson<LectureDraft>,
) -> ApiResult<(StatusCode, Json<LiveLesson>)> {
    let mut tx = state.db.begin().await?;
    let id = state.db.create_lecture(&mut tx, teacher.id, &body).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, state.shown(id, teacher.id).await?))
}

/// Changes an own lesson that has not started.
#[utoipa::path(
    patch, path = "/api/v1/live/{id}", tag = "live", operation_id = "update_live_lesson",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    request_body = LecturePatch,
    responses(
        (status = 200, description = "Changed", body = LiveLesson),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher, or another teacher's lesson", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The lesson has started or is cancelled, or its provider is fixed", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field, or a provider that this server does not have", body = Problem, content_type = PROBLEM),
    )
)]
async fn change(
    State(state): State<LiveState>,
    teacher: Teacher,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<LecturePatch>,
) -> ApiResult<Json<LiveLesson>> {
    state.own(&teacher, id).await?;
    let mut tx = state.db.begin().await?;
    state.db.update_lecture(&mut tx, id, &body).await?;
    tx.commit().await?;
    state.shown(id, teacher.0.id).await
}

async fn step(
    state: &LiveState,
    teacher: &Teacher,
    id: Uuid,
    step: Transition,
) -> ApiResult<Json<LiveLesson>> {
    state.own(teacher, id).await?;
    state.db.at_provider(id, step).await?;
    let mut tx = state.db.begin().await?;
    state.db.record(&mut tx, id, step).await?;
    tx.commit().await?;
    state.shown(id, teacher.0.id).await
}

/// Goes on air with an own lesson. Creates its session at the provider first.
#[utoipa::path(
    post, path = "/api/v1/live/{id}/start", tag = "live", operation_id = "start_live_lesson",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "On air", body = LiveLesson),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher, or another teacher's lesson", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The lesson is not scheduled, or the provider refused", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The provider is not available; try again", body = Problem, content_type = PROBLEM),
    )
)]
async fn start(
    State(state): State<LiveState>,
    teacher: Teacher,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LiveLesson>> {
    step(&state, &teacher, id, Transition::Start).await
}

/// Ends an own lesson for everybody.
#[utoipa::path(
    post, path = "/api/v1/live/{id}/end", tag = "live", operation_id = "end_live_lesson",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "Ended", body = LiveLesson),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher, or another teacher's lesson", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The lesson is not on air, or the provider refused", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The provider is not available; try again", body = Problem, content_type = PROBLEM),
    )
)]
async fn end(
    State(state): State<LiveState>,
    teacher: Teacher,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LiveLesson>> {
    step(&state, &teacher, id, Transition::End).await
}

/// Calls off an own lesson that has not started.
#[utoipa::path(
    post, path = "/api/v1/live/{id}/cancel", tag = "live", operation_id = "cancel_live_lesson",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "Cancelled", body = LiveLesson),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher, or another teacher's lesson", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The lesson is not scheduled, or the provider refused", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The provider is not available; try again", body = Problem, content_type = PROBLEM),
    )
)]
async fn cancel(
    State(state): State<LiveState>,
    teacher: Teacher,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LiveLesson>> {
    step(&state, &teacher, id, Transition::Cancel).await
}
