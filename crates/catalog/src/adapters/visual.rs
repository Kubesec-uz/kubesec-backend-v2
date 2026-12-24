//! Visual lessons (step 21, D-250 to D-254): storage of the revisions, the public route, and what
//! the rest of the catalog asks about a visual lesson (does it exist, which lessons show it).

use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use platform::error::{ApiError, ApiResult, InvalidField, Problem};
use platform::http::ApiPath;
use platform::i18n::{Locale, RequestLocale};
use platform::input::violated_unique;
use platform::time_fmt::{parse_rfc3339, rfc3339};
use platform::vocab::decode;
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::app::visual::{
    NewVisual, PublicVisualLesson, VisualActor, VisualDetail, VisualDraft, VisualEditor,
    VisualExport, VisualFormat, VisualLabRef, VisualLabs, VisualLanguageFlags, VisualReviewItem,
    VisualRevision, VisualRevisionInfo, VisualRevisionState, VisualSummary,
};
use crate::texts;
use crate::visual::{
    FileError, VisualData, check, emit_json, emit_yaml, is_visual_slug, parse_file,
};

const PROBLEM: &str = "application/problem+json";
/// Longest note of a returned working copy.
const NOTE_MAX: usize = 1000;

/// Visual lessons over PostgreSQL. It is the state of the public route ([`visual_router`]) and
/// the admin module's [`VisualEditor`].
#[derive(Clone)]
pub struct Visuals {
    pool: PgPool,
    labs: Option<Arc<dyn VisualLabs>>,
}

impl std::fmt::Debug for Visuals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Visuals")
            .field("labs", &self.labs.is_some())
            .finish_non_exhaustive()
    }
}

struct RevisionRow {
    id: Uuid,
    state: String,
    number: Option<i32>,
    data: serde_json::Value,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
    created_by: Option<Uuid>,
    updated_by: Option<Uuid>,
    submitted_at: Option<OffsetDateTime>,
    submitted_by: Option<Uuid>,
    review_note: Option<String>,
    returned_at: Option<OffsetDateTime>,
    published_at: Option<OffsetDateTime>,
    published_by: Option<Uuid>,
}

impl RevisionRow {
    fn is_submitted(&self) -> bool {
        self.state == VisualRevisionState::Submitted.as_str()
    }

