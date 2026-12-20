//! RFC 9457 `application/problem+json` errors.
//!
//! Handlers return [`ApiError`]; it renders a [`Problem`]. Internal errors are logged with their cause
//! and answered with a generic body, so database messages never reach clients.

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Media type of problem responses.
pub const PROBLEM_JSON: &str = "application/problem+json";

/// Base of the `type` URIs. They identify the problem kind; they are not fetched.
pub const PROBLEM_TYPE_BASE: &str = "https://kubesec.uz/problems/";

/// One invalid field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct FieldError {
    /// JSON path of the field, e.g. `items[0].title` or `limit`.
    pub field: String,
    /// Machine-readable reason, e.g. `length` or `required`.
    pub code: String,
    /// Human-readable message (English).
    pub message: String,
}

/// RFC 9457 problem details.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// URI that identifies the problem type.
    #[serde(rename = "type")]
    pub kind: String,
    /// Short summary of the problem type.
    pub title: String,
    /// HTTP status code.
    pub status: u16,
    /// Explanation of this occurrence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Stable machine-readable code (same as the last segment of `type`).
    pub code: String,
    /// Invalid fields, for validation problems.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<FieldError>,
}

/// Errors returned by handlers.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// 400: the request is malformed (bad JSON, bad query string).
    #[error("bad request: {0}")]
    BadRequest(String),
    /// 401: no or invalid access token.
    #[error("unauthorized")]
    Unauthorized,
    /// 403: authenticated, but not allowed.
    #[error("forbidden")]
    Forbidden,
    /// 403: the account is blocked by an administrator.
    #[error("account blocked")]
    AccountBlocked,
    /// 403: the caller has to confirm the e-mail address first.
    #[error("e-mail not confirmed")]
    EmailUnverified,
    /// 404: the resource does not exist (or is not visible to the caller).
    #[error("not found: {0}")]
    NotFound(String),
    /// 410: the resource is gone for good; a caller that retries should stop.
    #[error("gone: {0}")]
    Gone(String),
    /// 409: conflicts with the current state.
    #[error("conflict: {0}")]
    Conflict(String),
    /// 422: well-formed but invalid input.
    #[error("validation failed")]
    Validation(Vec<FieldError>),
    /// 422 with a single business-rule message (no field).
    #[error("unprocessable: {0}")]
    Unprocessable(String),
    /// 402: the user's plan does not include this.
    #[error("payment required: {0}")]
    PaymentRequired(String),
    /// 429.
    #[error("too many requests")]
    TooManyRequests,
    /// 501: part of the API that a later phase implements.
    #[error("not implemented: {0}")]
    NotImplemented(String),
    /// 503: a dependency is unavailable.
    #[error("service unavailable: {0}")]
    Unavailable(String),
    /// 500: anything unexpected. The cause is logged, never sent.
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
    /// One of the above with a code of its own (`lab-queue-full`) in place of the variant's, for
    /// clients that tell reasons apart ([`ApiError::with_code`]). Status, title and detail stay
    /// the inner error's.
    #[error("{code}: {inner}")]
    Coded {
        /// Machine-readable code, kebab-case; also the last segment of the problem's `type`.
        code: &'static str,
        /// The error it refines (never itself `Coded`).
        inner: Box<ApiError>,
    },
}

impl ApiError {
    /// Shorthand for a 404 with a resource name.
    pub fn not_found(what: impl Into<String>) -> Self {
        Self::NotFound(what.into())
    }

    /// A single-field validation error.
    pub fn field(
        field: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::Validation(vec![FieldError {
            field: field.into(),
            code: code.into(),
            message: message.into(),
        }])
    }

    /// The same error with a specific machine-readable `code` (kebab-case, e.g. `lab-paused`). A
    /// second call replaces the first code.
    #[must_use]
    pub fn with_code(self, code: &'static str) -> Self {
        debug_assert!(
            !code.is_empty()
                && code
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
            "problem codes are kebab-case: {code}"
        );
        let inner = match self {
            Self::Coded { inner, .. } => inner,
            other => Box::new(other),
        };
        Self::Coded { code, inner }
    }

    /// The error without its specific code.
    fn root(&self) -> &Self {
        match self {
            Self::Coded { inner, .. } => inner,
            other => other,
        }
    }

