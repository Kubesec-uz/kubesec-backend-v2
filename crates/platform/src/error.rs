//! RFC 9457 `application/problem+json` errors.
//!
//! Handlers return [`ApiError`]; it renders a [`Problem`]. Internal errors are logged with their cause
//! and answered with a generic body, so database messages never reach clients.
//!
//! Titles, details and field messages are [`Msg`]s (D-201): they become sentences in the
//! request's language. [`ApiError::into_response`] writes Uzbek (the fallback) and leaves the
//! texts in the response's extensions; [`localize_problems`], installed by
//! [`with_common_layers`](crate::http::with_common_layers), writes them again in the language
//! `Accept-Language` asks for and sets `Content-Language`.

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::i18n::Locale;
use crate::text::Msg;
use crate::texts;

/// Media type of problem responses.
pub const PROBLEM_JSON: &str = "application/problem+json";

/// Base of the `type` URIs. They identify the problem kind; they are not fetched.
pub const PROBLEM_TYPE_BASE: &str = "https://kubesec.uz/problems/";

/// One invalid field, as the response carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct FieldError {
    /// JSON path of the field, e.g. `items[0].title` or `limit`.
    pub field: String,
    /// Machine-readable reason, e.g. `length` or `required`.
    pub code: String,
    /// Human-readable message, in the request's language (`Accept-Language`, else Uzbek).
    pub message: String,
}

/// One invalid field, before the reader's language is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidField {
    /// JSON path of the field, e.g. `items[0].title` or `limit`.
    pub field: String,
    /// Machine-readable reason, e.g. `length` or `required`.
    pub code: String,
    /// What is wrong, for a person.
    pub message: Msg,
}

impl InvalidField {
    /// One invalid field.
    pub fn new(field: impl Into<String>, code: impl Into<String>, message: Msg) -> Self {
        Self {
            field: field.into(),
            code: code.into(),
            message,
        }
    }

    fn render(&self, locale: Locale) -> FieldError {
        FieldError {
            field: self.field.clone(),
            code: self.code.clone(),
            message: self.message.render(locale),
        }
    }
}

