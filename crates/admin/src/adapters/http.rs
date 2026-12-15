//! The admin app's API. Every route needs the `kubesec-admin` realm role; every mutation is
//! written to the audit log.

use std::collections::HashMap;
use std::sync::Arc;

use accounts::app::{AccountsAdmin, AccountsQueries, UserFilter};
use assessment::app::AssessmentAdmin;
use assessment::domain::ExamStatus;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use billing::app::BillingAdmin;
use billing::domain::{OrderStatus, Period, Provider};
use catalog::app::{CatalogAdmin, CatalogQueries};
use catalog::domain::{ArticleStatus, ArticleTag, ContentStatus, LessonKind};
use certificates::app::CertificatesAdmin;
use community::app::CommunityModeration;
use learning::app::{LearningQueries, LessonVerification};
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::pagination::{Page, PageQuery};
use platform::time_fmt::{parse_rfc3339, rfc3339};
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::db::PgAdmin;
use super::progress;
use crate::settings::AdminSettings;

/// The other modules, through their admin traits.
#[derive(Clone)]
pub struct AdminPorts {
    /// Account administration.
    pub accounts: Arc<dyn AccountsAdmin>,
    /// Profile reads (names).
    pub profiles: Arc<dyn AccountsQueries>,
    /// Payments and subscriptions.
    pub billing: Arc<dyn BillingAdmin>,
    /// Catalog administration reads.
    pub catalog: Arc<dyn CatalogAdmin>,
    /// Catalog reads (outlines, codes).
    pub courses: Arc<dyn CatalogQueries>,
    /// Enrolment counts.
    pub learning: Arc<dyn LearningQueries>,
    /// Lesson completions confirmed by an admin.
    pub verification: Arc<dyn LessonVerification>,
    /// Exams with answer keys.
    pub assessment: Arc<dyn AssessmentAdmin>,
    /// Certificate revocation.
    pub certificates: Arc<dyn CertificatesAdmin>,
    /// Community moderation.
    pub community: Arc<dyn CommunityModeration>,
}

impl std::fmt::Debug for AdminPorts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdminPorts").finish_non_exhaustive()
    }
}

/// State of the admin routes.
#[derive(Clone)]
pub struct AdminState {
    pub(crate) db: PgAdmin,
    pub(crate) ports: AdminPorts,
    pub(crate) settings: Arc<AdminSettings>,
}

impl std::fmt::Debug for AdminState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdminState").finish_non_exhaustive()
    }
}

impl AdminState {
    /// State over the audit log, the other modules and the configured settings.
    pub fn new(db: PgAdmin, ports: AdminPorts, settings: AdminSettings) -> Self {
        Self {
            db,
            ports,
            settings: Arc::new(settings),
        }
    }

    async fn names(&self, ids: &[Uuid]) -> anyhow::Result<HashMap<Uuid, String>> {
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        Ok(self
            .ports
            .profiles
            .profiles(&ids)
            .await?
            .into_iter()
            .map(|p| (p.id, p.display_name))
            .collect())
    }
}

/// The admin routes (OpenAPI-annotated).
pub fn router() -> OpenApiRouter<AdminState> {
    OpenApiRouter::new()
        .routes(routes!(overview))
        .routes(routes!(list_users))
        .routes(routes!(block_user))
        .routes(routes!(unblock_user))
        .routes(routes!(progress::complete_lesson))
        .routes(routes!(list_courses, create_course))
        .routes(routes!(course_detail, update_course))
        .routes(routes!(list_exams))
        .routes(routes!(exam_detail, update_exam))
        .routes(routes!(update_question))
        .routes(routes!(list_articles, create_article))
        .routes(routes!(update_article))
        .routes(routes!(list_payments))
        .routes(routes!(payment_stats))
        .routes(routes!(labs))
        .routes(routes!(settings))
        .routes(routes!(audit))
        .routes(routes!(revoke_certificate))
        .routes(routes!(hide_thread))
        .routes(routes!(hide_comment))
}

