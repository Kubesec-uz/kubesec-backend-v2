//! Classroom routes (OpenAPI-annotated).
//!
//! Who may do what: a member reads the class; a teacher of the class manages it (code,
//! assignments, announcements, members); only the owner changes roles; an announcement is changed
//! by its author only and deleted by its author or an administrator; otherwise the admin realm
//! role may do everything in every class. Creating a class needs the realm role `teacher` (or admin).

use std::collections::HashMap;
use std::sync::Arc;

use accounts::app::AccountsQueries;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use platform::auth::{AdminUser, AuthUser};
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::pagination::{Page, PageQuery};
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::db::{
    AnnouncementRow, AssignmentRow, Audit, ClassChanges, ClassRow, FeedKey, MemberRow,
    NewAssignment, NewClass, PgClassroom,
};
use super::progress::{Targets, completion_times};
use crate::app::{Completions, CourseDirectory, StudentWork};
use crate::domain::{
    AssignmentStatus, FeedKind, MemberRole, TargetKind, assignment_status, csv_field,
    is_code_shaped, normalize_code, percent,
};
use crate::texts;

const PROBLEM: &str = "application/problem+json";

/// Settings of the classroom routes.
#[derive(Debug, Clone)]
pub struct ClassroomSettings {
    /// Public web origin (`KUBESEC_PUBLIC_WEB_URL`), for invite links.
    pub public_web_url: String,
    /// Prefix of Redis keys.
    pub redis_prefix: String,
    /// The realm role of administrators.
    pub admin_role: String,
}

/// Wrong join codes allowed per user and window.
const WRONG_CODES_MAX: i64 = 10;
/// The window, in seconds.
const WRONG_CODES_WINDOW_SECS: u64 = 600;
/// Realm role that may create classes.
const TEACHER_ROLE: &str = "teacher";

/// State of the classroom routes.
#[derive(Clone)]
pub struct ClassroomState {
    pub(super) db: PgClassroom,
    pub(super) accounts: Arc<dyn AccountsQueries>,
    pub(super) courses: Arc<dyn CourseDirectory>,
    pub(super) completions: Arc<dyn Completions>,
    pub(super) work: Arc<dyn StudentWork>,
    redis: redis::aio::ConnectionManager,
    settings: ClassroomSettings,
}

impl std::fmt::Debug for ClassroomState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClassroomState").finish_non_exhaustive()
    }
}

impl ClassroomState {
    /// State over storage, the members' names (accounts), course and lab facts, verified
    /// completions and the students' work (ports), Redis (wrong-code limit) and settings.
    pub fn new(
        db: PgClassroom,
        accounts: Arc<dyn AccountsQueries>,
        courses: Arc<dyn CourseDirectory>,
        completions: Arc<dyn Completions>,
        work: Arc<dyn StudentWork>,
        redis: redis::aio::ConnectionManager,
        settings: ClassroomSettings,
    ) -> Self {
        Self {
            db,
            accounts,
            courses,
            completions,
            work,
            redis,
            settings,
        }
    }
}

/// The routes' view of one class: the row and the caller's place in it.
pub(super) struct Ctx {
    pub(super) class: ClassRow,
    pub(super) role: Option<MemberRole>,
    pub(super) admin: bool,
}

impl Ctx {
    fn teacher(&self) -> bool {
        self.admin || self.role == Some(MemberRole::Teacher)
    }

    fn owner(&self, user: &AuthUser) -> bool {
        self.admin || self.class.owner_id == user.id
    }

