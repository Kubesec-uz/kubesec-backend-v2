//! The fully wired application: every module's routes, the auth gate and common layers, against
//! real PostgreSQL and Redis.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use catalog::testing::{NewCourse, insert_course};
use core_api::app::{Deps, migrators, router};
use platform::config::{Config, LogFormat};
use platform::testing::{TestClient, TestDb, TestIssuer, redis, test_db};
use secrecy::SecretString;
use serde_json::json;
use uuid::Uuid;

pub(crate) struct App {
    pub(crate) db: TestDb,
    pub(crate) issuer: TestIssuer,
    pub(crate) client: TestClient,
    deps: Deps,
}

pub(crate) async fn app() -> App {
    app_with(billing::config::BillingConfig::default()).await
}

async fn app_with(billing: billing::config::BillingConfig) -> App {
    app_full(billing, None).await
}

async fn app_full(
    billing: billing::config::BillingConfig,
    keycloak: Option<accounts::identity::KeycloakConfig>,
) -> App {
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
        keycloak,
        billing,
        live: live::fake::FakeLiveProvider::all(),
        labs: labs::app::LabsConfig::default(),
        support_email: None,
        smtp_configured: false,
        invite_only_since: None,
        web_secret: None,
    };
    let client = TestClient::new(router(&deps).unwrap());
    App {
        db,
        issuer,
        client,
        deps,
    }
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
    // The reported lab and quiz do not count until the server confirms them.
    let dashboard = app.client.get("/api/v1/me/learning", Some(&token)).await;
    assert_eq!(dashboard.json["done"], json!([]));
    assert_eq!(dashboard.json["active"][0]["progress"], 50);
    let [_, _, lab, quiz_lesson] = course.lesson_ids[..] else {
        panic!()
    };
    let quiz = assessment::testing::insert_quiz(&app.db.pool, quiz_lesson, 1, 100).await;
    let (question, option) = quiz.right(0);
    let graded = app
        .client
        .json(
            Method::POST,
            &format!("/api/v1/lessons/{quiz_lesson}/quiz/attempts"),
            Some(&token),
            Some(json!({"answers": [{"questionId": question, "optionId": option}]})),
        )
        .await;
    assert_eq!(graded.json["passed"], true, "{}", graded.json);
    let admin = app.issuer.token(Uuid::now_v7(), &["kubesec-admin"]);
    let overridden = app
        .client
        .json(
            Method::POST,
            &format!("/api/v1/admin/users/{user}/lessons/{lab}/complete"),
            Some(&admin),
            Some(json!({"reason": "lab checked by hand"})),
        )
        .await;
    assert_eq!(overridden.status, StatusCode::NO_CONTENT);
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

/// Profiles of `user`, and `user.registered` events about them.
async fn registrations(pool: &sqlx::PgPool, user: Uuid) -> (i64, i64) {
    let profiles: i64 = sqlx::query_scalar("SELECT count(*) FROM accounts.profiles WHERE id = $1")
        .bind(user)
        .fetch_one(pool)
        .await
        .unwrap();
    let events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM accounts.outbox WHERE type = 'user.registered' AND aggregate = $1",
    )
    .bind(format!("user:{user}"))
    .fetch_one(pool)
    .await
    .unwrap();
    (profiles, events)
}

/// The identity server, as far as the "confirm your e-mail" message goes: nobody has confirmed,
/// and every link it is asked to send is written down.
#[derive(Default)]
struct Mailbox(std::sync::Mutex<Vec<(Uuid, accounts::identity::LinkPurpose)>>);

#[async_trait::async_trait]
impl accounts::identity::IdentityAdmin for Mailbox {
    async fn create(
        &self,
        _: &accounts::identity::NewIdentity,
    ) -> Result<Uuid, accounts::identity::IdentityError> {
        unimplemented!("not used here")
    }

    async fn find_by_email(
        &self,
        _: &str,
    ) -> Result<Option<Uuid>, accounts::identity::IdentityError> {
        unimplemented!("not used here")
    }

    async fn has_credentials(&self, _: Uuid) -> Result<bool, accounts::identity::IdentityError> {
        unimplemented!("not used here")
    }

    async fn identity(
        &self,
        id: Uuid,
    ) -> Result<accounts::identity::Identity, accounts::identity::IdentityError> {
        Ok(accounts::identity::Identity {
            id,
            email_verified: false,
            enabled: true,
            two_factor: false,
            roles: Vec::new(),
            sessions: Vec::new(),
            created_at: None,
        })
    }

    async fn set_roles(
        &self,
        _: Uuid,
        _: &[accounts::identity::Role],
    ) -> Result<(), accounts::identity::IdentityError> {
        unimplemented!("not used here")
    }

    async fn end_sessions(&self, _: Uuid) -> Result<(), accounts::identity::IdentityError> {
        unimplemented!("not used here")
    }

    async fn send_link(
        &self,
        id: Uuid,
        purpose: accounts::identity::LinkPurpose,
    ) -> Result<(), accounts::identity::IdentityError> {
        self.0.lock().unwrap().push((id, purpose));
        Ok(())
    }

    async fn set_locale(
        &self,
        _: Uuid,
        _: accounts::domain::Locale,
    ) -> Result<(), accounts::identity::IdentityError> {
        Ok(())
    }
}