    /// HTTP status of this error.
    pub fn status(&self) -> StatusCode {
        match self {
            Self::Coded { inner, .. } => inner.status(),
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Forbidden | Self::AccountBlocked | Self::EmailUnverified => StatusCode::FORBIDDEN,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Gone(_) => StatusCode::GONE,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::Validation(_) | Self::Unprocessable(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::PaymentRequired(_) => StatusCode::PAYMENT_REQUIRED,
            Self::TooManyRequests => StatusCode::TOO_MANY_REQUESTS,
            Self::NotImplemented(_) => StatusCode::NOT_IMPLEMENTED,
            Self::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// The problem's machine-readable `code` (kebab-case).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Coded { code, .. } => code,
            Self::BadRequest(_) => "bad-request",
            Self::Unauthorized => "unauthorized",
            Self::Forbidden => "forbidden",
            Self::AccountBlocked => "account-blocked",
            Self::EmailUnverified => "email-unverified",
            Self::NotFound(_) => "not-found",
            Self::Gone(_) => "gone",
            Self::Conflict(_) => "conflict",
            Self::Validation(_) => "validation",
            Self::Unprocessable(_) => "unprocessable",
            Self::PaymentRequired(_) => "plan-required",
            Self::TooManyRequests => "rate-limited",
            Self::NotImplemented(_) => "not-implemented",
            Self::Unavailable(_) => "unavailable",
            Self::Internal(_) => "internal",
        }
    }

    fn title(&self) -> &'static str {
        match self {
            Self::Coded { inner, .. } => inner.title(),
            Self::BadRequest(_) => "Bad request",
            Self::Unauthorized => "Authentication required",
            Self::Forbidden => "Not allowed",
            Self::AccountBlocked => "Account blocked",
            Self::EmailUnverified => "E-mail not confirmed",
            Self::NotFound(_) => "Not found",
            Self::Gone(_) => "Gone",
            Self::Conflict(_) => "Conflict",
            Self::Validation(_) => "Validation failed",
            Self::Unprocessable(_) => "Request cannot be processed",
            Self::PaymentRequired(_) => "Plan does not include this",
            Self::TooManyRequests => "Too many requests",
            Self::NotImplemented(_) => "Not implemented yet",
            Self::Unavailable(_) => "Service unavailable",
            Self::Internal(_) => "Internal error",
        }
    }

