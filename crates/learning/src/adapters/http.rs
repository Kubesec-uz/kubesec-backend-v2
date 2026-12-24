//! Learner endpoints: enrolment, the learn page, lessons, progress, dashboard, bookmarks,
//! recommendations, activity and lab content.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use platform::auth::AuthUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::i18n::{Locale, RequestLocale};
use platform::time_fmt::rfc3339;
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use time::macros::format_description;
use time::{Date, Duration, OffsetDateTime};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use catalog::app::content::{LessonReader, RelatedLab, Source, ToolVersion};
use catalog::app::visual::{PublicVisualLesson, VisualRef};
use catalog::app::{CatalogQueries, CourseOutline, LabContent, LessonOutline};
use catalog::blocks::{PageBlock, is_anchor, legacy_blocks};
use catalog::domain::{DocBlock, LessonKind};

use super::db::{EnrollmentRow, PgLearning, lesson_state};
use crate::app::{CertificateCounter, ConfirmedEmail, Entitlements};
use crate::domain::{
    ACTIVITY_MAX_DAYS, BadRange, MAX_SECONDS, Progress, ProgressReport, ProgressStatus,
    activity_level, check_range, percent,
};
use crate::texts;

/// State of the learning routes.
#[derive(Clone)]
pub struct LearningState {
    pub(crate) db: PgLearning,
    pub(crate) catalog: Arc<dyn CatalogQueries>,
    pub(crate) entitlements: Arc<dyn Entitlements>,
    pub(crate) certificates: Arc<dyn CertificateCounter>,
    pub(crate) email: Arc<dyn ConfirmedEmail>,
    pub(crate) reader: Option<Arc<dyn LessonReader>>,
}

impl std::fmt::Debug for LearningState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LearningState").finish_non_exhaustive()
    }
}

impl LearningState {
    /// State over storage and the ports this module needs.
    pub fn new(
        db: PgLearning,
        catalog: Arc<dyn CatalogQueries>,
        entitlements: Arc<dyn Entitlements>,
        certificates: Arc<dyn CertificateCounter>,
        email: Arc<dyn ConfirmedEmail>,
    ) -> Self {
        Self {
            db,
            catalog,
            entitlements,
            certificates,
            email,
            reader: None,
        }
    }

    /// Adds the published texts of lessons (step 21). Without it a lesson page has no `content`
    /// and the time left counts the lessons' own durations only.
    #[must_use]
    pub fn with_reader(mut self, reader: Arc<dyn LessonReader>) -> Self {
        self.reader = Some(reader);
        self
    }

    /// A published course, its texts for a reader of `locale` (D-211).
    async fn published_course(&self, slug: &str, locale: Locale) -> ApiResult<CourseOutline> {
        self.catalog
            .course_by_slug_in(slug, locale)
            .await?
            .filter(CourseOutline::is_published)
            .ok_or_else(|| ApiError::not_found(catalog::texts::course_not_found()))
    }

    async fn check_plan(&self, user: Uuid, course: &CourseOutline) -> ApiResult<()> {
        let plan = self.entitlements.plan(user).await?;
        if plan.includes(course.plan) {
            Ok(())
        } else {
            Err(ApiError::PaymentRequired(texts::course_plan_required(
                platform::texts::plan_name(course.plan),
            )))
        }
    }

    /// The caller may open the course's lessons: published, enrolled and on a plan that
    /// includes it.
    async fn open_course(
        &self,
        user: Uuid,
        slug: &str,
        locale: Locale,
    ) -> ApiResult<CourseOutline> {
        let course = self.published_course(slug, locale).await?;
        if self.db.enrollment(user, course.id).await?.is_none() {
            return Err(ApiError::not_found(texts::not_enrolled()));
        }
        self.check_plan(user, &course).await?;
        Ok(course)
    }
}

/// The learning routes (OpenAPI-annotated).
pub fn router() -> OpenApiRouter<LearningState> {
    OpenApiRouter::new()
        .routes(routes!(enroll))
        .routes(routes!(my_learning))
        .routes(routes!(learn_course))
        .routes(routes!(lesson_view))
        .routes(routes!(lesson_visual))
        .routes(routes!(lesson_embedded_visual))
        .routes(routes!(put_progress))
        .routes(routes!(add_bookmark, remove_bookmark))
        .routes(routes!(recommendations))
        .routes(routes!(activity))
        .routes(routes!(lab))
}

const PROBLEM: &str = "application/problem+json";

/// Body of `POST /enrollments`.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnrollRequest {
    /// Course slug.
    pub course_slug: String,
}

