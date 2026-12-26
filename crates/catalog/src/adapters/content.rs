//! Lessons and docs pages (step 21): storage of their revisions, the lesson metadata, the
//! teachers of a course, and what readers get of a lesson (D-240 to D-242).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use platform::error::{ApiError, ApiResult, InvalidField};
use platform::i18n::Locale;
use platform::input::text;
use platform::time_fmt::rfc3339;
use platform::vocab::decode;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use super::docs;
use super::edit::{clean_slug, free_slug, slug_or_from};
use crate::app::content::{
    Actor, AdminDocNode, ContentDetail, ContentDraft, ContentEditor, ContentLocales, ContentMeta,
    ContentRefs, ContentReviewItem, ContentRevisionInfo, CourseTeachers, DocNodePatch,
    LessonContentSummary, LessonMeta, LessonMetaPatch, LessonReader, LessonReading, LocaleState,
    NewDocNode, NewTeacherLesson, NoRefs, Owner, OwnerKind, Prerequisite, RelatedLab, Revision,
    RevisionState, SectionName, Source, TeacherContent, TeacherCourse, TeacherDraft, TeacherLesson,
    TeacherModule, ToolVersion, UnknownVisuals, VisualLookup,
};
use crate::blocks::{
    CleanContent, ContentRules, PageBlock, Reference, clean_content, from_legacy_blocks,
    legacy_blocks, media_url, plain_text, reading_seconds, references, with_media_urls,
};
use crate::domain::{DocBlock, LessonKind, is_safe_href, is_slug, slug_from};
use crate::markdown::{self, FrontMatter};
use crate::texts;

const GOALS_MAX: usize = 12;
const GOAL_MAX: usize = 300;
const NOTE_MAX: usize = 2000;
const TEACHERS_MAX: usize = 50;

/// Lessons and docs pages: PostgreSQL, Redis for the search's rate limit, and the ports for what
/// a block points at. It is the state of the docs routes ([`docs_router`](super::docs::router)),
/// the admin module's [`ContentEditor`] and the learning module's [`LessonReader`].
#[derive(Clone)]
pub struct Content {
    pub(crate) pool: PgPool,
    pub(crate) redis: redis::aio::ConnectionManager,
    pub(crate) redis_prefix: String,
    pub(crate) rules: Arc<ContentRules>,
    pub(crate) refs: Arc<dyn ContentRefs>,
    pub(crate) visuals: Arc<dyn VisualLookup>,
}

impl std::fmt::Debug for Content {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Content")
            .field("rules", &self.rules)
            .finish_non_exhaustive()
    }
}

impl Content {
    /// Content over the shared pool and Redis connection. No lab, recording or visual lesson
    /// exists until the ports are given, and no video host is allowed.
    pub fn new(
        pool: PgPool,
        redis: redis::aio::ConnectionManager,
        redis_prefix: impl Into<String>,
    ) -> Self {
        Self {
            pool,
            redis,
            redis_prefix: redis_prefix.into(),
            rules: Arc::new(ContentRules::default()),
            refs: Arc::new(NoRefs),
            visuals: Arc::new(UnknownVisuals),
        }
    }

    /// Adds the labs and the recordings of live lessons.
    #[must_use]
    pub fn with_refs(mut self, refs: Arc<dyn ContentRefs>) -> Self {
        self.refs = refs;
        self
    }

    /// Adds the visual lessons.
    #[must_use]
    pub fn with_visuals(mut self, visuals: Arc<dyn VisualLookup>) -> Self {
        self.visuals = visuals;
        self
    }

    /// Sets the hosts a `video` block's `url` may name (`KUBESEC_CONTENT_VIDEO_HOSTS`).
    #[must_use]
    pub fn with_video_hosts(mut self, hosts: Vec<String>) -> Self {
        self.rules = Arc::new(ContentRules {
            video_hosts: hosts
                .into_iter()
                .map(|host| host.trim().to_ascii_lowercase())
                .filter(|host| !host.is_empty())
                .collect(),
        });
        self
    }

    /// The hosts of `KUBESEC_CONTENT_VIDEO_HOSTS`: a comma-separated list.
    pub fn video_hosts_from(value: Option<&str>) -> Vec<String> {
        value
            .unwrap_or_default()
            .split(',')
            .map(|host| host.trim().to_ascii_lowercase())
            .filter(|host| !host.is_empty())
            .collect()
    }
}

macro_rules! revision_columns {
    () => {
        "id, state, number, title, summary, slug, blocks, meta, created_at, created_by, \
         updated_at, updated_by, submitted_at, submitted_by, review_note, returned_at, \
         published_at, published_by"
    };
}

#[derive(Debug, sqlx::FromRow)]
pub(crate) struct RevisionRow {
    pub id: Uuid,
    pub state: String,
    pub number: Option<i32>,
    pub title: String,
    pub summary: String,
    pub slug: Option<String>,
    pub blocks: Value,
    pub meta: Value,
    pub created_at: OffsetDateTime,
    pub created_by: Option<Uuid>,
    pub updated_at: OffsetDateTime,
    pub updated_by: Option<Uuid>,
    pub submitted_at: Option<OffsetDateTime>,
    pub submitted_by: Option<Uuid>,
    pub review_note: Option<String>,
    pub returned_at: Option<OffsetDateTime>,
    pub published_at: Option<OffsetDateTime>,
    pub published_by: Option<Uuid>,
}

impl RevisionRow {
    pub(crate) fn typed_blocks(&self) -> anyhow::Result<Vec<PageBlock>> {
        Ok(serde_json::from_value(self.blocks.clone())?)
    }

    pub(crate) fn typed_meta(&self) -> anyhow::Result<ContentMeta> {
        Ok(serde_json::from_value(self.meta.clone())?)
    }

    pub(crate) fn into_revision(self) -> anyhow::Result<Revision> {
        let meta = self.typed_meta()?;
        Ok(Revision {
            id: self.id,
            state: decode(&self.state)?,
            number: self.number,
            title: self.title,
            summary: self.summary,
            slug: self.slug,
            goals: meta.goals,
            prerequisites_text: meta.prerequisites_text,
            short_title: meta.short_title,
            label: meta.label,
            blocks: with_media_urls(serde_json::from_value(self.blocks)?),
            created_at: rfc3339(self.created_at),
            created_by: self.created_by,
            updated_at: rfc3339(self.updated_at),
            updated_by: self.updated_by,
            submitted_at: self.submitted_at.map(rfc3339),
            submitted_by: self.submitted_by,
            review_note: self.review_note,
            returned_at: self.returned_at.map(rfc3339),
            published_at: self.published_at.map(rfc3339),
            published_by: self.published_by,
        })
    }
}

fn no_draft() -> ApiError {
    ApiError::Conflict(texts::page_no_draft()).with_code("no-draft")
}

fn submitted() -> ApiError {
    ApiError::Conflict(texts::content_submitted()).with_code("submitted")
}

fn revision_not_found() -> ApiError {
    ApiError::not_found(texts::page_revision_not_found())
}

/// What a locked owner is.
#[derive(Debug, Clone)]
pub(crate) struct Locked {
    /// Lessons: the course. Docs pages: `None`.
    pub course: Option<Uuid>,
    /// Lessons: the kind.
    pub kind: Option<LessonKind>,
    /// Docs pages: the section the page is in.
    pub parent: Option<Uuid>,
}

/// Locks the owner's row for the transaction, so that two changes of one text run one after the
/// other; 404 when there is no such lesson or docs node, 422 for a docs section.
pub(crate) async fn lock_owner(conn: &mut PgConnection, owner: Owner) -> ApiResult<Locked> {
    match owner.kind {
        OwnerKind::Lesson => {
            let row = sqlx::query!(
                "SELECT course_id, kind FROM catalog.lessons WHERE id = $1 FOR UPDATE",
                owner.id
            )
            .fetch_optional(conn)
            .await?
            .ok_or_else(|| ApiError::not_found(texts::lesson_not_found()))?;
            Ok(Locked {
                course: Some(row.course_id),
                kind: Some(decode(&row.kind)?),
                parent: None,
            })
        }
        OwnerKind::Doc => {
            docs::lock_tree(conn).await?;
            let row = sqlx::query!(
                "SELECT kind, parent_id FROM catalog.doc_nodes WHERE id = $1 FOR UPDATE",
                owner.id
            )
            .fetch_optional(conn)
            .await?
            .ok_or_else(|| ApiError::not_found(texts::doc_node_not_found()))?;
            if row.kind != "page" {
                return Err(ApiError::Unprocessable(texts::doc_wrong_kind()));
            }
            Ok(Locked {
                course: None,
                kind: None,
                parent: row.parent_id,
            })
        }
    }
}

