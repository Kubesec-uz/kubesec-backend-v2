//! Lab sessions (step 13 contract, D-121): the state machine and the view the API and the event
//! stream send. The orchestrator moves sessions from `queued` to `ready`, the checker between
//! `ready`, `checking`, `passed` and `failed`; stop, expiry and errors end them.

use platform::i18n::Locale;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::check::{CheckRun, CheckStatus};
use crate::template::EnvironmentKind;

platform::string_enum! {
    /// Where a session is.
    ///
    /// ```text
    /// queued → provisioning → ready ⇄ checking → passed | failed
    ///                                  failed → checking
    /// every live state → stopped | expired;  queued, provisioning → error
    /// ```
    pub enum SessionState {
        /// Waiting for capacity; `queuePosition` says where.
        Queued = "queued",
        /// The environment is being created and set up; `provisioning` lists the steps.
        Provisioning = "provisioning",
        /// The learner works; the terminal is open and the timer runs.
        Ready = "ready",
        /// A check run is in progress; extend, stop and the terminal still work.
        Checking = "checking",
        /// The last check run reached `passPoints`; the lesson is verified. The environment stays
        /// for at most [`PASSED_GRACE_MINUTES`] more (`expiresAt` is cut, never extended; the page
        /// says "Lab bajarildi — 10 daqiqadan so'ng yopiladi" with a stop button).
        Passed = "passed",
        /// The last check run did not reach `passPoints`; the learner may fix and check again.
        Failed = "failed",
        /// The time ran out; the environment is gone.
        Expired = "expired",
        /// Stopped by the learner, an administrator or the kill switch; the environment is gone.
        Stopped = "stopped",
        /// The environment could not be created; `errorCode` says why. Not the learner's fault.
        Error = "error",
    }
}

/// Minutes a session stays after it passed, at most: on the pass, `expiresAt` becomes the earlier of
/// itself and now plus this (D-127). A passed session cannot be extended.
pub const PASSED_GRACE_MINUTES: u32 = 10;

impl SessionState {
    /// The session holds or waits for an environment: it counts as the user's active lab.
    pub fn is_live(self) -> bool {
        !self.is_ended()
    }

    /// The session is over and its environment is gone (or never existed).
    pub fn is_ended(self) -> bool {
        matches!(self, Self::Expired | Self::Stopped | Self::Error)
    }

    /// A terminal can attach and the timer runs.
    pub fn is_usable(self) -> bool {
        matches!(
            self,
            Self::Ready | Self::Checking | Self::Passed | Self::Failed
        )
    }

    /// Whether `self → next` is a transition of the state machine.
    pub fn can_become(self, next: SessionState) -> bool {
        use SessionState::*;
        match (self, next) {
            (Queued, Provisioning) => true,
            (Provisioning, Ready) => true,
            (Ready | Failed, Checking) => true,
            // A check run that errors returns to the state before it.
            (Checking, Ready | Passed | Failed) => true,
            (Queued | Provisioning, Error) => true,
            (state, Stopped) => state.is_live(),
            (state, Expired) => state.is_usable(),
            _ => false,
        }
    }
}

platform::string_enum! {
    /// What a session is for.
    pub enum SessionPurpose {
        /// The lab of a lesson: a pass verifies the lesson.
        Lesson = "lesson",
        /// A free environment from `/play`: no checks.
        Playground = "playground",
        /// An administrator's test run of a template version: never counts.
        TestRun = "test_run",
        /// A catalogue lab started from `/play` without a lesson: the first pass of each lab
        /// earns its KUBE points (D-192).
        Catalogue = "catalogue",
        /// The instance of a CTF challenge, started by the ctf module (D-231): no lesson, no
        /// KUBE points here; the limits are a learner session's.
        Ctf = "ctf",
    }
}

platform::string_enum! {
    /// Why a session ended.
    pub enum EndReason {
        /// Its time ran out.
        Expired = "expired",
        /// The learner stopped it.
        Stopped = "stopped",
        /// An administrator stopped it.
        Admin = "admin",
        /// The kill switch stopped it (queued sessions only; running ones keep going).
        Paused = "paused",
        /// The environment failed.
        Error = "error",
    }
}

platform::string_enum! {
    /// A provisioning step, in this order. `k8s`: environment = the virtual cluster, network = the
    /// policies and quotas; `linux`: environment = the machine.
    pub enum ProvisioningStepKey {
        /// The environment itself.
        Environment = "environment",
        /// Network isolation and quotas.
        Network = "network",
        /// The template's `setup` with the seeded values.
        Setup = "setup",
        /// The terminal is reachable.
        Terminal = "terminal",
    }
}

platform::string_enum! {
    /// Progress of one provisioning step.
    pub enum StepState {
        /// Not started.
        Pending = "pending",
        /// Running.
        Active = "active",
        /// Finished.
        Done = "done",
        /// Failed; the session is in `error`.
        Failed = "failed",
    }
}

/// One provisioning step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProvisioningStep {
    /// Which step.
    pub key: ProvisioningStepKey,
    /// Its progress.
    pub state: StepState,
}