/// RFC 9457 problem details.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// URI that identifies the problem type.
    #[serde(rename = "type")]
    pub kind: String,
    /// Short summary of the problem type, in the request's language (`Accept-Language`, else
    /// Uzbek; the response's `Content-Language` says which).
    pub title: String,
    /// HTTP status code.
    pub status: u16,
    /// Explanation of this occurrence, in the request's language.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Stable machine-readable code (same as the last segment of `type`). Never translated.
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
    BadRequest(Msg),
    /// 401: no or invalid access token.
    #[error("unauthorized")]
    Unauthorized,
    /// 403: authenticated, but not allowed.
    #[error("forbidden")]
    Forbidden,
    /// 403: the account is blocked by an administrator.
    #[error("account blocked")]
    AccountBlocked,
    /// 403: sign-up is by invitation, and nobody invited this new account.
    #[error("the account has no invitation")]
    InviteOnly,
    /// 403: the caller has to confirm the e-mail address first.
    #[error("e-mail not confirmed")]
    EmailUnverified,
    /// 404: the resource does not exist (or is not visible to the caller).
    #[error("not found: {0}")]
    NotFound(Msg),
    /// 410: the resource is gone for good; a caller that retries should stop.
    #[error("gone: {0}")]
    Gone(Msg),
    /// 409: conflicts with the current state.
    #[error("conflict: {0}")]
    Conflict(Msg),
    /// 413: the request body is larger than the route takes.
    #[error("payload too large: {0}")]
    PayloadTooLarge(Msg),
    /// 415: the body is not of a type the route takes.
    #[error("unsupported media type: {0}")]
    UnsupportedMediaType(Msg),
    /// 422: well-formed but invalid input.
    #[error("validation failed")]
    Validation(Vec<InvalidField>),
    /// 422 with a single business-rule message (no field).
    #[error("unprocessable: {0}")]
    Unprocessable(Msg),
    /// 402: the user's plan does not include this.
    #[error("payment required: {0}")]
    PaymentRequired(Msg),
    /// 429.
    #[error("too many requests")]
    TooManyRequests,
    /// 501: part of the API that a later phase implements.
    #[error("not implemented: {0}")]
    NotImplemented(Msg),
    /// 503: a dependency is unavailable.
    #[error("service unavailable: {0}")]
    Unavailable(Msg),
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
    /// A 404 whose detail names what was not found.
    pub fn not_found(what: Msg) -> Self {
        Self::NotFound(what)
    }

    /// A single-field validation error.
    pub fn field(field: impl Into<String>, code: impl Into<String>, message: Msg) -> Self {
        Self::Validation(vec![InvalidField::new(field, code, message)])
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
            Self::Forbidden | Self::AccountBlocked | Self::InviteOnly | Self::EmailUnverified => {
                StatusCode::FORBIDDEN
            }
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Gone(_) => StatusCode::GONE,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::PayloadTooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedMediaType(_) => StatusCode::UNSUPPORTED_MEDIA_TYPE,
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
            Self::InviteOnly => "invite-only",
            Self::EmailUnverified => "email-unverified",
            Self::NotFound(_) => "not-found",
            Self::Gone(_) => "gone",
            Self::Conflict(_) => "conflict",
            Self::PayloadTooLarge(_) => "payload-too-large",
            Self::UnsupportedMediaType(_) => "unsupported-media-type",
            Self::Validation(_) => "validation",
            Self::Unprocessable(_) => "unprocessable",
            Self::PaymentRequired(_) => "plan-required",
            Self::TooManyRequests => "rate-limited",
            Self::NotImplemented(_) => "not-implemented",
            Self::Unavailable(_) => "unavailable",
            Self::Internal(_) => "internal",
        }
    }

    fn title(&self) -> Msg {
        match self {
            Self::Coded { inner, .. } => inner.title(),
            Self::BadRequest(_) => texts::title_bad_request(),
            Self::Unauthorized => texts::title_unauthorized(),
            Self::Forbidden => texts::title_forbidden(),
            Self::AccountBlocked => texts::title_account_blocked(),
            Self::InviteOnly => texts::title_invite_only(),
            Self::EmailUnverified => texts::title_email_unverified(),
            Self::NotFound(_) => texts::title_not_found(),
            Self::Gone(_) => texts::title_gone(),
            Self::Conflict(_) => texts::title_conflict(),
            Self::PayloadTooLarge(_) => texts::title_payload_too_large(),
            Self::UnsupportedMediaType(_) => texts::title_unsupported_media_type(),
            Self::Validation(_) => texts::title_validation(),
            Self::Unprocessable(_) => texts::title_unprocessable(),
            Self::PaymentRequired(_) => texts::title_plan_required(),
            Self::TooManyRequests => texts::title_rate_limited(),
            Self::NotImplemented(_) => texts::title_not_implemented(),
            Self::Unavailable(_) => texts::title_unavailable(),
            Self::Internal(_) => texts::title_internal(),
        }
    }

    fn detail(&self) -> Option<Msg> {
        match self {
            Self::Coded { inner, .. } => inner.detail(),
            Self::BadRequest(d)
            | Self::NotFound(d)
            | Self::Gone(d)
            | Self::Conflict(d)
            | Self::PayloadTooLarge(d)
            | Self::UnsupportedMediaType(d)
            | Self::Unprocessable(d)
            | Self::PaymentRequired(d)
            | Self::NotImplemented(d)
            | Self::Unavailable(d) => Some(d.clone()),
            Self::Validation(_) => Some(texts::fields_invalid()),
            Self::AccountBlocked => Some(texts::account_blocked()),
            Self::InviteOnly => Some(texts::invite_only()),
            Self::EmailUnverified => Some(texts::email_unverified()),
            Self::Unauthorized | Self::Forbidden | Self::TooManyRequests | Self::Internal(_) => {
                None
            }
        }
    }

    /// The problem's texts, before the reader's language is known.
    pub fn problem_texts(&self) -> ProblemTexts {
        ProblemTexts {
            code: self.code(),
            status: self.status().as_u16(),
            title: self.title(),
            detail: self.detail(),
            errors: match self.root() {
                Self::Validation(errors) => errors.clone(),
                _ => Vec::new(),
            },
        }
    }

    /// The problem body for this error, in `locale`.
    pub fn to_problem(&self, locale: Locale) -> Problem {
        self.problem_texts().render(locale)
    }
}

/// A problem before the reader's language is known: what [`localize_problems`] renders again
/// in the request's language. Kept in the extensions of every problem response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProblemTexts {
    code: &'static str,
    status: u16,
    title: Msg,
    detail: Option<Msg>,
    errors: Vec<InvalidField>,
}

impl ProblemTexts {
    /// The problem body in `locale`.
    pub fn render(&self, locale: Locale) -> Problem {
        Problem {
            kind: format!("{PROBLEM_TYPE_BASE}{}", self.code),
            title: self.title.render(locale),
            status: self.status,
            detail: self.detail.as_ref().map(|d| d.render(locale)),
            code: self.code.to_owned(),
            errors: self.errors.iter().map(|e| e.render(locale)).collect(),
        }
    }

    /// The response: the body in `locale`, `Content-Language`, and these texts in the
    /// extensions (for [`localize_problems`]).
    pub fn response(self, locale: Locale) -> Response {
        let mut response = problem_response(&self.render(locale));
        set_language(&mut response, locale);
        response.extensions_mut().insert(self);
        response
    }
}

