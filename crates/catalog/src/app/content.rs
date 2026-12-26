//! Lessons and docs as other modules see them (step 21): what the admin module calls to edit
//! their revisions, the docs tree and the teachers of a course; what the learning module reads
//! for a lesson page; and the ports this module needs for what a block points at.

use std::collections::HashMap;

use platform::error::ApiResult;
use platform::i18n::Locale;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::blocks::PageBlock;
use crate::domain::LessonKind;

platform::string_enum! {
    /// State of a revision of a lesson or docs page.
    pub enum RevisionState {
        /// Being written; readers do not see it.
        Draft = "draft",
        /// Sent for review: its author cannot change it until an administrator returns it.
        Submitted = "submitted",
        /// What readers get.
        Published = "published",
        /// Was published; a later revision replaced it.
        Superseded = "superseded",
    }
}

platform::string_enum! {
    /// How far a lesson or docs page is in one language.
    pub enum LocaleState {
        /// Nothing written.
        Missing = "missing",
        /// A draft only.
        Draft = "draft",
        /// A draft that waits for review, and nothing published.
        Submitted = "submitted",
        /// Published.
        Published = "published",
    }
}

platform::string_enum! {
    /// What a revision belongs to.
    pub enum OwnerKind {
        /// A lesson.
        Lesson = "lesson",
        /// A docs page.
        Doc = "doc",
    }
}

/// The lesson or docs page a revision belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Owner {
    /// Lesson or docs page.
    pub kind: OwnerKind,
    /// `lessons.id` or `doc_nodes.id`.
    pub id: Uuid,
}

impl Owner {
    /// A lesson.
    pub fn lesson(id: Uuid) -> Self {
        Self {
            kind: OwnerKind::Lesson,
            id,
        }
    }

    /// A docs page.
    pub fn doc(id: Uuid) -> Self {
        Self {
            kind: OwnerKind::Doc,
            id,
        }
    }

    /// The audit target of the owner's text in one language: `lesson:<id>:<locale>`.
    pub fn target(self, locale: Locale) -> String {
        format!("{}:{}:{locale}", self.kind, self.id)
    }
}

/// Who changes a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Actor {
    /// The user.
    pub id: Uuid,
    /// An administrator: may change a submitted copy, publish, return, and restore any revision.
    pub admin: bool,
}

/// What an author writes of a lesson or docs page in one language.
#[derive(Debug, Clone, PartialEq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContentDraft {
    /// Title (1 to 200 characters).
    pub title: String,
    /// Summary (at most 600 characters).
    #[serde(default)]
    pub summary: String,
    /// Docs pages: the page's slug in this language. The Uzbek text needs one (made from the
    /// title when absent); another language without one uses the Uzbek slug. Refused for
    /// lessons.
    #[serde(default)]
    pub slug: Option<String>,
    /// Lessons: what the learner will be able to do (at most 12, each at most 300 characters).
    #[serde(default)]
    pub goals: Vec<String>,
    /// Lessons: what the learner should know before, in words (at most 12).
    #[serde(default)]
    pub prerequisites_text: Vec<String>,
    /// Lessons: short name for "next: …" links (at most 50 characters).
    #[serde(default)]
    pub short_title: Option<String>,
    /// Docs pages: the page's name in the navigation, when shorter than the title (at most 80
    /// characters).
    #[serde(default)]
    pub label: Option<String>,
    /// Blocks in order (at most 300 and 400 KiB). A field or block type that is not listed is
    /// refused (422 with its JSON pointer); fields that only answers carry are ignored.
    #[schema(value_type = Vec<PageBlock>)]
    pub blocks: Vec<serde_json::Value>,
    /// `updatedAt` of the working copy this text was written from; absent or `null` when there
    /// was none. When the working copy is another one by now, or there is one where there was
    /// none, the answer is 409 `stale-draft`.
    #[serde(default)]
    pub base_updated_at: Option<String>,
}

