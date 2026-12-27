//! Live lessons for learners, and for teachers their own ones. Administrators use
//! `/admin/live` (admin module), where every change is audited.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use accounts::app::AccountsQueries;
use axum::Json;
use axum::extract::{FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use classroom::app::ClassroomQueries;
use classroom::domain::MemberRole;
use platform::auth::{AuthUser, Authenticator, MaybeUser};
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::time_fmt::rfc3339;
use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::db::{PgLive, ScheduleFilter};
use super::hub::{BusEvent, ChatHub, JoinTicket};
use crate::app::{
    HideVideo, Lecture, LectureDraft, LecturePatch, LiveAdmin, LiveSettings, LiveVideo,
    LiveVideoAfter, LiveVideoChoice, Period,
};
use crate::domain::{
    JoinDenial, LectureState, LiveAccess, LiveProviderKind, Transition, VideoAfterLesson,
};
use crate::provider::{Ingest, JoinKind, Participant};
use crate::texts;

const PROBLEM: &str = "application/problem+json";
/// Realm role that may plan live lessons.
const TEACHER_ROLE: &str = "teacher";
/// The stream key can be read from this long before the planned start.
const KEY_LEAD_MINUTES: i64 = 30;
/// Name of a signed-out participant ("guest").
const GUEST_NAME: &str = "Mehmon";

/// State of the live routes.
#[derive(Clone)]
pub struct LiveState {
    pub(crate) db: PgLive,
    accounts: Arc<dyn AccountsQueries>,
    pub(crate) classroom: Arc<dyn ClassroomQueries>,
    pub(crate) chat: ChatHub,
}

impl std::fmt::Debug for LiveState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveState").finish_non_exhaustive()
    }
}

impl LiveState {
    /// State over the schedule, the teachers' names (accounts), class membership and names
    /// (classroom) and the chat hub (built over the same schedule).
    pub fn new(
        db: PgLive,
        accounts: Arc<dyn AccountsQueries>,
        classroom: Arc<dyn ClassroomQueries>,
        chat: ChatHub,
    ) -> Self {
        Self {
            db: db.with_classroom(classroom.clone()),
            accounts,
            classroom,
            chat,
        }
    }

    /// The schedule (provider callbacks, `super::providers`).
    pub(super) fn db(&self) -> &PgLive {
        &self.db
    }

