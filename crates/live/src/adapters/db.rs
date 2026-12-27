//! The schedule in PostgreSQL, and the steps that also happen at a provider.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use classroom::app::ClassroomQueries;
use platform::error::{ApiError, ApiResult};
use platform::outbox::{Actor, enqueue};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use time::{Date, OffsetDateTime, UtcOffset};
use uuid::Uuid;

use crate::app::{
    Lecture, LectureDraft, LecturePatch, LiveAdmin, LiveAudit, LiveSettings, LiveTotals, LiveVideo,
    LiveVideoProblem, Period, ReminderDue, wrong_state,
};
use crate::domain::{LectureState, LiveAccess, LiveProviderKind, Transition, VideoAfterLesson};
use crate::provider::{
    LiveProvider, LiveProviderError, LiveProviders, SessionRequest, SessionStatus,
};
use crate::texts;

use super::video::queue_leftover;

/// Most lessons in one answer; a programme has about 24 a month.
const MAX_LECTURES: i64 = 500;
/// How long after its end the worker keeps asking the provider for a lesson's recording.
const RECORDING_POLL_DAYS: i32 = 2;
/// Tashkent time, for the month of the admin statistics (no daylight saving time).
const TASHKENT_HOURS: i8 = 5;
/// Longest title, in characters.
const TITLE_MAX: usize = 200;
/// Longest description, in characters.
const DESCRIPTION_MAX: usize = 2000;
/// Shortest and longest planned length, in minutes.
const DURATION_MIN: i32 = 5;
const DURATION_MAX: i32 = 600;

pub(super) const COLUMNS: &str = "id, title, teacher_id, starts_at, duration_min, state, provider,
    provider_session_id, started_at, ended_at, description, class_id, course_id, access, record,
    chat, moderate_questions, recording_url, peak_viewers, watch_minutes, video_after,
    EXISTS (SELECT FROM live.video_changes c
            WHERE c.provider = lectures.provider
              AND c.provider_session_id = lectures.provider_session_id
              AND c.target = 'private') AS video_hidden";

/// The schedule and the providers.
#[derive(Clone)]
pub struct PgLive {
    pub(crate) pool: PgPool,
    providers: LiveProviders,
    classroom: Option<Arc<dyn ClassroomQueries>>,
    audit: Option<Arc<dyn LiveAudit>>,
}

impl std::fmt::Debug for PgLive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PgLive")
            .field("providers", &self.providers)
            .finish_non_exhaustive()
    }
}

#[derive(sqlx::FromRow)]
pub(super) struct Row {
    id: Uuid,
    title: String,
    teacher_id: Uuid,
    starts_at: OffsetDateTime,
    duration_min: i32,
    state: String,
    provider: String,
    provider_session_id: Option<String>,
    started_at: Option<OffsetDateTime>,
    ended_at: Option<OffsetDateTime>,
    description: Option<String>,
    class_id: Option<Uuid>,
    course_id: Option<Uuid>,
    access: String,
    record: bool,
    chat: bool,
    moderate_questions: bool,
    recording_url: Option<String>,
    peak_viewers: i32,
    watch_minutes: i64,
    video_after: Option<String>,
    video_hidden: bool,
}

impl TryFrom<Row> for Lecture {
    type Error = anyhow::Error;

    fn try_from(row: Row) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id,
            title: row.title,
            teacher_id: row.teacher_id,
            starts_at: row.starts_at,
            duration_min: row.duration_min,
            state: row.state.parse()?,
            provider: row.provider.parse()?,
            provider_session_id: row.provider_session_id,
            started_at: row.started_at,
            ended_at: row.ended_at,
            description: row.description,
            class_id: row.class_id,
            course_id: row.course_id,
            access: row.access.parse()?,
            record: row.record,
            chat: row.chat,
            moderate_questions: row.moderate_questions,
            recording_url: row.recording_url,
            peak_viewers: row.peak_viewers,
            watch_minutes: row.watch_minutes,
            video_after: row.video_after.map(|after| after.parse()).transpose()?,
            video_hidden: row.video_hidden,
        })
    }
}

fn lectures(rows: Vec<Row>) -> ApiResult<Vec<Lecture>> {
    let lectures: anyhow::Result<Vec<_>> = rows.into_iter().map(Lecture::try_from).collect();
    Ok(lectures?)
}

