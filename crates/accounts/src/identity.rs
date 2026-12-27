//! The identity provider as the admin module needs it: the [`IdentityAdmin`] port and its
//! Keycloak implementation (Admin REST API, checked against Keycloak 26.8).

use std::time::{Duration, Instant};

use platform::config::{ConfigError, required, secret, var};

use crate::domain::Locale;
use secrecy::{ExposeSecret as _, SecretString};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

platform::string_enum! {
    /// Realm roles an admin can give. `student` is not here: every account has it.
    pub enum Role {
        /// Creates and teaches classes.
        Teacher = "teacher",
        /// Edits courses, articles and exams.
        ContentEditor = "content-editor",
        /// Operates lab clusters and templates.
        LabOperator = "lab-operator",
        /// Reads users for support.
        Support = "support",
        /// Hides any forum thread, reply or comment (D-117).
        Moderator = "moderator",
        /// Full access to the admin app.
        KubesecAdmin = "kubesec-admin",
    }
}

impl Role {
    /// Names of the roles `has` picks, in the order of [`Role::ALL`], each once: how profiles
    /// store them.
    pub(crate) fn names(has: impl Fn(Role) -> bool) -> Vec<String> {
        Self::ALL
            .iter()
            .copied()
            .filter(|role| has(*role))
            .map(|role| role.as_str().to_owned())
            .collect()
    }
}

/// What a person is asked to do through an e-mailed link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkPurpose {
    /// First sign-in of an invited account: confirm the address and choose a password.
    Invite,
    /// Choose a new password.
    ResetPassword,
    /// Confirm the address of an account that registered itself.
    VerifyEmail,
}

/// An account to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewIdentity {
    /// E-mail (also the user name).
    pub email: String,
    /// First name.
    pub first_name: String,
    /// Last name.
    pub last_name: String,
    /// The language of the identity provider's pages and e-mails for this person (its user
    /// attribute `locale`).
    pub locale: Locale,
}

/// An account in the identity provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// Id (the `sub` of the person's tokens).
    pub id: Uuid,
    /// Whether the address is confirmed.
    pub email_verified: bool,
    /// Whether the account may sign in.
    pub enabled: bool,
    /// Whether a one-time-code app is set up.
    pub two_factor: bool,
    /// Roles out of [`Role`].
    pub roles: Vec<Role>,
    /// Open sessions.
    pub sessions: Vec<IdentitySession>,
    /// When the account was made.
    pub created_at: Option<OffsetDateTime>,
}

/// A sign-in session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentitySession {
    /// Address the person signed in from.
    pub ip_address: Option<String>,
    /// Start.
    pub started_at: OffsetDateTime,
    /// Last use.
    pub last_access_at: OffsetDateTime,
    /// Client ids used in this session.
    pub clients: Vec<String>,
}

/// Why an identity call failed.
#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    /// There is no such account.
    #[error("no such account in the identity provider")]
    NotFound,
    /// The e-mail belongs to an account already.
    #[error("the e-mail is already registered")]
    EmailTaken,
    /// The provider refused the data.
    #[error("the identity provider refused the request: {0}")]
    Rejected(String),
    /// The provider is unreachable or misconfigured.
    #[error("the identity provider is unavailable")]
    Unavailable(#[source] anyhow::Error),
}

/// Account administration in the identity provider.
#[async_trait::async_trait]
pub trait IdentityAdmin: Send + Sync + 'static {
    /// Creates an enabled account without a password and returns its id.
    async fn create(&self, new: &NewIdentity) -> Result<Uuid, IdentityError>;
    /// Id of the account with this e-mail.
    async fn find_by_email(&self, email: &str) -> Result<Option<Uuid>, IdentityError>;
    /// Whether the account has a password or any other way to sign in.
    async fn has_credentials(&self, id: Uuid) -> Result<bool, IdentityError>;
    /// The account with its roles and sessions.
    async fn identity(&self, id: Uuid) -> Result<Identity, IdentityError>;
    /// Gives exactly these [`Role`]s; other roles are left alone.
    async fn set_roles(&self, id: Uuid, roles: &[Role]) -> Result<(), IdentityError>;
    /// Ends every session. Access tokens already issued work until they expire.
    async fn end_sessions(&self, id: Uuid) -> Result<(), IdentityError>;
    /// E-mails a link for `purpose`.
    async fn send_link(&self, id: Uuid, purpose: LinkPurpose) -> Result<(), IdentityError>;
    /// Sets the user attribute `locale`: the language of the sign-in pages and of the e-mails
    /// the identity provider sends (D-202).
    async fn set_locale(&self, id: Uuid, locale: Locale) -> Result<(), IdentityError>;
}

