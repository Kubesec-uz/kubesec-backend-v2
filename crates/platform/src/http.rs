//! HTTP building blocks: extractors that answer with problem+json, the common middleware stack,
//! health and readiness.

use std::any::Any;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{FromRequest, FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::sensitive_headers::SetSensitiveRequestHeadersLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;
use utoipa::ToSchema;
use validator::Validate;

use crate::error::{ApiError, localize_problems};
use crate::texts;

/// `x-request-id`: set when missing, echoed in the response, recorded in the trace span.
pub static REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// JSON body extractor whose rejections are problem+json.
#[derive(Debug, Clone, Copy, Default)]
pub struct ApiJson<T>(pub T);

impl<T, S> FromRequest<S> for ApiJson<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(rejection) => Err(json_rejection(&rejection)),
        }
    }
}

fn json_rejection(rejection: &JsonRejection) -> ApiError {
    match rejection {
        JsonRejection::JsonDataError(e) => {
            ApiError::field("body", "type", texts::body_wrong_shape(e.body_text()))
        }
        JsonRejection::MissingJsonContentType(_) => {
            ApiError::BadRequest(texts::json_content_type())
        }
        other => ApiError::BadRequest(texts::body_unreadable(other.body_text())),
    }
}

/// JSON body that is also validated with `validator`; errors list field paths.
#[derive(Debug, Clone, Copy, Default)]
pub struct ValidJson<T>(pub T);

impl<T, S> FromRequest<S> for ValidJson<T>
where
    T: DeserializeOwned + Validate,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let ApiJson(value) = ApiJson::<T>::from_request(req, state).await?;
        value.validate()?;
        Ok(Self(value))
    }
}

impl<T: Serialize> IntoResponse for ApiJson<T> {
    fn into_response(self) -> Response {
        Json(self.0).into_response()
    }
}

/// Query-string extractor whose rejections are problem+json.
#[derive(Debug, Clone, Default)]
pub struct ApiQuery<T>(pub T);

impl<T, S> FromRequestParts<S> for ApiQuery<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        axum::extract::Query::<T>::from_request_parts(parts, state)
            .await
            .map(|q| Self(q.0))
            .map_err(|e: QueryRejection| ApiError::BadRequest(texts::query_invalid(e.body_text())))
    }
}

/// Path-parameter extractor whose rejections are problem+json.
#[derive(Debug, Clone, Default)]
pub struct ApiPath<T>(pub T);

impl<T, S> FromRequestParts<S> for ApiPath<T>
where
    T: DeserializeOwned + Send,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        axum::extract::Path::<T>::from_request_parts(parts, state)
            .await
            .map(|p| Self(p.0))
            .map_err(|e: PathRejection| ApiError::BadRequest(texts::path_invalid(e.body_text())))
    }
}

/// Shortest `Idempotency-Key`.
const IDEMPOTENCY_KEY_MIN: usize = 8;
/// Longest `Idempotency-Key`.
const IDEMPOTENCY_KEY_MAX: usize = 128;

/// `Idempotency-Key` header (spec §8): required on POSTs that create money or sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdempotencyKey(pub String);

impl<S: Send + Sync> FromRequestParts<S> for IdempotencyKey {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let value = parts
            .headers
            .get("idempotency-key")
            .ok_or_else(|| {
                ApiError::field(
                    "Idempotency-Key",
                    "required",
                    texts::idempotency_key_required(),
                )
            })?
            .to_str()
            .map_err(|_| {
                ApiError::field("Idempotency-Key", "invalid", texts::idempotency_key_ascii())
            })?
            .trim();
        let valid = (IDEMPOTENCY_KEY_MIN..=IDEMPOTENCY_KEY_MAX).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.');
        if !valid {
            return Err(ApiError::field(
                "Idempotency-Key",
                "invalid",
                texts::idempotency_key_format(IDEMPOTENCY_KEY_MIN, IDEMPOTENCY_KEY_MAX),
            ));
        }
        Ok(Self(value.to_owned()))
    }
}

