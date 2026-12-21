//! Keycloak access-token validation (JWKS) and request extractors.
//!
//! - Only RS256 is accepted (Keycloak's default realm key); `none` and HMAC tokens are rejected
//!   before any key lookup.
//! - Keys come from the realm JWKS and are cached by `kid`. The cache refreshes after a TTL and
//!   when a token names an unknown `kid` (key rotation), at most once per `jwks_min_refresh`, so a
//!   flood of random `kid`s cannot hammer Keycloak.
//! - Claims checked: `iss` (exact), `aud` (contains the API audience), `exp` (required), `nbf`,
//!   `sub` (must be a UUID, Keycloak's user id). Roles come from `realm_access.roles`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use jsonwebtoken::jwk::{JwkSet, KeyAlgorithm, PublicKeyUse};
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use tokio::sync::{Mutex, RwLock};
use uuid::Uuid;

use crate::config::AuthConfig;
use crate::error::ApiError;
use crate::i18n::Locale;

/// Why a token was rejected. Never sent to clients (they get a plain 401).
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    /// No `Authorization: Bearer` header.
    #[error("missing bearer token")]
    Missing,
    /// The header or token is malformed or fails validation.
    #[error("invalid token: {0}")]
    Invalid(String),
    /// The token's key id is not in the JWKS (even after a refresh).
    #[error("unknown signing key {0}")]
    UnknownKey(String),
    /// The JWKS could not be fetched.
    #[error("jwks unavailable: {0}")]
    JwksUnavailable(String),
}

/// `realm_access` claim.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RealmAccess {
    /// Realm role names.
    #[serde(default)]
    pub roles: Vec<String>,
}

/// Claims we read from a Keycloak access token.
#[derive(Debug, Clone, Deserialize)]
pub struct Claims {
    /// Keycloak user id.
    pub sub: String,
    /// Expiry (seconds since epoch).
    pub exp: u64,
    /// When the token was issued (seconds since epoch).
    #[serde(default)]
    pub iat: Option<i64>,
    /// Authorized party (client id).
    #[serde(default)]
    pub azp: Option<String>,
    /// Email, when the `email` scope is granted.
    #[serde(default)]
    pub email: Option<String>,
    /// Whether the address was confirmed when the token was issued (`email` scope).
    #[serde(default)]
    pub email_verified: bool,
    /// Display name, when the `profile` scope is granted.
    #[serde(default)]
    pub name: Option<String>,
    /// Username.
    #[serde(default)]
    pub preferred_username: Option<String>,
    /// The account's language (`profile` scope, user attribute `locale`): set once the person
    /// chose a language on the sign-in page, or an administrator gave the account one.
    #[serde(default)]
    pub locale: Option<String>,
    /// Realm roles.
    #[serde(default)]
    pub realm_access: RealmAccess,
}

/// The authenticated caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthUser {
    /// Keycloak user id (`sub`).
    pub id: Uuid,
    /// Email claim, if present.
    pub email: Option<String>,
    /// The token says the e-mail is confirmed. `false` can be out of date for the lifetime of the
    /// token: ask the identity provider before refusing something for it.
    pub email_verified: bool,
    /// Name claim (or username), if present.
    pub name: Option<String>,
    /// Realm roles (`realm_access.roles`).
    pub roles: HashSet<String>,
    /// When the token was issued (`iat`): the roles are Keycloak's as of then.
    pub issued_at: Option<time::OffsetDateTime>,
    /// The account's language at the identity provider, if it has one of ours (D-199).
    pub locale: Option<Locale>,
}

impl AuthUser {
    /// True when the caller has the realm role.
    pub fn has_role(&self, role: &str) -> bool {
        self.roles.contains(role)
    }

    fn from_claims(claims: Claims) -> Result<Self, AuthError> {
        let id = Uuid::parse_str(&claims.sub)
            .map_err(|_| AuthError::Invalid("sub is not a UUID".to_owned()))?;
        Ok(Self {
            id,
            email: claims.email,
            email_verified: claims.email_verified,
            name: claims.name.or(claims.preferred_username),
            roles: claims.realm_access.roles.into_iter().collect(),
            issued_at: claims
                .iat
                .and_then(|at| time::OffsetDateTime::from_unix_timestamp(at).ok()),
            locale: claims.locale.as_deref().and_then(Locale::from_tag),
        })
    }
}

