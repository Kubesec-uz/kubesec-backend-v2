//! Plans, checkout, the learner's orders and subscription, and the provider webhooks.

use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use platform::auth::AuthUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::{ApiJson, IdempotencyKey};
use platform::time_fmt::rfc3339;
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::click::{self, Action};
use super::db::{Order, PgBilling};
use super::payme;
use crate::config::BillingConfig;
use crate::domain::{OrderStatus, Period, Provider};
use crate::texts;

/// State of the billing routes.
#[derive(Clone)]
pub struct BillingState {
    pub(crate) db: PgBilling,
    pub(crate) config: Arc<BillingConfig>,
}

impl std::fmt::Debug for BillingState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BillingState").finish_non_exhaustive()
    }
}

impl BillingState {
    /// State over storage and the provider settings.
    pub fn new(db: PgBilling, config: BillingConfig) -> Self {
        Self {
            db,
            config: Arc::new(config),
        }
    }
}

/// Every billing route (OpenAPI-annotated), for a deployment that sells plans and for the API
/// document.
pub fn router() -> OpenApiRouter<BillingState> {
    read_router().merge(payment_router())
}

/// The routes that only read: plans, the user's orders and subscription. A deployment without
/// billing serves these alone (`BillingConfig::enabled`).
pub fn read_router() -> OpenApiRouter<BillingState> {
    OpenApiRouter::new()
        .routes(routes!(plans))
        .routes(routes!(my_orders))
        .routes(routes!(my_subscription))
}

/// The routes that create orders or take payments: checkout and the provider webhooks. The Payme
/// path also answers other HTTP methods with Payme error -32300, as the protocol requires.
fn payment_router() -> OpenApiRouter<BillingState> {
    OpenApiRouter::new()
        .routes(routes!(checkout))
        .routes(routes!(payme_webhook))
        .routes(routes!(click_prepare))
        .routes(routes!(click_complete))
        .route(
            PAYME_PATH,
            axum::routing::get(payme_other)
                .put(payme_other)
                .patch(payme_other)
                .delete(payme_other),
        )
}

const PROBLEM: &str = "application/problem+json";
const PAYME_PATH: &str = "/api/v1/webhooks/payme";

// --- plans ------------------------------------------------------------------------------------

/// A price of a plan.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlanPrice {
    /// Billing period.
    pub period: Period,
    /// Price in tiyin.
    pub amount_tiyin: i64,
}

/// A plan as the pricing page shows it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PlanCard {
    /// Plan code.
    pub code: Plan,
    /// Display name.
    pub name: String,
    /// Feature lines.
    pub features: Vec<String>,
    /// Prices; empty for `free` and for plans not on sale.
    pub prices: Vec<PlanPrice>,
}

/// Plans and prices (public).
#[utoipa::path(
    get, path = "/api/v1/plans", tag = "billing",
    responses((status = 200, description = "Plans in display order", body = Vec<PlanCard>))
)]
async fn plans(State(state): State<BillingState>) -> ApiResult<Json<Vec<PlanCard>>> {
    let rows = state.db.plans().await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(PlanCard {
            code: platform::vocab::decode(&row.code)?,
            name: row.name,
            features: row.features,
            prices: row
                .prices
                .into_iter()
                .map(|(period, amount_tiyin)| PlanPrice {
                    period,
                    amount_tiyin,
                })
                .collect(),
        });
    }
    Ok(Json(out))
}

// --- checkout ---------------------------------------------------------------------------------

/// Body of `POST /checkout`.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckoutRequest {
    /// Plan to buy (`pro` or `team`).
    pub plan: Plan,
    /// Billing period.
    pub period: Period,
    /// Payment provider.
    pub provider: Provider,
}

/// Where to send the buyer.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CheckoutResponse {
    /// Order id.
    pub order_id: Uuid,
    /// Amount in tiyin.
    pub amount_tiyin: i64,
    /// Provider.
    pub provider: Provider,
    /// Provider checkout page; the browser goes there.
    pub redirect_url: String,
}

/// Percent-encodes everything except RFC 3986 unreserved characters.
fn encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len() * 3);
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Soums with two decimals, e.g. 100050 tiyin → `1000.50`.
fn soums(tiyin: i64) -> String {
    format!("{}.{:02}", tiyin / 100, tiyin % 100)
}