    pub(super) fn need_teacher(&self) -> ApiResult<()> {
        if self.teacher() {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
    }

    fn need_owner(&self, user: &AuthUser) -> ApiResult<()> {
        if self.owner(user) {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
    }

    fn need_active(&self) -> ApiResult<()> {
        if self.class.archived_at.is_some() {
            Err(ApiError::Conflict(texts::class_archived()))
        } else {
            Ok(())
        }
    }
}

fn no_class() -> ApiError {
    ApiError::not_found(texts::class_not_found())
}

pub(super) fn opt_time(at: Option<OffsetDateTime>) -> Option<String> {
    at.map(rfc3339)
}

fn clean(field: &str, value: Option<String>, max: usize) -> ApiResult<Option<String>> {
    match value {
        None => Ok(None),
        Some(v) => {
            let v = platform::input::optional_text(field, &v, max)?;
            Ok((!v.is_empty()).then_some(v))
        }
    }
}

fn clean_patch(
    field: &str,
    value: Option<Option<String>>,
    max: usize,
) -> ApiResult<Option<Option<String>>> {
    match value {
        None => Ok(None),
        Some(inner) => Ok(Some(clean(field, inner, max)?)),
    }
}

fn expiry(days: Option<i32>) -> ApiResult<Option<OffsetDateTime>> {
    days.map(|d| {
        platform::input::range("expiresInDays", d, 1, 365)
            .map(|d| OffsetDateTime::now_utc() + time::Duration::days(i64::from(d)))
    })
    .transpose()
}

/// Completions and statuses of some students over some assignments.
pub(super) struct Progress {
    done: HashMap<(Uuid, Uuid), OffsetDateTime>,
    now: OffsetDateTime,
}

impl Progress {
    pub(super) fn cell(
        &self,
        user: Uuid,
        a: &AssignmentRow,
    ) -> (AssignmentStatus, Option<OffsetDateTime>) {
        let at = self.done.get(&(user, a.id)).copied();
        (assignment_status(at, a.due_at, a.allow_late, self.now), at)
    }

    pub(super) fn percent(&self, user: Uuid, rows: &[AssignmentRow]) -> i32 {
        let completed = rows
            .iter()
            .filter(|a| self.cell(user, a).0.is_completed())
            .count();
        percent(completed, rows.len())
    }

    pub(super) fn average(&self, users: &[Uuid], rows: &[AssignmentRow]) -> i32 {
        if users.is_empty() {
            return 0;
        }
        let total: i64 = users
            .iter()
            .map(|u| i64::from(self.percent(*u, rows)))
            .sum();
        let n = i64::try_from(users.len()).unwrap_or(i64::MAX);
        i32::try_from((total * 2 + n) / (n * 2)).unwrap_or(100)
    }
}

impl ClassroomState {
    fn is_admin(&self, user: &AuthUser) -> bool {
        !self.settings.admin_role.is_empty() && user.has_role(&self.settings.admin_role)
    }

    /// The class for a member or an administrator; anyone else gets 404.
    pub(super) async fn open(&self, user: &AuthUser, id: Uuid) -> ApiResult<Ctx> {
        let class = self.db.class(id).await?.ok_or_else(no_class)?;
        let role = self.db.member_role(id, user.id).await?;
        let admin = self.is_admin(user);
        if role.is_none() && !admin {
            return Err(no_class());
        }
        Ok(Ctx { class, role, admin })
    }

    pub(super) async fn names(&self, ids: &[Uuid]) -> ApiResult<HashMap<Uuid, String>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        Ok(self
            .accounts
            .profiles(ids)
            .await?
            .into_iter()
            .map(|p| (p.id, p.display_name))
            .collect())
    }

    pub(super) fn person(names: &HashMap<Uuid, String>, id: Uuid) -> ClassPerson {
        ClassPerson {
            id,
            name: names.get(&id).cloned(),
        }
    }

    pub(super) async fn progress(
        &self,
        targets: &Targets,
        rows: &[AssignmentRow],
        users: &[Uuid],
    ) -> ApiResult<Progress> {
        Ok(Progress {
            done: completion_times(self.completions.as_ref(), targets, rows, users).await?,
            now: OffsetDateTime::now_utc(),
        })
    }

    fn join_code(&self, class: &ClassRow) -> Option<JoinCode> {
        let code = class.live_code()?;
        let web = self.settings.public_web_url.trim_end_matches('/');
        Some(JoinCode {
            code: code.to_owned(),
            invite_url: format!("{web}/join/{code}"),
            expires_at: opt_time(class.code_expires_at),
        })
    }

    async fn detail(&self, ctx: &Ctx, user: &AuthUser) -> ApiResult<ClassDetail> {
        let class = &ctx.class;
        let members = self.db.members(class.id).await?;
        let mut students = Vec::new();
        let mut co_teachers = Vec::new();
        for m in &members {
            match m.role()? {
                MemberRole::Student => students.push(m.user_id),
                MemberRole::Teacher if m.user_id != class.owner_id => co_teachers.push(m.user_id),
                MemberRole::Teacher => {}
            }
        }
        let mut ids = co_teachers.clone();
        ids.push(class.owner_id);
        let names = self.names(&ids).await?;
        let (mut mine, mut average) = (None, None);
        let show_mine = ctx.role == Some(MemberRole::Student);
        let show_average = ctx.teacher();
        if show_mine || show_average {
            let rows = self.db.assignments(class.id).await?;
            let targets = Targets::load(self.courses.as_ref(), &rows).await?;
            let progress = self.progress(&targets, &rows, &students).await?;
            if show_mine {
                let own = self.progress(&targets, &rows, &[user.id]).await?;
                mine = Some(own.percent(user.id, &rows));
            }
            if show_average {
                average = Some(progress.average(&students, &rows));
            }
        }
        let state_join_code = self.join_code(class);
        Ok(ClassDetail {
            id: class.id,
            name: class.name.clone(),
            description: class.description.clone(),
            subject: class.subject.clone(),
            group: class.group_label.clone(),
            role: ctx.role,
            owner: Self::person(&names, class.owner_id),
            co_teachers: co_teachers
                .iter()
                .map(|id| Self::person(&names, *id))
                .collect(),
            students: i32::try_from(students.len()).unwrap_or(i32::MAX),
            join_code: state_join_code,
            my_progress_percent: mine,
            average_progress_percent: average,
            archived_at: opt_time(class.archived_at),
            created_at: rfc3339(class.created_at),
        })
    }

    fn wrong_codes_key(&self, user: Uuid) -> String {
        format!(
            "{}:classroom:wrong-codes:{user}",
            self.settings.redis_prefix
        )
    }

    /// Finds the class of a typed code. Wrong codes are counted per user; after ten in ten
    /// minutes every attempt gets 429 until the window ends.
    async fn class_of_code(&self, user: Uuid, typed: &str) -> ApiResult<ClassRow> {
        let key = self.wrong_codes_key(user);
        let mut redis = self.redis.clone();
        let wrong: Option<i64> = redis::cmd("GET")
            .arg(&key)
            .query_async(&mut redis)
            .await
            .map_err(anyhow::Error::from)?;
        if wrong.unwrap_or(0) >= WRONG_CODES_MAX {
            return Err(ApiError::TooManyRequests);
        }
        let code = normalize_code(typed);
        let found = if is_code_shaped(&code) {
            self.db.class_by_code(&code).await?
        } else {
            None
        };
        match found {
            Some(class) => Ok(class),
            None => {
                let _: () = redis::cmd("SET")
                    .arg(&key)
                    .arg(0)
                    .arg("EX")
                    .arg(WRONG_CODES_WINDOW_SECS)
                    .arg("NX")
                    .query_async(&mut redis)
                    .await
                    .map_err(anyhow::Error::from)?;
                let _: i64 = redis::cmd("INCR")
                    .arg(&key)
                    .query_async(&mut redis)
                    .await
                    .map_err(anyhow::Error::from)?;
                Err(ApiError::not_found(texts::class_code_not_found()))
            }
        }
    }

    async fn assignment_view(
        &self,
        ctx: &Ctx,
        user: &AuthUser,
        rows: &[AssignmentRow],
    ) -> ApiResult<Vec<Assignment>> {
        let targets = Targets::load(self.courses.as_ref(), rows).await?;
        let students: Vec<Uuid> = if ctx.role == Some(MemberRole::Student) {
            vec![user.id]
        } else {
            self.db.students_of(ctx.class.id).await?
        };
        let progress = self.progress(&targets, rows, &students).await?;
        rows.iter()
            .map(|a| {
                let (my_status, completed_at, completed_count) =
                    if ctx.role == Some(MemberRole::Student) {
                        let (status, at) = progress.cell(user.id, a);
                        (Some(status), opt_time(at), None)
                    } else {
                        let n = students
                            .iter()
                            .filter(|s| progress.cell(**s, a).0.is_completed())
                            .count();
                        (None, None, Some(i32::try_from(n).unwrap_or(i32::MAX)))
                    };
                Ok(Assignment {
                    id: a.id,
                    class_id: a.class_id,
                    target: targets.target(a)?,
                    due_at: opt_time(a.due_at),
                    allow_late: a.allow_late,
                    created_at: rfc3339(a.created_at),
                    my_status,
                    completed_at,
                    completed_count,
                })
            })
            .collect()
    }

    async fn cards(&self, user: &AuthUser, rows: Vec<ClassRow>) -> ApiResult<Vec<ClassCard>> {
        let ids: Vec<Uuid> = rows.iter().map(|c| c.id).collect();
        let roles: HashMap<Uuid, MemberRole> = self
            .db
            .roles_of(user.id)
            .await?
            .into_iter()
            .collect::<HashMap<_, _>>();
        let counts: HashMap<Uuid, i64> = self.db.student_counts(&ids).await?.into_iter().collect();
        let owners: Vec<Uuid> = rows.iter().map(|c| c.owner_id).collect();
        let names = self.names(&owners).await?;
        let all = self.db.assignments_of(&ids).await?;
        let now = OffsetDateTime::now_utc();
        let mut cards = Vec::with_capacity(rows.len());
        for class in rows {
            let role = roles.get(&class.id).copied();
            let mine: Vec<AssignmentRow> = all
                .iter()
                .filter(|a| a.class_id == class.id)
                .cloned()
                .collect();
            let targets = Targets::load(self.courses.as_ref(), &mine).await?;
            let as_student = role == Some(MemberRole::Student);
            let users = if as_student {
                vec![user.id]
            } else {
                self.db.students_of(class.id).await?
            };
            let progress = self.progress(&targets, &mine, &users).await?;
            let progress_percent = if as_student {
                progress.percent(user.id, &mine)
            } else {
                progress.average(&users, &mine)
            };
            let next = mine
                .iter()
                .filter(|a| a.due_at.is_some_and(|d| d >= now))
                .filter(|a| !as_student || !progress.cell(user.id, a).0.is_completed())
                .filter(|_| class.archived_at.is_none())
                .min_by_key(|a| a.due_at);
            let next_deadline = match next {
                Some(a) => match (targets.title(a), a.due_at) {
                    (Some(title), Some(due)) => Some(NextDeadline {
                        assignment_id: a.id,
                        title,
                        kind: a.kind()?,
                        lesson_kind: targets.lesson_kind(a),
                        due_at: rfc3339(due),
                    }),
                    _ => None,
                },
                None => None,
            };
            cards.push(ClassCard {
                id: class.id,
                name: class.name.clone(),
                subject: class.subject.clone(),
                group: class.group_label.clone(),
                role,
                owner: Self::person(&names, class.owner_id),
                students: i32::try_from(counts.get(&class.id).copied().unwrap_or(0))
                    .unwrap_or(i32::MAX),
                progress_percent,
                next_deadline,
                archived_at: opt_time(class.archived_at),
            });
        }
        Ok(cards)
    }

    async fn announcement_view(&self, rows: Vec<AnnouncementRow>) -> ApiResult<Vec<Announcement>> {
        let authors: Vec<Uuid> = rows.iter().map(|r| r.author_id).collect();
        let names = self.names(&authors).await?;
        Ok(rows
            .into_iter()
            .map(|r| Announcement {
                id: r.id,
                class_id: r.class_id,
                author: Self::person(&names, r.author_id),
                body: r.body,
                created_at: rfc3339(r.created_at),
                edited_at: opt_time(r.edited_at),
            })
            .collect())
    }

    async fn member_view(
        &self,
        class: &ClassRow,
        rows: Vec<MemberRow>,
    ) -> ApiResult<Vec<ClassMember>> {
        let ids: Vec<Uuid> = rows.iter().map(|m| m.user_id).collect();
        let names = self.names(&ids).await?;
        let mut out = Vec::with_capacity(rows.len());
        for m in rows {
            out.push(ClassMember {
                user_id: m.user_id,
                name: names.get(&m.user_id).cloned(),
                role: m.role()?,
                owner: m.user_id == class.owner_id,
                joined_at: rfc3339(m.joined_at),
            });
        }
        out.sort_by(|a, b| {
            let rank = |m: &ClassMember| (m.role != MemberRole::Teacher, !m.owner);
            rank(a).cmp(&rank(b)).then_with(|| {
                a.name
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .cmp(&b.name.as_deref().unwrap_or("").to_lowercase())
                    .then(a.user_id.cmp(&b.user_id))
            })
        });
        Ok(out)
    }

    async fn gradebook_of(&self, class: &ClassRow) -> ApiResult<Gradebook> {
        let mut rows = self.db.assignments(class.id).await?;
        rows.sort_by_key(|a| (a.created_at, a.id));
        let targets = Targets::load(self.courses.as_ref(), &rows).await?;
        let students = self.db.students_of(class.id).await?;
        let names = self.names(&students).await?;
        let progress = self.progress(&targets, &rows, &students).await?;
        let columns = rows
            .iter()
            .map(|a| {
                Ok(GradebookColumn {
                    assignment_id: a.id,
                    target: targets.target(a)?,
                    due_at: opt_time(a.due_at),
                })
            })
            .collect::<ApiResult<Vec<_>>>()?;
        let mut completed = 0usize;
        let mut out = Vec::with_capacity(students.len());
        for student in &students {
            let cells = rows
                .iter()
                .map(|a| {
                    let (status, at) = progress.cell(*student, a);
                    if status.is_completed() {
                        completed += 1;
                    }
                    GradebookCell {
                        assignment_id: a.id,
                        status,
                        completed_at: opt_time(at),
                    }
                })
                .collect();
            out.push(GradebookRow {
                user_id: *student,
                name: names.get(student).cloned(),
                progress_percent: progress.percent(*student, &rows),
                cells,
            });
        }
        out.sort_by(|a, b| {
            let key = |r: &GradebookRow| r.name.as_deref().unwrap_or("").to_lowercase();
            key(a).cmp(&key(b)).then(a.user_id.cmp(&b.user_id))
        });
        let n = |x: usize| i32::try_from(x).unwrap_or(i32::MAX);
        Ok(Gradebook {
            columns,
            summary: GradebookSummary {
                students: n(students.len()),
                average_percent: progress.average(&students, &rows),
                completed: n(completed),
                expected: n(students.len() * rows.len()),
            },
            rows: out,
        })
    }
}

/// The classroom routes.
pub fn router() -> OpenApiRouter<ClassroomState> {
    OpenApiRouter::new()
        .routes(routes!(my_classes))
        .routes(routes!(all_classes, create_class))
        .routes(routes!(join_class))
        .routes(routes!(preview_code))
        .routes(routes!(get_class, update_class))
        .routes(routes!(archive_class))
        .routes(routes!(restore_class))
        .routes(routes!(rotate_code))
        .routes(routes!(members))
        .routes(routes!(change_role))
        .routes(routes!(remove_member))
        .routes(routes!(leave_class))
        .routes(routes!(assignments, create_assignment))
        .routes(routes!(update_assignment, delete_assignment))
        .routes(routes!(feed))
        .routes(routes!(post_announcement))
        .routes(routes!(edit_announcement, delete_announcement))
        .routes(routes!(gradebook))
        .routes(routes!(gradebook_csv))
        .merge(super::teacher::router())
}

// ---------------------------------------------------------------------------------------------
// Schemas

/// A person shown in a class.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClassPerson {
    /// User id.
    pub id: Uuid,
    /// Display name; `null` if the profile is gone.
    pub name: Option<String>,
}

