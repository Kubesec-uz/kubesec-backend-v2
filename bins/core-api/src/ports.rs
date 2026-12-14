//! Adapters that connect one module's ports to another module's `app` traits. This is the only
//! place where modules meet; each module crate depends on others' `app` traits at most.

use platform::vocab::Plan;
use uuid::Uuid;

/// Entitlements until the billing module exists (step 4): every user is on the free plan, so
/// paid courses answer 402.
#[derive(Debug, Clone, Copy)]
pub struct FreePlanOnly;

#[async_trait::async_trait]
impl learning::app::Entitlements for FreePlanOnly {
    async fn plan(&self, _user: Uuid) -> anyhow::Result<Plan> {
        Ok(Plan::Free)
    }
}

/// Certificate count until the certificates module exists (step 3).
#[derive(Debug, Clone, Copy)]
pub struct NoCertificates;

#[async_trait::async_trait]
impl learning::app::CertificateCounter for NoCertificates {
    async fn count(&self, _user: Uuid) -> anyhow::Result<i64> {
        Ok(0)
    }
}