pub(super) const PROBLEM: &str = "application/problem+json";
const OVERVIEW_MONTHS: i32 = 12;
const RECENT_EVENTS: i64 = 10;
const REASON_MAX: usize = 500;

fn bad_cursor() -> ApiError {
    ApiError::field("cursor", "invalid", "cursor is not valid for this list")
}

fn not_built(what: &str) -> ApiError {
    ApiError::NotImplemented(format!("{what} is not built yet"))
}

// ---------------------------------------------------------------------------------------------
// Overview

/// Sign-ups in one month.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MonthCount {
    /// `YYYY-MM` (UTC).
    pub month: String,
    /// New accounts.
    pub count: i64,
}

platform::string_enum! {
    /// Kind of a recent event on the overview.
    pub enum RecentKind {
        /// A payment.
        Payment = "payment",
        /// A lab (Phase 2).
        Lab = "lab",
        /// A content change.
        Content = "content",
    }
}

/// A recent event on the overview.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecentEvent {
    /// Kind.
    pub kind: RecentKind,
    /// Uzbek sentence.
    pub text: String,
    /// Time (RFC 3339).
    pub at: String,
}

/// Dashboard numbers.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    /// Accounts (profiles).
    pub users: i64,
    /// Users whose paid period has not ended.
    pub active_subscriptions: i64,
    /// Paid, not refunded, in the last 30 days.
    pub revenue_tiyin_30d: i64,
    /// Lab sessions; `null` until the lab orchestrator exists.
    pub lab_sessions: Option<i64>,
    /// Sign-ups in the last 12 months, oldest first.
    pub signups_by_month: Vec<MonthCount>,
    /// Latest payments, newest first.
    pub recent_events: Vec<RecentEvent>,
}

fn plan_label(plan: Plan) -> &'static str {
    match plan {
        Plan::Free => "Bepul",
        Plan::Pro => "Pro",
        Plan::Team => "Jamoa",
    }
}

/// Dashboard numbers for the admin home page.
#[utoipa::path(
    get, path = "/api/v1/admin/overview", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Overview", body = Overview),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
async fn overview(State(state): State<AdminState>, _admin: AdminUser) -> ApiResult<Json<Overview>> {
    let ports = &state.ports;
    let stats = ports.billing.stats().await?;
    let users = ports.accounts.user_count().await?;
    let signups = ports.accounts.signups_by_month(OVERVIEW_MONTHS).await?;
    let paid = ports
        .billing
        .orders(Some(OrderStatus::Paid), None, RECENT_EVENTS)
        .await?;
    let buyers: Vec<Uuid> = paid.iter().map(|o| o.user_id).collect();
    let names = state.names(&buyers).await?;
    let recent_events = paid
        .into_iter()
        .map(|o| {
            let who = names
                .get(&o.user_id)
                .cloned()
                .unwrap_or_else(|| "Foydalanuvchi".to_owned());
            RecentEvent {
                kind: RecentKind::Payment,
                text: format!("{who} {} obunasini oldi", plan_label(o.plan)),
                at: rfc3339(o.created_at),
            }
        })
        .collect();
    Ok(Json(Overview {
        users,
        active_subscriptions: stats.active_subscriptions,
        revenue_tiyin_30d: stats.revenue_30d_tiyin,
        lab_sessions: None,
        signups_by_month: signups
            .into_iter()
            .map(|(month, count)| MonthCount { month, count })
            .collect(),
        recent_events,
    }))
}

// ---------------------------------------------------------------------------------------------
// Users

platform::string_enum! {
    /// Account status in the admin list.
    pub enum UserStatus {
        /// Can sign in.
        Active = "active",
        /// Blocked by an administrator.
        Blocked = "blocked",
    }
}

/// An account in the admin list.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminUserItem {
    /// Keycloak user id.
    pub id: Uuid,
    /// Display name.
    pub display_name: String,
    /// E-mail from the last token seen.
    pub email: Option<String>,
    /// Current plan.
    pub plan: Plan,
    /// Status.
    pub status: UserStatus,
    /// Profile creation time (RFC 3339).
    pub registered_at: String,
}

