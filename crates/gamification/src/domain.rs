//! Points and achievement rules, streaks and leaderboard periods (no I/O).

use catalog::domain::LessonKind;
use time::{Date, OffsetDateTime};

/// Points for finishing a lesson of each kind.
pub fn lesson_points(kind: LessonKind) -> i32 {
    match kind {
        LessonKind::Video | LessonKind::Text | LessonKind::Visual => 10,
        LessonKind::Quiz => 20,
        LessonKind::Lab => 30,
    }
}

/// Bonus for finishing a whole course.
pub const COURSE_BONUS: i32 = 100;
/// Points for passing an exam the first time.
pub const EXAM_POINTS: i32 = 50;
/// Days in a row for the streak achievement.
pub const STREAK_DAYS: usize = 7;

platform::string_enum! {
    /// Leaderboard period.
    pub enum Period {
        /// Current ISO week (UTC).
        Week = "week",
        /// Current calendar month (UTC).
        Month = "month",
        /// All time.
        All = "all",
    }
}

impl Period {
    /// Redis key of the period that contains `now`.
    pub fn key(self, prefix: &str, now: OffsetDateTime) -> String {
        match self {
            Period::All => format!("{prefix}:lb:all"),
            Period::Month => format!(
                "{prefix}:lb:month:{:04}-{:02}",
                now.year(),
                u8::from(now.month())
            ),
            Period::Week => {
                let (year, week, _) = now.date().to_iso_week_date();
                format!("{prefix}:lb:week:{year:04}-W{week:02}")
            }
        }
    }

    /// First instant of the period that contains `now` (`None` for all time).
    pub fn start(self, now: OffsetDateTime) -> Option<OffsetDateTime> {
        let date = now.date();
        let first = match self {
            Period::All => return None,
            Period::Month => date.replace_day(1).ok()?,
            Period::Week => date.saturating_sub(time::Duration::days(i64::from(
                date.weekday().number_days_from_monday(),
            ))),
        };
        Some(first.midnight().assume_utc())
    }

    /// How long Redis keeps a period key after the last write.
    pub fn ttl_seconds(self) -> Option<i64> {
        match self {
            Period::All => None,
            Period::Week => Some(35 * 24 * 3600),
            Period::Month => Some(400 * 24 * 3600),
        }
    }
}

/// Length of the run of consecutive days that ends on `last` (`days` sorted ascending, unique).
pub fn streak_ending(days: &[Date], last: Date) -> usize {
    let mut count = 0;
    let mut expected = last;
    for day in days.iter().rev() {
        if *day > expected {
            continue;
        }
        if *day != expected {
            break;
        }
        count += 1;
        match expected.previous_day() {
            Some(prev) => expected = prev,
            None => break,
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::{date, datetime};

    #[test]
    fn points() {
        assert_eq!(lesson_points(LessonKind::Video), 10);
        assert_eq!(lesson_points(LessonKind::Lab), 30);
        assert_eq!(lesson_points(LessonKind::Quiz), 20);
    }

    #[test]
    fn period_keys_and_starts() {
        let now = datetime!(2026-12-15 10:00 UTC); // Tuesday, ISO week 51
        assert_eq!(Period::All.key("ks", now), "ks:lb:all");
        assert_eq!(Period::Month.key("ks", now), "ks:lb:month:2026-12");
        assert_eq!(Period::Week.key("ks", now), "ks:lb:week:2026-W51");
        assert_eq!(
            Period::Week.start(now),
            Some(datetime!(2026-12-14 0:00 UTC))
        );
        assert_eq!(
            Period::Month.start(now),
            Some(datetime!(2026-12-01 0:00 UTC))
        );
        assert_eq!(Period::All.start(now), None);
        // ISO week of 1 January 2027 belongs to 2026.
        assert_eq!(
            Period::Week.key("ks", datetime!(2027-01-01 0:00 UTC)),
            "ks:lb:week:2026-W53"
        );
    }

    #[test]
    fn streaks() {
        let days = [
            date!(2026 - 12 - 01),
            date!(2026 - 12 - 03),
            date!(2026 - 12 - 04),
            date!(2026 - 12 - 05),
            date!(2026 - 12 - 07),
        ];
        assert_eq!(streak_ending(&days, date!(2026 - 12 - 05)), 3);
        assert_eq!(streak_ending(&days, date!(2026 - 12 - 07)), 1);
        assert_eq!(streak_ending(&days, date!(2026 - 12 - 06)), 0);
        assert_eq!(streak_ending(&[], date!(2026 - 12 - 06)), 0);
        let week: Vec<Date> = (1..=7)
            .map(|d| Date::from_calendar_date(2026, time::Month::May, d).unwrap())
            .collect();
        assert_eq!(streak_ending(&week, date!(2026 - 05 - 07)), STREAK_DAYS);
    }
}
