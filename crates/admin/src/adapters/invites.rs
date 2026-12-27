//! Invite codes of the closed beta (D-289, D-291): make, list, see who came in, take back. The
//! accounts module keeps them; every change is audited, never with the code itself.

use accounts::app::{InviteCode, InviteCodeDraft, InviteCodes, InviteUse};
use accounts::domain::{
    AccountStatus, INVITE_DAYS_MAX, INVITE_NOTE_MAX, INVITE_USES_MAX, InviteCodeStatus,
};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::pagination::{Page, PageQuery};
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::db::PgAdmin;
use super::http::{AdminState, PROBLEM};
use crate::texts;

pub(super) fn router() -> OpenApiRouter<AdminState> {
    OpenApiRouter::new()
        .routes(routes!(list_invite_codes, create_invite_code))
        .routes(routes!(invite_code_detail))
        .routes(routes!(revoke_invite_code))
}

/// An invite code, without the code itself: it was shown once, when it was made.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminInviteCode {
    /// Id.
    pub id: Uuid,
    /// Whom it is for.
    pub note: String,
    /// What it is good for now.
    pub status: InviteCodeStatus,
    /// Accounts it may make.
    pub max_uses: i32,
    /// Accounts it made.
    pub used: i32,
    /// End of its life (RFC 3339).
    pub expires_at: String,
    /// Creation (RFC 3339).
    pub created_at: String,
    /// The administrator who made it; `null` when the account is unknown.
    pub created_by: Option<String>,
    /// When it was taken back (RFC 3339).
    pub revoked_at: Option<String>,
}

impl AdminInviteCode {
    fn new(code: InviteCode, created_by: Option<String>) -> Self {
        Self {
            status: code.status(OffsetDateTime::now_utc()),
            id: code.id,
            note: code.note,
            max_uses: code.max_uses,
            used: code.used,
            expires_at: rfc3339(code.expires_at),
            created_at: rfc3339(code.created_at),
            created_by,
            revoked_at: code.revoked_at.map(rfc3339),
        }
    }
}

/// Body of `POST /admin/invite-codes`.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateInviteCode {
    /// Whom it is for (1–200 characters).
    pub note: String,
    /// Accounts it may make (1–1000).
    #[schema(minimum = 1, maximum = 1000)]
    pub max_uses: i32,
    /// Days it lives (1–365).
    #[schema(minimum = 1, maximum = 365)]
    pub expires_in_days: i32,
}

/// A new invite code.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatedInviteCode {
    /// The code, in groups of four. Only this answer has it: the server keeps its hash.
    pub code: String,
    /// The rest.
    pub invite: AdminInviteCode,
}

/// An account that came in with a code.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminInviteUse {
    /// Keycloak user id.
    pub user_id: Uuid,
    /// Display name.
    pub display_name: String,
    /// E-mail.
    pub email: Option<String>,
    /// `invited` until the first sign-in.
    pub status: AccountStatus,
    /// When the person signed up (RFC 3339).
    pub at: String,
}

impl From<InviteUse> for AdminInviteUse {
    fn from(u: InviteUse) -> Self {
        Self {
            user_id: u.user_id,
            display_name: u.display_name,
            email: u.email,
            status: u.status,
            at: rfc3339(u.at),
        }
    }
}

/// One invite code and who came in with it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminInviteCodeDetail {
    /// The code's facts.
    pub invite: AdminInviteCode,
    /// The accounts, newest first (at most 1000, the most a code makes).
    pub accounts: Vec<AdminInviteUse>,
}

/// Invite codes, newest first.
#[utoipa::path(
    get, path = "/api/v1/admin/invite-codes", tag = "admin",
    security(("bearer" = [])),
    params(PageQuery),
    responses(
        (status = 200, description = "A page of codes", body = Page<AdminInviteCode>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid cursor", body = Problem, content_type = PROBLEM),
    )
)]
async fn list_invite_codes(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiQuery(page): ApiQuery<PageQuery>,
) -> ApiResult<Json<Page<AdminInviteCode>>> {
    let limit = page.limit()?;
    let rows = state
        .invites()?
        .codes(page.after_id()?, page.fetch_limit()?)
        .await?;
    let rows = Page::from_rows(rows, limit, |code| vec![code.id.to_string()]);
    let makers: Vec<Uuid> = rows.items.iter().map(|code| code.created_by).collect();
    let names = state.names(&makers).await?;
    Ok(Json(rows.map(|code| {
        let maker = names.get(&code.created_by).cloned();
        AdminInviteCode::new(code, maker)
    })))
}