/// The provider link for an order, or `None` when the provider is not configured.
fn redirect_url(config: &BillingConfig, order: &Order) -> Option<String> {
    let return_url = format!("{}/checkout/{}", config.public_web_url, order.id);
    match order.provider {
        Provider::Payme => {
            let payme = config.payme.as_ref()?;
            // Merchant API, "Отправка чека по методу GET": base64 of `key=value` pairs joined
            // with `;` after the checkout host.
            let params = format!(
                "m={};ac.{}={};a={};l=uz;c={}",
                payme.merchant_id,
                payme::ACCOUNT_FIELD,
                order.id,
                order.amount_tiyin,
                return_url
            );
            Some(format!(
                "{}/{}",
                payme.checkout_url,
                STANDARD.encode(params)
            ))
        }
        Provider::Click => {
            let click = config.click.as_ref()?;
            let template = click.checkout_url_template.as_ref()?;
            Some(
                template
                    .replace("{service_id}", &encode_component(&click.service_id))
                    .replace("{merchant_id}", &encode_component(&click.merchant_id))
                    .replace("{amount}", &soums(order.amount_tiyin))
                    .replace("{order_id}", &order.id.to_string())
                    .replace("{return_url}", &encode_component(&return_url)),
            )
        }
    }
}

/// Creates an order and returns the provider checkout link. Repeating the request with the same
/// `Idempotency-Key` returns the same order (200).
#[utoipa::path(
    post, path = "/api/v1/checkout", tag = "billing",
    security(("bearer" = [])),
    params(("Idempotency-Key" = String, Header, description = "8–128 characters; one key per purchase attempt")),
    request_body = CheckoutRequest,
    responses(
        (status = 201, description = "Order created", body = CheckoutResponse),
        (status = 200, description = "Same key: the existing order", body = CheckoutResponse),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
        (status = 404, description = "Billing is disabled in this deployment (`KUBESEC_BILLING_ENABLED`)", body = Problem, content_type = PROBLEM),
        (status = 422, description = "Plan not on sale, invalid body or key reused for another purchase", body = Problem, content_type = PROBLEM),
        (status = 503, description = "The provider is not configured", body = Problem, content_type = PROBLEM),
    )
)]
async fn checkout(
    State(state): State<BillingState>,
    user: AuthUser,
    IdempotencyKey(key): IdempotencyKey,
    ApiJson(body): ApiJson<CheckoutRequest>,
) -> ApiResult<(StatusCode, Json<CheckoutResponse>)> {
    let configured = match body.provider {
        Provider::Payme => state.config.payme.is_some(),
        Provider::Click => state
            .config
            .click
            .as_ref()
            .is_some_and(|c| c.checkout_url_template.is_some()),
    };
    if !configured {
        return Err(ApiError::Unavailable(texts::provider_unavailable(
            provider_name(body.provider),
        )));
    }
    if body.plan == Plan::Free {
        return Err(ApiError::field(
            "plan",
            "not-for-sale",
            texts::free_plan_not_sold(),
        ));
    }
    let amount = state
        .db
        .price(body.plan, body.period)
        .await?
        .ok_or_else(|| ApiError::field("period", "not-for-sale", texts::no_price_for_period()))?;
    let (order, created) = state
        .db
        .create_order(user.id, &key, body.plan, body.period, body.provider, amount)
        .await?;
    if (order.plan, order.period, order.provider) != (body.plan, body.period, body.provider) {
        return Err(ApiError::field(
            "Idempotency-Key",
            "reused",
            texts::idempotency_key_reused(),
        ));
    }
    let redirect_url = redirect_url(&state.config, &order).ok_or_else(|| {
        ApiError::Unavailable(texts::provider_unavailable(provider_name(body.provider)))
    })?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        status,
        Json(CheckoutResponse {
            order_id: order.id,
            amount_tiyin: order.amount_tiyin,
            provider: order.provider,
            redirect_url,
        }),
    ))
}

// --- the learner's orders and subscription ----------------------------------------------------

/// An order of the caller.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyOrder {
    /// Order id.
    pub id: Uuid,
    /// Plan.
    pub plan: Plan,
    /// Period.
    pub period: Period,
    /// Provider.
    pub provider: Provider,
    /// Amount in tiyin.
    pub amount_tiyin: i64,
    /// Status.
    pub status: OrderStatus,
    /// Created (RFC 3339).
    pub created_at: String,
    /// Paid (RFC 3339); `null` unless paid or refunded.
    pub paid_at: Option<String>,
}

/// The caller's orders, newest first (at most 100).
#[utoipa::path(
    get, path = "/api/v1/me/orders", tag = "billing",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Orders", body = Vec<MyOrder>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
async fn my_orders(
    State(state): State<BillingState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<MyOrder>>> {
    Ok(Json(
        state
            .db
            .orders_of(user.id)
            .await?
            .into_iter()
            .map(|o| MyOrder {
                id: o.id,
                plan: o.plan,
                period: o.period,
                provider: o.provider,
                amount_tiyin: o.amount_tiyin,
                status: o.status,
                created_at: rfc3339(o.created_at),
                paid_at: o.paid_at.map(rfc3339),
            })
            .collect(),
    ))
}

platform::string_enum! {
    /// Subscription status.
    pub enum SubscriptionStatus {
        /// Nothing was ever paid.
        None = "none",
        /// Paid time left.
        Active = "active",
        /// Paid time is over.
        Expired = "expired",
    }
}

/// The caller's subscription.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Subscription {
    /// Plan the caller has now (`free` unless active).
    pub plan: Plan,
    /// Plan of the latest paid order; `null` when nothing was paid.
    pub paid_plan: Option<Plan>,
    /// Status.
    pub status: SubscriptionStatus,
    /// Period of the latest paid order.
    pub period: Option<Period>,
    /// End of the paid time (RFC 3339).
    pub current_period_end: Option<String>,
    /// Current price of the paid plan and period in tiyin; `null` when not on sale.
    pub price_tiyin: Option<i64>,
}

