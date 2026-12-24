//! PostgreSQL access to the `assessment` schema.

use platform::outbox::{Actor, enqueue};
use platform::vocab::decode;
use sqlx::{PgConnection, PgPool};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::SCHEMA;
use crate::app::{AssessmentQueries, ExamPassed, ExamRequirement, ExamSubmitted};
use crate::domain::{ExamStatus, grade, may_start};

/// Assessment storage.
#[derive(Debug, Clone)]
pub struct PgAssessment {
    pub(crate) pool: PgPool,
}

/// An exam.
#[derive(Debug, Clone)]
pub(crate) struct ExamRow {
    pub id: Uuid,
    pub course_id: Uuid,
    pub title: String,
    pub time_limit_seconds: i32,
    pub pass_mark: i32,
    pub attempts_allowed: Option<i32>,
    pub status: String,
}

impl ExamRow {
    pub fn is_published(&self) -> bool {
        decode::<ExamStatus>(&self.status).is_ok_and(|s| s == ExamStatus::Published)
    }
}

/// An attempt.
#[derive(Debug, Clone)]
pub(crate) struct AttemptRow {
    pub id: Uuid,
    pub user_id: Uuid,
    pub exam_id: Uuid,
    pub started_at: OffsetDateTime,
    pub deadline_at: OffsetDateTime,
    pub submitted_at: Option<OffsetDateTime>,
    pub correct: Option<i32>,
    pub total: Option<i32>,
    pub score_percent: Option<i32>,
    pub passed: Option<bool>,
    pub passed_event_id: Option<Uuid>,
}

/// A question as the learner sees it (no correct flag).
#[derive(Debug, Clone)]
pub(crate) struct QuestionRow {
    pub id: Uuid,
    pub position: i32,
    pub text: String,
    pub hint: Option<String>,
    pub options: Vec<(Uuid, String)>,
}

/// Result of asking for a new attempt.
#[derive(Debug)]
pub(crate) enum Start {
    /// A new attempt.
    Created(AttemptRow),
    /// The open attempt, still running.
    Resumed(AttemptRow),
    /// Every allowed attempt is used.
    NoAttemptsLeft,
}

/// Result of saving an answer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Saved,
    /// The attempt is submitted or past its deadline.
    Closed,
    /// The option does not belong to the question, or the question not to the exam.
    Invalid,
}

