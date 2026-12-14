//! Decodes a real access token from the compose Keycloak and checks the claim paths the backend
//! relies on (PROMPT-BACKEND.md "Auth"). Ignored by default because it needs the running stack:
//!
//!     make up && make test-keycloak
//!
//! The test creates a temporary user (role `kubesec-admin`) through the admin REST API, signs in
//! through the real `kubesec-web` client with the authorization-code flow and PKCE — the same flow
//! the frontend uses — then validates the token with `JwksVerifier` against the realm JWKS and
//! deletes the user.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use platform::auth::JwksVerifier;
use platform::config::AuthConfig;
use rand::RngExt;
use sha2::Digest;

fn env(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

fn random(n: usize) -> String {
    let bytes: Vec<u8> = (0..n).map(|_| rand::rng().random()).collect();
    URL_SAFE_NO_PAD.encode(bytes)
}

struct Admin {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl Admin {
    async fn login(base: &str) -> Self {
        let http = reqwest::Client::new();
        let form = [
            ("grant_type", "password".to_owned()),
            ("client_id", "admin-cli".to_owned()),
            (
                "username",
                std::env::var("KC_BOOTSTRAP_ADMIN_USERNAME").expect("KC_BOOTSTRAP_ADMIN_USERNAME"),
            ),
            (
                "password",
                std::env::var("KC_BOOTSTRAP_ADMIN_PASSWORD").expect("KC_BOOTSTRAP_ADMIN_PASSWORD"),
            ),
        ];
        let token: serde_json::Value = http
            .post(format!(
                "{base}/realms/master/protocol/openid-connect/token"
            ))
            .form(&form)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        Self {
            http,
            base: base.to_owned(),
            token: token["access_token"].as_str().unwrap().to_owned(),
        }
    }

    async fn create_admin_user(&self, email: &str, password: &str) -> String {
        let url = format!("{}/admin/realms/kubesec/users", self.base);
        let response = self
            .http
            .post(&url)
            .bearer_auth(&self.token)
            .json(&serde_json::json!({
                "username": email, "email": email, "enabled": true, "emailVerified": true,
                "firstName": "Claims", "lastName": "Test",
                "credentials": [{ "type": "password", "value": password, "temporary": false }]
            }))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        let location = response.headers()["location"].to_str().unwrap().to_owned();
        let id = location.rsplit('/').next().unwrap().to_owned();
        let role: serde_json::Value = self
            .http
            .get(format!(
                "{}/admin/realms/kubesec/roles/kubesec-admin",
                self.base
            ))
            .bearer_auth(&self.token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        self.http
            .post(format!("{url}/{id}/role-mappings/realm"))
            .bearer_auth(&self.token)
            .json(&serde_json::json!([role]))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        id
    }

    async fn delete_user(&self, id: &str) {
        let _ = self
            .http
            .delete(format!("{}/admin/realms/kubesec/users/{id}", self.base))
            .bearer_auth(&self.token)
            .send()
            .await;
    }
}

/// Authorization code + PKCE through the login form, as a browser would.
async fn sign_in(base: &str, redirect_uri: &str, email: &str, password: &str) -> String {
    let browser = reqwest::Client::builder()
        .cookie_store(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let verifier = random(48);
    let challenge = URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()));
    let state = random(16);
    let auth = format!("{base}/realms/kubesec/protocol/openid-connect/auth");
    let page = browser
        .get(&auth)
        .query(&[
            ("client_id", "kubesec-web"),
            ("response_type", "code"),
            ("scope", "openid email profile"),
            ("redirect_uri", redirect_uri),
            ("state", &state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ])
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let action = page
        .split("id=\"kc-form-login\"")
        .nth(1)
        .and_then(|rest| rest.split("action=\"").nth(1))
        .and_then(|rest| rest.split('"').next())
        .expect("login form action")
        .replace("&amp;", "&");
    let response = browser
        .post(&action)
        .form(&[
            ("username", email),
            ("password", password),
            ("credentialId", ""),
        ])
        .send()
        .await
        .unwrap();
    let location = response
        .headers()
        .get("location")
        .unwrap_or_else(|| panic!("no redirect after login (status {})", response.status()))
        .to_str()
        .unwrap()
        .to_owned();
    assert!(
        location.starts_with(redirect_uri),
        "unexpected redirect {location}"
    );
    let url = reqwest::Url::parse(&location).unwrap();
    let code = url
        .query_pairs()
        .find(|(k, _)| k == "code")
        .map(|(_, v)| v.into_owned())
        .expect("authorization code");
    let token: serde_json::Value = browser
        .post(format!(
            "{base}/realms/kubesec/protocol/openid-connect/token"
        ))
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", "kubesec-web"),
            ("code", code.as_str()),
            ("redirect_uri", redirect_uri),
            ("code_verifier", verifier.as_str()),
        ])
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    token["access_token"].as_str().unwrap().to_owned()
}

#[tokio::test]
#[ignore = "needs the compose Keycloak: make up && make test-keycloak"]
async fn real_keycloak_token_has_realm_roles_and_api_audience() {
    let base = env("KUBESEC_TEST_KEYCLOAK_URL", "http://127.0.0.1:8081");
    let web = env("KUBESEC_WEB_URL", "http://localhost:3000");
    let redirect_uri = format!("{web}/api/auth/callback/keycloak");
    let admin = Admin::login(&base).await;
    let email = format!("claims-test-{}@example.test", random(6).to_lowercase());
    let password = random(24);
    let user_id = admin.create_admin_user(&email, &password).await;

    let expected_sub = user_id.clone();
    let result = async move {
        let token = sign_in(&base, &redirect_uri, &email, &password).await;

        // 1. The raw claim paths, decoded without trusting our own code.
        let payload = token.split('.').nth(1).unwrap();
        let claims: serde_json::Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap();
        let roles: Vec<&str> = claims["realm_access"]["roles"]
            .as_array()
            .expect("realm_access.roles is an array")
            .iter()
            .filter_map(|r| r.as_str())
            .collect();
        assert!(roles.contains(&"kubesec-admin"), "roles: {roles:?}");
        assert!(
            roles.contains(&"student"),
            "default role missing: {roles:?}"
        );
        let aud = &claims["aud"];
        let has_api_aud = aud == "kubesec-api"
            || aud
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v == "kubesec-api"));
        assert!(has_api_aud, "aud: {aud}");
        assert_eq!(claims["azp"], "kubesec-web");
        assert_eq!(claims["sub"], expected_sub.as_str());

        // 2. The same token through the production verifier and the realm JWKS.
        let mut config = AuthConfig {
            issuer: format!("{base}/realms/kubesec"),
            audience: "kubesec-api".to_owned(),
            jwks_url: format!("{base}/realms/kubesec/protocol/openid-connect/certs"),
            admin_role: "kubesec-admin".to_owned(),
            jwks_ttl: std::time::Duration::from_secs(60),
            jwks_min_refresh: std::time::Duration::from_secs(1),
            leeway_secs: 5,
        };
        let user = JwksVerifier::from_config(&config)
            .unwrap()
            .verify_token(&token)
            .await
            .unwrap();
        assert_eq!(user.id.to_string(), expected_sub);
        assert!(user.has_role("kubesec-admin"));

        // 3. A wrong audience is rejected.
        config.audience = "someone-else".to_owned();
        assert!(
            JwksVerifier::from_config(&config)
                .unwrap()
                .verify_token(&token)
                .await
                .is_err()
        );
    };
    let outcome = tokio::spawn(result).await;
    admin.delete_user(&user_id).await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic.into_panic());
    }
}
