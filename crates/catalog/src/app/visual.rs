//! Visual lessons as other modules see them (step 21, D-250 to D-254): what the admin module
//! calls to edit one, and the shapes the admin, public and learner routes answer with.

use platform::error::ApiResult;
use platform::i18n::Locale;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::visual::{
    ResolvedScene, ResolvedStep, VisualData, VisualLanguages, VisualSource, VisualToolVersion,
};

platform::string_enum! {
    /// State of a revision of a visual lesson.
    pub enum VisualRevisionState {
        /// Being written; readers do not see it.
        Draft = "draft",
        /// Waiting for an administrator; its author cannot change it.
        Submitted = "submitted",
        /// What readers get.
        Published = "published",
        /// Was published; a later revision replaced it.
        Superseded = "superseded",
    }
}

platform::string_enum! {
    /// Format of an exported visual lesson.
    pub enum VisualFormat {
        /// YAML.
        Yaml = "yaml",
        /// JSON.
        Json = "json",
    }
}

/// A working copy of a visual lesson that waits for review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VisualReviewItem {
    /// Id of the visual lesson.
    pub id: Uuid,
    /// Its slug.
    pub slug: String,
    /// The working copy.
    pub revision: Uuid,
    /// Uzbek title of the working copy.
    pub title: String,
    /// True when nothing of the visual lesson is published yet.
    pub first: bool,
    /// Who sent it.
    pub submitted_by: Option<Uuid>,
    /// When (RFC 3339).
    pub submitted_at: String,
}

/// Who changes a visual lesson.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualActor {
    /// An administrator: may change a submitted working copy, return and publish.
    Administrator(Uuid),
    /// An author (a teacher): cannot change a working copy once it is submitted.
    Author(Uuid),
}

impl VisualActor {
    /// The user.
    pub fn id(self) -> Uuid {
        match self {
            Self::Administrator(id) | Self::Author(id) => id,
        }
    }

    /// True for an administrator.
    pub fn is_administrator(self) -> bool {
        matches!(self, Self::Administrator(_))
    }
}

/// One saved state of a visual lesson.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VisualRevision {
    /// Id.
    pub id: Uuid,
    /// State.
    pub state: VisualRevisionState,
    /// 1, 2, … in the order of publishing; `null` for a working copy.
    pub number: Option<i32>,
    /// The document, in all languages.
    pub data: VisualData,
    /// Which languages the document has, and what the others lack.
    pub languages: VisualLanguages,
    /// When it was first saved (RFC 3339).
    pub created_at: String,
    /// When it was last saved, submitted, returned or published (RFC 3339). A save sends it back
    /// as `baseUpdatedAt`.
    pub updated_at: String,
    /// Who saved it first.
    pub created_by: Option<Uuid>,
    /// Who saved it last.
    pub updated_by: Option<Uuid>,
    /// When it was submitted for review (RFC 3339).
    pub submitted_at: Option<String>,
    /// Who submitted it.
    pub submitted_by: Option<Uuid>,
    /// Why an administrator returned it; `null` once it is submitted again.
    pub review_note: Option<String>,
    /// When it was returned (RFC 3339).
    pub returned_at: Option<String>,
    /// When it was published (RFC 3339).
    pub published_at: Option<String>,
    /// The administrator who published it.
    pub published_by: Option<Uuid>,
}

/// A published or superseded revision in the history list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VisualRevisionInfo {
    /// Id.
    pub id: Uuid,
    /// Number.
    pub number: i32,
    /// `published` or `superseded`.
    pub state: VisualRevisionState,
    /// When it was published (RFC 3339).
    pub published_at: String,
    /// The administrator who published it.
    pub published_by: Option<Uuid>,
}

/// Which languages a document has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct VisualLanguageFlags {
    /// Uzbek: always.
    pub uz: bool,
    /// Russian.
    pub ru: bool,
    /// English.
    pub en: bool,
}

impl From<&VisualLanguages> for VisualLanguageFlags {
    fn from(languages: &VisualLanguages) -> Self {
        Self {
            uz: languages.uz.present,
            ru: languages.ru.present,
            en: languages.en.present,
        }
    }
}

