//! lab-orchestrator (step 13, W1; D-119, D-130 to D-133): takes queued sessions oldest first when a
//! pool has room, provisions their environments through the drivers, runs `setup` with the
//! session's seeds, makes them ready with their expiry, announces the last 10, 5 and 1 minutes,
//! ends them at `expiresAt`, removes the environments of ended sessions, keeps the warm pools
//! filled, reaps environments no live session holds (at start and periodically) and reports the
//! pools in `labs.pools`. Every change commits first and is then announced with a `LabNudge`.
#![forbid(unsafe_code)]

pub mod metrics;
pub mod setup;

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use labs::app::LabSettings;
use labs::driver::{
    DriverError, EnvironmentDriver, EnvironmentHandle, EnvironmentStatus, LabErrorCode,
    ProvisionRequest,
};
use labs::events::{LabEventKind, LabNudge};
use labs::keys::RedisKeys;
use labs::seed::Builtins;
use labs::session::{EndReason, ProvisioningStep, ProvisioningStepKey, SessionState, StepState};
use labs::store::{PgLabs, SESSION_COLUMNS, SessionRow, USABLE_STATES};
use labs::template::{EnvironmentKind, LabTemplate};
use sqlx::PgPool;
use tokio::task::JoinSet;
use uuid::Uuid;

pub use metrics::{Metrics, Snapshot};

/// The "few minutes left" notices, largest first (D-123).
const NOTICES: [i32; 3] = [10, 5, 1];

/// Settings of the orchestrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// `{registry}`: the internal registry mirror (`KUBESEC_LABS_REGISTRY`).
    pub registry: String,
    /// `{shell_image}`: the track image (`KUBESEC_LABS_SHELL_IMAGE`); `None` is the default of
    /// [`labs::seed::shell_image`].
    pub shell_image: Option<String>,
    /// How long an environment may take to become ready before the session errs.
    pub provision_timeout: Duration,
    /// Pause between two status reads while an environment is created.
    pub status_every: Duration,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            registry: "registry.invalid".to_owned(),
            shell_image: None,
            provision_timeout: Duration::from_secs(600),
            status_every: Duration::from_secs(1),
        }
    }
}

/// The orchestrator. Cheap to clone.
#[derive(Clone)]
pub struct Orchestrator {
    inner: Arc<Inner>,
}

struct Inner {
    pool: PgPool,
    store: PgLabs,
    redis: redis::aio::ConnectionManager,
    keys: RedisKeys,
    drivers: Vec<Arc<dyn EnvironmentDriver>>,
    settings: Settings,
    metrics: Metrics,
    /// Sessions and warm environments whose provisioning task runs now.
    busy: Mutex<HashSet<Uuid>>,
    tasks: tokio::sync::Mutex<JoinSet<()>>,
}

impl std::fmt::Debug for Orchestrator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Orchestrator")
            .field("drivers", &self.inner.drivers.len())
            .field("settings", &self.inner.settings)
            .finish_non_exhaustive()
    }
}

/// What a provisioning task works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    Session(Uuid),
    Warm(Uuid),
}

/// A setup or environment failure: the support code for the session, the cause for the log.
#[derive(Debug)]
struct Failure {
    code: LabErrorCode,
    cause: anyhow::Error,
}

fn failure(code: LabErrorCode, cause: impl Into<anyhow::Error>) -> Failure {
    Failure {
        code,
        cause: cause.into(),
    }
}

/// A driver error: its own support code when it gives one (`DriverError::Failed`), else `code`.
fn driver_failure(code: LabErrorCode, error: DriverError) -> Failure {
    match error {
        DriverError::Failed { code, message } => Failure {
            code,
            cause: anyhow::anyhow!(message),
        },
        other => failure(code, other),
    }
}

#[derive(sqlx::FromRow)]
struct WarmRow {
    id: Uuid,
    template_id: String,
    template_version: i32,
    environment: Option<serde_json::Value>,
}

fn steps_pending() -> Vec<ProvisioningStep> {
    [
        ProvisioningStepKey::Environment,
        ProvisioningStepKey::Network,
        ProvisioningStepKey::Setup,
        ProvisioningStepKey::Terminal,
    ]
    .into_iter()
    .map(|key| ProvisioningStep {
        key,
        state: StepState::Pending,
    })
    .collect()
}

/// Marks `key` as `state` and every step before it as done.
fn mark(steps: &mut [ProvisioningStep], key: ProvisioningStepKey, state: StepState) {
    if let Some(at) = steps.iter().position(|s| s.key == key) {
        for step in &mut steps[..at] {
            step.state = StepState::Done;
        }
        steps[at].state = state;
    }
}

