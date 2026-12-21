//! The session as a browser sees it (step 13, W1): built from the row, the template version and
//! the latest check run. Seeds, `setup`, expected values, the driver's handle and the pool are
//! never read into it.

use catalog::domain::TextLocale;
use platform::time_fmt::rfc3339;

use super::db::SessionRow;
use crate::check::{CheckRun, CheckSpec, CheckStatus};
use crate::session::{LabSession, ProvisioningStep, SessionCheck, SessionState, SessionTask};
use crate::template::{Check, LabTemplate};

/// The short name of a check: its `title`, else a name for its type (Uzbek).
pub(crate) fn check_title(check: &Check) -> String {
    if let Some(title) = &check.title {
        return title.clone();
    }
    match &check.spec {
        CheckSpec::K8sResource { kind, .. } => format!("{kind} mavjud"),
        CheckSpec::BehaviourProbe { .. } => "Xatti-harakat tekshiruvi".to_owned(),
        CheckSpec::Http { .. } => "HTTP javob beradi".to_owned(),
        CheckSpec::Tcp { .. } => "TCP ulanish".to_owned(),
        CheckSpec::Dns { .. } => "DNS ishlaydi".to_owned(),
        CheckSpec::Service { unit, .. } => format!("{unit} xizmati holati"),
        CheckSpec::File { .. } => "Fayl holati".to_owned(),
        CheckSpec::Answer { prompt, .. } => prompt.clone(),
        CheckSpec::ScriptTest { .. } => "Skript testlardan o'tadi".to_owned(),
        CheckSpec::ProbeScript { .. } => "Natija tashqaridan tekshiriladi".to_owned(),
        CheckSpec::Policy { .. } => "Siyosat talablari".to_owned(),
    }
}

/// The tasks with their checks; statuses from `run` (`pending` without one).
pub(crate) fn tasks(spec: &LabTemplate, run: Option<&CheckRun>) -> Vec<SessionTask> {
    spec.tasks
        .iter()
        .map(|task| SessionTask {
            id: task.id.clone(),
            text: task.text.clone(),
            checks: task
                .checks
                .iter()
                .filter_map(|id| spec.checks.iter().find(|c| &c.id == id))
                .map(|check| {
                    let result =
                        run.and_then(|r| r.results.iter().find(|x| x.check_id == check.id));
                    let status = result.map_or(CheckStatus::Pending, |r| r.status);
                    SessionCheck {
                        id: check.id.clone(),
                        title: check_title(check),
                        points: check.points,
                        prompt: match &check.spec {
                            CheckSpec::Answer { prompt, .. } => Some(prompt.clone()),
                            _ => None,
                        },
                        status,
                        message: result
                            .filter(|r| {
                                matches!(r.status, CheckStatus::Failed | CheckStatus::Error)
                                    && !r.message.is_empty()
                            })
                            .map(|r| r.message.clone()),
                    }
                })
                .collect(),
        })
        .collect()
}

/// The browser's view of a session; `spec` is in the language `text` names.
pub(crate) fn session(
    row: &SessionRow,
    spec: &LabTemplate,
    text: TextLocale,
    last_check: Option<CheckRun>,
    queue_position: Option<u32>,
) -> anyhow::Result<LabSession> {
    let state = row.state()?;
    let provisioning: Vec<ProvisioningStep> =
        serde_json::from_value(row.provisioning.clone()).unwrap_or_default();
    let passed = row.passed_at.is_some();
    let extends_left = if passed || state.is_ended() {
        0
    } else {
        spec.resources
            .max_extends
            .saturating_sub(u32::try_from(row.extends_used).unwrap_or(u32::MAX))
    };
    Ok(LabSession {
        id: row.id,
        template_id: row.template_id.clone(),
        template_version: u32::try_from(row.template_version)?,
        title: spec.title.clone(),
        description: spec.description.clone(),
        kind: row.kind()?,
        purpose: row.purpose()?,
        lesson_id: row.lesson_id,
        simulated: row.simulated,
        state,
        queue_position: (state == SessionState::Queued)
            .then_some(queue_position)
            .flatten(),
        queue_eta_minutes: None,
        provisioning,
        queued_at: rfc3339(row.queued_at),
        ready_at: row.ready_at.map(rfc3339),
        expires_at: row.expires_at.filter(|_| !state.is_ended()).map(rfc3339),
        extend_minutes: spec.resources.extend_minutes,
        extends_left,
        ended_at: row.ended_at.map(rfc3339),
        end_reason: row
            .end_reason
            .as_deref()
            .map(platform::vocab::decode)
            .transpose()?,
        error_code: row.error_code.clone(),
        points: u32::try_from(row.points)?,
        max_points: spec.max_points(),
        pass_points: spec.pass_points,
        passed,
        tasks: tasks(spec, last_check.as_ref()),
        hints: spec.hints.clone(),
        last_check,
        locale: text.locale,
        locale_fallback: text.fallback,
    })
}
