//! `/me`, `/me/settings`, the blocked-account gate and `AccountsQueries`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use accounts::app::{AccountsAdmin as _, AccountsQueries};
use accounts::domain::{AccountStatus, Locale};
use accounts::identity::{Identity, IdentityAdmin, IdentityError, LinkPurpose, NewIdentity, Role};
use accounts::{AccountGate, AccountsState, EmailVerification, PgAccounts, VerifyEmailConsumer};
use axum::http::{Method, StatusCode};
use platform::outbox::{Actor, EventEnvelope, EventHandler as _};
use platform::testing::{TestClient, TestDb, TestIssuer, test_db};
use serde_json::{Value, json};
use uuid::Uuid;

/// An identity provider in memory: who has confirmed, which links were sent.
#[derive(Debug, Default)]
struct FakeIdentity {
    confirmed: std::sync::Mutex<Vec<Uuid>>,
    links: std::sync::Mutex<Vec<(Uuid, LinkPurpose)>>,
    mail_down: std::sync::Mutex<bool>,
    locales: std::sync::Mutex<Vec<(Uuid, Locale)>>,
}

#[async_trait::async_trait]
impl IdentityAdmin for FakeIdentity {
    async fn create(&self, _: &NewIdentity) -> Result<Uuid, IdentityError> {
        unimplemented!("not used by these tests")
    }

    async fn find_by_email(&self, _: &str) -> Result<Option<Uuid>, IdentityError> {
        unimplemented!("not used by these tests")
    }

    async fn has_credentials(&self, _: Uuid) -> Result<bool, IdentityError> {
        unimplemented!("not used by these tests")
    }

    async fn identity(&self, id: Uuid) -> Result<Identity, IdentityError> {
        Ok(Identity {
            id,
            email_verified: self.confirmed.lock().unwrap().contains(&id),
            enabled: true,
            two_factor: false,
            roles: Vec::new(),
            sessions: Vec::new(),
            created_at: None,
        })
    }

    async fn set_roles(&self, _: Uuid, _: &[Role]) -> Result<(), IdentityError> {
        unimplemented!("not used by these tests")
    }

    async fn end_sessions(&self, _: Uuid) -> Result<(), IdentityError> {
        unimplemented!("not used by these tests")
    }

    async fn send_link(&self, id: Uuid, purpose: LinkPurpose) -> Result<(), IdentityError> {
        if *self.mail_down.lock().unwrap() {
            return Err(IdentityError::Unavailable(
                std::io::Error::other("smtp down").into(),
            ));
        }
        self.links.lock().unwrap().push((id, purpose));
        Ok(())
    }

    async fn set_locale(&self, id: Uuid, locale: Locale) -> Result<(), IdentityError> {
        if *self.mail_down.lock().unwrap() {
            return Err(IdentityError::Unavailable(
                std::io::Error::other("identity provider down").into(),
            ));
        }
        self.locales.lock().unwrap().push((id, locale));
        Ok(())
    }
}

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
    identity: Arc<FakeIdentity>,
    verification: EmailVerification,
}

impl Ctx {
    /// A token whose `email_verified` claim is `false`, as right after registration.
    fn unconfirmed_token(&self, user: Uuid) -> String {
        let mut claims = self.issuer.claims(user, &["student"]);
        claims["email_verified"] = json!(false);
        self.issuer.sign(&claims)
    }

    async fn resend(&self, token: &str) -> platform::testing::TestResponse {
        self.client
            .json(
                Method::POST,
                "/api/v1/me/email-verification",
                Some(token),
                None,
            )
            .await
    }

    fn links(&self) -> Vec<(Uuid, LinkPurpose)> {
        self.identity.links.lock().unwrap().clone()
    }
}

async fn setup() -> Ctx {
    let db = test_db(&[&accounts::MIGRATOR]).await;
    let issuer = TestIssuer::default();
    let store = PgAccounts::new(db.pool.clone());
    let auth = issuer
        .authenticator()
        .with_gate(Arc::new(AccountGate::new(store.clone(), None)));
    let identity = Arc::new(FakeIdentity::default());
    let verification = EmailVerification::new(
        store.clone(),
        Some(identity.clone() as Arc<dyn IdentityAdmin>),
    );
    let (router, _) = accounts::router()
        .with_state(AccountsState::new(store, verification.clone()))
        .split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(auth)));
    Ctx {
        db,
        issuer,
        client,
        identity,
        verification,
    }
}