#[tokio::test]
async fn the_first_request_to_any_module_creates_the_profile() {
    let app = app().await;
    // A new learner who only opens the dashboard: no accounts endpoint is called.
    let user = Uuid::now_v7();
    let token = app.issuer.token(user, &["student"]);
    assert_eq!(registrations(&app.db.pool, user).await, (0, 0));
    let dashboard = app.client.get("/api/v1/me/learning", Some(&token)).await;
    assert_eq!(dashboard.status, StatusCode::OK, "{}", dashboard.json);
    assert_eq!(registrations(&app.db.pool, user).await, (1, 1));
    // Later requests change nothing.
    for uri in ["/api/v1/me/learning", "/api/v1/me", "/api/v1/courses"] {
        let res = app.client.get(uri, Some(&token)).await;
        assert_eq!(res.status, StatusCode::OK, "{uri}");
    }
    assert_eq!(registrations(&app.db.pool, user).await, (1, 1));

    // A public endpoint that reads the token when there is one counts as well. Endpoints that
    // never read it (the course list) authenticate nobody, so they create nothing.
    let reader = Uuid::now_v7();
    let token = app.issuer.token(reader, &["student"]);
    let catalog = app.client.get("/api/v1/courses", Some(&token)).await;
    assert_eq!(catalog.status, StatusCode::OK);
    assert_eq!(registrations(&app.db.pool, reader).await, (0, 0));
    let board = app.client.get("/api/v1/leaderboard", Some(&token)).await;
    assert_eq!(board.status, StatusCode::OK, "{}", board.json);
    assert_eq!(registrations(&app.db.pool, reader).await, (1, 1));
}

