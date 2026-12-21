//! CSV exports: requested here, made by the worker ([`Exporter`]), downloaded by the administrator
//! who asked for them (docs/decisions.md D-55).

use std::collections::HashMap;
use std::sync::Arc;

use accounts::app::{AccountsAdmin, AccountsQueries, ProfileSummary, UserFilter};
use accounts::domain::AccountStatus;
use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use billing::app::BillingAdmin;
use billing::domain::OrderStatus;
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath};
use platform::i18n::Locale;
use platform::time_fmt::rfc3339;
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use super::db::{ExportRow, PgAdmin};
use super::http::{AdminState, PROBLEM};
use super::users::{clean_search, user_filter};
use crate::texts;

/// How long a finished export can be downloaded.
pub(crate) const KEEP: Duration = Duration::hours(24);
/// Exports in the list.
const LISTED: i64 = 20;
/// Rows read from the other modules at a time.
const BATCH: i64 = 500;

platform::string_enum! {
    /// State of an export.
    pub enum ExportStatus {
        /// Waiting for the worker.
        Queued = "queued",
        /// Being made.
        Running = "running",
        /// Ready to download.
        Done = "done",
        /// Given up after three attempts.
        Failed = "failed",
    }
}

/// Which payments to export.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PaymentExport {
    /// Only this status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<OrderStatus>,
}

/// Which accounts to export; the filters of the user list.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UserExport {
    /// Text in name or e-mail (1–100 characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q: Option<String>,
    /// Only this current plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    /// Only this status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<AccountStatus>,
}

/// What to export; `kind` says which.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ExportSpec {
    /// Payments.
    Payments(PaymentExport),
    /// Accounts.
    Users(UserExport),
}

impl ExportSpec {
    fn name(&self) -> &'static str {
        match self {
            Self::Payments(_) => "payments",
            Self::Users(_) => "users",
        }
    }
}

/// A CSV export.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Export {
    /// Id.
    pub id: Uuid,
    /// What is in it.
    pub spec: ExportSpec,
    /// State.
    pub status: ExportStatus,
    /// Number of rows without the header, once done.
    pub rows: Option<i32>,
    /// Request time (RFC 3339).
    pub created_at: String,
    /// End of the work (RFC 3339).
    pub finished_at: Option<String>,
    /// When the export is deleted (RFC 3339).
    pub expires_at: String,
}

impl Export {
    fn new(row: ExportRow) -> anyhow::Result<Self> {
        Ok(Self {
            id: row.id,
            spec: serde_json::from_value(row.spec)?,
            status: row.status.parse()?,
            rows: row.rows,
            created_at: rfc3339(row.created_at),
            finished_at: row.finished_at.map(rfc3339),
            expires_at: rfc3339(row.created_at + KEEP),
        })
    }
}

/// Asks for a CSV export. The worker makes it; poll `GET /admin/exports/{id}` until it is `done`.
#[utoipa::path(
    post, path = "/api/v1/admin/exports", tag = "admin",
    security(("bearer" = [])),
    request_body = ExportSpec,
    responses(
        (status = 202, description = "Queued", body = Export),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Invalid filter", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn create_export(
    State(state): State<AdminState>,
    admin: AdminUser,
    ApiJson(mut spec): ApiJson<ExportSpec>,
) -> ApiResult<(StatusCode, Json<Export>)> {
    if let ExportSpec::Users(users) = &mut spec {
        users.q = clean_search(users.q.as_deref())?;
    }
    let stored = serde_json::to_value(&spec).map_err(anyhow::Error::from)?;
    let mut change = state.db.change(admin.0.id).await?;
    let row = PgAdmin::add_export(change.conn(), admin.0.id, &stored).await?;
    let target = format!("export:{}", row.id);
    change.commit("export.create", target, stored).await?;
    Ok((StatusCode::ACCEPTED, Json(Export::new(row)?)))
}

/// The administrator's own latest exports, newest first.
#[utoipa::path(
    get, path = "/api/v1/admin/exports", tag = "admin",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Up to 20 exports", body = Vec<Export>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn list_exports(
    State(state): State<AdminState>,
    admin: AdminUser,
) -> ApiResult<Json<Vec<Export>>> {
    let rows = state.db.exports_of(admin.0.id, LISTED).await?;
    let exports: anyhow::Result<Vec<Export>> = rows.into_iter().map(Export::new).collect();
    Ok(Json(exports?))
}

