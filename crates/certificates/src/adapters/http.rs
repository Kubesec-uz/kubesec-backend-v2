//! The learner's certificates and the public verification endpoint.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use platform::auth::AuthUser;
use platform::error::{ApiError, ApiResult, Problem};
use platform::http::ApiPath;
use platform::time_fmt::rfc3339;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::db::PgCertificates;
use crate::app::PdfStore;
use crate::domain::{normalize_code, verify_url};

/// State of the certificates routes.
#[derive(Clone)]
pub struct CertificatesState {
    pub(crate) db: PgCertificates,
    pub(crate) store: Option<Arc<dyn PdfStore>>,
    pub(crate) public_web_url: String,
}

impl std::fmt::Debug for CertificatesState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CertificatesState").finish_non_exhaustive()
    }
}

impl CertificatesState {
    /// State over storage, the PDF store (`None`: storage not configured, no download links) and
    /// the public web origin for verification links.
    pub fn new(
        db: PgCertificates,
        store: Option<Arc<dyn PdfStore>>,
        public_web_url: impl Into<String>,
    ) -> Self {
        Self {
            db,
            store,
            public_web_url: public_web_url.into(),
        }
    }
}

/// The certificates routes (OpenAPI-annotated).
pub fn router() -> OpenApiRouter<CertificatesState> {
    OpenApiRouter::new()
        .routes(routes!(my_certificates))
        .routes(routes!(verify))
}

const PROBLEM: &str = "application/problem+json";

/// A certificate of the caller.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyCertificate {
    /// Certificate id.
    pub id: Uuid,
    /// Public verification code, `KS-XXXX-XXXX-XXXX`.
    pub code: String,
    /// Course slug.
    pub course_slug: String,
    /// Course title as issued.
    pub course_title: String,
    /// Issue time (RFC 3339).
    pub issued_at: String,
    /// Download link, valid for one hour; `null` until the PDF is rendered.
    pub pdf_url: Option<String>,
    /// Public verification page.
    pub verify_url: String,
}

/// The caller's certificates, newest first (revoked ones are left out).
#[utoipa::path(
    get, path = "/api/v1/me/certificates", tag = "certificates",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Certificates", body = Vec<MyCertificate>),
        (status = 401, description = "No or invalid token", body = Problem, content_type = PROBLEM),
    )
)]
async fn my_certificates(
    State(state): State<CertificatesState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<MyCertificate>>> {
    let rows = state.db.own(user.id).await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let pdf_url = match (&state.store, &row.pdf_object_key) {
            (Some(store), Some(key)) => match store.download_url(key).await {
                Ok(url) => Some(url),
                Err(error) => {
                    // The list stays usable without the link.
                    tracing::warn!(certificate = %row.id, error = %error, "cannot sign PDF link");
                    None
                }
            },
            _ => None,
        };
        out.push(MyCertificate {
            id: row.id,
            verify_url: verify_url(&state.public_web_url, &row.code),
            code: row.code,
            course_slug: row.course_slug,
            course_title: row.course_title,
            issued_at: rfc3339(row.issued_at),
            pdf_url,
        });
    }
    Ok(Json(out))
}

/// Public verification result.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Verification {
    /// The code, normalized.
    pub code: String,
    /// Holder's name as issued.
    pub holder_name: String,
    /// Course title as issued.
    pub course_title: String,
    /// Issue time (RFC 3339).
    pub issued_at: String,
    /// `false` when the certificate was revoked.
    pub valid: bool,
}

/// Verifies a certificate code (public, no token). Codes are case-insensitive.
#[utoipa::path(
    get, path = "/api/v1/certificates/verify/{code}", tag = "certificates",
    params(("code" = String, Path, description = "Code, `KS-XXXX-XXXX-XXXX`")),
    responses(
        (status = 200, description = "The certificate", body = Verification),
        (status = 404, description = "No certificate with this code", body = Problem, content_type = PROBLEM),
    )
)]
async fn verify(
    State(state): State<CertificatesState>,
    ApiPath(code): ApiPath<String>,
) -> ApiResult<Json<Verification>> {
    let not_found = || ApiError::not_found(crate::texts::not_found());
    let code = normalize_code(&code).ok_or_else(not_found)?;
    let row = state.db.by_code(&code).await?.ok_or_else(not_found)?;
    Ok(Json(Verification {
        code: row.code,
        holder_name: row.holder_name,
        course_title: row.course_title,
        issued_at: rfc3339(row.issued_at),
        valid: !row.revoked,
    }))
}