/// User list filters.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct UserQuery {
    /// Text in name or e-mail (1–100 characters).
    pub q: Option<String>,
    /// Current plan.
    #[param(value_type = Option<Plan>)]
    pub plan: Option<Plan>,
    /// Status.
    #[param(value_type = Option<UserStatus>)]
    pub status: Option<UserStatus>,
    /// Cursor from the previous page.
    pub cursor: Option<String>,
    /// Page size, 1–100 (default 20).
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

/// Accounts, newest first.
#[utoipa::path(
    get, path = "/api/v1/admin/users", tag = "admin",
    security(("bearer" = [])),
    params(UserQuery),
    responses(
        (status = 200, description = "A page of accounts", body = Page<AdminUserItem>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid filter or cursor", body = Problem, content_type = PROBLEM),
    )
)]
async fn list_users(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiQuery(query): ApiQuery<UserQuery>,
) -> ApiResult<Json<Page<AdminUserItem>>> {
    let page = PageQuery {
        cursor: query.cursor,
        limit: query.limit,
    };
    let limit = page.limit()?;
    let after = match page.cursor_parts()? {
        None => None,
        Some(parts) => match parts.as_slice() {
            [at, id] => Some((
                parse_rfc3339(at).ok_or_else(bad_cursor)?,
                Uuid::parse_str(id).map_err(|_| bad_cursor())?,
            )),
            _ => return Err(bad_cursor()),
        },
    };
    let q = match query.q.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(q) if q.chars().count() > 100 => {
            return Err(ApiError::field("q", "length", "q must be 1–100 characters"));
        }
        Some(q) => Some(q.to_owned()),
    };
    let mut filter = UserFilter {
        q,
        blocked: query.status.map(|s| s == UserStatus::Blocked),
        ..UserFilter::default()
    };
    match query.plan {
        None => {}
        Some(Plan::Free) => filter.except = state.ports.billing.subscribers(None).await?,
        Some(plan) => filter.only = Some(state.ports.billing.subscribers(Some(plan)).await?),
    }
    let rows = state
        .ports
        .accounts
        .users(&filter, after, page.fetch_limit()?)
        .await?;
    let rows = Page::from_rows(rows, limit, |p| {
        vec![rfc3339(p.joined_at), p.id.to_string()]
    });
    let ids: Vec<Uuid> = rows.items.iter().map(|p| p.id).collect();
    let plans: HashMap<Uuid, Plan> = state
        .ports
        .billing
        .paid_plans(&ids)
        .await?
        .into_iter()
        .collect();
    Ok(Json(rows.map(|p| AdminUserItem {
        plan: plans.get(&p.id).copied().unwrap_or(Plan::Free),
        status: if p.blocked {
            UserStatus::Blocked
        } else {
            UserStatus::Active
        },
        registered_at: rfc3339(p.joined_at),
        id: p.id,
        display_name: p.display_name,
        email: p.email,
    })))
}

/// Why an account is blocked, a certificate revoked or a lesson completed by hand.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reason {
    /// 1–500 characters; kept in the audit log.
    pub reason: String,
}

pub(super) fn clean_reason(reason: &str) -> Result<String, ApiError> {
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > REASON_MAX {
        return Err(ApiError::field(
            "reason",
            "length",
            "reason must be 1–500 characters",
        ));
    }
    Ok(reason.to_owned())
}

/// Blocks an account: its tokens are refused by every module from the next request.
#[utoipa::path(
    post, path = "/api/v1/admin/users/{id}/block", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "User id")),
    request_body = Reason,
    responses(
        (status = 204, description = "Blocked"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such account", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Missing reason, or blocking yourself", body = Problem, content_type = PROBLEM),
    )
)]
async fn block_user(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<Reason>,
) -> ApiResult<StatusCode> {
    let reason = clean_reason(&body.reason)?;
    if id == admin.id {
        return Err(ApiError::Unprocessable(
            "administrators cannot block themselves".to_owned(),
        ));
    }
    let accounts = Arc::clone(&state.ports.accounts);
    let changed = state
        .db
        .audited(
            admin.id,
            "user.block",
            format!("user:{id}"),
            json!({ "reason": reason }),
            || async move { accounts.set_blocked(id, Some(&reason)).await },
        )
        .await?;
    if changed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("user"))
    }
}

