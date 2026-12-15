//! Use cases of the live module.

use platform::error::{ApiError, ApiResult};
use serde::Deserialize;
use sqlx::PgConnection;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::{LectureState, LiveProviderKind, Transition};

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
}

impl LecturePatch {
    /// Names of the fields to change, for the audit log.
    pub fn changed(&self) -> Vec<&'static str> {
        let fields = [
            ("title", self.title.is_some()),
            ("startsAt", self.starts_at.is_some()),
            ("durationMin", self.duration_min.is_some()),
            ("provider", self.provider.is_some()),
        ];
        fields
            .into_iter()
            .filter_map(|(name, set)| set.then_some(name))
            .collect()
    }
}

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
        if from >= to || to - from > time::Duration::days(366) {
            return Err(ApiError::field(
                "to",
                "range",
                "to must be after from, at most 366 days",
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
    /// Records the step in the schedule.
    async fn record(&self, conn: &mut PgConnection, id: Uuid, step: Transition) -> ApiResult<()>;
}

impl Lecture {
    /// 409 when the lesson is not in the state that the step starts in.
    pub fn check(&self, step: Transition) -> ApiResult<()> {
        if self.state == step.source() {
            return Ok(());
        }
        Err(wrong_state(step))
    }
}

pub(crate) fn wrong_state(step: Transition) -> ApiError {
    ApiError::Conflict(
        match step {
            Transition::Start => "only a scheduled lesson can be started",
            Transition::End => "only a lesson on air can be ended",
            Transition::Cancel => "only a scheduled lesson can be cancelled",
        }
        .to_owned(),
    )
}