#[tokio::test]
async fn concurrent_first_requests_make_one_profile_and_one_mail() {
    let app = app().await;
    let user = Uuid::now_v7();
    let token = app.issuer.token(user, &["student"]);
    let mut requests = tokio::task::JoinSet::new();
    for uri in [
        "/api/v1/me/learning",
        "/api/v1/me/notifications",
        "/api/v1/me/activity",
        "/api/v1/courses",
        "/api/v1/me/learning",
        "/api/v1/me/notifications",
        "/api/v1/me/activity",
        "/api/v1/courses",
    ] {
        let (client, token) = (app.client.clone(), token.clone());
        requests.spawn(async move { (uri, client.get(uri, Some(&token)).await.status) });
    }
    while let Some(answer) = requests.join_next().await {
        let (uri, status) = answer.unwrap();
        assert_eq!(status, StatusCode::OK, "{uri}");
    }
    assert_eq!(registrations(&app.db.pool, user).await, (1, 1));

    // The worker's consumer turns the one event into one message, also when it polls again.
    let mailbox = std::sync::Arc::new(Mailbox::default());
    let accounts = accounts::PgAccounts::new(app.db.pool.clone());
    let consumer = accounts::VerifyEmailConsumer::new(
        accounts.clone(),
        accounts::EmailVerification::new(accounts, Some(mailbox.clone())),
    );
    let relay = platform::outbox::Relay::new(
        app.db.pool.clone(),
        vec![accounts::SCHEMA],
        vec![std::sync::Arc::new(consumer)],
        platform::outbox::RelayConfig::default(),
    );
    assert_eq!(relay.poll_once().await.unwrap().published, 1);
    assert_eq!(relay.poll_once().await.unwrap().published, 0);
    assert_eq!(
        *mailbox.0.lock().unwrap(),
        [(user, accounts::identity::LinkPurpose::VerifyEmail)]
    );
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
    for uri in [
        "/api/v1/me",
        "/api/v1/me/learning",
        "/api/v1/me/activity",
        "/api/v1/me/notifications",
        "/api/v1/me/notification-preferences",
    ] {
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

#[tokio::test]
async fn admin_routes_need_the_admin_role_in_the_real_app() {
    let app = app().await;
    let student = app.issuer.token(Uuid::now_v7(), &["student"]);
    let admin = app.issuer.token(Uuid::now_v7(), &["kubesec-admin"]);
    let refused = app
        .client
        .get("/api/v1/admin/overview", Some(&student))
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let allowed = app.client.get("/api/v1/admin/overview", Some(&admin)).await;
    assert_eq!(allowed.status, StatusCode::OK);
    let settings = app.client.get("/api/v1/admin/settings", Some(&admin)).await;
    assert_eq!(settings.json["integrations"][0]["key"], "payme");
}

/// The About page (step 20) in the real application: seeded by the migrations and public; and the
/// body limits: 1 MiB everywhere, 2 MiB on the image upload alone.
#[tokio::test]
async fn pages_are_public_and_only_the_upload_takes_large_bodies() {
    let app = app().await;
    for language in ["uz", "ru", "en"] {
        let client = app.client.in_language(language);
        let page = client.get("/api/v1/pages/about", None).await;
        assert_eq!(page.status, StatusCode::OK, "{language}");
        assert_eq!(page.json["locale"], language);
        assert_eq!(page.json["blocks"][0]["type"], "hero");
    }
    let student = app.issuer.token(Uuid::now_v7(), &["student"]);
    let refused = app.client.get("/api/v1/admin/pages", Some(&student)).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    let admin = app.issuer.token(Uuid::now_v7(), &["kubesec-admin"]);
    let post = |uri: &'static str, length: usize| {
        let mut bytes =
            b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x0a\x00\x00\x00\x0a".to_vec();
        bytes.resize(length, 0);
        let request = axum::http::Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header("authorization", format!("Bearer {admin}"))
            .header("content-type", "image/png")
            .header("content-length", length)
            .body(axum::body::Body::from(bytes))
            .unwrap();
        app.client.send(request)
    };
    const MIB: usize = 1024 * 1024;
    // The upload route takes up to 2 MiB. This server has no object storage, which is what the
    // route then says: the body was let through.
    let taken = post("/api/v1/admin/media", 2 * MIB).await;
    assert_eq!(taken.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(taken.json["code"], "storage-off");
    let too_large = post("/api/v1/admin/media", 2 * MIB + 1).await;
    assert_eq!(too_large.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(too_large.json["code"], "payload-too-large");
    // Every other route keeps the 1 MiB limit.
    let elsewhere = post("/api/v1/admin/pages/about/uz/publish", MIB + 1).await;
    assert_eq!(elsewhere.status, StatusCode::PAYLOAD_TOO_LARGE);
    let russian = app.client.in_language("ru");
    let request = axum::http::Request::builder()
        .method(Method::POST)
        .uri("/api/v1/admin/articles")
        .header("content-length", MIB + 1)
        .body(axum::body::Body::from(vec![0u8; MIB + 1]))
        .unwrap();
    let localized = russian.send(request).await;
    assert_eq!(localized.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(localized.json["title"], "Запрос слишком большой");
}

/// Every path and method in the OpenAPI document is served (no fallback 404, no 405) when billing
/// is enabled; `billing_off_hides_checkout_and_webhooks` covers the other case.
#[tokio::test]
async fn every_documented_operation_is_routed() {
    let app = app_with(billing::config::BillingConfig {
        enabled: true,
        ..Default::default()
    })
    .await;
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
            let unrouted = platform::texts::no_such_endpoint().render(Default::default());
            assert_ne!(res.json["detail"], unrouted.as_str(), "{method} {uri}");
        }
    }
}

/// Billing off (the default, D-118): checkout and the provider webhooks answer exactly what an
/// unknown path answers, even with a provider configured; the read-only routes stay.
#[tokio::test]
async fn billing_off_hides_checkout_and_webhooks() {
    let payme = billing::config::PaymeConfig {
        merchant_id: "test-merchant".to_owned(),
        login: "payme-login".to_owned(),
        key: SecretString::from("payme-key".to_owned()),
        checkout_url: "https://checkout.payme.example".to_owned(),
    };
    let app = app_with(billing::config::BillingConfig {
        payme: Some(payme),
        ..Default::default()
    })
    .await;
    let token = app.issuer.token(Uuid::now_v7(), &[]);
    let unknown = app
        .client
        .json(Method::POST, "/api/v1/no-such-thing", Some(&token), None)
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    let request = axum::http::Request::builder()
        .method(Method::POST)
        .uri("/api/v1/checkout")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .header("idempotency-key", "e2e-checkout-off")
        .body(axum::body::Body::from(
            json!({"plan": "pro", "period": "monthly", "provider": "payme"}).to_string(),
        ))
        .unwrap();
    let checkout = app.client.send(request).await;
    assert_eq!(checkout.status, StatusCode::NOT_FOUND, "{}", checkout.json);
    assert_eq!(checkout.json["detail"], unknown.json["detail"]);
    for path in [
        "/api/v1/webhooks/payme",
        "/api/v1/webhooks/click/prepare",
        "/api/v1/webhooks/click/complete",
    ] {
        let res = app
            .client
            .json(Method::POST, path, None, Some(json!({})))
            .await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
    }
    let plans = app.client.get("/api/v1/plans", None).await;
    assert_eq!(plans.status, StatusCode::OK);
    let subscription = app
        .client
        .get("/api/v1/me/subscription", Some(&token))
        .await;
    assert_eq!(subscription.status, StatusCode::OK);
    let admin = app.issuer.token(Uuid::now_v7(), &["kubesec-admin"]);
    let settings = app.client.get("/api/v1/admin/settings", Some(&admin)).await;
    let payme = &settings.json["integrations"][0];
    assert_eq!(payme["key"], "payme");
    assert_eq!(payme["enabled"], false, "{payme}");
}

#[tokio::test]
async fn paying_with_payme_unlocks_pro_courses() {
    use base64::Engine as _;
    let payme = billing::config::PaymeConfig {
        merchant_id: "test-merchant".to_owned(),
        login: "payme-login".to_owned(),
        key: SecretString::from("payme-key".to_owned()),
        checkout_url: "https://checkout.payme.example".to_owned(),
    };
    let app = app_with(billing::config::BillingConfig {
        enabled: true,
        payme: Some(payme),
        click: None,
        public_web_url: "http://localhost:3000".to_owned(),
        sandbox: false,
    })
    .await;
    billing::testing::set_price(&app.db.pool, "pro", "monthly", 100_000).await;
    insert_course(
        &app.db.pool,
        &NewCourse::sample("pullik-kurs").plan(platform::vocab::Plan::Pro),
    )
    .await;
    let user = Uuid::now_v7();
    let token = app.issuer.token(user, &[]);
    let enroll = || {
        app.client.json(
            Method::POST,
            "/api/v1/enrollments",
            Some(&token),
            Some(json!({"courseSlug": "pullik-kurs"})),
        )
    };
    assert_eq!(enroll().await.status, StatusCode::PAYMENT_REQUIRED);

    let request = axum::http::Request::builder()
        .method(Method::POST)
        .uri("/api/v1/checkout")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .header("idempotency-key", "e2e-checkout-1")
        .body(axum::body::Body::from(
            json!({"plan": "pro", "period": "monthly", "provider": "payme"}).to_string(),
        ))
        .unwrap();
    let checkout = app.client.send(request).await;
    assert_eq!(checkout.status, StatusCode::CREATED, "{}", checkout.json);
    let order = checkout.json["orderId"].as_str().unwrap().to_owned();

    let basic = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode("payme-login:payme-key")
    );
    let rpc = |method: &str, params: serde_json::Value| {
        let body = json!({"id": 1, "method": method, "params": params}).to_string();
        let request = axum::http::Request::builder()
            .method(Method::POST)
            .uri("/api/v1/webhooks/payme")
            .header("authorization", basic.clone())
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body))
            .unwrap();
        app.client.send(request)
    };
    let now =
        i64::try_from(time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000).unwrap();
    let created = rpc(
        "CreateTransaction",
        json!({"id": "e2e000000000000000000001", "time": now, "amount": 100_000,
               "account": {"order_id": order}}),
    )
    .await;
    assert_eq!(created.json["result"]["state"], 1, "{}", created.json);
    let performed = rpc(
        "PerformTransaction",
        json!({"id": "e2e000000000000000000001"}),
    )
    .await;
    assert_eq!(performed.json["result"]["state"], 2, "{}", performed.json);

    assert_eq!(enroll().await.status, StatusCode::CREATED);
    let sub = app
        .client
        .get("/api/v1/me/subscription", Some(&token))
        .await;
    assert_eq!(sub.json["plan"], "pro");
}