/// Unblocks an account.
#[utoipa::path(
    post, path = "/api/v1/admin/users/{id}/unblock", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "User id")),
    responses(
        (status = 204, description = "Unblocked"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such account", body = Problem, content_type = PROBLEM),
    )
)]
async fn unblock_user(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let accounts = Arc::clone(&state.ports.accounts);
    let changed = state
        .db
        .audited(
            admin.id,
            "user.unblock",
            format!("user:{id}"),
            json!({}),
            || async move { accounts.set_blocked(id, None).await },
        )
        .await?;
    if changed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("user"))
    }
}

// ---------------------------------------------------------------------------------------------
// Courses

/// A course in the admin list.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminCourse {
    /// Id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Code.
    pub code: String,
    /// Level 1–3.
    pub level: u8,
    /// Enrolled learners.
    pub students: i64,
    /// Status.
    pub status: ContentStatus,
    /// Last change (RFC 3339).
    pub updated_at: String,
}

/// Course list filters.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CourseQuery {
    /// Status.
    #[param(value_type = Option<ContentStatus>)]
    pub status: Option<ContentStatus>,
    /// Cursor from the previous page.
    pub cursor: Option<String>,
    /// Page size, 1–100 (default 20).
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

/// Every course (all statuses), newest first.
#[utoipa::path(
    get, path = "/api/v1/admin/courses", tag = "admin",
    security(("bearer" = [])),
    params(CourseQuery),
    responses(
        (status = 200, description = "A page of courses", body = Page<AdminCourse>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid filter or cursor", body = Problem, content_type = PROBLEM),
    )
)]
async fn list_courses(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiQuery(query): ApiQuery<CourseQuery>,
) -> ApiResult<Json<Page<AdminCourse>>> {
    let page = PageQuery {
        cursor: query.cursor,
        limit: query.limit,
    };
    let limit = page.limit()?;
    let rows = state
        .ports
        .catalog
        .admin_courses(query.status, page.after_id()?, page.fetch_limit()?)
        .await?;
    let rows = Page::from_rows(rows, limit, |c| vec![c.id.to_string()]);
    let ids: Vec<Uuid> = rows.items.iter().map(|c| c.id).collect();
    let students: HashMap<Uuid, i64> = state
        .ports
        .learning
        .enrollment_counts(&ids)
        .await?
        .into_iter()
        .collect();
    Ok(Json(rows.map(|c| AdminCourse {
        students: students.get(&c.id).copied().unwrap_or(0),
        id: c.id,
        slug: c.slug,
        title: c.title,
        code: c.code,
        level: c.level,
        status: c.status,
        updated_at: rfc3339(c.updated_at),
    })))
}

/// A lesson in the course editor.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminLesson {
    /// Id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Kind.
    pub kind: LessonKind,
}

/// A module in the course editor.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminModule {
    /// Id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Lessons in order.
    pub lessons: Vec<AdminLesson>,
}

/// A course with its outline (course editor).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminCourseDetail {
    /// Id.
    pub id: Uuid,
    /// Slug.
    pub slug: String,
    /// Title.
    pub title: String,
    /// Code.
    pub code: String,
    /// Level 1–3.
    pub level: u8,
    /// Enrolled learners.
    pub students: i64,
    /// Status.
    pub status: ContentStatus,
    /// Last change (RFC 3339).
    pub updated_at: String,
    /// Plan needed to open it.
    pub plan: Plan,
    /// "About" text.
    pub description: String,
    /// Modules in order.
    pub modules: Vec<AdminModule>,
}

