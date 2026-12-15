//! Certificate administration.

use uuid::Uuid;

use super::db::PgCertificates;
use crate::app::CertificatesAdmin;

#[async_trait::async_trait]
impl CertificatesAdmin for PgCertificates {
    async fn revoke(
        &self,
        conn: &mut sqlx::PgConnection,
        id: Uuid,
        reason: &str,
    ) -> anyhow::Result<bool> {
        let result = sqlx::query!(
            "UPDATE certificates.certificates SET revoked_at = now(), revoked_reason = $2
             WHERE id = $1 AND revoked_at IS NULL",
            id,
            reason
        )
        .execute(conn)
        .await?;
        Ok(result.rows_affected() == 1)
    }
}