/// The next deadline of a class for the caller.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NextDeadline {
    /// Assignment id.
    pub assignment_id: Uuid,
    /// Title of the course, lesson or lab.
    pub title: String,
    /// Course, lesson, quiz or lab.
    pub kind: TargetKind,
    /// The lesson's kind (`video`, `text`, `lab`, `quiz`); `null` for a course or a lab.
    pub lesson_kind: Option<String>,
    /// Deadline (RFC 3339).
    pub due_at: String,
}

/// A class in a list ("Sinfxonalarim").
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClassCard {
    /// Id.
    pub id: Uuid,
    /// Name.
    pub name: String,
    /// Subject line shown above the name, e.g. "Kubernetes xavfsizligi".
    pub subject: Option<String>,
    /// Group label, e.g. "KS-24".
    pub group: Option<String>,
    /// The caller's role; `null` for an administrator who is not a member.
    pub role: Option<MemberRole>,
    /// The owner (teacher).
    pub owner: ClassPerson,
    /// Number of students.
    pub students: i32,
    /// Student: own progress; teacher or administrator: the class average (0–100).
    pub progress_percent: i32,
    /// The nearest deadline still open for the caller (students), or of the class (teachers).
    pub next_deadline: Option<NextDeadline>,
    /// When it was archived (RFC 3339); `null` while active.
    pub archived_at: Option<String>,
}

/// The join code of a class and the invite link that carries it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct JoinCode {
    /// The code, upper case (input is case-insensitive).
    pub code: String,
    /// The invite link, `<web>/join/<code>`.
    pub invite_url: String,
    /// When the code stops working (RFC 3339); `null` for never.
    pub expires_at: Option<String>,
}

