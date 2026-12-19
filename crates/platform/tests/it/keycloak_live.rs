//! Decodes a real access token from the compose Keycloak and checks the claim paths the backend
//! relies on (PROMPT-BACKEND.md "Auth"). Ignored by default because it needs the running stack:
//!
//!     make up && make test-keycloak
//!
//! The test creates a temporary user (role `kubesec-admin`) through the admin REST API and signs in
//! through the real `kubesec-web` client with the authorization-code flow and PKCE, the same flow the
//! frontend uses. Staff must give a one-time code (D-62), so this is the staff sign-in: the first
//! time Keycloak asks to set up an authenticator, and the test enrols one with
//! `KUBESEC_DEV_TOTP_SECRET`; the second time it asks for a code, refuses a wrong one and accepts a
//! valid one. The token is validated with `JwksVerifier` against the realm JWKS, then the user is
//! deleted.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aws_lc_rs::hmac;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use platform::auth::JwksVerifier;
use platform::config::AuthConfig;
use rand::RngExt;
use sha2::Digest;

/// The realm's one-time-code policy (`otpPolicy*` in realm-kubesec.json): TOTP, SHA-1, 6 digits.
const TOTP_PERIOD: u64 = 30;

fn env(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

fn random(n: usize) -> String {
    let bytes: Vec<u8> = (0..n).map(|_| rand::rng().random()).collect();
    URL_SAFE_NO_PAD.encode(bytes)
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// The one-time code at `unix` time (RFC 6238 over RFC 4226). Keycloak keys the HMAC with the
/// bytes of the secret as stored, so does this (and `kubesec-deploy/scripts/totp.sh`).
fn totp(secret: &str, unix: u64) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret.as_bytes());
    let tag = hmac::sign(&key, &(unix / TOTP_PERIOD).to_be_bytes());
    let mac = tag.as_ref();
    let offset = usize::from(mac[mac.len() - 1] & 0x0f);
    let part = u32::from_be_bytes(mac[offset..offset + 4].try_into().unwrap()) & 0x7fff_ffff;
    format!("{:06}", part % 1_000_000)
}