/// Liveness/readiness body.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Health {
    /// `ok` or `unavailable`.
    pub status: &'static str,
    /// Per-dependency status (readiness only).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<HealthCheck>,
}

/// One dependency check.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct HealthCheck {
    /// Dependency name.
    pub name: &'static str,
    /// True when reachable.
    pub ok: bool,
}

/// A readiness probe for one dependency.
pub trait ReadinessCheck: Send + Sync + 'static {
    /// Dependency name.
    fn name(&self) -> &'static str;
    /// True when the dependency answers.
    fn check(&self) -> futures::future::BoxFuture<'_, bool>;
}

/// Checks PostgreSQL with `SELECT 1`.
#[derive(Debug, Clone)]
pub struct PostgresCheck(pub sqlx::PgPool);

impl ReadinessCheck for PostgresCheck {
    fn name(&self) -> &'static str {
        "postgres"
    }
    fn check(&self) -> futures::future::BoxFuture<'_, bool> {
        Box::pin(async move { sqlx::query("SELECT 1").execute(&self.0).await.is_ok() })
    }
}

/// Checks Redis with `PING`.
#[derive(Clone)]
pub struct RedisCheck(pub redis::aio::ConnectionManager);

impl std::fmt::Debug for RedisCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RedisCheck")
    }
}

impl ReadinessCheck for RedisCheck {
    fn name(&self) -> &'static str {
        "redis"
    }
    fn check(&self) -> futures::future::BoxFuture<'_, bool> {
        Box::pin(async move {
            let mut conn = self.0.clone();
            redis::cmd("PING")
                .query_async::<String>(&mut conn)
                .await
                .is_ok()
        })
    }
}

/// Health routes: `GET /healthz` (process up) and `GET /readyz` (dependencies reachable).
pub fn health_router(checks: Vec<Arc<dyn ReadinessCheck>>) -> axum::Router {
    let checks = Arc::new(checks);
    axum::Router::new()
        .route(
            "/healthz",
            axum::routing::get(|| async {
                Json(Health {
                    status: "ok",
                    checks: Vec::new(),
                })
            }),
        )
        .route(
            "/readyz",
            axum::routing::get(move || {
                let checks = Arc::clone(&checks);
                async move { readiness(&checks).await }
            }),
        )
}

async fn readiness(checks: &[Arc<dyn ReadinessCheck>]) -> Response {
    let mut results = Vec::with_capacity(checks.len());
    for check in checks {
        let ok = tokio::time::timeout(Duration::from_secs(2), check.check())
            .await
            .unwrap_or(false);
        results.push(HealthCheck {
            name: check.name(),
            ok,
        });
    }
    let all_ok = results.iter().all(|c| c.ok);
    let status = if all_ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let body = Health {
        status: if all_ok { "ok" } else { "unavailable" },
        checks: results,
    };
    (status, Json(body)).into_response()
}

/// Asks the server of this container whether it is ready: an error unless `GET /readyz` on `listen`
/// answers 200 within 5 seconds. For the `healthcheck` commands: the images have no shell or HTTP
/// client that a container healthcheck could use.
pub async fn probe_readiness(listen: SocketAddr) -> anyhow::Result<()> {
    tokio::time::timeout(Duration::from_secs(5), ask_readiness(listen))
        .await
        .map_err(|_| anyhow::anyhow!("{listen}: no answer within 5 seconds"))?
}

