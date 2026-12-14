//! PostgreSQL access to the `learning` schema.

use std::collections::HashMap;

use platform::outbox::{Actor, enqueue};
use platform::vocab::decode;
use sqlx::PgPool;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use catalog::app::{CourseOutline, LessonOutline};

use crate::SCHEMA;
use crate::app::{LearnerTotals, LearningQueries, LessonCompleted};
use crate::domain::{Progress, ProgressReport, ProgressStatus, apply};

/// Learning storage.
#[derive(Debug, Clone)]
pub struct PgLearning {
    pool: PgPool,
}

/// An enrolment.
#[derive(Debug, Clone)]
pub(crate) struct EnrollmentRow {
    pub course_id: Uuid,
    pub started_at: OffsetDateTime,
    pub completed_at: Option<OffsetDateTime>,
}

/// Outcome of a progress report.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Recorded {
    pub progress: Progress,
    pub completed_at: Option<OffsetDateTime>,
}

impl PgLearning {
    /// Storage over the shared pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Enrols the user; returns the enrolment and whether it was created now.
    pub(crate) async fn enroll(
        &self,
        user: Uuid,
        course: Uuid,
    ) -> anyhow::Result<(EnrollmentRow, bool)> {
        let created = sqlx::query_as!(
            EnrollmentRow,
            r#"
            INSERT INTO learning.enrollments (user_id, course_id) VALUES ($1, $2)
            ON CONFLICT DO NOTHING
            RETURNING course_id, started_at, completed_at
            "#,
            user,
            course
        )
        .fetch_optional(&self.pool)
        .await?;
        match created {
            Some(row) => Ok((row, true)),
            None => {
                let row = self
                    .enrollment(user, course)
                    .await?
                    .ok_or_else(|| anyhow::anyhow!("enrolment vanished"))?;
                Ok((row, false))
            }
        }
    }

