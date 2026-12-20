//! What other modules may ask the classroom module (implemented by [`crate::PgClassroom`]).

use platform::outbox::DomainEvent;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::domain::MemberRole;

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

/// Port: course and lesson facts (implemented over catalog in `core-api` and the worker).
#[async_trait::async_trait]
pub trait CourseDirectory: Send + Sync + 'static {
    /// The courses with these ids; unknown ids are left out.
    async fn courses(&self, ids: &[Uuid]) -> anyhow::Result<Vec<CourseInfo>>;
    /// The course that a lesson belongs to.
    async fn course_of_lesson(&self, lesson: Uuid) -> anyhow::Result<Option<Uuid>>;
}

/// Port: verified lesson completions (implemented over learning). Never client claims.
#[async_trait::async_trait]
pub trait Completions: Send + Sync + 'static {
    /// `(user, lesson, completed at)` for each of these users' verified completions of these
    /// lessons.
    async fn completed_at(
        &self,
        users: &[Uuid],
        lessons: &[Uuid],
    ) -> anyhow::Result<Vec<(Uuid, Uuid, OffsetDateTime)>>;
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
