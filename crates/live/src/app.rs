//! Use cases of the live module.

use std::collections::HashMap;

use platform::error::{ApiError, ApiResult};
use platform::outbox::DomainEvent;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::{
    LectureState, LiveAccess, LiveProviderKind, Transition, VideoAfterLesson, VideoChangeState,
    VideoPrivacy, VideoProblem,
};

/// A live lesson as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lecture {
    /// Id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// The teacher who broadcasts.
    pub teacher_id: Uuid,
    /// Planned start.
    pub starts_at: OffsetDateTime,
    /// Planned length in minutes.
    pub duration_min: i32,
    /// State.
    pub state: LectureState,
    /// Where it is broadcast.
    pub provider: LiveProviderKind,
    /// The provider's id of the session, once it exists.
    pub provider_session_id: Option<String>,
    /// When it went on air.
    pub started_at: Option<OffsetDateTime>,
    /// When it ended.
    pub ended_at: Option<OffsetDateTime>,
    /// Description.
    pub description: Option<String>,
    /// The class it is for.
    pub class_id: Option<Uuid>,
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
    /// The recording (state `recording_ready`).
    pub recording_url: Option<String>,
    /// Most chat sockets at once.
    pub peak_viewers: i32,
    /// Socket-minutes on our page.
    pub watch_minutes: i64,
    /// What the video becomes after the lesson, chosen for this lesson; `None`: the setting.
    pub video_after: Option<VideoAfterLesson>,
    /// Whether the video is private at the provider, or about to be: it cannot be watched.
    pub video_hidden: bool,
}

/// What a lesson's video becomes when the lesson is over, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LiveVideoAfter {
    /// The lesson's own choice; `null`: the lesson follows the setting.
    pub choice: Option<VideoAfterLesson>,
    /// The setting of the platform (administrators).
    pub default: VideoAfterLesson,
    /// Which one applies: the choice, else the setting.
    pub effective: VideoAfterLesson,
}

impl LiveVideoAfter {
    /// The lesson's choice over the setting.
    pub fn new(choice: Option<VideoAfterLesson>, default: VideoAfterLesson) -> Self {
        Self {
            choice,
            default,
            effective: choice.unwrap_or(default),
        }
    }
}

/// The last change of a video's privacy at the provider: wanted, made or given up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LiveVideoChange {
    /// The privacy the video should have.
    pub target: VideoAfterLesson,
    /// Where the change stands.
    pub state: VideoChangeState,
    /// How often the provider was asked.
    pub attempts: i32,
    /// Why the last attempt failed; `null` when it did not.
    pub problem: Option<VideoProblem>,
    /// The provider's words, in English (administrators only, else `null`).
    pub detail: Option<String>,
    /// When the worker tries again (RFC 3339); `null` when nothing is left to do.
    pub next_attempt_at: Option<String>,
    /// Whether the video was deleted instead (a cancelled lesson that never went on air).
    pub removed: bool,
    /// When this last changed (RFC 3339).
    pub updated_at: String,
}

/// A lesson's video at its provider, for the lesson's teacher and administrators.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LiveVideo {
    /// Who can see the video, as the provider said just now; `null` when there is no video (yet),
    /// or when it could not be read (`problem`).
    pub privacy: Option<VideoPrivacy>,
    /// Why the privacy could not be read; `null` when it was, or there is no video.
    pub problem: Option<VideoProblem>,
    /// The provider's words about `problem`, in English (administrators only, else `null`).
    pub detail: Option<String>,
    /// Whether the privacy is made up: a development server without a real provider.
    pub simulated: bool,
    /// What the video becomes after the lesson.
    pub after_lesson: LiveVideoAfter,
    /// The last change; `null` when none was needed yet.
    pub change: Option<LiveVideoChange>,
    /// Whether the video can be hidden now.
    pub can_hide: bool,
}

/// A video whose privacy could not be changed (yet).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LiveVideoProblem {
    /// The lesson.
    pub lesson_id: Uuid,
    /// Its title; `null` when the lesson is gone.
    pub title: Option<String>,
    /// The change that failed.
    pub change: LiveVideoChange,
}

/// What a lesson's video becomes when the lesson is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LiveVideoChoice {
    /// `null`: the lesson follows the setting.
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required = true)]
    pub after_lesson: Option<VideoAfterLesson>,
}

/// Hiding a video.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HideVideo {
    /// The caller knows that the lesson is on air and that its viewers lose the picture.
    #[serde(default)]
    pub confirm_live: bool,
}

/// Settings of every live lesson.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LiveSettings {
    /// What a YouTube lesson's video becomes when the lesson is over, unless the lesson has its
    /// own choice. `private` until an administrator changes it.
    pub video_after_lesson: VideoAfterLesson,
}

/// One entry for the audit log.
#[derive(Debug, Clone, PartialEq)]
pub struct AuditEntry {
    /// Who acted; `None`: the server itself.
    pub actor: Option<Uuid>,
    /// Action, e.g. `live.video_hide`.
    pub action: &'static str,
    /// The lesson.
    pub lecture: Uuid,
    /// Facts. Never a stream key or a token.
    pub details: serde_json::Value,
    /// Whether the action was given up.
    pub failed: bool,
}