async fn outbox(db: &TestDb) -> Vec<(String, Value)> {
    sqlx::query_as("SELECT type, payload FROM accounts.outbox ORDER BY id")
        .fetch_all(&db.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn first_call_creates_profile_and_emits_user_registered_once() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let token = ctx.issuer.token(user, &["student"]);

    let first = ctx.client.get("/api/v1/me", Some(&token)).await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(first.json["id"], user.to_string());
    assert_eq!(first.json["displayName"], "[ISM]");
    assert_eq!(
        first.json["email"],
        format!("{}@example.test", user.simple())
    );
    assert_eq!(first.json["roles"], json!(["student"]));
    assert_eq!(first.json["skills"], json!([]));
    assert_eq!(first.json["headline"], Value::Null);
    assert!(first.json["joinedAt"].as_str().unwrap().ends_with('Z'));

    let again = ctx.client.get("/api/v1/me", Some(&token)).await;
    assert_eq!(again.json["joinedAt"], first.json["joinedAt"]);

    let events = outbox(&ctx.db).await;
    assert_eq!(events.len(), 1, "user.registered is emitted once");
    assert_eq!(events[0].0, "user.registered");
    assert_eq!(events[0].1["data"], json!({"userId": user}));
    assert_eq!(events[0].1["actor"], json!({"kind": "user", "id": user}));
}

#[tokio::test]
async fn the_first_call_accepts_an_invitation_once() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let store = PgAccounts::new(ctx.db.pool.clone());
    let mut conn = ctx.db.pool.acquire().await.unwrap();
    store
        .add_invited(
            &mut conn,
            user,
            "invited@example.test",
            "Taklif Qilingan",
            &[],
            Locale::En,
        )
        .await
        .unwrap();
    let status = async || store.account(user).await.unwrap().unwrap().profile.status;
    assert_eq!(status().await, AccountStatus::Invited);
    assert!(outbox(&ctx.db).await.is_empty(), "not registered yet");

    let token = ctx.issuer.token(user, &["student"]);
    let calls = (0..4).map(|_| ctx.client.get("/api/v1/me", Some(&token)));
    for res in futures::future::join_all(calls).await {
        assert_eq!(res.status, StatusCode::OK);
        assert_eq!(res.json["displayName"], "Taklif Qilingan");
    }
    assert_eq!(status().await, AccountStatus::Active);
    assert_eq!(outbox(&ctx.db).await.len(), 1);
    // The invitation's language stays: the first call's own language does not replace it.
    let settings = ctx
        .client
        .in_language("ru")
        .get("/api/v1/me/settings", Some(&token))
        .await;
    assert_eq!(settings.json["locale"], "en");
}

#[tokio::test]
async fn a_new_profile_starts_in_the_first_requests_language() {
    let ctx = setup().await;
    for (header, want) in [
        (Some("ru-RU,ru;q=0.9,en;q=0.8"), "ru"),
        (Some("en-GB,en;q=0.9"), "en"),
        (Some("de-DE,fr;q=0.5"), "uz"),
        (None, "uz"),
    ] {
        let user = Uuid::now_v7();
        let token = ctx.issuer.token(user, &["student"]);
        let client = match header {
            Some(value) => ctx.client.in_language(value),
            None => ctx.client.clone(),
        };
        // Any authenticated call creates the profile (the gate), not only `/me`.
        let first = client.get("/api/v1/me/settings", Some(&token)).await;
        assert_eq!(first.json["locale"], want, "{header:?}");
        // A later request in another language changes nothing.
        let later = ctx
            .client
            .in_language("en")
            .get("/api/v1/me/settings", Some(&token))
            .await;
        assert_eq!(later.json["locale"], want, "{header:?}");
        let summary = PgAccounts::new(ctx.db.pool.clone())
            .profile(user)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(summary.locale.as_str(), want);
    }
}

#[tokio::test]
async fn a_language_chosen_on_the_sign_in_page_wins_over_the_request() {
    let ctx = setup().await;
    // The token's `locale` (the account's attribute) decides a new profile's language; a value
    // that is none of ours leaves it to the request (D-199).
    for (claim, request, want) in [
        ("en", "ru", "en"),
        ("ru-RU", "en-GB", "ru"),
        ("de", "en-GB", "en"),
    ] {
        let user = Uuid::now_v7();
        let mut claims = ctx.issuer.claims(user, &["student"]);
        claims["locale"] = json!(claim);
        let token = ctx.issuer.sign(&claims);
        let first = ctx
            .client
            .in_language(request)
            .get("/api/v1/me/settings", Some(&token))
            .await;
        assert_eq!(first.json["locale"], want, "{claim}");
    }
}

