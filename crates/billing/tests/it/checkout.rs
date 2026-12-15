//! Plans, checkout (idempotency, links), orders and the subscription endpoint.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::common;

use crate::common::{PRO_MONTHLY, PRO_YEARLY, WEB, setup, setup_with};
use axum::body::Body;
use axum::http::{Method, Request, header};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use platform::testing::TestResponse;
use serde_json::{Value, json};
use uuid::Uuid;

async fn checkout(
    ctx: &common::Ctx,
    token: Option<&str>,
    key: Option<&str>,
    body: Value,
) -> TestResponse {
    let mut builder = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/checkout")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    if let Some(key) = key {
        builder = builder.header("idempotency-key", key);
    }
    ctx.client
        .send(builder.body(Body::from(body.to_string())).unwrap())
        .await
}

#[tokio::test]
async fn plans_are_public_and_list_prices() {
    let ctx = setup().await;
    let r = ctx.client.get("/api/v1/plans", None).await;
    assert_eq!(r.status, 200);
    let plans = r.json.as_array().unwrap();
    let codes: Vec<&str> = plans.iter().map(|p| p["code"].as_str().unwrap()).collect();
    assert_eq!(codes, ["free", "pro", "team"]);
    assert_eq!(plans[0]["name"], "Bepul");
    assert_eq!(plans[0]["prices"], json!([]));
    assert_eq!(
        plans[1]["prices"],
        json!([{"period": "monthly", "amountTiyin": PRO_MONTHLY},
               {"period": "yearly", "amountTiyin": PRO_YEARLY}])
    );
    assert_eq!(plans[2]["prices"], json!([]), "team has no price yet");
}

#[tokio::test]
async fn checkout_creates_one_order_per_key_and_links_to_the_provider() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let token = ctx.issuer.token(user, &[]);
    let body = json!({"plan": "pro", "period": "monthly", "provider": "payme"});

    let created = checkout(&ctx, Some(&token), Some("purchase-0001"), body.clone()).await;
    assert_eq!(created.status, 201, "{}", created.json);
    let order = created.json["orderId"].as_str().unwrap().to_owned();
    assert_eq!(created.json["amountTiyin"], PRO_MONTHLY);
    assert_eq!(created.json["provider"], "payme");
    let url = created.json["redirectUrl"].as_str().unwrap();
    let encoded = url.strip_prefix("https://checkout.payme.example/").unwrap();
    let decoded = String::from_utf8(STANDARD.decode(encoded).unwrap()).unwrap();
    assert_eq!(
        decoded,
        format!(
            "m=test-merchant;ac.order_id={order};a={PRO_MONTHLY};l=uz;c={WEB}/checkout/{order}"
        )
    );

    // Same key, same body: the same order, 200.
    let again = checkout(&ctx, Some(&token), Some("purchase-0001"), body.clone()).await;
    assert_eq!(again.status, 200);
    assert_eq!(again.json, created.json);
    // Same key, another purchase: 422.
    let other = checkout(
        &ctx,
        Some(&token),
        Some("purchase-0001"),
        json!({"plan": "pro", "period": "yearly", "provider": "payme"}),
    )
    .await;
    assert_eq!(other.status, 422);
    assert_eq!(other.json["errors"][0]["code"], "reused");
    // The same key of another user is another order.
    let stranger = ctx.issuer.token(Uuid::now_v7(), &[]);
    let theirs = checkout(&ctx, Some(&stranger), Some("purchase-0001"), body.clone()).await;
    assert_eq!(theirs.status, 201);
    assert_ne!(theirs.json["orderId"], created.json["orderId"]);

    // Click link from the configured template, with soums and an encoded return URL.
    let click = checkout(
        &ctx,
        Some(&token),
        Some("purchase-0002"),
        json!({"plan": "pro", "period": "yearly", "provider": "click"}),
    )
    .await;
    assert_eq!(click.status, 201);
    let order = click.json["orderId"].as_str().unwrap();
    assert_eq!(
        click.json["redirectUrl"],
        format!(
            "https://click.example/pay?s=1001&m=2002&a=10000.00&o={order}&r=https%3A%2F%2Fkubesec.example%2Fcheckout%2F{order}"
        )
    );

    // The caller's orders, newest first.
    let orders = ctx.client.get("/api/v1/me/orders", Some(&token)).await;
    assert_eq!(orders.status, 200);
    let list = orders.json.as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["provider"], "click");
    assert_eq!(list[0]["status"], "pending");
    assert_eq!(list[0]["paidAt"], Value::Null);
    assert_eq!(list[1]["amountTiyin"], PRO_MONTHLY);
}