/// Which lessons of a period.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ScheduleFilter {
    pub class_id: Option<Uuid>,
    pub course_id: Option<Uuid>,
    pub state: Option<LectureState>,
    pub teacher: Option<Uuid>,
}

/// Attendance of the ended lessons of a class: the users who joined each one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ClassAttendance {
    pub lessons: Vec<Uuid>,
    pub joined: HashMap<Uuid, HashSet<Uuid>>,
}

impl PgLive {
    /// The schedule over a pool, with the providers of this server. Class names stay unknown
    /// until [`PgLive::with_classroom`].
    pub fn new(pool: PgPool, providers: LiveProviders) -> Self {
        Self {
            pool,
            providers,
            classroom: None,
            audit: None,
        }
    }

    /// Adds the audit log. Without it the changes of a video that are audited are refused.
    #[must_use]
    pub fn with_audit(mut self, audit: Arc<dyn LiveAudit>) -> Self {
        self.audit = Some(audit);
        self
    }

    pub(super) fn audit(&self) -> anyhow::Result<&Arc<dyn LiveAudit>> {
        self.audit
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("the live module has no audit log"))
    }

    /// Adds the classroom module, for the names of classes.
    #[must_use]
    pub fn with_classroom(mut self, classroom: Arc<dyn ClassroomQueries>) -> Self {
        self.classroom = Some(classroom);
        self
    }

    /// The lesson whose session at `provider` has this id (provider callbacks).
    pub async fn lecture_by_session(
        &self,
        provider: LiveProviderKind,
        session: &str,
    ) -> anyhow::Result<Option<Uuid>> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM live.lectures WHERE provider = $1 AND provider_session_id = $2",
        )
        .bind(provider.as_str())
        .bind(session)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Marks the recording of an ended lesson as ready (`ended` → `recording_ready`). Returns
    /// whether it changed anything: `false` when the lesson is in another state, for example
    /// because a callback and the poll both saw the recording, or its video is private: a private
    /// video cannot be watched on our page.
    pub async fn recording_ready(&self, lecture: Uuid, url: &str) -> anyhow::Result<bool> {
        let changed = sqlx::query(
            "UPDATE live.lectures
             SET state = 'recording_ready', recording_url = $2, recording_ready_at = now(),
                 updated_at = now()
             WHERE id = $1 AND state = 'ended'
               AND NOT EXISTS (SELECT FROM live.video_changes c
                               WHERE c.provider = lectures.provider
                                 AND c.provider_session_id = lectures.provider_session_id
                                 AND c.target = 'private')",
        )
        .bind(lecture)
        .bind(url)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(changed == 1)
    }

    /// Asks the providers for the recordings of recorded lessons that ended in the last days and
    /// marks the ones they have as ready (the worker's `live-recording-poll` job, through
    /// `providers::recordings::RecordingPoll`; 2 days, most recently ended first, D-107). Returns how many
    /// became ready. A provider that fails is asked again next time. A lesson whose video was made
    /// `unlisted` again in the last days waits too, however long ago it ended; one whose video is
    /// private is not asked about.
    pub async fn poll_recordings(&self, limit: i64) -> anyhow::Result<usize> {
        let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM live.lectures
             WHERE state = 'ended' AND record AND provider_session_id IS NOT NULL
               AND NOT EXISTS (SELECT FROM live.video_changes c
                               WHERE c.provider = lectures.provider
                                 AND c.provider_session_id = lectures.provider_session_id
                                 AND c.target = 'private')
               AND (ended_at > now() - make_interval(days => $1)
                    OR EXISTS (SELECT FROM live.video_changes c
                               WHERE c.provider = lectures.provider
                                 AND c.provider_session_id = lectures.provider_session_id
                                 AND c.updated_at > now() - make_interval(days => $1)))
             ORDER BY ended_at DESC LIMIT $2"
        )))
        .bind(RECORDING_POLL_DAYS)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        let mut ready = 0;
        for row in rows {
            let lecture = Lecture::try_from(row)?;
            let (Some(provider), Some(session)) = (
                self.providers.get(lecture.provider),
                &lecture.provider_session_id,
            ) else {
                continue;
            };
            match provider.recording(session).await {
                Ok(Some(url)) => {
                    if self.recording_ready(lecture.id, &url).await? {
                        ready += 1;
                    }
                }
                Ok(None) | Err(LiveProviderError::NotFound) => {}
                Err(error) => {
                    tracing::warn!(lecture = %lecture.id, error = %error, "recording poll failed");
                }
            }
        }
        Ok(ready)
    }

    /// Opens a transaction for a change that has no audit entry (a teacher's own lesson).
    pub(crate) async fn begin(&self) -> ApiResult<Transaction<'static, Postgres>> {
        Ok(self.pool.begin().await?)
    }

    /// The providers of this server (provider callbacks).
    pub(crate) fn providers(&self) -> &LiveProviders {
        &self.providers
    }

    /// The provider, or 503 when this server does not have it (any more).
    pub(crate) fn provider(&self, kind: LiveProviderKind) -> ApiResult<&Arc<dyn LiveProvider>> {
        self.providers
            .get(kind)
            .ok_or_else(|| ApiError::Unavailable(texts::provider_not_set_up(kind.as_str())))
    }

    fn check_available(&self, kind: LiveProviderKind) -> ApiResult<()> {
        match self.providers.get(kind) {
            Some(_) => Ok(()),
            None => Err(ApiError::field(
                "provider",
                "unavailable",
                texts::provider_not_set_up(kind.as_str()),
            )),
        }
    }

    pub(super) async fn found(&self, id: Uuid) -> ApiResult<Lecture> {
        self.lecture(id)
            .await?
            .ok_or_else(|| ApiError::not_found(texts::live_lesson_not_found()))
    }

    /// Lessons of a period that pass the filter, earliest first.
    pub(crate) async fn schedule(
        &self,
        period: Period,
        filter: ScheduleFilter,
    ) -> ApiResult<Vec<Lecture>> {
        let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM live.lectures
             WHERE starts_at >= $1 AND starts_at < $2
               AND ($3::uuid IS NULL OR class_id = $3)
               AND ($4::uuid IS NULL OR course_id = $4)
               AND ($5::text IS NULL OR state = $5)
               AND ($6::uuid IS NULL OR teacher_id = $6)
             ORDER BY starts_at, id LIMIT $7"
        )))
        .bind(period.from)
        .bind(period.to)
        .bind(filter.class_id)
        .bind(filter.course_id)
        .bind(filter.state.map(|s| s.as_str()))
        .bind(filter.teacher)
        .bind(MAX_LECTURES)
        .fetch_all(&self.pool)
        .await?;
        lectures(rows)
    }

    /// The lesson's session at the provider, made now if it has none (a scheduled lesson only).
    /// Its id is stored before anything else happens, so a repeated start finds it.
    pub(crate) async fn session(&self, lecture: &Lecture) -> ApiResult<String> {
        if let Some(session) = &lecture.provider_session_id {
            return Ok(session.clone());
        }
        if lecture.state != LectureState::Scheduled {
            return Err(wrong_state(Transition::Start));
        }
        let provider = self.provider(lecture.provider)?;
        let session = provider.create(&session_request(lecture)).await?;
        // When two requests start the lesson at the same time, the first session wins.
        let stored: Option<String> = sqlx::query_scalar(
            "UPDATE live.lectures
             SET provider_session_id = coalesce(provider_session_id, $2), updated_at = now()
             WHERE id = $1 AND state = 'scheduled'
             RETURNING provider_session_id",
        )
        .bind(lecture.id)
        .bind(&session)
        .fetch_optional(&self.pool)
        .await?;
        match stored {
            Some(stored) => Ok(stored),
            None => {
                // Cancelled meanwhile: the session is not the lesson's, so nothing else ends it.
                if lecture.has_video_privacy() {
                    queue_leftover(&self.pool, lecture.provider, &session, lecture.id).await?;
                }
                Err(wrong_state(Transition::Start))
            }
        }
    }

    /// Sets the user's reminder of a scheduled lesson (idempotent).
    pub(crate) async fn set_reminder(&self, lecture: Uuid, user: Uuid) -> ApiResult<()> {
        sqlx::query(
            "INSERT INTO live.reminders (lecture_id, user_id) VALUES ($1, $2)
             ON CONFLICT DO NOTHING",
        )
        .bind(lecture)
        .bind(user)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Removes the user's reminder (idempotent).
    pub(crate) async fn drop_reminder(&self, lecture: Uuid, user: Uuid) -> ApiResult<()> {
        sqlx::query("DELETE FROM live.reminders WHERE lecture_id = $1 AND user_id = $2")
            .bind(lecture)
            .bind(user)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Which of these lessons the user set a reminder for.
    pub(crate) async fn reminders(&self, user: Uuid, ids: &[Uuid]) -> ApiResult<HashSet<Uuid>> {
        if ids.is_empty() {
            return Ok(HashSet::new());
        }
        let found: Vec<Uuid> = sqlx::query_scalar(
            "SELECT lecture_id FROM live.reminders WHERE user_id = $1 AND lecture_id = ANY($2)",
        )
        .bind(user)
        .bind(ids)
        .fetch_all(&self.pool)
        .await?;
        Ok(found.into_iter().collect())
    }

    /// Records that a signed-in user joined a lesson that is on air (first join only).
    pub(crate) async fn attend(&self, lecture: Uuid, user: Uuid) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO live.attendance (lecture_id, user_id)
             SELECT id, $2 FROM live.lectures WHERE id = $1 AND state = 'live'
             ON CONFLICT DO NOTHING",
        )
        .bind(lecture)
        .bind(user)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Who joined each ended lesson of a class.
    pub(crate) async fn class_attendance(&self, class: Uuid) -> ApiResult<ClassAttendance> {
        let lessons: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM live.lectures
             WHERE class_id = $1 AND state IN ('ended', 'recording_ready') ORDER BY id",
        )
        .bind(class)
        .fetch_all(&self.pool)
        .await?;
        let rows: Vec<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT a.lecture_id, a.user_id FROM live.attendance a
             JOIN live.lectures l ON l.id = a.lecture_id
             WHERE l.class_id = $1 AND l.state IN ('ended', 'recording_ready')",
        )
        .bind(class)
        .fetch_all(&self.pool)
        .await?;
        let mut joined: HashMap<Uuid, HashSet<Uuid>> = HashMap::new();
        for (lecture, user) in rows {
            joined.entry(lecture).or_default().insert(user);
        }
        Ok(ClassAttendance { lessons, joined })
    }

    /// Raises the lesson's peak of viewers (on air only).
    pub(crate) async fn raise_peak(&self, lecture: Uuid, viewers: i32) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE live.lectures SET peak_viewers = $2
             WHERE id = $1 AND state = 'live' AND peak_viewers < $2",
        )
        .bind(lecture)
        .bind(viewers)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Adds socket-minutes to the lesson's total.
    pub(crate) async fn add_watch_minutes(
        &self,
        lecture: Uuid,
        minutes: i64,
    ) -> anyhow::Result<()> {
        sqlx::query("UPDATE live.lectures SET watch_minutes = watch_minutes + $2 WHERE id = $1")
            .bind(lecture)
            .bind(minutes)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// States of these lessons (missing ones were deleted).
    pub(crate) async fn states(&self, ids: &[Uuid]) -> anyhow::Result<HashMap<Uuid, LectureState>> {
        let rows: Vec<(Uuid, String)> =
            sqlx::query_as("SELECT id, state FROM live.lectures WHERE id = ANY($1)")
                .bind(ids)
                .fetch_all(&self.pool)
                .await?;
        rows.into_iter()
            .map(|(id, state)| Ok((id, state.parse()?)))
            .collect()
    }

    /// Names of classes, empty without a classroom.
    pub(crate) async fn names_of_classes(
        &self,
        ids: &[Uuid],
    ) -> anyhow::Result<HashMap<Uuid, String>> {
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        match &self.classroom {
            Some(classroom) if !ids.is_empty() => {
                Ok(classroom.class_names(&ids).await?.into_iter().collect())
            }
            _ => Ok(HashMap::new()),
        }
    }
}