pub(crate) async fn working_copy(
    conn: &mut PgConnection,
    owner: Owner,
    locale: Locale,
) -> ApiResult<Option<RevisionRow>> {
    Ok(sqlx::query_as::<_, RevisionRow>(concat!(
        "SELECT ",
        revision_columns!(),
        " FROM catalog.content_revisions
         WHERE owner_kind = $1 AND owner_id = $2 AND locale = $3
           AND state IN ('draft', 'submitted')"
    ))
    .bind(owner.kind.as_str())
    .bind(owner.id)
    .bind(locale.as_str())
    .fetch_optional(conn)
    .await?)
}

pub(crate) async fn published_copy(
    conn: &mut PgConnection,
    owner: Owner,
    locale: Locale,
) -> ApiResult<Option<RevisionRow>> {
    Ok(sqlx::query_as::<_, RevisionRow>(concat!(
        "SELECT ",
        revision_columns!(),
        " FROM catalog.content_revisions
         WHERE owner_kind = $1 AND owner_id = $2 AND locale = $3 AND state = 'published'"
    ))
    .bind(owner.kind.as_str())
    .bind(owner.id)
    .bind(locale.as_str())
    .fetch_optional(conn)
    .await?)
}

/// The texts of a working copy, checked.
#[derive(Debug, Clone)]
pub(crate) struct DraftTexts {
    pub content: CleanContent,
    pub slug: Option<String>,
    pub meta: ContentMeta,
}

fn short_list(field: &str, items: &[String]) -> ApiResult<Vec<String>> {
    if items.len() > GOALS_MAX {
        return Err(ApiError::field(
            field,
            "length",
            platform::texts::at_most_items(GOALS_MAX),
        ));
    }
    items
        .iter()
        .enumerate()
        .map(|(i, item)| text(&format!("{field}/{i}"), item, GOAL_MAX))
        .collect()
}

fn optional_short(field: &str, value: Option<&str>, max: usize) -> ApiResult<Option<String>> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        Some(value) => Ok(Some(text(field, value, max)?)),
        None => Ok(None),
    }
}

impl Content {
    /// Checks what an author sent, without looking at the database.
    pub(crate) fn check_draft(
        &self,
        owner: Owner,
        locale: Locale,
        draft: &ContentDraft,
    ) -> ApiResult<DraftTexts> {
        let content = clean_content(&draft.title, &draft.summary, &draft.blocks, &self.rules)
            .map_err(ApiError::Validation)?;
        let slug = match (owner.kind, draft.slug.as_deref().map(str::trim)) {
            (OwnerKind::Lesson, Some(_)) => {
                return Err(ApiError::field(
                    "/slug",
                    "unknown",
                    texts::page_unknown_field(),
                ));
            }
            (OwnerKind::Lesson, None) => None,
            (OwnerKind::Doc, Some(slug)) if !slug.is_empty() => {
                Some(clean_slug(slug).map_err(|_| {
                    ApiError::field(
                        "/slug",
                        "format",
                        texts::slug_format(crate::domain::SLUG_MAX),
                    )
                })?)
            }
            (OwnerKind::Doc, _) if locale == Locale::Uz => {
                Some(slug_from(&content.title).ok_or_else(|| {
                    ApiError::field("/slug", "required", texts::doc_slug_required())
                })?)
            }
            (OwnerKind::Doc, _) => None,
        };
        let meta = ContentMeta {
            goals: short_list("/goals", &draft.goals)?,
            prerequisites_text: short_list("/prerequisitesText", &draft.prerequisites_text)?,
            short_title: optional_short("/shortTitle", draft.short_title.as_deref(), 50)?,
            label: optional_short("/label", draft.label.as_deref(), 80)?,
        };
        Ok(DraftTexts {
            content,
            slug,
            meta,
        })
    }

    /// Writes the working copy: a new draft, or the texts of the copy there is (its state
    /// stays).
    pub(crate) async fn write_working(
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        texts: &DraftTexts,
        by: Option<Uuid>,
    ) -> ApiResult<RevisionRow> {
        let blocks = json!(texts.content.blocks);
        let meta = serde_json::to_value(&texts.meta).map_err(anyhow::Error::from)?;
        let row = sqlx::query_as::<_, RevisionRow>(concat!(
            "INSERT INTO catalog.content_revisions
               (id, owner_kind, owner_id, locale, state, title, summary, slug, blocks, meta,
                plain, created_by, updated_by)
             VALUES ($1, $2, $3, $4, 'draft', $5, $6, $7, $8, $9, $10, $11, $11)
             ON CONFLICT (owner_kind, owner_id, locale) WHERE state IN ('draft', 'submitted')
             DO UPDATE SET
               title = EXCLUDED.title,
               summary = EXCLUDED.summary,
               slug = EXCLUDED.slug,
               blocks = EXCLUDED.blocks,
               meta = EXCLUDED.meta,
               plain = EXCLUDED.plain,
               updated_by = EXCLUDED.updated_by,
               updated_at = clock_timestamp()
             RETURNING ",
            revision_columns!()
        ))
        .bind(Uuid::now_v7())
        .bind(owner.kind.as_str())
        .bind(owner.id)
        .bind(locale.as_str())
        .bind(&texts.content.title)
        .bind(&texts.content.summary)
        .bind(&texts.slug)
        .bind(blocks)
        .bind(meta)
        .bind(plain_text(&texts.content.blocks))
        .bind(by)
        .fetch_one(conn)
        .await?;
        Ok(row)
    }

