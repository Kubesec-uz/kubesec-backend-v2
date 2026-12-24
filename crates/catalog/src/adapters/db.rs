//! PostgreSQL access to the `catalog` schema.

use std::collections::HashMap;

use platform::i18n::Locale;
use platform::vocab::{Plan, decode};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::app::{
    CatalogQueries, CourseLab, CourseOutline, CourseSummary, LabContent, LessonBody, LessonOutline,
    ModuleOutline,
};
use crate::blocks::{PageBlock, legacy_blocks};
use crate::domain::{
    ArticleBlock, ArticleTag, ContentStatus, CourseTag, Cover, LabBody, LessonKind, PathKind,
    TextLocale, level_from_db,
};

/// Rank used for courses without a featured rank, so they sort after featured ones.
pub(crate) const UNRANKED: i32 = i32::MAX;

/// Catalog storage.
#[derive(Debug, Clone)]
pub struct PgCatalog {
    pub(crate) pool: PgPool,
    /// Visual lessons, for the lessons of courses that show one (step 21).
    pub(crate) visuals: super::visual::Visuals,
}

impl PgCatalog {
    /// Storage over the shared pool.
    pub fn new(pool: PgPool) -> Self {
        Self {
            visuals: super::visual::Visuals::new(pool.clone()),
            pool,
        }
    }

    /// Adds the lab templates, for the lab a visual lesson offers (`Visuals::with_labs`).
    #[must_use]
    pub fn with_visual_labs(
        mut self,
        labs: std::sync::Arc<dyn crate::app::visual::VisualLabs>,
    ) -> Self {
        self.visuals = self.visuals.with_labs(Some(labs));
        self
    }
}

/// Filters of the public course list.
#[derive(Debug, Clone, Default)]
pub(crate) struct CourseFilter {
    pub level: Option<i16>,
    pub tag: Option<CourseTag>,
    pub plan: Option<Plan>,
    pub track: Option<String>,
    pub cert: Option<String>,
    pub q: Option<String>,
    pub featured: bool,
    pub after: Option<(i32, Uuid)>,
    pub fetch: i64,
    /// The reader's language.
    pub locale: Locale,
}

/// A catalog card row.
#[derive(Debug, Clone)]
pub(crate) struct CardRow {
    pub id: Uuid,
    pub slug: String,
    pub code: String,
    pub title: String,
    pub level: u8,
    pub tag: CourseTag,
    pub cover: Cover,
    pub blurb: String,
    pub plan: Plan,
    pub author: Option<String>,
    pub video_seconds: i64,
    pub rank: i32,
    pub text: TextLocale,
}

/// Course page fields not in the outline.
#[derive(Debug, Clone)]
pub(crate) struct CoursePage {
    pub outline: CourseOutline,
    pub tag: CourseTag,
    pub summary: String,
    pub description: String,
    pub topics: Vec<String>,
    pub outcomes: Vec<String>,
    pub authors: serde_json::Value,
}