/// One course with modules and lessons (any status).
#[utoipa::path(
    get, path = "/api/v1/admin/courses/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Course id")),
    responses(
        (status = 200, description = "The course", body = AdminCourseDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such course", body = Problem, content_type = PROBLEM),
    )
)]
async fn course_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminCourseDetail>> {
    let not_found = || ApiError::not_found("course");
    let row = state
        .ports
        .catalog
        .admin_course(id)
        .await?
        .ok_or_else(not_found)?;
    let outline = state
        .ports
        .courses
        .course_by_id(id)
        .await?
        .ok_or_else(not_found)?;
    let students = state
        .ports
        .learning
        .enrollment_counts(&[id])
        .await?
        .into_iter()
        .find_map(|(course, n)| (course == id).then_some(n))
        .unwrap_or(0);
    Ok(Json(AdminCourseDetail {
        id: row.id,
        slug: row.slug,
        title: row.title,
        code: row.code,
        level: row.level,
        students,
        status: row.status,
        updated_at: rfc3339(row.updated_at),
        plan: row.plan,
        description: row.description,
        modules: outline
            .modules
            .into_iter()
            .map(|m| AdminModule {
                id: m.id,
                title: m.title,
                lessons: m
                    .lessons
                    .into_iter()
                    .map(|l| AdminLesson {
                        id: l.id,
                        title: l.title,
                        kind: l.kind,
                    })
                    .collect(),
            })
            .collect(),
    }))
}

/// Creates a course. Not built yet: answers 501.
#[utoipa::path(
    post, path = "/api/v1/admin/courses", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 501, description = "Not built yet", body = Problem, content_type = PROBLEM),
    )
)]
async fn create_course(_admin: AdminUser) -> ApiResult<StatusCode> {
    Err(not_built("course editing"))
}

/// Changes a course. Not built yet: answers 501.
#[utoipa::path(
    patch, path = "/api/v1/admin/courses/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Course id")),
    responses(
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 501, description = "Not built yet", body = Problem, content_type = PROBLEM),
    )
)]
async fn update_course(_admin: AdminUser, ApiPath(_id): ApiPath<Uuid>) -> ApiResult<StatusCode> {
    Err(not_built("course editing"))
}

// ---------------------------------------------------------------------------------------------
// Exams

/// An exam in the admin list.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminExamItem {
    /// Id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Course id.
    pub course_id: Uuid,
    /// Course code; `null` if the course is gone.
    pub course_code: Option<String>,
    /// Number of questions.
    pub questions: i64,
    /// Pass mark in percent.
    pub pass_mark: i32,
    /// Status.
    pub status: ExamStatus,
}

/// Every exam, by title.
#[utoipa::path(
    get, path = "/api/v1/admin/exams", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Exams", body = Vec<AdminExamItem>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
async fn list_exams(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<Vec<AdminExamItem>>> {
    let exams = state.ports.assessment.admin_exams().await?;
    let course_ids: Vec<Uuid> = exams.iter().map(|e| e.course_id).collect();
    let codes: HashMap<Uuid, String> = state
        .ports
        .courses
        .course_summaries(&course_ids)
        .await?
        .into_iter()
        .map(|c| (c.id, c.code))
        .collect();
    Ok(Json(
        exams
            .into_iter()
            .map(|e| AdminExamItem {
                course_code: codes.get(&e.course_id).cloned(),
                id: e.id,
                title: e.title,
                course_id: e.course_id,
                questions: e.questions,
                pass_mark: e.pass_mark,
                status: e.status,
            })
            .collect(),
    ))
}

/// Exam settings.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExamSettings {
    /// Time limit in seconds.
    pub time_limit_seconds: i32,
    /// Pass mark in percent.
    pub pass_mark: i32,
    /// Attempts allowed; `null`: unlimited.
    pub attempts_allowed: Option<i32>,
}

