//! Token validation and the auth extractors.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::StatusCode;
use axum::routing::get;
use jsonwebtoken::jwk::JwkSet;
use platform::auth::{
    AdminUser, AuthError, AuthUser, Authenticator, JwksSource, JwksVerifier, MaybeUser,
};
use platform::testing::{TestClient, TestIssuer};
use uuid::Uuid;

/// A JWKS source whose key set can be swapped (rotation) and that counts fetches.
#[derive(Clone)]
struct RotatingJwks {
    set: Arc<Mutex<Option<JwkSet>>>,
    fetches: Arc<AtomicUsize>,
}

impl RotatingJwks {
    fn new(set: JwkSet) -> Self {
        Self {
            set: Arc::new(Mutex::new(Some(set))),
            fetches: Arc::new(AtomicUsize::new(0)),
        }
    }
    fn replace(&self, set: Option<JwkSet>) {
        *self.set.lock().unwrap() = set;
    }
    fn fetches(&self) -> usize {
        self.fetches.load(Ordering::SeqCst)
    }
}

impl JwksSource for RotatingJwks {
    fn fetch(&self) -> futures::future::BoxFuture<'_, Result<JwkSet, AuthError>> {
        self.fetches.fetch_add(1, Ordering::SeqCst);
        let set = self.set.lock().unwrap().clone();
        Box::pin(async move { set.ok_or_else(|| AuthError::JwksUnavailable("down".into())) })
    }
}

fn verifier(issuer: &TestIssuer, source: RotatingJwks) -> JwksVerifier {
    JwksVerifier::new(&issuer.auth_config(), Box::new(source))
}

#[tokio::test]
async fn valid_token_yields_user_and_realm_roles() {
    let issuer = TestIssuer::default();
    let v = verifier(&issuer, RotatingJwks::new(issuer.jwks()));
    let user = Uuid::new_v4();
    let auth = v
        .verify_token(&issuer.token(user, &["student", "kubesec-admin"]))
        .await
        .unwrap();
    assert_eq!(auth.id, user);
    assert!(auth.has_role("kubesec-admin"));
    assert!(auth.has_role("student"));
    assert!(!auth.has_role("teacher"));
}

#[tokio::test]
async fn rejects_expired_wrong_issuer_wrong_audience_and_bad_sub() {
    let issuer = TestIssuer::default();
    let v = verifier(&issuer, RotatingJwks::new(issuer.jwks()));
    let user = Uuid::new_v4();

    let mut expired = issuer.claims(user, &[]);
    expired["exp"] = serde_json::json!(1_000);
    let mut wrong_iss = issuer.claims(user, &[]);
    wrong_iss["iss"] = serde_json::json!("http://evil.test/realms/kubesec");
    let mut wrong_aud = issuer.claims(user, &[]);
    wrong_aud["aud"] = serde_json::json!("account");
    let mut bad_sub = issuer.claims(user, &[]);
    bad_sub["sub"] = serde_json::json!("f:federated:123");
    let mut no_exp = issuer.claims(user, &[]);
    no_exp.as_object_mut().unwrap().remove("exp");

    for claims in [expired, wrong_iss, wrong_aud, bad_sub, no_exp] {
        let result = v.verify_token(&issuer.sign(&claims)).await;
        assert!(
            matches!(result, Err(AuthError::Invalid(_))),
            "accepted {claims}"
        );
    }
}

