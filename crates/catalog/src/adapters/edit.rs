//! Course editing (admin module). Every method locks the course row first, so edits of one course
//! run one after the other and the publish check sees the final state.

use std::collections::{HashMap, HashSet};

use platform::error::{ApiError, ApiResult};
use platform::input::{optional_text, range, text, texts, violated_unique};
use platform::vocab::{Plan, decode};
use serde_json::{Value, json};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use super::content::Content;
use super::db::PgCatalog;
use super::visual;
use crate::app::{
    Author, CourseDraft, CourseEditor, CoursePatch, LessonDraft, LessonPatch, ModuleOrder,
};
use crate::domain::{
    COURSE_CODE_MAX, ContentStatus, CourseTag, DocBlock, Inline, LEVELS, LabBody, LessonContent,
    LessonKind, Missing, SLUG_MAX, is_course_code, is_safe_href, is_slug, slug_from,
};
use crate::texts;

const TITLE_MAX: usize = 200;
const BLOCKS_MAX: usize = 500;
const AUTHORS_MAX: usize = 20;
const INLINE_MAX: usize = 10_000;
const LAB_STEPS_MAX: usize = 100;
const LAB_FILES_MAX: usize = 20;
const DAY_SECONDS: i32 = 86_400;

/// A locked course.
struct Course {
    id: Uuid,
    status: ContentStatus,
    published_at: Option<OffsetDateTime>,
}

impl Course {
    async fn lock(conn: &mut PgConnection, id: Uuid) -> ApiResult<Self> {
        let row = sqlx::query!(
            "SELECT id, status, published_at FROM catalog.courses WHERE id = $1 FOR UPDATE",
            id
        )
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::course_not_found()))?;
        Ok(Self {
            id: row.id,
            status: decode(&row.status)?,
            published_at: row.published_at,
        })
    }

    async fn lock_of_module(conn: &mut PgConnection, module: Uuid) -> ApiResult<Self> {
        let course = sqlx::query_scalar!(
            "SELECT course_id FROM catalog.modules WHERE id = $1",
            module
        )
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::module_not_found()))?;
        Self::lock(conn, course).await
    }

    async fn lock_of_lesson(conn: &mut PgConnection, lesson: Uuid) -> ApiResult<Self> {
        let course = sqlx::query_scalar!(
            "SELECT course_id FROM catalog.lessons WHERE id = $1",
            lesson
        )
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::lesson_not_found()))?;
        Self::lock(conn, course).await
    }

    fn is_published(&self) -> bool {
        self.status == ContentStatus::Published
    }

    /// Learners may be in the middle of a published course, so nothing disappears from it.
    fn may_delete(&self) -> ApiResult<()> {
        if self.is_published() {
            return Err(ApiError::Conflict(texts::course_published_no_delete()));
        }
        Ok(())
    }

    /// A lesson of a published course must be complete.
    fn accepts(&self, content: &LessonContent) -> ApiResult<()> {
        match content.missing() {
            Some(missing) if self.is_published() => Err(ApiError::Unprocessable(
                texts::published_lesson_incomplete(missing_text(missing)),
            )),
            _ => Ok(()),
        }
    }

    async fn touch(&self, conn: &mut PgConnection) -> ApiResult<()> {
        sqlx::query!(
            "UPDATE catalog.courses SET updated_at = now() WHERE id = $1",
            self.id
        )
        .execute(conn)
        .await?;
        Ok(())
    }
}

/// What a lesson lacks, in the reader's language.
fn missing_text(missing: Missing) -> platform::text::Msg {
    match missing {
        Missing::VideoLength => texts::missing_video_length(),
        Missing::Text => texts::missing_text(),
        Missing::Steps => texts::missing_steps(),
        Missing::Questions => texts::missing_questions(),
        Missing::Visual => texts::missing_visual(),
    }
}

pub(crate) fn clean_slug(value: &str) -> ApiResult<String> {
    if !is_slug(value) {
        return Err(ApiError::field(
            "slug",
            "format",
            texts::slug_format(SLUG_MAX),
        ));
    }
    Ok(value.to_owned())
}