/// The audit log, which the admin module keeps.
#[async_trait::async_trait]
pub trait LiveAudit: Send + Sync + 'static {
    /// Writes the entry on the caller's connection, so that it is committed with the change.
    async fn write(&self, conn: &mut PgConnection, entry: &AuditEntry) -> anyhow::Result<()>;
}

/// `live.reminder_due`: a lesson that the user set a reminder for went on air. One event per
/// reminder holder (D-77).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReminderDue {
    /// Who set the reminder (to be notified).
    pub user_id: Uuid,
    /// The lesson.
    pub lecture_id: Uuid,
    /// Its title, for the notification text.
    pub title: String,
}

impl DomainEvent for ReminderDue {
    const TYPE: &'static str = "live.reminder_due";
    fn aggregate(&self) -> String {
        format!("lecture:{}", self.lecture_id)
    }
}

/// Numbers of the admin live page (see `AdminLiveStats` in the admin module).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LiveTotals {
    /// Lessons that start this calendar month (Tashkent time), cancelled ones not counted.
    pub month_lessons: i64,
    /// Socket-minutes of those lessons.
    pub watch_minutes: i64,
    /// Lessons with a recording.
    pub recordings: i64,
    /// Their time on air in minutes.
    pub recording_minutes: i64,
}

/// A new live lesson.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LectureDraft {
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
    /// The class it is for; the teacher must teach that class (administrators: any class).
    #[serde(default)]
    pub class_id: Option<Uuid>,
    /// The course it belongs to.
    #[serde(default)]
    pub course_id: Option<Uuid>,
    /// Who may watch (default `signed_in`); `class` needs `classId`.
    #[serde(default = "LectureDraft::default_access")]
    pub access: LiveAccess,
    /// Record the lesson (default `true`).
    #[serde(default = "yes")]
    pub record: bool,
    /// Chat on the lesson page (default `true`).
    #[serde(default = "yes")]
    pub chat: bool,
    /// Questions are shown to everyone only after the teacher approves them (default `true`).
    #[serde(default = "yes")]
    pub moderate_questions: bool,
    /// What the YouTube video becomes after the lesson; absent or `null`: the setting.
    #[serde(default)]
    pub video_after_lesson: Option<VideoAfterLesson>,
}

impl LectureDraft {
    fn default_access() -> LiveAccess {
        LiveAccess::SignedIn
    }
}

fn yes() -> bool {
    true
}

/// Changes to a live lesson that has not started. Absent fields stay as they are.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LecturePatch {
    /// Title (1–200 characters).
    pub title: Option<String>,
    /// Planned start (RFC 3339, in the future).
    #[serde(default, with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub starts_at: Option<OffsetDateTime>,
    /// Planned length in minutes (5–600).
    #[schema(minimum = 5, maximum = 600)]
    pub duration_min: Option<i32>,
    /// Where it is broadcast; fixed once the session exists at the provider.
    pub provider: Option<LiveProviderKind>,
    /// Up to 2000 characters; `null` clears.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<String>)]
    pub description: Option<Option<String>>,
    /// The class; `null` detaches it (then `access` must not be `class`).
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<Uuid>)]
    pub class_id: Option<Option<Uuid>>,
    /// The course; `null` detaches it.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<Uuid>)]
    pub course_id: Option<Option<Uuid>>,
    /// Who may watch.
    pub access: Option<LiveAccess>,
    /// Record the lesson.
    pub record: Option<bool>,
    /// Chat on the lesson page.
    pub chat: Option<bool>,
    /// Questions need the teacher's approval.
    pub moderate_questions: Option<bool>,
    /// What the YouTube video becomes after the lesson; `null`: the setting. After the start it
    /// is changed with `PUT …/video`.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<VideoAfterLesson>)]
    pub video_after_lesson: Option<Option<VideoAfterLesson>>,
}

impl LecturePatch {
    /// Names of the fields to change, for the audit log.
    pub fn changed(&self) -> Vec<&'static str> {
        let fields = [
            ("title", self.title.is_some()),
            ("startsAt", self.starts_at.is_some()),
            ("durationMin", self.duration_min.is_some()),
            ("provider", self.provider.is_some()),
            ("description", self.description.is_some()),
            ("classId", self.class_id.is_some()),
            ("courseId", self.course_id.is_some()),
            ("access", self.access.is_some()),
            ("record", self.record.is_some()),
            ("chat", self.chat.is_some()),
            ("moderateQuestions", self.moderate_questions.is_some()),
            ("videoAfterLesson", self.video_after_lesson.is_some()),
        ];
        fields
            .into_iter()
            .filter_map(|(name, set)| set.then_some(name))
            .collect()
    }
}

/// Longest period of the schedule, in days.
const PERIOD_MAX_DAYS: i64 = 366;