impl PgAssessment {
    /// Storage over the shared pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub(crate) async fn exam_for_course(&self, course: Uuid) -> anyhow::Result<Option<ExamRow>> {
        Ok(sqlx::query_as!(
            ExamRow,
            r#"
            SELECT id, course_id, title, time_limit_seconds, pass_mark, attempts_allowed, status
            FROM assessment.exams WHERE course_id = $1
            "#,
            course
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    pub(crate) async fn exam(&self, id: Uuid) -> anyhow::Result<Option<ExamRow>> {
        Ok(sqlx::query_as!(
            ExamRow,
            r#"
            SELECT id, course_id, title, time_limit_seconds, pass_mark, attempts_allowed, status
            FROM assessment.exams WHERE id = $1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    pub(crate) async fn question_count(&self, exam: Uuid) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM assessment.questions WHERE exam_id = $1"#,
            exam
        )
        .fetch_one(&self.pool)
        .await?)
    }

    /// Attempts used, whether the user passed, and the open attempt.
    pub(crate) async fn standing(
        &self,
        user: Uuid,
        exam: Uuid,
    ) -> anyhow::Result<(i64, bool, Option<Uuid>)> {
        let r = sqlx::query!(
            r#"
            SELECT count(*) AS "used!",
                   coalesce(bool_or(passed), false) AS "passed!",
                   (array_agg(id) FILTER (WHERE submitted_at IS NULL AND deadline_at > now()))[1]
                     AS open_attempt
            FROM assessment.attempts WHERE user_id = $1 AND exam_id = $2
            "#,
            user,
            exam
        )
        .fetch_one(&self.pool)
        .await?;
        Ok((r.used, r.passed, r.open_attempt))
    }

    pub(crate) async fn attempt(&self, id: Uuid) -> anyhow::Result<Option<AttemptRow>> {
        Ok(sqlx::query_as!(
            AttemptRow,
            r#"
            SELECT id, user_id, exam_id, started_at, deadline_at, submitted_at, correct, total,
                   score_percent, passed, passed_event_id
            FROM assessment.attempts WHERE id = $1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Questions of an exam or a quiz, in order.
    pub(crate) async fn questions(&self, owner: Uuid) -> anyhow::Result<Vec<QuestionRow>> {
        let rows = sqlx::query!(
            r#"
            SELECT q.id, q.position, q.text, q.hint, o.id AS "option_id?", o.text AS "option_text?"
            FROM assessment.questions q
            LEFT JOIN assessment.options o ON o.question_id = q.id
            WHERE q.exam_id = $1 OR q.quiz_id = $1
            ORDER BY q.position, q.id, o.position, o.id
            "#,
            owner
        )
        .fetch_all(&self.pool)
        .await?;
        let mut out: Vec<QuestionRow> = Vec::new();
        for r in rows {
            if out.last().is_none_or(|q| q.id != r.id) {
                out.push(QuestionRow {
                    id: r.id,
                    position: r.position,
                    text: r.text,
                    hint: r.hint,
                    options: Vec::new(),
                });
            }
            if let (Some(id), Some(text), Some(q)) = (r.option_id, r.option_text, out.last_mut()) {
                q.options.push((id, text));
            }
        }
        Ok(out)
    }

    pub(crate) async fn answers(&self, attempt: Uuid) -> anyhow::Result<Vec<(Uuid, Uuid)>> {
        let rows = sqlx::query!(
            "SELECT question_id, option_id FROM assessment.attempt_answers WHERE attempt_id = $1",
            attempt
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| (r.question_id, r.option_id))
            .collect())
    }

    /// Per-question correctness of a submitted attempt, in exam order.
    pub(crate) async fn review(
        &self,
        attempt: &AttemptRow,
    ) -> anyhow::Result<Vec<(Uuid, String, bool)>> {
        let rows = sqlx::query!(
            r#"
            SELECT q.id, q.text, coalesce(o.is_correct, false) AS "correct!"
            FROM assessment.questions q
            LEFT JOIN assessment.attempt_answers a ON a.question_id = q.id AND a.attempt_id = $2
            LEFT JOIN assessment.options o ON o.id = a.option_id
            WHERE q.exam_id = $1
            ORDER BY q.position, q.id
            "#,
            attempt.exam_id,
            attempt.id
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| (r.id, r.text, r.correct))
            .collect())
    }

    /// Starts an attempt, or returns the running one. An expired open attempt is graded first
    /// and counts as used.
    pub(crate) async fn start(&self, user: Uuid, exam: &ExamRow) -> anyhow::Result<Start> {
        let mut tx = self.pool.begin().await?;
        // Serialize starts of one user for one exam.
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended($1::text, 0))",
            format!("assessment:start:{user}:{}", exam.id)
        )
        .execute(&mut *tx)
        .await?;
        let open = sqlx::query_scalar!(
            r#"
            SELECT id FROM assessment.attempts
            WHERE user_id = $1 AND exam_id = $2 AND submitted_at IS NULL
            "#,
            user,
            exam.id
        )
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(open) = open {
            let row = finalize_if_expired(&mut tx, open, exam).await?;
            if row.submitted_at.is_none() {
                tx.commit().await?;
                return Ok(Start::Resumed(row));
            }
        }
        let used = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM assessment.attempts WHERE user_id = $1 AND exam_id = $2"#,
            user,
            exam.id
        )
        .fetch_one(&mut *tx)
        .await?;
        if !may_start(used, exam.attempts_allowed) {
            tx.commit().await?;
            return Ok(Start::NoAttemptsLeft);
        }
        let now = OffsetDateTime::now_utc();
        let row = sqlx::query_as!(
            AttemptRow,
            r#"
            INSERT INTO assessment.attempts (id, user_id, exam_id, started_at, deadline_at)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id, user_id, exam_id, started_at, deadline_at, submitted_at, correct, total,
                      score_percent, passed, passed_event_id
            "#,
            Uuid::now_v7(),
            user,
            exam.id,
            now,
            now + Duration::seconds(i64::from(exam.time_limit_seconds)),
        )
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Start::Created(row))
    }

    /// Saves or replaces the answer to one question.
    pub(crate) async fn save_answer(
        &self,
        attempt: &AttemptRow,
        question: Uuid,
        option: Uuid,
    ) -> anyhow::Result<Answer> {
        let mut tx = self.pool.begin().await?;
        let open = sqlx::query_scalar!(
            r#"
            SELECT (submitted_at IS NULL AND deadline_at > now()) AS "open!"
            FROM assessment.attempts WHERE id = $1 FOR UPDATE
            "#,
            attempt.id
        )
        .fetch_one(&mut *tx)
        .await?;
        if !open {
            return Ok(Answer::Closed);
        }
        let valid = sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
              SELECT 1 FROM assessment.options o
              JOIN assessment.questions q ON q.id = o.question_id
              WHERE o.id = $1 AND q.id = $2 AND q.exam_id = $3
            ) AS "valid!"
            "#,
            option,
            question,
            attempt.exam_id
        )
        .fetch_one(&mut *tx)
        .await?;
        if !valid {
            return Ok(Answer::Invalid);
        }
        sqlx::query!(
            r#"
            INSERT INTO assessment.attempt_answers (attempt_id, question_id, option_id)
            VALUES ($1, $2, $3)
            ON CONFLICT (attempt_id, question_id)
            DO UPDATE SET option_id = EXCLUDED.option_id, answered_at = now()
            "#,
            attempt.id,
            question,
            option
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Answer::Saved)
    }

    /// Grades and closes an attempt (idempotent: a submitted attempt is returned as it is).
    pub(crate) async fn submit(&self, attempt: Uuid, exam: &ExamRow) -> anyhow::Result<AttemptRow> {
        let mut tx = self.pool.begin().await?;
        let row = grade_and_close(&mut tx, attempt, exam).await?;
        tx.commit().await?;
        Ok(row)
    }
}

