//! `classroom` module (spec §4.6) — Phase 1b. Only the application interface exists now, so other
//! modules and `core-api` can be written against it; there are no tables, routes or adapters yet.
#![forbid(unsafe_code)]

pub mod app {
    //! Use cases of the classroom module.

    use futures::future::BoxFuture;
    use platform::ApiResult;
    use time::OffsetDateTime;
    use uuid::Uuid;

    /// Role of a member in a class.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum MemberRole {
        /// Teaches the class (realm role `teacher` needed to create classes).
        Teacher,
        /// Learner who joined with an invite code.
        Student,
    }

    /// What an assignment points to (existing content only).
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum AssignmentTarget {
        /// A course module.
        Module(Uuid),
        /// A lab template.
        Lab(String),
        /// An exam.
        Exam(Uuid),
        /// A CTF set.
        Ctf(Uuid),
    }

    /// A class as its members see it.
    #[derive(Debug, Clone)]
    pub struct ClassSummary {
        /// Class id.
        pub id: Uuid,
        /// Title.
        pub title: String,
        /// The caller's role in it.
        pub role: MemberRole,
        /// Archived classes are read-only.
        pub archived_at: Option<OffsetDateTime>,
    }

    /// New assignment (teacher).
    #[derive(Debug, Clone)]
    pub struct NewAssignment {
        /// Content it points to.
        pub target: AssignmentTarget,
        /// Deadline.
        pub due_at: OffsetDateTime,
        /// Whether late submissions are accepted.
        pub allow_late: bool,
    }

    /// Classroom use cases (`GET /me/classes`, `POST /classes/join`, …).
    pub trait ClassroomApi: Send + Sync {
        /// Classes the user teaches or attends.
        fn my_classes(&self, user: Uuid) -> BoxFuture<'_, ApiResult<Vec<ClassSummary>>>;
        /// Joins with a case-insensitive invite code.
        fn join<'a>(&'a self, user: Uuid, code: &'a str) -> BoxFuture<'a, ApiResult<ClassSummary>>;
        /// Creates an assignment; only teachers of the class may.
        fn create_assignment(
            &self,
            teacher: Uuid,
            class: Uuid,
            assignment: NewAssignment,
        ) -> BoxFuture<'_, ApiResult<Uuid>>;
    }
}
