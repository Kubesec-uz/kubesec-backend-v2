//! Lab administration of sessions, pools and limits (`LabsAdmin`, step 13, W1). The admin crate's
//! routes call it and write the audit rows; refusals travel as `ApiError` inside the
//! `anyhow::Error` (the routes downcast them).

use platform::error::ApiError;
use platform::i18n::Locale;
use platform::time_fmt::rfc3339;
use uuid::Uuid;

use super::db::{LIVE_STATES, NewSession, SESSION_COLUMNS, SessionRow};
use super::http::{LabsState, start_session, stop_session};
use crate::app::{
    AdminSessionItem, LabSettings, LabsAdmin, LabsOverview, PoolView, StateCount, TemplateSummary,
};
use crate::events::LabEventKind;
use crate::session::{EndReason, LabSession, SessionPurpose, SessionState};

/// Live sessions in the overview, at most.
const OVERVIEW_SESSIONS: i64 = 100;
/// Sessions in the admin list, at most.
const SESSION_LIST: i64 = 200;

#[derive(sqlx::FromRow)]
struct PoolRow {
    name: String,
    kind: String,
    healthy: bool,
    environments: i32,
    capacity: i32,
    version: Option<String>,
}

#[derive(sqlx::FromRow)]
struct SummaryRow {
    id: String,
    version: i32,
    status: String,
    title: String,
    kind: String,
    playground: bool,
    published_version: Option<i32>,
    median_minutes: Option<f64>,
    pass_rate: Option<f64>,
}

fn refuse(error: ApiError) -> anyhow::Error {
    anyhow::Error::new(error)
}

fn api(error: ApiError) -> anyhow::Error {
    match error {
        ApiError::Internal(inner) => inner,
        other => refuse(other),
    }
}

fn item(row: &SessionRow, title: String) -> anyhow::Result<AdminSessionItem> {
    Ok(AdminSessionItem {
        id: row.id,
        user_id: row.user_id,
        // The admin route fills the name in from the accounts module.
        user_name: String::new(),
        template_id: row.template_id.clone(),
        title,
        purpose: row.purpose()?,
        state: row.state()?,
        pool: row.pool.clone(),
        ready_at: row.ready_at.map(rfc3339),
        expires_at: row.expires_at.map(rfc3339),
    })
}

impl LabsState {
    async fn items(&self, rows: &[SessionRow]) -> anyhow::Result<Vec<AdminSessionItem>> {
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let title: Option<String> = sqlx::query_scalar(
                "SELECT title FROM labs.templates WHERE id = $1 AND version = $2",
            )
            .bind(&row.template_id)
            .bind(row.template_version)
            .fetch_optional(self.db.pool())
            .await?;
            out.push(item(row, title.unwrap_or_default())?);
        }
        Ok(out)
    }

    /// Every template's newest version with its published version's figures of the last 30 days.
    async fn template_summaries(&self) -> anyhow::Result<Vec<TemplateSummary>> {
        let rows: Vec<SummaryRow> = sqlx::query_as(
            "SELECT t.id, t.version, t.status, t.title, t.kind, t.playground, \
                    p.version AS published_version, \
                    (SELECT percentile_cont(0.5) WITHIN GROUP \
                        (ORDER BY extract(epoch FROM s.passed_at - s.ready_at) / 60) \
                     FROM labs.sessions s WHERE s.template_id = t.id AND s.purpose IN ('lesson', 'catalogue') \
                     AND s.passed_at > now() - interval '30 days' AND s.ready_at IS NOT NULL) \
                     AS median_minutes, \
                    (SELECT (100.0 * count(*) FILTER (WHERE s.passed_at IS NOT NULL) \
                            / NULLIF(count(*), 0))::float8 \
                     FROM labs.sessions s WHERE s.template_id = t.id AND s.purpose IN ('lesson', 'catalogue') \
                     AND s.ended_at > now() - interval '30 days') AS pass_rate \
             FROM labs.templates t \
             LEFT JOIN labs.templates p ON p.id = t.id AND p.status = 'published' \
             WHERE t.version = (SELECT max(version) FROM labs.templates n WHERE n.id = t.id) \
             ORDER BY t.id",
        )
        .fetch_all(self.db.pool())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(TemplateSummary {
                    id: r.id,
                    version: u32::try_from(r.version)?,
                    status: platform::vocab::decode(&r.status)?,
                    title: r.title,
                    kind: platform::vocab::decode(&r.kind)?,
                    playground: r.playground,
                    published_version: r.published_version.map(u32::try_from).transpose()?,
                    course_code: None,
                    median_minutes: r.median_minutes.map(minutes),
                    pass_rate: r.pass_rate.map(minutes),
                })
            })
            .collect()
    }
}

/// A non-negative figure rounded to a whole number.
fn minutes(value: f64) -> u32 {
    let rounded = value.round().clamp(0.0, f64::from(u32::MAX));
    // In range after the clamp.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let whole = rounded as u32;
    whole
}

