//! What other modules may ask the classroom module (implemented by [`crate::PgClassroom`]).

use platform::outbox::DomainEvent;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::domain::{MemberRole, TargetKind};

/// `class.assignment_created`: one per student of the class (D-77).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignmentCreated {
    /// The student to tell.
    pub user_id: Uuid,
    /// Class id.
    pub class_id: Uuid,
    /// Class name when the event was written.
    pub class_name: String,
    /// Title of the assigned course or lesson.
    pub title: String,
    /// Deadline, if any.
    #[serde(with = "time::serde::rfc3339::option")]
    pub due_at: Option<OffsetDateTime>,
}

impl DomainEvent for AssignmentCreated {
    const TYPE: &'static str = "class.assignment_created";
    fn aggregate(&self) -> String {
        format!("class:{}", self.class_id)
    }
}

/// `class.announcement_posted`: one per student of the class.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnouncementPosted {
    /// The student to tell.
    pub user_id: Uuid,
    /// Class id.
    pub class_id: Uuid,
    /// Class name when the event was written.
    pub class_name: String,
}

impl DomainEvent for AnnouncementPosted {
    const TYPE: &'static str = "class.announcement_posted";
    fn aggregate(&self) -> String {
        format!("class:{}", self.class_id)
    }
}

/// `class.deadline_soon`: written by the worker job, 24 hours before the deadline, for each
/// student who has not completed the assignment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeadlineSoon {
    /// The student to tell.
    pub user_id: Uuid,
    /// Class id.
    pub class_id: Uuid,
    /// Class name when the event was written.
    pub class_name: String,
    /// Title of the assigned course or lesson.
    pub title: String,
    /// The deadline.
    #[serde(with = "time::serde::rfc3339")]
    pub due_at: OffsetDateTime,
}

impl DomainEvent for DeadlineSoon {
    const TYPE: &'static str = "class.deadline_soon";
    fn aggregate(&self) -> String {
        format!("class:{}", self.class_id)
    }
}

/// A lesson of a course, as classroom needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LessonInfo {
    /// Lesson id.
    pub id: Uuid,
    /// URL slug within its course.
    pub slug: String,
    /// Title.
    pub title: String,
    /// `video`, `text`, `lab` or `quiz`.
    pub kind: String,
}

/// A course, as classroom needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CourseInfo {
    /// Course id.
    pub id: Uuid,
    /// URL slug.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Whether learners can see it (only published courses can be assigned).
    pub published: bool,
    /// Lessons in course order.
    pub lessons: Vec<LessonInfo>,
}

/// A lab of the catalogue, as classroom needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabInfo {
    /// Lab template id.
    pub id: String,
    /// Title.
    pub title: String,
}

/// Port: course, lesson and lab facts (implemented over catalog and labs in `core-api` and the
/// worker).
#[async_trait::async_trait]
pub trait CourseDirectory: Send + Sync + 'static {
    /// The courses with these ids; unknown ids are left out.
    async fn courses(&self, ids: &[Uuid]) -> anyhow::Result<Vec<CourseInfo>>;
    /// The course that a lesson belongs to.
    async fn course_of_lesson(&self, lesson: Uuid) -> anyhow::Result<Option<Uuid>>;
    /// The labs with these template ids that learners can start (a published version); others
    /// are left out.
    async fn labs(&self, ids: &[String]) -> anyhow::Result<Vec<LabInfo>>;
}

/// Where a student is with one lesson.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LessonWork {
    /// The student.
    pub user_id: Uuid,
    /// The lesson.
    pub lesson_id: Uuid,
    /// When the completion was verified, if it was.
    pub completed_at: Option<OffsetDateTime>,
    /// The last write to the lesson's progress.
    pub last_activity_at: OffsetDateTime,
}

/// One session of a student in a lab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabSessionWork {
    /// The student.
    pub user_id: Uuid,
    /// Lab template id.
    pub template_id: String,
    /// When the session was asked for.
    pub started_at: OffsetDateTime,
    /// When its checks passed, if they did.
    pub passed_at: Option<OffsetDateTime>,
}

/// Port: what counts as done, as the server checked it (implemented over learning and labs in
/// `core-api` and the worker). Never client claims.
#[async_trait::async_trait]
pub trait Completions: Send + Sync + 'static {
    /// `(user, lesson, completed at)` for each of these users' verified completions of these
    /// lessons.
    async fn completed_at(
        &self,
        users: &[Uuid],
        lessons: &[Uuid],
    ) -> anyhow::Result<Vec<(Uuid, Uuid, OffsetDateTime)>>;
    /// The lab sessions of these users in these labs.
    async fn lab_sessions(
        &self,
        users: &[Uuid],
        labs: &[String],
    ) -> anyhow::Result<Vec<LabSessionWork>>;
}

