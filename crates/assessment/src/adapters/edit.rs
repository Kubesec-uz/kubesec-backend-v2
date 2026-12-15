//! Editing of quizzes and exams (admin module).

use platform::error::{ApiError, ApiResult};
use platform::input::{range, text};
use sqlx::PgConnection;
use uuid::Uuid;

use super::db::PgAssessment;
use crate::app::{AssessmentEditor, QuestionDraft};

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
