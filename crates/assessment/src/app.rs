//! What other modules may use (events, queries) and the ports this module needs.

use platform::error::ApiResult;
use platform::outbox::DomainEvent;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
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
    /// `(user, lesson, best score in percent)` of these users in the quizzes of these lessons
    /// (pairs without a submission are absent).
    async fn quiz_scores(
        &self,
        users: &[Uuid],
        lessons: &[Uuid],
    ) -> anyhow::Result<Vec<(Uuid, Uuid, i32)>>;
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
    /// Text.
    pub text: String,
    /// Hint.
    pub hint: Option<String>,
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
    /// The pass mark and questions of a lesson's quiz.
    async fn admin_quiz(&self, lesson: Uuid) -> anyhow::Result<Option<(i32, Vec<AdminQuestion>)>>;
}

/// A question with its answer key, as an author writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QuestionDraft {
    /// Text (1–2000 characters).
    pub text: String,
    /// Hint shown on request.
    #[serde(default)]
    pub hint: Option<String>,
    /// 2–8 different options in order.
    pub options: Vec<String>,
    /// Index of the right option, from 0. Required when saving; `null` only in questions stored
    /// without a key.
    pub correct_index: Option<usize>,
}

impl From<AdminQuestion> for QuestionDraft {
    fn from(q: AdminQuestion) -> Self {
        Self {
            text: q.text,
            hint: q.hint,
            options: q.options,
            correct_index: q.correct_index,
        }
    }
}

/// An exam to create; it starts as a draft without questions.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExamDraft {
    /// Course; each course has at most one exam.
    pub course_id: Uuid,
    /// Title (1–200 characters).
    pub title: String,
    /// Time limit in seconds (60–86 400).
    pub time_limit_seconds: i32,
    /// Pass mark in percent (1–100).
    pub pass_mark: i32,
    /// Attempts allowed; absent or `null`: unlimited.
    #[serde(default)]
    pub attempts_allowed: Option<i32>,
}

/// Fields of an exam to change; absent fields stay as they are.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExamPatch {
    /// Title (1–200 characters).
    pub title: Option<String>,
    /// Time limit in seconds (60–86 400); running attempts keep their deadline.
    pub time_limit_seconds: Option<i32>,
    /// Pass mark in percent (1–100).
    pub pass_mark: Option<i32>,
    /// Attempts allowed; `null`: unlimited.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<i32>)]
    pub attempts_allowed: Option<Option<i32>>,
    /// Status. `published` needs at least one question, and every question a right option.
    pub status: Option<crate::domain::ExamStatus>,
}

impl ExamPatch {
    /// Names of the fields to change, for the audit log.
    pub fn changed(&self) -> Vec<&'static str> {
        let fields = [
            ("title", self.title.is_some()),
            ("timeLimitSeconds", self.time_limit_seconds.is_some()),
            ("passMark", self.pass_mark.is_some()),
            ("attemptsAllowed", self.attempts_allowed.is_some()),
            ("status", self.status.is_some()),
        ];
        fields
            .into_iter()
            .filter_map(|(name, set)| set.then_some(name))
            .collect()
    }
}

/// Changes to quizzes and exams (admin module). Every method validates its input and runs on the
/// caller's transaction, so a change is committed together with its audit entry.
#[async_trait::async_trait]
pub trait AssessmentEditor: Send + Sync + 'static {
    /// Creates or replaces the quiz of a lesson. Earlier results stay.
    async fn put_quiz(
        &self,
        conn: &mut PgConnection,
        lesson: Uuid,
        pass_mark: i32,
        questions: &[QuestionDraft],
    ) -> ApiResult<()>;
    /// Deletes the quizzes of deleted lessons, with their results.
    async fn delete_quizzes(&self, conn: &mut PgConnection, lessons: &[Uuid]) -> ApiResult<()>;
    /// Creates a draft exam without questions and returns its id. The caller checks the course.
    async fn create_exam(&self, conn: &mut PgConnection, new: &ExamDraft) -> ApiResult<Uuid>;
    /// Changes an exam.
    async fn update_exam(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: &ExamPatch,
    ) -> ApiResult<()>;
    /// Adds a question at the end of a draft exam and returns its id.
    async fn add_question(
        &self,
        conn: &mut PgConnection,
        exam: Uuid,
        question: &QuestionDraft,
    ) -> ApiResult<Uuid>;
    /// Replaces a question. In a published exam the number of options stays.
    async fn update_question(
        &self,
        conn: &mut PgConnection,
        exam: Uuid,
        id: Uuid,
        question: &QuestionDraft,
    ) -> ApiResult<()>;
    /// Deletes a question of a draft exam.
    async fn delete_question(&self, conn: &mut PgConnection, exam: Uuid, id: Uuid)
    -> ApiResult<()>;
    /// Puts the questions of an exam in this order, which must name each once.
    async fn order_questions(
        &self,
        conn: &mut PgConnection,
        exam: Uuid,
        order: &[Uuid],
    ) -> ApiResult<()>;
}