#[tokio::test]
async fn a_new_language_also_goes_to_the_identity_provider() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let token = ctx.issuer.token(user, &["student"]);
    let patch = async |body: Value| {
        ctx.client
            .json(
                Method::PATCH,
                "/api/v1/me/settings",
                Some(&token),
                Some(body),
            )
            .await
    };
    let changed = patch(json!({"locale": "ru"})).await;
    assert_eq!(changed.status, StatusCode::OK);
    assert_eq!(changed.json["locale"], "ru");
    // The same language again, or another setting, sends nothing.
    patch(json!({"locale": "ru"})).await;
    patch(json!({"profilePublic": true})).await;
    assert_eq!(*ctx.identity.locales.lock().unwrap(), [(user, Locale::Ru)]);

    // The identity provider down: the profile still changes (best effort, D-202).
    *ctx.identity.mail_down.lock().unwrap() = true;
    let changed = patch(json!({"locale": "en"})).await;
    assert_eq!(changed.status, StatusCode::OK);
    assert_eq!(changed.json["locale"], "en");
    let unknown = patch(json!({"locale": "uz-Cyrl"})).await;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn keeping_the_profiles_language_overrides_one_picked_on_the_sign_in_page() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let plain = ctx.issuer.token(user, &["student"]);
    ctx.client.get("/api/v1/me", Some(&plain)).await;
    // English picked on the sign-in page of an Uzbek account: the web app asks, and "keep" saves
    // Uzbek again. Keycloak gets Uzbek back, so the next sign-in says Uzbek (D-218).
    let mut claims = ctx.issuer.claims(user, &["student"]);
    claims["locale"] = json!("en");
    let picked = ctx.issuer.sign(&claims);
    let kept = ctx
        .client
        .json(
            Method::PATCH,
            "/api/v1/me/settings",
            Some(&picked),
            Some(json!({"locale": "uz"})),
        )
        .await;
    assert_eq!(kept.status, StatusCode::OK);
    assert_eq!(kept.json["locale"], "uz");
    assert_eq!(*ctx.identity.locales.lock().unwrap(), [(user, Locale::Uz)]);
    // A token that agrees, or none said: nothing to send.
    claims["locale"] = json!("uz");
    for token in [ctx.issuer.sign(&claims), plain] {
        ctx.client
            .json(
                Method::PATCH,
                "/api/v1/me/settings",
                Some(&token),
                Some(json!({"locale": "uz"})),
            )
            .await;
    }
    assert_eq!(ctx.identity.locales.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn email_follows_the_token() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    ctx.client
        .get("/api/v1/me", Some(&ctx.issuer.token(user, &[])))
        .await;
    let mut claims = ctx.issuer.claims(user, &[]);
    claims["email"] = json!("changed@example.test");
    let res = ctx
        .client
        .get("/api/v1/me", Some(&ctx.issuer.sign(&claims)))
        .await;
    assert_eq!(res.json["email"], "changed@example.test");
    // A token without e-mail keeps the stored one.
    claims.as_object_mut().unwrap().remove("email");
    let res = ctx
        .client
        .get("/api/v1/me", Some(&ctx.issuer.sign(&claims)))
        .await;
    assert_eq!(res.json["email"], "changed@example.test");
    assert_eq!(outbox(&ctx.db).await.len(), 1);
}

