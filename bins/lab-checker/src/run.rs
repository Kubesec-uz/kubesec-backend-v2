//! Check runs (step 13, D-119, D-122, D-145): claim a queued run (`FOR UPDATE SKIP LOCKED`), grade
//! the template's checks in order through the session's driver, store each result as it comes
//! (`check_progress`), then the points and the session's new state (`check_done`). A passed lesson
//! session verifies its lesson in the transaction that stores the run (D-47), and its expiry is
//! cut to [`PASSED_GRACE_MINUTES`] (D-127).

use std::collections::BTreeMap;
use std::sync::Arc;

use catalog::app::CatalogQueries;
use labs::check::CheckResult;
use labs::driver::{EnvironmentDriver, EnvironmentHandle};
use labs::events::{LabEventKind, LabNudge, publish};
use labs::keys::RedisKeys;
use labs::seed::Builtins;
use labs::session::{PASSED_GRACE_MINUTES, SessionPurpose};
use labs::template::{EnvironmentKind, LabTemplate};
use learning::app::{LessonVerification, Verification};
use learning::domain::Verifier;
use platform::outbox::Actor;
use platform::vocab::decode;
use sqlx::PgPool;
use uuid::Uuid;

use crate::grade::{self, Context};
use crate::metrics::Metrics;

/// The checker's work: database, Redis, drivers and the lesson verification.
pub struct Checker {
    pool: PgPool,
    redis: Option<redis::aio::ConnectionManager>,
    keys: RedisKeys,
    drivers: Vec<Arc<dyn EnvironmentDriver>>,
    registry: String,
    shell_image: String,
    verification: Arc<dyn LessonVerification>,
    courses: Arc<dyn CatalogQueries>,
    metrics: Arc<Metrics>,
}

impl std::fmt::Debug for Checker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Checker").finish_non_exhaustive()
    }
}

/// How a claimed run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// Every check ran; `passed` says whether it reached `pass_points`.
    Done {
        /// Reached the pass points.
        passed: bool,
    },
    /// The run could not be completed (environment gone, no driver, session moved on).
    Error,
}

struct Claimed {
    id: Uuid,
    session: Uuid,
    /// As stored; decoded in [`Checker::run`], so that a bad value still ends the run.
    answers: serde_json::Value,
}

struct SessionRow {
    user: Uuid,
    kind: EnvironmentKind,
    purpose: SessionPurpose,
    lesson: Option<Uuid>,
    course: Option<Uuid>,
    environment: Option<EnvironmentHandle>,
    checking: bool,
    template: LabTemplate,
    seeds: BTreeMap<String, String>,
}