/// Verifies bearer tokens. The production implementation is [`JwksVerifier`].
pub trait TokenVerifier: Send + Sync + 'static {
    /// Validates the token and returns the caller.
    fn verify<'a>(
        &'a self,
        token: &'a str,
    ) -> futures::future::BoxFuture<'a, Result<AuthUser, AuthError>>;
}

/// A check run after a token is verified, before any handler sees the user (for example: the
/// account is blocked). Return an error to reject the request.
pub trait UserGate: Send + Sync + 'static {
    /// Admits or rejects the verified caller. `locale` is the request's language
    /// (`Accept-Language`, else Uzbek): a profile created now starts in it.
    fn admit<'a>(
        &'a self,
        user: &'a AuthUser,
        locale: Locale,
    ) -> futures::future::BoxFuture<'a, Result<(), ApiError>>;
}

/// Shared authentication state, put into request extensions by [`layer`].
#[derive(Clone)]
pub struct Authenticator {
    verifier: Arc<dyn TokenVerifier>,
    admin_role: Arc<str>,
    gate: Option<Arc<dyn UserGate>>,
}

impl std::fmt::Debug for Authenticator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Authenticator")
            .field("admin_role", &self.admin_role)
            .finish_non_exhaustive()
    }
}

impl Authenticator {
    /// Wraps a verifier.
    pub fn new(verifier: Arc<dyn TokenVerifier>, admin_role: impl Into<Arc<str>>) -> Self {
        Self {
            verifier,
            admin_role: admin_role.into(),
            gate: None,
        }
    }

    /// Adds a check that runs for every authenticated request.
    pub fn with_gate(mut self, gate: Arc<dyn UserGate>) -> Self {
        self.gate = Some(gate);
        self
    }

    /// The realm role that admin endpoints require.
    pub fn admin_role(&self) -> &str {
        &self.admin_role
    }

    /// Verifies a raw bearer token.
    pub async fn verify(&self, token: &str) -> Result<AuthUser, AuthError> {
        self.verifier.verify(token).await
    }
}

/// Adds the authenticator to every request's extensions.
pub fn layer(auth: Authenticator) -> axum::Extension<Authenticator> {
    axum::Extension(auth)
}

fn bearer(parts: &Parts) -> Result<&str, AuthError> {
    let value = parts
        .headers
        .get(AUTHORIZATION)
        .ok_or(AuthError::Missing)?
        .to_str()
        .map_err(|_| AuthError::Invalid("authorization header is not ASCII".to_owned()))?;
    let (scheme, token) = value
        .split_once(' ')
        .ok_or_else(|| AuthError::Invalid("authorization header has no scheme".to_owned()))?;
    if !scheme.eq_ignore_ascii_case("bearer") || token.trim().is_empty() {
        return Err(AuthError::Invalid("expected a bearer token".to_owned()));
    }
    Ok(token.trim())
}

async fn authenticate(parts: &Parts) -> Result<AuthUser, ApiError> {
    let auth = parts.extensions.get::<Authenticator>().ok_or_else(|| {
        ApiError::Internal(anyhow::anyhow!("authenticator layer is not installed"))
    })?;
    let token = bearer(parts).map_err(|_| ApiError::Unauthorized)?;
    let user = auth.verify(token).await.map_err(|err| match err {
        AuthError::JwksUnavailable(detail) => {
            tracing::warn!(%detail, "signing keys unavailable");
            ApiError::Unavailable(crate::texts::sign_in_check_unavailable())
        }
        other => {
            tracing::debug!(error = %other, "token rejected");
            ApiError::Unauthorized
        }
    })?;
    if let Some(gate) = &auth.gate {
        let locale = Locale::from_headers(&parts.headers).unwrap_or_default();
        gate.admit(&user, locale).await?;
    }
    Ok(user)
}

impl<S: Send + Sync> FromRequestParts<S> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        if let Some(user) = parts.extensions.get::<AuthUser>() {
            return Ok(user.clone());
        }
        let user = authenticate(parts).await?;
        parts.extensions.insert(user.clone());
        Ok(user)
    }
}