    fn into_revision(self) -> anyhow::Result<VisualRevision> {
        let data: VisualData = serde_json::from_value(self.data)?;
        Ok(VisualRevision {
            id: self.id,
            state: decode(&self.state)?,
            number: self.number,
            languages: data.languages(),
            data,
            created_at: rfc3339(self.created_at),
            updated_at: rfc3339(self.updated_at),
            created_by: self.created_by,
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

fn not_found() -> ApiError {
    ApiError::not_found(texts::visual_not_found())
}

fn revision_not_found() -> ApiError {
    ApiError::not_found(texts::visual_revision_not_found())
}

fn no_draft() -> ApiError {
    ApiError::Conflict(texts::visual_no_draft()).with_code("no-draft")
}

fn stale_draft() -> ApiError {
    ApiError::Conflict(texts::visual_stale_draft()).with_code("stale-draft")
}

fn submitted() -> ApiError {
    ApiError::Conflict(texts::visual_submitted()).with_code("submitted")
}

fn slug_error(error: sqlx::Error) -> ApiError {
    match violated_unique(&error) {
        Some("visual_lessons_slug_key") => {
            ApiError::Conflict(texts::visual_slug_taken()).with_code("slug-taken")
        }
        _ => error.into(),
    }
}

fn clean_slug(slug: &str) -> ApiResult<&str> {
    let slug = slug.trim();
    if is_visual_slug(slug) {
        Ok(slug)
    } else {
        Err(ApiError::field(
            "slug",
            "format",
            texts::visual_slug_format(),
        ))
    }
}

/// Locks the visual lesson's row for the transaction, so that two changes of one visual lesson
/// run one after the other, and returns its slug; 404 when there is none.
async fn lock(conn: &mut PgConnection, id: Uuid) -> ApiResult<String> {
    sqlx::query_scalar!(
        "SELECT slug FROM catalog.visual_lessons WHERE id = $1 FOR UPDATE",
        id
    )
    .fetch_optional(conn)
    .await?
    .ok_or_else(not_found)
}

/// The working copy of a visual lesson.
async fn working(conn: &mut PgConnection, visual: Uuid) -> sqlx::Result<Option<RevisionRow>> {
    sqlx::query_as!(
        RevisionRow,
        "SELECT id, state, number, data, created_at, updated_at, created_by, updated_by,
                submitted_at, submitted_by, review_note, returned_at, published_at, published_by
         FROM catalog.visual_revisions
         WHERE visual_id = $1 AND state IN ('draft', 'submitted')",
        visual
    )
    .fetch_optional(conn)
    .await
}

/// One revision of a visual lesson.
async fn revision_row(
    conn: &mut PgConnection,
    visual: Uuid,
    revision: Uuid,
) -> ApiResult<RevisionRow> {
    sqlx::query_as!(
        RevisionRow,
        "SELECT id, state, number, data, created_at, updated_at, created_by, updated_by,
                submitted_at, submitted_by, review_note, returned_at, published_at, published_by
         FROM catalog.visual_revisions
         WHERE id = $1 AND visual_id = $2",
        revision,
        visual
    )
    .fetch_optional(conn)
    .await?
    .ok_or_else(revision_not_found)
}

/// Writes `data` as the working copy and returns its id: a new draft, or the document of the
/// working copy there is. `as_draft` makes a submitted working copy a draft again.
async fn write_working(
    conn: &mut PgConnection,
    visual: Uuid,
    current: Option<&RevisionRow>,
    data: &VisualData,
    by: Uuid,
    as_draft: bool,
) -> ApiResult<Uuid> {
    let json = serde_json::to_value(data).map_err(anyhow::Error::from)?;
    match current {
        // The time of the statement, not of the transaction: every write gives a working copy
        // an `updated_at` no editor has seen (`baseUpdatedAt`).
        Some(row) => {
            sqlx::query!(
                "UPDATE catalog.visual_revisions SET
                   data = $2,
                   updated_by = $3,
                   updated_at = clock_timestamp(),
                   state = CASE WHEN $4 THEN 'draft' ELSE state END
                 WHERE id = $1",
                row.id,
                json,
                by,
                as_draft
            )
            .execute(conn)
            .await?;
            Ok(row.id)
        }
        None => {
            let id = Uuid::now_v7();
            sqlx::query!(
                "INSERT INTO catalog.visual_revisions
                   (id, visual_id, state, data, created_by, updated_by, created_at, updated_at)
                 VALUES ($1, $2, 'draft', $3, $4, $4, clock_timestamp(), clock_timestamp())",
                id,
                visual,
                json,
                by
            )
            .execute(conn)
            .await?;
            Ok(id)
        }
    }
}

/// True when a visual lesson with this id exists (any state). What a `visual` block or a visual
/// lesson of a course checks before it names one.
pub async fn visual_exists(conn: &mut PgConnection, id: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM catalog.visual_lessons WHERE id = $1) AS "exists!""#,
        id
    )
    .fetch_one(conn)
    .await
}

/// Points a lesson of kind `visual` at its visual lesson (`None`: at nothing yet). 422 when no
/// visual lesson has the id, or when learners already see the course and the visual lesson has
/// nothing published.
pub(crate) async fn attach_to_lesson(
    conn: &mut PgConnection,
    lesson: Uuid,
    visual: Option<Uuid>,
    course_published: bool,
) -> ApiResult<()> {
    if let Some(id) = visual
        && !visual_exists(conn, id).await?
    {
        return Err(ApiError::field(
            "content.visualId",
            "reference",
            texts::visual_id_unknown(),
        ));
    }
    sqlx::query!(
        "UPDATE catalog.lessons SET visual_id = $2 WHERE id = $1 AND kind = 'visual'",
        lesson,
        visual
    )
    .execute(&mut *conn)
    .await?;
    if course_published {
        let ready = sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
              SELECT 1 FROM catalog.visual_revisions
              WHERE visual_id = $1 AND state = 'published') AS "ready!"
            "#,
            visual
        )
        .fetch_one(conn)
        .await?;
        if !ready {
            return Err(ApiError::Unprocessable(texts::published_lesson_incomplete(
                texts::missing_visual(),
            )));
        }
    }
    Ok(())
}