/// The given slug, or one made from the title.
pub(crate) fn slug_or_from(slug: Option<&str>, title: &str) -> ApiResult<String> {
    match slug {
        Some(slug) => clean_slug(slug),
        None => slug_from(title)
            .ok_or_else(|| ApiError::field("slug", "required", texts::slug_from_title())),
    }
}

fn clean_code(value: &str) -> ApiResult<String> {
    if !is_course_code(value) {
        return Err(ApiError::field(
            "code",
            "format",
            texts::course_code_format(COURSE_CODE_MAX),
        ));
    }
    Ok(value.to_owned())
}

fn clean_level(value: u8) -> ApiResult<i16> {
    if !LEVELS.contains(&value) {
        return Err(ApiError::field("level", "range", texts::level_range()));
    }
    Ok(i16::from(value))
}

fn clean_authors(authors: &[Author]) -> ApiResult<Value> {
    if authors.len() > AUTHORS_MAX {
        return Err(ApiError::field(
            "authors",
            "length",
            platform::texts::at_most_items(AUTHORS_MAX),
        ));
    }
    let mut clean = Vec::with_capacity(authors.len());
    for (i, author) in authors.iter().enumerate() {
        clean.push(json!({
            "name": text(&format!("authors[{i}].name"), &author.name, 100)?,
            "role": optional_text(&format!("authors[{i}].role"), &author.role, 100)?,
        }));
    }
    Ok(Value::Array(clean))
}

fn check_inline(field: &str, content: &[Inline]) -> ApiResult<()> {
    if content.is_empty() {
        return Err(ApiError::field(
            field,
            "length",
            platform::texts::not_empty(),
        ));
    }
    for (i, inline) in content.iter().enumerate() {
        let field = format!("{field}[{i}]");
        let (shown, href) = match inline {
            Inline::Text(text) => (text, None),
            Inline::Code { code } => (code, None),
            Inline::Link { text, href } => (text, Some(href)),
        };
        if shown.is_empty() || shown.chars().count() > INLINE_MAX {
            return Err(ApiError::field(
                field,
                "length",
                platform::texts::length_between(1, INLINE_MAX),
            ));
        }
        if href.is_some_and(|href| !is_safe_href(href)) {
            return Err(ApiError::field(
                format!("{field}.href"),
                "format",
                texts::href_format(),
            ));
        }
    }
    Ok(())
}

fn check_blocks(field: &str, blocks: &[DocBlock]) -> ApiResult<()> {
    if blocks.len() > BLOCKS_MAX {
        return Err(ApiError::field(
            field,
            "length",
            platform::texts::at_most_items(BLOCKS_MAX),
        ));
    }
    let mut anchors = HashSet::new();
    for (i, block) in blocks.iter().enumerate() {
        let field = format!("{field}[{i}]");
        match block {
            DocBlock::H2 { id, text: heading } => {
                if !is_slug(id) || !anchors.insert(id) {
                    return Err(ApiError::field(
                        format!("{field}.id"),
                        "format",
                        texts::heading_id_format(),
                    ));
                }
                text(&format!("{field}.text"), heading, TITLE_MAX)?;
            }
            DocBlock::Code { text: code } => {
                text(&format!("{field}.text"), code, 20_000)?;
            }
            DocBlock::P { content } | DocBlock::Callout { content } => {
                check_inline(&format!("{field}.content"), content)?;
            }
        }
    }
    Ok(())
}