/// The metadata of a revision that belongs to its language (stored as `meta`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ContentMeta {
    /// Goals.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub goals: Vec<String>,
    /// Prerequisites in words.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub prerequisites_text: Vec<String>,
    /// Short name of a lesson.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub short_title: Option<String>,
    /// Navigation name of a docs page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// One saved state of a lesson or docs page in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Revision {
    /// Id.
    pub id: Uuid,
    /// State.
    pub state: RevisionState,
    /// 1, 2, … in the order of publishing; `null` for a working copy.
    pub number: Option<i32>,
    /// Title.
    pub title: String,
    /// Summary.
    pub summary: String,
    /// Docs pages: the slug in this language; `null`: the Uzbek one.
    pub slug: Option<String>,
    /// Goals (lessons).
    pub goals: Vec<String>,
    /// Prerequisites in words (lessons).
    pub prerequisites_text: Vec<String>,
    /// Short name (lessons).
    pub short_title: Option<String>,
    /// Navigation name (docs pages).
    pub label: Option<String>,
    /// Blocks in order; images carry their address (`mediaUrl`).
    pub blocks: Vec<PageBlock>,
    /// When it was first saved (RFC 3339).
    pub created_at: String,
    /// Who first saved it; `null` for content that existed before step 21.
    pub created_by: Option<Uuid>,
    /// When it was last saved, submitted, returned or published (RFC 3339): what
    /// `baseUpdatedAt` takes.
    pub updated_at: String,
    /// Who saved it last.
    pub updated_by: Option<Uuid>,
    /// When it was sent for review (RFC 3339).
    pub submitted_at: Option<String>,
    /// Who sent it for review.
    pub submitted_by: Option<Uuid>,
    /// What the administrator who returned it wrote.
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
pub struct ContentRevisionInfo {
    /// Id.
    pub id: Uuid,
    /// Number.
    pub number: i32,
    /// `published` or `superseded`.
    pub state: RevisionState,
    /// When it was published (RFC 3339).
    pub published_at: String,
    /// The administrator who published it; `null` for content that existed before step 21.
    pub published_by: Option<Uuid>,
}

/// A lesson or docs page in one language, for the editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ContentDetail {
    /// The working copy (a draft, or a draft sent for review), if there is one.
    pub working: Option<Revision>,
    /// What readers get, if anything is published.
    pub published: Option<Revision>,
    /// Published and superseded revisions, newest first.
    pub revisions: Vec<ContentRevisionInfo>,
}

/// A lesson or docs page in one language, in lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LocaleSummary {
    /// `published` when readers get this language; else the working copy's state, or `missing`.
    pub state: LocaleState,
    /// True when there is a working copy (also next to a published revision).
    pub has_working_copy: bool,
    /// The working copy waits for review.
    pub submitted: bool,
    /// Number of the published revision.
    pub published_number: Option<i32>,
    /// Title in this language: the working copy's, else the published one.
    pub title: Option<String>,
    /// Last change of the working copy, else of the published revision (RFC 3339).
    pub updated_at: Option<String>,
}

impl LocaleSummary {
    /// Nothing written in the language.
    pub const MISSING: Self = Self {
        state: LocaleState::Missing,
        has_working_copy: false,
        submitted: false,
        published_number: None,
        title: None,
        updated_at: None,
    };
}

/// A lesson or docs page in every language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ContentLocales {
    /// Uzbek.
    pub uz: LocaleSummary,
    /// Russian.
    pub ru: LocaleSummary,
    /// English.
    pub en: LocaleSummary,
}

impl ContentLocales {
    /// Nothing written in any language.
    pub const MISSING: Self = Self {
        uz: LocaleSummary::MISSING,
        ru: LocaleSummary::MISSING,
        en: LocaleSummary::MISSING,
    };

    /// The summary of one language.
    pub fn of(&mut self, locale: Locale) -> &mut LocaleSummary {
        match locale {
            Locale::Uz => &mut self.uz,
            Locale::Ru => &mut self.ru,
            Locale::En => &mut self.en,
        }
    }
}

/// A source a lesson's statements were checked against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// What the source is called (1 to 200 characters).
    pub title: String,
    /// Its `https://` address.
    pub url: String,
}

/// A tool and the version a lesson was checked with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolVersion {
    /// The tool, such as `kubectl` (1 to 60 characters).
    pub tool: String,
    /// The version, such as `1.36.8` (1 to 40 characters).
    pub version: String,
}