/// Titles of the visual lessons of a course that learners could not open: no visual lesson is
/// chosen, or the chosen one has nothing published. In course order.
pub(crate) async fn unfinished_lessons(
    conn: &mut PgConnection,
    course: Uuid,
) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar!(
        "SELECT l.title
         FROM catalog.lessons l JOIN catalog.modules m ON m.id = l.module_id
         WHERE l.course_id = $1 AND l.kind = 'visual'
           AND EXISTS (
             SELECT 1 FROM catalog.content_revisions u
             WHERE u.owner_kind = 'lesson' AND u.owner_id = l.id
               AND u.locale = 'uz' AND u.state = 'published')
           AND NOT EXISTS (
             SELECT 1 FROM catalog.visual_revisions r
             WHERE r.visual_id = l.visual_id AND r.state = 'published')
         ORDER BY m.position, l.position",
        course
    )
    .fetch_all(conn)
    .await
}

/// True when the lesson of kind `visual` shows a visual lesson with a published revision.
pub(crate) async fn lesson_visual_ready(
    conn: &mut PgConnection,
    lesson: Uuid,
) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"
        SELECT EXISTS (
          SELECT 1 FROM catalog.lessons l
          JOIN catalog.visual_revisions r ON r.visual_id = l.visual_id AND r.state = 'published'
          WHERE l.id = $1) AS "ready!"
        "#,
        lesson
    )
    .fetch_one(conn)
    .await
}

/// True when `user` may build a lesson of a course on the visual lesson: they created it, or
/// it has a published revision.
pub(crate) async fn usable_by(
    conn: &mut PgConnection,
    visual: Uuid,
    user: Uuid,
) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"
        SELECT EXISTS (
          SELECT 1 FROM catalog.visual_lessons v
          WHERE v.id = $1
            AND (v.created_by = $2 OR EXISTS (
              SELECT 1 FROM catalog.visual_revisions r
              WHERE r.visual_id = v.id AND r.state = 'published'))) AS "usable!"
        "#,
        visual,
        user
    )
    .fetch_one(conn)
    .await
}

/// The visual lesson a lesson row points at.
pub(crate) async fn lesson_visual_id(pool: &PgPool, lesson: Uuid) -> sqlx::Result<Option<Uuid>> {
    Ok(sqlx::query_scalar!(
        "SELECT visual_id FROM catalog.lessons WHERE id = $1",
        lesson
    )
    .fetch_optional(pool)
    .await?
    .flatten())
}

/// Slug and Uzbek title of visual lessons, by id, for content that names them (a `visual` block
/// of a lesson or docs page). `published` is false when readers could not open it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualName {
    /// Slug.
    pub slug: String,
    /// Title of the published revision in the asked language (else Uzbek); of the working copy
    /// in Uzbek when nothing is published.
    pub title: Option<String>,
    /// Whether a revision is published.
    pub published: bool,
}

impl Visuals {
    /// Visual lessons over the shared pool. Without [`Visuals::with_labs`] the lab a lesson
    /// offers is neither checked nor shown.
    pub fn new(pool: PgPool) -> Self {
        Self { pool, labs: None }
    }

    /// Adds the lab templates (the labs module, through the composition root).
    #[must_use]
    pub fn with_labs(mut self, labs: Option<Arc<dyn VisualLabs>>) -> Self {
        self.labs = labs;
        self
    }

    /// True when a visual lesson with this id exists (any state).
    pub async fn exists(&self, id: Uuid) -> anyhow::Result<bool> {
        let mut conn = self.pool.acquire().await?;
        Ok(visual_exists(&mut conn, id).await?)
    }

    /// Slug and title of the visual lessons with these ids, for a reader of `locale`; unknown
    /// ids are left out.
    pub async fn names(
        &self,
        ids: &[Uuid],
        locale: Locale,
    ) -> anyhow::Result<HashMap<Uuid, VisualName>> {
        let rows = sqlx::query!(
            r#"
            SELECT v.id, v.slug, r.state AS "state?", r.data AS "data?"
            FROM catalog.visual_lessons v
            LEFT JOIN LATERAL (
              SELECT state, data FROM catalog.visual_revisions
              WHERE visual_id = v.id AND state IN ('draft', 'submitted', 'published')
              ORDER BY (state = 'published') DESC
              LIMIT 1) r ON true
            WHERE v.id = ANY($1)
            "#,
            ids
        )
        .fetch_all(&self.pool)
        .await?;
        let mut names = HashMap::new();
        for row in rows {
            let published = row.state.as_deref() == Some("published");
            let data: Option<VisualData> = row.data.map(serde_json::from_value).transpose()?;
            let title = data.map(|data| {
                let locale = if published {
                    data.locale_for(locale)
                } else {
                    Locale::Uz
                };
                data.title.pick(locale).to_owned()
            });
            names.insert(
                row.id,
                VisualName {
                    slug: row.slug,
                    title,
                    published,
                },
            );
        }
        Ok(names)
    }

