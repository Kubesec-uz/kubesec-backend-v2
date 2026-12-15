//! Click SHOP API: Prepare and Complete, every transition and error code (-1 … -9 as in Click's
//! reference implementation).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::common;

use crate::common::{CLICK_SECRET, CLICK_SERVICE, setup};
use axum::body::Body;
use axum::http::{Method, Request, header};
use billing::app::BillingQueries as _;
use billing::domain::{ClickSigned, click_sign};
use platform::vocab::Plan;
use serde_json::Value;
use uuid::Uuid;

#[derive(Clone)]
struct Call {
    click_trans_id: String,
    service_id: String,
    merchant_trans_id: String,
    merchant_prepare_id: Option<String>,
    amount: String,
    action: String,
    error: String,
    sign_time: String,
    secret: String,
}

impl Call {
    fn prepare(click_trans_id: &str, order: Uuid) -> Self {
        Self {
            click_trans_id: click_trans_id.to_owned(),
            service_id: CLICK_SERVICE.to_owned(),
            merchant_trans_id: order.to_string(),
            merchant_prepare_id: None,
            amount: "1000.00".to_owned(),
            action: "0".to_owned(),
            error: "0".to_owned(),
            sign_time: "2026-12-15 10:00:00".to_owned(),
            secret: CLICK_SECRET.to_owned(),
        }
    }

    fn complete(&self, prepare_id: i64) -> Self {
        Self {
            merchant_prepare_id: Some(prepare_id.to_string()),
            action: "1".to_owned(),
            ..self.clone()
        }
    }

    fn pairs(&self) -> Vec<(String, String)> {
        let sign = click_sign(
            &ClickSigned {
                click_trans_id: &self.click_trans_id,
                service_id: &self.service_id,
                merchant_trans_id: &self.merchant_trans_id,
                merchant_prepare_id: if self.action == "1" {
                    self.merchant_prepare_id.as_deref()
                } else {
                    None
                },
                amount: &self.amount,
                action: &self.action,
                sign_time: &self.sign_time,
            },
            &self.secret,
        );
        let mut pairs = vec![
            ("click_trans_id", self.click_trans_id.clone()),
            ("service_id", self.service_id.clone()),
            ("click_paydoc_id", "555".to_owned()),
            ("merchant_trans_id", self.merchant_trans_id.clone()),
            ("amount", self.amount.clone()),
            ("action", self.action.clone()),
            ("error", self.error.clone()),
            ("error_note", "Success".to_owned()),
            ("sign_time", self.sign_time.clone()),
            ("sign_string", sign),
        ];
        if let Some(id) = &self.merchant_prepare_id {
            pairs.push(("merchant_prepare_id", id.clone()));
        }
        pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
    }
}

async fn post(ctx: &common::Ctx, path: &str, content_type: &str, body: String) -> Value {
    let request = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/v1/webhooks/click/{path}"))
        .header(header::CONTENT_TYPE, content_type)
        .body(Body::from(body))
        .unwrap();
    let r = ctx.client.send(request).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    r.json
}

async fn send(ctx: &common::Ctx, path: &str, call: &Call) -> Value {
    post(
        ctx,
        path,
        "application/x-www-form-urlencoded",
        serde_urlencoded::to_string(call.pairs()).unwrap(),
    )
    .await
}

fn error(v: &Value) -> i64 {
    v["error"].as_i64().unwrap()
}

