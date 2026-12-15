//! What other modules may use: billing events and plan lookups.

use platform::outbox::DomainEvent;
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::{Period, Provider};

/// An order was paid (a provider transaction was performed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PaymentSucceeded {
    /// Order.
    pub order_id: Uuid,
    /// Buyer.
    pub user_id: Uuid,
    /// Plan bought.
    pub plan: Plan,
    /// Period bought.
    pub period: Period,
    /// Amount.
    pub amount_tiyin: i64,
    /// Provider.
    pub provider: Provider,
}

impl DomainEvent for PaymentSucceeded {
    const TYPE: &'static str = "payment.succeeded";
    fn aggregate(&self) -> String {
        format!("order:{}", self.order_id)
    }
}

/// A paid order was refunded (Payme cancel after perform).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PaymentRefunded {
    /// Order.
    pub order_id: Uuid,
    /// Buyer.
    pub user_id: Uuid,
    /// Amount.
    pub amount_tiyin: i64,
    /// Provider.
    pub provider: Provider,
}

impl DomainEvent for PaymentRefunded {
    const TYPE: &'static str = "payment.refunded";
    fn aggregate(&self) -> String {
        format!("order:{}", self.order_id)
    }
}

/// A user's paid time or plan changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionChanged {
    /// User.
    pub user_id: Uuid,
    /// Plan the user has now (`free` when nothing is paid any more).
    pub plan: Plan,
    /// End of the paid time; `null` without paid orders.
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub current_period_end: Option<OffsetDateTime>,
}

impl DomainEvent for SubscriptionChanged {
    const TYPE: &'static str = "subscription.changed";
    fn aggregate(&self) -> String {
        format!("subscription:{}", self.user_id)
    }
}

/// Billing reads for other modules.
#[async_trait::async_trait]
pub trait BillingQueries: Send + Sync + 'static {
    /// The plan the user has now (`free` without an active subscription).
    async fn plan(&self, user: Uuid) -> anyhow::Result<Plan>;
}

/// An order as the admin sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderSummary {
    /// Order id.
    pub id: Uuid,
    /// Buyer.
    pub user_id: Uuid,
    /// Plan bought.
    pub plan: Plan,
    /// Billing period.
    pub period: crate::domain::Period,
    /// Provider.
    pub provider: crate::domain::Provider,
    /// Amount in tiyin.
    pub amount_tiyin: i64,
    /// Status.
    pub status: crate::domain::OrderStatus,
    /// Creation time.
    pub created_at: time::OffsetDateTime,
}

/// Payment totals for the admin.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BillingStats {
    /// Sum of paid (not refunded) orders, all time.
    pub revenue_tiyin: i64,
    /// Sum of orders paid in the last 30 days and not refunded.
    pub revenue_30d_tiyin: i64,
    /// Users whose paid period has not ended.
    pub active_subscriptions: i64,
    /// Cancelled orders.
    pub cancelled: i64,
    /// Refunded orders.
    pub refunded: i64,
}

/// Billing administration (admin module).
#[async_trait::async_trait]
pub trait BillingAdmin: Send + Sync + 'static {
    /// Orders, newest first, older than `before`.
    async fn orders(
        &self,
        status: Option<crate::domain::OrderStatus>,
        before: Option<Uuid>,
        fetch: i64,
    ) -> anyhow::Result<Vec<OrderSummary>>;
    /// The latest orders of one user, newest first.
    async fn orders_of(&self, user: Uuid, limit: i64) -> anyhow::Result<Vec<OrderSummary>>;
    /// Totals.
    async fn stats(&self) -> anyhow::Result<BillingStats>;
    /// Current paid plans of the given users (users on the free plan are left out).
    async fn paid_plans(&self, users: &[Uuid]) -> anyhow::Result<Vec<(Uuid, Plan)>>;
    /// Users with a current paid plan, of `plan` if given.
    async fn subscribers(&self, plan: Option<Plan>) -> anyhow::Result<Vec<Uuid>>;
}