    pub(crate) async fn names(&self, mut ids: Vec<Uuid>) -> anyhow::Result<HashMap<Uuid, String>> {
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

    pub(crate) async fn lecture(&self, id: Uuid) -> ApiResult<Lecture> {
        self.db
            .lecture(id)
            .await?
            .ok_or_else(|| ApiError::not_found(texts::live_lesson_not_found()))
    }

    /// The lesson, if it belongs to this teacher.
    async fn own(&self, teacher: &Teacher, id: Uuid) -> ApiResult<Lecture> {
        let lecture = self.lecture(id).await?;
        if lecture.teacher_id != teacher.user.id {
            return Err(ApiError::Forbidden);
        }
        Ok(lecture)
    }

    /// 422 unless the teacher teaches the class (administrators: any class that exists).
    async fn check_class(&self, class: Uuid, user: Uuid, admin: bool) -> ApiResult<()> {
        let allowed = if admin {
            !self.db.names_of_classes(&[class]).await?.is_empty()
        } else {
            self.classroom.role(class, user).await? == Some(MemberRole::Teacher)
        };
        if allowed {
            return Ok(());
        }
        Err(ApiError::field(
            "classId",
            "not_teacher",
            texts::class_not_taught(),
        ))
    }

    /// Whether the user (`None`: signed out) is the lesson's teacher, an administrator or a member
    /// of its class.
    async fn insider(&self, lecture: &Lecture, user: Option<Uuid>, admin: bool) -> ApiResult<bool> {
        let Some(user) = user else {
            return Ok(false);
        };
        if admin || lecture.teacher_id == user {
            return Ok(true);
        }
        match (lecture.access, lecture.class_id) {
            (LiveAccess::Class, Some(class)) => {
                Ok(self.classroom.role(class, user).await?.is_some())
            }
            _ => Ok(false),
        }
    }

    /// Why this user (`None`: signed out) may not watch; `None` when they may.
    async fn denial(
        &self,
        lecture: &Lecture,
        user: Option<Uuid>,
        admin: bool,
    ) -> ApiResult<Option<JoinDenial>> {
        let insider = self.insider(lecture, user, admin).await?;
        Ok(lecture.access.denial(user.is_some(), insider))
    }

    /// 401 (sign in first) or 403 (members of the class only) unless the caller may watch.
    pub(crate) async fn check_watch(&self, lecture: &Lecture, caller: &Caller) -> ApiResult<()> {
        let user = caller.user.as_ref().map(|u| u.id);
        match self.denial(lecture, user, caller.admin).await? {
            None => Ok(()),
            Some(JoinDenial::SignIn) => Err(ApiError::Unauthorized),
            Some(JoinDenial::ClassOnly) => Err(ApiError::Forbidden),
        }
    }

    /// The classes of these lessons that the caller belongs to (one question per call).
    async fn member_classes(
        &self,
        lectures: &[Lecture],
        caller: &Caller,
    ) -> ApiResult<HashSet<Uuid>> {
        let Some(user) = caller.user.as_ref().filter(|_| !caller.admin) else {
            return Ok(HashSet::new());
        };
        let mut classes: Vec<Uuid> = lectures
            .iter()
            .filter(|l| l.access == LiveAccess::Class && l.teacher_id != user.id)
            .filter_map(|l| l.class_id)
            .collect();
        classes.sort_unstable();
        classes.dedup();
        Ok(match classes.as_slice() {
            [] => HashSet::new(),
            [class] => match self.classroom.role(*class, user.id).await? {
                Some(_) => HashSet::from([*class]),
                None => HashSet::new(),
            },
            _ => self
                .classroom
                .classes_of(user.id)
                .await?
                .into_iter()
                .map(|c| c.id)
                .collect(),
        })
    }

    /// Lessons as the caller sees them.
    async fn present(&self, lectures: Vec<Lecture>, caller: &Caller) -> ApiResult<Vec<LiveLesson>> {
        let members = self.member_classes(&lectures, caller).await?;
        self.present_with(lectures, caller, &members).await
    }

    /// Lessons as the caller sees them, who belongs to `members`.
    async fn present_with(
        &self,
        lectures: Vec<Lecture>,
        caller: &Caller,
        members: &HashSet<Uuid>,
    ) -> ApiResult<Vec<LiveLesson>> {
        let names = self
            .names(lectures.iter().map(|l| l.teacher_id).collect())
            .await?;
        let classes: Vec<Uuid> = lectures.iter().filter_map(|l| l.class_id).collect();
        let class_names = self.db.names_of_classes(&classes).await?;
        let ids: Vec<Uuid> = lectures.iter().map(|l| l.id).collect();
        let default_after = self.db.default_after().await?;
        let reminders = match &caller.user {
            Some(user) => self.db.reminders(user.id, &ids).await?,
            None => HashSet::new(),
        };
        let mut shown = Vec::with_capacity(lectures.len());
        for lecture in lectures {
            let viewers = if lecture.state == LectureState::Live {
                match self.chat.viewers(lecture.id).await {
                    Ok(count) => Some(count),
                    Err(error) => {
                        tracing::warn!(error = %format!("{error:#}"), "viewer count unavailable");
                        None
                    }
                }
            } else {
                None
            };
            let user = caller.user.as_ref().map(|u| u.id);
            let teacher = user == Some(lecture.teacher_id);
            let insider =
                caller.admin || teacher || lecture.class_id.is_some_and(|c| members.contains(&c));
            let denial = lecture.access.denial(user.is_some(), insider);
            let after = LiveVideoAfter::new(lecture.video_after, default_after);
            shown.push(LiveLesson {
                recording_expected: recording_expected(&lecture, after.effective),
                video_after_lesson: (lecture.has_video_privacy() && (caller.admin || teacher))
                    .then_some(after),
                id: lecture.id,
                title: lecture.title,
                teacher_name: names.get(&lecture.teacher_id).cloned(),
                mine: teacher,
                starts_at: rfc3339(lecture.starts_at),
                duration_min: lecture.duration_min,
                state: lecture.state,
                provider: lecture.provider,
                started_at: lecture.started_at.map(rfc3339),
                ended_at: lecture.ended_at.map(rfc3339),
                description: lecture.description,
                class_id: lecture.class_id,
                class_name: lecture.class_id.and_then(|c| class_names.get(&c).cloned()),
                course_id: lecture.course_id,
                access: lecture.access,
                record: lecture.record,
                chat: lecture.chat,
                moderate_questions: lecture.moderate_questions,
                viewers,
                recording_url: lecture.recording_url.filter(|_| denial.is_none()),
                viewer: LiveViewer {
                    can_watch: denial.is_none(),
                    denial,
                    reminder: reminders.contains(&lecture.id),
                    can_moderate: caller.admin || teacher,
                },
            });
        }
        Ok(shown)
    }

    async fn shown(&self, id: Uuid, caller: &Caller) -> ApiResult<Json<LiveLesson>> {
        let lecture = self.lecture(id).await?;
        let shown = self.present(vec![lecture], caller).await?;
        shown
            .into_iter()
            .next()
            .map(Json)
            .ok_or_else(|| ApiError::not_found(texts::live_lesson_not_found()))
    }

    /// The lesson, if the caller may moderate it (its teacher, administrators).
    pub(crate) async fn moderated(&self, id: Uuid, caller: &Signed) -> ApiResult<Lecture> {
        let lecture = self.lecture(id).await?;
        if !caller.admin && lecture.teacher_id != caller.user.id {
            return Err(ApiError::Forbidden);
        }
        Ok(lecture)
    }
}

/// Whether learners can watch a recording of the lesson, now or later.
fn recording_expected(lecture: &Lecture, after: VideoAfterLesson) -> bool {
    lecture.record
        && match lecture.state {
            LectureState::Scheduled | LectureState::Live => {
                !lecture.has_video_privacy() || after == VideoAfterLesson::Unlisted
            }
            LectureState::Ended => !lecture.video_hidden,
            LectureState::RecordingReady => true,
            LectureState::Cancelled => false,
        }
}

fn is_admin(parts: &Parts, user: &AuthUser) -> bool {
    parts
        .extensions
        .get::<Authenticator>()
        .map(Authenticator::admin_role)
        .is_some_and(|role| !role.is_empty() && user.has_role(role))
}

/// The caller, signed in or not, and whether they are an administrator.
#[derive(Debug, Clone)]
pub(crate) struct Caller {
    pub user: Option<AuthUser>,
    pub admin: bool,
}

impl<S: Send + Sync> FromRequestParts<S> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let MaybeUser(user) = MaybeUser::from_request_parts(parts, state).await?;
        let admin = user.as_ref().is_some_and(|u| is_admin(parts, u));
        Ok(Self { user, admin })
    }
}

