//! Machine-readable codes of the labs module (D-165), for clients that show a message per reason.
//!
//! - [`LabProblemCode`]: the problem `code` of a refused lab request (`lab-queue-full`, …). It
//!   refines the status's generic code (`unavailable`, `conflict`, …), so the problem's `type`
//!   ends in it too; the status, title and detail stay the generic ones.
//! - [`LabErrorCode`]: the session's `errorCode` when its environment could not be made
//!   (`LAB-RUNTIME`, …), and the code a driver's failure carries. It is a support code, not a
//!   refusal: the request was accepted and the platform failed.
//!
//! Both are in the API document, so the browser's types list every value.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Why a lab request was refused: the problem's `code` (and the last segment of its `type`).
/// Codes that are not lab-specific keep their generic name: `email-unverified` (403),
/// `plan-required` (402), `not-found` (404), `validation` (422).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum LabProblemCode {
    /// 409: the caller already has a live session (start).
    LabActiveExists,
    /// 429: the caller's lab minutes for today are used up (start, extend).
    LabDailyLimit,
    /// 503: the queue of waiting sessions is full (start).
    LabQueueFull,
    /// 503: an administrator paused new sessions (start).
    LabPaused,
    /// 404: the template exists but has no published version (start).
    LabTemplateUnpublished,
    /// 422: the template belongs to a lesson and no `lessonId` was given (start).
    LabLessonRequired,
    /// 422: the lesson's lab is another template, or the template is a playground (start).
    LabLessonMismatch,
    /// 409: the session passed; it cannot be extended or checked again.
    LabPassed,
    /// 409: no extensions are left (extend).
    LabNoExtensions,
    /// 409: the session is not usable: not ready yet, or ended (extend, checks, terminal).
    LabNotUsable,
    /// 409: a playground has no checks.
    LabNoChecks,
    /// 409: a check run is already going on.
    LabCheckRunning,
    /// 429: too many check runs this minute.
    LabCheckRateLimit,
    /// 429: too many terminal tickets this minute.
    LabTerminalRateLimit,
    /// 409: a template with this id exists (admin, create).
    LabTemplateExists,
    /// 409: the template version cannot move to that status (admin).
    LabTemplateTransition,
}

impl LabProblemCode {
    /// Every code, in declaration order.
    pub const ALL: [Self; 16] = [
        Self::LabActiveExists,
        Self::LabDailyLimit,
        Self::LabQueueFull,
        Self::LabPaused,
        Self::LabTemplateUnpublished,
        Self::LabLessonRequired,
        Self::LabLessonMismatch,
        Self::LabPassed,
        Self::LabNoExtensions,
        Self::LabNotUsable,
        Self::LabNoChecks,
        Self::LabCheckRunning,
        Self::LabCheckRateLimit,
        Self::LabTerminalRateLimit,
        Self::LabTemplateExists,
        Self::LabTemplateTransition,
    ];

    /// The code as sent (kebab-case).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LabActiveExists => "lab-active-exists",
            Self::LabDailyLimit => "lab-daily-limit",
            Self::LabQueueFull => "lab-queue-full",
            Self::LabPaused => "lab-paused",
            Self::LabTemplateUnpublished => "lab-template-unpublished",
            Self::LabLessonRequired => "lab-lesson-required",
            Self::LabLessonMismatch => "lab-lesson-mismatch",
            Self::LabPassed => "lab-passed",
            Self::LabNoExtensions => "lab-no-extensions",
            Self::LabNotUsable => "lab-not-usable",
            Self::LabNoChecks => "lab-no-checks",
            Self::LabCheckRunning => "lab-check-running",
            Self::LabCheckRateLimit => "lab-check-rate-limit",
            Self::LabTerminalRateLimit => "lab-terminal-rate-limit",
            Self::LabTemplateExists => "lab-template-exists",
            Self::LabTemplateTransition => "lab-template-transition",
        }
    }

    /// `error` answered with this code in place of its generic one.
    pub fn on(self, error: platform::error::ApiError) -> platform::error::ApiError {
        error.with_code(self.as_str())
    }
}

