//! Assessment administration reads.

use platform::vocab::decode;
use uuid::Uuid;

use super::db::PgAssessment;
use crate::app::{AdminExam, AdminQuestion, AssessmentAdmin};

#[async_trait::async_trait]
impl AssessmentAdmin for PgAssessment {
    async fn admin_exams(&self) -> anyhow::Result<Vec<AdminExam>> {
        let rows = sqlx::query!(
            r#"
            SELECT e.id, e.course_id, e.title, e.pass_mark, e.time_limit_seconds,
                   e.attempts_allowed, e.status,
                   (SELECT count(*) FROM assessment.questions q WHERE q.exam_id = e.id) AS "questions!"
            FROM assessment.exams e
            ORDER BY e.title, e.id
            "#
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(AdminExam {
                    id: r.id,
                    course_id: r.course_id,
                    title: r.title,
                    questions: r.questions,
                    pass_mark: r.pass_mark,
                    time_limit_seconds: r.time_limit_seconds,
                    attempts_allowed: r.attempts_allowed,
                    status: decode(&r.status)?,
                })
            })
            .collect()
    }

    async fn admin_exam(
        &self,
        id: Uuid,
    ) -> anyhow::Result<Option<(AdminExam, Vec<AdminQuestion>)>> {
        let Some(exam) = self.admin_exams().await?.into_iter().find(|e| e.id == id) else {
            return Ok(None);
        };
        let rows = sqlx::query!(
            r#"
            SELECT q.id, q.position, q.text, o.text AS "option?", o.is_correct AS "is_correct?"
            FROM assessment.questions q
            LEFT JOIN assessment.options o ON o.question_id = q.id
            WHERE q.exam_id = $1
            ORDER BY q.position, o.position
            "#,
            id
        )
        .fetch_all(&self.pool)
        .await?;
        let mut questions: Vec<AdminQuestion> = Vec::new();
        for row in rows {
            if questions.last().is_none_or(|q| q.id != row.id) {
                questions.push(AdminQuestion {
                    id: row.id,
                    position: row.position,
                    text: row.text.clone(),
                    options: Vec::new(),
                    correct_index: None,
                });
            }
            if let (Some(question), Some(option)) = (questions.last_mut(), row.option) {
                if row.is_correct == Some(true) {
                    question.correct_index = Some(question.options.len());
                }
                question.options.push(option);
            }
        }
        Ok(Some((exam, questions)))
    }
}
