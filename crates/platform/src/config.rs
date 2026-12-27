//! Configuration from the environment.
//!
//! Every value can come from `NAME` or from a file named by `NAME_FILE` (Vault Agent renders secrets
//! into files). The file wins when both are set, so a rendered secret replaces a default.

use std::net::SocketAddr;
use std::time::Duration;

use secrecy::SecretString;

/// A configuration error: a required variable is missing or a value does not parse.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// A required variable has no value.
    #[error("missing required setting {0} (or {0}_FILE)")]
    Missing(String),
    /// A value is present but invalid.
    #[error("invalid value for {name}: {reason}")]
    Invalid {
        /// Variable name.
        name: String,
        /// Why the value is invalid.
        reason: String,
    },
    /// A `_FILE` variable points to a file that cannot be read.
    #[error("cannot read {name}_FILE ({path}): {source}")]
    File {
        /// Variable name.
        name: String,
        /// Path from the `_FILE` variable.
        path: String,
        /// IO error.
        source: std::io::Error,
    },
}

/// Reads `name` from `NAME_FILE` (trimmed file content) or `NAME`. Empty values count as unset.
pub fn var(name: &str) -> Result<Option<String>, ConfigError> {
    let file_var = format!("{name}_FILE");
    if let Ok(path) = std::env::var(&file_var)
        && !path.trim().is_empty()
    {
        let content = std::fs::read_to_string(path.trim()).map_err(|source| ConfigError::File {
            name: name.to_owned(),
            path: path.clone(),
            source,
        })?;
        let value = content.trim().to_owned();
        return Ok((!value.is_empty()).then_some(value));
    }
    Ok(std::env::var(name).ok().filter(|v| !v.trim().is_empty()))
}

/// Like [`var`], but the value is required.
pub fn required(name: &str) -> Result<String, ConfigError> {
    var(name)?.ok_or_else(|| ConfigError::Missing(name.to_owned()))
}

/// A required secret, kept out of `Debug` output.
pub fn secret(name: &str) -> Result<SecretString, ConfigError> {
    required(name).map(SecretString::from)
}

/// An optional secret.
pub fn optional_secret(name: &str) -> Result<Option<SecretString>, ConfigError> {
    Ok(var(name)?.map(SecretString::from))
}

/// Parses an optional value with `FromStr`, falling back to `default`.
pub fn parse_or<T>(name: &str, default: T) -> Result<T, ConfigError>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    match var(name)? {
        None => Ok(default),
        Some(raw) => raw.parse().map_err(|e: T::Err| ConfigError::Invalid {
            name: name.to_owned(),
            reason: e.to_string(),
        }),
    }
}

/// Reads a comma-separated list (empty when unset).
pub fn list(name: &str) -> Result<Vec<String>, ConfigError> {
    Ok(var(name)?
        .map(|raw| {
            raw.split(',')
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default())
}

/// Whether this is a production server: `KUBESEC_ENV=production` (kubesec-deploy's
/// `production/compose.yaml`). Anything else, or nothing, is development.
pub fn production() -> Result<bool, ConfigError> {
    Ok(var("KUBESEC_ENV")?.is_some_and(|name| name.trim().eq_ignore_ascii_case("production")))
}

/// Log output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    /// One JSON object per line (default; for Loki).
    Json,
    /// Human-readable, for local development.
    Pretty,
}

impl std::str::FromStr for LogFormat {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "json" => Ok(Self::Json),
            "pretty" => Ok(Self::Pretty),
            other => Err(format!("expected json or pretty, got {other}")),
        }
    }
}

/// Access token validation settings (Keycloak).
#[derive(Debug, Clone)]
pub struct AuthConfig {
    /// Expected `iss`, e.g. `http://127.0.0.1:8081/realms/kubesec`.
    pub issuer: String,
    /// Expected `aud` entry (the realm's audience mapper adds it).
    pub audience: String,
    /// JWKS URL; defaults to the issuer's `protocol/openid-connect/certs`.
    pub jwks_url: String,
    /// Realm role required for `/api/v1/admin/*`.
    pub admin_role: String,
    /// How long fetched keys are trusted before a background refresh.
    pub jwks_ttl: Duration,
    /// Minimum time between refreshes forced by an unknown `kid`.
    pub jwks_min_refresh: Duration,
    /// Allowed clock skew for `exp` and `nbf`.
    pub leeway_secs: u64,
}

impl AuthConfig {
    /// Reads `KUBESEC_AUTH_*`.
    pub fn from_env() -> Result<Self, ConfigError> {
        let issuer = required("KUBESEC_AUTH_ISSUER")?
            .trim_end_matches('/')
            .to_owned();
        let jwks_url = var("KUBESEC_AUTH_JWKS_URL")?
            .unwrap_or_else(|| format!("{issuer}/protocol/openid-connect/certs"));
        Ok(Self {
            audience: var("KUBESEC_AUTH_AUDIENCE")?.unwrap_or_else(|| "kubesec-api".to_owned()),
            admin_role: var("KUBESEC_AUTH_ADMIN_ROLE")?
                .unwrap_or_else(|| "kubesec-admin".to_owned()),
            jwks_ttl: Duration::from_secs(parse_or("KUBESEC_AUTH_JWKS_TTL_SECS", 600)?),
            jwks_min_refresh: Duration::from_secs(parse_or(
                "KUBESEC_AUTH_JWKS_MIN_REFRESH_SECS",
                30,
            )?),
            leeway_secs: parse_or("KUBESEC_AUTH_LEEWAY_SECS", 30)?,
            issuer,
            jwks_url,
        })
    }
}