/// The roles stored for the teacher list (D-114) follow the newest token. An older token (another
/// tab, or one issued before an administrator's change) never takes them back.
#[tokio::test]
async fn roles_follow_the_newest_token() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let store = PgAccounts::new(ctx.db.pool.clone());
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let call = async |roles: &[&str], iat: Option<i64>| {
        let mut claims = ctx.issuer.claims(user, roles);
        match iat {
            Some(iat) => claims["iat"] = json!(iat),
            None => {
                claims.as_object_mut().unwrap().remove("iat");
            }
        }
        let token = ctx.issuer.sign(&claims);
        let res = ctx.client.get("/api/v1/me", Some(&token)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.json);
    };
    let stored = async || -> Vec<String> {
        sqlx::query_scalar("SELECT roles FROM accounts.profiles WHERE id = $1")
            .bind(user)
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap()
    };

    // Only roles an administrator can give, in one order; Keycloak's own are left out.
    let first = [
        "student",
        "support",
        "default-roles-kubesec",
        "teacher",
        "staff",
    ];
    call(&first, Some(now - 100)).await;
    assert_eq!(stored().await, ["teacher", "support"]);
    call(&["student"], Some(now - 200)).await;
    assert_eq!(stored().await, ["teacher", "support"], "an older token");
    call(&["student", "teacher"], Some(now - 50)).await;
    assert_eq!(stored().await, ["teacher"], "a newer token");
    call(&["student"], None).await;
    assert_eq!(stored().await, ["teacher"], "a token without iat");
    // An older token with a new e-mail: the profile takes the address, not the roles.
    let mut claims = ctx.issuer.claims(user, &["student"]);
    claims["iat"] = json!(now - 300);
    claims["email"] = json!("new@example.test");
    let res = ctx
        .client
        .get("/api/v1/me", Some(&ctx.issuer.sign(&claims)))
        .await;
    assert_eq!(res.json["email"], "new@example.test");
    assert_eq!(stored().await, ["teacher"]);

    // An administrator's change is as of now: tokens issued before it do not undo it.
    let mut conn = ctx.db.pool.acquire().await.unwrap();
    let editor = [Role::ContentEditor, Role::ContentEditor];
    assert!(store.set_roles(&mut conn, user, &editor).await.unwrap());
    assert_eq!(stored().await, ["content-editor"]);
    call(&["student", "teacher"], Some(now - 10)).await;
    assert_eq!(stored().await, ["content-editor"]);
    call(&["student", "lab-operator"], Some(now + 5)).await;
    assert_eq!(stored().await, ["lab-operator"], "the next token");
    let nobody = Uuid::now_v7();
    assert!(
        !store
            .set_roles(&mut conn, nobody, &[Role::Teacher])
            .await
            .unwrap()
    );

    // An invited account keeps the roles it was created with until its own token says otherwise.
    let invited = Uuid::now_v7();
    let teacher = [Role::Teacher];
    store
        .add_invited(
            &mut conn,
            invited,
            "t@example.test",
            "Taklif",
            &teacher,
            Locale::Uz,
        )
        .await
        .unwrap();
    let roles: Vec<String> =
        sqlx::query_scalar("SELECT roles FROM accounts.profiles WHERE id = $1")
            .bind(invited)
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(roles, ["teacher"]);
}

#[tokio::test]
async fn patch_me_sets_keeps_and_clears_fields() {
    let ctx = setup().await;
    let token = ctx.issuer.token(Uuid::now_v7(), &["student"]);
    let patch = |body: Value| {
        let client = ctx.client.clone();
        let token = token.clone();
        async move {
            client
                .json(Method::PATCH, "/api/v1/me", Some(&token), Some(body))
                .await
        }
    };

    let res = patch(json!({
        "displayName": "  [ISM] [FAMILIYA] ",
        "headline": "[LAVOZIM]",
        "city": "[SHAHAR]",
        "githubUsername": "octo-cat",
        "skills": ["Kubernetes", "kubernetes", " Go "]
    }))
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.json);
    assert_eq!(res.json["displayName"], "[ISM] [FAMILIYA]");
    assert_eq!(res.json["skills"], json!(["Kubernetes", "Go"]));

    // Absent fields stay; null and "" clear.
    let res = patch(json!({"headline": null, "city": ""})).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json["headline"], Value::Null);
    assert_eq!(res.json["city"], Value::Null);
    assert_eq!(res.json["githubUsername"], "octo-cat");
    assert_eq!(res.json["displayName"], "[ISM] [FAMILIYA]");
}

