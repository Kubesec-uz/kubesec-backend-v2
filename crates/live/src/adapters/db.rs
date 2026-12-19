//! The schedule in PostgreSQL, and the steps that also happen at a provider.

use std::sync::Arc;

use platform::error::{ApiError, ApiResult};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::app::{Lecture, LectureDraft, LecturePatch, LiveAdmin, Period, wrong_state};
use crate::domain::{LectureState, LiveAccess, LiveProviderKind, Transition};
use crate::provider::{
    LiveProvider, LiveProviderError, LiveProviders, SessionRequest, SessionStatus,
};

/// Most lessons in one answer; a programme has about 24 a month.
const MAX_LECTURES: i64 = 500;

/// The schedule and the providers.
#[derive(Debug, Clone)]
pub struct PgLive {
    pool: PgPool,
    providers: LiveProviders,
}

struct Row {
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
        })
    }
}

impl PgLive {
    /// The schedule over a pool, with the providers of this server.
    pub fn new(pool: PgPool, providers: LiveProviders) -> Self {
        Self { pool, providers }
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
    /// because a callback and the poll both saw the recording.
    pub async fn recording_ready(&self, lecture: Uuid, url: &str) -> anyhow::Result<bool> {
        let changed = sqlx::query(
            "UPDATE live.lectures
             SET state = 'recording_ready', recording_url = $2, recording_ready_at = now(),
                 updated_at = now()
             WHERE id = $1 AND state = 'ended'",
        )
        .bind(lecture)
        .bind(url)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(changed == 1)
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
            .ok_or_else(|| ApiError::Unavailable(format!("the live provider {kind} is not set up")))
    }

    fn check_available(&self, kind: LiveProviderKind) -> ApiResult<()> {
        match self.providers.get(kind) {
            Some(_) => Ok(()),
            None => Err(ApiError::field(
                "provider",
                "unavailable",
                format!("the live provider {kind} is not set up"),
            )),
        }
    }

    async fn found(&self, id: Uuid) -> ApiResult<Lecture> {
        self.lecture(id)
            .await?
            .ok_or_else(|| ApiError::not_found("live lesson"))
    }

    /// The lesson's session at the provider. Its id is stored before anything else happens, so a
    /// repeated start finds it.
    async fn session(
        &self,
        lecture: &Lecture,
        provider: &Arc<dyn LiveProvider>,
    ) -> ApiResult<String> {
        if let Some(session) = &lecture.provider_session_id {
            return Ok(session.clone());
        }
        let session = provider
            .create(&SessionRequest {
                lecture: lecture.id,
                title: lecture.title.clone(),
                starts_at: lecture.starts_at,
                duration_min: lecture.duration_min,
                description: None,
                access: LiveAccess::SignedIn,
                record: true,
            })
            .await?;
        // When two requests start the lesson at the same time, the first session wins.
        let stored = sqlx::query_scalar!(
            r#"
            UPDATE live.lectures
            SET provider_session_id = coalesce(provider_session_id, $2), updated_at = now()
            WHERE id = $1 AND state = 'scheduled'
            RETURNING provider_session_id AS "id!"
            "#,
            lecture.id,
            session
        )
        .fetch_optional(&self.pool)
        .await?;
        stored.ok_or_else(|| wrong_state(Transition::Start))
    }
}

fn clean_title(title: &str) -> ApiResult<String> {
    let title = title.trim();
    if title.is_empty() || title.chars().count() > 200 {
        return Err(ApiError::field(
            "title",
            "length",
            "title must have 1 to 200 characters",
        ));
    }
    Ok(title.to_owned())
}

fn check_start(at: OffsetDateTime) -> ApiResult<()> {
    if at > OffsetDateTime::now_utc() {
        return Ok(());
    }
    Err(ApiError::field(
        "startsAt",
        "future",
        "startsAt must be in the future",
    ))
}

fn check_duration(minutes: i32) -> ApiResult<()> {
    if (5..=600).contains(&minutes) {
        return Ok(());
    }
    Err(ApiError::field(
        "durationMin",
        "range",
        "durationMin must be between 5 and 600",
    ))
}

#[async_trait::async_trait]
impl LiveAdmin for PgLive {
    fn providers(&self) -> Vec<LiveProviderKind> {
        self.providers.available().collect()
    }