fn set_language(response: &mut Response, locale: Locale) {
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_LANGUAGE,
        HeaderValue::from_static(locale.as_str()),
    );
    let varies = headers.get_all(header::VARY).iter().any(|v| {
        v.to_str()
            .is_ok_and(|v| v.to_ascii_lowercase().contains("accept-language"))
    });
    if !varies {
        headers.append(header::VARY, HeaderValue::from_static("accept-language"));
    }
}

/// Middleware: writes every problem response again in the request's language
/// (`Accept-Language`, else Uzbek) and sets `Content-Language`. Other responses pass unchanged.
pub async fn localize_problems(request: Request, next: Next) -> Response {
    let locale = Locale::from_headers(request.headers()).unwrap_or_default();
    let mut response = next.run(request).await;
    let Some(texts) = response.extensions().get::<ProblemTexts>() else {
        return response;
    };
    if locale != Locale::Uz {
        let body = serde_json::to_vec(&texts.render(locale)).unwrap_or_else(|_| b"{}".to_vec());
        response.headers_mut().remove(header::CONTENT_LENGTH);
        *response.body_mut() = Body::from(body);
        set_language(&mut response, locale);
    }
    response
}

impl From<sqlx::Error> for ApiError {
    fn from(err: sqlx::Error) -> Self {
        match err {
            sqlx::Error::RowNotFound => Self::NotFound(texts::resource_not_found()),
            other => Self::Internal(other.into()),
        }
    }
}

impl From<validator::ValidationErrors> for ApiError {
    fn from(errors: validator::ValidationErrors) -> Self {
        Self::Validation(flatten_validation(&errors))
    }
}

/// The message of a `validator` error: its rule and parameters, in the reader's language. The
/// `message` an attribute gives is English and is not used.
fn validation_message(error: &validator::ValidationError) -> Msg {
    let param = |name: &str| error.params.get(name).and_then(serde_json::Value::as_i64);
    match (error.code.as_ref(), param("min"), param("max")) {
        ("length", Some(min), Some(max)) => texts::length_between(min, max),
        ("length", Some(1), None) => texts::not_empty(),
        ("length", None, Some(max)) => texts::at_most_chars(max),
        ("range", Some(min), Some(max)) => texts::between(min, max),
        _ => texts::invalid_value(),
    }
}