fn session_request(lecture: &Lecture) -> SessionRequest {
    SessionRequest {
        lecture: lecture.id,
        title: lecture.title.clone(),
        starts_at: lecture.starts_at,
        duration_min: lecture.duration_min,
        description: lecture.description.clone(),
        access: lecture.access,
        record: lecture.record,
    }
}

fn clean_title(title: &str) -> ApiResult<String> {
    let title = title.trim();
    if title.is_empty() || title.chars().count() > TITLE_MAX {
        return Err(ApiError::field(
            "title",
            "length",
            platform::texts::length_between(1, TITLE_MAX),
        ));
    }
    Ok(title.to_owned())
}

/// Trimmed; empty becomes `None`.
fn clean_description(description: Option<&str>) -> ApiResult<Option<String>> {
    let Some(text) = description.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    if text.chars().count() > DESCRIPTION_MAX {
        return Err(ApiError::field(
            "description",
            "length",
            platform::texts::at_most_chars(DESCRIPTION_MAX),
        ));
    }
    Ok(Some(text.to_owned()))
}

fn check_access(access: LiveAccess, class: Option<Uuid>) -> ApiResult<()> {
    if access == LiveAccess::Class && class.is_none() {
        return Err(ApiError::field(
            "classId",
            "required",
            texts::class_required(),
        ));
    }
    Ok(())
}

