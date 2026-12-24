//! Learning rules that need no I/O: progress, state transitions, activity levels.

use catalog::domain::LessonKind;
use time::Date;

platform::string_enum! {
    /// Who confirmed a completion.
    pub enum Verifier {
        /// The learner's own report (video and text lessons only).
        Client = "client",
        /// The server graded the quiz.
        Quiz = "quiz",
        /// The lab checker (later phases).
        Lab = "lab",
        /// An admin, for one lesson.
        Override = "override",
    }
}

/// Whether the learner's own report is enough to count a lesson of this kind. Labs and quizzes
/// have a result that can be checked, so a report alone never counts for them. A visual lesson
/// is read like a text lesson: the client reports it on the last step (D-253).
pub fn report_is_proof(kind: LessonKind) -> bool {
    match kind {
        LessonKind::Video | LessonKind::Text | LessonKind::Visual => true,
        LessonKind::Lab | LessonKind::Quiz => false,
    }
}

platform::string_enum! {
    /// Progress of one lesson.
    pub enum ProgressStatus {
        /// Opened.
        Started = "started",
        /// Finished.
        Completed = "completed",
    }
}

/// Longest time a single progress update may report (sanity cap, seconds).
pub const MAX_SECONDS: i32 = 24 * 60 * 60;

/// Stored progress of a lesson.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// Status.
    pub status: ProgressStatus,
    /// Seconds of video watched (never decreases).
    pub seconds_watched: i32,
    /// Last player position.
    pub position_seconds: i32,
    /// The completion is confirmed and counts. Only a completed lesson can be verified.
    pub verified: bool,
}

/// A progress report from the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgressReport {
    /// Reported status.
    pub status: ProgressStatus,
    /// Seconds watched so far, if reported.
    pub seconds_watched: Option<i32>,
    /// Player position, if reported.
    pub position_seconds: Option<i32>,
}

/// Result of applying a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Applied {
    /// The new progress.
    pub progress: Progress,
    /// True when this change made the completion count (at most once per learner and lesson).
    pub newly_verified: bool,
    /// True when the lesson had no progress before.
    pub newly_started: bool,
}

const UNTOUCHED: Progress = Progress {
    status: ProgressStatus::Started,
    seconds_watched: 0,
    position_seconds: 0,
    verified: false,
};

/// Applies a learner's report: `completed` is final (a later `started` does not undo it), watched
/// time only grows, the position follows the client. Values are clamped to `0..=MAX_SECONDS`.
/// The completion counts only for kinds where [`report_is_proof`]; a verified completion stays
/// verified.
pub fn apply_report(
    kind: LessonKind,
    current: Option<Progress>,
    report: ProgressReport,
) -> Applied {
    let clamp = |v: i32| v.clamp(0, MAX_SECONDS);
    let before = current.unwrap_or(UNTOUCHED);
    let status = if before.status == ProgressStatus::Completed {
        ProgressStatus::Completed
    } else {
        report.status
    };
    let progress = Progress {
        status,
        seconds_watched: before
            .seconds_watched
            .max(report.seconds_watched.map_or(0, clamp)),
        position_seconds: report
            .position_seconds
            .map_or(before.position_seconds, clamp),
        verified: before.verified || (status == ProgressStatus::Completed && report_is_proof(kind)),
    };
    Applied {
        progress,
        newly_verified: progress.verified && !before.verified,
        newly_started: current.is_none(),
    }
}

/// Applies a confirmation by the server: the lesson is completed and counts.
pub fn apply_verification(current: Option<Progress>) -> Applied {
    let before = current.unwrap_or(UNTOUCHED);
    Applied {
        progress: Progress {
            status: ProgressStatus::Completed,
            verified: true,
            ..before
        },
        newly_verified: !before.verified,
        newly_started: current.is_none(),
    }
}

/// Whole-number percentage `done / total` (0 when there is nothing to do).
pub fn percent(done: usize, total: usize) -> u8 {
    if total == 0 {
        return 0;
    }
    let pct = (done.min(total) * 100) / total;
    u8::try_from(pct).unwrap_or(100)
}

/// Heatmap level for a day with `count` learning actions: 0 for none, then 1–2, 3–5, 6–9 and 10+
/// (levels 1–4; five colours on the boards, D-112).
pub fn activity_level(count: i32) -> u8 {
    match count {
        i32::MIN..=0 => 0,
        1..=2 => 1,
        3..=5 => 2,
        6..=9 => 3,
        _ => 4,
    }
}

/// Longest activity range in days.
pub const ACTIVITY_MAX_DAYS: i64 = 366;

/// What is wrong with an activity range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadRange {
    /// `from` comes after `to`.
    Reversed,
    /// The range covers more than [`ACTIVITY_MAX_DAYS`] days.
    TooLong,
}

