//! What other modules may use (events, queries) and the ports this module needs.

use platform::outbox::DomainEvent;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// `exam.submitted`: an attempt was graded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExamSubmitted {
    /// Learner.
    pub user_id: Uuid,
    /// Exam.
    pub exam_id: Uuid,
    /// Course of the exam.
    pub course_id: Uuid,
    /// Attempt.
    pub attempt_id: Uuid,
    /// Score in percent.
    pub score_percent: i32,
    /// Whether the attempt passed.
    pub passed: bool,
}

impl DomainEvent for ExamSubmitted {
    const TYPE: &'static str = "exam.submitted";
    fn aggregate(&self) -> String {
        format!("attempt:{}", self.attempt_id)
    }
}

/// `exam.passed`: the learner passed the exam for the first time (emitted once per user and
/// exam).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExamPassed {
    /// Learner.
    pub user_id: Uuid,
    /// Exam.
    pub exam_id: Uuid,
    /// Course of the exam.
    pub course_id: Uuid,
    /// Attempt that passed.
    pub attempt_id: Uuid,
    /// Score in percent.
    pub score_percent: i32,
}

impl DomainEvent for ExamPassed {
    const TYPE: &'static str = "exam.passed";
    fn aggregate(&self) -> String {
        format!("attempt:{}", self.attempt_id)
    }
}

/// What a course's exam means for its certificate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExamRequirement {
    /// The course has no published exam.
    None,
    /// The user passed it.
    Passed,
    /// The user has not passed it yet.
    NotPassed,
}

/// Assessment reads for other modules.
#[async_trait::async_trait]
pub trait AssessmentQueries: Send + Sync + 'static {
    /// The exam requirement of a course for a user.
    async fn requirement(&self, user: Uuid, course: Uuid) -> anyhow::Result<ExamRequirement>;
}

/// Port: points granted for an event (implemented by gamification).
#[async_trait::async_trait]
pub trait PointsLookup: Send + Sync + 'static {
    /// Points granted for the event, `None` while not processed yet.
    async fn awarded_for(&self, event_id: Uuid) -> anyhow::Result<Option<i64>>;
}

/// An exam as the admin sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminExam {
    /// Id.
    pub id: Uuid,
    /// Course.
    pub course_id: Uuid,
    /// Title.
    pub title: String,
    /// Number of questions.
    pub questions: i64,
    /// Pass mark, percent.
    pub pass_mark: i32,
    /// Time limit in seconds.
    pub time_limit_seconds: i32,
    /// Attempts allowed; `None`: unlimited.
    pub attempts_allowed: Option<i32>,
    /// Status.
    pub status: crate::domain::ExamStatus,
}

/// A question with its answer key (admin only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminQuestion {
    /// Id.
    pub id: Uuid,
    /// Position, from 1.
    pub position: i32,
    /// Text.
    pub text: String,
    /// Option texts in order.
    pub options: Vec<String>,
    /// Index of the correct option; `None` if none is marked.
    pub correct_index: Option<usize>,
}

/// Assessment administration reads (admin module).
#[async_trait::async_trait]
pub trait AssessmentAdmin: Send + Sync + 'static {
    /// Every exam, by title.
    async fn admin_exams(&self) -> anyhow::Result<Vec<AdminExam>>;
    /// One exam with its questions and answer key.
    async fn admin_exam(&self, id: Uuid)
    -> anyhow::Result<Option<(AdminExam, Vec<AdminQuestion>)>>;
}