/// A class page's header and the caller's place in it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClassDetail {
    /// Id.
    pub id: Uuid,
    /// Name.
    pub name: String,
    /// Description.
    pub description: Option<String>,
    /// Subject line.
    pub subject: Option<String>,
    /// Group label.
    pub group: Option<String>,
    /// The caller's role; `null` for an administrator who is not a member.
    pub role: Option<MemberRole>,
    /// The owner.
    pub owner: ClassPerson,
    /// Co-teachers (the owner not included).
    pub co_teachers: Vec<ClassPerson>,
    /// Number of students.
    pub students: i32,
    /// The join code; `null` when there is none (rotated away or expired and not renewed).
    pub join_code: Option<JoinCode>,
    /// Student: own progress (0–100); `null` for others.
    pub my_progress_percent: Option<i32>,
    /// Teacher or administrator: the class average (0–100); `null` for students.
    pub average_progress_percent: Option<i32>,
    /// When it was archived (RFC 3339).
    pub archived_at: Option<String>,
    /// When it was created (RFC 3339).
    pub created_at: String,
}

/// What a join code leads to, shown before joining (the invite link page).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClassPreview {
    /// Class id.
    pub id: Uuid,
    /// Name.
    pub name: String,
    /// The owner's display name.
    pub owner_name: Option<String>,
    /// Number of students.
    pub students: i32,
    /// Whether the caller is already a member.
    pub member: bool,
}

/// A new class. The caller becomes its owner; a join code is made at once.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClassDraft {
    /// 1–120 characters.
    pub name: String,
    /// Up to 2000 characters.
    #[serde(default)]
    pub description: Option<String>,
    /// Up to 80 characters.
    #[serde(default)]
    pub subject: Option<String>,
    /// Up to 40 characters.
    #[serde(default)]
    pub group: Option<String>,
    /// Days until the first code expires, 1–365; absent or `null` for never.
    #[serde(default)]
    #[schema(minimum = 1, maximum = 365)]
    pub code_expires_in_days: Option<i32>,
}

/// Changes to a class: absent keeps, `null` clears (not the name).
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClassPatch {
    /// 1–120 characters.
    pub name: Option<String>,
    /// Up to 2000 characters.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<String>)]
    pub description: Option<Option<String>>,
    /// Up to 80 characters.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<String>)]
    pub subject: Option<Option<String>>,
    /// Up to 40 characters.
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<String>)]
    pub group: Option<Option<String>>,
}

/// Joining by code.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JoinRequest {
    /// The code, any case; spaces and dashes are ignored.
    pub code: String,
}

/// A new join code (the old one stops working at once).
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CodeRotation {
    /// Days until it expires, 1–365; absent or `null` for never.
    #[serde(default)]
    #[schema(minimum = 1, maximum = 365)]
    pub expires_in_days: Option<i32>,
}

/// A member of a class.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClassMember {
    /// User id.
    pub user_id: Uuid,
    /// Display name.
    pub name: Option<String>,
    /// Role.
    pub role: MemberRole,
    /// Whether this is the owner.
    pub owner: bool,
    /// When they joined (RFC 3339).
    pub joined_at: String,
}

/// A role change (owner only; the owner's own role cannot change).
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RoleChange {
    /// The new role. A co-teacher must have the realm role `teacher`.
    pub role: MemberRole,
}

/// What an assignment points at.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AssignmentTarget {
    /// Course, lesson, quiz (a quiz lesson) or lab (a lab of the catalogue).
    pub kind: TargetKind,
    /// The course id or the lesson id (UUIDs); for a lab its template id, e.g.
    /// `netpol-default-deny` (the lab's page is `/labs/<id>`).
    pub id: String,
    /// The course (for a lesson or quiz: its course); `null` for a lab.
    pub course_id: Option<Uuid>,
    /// Title of the course, lesson or lab; `null` if it was deleted (a lab: no longer
    /// published).
    pub title: Option<String>,
    /// For a lesson or quiz: the course title.
    pub course_title: Option<String>,
    /// For a lesson or quiz: `video`, `text`, `lab` or `quiz`.
    pub lesson_kind: Option<String>,
    /// The course's slug, for links (`/learn/<courseSlug>`); `null` for a lab, or if the course
    /// was deleted.
    pub course_slug: Option<String>,
    /// For a lesson or quiz: its slug (`/learn/<courseSlug>/<lessonSlug>`); `null` for a course
    /// or lab, or if the lesson was deleted.
    pub lesson_slug: Option<String>,
}

/// An assignment of a class.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Assignment {
    /// Id.
    pub id: Uuid,
    /// Class id.
    pub class_id: Uuid,
    /// The course or lesson.
    pub target: AssignmentTarget,
    /// Deadline (RFC 3339); `null` for none.
    pub due_at: Option<String>,
    /// Whether completing after the deadline still counts (as `late`).
    pub allow_late: bool,
    /// When it was given (RFC 3339).
    pub created_at: String,
    /// Student: where the caller is with it; `null` for teachers.
    pub my_status: Option<AssignmentStatus>,
    /// Student: when the caller completed it (RFC 3339).
    pub completed_at: Option<String>,
    /// Teacher: students who completed it (`done` or `late`); `null` for students.
    pub completed_count: Option<i32>,
}

/// A new assignment.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AssignmentDraft {
    /// Course, lesson, quiz or lab.
    pub kind: TargetKind,
    /// The id of a published course, of a lesson of one (`quiz`: a quiz lesson), or of a
    /// published lab template.
    pub target_id: String,
    /// Deadline (RFC 3339, in the future); absent or `null` for none.
    #[serde(default, with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub due_at: Option<OffsetDateTime>,
    /// Default `true`.
    #[serde(default = "yes")]
    pub allow_late: bool,
}

fn yes() -> bool {
    true
}

/// Changes to an assignment: absent keeps, `null` clears the deadline.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AssignmentPatch {
    /// Deadline (RFC 3339).
    #[serde(default, deserialize_with = "platform::patch::double_option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub due_at: Option<Option<String>>,
    /// Late work allowed.
    pub allow_late: Option<bool>,
}

/// A teacher's announcement.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Announcement {
    /// Id.
    pub id: Uuid,
    /// Class id.
    pub class_id: Uuid,
    /// The teacher who wrote it.
    pub author: ClassPerson,
    /// Plain text, 1–4000 characters (line breaks kept).
    pub body: String,
    /// When it was posted (RFC 3339).
    pub created_at: String,
    /// When its author last changed the text (RFC 3339); `null` if never.
    pub edited_at: Option<String>,
}

/// A new announcement, or the new text of one.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnnouncementDraft {
    /// Plain text, 1–4000 characters.
    pub body: String,
}

/// One item of the class feed, newest first. Live lessons are not in it: the page adds them from
/// `GET /api/v1/live?classId=`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FeedItem {
    /// Id of the announcement or assignment.
    pub id: Uuid,
    /// What it is.
    pub kind: FeedKind,
    /// When (RFC 3339).
    pub created_at: String,
    /// Set for `announcement`.
    pub announcement: Option<Announcement>,
    /// Set for `assignment`.
    pub assignment: Option<Assignment>,
}

/// One page of the feed.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FeedPage {
    /// Items, newest first.
    pub items: Vec<FeedItem>,
    /// Cursor of the next page; `null` at the end.
    pub next_cursor: Option<String>,
}

/// A column of the gradebook.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GradebookColumn {
    /// Assignment id.
    pub assignment_id: Uuid,
    /// The course or lesson.
    pub target: AssignmentTarget,
    /// Deadline (RFC 3339).
    pub due_at: Option<String>,
}

