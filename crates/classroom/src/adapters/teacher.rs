//! What a teacher sees of the students' work (step 21): one student's progress, the class's
//! progress per lesson, and the overview behind the teacher's home page. Everything comes from
//! what the server checked: verified completions, quiz scores, lab sessions.

use std::collections::{HashMap, HashSet};

use axum::Json;
use axum::extract::State;
use platform::auth::AuthUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiPath, ApiQuery};
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::db::{AssignmentRow, ClassRow};
use super::http::{ClassPerson, ClassroomState, GradebookCell, opt_time};
use super::progress::{Targets, lab_ids};
use crate::app::{
    AssignmentRef, CourseInfo, LabSessionWork, LessonInfo, LessonWork, OverdueAssignment,
    StuckStudent, TaughtClass, TeacherOverview, TeacherQueries,
};
use crate::domain::{MemberRole, TargetKind, days_between, percent};
use crate::texts;

const PROBLEM: &str = "application/problem+json";

/// The teacher's progress routes.
pub(super) fn router() -> OpenApiRouter<ClassroomState> {
    OpenApiRouter::new()
        .routes(routes!(student_progress))
        .routes(routes!(class_progress))
}

/// One student's place in one lesson.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudentLesson {
    /// Lesson id.
    pub lesson_id: Uuid,
    /// Title.
    pub title: String,
    /// Slug within its course.
    pub slug: String,
    /// `video`, `text`, `lab` or `quiz`.
    pub kind: String,
    /// Whether the completion is verified.
    pub done: bool,
    /// When it was verified (RFC 3339).
    pub completed_at: Option<String>,
    /// Quiz lessons: the best score in percent; `null` without a submission, and for other kinds.
    pub score_percent: Option<i32>,
    /// The last write to the lesson's progress (RFC 3339); `null` if the student never opened it.
    pub last_activity_at: Option<String>,
}

/// One student's place in the assigned lessons of one course.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudentCourse {
    /// Course id.
    pub course_id: Uuid,
    /// Title.
    pub title: String,
    /// Slug.
    pub slug: String,
    /// The lessons of the course that the class has to do, in course order: all of them when the
    /// course is assigned, else the assigned lessons and quizzes.
    pub lessons: Vec<StudentLesson>,
}

/// One student's place in an assigned lab.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudentLab {
    /// Lab template id.
    pub template_id: String,
    /// Title; `null` if the lab is no longer published.
    pub title: Option<String>,
    /// Whether a session passed after the assignment was given.
    pub done: bool,
    /// When that session passed (RFC 3339).
    pub passed_at: Option<String>,
    /// When the student last started or passed a session of the lab (RFC 3339).
    pub last_activity_at: Option<String>,
}

/// One student's work in a class.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudentProgress {
    /// The student.
    pub student: ClassPerson,
    /// When they joined the class (RFC 3339).
    pub joined_at: String,
    /// Their last work anywhere on the platform (RFC 3339): a write to a lesson's progress, or a
    /// lab session started or passed; `null` if there is none.
    pub last_activity_at: Option<String>,
    /// Share of the class's assignments `done` or `late` (0–100).
    pub progress_percent: i32,
    /// The assigned lessons, by course.
    pub courses: Vec<StudentCourse>,
    /// The assigned labs.
    pub labs: Vec<StudentLab>,
    /// One cell per assignment, oldest first (as a row of the gradebook).
    pub assignments: Vec<GradebookCell>,
}

/// How far the class is with one lesson.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LessonCount {
    /// Lesson id.
    pub lesson_id: Uuid,
    /// Title.
    pub title: String,
    /// Slug within its course.
    pub slug: String,
    /// `video`, `text`, `lab` or `quiz`.
    pub kind: String,
    /// Students whose completion is verified.
    pub done: i32,
    /// Students who opened the lesson and have not completed it.
    pub started: i32,
    /// Quiz lessons: the average of the students' best scores, in percent; `null` when nobody
    /// submitted, and for other kinds.
    pub average_score_percent: Option<i32>,
}

/// How far the class is with the assigned lessons of one course.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CourseCounts {
    /// Course id.
    pub course_id: Uuid,
    /// Title.
    pub title: String,
    /// Slug.
    pub slug: String,
    /// The lessons the class has to do, in course order.
    pub lessons: Vec<LessonCount>,
}

/// How far the class is with one assigned lab.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabCount {
    /// Lab template id.
    pub template_id: String,
    /// Title; `null` if the lab is no longer published.
    pub title: Option<String>,
    /// Students with a session that passed after the assignment was given.
    pub done: i32,
    /// Students with a session of the lab and none that counts as done.
    pub started: i32,
}