/// A call to Keycloak's Admin API as core-api's service account: the status it gets.
async fn as_service_account(
    config: &accounts::identity::KeycloakConfig,
    method: reqwest::Method,
    path: &str,
) -> reqwest::StatusCode {
    service_account_call(config, method, path).await.status()
}

/// A read of Keycloak's Admin API as core-api's service account.
async fn service_account_json(
    config: &accounts::identity::KeycloakConfig,
    path: &str,
) -> serde_json::Value {
    let res = service_account_call(config, reqwest::Method::GET, path).await;
    assert!(res.status().is_success(), "GET {path}: {}", res.status());
    res.json().await.unwrap()
}

async fn service_account_call(
    config: &accounts::identity::KeycloakConfig,
    method: reqwest::Method,
    path: &str,
) -> reqwest::Response {
    use secrecy::ExposeSecret as _;
    let http = reqwest::Client::new();
    let token: serde_json::Value = http
        .post(format!(
            "{}/realms/{}/protocol/openid-connect/token",
            config.url, config.realm
        ))
        .form(&[
            ("grant_type", "client_credentials"),
            ("client_id", config.client_id.as_str()),
            ("client_secret", config.client_secret.expose_secret()),
        ])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    http.request(
        method,
        format!("{}/admin/realms/{}{path}", config.url, config.realm),
    )
    .bearer_auth(token["access_token"].as_str().unwrap())
    .send()
    .await
    .unwrap()
}

/// core-api with the compose Keycloak, whose realm gives the service account only `manage-users`
/// and `view-users` (D-114): every admin route that calls Keycloak, and the teacher list, through
/// the wired app. The caller's token is the test issuer's; the Admin API calls are real.
#[tokio::test]
#[ignore = "needs the compose Keycloak and .env: make up && make test-keycloak"]
async fn admin_routes_work_without_view_realm() {
    let keycloak = accounts::identity::KeycloakConfig::from_env()
        .unwrap()
        .expect("KUBESEC_KEYCLOAK_CLIENT_SECRET in .env");
    // This Keycloak gives the service account no `view-realm`: it may not list a role's members.
    let members = as_service_account(&keycloak, reqwest::Method::GET, "/roles/teacher/users");
    assert_eq!(members.await, reqwest::StatusCode::FORBIDDEN);
    let app = app_full(Default::default(), Some(keycloak.clone())).await;
    let admin = app
        .issuer
        .token(Uuid::now_v7(), &["student", "kubesec-admin"]);
    let email = format!("core-api-live-{}@example.test", Uuid::now_v7().simple());
    let created = app
        .client
        .json(
            Method::POST,
            "/api/v1/admin/users",
            Some(&admin),
            Some(
                json!({"email": email, "firstName": "Jonli", "lastName": "Sinov",
                        "roles": ["teacher"]}),
            ),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.json);
    let id: Uuid = created.json["id"].as_str().unwrap().parse().unwrap();

    let checks = async {
        assert_eq!(
            created.json["inviteSent"], true,
            "Keycloak e-mailed the invitation"
        );
        let teachers = format!("/api/v1/admin/teachers?q={email}");
        let listed = async || {
            let res = app.client.get(&teachers, Some(&admin)).await;
            assert_eq!(res.status, StatusCode::OK, "{}", res.json);
            res.json["items"].clone()
        };
        let roles_in_keycloak = async || {
            let res = app
                .client
                .get(&format!("/api/v1/admin/users/{id}"), Some(&admin))
                .await;
            assert_eq!(res.status, StatusCode::OK, "{}", res.json);
            res.json["identity"]["roles"].clone()
        };
        let set_roles = async |roles: serde_json::Value| {
            let res = app
                .client
                .json(
                    Method::PUT,
                    &format!("/api/v1/admin/users/{id}/roles"),
                    Some(&admin),
                    Some(json!({ "roles": roles })),
                )
                .await;
            assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.json);
        };

        let items = listed().await;
        assert_eq!(items[0]["id"], id.to_string());
        assert_eq!(items[0]["status"], "invited");
        assert_eq!(roles_in_keycloak().await, json!(["teacher"]));

        set_roles(json!([])).await;
        assert_eq!(listed().await, json!([]));
        assert_eq!(roles_in_keycloak().await, json!([]));
        // `moderator` (D-117) exists in the realm and makes its holder staff (a one-time code).
        set_roles(json!(["moderator"])).await;
        assert_eq!(roles_in_keycloak().await, json!(["moderator"]));
        let effective = service_account_json(
            &keycloak,
            &format!("/users/{id}/role-mappings/realm/composite"),
        )
        .await;
        let effective: Vec<&str> = effective
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r["name"].as_str())
            .collect();
        assert!(effective.contains(&"staff"), "{effective:?}");
        set_roles(json!(["teacher", "support"])).await;
        assert_eq!(listed().await[0]["id"], id.to_string());
        let mut roles = roles_in_keycloak().await.as_array().unwrap().clone();
        roles.sort_by_key(|r| r.as_str().unwrap().to_owned());
        assert_eq!(roles, [json!("support"), json!("teacher")]);

        for (method, path) in [
            (Method::POST, format!("/api/v1/admin/users/{id}/invite")),
            (
                Method::POST,
                format!("/api/v1/admin/users/{id}/reset-password"),
            ),
            (Method::DELETE, format!("/api/v1/admin/users/{id}/sessions")),
        ] {
            let res = app.client.json(method, &path, Some(&admin), None).await;
            assert_eq!(res.status, StatusCode::NO_CONTENT, "{path}: {}", res.json);
        }

        // The person's first call accepts the invitation; the token's roles agree with ours.
        let mut claims = app.issuer.claims(id, &["student", "teacher", "support"]);
        claims["email"] = json!(email);
        let person = app.issuer.sign(&claims);
        let me = app.client.get("/api/v1/me", Some(&person)).await;
        assert_eq!(me.status, StatusCode::OK, "{}", me.json);
        assert_eq!(listed().await[0]["status"], "active");

        let outcomes: Vec<(String, String)> = sqlx::query_as(
            "SELECT action, outcome FROM admin.audit_log WHERE outcome <> 'done' ORDER BY id",
        )
        .fetch_all(&app.db.pool)
        .await
        .unwrap();
        assert_eq!(outcomes, [], "every Keycloak call succeeded");
    };
    let outcome = futures::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(checks)).await;
    let user = format!("/users/{id}");
    let deleted = as_service_account(&keycloak, reqwest::Method::DELETE, &user).await;
    assert!(
        deleted.is_success(),
        "deleting the test user {id}: {deleted}"
    );
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