/// One student's cell.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GradebookCell {
    /// Assignment id.
    pub assignment_id: Uuid,
    /// Status.
    pub status: AssignmentStatus,
    /// When it was completed (RFC 3339).
    pub completed_at: Option<String>,
}

/// One student's row.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GradebookRow {
    /// User id.
    pub user_id: Uuid,
    /// Display name.
    pub name: Option<String>,
    /// Share of assignments `done` or `late` (0–100).
    pub progress_percent: i32,
    /// One cell per column, in column order.
    pub cells: Vec<GradebookCell>,
}

/// Numbers above the gradebook.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GradebookSummary {
    /// Students.
    pub students: i32,
    /// Average progress (0–100).
    pub average_percent: i32,
    /// Completed cells (`done` or `late`).
    pub completed: i32,
    /// All cells (students × assignments).
    pub expected: i32,
}

/// The progress of every student of a class, from verified completions only.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Gradebook {
    /// Assignments, oldest first.
    pub columns: Vec<GradebookColumn>,
    /// Students by name.
    pub rows: Vec<GradebookRow>,
    /// Totals.
    pub summary: GradebookSummary,
}

/// Which classes to list.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub struct ClassListQuery {
    /// `true`: archived classes only; default `false`: active ones.
    pub archived: Option<bool>,
}

// ---------------------------------------------------------------------------------------------
// Classes

/// The caller's classes ("Sinfxonalarim").
#[utoipa::path(
    get, path = "/api/v1/me/classes", tag = "classroom", operation_id = "list_my_classes",
    security(("bearer" = [])),
    params(ClassListQuery),
    responses(
        (status = 200, description = "Classes, newest first", body = Vec<ClassCard>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
async fn my_classes(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiQuery(query): ApiQuery<ClassListQuery>,
) -> ApiResult<Json<Vec<ClassCard>>> {
    let rows = state
        .db
        .classes_of_member(user.id, query.archived.unwrap_or(false))
        .await?;
    Ok(Json(state.cards(&user, rows).await?))
}

/// Every class (administrators).
#[utoipa::path(
    get, path = "/api/v1/classes", tag = "classroom", operation_id = "list_all_classes",
    security(("bearer" = [])),
    params(ClassListQuery),
    responses(
        (status = 200, description = "Classes, newest first", body = Vec<ClassCard>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
async fn all_classes(
    State(state): State<ClassroomState>,
    AdminUser(user): AdminUser,
    ApiQuery(query): ApiQuery<ClassListQuery>,
) -> ApiResult<Json<Vec<ClassCard>>> {
    let rows = state
        .db
        .all_classes(query.archived.unwrap_or(false))
        .await?;
    Ok(Json(state.cards(&user, rows).await?))
}

/// Creates a class owned by the caller (realm role `teacher` or admin).
#[utoipa::path(
    post, path = "/api/v1/classes", tag = "classroom", operation_id = "create_class",
    security(("bearer" = [])),
    request_body = ClassDraft,
    responses(
        (status = 201, description = "Created", body = ClassDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
async fn create_class(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiJson(draft): ApiJson<ClassDraft>,
) -> ApiResult<(StatusCode, Json<ClassDetail>)> {
    if !(state.is_admin(&user) || user.has_role(TEACHER_ROLE)) {
        return Err(ApiError::Forbidden);
    }
    let new = NewClass {
        name: platform::input::text("name", &draft.name, 120)?,
        description: clean("description", draft.description, 2000)?,
        subject: clean("subject", draft.subject, 80)?,
        group: clean("group", draft.group, 40)?,
        code_expires_at: expiry(draft.code_expires_in_days)?,
    };
    let class = state.db.create_class(user.id, &new).await?;
    let ctx = Ctx {
        class,
        role: Some(MemberRole::Teacher),
        admin: state.is_admin(&user),
    };
    Ok((StatusCode::CREATED, Json(state.detail(&ctx, &user).await?)))
}

/// Joins a class by code as a student. Joining again changes nothing.
#[utoipa::path(
    post, path = "/api/v1/classes/join", tag = "classroom", operation_id = "join_class",
    security(("bearer" = [])),
    request_body = JoinRequest,
    responses(
        (status = 200, description = "Joined, or already a member", body = ClassDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No class has this code, or it expired", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The class is archived", body = Problem, content_type = PROBLEM),
        (status = 429, description = "Too many wrong codes", body = Problem, content_type = PROBLEM),
    )
)]
async fn join_class(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiJson(body): ApiJson<JoinRequest>,
) -> ApiResult<Json<ClassDetail>> {
    let class = state.class_of_code(user.id, &body.code).await?;
    if class.archived_at.is_some() {
        return Err(ApiError::Conflict(texts::class_archived()));
    }
    state.db.join(class.id, user.id).await?;
    let ctx = state.open(&user, class.id).await?;
    Ok(Json(state.detail(&ctx, &user).await?))
}

/// What a code leads to, before joining (invite link page).
#[utoipa::path(
    get, path = "/api/v1/classes/join/{code}", tag = "classroom", operation_id = "preview_class_code",
    security(("bearer" = [])),
    params(("code" = String, Path, description = "Join code, any case")),
    responses(
        (status = 200, description = "The class", body = ClassPreview),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No class has this code, or it expired", body = Problem, content_type = PROBLEM),
        (status = 429, description = "Too many wrong codes", body = Problem, content_type = PROBLEM),
    )
)]
async fn preview_code(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath(code): ApiPath<String>,
) -> ApiResult<Json<ClassPreview>> {
    let class = state.class_of_code(user.id, &code).await?;
    if class.archived_at.is_some() {
        return Err(ApiError::not_found(texts::class_code_not_found()));
    }
    let owner = state.names(&[class.owner_id]).await?;
    let students = state.db.students_of(class.id).await?;
    let member = state.db.member_role(class.id, user.id).await?.is_some();
    Ok(Json(ClassPreview {
        id: class.id,
        name: class.name,
        owner_name: owner.get(&class.owner_id).cloned(),
        students: i32::try_from(students.len()).unwrap_or(i32::MAX),
        member,
    }))
}

/// A class (members and administrators).
#[utoipa::path(
    get, path = "/api/v1/classes/{id}", tag = "classroom", operation_id = "get_class",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Class id")),
    responses(
        (status = 200, description = "The class", body = ClassDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, or not a member", body = Problem, content_type = PROBLEM),
    )
)]
async fn get_class(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<ClassDetail>> {
    let ctx = state.open(&user, id).await?;
    Ok(Json(state.detail(&ctx, &user).await?))
}

/// Changes a class (its teachers).
#[utoipa::path(
    patch, path = "/api/v1/classes/{id}", tag = "classroom", operation_id = "update_class",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Class id")),
    request_body = ClassPatch,
    responses(
        (status = 200, description = "Changed", body = ClassDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher of this class", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, or not a member", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
async fn update_class(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(patch): ApiJson<ClassPatch>,
) -> ApiResult<Json<ClassDetail>> {
    let ctx = state.open(&user, id).await?;
    ctx.need_teacher()?;
    let changes = ClassChanges {
        name: patch
            .name
            .map(|n| platform::input::text("name", &n, 120))
            .transpose()?,
        description: clean_patch("description", patch.description, 2000)?,
        subject: clean_patch("subject", patch.subject, 80)?,
        group: clean_patch("group", patch.group, 40)?,
    };
    let class = state
        .db
        .update_class(id, &changes)
        .await?
        .ok_or_else(no_class)?;
    let ctx = Ctx { class, ..ctx };
    Ok(Json(state.detail(&ctx, &user).await?))
}

/// Archives a class (owner or administrator): read-only for everyone, code stops working.
#[utoipa::path(
    post, path = "/api/v1/classes/{id}/archive", tag = "classroom", operation_id = "archive_class",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Class id")),
    responses(
        (status = 200, description = "Archived (or was already)", body = ClassDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not the owner", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, or not a member", body = Problem, content_type = PROBLEM),
    )
)]
async fn archive_class(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<ClassDetail>> {
    let ctx = state.open(&user, id).await?;
    ctx.need_owner(&user)?;
    state.db.set_archived(id, true).await?;
    let class = state.db.class(id).await?.ok_or_else(no_class)?;
    let ctx = Ctx { class, ..ctx };
    Ok(Json(state.detail(&ctx, &user).await?))
}

/// Brings an archived class back (owner or administrator).
#[utoipa::path(
    post, path = "/api/v1/classes/{id}/restore", tag = "classroom", operation_id = "restore_class",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Class id")),
    responses(
        (status = 200, description = "Active again (or was already)", body = ClassDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not the owner", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, or not a member", body = Problem, content_type = PROBLEM),
    )
)]
async fn restore_class(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<ClassDetail>> {
    let ctx = state.open(&user, id).await?;
    ctx.need_owner(&user)?;
    state.db.set_archived(id, false).await?;
    let class = state.db.class(id).await?.ok_or_else(no_class)?;
    let ctx = Ctx { class, ..ctx };
    Ok(Json(state.detail(&ctx, &user).await?))
}

/// Makes a new join code; the old code and its invite link stop working.
#[utoipa::path(
    post, path = "/api/v1/classes/{id}/code", tag = "classroom", operation_id = "rotate_class_code",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Class id")),
    request_body = CodeRotation,
    responses(
        (status = 200, description = "The new code", body = JoinCode),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher of this class", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, or not a member", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The class is archived", body = Problem, content_type = PROBLEM),
    )
)]
async fn rotate_code(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<CodeRotation>,
) -> ApiResult<Json<JoinCode>> {
    let ctx = state.open(&user, id).await?;
    ctx.need_teacher()?;
    ctx.need_active()?;
    let class = state
        .db
        .rotate_code(id, expiry(body.expires_in_days)?)
        .await?;
    state
        .join_code(&class)
        .map(Json)
        .ok_or_else(|| ApiError::Internal(anyhow::anyhow!("a new join code is not valid")))
}

