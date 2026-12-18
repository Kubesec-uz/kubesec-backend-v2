//! Test support (feature `test-support`): PostgreSQL/Redis containers, a token issuer and HTTP
//! helpers for integration tests.
//!
//! Containers are started once with testcontainers and reused across test binaries and runs
//! (`kubesec-test-postgres`, `kubesec-test-redis`); each test gets its own database. Set
//! `KUBESEC_TEST_DATABASE_URL` (an admin URL) and `KUBESEC_TEST_REDIS_URL` to use existing servers.
//! Remove the containers with `make test-clean`.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::{KeyPair, KeySize, PublicKeyComponents};
use aws_lc_rs::signature::KeyPair as _;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http_body_util::BodyExt;
use jsonwebtoken::jwk::JwkSet;
use sqlx::migrate::Migrator;
use sqlx::{Connection, Executor, PgConnection, PgPool};
use testcontainers::core::{ContainerPort, WaitFor};
use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, GenericImage, ImageExt, ReuseDirective};
use tokio::sync::OnceCell;
use tower::ServiceExt;
use uuid::Uuid;

use crate::auth::{AuthError, Authenticator, JwksSource, JwksVerifier};
use crate::config::AuthConfig;

const PG_IMAGE: &str = "docker.io/library/postgres";
const PG_TAG: &str = "18.7-alpine";
const REDIS_IMAGE: &str = "docker.io/library/redis";
const REDIS_TAG: &str = "8.6.10-alpine";
/// Password of the throwaway test server (not a secret: the container holds only test data).
const PG_TEST_PASSWORD: &str = "kubesec-test-only";

struct Server {
    url: String,
    _container: Option<ContainerAsync<GenericImage>>,
}

static POSTGRES: OnceCell<Server> = OnceCell::const_new();
static REDIS: OnceCell<Server> = OnceCell::const_new();

async fn postgres_server() -> &'static Server {
    POSTGRES
        .get_or_init(|| async {
            if let Ok(url) = std::env::var("KUBESEC_TEST_DATABASE_URL") {
                return Server {
                    url,
                    _container: None,
                };
            }
            let container = GenericImage::new(PG_IMAGE, PG_TAG)
                .with_exposed_port(ContainerPort::Tcp(5432))
                .with_wait_for(WaitFor::message_on_stderr(
                    "database system is ready to accept connections",
                ))
                .with_env_var("POSTGRES_PASSWORD", PG_TEST_PASSWORD)
                .with_container_name("kubesec-test-postgres")
                .with_reuse(ReuseDirective::Always)
                .start()
                .await
                .expect("start postgres test container (is DOCKER_HOST set?)");
            let host = container.get_host().await.expect("container host");
            let port = container
                .get_host_port_ipv4(5432)
                .await
                .expect("postgres port");
            let url = format!("postgres://postgres:{PG_TEST_PASSWORD}@{host}:{port}/postgres");
            wait_for_postgres(&url).await;
            drop_stale_databases(&url).await;
            Server {
                url,
                _container: Some(container),
            }
        })
        .await
}