/// Keycloak Admin API settings.
#[derive(Debug, Clone)]
pub struct KeycloakConfig {
    /// Base URL the API reaches Keycloak at (`KUBESEC_KEYCLOAK_URL`).
    pub url: String,
    /// Realm (`KUBESEC_KEYCLOAK_REALM`, default `kubesec`).
    pub realm: String,
    /// Confidential client with a service account (`KUBESEC_KEYCLOAK_CLIENT_ID`, default
    /// `kubesec-core-api`).
    pub client_id: String,
    /// Its secret (`KUBESEC_KEYCLOAK_CLIENT_SECRET`).
    pub client_secret: SecretString,
    /// Client the e-mailed links lead back to (`KUBESEC_KEYCLOAK_LINK_CLIENT_ID`, default
    /// `kubesec-web`).
    pub link_client_id: String,
}

impl KeycloakConfig {
    /// Reads `KUBESEC_KEYCLOAK_*`; `None` when the client secret is unset (user management in
    /// Keycloak is off).
    pub fn from_env() -> Result<Option<Self>, ConfigError> {
        if var("KUBESEC_KEYCLOAK_CLIENT_SECRET")?.is_none() {
            return Ok(None);
        }
        Ok(Some(Self {
            url: required("KUBESEC_KEYCLOAK_URL")?
                .trim_end_matches('/')
                .to_owned(),
            realm: var("KUBESEC_KEYCLOAK_REALM")?.unwrap_or_else(|| "kubesec".to_owned()),
            client_id: var("KUBESEC_KEYCLOAK_CLIENT_ID")?
                .unwrap_or_else(|| "kubesec-core-api".to_owned()),
            client_secret: secret("KUBESEC_KEYCLOAK_CLIENT_SECRET")?,
            link_client_id: var("KUBESEC_KEYCLOAK_LINK_CLIENT_ID")?
                .unwrap_or_else(|| "kubesec-web".to_owned()),
        }))
    }
}

/// How long an e-mailed link works: three days for an invitation, one hour for a reset, one day to
/// confirm an address.
fn link_lifespan(purpose: LinkPurpose) -> u64 {
    match purpose {
        LinkPurpose::Invite => 3 * 24 * 3600,
        LinkPurpose::ResetPassword => 3600,
        LinkPurpose::VerifyEmail => 24 * 3600,
    }
}

/// Keycloak over its Admin REST API, as the service account of a confidential client. The client
/// needs the `kc-admin-api` client scope and the `realm-management` roles `manage-users` and
/// `view-users`.
#[derive(Debug)]
pub struct KeycloakAdmin {
    config: KeycloakConfig,
    http: reqwest::Client,
    token: tokio::sync::Mutex<Option<(SecretString, Instant)>>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserRepresentation {
    id: Uuid,
    #[serde(default)]
    email_verified: bool,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    totp: bool,
    /// Milliseconds since 1970.
    created_timestamp: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionRepresentation {
    ip_address: Option<String>,
    start: i64,
    last_access: i64,
    #[serde(default)]
    clients: std::collections::BTreeMap<String, String>,
}

fn unavailable(error: impl Into<anyhow::Error>) -> IdentityError {
    IdentityError::Unavailable(error.into())
}

/// A request that failed. Its address is left out: the search by e-mail has one in it, and errors
/// are logged.
fn unreachable(error: reqwest::Error) -> IdentityError {
    unavailable(error.without_url())
}

fn from_millis(ms: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH)
}

/// The managed role a role representation stands for.
fn role_of(representation: &Value) -> Option<Role> {
    representation["name"].as_str()?.parse().ok()
}

impl KeycloakAdmin {
    /// A client for the configured realm. Nothing is contacted until the first call.
    pub fn new(config: KeycloakConfig) -> anyhow::Result<Self> {
        Ok(Self {
            config,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            token: tokio::sync::Mutex::new(None),
        })
    }