/// An enrolment.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Enrollment {
    /// Course slug.
    pub course_slug: String,
    /// When the learner enrolled (RFC 3339).
    pub started_at: String,
    /// When the learner finished every lesson.
    pub completed_at: Option<String>,
}

fn enrollment(course: &CourseOutline, row: &EnrollmentRow) -> Enrollment {
    Enrollment {
        course_slug: course.slug.clone(),
        started_at: rfc3339(row.started_at),
        completed_at: row.completed_at.map(rfc3339),
    }
}

/// Enrols the caller in a published course their plan includes. `201` when created, `200` when
/// the enrolment already existed.
#[utoipa::path(
    post, path = "/api/v1/enrollments", tag = "learning",
    security(("bearer" = [])),
    request_body = EnrollRequest,
    responses(
        (status = 201, description = "Enrolled", body = Enrollment),
        (status = 200, description = "Already enrolled", body = Enrollment),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 402, description = "The caller's plan does not include the course", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No published course with this slug", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid body", body = Problem, content_type = PROBLEM),
    )
)]
async fn enroll(
    State(state): State<LearningState>,
    user: AuthUser,
    ApiJson(body): ApiJson<EnrollRequest>,
) -> ApiResult<Response> {
    let course = state
        .published_course(&body.course_slug, Locale::Uz)
        .await?;
    state.check_plan(user.id, &course).await?;
    let (row, created) = state.db.enroll(user.id, course.id).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(enrollment(&course, &row))).into_response())
}

/// A course on the dashboard.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DashboardCourse {
    /// Course slug.
    pub slug: String,
    /// Plan needed.
    pub plan: Plan,
    /// Title.
    pub title: String,
    /// Level 1–3.
    #[schema(minimum = 1, maximum = 3)]
    pub level: u8,
    /// First author; `null` when none is set.
    pub author: Option<String>,
    /// Completion 0–100.
    pub progress: u8,
    /// Language of `title` and `author` (D-211): the request's (`Accept-Language`) when the course
    /// has a reviewed translation into it, else `uz`.
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
}

/// The lesson to continue with.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NextLesson {
    /// Course slug.
    pub course_slug: String,
    /// Lesson slug.
    pub lesson_slug: String,
    /// Lesson title.
    pub title: String,
    /// Module title.
    pub module_title: String,
    /// Language of `title` (D-211).
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
    /// Language of `moduleTitle`.
    pub module_locale: Locale,
}

/// Totals on the dashboard.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DashboardStats {
    /// Video watched, seconds.
    pub video_seconds: i64,
    /// Time in labs, seconds (reported by the lab orchestrator; 0 until it exists).
    pub lab_seconds: i64,
    /// Certificates earned.
    pub certificates: i64,
    /// Courses enrolled in.
    pub courses: i64,
}

/// The learner dashboard.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MyLearning {
    /// Courses in progress, most recently active first.
    pub active: Vec<DashboardCourse>,
    /// Finished courses.
    pub done: Vec<DashboardCourse>,
    /// Bookmarked courses.
    pub saved: Vec<DashboardCourse>,
    /// Where to continue.
    pub next: Option<NextLesson>,
    /// Totals.
    pub stats: DashboardStats,
}

/// The caller's dashboard: courses, bookmarks, next lesson and totals.
#[utoipa::path(
    get, path = "/api/v1/me/learning", tag = "learning",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Dashboard", body = MyLearning),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