/// S3-compatible object storage (certificate PDFs, images of editable pages).
#[derive(Debug, Clone)]
pub struct S3Config {
    /// Endpoint the services use (`KUBESEC_S3_ENDPOINT`).
    pub endpoint: String,
    /// Endpoint in download links given to browsers (`KUBESEC_S3_PUBLIC_ENDPOINT`, default:
    /// `endpoint`).
    pub public_endpoint: String,
    /// Bucket (`KUBESEC_S3_BUCKET`).
    pub bucket: String,
    /// Region (`KUBESEC_S3_REGION`, default `us-east-1`; MinIO ignores it).
    pub region: String,
    /// Access key id (`KUBESEC_S3_ACCESS_KEY`).
    pub access_key: String,
    /// Secret access key (`KUBESEC_S3_SECRET_KEY`).
    pub secret_key: SecretString,
}

impl S3Config {
    /// Reads the settings; `None` when `KUBESEC_S3_BUCKET` is unset (storage disabled).
    pub fn from_env() -> Result<Option<Self>, ConfigError> {
        let Some(bucket) = var("KUBESEC_S3_BUCKET")? else {
            return Ok(None);
        };
        let endpoint = required("KUBESEC_S3_ENDPOINT")?
            .trim_end_matches('/')
            .to_owned();
        Ok(Some(Self {
            public_endpoint: var("KUBESEC_S3_PUBLIC_ENDPOINT")?
                .map(|e| e.trim_end_matches('/').to_owned())
                .unwrap_or_else(|| endpoint.clone()),
            endpoint,
            bucket,
            region: var("KUBESEC_S3_REGION")?.unwrap_or_else(|| "us-east-1".to_owned()),
            access_key: required("KUBESEC_S3_ACCESS_KEY")?,
            secret_key: secret("KUBESEC_S3_SECRET_KEY")?,
        }))
    }
}

/// Listen address of the API (`KUBESEC_HTTP_ADDR`, default `0.0.0.0:8080`).
pub fn http_addr() -> Result<SocketAddr, ConfigError> {
    parse_or("KUBESEC_HTTP_ADDR", SocketAddr::from(([0, 0, 0, 0], 8080)))
}

/// Settings shared by `core-api` and `worker`.
#[derive(Debug, Clone)]
pub struct Config {
    /// Listen address for the HTTP server (`KUBESEC_HTTP_ADDR`).
    pub http_addr: SocketAddr,
    /// PostgreSQL URL (`KUBESEC_DATABASE_URL`).
    pub database_url: SecretString,
    /// Connection pool size.
    pub database_max_connections: u32,
    /// Redis URL (`KUBESEC_REDIS_URL`).
    pub redis_url: SecretString,
    /// Prefix of every Redis key (`KUBESEC_REDIS_PREFIX`, default `kubesec`).
    pub redis_prefix: String,
    /// Public web origin used in links (certificate verify URL, checkout return URL).
    pub public_web_url: String,
    /// Object storage; `None` disables certificate PDFs and image uploads.
    pub s3: Option<S3Config>,
    /// Origins allowed by CORS (empty: no CORS headers).
    pub cors_allowed_origins: Vec<String>,
    /// Log format.
    pub log_format: LogFormat,
    /// OTLP endpoint; tracing export is off when unset (`OTEL_EXPORTER_OTLP_ENDPOINT`).
    pub otel_endpoint: Option<String>,
    /// Service name reported to OpenTelemetry.
    pub service_name: String,
}

impl Config {
    /// Reads the shared settings. `service_name` names the binary.
    pub fn from_env(service_name: &str) -> Result<Self, ConfigError> {
        Ok(Self {
            http_addr: http_addr()?,
            database_url: secret("KUBESEC_DATABASE_URL")?,
            database_max_connections: parse_or("KUBESEC_DATABASE_MAX_CONNECTIONS", 10)?,
            redis_url: secret("KUBESEC_REDIS_URL")?,
            redis_prefix: var("KUBESEC_REDIS_PREFIX")?.unwrap_or_else(|| "kubesec".to_owned()),
            public_web_url: var("KUBESEC_PUBLIC_WEB_URL")?
                .unwrap_or_else(|| "http://localhost:3000".to_owned())
                .trim_end_matches('/')
                .to_owned(),
            s3: S3Config::from_env()?,
            cors_allowed_origins: list("KUBESEC_CORS_ALLOWED_ORIGINS")?,
            log_format: parse_or("KUBESEC_LOG_FORMAT", LogFormat::Json)?,
            otel_endpoint: var("OTEL_EXPORTER_OTLP_ENDPOINT")?,
            service_name: var("OTEL_SERVICE_NAME")?.unwrap_or_else(|| service_name.to_owned()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_format_parses() {
        assert_eq!("json".parse::<LogFormat>(), Ok(LogFormat::Json));
        assert_eq!("pretty".parse::<LogFormat>(), Ok(LogFormat::Pretty));
        assert!("xml".parse::<LogFormat>().is_err());
    }
}
