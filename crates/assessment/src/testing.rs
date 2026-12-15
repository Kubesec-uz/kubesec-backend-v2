//! Test fixtures (feature `test-support`): exams with placeholder questions.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use sqlx::PgPool;
use uuid::Uuid;

/// Ids of an inserted exam or quiz: questions in order, each with its options (correct one first).
#[derive(Debug, Clone)]
pub struct CreatedExam {
    /// Exam or quiz id.
    pub id: Uuid,
    /// `(question id, [correct option, wrong option, wrong option])` in order.
    pub questions: Vec<(Uuid, Vec<Uuid>)>,
}

impl CreatedExam {
    /// The correct option of question `i`.
    pub fn right(&self, i: usize) -> (Uuid, Uuid) {
        (self.questions[i].0, self.questions[i].1[0])
    }

    /// A wrong option of question `i`.
    pub fn wrong(&self, i: usize) -> (Uuid, Uuid) {
        (self.questions[i].0, self.questions[i].1[1])
    }
}

/// Inserts a published exam for `course` with `questions` questions of three options each.
pub async fn insert_exam(
    pool: &PgPool,
    course: Uuid,
    questions: usize,
    pass_mark: i32,
    attempts_allowed: Option<i32>,
    time_limit_seconds: i32,
) -> CreatedExam {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO assessment.exams (id, course_id, title, time_limit_seconds, pass_mark, \
         attempts_allowed, status) VALUES ($1, $2, '[IMTIHON]', $3, $4, $5, 'published')",
    )
    .bind(id)
    .bind(course)
    .bind(time_limit_seconds)
    .bind(pass_mark)
    .bind(attempts_allowed)
    .execute(pool)
    .await
    .expect("insert exam");
    let questions = insert_questions(pool, "exam_id", id, questions).await;
    CreatedExam { id, questions }
}

/// Inserts the quiz of a quiz lesson with `questions` questions of three options each.
pub async fn insert_quiz(
    pool: &PgPool,
    lesson: Uuid,
    questions: usize,
    pass_mark: i32,
) -> CreatedExam {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO assessment.quizzes (id, lesson_id, pass_mark) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(lesson)
        .bind(pass_mark)
        .execute(pool)
        .await
        .expect("insert quiz");
    let questions = insert_questions(pool, "quiz_id", id, questions).await;
    CreatedExam { id, questions }
}

/// Questions of the owner named by `column` (`exam_id` or `quiz_id`).
async fn insert_questions(
    pool: &PgPool,
    column: &str,
    owner: Uuid,
    questions: usize,
) -> Vec<(Uuid, Vec<Uuid>)> {
    let insert = format!(
        "INSERT INTO assessment.questions (id, {column}, position, text, hint) \
         VALUES ($1, $2, $3, '[SAVOL]', '[MASLAHAT]')"
    );
    let mut out = Vec::new();
    for q in 0..questions {
        let qid = Uuid::now_v7();
        sqlx::query(sqlx::AssertSqlSafe(insert.clone()))
            .bind(qid)
            .bind(owner)
            .bind(i32::try_from(q).unwrap())
            .execute(pool)
            .await
            .expect("insert question");
        let mut options = Vec::new();
        for o in 0..3 {
            let oid = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO assessment.options (id, question_id, position, text, is_correct) \
                 VALUES ($1, $2, $3, '[JAVOB]', $4)",
            )
            .bind(oid)
            .bind(qid)
            .bind(o)
            .bind(o == 0)
            .execute(pool)
            .await
            .expect("insert option");
            options.push(oid);
        }
        out.push((qid, options));
    }
    out
}
