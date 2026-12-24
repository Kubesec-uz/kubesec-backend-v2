//! PostgreSQL access to the `learning` schema.

use std::collections::HashMap;

use platform::outbox::{Actor, enqueue};
use platform::vocab::decode;
use sqlx::{PgConnection, PgPool};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use catalog::app::{CourseOutline, LessonOutline};

use crate::SCHEMA;
use crate::app::{
    LearnerTotals, LearningQueries, LessonActivity, LessonCompleted, LessonVerification,
    Verification,
};
use crate::domain::{
    Progress, ProgressReport, ProgressStatus, Verifier, apply_report, apply_verification,
};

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

/// What changes a lesson's progress.
#[derive(Debug, Clone, Copy)]
enum Change {
    /// The learner's client reports.
    Report(ProgressReport),
    /// The server confirms the completion.
    Verify(Verifier),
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
    /// The heading of a text lesson the reader was at last.
    pub(crate) async fn anchor(&self, user: Uuid, lesson: Uuid) -> anyhow::Result<Option<String>> {
        Ok(sqlx::query_scalar!(
            "SELECT anchor FROM learning.lesson_anchors WHERE user_id = $1 AND lesson_id = $2",
            user,
            lesson
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    pub(crate) async fn set_anchor(
        &self,
        user: Uuid,
        lesson: Uuid,
        anchor: &str,
    ) -> anyhow::Result<()> {
        sqlx::query!(
            "INSERT INTO learning.lesson_anchors (user_id, lesson_id, anchor)
             VALUES ($1, $2, $3)
             ON CONFLICT (user_id, lesson_id)
             DO UPDATE SET anchor = EXCLUDED.anchor, updated_at = now()",
            user,
            lesson,
            anchor
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn course_progress(
        &self,
        user: Uuid,
        course: Uuid,
    ) -> anyhow::Result<HashMap<Uuid, Progress>> {
        let rows = sqlx::query!(
            r#"
            SELECT lesson_id, status, seconds_watched, position_seconds,
                   verified_at IS NOT NULL AS "verified!"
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
                        verified: r.verified,
                    },
                ))
            })
            .collect()
    }

    /// Finished (verified) lesson ids per course for the user.
    pub(crate) async fn finished_lessons(
        &self,
        user: Uuid,
    ) -> anyhow::Result<HashMap<Uuid, Vec<Uuid>>> {
        let rows = sqlx::query!(
            r#"
            SELECT course_id, lesson_id FROM learning.lesson_progress
            WHERE user_id = $1 AND verified_at IS NOT NULL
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

    /// Applies a progress report in one transaction.
    pub(crate) async fn record_progress(
        &self,
        user: Uuid,
        course: &CourseOutline,
        lesson: &LessonOutline,
        report: ProgressReport,
    ) -> anyhow::Result<Recorded> {
        let mut tx = self.pool.begin().await?;
        let actor = Actor::User { id: user };
        let (recorded, _) =
            change_progress(&mut tx, actor, user, course, lesson, Change::Report(report))
                .await?
                .ok_or_else(|| anyhow::anyhow!("progress without enrolment"))?;
        tx.commit().await?;
        Ok(recorded)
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
                WHERE user_id = $1 AND lesson_kind = 'lab' AND verified_at IS NOT NULL) AS "labs!"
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

    async fn lesson_completions(
        &self,
        users: &[Uuid],
        lessons: &[Uuid],
    ) -> anyhow::Result<Vec<(Uuid, Uuid, OffsetDateTime)>> {
        Ok(sqlx::query_as(
            "SELECT user_id, lesson_id, verified_at FROM learning.lesson_progress
             WHERE user_id = ANY($1) AND lesson_id = ANY($2)
               AND status = 'completed' AND verified_at IS NOT NULL",
        )
        .bind(users)
        .bind(lessons)
        .fetch_all(&self.pool)
        .await?)
    }

    async fn lesson_activity(
        &self,
        users: &[Uuid],
        lessons: &[Uuid],
    ) -> anyhow::Result<Vec<LessonActivity>> {
        let rows: Vec<(Uuid, Uuid, Option<OffsetDateTime>, OffsetDateTime)> = sqlx::query_as(
            "SELECT user_id, lesson_id, verified_at, updated_at FROM learning.lesson_progress
             WHERE user_id = ANY($1) AND lesson_id = ANY($2)",
        )
        .bind(users)
        .bind(lessons)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(user_id, lesson_id, verified_at, last_activity_at)| LessonActivity {
                    user_id,
                    lesson_id,
                    verified_at,
                    last_activity_at,
                },
            )
            .collect())
    }

    async fn last_activity(&self, users: &[Uuid]) -> anyhow::Result<Vec<(Uuid, OffsetDateTime)>> {
        Ok(sqlx::query_as(
            "SELECT user_id, max(updated_at) FROM learning.lesson_progress
             WHERE user_id = ANY($1) GROUP BY user_id",
        )
        .bind(users)
        .fetch_all(&self.pool)
        .await?)
    }
}

/// Updates one lesson, the learner's daily activity and the enrolment. When the completion starts
/// to count (verified for the first time) it writes `lesson.completed` to the outbox, and when
/// every lesson of the course counts, the enrolment is completed. Returns the stored progress and
/// whether the completion was newly verified; `None` when the user is not enrolled.
async fn change_progress(
    conn: &mut PgConnection,
    actor: Actor,
    user: Uuid,
    course: &CourseOutline,
    lesson: &LessonOutline,
    change: Change,
) -> anyhow::Result<Option<(Recorded, bool)>> {
    // Serializes changes of one learner in one course (the completion count below).
    let Some(enrollment) = sqlx::query!(
        r#"
        SELECT completed_at FROM learning.enrollments
        WHERE user_id = $1 AND course_id = $2 FOR UPDATE
        "#,
        user,
        course.id
    )
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(None);
    };
    let current = sqlx::query!(
        r#"
        SELECT status, seconds_watched, position_seconds, verified_at IS NOT NULL AS "verified!"
        FROM learning.lesson_progress WHERE user_id = $1 AND lesson_id = $2
        "#,
        user,
        lesson.id
    )
    .fetch_optional(&mut *conn)
    .await?
    .map(|r| -> anyhow::Result<Progress> {
        Ok(Progress {
            status: decode(&r.status)?,
            seconds_watched: r.seconds_watched,
            position_seconds: r.position_seconds,
            verified: r.verified,
        })
    })
    .transpose()?;
    let (applied, verifier) = match change {
        Change::Report(report) => (apply_report(lesson.kind, current, report), Verifier::Client),
        Change::Verify(by) => (apply_verification(current), by),
    };
    let p = applied.progress;
    let row = sqlx::query!(
        r#"
        INSERT INTO learning.lesson_progress AS lp
          (user_id, lesson_id, course_id, lesson_kind, status, seconds_watched,
           position_seconds, completed_at, verified_at, verified_by)
        VALUES ($1, $2, $3, $4, $5, $6, $7,
                CASE WHEN $5 = 'completed' THEN now() END,
                CASE WHEN $8::text IS NOT NULL THEN now() END, $8)
        ON CONFLICT (user_id, lesson_id) DO UPDATE SET
          status = EXCLUDED.status,
          seconds_watched = EXCLUDED.seconds_watched,
          position_seconds = EXCLUDED.position_seconds,
          completed_at = coalesce(lp.completed_at, EXCLUDED.completed_at),
          verified_at = coalesce(lp.verified_at, EXCLUDED.verified_at),
          verified_by = coalesce(lp.verified_by, EXCLUDED.verified_by),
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
        p.verified.then_some(verifier.as_str()),
    )
    .fetch_one(&mut *conn)
    .await?;
    // An admin's override is not something the learner did today.
    let by_learner = verifier != Verifier::Override;
    let actions = i32::from(applied.newly_started) + i32::from(applied.newly_verified);
    if by_learner && actions > 0 {
        sqlx::query!(
            r#"
            INSERT INTO learning.activity (user_id, day, count)
            VALUES ($1, (now() AT TIME ZONE 'UTC')::date, $2)
            ON CONFLICT (user_id, day) DO UPDATE SET count = learning.activity.count + $2
            "#,
            user,
            actions
        )
        .execute(&mut *conn)
        .await?;
    }
    let mut course_completed = false;
    if applied.newly_verified {
        let lesson_ids: Vec<Uuid> = course.lessons().map(|(_, l)| l.id).collect();
        let done = sqlx::query_scalar!(
            r#"
            SELECT count(*) AS "done!" FROM learning.lesson_progress
            WHERE user_id = $1 AND verified_at IS NOT NULL AND lesson_id = ANY($2)
            "#,
            user,
            &lesson_ids
        )
        .fetch_one(&mut *conn)
        .await?;
        course_completed = enrollment.completed_at.is_none()
            && usize::try_from(done).unwrap_or(0) >= lesson_ids.len();
        enqueue(
            &mut *conn,
            SCHEMA,
            actor,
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
          last_activity_at = CASE WHEN $4 THEN now() ELSE last_activity_at END,
          completed_at = CASE WHEN $3 THEN now() ELSE completed_at END
        WHERE user_id = $1 AND course_id = $2
        "#,
        user,
        course.id,
        course_completed,
        by_learner
    )
    .execute(&mut *conn)
    .await?;
    let recorded = Recorded {
        progress: p,
        completed_at: row.completed_at,
    };
    Ok(Some((recorded, applied.newly_verified)))
}

#[async_trait::async_trait]
impl LessonVerification for PgLearning {
    async fn verify(
        &self,
        conn: &mut PgConnection,
        actor: Actor,
        user: Uuid,
        course: &CourseOutline,
        lesson: Uuid,
        by: Verifier,
    ) -> anyhow::Result<Verification> {
        let Some((_, outline)) = course.lessons().find(|(_, l)| l.id == lesson) else {
            return Ok(Verification::LessonNotFound);
        };
        let changed =
            change_progress(conn, actor, user, course, outline, Change::Verify(by)).await?;
        Ok(match changed {
            None => Verification::NotEnrolled,
            Some((_, true)) => Verification::Verified,
            Some((_, false)) => Verification::AlreadyVerified,
        })
    }
}

/// How a lesson shows up in responses: finished, or reported and waiting for verification.
pub(crate) fn lesson_state(map: &HashMap<Uuid, Progress>, lesson: Uuid) -> (bool, bool) {
    map.get(&lesson).map_or((false, false), |p| {
        let reported = p.status == ProgressStatus::Completed;
        (p.verified, reported && !p.verified)
    })
}
