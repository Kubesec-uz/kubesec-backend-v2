//! Live lessons for learners, and for teachers their own ones. Administrators use
//! `/admin/live` (admin module), where every change is audited.

use std::collections::HashMap;
use std::sync::Arc;

use accounts::app::AccountsQueries;
use axum::Json;
use axum::extract::{FromRequestParts, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use classroom::app::ClassroomQueries;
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
use crate::domain::{JoinDenial, LectureState, LiveAccess, LiveProviderKind, Transition};
use crate::provider::{JoinKind, Participant};

const PROBLEM: &str = "application/problem+json";
/// Realm role that may plan live lessons.
const TEACHER_ROLE: &str = "teacher";

/// State of the live routes.
#[derive(Clone)]
pub struct LiveState {
    db: PgLive,
    accounts: Arc<dyn AccountsQueries>,
    #[allow(dead_code)]
    classroom: Arc<dyn ClassroomQueries>,
}

impl std::fmt::Debug for LiveState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveState").finish_non_exhaustive()
    }
}

impl LiveState {
    /// State over the schedule, the teachers' names (accounts) and class membership (classroom).
    pub fn new(
        db: PgLive,
        accounts: Arc<dyn AccountsQueries>,
        classroom: Arc<dyn ClassroomQueries>,
    ) -> Self {
        Self {
            db,
            accounts,
            classroom,
        }
    }

    /// The schedule (provider callbacks, `super::providers`).
    pub(super) fn db(&self) -> &PgLive {
        &self.db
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
        .routes(routes!(set_reminder, drop_reminder))
        .routes(routes!(studio))
        .routes(routes!(stream_key))
        .routes(routes!(rotate_stream_key))
        .routes(routes!(attendance))
        .merge(super::chat::router())
        .merge(super::providers::router())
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
    /// Description.
    pub description: Option<String>,
    /// The class it is for.
    pub class_id: Option<Uuid>,
    /// The class name.
    pub class_name: Option<String>,
    /// The course it belongs to.
    pub course_id: Option<Uuid>,
    /// Who may watch.
    pub access: LiveAccess,
    /// Whether it is recorded.
    pub record: bool,
    /// Whether the page has a chat.
    pub chat: bool,
    /// Whether questions need the teacher's approval.
    pub moderate_questions: bool,
    /// Sockets connected now (on air only).
    pub viewers: Option<i32>,
    /// The recording (state `recording_ready`); watch it on our page, never link it elsewhere.
    pub recording_url: Option<String>,
    /// What the caller may do.
    pub viewer: LiveViewer,
}

/// What the caller may do with a live lesson.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LiveViewer {
    /// Whether the caller may watch the lesson (join when on air, the recording afterwards).
    pub can_watch: bool,
    /// Why not; `null` when allowed.
    pub denial: Option<JoinDenial>,
    /// Whether the caller set a reminder.
    pub reminder: bool,
    /// Whether the caller may moderate the chat and questions (its teacher, administrators).
    pub can_moderate: bool,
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
            description: None,
            class_id: None,
            class_name: None,
            course_id: None,
            access: LiveAccess::SignedIn,
            record: true,
            chat: true,
            moderate_questions: true,
            viewers: None,
            recording_url: None,
            viewer: LiveViewer {
                can_watch: true,
                denial: None,
                reminder: false,
                can_moderate: lecture.teacher_id == viewer,
            },
        }
    }
}

/// Which part of the schedule.
#[derive(Debug, Clone, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[allow(dead_code)] // Step 12 contract: read once the handlers are built.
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
    /// Only lessons of this class (members and administrators).
    #[serde(default, rename = "classId")]
    pub class_id: Option<Uuid>,
    /// Only lessons of this course.
    #[serde(default, rename = "courseId")]
    pub course_id: Option<Uuid>,
    /// Only lessons in this state.
    #[serde(default)]
    pub state: Option<LectureState>,
    /// Only the caller's own lessons (teachers).
    #[serde(default)]
    pub mine: Option<bool>,
}

/// The schedule, earliest first. Cancelled lessons are shown to their teacher only; `class`
/// lessons only to members of their class (and administrators).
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

/// One live lesson. Anyone may read it (signed out too): `viewer` says whether the caller may
/// watch.
#[utoipa::path(
    get, path = "/api/v1/live/{id}", tag = "live", operation_id = "get_live_lesson",
    security((), ("bearer" = [])),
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
    /// When a personal address stops working (RFC 3339); `null` when it does not expire.
    pub expires_at: Option<String>,
}