#[derive(Debug, Clone)]
pub(crate) struct PathRow {
    pub id: Uuid,
    pub slug: String,
    pub kind: PathKind,
    pub title: String,
    pub level: u8,
    pub description: String,
    pub course_slug: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct ArticleRow {
    pub id: Uuid,
    pub slug: String,
    pub tag: ArticleTag,
    pub title: String,
    pub excerpt: String,
    pub author_name: String,
    pub published_at: OffsetDateTime,
    pub read_minutes: i32,
    pub blocks: Vec<ArticleBlock>,
}

/// Escapes `%`, `_` and `\` for a `LIKE … ESCAPE '\'` pattern and wraps it in `%…%`.
pub(crate) fn contains_pattern(q: &str) -> String {
    let mut out = String::with_capacity(q.len() + 2);
    out.push('%');
    for c in q.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

impl PgCatalog {
    pub(crate) async fn list_cards(&self, f: &CourseFilter) -> anyhow::Result<Vec<CardRow>> {
        let pattern = f.q.as_deref().map(contains_pattern);
        let (after_rank, after_id) = f.after.map_or((None, None), |(r, id)| (Some(r), Some(id)));
        let rows = sqlx::query!(
            r#"
            SELECT c.id, c.slug, c.code, coalesce(tr.title, c.title) AS "title!", c.level, c.tag,
                   c.cover, coalesce(tr.blurb, c.blurb) AS "blurb!", c.price_plan,
                   coalesce(tr.authors, c.authors) -> 0 ->> 'name' AS author,
                   (SELECT coalesce(sum(l.duration_seconds), 0) FROM catalog.lessons l
                    WHERE l.course_id = c.id AND EXISTS (
                       SELECT 1 FROM catalog.content_revisions r
                       WHERE r.owner_kind = 'lesson' AND r.owner_id = l.id AND r.locale = 'uz'
                         AND r.state = 'published')) AS "video_seconds!",
                   coalesce(c.featured_rank, $9) AS "rank!",
                   tr.course_id IS NOT NULL AS "translated!"
            FROM catalog.courses c
            LEFT JOIN catalog.course_translations tr
              ON tr.course_id = c.id AND tr.locale = $12 AND tr.status = 'reviewed'
            WHERE c.status = 'published'
              AND ($1::smallint IS NULL OR c.level = $1)
              AND ($2::text IS NULL OR c.tag = $2)
              AND ($3::text IS NULL OR c.price_plan = $3)
              AND ($4::text IS NULL OR EXISTS (
                    SELECT 1 FROM catalog.course_tags t
                    WHERE t.course_id = c.id AND t.kind = 'track' AND t.value = $4))
              AND ($5::text IS NULL OR EXISTS (
                    SELECT 1 FROM catalog.course_tags t
                    WHERE t.course_id = c.id AND t.kind = 'cert' AND t.value = $5))
              AND ($6::text IS NULL OR c.title ILIKE $6 ESCAPE '\' OR tr.title ILIKE $6 ESCAPE '\'
                   OR c.code ILIKE $6 ESCAPE '\')
              AND (NOT $7::bool OR c.featured_rank IS NOT NULL)
              AND ($8::int IS NULL OR (coalesce(c.featured_rank, $9), c.id) > ($8, $10::uuid))
            ORDER BY coalesce(c.featured_rank, $9), c.id
            LIMIT $11
            "#,
            f.level,
            f.tag.map(|t| t.as_str()),
            f.plan.map(|p| p.as_str()),
            f.track.as_deref(),
            f.cert.as_deref(),
            pattern.as_deref(),
            f.featured,
            after_rank,
            UNRANKED,
            after_id,
            f.fetch,
            f.locale.as_str(),
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(CardRow {
                    id: r.id,
                    slug: r.slug,
                    code: r.code,
                    title: r.title,
                    level: level_from_db(r.level)?,
                    tag: decode(&r.tag)?,
                    cover: decode(&r.cover)?,
                    blurb: r.blurb,
                    plan: decode(&r.price_plan)?,
                    author: r.author,
                    video_seconds: r.video_seconds,
                    rank: r.rank,
                    text: TextLocale::served(f.locale, r.translated),
                })
            })
            .collect()
    }

    /// A course with its outline and page texts. The course's and each module's texts are the
    /// reviewed `locale` translation when there is one, else the Uzbek source (D-211); a lesson's
    /// are its revision published in `locale`, else the Uzbek one (D-240). Only lessons whose
    /// Uzbek revision is published are in it, unless `editing`: then every lesson is, an
    /// unpublished one under the title of its Uzbek draft.
    async fn outline_where(
        &self,
        id: Option<Uuid>,
        slug: Option<&str>,
        locale: Locale,
        editing: bool,
    ) -> anyhow::Result<Option<(CourseOutline, PageExtra)>> {
        let Some(c) = sqlx::query!(
            r#"
            SELECT c.id, c.slug, c.code, coalesce(t.title, c.title) AS "title!", c.level, c.tag,
                   c.cover, c.status, c.price_plan, c.has_certificate,
                   coalesce(t.summary, c.summary) AS "summary!",
                   coalesce(t.description, c.description) AS "description!",
                   coalesce(t.topics, c.topics) AS "topics!",
                   coalesce(t.outcomes, c.outcomes) AS "outcomes!",
                   coalesce(t.authors, c.authors) AS "authors!",
                   t.course_id IS NOT NULL AS "translated!"
            FROM catalog.courses c
            LEFT JOIN catalog.course_translations t
              ON t.course_id = c.id AND t.locale = $3 AND t.status = 'reviewed'
            WHERE ($1::uuid IS NULL OR c.id = $1) AND ($2::text IS NULL OR c.slug = $2)
            "#,
            id,
            slug,
            locale.as_str(),
        )
        .fetch_optional(&self.pool)
        .await?
        else {
            return Ok(None);
        };
        let modules = sqlx::query!(
            r#"
            SELECT m.id, coalesce(t.title, m.title) AS "title!",
                   t.module_id IS NOT NULL AS "translated!"
            FROM catalog.modules m
            LEFT JOIN catalog.module_translations t
              ON t.module_id = m.id AND t.locale = $2 AND t.status = 'reviewed'
            WHERE m.course_id = $1
            ORDER BY m.position, m.id
            "#,
            c.id,
            locale.as_str(),
        )
        .fetch_all(&self.pool)
        .await?;
        let lessons = sqlx::query!(
            r#"
            SELECT l.id, l.module_id, l.slug, l.kind,
                   coalesce(t.title, u.title, w.title, l.title) AS "title!",
                   coalesce(t.meta, u.meta, w.meta) ->> 'shortTitle' AS short_title,
                   l.duration_seconds, l.question_count,
                   t.id IS NOT NULL AS "translated!"
            FROM catalog.lessons l
            LEFT JOIN catalog.content_revisions u ON u.owner_kind = 'lesson'
              AND u.owner_id = l.id AND u.locale = 'uz' AND u.state = 'published'
            LEFT JOIN catalog.content_revisions t ON t.owner_kind = 'lesson'
              AND t.owner_id = l.id AND t.locale = $2 AND t.state = 'published'
              AND $2 <> 'uz' AND u.id IS NOT NULL
            LEFT JOIN catalog.content_revisions w ON w.owner_kind = 'lesson'
              AND w.owner_id = l.id AND w.locale = 'uz' AND w.state IN ('draft', 'submitted')
              AND $3
            WHERE l.course_id = $1 AND (u.id IS NOT NULL OR $3)
            ORDER BY l.position, l.id
            "#,
            c.id,
            locale.as_str(),
            editing,
        )
        .fetch_all(&self.pool)
        .await?;
        let mut by_module: HashMap<Uuid, Vec<LessonOutline>> = HashMap::new();
        for l in lessons {
            let text = TextLocale::served(locale, l.translated);
            by_module
                .entry(l.module_id)
                .or_default()
                .push(LessonOutline {
                    id: l.id,
                    slug: l.slug,
                    kind: decode::<LessonKind>(&l.kind)?,
                    title: l.title,
                    short: l.short_title,
                    duration_seconds: l.duration_seconds,
                    question_count: l.question_count,
                    locale: text.locale,
                    locale_fallback: text.fallback,
                });
        }
        let outline = CourseOutline {
            id: c.id,
            slug: c.slug,
            code: c.code,
            title: c.title,
            level: level_from_db(c.level)?,
            plan: decode(&c.price_plan)?,
            cover: decode(&c.cover)?,
            status: decode(&c.status)?,
            has_certificate: c.has_certificate,
            text: TextLocale::served(locale, c.translated),
            modules: modules
                .into_iter()
                .map(|m| {
                    let text = TextLocale::served(locale, m.translated);
                    ModuleOutline {
                        lessons: by_module.remove(&m.id).unwrap_or_default(),
                        id: m.id,
                        title: m.title,
                        locale: text.locale,
                        locale_fallback: text.fallback,
                    }
                })
                .collect(),
        };
        let extra = PageExtra {
            tag: decode(&c.tag)?,
            summary: c.summary,
            description: c.description,
            topics: c.topics,
            outcomes: c.outcomes,
            authors: c.authors,
        };
        Ok(Some((outline, extra)))
    }

    pub(crate) async fn course_page(
        &self,
        slug: &str,
        locale: Locale,
    ) -> anyhow::Result<Option<CoursePage>> {
        Ok(self
            .outline_where(None, Some(slug), locale, false)
            .await?
            .map(|(outline, extra)| CoursePage {
                outline,
                tag: extra.tag,
                summary: extra.summary,
                description: extra.description,
                topics: extra.topics,
                outcomes: extra.outcomes,
                authors: extra.authors,
            }))
    }

    pub(crate) async fn paths(&self, kind: Option<PathKind>) -> anyhow::Result<Vec<PathRow>> {
        let rows = sqlx::query!(
            r#"
            SELECT p.id, p.slug, p.kind, p.title, p.level, p.description,
                   (SELECT c.slug FROM catalog.path_items i
                      JOIN catalog.courses c ON c.id = i.course_id AND c.status = 'published'
                     WHERE i.path_id = p.id ORDER BY i.position LIMIT 1) AS course_slug
            FROM catalog.paths p
            WHERE p.status = 'published' AND ($1::text IS NULL OR p.kind = $1)
            ORDER BY p.position, p.id
            "#,
            kind.map(|k| k.as_str()),
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(PathRow {
                    id: r.id,
                    slug: r.slug,
                    kind: decode(&r.kind)?,
                    title: r.title,
                    level: level_from_db(r.level)?,
                    description: r.description,
                    course_slug: r.course_slug,
                })
            })
            .collect()
    }

    pub(crate) async fn article_cards(
        &self,
        tag: Option<ArticleTag>,
        after: Option<(OffsetDateTime, Uuid)>,
        fetch: i64,
    ) -> anyhow::Result<Vec<ArticleRow>> {
        let (after_at, after_id) = after.map_or((None, None), |(at, id)| (Some(at), Some(id)));
        let rows = sqlx::query!(
            r#"
            SELECT id, slug, tag, title, excerpt, author_name, read_minutes,
                   published_at AS "published_at!"
            FROM catalog.articles
            WHERE status <> 'draft' AND published_at IS NOT NULL AND published_at <= now()
              AND ($1::text IS NULL OR tag = $1)
              AND ($2::timestamptz IS NULL OR (published_at, id) < ($2, $3::uuid))
            ORDER BY published_at DESC, id DESC
            LIMIT $4
            "#,
            tag.map(|t| t.as_str()),
            after_at,
            after_id,
            fetch,
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(ArticleRow {
                    id: r.id,
                    slug: r.slug,
                    tag: decode(&r.tag)?,
                    title: r.title,
                    excerpt: r.excerpt,
                    author_name: r.author_name,
                    published_at: r.published_at,
                    read_minutes: r.read_minutes,
                    blocks: Vec::new(),
                })
            })
            .collect()
    }