impl Orchestrator {
    /// An orchestrator over the database, Redis and one driver per kind; `defaults` are the
    /// configured limits (`LabsConfig::defaults`).
    pub fn new(
        pool: PgPool,
        redis: redis::aio::ConnectionManager,
        keys: RedisKeys,
        drivers: Vec<Arc<dyn EnvironmentDriver>>,
        defaults: LabSettings,
        settings: Settings,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                store: PgLabs::new(pool.clone(), defaults),
                pool,
                redis,
                keys,
                drivers,
                settings,
                metrics: Metrics::default(),
                busy: Mutex::default(),
                tasks: tokio::sync::Mutex::new(JoinSet::new()),
            }),
        }
    }

    fn driver(&self, kind: EnvironmentKind) -> anyhow::Result<Arc<dyn EnvironmentDriver>> {
        self.inner
            .drivers
            .iter()
            .find(|d| d.kind() == kind)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("no driver for {kind} labs"))
    }

    /// The driver that made a handle: its kind and its name (the fake has one driver per kind,
    /// both named "fake"; the checker and the gateway choose the same way).
    fn driver_of(&self, kind: EnvironmentKind, name: &str) -> Option<Arc<dyn EnvironmentDriver>> {
        self.inner
            .drivers
            .iter()
            .find(|d| d.kind() == kind && d.name() == name)
            .cloned()
    }

    async fn nudge(&self, kind: LabEventKind, session: Uuid, minutes_left: Option<u32>) {
        let nudge = LabNudge {
            kind,
            session_id: session,
            check_run_id: None,
            minutes_left,
        };
        let mut redis = self.inner.redis.clone();
        if let Err(error) = labs::events::publish(&mut redis, &self.inner.keys, &nudge).await {
            tracing::warn!(%session, error = %format!("{error:#}"), "nudge not published");
        }
    }

    async fn template(&self, id: &str, version: i32) -> anyhow::Result<LabTemplate> {
        Ok(self
            .inner
            .store
            .template(id, version)
            .await?
            .ok_or_else(|| anyhow::anyhow!("template {id} v{version} is missing"))?
            .spec)
    }

    // --- one round -----------------------------------------------------------------------------

    /// One round: pools, expiry and notices, removal of ended environments, the queue, the warm
    /// pools. Provisioning runs in tasks; [`Self::idle`] waits for them.
    pub async fn tick(&self) -> anyhow::Result<()> {
        self.refresh_pools().await?;
        self.expire().await?;
        self.notices().await?;
        self.destroy_ended().await?;
        self.resume().await?;
        self.claim().await?;
        self.warm().await?;
        Ok(())
    }

    /// Waits until no provisioning task runs.
    pub async fn idle(&self) {
        let mut tasks = self.inner.tasks.lock().await;
        while tasks.join_next().await.is_some() {}
    }

    /// Stores what each driver reports about its pools, and forgets the pools none reports.
    async fn refresh_pools(&self) -> anyhow::Result<()> {
        let mut reported: Vec<String> = Vec::new();
        let mut unknown: Vec<&str> = Vec::new();
        for driver in &self.inner.drivers {
            let pools = match driver.pools().await {
                Ok(pools) => pools,
                Err(error) => {
                    tracing::warn!(driver = driver.name(), %error, "pools unknown");
                    sqlx::query(
                        "UPDATE labs.pools SET healthy = false, seen_at = now() WHERE kind = $1",
                    )
                    .bind(driver.kind().as_str())
                    .execute(&self.inner.pool)
                    .await?;
                    unknown.push(driver.kind().as_str());
                    continue;
                }
            };
            for pool in pools {
                sqlx::query(
                    "INSERT INTO labs.pools (name, kind, healthy, environments, capacity, version, \
                     seen_at) VALUES ($1, $2, $3, $4, $5, $6, now()) \
                     ON CONFLICT (name) DO UPDATE SET kind = $2, healthy = $3, environments = $4, \
                     capacity = $5, version = $6, seen_at = now()",
                )
                .bind(&pool.name)
                .bind(pool.kind.as_str())
                .bind(pool.healthy)
                .bind(i32::try_from(pool.environments).unwrap_or(i32::MAX))
                .bind(i32::try_from(pool.capacity).unwrap_or(i32::MAX))
                .bind(&pool.version)
                .execute(&self.inner.pool)
                .await?;
                reported.push(pool.name);
            }
        }
        // A pool that was renamed or whose driver is gone would otherwise stay "healthy" with its
        // capacity, and the queue's limit (core-api), the admin overview and the metrics would
        // count it. A kind whose driver did not answer keeps its rows, marked unhealthy above.
        let removed = sqlx::query(
            "DELETE FROM labs.pools WHERE NOT (name = ANY($1)) AND NOT (kind = ANY($2))",
        )
        .bind(&reported)
        .bind(&unknown)
        .execute(&self.inner.pool)
        .await?
        .rows_affected();
        if removed > 0 {
            tracing::info!(removed, "pools no driver reports were forgotten");
        }
        Ok(())
    }

    /// Free places of a kind: the healthy pools' capacity less their environments and the
    /// sessions about to create one.
    async fn free(&self, kind: EnvironmentKind) -> anyhow::Result<i64> {
        let driver = self.driver(kind)?;
        let (capacity, used) = driver.pools().await.map_or((0, 0), |pools| {
            pools
                .iter()
                .filter(|p| p.healthy)
                .fold((0_i64, 0_i64), |(c, u), p| {
                    (c + i64::from(p.capacity), u + i64::from(p.environments))
                })
        });
        let starting: i64 = sqlx::query_scalar(
            "SELECT (SELECT count(*) FROM labs.sessions WHERE kind = $1 AND state = 'provisioning' \
                     AND environment IS NULL) \
                  + (SELECT count(*) FROM labs.warm_environments w \
                     JOIN labs.templates t ON t.id = w.template_id AND t.version = w.template_version \
                     WHERE t.kind = $1 AND w.state = 'provisioning' AND w.environment IS NULL)",
        )
        .bind(kind.as_str())
        .fetch_one(&self.inner.pool)
        .await?;
        Ok((capacity - used - starting).max(0))
    }

    /// Takes queued sessions oldest first while their kind has room (or a warm environment of
    /// their version is ready), and starts their provisioning.
    async fn claim(&self) -> anyhow::Result<()> {
        for driver in self.inner.drivers.clone() {
            let kind = driver.kind();
            let mut free = self.free(kind).await?;
            let mut claimed = Vec::new();
            loop {
                let mut tx = self.inner.pool.begin().await?;
                let next: Option<SessionRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                    "SELECT {SESSION_COLUMNS} FROM labs.sessions WHERE state = 'queued' \
                     AND kind = $1 ORDER BY queued_at, id LIMIT 1 FOR UPDATE SKIP LOCKED"
                )))
                .bind(kind.as_str())
                .fetch_optional(&mut *tx)
                .await?;
                let Some(row) = next else { break };
                let warm: Option<(Uuid, serde_json::Value, Option<String>)> = sqlx::query_as(
                    "UPDATE labs.warm_environments SET state = 'claimed', claimed_by = $3 \
                     WHERE id = (SELECT id FROM labs.warm_environments WHERE template_id = $1 \
                                 AND template_version = $2 AND state = 'ready' \
                                 ORDER BY created_at LIMIT 1 FOR UPDATE SKIP LOCKED) \
                     RETURNING id, environment, pool",
                )
                .bind(&row.template_id)
                .bind(row.template_version)
                .bind(row.id)
                .fetch_optional(&mut *tx)
                .await?;
                if warm.is_none() && free <= 0 {
                    // Oldest first: nobody overtakes the head of the queue.
                    break;
                }
                let mut steps = steps_pending();
                let (environment, pool) = match warm {
                    Some((_, environment, pool)) => {
                        mark(&mut steps, ProvisioningStepKey::Setup, StepState::Pending);
                        (Some(environment), pool)
                    }
                    None => {
                        free -= 1;
                        (None, None)
                    }
                };
                sqlx::query(
                    "UPDATE labs.sessions SET state = 'provisioning', provisioning_at = now(), \
                     provisioning = $2, environment = $3, pool = $4, simulated = $5 WHERE id = $1",
                )
                .bind(row.id)
                .bind(serde_json::to_value(&steps)?)
                .bind(environment)
                .bind(pool)
                .bind(driver.name() == "fake")
                .execute(&mut *tx)
                .await?;
                tx.commit().await?;
                tracing::info!(session = %row.id, template = %row.template_id, "left the queue");
                claimed.push(row.id);
            }
            if claimed.is_empty() {
                continue;
            }
            for id in &claimed {
                self.nudge(LabEventKind::State, *id, None).await;
                self.spawn(Work::Session(*id)).await;
            }
            // Everybody behind them moved up.
            let waiting: Vec<Uuid> = sqlx::query_scalar(
                "SELECT id FROM labs.sessions WHERE state = 'queued' AND kind = $1",
            )
            .bind(kind.as_str())
            .fetch_all(&self.inner.pool)
            .await?;
            for id in waiting {
                self.nudge(LabEventKind::Queue, id, None).await;
            }
        }
        Ok(())
    }

    /// Provisioning sessions without a task (after a restart, or a pool that was full).
    async fn resume(&self) -> anyhow::Result<()> {
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM labs.sessions WHERE state = 'provisioning' ORDER BY provisioning_at",
        )
        .fetch_all(&self.inner.pool)
        .await?;
        for id in ids {
            self.spawn(Work::Session(id)).await;
        }
        let warm: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM labs.warm_environments WHERE state = 'provisioning'",
        )
        .fetch_all(&self.inner.pool)
        .await?;
        for id in warm {
            self.spawn(Work::Warm(id)).await;
        }
        Ok(())
    }

    async fn spawn(&self, work: Work) {
        let id = match work {
            Work::Session(id) | Work::Warm(id) => id,
        };
        if !self
            .inner
            .busy
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id)
        {
            return;
        }
        let this = self.clone();
        self.inner.tasks.lock().await.spawn(async move {
            let result = match work {
                Work::Session(id) => this.provision_session(id).await,
                Work::Warm(id) => this.provision_warm(id).await,
            };
            if let Err(error) = result {
                tracing::warn!(%id, error = %format!("{error:#}"), "provisioning paused");
            }
            this.inner
                .busy
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&id);
        });
    }

    // --- provisioning --------------------------------------------------------------------------

    async fn session(&self, id: Uuid) -> anyhow::Result<Option<SessionRow>> {
        self.inner.store.session(id).await
    }

    async fn save_steps(&self, id: Uuid, steps: &[ProvisioningStep]) -> anyhow::Result<bool> {
        let changed = sqlx::query(
            "UPDATE labs.sessions SET provisioning = $2 WHERE id = $1 AND state = 'provisioning'",
        )
        .bind(id)
        .bind(serde_json::to_value(steps)?)
        .execute(&self.inner.pool)
        .await?
        .rows_affected();
        if changed > 0 {
            self.nudge(LabEventKind::Provisioning, id, None).await;
        }
        Ok(changed > 0)
    }

    /// Creates (or finds) the environment, runs the setup and makes the session ready. A driver
    /// that has no room leaves the session in `provisioning` for the next round; any other
    /// failure ends it in `error` with a support code.
    async fn provision_session(&self, id: Uuid) -> anyhow::Result<()> {
        let Some(row) = self.session(id).await? else {
            return Ok(());
        };
        if row.state()? != SessionState::Provisioning {
            return Ok(());
        }
        match self.build_session(&row).await {
            Ok(_) => Ok(()),
            Err(Failure { code, cause }) => {
                if let Some(DriverError::NoCapacity) = cause.downcast_ref::<DriverError>() {
                    // Not the learner's fault and not an error: the next round tries again.
                    return Err(cause);
                }
                tracing::warn!(session = %id, code = %code, error = %format!("{cause:#}"),
                    "lab session failed to provision");
                let mut steps: Vec<ProvisioningStep> = self
                    .session(id)
                    .await?
                    .and_then(|r| serde_json::from_value(r.provisioning).ok())
                    .unwrap_or_else(steps_pending);
                if let Some(step) = steps.iter_mut().find(|s| s.state != StepState::Done) {
                    step.state = StepState::Failed;
                }
                let mut tx = self.inner.pool.begin().await?;
                sqlx::query("UPDATE labs.sessions SET provisioning = $2 WHERE id = $1")
                    .bind(id)
                    .bind(serde_json::to_value(&steps)?)
                    .execute(&mut *tx)
                    .await?;
                let ended = labs::store::end(
                    &mut tx,
                    id,
                    SessionState::Error,
                    EndReason::Error,
                    Some(code.as_str()),
                )
                .await?;
                tx.commit().await?;
                if ended.is_some() {
                    self.nudge(LabEventKind::Ended, id, None).await;
                    self.destroy_ended().await?;
                }
                Ok(())
            }
        }
    }

    /// `Ok(false)`: the session left `provisioning` meanwhile (stopped).
    async fn build_session(&self, row: &SessionRow) -> Result<bool, Failure> {
        let kind = row.kind().map_err(|e| failure(LabErrorCode::LabState, e))?;
        let driver = self
            .driver(kind)
            .map_err(|e| failure(LabErrorCode::LabDriver, e))?;
        let template = self
            .template(&row.template_id, row.template_version)
            .await
            .map_err(|e| failure(LabErrorCode::LabTemplate, e))?;
        let mut steps: Vec<ProvisioningStep> =
            serde_json::from_value(row.provisioning.clone()).unwrap_or_else(|_| steps_pending());
        if steps.is_empty() {
            steps = steps_pending();
        }
        let save = |steps: Vec<ProvisioningStep>| async move {
            self.save_steps(row.id, &steps)
                .await
                .map_err(|e| failure(LabErrorCode::LabDb, e))
        };

        // The environment.
        let handle = match &row.environment {
            Some(value) => serde_json::from_value::<EnvironmentHandle>(value.clone())
                .map_err(|e| failure(LabErrorCode::LabHandle, e))?,
            None => {
                mark(
                    &mut steps,
                    ProvisioningStepKey::Environment,
                    StepState::Active,
                );
                if !save(steps.clone()).await? {
                    return Ok(false);
                }
                let request = ProvisionRequest {
                    environment_id: row.id,
                    kind,
                    template_id: template.id.clone(),
                    template_version: template.version,
                    resources: template.resources.clone(),
                    options: template.environment.clone(),
                    outside_ports: template.outside_ports(),
                };
                let handle = driver
                    .provision(&request)
                    .await
                    .map_err(|e| driver_failure(LabErrorCode::LabProvision, e))?;
                sqlx::query("UPDATE labs.sessions SET environment = $2, pool = $3 WHERE id = $1")
                    .bind(row.id)
                    .bind(
                        serde_json::to_value(&handle)
                            .map_err(|e| failure(LabErrorCode::LabHandle, e))?,
                    )
                    .bind(&handle.pool)
                    .execute(&self.inner.pool)
                    .await
                    .map_err(|e| failure(LabErrorCode::LabDb, e))?;
                handle
            }
        };
        if !self
            .wait_ready(driver.as_ref(), &handle, Some((row.id, &mut steps)))
            .await?
        {
            return Ok(false);
        }

        // The setup, once (a resumed session whose setup finished does not repeat it).
        let setup_done = steps
            .iter()
            .any(|s| s.key == ProvisioningStepKey::Setup && s.state == StepState::Done);
        if !setup_done {
            mark(&mut steps, ProvisioningStepKey::Setup, StepState::Active);
            if !save(steps.clone()).await? {
                return Ok(false);
            }
            let seeds = self
                .seeds(row.id, &template)
                .await
                .map_err(|e| failure(LabErrorCode::LabSeed, e))?;
            let settings = &self.inner.settings;
            let builtins = Builtins::new(settings.registry.clone(), row.id).with_shell_image(
                labs::seed::shell_image(&settings.registry, settings.shell_image.clone()),
            );
            for step in &template.setup {
                let commands = setup::commands(kind, step, &seeds, &builtins)
                    .map_err(|e| failure(LabErrorCode::LabSetup, e))?;
                for command in commands {
                    let output = driver
                        .exec_for_checker(&handle, &command)
                        .await
                        .map_err(|e| failure(LabErrorCode::LabSetup, e))?;
                    if output.exit_code != 0 || output.timed_out {
                        // The program only: arguments and output may hold seeded values.
                        return Err(failure(
                            LabErrorCode::LabSetup,
                            anyhow::anyhow!(
                                "setup command {:?} exited with {} (timed out: {})",
                                command.argv.first(),
                                output.exit_code,
                                output.timed_out
                            ),
                        ));
                    }
                }
            }
        }
        mark(&mut steps, ProvisioningStepKey::Terminal, StepState::Done);
        self.ready(row, &template, &steps, kind)
            .await
            .map_err(|e| failure(LabErrorCode::LabDb, e))
    }

    /// Polls the driver until the environment is ready; marks the steps it reports.
    async fn wait_ready(
        &self,
        driver: &dyn EnvironmentDriver,
        handle: &EnvironmentHandle,
        mut session: Option<(Uuid, &mut Vec<ProvisioningStep>)>,
    ) -> Result<bool, Failure> {
        let deadline = Instant::now() + self.inner.settings.provision_timeout;
        loop {
            match driver
                .status(handle)
                .await
                .map_err(|e| failure(LabErrorCode::LabStatus, e))?
            {
                EnvironmentStatus::Ready => break,
                EnvironmentStatus::Provisioning(key) => {
                    if let Some((id, steps)) = session.as_mut() {
                        let before = steps.clone();
                        mark(steps, key, StepState::Active);
                        if **steps != before
                            && !self
                                .save_steps(*id, steps)
                                .await
                                .map_err(|e| failure(LabErrorCode::LabDb, e))?
                        {
                            return Ok(false);
                        }
                    }
                }
                EnvironmentStatus::Failed { code } => {
                    let cause = anyhow::anyhow!("the driver reports {code}");
                    return Err(Failure { code, cause });
                }
                EnvironmentStatus::Gone => {
                    return Err(failure(
                        LabErrorCode::LabGone,
                        anyhow::anyhow!("the environment is gone"),
                    ));
                }
            }
            if Instant::now() > deadline {
                return Err(failure(
                    LabErrorCode::LabTimeout,
                    anyhow::anyhow!("not ready in time"),
                ));
            }
            tokio::time::sleep(self.inner.settings.status_every).await;
        }
        if let Some((id, steps)) = session {
            mark(steps, ProvisioningStepKey::Setup, StepState::Pending);
            if !self
                .save_steps(id, steps)
                .await
                .map_err(|e| failure(LabErrorCode::LabDb, e))?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The session's seeds: drawn once and stored, read again when provisioning resumes. Values
    /// stored with the session when it was queued (a CTF instance's flag, D-231) are kept; the
    /// template's other seeds are drawn beside them.
    async fn seeds(
        &self,
        session: Uuid,
        template: &LabTemplate,
    ) -> anyhow::Result<BTreeMap<String, String>> {
        let drawn = labs::seed::draw(&template.seed)?;
        let stored: serde_json::Value = sqlx::query_scalar(
            "INSERT INTO labs.session_seeds (session_id, seed) VALUES ($1, $2) \
             ON CONFLICT (session_id) DO UPDATE SET seed = EXCLUDED.seed || labs.session_seeds.seed \
             RETURNING seed",
        )
        .bind(session)
        .bind(serde_json::to_value(&drawn)?)
        .fetch_one(&self.inner.pool)
        .await?;
        Ok(serde_json::from_value(stored)?)
    }

    /// `ready` with `expiresAt` = now + the template's TTL, cut to the user's minutes left today
    /// (not for test runs).
    async fn ready(
        &self,
        row: &SessionRow,
        template: &LabTemplate,
        steps: &[ProvisioningStep],
        kind: EnvironmentKind,
    ) -> anyhow::Result<bool> {
        let mut tx = self.inner.pool.begin().await?;
        let ttl = i64::from(template.resources.ttl_minutes) * 60;
        let seconds = if row.purpose == "test_run" {
            ttl
        } else {
            let daily = self
                .inner
                .store
                .settings_in(&mut tx)
                .await?
                .daily_minutes_per_user;
            let left = labs::store::seconds_left_today(&mut tx, row.user_id, daily).await?;
            // At least a minute: the start was allowed, the learner should see the lab.
            ttl.min(left).max(60)
        };
        let ready: Option<Option<time::OffsetDateTime>> = sqlx::query_scalar(
            "UPDATE labs.sessions SET state = 'ready', ready_at = now(), provisioning = $2, \
             expires_at = now() + $3::bigint * interval '1 second' \
             WHERE id = $1 AND state = 'provisioning' RETURNING provisioning_at",
        )
        .bind(row.id)
        .bind(serde_json::to_value(steps)?)
        .bind(seconds)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        let Some(since) = ready else {
            return Ok(false);
        };
        let now = time::OffsetDateTime::now_utc();
        let took = (now - since.unwrap_or(now)).as_seconds_f64();
        self.inner.metrics.provisioned(kind.as_str(), took.max(0.0));
        tracing::info!(session = %row.id, template = %row.template_id, seconds = took,
            "lab session ready");
        self.nudge(LabEventKind::State, row.id, None).await;
        Ok(true)
    }

    // --- expiry, notices, removal --------------------------------------------------------------

    /// Ends usable sessions whose time is up (reason `expired`).
    async fn expire(&self) -> anyhow::Result<()> {
        let due: Vec<Uuid> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT id FROM labs.sessions WHERE state IN {USABLE_STATES} AND expires_at <= now()"
        )))
        .fetch_all(&self.inner.pool)
        .await?;
        for id in due {
            let mut tx = self.inner.pool.begin().await?;
            let ended =
                labs::store::end(&mut tx, id, SessionState::Expired, EndReason::Expired, None)
                    .await?;
            tx.commit().await?;
            if ended.is_some() {
                tracing::info!(session = %id, "lab session expired");
                self.nudge(LabEventKind::Ended, id, None).await;
            }
        }
        Ok(())
    }

    /// Announces 10, 5 and 1 minutes left, each once (the smallest that applies).
    async fn notices(&self) -> anyhow::Result<()> {
        let soon: Vec<(Uuid, f64, Option<i32>)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT id, extract(epoch FROM expires_at - now())::float8, expiring_sent \
             FROM labs.sessions WHERE state IN {USABLE_STATES} \
             AND expires_at > now() AND expires_at <= now() + interval '10 minutes'"
        )))
        .fetch_all(&self.inner.pool)
        .await?;
        for (id, left, sent) in soon {
            let Some(notice) = NOTICES
                .iter()
                .rev()
                .copied()
                .find(|m| left <= f64::from(*m) * 60.0)
            else {
                continue;
            };
            if sent.is_some_and(|s| s <= notice) {
                continue;
            }
            let marked = sqlx::query(
                "UPDATE labs.sessions SET expiring_sent = $2 WHERE id = $1 \
                 AND (expiring_sent IS NULL OR expiring_sent > $2)",
            )
            .bind(id)
            .bind(notice)
            .execute(&self.inner.pool)
            .await?
            .rows_affected();
            if marked > 0 {
                self.nudge(LabEventKind::Expiring, id, u32::try_from(notice).ok())
                    .await;
            }
        }
        Ok(())
    }

    /// Removes the environments of ended sessions and of withdrawn warm environments.
    async fn destroy_ended(&self) -> anyhow::Result<()> {
        let ended: Vec<(Uuid, String, serde_json::Value)> = sqlx::query_as(
            "SELECT id, kind, environment FROM labs.sessions WHERE environment IS NOT NULL \
             AND destroyed_at IS NULL AND state IN ('expired', 'stopped', 'error')",
        )
        .fetch_all(&self.inner.pool)
        .await?;
        for (id, kind, environment) in ended {
            if self.destroy(&kind, &environment).await {
                sqlx::query("UPDATE labs.sessions SET destroyed_at = now() WHERE id = $1")
                    .bind(id)
                    .execute(&self.inner.pool)
                    .await?;
                sqlx::query("DELETE FROM labs.warm_environments WHERE claimed_by = $1")
                    .bind(id)
                    .execute(&self.inner.pool)
                    .await?;
                tracing::info!(session = %id, "environment removed");
            }
        }
        let warm: Vec<(Uuid, String, Option<serde_json::Value>)> = sqlx::query_as(
            "SELECT w.id, t.kind, w.environment FROM labs.warm_environments w \
             JOIN labs.templates t ON t.id = w.template_id AND t.version = w.template_version \
             WHERE w.state = 'destroying'",
        )
        .fetch_all(&self.inner.pool)
        .await?;
        for (id, kind, environment) in warm {
            let removed = match &environment {
                // It never got an environment: nothing to remove.
                None => true,
                Some(env) if env.is_null() => true,
                Some(env) => self.destroy(&kind, env).await,
            };
            if removed {
                sqlx::query("DELETE FROM labs.warm_environments WHERE id = $1")
                    .bind(id)
                    .execute(&self.inner.pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// Destroys through the driver that made the handle (`kind` is the session's or the warm
    /// environment's template kind); `false` when it must be tried again.
    async fn destroy(&self, kind: &str, environment: &serde_json::Value) -> bool {
        let handle: EnvironmentHandle = match serde_json::from_value(environment.clone()) {
            Ok(handle) => handle,
            Err(error) => {
                tracing::warn!(%error, "unreadable environment handle; left alone");
                return true;
            }
        };
        let Ok(kind) = kind.parse::<EnvironmentKind>() else {
            tracing::warn!(kind, "unknown environment kind; environment left");
            return false;
        };
        let Some(driver) = self.driver_of(kind, &handle.driver) else {
            tracing::warn!(driver = %handle.driver, "no such driver here; environment left");
            return false;
        };
        match driver.destroy(&handle).await {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(environment = %handle.environment_id, %error, "destroy failed");
                false
            }
        }
    }

    // --- the reaper ----------------------------------------------------------------------------

    /// Destroys every environment a driver lists that no live session or warm environment holds
    /// (at start and periodically). Returns how many it removed.
    pub async fn reap(&self) -> anyhow::Result<u32> {
        let held: Vec<Uuid> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT id FROM labs.sessions WHERE state IN {held} \
             UNION SELECT (environment->>'environmentId')::uuid FROM labs.sessions \
                   WHERE environment IS NOT NULL AND state IN {held} \
             UNION SELECT id FROM labs.warm_environments \
                   WHERE state IN ('provisioning', 'ready')",
            held = labs::store::LIVE_STATES
        )))
        .fetch_all(&self.inner.pool)
        .await?;
        let held: HashSet<Uuid> = held.into_iter().collect();
        let mut removed = 0;
        for driver in &self.inner.drivers {
            let listed = match driver.list().await {
                Ok(listed) => listed,
                Err(error) => {
                    tracing::warn!(driver = driver.name(), %error, "reaper: list failed");
                    continue;
                }
            };
            for handle in listed {
                if held.contains(&handle.environment_id) {
                    continue;
                }
                match driver.destroy(&handle).await {
                    Ok(()) => {
                        removed += 1;
                        tracing::info!(environment = %handle.environment_id, pool = %handle.pool,
                            "reaper: leftover environment removed");
                    }
                    Err(error) => tracing::warn!(environment = %handle.environment_id, %error,
                        "reaper: destroy failed"),
                }
            }
        }
        Ok(removed)
    }

    // --- warm pools ----------------------------------------------------------------------------

    /// Keeps `access.warm_pool` environments ready for each published template version, while
    /// its kind has room, and withdraws those of versions no longer published.
    async fn warm(&self) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE labs.warm_environments w SET state = 'destroying' \
             WHERE w.state IN ('provisioning', 'ready') AND NOT EXISTS (SELECT 1 FROM \
             labs.templates t WHERE t.id = w.template_id AND t.version = w.template_version \
             AND t.status = 'published')",
        )
        .execute(&self.inner.pool)
        .await?;
        let wanted: Vec<(String, i32, serde_json::Value, i64)> = sqlx::query_as(
            "SELECT t.id, t.version, t.spec, \
                    (SELECT count(*) FROM labs.warm_environments w WHERE w.template_id = t.id \
                     AND w.template_version = t.version AND w.state IN ('provisioning', 'ready')) \
             FROM labs.templates t WHERE t.status = 'published' \
             AND COALESCE((t.spec->'access'->>'warm_pool')::int, 0) > 0 ORDER BY t.id",
        )
        .fetch_all(&self.inner.pool)
        .await?;
        for (id, version, spec, have) in wanted {
            let spec: LabTemplate = serde_json::from_value(spec)?;
            // Waiting learners come first.
            let queued: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM labs.sessions WHERE state = 'queued' AND kind = $1",
            )
            .bind(spec.kind.as_str())
            .fetch_one(&self.inner.pool)
            .await?;
            if queued > 0 {
                continue;
            }
            for _ in have..i64::from(spec.access.warm_pool) {
                if self.free(spec.kind).await? <= 0 {
                    break;
                }
                let warm = Uuid::now_v7();
                sqlx::query(
                    "INSERT INTO labs.warm_environments (id, template_id, template_version, state) \
                     VALUES ($1, $2, $3, 'provisioning')",
                )
                .bind(warm)
                .bind(&id)
                .bind(version)
                .execute(&self.inner.pool)
                .await?;
                self.spawn(Work::Warm(warm)).await;
            }
        }
        Ok(())
    }

    /// Creates a warm environment (no setup: the seeds are per session).
    async fn provision_warm(&self, id: Uuid) -> anyhow::Result<()> {
        let row: Option<WarmRow> = sqlx::query_as(
            "SELECT id, template_id, template_version, environment FROM labs.warm_environments \
             WHERE id = $1 AND state = 'provisioning'",
        )
        .bind(id)
        .fetch_optional(&self.inner.pool)
        .await?;
        let Some(row) = row else { return Ok(()) };
        let template = self
            .template(&row.template_id, row.template_version)
            .await?;
        let driver = self.driver(template.kind)?;
        let handle = match row.environment {
            Some(value) if !value.is_null() => serde_json::from_value(value)?,
            _ => {
                let handle = driver
                    .provision(&ProvisionRequest {
                        environment_id: row.id,
                        kind: template.kind,
                        template_id: template.id.clone(),
                        template_version: template.version,
                        resources: template.resources.clone(),
                        options: template.environment.clone(),
                        outside_ports: template.outside_ports(),
                    })
                    .await?;
                sqlx::query(
                    "UPDATE labs.warm_environments SET environment = $2, pool = $3 WHERE id = $1",
                )
                .bind(id)
                .bind(serde_json::to_value(&handle)?)
                .bind(&handle.pool)
                .execute(&self.inner.pool)
                .await?;
                handle
            }
        };
        if let Err(Failure { code, cause }) = self.wait_ready(driver.as_ref(), &handle, None).await
        {
            tracing::warn!(warm = %id, code = %code, error = %format!("{cause:#}"), "warm environment failed");
            sqlx::query("UPDATE labs.warm_environments SET state = 'destroying' WHERE id = $1")
                .bind(id)
                .execute(&self.inner.pool)
                .await?;
            return Ok(());
        }
        sqlx::query(
            "UPDATE labs.warm_environments SET state = 'ready', ready_at = now() \
             WHERE id = $1 AND state = 'provisioning'",
        )
        .bind(id)
        .execute(&self.inner.pool)
        .await?;
        tracing::info!(warm = %id, template = %row.template_id, "warm environment ready");
        Ok(())
    }

    // --- metrics -------------------------------------------------------------------------------

    /// The metrics text (`/metrics`).
    pub async fn metrics(&self) -> anyhow::Result<String> {
        let sessions: Vec<(String, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT state, count(*) FROM labs.sessions WHERE state IN {} GROUP BY state \
             ORDER BY state",
            labs::store::LIVE_STATES
        )))
        .fetch_all(&self.inner.pool)
        .await?;
        let queue_length = sessions
            .iter()
            .find(|(s, _)| s == "queued")
            .map_or(0, |(_, n)| *n);
        let pools: Vec<(String, i32, i32)> =
            sqlx::query_as("SELECT name, environments, capacity FROM labs.pools ORDER BY name")
                .fetch_all(&self.inner.pool)
                .await?;
        Ok(self.inner.metrics.render(&Snapshot {
            sessions,
            queue_length,
            pools: pools
                .into_iter()
                .map(|(name, e, c)| (name, i64::from(e), i64::from(c)))
                .collect(),
        }))
    }
}
