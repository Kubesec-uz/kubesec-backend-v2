//! What other modules may use: read models and the [`CatalogQueries`] trait.

pub mod content;
pub mod pages;
pub mod visual;

use platform::error::ApiResult;
use platform::i18n::Locale;
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::{
    ArticleBlock, ArticleStatus, ArticleTag, ContentStatus, CourseTag, Cover, DocBlock, LabBody,
    LessonContent, LessonKind, TextLocale, TranslatableKind,
};

/// A lesson in a course outline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LessonOutline {
    /// Lesson id.
    pub id: Uuid,
    /// Slug, unique within the course.
    pub slug: String,
    /// Kind.
    pub kind: LessonKind,
    /// Title.
    pub title: String,
    /// Short name for "next: …" links (e.g. "Lab 03"); `null` means use the title.
    pub short: Option<String>,
    /// Video length in seconds (video lessons).
    pub duration_seconds: Option<i32>,
    /// Number of questions (quiz lessons).
    pub question_count: Option<i32>,
    /// Language of `title` and `short` (D-211).
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
}

/// A module in a course outline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModuleOutline {
    /// Module id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Language of `title` (D-211); each lesson has its own.
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
    /// Lessons in order.
    pub lessons: Vec<LessonOutline>,
}

/// A course with its modules and lessons, for other modules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CourseOutline {
    /// Course id.
    pub id: Uuid,
    /// URL slug.
    pub slug: String,
    /// Course code (`POD-210`).
    pub code: String,
    /// Title.
    pub title: String,
    /// Level 1–3.
    pub level: u8,
    /// Plan needed to open the course.
    pub plan: Plan,
    /// Cover token.
    pub cover: Cover,
    /// Editorial status.
    pub status: ContentStatus,
    /// Whether finishing the course earns a certificate.
    pub has_certificate: bool,
    /// Language of the course's own texts (D-211); modules and lessons have their own.
    pub text: TextLocale,
    /// Modules in order.
    pub modules: Vec<ModuleOutline>,
}

impl CourseOutline {
    /// Lessons in course order with their module.
    pub fn lessons(&self) -> impl Iterator<Item = (&ModuleOutline, &LessonOutline)> {
        self.modules
            .iter()
            .flat_map(|module| module.lessons.iter().map(move |lesson| (module, lesson)))
    }

    /// Number of lessons.
    pub fn lesson_count(&self) -> usize {
        self.modules.iter().map(|m| m.lessons.len()).sum()
    }

    /// True when learners can see the course.
    pub fn is_published(&self) -> bool {
        self.status == ContentStatus::Published
    }
}

/// Course facts for lists in other modules (dashboards, certificates, admin).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CourseSummary {
    /// Course id.
    pub id: Uuid,
    /// URL slug.
    pub slug: String,
    /// Course code.
    pub code: String,
    /// Title.
    pub title: String,
    /// Level 1–3.
    pub level: u8,
    /// Plan needed.
    pub plan: Plan,
    /// Editorial status.
    pub status: ContentStatus,
    /// First author.
    pub author: Option<String>,
    /// Number of lessons.
    pub lessons: i64,
    /// Language of the title (D-211).
    pub text: TextLocale,
}

/// A lab lesson of a published course and the lab template it runs: the lab catalogue's "take the
/// track as a course" link (labs, D-191).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CourseLab {
    /// Course slug.
    pub course_slug: String,
    /// Course title.
    pub course_title: String,
    /// Language of the course title (D-211).
    pub text: TextLocale,
    /// The lesson's lab template id.
    pub template: String,
}

/// Content of a lab lesson.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabContent {
    /// Lesson slug of the lab.
    pub slug: String,
    /// Lesson id.
    pub lesson_id: Uuid,
    /// Course slug.
    pub course_slug: String,
    /// Course code for the breadcrumb.
    pub course_code: String,
    /// Breadcrumb name.
    pub name: String,
    /// Task title.
    pub title: String,
    /// Task description.
    pub description: String,
    /// Steps.
    pub steps: Vec<crate::domain::LabStep>,
    /// Hint.
    pub hint: String,
    /// Files opened in the editor.
    pub files: Vec<crate::domain::LabFile>,
    /// Lab template the lab-orchestrator starts (`null` until set).
    pub template: Option<String>,
    /// Language of the lesson's texts (D-211).
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
}