fn check_start(at: OffsetDateTime) -> ApiResult<()> {
    if at > OffsetDateTime::now_utc() {
        return Ok(());
    }
    Err(ApiError::field(
        "startsAt",
        "future",
        texts::start_in_past(),
    ))
}

fn check_duration(minutes: i32) -> ApiResult<()> {
    if (DURATION_MIN..=DURATION_MAX).contains(&minutes) {
        return Ok(());
    }
    Err(ApiError::field(
        "durationMin",
        "range",
        platform::texts::between(DURATION_MIN, DURATION_MAX),
    ))
}

/// The calendar month in Tashkent that contains `now`: its first moment and the next month's.
fn tashkent_month(now: OffsetDateTime) -> ApiResult<(OffsetDateTime, OffsetDateTime)> {
    let offset = UtcOffset::from_hms(TASHKENT_HOURS, 0, 0).map_err(anyhow::Error::from)?;
    let local = now.to_offset(offset);
    let first =
        Date::from_calendar_date(local.year(), local.month(), 1).map_err(anyhow::Error::from)?;
    let (year, month) = match local.month() {
        time::Month::December => (local.year() + 1, time::Month::January),
        month => (local.year(), month.next()),
    };
    let next = Date::from_calendar_date(year, month, 1).map_err(anyhow::Error::from)?;
    Ok((
        first.midnight().assume_offset(offset),
        next.midnight().assume_offset(offset),
    ))
}