/// One of the administrator's own exports.
#[utoipa::path(
    get, path = "/api/v1/admin/exports/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Export id")),
    responses(
        (status = 200, description = "The export", body = Export),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "Unknown, expired or somebody else's", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn export_detail(
    State(state): State<AdminState>,
    admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<Export>> {
    let row = state.db.export_of(admin.0.id, id).await?;
    Ok(Json(Export::new(row.ok_or_else(|| {
        ApiError::not_found(texts::export_not_found())
    })?)?))
}

/// The CSV file (UTF-8 with a byte order mark, comma separated, RFC 4180 quoting).
#[utoipa::path(
    get, path = "/api/v1/admin/exports/{id}/file", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Export id")),
    responses(
        (status = 200, description = "The file", body = String, content_type = "text/csv"),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "Unknown, expired or somebody else's", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Not ready", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn export_file(
    State(state): State<AdminState>,
    admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<impl IntoResponse> {
    let row = state.db.export_of(admin.0.id, id).await?;
    let export = Export::new(row.ok_or_else(|| ApiError::not_found(texts::export_not_found()))?)?;
    let content = state
        .db
        .export_content(admin.0.id, id)
        .await?
        .ok_or_else(|| ApiError::Conflict(texts::export_not_ready()))?;
    let day = export.created_at.get(..10).unwrap_or_default();
    let disposition = format!(
        "attachment; filename=\"kubesec-{}-{day}.csv\"",
        export.spec.name()
    );
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
            (header::CONTENT_DISPOSITION, disposition),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        content,
    ))
}

// ---------------------------------------------------------------------------------------------
// The worker's side

/// One line of CSV (RFC 4180, CRLF). Cells that a spreadsheet would run as a formula get a leading
/// apostrophe: names and e-mails are chosen by users.
fn push_line<const N: usize>(out: &mut String, cells: [&str; N]) {
    for (i, cell) in cells.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let formula = cell.starts_with(['=', '+', '-', '@', '\t', '\r']);
        if !formula && !cell.contains([',', '"', '\n', '\r']) {
            out.push_str(cell);
            continue;
        }
        out.push('"');
        if formula {
            out.push('\'');
        }
        out.push_str(&cell.replace('"', "\"\""));
        out.push('"');
    }
    out.push_str("\r\n");
}

/// Tiyin as so'm with two decimals.
fn sum(tiyin: i64) -> String {
    format!("{}.{:02}", tiyin / 100, tiyin % 100)
}

/// Makes the requested exports. Several workers can run it at the same time.
#[derive(Clone)]
pub struct Exporter {
    db: PgAdmin,
    accounts: Arc<dyn AccountsAdmin>,
    profiles: Arc<dyn AccountsQueries>,
    billing: Arc<dyn BillingAdmin>,
}

impl std::fmt::Debug for Exporter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Exporter").finish_non_exhaustive()
    }
}

impl Exporter {
    /// Over the admin storage and the modules the rows come from.
    pub fn new(
        db: PgAdmin,
        accounts: Arc<dyn AccountsAdmin>,
        profiles: Arc<dyn AccountsQueries>,
        billing: Arc<dyn BillingAdmin>,
    ) -> Self {
        Self {
            db,
            accounts,
            profiles,
            billing,
        }
    }

    /// Makes the waiting exports, oldest first, and returns how many were made. Stops at the first
    /// failure; that export is tried again in the next run, three times in all.
    pub async fn run_due(&self) -> anyhow::Result<u32> {
        let mut made = 0;
        while let Some(job) = self.db.claim_export().await? {
            let result = match serde_json::from_value(job.spec.clone()) {
                Ok(spec) => self.make(&spec, job.requested_by).await,
                Err(e) => Err(e.into()),
            };
            match result {
                Ok((rows, content)) => {
                    self.db.finish_export(&job, rows, &content).await?;
                    made += 1;
                }
                Err(e) => {
                    self.db.fail_export(&job).await?;
                    return Err(e.context(format!("export {}", job.id)));
                }
            }
        }
        Ok(made)
    }

    /// One export, its headers in the language of the administrator who asked for it (D-204).
    async fn make(&self, spec: &ExportSpec, requested_by: Uuid) -> anyhow::Result<(i32, String)> {
        let locale = self
            .profiles
            .profile(requested_by)
            .await?
            .map(|p| p.locale)
            .unwrap_or_default();
        match spec {
            ExportSpec::Payments(filter) => self.payments(filter, locale).await,
            ExportSpec::Users(filter) => self.users(filter, locale).await,
        }
    }