async fn my_learning(
    State(state): State<LearningState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
) -> ApiResult<Json<MyLearning>> {
    let enrollments = state.db.enrollments(user.id).await?;
    let bookmarks = state.db.bookmarks(user.id).await?;
    let completed = state.db.finished_lessons(user.id).await?;
    let mut ids: Vec<Uuid> = enrollments.iter().map(|e| e.course_id).collect();
    ids.extend(bookmarks.iter().copied());
    let summaries: HashMap<Uuid, _> = state
        .catalog
        .course_summaries_in(&ids, locale)
        .await?
        .into_iter()
        .filter(|s| s.status == catalog::domain::ContentStatus::Published)
        .map(|s| (s.id, s))
        .collect();
    let card = |id: &Uuid| {
        summaries.get(id).map(|s| DashboardCourse {
            slug: s.slug.clone(),
            plan: s.plan,
            title: s.title.clone(),
            level: s.level,
            author: s.author.clone(),
            progress: percent(
                completed.get(id).map_or(0, Vec::len),
                usize::try_from(s.lessons).unwrap_or(0),
            ),
            locale: s.text.locale,
            locale_fallback: s.text.fallback,
        })
    };
    let active: Vec<DashboardCourse> = enrollments
        .iter()
        .filter(|e| e.completed_at.is_none())
        .filter_map(|e| card(&e.course_id))
        .collect();
    let done = enrollments
        .iter()
        .filter(|e| e.completed_at.is_some())
        .filter_map(|e| card(&e.course_id))
        .collect();
    let saved = bookmarks.iter().filter_map(card).collect();

    let mut next = None;
    if let Some(current) = enrollments
        .iter()
        .find(|e| e.completed_at.is_none() && summaries.contains_key(&e.course_id))
        && let Some(course) = state
            .catalog
            .course_by_id_in(current.course_id, locale)
            .await?
    {
        let done: HashSet<Uuid> = completed
            .get(&course.id)
            .map(|v| v.iter().copied().collect())
            .unwrap_or_default();
        next = course
            .lessons()
            .find(|(_, l)| !done.contains(&l.id))
            .map(|(m, l)| NextLesson {
                course_slug: course.slug.clone(),
                lesson_slug: l.slug.clone(),
                title: l.title.clone(),
                module_title: m.title.clone(),
                locale: l.locale,
                locale_fallback: l.locale_fallback,
                module_locale: m.locale,
            });
    }
    let stats = DashboardStats {
        video_seconds: state.db.video_seconds(user.id).await?,
        lab_seconds: 0,
        certificates: state.certificates.count(user.id).await?,
        courses: i64::try_from(enrollments.len()).unwrap_or(i64::MAX),
    };
    Ok(Json(MyLearning {
        active,
        done,
        saved,
        next,
        stats,
    }))
}

/// A lesson on the learn page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LearnItem {
    /// Lesson id (for `PUT /lessons/{id}/progress`).
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Kind.
    pub kind: LessonKind,
    /// Title.
    pub title: String,
    /// Video length in seconds.
    pub duration_seconds: Option<i32>,
    /// Number of questions.
    pub question_count: Option<i32>,
    /// Whether the caller finished it and the completion is verified.
    pub done: bool,
    /// The caller reported it finished, but the server has not verified that (a lab or quiz). It
    /// does not count towards progress.
    pub pending: bool,
    /// Short name for "next: …" links; `null` means use the title.
    pub short: Option<String>,
    /// Language of `title` and `short` (D-211).
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
}

fn item(lesson: &LessonOutline, progress: &HashMap<Uuid, Progress>) -> LearnItem {
    let (done, pending) = lesson_state(progress, lesson.id);
    LearnItem {
        id: lesson.id,
        slug: lesson.slug.clone(),
        kind: lesson.kind,
        title: lesson.title.clone(),
        duration_seconds: lesson.duration_seconds,
        question_count: lesson.question_count,
        done,
        pending,
        short: lesson.short.clone(),
        locale: lesson.locale,
        locale_fallback: lesson.locale_fallback,
    }
}

/// A module on the learn page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LearnModule {
    /// Module id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Completion 0–100.
    pub progress: u8,
    /// At least one lesson finished.
    pub started: bool,
    /// Lessons in order.
    pub items: Vec<LearnItem>,
    /// Language of `title` (D-211); each lesson says its own.
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
}

/// The learn page of a course.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LearnCourse {
    /// Course slug.
    pub slug: String,
    /// Course code.
    pub code: String,
    /// Title.
    pub title: String,
    /// Completion 0–100.
    pub progress: u8,
    /// Modules.
    pub modules: Vec<LearnModule>,
    /// Language of `title` (D-211); each module and lesson says its own.
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
    /// Seconds the lessons that are not done take: a lesson's duration; a text lesson without
    /// one counts 200 words a minute from its Uzbek text.
    pub remaining_seconds: i64,
}

