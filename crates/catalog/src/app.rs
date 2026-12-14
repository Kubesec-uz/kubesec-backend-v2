//! What other modules may use: read models and the [`CatalogQueries`] trait.

use platform::vocab::Plan;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::{ContentStatus, Cover, DocBlock, LabBody, LessonKind};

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
}

/// A module in a course outline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModuleOutline {
    /// Module id.
    pub id: Uuid,
    /// Title.
    pub title: String,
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
    /// Number of lessons.
    pub lessons: i64,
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
}

impl LabContent {
    /// Builds the content from a stored lab body.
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
        }
    }
}

/// Body of a lesson (text blocks of a text lesson).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LessonBody {
    /// Blocks of a text lesson; empty for other kinds.
    pub blocks: Vec<DocBlock>,
}

/// Catalog reads for other modules.
#[async_trait::async_trait]
pub trait CatalogQueries: Send + Sync + 'static {
    /// A course by slug, any status.
    async fn course_by_slug(&self, slug: &str) -> anyhow::Result<Option<CourseOutline>>;
    /// A course by id, any status.
    async fn course_by_id(&self, id: Uuid) -> anyhow::Result<Option<CourseOutline>>;
    /// Summaries of the given courses (unknown ids are skipped).
    async fn course_summaries(&self, ids: &[Uuid]) -> anyhow::Result<Vec<CourseSummary>>;
    /// Published courses in catalog order, at most `limit`.
    async fn published_courses(&self, limit: i64) -> anyhow::Result<Vec<CourseSummary>>;
    /// The lab of a course by lesson slug (lab lessons only).
    async fn lab(&self, course_slug: &str, lab_slug: &str) -> anyhow::Result<Option<LabContent>>;
    /// The text blocks of a lesson.
    async fn lesson_body(&self, lesson_id: Uuid) -> anyhow::Result<LessonBody>;
    /// The course a lesson belongs to.
    async fn course_of_lesson(&self, lesson_id: Uuid) -> anyhow::Result<Option<Uuid>>;
    /// Whether an article with this slug is visible to readers (comment targets).
    async fn article_visible(&self, slug: &str) -> anyhow::Result<bool>;
    /// Whether a docs page is published (comment targets).
    async fn doc_visible(&self, group: &str, slug: &str) -> anyhow::Result<bool>;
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
    pub tag: crate::domain::ArticleTag,
    /// Author's name as printed.
    pub author_name: String,
    /// Status.
    pub status: crate::domain::ArticleStatus,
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
    /// Every article, newest first.
    async fn admin_articles(&self) -> anyhow::Result<Vec<AdminArticleRow>>;
}
