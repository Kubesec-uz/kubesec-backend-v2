//! Test fixtures (feature `test-support`): exams with placeholder questions.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use sqlx::PgPool;
use uuid::Uuid;

/// Ids of an inserted exam: questions in order, each with its options (correct one first).
#[derive(Debug, Clone)]
pub struct CreatedExam {
    /// Exam id.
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
    let mut out = Vec::new();
    for q in 0..questions {
        let qid = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO assessment.questions (id, exam_id, position, text, hint) \
             VALUES ($1, $2, $3, '[SAVOL]', '[MASLAHAT]')",
        )
        .bind(qid)
        .bind(id)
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
    CreatedExam { id, questions: out }
}
