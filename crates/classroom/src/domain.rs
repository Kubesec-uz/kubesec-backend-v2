//! Vocabulary of the classroom module.

platform::string_enum! {
    /// A member's role in a class. The owner is a teacher member too.
    pub enum MemberRole {
        /// Teaches: the owner or a co-teacher.
        Teacher = "teacher",
        /// Learns.
        Student = "student",
    }
}

platform::string_enum! {
    /// What an assignment points at.
    pub enum TargetKind {
        /// A whole course: done when every lesson of it is completed.
        Course = "course",
        /// One lesson of a course.
        Lesson = "lesson",
        /// A quiz lesson of a course: done when the student passed the quiz.
        Quiz = "quiz",
        /// A lab from the catalogue: done when a session of the student passed after the
        /// assignment was given.
        Lab = "lab",
    }
}

platform::string_enum! {
    /// Where one student is with one assignment.
    pub enum AssignmentStatus {
        /// Completed on time, or there is no deadline.
        Done = "done",
        /// Completed after the deadline, and late work is allowed.
        Late = "late",
        /// Not completed; the deadline (if any) has not passed.
        Pending = "pending",
        /// Not completed by the deadline (or completed late when late work is not allowed).
        Overdue = "overdue",
    }
}

platform::string_enum! {
    /// What an item of the class feed is.
    pub enum FeedKind {
        /// A teacher's announcement.
        Announcement = "announcement",
        /// A system post about a new assignment.
        Assignment = "assignment",
    }
}

/// Characters of a join code: no 0/O/1/I/L.
pub const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
/// Length of a join code.
pub const CODE_LEN: usize = 8;

/// A fresh random join code.
pub fn generate_code() -> String {
    (0..CODE_LEN)
        .map(|_| char::from(CODE_ALPHABET[rand::random_range(0..CODE_ALPHABET.len())]))
        .collect()
}

/// A typed code as it is stored: upper case, spaces and dashes removed.
pub fn normalize_code(input: &str) -> String {
    input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(char::to_uppercase)
        .collect()
}

/// Whether a normalized code can be a join code at all (the alphabet and the length).
pub fn is_code_shaped(code: &str) -> bool {
    code.len() == CODE_LEN && code.bytes().all(|b| CODE_ALPHABET.contains(&b))
}

/// Where a student is with an assignment. `completed_at` is the time of the verified completion
/// (of the last lesson, for a course).
pub fn assignment_status(
    completed_at: Option<time::OffsetDateTime>,
    due_at: Option<time::OffsetDateTime>,
    allow_late: bool,
    now: time::OffsetDateTime,
) -> AssignmentStatus {
    match (completed_at, due_at) {
        (Some(_), None) => AssignmentStatus::Done,
        (Some(done), Some(due)) if done <= due => AssignmentStatus::Done,
        (Some(_), Some(_)) if allow_late => AssignmentStatus::Late,
        (Some(_), Some(_)) => AssignmentStatus::Overdue,
        (None, Some(due)) if due < now => AssignmentStatus::Overdue,
        (None, _) => AssignmentStatus::Pending,
    }
}

impl TargetKind {
    /// Whether the target is one lesson of a course (`lesson` or `quiz`).
    pub fn is_lesson(self) -> bool {
        matches!(self, TargetKind::Lesson | TargetKind::Quiz)
    }
}

/// Whole days from `since` to `now`; 0 when `since` is in the future.
pub fn days_between(since: time::OffsetDateTime, now: time::OffsetDateTime) -> i64 {
    (now - since).whole_days().max(0)
}

impl AssignmentStatus {
    /// Completed (`done` or `late`).
    pub fn is_completed(self) -> bool {
        matches!(self, AssignmentStatus::Done | AssignmentStatus::Late)
    }
}

/// Share of `part` in `whole` as a whole percent, rounded; 0 when `whole` is 0.
pub fn percent(part: usize, whole: usize) -> i32 {
    if whole == 0 {
        return 0;
    }
    i32::try_from((part * 200 + whole) / (whole * 2)).unwrap_or(100)
}

/// One CSV field (RFC 4180): quoted when it holds a comma, quote or line break. A text that
/// starts like a spreadsheet formula gets a leading apostrophe.
pub fn csv_field(value: &str) -> String {
    let guarded = match value.chars().next() {
        Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{value}"),
        _ => value.to_owned(),
    };
    if guarded.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

#[cfg(test)]
mod tests {
    use time::{Duration, OffsetDateTime};

    use super::*;

    #[test]
    fn codes_are_normalized_and_shaped() {
        assert_eq!(normalize_code(" ab cd-ef\tgh "), "ABCDEFGH");
        assert!(is_code_shaped("ABCDEFGH"));
        assert!(!is_code_shaped("ABCDEFG0"));
        assert!(!is_code_shaped("ABCDEFG"));
        for _ in 0..50 {
            assert!(is_code_shaped(&generate_code()));
        }
    }

    #[test]
    fn statuses() {
        let now = OffsetDateTime::now_utc();
        let h = Duration::hours(1);
        use AssignmentStatus::*;
        assert_eq!(assignment_status(Some(now), None, false, now), Done);
        assert_eq!(assignment_status(Some(now), Some(now + h), true, now), Done);
        assert_eq!(assignment_status(Some(now), Some(now - h), true, now), Late);
        assert_eq!(
            assignment_status(Some(now), Some(now - h), false, now),
            Overdue
        );
        assert_eq!(assignment_status(None, Some(now + h), true, now), Pending);
        assert_eq!(assignment_status(None, None, true, now), Pending);
        assert_eq!(assignment_status(None, Some(now - h), true, now), Overdue);
    }

    #[test]
    fn idle_days_are_whole_days() {
        let now = OffsetDateTime::now_utc();
        assert_eq!(days_between(now - Duration::hours(47), now), 1);
        assert_eq!(days_between(now - Duration::days(7), now), 7);
        assert_eq!(days_between(now + Duration::hours(1), now), 0);
    }

    #[test]
    fn percent_rounds() {
        assert_eq!(percent(0, 0), 0);
        assert_eq!(percent(1, 3), 33);
        assert_eq!(percent(2, 3), 67);
        assert_eq!(percent(3, 3), 100);
    }

    #[test]
    fn csv_quotes_and_guards() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field("=1+1"), "'=1+1");
        assert_eq!(csv_field("l1\nl2"), "\"l1\nl2\"");
    }
}