#[tokio::test]
async fn prepare_and_complete_pay_the_order() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let order = ctx.order(user, "click", "monthly").await;

    let call = Call::prepare("9001", order);
    let prepared = send(&ctx, "prepare", &call).await;
    assert_eq!(error(&prepared), 0);
    assert_eq!(prepared["error_note"], "Success");
    assert_eq!(prepared["click_trans_id"], "9001");
    assert_eq!(prepared["merchant_trans_id"], order.to_string());
    let prepare_id = prepared["merchant_prepare_id"].as_i64().unwrap();
    // A repeated Prepare answers the same.
    assert_eq!(send(&ctx, "prepare", &call).await, prepared);
    assert_eq!(ctx.order_status(order).await, "pending");

    let completed = send(&ctx, "complete", &call.complete(prepare_id)).await;
    assert_eq!(error(&completed), 0, "{completed}");
    assert_eq!(completed["merchant_confirm_id"], prepare_id);
    // A repeated Complete answers the same and pays nothing twice.
    assert_eq!(
        send(&ctx, "complete", &call.complete(prepare_id)).await,
        completed
    );
    assert_eq!(ctx.order_status(order).await, "paid");
    assert_eq!(ctx.billing.plan(user).await.unwrap(), Plan::Pro);
    let succeeded = ctx.events("payment.succeeded").await;
    assert_eq!(succeeded.len(), 1);
    assert_eq!(succeeded[0]["provider"], "click");

    // JSON bodies work too (the reference accepts both).
    let second = ctx.order(user, "click", "monthly").await;
    let call = Call::prepare("9002", second);
    let body: serde_json::Map<String, Value> = call
        .pairs()
        .into_iter()
        .map(|(k, v)| (k, Value::String(v)))
        .collect();
    let json = post(
        &ctx,
        "prepare",
        "application/json",
        Value::Object(body).to_string(),
    )
    .await;
    assert_eq!(error(&json), 0);
}

#[tokio::test]
async fn request_errors() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let order = ctx.order(user, "click", "monthly").await;
    let call = Call::prepare("9101", order);

    // -8: a required field is missing, an empty body, or another service.
    let mut pairs = call.pairs();
    pairs.retain(|(k, _)| k != "sign_time");
    let r = post(
        &ctx,
        "prepare",
        "application/x-www-form-urlencoded",
        serde_urlencoded::to_string(&pairs).unwrap(),
    )
    .await;
    assert_eq!(error(&r), -8);
    assert_eq!(r["error_note"], "Error in request from click");
    let r = post(
        &ctx,
        "prepare",
        "application/x-www-form-urlencoded",
        String::new(),
    )
    .await;
    assert_eq!(error(&r), -8);
    let other_service = Call {
        service_id: "9999".to_owned(),
        ..call.clone()
    };
    assert_eq!(error(&send(&ctx, "prepare", &other_service).await), -8);
    // Complete without merchant_prepare_id.
    let no_prepare = Call {
        action: "1".to_owned(),
        ..call.clone()
    };
    assert_eq!(error(&send(&ctx, "complete", &no_prepare).await), -8);

    // -1: wrong signature (wrong secret, or a field changed after signing).
    let bad_secret = Call {
        secret: "not-the-secret".to_owned(),
        ..call.clone()
    };
    let r = send(&ctx, "prepare", &bad_secret).await;
    assert_eq!(error(&r), -1);
    assert_eq!(r["error_note"], "SIGN CHECK FAILED!");
    let mut tampered = call.pairs();
    for (k, v) in &mut tampered {
        if k == "amount" {
            *v = "1.00".to_owned();
        }
    }
    let r = post(
        &ctx,
        "prepare",
        "application/x-www-form-urlencoded",
        serde_urlencoded::to_string(&tampered).unwrap(),
    )
    .await;
    assert_eq!(error(&r), -1);

    // -3: the action does not match the endpoint.
    let wrong_action = Call {
        action: "1".to_owned(),
        merchant_prepare_id: Some("1".to_owned()),
        ..call.clone()
    };
    let r = send(&ctx, "prepare", &wrong_action).await;
    assert_eq!(error(&r), -3);
    assert_eq!(r["error_note"], "Action not found");
    assert_eq!(
        error(&send(&ctx, "complete", &call).await),
        -8,
        "no prepare id"
    );
    let prepare_on_complete = Call {
        merchant_prepare_id: Some("1".to_owned()),
        ..call.clone()
    };
    assert_eq!(
        error(&send(&ctx, "complete", &prepare_on_complete).await),
        -3
    );

    // -5: unknown, malformed or Payme order.
    let payme_order = ctx.order(user, "payme", "monthly").await;
    for merchant_trans_id in [
        Uuid::now_v7().to_string(),
        "42".to_owned(),
        payme_order.to_string(),
    ] {
        let unknown = Call {
            merchant_trans_id,
            ..call.clone()
        };
        let r = send(&ctx, "prepare", &unknown).await;
        assert_eq!(error(&r), -5);
        assert_eq!(r["error_note"], "User does not exist");
    }

    // -2: wrong or malformed amount.
    for amount in ["999.99", "1000.001", "abc", "-1000"] {
        let wrong = Call {
            amount: amount.to_owned(),
            ..call.clone()
        };
        let r = send(&ctx, "prepare", &wrong).await;
        assert_eq!(error(&r), -2, "{amount}");
        assert_eq!(r["error_note"], "Incorrect parameter amount");
    }
    // Equal amounts in other spellings are fine.
    let spelled = Call {
        amount: "1000".to_owned(),
        ..call.clone()
    };
    assert_eq!(error(&send(&ctx, "prepare", &spelled).await), 0);

    // -6: Complete with an unknown prepare id, or one of another Click transaction.
    let r = send(&ctx, "complete", &call.complete(999_999)).await;
    assert_eq!(error(&r), -6);
    assert_eq!(r["error_note"], "Transaction does not exist");
    let prepared = send(&ctx, "prepare", &call).await;
    let prepare_id = prepared["merchant_prepare_id"].as_i64().unwrap();
    let other = Call {
        click_trans_id: "other".to_owned(),
        ..call.clone()
    };
    assert_eq!(
        error(&send(&ctx, "complete", &other.complete(prepare_id)).await),
        -6
    );
}