impl Checker {
    /// The checker over its dependencies. `redis` `None` publishes no nudges (tests).
    #[expect(
        clippy::too_many_arguments,
        reason = "the service's dependencies, set once"
    )]
    pub fn new(
        pool: PgPool,
        redis: Option<redis::aio::ConnectionManager>,
        redis_prefix: &str,
        drivers: Vec<Arc<dyn EnvironmentDriver>>,
        registry: String,
        verification: Arc<dyn LessonVerification>,
        courses: Arc<dyn CatalogQueries>,
        metrics: Arc<Metrics>,
    ) -> Self {
        Self {
            pool,
            redis,
            keys: RedisKeys::new(redis_prefix),
            drivers,
            shell_image: labs::seed::shell_image(&registry, None),
            registry,
            verification,
            courses,
            metrics,
        }
    }

    /// The same checker with the track image for `{shell_image}` (`KUBESEC_LABS_SHELL_IMAGE`);
    /// `None` or empty keeps the default.
    #[must_use]
    pub fn with_shell_image(mut self, image: Option<String>) -> Self {
        self.shell_image = labs::seed::shell_image(&self.registry, image);
        self
    }

    /// Runs queued runs until none is left; returns how many ran.
    pub async fn drain(&self) -> anyhow::Result<u32> {
        self.recover().await?;
        let mut ran = 0;
        while self.run_once().await?.is_some() {
            ran += 1;
        }
        Ok(ran)
    }

    /// Claims and runs one queued run, if there is one.
    pub async fn run_once(&self) -> anyhow::Result<Option<(Uuid, Ended)>> {
        let Some(claimed) = self.claim().await? else {
            return Ok(None);
        };
        let ended = match self.run(&claimed).await {
            Ok(ended) => ended,
            Err(error) => {
                tracing::error!(run = %claimed.id, session = %claimed.session,
                                error = %format!("{error:#}"), "lab check run failed");
                // Once more on a database blip: otherwise the session waits for `recover`.
                if let Err(error) = self
                    .fail(claimed.id, claimed.session, "LAB-CHK-FAILED")
                    .await
                {
                    tracing::warn!(run = %claimed.id, error = %format!("{error:#}"),
                                   "ending the run failed; trying again");
                    self.fail(claimed.id, claimed.session, "LAB-CHK-FAILED")
                        .await?;
                }
                Ended::Error
            }
        };
        Ok(Some((claimed.id, ended)))
    }

    async fn claim(&self) -> anyhow::Result<Option<Claimed>> {
        let row = sqlx::query!(
            r#"
            UPDATE labs.check_runs SET state = 'running', started_at = now()
            WHERE id = (SELECT id FROM labs.check_runs WHERE state = 'queued'
                        ORDER BY requested_at, id FOR UPDATE SKIP LOCKED LIMIT 1)
            RETURNING id, session_id, answers
            "#
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|row| Claimed {
            id: row.id,
            session: row.session_id,
            answers: row.answers,
        }))
    }

    /// Ends the runs of checkers that died while running them. One statement ends each run, so
    /// two checkers recovering at once never both end it.
    pub async fn recover(&self) -> anyhow::Result<()> {
        let mut tx = self.pool.begin().await?;
        let stale = sqlx::query!(
            // 30 minutes: a checker that died; 50 checks of at most 20 s each fit well inside.
            "UPDATE labs.check_runs
             SET state = 'error', points = 0, passed = false, finished_at = now(),
                 error_code = 'LAB-CHK-STALE'
             WHERE state = 'running' AND started_at < now() - interval '30 minutes'
             RETURNING id, session_id"
        )
        .fetch_all(&mut *tx)
        .await?;
        let mut moved = Vec::new();
        for run in &stale {
            tracing::warn!(run = %run.id, session = %run.session_id, "stale lab check run ended");
            if Self::reopen(&mut tx, run.session_id).await? {
                moved.push((run.session_id, run.id));
            }
        }
        tx.commit().await?;
        for run in &stale {
            self.metrics.ran("error");
            self.nudge(LabEventKind::CheckDone, run.session_id, run.id)
                .await;
        }
        for (session, run) in moved {
            self.nudge(LabEventKind::State, session, run).await;
        }
        Ok(())
    }

    async fn session(&self, session: Uuid) -> anyhow::Result<Option<SessionRow>> {
        let row = sqlx::query!(
            r#"
            SELECT s.user_id, s.kind, s.purpose, s.lesson_id, s.course_id, s.environment,
                   s.state, t.spec, k.seed AS "seed?"
            FROM labs.sessions s
            JOIN labs.templates t ON t.id = s.template_id AND t.version = s.template_version
            LEFT JOIN labs.session_seeds k ON k.session_id = s.id
            WHERE s.id = $1
            "#,
            session
        )
        .fetch_optional(&self.pool)
        .await?;
        row.map(|row| {
            Ok(SessionRow {
                user: row.user_id,
                kind: decode(&row.kind)?,
                purpose: decode(&row.purpose)?,
                lesson: row.lesson_id,
                course: row.course_id,
                environment: row.environment.map(serde_json::from_value).transpose()?,
                checking: row.state == "checking",
                template: serde_json::from_value(row.spec)?,
                seeds: row
                    .seed
                    .map(serde_json::from_value)
                    .transpose()?
                    .unwrap_or_default(),
            })
        })
        .transpose()
    }

    async fn run(&self, claimed: &Claimed) -> anyhow::Result<Ended> {
        let answers: BTreeMap<String, String> = serde_json::from_value(claimed.answers.clone())?;
        let Some(session) = self.session(claimed.session).await? else {
            anyhow::bail!("the session is gone");
        };
        let Some(env) = session.environment.as_ref().filter(|_| session.checking) else {
            self.fail(claimed.id, claimed.session, "LAB-CHK-STATE")
                .await?;
            return Ok(Ended::Error);
        };
        let Some(driver) = self
            .drivers
            .iter()
            .find(|d| d.kind() == session.kind && d.name() == env.driver)
        else {
            tracing::error!(session = %claimed.session, driver = %env.driver,
                            "no driver for this environment");
            self.fail(claimed.id, claimed.session, "LAB-CHK-DRIVER")
                .await?;
            return Ok(Ended::Error);
        };
        let builtins = Builtins::new(self.registry.clone(), claimed.session)
            .with_shell_image(self.shell_image.clone());
        let ctx = Context {
            env,
            kind: session.kind,
            seeds: &session.seeds,
            builtins: &builtins,
            answers: &answers,
        };
        let mut results: Vec<CheckResult> = Vec::new();
        for check in &session.template.checks {
            let Ok(result) = grade::grade(driver.as_ref(), check, &ctx).await else {
                tracing::warn!(run = %claimed.id, session = %claimed.session, check = %check.id,
                               "the environment is gone; the run ends in error");
                self.fail(claimed.id, claimed.session, "LAB-CHK-GONE")
                    .await?;
                return Ok(Ended::Error);
            };
            tracing::info!(run = %claimed.id, session = %claimed.session, check = %result.check_id,
                           status = %result.status, duration_ms = result.duration_ms,
                           "lab check");
            results.push(result);
            let stored = sqlx::query!(
                "UPDATE labs.check_runs SET results = $2 WHERE id = $1 AND state = 'running'",
                claimed.id,
                serde_json::to_value(&results)?
            )
            .execute(&self.pool)
            .await?
            .rows_affected();
            if stored == 0 {
                tracing::warn!(run = %claimed.id, "the run was ended elsewhere; stopping");
                return Ok(Ended::Error);
            }
            self.nudge(LabEventKind::CheckProgress, claimed.session, claimed.id)
                .await;
        }
        let points: u32 = results.iter().map(|r| r.points).sum();
        // A check that errored gives no points; the run still passes if the others suffice.
        let passed = points >= session.template.pass_points;
        if !self.finish(claimed, &session, points, passed).await? {
            return Ok(Ended::Error);
        }
        Ok(Ended::Done { passed })
    }

    async fn finish(
        &self,
        claimed: &Claimed,
        session: &SessionRow,
        points: u32,
        passed: bool,
    ) -> anyhow::Result<bool> {
        let mut tx = self.pool.begin().await?;
        let points_db = i32::try_from(points)?;
        let ended = sqlx::query!(
            "UPDATE labs.check_runs
             SET state = 'done', points = $2, passed = $3, finished_at = now()
             WHERE id = $1 AND state = 'running'",
            claimed.id,
            points_db,
            passed
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if ended == 0 {
            // Ended elsewhere (`recover`): the session may already belong to a newer run.
            tracing::warn!(run = %claimed.id, "the run was ended elsewhere; its result is dropped");
            return Ok(false);
        }
        let moved = sqlx::query!(
            r#"
            UPDATE labs.sessions
            SET state = CASE WHEN $2 THEN 'passed' ELSE 'failed' END,
                points = greatest(points, $3),
                passed_at = CASE WHEN $2 THEN now() ELSE passed_at END,
                expires_at = CASE WHEN $2
                    THEN least(expires_at, now() + make_interval(mins => $4))
                    ELSE expires_at END
            WHERE id = $1 AND state = 'checking'
            "#,
            claimed.session,
            passed,
            points_db,
            i32::try_from(PASSED_GRACE_MINUTES)?
        )
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if moved && passed && session.purpose == SessionPurpose::Lesson {
            self.verify(&mut tx, session).await?;
        }
        // The first pass of a catalogue lab earns its KUBE points (`lab.passed`, D-192).
        if moved && passed && session.purpose == SessionPurpose::Catalogue {
            let awarded = labs::store::award_first_pass(
                &mut tx,
                claimed.session,
                session.user,
                &session.template,
            )
            .await?;
            if let Some(event) = awarded {
                tracing::info!(session = %claimed.session, points = event.points,
                               "first pass of a catalogue lab: KUBE points awarded");
            }
        }
        tx.commit().await?;
        self.metrics.ran(if passed { "passed" } else { "failed" });
        tracing::info!(run = %claimed.id, session = %claimed.session, points, passed,
                       "lab check run done");
        self.nudge(LabEventKind::CheckDone, claimed.session, claimed.id)
            .await;
        if moved {
            self.nudge(LabEventKind::State, claimed.session, claimed.id)
                .await;
        }
        Ok(true)
    }

    /// The lesson of a passed lesson session is verified (`Verifier::Lab`), in `tx`.
    async fn verify(
        &self,
        tx: &mut sqlx::PgConnection,
        session: &SessionRow,
    ) -> anyhow::Result<()> {
        let (Some(lesson), Some(course)) = (session.lesson, session.course) else {
            tracing::error!("a lesson session without its lesson or course");
            return Ok(());
        };
        let Some(outline) = self.courses.course_by_id(course).await? else {
            tracing::error!(%course, "the course of a lab lesson is gone; not verified");
            return Ok(());
        };
        let outcome = self
            .verification
            .verify(
                tx,
                Actor::User { id: session.user },
                session.user,
                &outline,
                lesson,
                Verifier::Lab,
            )
            .await?;
        if !matches!(
            outcome,
            Verification::Verified | Verification::AlreadyVerified
        ) {
            tracing::warn!(%lesson, ?outcome, "a passed lab could not verify its lesson");
        }
        Ok(())
    }

    /// Ends a run in `error` (no points) and returns the session to the state before it. A run
    /// already ended elsewhere is left alone, and so is its session.
    async fn fail(&self, run: Uuid, session: Uuid, code: &str) -> anyhow::Result<()> {
        let mut tx = self.pool.begin().await?;
        let ended = sqlx::query!(
            "UPDATE labs.check_runs
             SET state = 'error', points = 0, passed = false, finished_at = now(), error_code = $2
             WHERE id = $1 AND state IN ('queued', 'running')",
            run,
            code
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if ended == 0 {
            return Ok(());
        }
        let moved = Self::reopen(&mut tx, session).await?;
        tx.commit().await?;
        self.metrics.ran("error");
        self.nudge(LabEventKind::CheckDone, session, run).await;
        if moved {
            self.nudge(LabEventKind::State, session, run).await;
        }
        Ok(())
    }

    /// The session of a run that ended in `error` goes back to where it was: `failed` after an
    /// earlier failed run, else `ready`. Only while it is `checking`, which the ended run held:
    /// a session has one open run at a time (`check_runs_one_open_idx`).
    async fn reopen(tx: &mut sqlx::PgConnection, session: Uuid) -> anyhow::Result<bool> {
        Ok(sqlx::query!(
            r#"
            UPDATE labs.sessions SET state = CASE
                WHEN EXISTS (SELECT 1 FROM labs.check_runs
                             WHERE session_id = $1 AND state = 'done' AND NOT passed)
                THEN 'failed' ELSE 'ready' END
            WHERE id = $1 AND state = 'checking'
            "#,
            session
        )
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1)
    }

    async fn nudge(&self, kind: LabEventKind, session: Uuid, run: Uuid) {
        let Some(redis) = &self.redis else {
            return;
        };
        let nudge = LabNudge {
            kind,
            session_id: session,
            check_run_id: Some(run),
            minutes_left: None,
        };
        let mut redis = redis.clone();
        if let Err(error) = publish(&mut redis, &self.keys, &nudge).await {
            tracing::warn!(%session, error = %format!("{error:#}"), "lab nudge not published");
        }
    }
}