/// How the caller gets into a lesson that is on air. Its teacher gets in as the host. The access
/// rule is checked first: `public` lets signed-out callers in, `class` only members.
#[utoipa::path(
    get, path = "/api/v1/live/{id}/join", tag = "live", operation_id = "join_live_lesson",
    security((), ("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "The address for this caller", body = LiveJoin),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "The access rule does not let the caller in", body = Problem, content_type = PROBLEM),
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
        expires_at: None,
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

// ---------------------------------------------------------------------------------------------
// Step 12 contract: reminders, the teacher's studio, attendance.

fn not_built<T>() -> ApiResult<T> {
    Err(ApiError::NotImplemented("live lessons, step 12".to_owned()))
}

/// Sets a reminder: the caller is notified when the lesson goes on air.
#[utoipa::path(
    put, path = "/api/v1/live/{id}/reminder", tag = "live", operation_id = "set_live_reminder",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 204, description = "Set (or was set)"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "The access rule does not let the caller in", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The lesson is not scheduled any more", body = Problem, content_type = PROBLEM),
    )
)]
async fn set_reminder(_user: AuthUser) -> ApiResult<StatusCode> {
    not_built()
}

/// Removes the caller's reminder.
#[utoipa::path(
    delete, path = "/api/v1/live/{id}/reminder", tag = "live", operation_id = "drop_live_reminder",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 204, description = "Removed (or there was none)"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
    )
)]
async fn drop_reminder(_user: AuthUser) -> ApiResult<StatusCode> {
    not_built()
}

/// Where the stream goes, without the key.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudioIngest {
    /// Server address for the streaming software, e.g. `rtmps://…`.
    pub server_url: String,
    /// Backup server address.
    pub backup_server_url: Option<String>,
    /// From when the assigned teacher may read the key: 30 minutes before the start (RFC 3339).
    pub key_available_from: String,
    /// Whether the caller may read the key now.
    pub key_available: bool,
}

/// Numbers of a lesson.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LiveStats {
    /// Sockets connected now.
    pub viewers: i32,
    /// Most sockets at once.
    pub peak_viewers: i32,
    /// Seconds on air so far (or in total).
    pub duration_sec: i64,
    /// Questions asked.
    pub questions: i32,
    /// Questions waiting for approval.
    pub pending_questions: i32,
}

/// The teacher's studio ("Efir studiyasi").
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LiveStudio {
    /// The lesson.
    pub lesson: LiveLesson,
    /// Streaming software settings; `null` for providers without a stream (BigBlueButton: the
    /// teacher joins as moderator with `GET /live/{id}/join`).
    pub ingest: Option<StudioIngest>,
    /// Numbers.
    pub stats: LiveStats,
}

/// The teacher's studio of a lesson (its teacher and administrators).
#[utoipa::path(
    get, path = "/api/v1/live/{id}/studio", tag = "live", operation_id = "get_live_studio",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "The studio", body = LiveStudio),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not its teacher or an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The provider is not available", body = Problem, content_type = PROBLEM),
    )
)]
async fn studio(_user: AuthUser) -> ApiResult<Json<LiveStudio>> {
    not_built()
}

/// A stream key. Never cache, log or store it in the browser.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StreamKey {
    /// Server address.
    pub server_url: String,
    /// Backup server address.
    pub backup_server_url: Option<String>,
    /// The key.
    pub stream_key: String,
}

impl std::fmt::Debug for StreamKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamKey")
            .field("server_url", &self.server_url)
            .finish_non_exhaustive()
    }
}

/// Reveals the stream key: the assigned teacher only, from 30 minutes before the start until the
/// lesson ends. Answered with `Cache-Control: no-store`.
#[utoipa::path(
    post, path = "/api/v1/live/{id}/stream-key", tag = "live", operation_id = "reveal_live_stream_key",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "The key", body = StreamKey),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not the assigned teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Too early, ended, or a provider without a stream", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The provider is not available", body = Problem, content_type = PROBLEM),
    )
)]
async fn stream_key(_user: AuthUser) -> ApiResult<Json<StreamKey>> {
    not_built()
}

/// Replaces the stream key (same rules as revealing it); the old key stops working.
#[utoipa::path(
    post, path = "/api/v1/live/{id}/stream-key/rotate", tag = "live", operation_id = "rotate_live_stream_key",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "The new key", body = StreamKey),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not the assigned teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Too early, on air, ended, or a provider without a stream", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The provider is not available", body = Problem, content_type = PROBLEM),
    )
)]
async fn rotate_stream_key(_user: AuthUser) -> ApiResult<Json<StreamKey>> {
    not_built()
}

/// Which class.
#[derive(Debug, Clone, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[allow(dead_code)] // Step 12 contract: read once the handlers are built.
pub struct AttendanceQuery {
    /// Class id.
    #[serde(rename = "classId")]
    pub class_id: Uuid,
}

/// Attendance of a class's live lessons.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LiveAttendance {
    /// Ended lessons of the class.
    pub lessons: i32,
    /// Average share of students who joined each of them (0–100); `null` without lessons.
    pub average_percent: Option<i32>,
}

/// Attendance of a class's live lessons (teachers of the class, administrators). A student
/// attended when they joined while the lesson was on air.
#[utoipa::path(
    get, path = "/api/v1/live/attendance", tag = "live", operation_id = "get_live_attendance",
    security(("bearer" = [])),
    params(AttendanceQuery),
    responses(
        (status = 200, description = "Attendance", body = LiveAttendance),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher of the class", body = Problem, content_type = PROBLEM),
    )
)]
async fn attendance(_user: AuthUser) -> ApiResult<Json<LiveAttendance>> {
    not_built()
}