    /// The lab a document offers, when the labs module knows it and learners can start it.
    async fn lab_ref(&self, data: &VisualData) -> Option<VisualLabRef> {
        let id = data.lab_template.as_ref()?;
        let labs = self.labs.as_ref()?;
        match labs.lab(id).await {
            Ok(Some(lab)) if lab.published => Some(VisualLabRef {
                id: id.clone(),
                title: lab.title,
            }),
            Ok(_) => None,
            Err(error) => {
                // The lesson is worth more than its last link.
                tracing::warn!(error = %format!("{error:#}"), template = %id, "visual lesson: the lab template was not read");
                None
            }
        }
    }

    /// Refuses a document that offers a lab template nobody made. Checked when the working copy
    /// goes to review or is published, not on every save: a draft may name a lab that is made
    /// next.
    async fn check_lab(&self, row: &RevisionRow) -> ApiResult<()> {
        let Some(labs) = &self.labs else {
            return Ok(());
        };
        let Some(id) = row.data.get("labTemplate").and_then(|id| id.as_str()) else {
            return Ok(());
        };
        if labs.lab(id).await?.is_none() {
            return Err(ApiError::Validation(vec![InvalidField::new(
                "/data/labTemplate",
                "reference",
                texts::visual_lab_unknown(),
            )]));
        }
        Ok(())
    }

    async fn public(
        &self,
        slug: String,
        data: VisualData,
        published_at: Option<OffsetDateTime>,
        asked: Locale,
    ) -> PublicVisualLesson {
        let locale = data.locale_for(asked);
        let lab_template = self.lab_ref(&data).await;
        let resolved = data.resolve(locale);
        PublicVisualLesson {
            slug,
            locale,
            locale_fallback: locale != asked,
            title: resolved.title,
            summary: resolved.summary,
            duration: resolved.duration,
            level: resolved.level,
            goals: resolved.goals,
            sources: resolved.sources,
            last_checked: resolved.last_checked,
            tool_versions: resolved.tool_versions,
            scene: resolved.scene,
            steps: resolved.steps,
            lab_template,
            published_at: published_at.map(rfc3339).unwrap_or_default(),
        }
    }

    /// The published visual lesson with this slug as a reader without an account gets it
    /// (D-254): a published docs page shows it in a `visual` block, or a lesson learners see in
    /// a published free course is it or shows it in a block. `None` otherwise: also when it
    /// exists and is read through its course only.
    pub async fn open_by_slug(
        &self,
        slug: &str,
        asked: Locale,
    ) -> anyhow::Result<Option<PublicVisualLesson>> {
        let row = sqlx::query!(
            r#"
            SELECT r.data, r.published_at,
                   (EXISTS (
                      SELECT 1 FROM catalog.content_revisions c
                      WHERE c.owner_kind = 'doc' AND c.state = 'published'
                        AND catalog.shows_visual(c.blocks, v.id))
                    OR EXISTS (
                      SELECT 1 FROM catalog.lessons l
                      JOIN catalog.courses co ON co.id = l.course_id
                      WHERE co.status = 'published' AND co.price_plan = 'free'
                        AND EXISTS (
                          SELECT 1 FROM catalog.content_revisions u
                          WHERE u.owner_kind = 'lesson' AND u.owner_id = l.id
                            AND u.locale = 'uz' AND u.state = 'published')
                        AND (l.visual_id = v.id OR EXISTS (
                          SELECT 1 FROM catalog.content_revisions c
                          WHERE c.owner_kind = 'lesson' AND c.owner_id = l.id
                            AND c.state = 'published'
                            AND catalog.shows_visual(c.blocks, v.id))))) AS "open!"
            FROM catalog.visual_lessons v
            JOIN catalog.visual_revisions r ON r.visual_id = v.id AND r.state = 'published'
            WHERE v.slug = $1
            "#,
            slug
        )
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row.filter(|row| row.open) else {
            return Ok(None);
        };
        let data: VisualData = serde_json::from_value(row.data)?;
        Ok(Some(
            self.public(slug.to_owned(), data, row.published_at, asked)
                .await,
        ))
    }

