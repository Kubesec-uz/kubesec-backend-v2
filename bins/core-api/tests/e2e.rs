//! The fully wired application: every module's routes, the auth gate and common layers, against
//! real PostgreSQL and Redis.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::http::{Method, StatusCode};
use catalog::testing::{NewCourse, insert_course};
use core_api::app::{Deps, migrators, router};
use platform::config::{Config, LogFormat};
use platform::testing::{TestClient, TestDb, TestIssuer, redis, test_db};
use secrecy::SecretString;
use serde_json::json;
use uuid::Uuid;

struct App {
    db: TestDb,
    issuer: TestIssuer,
    client: TestClient,
}

async fn app() -> App {
    let migrators: Vec<&sqlx::migrate::Migrator> =
        migrators().into_iter().map(|(_, m)| m).collect();
    let db = test_db(&migrators).await;
    let issuer = TestIssuer::default();
    let config = Config {
        http_addr: "127.0.0.1:0".parse().unwrap(),
        database_url: SecretString::from(db.url.clone()),
        database_max_connections: 4,
        redis_url: SecretString::from(platform::testing::redis_url().await),
        redis_prefix: format!("t{}", Uuid::now_v7().simple()),
        public_web_url: "http://localhost:3000".to_owned(),
        s3: None,
        cors_allowed_origins: vec!["http://localhost:3000".to_owned()],
        log_format: LogFormat::Json,
        otel_endpoint: None,
        service_name: "core-api-test".to_owned(),
    };
    let deps = Deps {
        pool: db.pool.clone(),
        redis: redis().await,
        auth: issuer.authenticator(),
        config,
    };
    let client = TestClient::new(router(&deps).unwrap());
    App { db, issuer, client }
}

#[tokio::test]
async fn probes_and_unknown_routes() {
    let app = app().await;
    let ready = app.client.get("/readyz", None).await;
    assert_eq!(ready.status, StatusCode::OK, "{}", ready.json);
    assert_eq!(
        app.client.get("/healthz", None).await.status,
        StatusCode::OK
    );
    let missing = app.client.get("/api/v1/nope", None).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.headers["content-type"], "application/problem+json");
    assert!(missing.headers.contains_key("x-request-id"));
}

#[tokio::test]
async fn learner_journey_across_modules() {
    let app = app().await;
    let course = insert_course(&app.db.pool, &NewCourse::sample("journey")).await;
    let user = Uuid::now_v7();
    let token = app.issuer.token(user, &["student"]);

    let catalog = app.client.get("/api/v1/courses", None).await;
    assert_eq!(catalog.json["items"][0]["slug"], "journey");
    let me = app.client.get("/api/v1/me", Some(&token)).await;
    assert_eq!(
        me.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&me.body)
    );

    let enrolled = app
        .client
        .json(
            Method::POST,
            "/api/v1/enrollments",
            Some(&token),
            Some(json!({"courseSlug": "journey"})),
        )
        .await;
    assert_eq!(enrolled.status, StatusCode::CREATED);
    for lesson in &course.lesson_ids {
        let res = app
            .client
            .json(
                Method::PUT,
                &format!("/api/v1/lessons/{lesson}/progress"),
                Some(&token),
                Some(json!({"status": "completed"})),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK);
    }
    let dashboard = app.client.get("/api/v1/me/learning", Some(&token)).await;
    assert_eq!(dashboard.json["done"][0]["slug"], "journey");

    // Paid courses need a plan (no billing yet: everyone is on free).
    insert_course(
        &app.db.pool,
        &NewCourse::sample("paid").plan(platform::vocab::Plan::Pro),
    )
    .await;
    let paid = app
        .client
        .json(
            Method::POST,
            "/api/v1/enrollments",
            Some(&token),
            Some(json!({"courseSlug": "paid"})),
        )
        .await;
    assert_eq!(paid.status, StatusCode::PAYMENT_REQUIRED);
}

#[tokio::test]
async fn blocked_account_is_rejected_by_every_module() {
    let app = app().await;
    insert_course(&app.db.pool, &NewCourse::sample("c")).await;
    let user = Uuid::now_v7();
    let token = app.issuer.token(user, &["student"]);
    assert_eq!(
        app.client.get("/api/v1/me", Some(&token)).await.status,
        StatusCode::OK
    );
    sqlx::query("UPDATE accounts.profiles SET blocked_at = now() WHERE id = $1")
        .bind(user)
        .execute(&app.db.pool)
        .await
        .unwrap();
    for uri in ["/api/v1/me", "/api/v1/me/learning", "/api/v1/me/activity"] {
        let res = app.client.get(uri, Some(&token)).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{uri}");
        assert_eq!(res.json["code"], "account-blocked", "{uri}");
    }
    // Public endpoints stay public for anonymous callers.
    assert_eq!(
        app.client.get("/api/v1/courses", None).await.status,
        StatusCode::OK
    );
}

/// Every path and method in the OpenAPI document is served (no fallback 404, no 405).
#[tokio::test]
async fn every_documented_operation_is_routed() {
    let app = app().await;
    let doc = serde_json::to_value(core_api::openapi::document()).unwrap();
    let paths = doc["paths"].as_object().unwrap();
    assert!(!paths.is_empty());
    for (path, item) in paths {
        // Fill path parameters with a UUID (valid for both id and slug parameters).
        let mut uri = String::new();
        for segment in path.split('/') {
            if segment.starts_with('{') {
                uri.push_str(&Uuid::now_v7().to_string());
            } else {
                uri.push_str(segment);
            }
            uri.push('/');
        }
        uri.pop();
        for method in item.as_object().unwrap().keys() {
            let Ok(method) = method.to_uppercase().parse::<Method>() else {
                continue;
            };
            let res = app.client.json(method.clone(), &uri, None, None).await;
            assert_ne!(res.status, StatusCode::METHOD_NOT_ALLOWED, "{method} {uri}");
            assert_ne!(res.json["detail"], "no such endpoint", "{method} {uri}");
        }
    }
}