/// The first administrator (admin D-116) through core-api's wiring, against the compose Keycloak
/// and Mailpit: one account with `kubesec-admin` (and so `staff`, for which the sign-in flow asks
/// for a one-time code, D-62), no password, one invitation e-mail; a second start does nothing.
#[tokio::test]
#[ignore = "needs the compose Keycloak, Mailpit and .env: make up && make test-keycloak"]
async fn bootstrap_admin_against_keycloak() {
    let keycloak = accounts::identity::KeycloakConfig::from_env()
        .unwrap()
        .expect("KUBESEC_KEYCLOAK_CLIENT_SECRET in .env");
    let app = app_full(Default::default(), Some(keycloak.clone())).await;
    let email = format!("bootstrap-live-{}@example.test", Uuid::now_v7().simple());
    let wanted = admin::BootstrapAdmin::from_values(Some(&email), Some("Bosh Admin"))
        .unwrap()
        .unwrap();
    let bootstrap = core_api::app::bootstrap(&app.deps).unwrap();

    let outcome = bootstrap.run(Some(&wanted)).await.unwrap();
    let admin::BootstrapOutcome::Created { id, invited } = outcome else {
        panic!("not created: {outcome:?}");
    };

    let checks = async {
        assert!(invited, "Keycloak sent the invitation");
        let user = service_account_json(&keycloak, &format!("/users/{id}")).await;
        assert_eq!(user["email"], email);
        assert_eq!(user["enabled"], true);
        let roles = service_account_json(
            &keycloak,
            &format!("/users/{id}/role-mappings/realm/composite"),
        )
        .await;
        let names: Vec<&str> = roles
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r["name"].as_str())
            .collect();
        assert!(names.contains(&"kubesec-admin"), "{names:?}");
        assert!(
            names.contains(&"staff"),
            "a one-time code at sign-in: {names:?}"
        );
        let credentials =
            service_account_json(&keycloak, &format!("/users/{id}/credentials")).await;
        assert_eq!(credentials, json!([]), "no password");

        // The invitation arrived in Mailpit.
        let mailpit = std::env::var("KUBESEC_MAILPIT_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:8025".to_owned());
        let search = format!("{mailpit}/api/v1/search?query=to:{email}");
        let mails: serde_json::Value = reqwest::get(&search).await.unwrap().json().await.unwrap();
        assert_eq!(
            mails["messages"].as_array().map(Vec::len),
            Some(1),
            "{mails}"
        );

        // A second start finds the administrator and does nothing.
        assert_eq!(
            bootstrap.run(Some(&wanted)).await.unwrap(),
            admin::BootstrapOutcome::AdminExists
        );
        let outcomes: Vec<(String, String)> =
            sqlx::query_as("SELECT action, outcome FROM admin.audit_log ORDER BY id")
                .fetch_all(&app.db.pool)
                .await
                .unwrap();
        let expected = [("admin.bootstrap", "done"), ("user.invite", "done")]
            .map(|(a, o)| (a.to_owned(), o.to_owned()));
        assert_eq!(outcomes, expected);
    };
    let outcome = futures::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(checks)).await;
    let deleted =
        as_service_account(&keycloak, reqwest::Method::DELETE, &format!("/users/{id}")).await;
    assert!(
        deleted.is_success(),
        "deleting the test user {id}: {deleted}"
    );
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

/// `app` with the closed beta on, as `core-api serve` turns it on.
async fn with_beta(app: &App) -> TestClient {
    let mut deps = app.deps.clone();
    core_api::app::start_invite_only(&mut deps, true)
        .await
        .unwrap();
    assert!(deps.invite_only_since.is_some());
    TestClient::new(router(&deps).unwrap())
}