    /// The problem body for this error.
    pub fn to_problem(&self) -> Problem {
        if let Self::Coded { code, inner } = self {
            let mut problem = inner.to_problem();
            problem.kind = format!("{PROBLEM_TYPE_BASE}{code}");
            (*code).clone_into(&mut problem.code);
            return problem;
        }
        let code = self.code();
        let detail = match self {
            Self::BadRequest(d)
            | Self::NotFound(d)
            | Self::Gone(d)
            | Self::Conflict(d)
            | Self::Unprocessable(d)
            | Self::PaymentRequired(d)
            | Self::NotImplemented(d)
            | Self::Unavailable(d) => Some(d.clone()),
            Self::Validation(_) => Some("One or more fields are invalid.".to_owned()),
            Self::AccountBlocked => Some("This account is blocked. Contact support.".to_owned()),
            Self::EmailUnverified => {
                Some("Confirm your e-mail address with the link we sent you.".to_owned())
            }
            Self::Unauthorized | Self::Forbidden | Self::TooManyRequests | Self::Internal(_) => {
                None
            }
            // Answered above, from the inner error.
            Self::Coded { .. } => None,
        };
        Problem {
            kind: format!("{PROBLEM_TYPE_BASE}{code}"),
            title: self.title().to_owned(),
            status: self.status().as_u16(),
            detail,
            code: code.to_owned(),
            errors: match self {
                Self::Validation(errors) => errors.clone(),
                _ => Vec::new(),
            },
        }
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(err: sqlx::Error) -> Self {
        match err {
            sqlx::Error::RowNotFound => Self::NotFound("resource".to_owned()),
            other => Self::Internal(other.into()),
        }
    }
}

impl From<validator::ValidationErrors> for ApiError {
    fn from(errors: validator::ValidationErrors) -> Self {
        Self::Validation(flatten_validation(&errors))
    }
}

/// Turns nested `validator` errors into field paths (`a.b[2].c`).
pub fn flatten_validation(errors: &validator::ValidationErrors) -> Vec<FieldError> {
    fn walk(prefix: &str, errors: &validator::ValidationErrors, out: &mut Vec<FieldError>) {
        for (field, kind) in errors.errors() {
            let path = if prefix.is_empty() {
                field.to_string()
            } else {
                format!("{prefix}.{field}")
            };
            match kind {
                validator::ValidationErrorsKind::Field(list) => {
                    for e in list {
                        out.push(FieldError {
                            field: path.clone(),
                            code: e.code.to_string(),
                            message: e
                                .message
                                .as_ref()
                                .map(ToString::to_string)
                                .unwrap_or_else(|| format!("invalid value ({})", e.code)),
                        });
                    }
                }
                validator::ValidationErrorsKind::Struct(inner) => walk(&path, inner, out),
                validator::ValidationErrorsKind::List(items) => {
                    for (index, inner) in items {
                        walk(&format!("{path}[{index}]"), inner, out);
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    walk("", errors, &mut out);
    out.sort_by(|a, b| a.field.cmp(&b.field).then(a.code.cmp(&b.code)));
    out
}

/// Renders a problem with the right status and media type.
pub fn problem_response(problem: &Problem) -> Response {
    let status = StatusCode::from_u16(problem.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let body = serde_json::to_vec(problem).unwrap_or_else(|_| b"{}".to_vec());
    let mut response = (status, body).into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(PROBLEM_JSON));
    response
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self.root() {
            Self::Internal(cause) => tracing::error!(error = ?cause, "internal error"),
            // A refusal with its own code (`lab-paused`) is an answer, not a failing dependency.
            Self::Unavailable(detail) if !matches!(self, Self::Coded { .. }) => {
                tracing::warn!(%detail, "dependency unavailable");
            }
            _ => {}
        }
        let mut response = problem_response(&self.to_problem());
        if matches!(self.root(), Self::Unauthorized) {
            response.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                HeaderValue::from_static("Bearer realm=\"kubesec\""),
            );
        }
        response
    }
}

/// Result type for handlers and use cases.
pub type ApiResult<T> = Result<T, ApiError>;

#[cfg(test)]
mod tests {
    use super::*;
    use validator::Validate;

    #[derive(Validate)]
    struct Inner {
        #[validate(length(min = 1, message = "must not be empty"))]
        title: String,
    }

    #[derive(Validate)]
    struct Outer {
        #[validate(range(min = 1, max = 100))]
        limit: u32,
        #[validate(nested)]
        items: Vec<Inner>,
    }

    #[test]
    fn validation_errors_have_field_paths() {
        let input = Outer {
            limit: 0,
            items: vec![
                Inner { title: "ok".into() },
                Inner {
                    title: String::new(),
                },
            ],
        };
        let Err(errors) = input.validate() else {
            panic!("expected errors");
        };
        let fields: Vec<_> = flatten_validation(&errors)
            .into_iter()
            .map(|e| (e.field, e.code))
            .collect();
        assert_eq!(
            fields,
            vec![
                ("items[1].title".to_owned(), "length".to_owned()),
                ("limit".to_owned(), "range".to_owned()),
            ]
        );
    }

    #[test]
    fn problem_has_type_code_and_status() {
        let problem = ApiError::not_found("course").to_problem();
        assert_eq!(problem.status, 404);
        assert_eq!(problem.code, "not-found");
        assert_eq!(problem.kind, "https://kubesec.uz/problems/not-found");
        assert_eq!(problem.detail.as_deref(), Some("course"));
    }

    #[test]
    fn a_specific_code_keeps_the_status_title_and_detail() {
        let error =
            ApiError::Unavailable("the lab queue is full".to_owned()).with_code("lab-queue-full");
        let problem = error.to_problem();
        assert_eq!(problem.status, 503);
        assert_eq!(problem.code, "lab-queue-full");
        assert_eq!(problem.kind, "https://kubesec.uz/problems/lab-queue-full");
        assert_eq!(problem.title, "Service unavailable");
        assert_eq!(problem.detail.as_deref(), Some("the lab queue is full"));

        // A second code replaces the first; it never nests.
        let again = error.with_code("lab-paused");
        assert!(
            matches!(&again, ApiError::Coded { inner, .. } if matches!(**inner, ApiError::Unavailable(_)))
        );
        assert_eq!(again.to_problem().code, "lab-paused");

        let response = ApiError::Unauthorized.with_code("x-y").into_response();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(response.headers().contains_key(header::WWW_AUTHENTICATE));
    }

    #[test]
    fn internal_errors_hide_the_cause() {
        let problem = ApiError::Internal(anyhow::anyhow!("password=hunter2 in DSN")).to_problem();
        assert_eq!(problem.status, 500);
        assert!(problem.detail.is_none());
        let body = serde_json::to_string(&problem).unwrap_or_default();
        assert!(!body.contains("hunter2"));
    }

    #[test]
    fn response_uses_problem_media_type() {
        let response = ApiError::Unauthorized.into_response();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .map(|v| v.as_bytes()),
            Some(PROBLEM_JSON.as_bytes())
        );
        assert!(response.headers().contains_key(header::WWW_AUTHENTICATE));
    }
}