// ---------------------------------------------------------------------------------------------
// Members

/// Members of a class: teachers first, then students by name.
#[utoipa::path(
    get, path = "/api/v1/classes/{id}/members", tag = "classroom", operation_id = "list_class_members",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Class id")),
    responses(
        (status = 200, description = "Members", body = Vec<ClassMember>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, or not a member", body = Problem, content_type = PROBLEM),
    )
)]
async fn members(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<Vec<ClassMember>>> {
    let ctx = state.open(&user, id).await?;
    let rows = state.db.members(id).await?;
    Ok(Json(state.member_view(&ctx.class, rows).await?))
}

/// Changes a member's role (owner or administrator). Audited.
#[utoipa::path(
    put, path = "/api/v1/classes/{id}/members/{user_id}/role", tag = "classroom",
    operation_id = "change_class_member_role",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Class id"),
        ("user_id" = Uuid, Path, description = "Member's user id"),
    ),
    request_body = RoleChange,
    responses(
        (status = 200, description = "Changed", body = ClassMember),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not the owner", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class or member", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The owner's role, or an archived class", body = Problem, content_type = PROBLEM),
        (status = 422, description = "A co-teacher without the realm role teacher", body = Problem, content_type = PROBLEM),
    )
)]
async fn change_role(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath((id, member)): ApiPath<(Uuid, Uuid)>,
    ApiJson(body): ApiJson<RoleChange>,
) -> ApiResult<Json<ClassMember>> {
    let ctx = state.open(&user, id).await?;
    ctx.need_owner(&user)?;
    ctx.need_active()?;
    if state.db.member(id, member).await?.is_none() {
        return Err(ApiError::not_found(texts::member_not_found()));
    }
    if member == ctx.class.owner_id {
        return Err(ApiError::Conflict(texts::owner_role_fixed()));
    }
    state.db.set_role(id, member, user.id, body.role).await?;
    let row = state
        .db
        .member(id, member)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::member_not_found()))?;
    let mut out = state.member_view(&ctx.class, vec![row]).await?;
    out.pop()
        .map(Json)
        .ok_or_else(|| ApiError::not_found(texts::member_not_found()))
}

/// Removes a member (teachers remove students; the owner also co-teachers). Audited.
#[utoipa::path(
    delete, path = "/api/v1/classes/{id}/members/{user_id}", tag = "classroom",
    operation_id = "remove_class_member",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Class id"),
        ("user_id" = Uuid, Path, description = "Member's user id"),
    ),
    responses(
        (status = 204, description = "Removed"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not allowed to remove this member", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class or member", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The owner cannot be removed", body = Problem, content_type = PROBLEM),
    )
)]
async fn remove_member(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath((id, member)): ApiPath<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let ctx = state.open(&user, id).await?;
    ctx.need_teacher()?;
    let target = state
        .db
        .member(id, member)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::member_not_found()))?;
    if member == ctx.class.owner_id {
        return Err(ApiError::Conflict(texts::owner_cannot_be_removed()));
    }
    if target.role()? == MemberRole::Teacher {
        ctx.need_owner(&user)?;
    }
    state
        .db
        .remove_member(id, member, user.id, Audit::Removed)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Leaves a class (not the owner). Audited.