/// The metadata of a lesson that is the same in every language.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LessonMeta {
    /// Level 1 to 3; `null`: the course's level.
    pub level: Option<u8>,
    /// Lessons of the same course to take first.
    pub prerequisite_lessons: Vec<Uuid>,
    /// Sources (at most 30).
    pub sources: Vec<Source>,
    /// Ids of the lab templates that practise the lesson (at most 20).
    pub related_labs: Vec<String>,
    /// The day the lesson's statements were last checked (`YYYY-MM-DD`).
    pub last_checked: Option<String>,
    /// The tools and versions it was checked with (at most 20).
    pub tool_versions: Vec<ToolVersion>,
    /// Length in seconds. A text lesson without one counts 200 words a minute.
    pub duration_seconds: Option<i32>,
}

/// Fields of a lesson's shared metadata to change; absent fields stay as they are.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LessonMetaPatch {
    /// Level 1 to 3; `null`: the course's.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<u8>)]
    pub level: Option<Option<u8>>,
    /// Lessons of the same course to take first (at most 20).
    pub prerequisite_lessons: Option<Vec<Uuid>>,
    /// Sources (at most 30), `https://` only.
    pub sources: Option<Vec<Source>>,
    /// Lab template ids (at most 20).
    pub related_labs: Option<Vec<String>>,
    /// `YYYY-MM-DD`; `null` removes it.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<String>)]
    pub last_checked: Option<Option<String>>,
    /// Tools and versions (at most 20).
    pub tool_versions: Option<Vec<ToolVersion>>,
    /// Length in seconds (0 to 86400); `null` removes it.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<i32>)]
    pub duration_seconds: Option<Option<i32>>,
}

impl LessonMetaPatch {
    /// Names of the fields to change, for the audit log.
    pub fn changed(&self) -> Vec<&'static str> {
        let fields = [
            ("level", self.level.is_some()),
            ("prerequisiteLessons", self.prerequisite_lessons.is_some()),
            ("sources", self.sources.is_some()),
            ("relatedLabs", self.related_labs.is_some()),
            ("lastChecked", self.last_checked.is_some()),
            ("toolVersions", self.tool_versions.is_some()),
            ("durationSeconds", self.duration_seconds.is_some()),
        ];
        fields
            .into_iter()
            .filter_map(|(name, set)| set.then_some(name))
            .collect()
    }
}

/// A lesson for the content editor: where it is, its shared metadata, its state per language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LessonContentSummary {
    /// Lesson id.
    pub id: Uuid,
    /// Its course.
    pub course_id: Uuid,
    /// The course's slug.
    pub course_slug: String,
    /// Its module.
    pub module_id: Uuid,
    /// Slug.
    pub slug: String,
    /// Kind.
    pub kind: LessonKind,
    /// Shared metadata.
    #[serde(flatten)]
    pub meta: LessonMeta,
    /// Its state in each language.
    pub locales: ContentLocales,
}

/// A working copy that waits for review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ContentReviewItem {
    /// `lesson` or `doc`.
    pub kind: OwnerKind,
    /// Id of the lesson or docs page.
    pub id: Uuid,
    /// Language.
    pub locale: Locale,
    /// The revision.
    pub revision: Uuid,
    /// Title of the working copy.
    pub title: String,
    /// The lesson's course.
    pub course_id: Option<Uuid>,
    /// The course's title (Uzbek).
    pub course_title: Option<String>,
    /// True when nothing of it is published in this language yet.
    pub first: bool,
    /// Who sent it.
    pub submitted_by: Option<Uuid>,
    /// When (RFC 3339).
    pub submitted_at: String,
}

/// A course a teacher writes lessons for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeacherCourse {
    /// Course id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Code.
    pub code: String,
    /// Title (Uzbek).
    pub title: String,
    /// Its modules in order.
    pub modules: Vec<TeacherModule>,
}

/// A module of a course a teacher writes lessons for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeacherModule {
    /// Module id.
    pub id: Uuid,
    /// Title (Uzbek).
    pub title: String,
    /// Its lessons in order, the unpublished ones included.
    pub lessons: Vec<TeacherLesson>,
}

/// A lesson in the teacher's list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeacherLesson {
    /// Lesson id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Kind.
    pub kind: LessonKind,
    /// Its state in each language.
    pub locales: ContentLocales,
}