impl LabContent {
    /// Builds the content from a lab body in the lesson outline's language.
    pub fn from_body(
        course: &CourseOutline,
        lesson: &LessonOutline,
        template: Option<String>,
        body: LabBody,
    ) -> Self {
        Self {
            slug: lesson.slug.clone(),
            lesson_id: lesson.id,
            course_slug: course.slug.clone(),
            course_code: course.code.clone(),
            name: body.name,
            title: lesson.title.clone(),
            description: body.description,
            steps: body.steps,
            hint: body.hint,
            files: body.files,
            template,
            locale: lesson.locale,
            locale_fallback: lesson.locale_fallback,
        }
    }
}

/// Body of a lesson (text blocks of a text lesson).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LessonBody {
    /// Blocks of a text lesson; empty for other kinds.
    pub blocks: Vec<DocBlock>,
    /// Language of the blocks (D-211).
    pub text: TextLocale,
}

/// Catalog reads for other modules.
///
/// The `…_in` reads give each entity's texts in the reader's language when it has a reviewed
/// translation into it, else in Uzbek, and say which (D-211). The others give the Uzbek source
/// texts, as authors and administrators see them.
#[async_trait::async_trait]
pub trait CatalogQueries: Send + Sync + 'static {
    /// A course by slug, any status, for a reader of `locale`.
    async fn course_by_slug_in(
        &self,
        slug: &str,
        locale: Locale,
    ) -> anyhow::Result<Option<CourseOutline>>;
    /// A course by id, any status, for a reader of `locale`.
    async fn course_by_id_in(
        &self,
        id: Uuid,
        locale: Locale,
    ) -> anyhow::Result<Option<CourseOutline>>;
    /// Summaries of the given courses (unknown ids are skipped), for a reader of `locale`.
    async fn course_summaries_in(
        &self,
        ids: &[Uuid],
        locale: Locale,
    ) -> anyhow::Result<Vec<CourseSummary>>;
    /// Published courses in catalog order, at most `limit`, for a reader of `locale`.
    async fn published_courses_in(
        &self,
        limit: i64,
        locale: Locale,
    ) -> anyhow::Result<Vec<CourseSummary>>;
    /// The lab of a course by lesson slug (lab lessons only), for a reader of `locale`.
    async fn lab_in(
        &self,
        course_slug: &str,
        lab_slug: &str,
        locale: Locale,
    ) -> anyhow::Result<Option<LabContent>>;
    /// The lab lessons of published courses that run a lab template, courses in catalog order,
    /// with the course titles for a reader of `locale`.
    async fn published_course_labs_in(&self, locale: Locale) -> anyhow::Result<Vec<CourseLab>>;
    /// The text blocks of a lesson, for a reader of `locale`.
    async fn lesson_body_in(&self, lesson_id: Uuid, locale: Locale) -> anyhow::Result<LessonBody>;
    /// The visual lesson a lesson of kind `visual` shows; `None` for other lessons and while
    /// none is chosen (step 21).
    async fn lesson_visual(&self, _lesson_id: Uuid) -> anyhow::Result<Option<visual::VisualRef>> {
        Ok(None)
    }
    /// The published visual lesson a lesson shows, for a reader of `locale` who may open the
    /// lesson; `None` when it shows none, or nothing of it is published (step 21).
    async fn lesson_visual_in(
        &self,
        _lesson_id: Uuid,
        _locale: Locale,
    ) -> anyhow::Result<Option<visual::PublicVisualLesson>> {
        Ok(None)
    }
    /// The published visual lesson `slug` that a lesson is, or shows in a `visual` block of a
    /// published text, for a reader of `locale` who may open the lesson (step 21).
    async fn lesson_visual_named(
        &self,
        _lesson_id: Uuid,
        _slug: &str,
        _locale: Locale,
    ) -> anyhow::Result<Option<visual::PublicVisualLesson>> {
        Ok(None)
    }

    /// A course by slug, any status (Uzbek source texts).
    async fn course_by_slug(&self, slug: &str) -> anyhow::Result<Option<CourseOutline>> {
        self.course_by_slug_in(slug, Locale::Uz).await
    }
    /// A course by id, any status (Uzbek source texts).
    async fn course_by_id(&self, id: Uuid) -> anyhow::Result<Option<CourseOutline>> {
        self.course_by_id_in(id, Locale::Uz).await
    }
    /// Summaries of the given courses (unknown ids are skipped; Uzbek source texts).
    async fn course_summaries(&self, ids: &[Uuid]) -> anyhow::Result<Vec<CourseSummary>> {
        self.course_summaries_in(ids, Locale::Uz).await
    }
    /// Published courses in catalog order, at most `limit` (Uzbek source texts).
    async fn published_courses(&self, limit: i64) -> anyhow::Result<Vec<CourseSummary>> {
        self.published_courses_in(limit, Locale::Uz).await
    }
    /// The lab of a course by lesson slug (lab lessons only; Uzbek source texts).
    async fn lab(&self, course_slug: &str, lab_slug: &str) -> anyhow::Result<Option<LabContent>> {
        self.lab_in(course_slug, lab_slug, Locale::Uz).await
    }
    /// The lab lessons of published courses that run a lab template, courses in catalog order
    /// (Uzbek source texts).
    async fn published_course_labs(&self) -> anyhow::Result<Vec<CourseLab>> {
        self.published_course_labs_in(Locale::Uz).await
    }
    /// The text blocks of a lesson (Uzbek source texts).
    async fn lesson_body(&self, lesson_id: Uuid) -> anyhow::Result<LessonBody> {
        self.lesson_body_in(lesson_id, Locale::Uz).await
    }
    /// The course a lesson belongs to.
    async fn course_of_lesson(&self, lesson_id: Uuid) -> anyhow::Result<Option<Uuid>>;
    /// Whether an article with this slug is visible to readers (comment targets).
    async fn article_visible(&self, slug: &str) -> anyhow::Result<bool>;
    /// Whether the docs page with this comment key is published (comment targets): `group/slug`
    /// for a page that existed before step 21, else the page's id.
    async fn doc_key_visible(&self, key: &str) -> anyhow::Result<bool>;
    /// Whether the docs page of step 19's address is published (comment targets).
    async fn doc_visible(&self, group: &str, slug: &str) -> anyhow::Result<bool> {
        self.doc_key_visible(&format!("{group}/{slug}")).await
    }
    /// A course by id with every lesson, also the ones learners do not see yet because their
    /// Uzbek text is not published (Uzbek texts; an unpublished lesson under its draft's title).
    /// The reads above leave those lessons out.
    async fn course_for_editing(&self, id: Uuid) -> anyhow::Result<Option<CourseOutline>> {
        self.course_by_id(id).await
    }
    /// Whether learners see a lesson: its course and its Uzbek text are published (comment
    /// targets).
    async fn lesson_visible(&self, lesson_id: Uuid) -> anyhow::Result<bool>;
}

