//! Shared setup for the billing tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]

use axum::body::Body;
use axum::http::{Method, Request, header};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use billing::config::{BillingConfig, ClickConfig, PaymeConfig};
use billing::{BillingState, PgBilling};
use platform::testing::{TestClient, TestDb, TestIssuer, TestResponse, test_db};
use serde_json::{Value, json};
use uuid::Uuid;

pub const PRO_MONTHLY: i64 = 100_000;
pub const PRO_YEARLY: i64 = 1_000_000;
pub const PAYME_LOGIN: &str = "payme-test-login";
pub const PAYME_KEY: &str = "payme-test-key";
pub const CLICK_SERVICE: &str = "1001";
pub const CLICK_SECRET: &str = "click-test-secret";
pub const WEB: &str = "https://kubesec.example";

pub struct Ctx {
    pub db: TestDb,
    pub issuer: TestIssuer,
    pub client: TestClient,
    pub billing: PgBilling,
}

pub fn config() -> BillingConfig {
    BillingConfig {
        enabled: true,
        payme: Some(PaymeConfig {
            merchant_id: "test-merchant".to_owned(),
            login: PAYME_LOGIN.to_owned(),
            key: PAYME_KEY.to_owned().into(),
            checkout_url: "https://checkout.payme.example".to_owned(),
        }),
        click: Some(ClickConfig {
            service_id: CLICK_SERVICE.to_owned(),
            merchant_id: "2002".to_owned(),
            secret_key: CLICK_SECRET.to_owned().into(),
            // A test fixture, not Click's real link format (which could not be verified).
            checkout_url_template: Some(
                "https://click.example/pay?s={service_id}&m={merchant_id}&a={amount}&o={order_id}&r={return_url}"
                    .to_owned(),
            ),
        }),
        public_web_url: WEB.to_owned(),
        sandbox: false,
    }
}

pub async fn setup_with(config: BillingConfig) -> Ctx {
    let db = test_db(&[&billing::MIGRATOR]).await;
    billing::testing::set_price(&db.pool, "pro", "monthly", PRO_MONTHLY).await;
    billing::testing::set_price(&db.pool, "pro", "yearly", PRO_YEARLY).await;
    let store = PgBilling::new(db.pool.clone());
    let issuer = TestIssuer::default();
    let (router, _) = billing::router()
        .with_state(BillingState::new(store.clone(), config))
        .split_for_parts();
    let client = TestClient::new(router.layer(platform::auth::layer(issuer.authenticator())));
    Ctx {
        db,
        issuer,
        client,
        billing: store,
    }
}

pub async fn setup() -> Ctx {
    setup_with(config()).await
}

pub fn basic(login: &str, key: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("{login}:{key}")))
}

impl Ctx {
    /// Creates an order through checkout; returns its id.
    pub async fn order(&self, user: Uuid, provider: &str, period: &str) -> Uuid {
        let token = self.issuer.token(user, &[]);
        let request = Request::builder()
            .method(Method::POST)
            .uri("/api/v1/checkout")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header("idempotency-key", Uuid::now_v7().to_string())
            .body(Body::from(
                json!({"plan": "pro", "period": period, "provider": provider}).to_string(),
            ))
            .unwrap();
        let r = self.client.send(request).await;
        assert_eq!(r.status, 201, "{}", r.json);
        r.json["orderId"].as_str().unwrap().parse().unwrap()
    }

    /// A raw Payme call.
    pub async fn payme_raw(
        &self,
        method: Method,
        authorization: Option<&str>,
        body: &str,
    ) -> TestResponse {
        let mut builder = Request::builder()
            .method(method)
            .uri("/api/v1/webhooks/payme")
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(value) = authorization {
            builder = builder.header(header::AUTHORIZATION, value);
        }
        self.client
            .send(builder.body(Body::from(body.to_owned())).unwrap())
            .await
    }

    /// An authorized Payme call; asserts HTTP 200 and returns the JSON body.
    pub async fn payme(&self, method: &str, params: Value) -> Value {
        let body = json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params});
        let r = self
            .payme_raw(
                Method::POST,
                Some(&basic(PAYME_LOGIN, PAYME_KEY)),
                &body.to_string(),
            )
            .await;
        assert_eq!(r.status, 200);
        assert_eq!(r.json["id"], 7);
        r.json
    }

    pub async fn order_status(&self, order: Uuid) -> String {
        sqlx::query_scalar("SELECT status FROM billing.orders WHERE id = $1")
            .bind(order)
            .fetch_one(&self.db.pool)
            .await
            .unwrap()
    }

    pub async fn events(&self, kind: &str) -> Vec<Value> {
        sqlx::query_scalar::<_, Value>(
            "SELECT payload->'data' FROM billing.outbox WHERE type = $1 ORDER BY created_at, id",
        )
        .bind(kind)
        .fetch_all(&self.db.pool)
        .await
        .unwrap()
    }

    pub async fn subscription(&self, user: Uuid) -> Value {
        let token = self.issuer.token(user, &[]);
        let r = self
            .client
            .get("/api/v1/me/subscription", Some(&token))
            .await;
        assert_eq!(r.status, 200);
        r.json
    }
}

/// The error code of a Payme response, or `None` for a result.
pub fn code(response: &Value) -> Option<i64> {
    response.get("error").map(|e| e["code"].as_i64().unwrap())
}
