//! Editing of quizzes and exams (admin module).

use platform::error::{ApiError, ApiResult};
use platform::input::{range, text, violated_unique};
use platform::vocab::decode;
use sqlx::PgConnection;
use uuid::Uuid;

use super::db::PgAssessment;
use crate::app::{AssessmentEditor, ExamDraft, ExamPatch, QuestionDraft};
use crate::domain::ExamStatus;

const QUESTIONS_MAX: usize = 200;
const OPTIONS: std::ops::RangeInclusive<usize> = 2..=8;

/// The checked texts of a question.
struct CleanQuestion {
    text: String,
    hint: Option<String>,
    options: Vec<String>,
    correct: usize,
}

/// Checks a question; `at` is its place in the request, e.g. `content.questions[2].`.
fn clean_question(at: &str, draft: &QuestionDraft) -> ApiResult<CleanQuestion> {
    let hint = match draft.hint.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(hint) => Some(text(&format!("{at}hint"), hint, 2_000)?),
    };
    if !OPTIONS.contains(&draft.options.len()) {
        return Err(ApiError::field(
            format!("{at}options"),
            "length",
            "must have 2–8 items",
        ));
    }
    let mut options = Vec::with_capacity(draft.options.len());
    for (i, option) in draft.options.iter().enumerate() {
        let field = format!("{at}options[{i}]");
        let option = text(&field, option, 500)?;
        if options.contains(&option) {
            return Err(ApiError::field(field, "duplicate", "is there twice"));
        }
        options.push(option);
    }
    let correct = draft
        .correct_index
        .filter(|i| *i < options.len())
        .ok_or_else(|| {
            ApiError::field(
                format!("{at}correctIndex"),
                "range",
                "must be the index of the right option",
            )
        })?;
    Ok(CleanQuestion {
        text: text(&format!("{at}text"), &draft.text, 2_000)?,
        hint,
        options,
        correct,
    })
}

