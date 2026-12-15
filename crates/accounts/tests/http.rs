//! `/me`, `/me/settings`, the blocked-account gate and `AccountsQueries`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use accounts::app::{AccountsAdmin as _, AccountsQueries};
use accounts::domain::AccountStatus;
use accounts::{AccountsState, BlockedAccountGate, PgAccounts};
use axum::http::{Method, StatusCode};
use platform::testing::{TestClient, TestDb, TestIssuer, test_db};
use serde_json::{Value, json};
use uuid::Uuid;

struct Ctx {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
}

async fn setup() -> Ctx {
    let db = test_db(&[&accounts::MIGRATOR]).await;
    let issuer = TestIssuer::default();
    let store = PgAccounts::new(db.pool.clone());
    let auth = issuer
        .authenticator()
        .with_gate(Arc::new(BlockedAccountGate(store.clone())));
    let (router, _) = accounts::router()
        .with_state(AccountsState::new(store))
        .split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(auth)));
    Ctx { db, issuer, client }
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
        .add_invited(&mut conn, user, "invited@example.test", "Taklif Qilingan")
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
    assert!(!store.is_blocked(Uuid::now_v7()).await.unwrap());
    assert_eq!(
        store.profiles(&[user, Uuid::now_v7()]).await.unwrap().len(),
        1
    );
}