    pub(crate) async fn enrollment(
        &self,
        user: Uuid,
        course: Uuid,
    ) -> anyhow::Result<Option<EnrollmentRow>> {
        Ok(sqlx::query_as!(
            EnrollmentRow,
            r#"
            SELECT course_id, started_at, completed_at
            FROM learning.enrollments WHERE user_id = $1 AND course_id = $2
            "#,
            user,
            course
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Enrolments, most recently active first.
    pub(crate) async fn enrollments(&self, user: Uuid) -> anyhow::Result<Vec<EnrollmentRow>> {
        Ok(sqlx::query_as!(
            EnrollmentRow,
            r#"
            SELECT course_id, started_at, completed_at
            FROM learning.enrollments WHERE user_id = $1
            ORDER BY last_activity_at DESC, course_id
            "#,
            user
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Status of every lesson the user touched in a course.
    pub(crate) async fn course_progress(
        &self,
        user: Uuid,
        course: Uuid,
    ) -> anyhow::Result<HashMap<Uuid, Progress>> {
        let rows = sqlx::query!(
            r#"
            SELECT lesson_id, status, seconds_watched, position_seconds
            FROM learning.lesson_progress WHERE user_id = $1 AND course_id = $2
            "#,
            user,
            course
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok((
                    r.lesson_id,
                    Progress {
                        status: decode(&r.status)?,
                        seconds_watched: r.seconds_watched,
                        position_seconds: r.position_seconds,
                    },
                ))
            })
            .collect()
    }

    /// Completed lesson ids per course for the user.
    pub(crate) async fn completed_lessons(
        &self,
        user: Uuid,
    ) -> anyhow::Result<HashMap<Uuid, Vec<Uuid>>> {
        let rows = sqlx::query!(
            r#"
            SELECT course_id, lesson_id FROM learning.lesson_progress
            WHERE user_id = $1 AND status = 'completed'
            "#,
            user
        )
        .fetch_all(&self.pool)
        .await?;
        let mut out: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
        for r in rows {
            out.entry(r.course_id).or_default().push(r.lesson_id);
        }
        Ok(out)
    }

    /// Total video seconds watched.
    pub(crate) async fn video_seconds(&self, user: Uuid) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar!(
            r#"
            SELECT coalesce(sum(seconds_watched), 0)::bigint AS "seconds!"
            FROM learning.lesson_progress WHERE user_id = $1 AND lesson_kind = 'video'
            "#,
            user
        )
        .fetch_one(&self.pool)
        .await?)
    }

    /// Applies a progress report in one transaction: updates the lesson, daily activity and the
    /// enrolment, and on first completion writes `lesson.completed` to the outbox. When this
    /// completes every lesson of the course, the enrolment is marked completed.
    pub(crate) async fn record_progress(
        &self,
        user: Uuid,
        course: &CourseOutline,
        lesson: &LessonOutline,
        report: ProgressReport,
    ) -> anyhow::Result<Recorded> {
        let mut tx = self.pool.begin().await?;
        // Serializes reports of one learner in one course (the completion count below).
        let enrollment = sqlx::query!(
            r#"
            SELECT completed_at FROM learning.enrollments
            WHERE user_id = $1 AND course_id = $2 FOR UPDATE
            "#,
            user,
            course.id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| anyhow::anyhow!("progress without enrolment"))?;
        let current = sqlx::query!(
            r#"
            SELECT status, seconds_watched, position_seconds
            FROM learning.lesson_progress WHERE user_id = $1 AND lesson_id = $2
            "#,
            user,
            lesson.id
        )
        .fetch_optional(&mut *tx)
        .await?
        .map(|r| -> anyhow::Result<Progress> {
            Ok(Progress {
                status: decode(&r.status)?,
                seconds_watched: r.seconds_watched,
                position_seconds: r.position_seconds,
            })
        })
        .transpose()?;
        let applied = apply(current, report);
        let p = applied.progress;
        let row = sqlx::query!(
            r#"
            INSERT INTO learning.lesson_progress AS lp
              (user_id, lesson_id, course_id, lesson_kind, status, seconds_watched,
               position_seconds, completed_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7,
                    CASE WHEN $5 = 'completed' THEN now() END)
            ON CONFLICT (user_id, lesson_id) DO UPDATE SET
              status = EXCLUDED.status,
              seconds_watched = EXCLUDED.seconds_watched,
              position_seconds = EXCLUDED.position_seconds,
              completed_at = coalesce(lp.completed_at, EXCLUDED.completed_at),
              updated_at = now()
            RETURNING completed_at
            "#,
            user,
            lesson.id,
            course.id,
            lesson.kind.as_str(),
            p.status.as_str(),
            p.seconds_watched,
            p.position_seconds,
        )
        .fetch_one(&mut *tx)
        .await?;
        if applied.newly_started || applied.newly_completed {
            let actions = i32::from(applied.newly_started) + i32::from(applied.newly_completed);
            sqlx::query!(
                r#"
                INSERT INTO learning.activity (user_id, day, count)
                VALUES ($1, (now() AT TIME ZONE 'UTC')::date, $2)
                ON CONFLICT (user_id, day) DO UPDATE SET count = learning.activity.count + $2
                "#,
                user,
                actions
            )
            .execute(&mut *tx)
            .await?;
        }
        let mut course_completed = false;
        if applied.newly_completed {
            let lesson_ids: Vec<Uuid> = course.lessons().map(|(_, l)| l.id).collect();
            let done = sqlx::query_scalar!(
                r#"
                SELECT count(*) AS "done!" FROM learning.lesson_progress
                WHERE user_id = $1 AND status = 'completed' AND lesson_id = ANY($2)
                "#,
                user,
                &lesson_ids
            )
            .fetch_one(&mut *tx)
            .await?;
            course_completed = enrollment.completed_at.is_none()
                && usize::try_from(done).unwrap_or(0) >= lesson_ids.len();
            enqueue(
                &mut tx,
                SCHEMA,
                Actor::User { id: user },
                &LessonCompleted {
                    user_id: user,
                    lesson_id: lesson.id,
                    course_id: course.id,
                    lesson_kind: lesson.kind,
                    course_completed,
                },
            )
            .await?;
        }
        sqlx::query!(
            r#"
            UPDATE learning.enrollments SET
              last_activity_at = now(),
              completed_at = CASE WHEN $3 THEN now() ELSE completed_at END
            WHERE user_id = $1 AND course_id = $2
            "#,
            user,
            course.id,
            course_completed
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Recorded {
            progress: p,
            completed_at: row.completed_at,
        })
    }

    pub(crate) async fn add_bookmark(&self, user: Uuid, course: Uuid) -> anyhow::Result<()> {
        sqlx::query!(
            "INSERT INTO learning.bookmarks (user_id, course_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            user,
            course
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn remove_bookmark(&self, user: Uuid, course: Uuid) -> anyhow::Result<()> {
        sqlx::query!(
            "DELETE FROM learning.bookmarks WHERE user_id = $1 AND course_id = $2",
            user,
            course
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Bookmarked course ids, newest first.
    pub(crate) async fn bookmarks(&self, user: Uuid) -> anyhow::Result<Vec<Uuid>> {
        Ok(sqlx::query_scalar!(
            "SELECT course_id FROM learning.bookmarks WHERE user_id = $1 ORDER BY created_at DESC, course_id",
            user
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Activity counts of the days in `from..=to` that have any.
    pub(crate) async fn activity(
        &self,
        user: Uuid,
        from: Date,
        to: Date,
    ) -> anyhow::Result<HashMap<Date, i32>> {
        let rows = sqlx::query!(
            "SELECT day, count FROM learning.activity WHERE user_id = $1 AND day BETWEEN $2 AND $3",
            user,
            from,
            to
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| (r.day, r.count)).collect())
    }
}

#[async_trait::async_trait]
impl LearningQueries for PgLearning {
    async fn is_enrolled(&self, user: Uuid, course: Uuid) -> anyhow::Result<bool> {
        Ok(self.enrollment(user, course).await?.is_some())
    }

    async fn course_completed(&self, user: Uuid, course: Uuid) -> anyhow::Result<bool> {
        Ok(self
            .enrollment(user, course)
            .await?
            .is_some_and(|e| e.completed_at.is_some()))
    }

    async fn totals(&self, user: Uuid) -> anyhow::Result<LearnerTotals> {
        let r = sqlx::query!(
            r#"
            SELECT
              (SELECT count(*) FROM learning.enrollments WHERE user_id = $1) AS "enrolled!",
              (SELECT count(*) FROM learning.enrollments
                WHERE user_id = $1 AND completed_at IS NOT NULL) AS "completed!",
              (SELECT count(*) FROM learning.lesson_progress
                WHERE user_id = $1 AND lesson_kind = 'lab' AND status = 'completed') AS "labs!"
            "#,
            user
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(LearnerTotals {
            courses_enrolled: r.enrolled,
            courses_completed: r.completed,
            labs_completed: r.labs,
        })
    }

    async fn enrollment_counts(&self, courses: &[Uuid]) -> anyhow::Result<Vec<(Uuid, i64)>> {
        let rows = sqlx::query!(
            r#"
            SELECT course_id, count(*) AS "n!" FROM learning.enrollments
            WHERE course_id = ANY($1) GROUP BY course_id
            "#,
            courses
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| (r.course_id, r.n)).collect())
    }
}

/// Status of a progress row, for responses.
pub(crate) fn status_of(map: &HashMap<Uuid, Progress>, lesson: Uuid) -> Option<ProgressStatus> {
    map.get(&lesson).map(|p| p.status)
}