    /// A service-account token, reused until shortly before it expires.
    async fn token(&self) -> Result<SecretString, IdentityError> {
        let mut cached = self.token.lock().await;
        if let Some((token, until)) = cached.as_ref()
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let url = format!(
            "{}/realms/{}/protocol/openid-connect/token",
            self.config.url, self.config.realm
        );
        let form = [
            ("grant_type", "client_credentials"),
            ("client_id", self.config.client_id.as_str()),
            ("client_secret", self.config.client_secret.expose_secret()),
        ];
        let response: TokenResponse = self
            .http
            .post(url)
            .form(&form)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(unreachable)?
            .json()
            .await
            .map_err(unreachable)?;
        let lifetime = Duration::from_secs(response.expires_in.saturating_sub(30));
        let token = SecretString::from(response.access_token);
        *cached = Some((token.clone(), Instant::now() + lifetime));
        Ok(token)
    }

    /// Sends an Admin API request for `path` under `/admin/realms/{realm}`.
    async fn send(
        &self,
        method: reqwest::Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
    ) -> Result<reqwest::Response, IdentityError> {
        let url = format!(
            "{}/admin/realms/{}{path}",
            self.config.url, self.config.realm
        );
        let mut request = self
            .http
            .request(method, url)
            .query(query)
            .bearer_auth(self.token().await?.expose_secret());
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await.map_err(unreachable)?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        match status.as_u16() {
            404 => Err(IdentityError::NotFound),
            409 => Err(IdentityError::EmailTaken),
            400 => {
                let body: Value = response.json().await.unwrap_or_default();
                let reason = body["errorMessage"]
                    .as_str()
                    .or_else(|| body["error"].as_str())
                    .unwrap_or("bad request");
                Err(IdentityError::Rejected(reason.to_owned()))
            }
            _ => {
                if status == reqwest::StatusCode::UNAUTHORIZED {
                    *self.token.lock().await = None;
                }
                Err(unavailable(anyhow::anyhow!(
                    "Keycloak answered {status} to {path}"
                )))
            }
        }
    }

    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, IdentityError> {
        self.send(reqwest::Method::GET, path, query, None)
            .await?
            .json()
            .await
            .map_err(unreachable)
    }
}

#[async_trait::async_trait]
impl IdentityAdmin for KeycloakAdmin {
    async fn create(&self, new: &NewIdentity) -> Result<Uuid, IdentityError> {
        let body = json!({
            "username": new.email,
            "email": new.email,
            "firstName": new.first_name,
            "lastName": new.last_name,
            "enabled": true,
            "attributes": { "locale": [new.locale.as_str()] },
        });
        let response = self
            .send(reqwest::Method::POST, "/users", &[], Some(&body))
            .await?;
        // The new id is only in the Location header.
        response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit('/').next())
            .and_then(|id| Uuid::parse_str(id).ok())
            .ok_or_else(|| unavailable(anyhow::anyhow!("Keycloak returned no id for the new user")))
    }

    async fn find_by_email(&self, email: &str) -> Result<Option<Uuid>, IdentityError> {
        let users: Vec<UserRepresentation> = self
            .get("/users", &[("email", email), ("exact", "true")])
            .await?;
        Ok(users.first().map(|u| u.id))
    }

