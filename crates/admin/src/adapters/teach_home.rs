//! The teacher's home page (step 21): one answer with the teacher's classes, live lessons,
//! overdue assignments, students who stopped working, and drafts. Each part comes from the module
//! that owns it, through its port; nothing here reads another module's tables.

use std::collections::HashMap;

use ::live::app::{Lecture, Period};
use ::live::domain::{LectureState, LiveAccess};
use axum::Json;
use axum::extract::State;
use catalog::app::content::RevisionState;
use catalog::app::visual::VisualRevisionState;
use classroom::app::{AssignmentRef, TeacherQueries};
use classroom::domain::TargetKind;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::ApiQuery;
use platform::i18n::Locale;
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime, UtcOffset};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::http::{AdminState, PROBLEM};
use super::teach::Teacher;

/// Days of the schedule the home page shows.
const LIVE_DAYS_AHEAD: i64 = 14;
/// Days without work after which a student is listed, unless the request says otherwise.
const IDLE_DAYS_DEFAULT: i32 = 7;
/// Tashkent time (no daylight saving time): "today" on the home page.
const TASHKENT_HOURS: i8 = 5;

/// The teacher's home route.
pub(super) fn router() -> OpenApiRouter<AdminState> {
    OpenApiRouter::new().routes(routes!(teacher_home))
}

impl AdminState {
    /// The classes as their teacher sees them, or 503 when they are not wired.
    pub(super) fn teaching(&self) -> ApiResult<&std::sync::Arc<dyn TeacherQueries>> {
        self.teaching
            .as_ref()
            .ok_or_else(|| ApiError::Unavailable(crate::texts::teaching_off()))
    }
}

/// A live lesson on the teacher's home page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeachLiveLesson {
    /// Lesson id (`/live/<id>`).
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Planned start (RFC 3339).
    pub starts_at: String,
    /// Planned length in minutes.
    pub duration_min: i32,
    /// `scheduled` or `live`.
    pub state: LectureState,
    /// Who may watch.
    pub access: LiveAccess,
    /// The class it is for.
    pub class_id: Option<Uuid>,
    /// That class's name.
    pub class_name: Option<String>,
}

/// The teacher's own live lessons.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeachLive {
    /// On air now, or planned to start before the end of today (Tashkent time), earliest first.
    pub today: Vec<TeachLiveLesson>,
    /// Planned for the 14 days after today, earliest first.
    pub upcoming: Vec<TeachLiveLesson>,
}

/// A class on the teacher's home page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeachClass {
    /// Class id.
    pub id: Uuid,
    /// Name.
    pub name: String,
    /// Number of students.
    pub students: i32,
    /// Average share of completed assignments over the students (0–100).
    pub average_progress: i32,
    /// The class's next live lesson (on air or planned, any teacher's) in the next 14 days.
    pub next_live: Option<TeachLiveLesson>,
}

/// A person named on the teacher's home page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeachStudent {
    /// User id.
    pub id: Uuid,
    /// Display name; `null` if the profile is gone.
    pub name: Option<String>,
}

/// An assignment named on the teacher's home page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeachAssignment {
    /// Assignment id.
    pub id: Uuid,
    /// Course, lesson, quiz or lab.
    pub kind: TargetKind,
    /// Title of the course, lesson or lab; `null` if it was deleted.
    pub title: Option<String>,
    /// Deadline (RFC 3339).
    pub due_at: Option<String>,
}

/// Work the teacher has to act on: an assignment past its deadline that some students have not
/// completed. The platform checks quizzes and labs itself, so nothing waits for a grade (D-257).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeachOverdue {
    /// Class id.
    pub class_id: Uuid,
    /// Class name.
    pub class_name: String,
    /// The assignment; its `dueAt` is set and in the past.
    pub assignment: TeachAssignment,
    /// Whether completing it late still counts.
    pub allow_late: bool,
    /// Students of the class.
    pub students: i32,
    /// The students who have not completed it, by name.
    pub missing: Vec<TeachStudent>,
}

/// A student with an open assignment who has done nothing for some days.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeachStuck {
    /// Class id.
    pub class_id: Uuid,
    /// Class name.
    pub class_name: String,
    /// The student.
    pub student: TeachStudent,
    /// Their last work anywhere on the platform (RFC 3339): a write to a lesson's progress, or a
    /// lab session started or passed; `null` if there is none.
    pub last_activity_at: Option<String>,
    /// Whole days since that work, or since they joined the class when there is none.
    pub days_idle: i64,
    /// Their open assignment with the nearest deadline.
    pub assignment: Option<TeachAssignment>,
}

