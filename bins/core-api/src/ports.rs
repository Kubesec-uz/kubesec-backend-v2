//! Adapters that connect one module's ports to another module's `app` traits. This is the only
//! place where modules meet; each module crate depends on others' `app` traits at most.

use std::sync::Arc;

use platform::vocab::Plan;
use uuid::Uuid;

/// Course entitlements from billing: the plan of the user's active subscription.
#[derive(Clone)]
pub struct BillingEntitlements(pub Arc<dyn billing::app::BillingQueries>);

impl std::fmt::Debug for BillingEntitlements {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BillingEntitlements")
            .finish_non_exhaustive()
    }
}

#[async_trait::async_trait]
impl learning::app::Entitlements for BillingEntitlements {
    async fn plan(&self, user: Uuid) -> anyhow::Result<Plan> {
        self.0.plan(user).await
    }
}
