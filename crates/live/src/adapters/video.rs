//! A lesson's video at its provider: who can see it, and the changes that the lesson's end, its
//! teacher or an administrator ask for (docs/decisions.md D-270 on).
//!
//! A change is first stored in `live.video_changes`, together with what caused it, and then made:
//! right away for a person who waits for it, and by the worker for the rest and for every retry.

use platform::error::{ApiError, ApiResult};
use platform::time_fmt::rfc3339;
use serde_json::json;
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::db::PgLive;
use crate::app::{
    AuditEntry, Lecture, LiveAdmin, LiveVideo, LiveVideoAfter, LiveVideoChange, LiveVideoProblem,
};
use crate::domain::{
    LectureState, LiveProviderKind, Transition, VideoAfterLesson, VideoChangeState, VideoPrivacy,
    VideoProblem,
};
use crate::provider::{LiveProvider, LiveProviderError};
use crate::texts;

/// Seconds until the next attempt after the first, second, … failed one. One more attempt follows
/// the last wait: about 34 hours in all, so that a used-up daily quota does not end in an error.
const WAITS: [i32; 9] = [30, 120, 600, 1800, 3600, 10_800, 21_600, 43_200, 43_200];
/// Longest stored message of the provider, in characters.
const DETAIL_MAX: usize = 500;
/// Most problems in one answer.
const MAX_PROBLEMS: i64 = 100;

const CHANGE_COLUMNS: &str = "c.provider, c.provider_session_id, c.lecture_id, c.reason, c.target,
    c.state, c.revision, c.attempts, c.next_attempt_at, c.problem, c.detail, c.privacy, c.removed,
    c.updated_at";

#[derive(sqlx::FromRow)]
struct ChangeRow {
    provider: String,
    provider_session_id: String,
    lecture_id: Uuid,
    reason: String,
    target: String,
    state: String,
    revision: i32,
    attempts: i32,
    next_attempt_at: OffsetDateTime,
    problem: Option<String>,
    detail: Option<String>,
    privacy: Option<String>,
    removed: bool,
    updated_at: OffsetDateTime,
}

impl ChangeRow {
    fn target(&self) -> anyhow::Result<VideoAfterLesson> {
        Ok(self.target.parse()?)
    }

    /// Whether the video should be deleted rather than kept: its lesson never took place.
    fn removes(&self) -> bool {
        matches!(self.reason.as_str(), "cancelled" | "leftover")
    }

    fn view(self) -> anyhow::Result<LiveVideoChange> {
        let state = self.state.parse()?;
        Ok(LiveVideoChange {
            target: self.target()?,
            state,
            attempts: self.attempts,
            problem: self.problem.map(|p| p.parse()).transpose()?,
            detail: self.detail,
            next_attempt_at: (state == VideoChangeState::Pending)
                .then(|| rfc3339(self.next_attempt_at)),
            removed: self.removed,
            updated_at: rfc3339(self.updated_at),
        })
    }
}

/// What a finished change left.
enum Made {
    /// The video has this privacy, read back.
    Set(VideoPrivacy),
    /// There is no video any more.
    Removed,
}

/// A provider's error for the admin app and the log: the kind, and its words.
fn problem_of(error: &LiveProviderError) -> (VideoProblem, String) {
    let (problem, detail) = match error {
        LiveProviderError::NotFound => (VideoProblem::NotFound, error.to_string()),
        LiveProviderError::Rejected(reason) => (VideoProblem::Refused, reason.clone()),
        LiveProviderError::NotUnlisted(_) => (VideoProblem::Refused, error.to_string()),
        LiveProviderError::Unavailable(cause) => (VideoProblem::Unavailable, format!("{cause:#}")),
    };
    (problem, detail.chars().take(DETAIL_MAX).collect())
}

/// Leaves a session that belongs to no lesson (it could not be finished, or its lesson was
/// cancelled meanwhile) to the worker, which deletes its video or makes it private.
pub(crate) async fn queue_leftover(
    pool: &PgPool,
    provider: LiveProviderKind,
    session: &str,
    lecture: Uuid,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO live.video_changes (provider, provider_session_id, lecture_id, reason, target)
         VALUES ($1, $2, $3, 'leftover', 'private')
         ON CONFLICT DO NOTHING",
    )
    .bind(provider.as_str())
    .bind(session)
    .bind(lecture)
    .execute(pool)
    .await?;
    Ok(())
}

/// A lesson's session at its provider.
struct Video<'a> {
    provider: LiveProviderKind,
    session: &'a str,
    lecture: Uuid,
}