async fn ask_readiness(listen: SocketAddr) -> anyhow::Result<()> {
    let mut address = listen;
    if address.ip().is_unspecified() {
        address.set_ip(IpAddr::V4(Ipv4Addr::LOCALHOST));
    }
    let mut stream = tokio::net::TcpStream::connect(address).await?;
    stream
        .write_all(b"GET /readyz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await?;
    let mut status = String::new();
    BufReader::new(stream).read_line(&mut status).await?;
    anyhow::ensure!(
        status.split(' ').nth(1) == Some("200"),
        "{address}: {}",
        status.trim_end()
    );
    Ok(())
}

/// 404 for unknown routes, as problem+json.
pub async fn not_found() -> ApiError {
    ApiError::not_found(texts::no_such_endpoint())
}

fn panic_response(_err: Box<dyn Any + Send + 'static>) -> Response {
    tracing::error!("handler panicked");
    ApiError::Internal(anyhow::anyhow!("panic")).into_response()
}

/// A route that takes larger bodies than the rest (an upload): its own limit in place of
/// [`HttpSettings::body_limit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyLimit {
    /// Method of the route.
    pub method: Method,
    /// Path of the route as the router has it; a `{name}` segment stands for any one segment.
    pub path: &'static str,
    /// Most bytes in the body.
    pub max_bytes: usize,
}

impl BodyLimit {
    /// The limit of `POST <path>`.
    pub const fn post(path: &'static str, max_bytes: usize) -> Self {
        Self {
            method: Method::POST,
            path,
            max_bytes,
        }
    }

    fn covers(&self, method: &Method, path: &str) -> bool {
        let segment = |(wanted, given): (&str, &str)| {
            wanted == given
                || (wanted.starts_with('{') && wanted.ends_with('}') && !given.is_empty())
        };
        *method == self.method
            && self.path.split('/').count() == path.split('/').count()
            && self.path.split('/').zip(path.split('/')).all(segment)
    }
}

/// The body limits of a server: one for every route, and the routes with their own.
#[derive(Debug)]
struct BodyLimits {
    default: usize,
    routes: Vec<BodyLimit>,
}

impl BodyLimits {
    fn of(&self, method: &Method, path: &str) -> usize {
        self.routes
            .iter()
            .find(|route| route.covers(method, path))
            .map_or(self.default, |route| route.max_bytes)
    }
}

/// Middleware: refuses a body over the route's limit with a 413 problem. A body that declares its
/// length is refused before it is read; one that does not is cut off at the limit, and the
/// extractor that reads it fails.
async fn limit_body(
    State(limits): State<Arc<BodyLimits>>,
    request: Request,
    next: axum::middleware::Next,
) -> Response {
    let limit = limits.of(request.method(), request.uri().path());
    let declared = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    if declared.is_some_and(|length| length > limit as u64) {
        return ApiError::PayloadTooLarge(texts::body_too_large(limit)).into_response();
    }
    let request =
        request.map(|body| axum::body::Body::new(http_body_util::Limited::new(body, limit)));
    next.run(request).await
}

/// The headers every answer has, also an error or a redirect, unless its handler set its own. The
/// API answers JSON, files and event streams, never a page: nothing in an answer may load or run
/// anything, and no page may frame it.
const SECURITY_HEADERS: [(HeaderName, HeaderValue); 3] = [
    (
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    ),
    (
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    ),
    (
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
    ),
];

async fn security_headers(mut response: Response) -> Response {
    for (name, value) in SECURITY_HEADERS {
        response.headers_mut().entry(name).or_insert(value);
    }
    response
}

/// Settings of the common middleware.
#[derive(Debug, Clone)]
pub struct HttpSettings {
    /// Request timeout.
    pub timeout: Duration,
    /// Maximum request body size.
    pub body_limit: usize,
    /// Routes with a limit of their own (uploads).
    pub body_limits: Vec<BodyLimit>,
    /// CORS origins (empty: CORS disabled).
    pub cors_allowed_origins: Vec<String>,
}

impl Default for HttpSettings {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(15),
            body_limit: 1024 * 1024,
            body_limits: Vec::new(),
            cors_allowed_origins: Vec::new(),
        }
    }
}