/// A course as the admin sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminCourseRow {
    /// Id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Code, e.g. `POD-210`.
    pub code: String,
    /// Title.
    pub title: String,
    /// Level 1–3.
    pub level: u8,
    /// Plan needed to open it.
    pub plan: Plan,
    /// Status.
    pub status: ContentStatus,
    /// "About" text.
    pub description: String,
    /// Last change.
    pub updated_at: time::OffsetDateTime,
}

/// An article as the admin sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminArticleRow {
    /// Id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Tag.
    pub tag: ArticleTag,
    /// Author's name as printed.
    pub author_name: String,
    /// Status.
    pub status: ArticleStatus,
    /// Publication time.
    pub published_at: Option<time::OffsetDateTime>,
}

/// Catalog administration reads (admin module). Every status is included.
#[async_trait::async_trait]
pub trait CatalogAdmin: Send + Sync + 'static {
    /// Courses, newest first, older than `before`, with `status` if given.
    async fn admin_courses(
        &self,
        status: Option<ContentStatus>,
        before: Option<Uuid>,
        fetch: i64,
    ) -> anyhow::Result<Vec<AdminCourseRow>>;
    /// One course.
    async fn admin_course(&self, id: Uuid) -> anyhow::Result<Option<AdminCourseRow>>;
    /// The texts and lists of a course page.
    async fn admin_course_texts(&self, id: Uuid) -> anyhow::Result<Option<CourseTexts>>;
    /// One lesson with its content.
    async fn admin_lesson(&self, id: Uuid) -> anyhow::Result<Option<AdminLessonRow>>;
    /// Every article, newest first. A scheduled article whose time has come is `published`.
    async fn admin_articles(&self) -> anyhow::Result<Vec<AdminArticleRow>>;
    /// One article with its content.
    async fn admin_article(&self, id: Uuid) -> anyhow::Result<Option<AdminArticleDetailRow>>;
    /// The translation counters of courses, modules and lessons, every status (D-214).
    async fn translation_counts(&self) -> anyhow::Result<Vec<TranslationKindCounts>>;
}