/// Inserts the options of a question.
async fn insert_options(
    conn: &mut PgConnection,
    question: Uuid,
    clean: &CleanQuestion,
) -> ApiResult<()> {
    let ids: Vec<Uuid> = clean.options.iter().map(|_| Uuid::now_v7()).collect();
    sqlx::query!(
        "INSERT INTO assessment.options (id, question_id, position, text, is_correct)
         SELECT o.id, $1, (o.n - 1)::int, o.text, o.n - 1 = $4
         FROM unnest($2::uuid[], $3::text[]) WITH ORDINALITY AS o (id, text, n)",
        question,
        &ids,
        &clean.options,
        i64::try_from(clean.correct).map_err(anyhow::Error::from)?
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Locks an exam, so edits of one exam run one after the other, and returns its status.
async fn lock_exam(conn: &mut PgConnection, id: Uuid) -> ApiResult<ExamStatus> {
    let status = sqlx::query_scalar!(
        "SELECT status FROM assessment.exams WHERE id = $1 FOR UPDATE",
        id
    )
    .fetch_optional(conn)
    .await?
    .ok_or_else(|| ApiError::not_found("exam"))?;
    Ok(decode(&status)?)
}

/// Learners may be taking a published exam, so its questions neither appear nor disappear.
fn may_restructure(status: ExamStatus) -> ApiResult<()> {
    if status == ExamStatus::Published {
        return Err(ApiError::Conflict(
            "the exam is published; set it to draft before adding or deleting questions or options"
                .to_owned(),
        ));
    }
    Ok(())
}

async fn touch_exam(conn: &mut PgConnection, id: Uuid) -> ApiResult<()> {
    sqlx::query!(
        "UPDATE assessment.exams SET updated_at = now() WHERE id = $1",
        id
    )
    .execute(conn)
    .await?;
    Ok(())
}

fn clean_attempts(value: Option<i32>) -> ApiResult<Option<i32>> {
    value
        .map(|n| range("attemptsAllowed", n, 1, 1_000))
        .transpose()
}

/// Refuses to publish an exam without questions, or with one that cannot be answered correctly.
async fn check_publishable(conn: &mut PgConnection, exam: Uuid) -> ApiResult<()> {
    let counts = sqlx::query!(
        r#"
        SELECT count(*) AS "questions!",
               count(*) FILTER (WHERE NOT EXISTS (
                 SELECT 1 FROM assessment.options o WHERE o.question_id = q.id AND o.is_correct
               )) AS "keyless!"
        FROM assessment.questions q WHERE q.exam_id = $1
        "#,
        exam
    )
    .fetch_one(conn)
    .await?;
    if counts.questions == 0 {
        return Err(ApiError::Unprocessable(
            "an exam without questions cannot be published".to_owned(),
        ));
    }
    if counts.keyless > 0 {
        return Err(ApiError::Unprocessable(format!(
            "{} questions have no right option",
            counts.keyless
        )));
    }
    Ok(())
}

#[async_trait::async_trait]
impl AssessmentEditor for PgAssessment {
    async fn put_quiz(
        &self,
        conn: &mut PgConnection,
        lesson: Uuid,
        pass_mark: i32,
        questions: &[QuestionDraft],
    ) -> ApiResult<()> {
        range("content.passMark", pass_mark, 1, 100)?;
        if questions.len() > QUESTIONS_MAX {
            return Err(ApiError::field(
                "content.questions",
                "length",
                format!("must have at most {QUESTIONS_MAX} items"),
            ));
        }
        let mut clean = Vec::with_capacity(questions.len());
        for (i, question) in questions.iter().enumerate() {
            clean.push(clean_question(
                &format!("content.questions[{i}]."),
                question,
            )?);
        }
        let quiz = sqlx::query_scalar!(
            "INSERT INTO assessment.quizzes (id, lesson_id, pass_mark) VALUES ($1, $2, $3)
             ON CONFLICT (lesson_id) DO UPDATE SET pass_mark = EXCLUDED.pass_mark, updated_at = now()
             RETURNING id",
            Uuid::now_v7(),
            lesson,
            pass_mark
        )
        .fetch_one(&mut *conn)
        .await?;
        sqlx::query!("DELETE FROM assessment.questions WHERE quiz_id = $1", quiz)
            .execute(&mut *conn)
            .await?;
        for (position, question) in (0i32..).zip(&clean) {
            let id = Uuid::now_v7();
            sqlx::query!(
                "INSERT INTO assessment.questions (id, quiz_id, position, text, hint)
                 VALUES ($1, $2, $3, $4, $5)",
                id,
                quiz,
                position,
                question.text,
                question.hint
            )
            .execute(&mut *conn)
            .await?;
            insert_options(conn, id, question).await?;
        }
        Ok(())
    }

    async fn delete_quizzes(&self, conn: &mut PgConnection, lessons: &[Uuid]) -> ApiResult<()> {
        sqlx::query!(
            "DELETE FROM assessment.quizzes WHERE lesson_id = ANY($1)",
            lessons
        )
        .execute(conn)
        .await?;
        Ok(())
    }

    async fn create_exam(&self, conn: &mut PgConnection, new: &ExamDraft) -> ApiResult<Uuid> {
        let id = Uuid::now_v7();
        sqlx::query!(
            "INSERT INTO assessment.exams
               (id, course_id, title, time_limit_seconds, pass_mark, attempts_allowed)
             VALUES ($1, $2, $3, $4, $5, $6)",
            id,
            new.course_id,
            text("title", &new.title, 200)?,
            range("timeLimitSeconds", new.time_limit_seconds, 60, 86_400)?,
            range("passMark", new.pass_mark, 1, 100)?,
            clean_attempts(new.attempts_allowed)?
        )
        .execute(conn)
        .await
        .map_err(|error| match violated_unique(&error) {
            Some("exams_course_id_key") => {
                ApiError::Conflict("the course already has an exam".to_owned())
            }
            _ => error.into(),
        })?;
        Ok(id)
    }

    async fn update_exam(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: &ExamPatch,
    ) -> ApiResult<()> {
        let status = lock_exam(conn, id).await?;
        if patch.status == Some(ExamStatus::Published) && status != ExamStatus::Published {
            check_publishable(conn, id).await?;
        }
        let title = patch
            .title
            .as_ref()
            .map(|t| text("title", t, 200))
            .transpose()?;
        let time_limit = patch
            .time_limit_seconds
            .map(|s| range("timeLimitSeconds", s, 60, 86_400))
            .transpose()?;
        let pass_mark = patch
            .pass_mark
            .map(|m| range("passMark", m, 1, 100))
            .transpose()?;
        sqlx::query!(
            "UPDATE assessment.exams SET
               title = coalesce($2, title),
               time_limit_seconds = coalesce($3, time_limit_seconds),
               pass_mark = coalesce($4, pass_mark),
               attempts_allowed = CASE WHEN $5 THEN $6 ELSE attempts_allowed END,
               status = coalesce($7, status),
               updated_at = now()
             WHERE id = $1",
            id,
            title,
            time_limit,
            pass_mark,
            patch.attempts_allowed.is_some(),
            clean_attempts(patch.attempts_allowed.flatten())?,
            patch.status.map(|s| s.as_str())
        )
        .execute(conn)
        .await?;
        Ok(())
    }

    async fn add_question(
        &self,
        conn: &mut PgConnection,
        exam: Uuid,
        question: &QuestionDraft,
    ) -> ApiResult<Uuid> {
        let clean = clean_question("", question)?;
        may_restructure(lock_exam(conn, exam).await?)?;
        let last = sqlx::query!(
            r#"
            SELECT count(*) AS "n!", coalesce(max(position) + 1, 0) AS "next!"
            FROM assessment.questions WHERE exam_id = $1
            "#,
            exam
        )
        .fetch_one(&mut *conn)
        .await?;
        if usize::try_from(last.n).map_err(anyhow::Error::from)? >= QUESTIONS_MAX {
            return Err(ApiError::Conflict(format!(
                "an exam has at most {QUESTIONS_MAX} questions"
            )));
        }
        let id = Uuid::now_v7();
        sqlx::query!(
            "INSERT INTO assessment.questions (id, exam_id, position, text, hint)
             VALUES ($1, $2, $3, $4, $5)",
            id,
            exam,
            last.next,
            clean.text,
            clean.hint
        )
        .execute(&mut *conn)
        .await?;
        insert_options(conn, id, &clean).await?;
        touch_exam(conn, exam).await?;
        Ok(id)
    }

    async fn update_question(
        &self,
        conn: &mut PgConnection,
        exam: Uuid,
        id: Uuid,
        question: &QuestionDraft,
    ) -> ApiResult<()> {
        let clean = clean_question("", question)?;
        let status = lock_exam(conn, exam).await?;
        let changed = sqlx::query!(
            "UPDATE assessment.questions SET text = $3, hint = $4, updated_at = now()
             WHERE id = $1 AND exam_id = $2",
            id,
            exam,
            clean.text,
            clean.hint
        )
        .execute(&mut *conn)
        .await?
        .rows_affected();
        if changed == 0 {
            return Err(ApiError::not_found("question"));
        }
        let existing = sqlx::query_scalar!(
            "SELECT id FROM assessment.options WHERE question_id = $1 ORDER BY position, id",
            id
        )
        .fetch_all(&mut *conn)
        .await?;
        if existing.len() == clean.options.len() {
            // Saved answers point to the options, so an option keeps its id. The key is cleared
            // first: a question never has two right options, not even between two rows.
            sqlx::query!(
                "UPDATE assessment.options SET is_correct = false WHERE question_id = $1 AND is_correct",
                id
            )
            .execute(&mut *conn)
            .await?;
            sqlx::query!(
                "UPDATE assessment.options o SET text = n.text, is_correct = n.place - 1 = $3
                 FROM unnest($1::uuid[], $2::text[]) WITH ORDINALITY AS n (id, text, place)
                 WHERE o.id = n.id",
                &existing,
                &clean.options,
                i64::try_from(clean.correct).map_err(anyhow::Error::from)?
            )
            .execute(&mut *conn)
            .await?;
        } else {
            may_restructure(status)?;
            sqlx::query!("DELETE FROM assessment.options WHERE question_id = $1", id)
                .execute(&mut *conn)
                .await?;
            insert_options(conn, id, &clean).await?;
        }
        touch_exam(conn, exam).await
    }

    async fn delete_question(
        &self,
        conn: &mut PgConnection,
        exam: Uuid,
        id: Uuid,
    ) -> ApiResult<()> {
        may_restructure(lock_exam(conn, exam).await?)?;
        let deleted = sqlx::query!(
            "DELETE FROM assessment.questions WHERE id = $1 AND exam_id = $2",
            id,
            exam
        )
        .execute(&mut *conn)
        .await?
        .rows_affected();
        if deleted == 0 {
            return Err(ApiError::not_found("question"));
        }
        touch_exam(conn, exam).await
    }

    async fn order_questions(
        &self,
        conn: &mut PgConnection,
        exam: Uuid,
        order: &[Uuid],
    ) -> ApiResult<()> {
        lock_exam(conn, exam).await?;
        let mut existing = sqlx::query_scalar!(
            "SELECT id FROM assessment.questions WHERE exam_id = $1",
            exam
        )
        .fetch_all(&mut *conn)
        .await?;
        let mut named = order.to_vec();
        existing.sort_unstable();
        named.sort_unstable();
        if existing != named {
            return Err(ApiError::field(
                "questionIds",
                "mismatch",
                "must name every question of the exam exactly once",
            ));
        }
        sqlx::query!(
            "UPDATE assessment.questions q SET position = n.place - 1, updated_at = now()
             FROM unnest($1::uuid[]) WITH ORDINALITY AS n (id, place)
             WHERE q.id = n.id AND q.position <> n.place - 1",
            order
        )
        .execute(&mut *conn)
        .await?;
        touch_exam(conn, exam).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> QuestionDraft {
        QuestionDraft {
            text: " [SAVOL] ".to_owned(),
            hint: Some("  ".to_owned()),
            options: vec!["a".to_owned(), " b ".to_owned()],
            correct_index: Some(1),
        }
    }

    #[test]
    fn questions_are_cleaned_and_checked() {
        let clean = clean_question("", &draft()).unwrap();
        assert_eq!(clean.text, "[SAVOL]");
        assert_eq!(clean.hint, None);
        assert_eq!(clean.options, ["a", "b"]);
        let refused = |change: fn(&mut QuestionDraft)| {
            let mut draft = draft();
            change(&mut draft);
            clean_question("q.", &draft).is_err()
        };
        assert!(refused(|d| d.text.clear()));
        assert!(refused(|d| d.options.truncate(1)));
        assert!(refused(|d| d.options = vec!["x".to_owned(); 9]));
        assert!(refused(|d| d.options[1] = "a ".to_owned()));
        assert!(refused(|d| d.options[0].clear()));
        assert!(refused(|d| d.correct_index = Some(2)));
        assert!(refused(|d| d.correct_index = None));
    }
}
