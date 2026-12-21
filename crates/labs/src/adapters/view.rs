//! The session as a browser sees it (step 13, W1): built from the row, the template version and
//! the latest check run. Seeds, `setup`, expected values, the driver's handle and the pool are
//! never read into it.

use catalog::domain::TextLocale;
use platform::i18n::Locale;
use platform::time_fmt::rfc3339;

use super::db::SessionRow;
use crate::check::{CheckRun, CheckSpec, CheckStatus};
use crate::session::{LabSession, ProvisioningStep, SessionCheck, SessionState, SessionTask};
use crate::template::{Check, LabTemplate};
use crate::texts;

/// The short name of a check: its `title` (the author's words, as written), an `answer` check's
/// prompt, else a name for its type in `locale`.
pub(crate) fn check_title(check: &Check, locale: Locale) -> String {
    if let Some(title) = &check.title {
        return title.clone();
    }
    let name = match &check.spec {
        CheckSpec::Answer { prompt, .. } => return prompt.clone(),
        CheckSpec::K8sResource { kind, .. } => texts::check_k8s_resource(kind),
        CheckSpec::BehaviourProbe { .. } => texts::check_behaviour_probe(),
        CheckSpec::Http { .. } => texts::check_http(),
        CheckSpec::Tcp { .. } => texts::check_tcp(),
        CheckSpec::Dns { .. } => texts::check_dns(),
        CheckSpec::Service { unit, .. } => texts::check_service(unit),
        CheckSpec::File { .. } => texts::check_file(),
        CheckSpec::ScriptTest { .. } => texts::check_script_test(),
        CheckSpec::ProbeScript { .. } => texts::check_probe_script(),
        CheckSpec::Policy { .. } => texts::check_policy(),
    };
    name.render(locale)
}

/// The tasks with their checks; statuses from `run` (`pending` without one), whose messages are
/// already in `locale` ([`CheckRun::localize`]). Checks without a title are named in `locale`.
pub(crate) fn tasks(
    spec: &LabTemplate,
    run: Option<&CheckRun>,
    locale: Locale,
) -> Vec<SessionTask> {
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
                        title: check_title(check, locale),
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

/// The browser's view of a session: `spec` is in the language `text` names (D-213); the names of
/// checks without a title and the checker's messages are in the request's `locale` (D-206).
pub(crate) fn session(
    row: &SessionRow,
    spec: &LabTemplate,
    text: TextLocale,
    mut last_check: Option<CheckRun>,
    queue_position: Option<u32>,
    locale: Locale,
) -> anyhow::Result<LabSession> {
    if let Some(run) = &mut last_check {
        run.localize(locale);
    }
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
        tasks: tasks(spec, last_check.as_ref(), locale),
        hints: spec.hints.clone(),
        last_check,
        locale: text.locale,
        locale_fallback: text.fallback,
    })
}