fn check_lab(template: Option<&str>, body: &LabBody) -> ApiResult<()> {
    if template.is_some_and(|t| !is_slug(t)) {
        return Err(ApiError::field(
            "content.template",
            "format",
            texts::template_name_format(),
        ));
    }
    optional_text("content.name", &body.name, TITLE_MAX)?;
    optional_text("content.description", &body.description, 10_000)?;
    optional_text("content.hint", &body.hint, 2_000)?;
    if body.steps.len() > LAB_STEPS_MAX || body.files.len() > LAB_FILES_MAX {
        return Err(ApiError::field(
            "content",
            "length",
            texts::lab_too_big(LAB_STEPS_MAX, LAB_FILES_MAX),
        ));
    }
    for (i, step) in body.steps.iter().enumerate() {
        text(&format!("content.steps[{i}].text"), &step.text, 2_000)?;
        optional_text(&format!("content.steps[{i}].command"), &step.command, 2_000)?;
    }
    let mut names = HashSet::new();
    for (i, file) in body.files.iter().enumerate() {
        let plain = !file.name.starts_with('.')
            && !file.name.is_empty()
            && file.name.len() <= 100
            && file
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
        if !plain || !names.insert(&file.name) {
            return Err(ApiError::field(
                format!("content.files[{i}].name"),
                "format",
                texts::file_name_format(),
            ));
        }
        optional_text(
            &format!("content.files[{i}].content"),
            &file.content,
            100_000,
        )?;
    }
    Ok(())
}

fn check_content(content: &LessonContent) -> ApiResult<()> {
    match content {
        LessonContent::Video { duration_seconds } => {
            if let Some(seconds) = duration_seconds {
                range("content.durationSeconds", *seconds, 1, DAY_SECONDS)?;
            }
            Ok(())
        }
        LessonContent::Text { blocks } => check_blocks("content.blocks", blocks),
        LessonContent::Lab { template, body } => check_lab(template.as_deref(), body),
        LessonContent::Quiz { .. } | LessonContent::Visual { .. } => Ok(()),
    }
}

/// The columns of `catalog.lessons` that hold the content.
struct ContentColumns<'a> {
    duration_seconds: Option<i32>,
    question_count: Option<i32>,
    lab_template: Option<&'a str>,
    body: Option<Value>,
}

impl<'a> ContentColumns<'a> {
    fn of(content: &'a LessonContent) -> ApiResult<Self> {
        let mut columns = Self {
            duration_seconds: None,
            question_count: None,
            lab_template: None,
            body: None,
        };
        match content {
            LessonContent::Video { duration_seconds } => {
                columns.duration_seconds = *duration_seconds;
            }
            LessonContent::Text { blocks } => columns.body = Some(json!({ "blocks": blocks })),
            LessonContent::Lab { template, body } => {
                columns.lab_template = template.as_deref();
                columns.body = Some(serde_json::to_value(body).map_err(anyhow::Error::from)?);
            }
            LessonContent::Quiz { questions } => columns.question_count = Some(*questions),
            // `visual_id` is written by `visual::attach_to_lesson`.
            LessonContent::Visual { .. } => {}
        }
        Ok(columns)
    }
}

/// Reads the content columns of a lesson.
pub(crate) fn content_from(
    kind: &str,
    duration_seconds: Option<i32>,
    question_count: Option<i32>,
    lab_template: Option<String>,
    body: Option<Value>,
) -> anyhow::Result<LessonContent> {
    Ok(match decode(kind)? {
        LessonKind::Video => LessonContent::Video { duration_seconds },
        LessonKind::Text => {
            let blocks = body.and_then(|mut b| b.get_mut("blocks").map(Value::take));
            LessonContent::Text {
                blocks: match blocks {
                    Some(blocks) if !blocks.is_null() => serde_json::from_value(blocks)?,
                    _ => Vec::new(),
                },
            }
        }
        LessonKind::Lab => LessonContent::Lab {
            template: lab_template,
            body: body
                .map(serde_json::from_value)
                .transpose()?
                .unwrap_or_default(),
        },
        LessonKind::Quiz => LessonContent::Quiz {
            questions: question_count.unwrap_or(0),
        },
        // The caller that shows the content reads `visual_id` (`visual::lesson_visual_id`).
        LessonKind::Visual => LessonContent::Visual { visual_id: None },
    })
}