    /// The published visual lesson `slug` as a lesson of a course shows it: the lesson is it, or
    /// a published text of the lesson has it in a `visual` block. The caller has checked that
    /// the reader may open the lesson.
    pub async fn of_lesson_named(
        &self,
        lesson: Uuid,
        slug: &str,
        asked: Locale,
    ) -> anyhow::Result<Option<PublicVisualLesson>> {
        let row = sqlx::query!(
            "SELECT r.data, r.published_at
             FROM catalog.visual_lessons v
             JOIN catalog.visual_revisions r ON r.visual_id = v.id AND r.state = 'published'
             WHERE v.slug = $2
               AND (EXISTS (SELECT 1 FROM catalog.lessons l
                            WHERE l.id = $1 AND l.visual_id = v.id)
                    OR EXISTS (
                      SELECT 1 FROM catalog.content_revisions c
                      WHERE c.owner_kind = 'lesson' AND c.owner_id = $1
                        AND c.state = 'published'
                        AND catalog.shows_visual(c.blocks, v.id)))",
            lesson,
            slug
        )
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let data: VisualData = serde_json::from_value(row.data)?;
        Ok(Some(
            self.public(slug.to_owned(), data, row.published_at, asked)
                .await,
        ))
    }

    /// Slug of the visual lesson a lesson of a course shows.
    pub async fn slug_of_lesson(&self, lesson: Uuid) -> anyhow::Result<Option<String>> {
        Ok(sqlx::query_scalar!(
            "SELECT v.slug FROM catalog.lessons l
             JOIN catalog.visual_lessons v ON v.id = l.visual_id
             WHERE l.id = $1",
            lesson
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    /// The published visual lesson a lesson of a course shows. The caller has checked that the
    /// reader may open the lesson.
    pub async fn of_lesson(
        &self,
        lesson: Uuid,
        asked: Locale,
    ) -> anyhow::Result<Option<PublicVisualLesson>> {
        let row = sqlx::query!(
            "SELECT v.slug, r.data, r.published_at
             FROM catalog.lessons l
             JOIN catalog.visual_lessons v ON v.id = l.visual_id
             JOIN catalog.visual_revisions r ON r.visual_id = v.id AND r.state = 'published'
             WHERE l.id = $1",
            lesson
        )
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let data: VisualData = serde_json::from_value(row.data)?;
        Ok(Some(
            self.public(row.slug, data, row.published_at, asked).await,
        ))
    }

    /// The revision as it is stored now.
    async fn stored(
        conn: &mut PgConnection,
        visual: Uuid,
        revision: Uuid,
    ) -> ApiResult<VisualRevision> {
        Ok(revision_row(conn, visual, revision)
            .await?
            .into_revision()?)
    }
}

impl Visuals {
    /// The visual lessons, by slug: all of them, or the ones `author` created.
    async fn list(&self, author: Option<Uuid>) -> anyhow::Result<Vec<VisualSummary>> {
        let rows = sqlx::query!(
            r#"
            SELECT v.id, v.slug,
                   (SELECT count(*) FROM catalog.lessons l WHERE l.visual_id = v.id) AS "lessons!",
                   r.state AS "state?", r.number, r.data AS "data?",
                   r.updated_at AS "updated_at?", r.published_at
            FROM catalog.visual_lessons v
            LEFT JOIN catalog.visual_revisions r
              ON r.visual_id = v.id AND r.state IN ('draft', 'submitted', 'published')
            WHERE $1::uuid IS NULL OR v.created_by = $1
            ORDER BY v.slug, (r.state = 'published')
            "#,
            author
        )
        .fetch_all(&self.pool)
        .await?;
        let mut visuals: Vec<VisualSummary> = Vec::new();
        for row in rows {
            if visuals.last().is_none_or(|visual| visual.id != row.id) {
                visuals.push(VisualSummary {
                    id: row.id,
                    slug: row.slug,
                    title: None,
                    working: None,
                    published_number: None,
                    published_at: None,
                    updated_at: None,
                    languages: None,
                    lessons: row.lessons,
                });
            }
            let (Some(state), Some(data), Some(visual)) = (row.state, row.data, visuals.last_mut())
            else {
                continue;
            };
            let state: VisualRevisionState = decode(&state)?;
            let data: VisualData = serde_json::from_value(data)?;
            if state == VisualRevisionState::Published {
                visual.published_number = row.number;
                visual.published_at = row.published_at.map(rfc3339);
            } else {
                visual.working = Some(state);
            }
            // The working copy comes first: its texts are what the editor opens.
            if visual.title.is_none() {
                visual.title = Some(data.title.uz.clone());
                visual.updated_at = row.updated_at.map(rfc3339);
                visual.languages = Some(VisualLanguageFlags::from(&data.languages()));
            }
        }
        Ok(visuals)
    }
}

#[async_trait::async_trait]
impl VisualEditor for Visuals {
    async fn visuals(&self) -> anyhow::Result<Vec<VisualSummary>> {
        self.list(None).await
    }

    async fn visuals_of(&self, author: Uuid) -> anyhow::Result<Vec<VisualSummary>> {
        self.list(Some(author)).await
    }

    async fn author(&self, id: Uuid) -> ApiResult<Option<Uuid>> {
        let row = sqlx::query!(
            "SELECT created_by FROM catalog.visual_lessons WHERE id = $1",
            id
        )
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(not_found)?;
        Ok(row.created_by)
    }

    async fn review_queue(&self) -> anyhow::Result<Vec<VisualReviewItem>> {
        let rows = sqlx::query!(
            r#"
            SELECT v.id, v.slug, r.id AS revision, r.data, r.submitted_by,
                   r.submitted_at AS "submitted_at!",
                   NOT EXISTS (
                     SELECT 1 FROM catalog.visual_revisions p
                     WHERE p.visual_id = v.id AND p.state = 'published') AS "first!"
            FROM catalog.visual_revisions r
            JOIN catalog.visual_lessons v ON v.id = r.visual_id
            WHERE r.state = 'submitted'
            ORDER BY r.submitted_at, r.id
            "#
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                let data: VisualData = serde_json::from_value(row.data)?;
                Ok(VisualReviewItem {
                    id: row.id,
                    slug: row.slug,
                    revision: row.revision,
                    title: data.title.uz,
                    first: row.first,
                    submitted_by: row.submitted_by,
                    submitted_at: rfc3339(row.submitted_at),
                })
            })
            .collect()
    }

    async fn visual(&self, id: Uuid) -> ApiResult<VisualDetail> {
        let visual = sqlx::query!(
            "SELECT slug, created_at FROM catalog.visual_lessons WHERE id = $1",
            id
        )
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(not_found)?;
        let rows = sqlx::query_as!(
            RevisionRow,
            "SELECT id, state, number, data, created_at, updated_at, created_by, updated_by,
                    submitted_at, submitted_by, review_note, returned_at, published_at,
                    published_by
             FROM catalog.visual_revisions
             WHERE visual_id = $1
             ORDER BY number DESC NULLS FIRST",
            id
        )
        .fetch_all(&self.pool)
        .await?;
        let mut detail = VisualDetail {
            id,
            slug: visual.slug,
            created_at: rfc3339(visual.created_at),
            working: None,
            published: None,
            revisions: Vec::new(),
        };
        for row in rows {
            if let (Some(number), Some(published_at)) = (row.number, row.published_at) {
                detail.revisions.push(VisualRevisionInfo {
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

    async fn revision(&self, id: Uuid, revision: Uuid) -> ApiResult<VisualRevision> {
        let mut conn = self.pool.acquire().await?;
        Self::stored(&mut conn, id, revision).await
    }

    async fn create(
        &self,
        conn: &mut PgConnection,
        new: &NewVisual,
        by: VisualActor,
    ) -> ApiResult<Uuid> {
        let slug = clean_slug(&new.slug)?;
        let data = new
            .data
            .as_ref()
            .map(check)
            .transpose()
            .map_err(ApiError::Validation)?;
        let id = Uuid::now_v7();
        sqlx::query!(
            "INSERT INTO catalog.visual_lessons (id, slug, created_by) VALUES ($1, $2, $3)",
            id,
            slug,
            by.id()
        )
        .execute(&mut *conn)
        .await
        .map_err(slug_error)?;
        if let Some(data) = &data {
            write_working(conn, id, None, data, by.id(), true).await?;
        }
        Ok(id)
    }

    async fn save_draft(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        draft: &VisualDraft,
        by: VisualActor,
    ) -> ApiResult<VisualRevision> {
        let base = draft
            .base_updated_at
            .as_deref()
            .map(|base| {
                parse_rfc3339(base).ok_or_else(|| {
                    ApiError::field("baseUpdatedAt", "format", platform::texts::invalid_value())
                })
            })
            .transpose()?;
        let data = check(&draft.data).map_err(ApiError::Validation)?;
        lock(conn, id).await?;
        let current = working(conn, id).await?;
        // The editor names the working copy it loaded; anything else was written by someone
        // else since (or thrown away, or published).
        if current.as_ref().map(|row| row.updated_at) != base {
            return Err(stale_draft());
        }
        if current.as_ref().is_some_and(RevisionRow::is_submitted) && !by.is_administrator() {
            return Err(submitted());
        }
        let revision = write_working(conn, id, current.as_ref(), &data, by.id(), false).await?;
        Self::stored(conn, id, revision).await
    }

    async fn discard_draft(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        by: VisualActor,
    ) -> ApiResult<Uuid> {
        lock(conn, id).await?;
        let current = working(conn, id).await?.ok_or_else(no_draft)?;
        if current.is_submitted() && !by.is_administrator() {
            return Err(submitted());
        }
        sqlx::query!(
            "DELETE FROM catalog.visual_revisions WHERE id = $1",
            current.id
        )
        .execute(conn)
        .await?;
        Ok(current.id)
    }

    async fn submit(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        by: VisualActor,
    ) -> ApiResult<VisualRevision> {
        lock(conn, id).await?;
        let current = working(conn, id).await?.ok_or_else(no_draft)?;
        if current.is_submitted() {
            return Err(submitted());
        }
        self.check_lab(&current).await?;
        sqlx::query!(
            "UPDATE catalog.visual_revisions SET
               state = 'submitted',
               submitted_by = $2,
               submitted_at = clock_timestamp(),
               review_note = NULL,
               returned_by = NULL,
               returned_at = NULL,
               updated_at = clock_timestamp()
             WHERE id = $1",
            current.id,
            by.id()
        )
        .execute(&mut *conn)
        .await?;
        Self::stored(conn, id, current.id).await
    }

    async fn return_draft(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        note: &str,
        by: Uuid,
    ) -> ApiResult<VisualRevision> {
        let note = note.trim();
        if note.is_empty() || note.chars().count() > NOTE_MAX {
            return Err(ApiError::field(
                "note",
                "length",
                platform::texts::length_between(1, NOTE_MAX),
            ));
        }
        lock(conn, id).await?;
        let current = working(conn, id).await?.ok_or_else(no_draft)?;
        if !current.is_submitted() {
            return Err(
                ApiError::Conflict(texts::visual_not_submitted()).with_code("not-submitted")
            );
        }
        sqlx::query!(
            "UPDATE catalog.visual_revisions SET
               state = 'draft',
               review_note = $2,
               returned_by = $3,
               returned_at = clock_timestamp(),
               updated_at = clock_timestamp()
             WHERE id = $1",
            current.id,
            note,
            by
        )
        .execute(&mut *conn)
        .await?;
        Self::stored(conn, id, current.id).await
    }

    async fn publish(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        by: Uuid,
    ) -> ApiResult<VisualRevision> {
        lock(conn, id).await?;
        let current = working(conn, id).await?.ok_or_else(no_draft)?;
        self.check_lab(&current).await?;
        // The old revision first: one published row per visual lesson at any moment.
        sqlx::query!(
            "UPDATE catalog.visual_revisions SET state = 'superseded'
             WHERE visual_id = $1 AND state = 'published'",
            id
        )
        .execute(&mut *conn)
        .await?;
        sqlx::query!(
            "UPDATE catalog.visual_revisions SET
               state = 'published',
               number = (SELECT coalesce(max(number), 0) + 1 FROM catalog.visual_revisions
                         WHERE visual_id = $2),
               published_by = $3,
               published_at = clock_timestamp(),
               updated_at = clock_timestamp()
             WHERE id = $1",
            current.id,
            id,
            by
        )
        .execute(&mut *conn)
        .await?;
        Self::stored(conn, id, current.id).await
    }

    async fn restore(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        revision: Uuid,
        by: VisualActor,
    ) -> ApiResult<(VisualRevision, i32)> {
        lock(conn, id).await?;
        let source = revision_row(conn, id, revision).await?;
        let Some(number) = source.number else {
            // A working copy is not a revision to go back to.
            return Err(revision_not_found());
        };
        if !by.is_administrator() && source.created_by != Some(by.id()) {
            return Err(ApiError::Forbidden);
        }
        let current = working(conn, id).await?;
        if current.as_ref().is_some_and(RevisionRow::is_submitted) && !by.is_administrator() {
            return Err(submitted());
        }
        let data: VisualData = serde_json::from_value(source.data).map_err(anyhow::Error::from)?;
        let draft = write_working(conn, id, current.as_ref(), &data, by.id(), true).await?;
        Ok((Self::stored(conn, id, draft).await?, number))
    }

    async fn import(
        &self,
        conn: &mut PgConnection,
        source: &str,
        by: VisualActor,
    ) -> ApiResult<(Uuid, bool)> {
        let file = parse_file(source).map_err(|error| {
            ApiError::Unprocessable(match error {
                FileError::Unreadable(reason) => texts::visual_source_unreadable(reason),
                FileError::Shape => texts::visual_source_shape(),
            })
        })?;
        let slug = clean_slug(&file.slug)?;
        let data = check(&file.data).map_err(ApiError::Validation)?;
        let known = sqlx::query_scalar!(
            "SELECT id FROM catalog.visual_lessons WHERE slug = $1 FOR UPDATE",
            slug
        )
        .fetch_optional(&mut *conn)
        .await?;
        let Some(id) = known else {
            let id = Uuid::now_v7();
            sqlx::query!(
                "INSERT INTO catalog.visual_lessons (id, slug, created_by) VALUES ($1, $2, $3)",
                id,
                slug,
                by.id()
            )
            .execute(&mut *conn)
            .await
            .map_err(slug_error)?;
            write_working(conn, id, None, &data, by.id(), true).await?;
            return Ok((id, true));
        };
        let current = working(conn, id).await?;
        if current.as_ref().is_some_and(RevisionRow::is_submitted) && !by.is_administrator() {
            return Err(submitted());
        }
        write_working(conn, id, current.as_ref(), &data, by.id(), true).await?;
        Ok((id, false))
    }

    async fn export(&self, id: Uuid, format: VisualFormat) -> ApiResult<VisualExport> {
        let detail = self.visual(id).await?;
        let revision = detail.working.or(detail.published).ok_or_else(no_draft)?;
        let source = match format {
            VisualFormat::Yaml => emit_yaml(&detail.slug, &revision.data)?,
            VisualFormat::Json => emit_json(&detail.slug, &revision.data)?,
        };
        Ok(VisualExport {
            slug: detail.slug,
            format,
            source,
        })
    }
}

#[async_trait::async_trait]
impl crate::app::content::VisualLookup for Visuals {
    async fn visuals(
        &self,
        ids: &[Uuid],
        locale: Locale,
        published_only: bool,
    ) -> anyhow::Result<HashMap<Uuid, crate::app::content::VisualRef>> {
        Ok(self
            .names(ids, locale)
            .await?
            .into_iter()
            .filter(|(_, name)| name.published || !published_only)
            .map(|(id, name)| {
                let visual = crate::app::content::VisualRef {
                    title: name.title.unwrap_or_else(|| name.slug.clone()),
                    slug: name.slug,
                };
                (id, visual)
            })
            .collect())
    }
}

/// The public route of visual lessons (OpenAPI-annotated).
pub fn visual_router() -> OpenApiRouter<Visuals> {
    OpenApiRouter::new().routes(routes!(get_visual_lesson))
}

/// A visual lesson, as readers without an account get it.
///
/// The published document in one language: the request's (`Accept-Language`) when every text of
/// the lesson exists in it, else Uzbek with `localeFallback: true`. A visual lesson that is the
/// content of a course lesson is answered here only while one of those courses is published and
/// free; otherwise learners of the course read it at
/// `GET /api/v1/me/learning/courses/{slug}/lessons/{lesson_slug}/visual`.
#[utoipa::path(
    get, path = "/api/v1/visual-lessons/{slug}", tag = "catalog",
    params(("slug" = String, Path, description = "Slug of the visual lesson")),
    responses(
        (status = 200, description = "The visual lesson", body = PublicVisualLesson),
        (status = 404, description = "No such visual lesson, nothing of it is published, or it is read through its course", body = Problem, content_type = PROBLEM),
    )
)]
async fn get_visual_lesson(
    State(visuals): State<Visuals>,
    RequestLocale(locale): RequestLocale,
    ApiPath(slug): ApiPath<String>,
) -> ApiResult<Json<PublicVisualLesson>> {
    if !is_visual_slug(&slug) {
        return Err(not_found());
    }
    let lesson = visuals
        .open_by_slug(&slug, locale)
        .await?
        .ok_or_else(not_found)?;
    Ok(Json(lesson))
}
