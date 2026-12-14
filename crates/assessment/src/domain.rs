//! Exam rules that need no I/O: grading, attempt limits, deadlines.

use time::OffsetDateTime;

platform::string_enum! {
    /// Editorial status of an exam.
    pub enum ExamStatus {
        /// Being written.
        Draft = "draft",
        /// Learners can take it.
        Published = "published",
    }
}

/// Outcome of grading an attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grade {
    /// Correct answers.
    pub correct: i32,
    /// Questions in the exam.
    pub total: i32,
    /// Score in percent, rounded down.
    pub score_percent: i32,
    /// `score_percent >= pass_mark`.
    pub passed: bool,
}

/// Grades `correct` of `total` against a pass mark in percent. An exam without questions is never
/// passed.
pub fn grade(correct: i32, total: i32, pass_mark: i32) -> Grade {
    let correct = correct.clamp(0, total.max(0));
    let score_percent = if total > 0 {
        i32::try_from(i64::from(correct) * 100 / i64::from(total)).unwrap_or(0)
    } else {
        0
    };
    Grade {
        correct,
        total: total.max(0),
        score_percent,
        passed: total > 0 && score_percent >= pass_mark,
    }
}

/// Whether another attempt may start: `None` allowed means unlimited.
pub fn may_start(attempts_used: i64, attempts_allowed: Option<i32>) -> bool {
    attempts_allowed.is_none_or(|allowed| attempts_used < i64::from(allowed))
}

/// Whether answers are still accepted at `now`.
pub fn is_open(
    submitted_at: Option<OffsetDateTime>,
    deadline_at: OffsetDateTime,
    now: OffsetDateTime,
) -> bool {
    submitted_at.is_none() && now < deadline_at
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Duration;

    #[test]
    fn grading() {
        assert_eq!(
            grade(7, 10, 70),
            Grade {
                correct: 7,
                total: 10,
                score_percent: 70,
                passed: true
            }
        );
        assert!(!grade(6, 10, 70).passed);
        // Rounded down: 2/3 = 66 %.
        assert_eq!(grade(2, 3, 67).score_percent, 66);
        assert!(!grade(2, 3, 67).passed);
        assert!(!grade(0, 0, 1).passed, "no questions, no pass");
        assert_eq!(grade(12, 10, 50).correct, 10, "clamped");
        assert!(grade(10, 10, 100).passed);
    }

    #[test]
    fn attempt_limits() {
        assert!(may_start(0, Some(1)));
        assert!(!may_start(1, Some(1)));
        assert!(may_start(2, Some(3)));
        assert!(may_start(1_000, None));
    }

    #[test]
    fn open_window() {
        let now = OffsetDateTime::now_utc();
        assert!(is_open(None, now + Duration::seconds(1), now));
        assert!(!is_open(None, now, now), "deadline is exclusive");
        assert!(!is_open(Some(now), now + Duration::hours(1), now));
    }
}