/// A question with its answer key.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminQuestionItem {
    /// Id.
    pub id: Uuid,
    /// Position, from 1.
    pub position: i32,
    /// Text.
    pub text: String,
    /// Option texts in order.
    pub options: Vec<String>,
    /// Index of the correct option; `null` if none is marked.
    pub correct_index: Option<usize>,
}

/// An exam with questions and answers (exam builder).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminExamDetail {
    /// Id.
    pub id: Uuid,
    /// Title.
    pub title: String,
    /// Course id.
    pub course_id: Uuid,
    /// Status.
    pub status: ExamStatus,
    /// Settings.
    pub settings: ExamSettings,
    /// Questions in order.
    pub questions: Vec<AdminQuestionItem>,
}

/// One exam with its answer key. Answers are only ever served here.
#[utoipa::path(
    get, path = "/api/v1/admin/exams/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Exam id")),
    responses(
        (status = 200, description = "The exam", body = AdminExamDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such exam", body = Problem, content_type = PROBLEM),
    )
)]
async fn exam_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminExamDetail>> {
    let (exam, questions) = state
        .ports
        .assessment
        .admin_exam(id)
        .await?
        .ok_or_else(|| ApiError::not_found("exam"))?;
    Ok(Json(AdminExamDetail {
        id: exam.id,
        title: exam.title,
        course_id: exam.course_id,
        status: exam.status,
        settings: ExamSettings {
            time_limit_seconds: exam.time_limit_seconds,
            pass_mark: exam.pass_mark,
            attempts_allowed: exam.attempts_allowed,
        },
        questions: questions
            .into_iter()
            .map(|q| AdminQuestionItem {
                id: q.id,
                position: q.position,
                text: q.text,
                options: q.options,
                correct_index: q.correct_index,
            })
            .collect(),
    }))
}

/// Changes exam settings. Not built yet: answers 501.
#[utoipa::path(
    patch, path = "/api/v1/admin/exams/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Exam id")),
    responses(
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 501, description = "Not built yet", body = Problem, content_type = PROBLEM),
    )
)]
async fn update_exam(_admin: AdminUser, ApiPath(_id): ApiPath<Uuid>) -> ApiResult<StatusCode> {
    Err(not_built("exam editing"))
}

/// Replaces a question. Not built yet: answers 501.
#[utoipa::path(
    put, path = "/api/v1/admin/exams/{id}/questions/{qid}", tag = "admin",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Exam id"),
        ("qid" = Uuid, Path, description = "Question id"),
    ),
    responses(
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 501, description = "Not built yet", body = Problem, content_type = PROBLEM),
    )
)]
async fn update_question(
    _admin: AdminUser,
    ApiPath(_ids): ApiPath<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    Err(not_built("exam editing"))
}

// ---------------------------------------------------------------------------------------------
// Articles

/// An article in the admin list.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminArticle {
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
    /// Views; `null` (not counted in Phase 1).
    pub views: Option<i64>,
    /// Publication time (RFC 3339), if set.
    pub published_at: Option<String>,
}

/// Every article (all statuses), newest first.
#[utoipa::path(
    get, path = "/api/v1/admin/articles", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Articles", body = Vec<AdminArticle>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
async fn list_articles(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<Vec<AdminArticle>>> {
    let rows = state.ports.catalog.admin_articles().await?;
    Ok(Json(
        rows.into_iter()
            .map(|a| AdminArticle {
                id: a.id,
                slug: a.slug,
                title: a.title,
                tag: a.tag,
                author_name: a.author_name,
                status: a.status,
                views: None,
                published_at: a.published_at.map(rfc3339),
            })
            .collect(),
    ))
}

/// Creates an article. Not built yet: answers 501.
#[utoipa::path(
    post, path = "/api/v1/admin/articles", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 501, description = "Not built yet", body = Problem, content_type = PROBLEM),
    )
)]
async fn create_article(_admin: AdminUser) -> ApiResult<StatusCode> {
    Err(not_built("article editing"))
}