#[tokio::test]
async fn patch_me_validates_every_field() {
    let ctx = setup().await;
    let token = ctx.issuer.token(Uuid::now_v7(), &[]);
    let res = ctx
        .client
        .json(
            Method::PATCH,
            "/api/v1/me",
            Some(&token),
            Some(json!({
                "displayName": " ",
                "headline": "x".repeat(121),
                "city": "a\u{0007}b",
                "githubUsername": "-bad-",
                "skills": ["ok", "y".repeat(41)]
            })),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let mut fields: Vec<&str> = res.json["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["field"].as_str().unwrap())
        .collect();
    fields.sort_unstable();
    assert_eq!(
        fields,
        [
            "city",
            "displayName",
            "githubUsername",
            "headline",
            "skills[1]"
        ]
    );

    let unknown = ctx
        .client
        .json(
            Method::PATCH,
            "/api/v1/me",
            Some(&token),
            Some(json!({"email": "x@y"})),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
    let wrong_type = ctx
        .client
        .json(
            Method::PATCH,
            "/api/v1/me",
            Some(&token),
            Some(json!({"skills": "Go"})),
        )
        .await;
    assert_eq!(wrong_type.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn settings_default_and_update() {
    let ctx = setup().await;
    let token = ctx.issuer.token(Uuid::now_v7(), &[]);
    let res = ctx.client.get("/api/v1/me/settings", Some(&token)).await;
    assert_eq!(res.json, json!({"locale": "uz", "profilePublic": false}));

    let res = ctx
        .client
        .json(
            Method::PATCH,
            "/api/v1/me/settings",
            Some(&token),
            Some(json!({"profilePublic": true})),
        )
        .await;
    assert_eq!(res.json, json!({"locale": "uz", "profilePublic": true}));
    let res = ctx
        .client
        .json(
            Method::PATCH,
            "/api/v1/me/settings",
            Some(&token),
            Some(json!({"locale": "ru"})),
        )
        .await;
    assert_eq!(res.json, json!({"locale": "ru", "profilePublic": true}));
    let bad = ctx
        .client
        .json(
            Method::PATCH,
            "/api/v1/me/settings",
            Some(&token),
            Some(json!({"locale": "de"})),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn me_requires_a_valid_token() {
    let ctx = setup().await;
    assert_eq!(
        ctx.client.get("/api/v1/me", None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let other = TestIssuer::new("other-key");
    let res = ctx
        .client
        .get("/api/v1/me", Some(&other.token(Uuid::now_v7(), &[])))
        .await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        ctx.client
            .json(Method::PATCH, "/api/v1/me/settings", None, Some(json!({})))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn blocked_accounts_get_403_and_queries_report_it() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let token = ctx.issuer.token(user, &["student"]);
    assert_eq!(
        ctx.client.get("/api/v1/me", Some(&token)).await.status,
        StatusCode::OK
    );
    sqlx::query("UPDATE accounts.profiles SET blocked_at = now() WHERE id = $1")
        .bind(user)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    let res = ctx.client.get("/api/v1/me", Some(&token)).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    assert_eq!(res.json["code"], "account-blocked");

    let store = PgAccounts::new(ctx.db.pool.clone());
    let profile = store.profile(user).await.unwrap().unwrap();
    assert_eq!(profile.status, accounts::domain::AccountStatus::Blocked);
    assert_eq!(profile.display_name, "[ISM]");
    assert!(store.profile(Uuid::now_v7()).await.unwrap().is_none());
    assert_eq!(
        store.profiles(&[user, Uuid::now_v7()]).await.unwrap().len(),
        1
    );
}

#[tokio::test]
async fn me_tells_whether_the_token_has_a_confirmed_email() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let confirmed = ctx
        .client
        .get("/api/v1/me", Some(&ctx.issuer.token(user, &["student"])))
        .await;
    assert_eq!(confirmed.json["emailVerified"], true);
    let fresh = ctx
        .client
        .get("/api/v1/me", Some(&ctx.unconfirmed_token(user)))
        .await;
    assert_eq!(fresh.status, StatusCode::OK);
    assert_eq!(fresh.json["emailVerified"], false);
}

#[tokio::test]
async fn confirmation_email_is_resent_at_most_once_a_minute() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let token = ctx.unconfirmed_token(user);
    assert_eq!(
        ctx.client
            .json(Method::POST, "/api/v1/me/email-verification", None, None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );

    let first = ctx.resend(&token).await;
    assert_eq!(first.status, StatusCode::NO_CONTENT, "{}", first.json);
    assert_eq!(ctx.links(), vec![(user, LinkPurpose::VerifyEmail)]);

    let second = ctx.resend(&token).await;
    assert_eq!(second.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(second.json["code"], "rate-limited");
    assert_eq!(
        ctx.links().len(),
        1,
        "nothing is sent while the minute runs"
    );

    // A minute later the next one goes out.
    sqlx::query("UPDATE accounts.profiles SET verification_sent_at = now() - interval '61 seconds' WHERE id = $1")
        .bind(user)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(ctx.resend(&token).await.status, StatusCode::NO_CONTENT);
    assert_eq!(ctx.links().len(), 2);
}

#[tokio::test]
async fn confirmation_email_is_not_sent_to_a_confirmed_address() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    // The token is older than the confirmation: the identity provider knows better.
    ctx.identity.confirmed.lock().unwrap().push(user);
    let res = ctx.resend(&ctx.unconfirmed_token(user)).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert!(ctx.links().is_empty());
}

#[tokio::test]
async fn a_failed_send_does_not_start_the_minute() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let token = ctx.unconfirmed_token(user);
    *ctx.identity.mail_down.lock().unwrap() = true;
    let failed = ctx.resend(&token).await;
    assert_eq!(failed.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(failed.json["code"], "unavailable");

    *ctx.identity.mail_down.lock().unwrap() = false;
    assert_eq!(ctx.resend(&token).await.status, StatusCode::NO_CONTENT);
    assert_eq!(ctx.links().len(), 1);
}

#[tokio::test]
async fn without_an_identity_provider_nothing_is_sent() {
    let db = test_db(&[&accounts::MIGRATOR]).await;
    let issuer = TestIssuer::default();
    let store = PgAccounts::new(db.pool.clone());
    let (router, _) = accounts::router()
        .with_state(AccountsState::new(
            store.clone(),
            EmailVerification::new(store, None),
        ))
        .split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    let token = issuer.token(Uuid::now_v7(), &["student"]);
    let res = client
        .json(
            Method::POST,
            "/api/v1/me/email-verification",
            Some(&token),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
}

fn registered_event(user: Uuid) -> EventEnvelope {
    EventEnvelope {
        id: Uuid::now_v7(),
        kind: "user.registered".to_owned(),
        version: 1,
        occurred_at: time::OffsetDateTime::now_utc(),
        actor: Actor::User { id: user },
        data: json!({ "userId": user }),
    }
}

#[tokio::test]
async fn registration_gives_the_identity_provider_the_profiles_language_first() {
    let ctx = setup().await;
    let consumer = VerifyEmailConsumer::new(
        PgAccounts::new(ctx.db.pool.clone()),
        ctx.verification.clone(),
    );
    // Signed up from the Russian site: the identity provider has no language for the account
    // and would write in its default, Uzbek (D-199).
    let user = Uuid::now_v7();
    ctx.client
        .in_language("ru")
        .get("/api/v1/me", Some(&ctx.unconfirmed_token(user)))
        .await;
    consumer.handle(&registered_event(user)).await.unwrap();
    assert_eq!(
        *ctx.identity.locales.lock().unwrap(),
        vec![(user, Locale::Ru)]
    );
    assert_eq!(ctx.links(), vec![(user, LinkPurpose::VerifyEmail)]);
}

#[tokio::test]
async fn registration_sends_the_confirmation_email_once() {
    let ctx = setup().await;
    let consumer = VerifyEmailConsumer::new(
        PgAccounts::new(ctx.db.pool.clone()),
        ctx.verification.clone(),
    );
    assert_eq!(consumer.event_types(), ["user.registered"]);

    // A person who registered: the first API call created the profile and the event.
    let user = Uuid::now_v7();
    ctx.client
        .get("/api/v1/me", Some(&ctx.unconfirmed_token(user)))
        .await;
    let event = registered_event(user);

    // The mail server is down: the event fails and is delivered again later.
    *ctx.identity.mail_down.lock().unwrap() = true;
    assert!(consumer.handle(&event).await.is_err());
    *ctx.identity.mail_down.lock().unwrap() = false;

    consumer.handle(&event).await.unwrap();
    consumer.handle(&event).await.unwrap();
    assert_eq!(
        ctx.links(),
        vec![(user, LinkPurpose::VerifyEmail)],
        "one message per event"
    );

    // An invited person confirmed through the invitation link before the first call: no message.
    let invited = Uuid::now_v7();
    ctx.identity.confirmed.lock().unwrap().push(invited);
    ctx.client
        .get("/api/v1/me", Some(&ctx.issuer.token(invited, &["student"])))
        .await;
    consumer.handle(&registered_event(invited)).await.unwrap();
    assert_eq!(ctx.links().len(), 1);
}
