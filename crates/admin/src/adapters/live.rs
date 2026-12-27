//! Live lessons of every teacher. The live module owns them; their video is at a provider.

use ::live::LiveProviderOption;
use ::live::app::{
    HideVideo, Lecture, LectureDraft, LecturePatch, LiveSettings, LiveVideo, LiveVideoAfter,
    LiveVideoChoice, LiveVideoProblem, Period,
};
use ::live::domain::{LectureState, LiveAccess, LiveProviderKind, Transition, VideoAfterLesson};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use platform::auth::{AdminUser, AuthUser};
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::db::Outcome;
use super::http::{AdminState, PROBLEM};

/// A live lesson in the admin app.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminLiveLesson {
    /// Id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// The teacher.
    pub teacher_id: Uuid,
    /// The teacher's display name; `null` if the profile is gone.
    pub teacher_name: Option<String>,
    /// Planned start (RFC 3339).
    pub starts_at: String,
    /// Planned length in minutes.
    pub duration_min: i32,
    /// State.
    pub state: LectureState,
    /// Where it is broadcast.
    pub provider: LiveProviderKind,
    /// The provider's id of the session, once it exists.
    pub provider_session_id: Option<String>,
    /// When it went on air (RFC 3339).
    pub started_at: Option<String>,
    /// When it ended (RFC 3339).
    pub ended_at: Option<String>,
    /// The class it is for.
    pub class_id: Option<Uuid>,
    /// The class name.
    pub class_name: Option<String>,
    /// Who may watch.
    pub access: LiveAccess,
    /// Most viewers at once (after it went on air).
    pub peak_viewers: Option<i32>,
    /// The recording (state `recording_ready`).
    pub recording_url: Option<String>,
    /// What the YouTube video becomes after the lesson; `null` for other providers.
    pub video_after_lesson: Option<LiveVideoAfter>,
}

/// A new live lesson for a teacher.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdminLiveLessonDraft {
    /// The teacher who will broadcast; an existing account.
    pub teacher_id: Uuid,
    /// Title (1–200 characters).
    pub title: String,
    /// Planned start (RFC 3339, in the future).
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub starts_at: OffsetDateTime,
    /// Planned length in minutes (5–600).
    #[schema(minimum = 5, maximum = 600)]
    pub duration_min: i32,
    /// Where it is broadcast; one of the available providers.
    pub provider: LiveProviderKind,
    /// Up to 2000 characters.
    #[serde(default)]
    pub description: Option<String>,
    /// The class it is for (any class).
    #[serde(default)]
    pub class_id: Option<Uuid>,
    /// The course it belongs to.
    #[serde(default)]
    pub course_id: Option<Uuid>,
    /// Who may watch (default `signed_in`); `class` needs `classId`.
    #[serde(default = "signed_in")]
    pub access: LiveAccess,
    /// Record the lesson (default `true`).
    #[serde(default = "yes")]
    pub record: bool,
    /// Chat on the lesson page (default `true`).
    #[serde(default = "yes")]
    pub chat: bool,
    /// Questions need the teacher's approval (default `true`).
    #[serde(default = "yes")]
    pub moderate_questions: bool,
    /// What the YouTube video becomes after the lesson; absent or `null`: the setting.
    #[serde(default)]
    pub video_after_lesson: Option<VideoAfterLesson>,
}

fn signed_in() -> LiveAccess {
    LiveAccess::SignedIn
}

fn yes() -> bool {
    true
}

/// Which part of the schedule.
#[derive(Debug, Clone, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AdminLiveQuery {
    /// First start time (RFC 3339; default: 30 days ago).
    #[serde(default, with = "time::serde::rfc3339::option")]
    #[param(value_type = Option<String>, format = DateTime)]
    pub from: Option<OffsetDateTime>,
    /// Start times before this one (RFC 3339; default: 90 days ahead; at most 366 days after
    /// `from`).
    #[serde(default, with = "time::serde::rfc3339::option")]
    #[param(value_type = Option<String>, format = DateTime)]
    pub to: Option<OffsetDateTime>,
}