/// The caller's progress through an enrolled course.
#[utoipa::path(
    get, path = "/api/v1/me/learning/courses/{slug}", tag = "learning",
    security(("bearer" = [])),
    params(("slug" = String, Path, description = "Course slug")),
    responses(
        (status = 200, description = "Learn page", body = LearnCourse),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 402, description = "The caller's plan no longer includes the course", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such published course, or not enrolled", body = Problem, content_type = PROBLEM),
    )
)]
async fn learn_course(
    State(state): State<LearningState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath(slug): ApiPath<String>,
) -> ApiResult<Json<LearnCourse>> {
    let course = state.open_course(user.id, &slug, locale).await?;
    let progress = state.db.course_progress(user.id, course.id).await?;
    let seconds = match &state.reader {
        Some(reader) => reader.lesson_seconds(course.id).await?,
        None => course
            .lessons()
            .filter_map(|(_, l)| Some((l.id, l.duration_seconds?)))
            .collect(),
    };
    let mut total_done = 0;
    let mut remaining_seconds = 0_i64;
    let modules = course
        .modules
        .iter()
        .map(|m| {
            let items: Vec<LearnItem> = m.lessons.iter().map(|l| item(l, &progress)).collect();
            let done = items.iter().filter(|i| i.done).count();
            total_done += done;
            remaining_seconds += items
                .iter()
                .filter(|i| !i.done)
                .filter_map(|i| seconds.get(&i.id))
                .map(|s| i64::from(*s))
                .sum::<i64>();
            LearnModule {
                id: m.id,
                title: m.title.clone(),
                progress: percent(done, items.len()),
                started: done > 0,
                items,
                locale: m.locale,
                locale_fallback: m.locale_fallback,
            }
        })
        .collect();
    Ok(Json(LearnCourse {
        progress: percent(total_done, course.lesson_count()),
        slug: course.slug,
        code: course.code,
        title: course.title,
        modules,
        locale: course.text.locale,
        locale_fallback: course.text.fallback,
        remaining_seconds,
    }))
}

/// A module reference.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModuleRef {
    /// Module id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Language of `title` (D-211).
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
}

/// A lesson page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LessonView {
    /// The lesson.
    pub lesson: LearnItem,
    /// Its module.
    pub module: ModuleRef,
    /// Previous lesson in course order.
    pub previous: Option<LearnItem>,
    /// Next lesson in course order.
    pub next: Option<LearnItem>,
    /// Where the player stopped last time.
    pub position_seconds: i32,
    /// Signed video URL from the media service; `null` until it exists.
    pub playback: Option<String>,
    /// Content of a text lesson as the blocks of step 19 (`h2`, `p`, `code`, `callout`), in the
    /// language of `lesson.locale`; empty for other kinds. What those blocks cannot say is left
    /// out: `content` has everything.
    pub blocks: Vec<DocBlock>,
    /// The lesson's blocks (step 21): the text of a text lesson, and for the other kinds the
    /// optional text under the player or task. Headings carry their `id`.
    pub content: Vec<PageBlock>,
    /// The visual lesson a lesson of kind `visual` shows; `null` for other kinds. Its document
    /// is at `…/lessons/{lesson_slug}/visual`.
    pub visual: Option<VisualRef>,
    /// Language of `content`, `summary` and `goals`.
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
    /// Summary.
    pub summary: String,
    /// What the learner will be able to do.
    pub goals: Vec<String>,
    /// What the learner should know before, in words.
    pub prerequisites_text: Vec<String>,
    /// Level 1 to 3: the lesson's, else its course's.
    pub level: u8,
    /// The sources the lesson was checked against.
    pub sources: Vec<Source>,
    /// The labs that practise the lesson.
    pub related_labs: Vec<RelatedLab>,
    /// The day the lesson was last checked (`YYYY-MM-DD`).
    pub last_checked: Option<String>,
    /// The tools and versions it was checked with.
    pub tool_versions: Vec<ToolVersion>,
    /// The lessons to take first.
    pub prerequisites: Vec<LessonPrerequisite>,
    /// The heading the reader was at last time (`PUT /api/v1/lessons/{id}/progress`), when the
    /// text still has it.
    pub anchor: Option<String>,
}

/// A lesson to take first.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LessonPrerequisite {
    /// Lesson id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Title.
    pub title: String,
    /// The caller has completed it.
    pub done: bool,
}

fn has_anchor(blocks: &[PageBlock], anchor: &str) -> bool {
    blocks.iter().any(|block| match block {
        PageBlock::Heading { id, .. } => id.as_deref() == Some(anchor),
        PageBlock::Tabs { tabs } => tabs.iter().any(|tab| has_anchor(&tab.blocks, anchor)),
        _ => false,
    })
}