/// A signed-in caller, and whether they are an administrator.
#[derive(Debug, Clone)]
pub(crate) struct Signed {
    pub user: AuthUser,
    pub admin: bool,
}

impl Signed {
    pub(crate) fn caller(&self) -> Caller {
        Caller {
            user: Some(self.user.clone()),
            admin: self.admin,
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Signed {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        let admin = is_admin(parts, &user);
        Ok(Self { user, admin })
    }
}

/// A caller with the realm role `teacher`.
struct Teacher {
    user: AuthUser,
    admin: bool,
}

impl Teacher {
    fn caller(&self) -> Caller {
        Caller {
            user: Some(self.user.clone()),
            admin: self.admin,
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Teacher {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        if !user.has_role(TEACHER_ROLE) {
            return Err(ApiError::Forbidden);
        }
        let admin = is_admin(parts, &user);
        Ok(Self { user, admin })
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
        .routes(routes!(room))
        .routes(routes!(recording))
        .routes(routes!(set_reminder, drop_reminder))
        .routes(routes!(studio))
        .routes(routes!(stream_key))
        .routes(routes!(rotate_stream_key))
        .routes(routes!(attendance))
        .routes(routes!(settings))
        .routes(routes!(video, choose_video))
        .routes(routes!(hide_video))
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
    /// Whether the recording can be watched here, now or once it is ready. `false`: the lesson is
    /// not recorded, or its recording is not shared.
    pub recording_expected: bool,
    /// What the YouTube video becomes after the lesson; `null` for everybody but the lesson's
    /// teacher and administrators, and for other providers.
    pub video_after_lesson: Option<LiveVideoAfter>,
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
    caller: Signed,
    ApiQuery(query): ApiQuery<ScheduleQuery>,
) -> ApiResult<Json<Vec<LiveLesson>>> {
    let period = Period::new(query.from, query.to, 1, 31)?;
    let me = caller.user.id;
    let filter = ScheduleFilter {
        class_id: query.class_id,
        course_id: query.course_id,
        state: query.state,
        teacher: query.mine.unwrap_or(false).then_some(me),
    };
    let mut lectures = state.db.schedule(period, filter).await?;
    lectures.retain(|l| l.state != LectureState::Cancelled || l.teacher_id == me);
    let caller = caller.caller();
    let members = state.member_classes(&lectures, &caller).await?;
    lectures.retain(|l| {
        l.access != LiveAccess::Class
            || caller.admin
            || l.teacher_id == me
            || l.class_id.is_some_and(|c| members.contains(&c))
    });
    state
        .present_with(lectures, &caller, &members)
        .await
        .map(Json)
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
    caller: Caller,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LiveLesson>> {
    state.shown(id, &caller).await
}

/// How to get into a live lesson.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LiveJoin {
    /// Show the address in a frame, or open it as a page.
    pub kind: JoinKind,
    /// The address. For a personal room (BigBlueButton) it is our own single-use link
    /// (`/live/{id}/room`), valid until `expiresAt`: open it right away, do not store or share it.
    pub url: String,
    /// When the link stops working (RFC 3339, 60 s after it was made); `null` for an address that
    /// does not expire (an embedded player).
    pub expires_at: Option<String>,
}

/// How the caller gets into a lesson that is on air. Its teacher gets in as the host. The access
/// rule is checked first: `public` lets signed-out callers in, `class` only members. For a
/// BigBlueButton room the answer is a single-use link of ours (60 s); the room's own address is
/// made only when that link is opened (`GET /live/{id}/room`).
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
    caller: Caller,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LiveJoin>> {
    let lecture = state.lecture(id).await?;
    state.check_watch(&lecture, &caller).await?;
    let (LectureState::Live, Some(session)) = (lecture.state, &lecture.provider_session_id) else {
        return Err(ApiError::Conflict(texts::not_on_air()));
    };
    if lecture.video_hidden {
        return Err(ApiError::Conflict(texts::video_not_available()));
    }
    let participant = match &caller.user {
        Some(user) => Participant {
            user: user.id,
            name: state
                .names(vec![user.id])
                .await?
                .remove(&user.id)
                .or(user.name.clone())
                .unwrap_or_default(),
            host: lecture.teacher_id == user.id,
        },
        None => Participant {
            user: Uuid::now_v7(),
            name: GUEST_NAME.to_owned(),
            host: false,
        },
    };
    let provider = state.db.provider(lecture.provider)?;
    if provider.personal_join() {
        // BigBlueButton's join addresses let one person in and have no documented expiry: hand
        // out a single-use link of ours instead; attendance counts when it is opened.
        let ticket = JoinTicket {
            lecture: id,
            user: caller.user.as_ref().map(|u| u.id),
            name: participant.name,
            admin: caller.admin,
        };
        let (token, expires) = state.chat.issue_join(&ticket).await?;
        return Ok(Json(LiveJoin {
            kind: JoinKind::Redirect,
            url: state.chat.room_url(id, &token),
            expires_at: Some(rfc3339(expires)),
        }));
    }
    let join = provider.join(session, &participant).await?;
    if let Some(user) = &caller.user {
        state.db.attend(id, user.id).await?;
    }
    Ok(Json(LiveJoin {
        kind: join.kind,
        url: join.url,
        expires_at: None,
    }))
}

/// The query of a join link.
#[derive(Debug, Clone, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RoomQuery {
    /// The ticket in the link from `GET /api/v1/live/{id}/join`.
    pub ticket: String,
}

/// Opens a personal room (BigBlueButton) with a link from `GET /live/{id}/join`, once and within
/// 60 seconds; the browser comes here by itself, without a token. The access rule is checked again
/// for whoever the link was made for, and only then is the provider's own join address made: 303
/// to it. Otherwise 303 back to the lesson's page on the web with `join` set to `expired` (unknown,
/// used or too old), `denied`, `ended` (not on air) or `unavailable` (the provider failed).
#[utoipa::path(
    get, path = "/api/v1/live/{id}/room", tag = "live", operation_id = "open_live_room",
    params(("id" = Uuid, Path, description = "Live lesson id"), RoomQuery),
    responses(
        (status = 303, description = "To the room, or back to `<web>/live/{id}?join=<reason>`",
            headers(("Location" = String, description = "Where the browser goes"))),
    )
)]
async fn room(
    State(state): State<LiveState>,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(query): ApiQuery<RoomQuery>,
) -> axum::response::Response {
    let target = match enter(&state, id, &query.ticket).await {
        Ok(url) => url,
        Err(reason) => state.chat.lesson_page(id, reason),
    };
    (
        StatusCode::SEE_OTHER,
        [
            (header::LOCATION, target),
            (header::CACHE_CONTROL, "no-store".to_owned()),
            (header::REFERRER_POLICY, "no-referrer".to_owned()),
        ],
    )
        .into_response()
}

/// The room's address for the ticket's holder, or why there is none.
async fn enter(state: &LiveState, id: Uuid, token: &str) -> Result<String, &'static str> {
    let ticket = match state.chat.redeem_join(token).await {
        Ok(Some(ticket)) if ticket.lecture == id => ticket,
        Ok(_) => return Err("expired"),
        Err(error) => {
            tracing::error!(error = %format!("{error:#}"), "join links: Redis failed");
            return Err("unavailable");
        }
    };
    let lecture = match state.db.lecture(id).await {
        Ok(Some(lecture)) => lecture,
        Ok(None) => return Err("ended"),
        Err(error) => {
            tracing::error!(error = %format!("{error:#}"), "join links: reading the lesson failed");
            return Err("unavailable");
        }
    };
    match state.denial(&lecture, ticket.user, ticket.admin).await {
        Ok(None) => {}
        Ok(Some(_)) => return Err("denied"),
        Err(_) => return Err("unavailable"),
    }
    let (LectureState::Live, Some(session)) = (lecture.state, &lecture.provider_session_id) else {
        return Err("ended");
    };
    let provider = state
        .db
        .provider(lecture.provider)
        .map_err(|_| "unavailable")?;
    let participant = Participant {
        user: ticket.user.unwrap_or_else(Uuid::now_v7),
        name: ticket.name,
        host: ticket.user == Some(lecture.teacher_id),
    };
    let join = provider
        .join(session, &participant)
        .await
        .map_err(|error| {
            let error = anyhow::Error::from(error);
            tracing::error!(error = %format!("{error:#}"), %id, "a join address could not be made");
            "unavailable"
        })?;
    if let Some(user) = ticket.user
        && let Err(error) = state.db.attend(id, user).await
    {
        tracing::warn!(error = %format!("{error:#}"), %id, "attendance was not recorded");
    }
    Ok(join.url)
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
    caller: Signed,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LiveRecording>> {
    let lecture = state.lecture(id).await?;
    state.check_watch(&lecture, &caller.caller()).await?;
    let url = match (lecture.state, &lecture.provider_session_id) {
        (LectureState::RecordingReady, _) => lecture.recording_url,
        (LectureState::Ended, Some(session)) if lecture.record && !lecture.video_hidden => {
            state
                .db
                .provider(lecture.provider)?
                .recording(session)
                .await?
        }
        (LectureState::Ended, _) => None,
        _ => return Err(ApiError::Conflict(texts::not_ended())),
    };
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
    teacher: Teacher,
    ApiJson(body): ApiJson<LectureDraft>,
) -> ApiResult<(StatusCode, Json<LiveLesson>)> {
    if let Some(class) = body.class_id {
        state
            .check_class(class, teacher.user.id, teacher.admin)
            .await?;
    }
    let mut tx = state.db.begin().await?;
    let id = state
        .db
        .create_lecture(&mut tx, teacher.user.id, &body)
        .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        state.shown(id, &teacher.caller()).await?,
    ))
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
    if let Some(Some(class)) = body.class_id {
        state
            .check_class(class, teacher.user.id, teacher.admin)
            .await?;
    }
    let mut tx = state.db.begin().await?;
    state.db.update_lecture(&mut tx, id, &body).await?;
    tx.commit().await?;
    state.shown(id, &teacher.caller()).await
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
    let target = step.target();
    state.chat.local_state(id, target);
    state
        .chat
        .announce(BusEvent::State {
            lecture: id,
            state: target,
        })
        .await;
    state.shown(id, &teacher.caller()).await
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
async fn set_reminder(
    State(state): State<LiveState>,
    caller: Signed,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let lecture = state.lecture(id).await?;
    state.check_watch(&lecture, &caller.caller()).await?;
    if lecture.state != LectureState::Scheduled {
        return Err(ApiError::Conflict(texts::no_longer_scheduled()));
    }
    state.db.set_reminder(id, caller.user.id).await?;
    Ok(StatusCode::NO_CONTENT)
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
async fn drop_reminder(
    State(state): State<LiveState>,
    caller: Signed,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    state.lecture(id).await?;
    state.db.drop_reminder(id, caller.user.id).await?;
    Ok(StatusCode::NO_CONTENT)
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
async fn studio(
    State(state): State<LiveState>,
    caller: Signed,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LiveStudio>> {
    let lecture = state.moderated(id, &caller).await?;
    let ingest = match (lecture.state, &lecture.provider_session_id) {
        (LectureState::Scheduled | LectureState::Live, _) => {
            let session = state.db.session(&lecture).await?;
            let provider = state.db.provider(lecture.provider)?;
            provider.ingest_address(&session).await?
        }
        _ => None,
    };
    let key_from = key_available_from(&lecture);
    let ingest = ingest.map(|ingest| StudioIngest {
        server_url: ingest.server_url,
        backup_server_url: ingest.backup_server_url,
        key_available_from: rfc3339(key_from),
        key_available: lecture.teacher_id == caller.user.id && key_window(&lecture).is_ok(),
    });
    let viewers = if lecture.state == LectureState::Live {
        state.chat.viewers(id).await?
    } else {
        0
    };
    let duration_sec = match lecture.started_at {
        Some(started) => (lecture.ended_at.unwrap_or_else(OffsetDateTime::now_utc) - started)
            .whole_seconds()
            .max(0),
        None => 0,
    };
    let (questions, pending) = state.db.question_counts(id).await?;
    let stats = LiveStats {
        viewers,
        peak_viewers: lecture.peak_viewers,
        duration_sec,
        questions: i32::try_from(questions).unwrap_or(i32::MAX),
        pending_questions: i32::try_from(pending).unwrap_or(i32::MAX),
    };
    let lesson = state.shown(id, &caller.caller()).await?.0;
    Ok(Json(LiveStudio {
        lesson,
        ingest,
        stats,
    }))
}

fn key_available_from(lecture: &Lecture) -> OffsetDateTime {
    lecture.starts_at - time::Duration::minutes(KEY_LEAD_MINUTES)
}

/// 409 outside the stream key's window: from 30 minutes before the start until the lesson ends.
fn key_window(lecture: &Lecture) -> ApiResult<()> {
    match lecture.state {
        LectureState::Scheduled if OffsetDateTime::now_utc() < key_available_from(lecture) => Err(
            ApiError::Conflict(texts::stream_key_later(KEY_LEAD_MINUTES)),
        ),
        LectureState::Scheduled | LectureState::Live => Ok(()),
        _ => Err(ApiError::Conflict(texts::lesson_over())),
    }
}

/// The lesson's ingest for its teacher, in the key's window; `rotate` replaces the key first.
async fn reveal(
    state: &LiveState,
    caller: &Signed,
    id: Uuid,
    rotate: bool,
) -> ApiResult<([(header::HeaderName, &'static str); 1], Json<StreamKey>)> {
    let lecture = state.lecture(id).await?;
    if lecture.teacher_id != caller.user.id {
        return Err(ApiError::Forbidden);
    }
    key_window(&lecture)?;
    if rotate && lecture.state != LectureState::Scheduled {
        return Err(ApiError::Conflict(texts::stream_key_fixed_on_air()));
    }
    let session = state.db.session(&lecture).await?;
    let provider = state.db.provider(lecture.provider)?;
    let ingest = if rotate {
        provider.rotate_ingest(&session).await?
    } else {
        provider.ingest(&session).await?
    };
    let Some(Ingest {
        server_url,
        backup_server_url,
        stream_key,
    }) = ingest
    else {
        return Err(ApiError::Conflict(texts::no_stream()));
    };
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(StreamKey {
            server_url,
            backup_server_url,
            stream_key: stream_key.expose_secret().to_owned(),
        }),
    ))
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
/// lesson ends. A YouTube video's privacy is read first: the key is given only while the video is
/// unlisted. Answered with `Cache-Control: no-store`.
#[utoipa::path(
    post, path = "/api/v1/live/{id}/stream-key", tag = "live", operation_id = "reveal_live_stream_key",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "The key", body = StreamKey),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not the assigned teacher", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Too early, ended, a provider without a stream, or a video that is not unlisted at YouTube (`video-not-unlisted`)", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The provider is not available", body = Problem, content_type = PROBLEM),
    )
)]
async fn stream_key(
    State(state): State<LiveState>,
    caller: Signed,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<([(header::HeaderName, &'static str); 1], Json<StreamKey>)> {
    reveal(&state, &caller, id, false).await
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
        (status = 409, description = "Too early, on air, ended, a provider without a stream, or a video that is not unlisted at YouTube (`video-not-unlisted`)", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The provider is not available", body = Problem, content_type = PROBLEM),
    )
)]
async fn rotate_stream_key(
    State(state): State<LiveState>,
    caller: Signed,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<([(header::HeaderName, &'static str); 1], Json<StreamKey>)> {
    reveal(&state, &caller, id, true).await
}

/// Which class.
#[derive(Debug, Clone, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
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
async fn attendance(
    State(state): State<LiveState>,
    caller: Signed,
    ApiQuery(query): ApiQuery<AttendanceQuery>,
) -> ApiResult<Json<LiveAttendance>> {
    let class = query.class_id;
    if !caller.admin
        && state.classroom.role(class, caller.user.id).await? != Some(MemberRole::Teacher)
    {
        return Err(ApiError::Forbidden);
    }
    let held = state.db.class_attendance(class).await?;
    let students: HashSet<Uuid> = state.classroom.students(class).await?.into_iter().collect();
    let lessons = i32::try_from(held.lessons.len()).unwrap_or(i32::MAX);
    let average_percent = (!held.lessons.is_empty()).then(|| {
        if students.is_empty() {
            return 0;
        }
        let shares: f64 = held
            .lessons
            .iter()
            .map(|lesson| {
                let came = held
                    .joined
                    .get(lesson)
                    .map_or(0, |users| users.intersection(&students).count());
                came as f64 / students.len() as f64
            })
            .sum();
        (shares * 100.0 / held.lessons.len() as f64).round() as i32
    });
    Ok(Json(LiveAttendance {
        lessons,
        average_percent,
    }))
}

// ---------------------------------------------------------------------------------------------
// The video at YouTube (step 22, D-270 on).

/// The settings that a teacher sees while planning a lesson.
#[utoipa::path(
    get, path = "/api/v1/live/settings", tag = "live", operation_id = "get_live_settings",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "The settings", body = LiveSettings),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
    )
)]
async fn settings(
    State(state): State<LiveState>,
    _teacher: Teacher,
) -> ApiResult<Json<LiveSettings>> {
    state.db.settings().await.map(Json)
}

/// The video for this caller: the provider's own words are for administrators.
fn seen_by(caller: &Signed, mut video: LiveVideo) -> Json<LiveVideo> {
    if !caller.admin {
        video.detail = None;
        if let Some(change) = &mut video.change {
            change.detail = None;
        }
    }
    Json(video)
}

/// The lesson's video at YouTube: its privacy as YouTube says it now, what it becomes after the
/// lesson, and the last change (the lesson's teacher and administrators).
#[utoipa::path(
    get, path = "/api/v1/live/{id}/video", tag = "live", operation_id = "get_live_video",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    responses(
        (status = 200, description = "The video; `problem` when its privacy could not be read", body = LiveVideo),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not its teacher or an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
    )
)]
async fn video(
    State(state): State<LiveState>,
    caller: Signed,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<LiveVideo>> {
    state.moderated(id, &caller).await?;
    Ok(seen_by(&caller, state.db.video(id).await?))
}

/// Chooses what the lesson's video becomes after the lesson (its teacher and administrators). When
/// the lesson is over, the video is changed now; if YouTube fails, the worker goes on trying.
#[utoipa::path(
    put, path = "/api/v1/live/{id}/video", tag = "live", operation_id = "choose_live_video",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    request_body = LiveVideoChoice,
    responses(
        (status = 200, description = "Chosen; `change` says whether the video follows already", body = LiveVideo),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not its teacher or an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Not a YouTube lesson, or a cancelled one", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Not a choice", body = Problem, content_type = PROBLEM),
    )
)]
async fn choose_video(
    State(state): State<LiveState>,
    caller: Signed,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<LiveVideoChoice>,
) -> ApiResult<Json<LiveVideo>> {
    state.moderated(id, &caller).await?;
    let video = state
        .db
        .choose_video(caller.user.id, id, body.after_lesson)
        .await?;
    Ok(seen_by(&caller, video))
}

/// "Hide on YouTube": makes the lesson's video private now and keeps it private after the lesson
/// (its teacher and administrators). Its recording is no longer offered. On air this takes the
/// picture from the viewers, so the first call answers 409 `lesson-on-air`; `confirmLive` hides it.
#[utoipa::path(
    post, path = "/api/v1/live/{id}/video/hide", tag = "live", operation_id = "hide_live_video",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Live lesson id")),
    request_body = HideVideo,
    responses(
        (status = 200, description = "Hidden, or being hidden: `change` says which", body = LiveVideo),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not its teacher or an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson", body = Problem, content_type = PROBLEM),
        (status = 409, description = "On air and not confirmed (`lesson-on-air`); not a YouTube lesson; not started, or cancelled", body = Problem, content_type = PROBLEM),
    )
)]
async fn hide_video(
    State(state): State<LiveState>,
    caller: Signed,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<HideVideo>,
) -> ApiResult<Json<LiveVideo>> {
    state.moderated(id, &caller).await?;
    let video = state
        .db
        .hide_video(caller.user.id, id, body.confirm_live)
        .await?;
    Ok(seen_by(&caller, video))
}