/// Wraps a router with: sensitive-header redaction, request ids, tracing, timeout, panic catching,
/// the body limit (one for every route, and [`HttpSettings::body_limits`] for the uploads),
/// problems in the request's language ([`localize_problems`]), CORS, the security headers, and a
/// problem+json 404 fallback.
pub fn with_common_layers(router: axum::Router, settings: &HttpSettings) -> axum::Router {
    let trace = TraceLayer::new_for_http().make_span_with(|request: &axum::http::Request<_>| {
        let request_id = request
            .headers()
            .get(&REQUEST_ID)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("-");
        tracing::info_span!(
            "http",
            method = %request.method(),
            path = %request.uri().path(),
            request_id = %request_id,
        )
    });
    let limits = Arc::new(BodyLimits {
        default: settings.body_limit,
        routes: settings.body_limits.clone(),
    });
    let mut router = router
        .fallback(not_found)
        .layer(CatchPanicLayer::custom(panic_response))
        .layer(axum::middleware::from_fn_with_state(limits, limit_body))
        .layer(axum::middleware::from_fn(localize_problems))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::GATEWAY_TIMEOUT,
            settings.timeout,
        ))
        .layer(PropagateRequestIdLayer::new(REQUEST_ID.clone()))
        .layer(trace)
        .layer(SetRequestIdLayer::new(REQUEST_ID.clone(), MakeRequestUuid))
        .layer(SetSensitiveRequestHeadersLayer::new([
            header::AUTHORIZATION,
            header::COOKIE,
        ]));
    let origins: Vec<HeaderValue> = settings
        .cors_allowed_origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();
    if !origins.is_empty() {
        router = router.layer(
            CorsLayer::new()
                .allow_origin(AllowOrigin::list(origins))
                .allow_methods([
                    Method::GET,
                    Method::POST,
                    Method::PUT,
                    Method::PATCH,
                    Method::DELETE,
                ])
                .allow_headers([
                    header::AUTHORIZATION,
                    header::CONTENT_TYPE,
                    HeaderName::from_static("idempotency-key"),
                ])
                .max_age(Duration::from_secs(600)),
        );
    }
    // Outermost: the answers of the other layers (a preflight, a timeout, a 413) have them too.
    router.layer(axum::middleware::map_response(security_headers))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(bool);

    impl ReadinessCheck for Fixed {
        fn name(&self) -> &'static str {
            "fixed"
        }
        fn check(&self) -> futures::future::BoxFuture<'_, bool> {
            Box::pin(async { self.0 })
        }
    }

    async fn probe_with(ready: bool) -> anyhow::Result<()> {
        let listener = tokio::net::TcpListener::bind(("0.0.0.0", 0)).await?;
        let address = listener.local_addr()?;
        let router = health_router(vec![Arc::new(Fixed(ready))]);
        let server = tokio::spawn(async move { axum::serve(listener, router).await });
        let answer = probe_readiness(address).await;
        server.abort();
        answer
    }

    #[tokio::test]
    async fn the_probe_reports_readiness() {
        assert!(probe_with(true).await.is_ok());
        let error = probe_with(false).await.unwrap_err().to_string();
        assert!(error.contains("503"), "{error}");
    }

    #[test]
    fn a_route_with_its_own_limit_is_found_by_method_and_path() {
        let limits = BodyLimits {
            default: 10,
            routes: vec![
                BodyLimit::post("/api/v1/admin/media", 100),
                BodyLimit::post("/api/v1/things/{id}/files", 200),
            ],
        };
        let of = |method: Method, path: &str| limits.of(&method, path);
        assert_eq!(of(Method::POST, "/api/v1/admin/media"), 100);
        assert_eq!(of(Method::PUT, "/api/v1/admin/media"), 10);
        assert_eq!(of(Method::POST, "/api/v1/admin/media/x"), 10);
        assert_eq!(of(Method::POST, "/api/v1/admin"), 10);
        assert_eq!(of(Method::POST, "/api/v1/things/7/files"), 200);
        assert_eq!(of(Method::POST, "/api/v1/things//files"), 10);
        assert_eq!(of(Method::POST, "/api/v1/things/7/8/files"), 10);
    }

    async fn post_bytes(router: &axum::Router, uri: &str, length: usize) -> StatusCode {
        use tower::ServiceExt as _;
        let request = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_LENGTH, length)
            .body(axum::body::Body::from(vec![0u8; length]));
        let Ok(request) = request else {
            return StatusCode::INTERNAL_SERVER_ERROR;
        };
        match router.clone().oneshot(request).await {
            Ok(response) => response.status(),
            Err(never) => match never {},
        }
    }

    #[tokio::test]
    async fn bodies_over_the_limit_of_their_route_are_refused() {
        async fn length(body: axum::body::Bytes) -> String {
            body.len().to_string()
        }
        let router = axum::Router::new()
            .route("/small", axum::routing::post(length))
            .route("/upload", axum::routing::post(length));
        let settings = HttpSettings {
            body_limit: 16,
            body_limits: vec![BodyLimit::post("/upload", 64)],
            ..HttpSettings::default()
        };
        let router = with_common_layers(router, &settings);
        assert_eq!(post_bytes(&router, "/small", 16).await, StatusCode::OK);
        assert_eq!(
            post_bytes(&router, "/small", 17).await,
            StatusCode::PAYLOAD_TOO_LARGE
        );
        assert_eq!(post_bytes(&router, "/upload", 64).await, StatusCode::OK);
        assert_eq!(
            post_bytes(&router, "/upload", 65).await,
            StatusCode::PAYLOAD_TOO_LARGE
        );
    }

    #[tokio::test]
    async fn every_answer_has_the_security_headers() {
        use tower::ServiceExt as _;
        async fn own() -> impl IntoResponse {
            ([(header::CONTENT_SECURITY_POLICY, "sandbox")], "own")
        }
        let router = axum::Router::new()
            .route("/ok", axum::routing::post(|| async { "ok" }))
            .route("/own", axum::routing::get(own))
            .route(
                "/slow",
                axum::routing::get(|| async { tokio::time::sleep(Duration::from_secs(5)).await }),
            )
            .route(
                "/panic",
                axum::routing::get(|| async { panic!("a handler's mistake") }),
            );
        let settings = HttpSettings {
            timeout: Duration::from_millis(50),
            body_limit: 4,
            cors_allowed_origins: vec!["https://web.test".to_owned()],
            ..HttpSettings::default()
        };
        let router = with_common_layers(router, &settings);
        let csp = "default-src 'none'; frame-ancestors 'none'";
        for (method, path, body, status, policy) in [
            (Method::POST, "/ok", "", StatusCode::OK, csp),
            (Method::GET, "/own", "", StatusCode::OK, "sandbox"),
            (Method::GET, "/nowhere", "", StatusCode::NOT_FOUND, csp),
            (Method::GET, "/slow", "", StatusCode::GATEWAY_TIMEOUT, csp),
            (
                Method::POST,
                "/ok",
                "12345",
                StatusCode::PAYLOAD_TOO_LARGE,
                csp,
            ),
            (
                Method::GET,
                "/panic",
                "",
                StatusCode::INTERNAL_SERVER_ERROR,
                csp,
            ),
            // A CORS preflight, which no handler sees.
            (Method::OPTIONS, "/ok", "", StatusCode::OK, csp),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .header(header::ORIGIN, "https://web.test")
                .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                .header(header::CONTENT_LENGTH, body.len())
                .body(axum::body::Body::from(body))
                .expect("a request");
            let Ok(answer) = router.clone().oneshot(request).await;
            assert_eq!(answer.status(), status, "{path}");
            let header = |name: HeaderName| {
                let all: Vec<_> = answer.headers().get_all(name).iter().collect();
                assert_eq!(all.len(), 1, "{path}");
                all[0].to_str().unwrap_or_default().to_owned()
            };
            assert_eq!(header(header::X_CONTENT_TYPE_OPTIONS), "nosniff", "{path}");
            assert_eq!(header(header::REFERRER_POLICY), "no-referrer", "{path}");
            assert_eq!(header(header::CONTENT_SECURITY_POLICY), policy, "{path}");
        }
    }

    #[tokio::test]
    async fn the_probe_fails_without_a_server() {
        // Port 1 is never listened on here.
        let nobody = SocketAddr::from((Ipv4Addr::LOCALHOST, 1));
        assert!(probe_readiness(nobody).await.is_err());
    }
}