    pub(crate) async fn article(&self, slug: &str) -> anyhow::Result<Option<ArticleRow>> {
        let row = sqlx::query!(
            r#"
            SELECT id, slug, tag, title, excerpt, author_name, read_minutes, blocks,
                   published_at AS "published_at!"
            FROM catalog.articles
            WHERE slug = $1 AND status <> 'draft'
              AND published_at IS NOT NULL AND published_at <= now()
            "#,
            slug,
        )
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| {
            Ok(ArticleRow {
                id: r.id,
                slug: r.slug,
                tag: decode(&r.tag)?,
                title: r.title,
                excerpt: r.excerpt,
                author_name: r.author_name,
                published_at: r.published_at,
                read_minutes: r.read_minutes,
                blocks: serde_json::from_value(r.blocks)?,
            })
        })
        .transpose()
    }
}

#[derive(Debug)]
struct PageExtra {
    tag: CourseTag,
    summary: String,
    description: String,
    topics: Vec<String>,
    outcomes: Vec<String>,
    authors: serde_json::Value,
}

fn summary_from(
    (id, slug, code, title): (Uuid, String, String, String),
    level: i16,
    plan: &str,
    status: &str,
    author: Option<String>,
    lessons: i64,
    text: TextLocale,
) -> anyhow::Result<CourseSummary> {
    Ok(CourseSummary {
        author,
        lessons,
        text,
        id,
        slug,
        code,
        title,
        level: level_from_db(level)?,
        plan: decode(plan)?,
        status: decode::<ContentStatus>(status)?,
    })
}

