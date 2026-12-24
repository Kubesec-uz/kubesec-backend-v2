//! What other modules may use (queries, events) and what this module needs from others (ports).

use platform::outbox::{Actor, DomainEvent};
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use catalog::app::CourseOutline;
use catalog::domain::LessonKind;

use crate::domain::Verifier;

/// `lesson.completed`: a learner finished a lesson and the completion is verified (emitted once
/// per user and lesson). An unverified report of a lab or quiz emits nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LessonCompleted {
    /// Learner.
    pub user_id: Uuid,
    /// Lesson.
    pub lesson_id: Uuid,
    /// Course of the lesson.
    pub course_id: Uuid,
    /// Kind of the lesson.
    pub lesson_kind: LessonKind,
    /// True when this lesson finished the whole course (every lesson verified).
    pub course_completed: bool,
}

impl DomainEvent for LessonCompleted {
    const TYPE: &'static str = "lesson.completed";
    fn aggregate(&self) -> String {
        format!("lesson:{}", self.lesson_id)
    }
}

/// Port: the user's current plan (implemented by billing; wired in `core-api`).
#[async_trait::async_trait]
pub trait Entitlements: Send + Sync + 'static {
    /// The plan whose content the user may open now.
    async fn plan(&self, user: Uuid) -> anyhow::Result<Plan>;
}

/// Port: whether the caller has confirmed their e-mail address (implemented by accounts with the
/// identity provider; wired in `core-api`). Labs need it.
#[async_trait::async_trait]
pub trait ConfirmedEmail: Send + Sync + 'static {
    /// `true` when the address is confirmed now.
    async fn confirmed(&self, user: &platform::auth::AuthUser) -> platform::error::ApiResult<bool>;
}

/// Port: how many certificates the user holds (implemented by certificates).
#[async_trait::async_trait]
pub trait CertificateCounter: Send + Sync + 'static {
    /// Number of certificates.
    async fn count(&self, user: Uuid) -> anyhow::Result<i64>;
}

/// Totals for profile statistics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LearnerTotals {
    /// Courses enrolled in.
    pub courses_enrolled: i64,
    /// Courses finished.
    pub courses_completed: i64,
    /// Lab lessons finished and verified.
    pub labs_completed: i64,
}

/// Where a learner is with one lesson.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LessonActivity {
    /// The learner.
    pub user_id: Uuid,
    /// The lesson.
    pub lesson_id: Uuid,
    /// When the completion was verified; `None` while the lesson is only started (or reported
    /// done without a verification).
    pub verified_at: Option<OffsetDateTime>,
    /// The last write to the lesson's progress.
    pub last_activity_at: OffsetDateTime,
}

/// Learning reads for other modules.
#[async_trait::async_trait]
pub trait LearningQueries: Send + Sync + 'static {
    /// Whether the user is enrolled in the course.
    async fn is_enrolled(&self, user: Uuid, course: Uuid) -> anyhow::Result<bool>;
    /// Whether the user finished every lesson of the course (verified completions only).
    async fn course_completed(&self, user: Uuid, course: Uuid) -> anyhow::Result<bool>;
    /// Totals for the profile page.
    async fn totals(&self, user: Uuid) -> anyhow::Result<LearnerTotals>;
    /// Number of enrolled learners per course (courses without learners are absent).
    async fn enrollment_counts(&self, courses: &[Uuid]) -> anyhow::Result<Vec<(Uuid, i64)>>;
    /// `(user, lesson, completed at)` of the verified completions of these users in these
    /// lessons (client-reported completions that were never verified are left out).
    async fn lesson_completions(
        &self,
        users: &[Uuid],
        lessons: &[Uuid],
    ) -> anyhow::Result<Vec<(Uuid, Uuid, OffsetDateTime)>>;
    /// Where these users are with these lessons: one entry per lesson a user has opened.
    async fn lesson_activity(
        &self,
        users: &[Uuid],
        lessons: &[Uuid],
    ) -> anyhow::Result<Vec<LessonActivity>>;
    /// When each of these users last wrote progress to any lesson (users who never did are
    /// absent).
    async fn last_activity(&self, users: &[Uuid]) -> anyhow::Result<Vec<(Uuid, OffsetDateTime)>>;
}

/// Outcome of [`LessonVerification::verify`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verification {
    /// The completion counts from now on.
    Verified,
    /// It counted already; nothing changed.
    AlreadyVerified,
    /// The learner is not enrolled in the course.
    NotEnrolled,
    /// The course has no such lesson.
    LessonNotFound,
}

/// Confirms completions on behalf of the server: a passed quiz, the lab checker, an admin.
#[async_trait::async_trait]
pub trait LessonVerification: Send + Sync + 'static {
    /// Marks the lesson completed and verified inside the caller's transaction, with every
    /// consequence of a completion (event, course completion). Idempotent.
    async fn verify(
        &self,
        conn: &mut sqlx::PgConnection,
        actor: Actor,
        user: Uuid,
        course: &CourseOutline,
        lesson: Uuid,
        by: Verifier,
    ) -> anyhow::Result<Verification>;
}
