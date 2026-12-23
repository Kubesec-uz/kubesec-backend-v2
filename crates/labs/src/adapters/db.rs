//! Storage of lab sessions, limits and settings (step 13, W1; D-121, D-130, D-131). core-api (the
//! learner and admin routes) and lab-orchestrator share these queries, so a session ends, and its
//! minutes are counted, the same way whoever ends it.

use std::collections::{BTreeMap, HashMap};

use platform::outbox::Actor;
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::app::{LabPassed, LabSettings, TemplateStatus};
use crate::check::{CheckResult, CheckRun, CheckRunState};
use crate::session::{EndReason, SessionPurpose, SessionState};
use crate::template::{EnvironmentKind, LabTemplate};

/// Class of the advisory locks of this module ("labs" in ASCII); the second key is the user's.
const LOCK_CLASS: i32 = 0x6c61_6273;

/// Every column of `labs.sessions`, in [`SessionRow`]'s order.
pub const SESSION_COLUMNS: &str = "id, user_id, template_id, template_version, purpose, \
    lesson_id, course_id, kind, state, environment, pool, simulated, provisioning, queued_at, \
    provisioning_at, ready_at, expires_at, extends_used, ended_at, end_reason, error_code, \
    points, passed_at, destroyed_at, expiring_sent";

/// SQL list of the live states (`SessionState::is_live`).
pub const LIVE_STATES: &str = "('queued', 'provisioning', 'ready', 'checking', 'passed', 'failed')";
/// SQL list of the usable states (`SessionState::is_usable`).
pub const USABLE_STATES: &str = "('ready', 'checking', 'passed', 'failed')";

/// A row of `labs.sessions`.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct SessionRow {
    /// Id.
    pub id: Uuid,
    /// Owner.
    pub user_id: Uuid,
    /// Template id.
    pub template_id: String,
    /// Template version.
    pub template_version: i32,
    /// `SessionPurpose`.
    pub purpose: String,
    /// Lab lesson (`lesson`).
    pub lesson_id: Option<Uuid>,
    /// Course of the lesson.
    pub course_id: Option<Uuid>,
    /// `EnvironmentKind`.
    pub kind: String,
    /// `SessionState`.
    pub state: String,
    /// The driver's handle.
    pub environment: Option<serde_json::Value>,
    /// Pool.
    pub pool: Option<String>,
    /// On the fake driver.
    pub simulated: bool,
    /// `ProvisioningStep[]`.
    pub provisioning: serde_json::Value,
    /// Requested.
    pub queued_at: OffsetDateTime,
    /// Left the queue.
    pub provisioning_at: Option<OffsetDateTime>,
    /// Became ready.
    pub ready_at: Option<OffsetDateTime>,
    /// Ends unless extended.
    pub expires_at: Option<OffsetDateTime>,
    /// Extensions used.
    pub extends_used: i32,
    /// Ended.
    pub ended_at: Option<OffsetDateTime>,
    /// `EndReason`.
    pub end_reason: Option<String>,
    /// Support code of an error.
    pub error_code: Option<String>,
    /// Points of the best check run.
    pub points: i32,
    /// When a check run passed.
    pub passed_at: Option<OffsetDateTime>,
    /// When its environment was removed.
    pub destroyed_at: Option<OffsetDateTime>,
    /// The last "minutes left" notice sent (10, 5, 1).
    pub expiring_sent: Option<i32>,
}

impl SessionRow {
    /// The state.
    pub fn state(&self) -> anyhow::Result<SessionState> {
        platform::vocab::decode(&self.state)
    }

    /// The purpose.
    pub fn purpose(&self) -> anyhow::Result<SessionPurpose> {
        platform::vocab::decode(&self.purpose)
    }

    /// The kind.
    pub fn kind(&self) -> anyhow::Result<EnvironmentKind> {
        platform::vocab::decode(&self.kind)
    }
}