async fn wait_for_postgres(url: &str) {
    for _ in 0..60 {
        if PgConnection::connect(url).await.is_ok() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    panic!("postgres test server did not accept connections");
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Drops test databases (`t_<unix>_<rand>`) older than one hour, left by earlier runs.
async fn drop_stale_databases(url: &str) {
    let mut conn = PgConnection::connect(url).await.expect("connect admin");
    let names: Vec<(String,)> =
        sqlx::query_as("SELECT datname FROM pg_database WHERE datname LIKE 't\\_%'")
            .fetch_all(&mut conn)
            .await
            .unwrap_or_default();
    let cutoff = now_secs().saturating_sub(3600);
    for (name,) in names {
        let created = name
            .split('_')
            .nth(1)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        if created < cutoff && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            let _ = conn
                .execute(sqlx::AssertSqlSafe(format!(
                    "DROP DATABASE IF EXISTS {name} WITH (FORCE)"
                )))
                .await;
        }
    }
}

/// A fresh, empty database for one test.
#[derive(Debug, Clone)]
pub struct TestDb {
    /// Pool connected to the test database.
    pub pool: PgPool,
    /// Connection URL of the test database.
    pub url: String,
}

/// Creates a fresh database and runs the given migrators on it.
pub async fn test_db(migrators: &[&Migrator]) -> TestDb {
    let server = postgres_server().await;
    let name = format!("t_{}_{}", now_secs(), Uuid::new_v4().simple());
    let mut admin = PgConnection::connect(&server.url)
        .await
        .expect("connect admin");
    admin
        .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
        .await
        .expect("create test database");
    let base = server
        .url
        .rsplit_once('/')
        .map(|(base, _)| base.to_owned())
        .expect("url has a database");
    let url = format!("{base}/{name}");
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(8)
        .connect(&url)
        .await
        .expect("connect test database");
    for migrator in migrators {
        migrator.run(&pool).await.expect("run migrations");
    }
    TestDb { pool, url }
}

/// URL of the shared Redis test server.
pub async fn redis_url() -> String {
    REDIS
        .get_or_init(|| async {
            if let Ok(url) = std::env::var("KUBESEC_TEST_REDIS_URL") {
                return Server {
                    url,
                    _container: None,
                };
            }
            let container = GenericImage::new(REDIS_IMAGE, REDIS_TAG)
                .with_exposed_port(ContainerPort::Tcp(6379))
                .with_wait_for(WaitFor::message_on_stdout("Ready to accept connections"))
                .with_container_name("kubesec-test-redis")
                .with_reuse(ReuseDirective::Always)
                .start()
                .await
                .expect("start redis test container");
            let host = container.get_host().await.expect("container host");
            let port = container
                .get_host_port_ipv4(6379)
                .await
                .expect("redis port");
            Server {
                url: format!("redis://{host}:{port}"),
                _container: Some(container),
            }
        })
        .await
        .url
        .clone()
}

/// A Redis connection to the shared test server.
pub async fn redis() -> redis::aio::ConnectionManager {
    let client = redis::Client::open(redis_url().await).expect("redis url");
    client
        .get_connection_manager()
        .await
        .expect("connect redis")
}

/// Issues RS256 tokens shaped like Keycloak access tokens, with a key generated at test time.
pub struct TestIssuer {
    key: KeyPair,
    /// Key id in the token header and JWKS.
    pub kid: String,
    /// `iss` claim.
    pub issuer: String,
    /// `aud` claim.
    pub audience: String,
}

impl std::fmt::Debug for TestIssuer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestIssuer")
            .field("kid", &self.kid)
            .finish()
    }
}

impl Default for TestIssuer {
    fn default() -> Self {
        Self::new("test-key-1")
    }
}

impl TestIssuer {
    /// A new issuer with a fresh 2048-bit key.
    pub fn new(kid: &str) -> Self {
        Self {
            key: KeyPair::generate(KeySize::Rsa2048).expect("generate rsa key"),
            kid: kid.to_owned(),
            issuer: "http://keycloak.test/realms/kubesec".to_owned(),
            audience: "kubesec-api".to_owned(),
        }
    }

    /// Auth settings that accept this issuer's tokens.
    pub fn auth_config(&self) -> AuthConfig {
        AuthConfig {
            issuer: self.issuer.clone(),
            audience: self.audience.clone(),
            jwks_url: format!("{}/protocol/openid-connect/certs", self.issuer),
            admin_role: "kubesec-admin".to_owned(),
            jwks_ttl: std::time::Duration::from_secs(600),
            jwks_min_refresh: std::time::Duration::from_secs(30),
            leeway_secs: 0,
        }
    }