#[tokio::test]
async fn rejects_none_and_hmac_algorithms_and_foreign_keys() {
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;

    let issuer = TestIssuer::default();
    let v = verifier(&issuer, RotatingJwks::new(issuer.jwks()));
    let claims = issuer.claims(Uuid::new_v4(), &["kubesec-admin"]);
    let payload = B64.encode(serde_json::to_vec(&claims).unwrap());

    let none_header = B64.encode(br#"{"alg":"none","typ":"JWT","kid":"test-key-1"}"#);
    let none_token = format!("{none_header}.{payload}.");
    assert!(v.verify_token(&none_token).await.is_err());

    let hs = jsonwebtoken::encode(
        &jsonwebtoken::Header {
            kid: Some("test-key-1".into()),
            ..jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256)
        },
        &claims,
        &jsonwebtoken::EncodingKey::from_secret(b"guess").unwrap(),
    )
    .unwrap();
    assert!(matches!(
        v.verify_token(&hs).await,
        Err(AuthError::Invalid(_))
    ));

    // Signed by another key that claims the same kid.
    let impostor = TestIssuer::new("test-key-1");
    assert!(
        v.verify_token(&impostor.token(Uuid::new_v4(), &[]))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn unknown_kid_refreshes_jwks_and_accepts_rotated_key() {
    let old = TestIssuer::new("key-old");
    let source = RotatingJwks::new(old.jwks());
    let mut config = old.auth_config();
    config.jwks_min_refresh = std::time::Duration::ZERO;
    let v = JwksVerifier::new(&config, Box::new(source.clone()));
    let old_token = old.token(Uuid::new_v4(), &[]);
    v.verify_token(&old_token).await.unwrap();
    assert_eq!(source.fetches(), 1);

    // Keycloak rotates: the JWKS now has only the new key (same issuer and audience).
    let mut new = TestIssuer::new("key-new");
    new.issuer = old.issuer.clone();
    source.replace(Some(new.jwks()));
    v.verify_token(&new.token(Uuid::new_v4(), &[]))
        .await
        .unwrap();
    assert_eq!(source.fetches(), 2, "one refresh for the unknown kid");

    // Cached keys are served without fetching again.
    v.verify_token(&new.token(Uuid::new_v4(), &[]))
        .await
        .unwrap();
    assert_eq!(source.fetches(), 2);

    // The removed key is no longer trusted.
    assert!(matches!(
        v.verify_token(&old_token).await,
        Err(AuthError::UnknownKey(_))
    ));
}

#[tokio::test]
async fn forced_refreshes_are_rate_limited() {
    let issuer = TestIssuer::new("known");
    let source = RotatingJwks::new(issuer.jwks());
    let v = verifier(&issuer, source.clone());
    v.verify_token(&issuer.token(Uuid::new_v4(), &[]))
        .await
        .unwrap();
    let stranger = TestIssuer::new("random-kid");
    for _ in 0..20 {
        let result = v.verify_token(&stranger.token(Uuid::new_v4(), &[])).await;
        assert!(matches!(result, Err(AuthError::UnknownKey(_))));
    }
    // One initial fetch plus at most one forced refresh within min_refresh (30 s).
    assert!(source.fetches() <= 2, "fetches: {}", source.fetches());
}

#[tokio::test]
async fn jwks_outage_is_reported_as_unavailable() {
    let issuer = TestIssuer::default();
    let source = RotatingJwks::new(issuer.jwks());
    source.replace(None);
    let v = verifier(&issuer, source);
    let result = v.verify_token(&issuer.token(Uuid::new_v4(), &[])).await;
    assert!(matches!(result, Err(AuthError::JwksUnavailable(_))));
}

fn app(auth: Authenticator) -> TestClient {
    let router = Router::new()
        .route(
            "/me",
            get(|user: AuthUser| async move { user.id.to_string() }),
        )
        .route(
            "/maybe",
            get(|MaybeUser(user): MaybeUser| async move {
                user.map_or("anonymous".to_owned(), |u| u.id.to_string())
            }),
        )
        .route("/admin", get(|AdminUser(_): AdminUser| async { "ok" }))
        .layer(platform::auth::layer(auth));
    TestClient::new(router)
}

#[tokio::test]
async fn extractors_answer_401_403_with_problem_json() {
    let issuer = TestIssuer::default();
    let client = app(issuer.authenticator());
    let student = issuer.token(Uuid::new_v4(), &["student"]);
    let admin = issuer.token(Uuid::new_v4(), &["kubesec-admin"]);

    let r = client.get("/me", None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(r.json["code"], "unauthorized");
    assert_eq!(
        r.headers.get("content-type").unwrap(),
        "application/problem+json"
    );

    assert_eq!(
        client.get("/me", Some("garbage")).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client.get("/me", Some(&student)).await.status,
        StatusCode::OK
    );

    assert_eq!(client.get("/maybe", None).await.body, b"anonymous");
    assert_eq!(
        client.get("/maybe", Some("garbage")).await.status,
        StatusCode::UNAUTHORIZED
    );

    let r = client.get("/admin", Some(&student)).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["code"], "forbidden");
    assert_eq!(
        client.get("/admin", Some(&admin)).await.status,
        StatusCode::OK
    );
    assert_eq!(
        client.get("/admin", None).await.status,
        StatusCode::UNAUTHORIZED
    );
}

/// Rejects one user id, as the accounts module does for blocked accounts.
struct BlockOne(Uuid);

impl platform::auth::UserGate for BlockOne {
    fn admit<'a>(
        &'a self,
        user: &'a AuthUser,
        _locale: platform::i18n::Locale,
    ) -> futures::future::BoxFuture<'a, Result<(), platform::error::ApiError>> {
        let blocked = user.id == self.0;
        Box::pin(async move {
            if blocked {
                Err(platform::error::ApiError::AccountBlocked)
            } else {
                Ok(())
            }
        })
    }
}

#[tokio::test]
async fn gate_rejects_blocked_users_on_every_authenticated_extractor() {
    let issuer = TestIssuer::default();
    let blocked = Uuid::new_v4();
    let auth = issuer
        .authenticator()
        .with_gate(Arc::new(BlockOne(blocked)));
    let app = Router::new()
        .route(
            "/me",
            get(|user: AuthUser| async move { user.id.to_string() }),
        )
        .route(
            "/maybe",
            get(|MaybeUser(user): MaybeUser| async move { format!("{}", user.is_some()) }),
        )
        .route("/admin", get(|_: AdminUser| async { "ok" }))
        .layer(platform::auth::layer(auth));
    let client = TestClient::new(app);

    let blocked_token = issuer.token(blocked, &["student", "kubesec-admin"]);
    for uri in ["/me", "/maybe", "/admin"] {
        let res = client.get(uri, Some(&blocked_token)).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{uri}");
        assert_eq!(res.json["code"], "account-blocked", "{uri}");
    }
    let other = issuer.token(Uuid::new_v4(), &["student"]);
    assert_eq!(client.get("/me", Some(&other)).await.status, StatusCode::OK);
    assert_eq!(client.get("/maybe", None).await.body, b"false");
}