/// Turns nested `validator` errors into field paths (`a.b[2].c`).
pub fn flatten_validation(errors: &validator::ValidationErrors) -> Vec<InvalidField> {
    fn walk(prefix: &str, errors: &validator::ValidationErrors, out: &mut Vec<InvalidField>) {
        for (field, kind) in errors.errors() {
            let path = if prefix.is_empty() {
                field.to_string()
            } else {
                format!("{prefix}.{field}")
            };
            match kind {
                validator::ValidationErrorsKind::Field(list) => {
                    for e in list {
                        out.push(InvalidField::new(
                            path.clone(),
                            e.code.to_string(),
                            validation_message(e),
                        ));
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
                tracing::warn!(detail = %detail, "dependency unavailable");
            }
            _ => {}
        }
        let mut response = self.problem_texts().response(Locale::Uz);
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
    use axum::routing::get;
    use http_body_util::BodyExt as _;
    use tower::ServiceExt as _;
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
    fn validation_errors_have_field_paths_and_messages_in_every_language() {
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
        let flat = flatten_validation(&errors);
        let fields: Vec<_> = flat
            .iter()
            .map(|e| {
                (
                    e.field.as_str(),
                    e.code.as_str(),
                    e.message.render(Locale::Ru),
                )
            })
            .collect();
        assert_eq!(
            fields,
            vec![
                (
                    "items[1].title",
                    "length",
                    "Не может быть пустым.".to_owned()
                ),
                ("limit", "range", "Должно быть от 1 до 100.".to_owned()),
            ]
        );
        assert_eq!(
            flat[1].message.render(Locale::Uz),
            "1 va 100 oraligʻida boʻlishi kerak."
        );
    }

    #[test]
    fn problem_has_type_code_status_and_texts_in_the_language_asked_for() {
        let error = ApiError::not_found(texts::resource_not_found());
        let problem = error.to_problem(Locale::Uz);
        assert_eq!(problem.status, 404);
        assert_eq!(problem.code, "not-found");
        assert_eq!(problem.kind, "https://kubesec.uz/problems/not-found");
        assert_eq!(problem.title, "Topilmadi");
        assert_eq!(
            problem.detail.as_deref(),
            Some("Soʻralgan maʼlumot topilmadi.")
        );
        let ru = error.to_problem(Locale::Ru);
        assert_eq!(ru.title, "Не найдено");
        assert_eq!(ru.code, "not-found");
        let en = error.to_problem(Locale::En);
        assert_eq!(
            en.detail.as_deref(),
            Some("The requested item was not found.")
        );
    }

    #[test]
    fn a_specific_code_keeps_the_status_title_and_detail() {
        let error =
            ApiError::Unavailable(texts::sign_in_check_unavailable()).with_code("lab-queue-full");
        let problem = error.to_problem(Locale::En);
        assert_eq!(problem.status, 503);
        assert_eq!(problem.code, "lab-queue-full");
        assert_eq!(problem.kind, "https://kubesec.uz/problems/lab-queue-full");
        assert_eq!(problem.title, "Service unavailable");
        assert_eq!(
            problem.detail.as_deref(),
            Some("Your sign-in cannot be checked right now. Try again in a moment.")
        );

        // A second code replaces the first; it never nests.
        let again = error.with_code("lab-paused");
        assert!(
            matches!(&again, ApiError::Coded { inner, .. } if matches!(**inner, ApiError::Unavailable(_)))
        );
        assert_eq!(again.to_problem(Locale::Uz).code, "lab-paused");

        let response = ApiError::Unauthorized.with_code("x-y").into_response();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(response.headers().contains_key(header::WWW_AUTHENTICATE));
    }

    #[test]
    fn internal_errors_hide_the_cause() {
        let problem =
            ApiError::Internal(anyhow::anyhow!("password=hunter2 in DSN")).to_problem(Locale::En);
        assert_eq!(problem.status, 500);
        assert!(problem.detail.is_none());
        let body = serde_json::to_string(&problem).unwrap_or_default();
        assert!(!body.contains("hunter2"));
    }

    #[test]
    fn response_uses_problem_media_type_and_says_its_language() {
        let response = ApiError::Unauthorized.into_response();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let header = |name| response.headers().get(name).map(HeaderValue::as_bytes);
        assert_eq!(header(header::CONTENT_TYPE), Some(PROBLEM_JSON.as_bytes()));
        assert_eq!(header(header::CONTENT_LANGUAGE), Some(&b"uz"[..]));
        assert_eq!(header(header::VARY), Some(&b"accept-language"[..]));
        assert!(response.headers().contains_key(header::WWW_AUTHENTICATE));
    }

    async fn ask(accept_language: Option<&str>) -> (StatusCode, Option<String>, serde_json::Value) {
        let app = axum::Router::new()
            .route(
                "/fail",
                get(|| async { ApiError::field("limit", "range", texts::between(1, 100)) }),
            )
            .route("/ok", get(|| async { "fine" }))
            .layer(axum::middleware::from_fn(localize_problems));
        let mut request = axum::http::Request::get("/fail");
        if let Some(value) = accept_language {
            request = request.header(header::ACCEPT_LANGUAGE, value);
        }
        let response = app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap_or_default())
            .await
            .unwrap_or_else(|e| match e {});
        let status = response.status();
        let language = response
            .headers()
            .get(header::CONTENT_LANGUAGE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let bytes = response
            .into_body()
            .collect()
            .await
            .map(|b| b.to_bytes())
            .unwrap_or_default();
        let ok = app
            .oneshot(
                axum::http::Request::get("/ok")
                    .header(header::ACCEPT_LANGUAGE, "ru")
                    .body(Body::empty())
                    .unwrap_or_default(),
            )
            .await
            .unwrap_or_else(|e| match e {});
        assert!(ok.headers().get(header::CONTENT_LANGUAGE).is_none());
        (
            status,
            language,
            serde_json::from_slice(&bytes).unwrap_or_default(),
        )
    }

    #[tokio::test]
    async fn the_middleware_answers_in_the_requests_language_and_falls_back_to_uzbek() {
        let (status, language, body) = ask(Some("ru-RU,ru;q=0.9,en;q=0.8")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(language.as_deref(), Some("ru"));
        assert_eq!(body["title"], "Данные заполнены неверно");
        assert_eq!(body["detail"], "Некоторые поля заполнены неверно.");
        assert_eq!(body["errors"][0]["message"], "Должно быть от 1 до 100.");
        assert_eq!(body["code"], "validation");

        let (_, language, body) = ask(Some("en-GB")).await;
        assert_eq!(language.as_deref(), Some("en"));
        assert_eq!(body["title"], "Invalid data");
        assert_eq!(body["errors"][0]["message"], "Must be between 1 and 100.");

        for header in [None, Some("de-DE, fr;q=0.8"), Some("*")] {
            let (_, language, body) = ask(header).await;
            assert_eq!(language.as_deref(), Some("uz"), "{header:?}");
            assert_eq!(body["title"], "Maʼlumotlar notoʻgʻri");
            assert_eq!(
                body["errors"][0]["message"],
                "1 va 100 oraligʻida boʻlishi kerak."
            );
            assert_eq!(body["code"], "validation");
        }
    }
}