platform::string_enum! {
    /// What a draft on the teacher's home page is.
    pub enum TeachDraftKind {
        /// The text of a lesson.
        Lesson = "lesson",
        /// A visual lesson.
        Visual = "visual",
    }
}

platform::string_enum! {
    /// Where a draft is in the review.
    pub enum TeachDraftState {
        /// Being written.
        Draft = "draft",
        /// Sent for review; the teacher cannot change it.
        Submitted = "submitted",
        /// An administrator sent it back with a note; it can be changed and sent again.
        Returned = "returned",
    }
}

/// A working copy the teacher wrote or changed last.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeachDraft {
    /// Lesson or visual lesson.
    pub kind: TeachDraftKind,
    /// The id of the lesson, or of the visual lesson.
    pub id: Uuid,
    /// A lesson: the title of its course (Uzbek). `null` for a visual lesson, which belongs to
    /// no course.
    pub course_title: Option<String>,
    /// Title of the draft; a visual lesson without an Uzbek title yet shows its slug.
    pub title: String,
    /// Language of the draft. A visual lesson is one document for all languages: `uz`.
    pub locale: Locale,
    /// Where it is in the review.
    pub state: TeachDraftState,
    /// What the administrator who returned it wrote.
    pub review_note: Option<String>,
    /// Last change (RFC 3339).
    pub updated_at: String,
}

/// The teacher's home page.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeachHome {
    /// The classes (not archived) the caller is a teacher of, newest first.
    pub classes: Vec<TeachClass>,
    /// The caller's live lessons.
    pub live: TeachLive,
    /// Assignments past their deadline with students who have not completed them, the oldest
    /// deadline first.
    pub to_grade: Vec<TeachOverdue>,
    /// Students with an open assignment and no work for `days` days, the longest idle first.
    pub stuck: Vec<TeachStuck>,
    /// The caller's working copies of lessons and of the visual lessons they created, the last
    /// changed first.
    pub drafts: Vec<TeachDraft>,
}

/// The home page's parameters.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TeachHomeQuery {
    /// Days without work after which a student with an open assignment is listed in `stuck`
    /// (1–60, default 7).
    #[param(minimum = 1, maximum = 60)]
    pub days: Option<i32>,
}

fn live_lesson(lecture: &Lecture, classes: &HashMap<Uuid, String>) -> TeachLiveLesson {
    TeachLiveLesson {
        id: lecture.id,
        title: lecture.title.clone(),
        starts_at: rfc3339(lecture.starts_at),
        duration_min: lecture.duration_min,
        state: lecture.state,
        access: lecture.access,
        class_id: lecture.class_id,
        class_name: lecture.class_id.and_then(|id| classes.get(&id).cloned()),
    }
}

fn assignment(a: &AssignmentRef) -> TeachAssignment {
    TeachAssignment {
        id: a.id,
        kind: a.kind,
        title: a.title.clone(),
        due_at: a.due_at.map(rfc3339),
    }
}

/// The first moment of tomorrow in Tashkent.
fn end_of_today(now: OffsetDateTime) -> anyhow::Result<OffsetDateTime> {
    let offset = UtcOffset::from_hms(TASHKENT_HOURS, 0, 0)?;
    let local = now.to_offset(offset);
    let tomorrow = local
        .date()
        .next_day()
        .ok_or_else(|| anyhow::anyhow!("no day after {}", local.date()))?;
    Ok(tomorrow.midnight().assume_offset(offset))
}

