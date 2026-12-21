//! Check runs as core-api stores them (step 13, W2): the learner's "Tekshirish" queues a run and
//! wakes lab-checker; the history lists the runs. lab-checker (`bins/lab-checker`) runs them.

use std::collections::BTreeMap;

use platform::error::ApiError;
use platform::i18n::Locale;
use platform::time_fmt::rfc3339;
use platform::vocab::decode;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::check::{CheckResult, CheckRun, CheckRunState, CheckSpec};
use crate::codes::LabProblemCode;
use crate::events::{LabEventKind, LabNudge, publish};
use crate::keys::RedisKeys;
use crate::session::{SessionPurpose, SessionState};
use crate::template::LabTemplate;

/// Longest answer, in characters (`CheckRequest.answers`).
pub const MAX_ANSWER_CHARS: usize = 500;

/// Check runs in PostgreSQL, and the Redis that wakes the checker.
#[derive(Clone)]
pub struct CheckRuns {
    pool: PgPool,
    redis: redis::aio::ConnectionManager,
    keys: RedisKeys,
    /// Runs per session per minute when `labs.settings` has no value (`LabsConfig::defaults`).
    default_per_minute: u32,
}

impl std::fmt::Debug for CheckRuns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CheckRuns").finish_non_exhaustive()
    }
}

/// A row of `labs.check_runs` as the API shows it.
#[derive(Debug)]
pub(crate) struct RunRow {
    pub id: Uuid,
    pub session_id: Uuid,
    pub state: String,
    pub results: serde_json::Value,
    pub points: i32,
    pub max_points: i32,
    pub passed: bool,
    pub requested_at: OffsetDateTime,
    pub finished_at: Option<OffsetDateTime>,
}

impl RunRow {
    pub(crate) fn view(self) -> anyhow::Result<CheckRun> {
        Ok(CheckRun {
            id: self.id,
            session_id: self.session_id,
            state: decode::<CheckRunState>(&self.state)?,
            results: serde_json::from_value::<Vec<CheckResult>>(self.results)?,
            points: u32::try_from(self.points)?,
            max_points: u32::try_from(self.max_points)?,
            passed: self.passed,
            requested_at: rfc3339(self.requested_at),
            finished_at: self.finished_at.map(rfc3339),
        })
    }
}

impl CheckRuns {
    /// Over the database and Redis; `prefix` is `KUBESEC_REDIS_PREFIX`.
    pub fn new(
        pool: PgPool,
        redis: redis::aio::ConnectionManager,
        prefix: impl Into<String>,
        default_per_minute: u32,
    ) -> Self {
        Self {
            pool,
            redis,
            keys: RedisKeys::new(prefix),
            default_per_minute,
        }
    }