/// Makes an invite code. The answer is the only place that ever shows it.
#[utoipa::path(
    post, path = "/api/v1/admin/invite-codes", tag = "admin",
    security(("bearer" = [])),
    request_body = CreateInviteCode,
    responses(
        (status = 201, description = "Made", body = CreatedInviteCode),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid note, number of uses or days", body = Problem, content_type = PROBLEM),
    )
)]
async fn create_invite_code(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiJson(body): ApiJson<CreateInviteCode>,
) -> ApiResult<(StatusCode, Json<CreatedInviteCode>)> {
    let (invite, code) =
        create_invite_code_as(&state.db, state.invites()?.as_ref(), admin.id, &body).await?;
    let maker = state.names(&[admin.id]).await?.remove(&admin.id);
    let created = CreatedInviteCode {
        code,
        invite: AdminInviteCode::new(invite, maker),
    };
    Ok((StatusCode::CREATED, Json(created)))
}

/// Makes an invite code for `by` (the nil UUID: the server itself, `core-api invite-code`), with
/// its audit entry. Returns the code, in groups of four, next to what is kept of it.
pub async fn create_invite_code_as(
    db: &PgAdmin,
    invites: &dyn InviteCodes,
    by: Uuid,
    wanted: &CreateInviteCode,
) -> ApiResult<(InviteCode, String)> {
    let draft = InviteCodeDraft {
        note: platform::input::text("note", &wanted.note, INVITE_NOTE_MAX)?,
        max_uses: platform::input::range("maxUses", wanted.max_uses, 1, INVITE_USES_MAX)?,
        days: platform::input::range("expiresInDays", wanted.expires_in_days, 1, INVITE_DAYS_MAX)?,
    };
    let mut change = db.change(by).await?;
    let (invite, code) = invites.create(change.conn(), by, &draft).await?;
    change
        .commit(
            "invite.create",
            format!("invite:{}", invite.id),
            json!({
                "note": invite.note,
                "maxUses": invite.max_uses,
                "expiresAt": rfc3339(invite.expires_at),
            }),
        )
        .await?;
    Ok((invite, grouped(&code)))
}

/// `ABCDEFGH…` as `ABCD-EFGH-…`, easier to read out and to type.
fn grouped(code: &str) -> String {
    let characters: Vec<char> = code.chars().collect();
    let groups: Vec<String> = characters
        .chunks(4)
        .map(|group| group.iter().collect())
        .collect();
    groups.join("-")
}

/// One invite code and the accounts that came in with it.
#[utoipa::path(
    get, path = "/api/v1/admin/invite-codes/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Invite code id")),
    responses(
        (status = 200, description = "The code", body = AdminInviteCodeDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such code", body = Problem, content_type = PROBLEM),
    )
)]
async fn invite_code_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminInviteCodeDetail>> {
    let invites = state.invites()?;
    let code = invites
        .code(id)
        .await?
        .ok_or_else(|| ApiError::not_found(texts::invite_code_not_found()))?;
    let accounts = invites.uses(id).await?;
    let maker = state
        .names(&[code.created_by])
        .await?
        .remove(&code.created_by);
    Ok(Json(AdminInviteCodeDetail {
        invite: AdminInviteCode::new(code, maker),
        accounts: accounts.into_iter().map(Into::into).collect(),
    }))
}

/// Takes an invite code back: nobody signs up with it any more. Accounts made with it stay.
#[utoipa::path(
    post, path = "/api/v1/admin/invite-codes/{id}/revoke", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Invite code id")),
    responses(
        (status = 204, description = "Revoked"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such code, or revoked already", body = Problem, content_type = PROBLEM),
    )
)]
async fn revoke_invite_code(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<StatusCode> {
    let mut change = state.db.change(admin.id).await?;
    if !state.invites()?.revoke(change.conn(), id).await? {
        return Err(ApiError::not_found(texts::invite_code_not_found()));
    }
    change
        .commit("invite.revoke", format!("invite:{id}"), json!({}))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::grouped;

    #[test]
    fn codes_are_shown_in_groups_of_four() {
        assert_eq!(grouped("ABCDEFGHJKMNPQRS"), "ABCD-EFGH-JKMN-PQRS");
    }
}