fn course_error(error: sqlx::Error) -> ApiError {
    match violated_unique(&error) {
        Some("courses_code_key") => ApiError::Conflict(texts::course_code_taken()),
        Some("courses_slug_key") => ApiError::Conflict(texts::course_slug_taken()),
        _ => error.into(),
    }
}

fn lesson_error(error: sqlx::Error) -> ApiError {
    match violated_unique(&error) {
        Some("lessons_course_id_slug_key") => ApiError::Conflict(texts::lesson_slug_taken()),
        _ => error.into(),
    }
}

/// Refuses to publish a course with nothing in it or with unfinished lessons. The lessons are
/// the ones learners would see: those whose Uzbek text is published (D-240).
async fn check_publishable(conn: &mut PgConnection, course: Uuid) -> ApiResult<()> {
    let lessons = sqlx::query!(
        r#"
        SELECT u.title, l.kind, l.duration_seconds, l.question_count, l.lab_template, l.body,
               jsonb_array_length(u.blocks) AS "blocks!"
        FROM catalog.lessons l JOIN catalog.modules m ON m.id = l.module_id
        JOIN catalog.content_revisions u ON u.owner_kind = 'lesson' AND u.owner_id = l.id
          AND u.locale = 'uz' AND u.state = 'published'
        WHERE l.course_id = $1
        ORDER BY m.position, l.position
        "#,
        course
    )
    .fetch_all(&mut *conn)
    .await?;
    if lessons.is_empty() {
        return Err(ApiError::Unprocessable(texts::course_without_lessons()));
    }
    let mut unfinished: Vec<(String, Missing)> = visual::unfinished_lessons(conn, course)
        .await?
        .into_iter()
        .map(|title| (title, Missing::Visual))
        .collect();
    for l in lessons {
        let missing = if l.kind == LessonKind::Text.as_str() {
            (l.blocks == 0).then_some(Missing::Text)
        } else {
            content_from(
                &l.kind,
                l.duration_seconds,
                l.question_count,
                l.lab_template,
                l.body,
            )?
            .missing()
        };
        if let Some(missing) = missing {
            unfinished.push((l.title, missing));
        }
    }
    if let Some((lesson, missing)) = unfinished.first() {
        return Err(ApiError::Unprocessable(texts::course_unfinished(
            lesson,
            missing_text(*missing),
            unfinished.len() - 1,
        )));
    }
    Ok(())
}

#[async_trait::async_trait]
impl CourseEditor for PgCatalog {
    async fn create_course(&self, conn: &mut PgConnection, new: &CourseDraft) -> ApiResult<Uuid> {
        let title = text("title", &new.title, TITLE_MAX)?;
        let slug = slug_or_from(new.slug.as_deref(), &title)?;
        let id = Uuid::now_v7();
        sqlx::query!(
            "INSERT INTO catalog.courses (id, slug, code, title, level, tag, price_plan, description)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            id,
            slug,
            clean_code(&new.code)?,
            title,
            clean_level(new.level)?,
            new.tag.unwrap_or(CourseTag::Practical).as_str(),
            new.plan.unwrap_or(Plan::Free).as_str(),
            optional_text("description", &new.description, 20_000)?,
        )
        .execute(conn)
        .await
        .map_err(course_error)?;
        Ok(id)
    }