    /// Refuses a text that is not ready for readers: a text lesson or docs page without blocks,
    /// or a block that points at something that does not exist.
    async fn check_ready(
        &self,
        conn: &mut PgConnection,
        owner: Owner,
        locked: &Locked,
        locale: Locale,
        blocks: &[PageBlock],
    ) -> ApiResult<()> {
        let needs_text = owner.kind == OwnerKind::Doc || locked.kind == Some(LessonKind::Text);
        if needs_text && blocks.is_empty() {
            return Err(ApiError::Unprocessable(texts::content_empty()));
        }
        let found = references(blocks);
        if found.is_empty() {
            return Ok(());
        }
        let known = self
            .known(conn, &found, locked.course, locale, false)
            .await?;
        let missing: Vec<InvalidField> = found
            .iter()
            .filter(|(_, reference)| !known.has(reference))
            .map(|(at, reference)| {
                let message = match reference {
                    Reference::Media(_) => texts::page_media_not_found(),
                    Reference::Quiz(_) => texts::content_quiz_not_found(),
                    Reference::Lab(_) => texts::content_lab_not_found(),
                    Reference::Visual(_) => texts::content_visual_not_found(),
                    Reference::Lecture(_) => texts::content_lecture_not_found(),
                };
                InvalidField::new(at, "reference", message)
            })
            .collect();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(ApiError::Validation(missing))
        }
    }

    /// What exists of the things the blocks point at. `course`: the course whose quizzes a
    /// `quiz` block may name. With `readers`, only what readers can open counts.
    async fn known(
        &self,
        conn: &mut PgConnection,
        found: &[(String, Reference)],
        course: Option<Uuid>,
        locale: Locale,
        readers: bool,
    ) -> anyhow::Result<Known> {
        let mut media = Vec::new();
        let mut quizzes = Vec::new();
        let mut labs = Vec::new();
        let mut visuals = Vec::new();
        let mut lectures = Vec::new();
        for (_, reference) in found {
            match reference {
                Reference::Media(id) => media.push(*id),
                Reference::Quiz(id) => quizzes.push(*id),
                Reference::Lab(id) => labs.push(id.clone()),
                Reference::Visual(id) => visuals.push(*id),
                Reference::Lecture(id) => lectures.push(*id),
            }
        }
        let mut known = Known::default();
        if !media.is_empty() {
            known.media =
                sqlx::query_scalar!("SELECT id FROM catalog.media WHERE id = ANY($1)", &media)
                    .fetch_all(&mut *conn)
                    .await?
                    .into_iter()
                    .collect();
        }
        if let (false, Some(course)) = (quizzes.is_empty(), course) {
            let rows = sqlx::query!(
                r#"
                SELECT l.id, l.slug, coalesce(t.title, u.title, w.title) AS title,
                       u.id IS NOT NULL AS "visible!"
                FROM catalog.lessons l
                LEFT JOIN catalog.content_revisions u ON u.owner_kind = 'lesson'
                  AND u.owner_id = l.id AND u.locale = 'uz' AND u.state = 'published'
                LEFT JOIN catalog.content_revisions t ON t.owner_kind = 'lesson'
                  AND t.owner_id = l.id AND t.locale = $3 AND t.state = 'published'
                LEFT JOIN catalog.content_revisions w ON w.owner_kind = 'lesson'
                  AND w.owner_id = l.id AND w.locale = 'uz' AND w.state IN ('draft', 'submitted')
                WHERE l.id = ANY($1) AND l.course_id = $2 AND l.kind = 'quiz'
                "#,
                &quizzes,
                course,
                locale.as_str()
            )
            .fetch_all(&mut *conn)
            .await?;
            for row in rows {
                if row.visible || !readers {
                    known
                        .quizzes
                        .insert(row.id, (row.slug, row.title.unwrap_or_default()));
                }
            }
        }
        if !labs.is_empty() {
            known.labs = self.refs.lab_titles(&labs, locale).await?;
        }
        if !visuals.is_empty() {
            known.visuals = self
                .visuals
                .visuals(&visuals, locale, readers)
                .await?
                .into_iter()
                .map(|(id, visual)| (id, (visual.slug, visual.title)))
                .collect();
        }
        if !lectures.is_empty() {
            known.lectures = self.refs.recordings(&lectures).await?;
        }
        Ok(known)
    }

    /// The blocks as a reader gets them: with the addresses of images and players and the titles
    /// of quizzes, labs and visual lessons. What a block points at and readers cannot open gets
    /// no title, so the page can leave it out.
    pub(crate) async fn for_readers(
        &self,
        blocks: Vec<PageBlock>,
        course: Option<Uuid>,
        locale: Locale,
    ) -> anyhow::Result<Vec<PageBlock>> {
        fn fill(blocks: &mut [PageBlock], known: &Known) {
            for block in blocks {
                match block {
                    PageBlock::Image {
                        media_id,
                        media_url: url,
                        ..
                    } => *url = Some(media_url(*media_id)),
                    PageBlock::Quiz {
                        lesson_id,
                        title,
                        slug,
                    } => {
                        if let Some((quiz_slug, quiz_title)) = known.quizzes.get(lesson_id) {
                            *slug = Some(quiz_slug.clone());
                            *title = Some(quiz_title.clone());
                        }
                    }
                    PageBlock::LabLink {
                        template_id, title, ..
                    } => *title = known.labs.get(template_id).cloned(),
                    PageBlock::Visual {
                        visual_id,
                        slug,
                        title,
                    } => {
                        if let Some((visual_slug, visual_title)) = known.visuals.get(visual_id) {
                            *slug = Some(visual_slug.clone());
                            *title = Some(visual_title.clone());
                        }
                    }
                    PageBlock::Video {
                        lecture_id,
                        url,
                        embed_url,
                    } => {
                        *embed_url = match lecture_id {
                            Some(id) => known.lectures.get(id).cloned(),
                            None => url.clone(),
                        };
                    }
                    PageBlock::Tabs { tabs } => {
                        for tab in tabs {
                            fill(&mut tab.blocks, known);
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut blocks = blocks;
        let found = references(&blocks);
        let known = if found.iter().all(|(_, r)| matches!(r, Reference::Media(_))) {
            Known::default()
        } else {
            let mut conn = self.pool.acquire().await?;
            self.known(&mut conn, &found, course, locale, true).await?
        };
        fill(&mut blocks, &known);
        Ok(blocks)
    }
}

#[derive(Debug, Default)]
struct Known {
    media: HashSet<Uuid>,
    quizzes: HashMap<Uuid, (String, String)>,
    labs: HashMap<String, String>,
    visuals: HashMap<Uuid, (String, String)>,
    lectures: HashMap<Uuid, String>,
}

impl Known {
    fn has(&self, reference: &Reference) -> bool {
        match reference {
            Reference::Media(id) => self.media.contains(id),
            Reference::Quiz(id) => self.quizzes.contains_key(id),
            Reference::Lab(id) => self.labs.contains_key(id),
            Reference::Visual(id) => self.visuals.contains_key(id),
            Reference::Lecture(id) => self.lectures.contains_key(id),
        }
    }
}

/// The state of each owner in each language.
pub(crate) async fn locale_states(
    pool: &PgPool,
    kind: OwnerKind,
    ids: &[Uuid],
) -> anyhow::Result<HashMap<Uuid, ContentLocales>> {
    let rows = sqlx::query!(
        "SELECT owner_id, locale, state, number, title, updated_at
         FROM catalog.content_revisions
         WHERE owner_kind = $1 AND owner_id = ANY($2) AND state <> 'superseded'
         ORDER BY (state = 'published') DESC",
        kind.as_str(),
        ids
    )
    .fetch_all(pool)
    .await?;
    let mut states: HashMap<Uuid, ContentLocales> = HashMap::new();
    for row in rows {
        let summary = states
            .entry(row.owner_id)
            .or_insert(ContentLocales::MISSING)
            .of(decode::<Locale>(&row.locale)?);
        if row.state == "published" {
            summary.state = LocaleState::Published;
            summary.published_number = row.number;
        } else {
            // The working copy comes after the published row: its title and time win.
            summary.has_working_copy = true;
            summary.submitted = row.state == "submitted";
            if summary.state == LocaleState::Missing {
                summary.state = if summary.submitted {
                    LocaleState::Submitted
                } else {
                    LocaleState::Draft
                };
            }
        }
        summary.title = Some(row.title);
        summary.updated_at = Some(rfc3339(row.updated_at));
    }
    Ok(states)
}

fn clean_sources(sources: &[Source]) -> ApiResult<Value> {
    if sources.len() > 30 {
        return Err(ApiError::field(
            "sources",
            "length",
            platform::texts::at_most_items(30),
        ));
    }
    let mut cleaned = Vec::new();
    for (i, source) in sources.iter().enumerate() {
        let title = text(&format!("sources/{i}/title"), &source.title, 200)?;
        let url = source.url.trim();
        if !url.starts_with("https://") || !is_safe_href(url) || url.chars().count() > 2000 {
            return Err(ApiError::field(
                format!("sources/{i}/url"),
                "href",
                texts::content_source_url(),
            ));
        }
        cleaned.push(Source {
            title,
            url: url.to_owned(),
        });
    }
    Ok(json!(cleaned))
}

fn clean_tools(tools: &[ToolVersion]) -> ApiResult<Value> {
    if tools.len() > 20 {
        return Err(ApiError::field(
            "toolVersions",
            "length",
            platform::texts::at_most_items(20),
        ));
    }
    let mut cleaned = Vec::new();
    for (i, tool) in tools.iter().enumerate() {
        cleaned.push(ToolVersion {
            tool: text(&format!("toolVersions/{i}/tool"), &tool.tool, 60)?,
            version: text(&format!("toolVersions/{i}/version"), &tool.version, 40)?,
        });
    }
    Ok(json!(cleaned))
}

fn parse_day(value: &str) -> ApiResult<time::Date> {
    let format = time::macros::format_description!("[year]-[month]-[day]");
    time::Date::parse(value.trim(), &format)
        .map_err(|_| ApiError::field("lastChecked", "format", platform::texts::invalid_value()))
}

fn day(date: time::Date) -> String {
    let format = time::macros::format_description!("[year]-[month]-[day]");
    date.format(&format).unwrap_or_default()
}

impl Content {
    /// Changes a lesson's shared metadata on a locked lesson. `check_labs`: refuse a related lab
    /// that does not exist (the importer does not: the lab may come next).
    pub(crate) async fn write_meta(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        course: Uuid,
        patch: &LessonMetaPatch,
        check_labs: bool,
    ) -> ApiResult<()> {
        if let Some(Some(level)) = patch.level
            && !crate::domain::LEVELS.contains(&level)
        {
            return Err(ApiError::field("level", "range", texts::level_range()));
        }
        if let Some(Some(seconds)) = patch.duration_seconds {
            platform::input::range("durationSeconds", seconds, 0, 86_400)?;
        }
        let sources = patch.sources.as_deref().map(clean_sources).transpose()?;
        let tools = patch
            .tool_versions
            .as_deref()
            .map(clean_tools)
            .transpose()?;
        let last_checked = match &patch.last_checked {
            Some(Some(value)) => Some(parse_day(value)?),
            _ => None,
        };
        if let Some(lessons) = &patch.prerequisite_lessons {
            if lessons.len() > 20 {
                return Err(ApiError::field(
                    "prerequisiteLessons",
                    "length",
                    platform::texts::at_most_items(20),
                ));
            }
            let known: HashSet<Uuid> = sqlx::query_scalar!(
                "SELECT id FROM catalog.lessons WHERE course_id = $1 AND id = ANY($2) AND id <> $3",
                course,
                lessons,
                id
            )
            .fetch_all(&mut *conn)
            .await?
            .into_iter()
            .collect();
            if let Some(i) = lessons.iter().position(|l| !known.contains(l)) {
                return Err(ApiError::field(
                    format!("prerequisiteLessons/{i}"),
                    "reference",
                    texts::content_prerequisite_unknown(),
                ));
            }
        }
        if let Some(labs) = &patch.related_labs {
            if labs.len() > 20 {
                return Err(ApiError::field(
                    "relatedLabs",
                    "length",
                    platform::texts::at_most_items(20),
                ));
            }
            if let Some(i) = labs.iter().position(|lab| !is_slug(lab) || lab.len() > 80) {
                return Err(ApiError::field(
                    format!("relatedLabs/{i}"),
                    "format",
                    texts::content_template_format(),
                ));
            }
            if check_labs {
                let known = self.refs.lab_titles(labs, Locale::Uz).await?;
                if let Some(i) = labs.iter().position(|lab| !known.contains_key(lab)) {
                    return Err(ApiError::field(
                        format!("relatedLabs/{i}"),
                        "reference",
                        texts::content_lab_not_found(),
                    ));
                }
            }
        }
        sqlx::query!(
            "UPDATE catalog.lessons SET
               level = CASE WHEN $2 THEN $3 ELSE level END,
               prerequisite_lessons = coalesce($4, prerequisite_lessons),
               sources = coalesce($5, sources),
               related_labs = coalesce($6, related_labs),
               last_checked = CASE WHEN $7 THEN $8 ELSE last_checked END,
               tool_versions = coalesce($9, tool_versions),
               duration_seconds = CASE WHEN $10 THEN $11 ELSE duration_seconds END,
               updated_at = now()
             WHERE id = $1",
            id,
            patch.level.is_some(),
            patch.level.flatten().map(i16::from),
            patch.prerequisite_lessons.as_deref(),
            sources,
            patch.related_labs.as_deref(),
            patch.last_checked.is_some(),
            last_checked,
            tools,
            patch.duration_seconds.is_some(),
            patch.duration_seconds.flatten()
        )
        .execute(conn)
        .await?;
        Ok(())
    }

    /// The front matter and blocks of what [`ContentEditor::export`] writes.
    async fn export_parts(
        &self,
        owner: Owner,
        locale: Locale,
    ) -> ApiResult<(FrontMatter, Vec<PageBlock>)> {
        let mut conn = self.pool.acquire().await?;
        let row = match working_copy(&mut conn, owner, locale).await? {
            Some(row) => row,
            None => published_copy(&mut conn, owner, locale)
                .await?
                .ok_or_else(revision_not_found)?,
        };
        let meta = row.typed_meta()?;
        let blocks = row.typed_blocks()?;
        let mut front = FrontMatter {
            kind: Some(owner.kind.as_str().to_owned()),
            locale: Some(locale),
            title: row.title,
            summary: row.summary,
            short_title: meta.short_title,
            label: meta.label,
            goals: meta.goals,
            prerequisites_text: meta.prerequisites_text,
            ..FrontMatter::default()
        };
        match owner.kind {
            OwnerKind::Lesson => {
                let lesson = self.lesson(owner.id).await?;
                let place = sqlx::query!(
                    "SELECT c.code, m.position FROM catalog.lessons l
                     JOIN catalog.courses c ON c.id = l.course_id
                     JOIN catalog.modules m ON m.id = l.module_id
                     WHERE l.id = $1",
                    owner.id
                )
                .fetch_one(&mut *conn)
                .await?;
                let prerequisites = sqlx::query_scalar!(
                    "SELECT l.slug FROM catalog.lessons l
                     JOIN unnest($1::uuid[]) WITH ORDINALITY AS p (id, n) ON p.id = l.id
                     ORDER BY p.n",
                    &lesson.meta.prerequisite_lessons
                )
                .fetch_all(&mut *conn)
                .await?;
                front.course = Some(place.code);
                front.module = Some(place.position + 1);
                front.slug = Some(lesson.slug);
                front.duration = lesson.meta.duration_seconds.map(markdown::format_duration);
                front.level = lesson.meta.level;
                front.prerequisites = prerequisites;
                front.sources = lesson.meta.sources;
                front.related_labs = lesson.meta.related_labs;
                front.last_checked = lesson.meta.last_checked;
                front.tool_versions = lesson.meta.tool_versions;
            }
            OwnerKind::Doc => {
                let tree = docs::Tree::load(&mut conn).await?;
                let parent = tree.parent(owner.id);
                front.section = parent.and_then(|parent| tree.section_path(parent, Locale::Uz));
                front.slug = row.slug.clone();
                if locale != Locale::Uz {
                    front.page = tree.page_slug(owner.id, Locale::Uz, true);
                    if front.slug.is_none() {
                        front.slug = front.page.take();
                    }
                }
            }
        }
        Ok((front, blocks))
    }

    /// What a file says of a lesson's shared metadata, as a patch of the fields it names.
    pub(crate) async fn meta_patch_of(
        conn: &mut PgConnection,
        course: Uuid,
        front: &FrontMatter,
    ) -> ApiResult<LessonMetaPatch> {
        let prerequisite_lessons = if front.prerequisites.is_empty() {
            None
        } else {
            let rows = sqlx::query!(
                "SELECT id, slug FROM catalog.lessons WHERE course_id = $1 AND slug = ANY($2)",
                course,
                &front.prerequisites
            )
            .fetch_all(conn)
            .await?;
            let by_slug: HashMap<String, Uuid> =
                rows.into_iter().map(|row| (row.slug, row.id)).collect();
            // A lesson that is not there yet (a later file of the same import) is left out.
            Some(
                front
                    .prerequisites
                    .iter()
                    .filter_map(|slug| by_slug.get(slug).copied())
                    .collect(),
            )
        };
        Ok(LessonMetaPatch {
            level: front.level.map(Some),
            prerequisite_lessons,
            sources: (!front.sources.is_empty()).then(|| front.sources.clone()),
            related_labs: (!front.related_labs.is_empty()).then(|| front.related_labs.clone()),
            last_checked: front.last_checked.clone().map(Some),
            tool_versions: (!front.tool_versions.is_empty()).then(|| front.tool_versions.clone()),
            duration_seconds: front
                .duration
                .as_deref()
                .and_then(markdown::parse_duration)
                .map(Some),
        })
    }

    /// The draft a file holds.
    pub(crate) fn draft_of(
        front: &FrontMatter,
        blocks: Vec<Value>,
        kind: OwnerKind,
    ) -> ContentDraft {
        ContentDraft {
            title: front.title.clone(),
            summary: front.summary.clone(),
            slug: match kind {
                OwnerKind::Doc => front.slug.clone(),
                OwnerKind::Lesson => None,
            },
            goals: front.goals.clone(),
            prerequisites_text: front.prerequisites_text.clone(),
            short_title: front.short_title.clone(),
            label: front.label.clone(),
            blocks,
            base_updated_at: None,
        }
    }

    /// Publishes what the old lesson editor wrote (D-240): its title, short name and, for a text
    /// lesson, its blocks become the next published Uzbek revision at once, as that editor
    /// always worked. Nothing is written when nothing differs.
    pub(crate) async fn publish_legacy(
        conn: &mut PgConnection,
        lesson: Uuid,
        title: Option<&str>,
        short_title: Option<Option<&str>>,
        blocks: Option<&[DocBlock]>,
    ) -> ApiResult<()> {
        let owner = Owner::lesson(lesson);
        let current = published_copy(conn, owner, Locale::Uz).await?;
        let (mut new_title, mut meta, mut new_blocks, summary) = match &current {
            Some(row) => (
                row.title.clone(),
                row.typed_meta()?,
                row.typed_blocks()?,
                row.summary.clone(),
            ),
            None => (
                String::new(),
                ContentMeta::default(),
                Vec::new(),
                String::new(),
            ),
        };
        if let Some(title) = title {
            title.clone_into(&mut new_title);
        }
        if let Some(short) = short_title {
            meta.short_title = short.map(str::to_owned);
        }
        // The old editor sends back what it was given: only blocks it changed replace the new
        // ones, which may say more than it can show.
        if let Some(blocks) = blocks
            && legacy_blocks(&new_blocks) != blocks
        {
            new_blocks = from_legacy_blocks(blocks);
        }
        if let Some(row) = &current
            && row.title == new_title
            && row.typed_meta()? == meta
            && row.typed_blocks()? == new_blocks
        {
            return Ok(());
        }
        if new_title.is_empty() {
            return Ok(());
        }
        sqlx::query!(
            "UPDATE catalog.content_revisions SET state = 'superseded', search = NULL
             WHERE owner_kind = 'lesson' AND owner_id = $1 AND locale = 'uz' AND state = 'published'",
            lesson
        )
        .execute(&mut *conn)
        .await?;
        let plain = plain_text(&new_blocks);
        sqlx::query!(
            "INSERT INTO catalog.content_revisions
               (id, owner_kind, owner_id, locale, state, number, title, summary, blocks, meta,
                plain, search, published_at)
             SELECT $1, 'lesson', $2, 'uz', 'published', coalesce(max(number), 0) + 1, $3, $4, $5,
                    $6, $7, catalog.content_tsv('uz', $3, $4, $7), now()
             FROM catalog.content_revisions
             WHERE owner_kind = 'lesson' AND owner_id = $2 AND locale = 'uz'",
            Uuid::now_v7(),
            lesson,
            new_title,
            summary,
            json!(new_blocks),
            serde_json::to_value(&meta).map_err(anyhow::Error::from)?,
            plain
        )
        .execute(conn)
        .await?;
        Ok(())
    }
}

#[async_trait::async_trait]
impl ContentEditor for Content {
    async fn lesson(&self, id: Uuid) -> ApiResult<LessonContentSummary> {
        let row = sqlx::query!(
            "SELECT l.id, l.course_id, c.slug AS course_slug, l.module_id, l.slug, l.kind, l.level,
                    l.prerequisite_lessons, l.sources, l.related_labs, l.last_checked,
                    l.tool_versions, l.duration_seconds
             FROM catalog.lessons l JOIN catalog.courses c ON c.id = l.course_id
             WHERE l.id = $1",
            id
        )
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::lesson_not_found()))?;
        let locales = locale_states(&self.pool, OwnerKind::Lesson, &[id])
            .await?
            .remove(&id)
            .unwrap_or(ContentLocales::MISSING);
        Ok(LessonContentSummary {
            id: row.id,
            course_id: row.course_id,
            course_slug: row.course_slug,
            module_id: row.module_id,
            slug: row.slug,
            kind: decode(&row.kind)?,
            meta: LessonMeta {
                level: row.level.and_then(|level| u8::try_from(level).ok()),
                prerequisite_lessons: row.prerequisite_lessons,
                sources: serde_json::from_value(row.sources).map_err(anyhow::Error::from)?,
                related_labs: row.related_labs,
                last_checked: row.last_checked.map(day),
                tool_versions: serde_json::from_value(row.tool_versions)
                    .map_err(anyhow::Error::from)?,
                duration_seconds: row.duration_seconds,
            },
            locales,
        })
    }

    async fn update_lesson_meta(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: &LessonMetaPatch,
        admin: bool,
    ) -> ApiResult<()> {
        let owner = Owner::lesson(id);
        let locked = lock_owner(conn, owner).await?;
        if !admin && published_copy(conn, owner, Locale::Uz).await?.is_some() {
            return Err(
                ApiError::Conflict(texts::content_meta_locked()).with_code("lesson-published")
            );
        }
        let course = locked.course.unwrap_or_default();
        self.write_meta(conn, id, course, patch, true).await
    }

    async fn detail(&self, owner: Owner, locale: Locale) -> ApiResult<ContentDetail> {
        let mut conn = self.pool.acquire().await?;
        self.check_owner(&mut conn, owner).await?;
        let rows = sqlx::query_as::<_, RevisionRow>(concat!(
            "SELECT ",
            revision_columns!(),
            " FROM catalog.content_revisions
             WHERE owner_kind = $1 AND owner_id = $2 AND locale = $3
             ORDER BY number DESC NULLS FIRST"
        ))
        .bind(owner.kind.as_str())
        .bind(owner.id)
        .bind(locale.as_str())
        .fetch_all(&mut *conn)
        .await?;
        let mut detail = ContentDetail {
            working: None,
            published: None,
            revisions: Vec::new(),
        };
        for row in rows {
            if let (Some(number), Some(published_at)) = (row.number, row.published_at) {
                detail.revisions.push(ContentRevisionInfo {
                    id: row.id,
                    number,
                    state: decode(&row.state)?,
                    published_at: rfc3339(published_at),
                    published_by: row.published_by,
                });
            }
            match row.state.as_str() {
                "draft" | "submitted" => detail.working = Some(row.into_revision()?),
                "published" => detail.published = Some(row.into_revision()?),
                _ => {}
            }
        }
        Ok(detail)
    }

    async fn revision(&self, owner: Owner, locale: Locale, id: Uuid) -> ApiResult<Revision> {
        let row = sqlx::query_as::<_, RevisionRow>(concat!(
            "SELECT ",
            revision_columns!(),
            " FROM catalog.content_revisions
             WHERE id = $1 AND owner_kind = $2 AND owner_id = $3 AND locale = $4"
        ))
        .bind(id)
        .bind(owner.kind.as_str())
        .bind(owner.id)
        .bind(locale.as_str())
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(revision_not_found)?;
        Ok(row.into_revision()?)
    }

    async fn save_draft(
        &self,
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        draft: &ContentDraft,
        by: Actor,
    ) -> ApiResult<Revision> {
        let texts = self.check_draft(owner, locale, draft)?;
        let locked = lock_owner(conn, owner).await?;
        let working = working_copy(conn, owner, locale).await?;
        if working.as_ref().is_some_and(|w| w.state == "submitted") && !by.admin {
            return Err(submitted());
        }
        // The editor names the working copy it was opened on, or none when there was none. A copy
        // it does not name was written by someone else since.
        if working.as_ref().map(|w| rfc3339(w.updated_at)) != draft.base_updated_at {
            return Err(
                ApiError::Conflict(crate::texts::content_stale_draft()).with_code("stale-draft")
            );
        }
        if let (OwnerKind::Doc, Some(slug)) = (owner.kind, &texts.slug) {
            docs::check_sibling_slug(conn, owner.id, locked.parent, locale, slug).await?;
        }
        let row = Self::write_working(conn, owner, locale, &texts, Some(by.id)).await?;
        Ok(row.into_revision()?)
    }

    async fn discard_draft(
        &self,
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        by: Actor,
    ) -> ApiResult<Uuid> {
        lock_owner(conn, owner).await?;
        let working = working_copy(conn, owner, locale)
            .await?
            .ok_or_else(no_draft)?;
        if working.state == "submitted" && !by.admin {
            return Err(submitted());
        }
        sqlx::query!(
            "DELETE FROM catalog.content_revisions WHERE id = $1",
            working.id
        )
        .execute(conn)
        .await?;
        Ok(working.id)
    }

    async fn submit(
        &self,
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        by: Actor,
    ) -> ApiResult<Revision> {
        let locked = lock_owner(conn, owner).await?;
        let working = working_copy(conn, owner, locale)
            .await?
            .ok_or_else(no_draft)?;
        if working.state == "submitted" {
            return Err(submitted());
        }
        self.check_ready(conn, owner, &locked, locale, &working.typed_blocks()?)
            .await?;
        let row = sqlx::query_as::<_, RevisionRow>(concat!(
            "UPDATE catalog.content_revisions SET
               state = 'submitted', submitted_by = $2, submitted_at = clock_timestamp(),
               updated_at = clock_timestamp()
             WHERE id = $1 RETURNING ",
            revision_columns!()
        ))
        .bind(working.id)
        .bind(by.id)
        .fetch_one(conn)
        .await?;
        Ok(row.into_revision()?)
    }

    async fn return_draft(
        &self,
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        note: &str,
        by: Uuid,
    ) -> ApiResult<Revision> {
        let note = text("note", note, NOTE_MAX)?;
        lock_owner(conn, owner).await?;
        let working = working_copy(conn, owner, locale)
            .await?
            .ok_or_else(no_draft)?;
        if working.state != "submitted" {
            return Err(
                ApiError::Conflict(texts::content_not_submitted()).with_code("not-submitted")
            );
        }
        let row = sqlx::query_as::<_, RevisionRow>(concat!(
            "UPDATE catalog.content_revisions SET
               state = 'draft', review_note = $2, returned_by = $3,
               returned_at = clock_timestamp(), updated_at = clock_timestamp()
             WHERE id = $1 RETURNING ",
            revision_columns!()
        ))
        .bind(working.id)
        .bind(note)
        .bind(by)
        .fetch_one(conn)
        .await?;
        Ok(row.into_revision()?)
    }

    async fn publish(
        &self,
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        by: Uuid,
    ) -> ApiResult<Revision> {
        let locked = lock_owner(conn, owner).await?;
        let working = working_copy(conn, owner, locale)
            .await?
            .ok_or_else(no_draft)?;
        self.check_ready(conn, owner, &locked, locale, &working.typed_blocks()?)
            .await?;
        // A visual lesson of a course is shown to learners with a visual lesson they can open.
        if locked.kind == Some(LessonKind::Visual)
            && !super::visual::lesson_visual_ready(conn, owner.id).await?
        {
            return Err(ApiError::Unprocessable(texts::visual_lesson_not_ready()));
        }
        // The old revision first: one published row per language at any moment.
        sqlx::query!(
            "UPDATE catalog.content_revisions SET state = 'superseded', search = NULL
             WHERE owner_kind = $1 AND owner_id = $2 AND locale = $3 AND state = 'published'",
            owner.kind.as_str(),
            owner.id,
            locale.as_str()
        )
        .execute(&mut *conn)
        .await?;
        let row = sqlx::query_as::<_, RevisionRow>(concat!(
            "UPDATE catalog.content_revisions SET
               state = 'published',
               number = (SELECT coalesce(max(number), 0) + 1 FROM catalog.content_revisions
                         WHERE owner_kind = $2 AND owner_id = $3 AND locale = $4),
               search = catalog.content_tsv($4, title, summary, plain),
               published_by = $5,
               published_at = clock_timestamp(),
               updated_at = clock_timestamp()
             WHERE id = $1 RETURNING ",
            revision_columns!()
        ))
        .bind(working.id)
        .bind(owner.kind.as_str())
        .bind(owner.id)
        .bind(locale.as_str())
        .bind(by)
        .fetch_one(&mut *conn)
        .await?;
        if owner.kind == OwnerKind::Doc {
            docs::refresh_paths(conn).await?;
        }
        Ok(row.into_revision()?)
    }

    async fn restore(
        &self,
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        id: Uuid,
        by: Actor,
    ) -> ApiResult<(Revision, i32)> {
        lock_owner(conn, owner).await?;
        let source = sqlx::query_as::<_, RevisionRow>(concat!(
            "SELECT ",
            revision_columns!(),
            " FROM catalog.content_revisions
             WHERE id = $1 AND owner_kind = $2 AND owner_id = $3 AND locale = $4
               AND state IN ('published', 'superseded')"
        ))
        .bind(id)
        .bind(owner.kind.as_str())
        .bind(owner.id)
        .bind(locale.as_str())
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(revision_not_found)?;
        if !by.admin {
            if source.created_by != Some(by.id) {
                return Err(ApiError::Forbidden);
            }
            let working = working_copy(conn, owner, locale).await?;
            if working.is_some_and(|w| w.state == "submitted") {
                return Err(submitted());
            }
        }
        let number = source.number.unwrap_or_default();
        let texts = DraftTexts {
            content: CleanContent {
                title: source.title.clone(),
                summary: source.summary.clone(),
                blocks: source.typed_blocks()?,
            },
            slug: source.slug.clone(),
            meta: source.typed_meta()?,
        };
        let row = Self::write_working(conn, owner, locale, &texts, Some(by.id)).await?;
        Ok((row.into_revision()?, number))
    }

    async fn export(&self, owner: Owner, locale: Locale) -> ApiResult<String> {
        self.check_owner(&mut *self.pool.acquire().await?, owner)
            .await?;
        let (front, blocks) = self.export_parts(owner, locale).await?;
        Ok(markdown::render(&front, &blocks))
    }

    async fn import(
        &self,
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        source: &str,
        by: Actor,
    ) -> ApiResult<Revision> {
        if source.len() > markdown::SOURCE_MAX_BYTES {
            return Err(ApiError::field(
                "/source",
                "size",
                texts::content_too_large(markdown::SOURCE_MAX_BYTES / 1024),
            ));
        }
        let document = markdown::parse(source).map_err(ApiError::Validation)?;
        let front = &document.front;
        let other_kind = front
            .kind
            .as_deref()
            .is_some_and(|kind| kind != owner.kind.as_str());
        if other_kind || front.locale.is_some_and(|l| l != locale) {
            return Err(ApiError::field(
                "/source",
                "target",
                texts::md_other_target(),
            ));
        }
        let mut draft = Self::draft_of(front, document.blocks.clone(), owner.kind);
        // A file is imported over whatever working copy there is.
        draft.base_updated_at = working_copy(conn, owner, locale)
            .await?
            .map(|w| rfc3339(w.updated_at));
        let revision = self.save_draft(conn, owner, locale, &draft, by).await?;
        if owner.kind == OwnerKind::Lesson {
            let lesson = Owner::lesson(owner.id);
            let course = sqlx::query_scalar!(
                "SELECT course_id FROM catalog.lessons WHERE id = $1",
                owner.id
            )
            .fetch_one(&mut *conn)
            .await?;
            let patch = Self::meta_patch_of(conn, course, front).await?;
            // A teacher's file does not change the shared data of a lesson learners see.
            let open = by.admin || published_copy(conn, lesson, Locale::Uz).await?.is_none();
            if open && !patch.changed().is_empty() {
                self.write_meta(conn, owner.id, course, &patch, false)
                    .await?;
            }
        }
        Ok(revision)
    }

    async fn review_queue(&self) -> anyhow::Result<Vec<ContentReviewItem>> {
        let rows = sqlx::query!(
            r#"
            SELECT r.id, r.owner_kind, r.owner_id, r.locale, r.title, r.submitted_by,
                   r.submitted_at AS "submitted_at!", l.course_id AS "course_id?",
                   c.title AS "course_title?",
                   NOT EXISTS (
                     SELECT 1 FROM catalog.content_revisions p
                     WHERE p.owner_kind = r.owner_kind AND p.owner_id = r.owner_id
                       AND p.locale = r.locale AND p.state = 'published') AS "first!"
            FROM catalog.content_revisions r
            LEFT JOIN catalog.lessons l ON r.owner_kind = 'lesson' AND l.id = r.owner_id
            LEFT JOIN catalog.courses c ON c.id = l.course_id
            WHERE r.state = 'submitted'
            ORDER BY r.submitted_at, r.id
            "#
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(ContentReviewItem {
                    kind: decode(&row.owner_kind)?,
                    id: row.owner_id,
                    locale: decode(&row.locale)?,
                    revision: row.id,
                    title: row.title,
                    course_id: row.course_id,
                    course_title: row.course_title,
                    first: row.first,
                    submitted_by: row.submitted_by,
                    submitted_at: rfc3339(row.submitted_at),
                })
            })
            .collect()
    }

    async fn course_teachers(&self, course: Uuid) -> ApiResult<Vec<Uuid>> {
        let known = sqlx::query_scalar!("SELECT id FROM catalog.courses WHERE id = $1", course)
            .fetch_optional(&self.pool)
            .await?;
        if known.is_none() {
            return Err(ApiError::not_found(texts::course_not_found()));
        }
        Ok(sqlx::query_scalar!(
            "SELECT user_id FROM catalog.course_teachers WHERE course_id = $1
             ORDER BY added_at, user_id",
            course
        )
        .fetch_all(&self.pool)
        .await?)
    }

    async fn set_course_teachers(
        &self,
        conn: &mut PgConnection,
        course: Uuid,
        users: &[Uuid],
        by: Uuid,
    ) -> ApiResult<()> {
        if users.len() > TEACHERS_MAX {
            return Err(ApiError::field(
                "userIds",
                "length",
                platform::texts::at_most_items(TEACHERS_MAX),
            ));
        }
        sqlx::query!(
            "SELECT id FROM catalog.courses WHERE id = $1 FOR UPDATE",
            course
        )
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::course_not_found()))?;
        sqlx::query!(
            "DELETE FROM catalog.course_teachers WHERE course_id = $1 AND user_id <> ALL($2)",
            course,
            users
        )
        .execute(&mut *conn)
        .await?;
        sqlx::query!(
            "INSERT INTO catalog.course_teachers (course_id, user_id, added_by)
             SELECT $1, user_id, $3 FROM unnest($2::uuid[]) AS u (user_id)
             ON CONFLICT DO NOTHING",
            course,
            users,
            by
        )
        .execute(conn)
        .await?;
        Ok(())
    }

    async fn taught_course_of_lesson(
        &self,
        user: Uuid,
        lesson: Uuid,
    ) -> anyhow::Result<Option<Uuid>> {
        Ok(sqlx::query_scalar!(
            "SELECT l.course_id FROM catalog.lessons l
             JOIN catalog.course_teachers t ON t.course_id = l.course_id AND t.user_id = $1
             WHERE l.id = $2",
            user,
            lesson
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    async fn teacher_content(&self, user: Uuid) -> anyhow::Result<TeacherContent> {
        let courses = sqlx::query!(
            "SELECT c.id, c.slug, c.code, c.title FROM catalog.courses c
             JOIN catalog.course_teachers t ON t.course_id = c.id AND t.user_id = $1
             ORDER BY c.title, c.id",
            user
        )
        .fetch_all(&self.pool)
        .await?;
        let ids: Vec<Uuid> = courses.iter().map(|c| c.id).collect();
        let modules = sqlx::query!(
            "SELECT id, course_id, title FROM catalog.modules WHERE course_id = ANY($1)
             ORDER BY position, id",
            &ids
        )
        .fetch_all(&self.pool)
        .await?;
        let lessons = sqlx::query!(
            "SELECT id, module_id, slug, kind FROM catalog.lessons WHERE course_id = ANY($1)
             ORDER BY position, id",
            &ids
        )
        .fetch_all(&self.pool)
        .await?;
        let lesson_ids: Vec<Uuid> = lessons.iter().map(|l| l.id).collect();
        let mut states = locale_states(&self.pool, OwnerKind::Lesson, &lesson_ids).await?;
        let mut by_module: HashMap<Uuid, Vec<TeacherLesson>> = HashMap::new();
        for lesson in lessons {
            by_module
                .entry(lesson.module_id)
                .or_default()
                .push(TeacherLesson {
                    id: lesson.id,
                    slug: lesson.slug,
                    kind: decode(&lesson.kind)?,
                    locales: states.remove(&lesson.id).unwrap_or(ContentLocales::MISSING),
                });
        }
        let mut by_course: HashMap<Uuid, Vec<TeacherModule>> = HashMap::new();
        for module in modules {
            by_course
                .entry(module.course_id)
                .or_default()
                .push(TeacherModule {
                    id: module.id,
                    title: module.title,
                    lessons: by_module.remove(&module.id).unwrap_or_default(),
                });
        }
        let drafts = sqlx::query!(
            r#"
            SELECT r.owner_id, l.course_id, r.locale, r.title, r.state, r.review_note, r.updated_at
            FROM catalog.content_revisions r
            JOIN catalog.lessons l ON l.id = r.owner_id
            WHERE r.owner_kind = 'lesson' AND r.state IN ('draft', 'submitted')
              AND l.course_id = ANY($1) AND $2 IN (r.created_by, r.updated_by, r.submitted_by)
            ORDER BY r.updated_at DESC, r.id
            "#,
            &ids,
            user
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(TeacherContent {
            courses: courses
                .into_iter()
                .map(|course| TeacherCourse {
                    modules: by_course.remove(&course.id).unwrap_or_default(),
                    id: course.id,
                    slug: course.slug,
                    code: course.code,
                    title: course.title,
                })
                .collect(),
            drafts: drafts
                .into_iter()
                .map(|row| {
                    Ok(TeacherDraft {
                        lesson_id: row.owner_id,
                        course_id: row.course_id,
                        locale: decode(&row.locale)?,
                        title: row.title,
                        state: decode::<RevisionState>(&row.state)?,
                        review_note: row.review_note,
                        updated_at: rfc3339(row.updated_at),
                    })
                })
                .collect::<anyhow::Result<_>>()?,
        })
    }

    async fn create_lesson(
        &self,
        conn: &mut PgConnection,
        course: Uuid,
        new: &NewTeacherLesson,
        by: Uuid,
    ) -> ApiResult<Uuid> {
        let kind = match new.kind.as_str() {
            "text" => LessonKind::Text,
            "visual" => LessonKind::Visual,
            _ => return Err(ApiError::Unprocessable(texts::content_teacher_kind())),
        };
        let visual = match (kind, new.visual_id) {
            (LessonKind::Visual, Some(id)) => {
                if !super::visual::usable_by(conn, id, by).await? {
                    return Err(ApiError::field(
                        "visualId",
                        "reference",
                        texts::visual_id_unknown(),
                    ));
                }
                Some(id)
            }
            (LessonKind::Visual, None) => {
                return Err(ApiError::field(
                    "visualId",
                    "required",
                    texts::page_field_required(),
                ));
            }
            (_, Some(_)) => {
                return Err(ApiError::field(
                    "visualId",
                    "unknown",
                    texts::page_unknown_field(),
                ));
            }
            (_, None) => None,
        };
        let title = text("title", &new.title, crate::blocks::TITLE_MAX)?;
        sqlx::query!(
            "SELECT id FROM catalog.courses WHERE id = $1 FOR UPDATE",
            course
        )
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::course_not_found()))?;
        let module = sqlx::query_scalar!(
            "SELECT id FROM catalog.modules WHERE id = $1 AND course_id = $2",
            new.module_id,
            course
        )
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::module_not_found()))?;
        let wanted = slug_or_from(new.slug.as_deref(), &title)?;
        let slug = match new.slug {
            Some(_) => wanted,
            None => free_slug(conn, course, wanted).await?,
        };
        let id = Self::insert_lesson(conn, course, module, &slug, &title, kind).await?;
        if visual.is_some() {
            super::visual::attach_to_lesson(conn, id, visual, false).await?;
        }
        let texts = DraftTexts {
            content: CleanContent {
                title,
                summary: String::new(),
                blocks: Vec::new(),
            },
            slug: None,
            meta: ContentMeta::default(),
        };
        Self::write_working(conn, Owner::lesson(id), Locale::Uz, &texts, Some(by)).await?;
        Ok(id)
    }

    async fn docs_tree(&self) -> anyhow::Result<Vec<AdminDocNode>> {
        docs::admin_tree(&self.pool).await
    }

    async fn create_doc_node(&self, conn: &mut PgConnection, new: &NewDocNode) -> ApiResult<Uuid> {
        docs::create_node(conn, new).await
    }

    async fn move_doc_node(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: &DocNodePatch,
    ) -> ApiResult<()> {
        docs::move_node(conn, id, patch).await
    }

    async fn name_doc_section(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        locale: Locale,
        name: &SectionName,
    ) -> ApiResult<()> {
        docs::name_section(conn, id, locale, name).await
    }

    async fn delete_doc_node(&self, conn: &mut PgConnection, id: Uuid) -> ApiResult<()> {
        docs::delete_node(conn, id).await
    }
}