/// Asks for a change of the lesson's video; a newer wish replaces an older one.
async fn queue(
    conn: &mut PgConnection,
    video: &Video<'_>,
    reason: &str,
    target: VideoAfterLesson,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO live.video_changes (provider, provider_session_id, lecture_id, reason, target)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (provider, provider_session_id) DO UPDATE SET
           reason = excluded.reason, target = excluded.target, state = 'pending',
           revision = video_changes.revision + 1, attempts = 0, next_attempt_at = now(),
           problem = NULL, detail = NULL, updated_at = now()",
    )
    .bind(video.provider.as_str())
    .bind(video.session)
    .bind(video.lecture)
    .bind(reason)
    .bind(target.as_str())
    .execute(&mut *conn)
    .await?;
    if target == VideoAfterLesson::Private {
        // The recording cannot be watched any more: stop offering it now, whatever YouTube says.
        sqlx::query(
            "UPDATE live.lectures
             SET state = 'ended', recording_url = NULL, recording_ready_at = NULL,
                 updated_at = now()
             WHERE id = $1 AND state = 'recording_ready'",
        )
        .bind(video.lecture)
        .execute(conn)
        .await?;
    }
    Ok(())
}

impl PgLive {
    /// The setting of the platform for videos after their lesson; `private` until it is changed.
    pub(crate) async fn default_after(&self) -> ApiResult<VideoAfterLesson> {
        let stored: Option<String> = sqlx::query_scalar("SELECT video_after FROM live.settings")
            .fetch_optional(&self.pool)
            .await?;
        Ok(match stored {
            Some(stored) => stored
                .parse::<VideoAfterLesson>()
                .map_err(anyhow::Error::from)?,
            None => VideoAfterLesson::Private,
        })
    }

    /// What the end or the cancelling of a lesson means for its video, on the transaction that
    /// records the step.
    pub(super) async fn queue_after(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        step: Transition,
    ) -> ApiResult<()> {
        let reason = match step {
            Transition::Start => return Ok(()),
            Transition::End => "ended",
            Transition::Cancel => "cancelled",
        };
        let row: Option<(String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT provider_session_id, video_after, (SELECT video_after FROM live.settings)
             FROM live.lectures
             WHERE id = $1 AND provider = 'youtube' AND provider_session_id IS NOT NULL",
        )
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?;
        let Some((session, choice, default)) = row else {
            return Ok(());
        };
        let target = match (step, choice.or(default)) {
            (Transition::Cancel, _) | (_, None) => VideoAfterLesson::Private,
            (_, Some(after)) => after.parse().map_err(anyhow::Error::from)?,
        };
        let video = Video {
            provider: LiveProviderKind::Youtube,
            session: &session,
            lecture: id,
        };
        queue(conn, &video, reason, target).await?;
        Ok(())
    }