#[tokio::test]
async fn paid_and_cancelled_orders() {
    let ctx = setup().await;
    let user = Uuid::now_v7();

    // Click reports a failed payment (error < 0): -9, attempt and order cancelled.
    let order = ctx.order(user, "click", "monthly").await;
    let call = Call::prepare("9201", order);
    let prepare_id = send(&ctx, "prepare", &call).await["merchant_prepare_id"]
        .as_i64()
        .unwrap();
    let failed = Call {
        error: "-5017".to_owned(),
        ..call.complete(prepare_id)
    };
    let r = send(&ctx, "complete", &failed).await;
    assert_eq!(error(&r), -9);
    assert_eq!(r["error_note"], "Transaction cancelled");
    assert_eq!(ctx.order_status(order).await, "cancelled");
    assert_eq!(ctx.billing.plan(user).await.unwrap(), Plan::Free);
    // -9 for anything after that: Complete again, or a new Prepare.
    assert_eq!(
        error(&send(&ctx, "complete", &call.complete(prepare_id)).await),
        -9
    );
    assert_eq!(
        error(&send(&ctx, "prepare", &Call::prepare("9202", order)).await),
        -9
    );
    assert_eq!(
        error(&send(&ctx, "prepare", &call).await),
        -9,
        "repeated prepare"
    );

    // A newer Prepare replaces an abandoned one; the old one can no longer complete.
    let order = ctx.order(user, "click", "monthly").await;
    let first = Call::prepare("9301", order);
    let first_id = send(&ctx, "prepare", &first).await["merchant_prepare_id"]
        .as_i64()
        .unwrap();
    let second = Call::prepare("9302", order);
    let second_id = send(&ctx, "prepare", &second).await["merchant_prepare_id"]
        .as_i64()
        .unwrap();
    assert_ne!(first_id, second_id);
    assert_eq!(
        error(&send(&ctx, "complete", &first.complete(first_id)).await),
        -9
    );
    assert_eq!(
        error(&send(&ctx, "complete", &second.complete(second_id)).await),
        0
    );

    // -4: the order is paid; Prepare or Complete of another attempt, or a failure report for
    // the attempt that paid.
    let r = send(&ctx, "prepare", &Call::prepare("9303", order)).await;
    assert_eq!(error(&r), -4);
    assert_eq!(r["error_note"], "Already paid");
    let late = Call {
        error: "-1".to_owned(),
        ..second.complete(second_id)
    };
    assert_eq!(error(&send(&ctx, "complete", &late).await), -4);
    assert_eq!(ctx.order_status(order).await, "paid");
    assert_eq!(ctx.billing.plan(user).await.unwrap(), Plan::Pro);
    // A non-numeric `error` field is a malformed request.
    let garbage = Call {
        error: "x".to_owned(),
        ..second.complete(second_id)
    };
    assert_eq!(error(&send(&ctx, "complete", &garbage).await), -8);
}

#[tokio::test]
async fn disabled_click_answers_503() {
    let mut config = common::config();
    config.click = None;
    let ctx = common::setup_with(config).await;
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/webhooks/click/prepare")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::empty())
        .unwrap();
    assert_eq!(ctx.client.send(request).await.status, 503);
}