    /// Deletes exports after a day.
    pub async fn purge(&self) -> anyhow::Result<u64> {
        self.db
            .delete_exports_before(OffsetDateTime::now_utc() - KEEP)
            .await
    }

    async fn payments(
        &self,
        filter: &PaymentExport,
        locale: Locale,
    ) -> anyhow::Result<(i32, String)> {
        let mut out = String::from("\u{feff}");
        let header = [
            texts::csv_id(),
            texts::csv_created_at(),
            texts::csv_user_id(),
            texts::csv_user_name(),
            texts::csv_email(),
            texts::csv_plan(),
            texts::csv_period(),
            texts::csv_provider(),
            texts::csv_amount(),
            texts::csv_status(),
        ]
        .map(|text| text.render(locale));
        push_line(&mut out, header.each_ref().map(String::as_str));
        let mut rows = 0;
        let mut before = None;
        loop {
            let orders = self.billing.orders(filter.status, before, BATCH).await?;
            let Some(last) = orders.last() else {
                return Ok((rows, out));
            };
            before = Some(last.id);
            let mut buyers: Vec<Uuid> = orders.iter().map(|o| o.user_id).collect();
            buyers.sort_unstable();
            buyers.dedup();
            let buyers: HashMap<Uuid, ProfileSummary> = self
                .profiles
                .profiles(&buyers)
                .await?
                .into_iter()
                .map(|p| (p.id, p))
                .collect();
            for o in orders {
                let buyer = buyers.get(&o.user_id);
                push_line(
                    &mut out,
                    [
                        &o.id.to_string(),
                        &rfc3339(o.created_at),
                        &o.user_id.to_string(),
                        buyer.map_or("", |p| &p.display_name),
                        buyer.and_then(|p| p.email.as_deref()).unwrap_or_default(),
                        o.plan.as_str(),
                        o.period.as_str(),
                        o.provider.as_str(),
                        &sum(o.amount_tiyin),
                        o.status.as_str(),
                    ],
                );
                rows += 1;
            }
        }
    }

    async fn users(&self, filter: &UserExport, locale: Locale) -> anyhow::Result<(i32, String)> {
        let filter: UserFilter = user_filter(
            self.billing.as_ref(),
            filter.q.clone(),
            filter.plan,
            filter.status,
        )
        .await?;
        let mut out = String::from("\u{feff}");
        let header = [
            texts::csv_id(),
            texts::csv_registered_at(),
            texts::csv_name(),
            texts::csv_email(),
            texts::csv_plan(),
            texts::csv_status(),
        ]
        .map(|text| text.render(locale));
        push_line(&mut out, header.each_ref().map(String::as_str));
        let mut rows = 0;
        let mut after = None;
        loop {
            let users = self.accounts.users(&filter, after, BATCH).await?;
            let Some(last) = users.last() else {
                return Ok((rows, out));
            };
            after = Some((last.joined_at, last.id));
            let ids: Vec<Uuid> = users.iter().map(|p| p.id).collect();
            let plans: HashMap<Uuid, Plan> =
                self.billing.paid_plans(&ids).await?.into_iter().collect();
            for p in users {
                push_line(
                    &mut out,
                    [
                        &p.id.to_string(),
                        &rfc3339(p.joined_at),
                        &p.display_name,
                        p.email.as_deref().unwrap_or_default(),
                        plans.get(&p.id).unwrap_or(&Plan::Free).as_str(),
                        p.status.as_str(),
                    ],
                );
                rows += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line<const N: usize>(cells: [&str; N]) -> String {
        let mut out = String::new();
        push_line(&mut out, cells);
        out
    }

    #[test]
    fn cells_are_quoted_when_needed() {
        assert_eq!(line(["a", "", "b c"]), "a,,b c\r\n");
        assert_eq!(
            line(["a,b", "say \"hi\"", "two\nlines"]),
            "\"a,b\",\"say \"\"hi\"\"\",\"two\nlines\"\r\n"
        );
    }

    #[test]
    fn formulas_are_disarmed() {
        for cell in ["=1+1", "+1", "-1", "@SUM(A1)", "\t=1", "\r=1"] {
            assert_eq!(line([cell]), format!("\"'{cell}\"\r\n"));
        }
        assert_eq!(
            line(["=HYPERLINK(\"http://x\")"]),
            "\"'=HYPERLINK(\"\"http://x\"\")\"\r\n"
        );
    }

    #[test]
    fn amounts_have_two_decimals() {
        assert_eq!(sum(14_900_000), "149000.00");
        assert_eq!(sum(5), "0.05");
    }
}