    async fn update_course(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: &CoursePatch,
    ) -> ApiResult<()> {
        let course = Course::lock(conn, id).await?;
        let cleaned = |field: &str, value: &Option<String>, max| {
            value
                .as_ref()
                .map(|v| optional_text(field, v, max))
                .transpose()
        };
        let listed = |field: &str, value: &Option<Vec<String>>| {
            value.as_ref().map(|v| texts(field, v, 50, 200)).transpose()
        };
        let title = patch
            .title
            .as_ref()
            .map(|t| text("title", t, TITLE_MAX))
            .transpose()?;
        let slug = patch.slug.as_deref().map(clean_slug).transpose()?;
        if slug.is_some() && course.published_at.is_some() {
            return Err(ApiError::Conflict(texts::course_slug_fixed()));
        }
        if patch.status == Some(ContentStatus::Published) && !course.is_published() {
            check_publishable(conn, id).await?;
        }
        sqlx::query!(
            r#"
            UPDATE catalog.courses SET
              title = coalesce($2, title),
              code = coalesce($3, code),
              slug = coalesce($4, slug),
              level = coalesce($5, level),
              price_plan = coalesce($6, price_plan),
              tag = coalesce($7, tag),
              cover = coalesce($8, cover),
              blurb = coalesce($9, blurb),
              summary = coalesce($10, summary),
              description = coalesce($11, description),
              topics = coalesce($12, topics),
              outcomes = coalesce($13, outcomes),
              authors = coalesce($14, authors),
              has_certificate = coalesce($15, has_certificate),
              featured_rank = CASE WHEN $16 THEN $17 ELSE featured_rank END,
              status = coalesce($18, status),
              published_at = CASE WHEN $18 = 'published' THEN coalesce(published_at, now())
                                  ELSE published_at END,
              updated_at = now()
            WHERE id = $1
            "#,
            id,
            title,
            patch.code.as_deref().map(clean_code).transpose()?,
            slug,
            patch.level.map(clean_level).transpose()?,
            patch.plan.map(|p| p.as_str()),
            patch.tag.map(|t| t.as_str()),
            patch.cover.map(|c| c.as_str()),
            cleaned("blurb", &patch.blurb, 300)?,
            cleaned("summary", &patch.summary, 1_000)?,
            cleaned("description", &patch.description, 20_000)?,
            listed("topics", &patch.topics)? as Option<Vec<String>>,
            listed("outcomes", &patch.outcomes)? as Option<Vec<String>>,
            patch.authors.as_deref().map(clean_authors).transpose()?,
            patch.has_certificate,
            patch.featured_rank.is_some(),
            patch.featured_rank.flatten(),
            patch.status.map(|s| s.as_str()),
        )
        .execute(conn)
        .await
        .map_err(course_error)?;
        Ok(())
    }

    async fn add_module(
        &self,
        conn: &mut PgConnection,
        course: Uuid,
        title: &str,
    ) -> ApiResult<Uuid> {
        let title = text("title", title, TITLE_MAX)?;
        let course = Course::lock(conn, course).await?;
        let id = Uuid::now_v7();
        sqlx::query!(
            "INSERT INTO catalog.modules (id, course_id, position, title)
             SELECT $1, $2, coalesce(max(position) + 1, 0), $3
             FROM catalog.modules WHERE course_id = $2",
            id,
            course.id,
            title
        )
        .execute(&mut *conn)
        .await?;
        course.touch(conn).await?;
        Ok(id)
    }

    async fn rename_module(&self, conn: &mut PgConnection, id: Uuid, title: &str) -> ApiResult<()> {
        let title = text("title", title, TITLE_MAX)?;
        let course = Course::lock_of_module(conn, id).await?;
        sqlx::query!(
            "UPDATE catalog.modules SET title = $2, updated_at = now() WHERE id = $1",
            id,
            title
        )
        .execute(&mut *conn)
        .await?;
        course.touch(conn).await
    }

    async fn delete_module(&self, conn: &mut PgConnection, id: Uuid) -> ApiResult<Vec<Uuid>> {
        let course = Course::lock_of_module(conn, id).await?;
        course.may_delete()?;
        let lessons = sqlx::query_scalar!(
            "DELETE FROM catalog.lessons WHERE module_id = $1 RETURNING id",
            id
        )
        .fetch_all(&mut *conn)
        .await?;
        sqlx::query!("DELETE FROM catalog.modules WHERE id = $1", id)
            .execute(&mut *conn)
            .await?;
        course.touch(conn).await?;
        Ok(lessons)
    }