/// A user's record of one lab, over their lesson and catalogue sessions (D-191).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct LabProgressRow {
    /// Template id.
    pub template_id: String,
    /// A session of it passed.
    pub passed: bool,
    /// Their newest live session of it.
    pub live_session: Option<Uuid>,
}

/// Records the first pass of a catalogue lab by its learner and, the first time only, writes
/// `lab.passed` to the outbox, in the caller's transaction (D-192). `None` when the lab is not in
/// the catalogue or the learner was awarded it before.
pub async fn award_first_pass(
    conn: &mut PgConnection,
    session: Uuid,
    user: Uuid,
    template: &LabTemplate,
) -> anyhow::Result<Option<LabPassed>> {
    let Some(catalogue) = &template.catalogue else {
        return Ok(None);
    };
    let points = catalogue.difficulty.kube_points();
    let inserted = sqlx::query(
        "INSERT INTO labs.awards (user_id, template_id, session_id, points) \
         VALUES ($1, $2, $3, $4) ON CONFLICT (user_id, template_id) DO NOTHING",
    )
    .bind(user)
    .bind(&template.id)
    .bind(session)
    .bind(i32::try_from(points)?)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if inserted == 0 {
        return Ok(None);
    }
    let event = LabPassed {
        user_id: user,
        template_id: template.id.clone(),
        session_id: session,
        track: catalogue.track,
        difficulty: catalogue.difficulty,
        points,
    };
    platform::outbox::enqueue(conn, crate::SCHEMA, Actor::User { id: user }, &event).await?;
    Ok(Some(event))
}

/// A template version as the sessions need it.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateRow {
    /// Id.
    pub id: String,
    /// Version.
    pub version: i32,
    /// Status.
    pub status: TemplateStatus,
    /// The validated template.
    pub spec: LabTemplate,
}

#[derive(sqlx::FromRow)]
struct RawTemplate {
    id: String,
    version: i32,
    status: String,
    spec: serde_json::Value,
}

impl TryFrom<RawTemplate> for TemplateRow {
    type Error = anyhow::Error;
    fn try_from(raw: RawTemplate) -> anyhow::Result<Self> {
        Ok(Self {
            id: raw.id,
            version: raw.version,
            status: platform::vocab::decode(&raw.status)?,
            spec: serde_json::from_value(raw.spec)?,
        })
    }
}

#[derive(sqlx::FromRow)]
struct RawCheckRun {
    id: Uuid,
    session_id: Uuid,
    state: String,
    results: serde_json::Value,
    points: i32,
    max_points: i32,
    passed: bool,
    requested_at: OffsetDateTime,
    finished_at: Option<OffsetDateTime>,
}

impl TryFrom<RawCheckRun> for CheckRun {
    type Error = anyhow::Error;
    fn try_from(raw: RawCheckRun) -> anyhow::Result<Self> {
        Ok(Self {
            id: raw.id,
            session_id: raw.session_id,
            state: platform::vocab::decode::<CheckRunState>(&raw.state)?,
            results: serde_json::from_value::<Vec<CheckResult>>(raw.results)?,
            points: u32::try_from(raw.points)?,
            max_points: u32::try_from(raw.max_points)?,
            passed: raw.passed,
            requested_at: platform::time_fmt::rfc3339(raw.requested_at),
            finished_at: raw.finished_at.map(platform::time_fmt::rfc3339),
        })
    }
}

#[derive(sqlx::FromRow)]
struct RawSettings {
    paused: bool,
    max_active_per_user: Option<i32>,
    daily_minutes_per_user: Option<i32>,
    check_runs_per_minute: Option<i32>,
    max_queue: Option<i32>,
    terminal_idle_seconds: Option<i32>,
    terminals_per_user: Option<i32>,
}