/// The class's progress per lesson.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClassProgress {
    /// Number of students.
    pub students: i32,
    /// The assigned lessons, by course.
    pub courses: Vec<CourseCounts>,
    /// The assigned labs (left out when `courseId` is given).
    pub labs: Vec<LabCount>,
}

/// Which part of the class's progress to return.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub struct ClassProgressQuery {
    /// Only this course (and no labs).
    pub course_id: Option<Uuid>,
}

fn count(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// The lessons a class has to do, by course, in the order the assignments were given.
fn assigned_lessons<'a>(
    rows: &[AssignmentRow],
    targets: &'a Targets,
) -> Vec<(&'a CourseInfo, Vec<&'a LessonInfo>)> {
    let mut order: Vec<Uuid> = Vec::new();
    let mut wanted: HashMap<Uuid, HashSet<Uuid>> = HashMap::new();
    let mut courses: HashMap<Uuid, &CourseInfo> = HashMap::new();
    for a in rows {
        let Some(course) = targets.course(a) else {
            continue;
        };
        courses.entry(course.id).or_insert_with(|| {
            order.push(course.id);
            course
        });
        wanted
            .entry(course.id)
            .or_default()
            .extend(targets.lessons(a));
    }
    order
        .into_iter()
        .filter_map(|id| {
            let course = courses.get(&id)?;
            let set = wanted.get(&id)?;
            let lessons = course
                .lessons
                .iter()
                .filter(|l| set.contains(&l.id))
                .collect();
            Some((*course, lessons))
        })
        .collect()
}

/// The lab assignments among `rows`, oldest first.
fn lab_rows(rows: &[AssignmentRow]) -> Vec<&AssignmentRow> {
    rows.iter()
        .filter(|a| a.kind().ok() == Some(TargetKind::Lab))
        .collect()
}

/// What `users` did in the lessons and labs a class has to do.
struct Work {
    lessons: HashMap<(Uuid, Uuid), LessonWork>,
    scores: HashMap<(Uuid, Uuid), i32>,
    labs: Vec<LabSessionWork>,
}

impl Work {
    /// The first pass of `user` in the lab of assignment `a` after it was given.
    fn lab_done(&self, user: Uuid, a: &AssignmentRow) -> Option<OffsetDateTime> {
        self.lab_sessions(user, a)
            .filter_map(|s| s.passed_at)
            .filter(|at| *at >= a.created_at)
            .min()
    }

    fn lab_sessions<'a>(
        &'a self,
        user: Uuid,
        a: &'a AssignmentRow,
    ) -> impl Iterator<Item = &'a LabSessionWork> {
        self.labs
            .iter()
            .filter(move |s| s.user_id == user && s.template_id == a.target_id)
    }

    fn lab_last(&self, user: Uuid, a: &AssignmentRow) -> Option<OffsetDateTime> {
        self.lab_sessions(user, a)
            .map(|s| s.passed_at.map_or(s.started_at, |p| p.max(s.started_at)))
            .max()
    }
}

impl ClassroomState {
    async fn work(
        &self,
        scope: &[(&CourseInfo, Vec<&LessonInfo>)],
        rows: &[AssignmentRow],
        users: &[Uuid],
    ) -> ApiResult<Work> {
        let lessons: Vec<Uuid> = scope
            .iter()
            .flat_map(|(_, lessons)| lessons.iter().map(|l| l.id))
            .collect();
        let quizzes: Vec<Uuid> = scope
            .iter()
            .flat_map(|(_, lessons)| lessons.iter().filter(|l| l.kind == "quiz").map(|l| l.id))
            .collect();
        let labs = lab_ids(rows);
        let mut work = Work {
            lessons: HashMap::new(),
            scores: HashMap::new(),
            labs: Vec::new(),
        };
        if users.is_empty() {
            return Ok(work);
        }
        if !lessons.is_empty() {
            work.lessons = self
                .work
                .lesson_work(users, &lessons)
                .await?
                .into_iter()
                .map(|w| ((w.user_id, w.lesson_id), w))
                .collect();
        }
        if !quizzes.is_empty() {
            work.scores = self
                .work
                .quiz_scores(users, &quizzes)
                .await?
                .into_iter()
                .map(|(user, lesson, score)| ((user, lesson), score))
                .collect();
        }
        if !labs.is_empty() {
            work.labs = self.completions.lab_sessions(users, &labs).await?;
        }
        Ok(work)
    }

    /// The assignments of a class, oldest first.
    async fn rows_of(&self, class: Uuid) -> ApiResult<Vec<AssignmentRow>> {
        let mut rows = self.db.assignments(class).await?;
        rows.sort_by_key(|a| (a.created_at, a.id));
        Ok(rows)
    }