impl Content {
    /// 404 when the owner does not exist, 422 for a docs section.
    async fn check_owner(&self, conn: &mut PgConnection, owner: Owner) -> ApiResult<()> {
        match owner.kind {
            OwnerKind::Lesson => {
                sqlx::query_scalar!("SELECT id FROM catalog.lessons WHERE id = $1", owner.id)
                    .fetch_optional(conn)
                    .await?
                    .map(|_| ())
                    .ok_or_else(|| ApiError::not_found(texts::lesson_not_found()))
            }
            OwnerKind::Doc => {
                let kind = sqlx::query_scalar!(
                    "SELECT kind FROM catalog.doc_nodes WHERE id = $1",
                    owner.id
                )
                .fetch_optional(conn)
                .await?
                .ok_or_else(|| ApiError::not_found(texts::doc_node_not_found()))?;
                if kind == "page" {
                    Ok(())
                } else {
                    Err(ApiError::Unprocessable(texts::doc_wrong_kind()))
                }
            }
        }
    }

    /// Adds a text lesson at the end of a module. The course is locked.
    pub(crate) async fn insert_text_lesson(
        conn: &mut PgConnection,
        course: Uuid,
        module: Uuid,
        slug: &str,
        title: &str,
    ) -> ApiResult<Uuid> {
        Self::insert_lesson(conn, course, module, slug, title, LessonKind::Text).await
    }

