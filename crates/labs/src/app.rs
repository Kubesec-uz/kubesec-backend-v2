//! What other modules use (step 13 contract): the admin crate's lab routes call [`LabsAdmin`] and
//! [`LabTemplates`]; core-api builds [`LabsConfig`] from the environment. The views here are the
//! admin API's bodies. Gamification consumes [`LabPassed`].

use platform::i18n::Locale;
use platform::outbox::DomainEvent;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::session::{LabSession, SessionPurpose, SessionState};
use crate::template::{Difficulty, EnvironmentKind, Track};

/// `lab.passed`: a learner passed a catalogue lab for the first time (D-192), so it earns its
/// KUBE points. Emitted once per learner and lab (`labs.awards`), never for lessons' labs (their
/// lesson's `lesson.completed` counts), playgrounds or test runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabPassed {
    /// Learner.
    pub user_id: Uuid,
    /// The lab (template id).
    pub template_id: String,
    /// The session that passed.
    pub session_id: Uuid,
    /// The lab's track.
    pub track: Track,
    /// The lab's difficulty.
    pub difficulty: Difficulty,
    /// KUBE points to credit ([`Difficulty::kube_points`]).
    pub points: u32,
}

impl DomainEvent for LabPassed {
    const TYPE: &'static str = "lab.passed";
    fn aggregate(&self) -> String {
        format!("lab:{}", self.template_id)
    }
}

platform::string_enum! {
    /// Where a template version is.
    pub enum TemplateStatus {
        /// Being written; only administrators see it and may test-run it.
        Draft = "draft",
        /// A test run is going on or passed; not yet offered to learners.
        Testing = "testing",
        /// Offered to learners. At most one version of a template is published.
        Published = "published",
        /// Withdrawn: no new sessions; running ones go on.
        Disabled = "disabled",
    }
}

/// One error of a template, for the editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateError {
    /// 1-based line in the YAML, when known.
    pub line: Option<u32>,
    /// 1-based column, when known.
    pub column: Option<u32>,
    /// JSON Pointer of the field (`/checks/2/expect`), when known.
    pub path: Option<String>,
    /// What is wrong (English, for authors).
    pub message: String,
}

/// The result of validating a template's YAML.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateValidation {
    /// No errors.
    pub valid: bool,
    /// Errors, by position.
    pub errors: Vec<TemplateError>,
    /// When valid: the number of manifest objects in `setup` (the editor's "2 ta obyekt").
    pub objects: Option<u32>,
}

/// A template's YAML, to validate or save. Saving makes a new version (draft).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateSource {
    /// The YAML (at most 200 000 characters). Its `id` must match the path's; its `version` is
    /// ignored and assigned.
    pub source: String,
}

/// A template in the admin list (its newest version, and the published one's figures).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateSummary {
    /// Template id (the board's "Manifest" column).
    pub id: String,
    /// Newest version.
    pub version: u32,
    /// Its status.
    pub status: TemplateStatus,
    /// Title.
    pub title: String,
    /// Kind.
    pub kind: EnvironmentKind,
    /// A playground (no tasks).
    pub playground: bool,
    /// Published version, if any.
    pub published_version: Option<u32>,
    /// Code of the course whose lab lessons use it (the board's "Kurs"), if any.
    pub course_code: Option<String>,
    /// Median minutes from ready to pass (lesson and catalogue sessions) over the last 30 days,
    /// when there were passes.
    pub median_minutes: Option<u32>,
    /// Percent of ended lesson and catalogue sessions of the last 30 days that passed, when there
    /// were any.
    pub pass_rate: Option<u32>,
}

/// One version of a template, for the editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminTemplate {
    /// Template id.
    pub id: String,
    /// Version.
    pub version: u32,
    /// Status.
    pub status: TemplateStatus,
    /// The YAML as saved.
    pub source: String,
    /// When saved (RFC 3339).
    pub created_at: String,
    /// When published (RFC 3339).
    pub published_at: Option<String>,
    /// The latest test run of this version.
    pub last_test_run: Option<LabSession>,
    /// Every version: number and status, newest first.
    pub versions: Vec<TemplateVersion>,
}