/// A period of the schedule. At most 366 days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Period {
    /// First moment.
    pub from: OffsetDateTime,
    /// First moment after it.
    pub to: OffsetDateTime,
}

impl Period {
    /// The period from the query parameters; absent ends are `past` and `ahead` days from now.
    pub fn new(
        from: Option<OffsetDateTime>,
        to: Option<OffsetDateTime>,
        past: i64,
        ahead: i64,
    ) -> ApiResult<Self> {
        let now = OffsetDateTime::now_utc();
        let from = from.unwrap_or_else(|| now - time::Duration::days(past));
        let to = to.unwrap_or_else(|| from.max(now) + time::Duration::days(ahead));
        if from >= to || to - from > time::Duration::days(PERIOD_MAX_DAYS) {
            return Err(ApiError::field(
                "to",
                "range",
                crate::texts::period_too_long(PERIOD_MAX_DAYS),
            ));
        }
        Ok(Self { from, to })
    }
}

/// What administrators do with live lessons. Database changes run on the caller's connection, so
/// that they are committed together with their audit entry.
#[async_trait::async_trait]
pub trait LiveAdmin: Send + Sync + 'static {
    /// The providers that this server has.
    fn providers(&self) -> Vec<LiveProviderKind>;
    /// Lessons that start in the period, earliest first, in every state.
    async fn lectures(&self, period: Period) -> ApiResult<Vec<Lecture>>;
    /// One lesson.
    async fn lecture(&self, id: Uuid) -> ApiResult<Option<Lecture>>;
    /// Plans a lesson and returns its id.
    async fn create_lecture(
        &self,
        conn: &mut PgConnection,
        teacher: Uuid,
        draft: &LectureDraft,
    ) -> ApiResult<Uuid>;
    /// Changes a lesson that has not started.
    async fn update_lecture(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: &LecturePatch,
    ) -> ApiResult<()>;
    /// Starts, ends or cancels the lesson at its provider. Nothing changes in the schedule until
    /// [`LiveAdmin::record`]. Both can be repeated after a failure.
    async fn at_provider(&self, id: Uuid, step: Transition) -> ApiResult<()>;
    /// Records the step in the schedule. Going on air also queues a `live.reminder_due` event for
    /// every reminder of the lesson, in the same transaction.
    async fn record(&self, conn: &mut PgConnection, id: Uuid, step: Transition) -> ApiResult<()>;
    /// Names of classes by id (unknown ids are left out); empty when the server has no classroom.
    async fn class_names(&self, ids: &[Uuid]) -> ApiResult<HashMap<Uuid, String>>;
    /// The numbers of the admin live page; the month is the calendar month in Tashkent (UTC+5)
    /// that contains `now`.
    async fn totals(&self, now: OffsetDateTime) -> ApiResult<LiveTotals>;
    /// The settings of every live lesson.
    async fn settings(&self) -> ApiResult<LiveSettings>;
    /// Changes the settings. Lessons that are over keep their video as it is.
    async fn set_settings(&self, conn: &mut PgConnection, settings: LiveSettings) -> ApiResult<()>;
    /// The lesson's video, its privacy read from the provider now.
    async fn video(&self, id: Uuid) -> ApiResult<LiveVideo>;
    /// Chooses what the lesson's video becomes after the lesson; when the lesson is over, changes
    /// the video now. Audited.
    async fn choose_video(
        &self,
        actor: Uuid,
        id: Uuid,
        choice: Option<VideoAfterLesson>,
    ) -> ApiResult<LiveVideo>;
    /// Makes the video private now, and chooses `private` for the lesson. Audited.
    async fn hide_video(&self, actor: Uuid, id: Uuid, confirm_live: bool) -> ApiResult<LiveVideo>;
    /// Tries a change that failed again, from the first attempt on. Audited.
    async fn retry_video(&self, actor: Uuid, id: Uuid) -> ApiResult<LiveVideo>;
    /// Videos whose change failed at least once and is not made, the given-up ones first.
    async fn video_problems(&self) -> ApiResult<Vec<LiveVideoProblem>>;
}

impl Lecture {
    /// Whether the lesson has ended (with or without a recording).
    pub fn is_over(&self) -> bool {
        matches!(
            self.state,
            LectureState::Ended | LectureState::RecordingReady
        )
    }

    /// Whether the lesson has a video whose privacy we look after (YouTube).
    pub fn has_video_privacy(&self) -> bool {
        self.provider == LiveProviderKind::Youtube
    }

    /// 409 when the lesson is not in the state that the step starts in.
    pub fn check(&self, step: Transition) -> ApiResult<()> {
        if self.state == step.source() {
            return Ok(());
        }
        Err(wrong_state(step))
    }
}

pub(crate) fn wrong_state(step: Transition) -> ApiError {
    ApiError::Conflict(match step {
        Transition::Start => crate::texts::start_needs_scheduled(),
        Transition::End => crate::texts::end_needs_live(),
        Transition::Cancel => crate::texts::cancel_needs_scheduled(),
    })
}