    /// The public key as a JWKS document.
    pub fn jwks(&self) -> JwkSet {
        let components = PublicKeyComponents::<Vec<u8>>::from(self.key.public_key());
        let json = serde_json::json!({
            "keys": [{
                "kid": self.kid,
                "kty": "RSA",
                "alg": "RS256",
                "use": "sig",
                "n": URL_SAFE_NO_PAD.encode(&components.n),
                "e": URL_SAFE_NO_PAD.encode(&components.e),
            }]
        });
        serde_json::from_value(json).expect("valid jwks")
    }

    /// Signs arbitrary claims with RS256 and this issuer's `kid`.
    pub fn sign(&self, claims: &serde_json::Value) -> String {
        let header = serde_json::json!({"alg": "RS256", "typ": "JWT", "kid": self.kid});
        let signing_input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&header).expect("header")),
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims).expect("claims")),
        );
        let mut signature = vec![0; self.key.public_modulus_len()];
        self.key
            .sign(
                &aws_lc_rs::signature::RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                signing_input.as_bytes(),
                &mut signature,
            )
            .expect("sign");
        format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(signature))
    }

    /// Standard Keycloak-like claims for a user with realm roles.
    pub fn claims(&self, user: Uuid, roles: &[&str]) -> serde_json::Value {
        let now = now_secs();
        serde_json::json!({
            "iss": self.issuer,
            "aud": [self.audience, "account"],
            "sub": user.to_string(),
            "exp": now + 300,
            "iat": now,
            "azp": "kubesec-web",
            "typ": "Bearer",
            "email": format!("{}@example.test", user.simple()),
            "name": "[ISM]",
            "email_verified": true,
            "realm_access": { "roles": roles },
        })
    }

    /// A valid access token for `user` with `roles`.
    pub fn token(&self, user: Uuid, roles: &[&str]) -> String {
        self.sign(&self.claims(user, roles))
    }

    /// An authenticator that trusts this issuer.
    pub fn authenticator(&self) -> Authenticator {
        let config = self.auth_config();
        let verifier = JwksVerifier::new(&config, Box::new(StaticJwks(self.jwks())));
        Authenticator::new(Arc::new(verifier), config.admin_role)
    }
}

/// A JWKS source that always returns the same set.
#[derive(Debug, Clone)]
pub struct StaticJwks(pub JwkSet);

impl JwksSource for StaticJwks {
    fn fetch(&self) -> futures::future::BoxFuture<'_, Result<JwkSet, AuthError>> {
        let set = self.0.clone();
        Box::pin(async move { Ok(set) })
    }
}

/// A response read in full.
#[derive(Debug)]
pub struct TestResponse {
    /// Status code.
    pub status: StatusCode,
    /// Headers.
    pub headers: axum::http::HeaderMap,
    /// Body parsed as JSON (`Null` when empty or not JSON).
    pub json: serde_json::Value,
    /// Raw body.
    pub body: Vec<u8>,
}

/// Builds and sends requests to a router.
#[derive(Debug, Clone)]
pub struct TestClient {
    router: axum::Router,
}

impl TestClient {
    /// A client for `router`.
    pub fn new(router: axum::Router) -> Self {
        Self { router }
    }

    /// Sends a request.
    pub async fn send(&self, request: Request<Body>) -> TestResponse {
        let response = self
            .router
            .clone()
            .oneshot(request)
            .await
            .expect("infallible router");
        let status = response.status();
        let headers = response.headers().clone();
        let body = response
            .into_body()
            .collect()
            .await
            .expect("read body")
            .to_bytes()
            .to_vec();
        let json = serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
        TestResponse {
            status,
            headers,
            json,
            body,
        }
    }

    /// Sends a JSON request with an optional bearer token.
    pub async fn json(
        &self,
        method: Method,
        uri: &str,
        token: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> TestResponse {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(token) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let request = match body {
            Some(body) => builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_vec(&body).expect("json body"))),
            None => builder.body(Body::empty()),
        }
        .expect("request");
        self.send(request).await
    }

    /// `GET` with an optional token.
    pub async fn get(&self, uri: &str, token: Option<&str>) -> TestResponse {
        self.json(Method::GET, uri, token, None).await
    }
}