/// A session to create (always `queued`: lab-orchestrator takes it from there, D-130).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSession {
    /// Owner.
    pub user: Uuid,
    /// Template id.
    pub template_id: String,
    /// Template version.
    pub template_version: i32,
    /// Kind.
    pub kind: EnvironmentKind,
    /// Purpose.
    pub purpose: SessionPurpose,
    /// Lab lesson (`lesson`).
    pub lesson_id: Option<Uuid>,
    /// Its course.
    pub course_id: Option<Uuid>,
}

/// Why a session could not start (D-121).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartRefusal {
    /// The kill switch is on (503).
    Paused,
    /// The user has as many live sessions as allowed (409).
    LiveSession,
    /// The user's lab minutes for today are used up (429).
    DailyMinutes,
    /// The queue is full (503).
    QueueFull,
}

/// Why a session could not be extended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtendRefusal {
    /// Not usable (queued, provisioning or ended) (409).
    NotUsable,
    /// It passed (409, D-127).
    Passed,
    /// Every extension is used (409).
    NoneLeft,
    /// No lab minutes left today (429).
    NoMinutes,
}

/// Storage of the labs module's sessions and settings.
#[derive(Debug, Clone)]
pub struct PgLabs {
    pool: PgPool,
    defaults: LabSettings,
}

impl PgLabs {
    /// Storage over `pool`; `defaults` are the configured limits (`LabsConfig::defaults`).
    pub fn new(pool: PgPool, defaults: LabSettings) -> Self {
        Self { pool, defaults }
    }

    /// The pool.
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    // --- settings ------------------------------------------------------------------------------

    /// The settings in effect: stored overrides, else the configured defaults.
    pub async fn settings(&self) -> anyhow::Result<LabSettings> {
        let mut conn = self.pool.acquire().await?;
        self.settings_in(&mut conn).await
    }

    /// [`Self::settings`] inside a transaction.
    pub async fn settings_in(&self, conn: &mut PgConnection) -> anyhow::Result<LabSettings> {
        let raw: Option<RawSettings> = sqlx::query_as(
            "SELECT paused, max_active_per_user, daily_minutes_per_user, check_runs_per_minute, \
             max_queue, terminal_idle_seconds, terminals_per_user FROM labs.settings",
        )
        .fetch_optional(&mut *conn)
        .await?;
        let d = &self.defaults;
        let pick = |stored: Option<i32>, default: u32| {
            stored
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(default)
        };
        Ok(match raw {
            Some(r) => LabSettings {
                paused: r.paused,
                max_active_per_user: pick(r.max_active_per_user, d.max_active_per_user),
                daily_minutes_per_user: pick(r.daily_minutes_per_user, d.daily_minutes_per_user),
                check_runs_per_minute: pick(r.check_runs_per_minute, d.check_runs_per_minute),
                max_queue: pick(r.max_queue, d.max_queue),
                terminal_idle_seconds: pick(r.terminal_idle_seconds, d.terminal_idle_seconds),
                terminals_per_user: pick(r.terminals_per_user, d.terminals_per_user),
            },
            None => d.clone(),
        })
    }