/// How many entities of a kind are `missing`, `draft` and `reviewed` in one language.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TranslationCounts {
    /// Without a translation.
    pub missing: i64,
    /// Translated, not reviewed (or, for lab templates, reviewed for an older version).
    pub draft: i64,
    /// Reviewed: learners asking for the language get it.
    pub reviewed: i64,
}

impl TranslationCounts {
    /// The counts of `total` entities of which `draft` and `reviewed` have a translation.
    pub fn of(total: i64, draft: i64, reviewed: i64) -> Self {
        Self {
            missing: (total - draft - reviewed).max(0),
            draft,
            reviewed,
        }
    }
}

/// The counts per language (Uzbek is the source and always complete).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TranslationLocales {
    /// Russian.
    pub ru: TranslationCounts,
    /// English.
    pub en: TranslationCounts,
}

/// The translation counters of one kind of content (D-214).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TranslationKindCounts {
    /// Kind of content.
    pub kind: TranslatableKind,
    /// How many exist (every status).
    pub total: i64,
    /// Per language.
    pub locales: TranslationLocales,
}

/// An article with its content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminArticleDetailRow {
    /// The article, as in the list.
    pub article: AdminArticleRow,
    /// Short text on cards.
    pub excerpt: String,
    /// Blocks in order.
    pub blocks: Vec<ArticleBlock>,
    /// Reading time.
    pub read_minutes: i32,
}

/// An article to create; it starts as a draft.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArticleDraft {
    /// Title (1–200 characters).
    pub title: String,
    /// Topic.
    pub tag: ArticleTag,
    /// Author's name as printed (1–100 characters).
    pub author_name: String,
    /// URL slug; made from the title when absent.
    pub slug: Option<String>,
    /// Short text on cards (at most 500 characters).
    #[serde(default)]
    pub excerpt: String,
    /// Blocks in order.
    #[serde(default)]
    pub blocks: Vec<ArticleBlock>,
}

/// Fields of an article to change; absent fields stay as they are.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArticlePatch {
    /// Title (1–200 characters).
    pub title: Option<String>,
    /// Topic.
    pub tag: Option<ArticleTag>,
    /// Author's name as printed (1–100 characters).
    pub author_name: Option<String>,
    /// URL slug; fixed once readers could see the article.
    pub slug: Option<String>,
    /// Short text on cards (at most 500 characters).
    pub excerpt: Option<String>,
    /// Blocks in order; they replace the old ones.
    pub blocks: Option<Vec<ArticleBlock>>,
    /// Status. `published` and `scheduled` need at least one block.
    pub status: Option<ArticleStatus>,
    /// When a `scheduled` article appears (RFC 3339, in the future). Only with
    /// `"status": "scheduled"`.
    #[serde(default, with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub published_at: Option<time::OffsetDateTime>,
}