/// A visual lesson in the admin list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VisualSummary {
    /// Id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Uzbek title of the working copy, else of the published revision; `null` when nothing is
    /// written yet.
    pub title: Option<String>,
    /// State of the working copy (`draft` or `submitted`); `null` when there is none.
    pub working: Option<VisualRevisionState>,
    /// Number of the published revision.
    pub published_number: Option<i32>,
    /// When it was published (RFC 3339).
    pub published_at: Option<String>,
    /// When the working copy, else the published revision, last changed (RFC 3339).
    pub updated_at: Option<String>,
    /// The languages of the working copy, else of the published revision.
    pub languages: Option<VisualLanguageFlags>,
    /// How many lessons of courses show it.
    pub lessons: i64,
}

/// A visual lesson, for the editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VisualDetail {
    /// Id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// When it was created (RFC 3339).
    pub created_at: String,
    /// The working copy (`draft` or `submitted`), if there is one.
    pub working: Option<VisualRevision>,
    /// What readers get, if anything is published.
    pub published: Option<VisualRevision>,
    /// Published and superseded revisions, newest first.
    pub revisions: Vec<VisualRevisionInfo>,
}

/// A visual lesson to create.
#[derive(Debug, Clone, PartialEq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewVisual {
    /// Slug: a lowercase letter, then lowercase letters, digits and hyphens; 2 to 60 characters.
    /// It cannot change later.
    pub slug: String,
    /// The first draft; without it the visual lesson starts with no working copy.
    #[serde(default)]
    #[schema(value_type = Option<VisualData>)]
    pub data: Option<serde_json::Value>,
}

/// Body of `PUT …/draft`.
#[derive(Debug, Clone, PartialEq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisualDraft {
    /// The document. A field that is not in the format is refused (422 with its JSON pointer).
    #[schema(value_type = VisualData)]
    pub data: serde_json::Value,
    /// `updatedAt` of the working copy the editor loaded; absent when it loaded none. When the
    /// working copy is no longer that one, the save is refused (409 `stale-draft`).
    #[serde(default)]
    pub base_updated_at: Option<String>,
}

/// Body of `POST …/return`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisualReturn {
    /// What the author should change (1 to 1000 characters).
    pub note: String,
}

/// Body of `POST /admin/visual-lessons/validate`.
#[derive(Debug, Clone, PartialEq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisualCheck {
    /// The document to check.
    #[schema(value_type = Object)]
    pub data: serde_json::Value,
}

/// One problem of a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct VisualProblem {
    /// JSON pointer of the value in the request body (`/data/scene/links/0/from`).
    pub field: String,
    /// What kind of problem: `required`, `unknown`, `type`, `length`, `range`, `format`,
    /// `duplicate`, `reference`, `overlap`, `loop`, `href`, `date`, `invalid`.
    pub code: String,
    /// The problem in the request's language.
    pub message: String,
}

/// Answer of `POST /admin/visual-lessons/validate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct VisualValidation {
    /// True when the document can be saved.
    pub valid: bool,
    /// Every problem found; empty when valid.
    pub errors: Vec<VisualProblem>,
    /// The languages of a valid document.
    pub languages: Option<VisualLanguages>,
}

/// Body of `POST /admin/visual-lessons/import`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisualImport {
    /// The file: YAML or JSON with the keys `slug` and `data`, as an export writes it.
    pub source: String,
}

/// An exported visual lesson.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct VisualExport {
    /// Slug.
    pub slug: String,
    /// Format of `source`.
    pub format: VisualFormat,
    /// The file: `slug` and `data` (the working copy, else the published revision).
    pub source: String,
}

/// The lab offered on the last step of a visual lesson.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct VisualLabRef {
    /// Lab template id.
    pub id: String,
    /// Its title.
    pub title: String,
}

/// A visual lesson as readers get it: the published document in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicVisualLesson {
    /// Slug.
    pub slug: String,
    /// Language of the texts: the request's (`Accept-Language`) when every text of the lesson
    /// exists in it, else `uz`.
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for. The whole lesson falls
    /// back, never one text.
    pub locale_fallback: bool,
    /// Title.
    pub title: String,
    /// What the lesson is about.
    pub summary: String,
    /// Minutes a learner needs.
    pub duration: u16,
    /// Level 1 to 3.
    pub level: u8,
    /// What the learner knows afterwards.
    pub goals: Vec<String>,
    /// Where the statements were checked.
    pub sources: Vec<VisualSource>,
    /// The day the statements were last checked (`2026-12-23`).
    pub last_checked: Option<String>,
    /// Tools the lesson was checked with.
    pub tool_versions: Vec<VisualToolVersion>,
    /// The picture.
    pub scene: ResolvedScene,
    /// The steps in order. Each names the state of every link and node of the scene.
    pub steps: Vec<ResolvedStep>,
    /// The lab offered on the last step; `null` when the lesson names none, or its template is
    /// not published.
    pub lab_template: Option<VisualLabRef>,
    /// When this revision was published (RFC 3339).
    pub published_at: String,
}