    /// Stores every limit and the kill switch; turning the switch on stops the queued sessions
    /// (reason `paused`) in the same transaction. Returns the settings and the stopped sessions.
    pub async fn update_settings(
        &self,
        settings: &LabSettings,
        by: Option<Uuid>,
    ) -> anyhow::Result<(LabSettings, Vec<Uuid>)> {
        let int = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO labs.settings (singleton, paused, max_active_per_user, \
             daily_minutes_per_user, check_runs_per_minute, max_queue, terminal_idle_seconds, \
             terminals_per_user, updated_by, updated_at) \
             VALUES (true, $1, $2, $3, $4, $5, $6, $7, $8, now()) \
             ON CONFLICT (singleton) DO UPDATE SET paused = $1, max_active_per_user = $2, \
             daily_minutes_per_user = $3, check_runs_per_minute = $4, max_queue = $5, \
             terminal_idle_seconds = $6, terminals_per_user = $7, updated_by = $8, \
             updated_at = now()",
        )
        .bind(settings.paused)
        .bind(int(settings.max_active_per_user))
        .bind(int(settings.daily_minutes_per_user))
        .bind(int(settings.check_runs_per_minute))
        .bind(int(settings.max_queue))
        .bind(int(settings.terminal_idle_seconds))
        .bind(int(settings.terminals_per_user))
        .bind(by)
        .execute(&mut *tx)
        .await?;
        let mut stopped = Vec::new();
        if settings.paused {
            let queued: Vec<Uuid> = sqlx::query_scalar(
                "SELECT id FROM labs.sessions WHERE state = 'queued' ORDER BY queued_at FOR UPDATE",
            )
            .fetch_all(&mut *tx)
            .await?;
            for id in queued {
                if end(&mut tx, id, SessionState::Stopped, EndReason::Paused, None)
                    .await?
                    .is_some()
                {
                    stopped.push(id);
                }
            }
        }
        let current = self.settings_in(&mut tx).await?;
        tx.commit().await?;
        Ok((current, stopped))
    }

    // --- templates -----------------------------------------------------------------------------

    /// The published version of a template.
    pub async fn published(&self, id: &str) -> anyhow::Result<Option<TemplateRow>> {
        let raw: Option<RawTemplate> = sqlx::query_as(
            "SELECT id, version, status, spec FROM labs.templates \
             WHERE id = $1 AND status = 'published'",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        raw.map(TemplateRow::try_from).transpose()
    }

    /// The newest version of a template, whatever its status.
    pub async fn newest(&self, id: &str) -> anyhow::Result<Option<TemplateRow>> {
        let raw: Option<RawTemplate> = sqlx::query_as(
            "SELECT id, version, status, spec FROM labs.templates \
             WHERE id = $1 ORDER BY version DESC LIMIT 1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        raw.map(TemplateRow::try_from).transpose()
    }

    /// Whether any version of the template exists (draft, published or archived).
    pub async fn template_exists(&self, id: &str) -> anyhow::Result<bool> {
        Ok(
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM labs.templates WHERE id = $1)")
                .bind(id)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// One version of a template.
    pub async fn template(&self, id: &str, version: i32) -> anyhow::Result<Option<TemplateRow>> {
        let raw: Option<RawTemplate> = sqlx::query_as(
            "SELECT id, version, status, spec FROM labs.templates WHERE id = $1 AND version = $2",
        )
        .bind(id)
        .bind(version)
        .fetch_optional(&self.pool)
        .await?;
        raw.map(TemplateRow::try_from).transpose()
    }

    /// Published playground templates, by title.
    pub async fn playgrounds(&self) -> anyhow::Result<Vec<TemplateRow>> {
        let raw: Vec<RawTemplate> = sqlx::query_as(
            "SELECT id, version, status, spec FROM labs.templates \
             WHERE status = 'published' AND playground ORDER BY title, id",
        )
        .fetch_all(&self.pool)
        .await?;
        raw.into_iter().map(TemplateRow::try_from).collect()
    }

    // --- sessions ------------------------------------------------------------------------------

    /// One session.
    pub async fn session(&self, id: Uuid) -> anyhow::Result<Option<SessionRow>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {SESSION_COLUMNS} FROM labs.sessions WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// A user's sessions, newest first.
    pub async fn user_sessions(
        &self,
        user: Uuid,
        live_only: bool,
        limit: i64,
    ) -> anyhow::Result<Vec<SessionRow>> {
        let filter = if live_only {
            format!("AND state IN {LIVE_STATES}")
        } else {
            String::new()
        };
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {SESSION_COLUMNS} FROM labs.sessions WHERE user_id = $1 {filter} \
             ORDER BY queued_at DESC, id DESC LIMIT $2"
        )))
        .bind(user)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The user's live session of a lesson's lab, else the latest one.
    pub async fn lesson_session(
        &self,
        user: Uuid,
        lesson: Uuid,
        template: &str,
    ) -> anyhow::Result<Option<SessionRow>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {SESSION_COLUMNS} FROM labs.sessions \
             WHERE user_id = $1 AND lesson_id = $2 AND template_id = $3 \
             ORDER BY (state IN {LIVE_STATES}) DESC, queued_at DESC, id DESC LIMIT 1"
        )))
        .bind(user)
        .bind(lesson)
        .bind(template)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Whether a session of the user passed the lesson's lab.
    pub async fn lesson_passed(&self, user: Uuid, lesson: Uuid) -> anyhow::Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM labs.sessions \
             WHERE user_id = $1 AND lesson_id = $2 AND passed_at IS NOT NULL)",
        )
        .bind(user)
        .bind(lesson)
        .fetch_one(&self.pool)
        .await?)
    }

    // --- the learners' catalogue (D-191) -----------------------------------------------------

    /// The labs of the catalogue: published templates with a `catalogue` part, playgrounds
    /// excluded.
    pub async fn catalogue_templates(&self) -> anyhow::Result<Vec<TemplateRow>> {
        let raw: Vec<RawTemplate> = sqlx::query_as(
            "SELECT id, version, status, spec FROM labs.templates \
             WHERE status = 'published' AND NOT playground AND spec -> 'catalogue' IS NOT NULL \
             ORDER BY id",
        )
        .fetch_all(&self.pool)
        .await?;
        raw.into_iter().map(TemplateRow::try_from).collect()
    }

    /// The user's record of each lab they ever started for a lesson or from the catalogue.
    pub async fn lab_progress(&self, user: Uuid) -> anyhow::Result<Vec<LabProgressRow>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT template_id, bool_or(passed_at IS NOT NULL) AS passed, \
                    (array_agg(id ORDER BY queued_at DESC, id DESC) \
                        FILTER (WHERE state IN {LIVE_STATES}))[1] AS live_session \
             FROM labs.sessions WHERE user_id = $1 AND purpose IN ('lesson', 'catalogue') \
             GROUP BY template_id"
        )))
        .bind(user)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The user's newest live session, test runs aside.
    pub async fn active_session(&self, user: Uuid) -> anyhow::Result<Option<SessionRow>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {SESSION_COLUMNS} FROM labs.sessions \
             WHERE user_id = $1 AND purpose <> 'test_run' AND state IN {LIVE_STATES} \
             ORDER BY queued_at DESC, id DESC LIMIT 1"
        )))
        .bind(user)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// KUBE points the user's catalogue labs earned in all (D-192).
    pub async fn award_points(&self, user: Uuid) -> anyhow::Result<u32> {
        let points: i64 = sqlx::query_scalar(
            "SELECT COALESCE(sum(points), 0)::bigint FROM labs.awards WHERE user_id = $1",
        )
        .bind(user)
        .fetch_one(&self.pool)
        .await?;
        Ok(u32::try_from(points)?)
    }

    /// Per track (its `as_str`), the catalogue labs in preparation: a draft or testing version and
    /// no published one, playgrounds excluded (a lab only disabled is not coming). The "Tez orada"
    /// tiles' "[N] ta lab tayyorlanmoqda" (D-193).
    pub async fn unpublished_by_track(&self) -> anyhow::Result<HashMap<String, u32>> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT t.spec -> 'catalogue' ->> 'track', count(DISTINCT t.id)::bigint \
             FROM labs.templates t \
             WHERE NOT t.playground AND t.status IN ('draft', 'testing') \
               AND t.spec -> 'catalogue' ->> 'track' IS NOT NULL \
               AND NOT EXISTS (SELECT 1 FROM labs.templates p \
                               WHERE p.id = t.id AND p.status = 'published') \
             GROUP BY 1",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|(track, n)| Ok((track, u32::try_from(n)?)))
            .collect()
    }

    /// KUBE points the user's catalogue labs earned this calendar month (UTC, as gamification's
    /// monthly leaderboard counts).
    pub async fn month_points(&self, user: Uuid) -> anyhow::Result<u32> {
        let points: i64 = sqlx::query_scalar(
            "SELECT COALESCE(sum(points), 0)::bigint FROM labs.awards \
             WHERE user_id = $1 \
               AND awarded_at >= date_trunc('month', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'",
        )
        .bind(user)
        .fetch_one(&self.pool)
        .await?;
        Ok(u32::try_from(points)?)
    }

    /// Whole minutes of lab time the user has left today, never below 0.
    pub async fn minutes_left_today(&self, user: Uuid, daily_minutes: u32) -> anyhow::Result<u32> {
        let mut conn = self.pool.acquire().await?;
        let seconds = seconds_left_today(&mut conn, user, daily_minutes).await?;
        Ok(u32::try_from(seconds.max(0) / 60)?)
    }

    /// 1-based place of a queued session among the queued sessions of its kind, oldest first.
    pub async fn queue_position(&self, session: &SessionRow) -> anyhow::Result<u32> {
        let ahead: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM labs.sessions WHERE state = 'queued' AND kind = $1 \
             AND (queued_at, id) <= ($2, $3)",
        )
        .bind(&session.kind)
        .bind(session.queued_at)
        .bind(session.id)
        .fetch_one(&self.pool)
        .await?;
        Ok(u32::try_from(ahead.max(1)).unwrap_or(u32::MAX))
    }

    /// The latest check run of a session.
    pub async fn last_check_run(&self, session: Uuid) -> anyhow::Result<Option<CheckRun>> {
        let raw: Option<RawCheckRun> = sqlx::query_as(
            "SELECT id, session_id, state, results, points, max_points, passed, requested_at, \
             finished_at FROM labs.check_runs WHERE session_id = $1 \
             ORDER BY requested_at DESC, id DESC LIMIT 1",
        )
        .bind(session)
        .fetch_optional(&self.pool)
        .await?;
        raw.map(CheckRun::try_from).transpose()
    }

    /// One check run of a session.
    pub async fn check_run(&self, session: Uuid, run: Uuid) -> anyhow::Result<Option<CheckRun>> {
        let raw: Option<RawCheckRun> = sqlx::query_as(
            "SELECT id, session_id, state, results, points, max_points, passed, requested_at, \
             finished_at FROM labs.check_runs WHERE session_id = $1 AND id = $2",
        )
        .bind(session)
        .bind(run)
        .fetch_optional(&self.pool)
        .await?;
        raw.map(CheckRun::try_from).transpose()
    }

    /// Creates a `queued` session under the limits (D-121), checked under an advisory lock on the
    /// user. `skip_daily`: administrators' test runs do not use lab minutes.
    pub async fn start(
        &self,
        new: &NewSession,
        skip_daily: bool,
    ) -> anyhow::Result<Result<SessionRow, StartRefusal>> {
        self.start_seeded(new, skip_daily, None).await
    }

    /// [`Self::start`] with seed values the caller decides (`labs.session_seeds`, written with
    /// the session): the orchestrator keeps them and draws the template's other seeds (D-231).
    pub async fn start_seeded(
        &self,
        new: &NewSession,
        skip_daily: bool,
        seeds: Option<&BTreeMap<String, String>>,
    ) -> anyhow::Result<Result<SessionRow, StartRefusal>> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock($1, hashtext($2::text))")
            .bind(LOCK_CLASS)
            .bind(new.user)
            .execute(&mut *tx)
            .await?;
        let settings = self.settings_in(&mut tx).await?;
        if settings.paused {
            return Ok(Err(StartRefusal::Paused));
        }
        let live: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM labs.sessions WHERE user_id = $1 AND state IN {LIVE_STATES}"
        )))
        .bind(new.user)
        .fetch_one(&mut *tx)
        .await?;
        if live >= i64::from(settings.max_active_per_user) {
            return Ok(Err(StartRefusal::LiveSession));
        }
        if !skip_daily
            && seconds_left_today(&mut tx, new.user, settings.daily_minutes_per_user).await? <= 0
        {
            return Ok(Err(StartRefusal::DailyMinutes));
        }
        // The queue is full when the sessions already waiting fill both the free places of the
        // kind's pools (they leave at once) and the queue (D-130).
        let (queued, free): (i64, i64) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT (SELECT count(*) FROM labs.sessions WHERE state = 'queued'), \
             GREATEST(0, (SELECT COALESCE(sum(capacity), 0) FROM labs.pools \
                          WHERE kind = $1 AND healthy) \
                       - (SELECT count(*) FROM labs.sessions WHERE kind = $1 \
                          AND state IN {LIVE_STATES} AND state <> 'queued'))::bigint"
        )))
        .bind(new.kind.as_str())
        .fetch_one(&mut *tx)
        .await?;
        if queued >= i64::from(settings.max_queue) + free {
            return Ok(Err(StartRefusal::QueueFull));
        }
        let row: SessionRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "INSERT INTO labs.sessions (id, user_id, template_id, template_version, purpose, \
             lesson_id, course_id, kind, state) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'queued') RETURNING {SESSION_COLUMNS}"
        )))
        .bind(Uuid::now_v7())
        .bind(new.user)
        .bind(&new.template_id)
        .bind(new.template_version)
        .bind(new.purpose.as_str())
        .bind(new.lesson_id)
        .bind(new.course_id)
        .bind(new.kind.as_str())
        .fetch_one(&mut *tx)
        .await?;
        if let Some(seeds) = seeds.filter(|seeds| !seeds.is_empty()) {
            sqlx::query("INSERT INTO labs.session_seeds (session_id, seed) VALUES ($1, $2)")
                .bind(row.id)
                .bind(serde_json::to_value(seeds)?)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(Ok(row))
    }

    /// Adds `minutes` to a usable session's expiry, at most `max_extends` times and never past the
    /// user's minutes for today (unless `skip_daily`, for test runs).
    pub async fn extend(
        &self,
        id: Uuid,
        minutes: u32,
        max_extends: u32,
        skip_daily: bool,
    ) -> anyhow::Result<Result<SessionRow, ExtendRefusal>> {
        let mut tx = self.pool.begin().await?;
        let row: Option<SessionRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {SESSION_COLUMNS} FROM labs.sessions WHERE id = $1 FOR UPDATE"
        )))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(row) = row else {
            return Ok(Err(ExtendRefusal::NotUsable));
        };
        let state = row.state()?;
        if state == SessionState::Passed {
            return Ok(Err(ExtendRefusal::Passed));
        }
        let Some(expires_at) = row.expires_at.filter(|_| state.is_usable()) else {
            return Ok(Err(ExtendRefusal::NotUsable));
        };
        if u32::try_from(row.extends_used).unwrap_or(u32::MAX) >= max_extends || minutes == 0 {
            return Ok(Err(ExtendRefusal::NoneLeft));
        }
        let mut until = expires_at + time::Duration::minutes(i64::from(minutes));
        if !skip_daily {
            let daily = self.settings_in(&mut tx).await?.daily_minutes_per_user;
            let left = seconds_left_today(&mut tx, row.user_id, daily).await?;
            let cap = OffsetDateTime::now_utc() + time::Duration::seconds(left.max(0));
            if cap <= expires_at {
                return Ok(Err(ExtendRefusal::NoMinutes));
            }
            until = until.min(cap);
        }
        let row: SessionRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "UPDATE labs.sessions SET expires_at = $2, extends_used = extends_used + 1, \
             expiring_sent = NULL WHERE id = $1 RETURNING {SESSION_COLUMNS}"
        )))
        .bind(id)
        .bind(until)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Ok(row))
    }

    /// Stops a live session (reason `stopped` or `admin`); `None` when it is not live.
    pub async fn stop(&self, id: Uuid, reason: EndReason) -> anyhow::Result<Option<SessionRow>> {
        let mut tx = self.pool.begin().await?;
        let row = end(&mut tx, id, SessionState::Stopped, reason, None).await?;
        tx.commit().await?;
        Ok(row)
    }
}