/// A version in the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateVersion {
    /// Version.
    pub version: u32,
    /// Status.
    pub status: TemplateStatus,
    /// When saved (RFC 3339).
    pub created_at: String,
}

/// A pool (lab host or cluster) in the overview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PoolView {
    /// Name.
    pub name: String,
    /// Kind it serves.
    pub kind: EnvironmentKind,
    /// Healthy (reachable, creating environments).
    pub healthy: bool,
    /// Environments now (sessions and warm ones).
    pub environments: u32,
    /// Capacity.
    pub capacity: u32,
    /// Kubernetes version or image family.
    pub version: Option<String>,
}

/// A session in the admin list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminSessionItem {
    /// Session id.
    pub id: Uuid,
    /// User id.
    pub user_id: Uuid,
    /// User's display name.
    pub user_name: String,
    /// Template id and title.
    pub template_id: String,
    /// Template title.
    pub title: String,
    /// What it is for.
    pub purpose: SessionPurpose,
    /// State.
    pub state: SessionState,
    /// Pool it runs on.
    pub pool: Option<String>,
    /// When it became ready (RFC 3339).
    pub ready_at: Option<String>,
    /// When it expires (RFC 3339).
    pub expires_at: Option<String>,
}

/// Limits and the kill switch, as in effect (stored overrides, else the configured defaults).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabSettings {
    /// Kill switch: no new sessions start (queued ones are stopped); running ones go on.
    pub paused: bool,
    /// Live sessions per user.
    pub max_active_per_user: u32,
    /// Lab minutes per user per UTC day (ready to end).
    pub daily_minutes_per_user: u32,
    /// Check runs per session per minute.
    pub check_runs_per_minute: u32,
    /// Queued sessions at most (further starts answer 503).
    pub max_queue: u32,
    /// Terminal: seconds without input before it closes.
    pub terminal_idle_seconds: u32,
    /// Terminal: open sockets per user.
    pub terminals_per_user: u32,
}

/// The admin overview (`GET /api/v1/admin/labs`, the AdminLabs board).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabsOverview {
    /// Limits and the kill switch in effect.
    pub settings: LabSettings,
    /// Pools.
    pub pools: Vec<PoolView>,
    /// Live sessions by state.
    pub sessions_by_state: Vec<StateCount>,
    /// Templates.
    pub templates: Vec<TemplateSummary>,
    /// Live sessions, oldest first (at most 100).
    pub active_sessions: Vec<AdminSessionItem>,
}

/// A count of sessions in one state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StateCount {
    /// State.
    pub state: SessionState,
    /// Sessions.
    pub count: u32,
}

/// Lab administration of sessions, pools and limits, as the admin crate calls it (its routes write
/// the audit rows). Implemented by W1 (D-128).
#[async_trait::async_trait]
pub trait LabsAdmin: Send + Sync + 'static {
    /// The overview.
    async fn overview(&self) -> anyhow::Result<LabsOverview>;
    /// Starts a test run of a version for an administrator; the session's texts are in `locale`.
    async fn test_run(
        &self,
        id: &str,
        version: u32,
        by: Uuid,
        locale: Locale,
    ) -> anyhow::Result<LabSession>;
    /// Sessions, newest first, optionally of one state.
    async fn sessions(&self, state: Option<SessionState>) -> anyhow::Result<Vec<AdminSessionItem>>;
    /// Stops a live session (reason `admin`), its texts in `locale`; `None` when there is no such
    /// live session.
    async fn stop(&self, session: Uuid, locale: Locale) -> anyhow::Result<Option<LabSession>>;
    /// The limits and the kill switch in effect.
    async fn settings(&self) -> anyhow::Result<LabSettings>;
    /// Replaces the settings; `paused` stops the queued sessions.
    async fn update_settings(&self, settings: LabSettings) -> anyhow::Result<LabSettings>;
}

/// What a module may know about a template before it starts sessions of it
/// ([`LabInstances::template`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceTemplate {
    /// Template id.
    pub id: String,
    /// Title of the newest version.
    pub title: String,
    /// Kind.
    pub kind: EnvironmentKind,
    /// Whether a version is published (sessions start from it).
    pub published: bool,
    /// Names of the seeds the version declares (`seed:`).
    pub seeds: Vec<String>,
    /// Names of the seeds and built-ins its `setup` puts somewhere (`{name}`).
    pub setup_uses: Vec<String>,
}

