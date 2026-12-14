//! What other modules may use: billing events and plan lookups.

use platform::outbox::DomainEvent;
use platform::vocab::Plan;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::domain::{Period, Provider};

/// An order was paid (a provider transaction was performed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionChanged {
    /// User.
    pub user_id: Uuid,
    /// Plan the user has now (`free` when nothing is paid any more).
    pub plan: Plan,
    /// End of the paid time; `null` without paid orders.
    #[serde(with = "time::serde::rfc3339::option")]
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