#[utoipa::path(
    post, path = "/api/v1/classes/{id}/leave", tag = "classroom", operation_id = "leave_class",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Class id")),
    responses(
        (status = 204, description = "Left"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, or not a member", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The owner cannot leave", body = Problem, content_type = PROBLEM),
    )
)]
async fn leave_class(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let ctx = state.open(&user, id).await?;
    if ctx.role.is_none() {
        return Err(no_class());
    }
    if ctx.class.owner_id == user.id {
        return Err(ApiError::Conflict(texts::owner_cannot_leave()));
    }
    state
        .db
        .remove_member(id, user.id, user.id, Audit::Left)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------------------------
// Assignments

/// Assignments of a class, nearest deadline first (no deadline last).
#[utoipa::path(
    get, path = "/api/v1/classes/{id}/assignments", tag = "classroom", operation_id = "list_class_assignments",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Class id")),
    responses(
        (status = 200, description = "Assignments", body = Vec<Assignment>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, or not a member", body = Problem, content_type = PROBLEM),
    )
)]
async fn assignments(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<Vec<Assignment>>> {
    let ctx = state.open(&user, id).await?;
    let rows = state.db.assignments(id).await?;
    Ok(Json(state.assignment_view(&ctx, &user, &rows).await?))
}

/// Assigns a course, a lesson, a quiz lesson or a lab (teachers). Students are notified. A lab
/// counts as done when a session of the student passes after the assignment was given.
#[utoipa::path(
    post, path = "/api/v1/classes/{id}/assignments", tag = "classroom", operation_id = "create_class_assignment",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Class id")),
    request_body = AssignmentDraft,
    responses(
        (status = 201, description = "Assigned", body = Assignment),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher of this class", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, or not a member", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Already assigned, or the class is archived", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Unknown course, lesson or lab, a lesson that is not a quiz, or a deadline in the past", body = Problem, content_type = PROBLEM),
    )
)]
async fn create_assignment(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(draft): ApiJson<AssignmentDraft>,
) -> ApiResult<(StatusCode, Json<Assignment>)> {
    let ctx = state.open(&user, id).await?;
    ctx.need_teacher()?;
    ctx.need_active()?;
    if draft.due_at.is_some_and(|d| d <= OffsetDateTime::now_utc()) {
        return Err(ApiError::field("dueAt", "past", texts::deadline_in_past()));
    }
    let unknown = |what: platform::text::Msg| ApiError::field("targetId", "unknown", what);
    let target_id = draft.target_id.trim().to_owned();
    let (target_id, course_id, title) = match draft.kind {
        TargetKind::Course => {
            let id: Uuid = target_id
                .parse()
                .map_err(|_| unknown(texts::no_published_course()))?;
            let course = state
                .courses
                .courses(&[id])
                .await?
                .into_iter()
                .find(|c| c.published)
                .ok_or_else(|| unknown(texts::no_published_course()))?;
            (course.id.to_string(), Some(course.id), course.title)
        }
        TargetKind::Lesson | TargetKind::Quiz => {
            let quiz = draft.kind == TargetKind::Quiz;
            let missing = || {
                unknown(if quiz {
                    texts::no_published_quiz()
                } else {
                    texts::no_published_lesson()
                })
            };
            let id: Uuid = target_id.parse().map_err(|_| missing())?;
            let course_id = state
                .courses
                .course_of_lesson(id)
                .await?
                .ok_or_else(missing)?;
            let course = state
                .courses
                .courses(&[course_id])
                .await?
                .into_iter()
                .find(|c| c.published)
                .ok_or_else(missing)?;
            let lesson = course
                .lessons
                .iter()
                .find(|l| l.id == id && (!quiz || l.kind == "quiz"))
                .ok_or_else(missing)?;
            (id.to_string(), Some(course.id), lesson.title.clone())
        }
        TargetKind::Lab => {
            let lab = if target_id.is_empty() || target_id.chars().count() > 100 {
                None
            } else {
                state
                    .courses
                    .labs(std::slice::from_ref(&target_id))
                    .await?
                    .into_iter()
                    .find(|l| l.id == target_id)
            };
            let lab = lab.ok_or_else(|| unknown(texts::no_published_lab()))?;
            (lab.id, None, lab.title)
        }
    };
    let new = NewAssignment {
        kind: draft.kind,
        target_id,
        course_id,
        due_at: draft.due_at,
        allow_late: draft.allow_late,
    };
    let row = state
        .db
        .create_assignment(&ctx.class, &new, &title, user.id)
        .await?
        .ok_or_else(|| ApiError::Conflict(texts::already_assigned()))?;
    let mut view = state.assignment_view(&ctx, &user, &[row]).await?;
    let made = view
        .pop()
        .ok_or_else(|| ApiError::Internal(anyhow::anyhow!("no assignment")))?;
    Ok((StatusCode::CREATED, Json(made)))
}

/// Changes an assignment's deadline or late rule (teachers).
#[utoipa::path(
    patch, path = "/api/v1/classes/{id}/assignments/{assignment_id}", tag = "classroom",
    operation_id = "update_class_assignment",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Class id"),
        ("assignment_id" = Uuid, Path, description = "Assignment id"),
    ),
    request_body = AssignmentPatch,
    responses(
        (status = 200, description = "Changed", body = Assignment),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher of this class", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class or assignment", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid field", body = Problem, content_type = PROBLEM),
    )
)]
async fn update_assignment(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath((id, assignment)): ApiPath<(Uuid, Uuid)>,
    ApiJson(patch): ApiJson<AssignmentPatch>,
) -> ApiResult<Json<Assignment>> {
    let ctx = state.open(&user, id).await?;
    ctx.need_teacher()?;
    let due_at = match patch.due_at {
        None => None,
        Some(None) => Some(None),
        Some(Some(text)) => {
            let at = platform::time_fmt::parse_rfc3339(&text).ok_or_else(|| {
                ApiError::field("dueAt", "format", platform::texts::rfc3339_expected())
            })?;
            if at <= OffsetDateTime::now_utc() {
                return Err(ApiError::field("dueAt", "past", texts::deadline_in_past()));
            }
            Some(Some(at))
        }
    };
    let row = state
        .db
        .update_assignment(id, assignment, due_at, patch.allow_late)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::assignment_not_found()))?;
    let mut view = state.assignment_view(&ctx, &user, &[row]).await?;
    view.pop()
        .map(Json)
        .ok_or_else(|| ApiError::not_found(texts::assignment_not_found()))
}

/// Withdraws an assignment (teachers).
#[utoipa::path(
    delete, path = "/api/v1/classes/{id}/assignments/{assignment_id}", tag = "classroom",
    operation_id = "delete_class_assignment",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Class id"),
        ("assignment_id" = Uuid, Path, description = "Assignment id"),
    ),
    responses(
        (status = 204, description = "Withdrawn"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher of this class", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class or assignment", body = Problem, content_type = PROBLEM),
    )
)]
async fn delete_assignment(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath((id, assignment)): ApiPath<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let ctx = state.open(&user, id).await?;
    ctx.need_teacher()?;
    if state.db.delete_assignment(id, assignment).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found(texts::assignment_not_found()))
    }
}

// ---------------------------------------------------------------------------------------------
// Feed and announcements

/// The class feed: announcements and new-assignment posts, newest first.
#[utoipa::path(
    get, path = "/api/v1/classes/{id}/feed", tag = "classroom", operation_id = "class_feed",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Class id"), PageQuery),
    responses(
        (status = 200, description = "One page", body = FeedPage),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, or not a member", body = Problem, content_type = PROBLEM),
    )
)]
async fn feed(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(page): ApiQuery<PageQuery>,
) -> ApiResult<Json<FeedPage>> {
    let ctx = state.open(&user, id).await?;
    let limit = page.limit()?;
    let keys = state
        .db
        .feed_keys(id, page.after_id()?, page.fetch_limit()?)
        .await?;
    let page = Page::from_rows(keys, limit, |k| vec![k.id().to_string()]);
    let announcement_ids: Vec<Uuid> = page
        .items
        .iter()
        .filter(|k| matches!(k, FeedKey::Announcement(_)))
        .map(|k| k.id())
        .collect();
    let assignment_ids: Vec<Uuid> = page
        .items
        .iter()
        .filter(|k| matches!(k, FeedKey::Assignment(_)))
        .map(|k| k.id())
        .collect();
    let mut announcements: HashMap<Uuid, Announcement> = state
        .announcement_view(state.db.announcements_by_id(&announcement_ids).await?)
        .await?
        .into_iter()
        .map(|a| (a.id, a))
        .collect();
    let assignment_rows = state.db.assignments_by_id(&assignment_ids).await?;
    let mut assignments: HashMap<Uuid, Assignment> = state
        .assignment_view(&ctx, &user, &assignment_rows)
        .await?
        .into_iter()
        .map(|a| (a.id, a))
        .collect();
    let items = page
        .items
        .iter()
        .filter_map(|key| match key {
            FeedKey::Announcement(id) => announcements.remove(id).map(|a| FeedItem {
                id: a.id,
                kind: FeedKind::Announcement,
                created_at: a.created_at.clone(),
                announcement: Some(a),
                assignment: None,
            }),
            FeedKey::Assignment(id) => assignments.remove(id).map(|a| FeedItem {
                id: a.id,
                kind: FeedKind::Assignment,
                created_at: a.created_at.clone(),
                announcement: None,
                assignment: Some(a),
            }),
        })
        .collect();
    Ok(Json(FeedPage {
        items,
        next_cursor: page.next_cursor,
    }))
}