/// Sessions for another module's learners (the ctf module's instance challenges, D-231). A
/// session started here has purpose `ctf` and goes through the same queue, orchestrator, driver,
/// network policy and limits (one live session per user, daily minutes, the template's time
/// limit, the plan, the confirmed e-mail address) as a session a learner starts: nothing is
/// skipped. Implemented by [`crate::LabsState`].
#[async_trait::async_trait]
pub trait LabInstances: Send + Sync + 'static {
    /// The published version of a template, else its newest one; `None` when there is none.
    async fn template(&self, id: &str) -> anyhow::Result<Option<InstanceTemplate>>;
    /// Queues a session of the template's published version for `user`. `seeds` are values the
    /// caller decides for seeds the template declares (a seed it does not declare is refused,
    /// 422); the template's other seeds are drawn as always. The refusals are those of
    /// `POST /api/v1/labs/sessions`.
    async fn start(
        &self,
        user: &platform::auth::AuthUser,
        template_id: &str,
        seeds: std::collections::BTreeMap<String, String>,
        locale: Locale,
    ) -> platform::error::ApiResult<LabSession>;
    /// A session of `user`, as the lab routes show it; `None` when it is not theirs.
    async fn session(
        &self,
        user: Uuid,
        session: Uuid,
        locale: Locale,
    ) -> platform::error::ApiResult<Option<LabSession>>;
}

/// One session of a learner in a lab (lesson and catalogue sessions; an administrator's test runs
/// are not among them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabAttempt {
    /// The learner.
    pub user_id: Uuid,
    /// Template id.
    pub template_id: String,
    /// When the session was asked for.
    pub started_at: time::OffsetDateTime,
    /// When its checks passed, if they did.
    pub passed_at: Option<time::OffsetDateTime>,
}

/// What learners did in the labs, for the modules that follow their work (classes: a lab given
/// as an assignment, step 21). Implemented by [`crate::PgLabWork`].
#[async_trait::async_trait]
pub trait LabWork: Send + Sync + 'static {
    /// `(id, title)` of the templates among `ids` that have a published version.
    async fn published(&self, ids: &[String]) -> anyhow::Result<Vec<(String, String)>>;
    /// The sessions of these learners in these templates, oldest first.
    async fn attempts(
        &self,
        users: &[Uuid],
        templates: &[String],
    ) -> anyhow::Result<Vec<LabAttempt>>;
    /// When each of these learners last started or passed a lab (learners without a session are
    /// absent).
    async fn last_activity(
        &self,
        users: &[Uuid],
    ) -> anyhow::Result<Vec<(Uuid, time::OffsetDateTime)>>;
}

/// Lab template administration, as the admin crate calls it (its routes write the audit rows).
/// Implemented by W2 (D-128).
#[async_trait::async_trait]
pub trait LabTemplates: Send + Sync + 'static {
    /// Every template (its newest version, and the published one's figures).
    async fn list(&self) -> anyhow::Result<Vec<TemplateSummary>>;
    /// Validates YAML without saving.
    async fn validate(&self, source: &str) -> anyhow::Result<TemplateValidation>;
    /// Saves YAML: `id` `None` creates the template (version 1), `Some` adds its next version;
    /// both as `draft`. Invalid YAML comes back as `Ok(Err(validation))`.
    async fn save(
        &self,
        id: Option<&str>,
        source: &str,
        by: Uuid,
    ) -> anyhow::Result<Result<AdminTemplate, TemplateValidation>>;
    /// A version, or the newest when `version` is `None`.
    async fn template(
        &self,
        id: &str,
        version: Option<u32>,
    ) -> anyhow::Result<Option<AdminTemplate>>;
    /// Changes a version's status (publishing disables the previous published version).
    async fn set_status(
        &self,
        id: &str,
        version: u32,
        status: TemplateStatus,
    ) -> anyhow::Result<Option<AdminTemplate>>;
    /// The translation counters of the templates (D-214).
    async fn translation_counts(&self) -> anyhow::Result<catalog::app::TranslationKindCounts>;
}