    async fn add_lesson(
        &self,
        conn: &mut PgConnection,
        module: Uuid,
        new: &LessonDraft,
    ) -> ApiResult<Uuid> {
        let title = text("title", &new.title, TITLE_MAX)?;
        let short = new
            .short_title
            .as_ref()
            .map(|s| text("shortTitle", s, 50))
            .transpose()?;
        check_content(&new.content)?;
        let course = Course::lock_of_module(conn, module).await?;
        course.accepts(&new.content)?;
        let wanted = slug_or_from(new.slug.as_deref(), &title)?;
        let slug = match new.slug {
            Some(_) => wanted,
            None => free_slug(conn, course.id, wanted).await?,
        };
        let columns = ContentColumns::of(&new.content)?;
        let id = Uuid::now_v7();
        sqlx::query!(
            "INSERT INTO catalog.lessons (id, course_id, module_id, slug, kind, position, title,
               short_title, duration_seconds, question_count, lab_template, body)
             SELECT $1, $2, $3, $4, $5, coalesce(max(position) + 1, 0), $6, $7, $8, $9, $10, $11
             FROM catalog.lessons WHERE module_id = $3",
            id,
            course.id,
            module,
            slug,
            new.content.kind().as_str(),
            title,
            short,
            columns.duration_seconds,
            columns.question_count,
            columns.lab_template,
            columns.body
        )
        .execute(&mut *conn)
        .await
        .map_err(lesson_error)?;
        let blocks = match &new.content {
            LessonContent::Text { blocks } => Some(blocks.as_slice()),
            _ => None,
        };
        Content::publish_legacy(conn, id, Some(&title), Some(short.as_deref()), blocks).await?;
        if let LessonContent::Visual { visual_id } = &new.content {
            visual::attach_to_lesson(conn, id, *visual_id, course.is_published()).await?;
        }
        course.touch(conn).await?;
        Ok(id)
    }

    async fn update_lesson(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: &LessonPatch,
    ) -> ApiResult<()> {
        let course = Course::lock_of_lesson(conn, id).await?;
        let title = patch
            .title
            .as_ref()
            .map(|t| text("title", t, TITLE_MAX))
            .transpose()?;
        let slug = patch.slug.as_deref().map(clean_slug).transpose()?;
        if slug.is_some() && course.published_at.is_some() {
            return Err(ApiError::Conflict(texts::lesson_slug_fixed()));
        }
        let short = match &patch.short_title {
            Some(Some(short)) => Some(text("shortTitle", short, 50)?),
            _ => None,
        };
        sqlx::query!(
            "UPDATE catalog.lessons SET
               title = coalesce($2, title),
               slug = coalesce($3, slug),
               short_title = CASE WHEN $4 THEN $5 ELSE short_title END,
               updated_at = now()
             WHERE id = $1",
            id,
            title,
            slug,
            patch.short_title.is_some(),
            short
        )
        .execute(&mut *conn)
        .await
        .map_err(lesson_error)?;
        if let Some(content) = &patch.content {
            check_content(content)?;
            course.accepts(content)?;
            let columns = ContentColumns::of(content)?;
            let changed = sqlx::query!(
                "UPDATE catalog.lessons SET duration_seconds = $3, question_count = $4,
                   lab_template = $5, body = $6
                 WHERE id = $1 AND kind = $2",
                id,
                content.kind().as_str(),
                columns.duration_seconds,
                columns.question_count,
                columns.lab_template,
                columns.body
            )
            .execute(&mut *conn)
            .await?
            .rows_affected();
            if changed == 0 {
                return Err(ApiError::Conflict(texts::lesson_kind_fixed()));
            }
            if let LessonContent::Visual { visual_id } = content {
                visual::attach_to_lesson(conn, id, *visual_id, course.is_published()).await?;
            }
        }
        // This editor publishes at once, as it always did: its texts become the next published
        // Uzbek revision (D-240).
        let blocks = match &patch.content {
            Some(LessonContent::Text { blocks }) => Some(blocks.as_slice()),
            _ => None,
        };
        let short_title = patch.short_title.as_ref().map(|_| short.as_deref());
        Content::publish_legacy(conn, id, title.as_deref(), short_title, blocks).await?;
        course.touch(conn).await
    }

    async fn delete_lesson(&self, conn: &mut PgConnection, id: Uuid) -> ApiResult<()> {
        let course = Course::lock_of_lesson(conn, id).await?;
        course.may_delete()?;
        sqlx::query!("DELETE FROM catalog.lessons WHERE id = $1", id)
            .execute(&mut *conn)
            .await?;
        course.touch(conn).await
    }

    async fn reorder(
        &self,
        conn: &mut PgConnection,
        course: Uuid,
        order: &[ModuleOrder],
    ) -> ApiResult<()> {
        let course = Course::lock(conn, course).await?;
        let modules = sqlx::query_scalar!(
            "SELECT id FROM catalog.modules WHERE course_id = $1",
            course.id
        )
        .fetch_all(&mut *conn)
        .await?;
        let lessons = sqlx::query_scalar!(
            "SELECT id FROM catalog.lessons WHERE course_id = $1",
            course.id
        )
        .fetch_all(&mut *conn)
        .await?;
        let named_modules: Vec<Uuid> = order.iter().map(|m| m.id).collect();
        let named_lessons: Vec<Uuid> = order.iter().flat_map(|m| m.lessons.clone()).collect();
        if !is_permutation(&modules, &named_modules) || !is_permutation(&lessons, &named_lessons) {
            return Err(ApiError::field(
                "modules",
                "mismatch",
                texts::order_mismatch(),
            ));
        }
        let (mut owners, mut positions) = (Vec::new(), Vec::new());
        for module in order {
            for position in 0..module.lessons.len() {
                owners.push(module.id);
                positions.push(i32::try_from(position).map_err(anyhow::Error::from)?);
            }
        }
        sqlx::query!(
            "UPDATE catalog.modules m SET position = o.position - 1, updated_at = now()
             FROM unnest($1::uuid[]) WITH ORDINALITY AS o (id, position)
             WHERE m.id = o.id AND m.position <> o.position - 1",
            &named_modules
        )
        .execute(&mut *conn)
        .await?;
        sqlx::query!(
            "UPDATE catalog.lessons l
             SET module_id = o.module_id, position = o.position, updated_at = now()
             FROM unnest($1::uuid[], $2::uuid[], $3::int[]) AS o (id, module_id, position)
             WHERE l.id = o.id AND (l.module_id, l.position) <> (o.module_id, o.position)",
            &named_lessons,
            &owners,
            &positions
        )
        .execute(&mut *conn)
        .await?;
        course.touch(conn).await
    }
}