/// A working copy the teacher wrote or changed last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeacherDraft {
    /// Lesson id.
    pub lesson_id: Uuid,
    /// Its course.
    pub course_id: Uuid,
    /// Language.
    pub locale: Locale,
    /// Title.
    pub title: String,
    /// `draft` or `submitted`.
    pub state: RevisionState,
    /// What the administrator who returned it wrote.
    pub review_note: Option<String>,
    /// Last change (RFC 3339).
    pub updated_at: String,
}

/// What a teacher works on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TeacherContent {
    /// The courses the teacher is assigned to.
    pub courses: Vec<TeacherCourse>,
    /// The teacher's working copies, the last changed first.
    pub drafts: Vec<TeacherDraft>,
}

/// A lesson a teacher adds at the end of a module.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewTeacherLesson {
    /// The module, of the course in the path.
    pub module_id: Uuid,
    /// `text` or `visual`.
    pub kind: String,
    /// For `visual`: the visual lesson it shows, one the teacher created or a published one.
    #[serde(default)]
    pub visual_id: Option<Uuid>,
    /// Title of the Uzbek draft (1 to 200 characters).
    pub title: String,
    /// Slug, unique within the course; made from the title when absent.
    #[serde(default)]
    pub slug: Option<String>,
}

platform::string_enum! {
    /// Kind of a node of the docs tree.
    pub enum DocNodeKind {
        /// Holds sections and pages.
        Section = "section",
        /// A page: its texts are revisions.
        Page = "page",
    }
}

/// The name of a section in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SectionName {
    /// Title (1 to 200 characters).
    pub title: String,
    /// Slug: lowercase Latin words joined by hyphens (at most 120 characters).
    pub slug: String,
}

/// The names of a section; a language without one uses the Uzbek name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SectionNames {
    /// Uzbek.
    pub uz: Option<SectionName>,
    /// Russian.
    pub ru: Option<SectionName>,
    /// English.
    pub en: Option<SectionName>,
}

/// A node of the docs tree, for the editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminDocNode {
    /// Id.
    pub id: Uuid,
    /// Section or page.
    pub kind: DocNodeKind,
    /// Place among its siblings, from 0.
    pub position: i32,
    /// What the page's comments hang on.
    pub comment_key: String,
    /// Sections: the names.
    pub names: Option<SectionNames>,
    /// Pages: the state in each language.
    pub locales: Option<ContentLocales>,
    /// Pages: the current Uzbek address, once published.
    pub path: Option<String>,
    /// What is in a section, in order.
    #[schema(no_recursion)]
    pub children: Vec<AdminDocNode>,
}

/// A node to add at the end of a section (or of the top level).
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewDocNode {
    /// The section it goes into; absent: the top level.
    #[serde(default)]
    pub parent_id: Option<Uuid>,
    /// Section or page.
    pub kind: DocNodeKind,
}

/// Where to move a node; absent fields stay as they are.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DocNodePatch {
    /// The section it goes into; `null`: the top level.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<Uuid>)]
    pub parent_id: Option<Option<Uuid>>,
    /// Its place among its siblings, from 0; larger than the last: the end.
    pub position: Option<i32>,
}