/// One lesson of an enrolled course with its neighbours.
#[utoipa::path(
    get, path = "/api/v1/me/learning/courses/{slug}/lessons/{lesson_slug}", tag = "learning",
    security(("bearer" = [])),
    params(
        ("slug" = String, Path, description = "Course slug"),
        ("lesson_slug" = String, Path, description = "Lesson slug"),
    ),
    responses(
        (status = 200, description = "Lesson", body = LessonView),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 402, description = "The caller's plan does not include the course", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such course or lesson, or not enrolled", body = Problem, content_type = PROBLEM),
    )
)]
async fn lesson_view(
    State(state): State<LearningState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath((slug, lesson_slug)): ApiPath<(String, String)>,
) -> ApiResult<Json<LessonView>> {
    let course = state.open_course(user.id, &slug, locale).await?;
    let progress = state.db.course_progress(user.id, course.id).await?;
    let flat: Vec<_> = course.lessons().collect();
    let index = flat
        .iter()
        .position(|(_, l)| l.slug == lesson_slug)
        .ok_or_else(|| ApiError::not_found(catalog::texts::lesson_not_found()))?;
    let (module, lesson) = flat[index];
    let previous = index
        .checked_sub(1)
        .and_then(|i| flat.get(i))
        .map(|(_, l)| item(l, &progress));
    let next = flat.get(index + 1).map(|(_, l)| item(l, &progress));
    let reading = match &state.reader {
        Some(reader) => reader.reading(lesson.id, locale).await?,
        None => None,
    };
    // The blocks come from the same revision as the title, so `lesson.locale` covers both.
    let blocks = match &reading {
        Some(reading) if lesson.kind == LessonKind::Text => legacy_blocks(&reading.blocks),
        Some(_) => Vec::new(),
        None if lesson.kind == LessonKind::Text => {
            state
                .catalog
                .lesson_body_in(lesson.id, locale)
                .await?
                .blocks
        }
        None => Vec::new(),
    };
    let anchor = state.db.anchor(user.id, lesson.id).await?;
    let visual = if lesson.kind == LessonKind::Visual {
        state.catalog.lesson_visual(lesson.id).await?
    } else {
        None
    };
    let mut view = LessonView {
        lesson: item(lesson, &progress),
        module: ModuleRef {
            id: module.id,
            title: module.title.clone(),
            locale: module.locale,
            locale_fallback: module.locale_fallback,
        },
        previous,
        next,
        position_seconds: progress.get(&lesson.id).map_or(0, |p| p.position_seconds),
        playback: None,
        blocks,
        visual,
        content: Vec::new(),
        locale: lesson.locale,
        locale_fallback: lesson.locale_fallback,
        summary: String::new(),
        goals: Vec::new(),
        prerequisites_text: Vec::new(),
        level: course.level,
        sources: Vec::new(),
        related_labs: Vec::new(),
        last_checked: None,
        tool_versions: Vec::new(),
        prerequisites: Vec::new(),
        anchor: None,
    };
    if let Some(reading) = reading {
        view.anchor = anchor.filter(|anchor| has_anchor(&reading.blocks, anchor));
        view.content = reading.blocks;
        view.locale = reading.locale;
        view.locale_fallback = reading.locale_fallback;
        view.summary = reading.summary;
        view.goals = reading.goals;
        view.prerequisites_text = reading.prerequisites_text;
        view.level = reading.level;
        view.sources = reading.sources;
        view.related_labs = reading.related_labs;
        view.last_checked = reading.last_checked;
        view.tool_versions = reading.tool_versions;
        view.prerequisites = reading
            .prerequisites
            .into_iter()
            .map(|p| LessonPrerequisite {
                done: lesson_state(&progress, p.id).0,
                id: p.id,
                slug: p.slug,
                title: p.title,
            })
            .collect();
    }
    Ok(Json(view))
}

/// The visual lesson of a lesson of an enrolled course: the published document in one language.
///
/// The same answer as `GET /api/v1/visual-lessons/{slug}`, under the access rule of the lesson:
/// the caller is enrolled and the plan includes the course. The texts come in the request's
/// language (`Accept-Language`) when the whole visual lesson exists in it, else in Uzbek with
/// `localeFallback: true`. The client reports the lesson complete on the last step
/// (`PUT /api/v1/lessons/{id}/progress`).
#[utoipa::path(
    get, path = "/api/v1/me/learning/courses/{slug}/lessons/{lesson_slug}/visual", tag = "learning",
    security(("bearer" = [])),
    params(
        ("slug" = String, Path, description = "Course slug"),
        ("lesson_slug" = String, Path, description = "Lesson slug"),
    ),
    responses(
        (status = 200, description = "The visual lesson", body = PublicVisualLesson),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 402, description = "The caller's plan does not include the course", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such course or lesson, not enrolled, or the lesson shows no published visual lesson", body = Problem, content_type = PROBLEM),
    )
)]
async fn lesson_visual(
    State(state): State<LearningState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath((slug, lesson_slug)): ApiPath<(String, String)>,
) -> ApiResult<Json<PublicVisualLesson>> {
    let course = state.open_course(user.id, &slug, locale).await?;
    let lesson = course
        .lessons()
        .map(|(_, lesson)| lesson)
        .find(|lesson| lesson.slug == lesson_slug && lesson.kind == LessonKind::Visual)
        .ok_or_else(|| ApiError::not_found(catalog::texts::lesson_not_found()))?;
    let visual = state
        .catalog
        .lesson_visual_in(lesson.id, locale)
        .await?
        .ok_or_else(|| ApiError::not_found(catalog::texts::visual_not_found()))?;
    Ok(Json(visual))
}