async fn shown(state: &AdminState, lectures: Vec<Lecture>) -> ApiResult<Vec<AdminLiveLesson>> {
    let teachers: Vec<Uuid> = lectures.iter().map(|l| l.teacher_id).collect();
    let names = state.names(&teachers).await?;
    let classes: Vec<Uuid> = lectures.iter().filter_map(|l| l.class_id).collect();
    let class_names = state.ports.live.class_names(&classes).await?;
    let default_after = state.ports.live.settings().await?.video_after_lesson;
    Ok(lectures
        .into_iter()
        .map(|l| AdminLiveLesson {
            video_after_lesson: l
                .has_video_privacy()
                .then(|| LiveVideoAfter::new(l.video_after, default_after)),
            id: l.id,
            title: l.title,
            teacher_name: names.get(&l.teacher_id).cloned(),
            teacher_id: l.teacher_id,
            starts_at: rfc3339(l.starts_at),
            duration_min: l.duration_min,
            state: l.state,
            provider: l.provider,
            provider_session_id: l.provider_session_id,
            started_at: l.started_at.map(rfc3339),
            ended_at: l.ended_at.map(rfc3339),
            class_name: l.class_id.and_then(|c| class_names.get(&c).cloned()),
            class_id: l.class_id,
            access: l.access,
            peak_viewers: l.started_at.map(|_| l.peak_viewers),
            recording_url: l.recording_url,
        })
        .collect())
}

/// 422 unless the class exists (administrators may choose any class).
async fn known_class(state: &AdminState, class: Uuid) -> ApiResult<()> {
    if state.ports.live.class_names(&[class]).await?.is_empty() {
        return Err(ApiError::field(
            "classId",
            "unknown",
            crate::texts::no_such_class(),
        ));
    }
    Ok(())
}

async fn lecture(state: &AdminState, id: Uuid) -> ApiResult<Lecture> {
    let lecture = state.ports.live.lecture(id).await?;
    lecture.ok_or_else(|| ApiError::not_found(crate::texts::live_lesson_not_found()))
}

async fn detail(state: &AdminState, id: Uuid) -> ApiResult<AdminLiveLesson> {
    let lecture = lecture(state, id).await?;
    let shown = shown(state, vec![lecture]).await?;
    shown
        .into_iter()
        .next()
        .ok_or_else(|| ApiError::not_found(crate::texts::live_lesson_not_found()))
}

/// Live lessons of every teacher and in every state, earliest first.
#[utoipa::path(
    get, path = "/api/v1/admin/live", tag = "admin", operation_id = "admin_list_live_lessons",
    security(("bearer" = [])),
    params(AdminLiveQuery),
    responses(
        (status = 200, description = "Live lessons", body = Vec<AdminLiveLesson>),
        (status = 400, description = "Malformed time", body = Problem, content_type = PROBLEM),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid period", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn list_live(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiQuery(query): ApiQuery<AdminLiveQuery>,
) -> ApiResult<Json<Vec<AdminLiveLesson>>> {
    let period = Period::new(query.from, query.to, 30, 90)?;
    let lectures = state.ports.live.lectures(period).await?;
    shown(&state, lectures).await.map(Json)
}

/// The live providers, and whether this server can use them.
#[utoipa::path(
    get, path = "/api/v1/admin/live/providers", tag = "admin",
    operation_id = "admin_list_live_providers",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Providers", body = Vec<LiveProviderOption>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn live_providers(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> Json<Vec<LiveProviderOption>> {
    Json(::live::provider_options(&*state.ports.live))
}

/// One live lesson.
#[utoipa::path(
    get, path = "/api/v1/admin/live/{id}", tag = "admin", operation_id = "admin_get_live_lesson",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "The lesson", body = AdminLiveLesson),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn live_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminLiveLesson>> {
    detail(&state, id).await.map(Json)
}

/// Plans a live lesson for a teacher.
#[utoipa::path(
    post, path = "/api/v1/admin/live", tag = "admin", operation_id = "admin_create_live_lesson",
    security(("bearer" = [])),
    request_body = AdminLiveLessonDraft,
    responses(
        (status = 201, description = "Planned", body = AdminLiveLesson),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field, an unknown teacher, or a provider that this server does not have", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn create_live(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiJson(body): ApiJson<AdminLiveLessonDraft>,
) -> ApiResult<(StatusCode, Json<AdminLiveLesson>)> {
    let teacher = body.teacher_id;
    if state.names(&[teacher]).await?.is_empty() {
        return Err(ApiError::field(
            "teacherId",
            "unknown",
            crate::texts::no_such_account(),
        ));
    }
    if let Some(class) = body.class_id {
        known_class(&state, class).await?;
    }
    let draft = LectureDraft {
        title: body.title,
        starts_at: body.starts_at,
        duration_min: body.duration_min,
        provider: body.provider,
        description: body.description,
        class_id: body.class_id,
        course_id: body.course_id,
        access: body.access,
        record: body.record,
        chat: body.chat,
        moderate_questions: body.moderate_questions,
        video_after_lesson: body.video_after_lesson,
    };
    let mut change = state.db.change(admin.id).await?;
    let live = &state.ports.live;
    let id = live.create_lecture(change.conn(), teacher, &draft).await?;
    change
        .commit(
            "live.create",
            format!("live:{id}"),
            json!({ "teacherId": teacher, "provider": draft.provider }),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(detail(&state, id).await?)))
}