/// The caller when a token is present, `None` for anonymous requests. A present but invalid token
/// is still rejected with 401.
#[derive(Debug, Clone)]
pub struct MaybeUser(pub Option<AuthUser>);

impl<S: Send + Sync> FromRequestParts<S> for MaybeUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        if parts.headers.get(AUTHORIZATION).is_none() {
            return Ok(Self(None));
        }
        AuthUser::from_request_parts(parts, state)
            .await
            .map(|u| Self(Some(u)))
    }
}

/// A caller with the admin realm role (`kubesec-admin` by default).
#[derive(Debug, Clone)]
pub struct AdminUser(pub AuthUser);

impl<S: Send + Sync> FromRequestParts<S> for AdminUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        let role = parts
            .extensions
            .get::<Authenticator>()
            .map(|a| a.admin_role().to_owned())
            .unwrap_or_default();
        if role.is_empty() || !user.has_role(&role) {
            return Err(ApiError::Forbidden);
        }
        Ok(Self(user))
    }
}

/// Fetches JWKS documents.
pub trait JwksSource: Send + Sync + 'static {
    /// Returns the current key set.
    fn fetch(&self) -> futures::future::BoxFuture<'_, Result<JwkSet, AuthError>>;
}

/// Fetches the JWKS over HTTP.
#[derive(Debug, Clone)]
pub struct HttpJwksSource {
    client: reqwest::Client,
    url: String,
}

impl HttpJwksSource {
    /// A source for `url` with a short timeout.
    pub fn new(url: impl Into<String>) -> Result<Self, AuthError> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|e| AuthError::JwksUnavailable(e.to_string()))?;
        Ok(Self {
            client,
            url: url.into(),
        })
    }
}

impl JwksSource for HttpJwksSource {
    fn fetch(&self) -> futures::future::BoxFuture<'_, Result<JwkSet, AuthError>> {
        Box::pin(async move {
            let response = self
                .client
                .get(&self.url)
                .send()
                .await
                .map_err(|e| AuthError::JwksUnavailable(e.to_string()))?;
            if !response.status().is_success() {
                return Err(AuthError::JwksUnavailable(format!(
                    "jwks returned {}",
                    response.status()
                )));
            }
            response
                .json::<JwkSet>()
                .await
                .map_err(|e| AuthError::JwksUnavailable(e.to_string()))
        })
    }
}

#[derive(Debug, Clone, Copy)]
enum Refresh {
    /// The cache is older than the TTL (or empty).
    Stale,
    /// The cache is fresh but does not know the token's `kid`.
    UnknownKid,
}

#[derive(Default)]
struct KeyCache {
    keys: HashMap<String, Arc<DecodingKey>>,
    fetched_at: Option<Instant>,
}

/// Validates RS256 tokens against a cached JWKS.
pub struct JwksVerifier {
    source: Box<dyn JwksSource>,
    cache: RwLock<KeyCache>,
    refresh_lock: Mutex<Option<Instant>>,
    validation: Validation,
    ttl: Duration,
    min_refresh: Duration,
}

impl std::fmt::Debug for JwksVerifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwksVerifier")
            .field("ttl", &self.ttl)
            .field("min_refresh", &self.min_refresh)
            .finish_non_exhaustive()
    }
}

