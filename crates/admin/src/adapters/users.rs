//! Accounts: list, detail, invitations, roles, block, password reset, sessions. Profiles are in our
//! database; sign-in, roles and sessions are in Keycloak, behind `accounts::identity`.

use std::collections::HashMap;

use accounts::app::UserFilter;
use accounts::domain::{AccountStatus, Locale};
use accounts::identity::{Identity, IdentityError, LinkPurpose, NewIdentity, Role};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use billing::app::BillingAdmin;
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::i18n::RequestLocale;
use platform::pagination::{Page, PageQuery, bad_cursor};
use platform::time_fmt::{parse_rfc3339, rfc3339};
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::http::{AdminState, PROBLEM, Reason, clean_reason, identity_error};
use super::payments::AdminPayment;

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
    pub status: AccountStatus,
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
    #[param(value_type = Option<AccountStatus>)]
    pub status: Option<AccountStatus>,
    /// Cursor from the previous page.
    pub cursor: Option<String>,
    /// Page size, 1–100 (default 20).
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

/// The search text of the user list: trimmed, `None` when empty.
pub(super) fn clean_search(q: Option<&str>) -> ApiResult<Option<String>> {
    match q.map(str::trim) {
        None | Some("") => Ok(None),
        Some(q) if q.chars().count() > 100 => Err(ApiError::field(
            "q",
            "length",
            platform::texts::at_most_chars(100),
        )),
        Some(q) => Ok(Some(q.to_owned())),
    }
}

/// The accounts filter for a search text, a current plan and a status.
pub(super) async fn user_filter(
    billing: &dyn BillingAdmin,
    q: Option<String>,
    plan: Option<Plan>,
    status: Option<AccountStatus>,
) -> anyhow::Result<UserFilter> {
    let mut filter = UserFilter {
        q,
        status,
        ..UserFilter::default()
    };
    match plan {
        None => {}
        Some(Plan::Free) => filter.except = billing.subscribers(None).await?,
        Some(plan) => filter.only = Some(billing.subscribers(Some(plan)).await?),
    }
    Ok(filter)
}

/// The position after which the next page of accounts starts: join time and id.
fn joined_after(page: &PageQuery) -> ApiResult<Option<(OffsetDateTime, Uuid)>> {
    let Some(parts) = page.cursor_parts()? else {
        return Ok(None);
    };
    match parts.as_slice() {
        [at, id] => Ok(Some((
            parse_rfc3339(at).ok_or_else(bad_cursor)?,
            Uuid::parse_str(id).map_err(|_| bad_cursor())?,
        ))),
        _ => Err(bad_cursor()),
    }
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
pub(super) async fn list_users(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiQuery(query): ApiQuery<UserQuery>,
) -> ApiResult<Json<Page<AdminUserItem>>> {
    let page = PageQuery {
        cursor: query.cursor,
        limit: query.limit,
    };
    let limit = page.limit()?;
    let after = joined_after(&page)?;
    let filter = user_filter(
        state.ports.billing.as_ref(),
        clean_search(query.q.as_deref())?,
        query.plan,
        query.status,
    )
    .await?;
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
        status: p.status,
        registered_at: rfc3339(p.joined_at),
        id: p.id,
        display_name: p.display_name,
        email: p.email,
    })))
}

/// An account with the teacher role.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminTeacher {
    /// Keycloak user id.
    pub id: Uuid,
    /// Display name.
    pub display_name: String,
    /// E-mail from the last token seen.
    pub email: Option<String>,
    /// `active`, or `invited` when the person has not signed in yet. Blocked accounts are left out.
    pub status: AccountStatus,
}

/// Teacher search.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TeacherQuery {
    /// Text in name or e-mail (1–100 characters).
    pub q: Option<String>,
    /// Cursor from the previous page.
    pub cursor: Option<String>,
    /// Page size, 1–100 (default 20).
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