/// Configuration (environment variables) and the defaults the admin settings start from. The
/// numbers are conservative starting points, not measurements: docs/labs-notes.md says how to
/// measure a host's real capacity before raising them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabsConfig {
    /// `KUBESEC_LABS_DRIVER`: `fake` (default; tests and development) or `real` (the `k8s` and
    /// `linux` drivers).
    pub driver: String,
    /// Defaults of [`LabSettings`] (`KUBESEC_LABS_MAX_ACTIVE_PER_USER`=1,
    /// `KUBESEC_LABS_DAILY_MINUTES`=90, `KUBESEC_LABS_CHECKS_PER_MINUTE`=6,
    /// `KUBESEC_LABS_MAX_QUEUE`=20, `KUBESEC_TERMINAL_IDLE_SECONDS`=900,
    /// `KUBESEC_TERMINALS_PER_USER`=2; `paused` false).
    pub defaults: LabSettings,
    /// `KUBESEC_TERMINAL_PUBLIC_URL`: base of the terminal socket address in tickets
    /// (`ws://terminal.<domain>:<port>`).
    pub terminal_public_url: String,
    /// `KUBESEC_DEV_AUTOPUBLISH_LABS` (default `false`; the dev stack only): the seed labs
    /// (`labs/*.yaml`) whose catalogue status is `ready` are imported as `published` instead of
    /// `draft` (D-127, D-188).
    pub dev_autopublish_labs: bool,
}

impl LabSettings {
    /// The conservative defaults above.
    pub fn conservative() -> Self {
        Self {
            paused: false,
            max_active_per_user: 1,
            daily_minutes_per_user: 90,
            check_runs_per_minute: 6,
            max_queue: 20,
            terminal_idle_seconds: 900,
            terminals_per_user: 2,
        }
    }
}

impl LabsConfig {
    /// Reads the variables named on [`LabsConfig`].
    pub fn from_env() -> Result<Self, platform::config::ConfigError> {
        use platform::config::{ConfigError, parse_or, var};
        let driver = var("KUBESEC_LABS_DRIVER")?.unwrap_or_else(|| "fake".to_owned());
        if !matches!(driver.as_str(), "fake" | "real") {
            return Err(ConfigError::Invalid {
                name: "KUBESEC_LABS_DRIVER".to_owned(),
                reason: "must be fake or real".to_owned(),
            });
        }
        let base = LabSettings::conservative();
        Ok(Self {
            driver,
            defaults: LabSettings {
                paused: false,
                max_active_per_user: parse_or(
                    "KUBESEC_LABS_MAX_ACTIVE_PER_USER",
                    base.max_active_per_user,
                )?,
                daily_minutes_per_user: parse_or(
                    "KUBESEC_LABS_DAILY_MINUTES",
                    base.daily_minutes_per_user,
                )?,
                check_runs_per_minute: parse_or(
                    "KUBESEC_LABS_CHECKS_PER_MINUTE",
                    base.check_runs_per_minute,
                )?,
                max_queue: parse_or("KUBESEC_LABS_MAX_QUEUE", base.max_queue)?,
                terminal_idle_seconds: parse_or(
                    "KUBESEC_TERMINAL_IDLE_SECONDS",
                    base.terminal_idle_seconds,
                )?,
                terminals_per_user: parse_or(
                    "KUBESEC_TERMINALS_PER_USER",
                    base.terminals_per_user,
                )?,
            },
            terminal_public_url: var("KUBESEC_TERMINAL_PUBLIC_URL")?
                .unwrap_or_else(|| "ws://127.0.0.1:8090".to_owned())
                .trim_end_matches('/')
                .to_owned(),
            dev_autopublish_labs: parse_or("KUBESEC_DEV_AUTOPUBLISH_LABS", false)?,
        })
    }
}

impl Default for LabsConfig {
    /// The fake driver and the conservative defaults (tests and development).
    fn default() -> Self {
        Self {
            driver: "fake".to_owned(),
            defaults: LabSettings::conservative(),
            terminal_public_url: "ws://127.0.0.1:8090".to_owned(),
            dev_autopublish_labs: false,
        }
    }
}