    /// A new lesson of `kind` (text or visual) at the end of a module.
    async fn insert_lesson(
        conn: &mut PgConnection,
        course: Uuid,
        module: Uuid,
        slug: &str,
        title: &str,
        kind: LessonKind,
    ) -> ApiResult<Uuid> {
        let id = Uuid::now_v7();
        sqlx::query!(
            "INSERT INTO catalog.lessons (id, course_id, module_id, slug, kind, position, title)
             SELECT $1, $2, $3, $4, $6, coalesce(max(position) + 1, 0), $5
             FROM catalog.lessons WHERE module_id = $3",
            id,
            course,
            module,
            slug,
            title,
            kind.as_str()
        )
        .execute(conn)
        .await
        .map_err(|error| match platform::input::violated_unique(&error) {
            Some("lessons_course_id_slug_key") => ApiError::Conflict(texts::lesson_slug_taken()),
            _ => error.into(),
        })?;
        Ok(id)
    }
}

#[async_trait::async_trait]
impl CourseTeachers for Content {
    async fn teaches(&self, user: Uuid, course: Uuid) -> anyhow::Result<bool> {
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM catalog.course_teachers
                              WHERE user_id = $1 AND course_id = $2) AS "found!""#,
            user,
            course
        )
        .fetch_one(&self.pool)
        .await?)
    }

    async fn courses_of(&self, user: Uuid) -> anyhow::Result<Vec<Uuid>> {
        Ok(sqlx::query_scalar!(
            "SELECT course_id FROM catalog.course_teachers WHERE user_id = $1 ORDER BY course_id",
            user
        )
        .fetch_all(&self.pool)
        .await?)
    }
}