/// The caller's subscription (derived from paid orders; no automatic renewal).
#[utoipa::path(
    get, path = "/api/v1/me/subscription", tag = "billing",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Subscription", body = Subscription),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
async fn my_subscription(
    State(state): State<BillingState>,
    user: AuthUser,
) -> ApiResult<Json<Subscription>> {
    let derived = state.db.subscription(user.id).await?;
    let now = OffsetDateTime::now_utc();
    let Some(d) = derived else {
        return Ok(Json(Subscription {
            plan: Plan::Free,
            paid_plan: None,
            status: SubscriptionStatus::None,
            period: None,
            current_period_end: None,
            price_tiyin: None,
        }));
    };
    let active = d.current_period_end > now;
    Ok(Json(Subscription {
        plan: if active { d.plan } else { Plan::Free },
        paid_plan: Some(d.plan),
        status: if active {
            SubscriptionStatus::Active
        } else {
            SubscriptionStatus::Expired
        },
        period: Some(d.period),
        current_period_end: Some(rfc3339(d.current_period_end)),
        price_tiyin: state.db.price(d.plan, d.period).await?,
    }))
}

// --- webhooks ---------------------------------------------------------------------------------

/// Payme Merchant API endpoint (JSON-RPC 2.0, HTTP Basic auth). Always answers 200 with
/// `result` or `error` (see the Payme docs); 503 when Payme is not configured.
#[utoipa::path(
    post, path = "/api/v1/webhooks/payme", tag = "billing",
    request_body(content = serde_json::Value, content_type = "application/json", description = "JSON-RPC request from Payme"),
    responses(
        (status = 200, description = "JSON-RPC response (`result` or `error`)", body = serde_json::Value),
        (status = 503, description = "Payme is not configured", body = Problem, content_type = PROBLEM),
    )
)]
async fn payme_webhook(
    State(state): State<BillingState>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    match &state.config.payme {
        Some(config) => payme::handle(&state.db, config, &method, &headers, &body).await,
        None => ApiError::Unavailable(texts::provider_not_configured("Payme")).into_response(),
    }
}

async fn payme_other(
    State(state): State<BillingState>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    payme_webhook(State(state), method, headers, body).await
}

async fn click_callback(
    state: &BillingState,
    action: Action,
    headers: &HeaderMap,
    body: &Bytes,
) -> Response {
    let Some(config) = &state.config.click else {
        return ApiError::Unavailable(texts::provider_not_configured("Click")).into_response();
    };
    match click::handle(&state.db, config, action, headers, body).await {
        Ok(response) => Json(response).into_response(),
        Err(error) => ApiError::Internal(error).into_response(),
    }
}

/// Click SHOP API Prepare (`action = 0`; form-urlencoded, MD5 `sign_string`). Click errors are
/// in the body's `error` / `error_note`.
#[utoipa::path(
    post, path = "/api/v1/webhooks/click/prepare", tag = "billing",
    request_body(content = String, content_type = "application/x-www-form-urlencoded", description = "Click Prepare fields"),
    responses(
        (status = 200, description = "Click response (`error` 0 on success)", body = serde_json::Value),
        (status = 503, description = "Click is not configured", body = Problem, content_type = PROBLEM),
    )
)]
async fn click_prepare(
    State(state): State<BillingState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    click_callback(&state, Action::Prepare, &headers, &body).await
}

/// Click SHOP API Complete (`action = 1`).
#[utoipa::path(
    post, path = "/api/v1/webhooks/click/complete", tag = "billing",
    request_body(content = String, content_type = "application/x-www-form-urlencoded", description = "Click Complete fields"),
    responses(
        (status = 200, description = "Click response (`error` 0 on success)", body = serde_json::Value),
        (status = 503, description = "Click is not configured", body = Problem, content_type = PROBLEM),
    )
)]
async fn click_complete(
    State(state): State<BillingState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    click_callback(&state, Action::Complete, &headers, &body).await
}

/// A payment provider's product name, as people know it.
fn provider_name(provider: Provider) -> &'static str {
    match provider {
        Provider::Payme => "Payme",
        Provider::Click => "Click",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn components_are_percent_encoded() {
        assert_eq!(
            encode_component("https://a.example/checkout/1?x=1&y"),
            "https%3A%2F%2Fa.example%2Fcheckout%2F1%3Fx%3D1%26y"
        );
        assert_eq!(soums(100_050), "1000.50");
        assert_eq!(soums(5), "0.05");
    }
}
