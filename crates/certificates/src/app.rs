//! What other modules may use: the `certificate.issued` event and the PDF storage port.
//!
//! Certificates implement `learning::app::CertificateCounter` (see the adapters).

use platform::outbox::DomainEvent;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A certificate was issued (once per user and course).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CertificateIssued {
    /// Certificate id.
    pub certificate_id: Uuid,
    /// Holder.
    pub user_id: Uuid,
    /// Course.
    pub course_id: Uuid,
    /// Public verification code.
    pub code: String,
}

impl DomainEvent for CertificateIssued {
    const TYPE: &'static str = "certificate.issued";
    fn aggregate(&self) -> String {
        format!("certificate:{}", self.certificate_id)
    }
}

/// Port: where certificate PDFs are kept.
#[async_trait::async_trait]
pub trait PdfStore: Send + Sync + 'static {
    /// Stores `pdf` under `key`, replacing an earlier object.
    async fn put(&self, key: &str, pdf: Vec<u8>) -> anyhow::Result<()>;
    /// A URL the browser can download `key` from for a limited time.
    async fn download_url(&self, key: &str) -> anyhow::Result<String>;
}

/// Certificate administration (admin module).
#[async_trait::async_trait]
pub trait CertificatesAdmin: Send + Sync + 'static {
    /// Revokes a certificate: verification then shows it as not valid and the holder's list
    /// drops it. `false` when there is no such certificate or it is already revoked.
    /// Runs in the caller's transaction (the admin module commits it with its audit entry).
    async fn revoke(
        &self,
        conn: &mut sqlx::PgConnection,
        id: Uuid,
        reason: &str,
    ) -> anyhow::Result<bool>;
}
