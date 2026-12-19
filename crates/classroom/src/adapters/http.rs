//! Classroom routes (OpenAPI-annotated).
//!
//! Who may do what: a member reads the class; a teacher of the class manages it (code,
//! assignments, announcements, members); only the owner changes roles; the admin realm role may
//! do everything in every class. Creating a class needs the realm role `teacher` (or admin).

// Step 12 contract: the handlers are stubs that do not read their inputs yet.
#![allow(dead_code)]

use std::sync::Arc;

use accounts::app::AccountsQueries;
use axum::Json;
use axum::http::StatusCode;
use platform::auth::AuthUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::pagination::PageQuery;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::db::PgClassroom;
use crate::domain::{AssignmentStatus, FeedKind, MemberRole, TargetKind};

const PROBLEM: &str = "application/problem+json";

/// State of the classroom routes.
#[derive(Clone)]
pub struct ClassroomState {
    #[allow(dead_code)]
    db: PgClassroom,
    #[allow(dead_code)]
    accounts: Arc<dyn AccountsQueries>,
}

impl std::fmt::Debug for ClassroomState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClassroomState").finish_non_exhaustive()
    }
}

impl ClassroomState {
    /// State over storage and the members' names (accounts).
    pub fn new(db: PgClassroom, accounts: Arc<dyn AccountsQueries>) -> Self {
        Self { db, accounts }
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
        .routes(routes!(delete_announcement))
        .routes(routes!(gradebook))
        .routes(routes!(gradebook_csv))
}

fn not_built<T>() -> ApiResult<T> {
    Err(ApiError::NotImplemented("classrooms".to_owned()))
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
    /// Title of the course or lesson.
    pub title: String,
    /// Course or lesson.
    pub kind: TargetKind,
    /// The lesson's kind (`video`, `text`, `lab`, `quiz`); `null` for a course.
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
    /// Course or lesson.
    pub kind: TargetKind,
    /// The course id or the lesson id.
    pub id: Uuid,
    /// The course (for a lesson: its course).
    pub course_id: Uuid,
    /// Title of the course or lesson; `null` if it was deleted.
    pub title: Option<String>,
    /// For a lesson: the course title.
    pub course_title: Option<String>,
    /// For a lesson: `video`, `text`, `lab` or `quiz`.
    pub lesson_kind: Option<String>,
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
    /// Course or lesson.
    pub kind: TargetKind,
    /// The course id or lesson id (must exist and be published).
    pub target_id: Uuid,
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
}

/// A new announcement.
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
async fn my_classes(_user: AuthUser) -> ApiResult<Json<Vec<ClassCard>>> {
    not_built()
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
async fn all_classes(_user: AuthUser) -> ApiResult<Json<Vec<ClassCard>>> {
    not_built()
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
async fn create_class(_user: AuthUser) -> ApiResult<(StatusCode, Json<ClassDetail>)> {
    not_built()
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
async fn join_class(_user: AuthUser) -> ApiResult<Json<ClassDetail>> {
    not_built()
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
async fn preview_code(_user: AuthUser) -> ApiResult<Json<ClassPreview>> {
    not_built()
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
async fn get_class(_user: AuthUser) -> ApiResult<Json<ClassDetail>> {
    not_built()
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
async fn update_class(_user: AuthUser) -> ApiResult<Json<ClassDetail>> {
    not_built()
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
async fn archive_class(_user: AuthUser) -> ApiResult<Json<ClassDetail>> {
    not_built()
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
async fn restore_class(_user: AuthUser) -> ApiResult<Json<ClassDetail>> {
    not_built()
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
async fn rotate_code(_user: AuthUser) -> ApiResult<Json<JoinCode>> {
    not_built()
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
async fn members(_user: AuthUser) -> ApiResult<Json<Vec<ClassMember>>> {
    not_built()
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
async fn change_role(_user: AuthUser) -> ApiResult<Json<ClassMember>> {
    not_built()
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
async fn remove_member(_user: AuthUser) -> ApiResult<StatusCode> {
    not_built()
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
async fn leave_class(_user: AuthUser) -> ApiResult<StatusCode> {
    not_built()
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
async fn assignments(_user: AuthUser) -> ApiResult<Json<Vec<Assignment>>> {
    not_built()
}

/// Assigns a course or lesson (teachers). Students are notified.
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
        (status = 422, description = "Unknown course or lesson, or a deadline in the past", body = Problem, content_type = PROBLEM),
    )
)]
async fn create_assignment(_user: AuthUser) -> ApiResult<(StatusCode, Json<Assignment>)> {
    not_built()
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
async fn update_assignment(_user: AuthUser) -> ApiResult<Json<Assignment>> {
    not_built()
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
async fn delete_assignment(_user: AuthUser) -> ApiResult<StatusCode> {
    not_built()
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
async fn feed(_user: AuthUser) -> ApiResult<Json<FeedPage>> {
    not_built()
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
async fn post_announcement(_user: AuthUser) -> ApiResult<(StatusCode, Json<Announcement>)> {
    not_built()
}

/// Deletes an announcement (teachers).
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
        (status = 403, description = "Not a teacher of this class", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class or announcement", body = Problem, content_type = PROBLEM),
    )
)]
async fn delete_announcement(_user: AuthUser) -> ApiResult<StatusCode> {
    not_built()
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
async fn gradebook(_user: AuthUser) -> ApiResult<Json<Gradebook>> {
    not_built()
}

/// The gradebook as CSV (RFC 4180, UTF-8 with a byte order mark so spreadsheets read the
/// Uzbek letters).
#[utoipa::path(
    get, path = "/api/v1/classes/{id}/gradebook.csv", tag = "classroom", operation_id = "export_class_gradebook",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Class id")),
    responses(
        (status = 200, description = "CSV: name, progress, then one column per assignment", body = String, content_type = "text/csv"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not a teacher of this class", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such class, or not a member", body = Problem, content_type = PROBLEM),
    )
)]
async fn gradebook_csv(_user: AuthUser) -> ApiResult<String> {
    not_built()
}