/// Why a session's environment could not be made (`errorCode`, state `error`), or why a driver
/// call failed. A support code: never the learner's fault, never internals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "SCREAMING-KEBAB-CASE")]
pub enum LabErrorCode {
    /// The lab runtime (the cluster or its pool) is not working.
    LabRuntime,
    /// The driver could not create the environment.
    LabProvision,
    /// The environment was not ready in time.
    LabTimeout,
    /// The environment disappeared while it was being made.
    LabGone,
    /// The template's setup steps failed.
    LabSetup,
    /// The setup's seed (a random value for the template) could not be made.
    LabSeed,
    /// The template version could not be read.
    LabTemplate,
    /// No driver serves the session's kind.
    LabDriver,
    /// The environment's status could not be read.
    LabStatus,
    /// The environment's handle could not be stored or read.
    LabHandle,
    /// The session's state could not be read.
    LabState,
    /// The database failed.
    LabDb,
    /// A command in the environment failed to run (driver; setup reports `LAB-SETUP`).
    LabExec,
    /// The terminal could not be attached (driver; the gateway closes the socket).
    LabTerminal,
}

impl LabErrorCode {
    /// Every code, in declaration order.
    pub const ALL: [Self; 14] = [
        Self::LabRuntime,
        Self::LabProvision,
        Self::LabTimeout,
        Self::LabGone,
        Self::LabSetup,
        Self::LabSeed,
        Self::LabTemplate,
        Self::LabDriver,
        Self::LabStatus,
        Self::LabHandle,
        Self::LabState,
        Self::LabDb,
        Self::LabExec,
        Self::LabTerminal,
    ];

    /// The code as stored and sent (`LAB-RUNTIME`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LabRuntime => "LAB-RUNTIME",
            Self::LabProvision => "LAB-PROVISION",
            Self::LabTimeout => "LAB-TIMEOUT",
            Self::LabGone => "LAB-GONE",
            Self::LabSetup => "LAB-SETUP",
            Self::LabSeed => "LAB-SEED",
            Self::LabTemplate => "LAB-TEMPLATE",
            Self::LabDriver => "LAB-DRIVER",
            Self::LabStatus => "LAB-STATUS",
            Self::LabHandle => "LAB-HANDLE",
            Self::LabState => "LAB-STATE",
            Self::LabDb => "LAB-DB",
            Self::LabExec => "LAB-EXEC",
            Self::LabTerminal => "LAB-TERMINAL",
        }
    }
}

impl std::fmt::Display for LabErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problem_codes_are_sent_as_named() {
        for code in LabProblemCode::ALL {
            let json = serde_json::to_value(code).unwrap();
            assert_eq!(json, code.as_str(), "{code:?}");
            assert_eq!(
                serde_json::from_value::<LabProblemCode>(json).unwrap(),
                code
            );
            assert!(code.as_str().starts_with("lab-"));
        }
    }

    #[test]
    fn error_codes_are_sent_as_named_and_fit_the_column() {
        for code in LabErrorCode::ALL {
            let json = serde_json::to_value(code).unwrap();
            assert_eq!(json, code.as_str(), "{code:?}");
            assert_eq!(serde_json::from_value::<LabErrorCode>(json).unwrap(), code);
            // labs.sessions.error_code is at most 40 characters.
            assert!(code.as_str().len() <= 40);
        }
    }

    #[test]
    fn a_refusal_keeps_its_status_and_gets_the_code() {
        let error = LabProblemCode::LabQueueFull.on(platform::error::ApiError::Unavailable(
            "the lab queue is full".into(),
        ));
        assert_eq!(error.status(), axum::http::StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(error.code(), "lab-queue-full");
    }
}