    async fn has_credentials(&self, id: Uuid) -> Result<bool, IdentityError> {
        for list in ["credentials", "federated-identity"] {
            let found: Vec<Value> = self.get(&format!("/users/{id}/{list}"), &[]).await?;
            if !found.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn identity(&self, id: Uuid) -> Result<Identity, IdentityError> {
        let user: UserRepresentation = self.get(&format!("/users/{id}"), &[]).await?;
        let roles: Vec<Value> = self
            .get(&format!("/users/{id}/role-mappings/realm"), &[])
            .await?;
        let sessions: Vec<SessionRepresentation> =
            self.get(&format!("/users/{id}/sessions"), &[]).await?;
        Ok(Identity {
            id: user.id,
            email_verified: user.email_verified,
            enabled: user.enabled,
            two_factor: user.totp,
            roles: roles.iter().filter_map(role_of).collect(),
            sessions: sessions
                .into_iter()
                .map(|s| IdentitySession {
                    ip_address: s.ip_address,
                    started_at: from_millis(s.start),
                    last_access_at: from_millis(s.last_access),
                    clients: s.clients.into_values().collect(),
                })
                .collect(),
            created_at: user.created_timestamp.map(from_millis),
        })
    }

    async fn set_roles(&self, id: Uuid, roles: &[Role]) -> Result<(), IdentityError> {
        let path = format!("/users/{id}/role-mappings/realm");
        let mapped: Vec<Value> = self.get(&path, &[]).await?;
        let available: Vec<Value> = self.get(&format!("{path}/available"), &[]).await?;
        let wanted = |r: &Value| role_of(r).is_some_and(|role| roles.contains(&role));
        let add: Vec<&Value> = available.iter().filter(|r| wanted(r)).collect();
        let remove: Vec<&Value> = mapped
            .iter()
            .filter(|r| role_of(r).is_some() && !wanted(r))
            .collect();
        let known = |role: &Role| {
            mapped
                .iter()
                .chain(&available)
                .any(|r| role_of(r) == Some(*role))
        };
        if let Some(missing) = roles.iter().find(|r| !known(r)) {
            return Err(unavailable(anyhow::anyhow!(
                "the realm has no role {missing}"
            )));
        }
        // Take away first: if the second call fails, the person has too few roles, not too many.
        if !remove.is_empty() {
            self.send(reqwest::Method::DELETE, &path, &[], Some(&json!(remove)))
                .await?;
        }
        if !add.is_empty() {
            self.send(reqwest::Method::POST, &path, &[], Some(&json!(add)))
                .await?;
        }
        Ok(())
    }

    async fn end_sessions(&self, id: Uuid) -> Result<(), IdentityError> {
        self.send(
            reqwest::Method::POST,
            &format!("/users/{id}/logout"),
            &[],
            None,
        )
        .await
        .map(|_| ())
    }

    async fn send_link(&self, id: Uuid, purpose: LinkPurpose) -> Result<(), IdentityError> {
        let lifespan = link_lifespan(purpose).to_string();
        let query = [
            ("client_id", self.config.link_client_id.as_str()),
            ("lifespan", lifespan.as_str()),
        ];
        // The confirmation has an endpoint of its own: its message has its own subject
        // ("confirm your e-mail") and template. The other links share the "actions" message.
        let (path, actions) = match purpose {
            LinkPurpose::VerifyEmail => (format!("/users/{id}/send-verify-email"), None),
            LinkPurpose::Invite => (
                format!("/users/{id}/execute-actions-email"),
                Some(json!(["VERIFY_EMAIL", "UPDATE_PASSWORD"])),
            ),
            LinkPurpose::ResetPassword => (
                format!("/users/{id}/execute-actions-email"),
                Some(json!(["UPDATE_PASSWORD"])),
            ),
        };
        self.send(reqwest::Method::PUT, &path, &query, actions.as_ref())
            .await
            .map(|_| ())
    }

    async fn set_locale(&self, id: Uuid, locale: Locale) -> Result<(), IdentityError> {
        // `PUT /users/{id}` takes a whole representation: read it, change one attribute, and
        // send it back, so nothing else the account has is dropped. With internationalization
        // on, `locale` is an attribute of the realm's user profile in the admin API's context
        // (Keycloak's DeclarativeUserProfileProviderFactory, `createUserResourceValidation`).
        let path = format!("/users/{id}");
        let mut user: Value = self.get(&path, &[]).await?;
        let Some(fields) = user.as_object_mut() else {
            return Err(unavailable(anyhow::anyhow!(
                "{path}: not a user representation"
            )));
        };
        let attributes = fields.entry("attributes").or_insert_with(|| json!({}));
        if !attributes.is_object() {
            *attributes = json!({});
        }
        attributes["locale"] = json!([locale.as_str()]);
        self.send(reqwest::Method::PUT, &path, &[], Some(&user))
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use std::sync::{Arc, Mutex};

    use axum::body::Bytes;
    use axum::http::{HeaderMap, Method, StatusCode, Uri};
    use axum::response::{IntoResponse as _, Response};

    use super::*;

    const ID: &str = "0198b7a0-0000-7000-8000-000000000001";

    /// Least privilege (D-114): the realm file gives core-api's service account what
    /// `KeycloakAdmin` uses and nothing else, as roles and in the client's scope (with
    /// `fullScopeAllowed` off, its tokens carry only what both allow).
    #[test]
    fn the_realm_file_gives_the_service_account_only_user_rights() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../infra/keycloak/realm-kubesec.json"
        );
        let realm: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let names = |roles: &Value| {
            let mut names: Vec<String> = serde_json::from_value(roles.clone()).unwrap();
            names.sort();
            names
        };
        let expected = ["manage-users", "view-users"];
        let account = realm["users"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["username"] == "service-account-kubesec-core-api")
            .unwrap();
        assert_eq!(names(&account["clientRoles"]["realm-management"]), expected);
        assert_eq!(account["clientRoles"].as_object().unwrap().len(), 1);
        let client = realm["clients"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["clientId"] == "kubesec-core-api")
            .unwrap();
        assert_eq!(client["fullScopeAllowed"], false);
        let scope = realm["clientScopeMappings"]["realm-management"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["client"] == "kubesec-core-api")
            .unwrap();
        assert_eq!(names(&scope["roles"]), expected);
    }

    /// Requests a fake Keycloak received: method, path with query, body.
    type Log = Arc<Mutex<Vec<(String, String, String)>>>;

    fn answer(method: &Method, uri: &Uri) -> Response {
        let role = |name: &str| json!({"id": format!("id-{name}"), "name": name});
        let path = uri.path().trim_start_matches("/admin/realms/kubesec");
        match (method.as_str(), path) {
            ("POST", "/realms/kubesec/protocol/openid-connect/token") => {
                axum::Json(json!({"access_token": "t0ken", "expires_in": 300})).into_response()
            }
            ("POST", "/users") => {
                let location = format!("http://keycloak/admin/realms/kubesec/users/{ID}");
                (StatusCode::CREATED, [("location", location)]).into_response()
            }
            ("GET", p) if p.ends_with("/role-mappings/realm") => {
                axum::Json(json!([role("default-roles-kubesec"), role("support")])).into_response()
            }
            ("GET", p) if p.ends_with("/available") => {
                axum::Json(json!([role("teacher"), role("offline_access")])).into_response()
            }
            ("GET", p) if p.ends_with("/sessions") => axum::Json(json!([{
                "id": "s1", "ipAddress": "192.0.2.1", "start": 1_765_843_200_000_i64,
                "lastAccess": 1_765_843_260_000_i64, "clients": {"c1": "kubesec-web"},
            }]))
            .into_response(),
            ("GET", p) if p.ends_with("/credentials") => {
                axum::Json(json!([{"id": "c1", "type": "password"}])).into_response()
            }
            ("GET", "/users/00000000-0000-0000-0000-000000000000") => {
                StatusCode::NOT_FOUND.into_response()
            }
            ("GET", p) if p.starts_with("/users/") => axum::Json(json!({
                "id": ID, "emailVerified": true, "enabled": true, "totp": true,
                "createdTimestamp": 1_765_843_200_000_i64,
                "username": "ali@example.test", "requiredActions": ["UPDATE_PASSWORD"],
                "attributes": { "department": ["sales"], "locale": ["uz"] },
            }))
            .into_response(),
            _ => StatusCode::NO_CONTENT.into_response(),
        }
    }

    async fn serve(
        answer: impl Fn(&Method, &Uri) -> Response + Clone + Send + Sync + 'static,
    ) -> (KeycloakAdmin, Log) {
        let log = Log::default();
        let seen = log.clone();
        let app = axum::Router::new().fallback(
            move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| async move {
                let body = String::from_utf8(body.to_vec()).unwrap();
                if uri.path().starts_with("/admin/") {
                    assert_eq!(headers["authorization"], "Bearer t0ken");
                }
                let entry = (method.to_string(), uri.to_string(), body);
                seen.lock().unwrap().push(entry);
                answer(&method, &uri)
            },
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let config = KeycloakConfig {
            url,
            realm: "kubesec".to_owned(),
            client_id: "kubesec-core-api".to_owned(),
            client_secret: SecretString::from("s3cret"),
            link_client_id: "kubesec-web".to_owned(),
        };
        (KeycloakAdmin::new(config).unwrap(), log)
    }

    fn new_identity() -> NewIdentity {
        NewIdentity {
            email: "ali@example.test".to_owned(),
            first_name: "Ali".to_owned(),
            last_name: "Valiyev".to_owned(),
            locale: Locale::Ru,
        }
    }

    #[tokio::test]
    async fn calls_the_admin_api_with_one_token() {
        let (keycloak, log) = serve(answer).await;
        let id: Uuid = ID.parse().unwrap();
        assert_eq!(keycloak.create(&new_identity()).await.unwrap(), id);
        let identity = keycloak.identity(id).await.unwrap();
        assert!(identity.email_verified && identity.enabled && identity.two_factor);
        assert_eq!(identity.roles, [Role::Support]);
        assert_eq!(identity.sessions[0].clients, ["kubesec-web"]);
        assert_eq!(
            identity.sessions[0].started_at.unix_timestamp(),
            1_765_843_200
        );
        assert_eq!(identity.created_at.unwrap().unix_timestamp(), 1_765_843_200);
        assert!(keycloak.has_credentials(id).await.unwrap());
        keycloak.send_link(id, LinkPurpose::Invite).await.unwrap();
        keycloak.end_sessions(id).await.unwrap();

        let log = log.lock().unwrap();
        let tokens = log.iter().filter(|(_, uri, _)| uri.ends_with("/token"));
        assert_eq!(tokens.count(), 1, "the token is reused");
        assert!(log[0].2.contains("client_secret=s3cret"));
        // The invitation's language is the account's, so its e-mails come in it (D-202).
        let created: Value = serde_json::from_str(&log[1].2).unwrap();
        assert_eq!(created["attributes"]["locale"], json!(["ru"]));
        let (_, uri, body) = &log[log.len() - 2];
        assert!(uri.ends_with("/execute-actions-email?client_id=kubesec-web&lifespan=259200"));
        assert_eq!(body, r#"["VERIFY_EMAIL","UPDATE_PASSWORD"]"#);
    }

    #[tokio::test]
    async fn each_link_goes_to_its_endpoint() {
        let (keycloak, log) = serve(answer).await;
        let id: Uuid = ID.parse().unwrap();
        keycloak
            .send_link(id, LinkPurpose::VerifyEmail)
            .await
            .unwrap();
        keycloak
            .send_link(id, LinkPurpose::ResetPassword)
            .await
            .unwrap();
        let log = log.lock().unwrap();
        let [
            ..,
            (verify_method, verify, verify_body),
            (_, reset, reset_body),
        ] = log.as_slice()
        else {
            panic!("too few requests: {log:?}")
        };
        // The confirmation: its own message and subject, no body.
        assert_eq!(verify_method, "PUT");
        assert!(
            verify.ends_with(&format!(
                "/users/{ID}/send-verify-email?client_id=kubesec-web&lifespan=86400"
            )),
            "{verify}"
        );
        assert!(verify_body.is_empty(), "{verify_body}");
        assert!(reset.ends_with("/execute-actions-email?client_id=kubesec-web&lifespan=3600"));
        assert_eq!(reset_body, r#"["UPDATE_PASSWORD"]"#);
    }

    #[tokio::test]
    async fn the_language_changes_and_everything_else_stays() {
        let (keycloak, log) = serve(answer).await;
        let id: Uuid = ID.parse().unwrap();
        keycloak.set_locale(id, Locale::En).await.unwrap();
        let log = log.lock().unwrap();
        let [.., (get, read, _), (put, written, body)] = log.as_slice() else {
            panic!("too few requests: {log:?}")
        };
        assert_eq!((get.as_str(), put.as_str()), ("GET", "PUT"));
        assert!(read.ends_with(&format!("/users/{ID}")) && written == read);
        let user: Value = serde_json::from_str(body).unwrap();
        assert_eq!(user["attributes"]["locale"], json!(["en"]));
        assert_eq!(user["attributes"]["department"], json!(["sales"]));
        assert_eq!(user["requiredActions"], json!(["UPDATE_PASSWORD"]));
        assert_eq!(user["username"], "ali@example.test");
    }

    #[tokio::test]
    async fn changes_only_the_managed_roles() {
        let (keycloak, log) = serve(answer).await;
        let id: Uuid = ID.parse().unwrap();
        keycloak.set_roles(id, &[Role::Teacher]).await.unwrap();
        let names = |body: &str| -> Vec<String> {
            let roles: Vec<Value> = serde_json::from_str(body).unwrap();
            roles
                .iter()
                .map(|r| r["name"].as_str().unwrap().to_owned())
                .collect()
        };
        {
            let log = log.lock().unwrap();
            let [.., (delete, _, removed), (post, _, added)] = log.as_slice() else {
                panic!("too few requests: {log:?}")
            };
            assert_eq!((delete.as_str(), post.as_str()), ("DELETE", "POST"));
            // `default-roles-kubesec` and `offline_access` are not ours to touch.
            assert_eq!(names(removed), ["support"]);
            assert_eq!(names(added), ["teacher"]);
        }
        let before = log.lock().unwrap().len();
        let missing = keycloak.set_roles(id, &[Role::LabOperator]).await;
        assert!(matches!(missing, Err(IdentityError::Unavailable(_))));
        assert_eq!(
            log.lock().unwrap().len(),
            before + 2,
            "read, changed nothing"
        );
    }

    #[tokio::test]
    async fn failures_keep_their_meaning() {
        let (keycloak, _) = serve(answer).await;
        assert!(matches!(
            keycloak.identity(Uuid::nil()).await,
            Err(IdentityError::NotFound)
        ));
        let failing = |status: StatusCode, body: Value| {
            move |method: &Method, uri: &Uri| {
                if uri.path().starts_with("/admin/") {
                    return (status, axum::Json(body.clone())).into_response();
                }
                answer(method, uri)
            }
        };
        let taken = json!({"errorMessage": "User exists with same email"});
        let (keycloak, _) = serve(failing(StatusCode::CONFLICT, taken)).await;
        assert!(matches!(
            keycloak.create(&new_identity()).await,
            Err(IdentityError::EmailTaken)
        ));
        let invalid = json!({"errorMessage": "error-invalid-email"});
        let (keycloak, _) = serve(failing(StatusCode::BAD_REQUEST, invalid)).await;
        match keycloak.create(&new_identity()).await {
            Err(IdentityError::Rejected(reason)) => assert_eq!(reason, "error-invalid-email"),
            other => panic!("{other:?}"),
        }
        // An error is logged: the address searched for is not in it.
        let mut config = keycloak.config.clone();
        config.url = "http://127.0.0.1:1".to_owned();
        let gone = KeycloakAdmin::new(config).unwrap();
        *gone.token.lock().await = Some((
            SecretString::from("t0ken"),
            Instant::now() + Duration::from_secs(60),
        ));
        match gone.find_by_email("ali@example.test").await {
            Err(IdentityError::Unavailable(cause)) => {
                let logged = format!("{cause:#} {cause:?}");
                assert!(!logged.contains("ali"), "{logged}");
            }
            other => panic!("{other:?}"),
        }
        // A refused token is fetched again for the next call.
        let (keycloak, log) = serve(failing(StatusCode::UNAUTHORIZED, Value::Null)).await;
        for _ in 0..2 {
            let refused = keycloak.find_by_email("ali@example.test").await;
            assert!(matches!(refused, Err(IdentityError::Unavailable(_))));
        }
        let log = log.lock().unwrap();
        let tokens = log.iter().filter(|(_, uri, _)| uri.ends_with("/token"));
        assert_eq!(tokens.count(), 2);
    }

    /// Against a Keycloak with the realm file imported (the compose one, or a bare container; no
    /// mail server needed): the user attribute `locale` the API writes survives the realm's
    /// declarative user profile, which does not list it (D-202).
    #[tokio::test]
    #[ignore = "needs a Keycloak with the realm and KUBESEC_KEYCLOAK_*: make up && make test-keycloak"]
    async fn real_keycloak_keeps_the_language() {
        let config = KeycloakConfig::from_env().unwrap().unwrap();
        let keycloak = KeycloakAdmin::new(config).unwrap();
        let new = NewIdentity {
            email: format!("locale-{}@example.test", Uuid::now_v7().simple()),
            locale: Locale::Ru,
            ..new_identity()
        };
        let id = keycloak.create(&new).await.unwrap();
        let checks = async {
            let locale = |user: Value| user["attributes"]["locale"].clone();
            let user: Value = keycloak.get(&format!("/users/{id}"), &[]).await.unwrap();
            assert_eq!(locale(user), json!(["ru"]));
            keycloak.set_locale(id, Locale::En).await.unwrap();
            let user: Value = keycloak.get(&format!("/users/{id}"), &[]).await.unwrap();
            assert_eq!(locale(user.clone()), json!(["en"]));
            // Nothing else was lost on the way (`set_locale` writes the whole user back).
            assert_eq!(user["email"], json!(new.email));
            assert_eq!(user["enabled"], json!(true));
        };
        let outcome = futures::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(checks)).await;
        let path = format!("/users/{id}");
        keycloak
            .send(reqwest::Method::DELETE, &path, &[], None)
            .await
            .unwrap();
        outcome.unwrap();
    }

    /// Against the compose Keycloak, with the service account from the realm file.
    #[tokio::test]
    #[ignore = "needs the compose Keycloak and .env: make up && make test-keycloak"]
    async fn real_keycloak_accepts_every_call() {
        let config = KeycloakConfig::from_env().unwrap().unwrap();
        let keycloak = KeycloakAdmin::new(config).unwrap();
        // Least privilege (D-114): the service account has no `view-realm`, so Keycloak refuses
        // to list the holders of a role (measured for D-113); every call below works without it.
        let listing = keycloak
            .send(reqwest::Method::GET, "/roles/teacher/users", &[], None)
            .await;
        assert!(
            matches!(&listing, Err(IdentityError::Unavailable(e)) if format!("{e:#}").contains("403")),
            "{listing:?}"
        );
        let new = NewIdentity {
            email: format!("admin-api-{}@example.test", Uuid::now_v7().simple()),
            ..new_identity()
        };
        let id = keycloak.create(&new).await.unwrap();
        let checks = async {
            assert_eq!(keycloak.find_by_email(&new.email).await.unwrap(), Some(id));
            let again = keycloak.create(&new).await;
            assert!(matches!(again, Err(IdentityError::EmailTaken)));
            for roles in [&[Role::Teacher, Role::Support][..], &[Role::ContentEditor]] {
                keycloak.set_roles(id, roles).await.unwrap();
                let mut found = keycloak.identity(id).await.unwrap().roles;
                found.sort_by_key(|r| r.as_str() != roles[0].as_str());
                assert_eq!(found, roles);
            }
            // What the closed beta asks (D-289, D-290): no password yet, and made just now.
            assert!(!keycloak.has_credentials(id).await.unwrap());
            let made = keycloak.identity(id).await.unwrap().created_at.unwrap();
            assert!((OffsetDateTime::now_utc() - made).abs() < time::Duration::minutes(5));
            keycloak.send_link(id, LinkPurpose::Invite).await.unwrap();
            keycloak.end_sessions(id).await.unwrap();
            keycloak.set_locale(id, Locale::En).await.unwrap();
            let user: Value = keycloak.get(&format!("/users/{id}"), &[]).await.unwrap();
            assert_eq!(user["attributes"]["locale"], json!(["en"]));
            let unknown = keycloak.identity(Uuid::now_v7()).await;
            assert!(matches!(unknown, Err(IdentityError::NotFound)));
        };
        let outcome = futures::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(checks)).await;
        let path = format!("/users/{id}");
        keycloak
            .send(reqwest::Method::DELETE, &path, &[], None)
            .await
            .unwrap();
        outcome.unwrap();
    }
}
