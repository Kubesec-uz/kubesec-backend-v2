//! Payments: list, totals, one payment, refunds. Orders belong to the billing module.

use axum::Json;
use axum::extract::State;
use billing::app::{OrderSummary, RefundError};
use billing::domain::{OrderStatus, Period, Provider, RefundRefusal, RefundStatus, TxnState};
use platform::auth::AdminUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, ApiPath, ApiQuery};
use platform::pagination::{Page, PageQuery};
use platform::time_fmt::rfc3339;
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::db::Outcome;
use super::http::{AdminState, PROBLEM, Reason, clean_reason};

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

impl AdminPayment {
    pub(super) fn new(o: OrderSummary, user_name: Option<String>) -> Self {
        Self {
            user_name,
            id: o.id,
            user_id: o.user_id,
            plan: o.plan,
            period: o.period,
            provider: o.provider,
            amount_tiyin: o.amount_tiyin,
            status: o.status,
            created_at: rfc3339(o.created_at),
        }
    }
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
pub(super) async fn list_payments(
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
    Ok(Json(rows.map(|o| {
        let name = names.get(&o.user_id).cloned();
        AdminPayment::new(o, name)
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
pub(super) async fn payment_stats(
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

/// A transaction at the payment provider.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PaymentTransaction {
    /// Id.
    pub id: Uuid,
    /// The provider's id (Payme `id`, Click `click_trans_id`).
    pub provider_txn_id: String,
    /// State.
    pub state: TxnState,
    /// Start (RFC 3339).
    pub created_at: String,
    /// When the money was taken (RFC 3339).
    pub performed_at: Option<String>,
    /// When it was cancelled or refunded (RFC 3339).
    pub cancelled_at: Option<String>,
    /// Payme's cancel reason code.
    pub cancel_reason: Option<i32>,
}

/// A refund started in the admin app.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PaymentRefund {
    /// Id.
    pub id: Uuid,
    /// Status; `requested` means that the outcome is not known yet.
    pub status: RefundStatus,
    /// Why.
    pub reason: String,
    /// Administrator.
    pub requested_by: Uuid,
    /// Start (RFC 3339).
    pub created_at: String,
    /// End (RFC 3339).
    pub finished_at: Option<String>,
    /// Why the provider refused it.
    pub failure: Option<RefundRefusal>,
}

/// One payment.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminPaymentDetail {
    /// The order, as in the list.
    pub payment: AdminPayment,
    /// Buyer's e-mail; `null` without a profile.
    pub user_email: Option<String>,
    /// When it was paid (RFC 3339).
    pub paid_at: Option<String>,
    /// When it was cancelled (RFC 3339).
    pub cancelled_at: Option<String>,
    /// When it was refunded (RFC 3339).
    pub refunded_at: Option<String>,
    /// Whether the refund button works: the order is paid and the server runs in sandbox mode.
    pub refundable: bool,
    /// Provider transactions, newest first.
    pub transactions: Vec<PaymentTransaction>,
    /// Refunds started in the admin app, newest first.
    pub refunds: Vec<PaymentRefund>,
}

async fn detail(state: &AdminState, id: Uuid) -> ApiResult<AdminPaymentDetail> {
    let detail = state
        .ports
        .billing
        .order_detail(id)
        .await?
        .ok_or_else(|| ApiError::not_found(crate::texts::payment_not_found()))?;
    let buyer = state.ports.accounts.account(detail.order.user_id).await?;
    let (name, email) = buyer.map_or((None, None), |b| {
        (Some(b.profile.display_name), b.profile.email)
    });
    Ok(AdminPaymentDetail {
        refundable: detail.order.status == OrderStatus::Paid && state.ports.refunds.is_some(),
        payment: AdminPayment::new(detail.order, name),
        user_email: email,
        paid_at: detail.paid_at.map(rfc3339),
        cancelled_at: detail.cancelled_at.map(rfc3339),
        refunded_at: detail.refunded_at.map(rfc3339),
        transactions: detail
            .transactions
            .into_iter()
            .map(|t| PaymentTransaction {
                id: t.id,
                provider_txn_id: t.provider_txn_id,
                state: t.state,
                created_at: rfc3339(t.created_at),
                performed_at: t.performed_at.map(rfc3339),
                cancelled_at: t.cancelled_at.map(rfc3339),
                cancel_reason: t.cancel_reason,
            })
            .collect(),
        refunds: detail
            .refunds
            .into_iter()
            .map(|r| PaymentRefund {
                id: r.id,
                status: r.status,
                reason: r.reason,
                requested_by: r.requested_by,
                created_at: rfc3339(r.created_at),
                finished_at: r.finished_at.map(rfc3339),
                failure: r.failure,
            })
            .collect(),
    })
}

/// One payment with its provider transactions and refunds.
#[utoipa::path(
    get, path = "/api/v1/admin/payments/{id}", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Order id")),
    responses(
        (status = 200, description = "The payment", body = AdminPaymentDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such payment", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn payment_detail(
    State(state): State<AdminState>,
    _admin: AdminUser,
    ApiPath(id): ApiPath<Uuid>,
) -> ApiResult<Json<AdminPaymentDetail>> {
    detail(&state, id).await.map(Json)
}

/// Our words for a provider's refusal (D-217).
fn refusal_text(why: RefundRefusal) -> platform::text::Msg {
    match why {
        RefundRefusal::InsufficientFunds => crate::texts::refusal_insufficient_funds(),
        RefundRefusal::TooLate => crate::texts::refusal_too_late(),
        RefundRefusal::NotRefundable => crate::texts::refusal_not_refundable(),
        RefundRefusal::Other => crate::texts::refusal_other(),
    }
}

/// Refunds a paid order in full and takes back its paid time. Only in sandbox mode; real payments
/// are refunded in the provider's cabinet, and the provider's webhook then reports it here.
/// Repeating an interrupted refund finishes it without paying twice.
#[utoipa::path(
    post, path = "/api/v1/admin/payments/{id}/refund", tag = "admin",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Order id")),
    request_body = Reason,
    responses(
        (status = 200, description = "Refunded", body = AdminPaymentDetail),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 403, description = "Not an administrator", body = Problem, content_type = PROBLEM),
        (status = 404, description = "No such payment", body = Problem, content_type = PROBLEM),
        (status = 409, description = "Not in sandbox mode, not paid, or the provider refused", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Missing reason", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The provider did not answer; the refund may have happened", body = Problem, content_type = PROBLEM),
    )
)]
pub(super) async fn refund_payment(
    State(state): State<AdminState>,
    AdminUser(admin): AdminUser,
    ApiPath(id): ApiPath<Uuid>,
    ApiJson(body): ApiJson<Reason>,
) -> ApiResult<Json<AdminPaymentDetail>> {
    let reason = clean_reason(&body.reason)?;
    let not_paid = || ApiError::Conflict(crate::texts::refund_only_paid());
    let billing = &state.ports.billing;
    let order = billing.order_detail(id).await?;
    let order = order
        .ok_or_else(|| ApiError::not_found(crate::texts::payment_not_found()))?
        .order;
    let Some(gateway) = &state.ports.refunds else {
        return Err(ApiError::Conflict(crate::texts::refund_sandbox_only()));
    };
    if order.status != OrderStatus::Paid {
        return Err(not_paid());
    }
    let intent = state
        .db
        .intent(
            admin.id,
            "payment.refund",
            format!("order:{id}"),
            json!({ "reason": reason, "amountTiyin": order.amount_tiyin }),
        )
        .await?;
    let Some(request) = billing.begin_refund(id, admin.id, &reason).await? else {
        intent.settle(Outcome::Failed).await?;
        return Err(not_paid());
    };
    match gateway.refund(&request).await {
        Ok(()) => {
            let mut follow_up = intent.follow_up().await?;
            billing
                .finish_refund(follow_up.conn(), request.id, admin.id)
                .await?;
            follow_up.commit(None).await?;
            detail(&state, id).await.map(Json)
        }
        Err(RefundError::Refused(why)) => {
            billing.fail_refund(request.id, why).await?;
            intent.settle(Outcome::Failed).await?;
            Err(ApiError::Conflict(crate::texts::refund_refused(
                refusal_text(why),
            )))
        }
        // The money may be back already: both records stay open, and repeating the request sends
        // the same refund id.
        Err(RefundError::Unknown(cause)) => {
            tracing::error!(refund = %request.id, error = %format!("{cause:#}"),
                "the outcome of a refund is unknown");
            Err(ApiError::Unavailable(crate::texts::refund_unknown()))
        }
    }
}