#[test]
fn totp_matches_the_rfc_6238_vectors() {
    // RFC 6238 appendix B, SHA-1 key; the RFC prints 8 digits, Keycloak's policy keeps the last 6.
    let key = "12345678901234567890";
    assert_eq!(totp(key, 59), "287082");
    assert_eq!(totp(key, 1_111_111_109), "081804");
    assert_eq!(totp(key, 1_234_567_890), "005924");
    assert_eq!(totp(key, 20_000_000_000), "353130");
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

/// The `action` of the page's `<form id="…">`, wherever the attributes are in the tag.
fn form_action(page: &str, id: &str) -> Option<String> {
    let marker = format!("id=\"{id}\"");
    page.split("<form")
        .skip(1)
        .filter_map(|rest| rest.split('>').next())
        .find(|tag| tag.contains(&marker))
        .and_then(|tag| tag.split("action=\"").nth(1))
        .and_then(|rest| rest.split('"').next())
        .map(|action| action.replace("&amp;", "&"))
}

/// The start of a page, for a failure message.
fn head(page: &str) -> String {
    page.chars().take(2000).collect()
}

/// Where a step of the sign-in ended: a page of Keycloak's, or the redirect back to the app.
enum Step {
    Page(String),
    Back(reqwest::Url),
}

/// One browser through the authorization-code flow with PKCE, as the web app starts it.
struct Browser {
    client: reqwest::Client,
    base: String,
    redirect_uri: String,
    verifier: String,
}

impl Browser {
    fn new(base: &str, redirect_uri: &str) -> Self {
        Self {
            client: reqwest::Client::builder()
                .cookie_store(true)
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
            base: base.to_owned(),
            redirect_uri: redirect_uri.to_owned(),
            verifier: random(48),
        }
    }

    /// Follows Keycloak's own redirects until a page, or the redirect to the app.
    async fn follow(&self, mut response: reqwest::Response) -> Step {
        loop {
            let status = response.status();
            if !status.is_redirection() {
                // A refused code comes back as the form again, whatever the status.
                assert!(!status.is_server_error(), "{status} at {}", response.url());
                return Step::Page(response.text().await.unwrap());
            }
            let location = response.headers()["location"].to_str().unwrap().to_owned();
            if location.starts_with(&self.redirect_uri) {
                return Step::Back(reqwest::Url::parse(&location).unwrap());
            }
            assert!(
                location.starts_with(&self.base),
                "unexpected redirect {location}"
            );
            response = self.client.get(&location).send().await.unwrap();
        }
    }

    async fn page(&self, response: reqwest::Response, expected: &str) -> String {
        match self.follow(response).await {
            Step::Page(page) => page,
            Step::Back(url) => panic!("back to the app ({url}) where {expected} was expected"),
        }
    }

    /// Posts `fields` to the page's form `form_id`.
    async fn submit(&self, page: &str, form_id: &str, fields: &[(&str, &str)]) -> Step {
        let action = form_action(page, form_id)
            .unwrap_or_else(|| panic!("no form {form_id} on the page: {}", head(page)));
        let response = self.client.post(&action).form(fields).send().await.unwrap();
        self.follow(response).await
    }

    /// The login form, filled in: the next page is Keycloak's second step.
    async fn password(&self, email: &str, password: &str) -> String {
        let challenge = URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(self.verifier.as_bytes()));
        let state = random(16);
        let auth = format!("{}/realms/kubesec/protocol/openid-connect/auth", self.base);
        let response = self
            .client
            .get(&auth)
            .query(&[
                ("client_id", "kubesec-web"),
                ("response_type", "code"),
                ("scope", "openid email profile"),
                ("redirect_uri", self.redirect_uri.as_str()),
                ("state", &state),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
            ])
            .send()
            .await
            .unwrap();
        let login = self.page(response, "the login form").await;
        let fields = [
            ("username", email),
            ("password", password),
            ("credentialId", ""),
        ];
        match self.submit(&login, "kc-form-login", &fields).await {
            Step::Page(page) => page,
            Step::Back(url) => panic!("signed in without a one-time code: {url}"),
        }
    }

    /// The access token for the code the app got back.
    async fn token(&self, back: &reqwest::Url) -> String {
        let code = back
            .query_pairs()
            .find(|(k, _)| k == "code")
            .map(|(_, v)| v.into_owned())
            .unwrap_or_else(|| panic!("no authorization code in {back}"));
        let token: serde_json::Value = self
            .client
            .post(format!(
                "{}/realms/kubesec/protocol/openid-connect/token",
                self.base
            ))
            .form(&[
                ("grant_type", "authorization_code"),
                ("client_id", "kubesec-web"),
                ("code", code.as_str()),
                ("redirect_uri", self.redirect_uri.as_str()),
                ("code_verifier", self.verifier.as_str()),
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
}

/// First sign-in of a staff account: Keycloak asks to set up an authenticator before it lets the
/// person in. The test's authenticator uses `secret` (the form sends the key back with the code).
async fn sign_in_enrolling(browser: &Browser, email: &str, password: &str, secret: &str) -> String {
    let setup = browser.password(email, password).await;
    let code = totp(secret, unix_now());
    let fields = [
        ("totpSecret", secret),
        ("totp", code.as_str()),
        ("userLabel", "make test-keycloak"),
    ];
    match browser
        .submit(&setup, "kc-totp-settings-form", &fields)
        .await
    {
        Step::Back(url) => browser.token(&url).await,
        Step::Page(page) => panic!("the authenticator was not accepted: {}", head(&page)),
    }
}

/// Every later sign-in: password, then the one-time code. A wrong code keeps the person on the form.
async fn sign_in_with_code(browser: &Browser, email: &str, password: &str, secret: &str) -> String {
    let form = browser.password(email, password).await;
    // The code of the enrolment may not be used again: wait for the next period.
    let now = unix_now();
    let wait = TOTP_PERIOD - now % TOTP_PERIOD + 1;
    let valid = totp(secret, now + wait);
    let wrong = format!("{:06}", (valid.parse::<u32>().unwrap() + 1) % 1_000_000);
    let form = match browser
        .submit(&form, "kc-otp-login-form", &[("otp", wrong.as_str())])
        .await
    {
        Step::Page(page) => page,
        Step::Back(url) => panic!("a wrong one-time code was accepted: {url}"),
    };
    tokio::time::sleep(Duration::from_secs(wait)).await;
    match browser
        .submit(&form, "kc-otp-login-form", &[("otp", valid.as_str())])
        .await
    {
        Step::Back(url) => browser.token(&url).await,
        Step::Page(page) => panic!("a valid one-time code was refused: {}", head(&page)),
    }
}

fn claims(token: &str) -> serde_json::Value {
    let payload = token.split('.').nth(1).unwrap();
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap()
}

#[tokio::test]
#[ignore = "needs the compose Keycloak: make up && make test-keycloak"]
async fn real_keycloak_token_has_realm_roles_and_api_audience() {
    let base = env("KUBESEC_TEST_KEYCLOAK_URL", "http://127.0.0.1:8081");
    let web = env("KUBESEC_WEB_URL", "http://localhost:3000");
    let secret = std::env::var("KUBESEC_DEV_TOTP_SECRET")
        .expect("KUBESEC_DEV_TOTP_SECRET in .env (see .env.example)");
    let redirect_uri = format!("{web}/api/auth/callback/keycloak");
    let admin = Admin::login(&base).await;
    let email = format!("claims-test-{}@example.test", random(6).to_lowercase());
    let password = random(24);
    let user_id = admin.create_admin_user(&email, &password).await;

    let expected_sub = user_id.clone();
    let result = async move {
        let first = Browser::new(&base, &redirect_uri);
        let enrolled = sign_in_enrolling(&first, &email, &password, &secret).await;
        assert_eq!(claims(&enrolled)["sub"], expected_sub.as_str());
        let later = Browser::new(&base, &redirect_uri);
        let token = sign_in_with_code(&later, &email, &password, &secret).await;

        // 1. The raw claim paths, decoded without trusting our own code.
        let claims = claims(&token);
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