/// The teacher's home page: classes, live lessons, overdue assignments, students who stopped
/// working, and drafts. Only the caller's own classes, lessons and drafts are in it.
#[utoipa::path(
    get, path = "/api/v1/teach/home", tag = "teach",
    security(("bearer" = [])),
    params(TeachHomeQuery),
    responses(
        (status = 200, description = "The home page", body = TeachHome),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 422, description = "`days` out of range", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn teacher_home(
    State(state): State<AdminState>,
    teacher: Teacher,
    ApiQuery(query): ApiQuery<TeachHomeQuery>,
) -> ApiResult<Json<TeachHome>> {
    let me = teacher.0.id;
    let days = platform::input::range("days", query.days.unwrap_or(IDLE_DAYS_DEFAULT), 1, 60)?;
    let overview = state.teaching()?.overview(me, i64::from(days)).await?;

    let now = OffsetDateTime::now_utc();
    let tomorrow = end_of_today(now)?;
    // A lesson on air started before now: look a day back (the longest lesson is 10 hours).
    let period = Period {
        from: now - Duration::days(1),
        to: tomorrow + Duration::days(LIVE_DAYS_AHEAD),
    };
    let lectures: Vec<Lecture> = state
        .ports
        .live
        .lectures(period)
        .await?
        .into_iter()
        .filter(|l| matches!(l.state, LectureState::Scheduled | LectureState::Live))
        .collect();
    let mut class_names: HashMap<Uuid, String> = overview
        .classes
        .iter()
        .map(|c| (c.id, c.name.clone()))
        .collect();
    let mine: Vec<&Lecture> = lectures.iter().filter(|l| l.teacher_id == me).collect();
    let unnamed: Vec<Uuid> = mine
        .iter()
        .filter_map(|l| l.class_id)
        .filter(|id| !class_names.contains_key(id))
        .collect();
    if !unnamed.is_empty() {
        class_names.extend(state.ports.live.class_names(&unnamed).await?);
    }
    let (today, upcoming): (Vec<&Lecture>, Vec<&Lecture>) = mine
        .into_iter()
        .partition(|l| l.state == LectureState::Live || l.starts_at < tomorrow);

    let mut people: Vec<Uuid> = overview.stuck.iter().map(|s| s.user_id).collect();
    people.extend(
        overview
            .overdue
            .iter()
            .flat_map(|o| o.missing.iter().copied()),
    );
    let names = state.names(&people).await?;
    let person = |id: Uuid| TeachStudent {
        id,
        name: names.get(&id).cloned(),
    };

    let classes = overview
        .classes
        .iter()
        .map(|c| TeachClass {
            id: c.id,
            name: c.name.clone(),
            students: c.students,
            average_progress: c.average_progress,
            next_live: lectures
                .iter()
                .find(|l| l.class_id == Some(c.id))
                .map(|l| live_lesson(l, &class_names)),
        })
        .collect();
    let to_grade = overview
        .overdue
        .iter()
        .map(|o| {
            let mut missing: Vec<TeachStudent> = o.missing.iter().map(|id| person(*id)).collect();
            missing.sort_by(|a, b| {
                let key = |s: &TeachStudent| s.name.as_deref().unwrap_or("").to_lowercase();
                key(a).cmp(&key(b)).then(a.id.cmp(&b.id))
            });
            TeachOverdue {
                class_id: o.class_id,
                class_name: o.class_name.clone(),
                assignment: assignment(&o.assignment),
                allow_late: o.allow_late,
                students: o.students,
                missing,
            }
        })
        .collect();
    let stuck = overview
        .stuck
        .iter()
        .map(|s| TeachStuck {
            class_id: s.class_id,
            class_name: s.class_name.clone(),
            student: person(s.user_id),
            last_activity_at: s.last_activity_at.map(rfc3339),
            days_idle: s.days_idle,
            assignment: s.assignment.as_ref().map(assignment),
        })
        .collect();

    let mut drafts = Vec::new();
    if let Some(content) = &state.content {
        let work = content.teacher_content(me).await?;
        let titles: HashMap<Uuid, &str> = work
            .courses
            .iter()
            .map(|c| (c.id, c.title.as_str()))
            .collect();
        for draft in &work.drafts {
            let state = match (draft.state, &draft.review_note) {
                (RevisionState::Submitted, _) => TeachDraftState::Submitted,
                (_, Some(_)) => TeachDraftState::Returned,
                _ => TeachDraftState::Draft,
            };
            drafts.push(TeachDraft {
                kind: TeachDraftKind::Lesson,
                id: draft.lesson_id,
                course_title: titles.get(&draft.course_id).map(|t| (*t).to_owned()),
                title: draft.title.clone(),
                locale: draft.locale,
                state,
                review_note: draft.review_note.clone(),
                updated_at: draft.updated_at.clone(),
            });
        }
    }

    if let Some(visuals) = &state.visuals {
        for visual in visuals.visuals_of(me).await? {
            if visual.working.is_none() {
                continue;
            }
            // The list has no review note: read the working copy itself.
            let Some(working) = visuals.visual(visual.id).await?.working else {
                continue;
            };
            let state = match (working.state, &working.review_note) {
                (VisualRevisionState::Submitted, _) => TeachDraftState::Submitted,
                (_, Some(_)) => TeachDraftState::Returned,
                _ => TeachDraftState::Draft,
            };
            drafts.push(TeachDraft {
                kind: TeachDraftKind::Visual,
                id: visual.id,
                course_title: None,
                title: visual.title.unwrap_or(visual.slug),
                locale: Locale::Uz,
                state,
                review_note: working.review_note,
                updated_at: working.updated_at,
            });
        }
    }
    drafts.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));

    Ok(Json(TeachHome {
        classes,
        live: TeachLive {
            today: today.iter().map(|l| live_lesson(l, &class_names)).collect(),
            upcoming: upcoming
                .iter()
                .map(|l| live_lesson(l, &class_names))
                .collect(),
        },
        to_grade,
        stuck,
        drafts,
    }))
}