/// Editing of lessons and docs (admin module). Changes run on the caller's transaction, like
/// [`PageEditor`](super::pages::PageEditor), so that they commit with their audit entry.
#[async_trait::async_trait]
pub trait ContentEditor: Send + Sync + 'static {
    /// A lesson with its shared metadata and its state in each language; 404 when there is none.
    async fn lesson(&self, id: Uuid) -> ApiResult<LessonContentSummary>;
    /// Changes a lesson's shared metadata. A teacher (`admin` false) changes it only while the
    /// lesson has no published revision (409 `lesson-published`).
    async fn update_lesson_meta(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: &LessonMetaPatch,
        admin: bool,
    ) -> ApiResult<()>;
    /// The text in one language: working copy, published revision, history. 404 for an unknown
    /// owner; a docs section has no text (422).
    async fn detail(&self, owner: Owner, locale: Locale) -> ApiResult<ContentDetail>;
    /// One revision (a working copy too); 404 when it is not one of the owner in the language.
    async fn revision(&self, owner: Owner, locale: Locale, id: Uuid) -> ApiResult<Revision>;
    /// Checks `draft` and saves it as the working copy. 409 `stale-draft` when the copy is
    /// not the one `baseUpdatedAt` names (none, when it is absent); 409 `submitted` when a teacher writes to a copy that waits for
    /// review (an administrator's save leaves it submitted).
    async fn save_draft(
        &self,
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        draft: &ContentDraft,
        by: Actor,
    ) -> ApiResult<Revision>;
    /// Deletes the working copy and returns its id; 409 `no-draft` when there is none.
    async fn discard_draft(
        &self,
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        by: Actor,
    ) -> ApiResult<Uuid>;
    /// Sends the draft for review, after checking what its blocks point at.
    async fn submit(
        &self,
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        by: Actor,
    ) -> ApiResult<Revision>;
    /// Returns a submitted copy to its author with a note; 409 `not-submitted` otherwise.
    async fn return_draft(
        &self,
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        note: &str,
        by: Uuid,
    ) -> ApiResult<Revision>;
    /// Publishes the working copy (a draft or a submitted one) under the next number.
    async fn publish(
        &self,
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        by: Uuid,
    ) -> ApiResult<Revision>;
    /// Copies a published or superseded revision into the working copy; returns it with the
    /// number it came from. A teacher restores only what they wrote.
    async fn restore(
        &self,
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        id: Uuid,
        by: Actor,
    ) -> ApiResult<(Revision, i32)>;
    /// The working copy, else the published revision, as Markdown with front matter.
    async fn export(&self, owner: Owner, locale: Locale) -> ApiResult<String>;
    /// Reads Markdown with front matter and saves it as the working copy (never published).
    async fn import(
        &self,
        conn: &mut PgConnection,
        owner: Owner,
        locale: Locale,
        source: &str,
        by: Actor,
    ) -> ApiResult<Revision>;
    /// The working copies that wait for review, the oldest first.
    async fn review_queue(&self) -> anyhow::Result<Vec<ContentReviewItem>>;

    /// The teachers of a course; 404 for an unknown course.
    async fn course_teachers(&self, course: Uuid) -> ApiResult<Vec<Uuid>>;
    /// Replaces the teachers of a course.
    async fn set_course_teachers(
        &self,
        conn: &mut PgConnection,
        course: Uuid,
        users: &[Uuid],
        by: Uuid,
    ) -> ApiResult<()>;
    /// The course of a lesson when `user` is one of its teachers.
    async fn taught_course_of_lesson(
        &self,
        user: Uuid,
        lesson: Uuid,
    ) -> anyhow::Result<Option<Uuid>>;
    /// The courses a teacher writes for and the teacher's working copies.
    async fn teacher_content(&self, user: Uuid) -> anyhow::Result<TeacherContent>;
    /// Adds a text lesson at the end of a module of `course` with an Uzbek draft; learners do
    /// not see it until an administrator publishes that draft. Returns the lesson's id.
    async fn create_lesson(
        &self,
        conn: &mut PgConnection,
        course: Uuid,
        new: &NewTeacherLesson,
        by: Uuid,
    ) -> ApiResult<Uuid>;

    /// The whole docs tree with every page's state in each language.
    async fn docs_tree(&self) -> anyhow::Result<Vec<AdminDocNode>>;
    /// Adds a section or page at the end of `parentId` and returns its id.
    async fn create_doc_node(&self, conn: &mut PgConnection, new: &NewDocNode) -> ApiResult<Uuid>;
    /// Moves a node; the addresses of the published pages under it follow, the old ones stay
    /// as redirects.
    async fn move_doc_node(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: &DocNodePatch,
    ) -> ApiResult<()>;
    /// Names a section in one language.
    async fn name_doc_section(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        locale: Locale,
        name: &SectionName,
    ) -> ApiResult<()>;
    /// Deletes a node with no children and no published revision.
    async fn delete_doc_node(&self, conn: &mut PgConnection, id: Uuid) -> ApiResult<()>;
}

/// Who teaches which course, for other modules.
#[async_trait::async_trait]
pub trait CourseTeachers: Send + Sync + 'static {
    /// Whether `user` is a teacher of `course`.
    async fn teaches(&self, user: Uuid, course: Uuid) -> anyhow::Result<bool>;
    /// The courses `user` is a teacher of.
    async fn courses_of(&self, user: Uuid) -> anyhow::Result<Vec<Uuid>>;
}