    async fn class_overview(
        &self,
        class: &ClassRow,
        idle_days: i64,
        out: &mut TeacherOverview,
    ) -> anyhow::Result<()> {
        let rows = self.rows_of(class.id).await.map_err(into_anyhow)?;
        let members = self.db.members(class.id).await?;
        let mut students = Vec::new();
        for m in &members {
            if m.role()? == MemberRole::Student {
                students.push((m.user_id, m.joined_at));
            }
        }
        let ids: Vec<Uuid> = students.iter().map(|(id, _)| *id).collect();
        let targets = Targets::load(self.courses.as_ref(), &rows).await?;
        let progress = self
            .progress(&targets, &rows, &ids)
            .await
            .map_err(into_anyhow)?;
        out.classes.push(TaughtClass {
            id: class.id,
            name: class.name.clone(),
            students: count(ids.len()),
            average_progress: progress.average(&ids, &rows),
        });
        if ids.is_empty() || rows.is_empty() {
            return Ok(());
        }
        let now = OffsetDateTime::now_utc();
        let reference = |a: &AssignmentRow| -> anyhow::Result<AssignmentRef> {
            Ok(AssignmentRef {
                id: a.id,
                kind: a.kind()?,
                title: targets.title(a),
                due_at: a.due_at,
            })
        };
        for a in rows.iter().filter(|a| a.due_at.is_some_and(|d| d < now)) {
            let missing: Vec<Uuid> = ids
                .iter()
                .copied()
                .filter(|s| progress.cell(*s, a).1.is_none())
                .collect();
            if missing.is_empty() {
                continue;
            }
            out.overdue.push(OverdueAssignment {
                class_id: class.id,
                class_name: class.name.clone(),
                assignment: reference(a)?,
                allow_late: a.allow_late,
                students: count(ids.len()),
                missing,
            });
        }
        let last: HashMap<Uuid, OffsetDateTime> =
            self.work.last_activity(&ids).await?.into_iter().collect();
        for (student, joined_at) in &students {
            let open = rows
                .iter()
                .filter(|a| progress.cell(*student, a).1.is_none())
                .min_by_key(|a| (a.due_at.is_none(), a.due_at, a.created_at, a.id));
            let Some(open) = open else {
                continue;
            };
            let last_activity_at = last.get(student).copied();
            let days_idle = days_between(last_activity_at.unwrap_or(*joined_at), now);
            if days_idle < idle_days {
                continue;
            }
            out.stuck.push(StuckStudent {
                class_id: class.id,
                class_name: class.name.clone(),
                user_id: *student,
                last_activity_at,
                days_idle,
                assignment: Some(reference(open)?),
            });
        }
        Ok(())
    }
}

fn into_anyhow(error: ApiError) -> anyhow::Error {
    match error {
        ApiError::Internal(cause) => cause,
        other => anyhow::anyhow!("{other}"),
    }
}

#[async_trait::async_trait]
impl TeacherQueries for ClassroomState {
    async fn overview(&self, teacher: Uuid, idle_days: i64) -> anyhow::Result<TeacherOverview> {
        let mut out = TeacherOverview::default();
        for class in self.db.classes_taught_by(teacher).await? {
            self.class_overview(&class, idle_days, &mut out).await?;
        }
        out.overdue
            .sort_by_key(|o| (o.assignment.due_at, o.assignment.id));
        out.stuck
            .sort_by_key(|s| (std::cmp::Reverse(s.days_idle), s.class_id, s.user_id));
        Ok(out)
    }
}