impl ArticlePatch {
    /// Names of the fields to change, for the audit log.
    pub fn changed(&self) -> Vec<&'static str> {
        let fields = [
            ("title", self.title.is_some()),
            ("tag", self.tag.is_some()),
            ("authorName", self.author_name.is_some()),
            ("slug", self.slug.is_some()),
            ("excerpt", self.excerpt.is_some()),
            ("blocks", self.blocks.is_some()),
            ("status", self.status.is_some()),
            ("publishedAt", self.published_at.is_some()),
        ];
        fields
            .into_iter()
            .filter_map(|(name, set)| set.then_some(name))
            .collect()
    }
}

/// Changes to articles (admin module), on the caller's transaction like [`CourseEditor`].
#[async_trait::async_trait]
pub trait ArticleEditor: Send + Sync + 'static {
    /// Creates a draft article and returns its id.
    async fn create_article(&self, conn: &mut PgConnection, new: &ArticleDraft) -> ApiResult<Uuid>;
    /// Changes an article.
    async fn update_article(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: &ArticlePatch,
    ) -> ApiResult<()>;
}

/// Author card of a course.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Author {
    /// Name.
    pub name: String,
    /// Role or position.
    pub role: String,
}

/// What the course page shows besides the outline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CourseTexts {
    /// Badge.
    pub tag: CourseTag,
    /// Cover token.
    pub cover: Cover,
    /// Short text on catalog cards.
    pub blurb: String,
    /// Lead of the course page.
    pub summary: String,
    /// Topics.
    pub topics: Vec<String>,
    /// What a learner can do afterwards.
    pub outcomes: Vec<String>,
    /// Authors.
    pub authors: Vec<Author>,
    /// Whether finishing the course earns a certificate.
    pub has_certificate: bool,
    /// Place among the featured courses; `None`: not featured.
    pub featured_rank: Option<i32>,
    /// First publication.
    pub published_at: Option<time::OffsetDateTime>,
}

/// A lesson as the course editor sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminLessonRow {
    /// Id.
    pub id: Uuid,
    /// Course.
    pub course_id: Uuid,
    /// Module.
    pub module_id: Uuid,
    /// Slug.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Short name for links.
    pub short_title: Option<String>,
    /// Content.
    pub content: LessonContent,
}

/// A course to create. It starts as a draft without modules.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CourseDraft {
    /// Title (1–200 characters).
    pub title: String,
    /// Unique code, e.g. `POD-210`.
    pub code: String,
    /// Level 1–3.
    pub level: u8,
    /// URL slug; made from the title when absent.
    pub slug: Option<String>,
    /// Plan needed to open it (default `free`).
    #[serde(default)]
    pub plan: Option<Plan>,
    /// Badge (default `practical`).
    #[serde(default)]
    pub tag: Option<CourseTag>,
    /// "About" text.
    #[serde(default)]
    pub description: String,
}

/// Fields of a course to change; absent fields stay as they are.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CoursePatch {
    /// Title (1–200 characters).
    pub title: Option<String>,
    /// Unique code, e.g. `POD-210`.
    pub code: Option<String>,
    /// URL slug; fixed once the course has been published.
    pub slug: Option<String>,
    /// Level 1–3.
    pub level: Option<u8>,
    /// Plan needed to open it.
    pub plan: Option<Plan>,
    /// Badge.
    pub tag: Option<CourseTag>,
    /// Cover token.
    pub cover: Option<Cover>,
    /// Short text on catalog cards (at most 300 characters).
    pub blurb: Option<String>,
    /// Lead of the course page (at most 1000 characters).
    pub summary: Option<String>,
    /// "About" text (at most 20 000 characters).
    pub description: Option<String>,
    /// Topics (at most 50).
    pub topics: Option<Vec<String>>,
    /// Outcomes (at most 50).
    pub outcomes: Option<Vec<String>>,
    /// Authors (at most 20).
    pub authors: Option<Vec<Author>>,
    /// Whether finishing the course earns a certificate.
    pub has_certificate: Option<bool>,
    /// Place among the featured courses; `null`: not featured.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<i32>)]
    pub featured_rank: Option<Option<i32>>,
    /// Status. `published` needs at least one lesson, and every lesson must have its content.
    pub status: Option<ContentStatus>,
}