/// Changes a live lesson that has not started, its provider included.
#[utoipa::path(
    patch, path = "/api/v1/admin/live/{id}", tag = "admin",
    operation_id = "admin_update_live_lesson",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    request_body = LecturePatch,
    responses(
        (status = 200, description = "Changed", body = AdminLiveLesson),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The lesson has started or is cancelled, or its provider is fixed", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field, or a provider that this server does not have", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn update_live(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<LecturePatch>,
) -> ApiResult<Json<AdminLiveLesson>> {
    if let Some(Some(class)) = body.class_id {
        known_class(&state, class).await?;
    }
    let mut change = state.db.change(admin.id).await?;
    let live = &state.ports.live;
    live.update_lecture(change.conn(), id, &body).await?;
    change
        .commit(
            "live.update",
            format!("live:{id}"),
            json!({ "fields": body.changed(), "provider": body.provider }),
        )
        .await?;
    detail(&state, id).await.map(Json)
}

/// Takes the step at the provider and then in the schedule. The audit entry is written before the
/// provider is asked, and settled together with the schedule.
async fn step(
    state: &AdminState,
    admin: &AuthUser,
    id: Uuid,
    step: Transition,
) -> ApiResult<Json<AdminLiveLesson>> {
    let lecture = lecture(state, id).await?;
    lecture.check(step)?;
    let intent = state
        .db
        .intent(
            admin.id,
            &format!("live.{}", step.as_str()),
            format!("live:{id}"),
            json!({ "provider": lecture.provider }),
        )
        .await?;
    let live = &state.ports.live;
    if let Err(error) = live.at_provider(id, step).await {
        intent.settle(Outcome::Failed).await?;
        return Err(error);
    }
    let mut follow_up = intent.follow_up().await?;
    live.record(follow_up.conn(), id, step).await?;
    follow_up.commit(None).await?;
    detail(state, id).await.map(Json)
}

/// Goes on air. Creates the session at the provider first.
#[utoipa::path(
    post, path = "/api/v1/admin/live/{id}/start", tag = "admin",
    operation_id = "admin_start_live_lesson",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "On air", body = AdminLiveLesson),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The lesson is not scheduled, or the provider refused", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The provider is not available; try again", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn start_live(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminLiveLesson>> {
    step(&state, &admin, id, Transition::Start).await
}

/// Ends the lesson for everybody.
#[utoipa::path(
    post, path = "/api/v1/admin/live/{id}/end", tag = "admin",
    operation_id = "admin_end_live_lesson",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "Ended", body = AdminLiveLesson),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The lesson is not on air, or the provider refused", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The provider is not available; try again", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn end_live(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminLiveLesson>> {
    step(&state, &admin, id, Transition::End).await
}

/// Calls off a lesson that has not started.
#[utoipa::path(
    post, path = "/api/v1/admin/live/{id}/cancel", tag = "admin",
    operation_id = "admin_cancel_live_lesson",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "Cancelled", body = AdminLiveLesson),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The lesson is not scheduled, or the provider refused", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The provider is not available; try again", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn cancel_live(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminLiveLesson>> {
    step(&state, &admin, id, Transition::Cancel).await
}

/// Numbers of the live lessons page ("Jonli darslar"). There is no cost figure: YouTube and a
/// self-hosted BigBlueButton have no per-minute price to multiply.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminLiveStats {
    /// Lessons that start this calendar month (Tashkent time), cancelled ones not counted.
    pub month_lessons: i32,
    /// Minutes watched this month: the sum over lessons of socket-minutes on our page.
    pub watch_minutes: i64,
    /// Lessons with a recording.
    pub recordings: i32,
    /// Their total length in minutes (time on air).
    pub recording_minutes: i64,
}

