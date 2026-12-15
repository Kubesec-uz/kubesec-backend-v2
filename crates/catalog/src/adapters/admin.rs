//! Catalog administration reads.

use platform::vocab::decode;
use uuid::Uuid;

use super::db::PgCatalog;
use super::edit::content_from;
use crate::app::{AdminArticleRow, AdminCourseRow, AdminLessonRow, CatalogAdmin, CourseTexts};
use crate::domain::ContentStatus;

#[async_trait::async_trait]
impl CatalogAdmin for PgCatalog {
    async fn admin_courses(
        &self,
        status: Option<ContentStatus>,
        before: Option<Uuid>,
        fetch: i64,
    ) -> anyhow::Result<Vec<AdminCourseRow>> {
        let rows = sqlx::query!(
            r#"
            SELECT id, slug, code, title, level, price_plan, status, description, updated_at
            FROM catalog.courses
            WHERE ($1::text IS NULL OR status = $1) AND ($2::uuid IS NULL OR id < $2)
            ORDER BY id DESC
            LIMIT $3
            "#,
            status.map(|s| s.as_str()),
            before,
            fetch
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(AdminCourseRow {
                    id: r.id,
                    slug: r.slug,
                    code: r.code,
                    title: r.title,
                    level: u8::try_from(r.level)?,
                    plan: decode(&r.price_plan)?,
                    status: decode(&r.status)?,
                    description: r.description,
                    updated_at: r.updated_at,
                })
            })
            .collect()
    }

    async fn admin_course(&self, id: Uuid) -> anyhow::Result<Option<AdminCourseRow>> {
        let row = sqlx::query!(
            r#"
            SELECT id, slug, code, title, level, price_plan, status, description, updated_at
            FROM catalog.courses WHERE id = $1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| {
            Ok(AdminCourseRow {
                id: r.id,
                slug: r.slug,
                code: r.code,
                title: r.title,
                level: u8::try_from(r.level)?,
                plan: decode(&r.price_plan)?,
                status: decode(&r.status)?,
                description: r.description,
                updated_at: r.updated_at,
            })
        })
        .transpose()
    }

    async fn admin_course_texts(&self, id: Uuid) -> anyhow::Result<Option<CourseTexts>> {
        let row = sqlx::query!(
            r#"
            SELECT tag, cover, blurb, summary, topics, outcomes, authors, has_certificate,
                   featured_rank, published_at
            FROM catalog.courses WHERE id = $1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| {
            Ok(CourseTexts {
                tag: decode(&r.tag)?,
                cover: decode(&r.cover)?,
                blurb: r.blurb,
                summary: r.summary,
                topics: r.topics,
                outcomes: r.outcomes,
                authors: serde_json::from_value(r.authors)?,
                has_certificate: r.has_certificate,
                featured_rank: r.featured_rank,
                published_at: r.published_at,
            })
        })
        .transpose()
    }

    async fn admin_lesson(&self, id: Uuid) -> anyhow::Result<Option<AdminLessonRow>> {
        let row = sqlx::query!(
            r#"
            SELECT id, course_id, module_id, slug, title, short_title, kind, duration_seconds,
                   question_count, lab_template, body
            FROM catalog.lessons WHERE id = $1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| {
            Ok(AdminLessonRow {
                id: r.id,
                course_id: r.course_id,
                module_id: r.module_id,
                slug: r.slug,
                title: r.title,
                short_title: r.short_title,
                content: content_from(
                    &r.kind,
                    r.duration_seconds,
                    r.question_count,
                    r.lab_template,
                    r.body,
                )?,
            })
        })
        .transpose()
    }

    async fn admin_articles(&self) -> anyhow::Result<Vec<AdminArticleRow>> {
        let rows = sqlx::query!(
            r#"
            SELECT id, slug, title, tag, author_name, status, published_at
            FROM catalog.articles
            ORDER BY coalesce(published_at, created_at) DESC, id DESC
            "#
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(AdminArticleRow {
                    id: r.id,
                    slug: r.slug,
                    title: r.title,
                    tag: decode(&r.tag)?,
                    author_name: r.author_name,
                    status: decode(&r.status)?,
                    published_at: r.published_at,
                })
            })
            .collect()
    }
}