/// A check as the learner sees it: never its expected values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SessionCheck {
    /// Check id.
    pub id: String,
    /// Short name: the template's title for the check as written, else a name for its type in
    /// the request's language.
    pub title: String,
    /// Points.
    pub points: u32,
    /// For `answer` checks: the input's label. The browser shows an input and sends the value
    /// with the next check run.
    pub prompt: Option<String>,
    /// Result of the latest run; `pending` before the first.
    pub status: CheckStatus,
    /// Message of the latest run when it failed: the checker's in the request's language, a
    /// template's own `fail_message` as written.
    pub message: Option<String>,
}

/// A task with its checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SessionTask {
    /// Task id.
    pub id: String,
    /// What to do (Uzbek).
    pub text: String,
    /// Its checks.
    pub checks: Vec<SessionCheck>,
}

/// A lab session as its learner (and administrators) see it. Seeds, setup, expected values and the
/// driver's handle are never in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabSession {
    /// Id (UUIDv7).
    pub id: Uuid,
    /// Template id.
    pub template_id: String,
    /// Template version it runs.
    pub template_version: u32,
    /// Title (Uzbek).
    pub title: String,
    /// Description shown above the tasks (Uzbek).
    pub description: String,
    /// Environment kind.
    pub kind: EnvironmentKind,
    /// What it is for.
    pub purpose: SessionPurpose,
    /// The lab lesson it counts for (`purpose: lesson`).
    pub lesson_id: Option<Uuid>,
    /// Runs on the fake driver (no real environment: development, or a `linux` lab on a machine
    /// without virtualisation). The page says so; checks pass only as the fake is scripted.
    pub simulated: bool,
    /// State.
    pub state: SessionState,
    /// `queued`: 1-based place in the queue.
    pub queue_position: Option<u32>,
    /// `queued`: estimated minutes until it starts, when known.
    pub queue_eta_minutes: Option<u32>,
    /// `provisioning` (and `error` after it): the steps, in order.
    pub provisioning: Vec<ProvisioningStep>,
    /// When it was requested (RFC 3339).
    pub queued_at: String,
    /// When it became ready (RFC 3339).
    pub ready_at: Option<String>,
    /// When the environment will be removed unless extended (RFC 3339).
    pub expires_at: Option<String>,
    /// Minutes one extension adds.
    pub extend_minutes: u32,
    /// Extensions left.
    pub extends_left: u32,
    /// When it ended (RFC 3339).
    pub ended_at: Option<String>,
    /// Why it ended.
    pub end_reason: Option<EndReason>,
    /// `error`: a code for support (`LAB-…`), never internals.
    pub error_code: Option<String>,
    /// Points of the best check run.
    pub points: u32,
    /// Sum of all checks' points.
    pub max_points: u32,
    /// Points needed to pass.
    pub pass_points: u32,
    /// Whether a check run passed (`passed`, or ended after passing).
    pub passed: bool,
    /// Tasks with the status of their checks.
    pub tasks: Vec<SessionTask>,
    /// Hints (Uzbek).
    pub hints: Vec<String>,
    /// The latest check run.
    pub last_check: Option<CheckRun>,
    /// Language of the template's texts (`title`, `description`, tasks, check names, `hints`;
    /// D-213): the request's (`Accept-Language`) when the session's template version has a
    /// reviewed translation into it, else `uz`. Check results' messages stay as the checker wrote
    /// them.
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
}

/// Starts a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StartSession {
    /// Template id. Its published version starts.
    pub template_id: String,
    /// The lab lesson it is for. Required unless the template is a playground or a catalogue lab
    /// (then the session counts for the catalogue, D-191); the lesson must be a lab of a course
    /// the caller is enrolled in, and its `templateId` must be this one.
    pub lesson_id: Option<Uuid>,
}

/// A terminal ticket: open `url` (WebSocket) within 60 s; it works once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TerminalTicket {
    /// `wss://…/terminal/v1/sessions/{id}?ticket=…` (the ticket is inside).
    pub url: String,
    /// When the ticket stops working (RFC 3339).
    pub expires_at: String,
}

#[cfg(test)]
mod tests {
    use super::SessionState::{self, *};

    #[test]
    fn the_state_machine_of_the_brief() {
        let allowed = [
            (Queued, Provisioning),
            (Provisioning, Ready),
            (Ready, Checking),
            (Checking, Passed),
            (Checking, Failed),
            (Checking, Ready),
            (Failed, Checking),
            (Queued, Error),
            (Provisioning, Error),
        ];
        for (from, to) in allowed {
            assert!(from.can_become(to), "{from} → {to}");
        }
        for &state in SessionState::ALL {
            assert_eq!(
                state.can_become(Stopped),
                state.is_live(),
                "{state} → stopped"
            );
            assert_eq!(
                state.can_become(Expired),
                state.is_usable(),
                "{state} → expired"
            );
        }
        for ended in [Expired, Stopped, Error] {
            for &next in SessionState::ALL {
                assert!(!ended.can_become(next), "{ended} is final, not → {next}");
            }
        }
        assert!(!Passed.can_become(Checking), "a pass is final");
        assert!(!Ready.can_become(Passed), "only a check run passes");
        assert!(!Queued.can_become(Ready), "no skipping provisioning");
    }
}