/// Accounts with the teacher role that are not blocked, newest first: who can be given a live
/// lesson. The roles are the copy in our profiles (D-114): Keycloak's as of the person's newest
/// token, or of the last change through this API.
#[utoipa::path(
    get, path = "/api/v1/admin/teachers", tag = "admin",
    security(("bearer" = [])),
    params(TeacherQuery),
    responses(
        (status = 200, description = "A page of teachers", body = Page<AdminTeacher>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid search or cursor", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn list_teachers(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiQuery(query): ApiQuery<TeacherQuery>,
) -> ApiResult<Json<Page<AdminTeacher>>> {
    let page = PageQuery {
        cursor: query.cursor,
        limit: query.limit,
    };
    let limit = page.limit()?;
    let after = joined_after(&page)?;
    let filter = UserFilter {
        q: clean_search(query.q.as_deref())?,
        role: Some(Role::Teacher),
        without_blocked: true,
        ..UserFilter::default()
    };
    let rows = state
        .ports
        .accounts
        .users(&filter, after, page.fetch_limit()?)
        .await?;
    let rows = Page::from_rows(rows, limit, |p| {
        vec![rfc3339(p.joined_at), p.id.to_string()]
    });
    Ok(Json(rows.map(|p| AdminTeacher {
        id: p.id,
        display_name: p.display_name,
        email: p.email,
        status: p.status,
    })))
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
pub(super) async fn block_user(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<Reason>,
) -> ApiResult<StatusCode> {
    let reason = clean_reason(&body.reason)?;
    if id == admin.id {
        return Err(ApiError::Unprocessable(crate::texts::cannot_block_self()));
    }
    let mut change = state.db.change(admin.id).await?;
    let changed = state
        .ports
        .accounts
        .set_blocked(change.conn(), id, Some(&reason))
        .await?;
    if !changed {
        return Err(ApiError::not_found(crate::texts::user_not_found()));
    }
    change
        .commit(
            "user.block",
            format!("user:{id}"),
            json!({ "reason": reason }),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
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
pub(super) async fn unblock_user(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let mut change = state.db.change(admin.id).await?;
    let changed = state
        .ports
        .accounts
        .set_blocked(change.conn(), id, None)
        .await?;
    if !changed {
        return Err(ApiError::not_found(crate::texts::user_not_found()));
    }
    change
        .commit("user.unblock", format!("user:{id}"), json!({}))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Body of `POST /admin/users`.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateUser {
    /// E-mail; also the sign-in name.
    pub email: String,
    /// First name (1–100 characters).
    pub first_name: String,
    /// Last name (1–100 characters).
    pub last_name: String,
    /// Extra roles; every account is a student.
    #[serde(default)]
    pub roles: Vec<Role>,
    /// The person's language: the invitation e-mail, the sign-in pages and the new profile use
    /// it. Absent: the language of this request (`Accept-Language`, else `uz`).
    #[serde(default)]
    pub locale: Option<Locale>,
}

/// A created account.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatedUser {
    /// Keycloak user id.
    pub id: Uuid,
    /// Whether the invitation was e-mailed. If not, the account exists and the invitation can be
    /// sent again.
    pub invite_sent: bool,
}

fn clean_name(field: &str, value: &str) -> ApiResult<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 100 {
        return Err(ApiError::field(
            field,
            "length",
            platform::texts::length_between(1, 100),
        ));
    }
    Ok(value.to_owned())
}

fn clean_email(value: &str) -> ApiResult<String> {
    let value = value.trim().to_lowercase();
    if value.len() > 254 || !validator::ValidateEmail::validate_email(&value) {
        return Err(ApiError::field(
            "email",
            "email",
            crate::texts::email_invalid(),
        ));
    }
    Ok(value)
}

/// E-mails a link and records it.
async fn send_link(
    state: &AdminState,
    admin: Uuid,
    user: Uuid,
    action: &str,
    purpose: LinkPurpose,
) -> ApiResult<()> {
    let identity = state.identity()?;
    let intent = state
        .db
        .intent(admin, action, format!("user:{user}"), json!({}))
        .await?;
    let result = identity.send_link(user, purpose).await;
    state.settle(intent, result).await
}

/// Creates an account in Keycloak and e-mails an invitation: the person confirms the address and
/// chooses a password. The account is `invited` until its first sign-in. If an earlier attempt
/// stopped half-way, repeating it finishes the job.
#[utoipa::path(
    post, path = "/api/v1/admin/users", tag = "admin",
    security(("bearer" = [])),
    request_body = CreateUser,
    responses(
        (status = 201, description = "Created", body = CreatedUser),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 409, description = "An account with this e-mail exists", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid e-mail or name", body = Problem, content_type = PROBLEM),
        (status = 503, description = "Keycloak is not configured or does not answer", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn create_user(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    RequestLocale(request_locale): RequestLocale,
    ApiJson(body): ApiJson<CreateUser>,
) -> ApiResult<(StatusCode, Json<CreatedUser>)> {
    let new = NewIdentity {
        email: clean_email(&body.email)?,
        first_name: clean_name("firstName", &body.first_name)?,
        last_name: clean_name("lastName", &body.last_name)?,
        locale: body.locale.unwrap_or(request_locale),
    };
    let identity = state.identity()?;
    let accounts = &state.ports.accounts;
    let intent = state
        .db
        .intent(
            admin.id,
            "user.create",
            "user:new".to_owned(),
            json!({ "email": new.email, "roles": body.roles }),
        )
        .await?;
    let result = async {
        let id = match identity.create(&new).await {
            Err(IdentityError::EmailTaken) => {
                // An account without a profile is the rest of an interrupted attempt.
                let existing = identity.find_by_email(&new.email).await?;
                let id = existing.ok_or(IdentityError::EmailTaken)?;
                let profile = accounts
                    .account(id)
                    .await
                    .map_err(IdentityError::Unavailable)?;
                if profile.is_some() {
                    return Err(IdentityError::EmailTaken);
                }
                // Created without this language, or with another: the invitation uses this one.
                identity.set_locale(id, new.locale).await?;
                id
            }
            other => other?,
        };
        if !body.roles.is_empty() {
            identity.set_roles(id, &body.roles).await?;
        }
        Ok(id)
    }
    .await;
    let id = match result {
        Ok(id) => id,
        Err(error) => return state.settle(intent, Err(error)).await,
    };
    let mut follow_up = intent.follow_up().await?;
    let name = format!("{} {}", new.first_name, new.last_name);
    accounts
        .add_invited(
            follow_up.conn(),
            id,
            &new.email,
            &name,
            &body.roles,
            new.locale,
        )
        .await?;
    follow_up.commit(Some(format!("user:{id}"))).await?;
    let invite_sent = send_link(&state, admin.id, id, "user.invite", LinkPurpose::Invite)
        .await
        .is_ok();
    Ok((StatusCode::CREATED, Json(CreatedUser { id, invite_sent })))
}

/// A sign-in session.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserSession {
    /// Address the person signed in from.
    pub ip_address: Option<String>,
    /// Start (RFC 3339).
    pub started_at: String,
    /// Last use (RFC 3339).
    pub last_access_at: String,
    /// Apps used in this session.
    pub clients: Vec<String>,
}

/// What Keycloak knows about an account.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserIdentity {
    /// Whether the e-mail address is confirmed.
    pub email_verified: bool,
    /// Whether the account may sign in.
    pub enabled: bool,
    /// Whether two-factor sign-in is set up.
    pub two_factor: bool,
    /// Roles besides `student`.
    pub roles: Vec<Role>,
    /// Open sessions.
    pub sessions: Vec<UserSession>,
}

impl From<Identity> for UserIdentity {
    fn from(i: Identity) -> Self {
        Self {
            email_verified: i.email_verified,
            enabled: i.enabled,
            two_factor: i.two_factor,
            roles: i.roles,
            sessions: i
                .sessions
                .into_iter()
                .map(|s| UserSession {
                    ip_address: s.ip_address,
                    started_at: rfc3339(s.started_at),
                    last_access_at: rfc3339(s.last_access_at),
                    clients: s.clients,
                })
                .collect(),
        }
    }
}

/// What an account learned.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserLearning {
    /// Courses enrolled in.
    pub courses: i64,
    /// Courses finished.
    pub courses_completed: i64,
    /// Labs finished.
    pub labs_completed: i64,
}

/// One account.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminUserDetail {
    /// Keycloak user id.
    pub id: Uuid,
    /// Display name.
    pub display_name: String,
    /// E-mail.
    pub email: Option<String>,
    /// Headline.
    pub headline: Option<String>,
    /// City.
    pub city: Option<String>,
    /// Current plan.
    pub plan: Plan,
    /// Status.
    pub status: AccountStatus,
    /// Profile creation time (RFC 3339).
    pub registered_at: String,
    /// When the open invitation was made (RFC 3339).
    pub invited_at: Option<String>,
    /// When the account was blocked (RFC 3339).
    pub blocked_at: Option<String>,
    /// Why the account is blocked.
    pub blocked_reason: Option<String>,
    /// Roles and sessions; `null` when Keycloak is not configured or does not answer.
    pub identity: Option<UserIdentity>,
    /// Learning totals.
    pub learning: UserLearning,
    /// The latest 10 orders.
    pub payments: Vec<AdminPayment>,
}

const LATEST_ORDERS: i64 = 10;

/// One account with its roles, sessions, learning totals and latest orders.
#[utoipa::path(
    get, path = "/api/v1/admin/users/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "User id")),
    responses(
        (status = 200, description = "The account", body = AdminUserDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such account", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn user_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminUserDetail>> {
    let ports = &state.ports;
    let account = ports
        .accounts
        .account(id)
        .await?
        .ok_or_else(|| ApiError::not_found(crate::texts::user_not_found()))?;
    let identity = match &ports.identity {
        None => None,
        Some(identity) => match identity.identity(id).await {
            Ok(identity) => Some(identity.into()),
            // The rest of the page is still useful without Keycloak; the cause is logged.
            Err(error) => {
                let _ = identity_error(error);
                None
            }
        },
    };
    let plan = ports
        .billing
        .paid_plans(&[id])
        .await?
        .first()
        .map_or(Plan::Free, |(_, plan)| *plan);
    let totals = ports.learning.totals(id).await?;
    let name = Some(account.profile.display_name.clone());
    let payments = ports
        .billing
        .orders_of(id, LATEST_ORDERS)
        .await?
        .into_iter()
        .map(|o| AdminPayment::new(o, name.clone()))
        .collect();
    Ok(Json(AdminUserDetail {
        id,
        display_name: account.profile.display_name,
        email: account.profile.email,
        headline: account.headline,
        city: account.city,
        plan,
        status: account.profile.status,
        registered_at: rfc3339(account.profile.joined_at),
        invited_at: account.invited_at.map(rfc3339),
        blocked_at: account.blocked_at.map(rfc3339),
        blocked_reason: account.blocked_reason,
        identity,
        learning: UserLearning {
            courses: totals.courses_enrolled,
            courses_completed: totals.courses_completed,
            labs_completed: totals.labs_completed,
        },
        payments,
    }))
}

/// Body of `PUT /admin/users/{id}/roles`.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetRoles {
    /// The roles the account has from now on, besides `student`.
    pub roles: Vec<Role>,
}

/// Replaces an account's roles. They are in the person's tokens from the next token refresh
/// (within 5 minutes); lists that go by role (teachers) have them at once.
#[utoipa::path(
    put, path = "/api/v1/admin/users/{id}/roles", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "User id")),
    request_body = SetRoles,
    responses(
        (status = 204, description = "Changed"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such account", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Unknown role, or taking away your own admin role", body = Problem, content_type = PROBLEM),
        (status = 503, description = "Keycloak is not configured or does not answer", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn set_roles(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<SetRoles>,
) -> ApiResult<StatusCode> {
    if id == admin.id && !body.roles.contains(&Role::KubesecAdmin) {
        return Err(ApiError::Unprocessable(
            crate::texts::cannot_drop_own_admin(),
        ));
    }
    let identity = state.identity()?;
    let intent = state
        .db
        .intent(
            admin.id,
            "user.set_roles",
            format!("user:{id}"),
            json!({ "roles": body.roles }),
        )
        .await?;
    if let Err(error) = identity.set_roles(id, &body.roles).await {
        return state.settle(intent, Err(error)).await;
    }
    // Our copy of the roles (D-114). Without a profile the person's first call stores them.
    let mut follow_up = intent.follow_up().await?;
    state
        .ports
        .accounts
        .set_roles(follow_up.conn(), id, &body.roles)
        .await?;
    follow_up.commit(None).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sends the invitation again. The earlier link stays valid until it expires (3 days).
#[utoipa::path(
    post, path = "/api/v1/admin/users/{id}/invite", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "User id")),
    responses(
        (status = 204, description = "E-mailed"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such account", body = Problem, content_type = PROBLEM),
        (status = 409, description = "The account is not waiting for its first sign-in", body = Problem, content_type = PROBLEM),
        (status = 503, description = "Keycloak is not configured or cannot send mail", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn resend_invite(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let account = state
        .ports
        .accounts
        .account(id)
        .await?
        .ok_or_else(|| ApiError::not_found(crate::texts::user_not_found()))?;
    if account.profile.status != AccountStatus::Invited {
        return Err(ApiError::Conflict(
            crate::texts::not_waiting_for_first_sign_in(),
        ));
    }
    send_link(&state, admin.id, id, "user.invite", LinkPurpose::Invite).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// E-mails a link to choose a new password (valid for 1 hour). The old password keeps working
/// until then.
#[utoipa::path(
    post, path = "/api/v1/admin/users/{id}/reset-password", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "User id")),
    responses(
        (status = 204, description = "E-mailed"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such account", body = Problem, content_type = PROBLEM),
        (status = 503, description = "Keycloak is not configured or cannot send mail", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn reset_password(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let purpose = LinkPurpose::ResetPassword;
    send_link(&state, admin.id, id, "user.reset_password", purpose).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Ends every session of an account. Access tokens already issued work until they expire (at most
/// 5 minutes); to shut an account out at once, block it.
#[utoipa::path(
    delete, path = "/api/v1/admin/users/{id}/sessions", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "User id")),
    responses(
        (status = 204, description = "Ended"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such account", body = Problem, content_type = PROBLEM),
        (status = 503, description = "Keycloak is not configured or does not answer", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn end_sessions(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let identity = state.identity()?;
    let intent = state
        .db
        .intent(
            admin.id,
            "user.end_sessions",
            format!("user:{id}"),
            json!({}),
        )
        .await?;
    let result = identity.end_sessions(id).await;
    state.settle(intent, result).await?;
    Ok(StatusCode::NO_CONTENT)
}