#[async_trait::async_trait]
impl CatalogQueries for PgCatalog {
    async fn course_by_slug_in(
        &self,
        slug: &str,
        locale: Locale,
    ) -> anyhow::Result<Option<CourseOutline>> {
        Ok(self
            .outline_where(None, Some(slug), locale, false)
            .await?
            .map(|(o, _)| o))
    }

    async fn course_by_id_in(
        &self,
        id: Uuid,
        locale: Locale,
    ) -> anyhow::Result<Option<CourseOutline>> {
        Ok(self
            .outline_where(Some(id), None, locale, false)
            .await?
            .map(|(o, _)| o))
    }

    async fn course_for_editing(&self, id: Uuid) -> anyhow::Result<Option<CourseOutline>> {
        Ok(self
            .outline_where(Some(id), None, Locale::Uz, true)
            .await?
            .map(|(o, _)| o))
    }

    async fn course_summaries_in(
        &self,
        ids: &[Uuid],
        locale: Locale,
    ) -> anyhow::Result<Vec<CourseSummary>> {
        let rows = sqlx::query!(
            r#"
            SELECT c.id, c.slug, c.code, coalesce(t.title, c.title) AS "title!", c.level,
                   c.price_plan, c.status,
                   coalesce(t.authors, c.authors) -> 0 ->> 'name' AS author,
                   (SELECT count(*) FROM catalog.lessons l
                    WHERE l.course_id = c.id AND EXISTS (
                       SELECT 1 FROM catalog.content_revisions r
                       WHERE r.owner_kind = 'lesson' AND r.owner_id = l.id AND r.locale = 'uz'
                         AND r.state = 'published')) AS "lessons!",
                   t.course_id IS NOT NULL AS "translated!"
            FROM catalog.courses c
            LEFT JOIN catalog.course_translations t
              ON t.course_id = c.id AND t.locale = $2 AND t.status = 'reviewed'
            WHERE c.id = ANY($1)
            "#,
            ids,
            locale.as_str(),
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                summary_from(
                    (r.id, r.slug, r.code, r.title),
                    r.level,
                    &r.price_plan,
                    &r.status,
                    r.author,
                    r.lessons,
                    TextLocale::served(locale, r.translated),
                )
            })
            .collect()
    }

    async fn published_courses_in(
        &self,
        limit: i64,
        locale: Locale,
    ) -> anyhow::Result<Vec<CourseSummary>> {
        let rows = sqlx::query!(
            r#"
            SELECT c.id, c.slug, c.code, coalesce(t.title, c.title) AS "title!", c.level,
                   c.price_plan, c.status,
                   coalesce(t.authors, c.authors) -> 0 ->> 'name' AS author,
                   (SELECT count(*) FROM catalog.lessons l
                    WHERE l.course_id = c.id AND EXISTS (
                       SELECT 1 FROM catalog.content_revisions r
                       WHERE r.owner_kind = 'lesson' AND r.owner_id = l.id AND r.locale = 'uz'
                         AND r.state = 'published')) AS "lessons!",
                   t.course_id IS NOT NULL AS "translated!"
            FROM catalog.courses c
            LEFT JOIN catalog.course_translations t
              ON t.course_id = c.id AND t.locale = $3 AND t.status = 'reviewed'
            WHERE c.status = 'published'
            ORDER BY coalesce(c.featured_rank, $1), c.id
            LIMIT $2
            "#,
            UNRANKED,
            limit,
            locale.as_str(),
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                summary_from(
                    (r.id, r.slug, r.code, r.title),
                    r.level,
                    &r.price_plan,
                    &r.status,
                    r.author,
                    r.lessons,
                    TextLocale::served(locale, r.translated),
                )
            })
            .collect()
    }

    async fn lab_in(
        &self,
        course_slug: &str,
        lab_slug: &str,
        locale: Locale,
    ) -> anyhow::Result<Option<LabContent>> {
        let Some(course) = self.course_by_slug_in(course_slug, locale).await? else {
            return Ok(None);
        };
        let Some((_, lesson)) = course
            .lessons()
            .find(|(_, l)| l.slug == lab_slug && l.kind == LessonKind::Lab)
        else {
            return Ok(None);
        };
        // The body in the language of the lesson's title: its reviewed translation, if any.
        let row = sqlx::query!(
            r#"
            SELECT l.lab_template,
                   CASE WHEN t.lesson_id IS NULL THEN l.body ELSE t.body END AS body
            FROM catalog.lessons l
            LEFT JOIN catalog.lesson_translations t
              ON t.lesson_id = l.id AND t.locale = $2 AND t.status = 'reviewed'
            WHERE l.id = $1
            "#,
            lesson.id,
            lesson.locale.as_str(),
        )
        .fetch_one(&self.pool)
        .await?;
        let body: LabBody = match row.body {
            Some(value) => serde_json::from_value(value)?,
            None => LabBody::default(),
        };
        Ok(Some(LabContent::from_body(
            &course,
            lesson,
            row.lab_template,
            body,
        )))
    }

    async fn published_course_labs_in(&self, locale: Locale) -> anyhow::Result<Vec<CourseLab>> {
        let rows: Vec<(String, String, bool, String)> = sqlx::query_as(
            "SELECT c.slug, coalesce(t.title, c.title), t.course_id IS NOT NULL, l.lab_template \
             FROM catalog.lessons l JOIN catalog.courses c ON c.id = l.course_id \
             LEFT JOIN catalog.course_translations t \
               ON t.course_id = c.id AND t.locale = $2 AND t.status = 'reviewed' \
             WHERE c.status = 'published' AND l.kind = 'lab' AND l.lab_template IS NOT NULL \
               AND EXISTS (SELECT 1 FROM catalog.content_revisions r \
                 WHERE r.owner_kind = 'lesson' AND r.owner_id = l.id AND r.locale = 'uz' \
                   AND r.state = 'published') \
             ORDER BY coalesce(c.featured_rank, $1), c.id, l.position, l.id",
        )
        .bind(UNRANKED)
        .bind(locale.as_str())
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(course_slug, course_title, translated, template)| CourseLab {
                    course_slug,
                    course_title,
                    text: TextLocale::served(locale, translated),
                    template,
                },
            )
            .collect())
    }

    async fn lesson_visual(
        &self,
        lesson_id: Uuid,
    ) -> anyhow::Result<Option<crate::app::visual::VisualRef>> {
        let slug = self.visuals.slug_of_lesson(lesson_id).await?;
        Ok(slug.map(|slug| crate::app::visual::VisualRef { slug }))
    }

    async fn lesson_visual_in(
        &self,
        lesson_id: Uuid,
        locale: Locale,
    ) -> anyhow::Result<Option<crate::app::visual::PublicVisualLesson>> {
        self.visuals.of_lesson(lesson_id, locale).await
    }

    async fn lesson_visual_named(
        &self,
        lesson_id: Uuid,
        slug: &str,
        locale: Locale,
    ) -> anyhow::Result<Option<crate::app::visual::PublicVisualLesson>> {
        self.visuals.of_lesson_named(lesson_id, slug, locale).await
    }

    async fn lesson_body_in(&self, lesson_id: Uuid, locale: Locale) -> anyhow::Result<LessonBody> {
        let row = sqlx::query!(
            r#"
            SELECT l.kind, coalesce(t.blocks, u.blocks) AS "blocks!",
                   t.id IS NOT NULL AS "translated!"
            FROM catalog.lessons l
            JOIN catalog.content_revisions u ON u.owner_kind = 'lesson'
              AND u.owner_id = l.id AND u.locale = 'uz' AND u.state = 'published'
            LEFT JOIN catalog.content_revisions t ON t.owner_kind = 'lesson'
              AND t.owner_id = l.id AND t.locale = $2 AND t.state = 'published' AND $2 <> 'uz'
            WHERE l.id = $1
            "#,
            lesson_id,
            locale.as_str(),
        )
        .fetch_optional(&self.pool)
        .await?;
        let text = TextLocale::served(locale, row.as_ref().is_some_and(|r| r.translated));
        let blocks = match row {
            Some(r) if r.kind == LessonKind::Text.as_str() => {
                let blocks: Vec<PageBlock> = serde_json::from_value(r.blocks)?;
                legacy_blocks(&blocks)
            }
            _ => Vec::new(),
        };
        Ok(LessonBody { blocks, text })
    }

    async fn course_of_lesson(&self, lesson_id: Uuid) -> anyhow::Result<Option<Uuid>> {
        Ok(sqlx::query_scalar!(
            "SELECT course_id FROM catalog.lessons WHERE id = $1",
            lesson_id
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    async fn article_visible(&self, slug: &str) -> anyhow::Result<bool> {
        let found = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                SELECT 1 FROM catalog.articles
                WHERE slug = $1 AND status <> 'draft'
                  AND published_at IS NOT NULL AND published_at <= now()) AS "found!""#,
            slug
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(found)
    }

    async fn doc_key_visible(&self, key: &str) -> anyhow::Result<bool> {
        let found = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                SELECT 1 FROM catalog.doc_nodes n
                JOIN catalog.content_revisions r ON r.owner_kind = 'doc' AND r.owner_id = n.id
                  AND r.locale = 'uz' AND r.state = 'published'
                WHERE n.comment_key = $1 AND n.kind = 'page') AS "found!""#,
            key
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(found)
    }

    async fn lesson_visible(&self, lesson_id: Uuid) -> anyhow::Result<bool> {
        let found = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                SELECT 1 FROM catalog.lessons l
                JOIN catalog.courses c ON c.id = l.course_id
                JOIN catalog.content_revisions r ON r.owner_kind = 'lesson'
                  AND r.owner_id = l.id AND r.locale = 'uz' AND r.state = 'published'
                WHERE l.id = $1 AND c.status = 'published') AS "found!""#,
            lesson_id
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::contains_pattern;

    #[test]
    fn like_pattern_escapes_wildcards() {
        assert_eq!(contains_pattern("pod"), "%pod%");
        assert_eq!(contains_pattern("50%_a\\"), "%50\\%\\_a\\\\%");
    }
}