/// A visual lesson another content names (a lesson of a course, a `visual` block).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct VisualRef {
    /// Slug: `GET /api/v1/visual-lessons/{slug}`.
    pub slug: String,
}

/// What the catalog needs to know of a lab template (the labs module answers; D-254).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualLab {
    /// Title.
    pub title: String,
    /// Whether a version is published: learners can start it.
    pub published: bool,
}

/// Lab templates, for the lab a visual lesson offers. The catalog cannot read the labs module
/// (labs depends on the catalog), so the composition root gives it this.
#[async_trait::async_trait]
pub trait VisualLabs: Send + Sync + 'static {
    /// The template with this id; `None` when there is none.
    async fn lab(&self, id: &str) -> anyhow::Result<Option<VisualLab>>;
}

/// Editing of visual lessons (admin module; later the teacher routes). Changes run on the
/// caller's transaction, like [`PageEditor`](super::pages::PageEditor), so that they commit with
/// their audit entry.
#[async_trait::async_trait]
pub trait VisualEditor: Send + Sync + 'static {
    /// Every visual lesson, by slug.
    async fn visuals(&self) -> anyhow::Result<Vec<VisualSummary>>;
    /// The visual lessons `author` created, by slug.
    async fn visuals_of(&self, author: Uuid) -> anyhow::Result<Vec<VisualSummary>>;
    /// Who created the visual lesson (`None` for one a command or migration made); 404 when
    /// there is none.
    async fn author(&self, id: Uuid) -> ApiResult<Option<Uuid>>;
    /// The working copies that wait for review, the oldest first.
    async fn review_queue(&self) -> anyhow::Result<Vec<VisualReviewItem>>;
    /// One visual lesson; 404 when there is none.
    async fn visual(&self, id: Uuid) -> ApiResult<VisualDetail>;
    /// One revision of a visual lesson (a working copy too); 404 when it is not one.
    async fn revision(&self, id: Uuid, revision: Uuid) -> ApiResult<VisualRevision>;
    /// Creates a visual lesson, with `new.data` as its first draft when given, and returns its
    /// id. 409 `slug-taken`.
    async fn create(
        &self,
        conn: &mut PgConnection,
        new: &NewVisual,
        by: VisualActor,
    ) -> ApiResult<Uuid>;
    /// Checks `draft.data` and saves it as the working copy. 409 `stale-draft` when the working
    /// copy is not the one `draft.base_updated_at` names; 409 `submitted` for an author while it
    /// is in review.
    async fn save_draft(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        draft: &VisualDraft,
        by: VisualActor,
    ) -> ApiResult<VisualRevision>;
    /// Deletes the working copy and returns its id; 409 `no-draft` when there is none.
    async fn discard_draft(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        by: VisualActor,
    ) -> ApiResult<Uuid>;
    /// Sends the draft to review. 409 `no-draft`, 409 `submitted` when it already is.
    async fn submit(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        by: VisualActor,
    ) -> ApiResult<VisualRevision>;
    /// Returns a submitted working copy to its author with a note. 409 `not-submitted`.
    async fn return_draft(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        note: &str,
        by: Uuid,
    ) -> ApiResult<VisualRevision>;
    /// Publishes the working copy (a draft or a submitted one) under the next number; the
    /// revision that was published becomes superseded. 409 `no-draft`.
    async fn publish(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        by: Uuid,
    ) -> ApiResult<VisualRevision>;
    /// Copies a published or superseded revision into the working copy (a draft) and returns it
    /// together with the number of the revision it came from. An author restores only a
    /// revision they wrote (403).
    async fn restore(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        revision: Uuid,
        by: VisualActor,
    ) -> ApiResult<(VisualRevision, i32)>;
    /// Reads a file (YAML or JSON with `slug` and `data`) and saves its document as the working
    /// copy of the visual lesson with that slug, creating the visual lesson when there is none.
    /// Nothing is published. Returns the id and whether it was created.
    async fn import(
        &self,
        conn: &mut PgConnection,
        source: &str,
        by: VisualActor,
    ) -> ApiResult<(Uuid, bool)>;
    /// The working copy, else the published revision, as a file. 409 `no-draft` when nothing is
    /// written.
    async fn export(&self, id: Uuid, format: VisualFormat) -> ApiResult<VisualExport>;
}