/// The closed beta (D-289) as wired: on, the route is there, a new account is refused by every
/// module, and the settings page says so; off, nothing is different from before.
#[tokio::test]
async fn the_beta_switch_reaches_every_module() {
    let app = app().await;
    let settled = app.issuer.token(Uuid::now_v7(), &["student"]);
    let before = app.client.get("/api/v1/me", Some(&settled)).await;
    assert_eq!(before.status, StatusCode::OK);
    let beta = with_beta(&app).await;
    let new = app.issuer.token(Uuid::now_v7(), &["student"]);
    let admin = app.issuer.token(Uuid::now_v7(), &["kubesec-admin"]);
    let sign_up = json!({"code": "X", "name": "Ali", "email": "ali@example.test"});
    for (client, on) in [(&beta, true), (&app.client, false)] {
        for uri in ["/api/v1/me/learning", "/api/v1/leaderboard", "/api/v1/me"] {
            let answer = client.get(uri, Some(&settled)).await;
            assert_eq!(answer.status, StatusCode::OK, "{uri}, beta {on}");
            let answer = client.get(uri, Some(&new)).await;
            if on {
                assert_eq!(answer.status, StatusCode::FORBIDDEN, "{uri}");
                assert_eq!(answer.json["code"], "invite-only", "{uri}");
            } else {
                assert_eq!(answer.status, StatusCode::OK, "{uri}");
            }
        }
        let settings = client.get("/api/v1/admin/settings", Some(&admin)).await;
        let toggles = settings.json["security"].as_array().unwrap();
        assert!(toggles.contains(&json!({"key": "inviteOnly", "enabled": on})));
        let answer = client
            .json(Method::POST, "/api/v1/sign-up", None, Some(sign_up.clone()))
            .await;
        // On: this server has no Keycloak to make accounts in.
        let expected = if on {
            StatusCode::SERVICE_UNAVAILABLE
        } else {
            StatusCode::NOT_FOUND
        };
        assert_eq!(answer.status, expected);
    }

    // `core-api invite-code`: a code in groups of four, made by nobody in particular.
    let code = core_api::app::invite_code(&app.db.pool, 1, 1, "smoke test")
        .await
        .unwrap();
    assert_eq!(code.len(), 19, "XXXX-XXXX-XXXX-XXXX");
    let codes = beta.get("/api/v1/admin/invite-codes", Some(&admin)).await;
    assert_eq!(codes.json["items"][0]["note"], "smoke test");
    assert_eq!(codes.json["items"][0]["createdBy"], json!(null));
    assert!(!codes.json.to_string().contains(&code));
    let refused = core_api::app::invite_code(&app.db.pool, 0, 1, "none").await;
    assert!(refused.is_err());
}

/// Signing up with a code against the compose Keycloak and Mailpit: an account without a password
/// or a role, one e-mail in the chosen language, and the same answer for the address again.
#[tokio::test]
#[ignore = "needs the compose Keycloak, Mailpit and .env: make up && make test-keycloak"]
async fn sign_up_with_a_code_against_keycloak() {
    let keycloak = accounts::identity::KeycloakConfig::from_env()
        .unwrap()
        .expect("KUBESEC_KEYCLOAK_CLIENT_SECRET in .env");
    let app = app_full(Default::default(), Some(keycloak.clone())).await;
    let beta = with_beta(&app).await;
    let code = core_api::app::invite_code(&app.db.pool, 5, 1, "test")
        .await
        .unwrap();
    let email = format!("beta-live-{}@example.test", Uuid::now_v7().simple());
    let body = json!({
        "code": code, "name": "Oʻgʻiloy Karimova", "email": email, "locale": "ru",
    });
    for _ in 0..2 {
        let answer = beta
            .json(Method::POST, "/api/v1/sign-up", None, Some(body.clone()))
            .await;
        assert_eq!(answer.status, StatusCode::ACCEPTED, "{}", answer.json);
    }
    let id: Uuid = sqlx::query_scalar("SELECT id FROM accounts.profiles WHERE email = $1")
        .bind(&email)
        .fetch_one(&app.db.pool)
        .await
        .unwrap();
    let checks = async {
        let user = service_account_json(&keycloak, &format!("/users/{id}")).await;
        assert_eq!(user["firstName"], "Oʻgʻiloy");
        assert_eq!(user["lastName"], "Karimova");
        assert_eq!(user["emailVerified"], false);
        assert_eq!(user["attributes"]["locale"], json!(["ru"]));
        let credentials =
            service_account_json(&keycloak, &format!("/users/{id}/credentials")).await;
        assert_eq!(credentials, json!([]), "no password");
        let roles =
            service_account_json(&keycloak, &format!("/users/{id}/role-mappings/realm")).await;
        let names: Vec<&str> = roles
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|role| role["name"].as_str())
            .collect();
        assert_eq!(names, ["default-roles-kubesec"]);

        // The mail goes out after the answer; the second try sent none.
        let mailpit = std::env::var("KUBESEC_MAILPIT_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:8025".to_owned());
        let search = format!("{mailpit}/api/v1/search?query=to:{email}");
        let mut found = 0;
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            let mails: serde_json::Value =
                reqwest::get(&search).await.unwrap().json().await.unwrap();
            found = mails["messages"].as_array().map_or(0, Vec::len);
            if found > 0 {
                break;
            }
        }
        assert_eq!(found, 1);
        let used: i32 = sqlx::query_scalar("SELECT used FROM accounts.invite_codes")
            .fetch_one(&app.db.pool)
            .await
            .unwrap();
        assert_eq!(used, 1);
    };
    let outcome = futures::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(checks)).await;
    let deleted =
        as_service_account(&keycloak, reqwest::Method::DELETE, &format!("/users/{id}")).await;
    assert!(
        deleted.is_success(),
        "deleting the test user {id}: {deleted}"
    );
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

