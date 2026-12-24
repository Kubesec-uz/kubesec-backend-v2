//! Catalog administration reads.

use platform::vocab::decode;
use time::OffsetDateTime;
use uuid::Uuid;

use super::db::PgCatalog;
use super::edit::content_from;
use crate::app::{
    AdminArticleDetailRow, AdminArticleRow, AdminCourseRow, AdminLessonRow, CatalogAdmin,
    CourseTexts, TranslationKindCounts,
};
use crate::blocks::{PageBlock, legacy_blocks};
use crate::domain::{ContentStatus, LessonContent, LessonKind, effective_article_status};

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
            SELECT l.id, l.course_id, l.module_id, l.slug, coalesce(r.title, l.title) AS "title!",
                   r.meta ->> 'shortTitle' AS short_title, l.kind, l.duration_seconds,
                   l.question_count, l.lab_template, l.body, r.blocks AS "blocks?"
            FROM catalog.lessons l
            LEFT JOIN LATERAL (
                SELECT title, meta, blocks FROM catalog.content_revisions
                WHERE owner_kind = 'lesson' AND owner_id = l.id AND locale = 'uz'
                  AND state <> 'superseded'
                ORDER BY (state = 'published') DESC LIMIT 1) r ON true
            WHERE l.id = $1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?;
        let Some(r) = row else {
            return Ok(None);
        };
        // A text lesson's blocks are its Uzbek revision's, as far as the blocks of this
        // editor can say them (D-240).
        let mut content = match r.blocks {
            Some(blocks) if r.kind == LessonKind::Text.as_str() => LessonContent::Text {
                blocks: legacy_blocks(&serde_json::from_value::<Vec<PageBlock>>(blocks)?),
            },
            _ => content_from(
                &r.kind,
                r.duration_seconds,
                r.question_count,
                r.lab_template,
                r.body,
            )?,
        };
        if let LessonContent::Visual { visual_id } = &mut content {
            *visual_id = super::visual::lesson_visual_id(&self.pool, id).await?;
        }
        Ok(Some(AdminLessonRow {
            id: r.id,
            course_id: r.course_id,
            module_id: r.module_id,
            slug: r.slug,
            title: r.title,
            short_title: r.short_title,
            content,
        }))
    }

    async fn admin_articles(&self) -> anyhow::Result<Vec<AdminArticleRow>> {
        let now = OffsetDateTime::now_utc();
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
                    status: effective_article_status(decode(&r.status)?, r.published_at, now),
                    published_at: r.published_at,
                })
            })
            .collect()
    }

    async fn admin_article(&self, id: Uuid) -> anyhow::Result<Option<AdminArticleDetailRow>> {
        let row = sqlx::query!(
            r#"
            SELECT id, slug, title, tag, author_name, status, published_at, excerpt, blocks,
                   read_minutes
            FROM catalog.articles WHERE id = $1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| {
            let now = OffsetDateTime::now_utc();
            Ok(AdminArticleDetailRow {
                article: AdminArticleRow {
                    id: r.id,
                    slug: r.slug,
                    title: r.title,
                    tag: decode(&r.tag)?,
                    author_name: r.author_name,
                    status: effective_article_status(decode(&r.status)?, r.published_at, now),
                    published_at: r.published_at,
                },
                excerpt: r.excerpt,
                blocks: serde_json::from_value(r.blocks)?,
                read_minutes: r.read_minutes,
            })
        })
        .transpose()
    }

    async fn translation_counts(&self) -> anyhow::Result<Vec<TranslationKindCounts>> {
        self.count_translations().await
    }
}