#[async_trait::async_trait]
impl LessonReader for Content {
    async fn reading(&self, lesson: Uuid, locale: Locale) -> anyhow::Result<Option<LessonReading>> {
        let Some(row) = sqlx::query!(
            r#"
            SELECT l.course_id, coalesce(l.level, c.level) AS "level!", l.prerequisite_lessons,
                   l.sources, l.related_labs, l.last_checked, l.tool_versions,
                   r.locale, r.summary, r.blocks, r.meta
            FROM catalog.lessons l
            JOIN catalog.courses c ON c.id = l.course_id
            JOIN catalog.content_revisions r ON r.owner_kind = 'lesson' AND r.owner_id = l.id
              AND r.state = 'published' AND r.locale IN ($2, 'uz')
            WHERE l.id = $1 AND EXISTS (
                SELECT 1 FROM catalog.content_revisions u
                WHERE u.owner_kind = 'lesson' AND u.owner_id = l.id AND u.locale = 'uz'
                  AND u.state = 'published')
            ORDER BY (r.locale = $2) DESC
            LIMIT 1
            "#,
            lesson,
            locale.as_str()
        )
        .fetch_optional(&self.pool)
        .await?
        else {
            return Ok(None);
        };
        let found: Locale = decode(&row.locale)?;
        let meta: ContentMeta = serde_json::from_value(row.meta)?;
        let blocks: Vec<PageBlock> = serde_json::from_value(row.blocks)?;
        let blocks = self.for_readers(blocks, Some(row.course_id), found).await?;
        let titles = self.refs.lab_titles(&row.related_labs, found).await?;
        let related_labs = row
            .related_labs
            .iter()
            .filter_map(|id| {
                titles.get(id).map(|title| RelatedLab {
                    id: id.clone(),
                    title: title.clone(),
                })
            })
            .collect();
        let prerequisites = sqlx::query!(
            r#"
            SELECT l.id, l.slug, coalesce(t.title, u.title) AS "title!"
            FROM unnest($1::uuid[]) WITH ORDINALITY AS p (id, n)
            JOIN catalog.lessons l ON l.id = p.id
            JOIN catalog.content_revisions u ON u.owner_kind = 'lesson' AND u.owner_id = l.id
              AND u.locale = 'uz' AND u.state = 'published'
            LEFT JOIN catalog.content_revisions t ON t.owner_kind = 'lesson' AND t.owner_id = l.id
              AND t.locale = $2 AND t.state = 'published'
            ORDER BY p.n
            "#,
            &row.prerequisite_lessons,
            found.as_str()
        )
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(|p| Prerequisite {
            id: p.id,
            slug: p.slug,
            title: p.title,
        })
        .collect();
        Ok(Some(LessonReading {
            locale: found,
            locale_fallback: found != locale,
            summary: row.summary,
            blocks,
            goals: meta.goals,
            prerequisites_text: meta.prerequisites_text,
            level: crate::domain::level_from_db(row.level)?,
            sources: serde_json::from_value(row.sources)?,
            related_labs,
            last_checked: row.last_checked.map(day),
            tool_versions: serde_json::from_value(row.tool_versions)?,
            prerequisites,
        }))
    }

    async fn lesson_seconds(&self, course: Uuid) -> anyhow::Result<HashMap<Uuid, i32>> {
        let rows = sqlx::query!(
            "SELECT l.id, l.kind, l.duration_seconds, r.plain
             FROM catalog.lessons l
             JOIN catalog.content_revisions r ON r.owner_kind = 'lesson' AND r.owner_id = l.id
               AND r.locale = 'uz' AND r.state = 'published'
             WHERE l.course_id = $1",
            course
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                let seconds = match row.duration_seconds {
                    Some(seconds) => seconds,
                    None if row.kind == LessonKind::Text.as_str() => reading_seconds(&row.plain),
                    None => 0,
                };
                (seconds > 0).then_some((row.id, seconds))
            })
            .collect())
    }
}