impl CoursePatch {
    /// Names of the fields to change, for the audit log.
    pub fn changed(&self) -> Vec<&'static str> {
        let fields = [
            ("title", self.title.is_some()),
            ("code", self.code.is_some()),
            ("slug", self.slug.is_some()),
            ("level", self.level.is_some()),
            ("plan", self.plan.is_some()),
            ("tag", self.tag.is_some()),
            ("cover", self.cover.is_some()),
            ("blurb", self.blurb.is_some()),
            ("summary", self.summary.is_some()),
            ("description", self.description.is_some()),
            ("topics", self.topics.is_some()),
            ("outcomes", self.outcomes.is_some()),
            ("authors", self.authors.is_some()),
            ("hasCertificate", self.has_certificate.is_some()),
            ("featuredRank", self.featured_rank.is_some()),
            ("status", self.status.is_some()),
        ];
        fields
            .into_iter()
            .filter_map(|(name, set)| set.then_some(name))
            .collect()
    }
}

/// A lesson to create at the end of a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LessonDraft {
    /// Title.
    pub title: String,
    /// Slug, unique within the course; made from the title when absent.
    pub slug: Option<String>,
    /// Short name for links.
    pub short_title: Option<String>,
    /// Content.
    pub content: LessonContent,
}

/// Fields of a lesson to change; absent fields stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LessonPatch {
    /// Title.
    pub title: Option<String>,
    /// Slug.
    pub slug: Option<String>,
    /// Short name; `Some(None)` removes it.
    pub short_title: Option<Option<String>>,
    /// Content of the same kind.
    pub content: Option<LessonContent>,
}

/// A module with its lessons in the wanted order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModuleOrder {
    /// Module id.
    pub id: Uuid,
    /// Lesson ids in order.
    pub lessons: Vec<Uuid>,
}

/// Changes to courses (admin module). Every method validates its input, locks the course and runs
/// on the caller's transaction, so a change is committed together with its audit entry.
#[async_trait::async_trait]
pub trait CourseEditor: Send + Sync + 'static {
    /// Creates a draft course and returns its id.
    async fn create_course(&self, conn: &mut PgConnection, new: &CourseDraft) -> ApiResult<Uuid>;
    /// Changes a course.
    async fn update_course(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: &CoursePatch,
    ) -> ApiResult<()>;
    /// Adds an empty module at the end and returns its id.
    async fn add_module(
        &self,
        conn: &mut PgConnection,
        course: Uuid,
        title: &str,
    ) -> ApiResult<Uuid>;
    /// Renames a module.
    async fn rename_module(&self, conn: &mut PgConnection, id: Uuid, title: &str) -> ApiResult<()>;
    /// Deletes a module of an unpublished course and returns the ids of its lessons.
    async fn delete_module(&self, conn: &mut PgConnection, id: Uuid) -> ApiResult<Vec<Uuid>>;
    /// Adds a lesson at the end of a module and returns its id.
    async fn add_lesson(
        &self,
        conn: &mut PgConnection,
        module: Uuid,
        new: &LessonDraft,
    ) -> ApiResult<Uuid>;
    /// Changes a lesson. Its kind stays the same.
    async fn update_lesson(
        &self,
        conn: &mut PgConnection,
        id: Uuid,
        patch: &LessonPatch,
    ) -> ApiResult<()>;
    /// Deletes a lesson of an unpublished course.
    async fn delete_lesson(&self, conn: &mut PgConnection, id: Uuid) -> ApiResult<()>;
    /// Puts the modules and lessons of a course in this order. Lessons may change modules; the
    /// order must name every module and lesson once.
    async fn reorder(
        &self,
        conn: &mut PgConnection,
        course: Uuid,
        order: &[ModuleOrder],
    ) -> ApiResult<()>;
}