/// Grades an open attempt whose deadline passed; returns the attempt as it is now.
async fn finalize_if_expired(
    conn: &mut PgConnection,
    attempt: Uuid,
    exam: &ExamRow,
) -> anyhow::Result<AttemptRow> {
    let expired = sqlx::query_scalar!(
        r#"SELECT (deadline_at <= now()) AS "expired!" FROM assessment.attempts WHERE id = $1"#,
        attempt
    )
    .fetch_one(&mut *conn)
    .await?;
    if expired {
        grade_and_close(conn, attempt, exam).await
    } else {
        fetch_attempt(conn, attempt).await
    }
}

async fn fetch_attempt(conn: &mut PgConnection, attempt: Uuid) -> anyhow::Result<AttemptRow> {
    Ok(sqlx::query_as!(
        AttemptRow,
        r#"
        SELECT id, user_id, exam_id, started_at, deadline_at, submitted_at, correct, total,
               score_percent, passed, passed_event_id
        FROM assessment.attempts WHERE id = $1 FOR UPDATE
        "#,
        attempt
    )
    .fetch_one(&mut *conn)
    .await?)
}

async fn grade_and_close(
    conn: &mut PgConnection,
    attempt: Uuid,
    exam: &ExamRow,
) -> anyhow::Result<AttemptRow> {
    let row = fetch_attempt(conn, attempt).await?;
    if row.submitted_at.is_some() {
        return Ok(row);
    }
    let counts = sqlx::query!(
        r#"
        SELECT
          (SELECT count(*) FROM assessment.questions WHERE exam_id = $1) AS "total!",
          (SELECT count(*) FROM assessment.attempt_answers a
             JOIN assessment.options o ON o.id = a.option_id
            WHERE a.attempt_id = $2 AND o.is_correct) AS "correct!"
        "#,
        exam.id,
        attempt
    )
    .fetch_one(&mut *conn)
    .await?;
    let g = grade(
        i32::try_from(counts.correct)?,
        i32::try_from(counts.total)?,
        exam.pass_mark,
    );
    let first_pass = g.passed
        && !sqlx::query_scalar!(
            r#"
            SELECT EXISTS (SELECT 1 FROM assessment.attempts
                           WHERE user_id = $1 AND exam_id = $2 AND passed AND id <> $3) AS "any!"
            "#,
            row.user_id,
            exam.id,
            attempt
        )
        .fetch_one(&mut *conn)
        .await?;
    let actor = Actor::User { id: row.user_id };
    enqueue(
        conn,
        SCHEMA,
        actor.clone(),
        &ExamSubmitted {
            user_id: row.user_id,
            exam_id: exam.id,
            course_id: exam.course_id,
            attempt_id: attempt,
            score_percent: g.score_percent,
            passed: g.passed,
        },
    )
    .await?;
    let passed_event_id = if first_pass {
        Some(
            enqueue(
                conn,
                SCHEMA,
                actor,
                &ExamPassed {
                    user_id: row.user_id,
                    exam_id: exam.id,
                    course_id: exam.course_id,
                    attempt_id: attempt,
                    score_percent: g.score_percent,
                },
            )
            .await?,
        )
    } else {
        None
    };
    // An expired attempt is closed at its deadline, not later.
    Ok(sqlx::query_as!(
        AttemptRow,
        r#"
        UPDATE assessment.attempts SET
          submitted_at = least(now(), deadline_at), correct = $2, total = $3, score_percent = $4,
          passed = $5, passed_event_id = $6
        WHERE id = $1
        RETURNING id, user_id, exam_id, started_at, deadline_at, submitted_at, correct, total,
                  score_percent, passed, passed_event_id
        "#,
        attempt,
        g.correct,
        g.total,
        g.score_percent,
        g.passed,
        passed_event_id
    )
    .fetch_one(&mut *conn)
    .await?)
}

#[async_trait::async_trait]
impl AssessmentQueries for PgAssessment {
    async fn requirement(&self, user: Uuid, course: Uuid) -> anyhow::Result<ExamRequirement> {
        let Some(exam) = self
            .exam_for_course(course)
            .await?
            .filter(ExamRow::is_published)
        else {
            return Ok(ExamRequirement::None);
        };
        let (_, passed, _) = self.standing(user, exam.id).await?;
        Ok(if passed {
            ExamRequirement::Passed
        } else {
            ExamRequirement::NotPassed
        })
    }

    async fn quiz_scores(
        &self,
        users: &[Uuid],
        lessons: &[Uuid],
    ) -> anyhow::Result<Vec<(Uuid, Uuid, i32)>> {
        Ok(sqlx::query_as(
            "SELECT a.user_id, q.lesson_id, max(a.score_percent)
             FROM assessment.quiz_attempts a JOIN assessment.quizzes q ON q.id = a.quiz_id
             WHERE a.user_id = ANY($1) AND q.lesson_id = ANY($2)
             GROUP BY a.user_id, q.lesson_id",
        )
        .bind(users)
        .bind(lessons)
        .fetch_all(&self.pool)
        .await?)
    }
}
