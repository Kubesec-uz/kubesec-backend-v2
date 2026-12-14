//! Learning rules that need no I/O: progress, state transitions, activity levels.

use time::Date;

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

/// Result of applying a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Applied {
    /// The new progress.
    pub progress: Progress,
    /// True when this report completed the lesson for the first time.
    pub newly_completed: bool,
    /// True when the lesson had no progress before.
    pub newly_started: bool,
}

/// Applies a report: `completed` is final (a later `started` does not undo it), watched time
/// only grows, the position follows the client. Values are clamped to `0..=MAX_SECONDS`.
pub fn apply(current: Option<Progress>, report: ProgressReport) -> Applied {
    let clamp = |v: i32| v.clamp(0, MAX_SECONDS);
    let before = current.unwrap_or(Progress {
        status: ProgressStatus::Started,
        seconds_watched: 0,
        position_seconds: 0,
    });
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
    };
    Applied {
        progress,
        newly_completed: status == ProgressStatus::Completed
            && current.is_none_or(|c| c.status != ProgressStatus::Completed),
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

/// Heatmap shade for a day with `count` learning actions: 0, 1–2, 3–5, 6+.
pub fn activity_level(count: i32) -> u8 {
    match count {
        i32::MIN..=0 => 0,
        1..=2 => 1,
        3..=5 => 2,
        _ => 3,
    }
}

/// Longest activity range in days.
pub const ACTIVITY_MAX_DAYS: i64 = 366;

/// Checks an activity range: `from <= to` and at most [`ACTIVITY_MAX_DAYS`] days.
pub fn check_range(from: Date, to: Date) -> Result<(), &'static str> {
    if from > to {
        return Err("from must not be after to");
    }
    if (to - from).whole_days() >= ACTIVITY_MAX_DAYS {
        return Err("the range may cover at most 366 days");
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

    #[test]
    fn first_start_then_complete_once() {
        let a = apply(None, report(ProgressStatus::Started, Some(10), Some(10)));
        assert!(a.newly_started && !a.newly_completed);
        assert_eq!(a.progress.status, ProgressStatus::Started);

        let b = apply(
            Some(a.progress),
            report(ProgressStatus::Completed, Some(50), None),
        );
        assert!(!b.newly_started && b.newly_completed);
        assert_eq!(b.progress.seconds_watched, 50);
        assert_eq!(
            b.progress.position_seconds, 10,
            "position kept when not reported"
        );

        let c = apply(
            Some(b.progress),
            report(ProgressStatus::Completed, Some(60), Some(0)),
        );
        assert!(!c.newly_completed, "completing twice is not new");
        let d = apply(
            Some(c.progress),
            report(ProgressStatus::Started, Some(5), Some(30)),
        );
        assert_eq!(
            d.progress.status,
            ProgressStatus::Completed,
            "completed is final"
        );
        assert_eq!(
            d.progress.seconds_watched, 60,
            "watched time never decreases"
        );
        assert_eq!(d.progress.position_seconds, 30);
    }

    #[test]
    fn completing_directly_counts_as_start_and_completion() {
        let a = apply(None, report(ProgressStatus::Completed, None, None));
        assert!(a.newly_started && a.newly_completed);
    }

    #[test]
    fn values_are_clamped() {
        let a = apply(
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
            [0, 1, 2, 3, 5, 6, 100].map(activity_level),
            [0, 1, 1, 2, 2, 3, 3]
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
