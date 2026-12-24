//! Test fixtures (feature `test-support`): inserts catalog content with neutral placeholder text.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::domain::{ContentStatus, LessonKind};
use platform::vocab::Plan;

/// A lesson to insert.
#[derive(Debug, Clone)]
pub struct NewLesson {
    /// Slug.
    pub slug: String,
    /// Kind.
    pub kind: LessonKind,
    /// Video length.
    pub duration_seconds: Option<i32>,
    /// Question count.
    pub question_count: Option<i32>,
}

impl NewLesson {
    /// A lesson of `kind` with sensible placeholder facts.
    pub fn new(slug: &str, kind: LessonKind) -> Self {
        Self {
            slug: slug.to_owned(),
            kind,
            duration_seconds: (kind == LessonKind::Video).then_some(300),
            question_count: (kind == LessonKind::Quiz).then_some(10),
        }
    }
}

/// A course to insert.
#[derive(Debug, Clone)]
pub struct NewCourse {
    /// Slug (also used to derive code and title).
    pub slug: String,
    /// Level 1–3.
    pub level: i16,
    /// Plan.
    pub plan: Plan,
    /// Status.
    pub status: ContentStatus,
    /// Featured rank.
    pub featured_rank: Option<i32>,
    /// Modules with their lessons.
    pub modules: Vec<Vec<NewLesson>>,
}

impl NewCourse {
    /// A published free course with two modules: video + text, then lab + quiz.
    pub fn sample(slug: &str) -> Self {
        Self {
            slug: slug.to_owned(),
            level: 1,
            plan: Plan::Free,
            status: ContentStatus::Published,
            featured_rank: None,
            modules: vec![
                vec![
                    NewLesson::new("intro", LessonKind::Video),
                    NewLesson::new("reading", LessonKind::Text),
                ],
                vec![
                    NewLesson::new("lab-01", LessonKind::Lab),
                    NewLesson::new("quiz-01", LessonKind::Quiz),
                ],
            ],
        }
    }

    /// Sets the plan.
    pub fn plan(mut self, plan: Plan) -> Self {
        self.plan = plan;
        self
    }

    /// Sets the status.
    pub fn status(mut self, status: ContentStatus) -> Self {
        self.status = status;
        self
    }

    /// Sets the level.
    pub fn level(mut self, level: i16) -> Self {
        self.level = level;
        self
    }

    /// Sets the featured rank.
    pub fn featured(mut self, rank: i32) -> Self {
        self.featured_rank = Some(rank);
        self
    }
}

/// Ids of an inserted course.
#[derive(Debug, Clone)]
pub struct CreatedCourse {
    /// Course id.
    pub id: Uuid,
    /// Module ids in order.
    pub module_ids: Vec<Uuid>,
    /// Lesson ids in course order.
    pub lesson_ids: Vec<Uuid>,
}

/// Inserts a course with its modules and lessons.
pub async fn insert_course(pool: &PgPool, course: &NewCourse) -> CreatedCourse {
    let id = Uuid::now_v7();
    let code = format!("TST-{}", &id.simple().to_string()[24..]);
    sqlx::query(
        "INSERT INTO catalog.courses (id, slug, code, title, level, tag, cover, blurb, summary, \
         description, topics, outcomes, authors, status, price_plan, featured_rank, published_at) \
         VALUES ($1, $2, $3, $4, $5, 'practical', 'navy', '[TAVSIF]', '[XULOSA]', '[MATN]', \
         ARRAY['[MAVZU]'], ARRAY['[NATIJA]'], $6, $7, $8, $9, now())",
    )
    .bind(id)
    .bind(&course.slug)
    .bind(&code)
    .bind(format!("[KURS] {}", course.slug))
    .bind(course.level)
    .bind(json!([{"name": "[MUALLIF]", "role": "[LAVOZIM]"}]))
    .bind(course.status.as_str())
    .bind(course.plan.as_str())
    .bind(course.featured_rank)
    .execute(pool)
    .await
    .expect("insert course");
    let mut module_ids = Vec::new();
    let mut lesson_ids = Vec::new();
    for (m, lessons) in course.modules.iter().enumerate() {
        let module_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO catalog.modules (id, course_id, position, title) VALUES ($1, $2, $3, $4)",
        )
        .bind(module_id)
        .bind(id)
        .bind(i32::try_from(m).unwrap())
        .bind(format!("[MODUL] {}", m + 1))
        .execute(pool)
        .await
        .expect("insert module");
        module_ids.push(module_id);
        for (l, lesson) in lessons.iter().enumerate() {
            let lesson_id = Uuid::now_v7();
            let body = match lesson.kind {
                LessonKind::Lab => Some(json!({
                    "name": "[LAB]",
                    "description": "[VAZIFA]",
                    "steps": [{"text": "[QADAM]", "command": "kubectl get pods"}],
                    "hint": "[MASLAHAT]",
                    "files": [{"name": "pod.yaml", "content": "apiVersion: v1\n"}]
                })),
                LessonKind::Text => Some(json!({
                    "blocks": [{"type": "h2", "id": "a", "text": "[SARLAVHA]"},
                               {"type": "p", "content": ["[MATN]"]}]
                })),
                _ => None,
            };
            sqlx::query(
                "INSERT INTO catalog.lessons (id, course_id, module_id, slug, kind, position, \
                 title, duration_seconds, question_count, lab_template, body) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
            )
            .bind(lesson_id)
            .bind(id)
            .bind(module_id)
            .bind(&lesson.slug)
            .bind(lesson.kind.as_str())
            .bind(i32::try_from(l).unwrap())
            .bind(format!("[DARS] {}", lesson.slug))
            .bind(lesson.duration_seconds)
            .bind(lesson.question_count)
            .bind((lesson.kind == LessonKind::Lab).then_some("pod-security"))
            .bind(body)
            .execute(pool)
            .await
            .expect("insert lesson");
            lesson_ids.push(lesson_id);
        }
    }
    migrate_legacy_content(pool).await;
    CreatedCourse {
        id,
        module_ids,
        lesson_ids,
    }
}

/// Copies what a test wrote the old way (`lessons.title` and `body`, `lesson_translations`,
/// `doc_groups`, `docs_pages`) into the revisions readers get (D-240), as the migration did for
/// the content that existed. It adds only what is missing; [`insert_course`] calls it.
pub async fn migrate_legacy_content(pool: &PgPool) {
    sqlx::query("SELECT catalog.migrate_legacy_content()")
        .execute(pool)
        .await
        .expect("migrate legacy content");
}