#[async_trait::async_trait]
impl LiveAdmin for PgLive {
    fn providers(&self) -> Vec<LiveProviderKind> {
        self.providers.available().collect()
    }

    async fn lectures(&self, period: Period) -> ApiResult<Vec<Lecture>> {
        self.schedule(period, ScheduleFilter::default()).await
    }

    async fn lecture(&self, id: Uuid) -> ApiResult<Option<Lecture>> {
        let row: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM live.lectures WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(Lecture::try_from).transpose()?)
    }

    async fn create_lecture(
        &self,
        conn: &mut PgConnection,
        teacher: Uuid,
        draft: &LectureDraft,
    ) -> ApiResult<Uuid> {
        let title = clean_title(&draft.title)?;
        check_start(draft.starts_at)?;
        check_duration(draft.duration_min)?;
        let description = clean_description(draft.description.as_deref())?;
        check_access(draft.access, draft.class_id)?;
        self.check_available(draft.provider)?;
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO live.lectures
                (id, title, teacher_id, starts_at, duration_min, provider, description, class_id,
                 course_id, access, record, chat, moderate_questions, video_after)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
        )
        .bind(id)
        .bind(title)
        .bind(teacher)
        .bind(draft.starts_at)
        .bind(draft.duration_min)
        .bind(draft.provider.as_str())
        .bind(description)
        .bind(draft.class_id)
        .bind(draft.course_id)
        .bind(draft.access.as_str())
        .bind(draft.record)
        .bind(draft.chat)
        .bind(draft.moderate_questions)
        .bind(draft.video_after_lesson.map(|after| after.as_str()))
        .execute(conn)
        .await?;
        Ok(id)
    }

    async fn update_lecture(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: &LecturePatch,
    ) -> ApiResult<()> {
        let title = patch.title.as_deref().map(clean_title).transpose()?;
        patch.starts_at.map(check_start).transpose()?;
        patch.duration_min.map(check_duration).transpose()?;
        let description = patch
            .description
            .as_ref()
            .map(|d| clean_description(d.as_deref()))
            .transpose()?;
        let old: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM live.lectures WHERE id = $1 FOR UPDATE"
        )))
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::live_lesson_not_found()))?;
        let old = Lecture::try_from(old)?;
        if old.state != LectureState::Scheduled {
            return Err(ApiError::Conflict(texts::only_scheduled_changes()));
        }
        if let Some(provider) = patch.provider
            && provider != old.provider
        {
            self.check_available(provider)?;
            if old.provider_session_id.is_some() {
                return Err(ApiError::Conflict(texts::provider_session_exists()));
            }
        }
        let class_id = patch.class_id.unwrap_or(old.class_id);
        let access = patch.access.unwrap_or(old.access);
        check_access(access, class_id)?;
        let new = Lecture {
            title: title.unwrap_or(old.title.clone()),
            starts_at: patch.starts_at.unwrap_or(old.starts_at),
            duration_min: patch.duration_min.unwrap_or(old.duration_min),
            provider: patch.provider.unwrap_or(old.provider),
            description: description.unwrap_or(old.description.clone()),
            class_id,
            course_id: patch.course_id.unwrap_or(old.course_id),
            access,
            record: patch.record.unwrap_or(old.record),
            chat: patch.chat.unwrap_or(old.chat),
            moderate_questions: patch.moderate_questions.unwrap_or(old.moderate_questions),
            video_after: patch.video_after_lesson.unwrap_or(old.video_after),
            ..old.clone()
        };
        sqlx::query(
            "UPDATE live.lectures SET
               title = $2, starts_at = $3, duration_min = $4, provider = $5, description = $6,
               class_id = $7, course_id = $8, access = $9, record = $10, chat = $11,
               moderate_questions = $12, video_after = $13, updated_at = now()
             WHERE id = $1",
        )
        .bind(id)
        .bind(&new.title)
        .bind(new.starts_at)
        .bind(new.duration_min)
        .bind(new.provider.as_str())
        .bind(&new.description)
        .bind(new.class_id)
        .bind(new.course_id)
        .bind(new.access.as_str())
        .bind(new.record)
        .bind(new.chat)
        .bind(new.moderate_questions)
        .bind(new.video_after.map(|after| after.as_str()))
        .execute(&mut *conn)
        .await?;
        // A session made by an earlier attempt to start keeps up with the plan. A failure here
        // rolls the change back.
        if let Some(session) = &old.provider_session_id {
            let provider = self.provider(new.provider)?;
            provider.update(session, &session_request(&new)).await?;
        }
        Ok(())
    }

    async fn at_provider(&self, id: Uuid, step: Transition) -> ApiResult<()> {
        let lecture = self.found(id).await?;
        lecture.check(step)?;
        match (step, &lecture.provider_session_id) {
            (Transition::Start, _) => {
                let provider = self.provider(lecture.provider)?;
                let session = self.session(&lecture).await?;
                match provider.status(&session).await? {
                    // An earlier start reached the provider, but we did not get to record it.
                    SessionStatus::Live => Ok(()),
                    SessionStatus::Created => Ok(provider.start(&session).await?),
                    SessionStatus::Ended => {
                        Err(ApiError::Conflict(texts::provider_session_ended()))
                    }
                }
            }
            (Transition::End | Transition::Cancel, Some(session)) => {
                match self.provider(lecture.provider)?.end(session).await {
                    // Gone at the provider: that is what we want.
                    Ok(()) | Err(LiveProviderError::NotFound) => Ok(()),
                    // The lesson is cancelled all the same: `record` leaves its video to the
                    // worker, which deletes it or makes it private (D-272).
                    Err(error) if step == Transition::Cancel && lecture.has_video_privacy() => {
                        tracing::warn!(lecture = %id, error = %error, "a cancelled lesson's broadcast was not removed yet");
                        Ok(())
                    }
                    Err(error) => Err(error.into()),
                }
            }
            (Transition::End | Transition::Cancel, None) => Ok(()),
        }
    }

    async fn record(&self, conn: &mut PgConnection, id: Uuid, step: Transition) -> ApiResult<()> {
        let title: Option<String> = sqlx::query_scalar(
            "UPDATE live.lectures SET
               state = $3,
               started_at = CASE WHEN $3 = 'live' THEN now() ELSE started_at END,
               ended_at = CASE WHEN $3 = 'ended' THEN now() ELSE ended_at END,
               updated_at = now()
             WHERE id = $1 AND state = $2
             RETURNING title",
        )
        .bind(id)
        .bind(step.source().as_str())
        .bind(step.target().as_str())
        .fetch_optional(&mut *conn)
        .await?;
        let Some(title) = title else {
            return Err(wrong_state(step));
        };
        self.queue_after(conn, id, step).await?;
        if step == Transition::Start {
            let holders: Vec<Uuid> = sqlx::query_scalar(
                "UPDATE live.reminders SET notified_at = now()
                 WHERE lecture_id = $1 AND notified_at IS NULL
                 RETURNING user_id",
            )
            .bind(id)
            .fetch_all(&mut *conn)
            .await?;
            for user_id in holders {
                let event = ReminderDue {
                    user_id,
                    lecture_id: id,
                    title: title.clone(),
                };
                enqueue(&mut *conn, crate::SCHEMA, Actor::System, &event).await?;
            }
        }
        Ok(())
    }

    async fn class_names(&self, ids: &[Uuid]) -> ApiResult<HashMap<Uuid, String>> {
        Ok(self.names_of_classes(ids).await?)
    }

    async fn totals(&self, now: OffsetDateTime) -> ApiResult<LiveTotals> {
        let (from, to) = tashkent_month(now)?;
        let (month_lessons, watch_minutes, recordings, recording_minutes): (i64, i64, i64, i64) =
            sqlx::query_as(
                "SELECT
                   count(*) FILTER (WHERE in_month),
                   coalesce(sum(watch_minutes) FILTER (WHERE in_month), 0)::bigint,
                   count(*) FILTER (WHERE state = 'recording_ready'),
                   coalesce(sum(floor(extract(epoch FROM ended_at - started_at) / 60))
                            FILTER (WHERE state = 'recording_ready'), 0)::bigint
                 FROM (SELECT *, state <> 'cancelled' AND starts_at >= $1 AND starts_at < $2
                                 AS in_month
                       FROM live.lectures) l",
            )
            .bind(from)
            .bind(to)
            .fetch_one(&self.pool)
            .await?;
        Ok(LiveTotals {
            month_lessons,
            watch_minutes,
            recordings,
            recording_minutes,
        })
    }

    async fn settings(&self) -> ApiResult<LiveSettings> {
        Ok(LiveSettings {
            video_after_lesson: self.default_after().await?,
        })
    }

    async fn set_settings(&self, conn: &mut PgConnection, settings: LiveSettings) -> ApiResult<()> {
        sqlx::query(
            "INSERT INTO live.settings (video_after) VALUES ($1)
             ON CONFLICT (one) DO UPDATE SET video_after = excluded.video_after, updated_at = now()",
        )
        .bind(settings.video_after_lesson.as_str())
        .execute(conn)
        .await?;
        Ok(())
    }

    async fn video(&self, id: Uuid) -> ApiResult<LiveVideo> {
        self.video_of(&self.found(id).await?).await
    }

    async fn choose_video(
        &self,
        actor: Uuid,
        id: Uuid,
        choice: Option<VideoAfterLesson>,
    ) -> ApiResult<LiveVideo> {
        self.choose(actor, id, choice).await
    }

    async fn hide_video(&self, actor: Uuid, id: Uuid, confirm_live: bool) -> ApiResult<LiveVideo> {
        self.hide(actor, id, confirm_live).await
    }

    async fn retry_video(&self, actor: Uuid, id: Uuid) -> ApiResult<LiveVideo> {
        self.retry(actor, id).await
    }

    async fn video_problems(&self) -> ApiResult<Vec<LiveVideoProblem>> {
        self.problems().await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_month_is_counted_in_tashkent() {
        // 2026-01-31 20:00 UTC is already February 1st in Tashkent.
        let now = time::macros::datetime!(2026-01-31 20:00 UTC);
        let (from, to) = tashkent_month(now).unwrap();
        assert_eq!(from, time::macros::datetime!(2026-01-31 19:00 UTC));
        assert_eq!(to, time::macros::datetime!(2026-02-28 19:00 UTC));
        let december = time::macros::datetime!(2026-12-15 12:00 UTC);
        let (_, to) = tashkent_month(december).unwrap();
        assert_eq!(to, time::macros::datetime!(2026-12-31 19:00 UTC));
    }
}