/// One student's work in the class (teachers of the class, and administrators): the lessons and
/// labs the class has to do, with what the server checked. A teacher of another class gets 404.
#[utoipa::path(
    get, path = "/api/v1/classes/{id}/students/{user_id}/progress", tag = "classroom",
    operation_id = "class_student_progress",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Class id"),
        ("user_id" = Uuid, Path, description = "The student's user id"),
    ),
    responses(
        (status = 200, description = "The student's work", body = StudentProgress),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher of this class", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, not a member of it, or no such student in it", body = Problem, content_type = PROBLEM),
    )
)]
async fn student_progress(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath((id, student)): ApiPath<(Uuid, Uuid)>,
) -> ApiResult<Json<StudentProgress>> {
    let ctx = state.open(&user, id).await?;
    ctx.need_teacher()?;
    let member = state
        .db
        .member(id, student)
        .await?
        .filter(|m| m.role().ok() == Some(MemberRole::Student))
        .ok_or_else(|| ApiError::not_found(texts::student_not_found()))?;
    let rows = state.rows_of(id).await?;
    let targets = Targets::load(state.courses.as_ref(), &rows).await?;
    let scope = assigned_lessons(&rows, &targets);
    let users = [student];
    let work = state.work(&scope, &rows, &users).await?;
    let progress = state.progress(&targets, &rows, &users).await?;
    let names = state.names(&users).await?;
    let last = state
        .work
        .last_activity(&users)
        .await?
        .into_iter()
        .map(|(_, at)| at)
        .max();
    let courses = scope
        .iter()
        .map(|(course, lessons)| StudentCourse {
            course_id: course.id,
            title: course.title.clone(),
            slug: course.slug.clone(),
            lessons: lessons
                .iter()
                .map(|l| {
                    let w = work.lessons.get(&(student, l.id));
                    let completed_at = w.and_then(|w| w.completed_at);
                    StudentLesson {
                        lesson_id: l.id,
                        title: l.title.clone(),
                        slug: l.slug.clone(),
                        kind: l.kind.clone(),
                        done: completed_at.is_some(),
                        completed_at: opt_time(completed_at),
                        score_percent: work.scores.get(&(student, l.id)).copied(),
                        last_activity_at: w.map(|w| rfc3339(w.last_activity_at)),
                    }
                })
                .collect(),
        })
        .collect();
    let labs = lab_rows(&rows)
        .into_iter()
        .map(|a| {
            let passed = work.lab_done(student, a);
            StudentLab {
                template_id: a.target_id.clone(),
                title: targets.title(a),
                done: passed.is_some(),
                passed_at: opt_time(passed),
                last_activity_at: opt_time(work.lab_last(student, a)),
            }
        })
        .collect();
    let assignments = rows
        .iter()
        .map(|a| {
            let (status, at) = progress.cell(student, a);
            GradebookCell {
                assignment_id: a.id,
                status,
                completed_at: opt_time(at),
            }
        })
        .collect();
    Ok(Json(StudentProgress {
        student: ClassroomState::person(&names, student),
        joined_at: rfc3339(member.joined_at),
        last_activity_at: opt_time(last),
        progress_percent: progress.percent(student, &rows),
        courses,
        labs,
        assignments,
    }))
}

/// How far the class is with each lesson and lab it has to do (teachers of the class, and
/// administrators). A teacher of another class gets 404.
#[utoipa::path(
    get, path = "/api/v1/classes/{id}/progress", tag = "classroom",
    operation_id = "class_progress",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Class id"), ClassProgressQuery),
    responses(
        (status = 200, description = "Counts per lesson and lab", body = ClassProgress),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher of this class", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, or not a member", body = Problem, content_type = PROBLEM),
    )
)]
async fn class_progress(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(query): ApiQuery<ClassProgressQuery>,
) -> ApiResult<Json<ClassProgress>> {
    let ctx = state.open(&user, id).await?;
    ctx.need_teacher()?;
    let mut rows = state.rows_of(id).await?;
    if let Some(course) = query.course_id {
        rows.retain(|a| a.course_id == Some(course));
    }
    let targets = Targets::load(state.courses.as_ref(), &rows).await?;
    let scope = assigned_lessons(&rows, &targets);
    let students = state.db.students_of(id).await?;
    let work = state.work(&scope, &rows, &students).await?;
    let courses = scope
        .iter()
        .map(|(course, lessons)| CourseCounts {
            course_id: course.id,
            title: course.title.clone(),
            slug: course.slug.clone(),
            lessons: lessons
                .iter()
                .map(|l| {
                    let opened: Vec<&LessonWork> = students
                        .iter()
                        .filter_map(|s| work.lessons.get(&(*s, l.id)))
                        .collect();
                    let done = opened.iter().filter(|w| w.completed_at.is_some()).count();
                    let scores: Vec<i32> = students
                        .iter()
                        .filter_map(|s| work.scores.get(&(*s, l.id)).copied())
                        .collect();
                    let total: usize = scores
                        .iter()
                        .map(|s| usize::try_from(*s).unwrap_or(0))
                        .sum();
                    LessonCount {
                        lesson_id: l.id,
                        title: l.title.clone(),
                        slug: l.slug.clone(),
                        kind: l.kind.clone(),
                        done: count(done),
                        started: count(opened.len() - done),
                        average_score_percent: (!scores.is_empty())
                            .then(|| percent(total, scores.len() * 100)),
                    }
                })
                .collect(),
        })
        .collect();
    let labs = lab_rows(&rows)
        .into_iter()
        .map(|a| {
            let done = students
                .iter()
                .filter(|s| work.lab_done(**s, a).is_some())
                .count();
            let any = students
                .iter()
                .filter(|s| work.lab_sessions(**s, a).next().is_some())
                .count();
            LabCount {
                template_id: a.target_id.clone(),
                title: targets.title(a),
                done: count(done),
                started: count(any.saturating_sub(done)),
            }
        })
        .collect();
    Ok(Json(ClassProgress {
        students: count(students.len()),
        courses,
        labs,
    }))
}