    async fn lectures(&self, period: Period) -> ApiResult<Vec<Lecture>> {
        let rows = sqlx::query_as!(
            Row,
            "SELECT id, title, teacher_id, starts_at, duration_min, state, provider,
                    provider_session_id, started_at, ended_at
             FROM live.lectures WHERE starts_at >= $1 AND starts_at < $2
             ORDER BY starts_at, id LIMIT $3",
            period.from,
            period.to,
            MAX_LECTURES
        )
        .fetch_all(&self.pool)
        .await?;
        let lectures: anyhow::Result<Vec<_>> = rows.into_iter().map(Lecture::try_from).collect();
        Ok(lectures?)
    }

    async fn lecture(&self, id: Uuid) -> ApiResult<Option<Lecture>> {
        let row = sqlx::query_as!(
            Row,
            "SELECT id, title, teacher_id, starts_at, duration_min, state, provider,
                    provider_session_id, started_at, ended_at
             FROM live.lectures WHERE id = $1",
            id
        )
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
        self.check_available(draft.provider)?;
        let id = Uuid::now_v7();
        sqlx::query!(
            "INSERT INTO live.lectures (id, title, teacher_id, starts_at, duration_min, provider)
             VALUES ($1, $2, $3, $4, $5, $6)",
            id,
            title,
            teacher,
            draft.starts_at,
            draft.duration_min,
            draft.provider.as_str()
        )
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
        let old = sqlx::query!(
            "SELECT state, provider, provider_session_id FROM live.lectures WHERE id = $1 FOR UPDATE",
            id
        )
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| ApiError::not_found("live lesson"))?;
        if old.state != LectureState::Scheduled.as_str() {
            return Err(ApiError::Conflict(
                "only a scheduled lesson can be changed".to_owned(),
            ));
        }
        if let Some(provider) = patch.provider
            && provider.as_str() != old.provider
        {
            self.check_available(provider)?;
            if old.provider_session_id.is_some() {
                return Err(ApiError::Conflict(
                    "the lesson already has a session at its provider; cancel it and plan a new one"
                        .to_owned(),
                ));
            }
        }
        sqlx::query!(
            "UPDATE live.lectures SET
               title = coalesce($2, title),
               starts_at = coalesce($3, starts_at),
               duration_min = coalesce($4, duration_min),
               provider = coalesce($5, provider),
               updated_at = now()
             WHERE id = $1",
            id,
            title,
            patch.starts_at,
            patch.duration_min,
            patch.provider.map(|p| p.as_str())
        )
        .execute(conn)
        .await?;
        Ok(())
    }

    async fn at_provider(&self, id: Uuid, step: Transition) -> ApiResult<()> {
        let lecture = self.found(id).await?;
        lecture.check(step)?;
        match (step, &lecture.provider_session_id) {
            (Transition::Start, _) => {
                let provider = self.provider(lecture.provider)?;
                let session = self.session(&lecture, provider).await?;
                match provider.status(&session).await? {
                    // An earlier start reached the provider, but we did not get to record it.
                    SessionStatus::Live => Ok(()),
                    SessionStatus::Created => Ok(provider.start(&session).await?),
                    SessionStatus::Ended => Err(ApiError::Conflict(
                        "the session has already ended at the provider".to_owned(),
                    )),
                }
            }
            (Transition::End | Transition::Cancel, Some(session)) => {
                match self.provider(lecture.provider)?.end(session).await {
                    // Gone at the provider: that is what we want.
                    Ok(()) | Err(LiveProviderError::NotFound) => Ok(()),
                    Err(error) => Err(error.into()),
                }
            }
            (Transition::End | Transition::Cancel, None) => Ok(()),
        }
    }

    async fn record(&self, conn: &mut PgConnection, id: Uuid, step: Transition) -> ApiResult<()> {
        let done = sqlx::query!(
            "UPDATE live.lectures SET
               state = $3,
               started_at = CASE WHEN $3 = 'live' THEN now() ELSE started_at END,
               ended_at = CASE WHEN $3 = 'ended' THEN now() ELSE ended_at END,
               updated_at = now()
             WHERE id = $1 AND state = $2",
            id,
            step.source().as_str(),
            step.target().as_str()
        )
        .execute(conn)
        .await?;
        if done.rows_affected() == 0 {
            return Err(wrong_state(step));
        }
        Ok(())
    }
}