impl JwksVerifier {
    /// A verifier for the configured issuer and audience.
    pub fn new(config: &AuthConfig, source: Box<dyn JwksSource>) -> Self {
        let mut validation = Validation::new(Algorithm::RS256);
        validation.algorithms = vec![Algorithm::RS256];
        validation.set_issuer(&[&config.issuer]);
        validation.set_audience(&[&config.audience]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        validation.validate_nbf = true;
        validation.leeway = config.leeway_secs;
        Self {
            source,
            cache: RwLock::new(KeyCache::default()),
            refresh_lock: Mutex::new(None),
            validation,
            ttl: config.jwks_ttl,
            min_refresh: config.jwks_min_refresh,
        }
    }

    /// A verifier that fetches the JWKS from `config.jwks_url`.
    pub fn from_config(config: &AuthConfig) -> Result<Self, AuthError> {
        Ok(Self::new(
            config,
            Box::new(HttpJwksSource::new(config.jwks_url.clone())?),
        ))
    }

    async fn cached_key(&self, kid: &str) -> (Option<Arc<DecodingKey>>, bool) {
        let cache = self.cache.read().await;
        let fresh = cache.fetched_at.is_some_and(|at| at.elapsed() < self.ttl);
        (cache.keys.get(kid).cloned(), fresh)
    }

    /// Re-fetches the JWKS. A stale cache is refreshed by one task while the others wait; an
    /// unknown `kid` triggers a refresh at most once per `min_refresh`.
    async fn refresh(&self, reason: Refresh) -> Result<(), AuthError> {
        let mut last = self.refresh_lock.lock().await;
        let cache_fresh = {
            let cache = self.cache.read().await;
            cache.fetched_at.is_some_and(|at| at.elapsed() < self.ttl)
        };
        match reason {
            Refresh::Stale if cache_fresh => return Ok(()),
            Refresh::UnknownKid if last.is_some_and(|at| at.elapsed() < self.min_refresh) => {
                return Ok(());
            }
            _ => {}
        }
        *last = Some(Instant::now());
        let set = self.source.fetch().await?;
        let mut keys = HashMap::new();
        for jwk in &set.keys {
            let Some(kid) = jwk.common.key_id.clone() else {
                continue;
            };
            if matches!(jwk.common.public_key_use, Some(PublicKeyUse::Encryption)) {
                continue;
            }
            if jwk
                .common
                .key_algorithm
                .is_some_and(|alg| alg != KeyAlgorithm::RS256)
            {
                continue;
            }
            match DecodingKey::from_jwk(jwk) {
                Ok(key) => {
                    keys.insert(kid, Arc::new(key));
                }
                Err(e) => tracing::warn!(%kid, error = %e, "skipping unusable jwk"),
            }
        }
        let mut cache = self.cache.write().await;
        cache.keys = keys;
        cache.fetched_at = Some(Instant::now());
        tracing::debug!(keys = cache.keys.len(), "jwks refreshed");
        Ok(())
    }

    async fn key_for(&self, kid: &str) -> Result<Arc<DecodingKey>, AuthError> {
        let (key, fresh) = self.cached_key(kid).await;
        match (key, fresh) {
            (Some(key), true) => Ok(key),
            (Some(key), false) => {
                // Stale cache: try to refresh, but keep serving the known key if Keycloak is down.
                if let Err(e) = self.refresh(Refresh::Stale).await {
                    tracing::warn!(error = %e, "jwks refresh failed; using cached key");
                }
                Ok(self.cached_key(kid).await.0.unwrap_or(key))
            }
            (None, fresh) => {
                self.refresh(if fresh {
                    Refresh::UnknownKid
                } else {
                    Refresh::Stale
                })
                .await?;
                self.cached_key(kid)
                    .await
                    .0
                    .ok_or_else(|| AuthError::UnknownKey(kid.to_owned()))
            }
        }
    }

    /// Validates a token.
    pub async fn verify_token(&self, token: &str) -> Result<AuthUser, AuthError> {
        let header =
            jsonwebtoken::decode_header(token).map_err(|e| AuthError::Invalid(e.to_string()))?;
        if header.alg != Algorithm::RS256 {
            return Err(AuthError::Invalid(format!(
                "algorithm {:?} not allowed",
                header.alg
            )));
        }
        let kid = header
            .kid
            .ok_or_else(|| AuthError::Invalid("token has no kid".to_owned()))?;
        let key = self.key_for(&kid).await?;
        let data = jsonwebtoken::decode::<Claims>(token, &key, &self.validation)
            .map_err(|e| AuthError::Invalid(e.to_string()))?;
        AuthUser::from_claims(data.claims)
    }
}

impl TokenVerifier for JwksVerifier {
    fn verify<'a>(
        &'a self,
        token: &'a str,
    ) -> futures::future::BoxFuture<'a, Result<AuthUser, AuthError>> {
        Box::pin(self.verify_token(token))
    }
}