/// Port: how far students are, for the teacher's pages (implemented over learning, assessment
/// and labs in `core-api`).
#[async_trait::async_trait]
pub trait StudentWork: Send + Sync + 'static {
    /// Where these users are with these lessons: one entry per lesson a user has opened.
    async fn lesson_work(
        &self,
        users: &[Uuid],
        lessons: &[Uuid],
    ) -> anyhow::Result<Vec<LessonWork>>;
    /// `(user, lesson, best score in percent)` of these users in the quizzes of these lessons.
    async fn quiz_scores(
        &self,
        users: &[Uuid],
        lessons: &[Uuid],
    ) -> anyhow::Result<Vec<(Uuid, Uuid, i32)>>;
    /// When each of these users last did something that counts as work: a write to a lesson's
    /// progress, or a lab session started or passed. Users without any are absent.
    async fn last_activity(&self, users: &[Uuid]) -> anyhow::Result<Vec<(Uuid, OffsetDateTime)>>;
}

/// A class the user belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassRef {
    /// Class id.
    pub id: Uuid,
    /// Class name.
    pub name: String,
    /// The user's role in it.
    pub role: MemberRole,
}

/// Read access for other modules: live lessons check `access = class` with it, and
/// notifications find whom to tell.
#[async_trait::async_trait]
pub trait ClassroomQueries: Send + Sync + 'static {
    /// The user's role in a class that exists and is not archived; `None` otherwise.
    async fn role(&self, class: Uuid, user: Uuid) -> anyhow::Result<Option<MemberRole>>;
    /// The classes (not archived) that the user belongs to.
    async fn classes_of(&self, user: Uuid) -> anyhow::Result<Vec<ClassRef>>;
    /// Names of classes by id, archived ones included; unknown ids are left out.
    async fn class_names(&self, ids: &[Uuid]) -> anyhow::Result<Vec<(Uuid, String)>>;
    /// Students of a class.
    async fn students(&self, class: Uuid) -> anyhow::Result<Vec<Uuid>>;
    /// Whether the user is a teacher of a class (not archived) that has this lesson assigned,
    /// or the whole course it belongs to (the comments a teacher may hide, D-117).
    async fn teaches_lesson(&self, user: Uuid, course: Uuid, lesson: Uuid) -> anyhow::Result<bool>;
}

/// A class a teacher teaches, on the teacher's home page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaughtClass {
    /// Class id.
    pub id: Uuid,
    /// Class name.
    pub name: String,
    /// Number of students.
    pub students: i32,
    /// Average share of completed assignments over the students (0–100).
    pub average_progress: i32,
}

/// An assignment as the teacher's home page names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignmentRef {
    /// Assignment id.
    pub id: Uuid,
    /// What it points at.
    pub kind: TargetKind,
    /// Title of the course, lesson or lab; `None` if it was deleted.
    pub title: Option<String>,
    /// Deadline.
    pub due_at: Option<OffsetDateTime>,
}

/// An assignment whose deadline has passed while some students have not completed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverdueAssignment {
    /// Class id.
    pub class_id: Uuid,
    /// Class name.
    pub class_name: String,
    /// The assignment (its `due_at` is set).
    pub assignment: AssignmentRef,
    /// Whether completing it late still counts.
    pub allow_late: bool,
    /// Students of the class.
    pub students: i32,
    /// The students who have not completed it.
    pub missing: Vec<Uuid>,
}

/// A student with an open assignment who has done nothing for some days.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StuckStudent {
    /// Class id.
    pub class_id: Uuid,
    /// Class name.
    pub class_name: String,
    /// The student.
    pub user_id: Uuid,
    /// Their last work anywhere on the platform; `None` if there is none.
    pub last_activity_at: Option<OffsetDateTime>,
    /// Whole days since that work, or since they joined the class when there is none.
    pub days_idle: i64,
    /// Their open assignment with the nearest deadline (those without a deadline last).
    pub assignment: Option<AssignmentRef>,
}

/// What a teacher's home page shows of their classes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TeacherOverview {
    /// The classes (not archived) the user is a teacher of, newest first.
    pub classes: Vec<TaughtClass>,
    /// Assignments past their deadline with students who have not completed them, the oldest
    /// deadline first.
    pub overdue: Vec<OverdueAssignment>,
    /// Students with an open assignment and no work for `idle_days` days, the longest idle first.
    pub stuck: Vec<StuckStudent>,
}

/// The teacher's home page, for the module that builds it (implemented by
/// [`crate::ClassroomState`]).
#[async_trait::async_trait]
pub trait TeacherQueries: Send + Sync + 'static {
    /// The overview of the classes `teacher` teaches. Classes of other teachers are never part
    /// of it.
    async fn overview(&self, teacher: Uuid, idle_days: i64) -> anyhow::Result<TeacherOverview>;
}