/// A lab a lesson names as practice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct RelatedLab {
    /// Lab template id.
    pub id: String,
    /// The lab's title.
    pub title: String,
}

/// A lesson to take first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prerequisite {
    /// Lesson id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Title, in the language of the lesson that names it when published there, else Uzbek.
    pub title: String,
}

/// What a lesson page shows besides the outline (step 21), for a reader of one language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LessonReading {
    /// Language of the texts.
    pub locale: Locale,
    /// True when it is not the language asked for.
    pub locale_fallback: bool,
    /// Summary.
    pub summary: String,
    /// Blocks, with what the browser cannot know (`mediaUrl`, titles, `embedUrl`).
    pub blocks: Vec<PageBlock>,
    /// Goals.
    pub goals: Vec<String>,
    /// Prerequisites in words.
    pub prerequisites_text: Vec<String>,
    /// Level 1 to 3: the lesson's, else its course's.
    pub level: u8,
    /// Sources.
    pub sources: Vec<Source>,
    /// Labs that practise it (the ones that exist).
    pub related_labs: Vec<RelatedLab>,
    /// When it was last checked (`YYYY-MM-DD`).
    pub last_checked: Option<String>,
    /// Tools and versions.
    pub tool_versions: Vec<ToolVersion>,
    /// Lessons to take first (the ones learners can see).
    pub prerequisites: Vec<Prerequisite>,
}

/// What the learning module reads for a lesson page and the time left in a course.
#[async_trait::async_trait]
pub trait LessonReader: Send + Sync + 'static {
    /// The published text of a lesson for a reader of `locale`; `None` when learners cannot see
    /// the lesson.
    async fn reading(&self, lesson: Uuid, locale: Locale) -> anyhow::Result<Option<LessonReading>>;
    /// Seconds each visible lesson of a course takes: its duration, or for a text lesson without
    /// one, its Uzbek words at 200 a minute. Lessons with neither are absent.
    async fn lesson_seconds(&self, course: Uuid) -> anyhow::Result<HashMap<Uuid, i32>>;
}

/// What this module asks other modules about the things a block points at.
#[async_trait::async_trait]
pub trait ContentRefs: Send + Sync + 'static {
    /// The titles of the lab templates among `ids` that exist.
    async fn lab_titles(
        &self,
        ids: &[String],
        locale: Locale,
    ) -> anyhow::Result<HashMap<String, String>>;
    /// The player addresses of the live lessons among `ids` that have a recording.
    async fn recordings(&self, ids: &[Uuid]) -> anyhow::Result<HashMap<Uuid, String>>;
}

/// No other module is wired: no lab and no recording exists.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoRefs;

#[async_trait::async_trait]
impl ContentRefs for NoRefs {
    async fn lab_titles(
        &self,
        _ids: &[String],
        _locale: Locale,
    ) -> anyhow::Result<HashMap<String, String>> {
        Ok(HashMap::new())
    }

    async fn recordings(&self, _ids: &[Uuid]) -> anyhow::Result<HashMap<Uuid, String>> {
        Ok(HashMap::new())
    }
}

/// A visual lesson a `visual` block shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualRef {
    /// Its slug.
    pub slug: String,
    /// Its title in the asked language, else Uzbek.
    pub title: String,
}

/// The visual lessons a `visual` block may name (step 21). The visual-lesson code implements
/// it; until it is wired ([`Content::with_visuals`](crate::Content::with_visuals)) the default
/// answers that no visual lesson exists, so a text with a `visual` block is saved as a draft and
/// refused when it is sent for review or published.
#[async_trait::async_trait]
pub trait VisualLookup: Send + Sync + 'static {
    /// The visual lessons among `ids` that exist (for a check) or are published (for readers),
    /// with their titles for a reader of `locale`.
    async fn visuals(
        &self,
        _ids: &[Uuid],
        _locale: Locale,
        _published_only: bool,
    ) -> anyhow::Result<HashMap<Uuid, VisualRef>> {
        Ok(HashMap::new())
    }
}

/// No visual lesson exists.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnknownVisuals;

impl VisualLookup for UnknownVisuals {}