/// Checks an activity range: `from <= to` and at most [`ACTIVITY_MAX_DAYS`] days.
pub fn check_range(from: Date, to: Date) -> Result<(), BadRange> {
    if from > to {
        return Err(BadRange::Reversed);
    }
    if (to - from).whole_days() >= ACTIVITY_MAX_DAYS {
        return Err(BadRange::TooLong);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    fn report(status: ProgressStatus, watched: Option<i32>, pos: Option<i32>) -> ProgressReport {
        ProgressReport {
            status,
            seconds_watched: watched,
            position_seconds: pos,
        }
    }

    fn video(current: Option<Progress>, r: ProgressReport) -> Applied {
        apply_report(LessonKind::Video, current, r)
    }

    #[test]
    fn first_start_then_complete_once() {
        let a = video(None, report(ProgressStatus::Started, Some(10), Some(10)));
        assert!(a.newly_started && !a.newly_verified);
        assert_eq!(a.progress.status, ProgressStatus::Started);

        let b = video(
            Some(a.progress),
            report(ProgressStatus::Completed, Some(50), None),
        );
        assert!(!b.newly_started && b.newly_verified);
        assert_eq!(b.progress.seconds_watched, 50);
        assert_eq!(
            b.progress.position_seconds, 10,
            "position kept when not reported"
        );

        let c = video(
            Some(b.progress),
            report(ProgressStatus::Completed, Some(60), Some(0)),
        );
        assert!(!c.newly_verified, "completing twice is not new");
        let d = video(
            Some(c.progress),
            report(ProgressStatus::Started, Some(5), Some(30)),
        );
        assert_eq!(
            d.progress.status,
            ProgressStatus::Completed,
            "completed is final"
        );
        assert!(d.progress.verified, "verified is final");
        assert_eq!(
            d.progress.seconds_watched, 60,
            "watched time never decreases"
        );
        assert_eq!(d.progress.position_seconds, 30);
    }

    #[test]
    fn completing_directly_counts_as_start_and_completion() {
        let a = video(None, report(ProgressStatus::Completed, None, None));
        assert!(a.newly_started && a.newly_verified);
        for kind in [LessonKind::Text, LessonKind::Visual] {
            let t = apply_report(kind, None, report(ProgressStatus::Completed, None, None));
            assert!(t.progress.verified, "{kind}");
        }
    }

    #[test]
    fn reports_never_verify_labs_and_quizzes() {
        for kind in [LessonKind::Lab, LessonKind::Quiz] {
            let a = apply_report(
                kind,
                None,
                report(ProgressStatus::Completed, Some(MAX_SECONDS), None),
            );
            assert_eq!(a.progress.status, ProgressStatus::Completed, "stored");
            assert!(!a.progress.verified && !a.newly_verified, "does not count");
            let again = apply_report(
                kind,
                Some(a.progress),
                report(ProgressStatus::Completed, None, None),
            );
            assert!(!again.progress.verified && !again.newly_verified);
        }
    }

    #[test]
    fn server_verification_counts_once() {
        let fresh = apply_verification(None);
        assert!(fresh.newly_started && fresh.newly_verified && fresh.progress.verified);
        assert_eq!(fresh.progress.status, ProgressStatus::Completed);

        let reported = apply_report(
            LessonKind::Quiz,
            None,
            report(ProgressStatus::Completed, Some(7), Some(3)),
        );
        let verified = apply_verification(Some(reported.progress));
        assert!(!verified.newly_started && verified.newly_verified);
        assert_eq!(verified.progress.seconds_watched, 7, "kept");
        assert!(!apply_verification(Some(verified.progress)).newly_verified);

        let later = apply_report(
            LessonKind::Quiz,
            Some(verified.progress),
            report(ProgressStatus::Started, None, None),
        );
        assert!(later.progress.verified, "a report cannot undo it");
    }

    #[test]
    fn values_are_clamped() {
        let a = video(
            None,
            report(ProgressStatus::Started, Some(-5), Some(MAX_SECONDS + 1)),
        );
        assert_eq!(a.progress.seconds_watched, 0);
        assert_eq!(a.progress.position_seconds, MAX_SECONDS);
    }

    #[test]
    fn percentages() {
        assert_eq!(percent(0, 0), 0);
        assert_eq!(percent(1, 3), 33);
        assert_eq!(percent(3, 3), 100);
        assert_eq!(percent(5, 3), 100);
    }

    #[test]
    fn activity_levels() {
        assert_eq!(
            [-1, 0, 1, 2, 3, 5, 6, 9, 10, 100].map(activity_level),
            [0, 0, 1, 1, 2, 2, 3, 3, 4, 4]
        );
    }

    #[test]
    fn ranges() {
        assert!(check_range(date!(2026 - 01 - 01), date!(2026 - 01 - 01)).is_ok());
        assert!(check_range(date!(2026 - 01 - 01), date!(2026 - 12 - 31)).is_ok());
        assert!(check_range(date!(2024 - 01 - 01), date!(2025 - 01 - 01)).is_err());
        assert!(check_range(date!(2026 - 02 - 01), date!(2026 - 01 - 01)).is_err());
    }
}