/// The settings' ranges (`labs.settings` constraints), checked before storing.
fn check_ranges(s: &LabSettings) -> Result<(), ApiError> {
    let ranges = [
        ("maxActivePerUser", s.max_active_per_user, 1, 10),
        ("dailyMinutesPerUser", s.daily_minutes_per_user, 0, 1440),
        ("checkRunsPerMinute", s.check_runs_per_minute, 1, 60),
        ("maxQueue", s.max_queue, 0, 10_000),
        ("terminalIdleSeconds", s.terminal_idle_seconds, 60, 86_400),
        ("terminalsPerUser", s.terminals_per_user, 1, 10),
    ];
    for (name, value, low, high) in ranges {
        if !(low..=high).contains(&value) {
            return Err(ApiError::field(
                name,
                "range",
                platform::texts::between(low, high),
            ));
        }
    }
    Ok(())
}

#[async_trait::async_trait]
impl LabsAdmin for LabsState {
    async fn overview(&self) -> anyhow::Result<LabsOverview> {
        let pool = self.db.pool();
        let pools: Vec<PoolRow> = sqlx::query_as(
            "SELECT name, kind, healthy, environments, capacity, version FROM labs.pools \
             ORDER BY name",
        )
        .fetch_all(pool)
        .await?;
        let counts: Vec<(String, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT state, count(*) FROM labs.sessions WHERE state IN {LIVE_STATES} GROUP BY state"
        )))
        .fetch_all(pool)
        .await?;
        let live: Vec<SessionRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {SESSION_COLUMNS} FROM labs.sessions WHERE state IN {LIVE_STATES} \
             ORDER BY queued_at, id LIMIT $1"
        )))
        .bind(OVERVIEW_SESSIONS)
        .fetch_all(pool)
        .await?;
        Ok(LabsOverview {
            settings: self.db.settings().await?,
            pools: pools
                .into_iter()
                .map(|p| {
                    Ok(PoolView {
                        name: p.name,
                        kind: platform::vocab::decode(&p.kind)?,
                        healthy: p.healthy,
                        environments: u32::try_from(p.environments)?,
                        capacity: u32::try_from(p.capacity)?,
                        version: p.version,
                    })
                })
                .collect::<anyhow::Result<_>>()?,
            sessions_by_state: SessionState::ALL
                .iter()
                .filter(|s| s.is_live())
                .map(|&state| StateCount {
                    state,
                    count: counts
                        .iter()
                        .find(|(s, _)| s == state.as_str())
                        .map_or(0, |(_, n)| u32::try_from(*n).unwrap_or(u32::MAX)),
                })
                .collect(),
            templates: self.template_summaries().await?,
            active_sessions: self.items(&live).await?,
        })
    }

    async fn test_run(&self, id: &str, version: u32, by: Uuid) -> anyhow::Result<LabSession> {
        let version = i32::try_from(version).map_err(|_| {
            refuse(ApiError::not_found(
                crate::texts::template_version_not_found(),
            ))
        })?;
        let template = self.db.template(id, version).await?.ok_or_else(|| {
            refuse(ApiError::not_found(
                crate::texts::template_version_not_found(),
            ))
        })?;
        start_session(
            self,
            NewSession {
                user: by,
                template_id: template.id,
                template_version: template.version,
                kind: template.spec.kind,
                purpose: SessionPurpose::TestRun,
                lesson_id: None,
                course_id: None,
            },
            // Administrators read the Uzbek source texts (the admin port carries no language).
            Locale::Uz,
        )
        .await
        .map_err(api)
    }

    async fn sessions(&self, state: Option<SessionState>) -> anyhow::Result<Vec<AdminSessionItem>> {
        let rows: Vec<SessionRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {SESSION_COLUMNS} FROM labs.sessions \
             WHERE ($1::text IS NULL OR state = $1) ORDER BY queued_at DESC, id DESC LIMIT $2"
        )))
        .bind(state.map(|s| s.as_str()))
        .bind(SESSION_LIST)
        .fetch_all(self.db.pool())
        .await?;
        self.items(&rows).await
    }

    async fn stop(&self, session: Uuid) -> anyhow::Result<Option<LabSession>> {
        match stop_session(self, session, EndReason::Admin)
            .await
            .map_err(api)?
        {
            Some(row) => Ok(Some(self.view(&row, Locale::Uz).await.map_err(api)?)),
            None => Ok(None),
        }
    }

    async fn settings(&self) -> anyhow::Result<LabSettings> {
        self.db.settings().await
    }

    async fn update_settings(&self, settings: LabSettings) -> anyhow::Result<LabSettings> {
        check_ranges(&settings).map_err(refuse)?;
        let (current, stopped) = self.db.update_settings(&settings, None).await?;
        for id in &stopped {
            self.notifier.nudge(LabEventKind::Ended, *id).await;
        }
        if !stopped.is_empty() {
            tracing::info!(
                stopped = stopped.len(),
                "labs paused: queued sessions stopped"
            );
            self.notifier.wake_orchestrator().await;
        }
        Ok(current)
    }
}