/// A visual lesson that a lesson of an enrolled course shows: the lesson's own, or one in a
/// `visual` block of its published text. The published document in one language.
///
/// The same answer as `GET /api/v1/visual-lessons/{slug}`, under the access rule of the lesson,
/// for a visual lesson that readers without an account cannot open.
#[utoipa::path(
    get, path = "/api/v1/me/learning/courses/{slug}/lessons/{lesson_slug}/visuals/{visual_slug}",
    tag = "learning",
    security(("bearer" = [])),
    params(
        ("slug" = String, Path, description = "Course slug"),
        ("lesson_slug" = String, Path, description = "Lesson slug"),
        ("visual_slug" = String, Path, description = "Slug of the visual lesson (`slug` of the `visual` block)"),
    ),
    responses(
        (status = 200, description = "The visual lesson", body = PublicVisualLesson),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 402, description = "The caller's plan does not include the course", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such course or lesson, not enrolled, or the lesson does not show this visual lesson", body = Problem, content_type = PROBLEM),
    )
)]
async fn lesson_embedded_visual(
    State(state): State<LearningState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath((slug, lesson_slug, visual_slug)): ApiPath<(String, String, String)>,
) -> ApiResult<Json<PublicVisualLesson>> {
    let course = state.open_course(user.id, &slug, locale).await?;
    let lesson = course
        .lessons()
        .map(|(_, lesson)| lesson)
        .find(|lesson| lesson.slug == lesson_slug)
        .ok_or_else(|| ApiError::not_found(catalog::texts::lesson_not_found()))?;
    let visual = state
        .catalog
        .lesson_visual_named(lesson.id, &visual_slug, locale)
        .await?
        .ok_or_else(|| ApiError::not_found(catalog::texts::visual_not_found()))?;
    Ok(Json(visual))
}

/// Body of `PUT /lessons/{id}/progress`.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProgressRequest {
    /// `started` or `completed` (completed is final).
    pub status: ProgressStatus,
    /// Seconds watched so far (0–86400); only grows.
    pub seconds_watched: Option<i32>,
    /// Player position (0–86400).
    pub position_seconds: Option<i32>,
    /// Text lessons: the `id` of the heading the reader is at, to come back to (lowercase Latin
    /// words joined by hyphens, at most 80 characters).
    pub anchor: Option<String>,
}

/// Progress of one lesson.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LessonProgress {
    /// Lesson id.
    pub lesson_id: Uuid,
    /// Status.
    pub status: ProgressStatus,
    /// Seconds watched.
    pub seconds_watched: i32,
    /// Player position.
    pub position_seconds: i32,
    /// When the lesson was completed.
    pub completed_at: Option<String>,
    /// The completion counts (points, course progress, certificate). Reports complete video,
    /// text and visual lessons only; a quiz is verified by passing it, a lab by the lab checker.
    pub verified: bool,
    /// The heading the reader is at; present when the request named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
}