#[tokio::test]
async fn checkout_rejects_what_cannot_be_sold() {
    let ctx = setup().await;
    let token = ctx.issuer.token(Uuid::now_v7(), &[]);
    let pro = json!({"plan": "pro", "period": "monthly", "provider": "payme"});

    assert_eq!(
        checkout(&ctx, None, Some("k-00000001"), pro.clone())
            .await
            .status,
        401
    );
    let no_key = checkout(&ctx, Some(&token), None, pro.clone()).await;
    assert_eq!(no_key.status, 422);
    assert_eq!(no_key.json["errors"][0]["field"], "Idempotency-Key");
    let bad_key = checkout(&ctx, Some(&token), Some("short"), pro.clone()).await;
    assert_eq!(bad_key.status, 422);

    for (body, field) in [
        (
            json!({"plan": "free", "period": "monthly", "provider": "payme"}),
            "plan",
        ),
        (
            json!({"plan": "team", "period": "monthly", "provider": "payme"}),
            "period",
        ),
    ] {
        let r = checkout(&ctx, Some(&token), Some("k-00000002"), body.clone()).await;
        assert_eq!(r.status, 422, "{body}");
        assert_eq!(r.json["errors"][0]["field"], field);
        assert_eq!(r.json["errors"][0]["code"], "not-for-sale");
    }
    for body in [
        json!({"plan": "gold", "period": "monthly", "provider": "payme"}),
        json!({"plan": "pro", "period": "weekly", "provider": "payme"}),
        json!({"plan": "pro", "period": "monthly", "provider": "paypal"}),
        json!({"plan": "pro", "period": "monthly", "provider": "payme", "amountTiyin": 1}),
    ] {
        let r = checkout(&ctx, Some(&token), Some("k-00000003"), body.clone()).await;
        assert_eq!(r.status, 422, "{body}");
    }

    // A provider that is not configured: 503.
    let mut config = common::config();
    config.payme = None;
    if let Some(click) = config.click.as_mut() {
        click.checkout_url_template = None;
    }
    let off = setup_with(config).await;
    let token = off.issuer.token(Uuid::now_v7(), &[]);
    for provider in ["payme", "click"] {
        let r = checkout(
            &off,
            Some(&token),
            Some("k-00000004"),
            json!({"plan": "pro", "period": "monthly", "provider": provider}),
        )
        .await;
        assert_eq!(r.status, 503, "{provider}");
    }
}

#[tokio::test]
async fn subscription_without_payments_is_free() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    assert_eq!(
        ctx.subscription(user).await,
        json!({"plan": "free", "paidPlan": null, "status": "none", "period": null,
               "currentPeriodEnd": null, "priceTiyin": null})
    );
    assert_eq!(
        ctx.client.get("/api/v1/me/subscription", None).await.status,
        401
    );
    assert_eq!(ctx.client.get("/api/v1/me/orders", None).await.status, 401);

    // An expired subscription keeps its history but grants nothing.
    let order = ctx.order(user, "payme", "monthly").await;
    sqlx::query(
        "UPDATE billing.orders SET status = 'paid', paid_at = now() - interval '40 days' WHERE id = $1",
    )
    .bind(order)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO billing.subscriptions (user_id, plan, period, current_period_end, last_order_id) \
         VALUES ($1, 'pro', 'monthly', now() - interval '10 days', $2)",
    )
    .bind(user)
    .bind(order)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    let sub = ctx.subscription(user).await;
    assert_eq!(sub["status"], "expired");
    assert_eq!(sub["plan"], "free");
    assert_eq!(sub["paidPlan"], "pro");
    assert_eq!(sub["priceTiyin"], PRO_MONTHLY);
}