/// True when both lists hold the same ids, each once.
fn is_permutation(existing: &[Uuid], named: &[Uuid]) -> bool {
    let mut open: HashMap<Uuid, bool> = existing.iter().map(|id| (*id, true)).collect();
    existing.len() == named.len() && named.iter().all(|id| open.insert(*id, false) == Some(true))
}

/// `wanted`, or `wanted-2`, `wanted-3`, … if lessons of the course have it. The course is locked.
pub(crate) async fn free_slug(
    conn: &mut PgConnection,
    course: Uuid,
    wanted: String,
) -> ApiResult<String> {
    let taken: HashSet<String> = sqlx::query_scalar!(
        "SELECT slug FROM catalog.lessons WHERE course_id = $1",
        course
    )
    .fetch_all(conn)
    .await?
    .into_iter()
    .collect();
    if !taken.contains(&wanted) {
        return Ok(wanted);
    }
    Ok((2..)
        .map(|n| format!("{wanted}-{n}"))
        .find(|slug| !taken.contains(slug))
        .unwrap_or(wanted))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permutations() {
        let [a, b, c] = [Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7()];
        assert!(is_permutation(&[a, b], &[b, a]));
        assert!(!is_permutation(&[a, b], &[a, a]));
        assert!(!is_permutation(&[a, b], &[a]));
        assert!(!is_permutation(&[a, b], &[a, c]));
        assert!(is_permutation(&[], &[]));
    }
}