/// Records progress. The first verified completion emits `lesson.completed`; verifying the last
/// lesson completes the course. A reported lab or quiz is stored with `verified: false` and has
/// no effect until the server confirms it.
#[utoipa::path(
    put, path = "/api/v1/lessons/{id}/progress", tag = "learning",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Lesson id")),
    request_body = ProgressRequest,
    responses(
        (status = 200, description = "Stored progress", body = LessonProgress),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 402, description = "The caller's plan does not include the course", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such lesson, or not enrolled", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid body", body = Problem, content_type = PROBLEM),
    )
)]
async fn put_progress(
    State(state): State<LearningState>,
    user: AuthUser,
    ApiPath(lesson_id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<ProgressRequest>,
) -> ApiResult<Json<LessonProgress>> {
    for (field, value) in [
        ("secondsWatched", body.seconds_watched),
        ("positionSeconds", body.position_seconds),
    ] {
        if value.is_some_and(|v| !(0..=MAX_SECONDS).contains(&v)) {
            return Err(ApiError::field(
                field,
                "range",
                platform::texts::between(0, MAX_SECONDS),
            ));
        }
    }
    if body.anchor.as_deref().is_some_and(|a| !is_anchor(a)) {
        return Err(ApiError::field(
            "anchor",
            "format",
            catalog::texts::content_anchor_format(),
        ));
    }
    let course_id = state
        .catalog
        .course_of_lesson(lesson_id)
        .await?
        .ok_or_else(|| ApiError::not_found(catalog::texts::lesson_not_found()))?;
    let course = state
        .catalog
        .course_by_id(course_id)
        .await?
        .filter(CourseOutline::is_published)
        .ok_or_else(|| ApiError::not_found(catalog::texts::lesson_not_found()))?;
    let course = state.open_course(user.id, &course.slug, Locale::Uz).await?;
    let lesson = course
        .lessons()
        .map(|(_, l)| l)
        .find(|l| l.id == lesson_id)
        .ok_or_else(|| ApiError::not_found(catalog::texts::lesson_not_found()))?
        .clone();
    let recorded = state
        .db
        .record_progress(
            user.id,
            &course,
            &lesson,
            ProgressReport {
                status: body.status,
                seconds_watched: body.seconds_watched,
                position_seconds: body.position_seconds,
            },
        )
        .await?;
    if let Some(anchor) = &body.anchor {
        state.db.set_anchor(user.id, lesson_id, anchor).await?;
    }
    Ok(Json(LessonProgress {
        anchor: body.anchor,
        lesson_id,
        status: recorded.progress.status,
        seconds_watched: recorded.progress.seconds_watched,
        position_seconds: recorded.progress.position_seconds,
        completed_at: recorded.completed_at.map(rfc3339),
        verified: recorded.progress.verified,
    }))
}

/// Bookmarks a published course (idempotent).
#[utoipa::path(
    put, path = "/api/v1/me/bookmarks/{course_slug}", tag = "learning",
    security(("bearer" = [])),
    params(("course_slug" = String, Path, description = "Course slug")),
    responses(
        (status = 204, description = "Bookmarked"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No published course with this slug", body = Problem, content_type = PROBLEM),
    )
)]
async fn add_bookmark(
    State(state): State<LearningState>,
    user: AuthUser,
    ApiPath(course_slug): ApiPath<String>,
) -> ApiResult<StatusCode> {
    let course = state.published_course(&course_slug, Locale::Uz).await?;
    state.db.add_bookmark(user.id, course.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Removes a bookmark (idempotent).
#[utoipa::path(
    delete, path = "/api/v1/me/bookmarks/{course_slug}", tag = "learning",
    security(("bearer" = [])),
    params(("course_slug" = String, Path, description = "Course slug")),
    responses(
        (status = 204, description = "Removed (or was not bookmarked)"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
async fn remove_bookmark(
    State(state): State<LearningState>,
    user: AuthUser,
    ApiPath(course_slug): ApiPath<String>,
) -> ApiResult<StatusCode> {
    if let Some(course) = state.catalog.course_by_slug(&course_slug).await? {
        state.db.remove_bookmark(user.id, course.id).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

platform::string_enum! {
    /// Kind of a recommendation.
    pub enum RecommendationKind {
        /// A course.
        Course = "course",
        /// A lab (later phases).
        Lab = "lab",
        /// A learning path (later phases).
        Path = "path",
    }
}

/// A recommendation on the dashboard.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Recommendation {
    /// Kind.
    pub kind: RecommendationKind,
    /// Title.
    pub title: String,
    /// Level 1–3.
    #[schema(minimum = 1, maximum = 3)]
    pub level: u8,
    /// Course slug.
    pub slug: Option<String>,
    /// Language of `title` (D-211).
    pub locale: Locale,
    /// True when `locale` is not the language the request asked for.
    pub locale_fallback: bool,
}

/// Number of recommendations returned.
const RECOMMENDATIONS: usize = 4;

/// Courses to take next: published, not enrolled, at the caller's level or one above (rule in
/// `docs/decisions.md`).
#[utoipa::path(
    get, path = "/api/v1/me/recommendations", tag = "learning",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Up to 4 recommendations", body = Vec<Recommendation>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
async fn recommendations(
    State(state): State<LearningState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
) -> ApiResult<Json<Vec<Recommendation>>> {
    let enrolled: HashSet<Uuid> = state
        .db
        .enrollments(user.id)
        .await?
        .into_iter()
        .map(|e| e.course_id)
        .collect();
    let courses = state.catalog.published_courses_in(100, locale).await?;
    let target = courses
        .iter()
        .filter(|c| enrolled.contains(&c.id))
        .map(|c| c.level)
        .max()
        .unwrap_or(1);
    let mut candidates: Vec<_> = courses
        .into_iter()
        .filter(|c| !enrolled.contains(&c.id) && (target..=target + 1).contains(&c.level))
        .collect();
    // Stable: same level first, then catalog order.
    candidates.sort_by_key(|c| c.level.abs_diff(target));
    Ok(Json(
        candidates
            .into_iter()
            .take(RECOMMENDATIONS)
            .map(|c| Recommendation {
                kind: RecommendationKind::Course,
                title: c.title,
                level: c.level,
                slug: Some(c.slug),
                locale: c.text.locale,
                locale_fallback: c.text.fallback,
            })
            .collect(),
    ))
}

/// Query of `GET /me/activity`.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ActivityQuery {
    /// First day, `YYYY-MM-DD` (default: 29 days before `to`).
    pub from: Option<String>,
    /// Last day, `YYYY-MM-DD` (default: today, UTC).
    pub to: Option<String>,
}

/// Learning actions on one day.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ActivityDay {
    /// Day, `YYYY-MM-DD` (UTC).
    pub date: String,
    /// Heatmap level 0–4: 0 actions, 1–2, 3–5, 6–9, 10 or more.
    #[schema(minimum = 0, maximum = 3)]
    pub level: u8,
    /// Lessons started plus lessons completed that day.
    pub count: i32,
}

fn parse_day(field: &str, value: &str) -> ApiResult<Date> {
    Date::parse(value, format_description!("[year]-[month]-[day]"))
        .map_err(|_| ApiError::field(field, "format", texts::date_format()))
}

/// Daily activity for heatmaps, one entry per day of the range (at most 366 days).
#[utoipa::path(
    get, path = "/api/v1/me/activity", tag = "learning",
    security(("bearer" = [])),
    params(ActivityQuery),
    responses(
        (status = 200, description = "Days in order", body = Vec<ActivityDay>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Bad dates or range", body = Problem, content_type = PROBLEM),
    )
)]
async fn activity(
    State(state): State<LearningState>,
    user: AuthUser,
    ApiQuery(query): ApiQuery<ActivityQuery>,
) -> ApiResult<Json<Vec<ActivityDay>>> {
    let to = match &query.to {
        Some(v) => parse_day("to", v)?,
        None => OffsetDateTime::now_utc().date(),
    };
    let from = match &query.from {
        Some(v) => parse_day("from", v)?,
        None => to.saturating_sub(Duration::days(29)),
    };
    check_range(from, to).map_err(|bad| {
        let message = match bad {
            BadRange::Reversed => texts::activity_reversed(),
            BadRange::TooLong => texts::activity_too_long(ACTIVITY_MAX_DAYS),
        };
        ApiError::field("from", "range", message)
    })?;
    let counts = state.db.activity(user.id, from, to).await?;
    let format = format_description!("[year]-[month]-[day]");
    let mut days = Vec::new();
    let mut day = from;
    while day <= to {
        let count = counts.get(&day).copied().unwrap_or(0);
        days.push(ActivityDay {
            date: day.format(format).map_err(anyhow::Error::from)?,
            level: activity_level(count),
            count,
        });
        match day.next_day() {
            Some(next) => day = next,
            None => break,
        }
    }
    Ok(Json(days))
}

/// Lab content of an enrolled course (the terminal comes from the lab orchestrator).
///
/// Starting a lab needs a confirmed e-mail address: until then the answer is 403 with the code
/// `email-unverified`, and `POST /api/v1/me/email-verification` sends the message again.
#[utoipa::path(
    get, path = "/api/v1/courses/{slug}/labs/{lab_slug}", tag = "learning",
    security(("bearer" = [])),
    params(
        ("slug" = String, Path, description = "Course slug"),
        ("lab_slug" = String, Path, description = "Lab lesson slug"),
    ),
    responses(
        (status = 200, description = "Lab", body = LabContent),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 402, description = "The caller's plan does not include the course", body = Problem, content_type = PROBLEM),
        (status = 403, description = "The caller's e-mail is not confirmed (`email-unverified`)", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such course or lab, or not enrolled", body = Problem, content_type = PROBLEM),
    )
)]
async fn lab(
    State(state): State<LearningState>,
    user: AuthUser,
    RequestLocale(locale): RequestLocale,
    ApiPath((slug, lab_slug)): ApiPath<(String, String)>,
) -> ApiResult<Json<LabContent>> {
    state.open_course(user.id, &slug, Locale::Uz).await?;
    if !state.email.confirmed(&user).await? {
        return Err(ApiError::EmailUnverified);
    }
    let lab = state
        .catalog
        .lab_in(&slug, &lab_slug, locale)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::lab_not_found()))?;
    Ok(Json(lab))
}