/// Numbers of the live lessons page.
#[utoipa::path(
    get, path = "/api/v1/admin/live/stats", tag = "admin", operation_id = "admin_live_stats",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Numbers", body = AdminLiveStats),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn live_stats(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<AdminLiveStats>> {
    let totals = state.ports.live.totals(OffsetDateTime::now_utc()).await?;
    Ok(Json(AdminLiveStats {
        month_lessons: i32::try_from(totals.month_lessons).unwrap_or(i32::MAX),
        watch_minutes: totals.watch_minutes,
        recordings: i32::try_from(totals.recordings).unwrap_or(i32::MAX),
        recording_minutes: totals.recording_minutes,
    }))
}

/// The settings of every live lesson.
#[utoipa::path(
    get, path = "/api/v1/admin/live/settings", tag = "admin", operation_id = "admin_live_settings",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The settings", body = LiveSettings),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn live_settings(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<LiveSettings>> {
    state.ports.live.settings().await.map(Json)
}

/// Changes the settings of every live lesson. Lessons that are over keep their video as it is.
#[utoipa::path(
    put, path = "/api/v1/admin/live/settings", tag = "admin",
    operation_id = "admin_change_live_settings",
    security(("bearer" = [])),
    request_body = LiveSettings,
    responses(
        (status = 200, description = "Changed", body = LiveSettings),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Not a setting", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn change_live_settings(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiJson(body): ApiJson<LiveSettings>,
) -> ApiResult<Json<LiveSettings>> {
    let mut change = state.db.change(admin.id).await?;
    state.ports.live.set_settings(change.conn(), body).await?;
    change
        .commit("live.settings", "live:settings".to_owned(), json!(body))
        .await?;
    Ok(Json(body))
}

/// Videos whose privacy could not be changed (yet) at YouTube, the given-up ones first.
#[utoipa::path(
    get, path = "/api/v1/admin/live/video-problems", tag = "admin",
    operation_id = "admin_live_video_problems",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Problems; empty when every video is as it should be", body = Vec<LiveVideoProblem>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn live_video_problems(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<Vec<LiveVideoProblem>>> {
    state.ports.live.video_problems().await.map(Json)
}

/// The lesson's video at YouTube: its privacy as YouTube says it now, what it becomes after the
/// lesson, and the last change.
#[utoipa::path(
    get, path = "/api/v1/admin/live/{id}/video", tag = "admin", operation_id = "admin_live_video",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "The video; `problem` when its privacy could not be read", body = LiveVideo),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn live_video(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LiveVideo>> {
    state.ports.live.video(id).await.map(Json)
}

/// Chooses what the lesson's video becomes after the lesson. When the lesson is over, the video is
/// changed now; if YouTube fails, the worker goes on trying.
#[utoipa::path(
    put, path = "/api/v1/admin/live/{id}/video", tag = "admin",
    operation_id = "admin_choose_live_video",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    request_body = LiveVideoChoice,
    responses(
        (status = 200, description = "Chosen; `change` says whether the video follows already", body = LiveVideo),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Not a YouTube lesson, or a cancelled one", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Not a choice", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn choose_live_video(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<LiveVideoChoice>,
) -> ApiResult<Json<LiveVideo>> {
    let live = &state.ports.live;
    live.choose_video(admin.id, id, body.after_lesson)
        .await
        .map(Json)
}

/// "Hide on YouTube": makes the lesson's video private now and keeps it private after the lesson.
/// On air the first call answers 409 `lesson-on-air`; `confirmLive` hides it.
#[utoipa::path(
    post, path = "/api/v1/admin/live/{id}/video/hide", tag = "admin",
    operation_id = "admin_hide_live_video",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    request_body = HideVideo,
    responses(
        (status = 200, description = "Hidden, or being hidden: `change` says which", body = LiveVideo),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "On air and not confirmed (`lesson-on-air`); not a YouTube lesson; not started, or cancelled", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn hide_live_video(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<HideVideo>,
) -> ApiResult<Json<LiveVideo>> {
    let live = &state.ports.live;
    live.hide_video(admin.id, id, body.confirm_live)
        .await
        .map(Json)
}

/// Tries a change of the lesson's video that failed again: now, then as often as the first time.
#[utoipa::path(
    post, path = "/api/v1/admin/live/{id}/video/retry", tag = "admin",
    operation_id = "admin_retry_live_video",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "Tried; `change` says how it went", body = LiveVideo),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Nothing failed", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn retry_live_video(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LiveVideo>> {
    state.ports.live.retry_video(admin.id, id).await.map(Json)
}