    async fn change_of(&self, lecture: &Lecture) -> ApiResult<Option<ChangeRow>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {CHANGE_COLUMNS} FROM live.video_changes c
             WHERE c.provider = $1 AND c.provider_session_id = $2"
        )))
        .bind(lecture.provider.as_str())
        .bind(&lecture.provider_session_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// The lesson's video as its teacher and administrators see it.
    pub(super) async fn video_of(&self, lecture: &Lecture) -> ApiResult<LiveVideo> {
        let after_lesson = LiveVideoAfter::new(lecture.video_after, self.default_after().await?);
        let mut video = LiveVideo {
            privacy: None,
            problem: None,
            detail: None,
            simulated: false,
            after_lesson,
            change: None,
            can_hide: false,
        };
        let Some(session) = lecture
            .provider_session_id
            .as_deref()
            .filter(|_| lecture.has_video_privacy())
        else {
            return Ok(video);
        };
        let change = self.change_of(lecture).await?;
        let removed = change.as_ref().is_some_and(|c| c.removed);
        let provider = self.provider(lecture.provider).ok();
        video.simulated = provider.is_some_and(|p| p.simulated());
        // The fake keeps its videos per process: what the worker's fake changed is known here
        // only from the stored change.
        let made = change
            .as_ref()
            .filter(|c| video.simulated && c.state == VideoChangeState::Done.as_str())
            .and_then(|c| c.privacy.as_deref())
            .and_then(|p| p.parse::<VideoPrivacy>().ok());
        if let Some(made) = made {
            video.privacy = Some(made);
        } else if !removed {
            match provider {
                Some(provider) => match provider.privacy(session).await {
                    Ok(privacy) => video.privacy = privacy,
                    Err(error) => {
                        let (problem, detail) = problem_of(&error);
                        tracing::warn!(lecture = %lecture.id, %detail, "a video's privacy could not be read");
                        (video.problem, video.detail) = (Some(problem), Some(detail));
                    }
                },
                None => video.problem = Some(VideoProblem::Unavailable),
            }
        }
        video.can_hide = !removed
            && (lecture.state == LectureState::Live || lecture.is_over())
            && video.privacy != Some(VideoPrivacy::Private);
        video.change = change.map(ChangeRow::view).transpose()?;
        Ok(video)
    }

    /// The lesson with a video whose privacy can be chosen, or 409.
    async fn with_video(&self, id: Uuid) -> ApiResult<Lecture> {
        let lecture = self.found(id).await?;
        if !lecture.has_video_privacy() {
            return Err(ApiError::Conflict(texts::no_video_privacy()));
        }
        if lecture.state == LectureState::Cancelled {
            return Err(ApiError::Conflict(texts::lesson_cancelled()));
        }
        Ok(lecture)
    }

    /// Stores the lesson's choice, and what it changes now, with the audit entry.
    async fn store_choice(
        &self,
        lecture: &Lecture,
        choice: Option<VideoAfterLesson>,
        change: Option<(&str, VideoAfterLesson)>,
        entry: AuditEntry,
    ) -> ApiResult<()> {
        let mut tx = self.pool.begin().await?;
        // The state is checked again: a lesson that ended meanwhile has queued its own change.
        let stored = sqlx::query(
            "UPDATE live.lectures SET video_after = $2, updated_at = now()
             WHERE id = $1
               AND (state = $3 OR (state IN ('ended', 'recording_ready') AND $4))",
        )
        .bind(lecture.id)
        .bind(choice.map(|after| after.as_str()))
        .bind(lecture.state.as_str())
        .bind(lecture.is_over())
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if stored == 0 {
            return Err(ApiError::Conflict(texts::lesson_changed_meanwhile()));
        }
        if let (Some((reason, target)), Some(session)) = (change, &lecture.provider_session_id) {
            let video = Video {
                provider: lecture.provider,
                session,
                lecture: lecture.id,
            };
            queue(&mut tx, &video, reason, target).await?;
        }
        self.audit()?.write(&mut tx, &entry).await?;
        tx.commit().await?;
        Ok(())
    }

    /// See [`LiveAdmin::choose_video`].
    pub(super) async fn choose(
        &self,
        actor: Uuid,
        id: Uuid,
        choice: Option<VideoAfterLesson>,
    ) -> ApiResult<LiveVideo> {
        let lecture = self.with_video(id).await?;
        let after = LiveVideoAfter::new(choice, self.default_after().await?);
        let entry = AuditEntry {
            actor: Some(actor),
            action: "live.video_after",
            lecture: id,
            details: json!({ "choice": choice, "effective": after.effective,
                             "state": lecture.state }),
            failed: false,
        };
        // Before the end the choice only waits for it: a broadcast is unlisted until then, and one
        // that was hidden on air stays hidden.
        let change = lecture.is_over().then_some(("choice", after.effective));
        self.store_choice(&lecture, choice, change, entry).await?;
        self.make_now(&lecture).await?;
        self.video(id).await
    }

    /// See [`LiveAdmin::hide_video`].
    pub(super) async fn hide(
        &self,
        actor: Uuid,
        id: Uuid,
        confirm_live: bool,
    ) -> ApiResult<LiveVideo> {
        let lecture = self.with_video(id).await?;
        if lecture.state == LectureState::Scheduled {
            return Err(ApiError::Conflict(texts::nothing_to_hide()));
        }
        if lecture.state == LectureState::Live && !confirm_live {
            return Err(ApiError::Conflict(texts::hide_on_air()).with_code("lesson-on-air"));
        }
        let entry = AuditEntry {
            actor: Some(actor),
            action: "live.video_hide",
            lecture: id,
            details: json!({ "state": lecture.state }),
            failed: false,
        };
        let private = VideoAfterLesson::Private;
        self.store_choice(&lecture, Some(private), Some(("hidden", private)), entry)
            .await?;
        self.make_now(&lecture).await?;
        self.video(id).await
    }

    /// See [`LiveAdmin::retry_video`].
    pub(super) async fn retry(&self, actor: Uuid, id: Uuid) -> ApiResult<LiveVideo> {
        let lecture = self.found(id).await?;
        let mut tx = self.pool.begin().await?;
        let sessions: Vec<(String, String)> = sqlx::query_as(
            "UPDATE live.video_changes
             SET state = 'pending', revision = revision + 1, attempts = 0,
                 next_attempt_at = now(), updated_at = now()
             WHERE lecture_id = $1 AND state <> 'done'
             RETURNING provider, provider_session_id",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        if sessions.is_empty() {
            return Err(ApiError::Conflict(texts::nothing_to_retry()));
        }
        let entry = AuditEntry {
            actor: Some(actor),
            action: "live.video_retry",
            lecture: id,
            details: json!({ "videos": sessions.len() }),
            failed: false,
        };
        self.audit()?.write(&mut tx, &entry).await?;
        tx.commit().await?;
        for (provider, session) in sessions {
            self.make_change(&provider, &session).await?;
        }
        self.video_of(&lecture).await
    }

    /// See [`LiveAdmin::video_problems`].
    pub(super) async fn problems(&self) -> ApiResult<Vec<LiveVideoProblem>> {
        let rows: Vec<ChangeRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {CHANGE_COLUMNS} FROM live.video_changes c
             WHERE c.state <> 'done' AND c.problem IS NOT NULL
             ORDER BY c.state = 'failed' DESC, c.updated_at DESC LIMIT $1"
        )))
        .bind(MAX_PROBLEMS)
        .fetch_all(&self.pool)
        .await?;
        let mut problems = Vec::with_capacity(rows.len());
        for row in rows {
            let lesson_id = row.lecture_id;
            problems.push(LiveVideoProblem {
                lesson_id,
                title: self.lecture(lesson_id).await?.map(|l| l.title),
                change: row.view()?,
            });
        }
        Ok(problems)
    }

    /// Makes the lesson's waiting change for the person who asked for it. A provider that fails is
    /// not an error here: the change stays, the worker goes on, and the answer says so.
    async fn make_now(&self, lecture: &Lecture) -> ApiResult<()> {
        if let Some(session) = &lecture.provider_session_id {
            self.make_change(lecture.provider.as_str(), session).await?;
        }
        Ok(())
    }

    /// One round of the worker: at most `limit` changes that are due. Returns how many it tried.
    pub(crate) async fn make_changes(&self, limit: i64) -> anyhow::Result<usize> {
        let kinds: Vec<&str> = self.providers().available().map(|k| k.as_str()).collect();
        let due: Vec<(String, String)> = sqlx::query_as(
            "SELECT provider, provider_session_id FROM live.video_changes
             WHERE state = 'pending' AND next_attempt_at <= now() AND provider = ANY($1)
             ORDER BY next_attempt_at LIMIT $2",
        )
        .bind(&kinds)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        let mut tried = 0;
        for (provider, session) in due {
            if self.make_change(&provider, &session).await? {
                tried += 1;
            }
        }
        Ok(tried)
    }

    /// Makes one change that is due. `false`: there is none, or somebody else is at it. The
    /// advisory lock keeps two changes of one video apart, so that an older one cannot reach the
    /// provider after a newer one. The transaction holds it, and nothing else, while the provider
    /// is asked: a process that dies leaves the change as it was.
    async fn make_change(&self, provider: &str, session: &str) -> anyhow::Result<bool> {
        let mut tx = self.pool.begin().await?;
        let locked: bool =
            sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1, 0))")
                .bind(format!("live.video:{provider}:{session}"))
                .fetch_one(&mut *tx)
                .await?;
        if !locked {
            return Ok(false);
        }
        let due: Option<ChangeRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {CHANGE_COLUMNS} FROM live.video_changes c
             WHERE c.provider = $1 AND c.provider_session_id = $2 AND c.state = 'pending'
               AND c.next_attempt_at <= now()"
        )))
        .bind(provider)
        .bind(session)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(change) = due else {
            return Ok(false);
        };
        let made = match provider
            .parse::<LiveProviderKind>()
            .ok()
            .and_then(|kind| self.providers().get(kind))
        {
            Some(provider) => ask(&**provider, &change).await?,
            None => Err(LiveProviderError::Rejected(
                "this server has no such provider".to_owned(),
            )),
        };
        self.settle(tx, &change, made).await?;
        Ok(true)
    }

    /// Records what came out, unless a newer wish replaced the change meanwhile. The last word
    /// (made or given up) goes into the audit log.
    async fn settle(
        &self,
        mut tx: Transaction<'static, Postgres>,
        change: &ChangeRow,
        made: Result<Made, LiveProviderError>,
    ) -> anyhow::Result<()> {
        let lecture = change.lecture_id;
        let error = made.as_ref().err().map(problem_of);
        let attempts = change.attempts + 1;
        let wait = usize::try_from(change.attempts)
            .ok()
            .and_then(|earlier| WAITS.get(earlier));
        let state = match (&made, wait) {
            (Ok(_), _) => VideoChangeState::Done,
            (Err(_), Some(_)) => VideoChangeState::Pending,
            (Err(_), None) => VideoChangeState::Failed,
        };
        let (privacy, removed) = match &made {
            Ok(Made::Set(privacy)) => (Some(privacy.as_str()), false),
            Ok(Made::Removed) => (None, true),
            Err(_) => (None, false),
        };
        let current = sqlx::query(
            "UPDATE live.video_changes
             SET state = $4, problem = $5, detail = $6, privacy = $7, removed = $8,
                 attempts = $10, updated_at = clock_timestamp(),
                 next_attempt_at = clock_timestamp() + make_interval(secs => $9)
             WHERE provider = $1 AND provider_session_id = $2 AND revision = $3",
        )
        .bind(&change.provider)
        .bind(&change.provider_session_id)
        .bind(change.revision)
        .bind(state.as_str())
        .bind(error.as_ref().map(|(problem, _)| problem.as_str()))
        .bind(error.as_ref().map(|(_, detail)| detail))
        .bind(privacy)
        .bind(removed)
        .bind(f64::from(wait.copied().unwrap_or_default()))
        .bind(attempts)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if current == 0 {
            return Ok(());
        }
        if state != VideoChangeState::Pending {
            let entry = AuditEntry {
                actor: None,
                action: "live.video_privacy",
                lecture,
                details: json!({
                    "reason": change.reason,
                    "target": change.target,
                    "privacy": privacy,
                    "removed": removed,
                    "attempts": attempts,
                    "problem": error.as_ref().map(|(problem, _)| problem),
                }),
                failed: state == VideoChangeState::Failed,
            };
            self.audit()?.write(&mut tx, &entry).await?;
        }
        tx.commit().await?;
        match error {
            None => {
                tracing::info!(%lecture, target = %change.target, removed, "a video's privacy was changed");
                if privacy == Some(VideoPrivacy::Unlisted.as_str()) {
                    self.offer_recording(change).await;
                }
            }
            Some((_, detail)) if state == VideoChangeState::Failed => {
                tracing::error!(%lecture, target = %change.target, %detail, "a video's privacy was not changed: given up");
            }
            Some((_, detail)) => {
                tracing::warn!(%lecture, target = %change.target, %detail, "a video's privacy was not changed yet");
            }
        }
        Ok(())
    }

    /// A video that can be watched again: its finished recording comes back at once. When the
    /// provider has none yet, the recording poll goes on asking.
    async fn offer_recording(&self, change: &ChangeRow) {
        let offered = async {
            let lecture = self.lecture(change.lecture_id).await?;
            let Some(lecture) =
                lecture.filter(|l| l.record && l.state == LectureState::Ended && !l.video_hidden)
            else {
                return Ok(());
            };
            let provider = self.provider(lecture.provider)?;
            if let Some(url) = provider.recording(&change.provider_session_id).await? {
                self.recording_ready(lecture.id, &url).await?;
            }
            Ok::<_, ApiError>(())
        };
        if let Err(error) = offered.await {
            tracing::warn!(lecture = %change.lecture_id, %error, "a recording was not found yet");
        }
    }
}

/// Asks the provider for the change and says what it left. The outer error is ours.
async fn ask(
    provider: &dyn LiveProvider,
    change: &ChangeRow,
) -> anyhow::Result<Result<Made, LiveProviderError>> {
    let session = &change.provider_session_id;
    let target = VideoPrivacy::from(change.target()?);
    if change.removes() {
        // Deletes a broadcast that never went on air. Whatever is still there is made private.
        let ended = provider.end(session).await;
        return Ok(match (ended, provider.set_privacy(session, target).await) {
            (_, Ok(())) => Ok(Made::Set(target)),
            (Ok(()) | Err(LiveProviderError::NotFound), Err(LiveProviderError::NotFound)) => {
                Ok(Made::Removed)
            }
            (Err(error), Err(_)) | (Ok(()), Err(error)) => Err(error),
        });
    }
    Ok(provider
        .set_privacy(session, target)
        .await
        .map(|()| Made::Set(target)))
}