/// Changes an article. Not built yet: answers 501.
#[utoipa::path(
    patch, path = "/api/v1/admin/articles/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Article id")),
    responses(
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 501, description = "Not built yet", body = Problem, content_type = PROBLEM),
    )
)]
async fn update_article(_admin: AdminUser, ApiPath(_id): ApiPath<Uuid>) -> ApiResult<StatusCode> {
    Err(not_built("article editing"))
}

// ---------------------------------------------------------------------------------------------
// Payments

/// An order in the admin list.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminPayment {
    /// Order id.
    pub id: Uuid,
    /// Buyer.
    pub user_id: Uuid,
    /// Buyer's display name; `null` without a profile.
    pub user_name: Option<String>,
    /// Plan.
    pub plan: Plan,
    /// Period.
    pub period: Period,
    /// Provider.
    pub provider: Provider,
    /// Amount in tiyin.
    pub amount_tiyin: i64,
    /// `pending`, `paid`, `cancelled` (failed or abandoned) or `refunded`.
    pub status: OrderStatus,
    /// Order time (RFC 3339).
    pub created_at: String,
}

/// Payment list filters.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PaymentQuery {
    /// Status.
    #[param(value_type = Option<OrderStatus>)]
    pub status: Option<OrderStatus>,
    /// Cursor from the previous page.
    pub cursor: Option<String>,
    /// Page size, 1–100 (default 20).
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

/// Orders, newest first.
#[utoipa::path(
    get, path = "/api/v1/admin/payments", tag = "admin",
    security(("bearer" = [])),
    params(PaymentQuery),
    responses(
        (status = 200, description = "A page of orders", body = Page<AdminPayment>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid filter or cursor", body = Problem, content_type = PROBLEM),
    )
)]
async fn list_payments(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiQuery(query): ApiQuery<PaymentQuery>,
) -> ApiResult<Json<Page<AdminPayment>>> {
    let page = PageQuery {
        cursor: query.cursor,
        limit: query.limit,
    };
    let limit = page.limit()?;
    let rows = state
        .ports
        .billing
        .orders(query.status, page.after_id()?, page.fetch_limit()?)
        .await?;
    let rows = Page::from_rows(rows, limit, |o| vec![o.id.to_string()]);
    let buyers: Vec<Uuid> = rows.items.iter().map(|o| o.user_id).collect();
    let names = state.names(&buyers).await?;
    Ok(Json(rows.map(|o| AdminPayment {
        user_name: names.get(&o.user_id).cloned(),
        id: o.id,
        user_id: o.user_id,
        plan: o.plan,
        period: o.period,
        provider: o.provider,
        amount_tiyin: o.amount_tiyin,
        status: o.status,
        created_at: rfc3339(o.created_at),
    })))
}

/// Payment totals.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PaymentStats {
    /// Paid and not refunded, all time.
    pub revenue_tiyin: i64,
    /// Paid and not refunded, last 30 days.
    pub revenue_tiyin_30d: i64,
    /// Users whose paid period has not ended.
    pub active_subscriptions: i64,
    /// Cancelled orders.
    pub cancelled: i64,
    /// Refunded orders.
    pub refunded: i64,
}

/// Payment totals.
#[utoipa::path(
    get, path = "/api/v1/admin/payments/stats", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Totals", body = PaymentStats),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
async fn payment_stats(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<PaymentStats>> {
    let s = state.ports.billing.stats().await?;
    Ok(Json(PaymentStats {
        revenue_tiyin: s.revenue_tiyin,
        revenue_tiyin_30d: s.revenue_30d_tiyin,
        active_subscriptions: s.active_subscriptions,
        cancelled: s.cancelled,
        refunded: s.refunded,
    }))
}

// ---------------------------------------------------------------------------------------------
// Labs, settings, audit

/// Lab pools, templates and sessions belong to the lab orchestrator (out of scope): 501.
#[utoipa::path(
    get, path = "/api/v1/admin/labs", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 501, description = "Lab orchestrator not built", body = Problem, content_type = PROBLEM),
    )
)]
async fn labs(_admin: AdminUser) -> ApiResult<StatusCode> {
    Err(ApiError::NotImplemented(
        "lab administration belongs to the lab orchestrator (later phase)".to_owned(),
    ))
}