/// Posts an announcement (teachers). Students are notified.
#[utoipa::path(
    post, path = "/api/v1/classes/{id}/announcements", tag = "classroom", operation_id = "post_class_announcement",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Class id")),
    request_body = AnnouncementDraft,
    responses(
        (status = 201, description = "Posted", body = Announcement),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher of this class", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, or not a member", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The class is archived", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Empty or too long", body = Problem, content_type = PROBLEM),
    )
)]
async fn post_announcement(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(draft): ApiJson<AnnouncementDraft>,
) -> ApiResult<(StatusCode, Json<Announcement>)> {
    let ctx = state.open(&user, id).await?;
    ctx.need_teacher()?;
    ctx.need_active()?;
    let body = platform::input::text("body", &draft.body, 4000)?;
    let row = state
        .db
        .post_announcement(&ctx.class, user.id, &body)
        .await?;
    let mut view = state.announcement_view(vec![row]).await?;
    let made = view
        .pop()
        .ok_or_else(|| ApiError::Internal(anyhow::anyhow!("no announcement")))?;
    Ok((StatusCode::CREATED, Json(made)))
}

/// Changes the text of an announcement (its author only). The old text is kept in the class's
/// announcement audit. Students are not notified again.
#[utoipa::path(
    patch, path = "/api/v1/classes/{id}/announcements/{announcement_id}", tag = "classroom",
    operation_id = "edit_class_announcement",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Class id"),
        ("announcement_id" = Uuid, Path, description = "Announcement id"),
    ),
    request_body = AnnouncementDraft,
    responses(
        (status = 200, description = "Changed", body = Announcement),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not the author", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class or announcement", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The class is archived", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Empty or too long", body = Problem, content_type = PROBLEM),
    )
)]
async fn edit_announcement(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath((id, announcement)): ApiPath<(Uuid, Uuid)>,
    ApiJson(draft): ApiJson<AnnouncementDraft>,
) -> ApiResult<Json<Announcement>> {
    let ctx = state.open(&user, id).await?;
    ctx.need_teacher()?;
    let missing = || ApiError::not_found(texts::announcement_not_found());
    let row = state
        .db
        .announcement(id, announcement)
        .await?
        .ok_or_else(missing)?;
    if row.author_id != user.id {
        return Err(ApiError::Forbidden);
    }
    ctx.need_active()?;
    let body = platform::input::text("body", &draft.body, 4000)?;
    let row = state
        .db
        .edit_announcement(id, announcement, user.id, &body)
        .await?
        .ok_or_else(missing)?;
    let mut view = state.announcement_view(vec![row]).await?;
    view.pop().map(Json).ok_or_else(missing)
}

/// Deletes an announcement (its author, or an administrator). The text is kept in the class's
/// announcement audit.
#[utoipa::path(
    delete, path = "/api/v1/classes/{id}/announcements/{announcement_id}", tag = "classroom",
    operation_id = "delete_class_announcement",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Class id"),
        ("announcement_id" = Uuid, Path, description = "Announcement id"),
    ),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not the author", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class or announcement", body = Problem, content_type = PROBLEM),
    )
)]
async fn delete_announcement(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath((id, announcement)): ApiPath<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let ctx = state.open(&user, id).await?;
    ctx.need_teacher()?;
    let missing = || ApiError::not_found(texts::announcement_not_found());
    let row = state
        .db
        .announcement(id, announcement)
        .await?
        .ok_or_else(missing)?;
    if row.author_id != user.id && !ctx.admin {
        return Err(ApiError::Forbidden);
    }
    if state
        .db
        .delete_announcement(id, announcement, user.id)
        .await?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(missing())
    }
}

// ---------------------------------------------------------------------------------------------
// Progress

/// Progress of every student (teachers and administrators).
#[utoipa::path(
    get, path = "/api/v1/classes/{id}/gradebook", tag = "classroom", operation_id = "class_gradebook",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Class id")),
    responses(
        (status = 200, description = "The gradebook", body = Gradebook),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher of this class", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, or not a member", body = Problem, content_type = PROBLEM),
    )
)]
async fn gradebook(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<Gradebook>> {
    let ctx = state.open(&user, id).await?;
    ctx.need_teacher()?;
    Ok(Json(state.gradebook_of(&ctx.class).await?))
}

/// The gradebook as CSV (RFC 4180, UTF-8 with a byte order mark so spreadsheets read the
/// Uzbek letters). Headers and statuses are in the teacher's profile language (D-216): the file
/// is for people; programs read `GET …/gradebook`.
#[utoipa::path(
    get, path = "/api/v1/classes/{id}/gradebook.csv", tag = "classroom", operation_id = "export_class_gradebook",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Class id")),
    responses(
        (status = 200, description = "CSV: name, progress, then one column per assignment; headers and statuses in the teacher's profile language", body = String, content_type = "text/csv"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher of this class", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, or not a member", body = Problem, content_type = PROBLEM),
    )
)]
async fn gradebook_csv(
    State(state): State<ClassroomState>,
    user: AuthUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Response> {
    let ctx = state.open(&user, id).await?;
    ctx.need_teacher()?;
    let book = state.gradebook_of(&ctx.class).await?;
    let locale = state
        .accounts
        .profile(user.id)
        .await?
        .map(|p| p.locale)
        .unwrap_or_default();
    let mut csv = String::from("\u{feff}");
    let mut header = vec![
        csv_field(&texts::csv_name().render(locale)),
        csv_field(&texts::csv_progress().render(locale)),
    ];
    header.extend(
        book.columns
            .iter()
            .map(|c| csv_field(c.target.title.as_deref().unwrap_or("—"))),
    );
    csv.push_str(&header.join(","));
    csv.push_str("\r\n");
    for row in &book.rows {
        let mut fields = vec![
            csv_field(row.name.as_deref().unwrap_or("")),
            row.progress_percent.to_string(),
        ];
        fields.extend(row.cells.iter().map(|c| {
            let status = match c.status {
                AssignmentStatus::Done => texts::csv_done(),
                AssignmentStatus::Late => texts::csv_late(),
                AssignmentStatus::Pending => texts::csv_pending(),
                AssignmentStatus::Overdue => texts::csv_overdue(),
            };
            csv_field(&status.render(locale))
        }));
        csv.push_str(&fields.join(","));
        csv.push_str("\r\n");
    }
    Ok((
        [
            (CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                CONTENT_DISPOSITION,
                "attachment; filename=\"gradebook.csv\"",
            ),
        ],
        csv,
    )
        .into_response())
}