    /// Queues a run of every check of the caller's session (`ready` or `failed`), moves the
    /// session to `checking` and wakes the checker.
    pub async fn queue(
        &self,
        user: Uuid,
        session: Uuid,
        answers: BTreeMap<String, String>,
    ) -> Result<CheckRun, ApiError> {
        let mut tx = self.pool.begin().await.map_err(internal)?;
        let row = sqlx::query!(
            r#"
            SELECT s.user_id, s.state, s.purpose, t.spec
            FROM labs.sessions s
            JOIN labs.templates t ON t.id = s.template_id AND t.version = s.template_version
            WHERE s.id = $1
            FOR UPDATE OF s
            "#,
            session
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(internal)?
        .filter(|row| row.user_id == user)
        .ok_or_else(|| ApiError::not_found(crate::texts::session_not_found()))?;
        let purpose: SessionPurpose = decode(&row.purpose)?;
        if purpose == SessionPurpose::Playground {
            return Err(LabProblemCode::LabNoChecks
                .on(ApiError::Conflict(crate::texts::playground_has_no_checks())));
        }
        let state: SessionState = decode(&row.state)?;
        let refusal = match state {
            SessionState::Ready | SessionState::Failed => None,
            SessionState::Checking => Some((
                LabProblemCode::LabCheckRunning,
                crate::texts::check_running(),
            )),
            SessionState::Passed => {
                Some((LabProblemCode::LabPassed, crate::texts::passed_no_checks()))
            }
            _ => Some((
                LabProblemCode::LabNotUsable,
                crate::texts::checks_need_ready_session(),
            )),
        };
        if let Some((code, detail)) = refusal {
            return Err(code.on(ApiError::Conflict(detail)));
        }
        let template: LabTemplate = serde_json::from_value(row.spec).map_err(internal)?;
        answers_are_known(&template, &answers)?;
        let limit = sqlx::query_scalar!("SELECT check_runs_per_minute FROM labs.settings")
            .fetch_optional(&mut *tx)
            .await
            .map_err(internal)?
            .flatten()
            .map_or(Ok(self.default_per_minute), u32::try_from)
            .map_err(internal)?;
        let recent = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM labs.check_runs
               WHERE session_id = $1 AND requested_at > now() - interval '1 minute'"#,
            session
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(internal)?;
        if recent >= i64::from(limit) {
            return Err(LabProblemCode::LabCheckRateLimit.on(ApiError::TooManyRequests));
        }
        let id = Uuid::now_v7();
        let run = sqlx::query_as!(
            RunRow,
            r#"
            INSERT INTO labs.check_runs (id, session_id, state, answers, max_points)
            VALUES ($1, $2, 'queued', $3, $4)
            RETURNING id, session_id, state, results, points, max_points, passed, requested_at,
                      finished_at
            "#,
            id,
            session,
            serde_json::to_value(&answers).map_err(internal)?,
            i32::try_from(template.max_points()).map_err(internal)?
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| match &error {
            // The state check above makes this rare; the index is the guarantee.
            sqlx::Error::Database(db) if db.constraint() == Some("check_runs_one_open_idx") => {
                LabProblemCode::LabCheckRunning
                    .on(ApiError::Conflict(crate::texts::check_running()))
            }
            _ => internal(error),
        })?;
        sqlx::query!(
            "UPDATE labs.sessions SET state = 'checking' WHERE id = $1",
            session
        )
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
        tx.commit().await.map_err(internal)?;
        self.after_commit(session, id).await;
        Ok(run.view()?)
    }

    /// Wakes the checker and tells the session's streams; a failure only delays them.
    async fn after_commit(&self, session: Uuid, run: Uuid) {
        use redis::AsyncCommands as _;
        let mut redis = self.redis.clone();
        let woken: redis::RedisResult<i64> = redis.publish(self.keys.wake_checker(), "").await;
        if let Err(error) = woken {
            tracing::warn!(%session, %error, "labs: could not wake the checker; it polls");
        }
        let nudge = LabNudge {
            kind: LabEventKind::State,
            session_id: session,
            check_run_id: Some(run),
            minutes_left: None,
        };
        if let Err(error) = publish(&mut redis, &self.keys, &nudge).await {
            tracing::warn!(%session, error = %format!("{error:#}"), "labs: nudge not published");
        }
    }

    /// The runs of the caller's session, newest first, with messages in `locale`; `None` when it
    /// is not theirs.
    pub async fn history(
        &self,
        user: Uuid,
        session: Uuid,
        locale: Locale,
    ) -> anyhow::Result<Option<Vec<CheckRun>>> {
        let owner = sqlx::query_scalar!("SELECT user_id FROM labs.sessions WHERE id = $1", session)
            .fetch_optional(&self.pool)
            .await?;
        if owner != Some(user) {
            return Ok(None);
        }
        let rows = sqlx::query_as!(
            RunRow,
            r#"
            SELECT id, session_id, state, results, points, max_points, passed, requested_at,
                   finished_at
            FROM labs.check_runs WHERE session_id = $1
            ORDER BY requested_at DESC, id DESC
            "#,
            session
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                let mut run = row.view()?;
                run.localize(locale);
                Ok(run)
            })
            .collect::<anyhow::Result<_>>()
            .map(Some)
    }
}

fn internal(error: impl Into<anyhow::Error>) -> ApiError {
    ApiError::Internal(error.into())
}

/// 422 unless every answer is for an `answer` check and 1–500 characters long.
fn answers_are_known(
    template: &LabTemplate,
    answers: &BTreeMap<String, String>,
) -> Result<(), ApiError> {
    for (id, value) in answers {
        let known = template
            .checks
            .iter()
            .any(|check| check.id == *id && matches!(check.spec, CheckSpec::Answer { .. }));
        if !known {
            return Err(ApiError::field(
                format!("answers.{id}"),
                "unknown",
                crate::texts::unknown_answer_check(),
            ));
        }
        let length = value.chars().count();
        if length == 0 || length > MAX_ANSWER_CHARS {
            return Err(ApiError::field(
                format!("answers.{id}"),
                "length",
                platform::texts::length_between(1, MAX_ANSWER_CHARS),
            ));
        }
    }
    Ok(())
}