/// Seconds of lab time the user has left today (UTC): the daily minutes, less what ended
/// sessions used today (`labs.usage`) and what the user's running sessions used today so far.
pub async fn seconds_left_today(
    conn: &mut PgConnection,
    user: Uuid,
    daily_minutes: u32,
) -> anyhow::Result<i64> {
    let used: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT (COALESCE((SELECT seconds FROM labs.usage \
                           WHERE user_id = $1 AND day = (now() AT TIME ZONE 'UTC')::date), 0) \
               + COALESCE((SELECT sum(extract(epoch FROM now() - GREATEST(ready_at, \
                           date_trunc('day', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'))) \
                           FROM labs.sessions WHERE user_id = $1 AND purpose <> 'test_run' \
                           AND ready_at IS NOT NULL AND state IN {USABLE_STATES}), 0))::bigint"
    )))
    .bind(user)
    .fetch_one(&mut *conn)
    .await?;
    Ok(i64::from(daily_minutes) * 60 - used)
}

/// Ends a session in the caller's transaction: `stopped` (from any live state), `expired` (from a
/// usable state) or `error` (from `queued` or `provisioning`), and adds its time from `ready` to
/// now to the user's daily usage (not for test runs). `None` when the move is not allowed now.
pub async fn end(
    conn: &mut PgConnection,
    id: Uuid,
    to: SessionState,
    reason: EndReason,
    error_code: Option<&str>,
) -> anyhow::Result<Option<SessionRow>> {
    let from = match to {
        SessionState::Stopped => LIVE_STATES,
        SessionState::Expired => USABLE_STATES,
        SessionState::Error => "('queued', 'provisioning')",
        other => anyhow::bail!("a session cannot end as {other}"),
    };
    let row: Option<SessionRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "UPDATE labs.sessions SET state = $2, end_reason = $3, ended_at = now(), \
         error_code = COALESCE($4, error_code) \
         WHERE id = $1 AND state IN {from} RETURNING {SESSION_COLUMNS}"
    )))
    .bind(id)
    .bind(to.as_str())
    .bind(reason.as_str())
    .bind(error_code)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(row) = &row
        && row.purpose != SessionPurpose::TestRun.as_str()
        && let (Some(ready), Some(ended)) = (row.ready_at, row.ended_at)
    {
        add_usage(conn, row.user_id, ready, ended).await?;
    }
    Ok(row)
}

/// Adds the time from `from` to `to` to the user's usage, split by UTC day.
async fn add_usage(
    conn: &mut PgConnection,
    user: Uuid,
    from: OffsetDateTime,
    to: OffsetDateTime,
) -> anyhow::Result<()> {
    if to <= from {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO labs.usage (user_id, day, seconds) \
         SELECT $1, d::date, ceil(extract(epoch FROM \
                LEAST($3 AT TIME ZONE 'UTC', d + interval '1 day') \
              - GREATEST($2 AT TIME ZONE 'UTC', d)))::int \
         FROM generate_series(date_trunc('day', $2 AT TIME ZONE 'UTC'), \
                              date_trunc('day', $3 AT TIME ZONE 'UTC'), interval '1 day') AS d \
         ON CONFLICT (user_id, day) DO UPDATE SET seconds = labs.usage.seconds + excluded.seconds",
    )
    .bind(user)
    .bind(from)
    .bind(to)
    .execute(&mut *conn)
    .await?;
    Ok(())
}
