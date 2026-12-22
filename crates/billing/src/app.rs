//! What other modules may use: billing events and plan lookups.

use platform::outbox::DomainEvent;
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::{Period, Provider, RefundRefusal};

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
    /// One order with its provider transactions and refunds.
    async fn order_detail(&self, id: Uuid) -> anyhow::Result<Option<OrderDetail>>;
    /// Registers a refund of a paid order before the provider is called. An unfinished refund of
    /// the order is returned again, with its id. `None`: the order is not paid.
    async fn begin_refund(
        &self,
        order: Uuid,
        admin: Uuid,
        reason: &str,
    ) -> anyhow::Result<Option<RefundRequest>>;
    /// The provider refused the refund.
    async fn fail_refund(&self, refund: Uuid, failure: RefundRefusal) -> anyhow::Result<()>;
    /// The provider confirmed the refund: the order is refunded, the buyer's paid time is
    /// computed again and `payment.refunded` is emitted. Runs on the caller's transaction.
    async fn finish_refund(
        &self,
        conn: &mut PgConnection,
        refund: Uuid,
        admin: Uuid,
    ) -> anyhow::Result<()>;
}

/// A provider transaction of an order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionSummary {
    /// Id.
    pub id: Uuid,
    /// The provider's id.
    pub provider_txn_id: String,
    /// State.
    pub state: crate::domain::TxnState,
    /// Creation.
    pub created_at: OffsetDateTime,
    /// When the money was taken.
    pub performed_at: Option<OffsetDateTime>,
    /// When it was cancelled or refunded.
    pub cancelled_at: Option<OffsetDateTime>,
    /// Payme's cancel reason code.
    pub cancel_reason: Option<i32>,
}

/// A refund started by an administrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefundSummary {
    /// Id.
    pub id: Uuid,
    /// Status.
    pub status: crate::domain::RefundStatus,
    /// Why.
    pub reason: String,
    /// Administrator.
    pub requested_by: Uuid,
    /// Start.
    pub created_at: OffsetDateTime,
    /// End.
    pub finished_at: Option<OffsetDateTime>,
    /// Why the provider refused it.
    pub failure: Option<RefundRefusal>,
}

/// An order with everything that happened to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderDetail {
    /// The order.
    pub order: OrderSummary,
    /// When it was paid.
    pub paid_at: Option<OffsetDateTime>,
    /// When it was cancelled.
    pub cancelled_at: Option<OffsetDateTime>,
    /// When it was refunded.
    pub refunded_at: Option<OffsetDateTime>,
    /// Provider transactions, newest first.
    pub transactions: Vec<TransactionSummary>,
    /// Refunds, newest first.
    pub refunds: Vec<RefundSummary>,
}

/// What a provider needs to refund a payment in full.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefundRequest {
    /// Refund id; the provider must treat repeated calls with one id as one refund.
    pub id: Uuid,
    /// Provider.
    pub provider: Provider,
    /// The provider's id of the performed transaction.
    pub provider_txn_id: String,
    /// Amount.
    pub amount_tiyin: i64,
}

/// Why a refund call did not succeed.
#[derive(Debug, thiserror::Error)]
pub enum RefundError {
    /// The provider refused; no money moved. The gateway logs the provider's own words.
    #[error("the provider refused the refund: {0}")]
    Refused(RefundRefusal),
    /// No or an unclear answer: the refund may have happened.
    #[error("the outcome of the refund is unknown")]
    Unknown(#[source] anyhow::Error),
}

/// Port: asks a provider to give the money back.
#[async_trait::async_trait]
pub trait RefundGateway: Send + Sync + 'static {
    /// Refunds a payment in full. Repeated calls with one refund id have one effect.
    async fn refund(&self, request: &RefundRequest) -> Result<(), RefundError>;
}

/// The refund gateway of the sandbox: it confirms every refund and contacts nobody. Neither
/// provider documents a refund call for merchants that could be checked (docs/decisions.md D-53).
#[derive(Debug, Clone, Copy, Default)]
pub struct SandboxRefunds;

#[async_trait::async_trait]
impl RefundGateway for SandboxRefunds {
    async fn refund(&self, request: &RefundRequest) -> Result<(), RefundError> {
        tracing::warn!(refund = %request.id, provider = %request.provider,
            "sandbox refund: no provider was contacted");
        Ok(())
    }
}
