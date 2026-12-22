//! Exam rules that need no I/O: grading, attempt limits, deadlines.

use std::collections::HashMap;

use time::OffsetDateTime;
use uuid::Uuid;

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

/// Quiz submissions of one learner per quiz and hour; more are refused (429), which slows down
/// guessing the key from the per-question result.
pub const QUIZ_ATTEMPTS_PER_HOUR: i64 = 10;

/// A question with its options and which of them is right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyedQuestion {
    /// Question id.
    pub id: Uuid,
    /// `(option id, is correct)`.
    pub options: Vec<(Uuid, bool)>,
}

/// Why a set of answers is refused. Questions go by their number in the quiz (from 1), as the
/// learner sees them: ids mean nothing to a reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidAnswers {
    /// The question with this number is answered twice.
    Duplicate(usize),
    /// An answer names a question that is not in the quiz.
    UnknownQuestion,
    /// The answer to the question with this number is not one of its options.
    UnknownOption(usize),
}

/// Checks answers (`(question, option)`) against the key. Returns, per question in order, whether
/// it was answered correctly; an unanswered question is wrong. Answers that do not fit the quiz
/// are refused as a whole.
pub fn check_answers(
    questions: &[KeyedQuestion],
    answers: &[(Uuid, Uuid)],
) -> Result<Vec<(Uuid, bool)>, InvalidAnswers> {
    let key: HashMap<Uuid, (usize, &KeyedQuestion)> = questions
        .iter()
        .enumerate()
        .map(|(i, q)| (q.id, (i + 1, q)))
        .collect();
    let mut right: HashMap<Uuid, bool> = HashMap::new();
    for &(question, option) in answers {
        let Some(&(number, keyed)) = key.get(&question) else {
            return Err(InvalidAnswers::UnknownQuestion);
        };
        let Some(&(_, is_correct)) = keyed.options.iter().find(|(id, _)| *id == option) else {
            return Err(InvalidAnswers::UnknownOption(number));
        };
        if right.insert(question, is_correct).is_some() {
            return Err(InvalidAnswers::Duplicate(number));
        }
    }
    Ok(questions
        .iter()
        .map(|q| (q.id, right.get(&q.id).copied().unwrap_or(false)))
        .collect())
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

    fn quiz() -> Vec<KeyedQuestion> {
        (0..3)
            .map(|_| KeyedQuestion {
                id: Uuid::now_v7(),
                options: vec![(Uuid::now_v7(), false), (Uuid::now_v7(), true)],
            })
            .collect()
    }

    #[test]
    fn answers_are_checked_against_the_key() {
        let q = quiz();
        let (right, wrong) = (|i: usize| q[i].options[1].0, |i: usize| q[i].options[0].0);
        assert_eq!(
            check_answers(&q, &[(q[2].id, right(2)), (q[0].id, wrong(0))]),
            Ok(vec![(q[0].id, false), (q[1].id, false), (q[2].id, true)]),
            "unanswered is wrong; the order is the quiz's"
        );
        assert_eq!(check_answers(&[], &[]), Ok(vec![]));
    }

    #[test]
    fn answers_that_do_not_fit_are_refused() {
        let q = quiz();
        let first = (q[0].id, q[0].options[1].0);
        assert_eq!(
            check_answers(&q, &[first, first]),
            Err(InvalidAnswers::Duplicate(1))
        );
        let stranger = Uuid::now_v7();
        assert_eq!(
            check_answers(&q, &[(stranger, first.1)]),
            Err(InvalidAnswers::UnknownQuestion)
        );
        let other = q[1].options[1].0;
        assert_eq!(
            check_answers(&q, &[(q[0].id, other)]),
            Err(InvalidAnswers::UnknownOption(1)),
            "a right option of another question"
        );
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