fn write(dir: &std::path::Path, file: &str, text: &str) {
    let path = dir.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// `core-api content import <dir>` (D-248): everything becomes a draft, a dry run writes
/// nothing, a second run changes nothing, and a working copy someone saved since is left alone.
#[tokio::test]
async fn content_import_saves_drafts_once_and_never_overwrites_an_edited_copy() {
    use catalog::ImportOutcome::{Created, EditedSince, Failed, Unchanged, Updated};
    use catalog::app::content::{Actor, ContentEditor, Owner};
    use core_api::app::{content, import_content, import_summary};
    use platform::i18n::Locale;

    let app = app().await;
    let pool = &app.db.pool;
    let dir = std::env::temp_dir().join(format!("kubesec-import-{}", Uuid::now_v7().simple()));
    let lesson = |locale: &str, title: &str, body: &str| {
        format!(
            "---\nkind: lesson\ncourse: KSB-101\nmodule: 2\nlocale: {locale}\ntitle: \"{title}\"\n\
             duration: 12m\nlevel: 2\ngoals: [\"[MAQSAD]\"]\n---\n## Kirish {{#kirish}}\n\n{body}\n"
        )
    };
    write(
        &dir,
        "courses/KSB-101.yaml",
        "code: KSB-101\ntitle: {uz: \"[KURS]\", ru: \"[КУРС]\"}\nsummary: {uz: \"[KURS HAQIDA]\", ru: \"[О КУРСЕ]\", en: \"[ABOUT]\"}\nmodules:\n  - title: {uz: \"[MODUL 1]\"}\n  - title: {uz: \"[MODUL 2]\", en: \"[MODULE 2]\"}\n",
    );
    write(
        &dir,
        "lessons/KSB-101/01-kirish.uz.md",
        &lesson("uz", "[DARS]", "[MATN]"),
    );
    write(
        &dir,
        "lessons/KSB-101/01-kirish.ru.md",
        &lesson("ru", "[УРОК]", "[ТЕКСТ]"),
    );
    write(
        &dir,
        "lessons/KSB-101/02-buzuq.uz.md",
        "---\ntitle: \"[BUZUQ]\"\n---\n\n::marquee{text=x}\n",
    );
    write(
        &dir,
        "lessons/KSB-101/03-yetim.en.md",
        &lesson("en", "[ORPHAN]", "[TEXT]"),
    );
    write(
        &dir,
        "docs/xavfsizlik/_section.yaml",
        "title: {uz: \"[BOLIM]\", ru: \"[РАЗДЕЛ]\"}\nslug: {ru: bezopasnost}\n",
    );
    write(
        &dir,
        "docs/xavfsizlik/network-policy.uz.md",
        "---\nkind: doc\ntitle: \"[SAHIFA]\"\nsummary: \"[XULOSA]\"\n---\n\n[MATN]\n\n```yaml title=\"p.yaml\"\na: 1\n```\n",
    );
    write(
        &dir,
        "docs/xavfsizlik/network-policy.ru.md",
        "---\nslug: setevye-politiki\ntitle: \"[СТРАНИЦА]\"\n---\n\n[ТЕКСТ]\n",
    );

    let count = |sql: &'static str| async move {
        sqlx::query_scalar::<_, i64>(sql)
            .fetch_one(pool)
            .await
            .unwrap()
    };
    let revisions = "SELECT count(*) FROM catalog.content_revisions";
    let audited = "SELECT count(*) FROM admin.audit_log WHERE action = 'content.import'";

    // A dry run reports what would happen and writes nothing.
    let dry = import_content(&app.deps, &dir, true).await.unwrap();
    assert_eq!((dry.count(Created), dry.count(Failed)), (6, 2), "{dry:?}");
    assert!(import_summary(&dry, true).contains("dry run: created 6"));
    assert_eq!(count(revisions).await, 0);
    assert_eq!(count("SELECT count(*) FROM catalog.courses").await, 0);
    assert_eq!(count(audited).await, 0);

    let first = import_content(&app.deps, &dir, false).await.unwrap();
    assert_eq!(
        (first.count(Created), first.count(Failed)),
        (6, 2),
        "{}",
        import_summary(&first, false)
    );
    let line = |report: &catalog::ImportReport, file: &str| {
        report
            .lines
            .iter()
            .find(|line| line.file.ends_with(file))
            .unwrap_or_else(|| panic!("{file} in {report:?}"))
            .clone()
    };
    // The unknown directive is named with its line; a translation without its lesson waits.
    let broken = line(&first, "02-buzuq.uz.md");
    assert_eq!(broken.outcome, Failed);
    assert!(
        broken.detail.contains("Line 5") && broken.detail.contains("marquee"),
        "{}",
        broken.detail
    );
    assert_eq!(line(&first, "03-yetim.en.md").outcome, Failed);
    // Everything is a draft: nothing published, the course too.
    assert_eq!(count(revisions).await, 4);
    assert_eq!(
        count("SELECT count(*) FROM catalog.content_revisions WHERE state <> 'draft'").await,
        0
    );
    assert_eq!(
        count("SELECT count(*) FROM catalog.courses WHERE code = 'KSB-101' AND status = 'draft'")
            .await,
        1
    );
    // The course's summary is kept per language; a language without a title has no row.
    assert_eq!(
        count("SELECT count(*) FROM catalog.courses WHERE code = 'KSB-101' AND summary = '[KURS HAQIDA]'")
            .await,
        1
    );
    assert_eq!(
        count("SELECT count(*) FROM catalog.course_translations WHERE locale = 'ru' AND summary = '[О КУРСЕ]'")
            .await,
        1
    );
    assert_eq!(count("SELECT count(*) FROM catalog.modules").await, 2);
    assert_eq!(
        count("SELECT count(*) FROM catalog.course_translations WHERE status = 'draft'").await,
        1
    );
    assert_eq!(
        count("SELECT count(*) FROM catalog.lessons WHERE slug = 'kirish' AND level = 2 AND duration_seconds = 720").await,
        1
    );
    assert_eq!(
        count("SELECT count(*) FROM catalog.lessons l JOIN catalog.modules m ON m.id = l.module_id WHERE m.position = 1").await,
        1
    );
    assert_eq!(count("SELECT count(*) FROM catalog.doc_paths").await, 0);
    assert_eq!(
        count("SELECT count(*) FROM catalog.doc_section_names WHERE slug IN ('xavfsizlik', 'bezopasnost')").await,
        2
    );
    assert_eq!(
        count("SELECT count(*) FROM catalog.content_revisions WHERE owner_kind = 'doc' AND slug IN ('network-policy', 'setevye-politiki')").await,
        2
    );
    // One audit entry per draft, by the command.
    assert_eq!(count(audited).await, 4);
    assert_eq!(
        count("SELECT count(*) FROM admin.audit_log WHERE action = 'content.import' AND details ->> 'as' = 'command' AND target LIKE 'lesson:%:uz'").await,
        1
    );

    // Run twice: nothing changes.
    let second = import_content(&app.deps, &dir, false).await.unwrap();
    assert_eq!(
        (
            second.count(Created),
            second.count(Updated),
            second.count(Unchanged)
        ),
        (0, 0, 5),
        "{}",
        import_summary(&second, false)
    );
    assert_eq!(count(revisions).await, 4);
    assert_eq!(count(audited).await, 4);

    // Someone edits the Uzbek lesson; both lesson files change on disk.
    let id: Uuid = sqlx::query_scalar("SELECT id FROM catalog.lessons WHERE slug = 'kirish'")
        .fetch_one(pool)
        .await
        .unwrap();
    let editor = content(&app.deps).unwrap();
    let by = Actor {
        id: Uuid::now_v7(),
        admin: true,
    };
    let imported = editor.detail(Owner::lesson(id), Locale::Uz).await.unwrap();
    let edited = serde_json::from_value(json!({
        "title": "[QOʻLDA]", "blocks": [], "baseUpdatedAt": imported.working.unwrap().updated_at,
    }))
    .unwrap();
    let mut tx = pool.begin().await.unwrap();
    editor
        .save_draft(&mut tx, Owner::lesson(id), Locale::Uz, &edited, by)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    write(
        &dir,
        "lessons/KSB-101/01-kirish.uz.md",
        &lesson("uz", "[DARS 2]", "[MATN 2]"),
    );
    write(
        &dir,
        "lessons/KSB-101/01-kirish.ru.md",
        &lesson("ru", "[УРОК 2]", "[ТЕКСТ 2]"),
    );
    let third = import_content(&app.deps, &dir, false).await.unwrap();
    let kept = line(&third, "01-kirish.uz.md");
    assert_eq!(kept.outcome, EditedSince, "{}", kept.detail);
    assert_eq!(line(&third, "01-kirish.ru.md").outcome, Updated);
    let titles: Vec<(String, String)> = sqlx::query_as(
        "SELECT locale, title FROM catalog.content_revisions WHERE owner_id = $1 ORDER BY locale",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(
        titles,
        [
            ("ru".to_owned(), "[УРОК 2]".to_owned()),
            ("uz".to_owned(), "[QOʻLDA]".to_owned())
        ]
    );

    // Published since: the same file still writes nothing.
    let page: Uuid = sqlx::query_scalar("SELECT id FROM catalog.doc_nodes WHERE kind = 'page'")
        .fetch_one(pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    editor
        .publish(&mut tx, Owner::doc(page), Locale::Uz, by.id)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let fourth = import_content(&app.deps, &dir, false).await.unwrap();
    assert_eq!(line(&fourth, "network-policy.uz.md").outcome, Unchanged);
    assert_eq!(count(revisions).await, 4);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The feedback button (step 22): the wired route takes the largest screenshot, which is larger
/// than other bodies may be, and the messages are administrators' to read.
#[tokio::test]
async fn feedback_is_wired_with_its_body_limit() {
    use base64::Engine as _;
    let app = app().await;
    let send = async |bytes: usize| {
        let mut image =
            b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x0a\x00\x00\x00\x0a".to_vec();
        image.resize(bytes, 0);
        let data = base64::engine::general_purpose::STANDARD.encode(image);
        let body = json!({
            "text": "x", "page": "/uz",
            "screenshot": {"contentType": "image/png", "data": data},
        });
        // With its length, as the web app sends it.
        let body = body.to_string();
        let request = Request::post("/api/v1/feedback")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CONTENT_LENGTH, body.len());
        app.client
            .send(request.body(Body::from(body)).unwrap())
            .await
    };
    let largest = 2 * 1024 * 1024;
    // This server has no object storage: the image was read and found good.
    assert_eq!(send(largest).await.json["code"], "storage-off");
    let over = send(largest + 1).await;
    assert_eq!(over.status, StatusCode::PAYLOAD_TOO_LARGE);
    let far_over = send(largest * 2).await;
    assert_eq!(far_over.status, StatusCode::PAYLOAD_TOO_LARGE);

    let body = json!({"text": "salom", "page": "http://localhost:3000/uz?x=1"});
    let sent = app
        .client
        .json(Method::POST, "/api/v1/feedback", None, Some(body))
        .await;
    assert_eq!(sent.status, StatusCode::NO_CONTENT, "{}", sent.json);
    let admin = app.issuer.token(Uuid::now_v7(), &["kubesec-admin"]);
    let list = app.client.get("/api/v1/admin/feedback", Some(&admin)).await;
    assert_eq!(list.json["items"][0]["page"], "/uz", "{}", list.json);
}