/// Read-only platform settings, from the server's configuration.
#[utoipa::path(
    get, path = "/api/v1/admin/settings", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Settings", body = AdminSettings),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
async fn settings(
    State(state): State<AdminState>,
    _admin: AdminUser,
) -> ApiResult<Json<AdminSettings>> {
    Ok(Json(state.settings.as_ref().clone()))
}

/// An audit entry.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    /// Id.
    pub id: Uuid,
    /// Administrator who acted.
    pub actor_id: Uuid,
    /// Action, e.g. `user.block`.
    pub action: String,
    /// Target, e.g. `user:<id>`.
    pub target: String,
    /// Time (RFC 3339).
    pub at: String,
    /// Extra facts, e.g. the reason.
    #[schema(value_type = Object)]
    pub details: serde_json::Value,
}

/// The audit log, newest first.
#[utoipa::path(
    get, path = "/api/v1/admin/audit", tag = "admin",
    security(("bearer" = [])),
    params(PageQuery),
    responses(
        (status = 200, description = "A page of entries", body = Page<AuditEntry>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid cursor", body = Problem, content_type = PROBLEM),
    )
)]
async fn audit(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiQuery(page): ApiQuery<PageQuery>,
) -> ApiResult<Json<Page<AuditEntry>>> {
    let limit = page.limit()?;
    let rows = state
        .db
        .audit_page(page.after_id()?, page.fetch_limit()?)
        .await?;
    let rows = Page::from_rows(rows, limit, |r| vec![r.id.to_string()]);
    Ok(Json(rows.map(|r| AuditEntry {
        id: r.id,
        actor_id: r.actor_id,
        action: r.action,
        target: r.target,
        at: rfc3339(r.at),
        details: r.details,
    })))
}

// ---------------------------------------------------------------------------------------------
// Certificates and moderation

/// Revokes a certificate: public verification then reports it as not valid.
#[utoipa::path(
    post, path = "/api/v1/admin/certificates/{id}/revoke", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Certificate id")),
    request_body = Reason,
    responses(
        (status = 204, description = "Revoked"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such certificate, or already revoked", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Missing reason", body = Problem, content_type = PROBLEM),
    )
)]
async fn revoke_certificate(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<Reason>,
) -> ApiResult<StatusCode> {
    let reason = clean_reason(&body.reason)?;
    let certificates = Arc::clone(&state.ports.certificates);
    let changed = state
        .db
        .audited(
            admin.id,
            "certificate.revoke",
            format!("certificate:{id}"),
            json!({ "reason": reason }),
            || async move { certificates.revoke(id, &reason).await },
        )
        .await?;
    if changed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("certificate"))
    }
}

/// Hides a forum thread.
#[utoipa::path(
    post, path = "/api/v1/admin/threads/{id}/hide", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Thread id")),
    responses(
        (status = 204, description = "Hidden"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such thread, or already hidden", body = Problem, content_type = PROBLEM),
    )
)]
async fn hide_thread(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let community = Arc::clone(&state.ports.community);
    let changed = state
        .db
        .audited(
            admin.id,
            "thread.hide",
            format!("thread:{id}"),
            json!({}),
            || async move { community.hide_thread(id, admin.id).await },
        )
        .await?;
    if changed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("thread"))
    }
}

/// Hides a comment.
#[utoipa::path(
    post, path = "/api/v1/admin/comments/{id}/hide", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Comment id")),
    responses(
        (status = 204, description = "Hidden"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such comment, or already hidden", body = Problem, content_type = PROBLEM),
    )
)]
async fn hide_comment(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let community = Arc::clone(&state.ports.community);
    let changed = state
        .db
        .audited(
            admin.id,
            "comment.hide",
            format!("comment:{id}"),
            json!({}),
            || async move { community.hide_comment(id, admin.id).await },
        )
        .await?;
    if changed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found("comment"))
    }
}
