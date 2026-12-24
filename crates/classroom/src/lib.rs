//! Classroom module (spec §4.6, step 12 PART A): classes with an owner and co-teachers, join
//! codes and invite links, members, assigned courses and lessons with deadlines, announcements,
//! and per-class progress built from verified completions only. A teacher manages own classes;
//! the admin realm role sees all. Membership and role changes are audited.
#![forbid(unsafe_code)]

pub mod app;
pub mod domain;
pub mod texts;

mod adapters;

pub use adapters::db::PgClassroom;
pub use adapters::http::{ClassroomSettings, ClassroomState, router};
pub use adapters::teacher::{
    ClassProgress, CourseCounts, LabCount, LessonCount, StudentCourse, StudentLab, StudentLesson,
    StudentProgress,
};

/// Event schema of this module (`classroom.outbox`).
pub const SCHEMA: platform::outbox::Schema = platform::outbox::Schema::new("classroom");

/// Migrations of the `classroom` schema (tracked in `classroom._sqlx_migrations`).
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
