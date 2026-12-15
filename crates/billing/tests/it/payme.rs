//! Payme Merchant API: every method, state transition and error code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::common;

use crate::common::{PAYME_KEY, PAYME_LOGIN, PRO_MONTHLY, basic, code, setup};
use axum::http::Method;
use billing::app::BillingQueries as _;
use platform::vocab::Plan;
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

fn now_ms() -> i64 {
    i64::try_from(OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000).unwrap()
}

fn account(order: Uuid) -> Value {
    json!({ "order_id": order.to_string() })
}

fn payme_id() -> String {
    // Payme ids are 24-character strings.
    Uuid::now_v7().simple().to_string()[8..].to_owned()
}

#[tokio::test]
async fn transport_auth_and_general_errors() {
    let ctx = setup().await;
    let auth = basic(PAYME_LOGIN, PAYME_KEY);
    let valid = json!({"id": 1, "method": "CheckTransaction", "params": {"id": "x"}}).to_string();

    // -32300: not POST (still HTTP 200).
    let r = ctx.payme_raw(Method::GET, Some(&auth), "").await;
    assert_eq!(r.status, 200);
    assert_eq!(code(&r.json), Some(-32300));

    // -32504: no, wrong or non-Basic credentials.
    for header in [
        None,
        Some(basic(PAYME_LOGIN, "wrong")),
        Some(basic("other", PAYME_KEY)),
        Some("Bearer abc".to_owned()),
        Some("Basic !!!".to_owned()),
    ] {
        let r = ctx.payme_raw(Method::POST, header.as_deref(), &valid).await;
        assert_eq!(r.status, 200);
        assert_eq!(code(&r.json), Some(-32504), "{header:?}");
        assert_eq!(r.json["id"], 1);
        let message = &r.json["error"]["message"];
        assert!(
            message["ru"].is_string() && message["uz"].is_string() && message["en"].is_string()
        );
    }

    // -32700: not JSON (after auth; unauthenticated garbage is -32504).
    let r = ctx.payme_raw(Method::POST, Some(&auth), "{not json").await;
    assert_eq!(code(&r.json), Some(-32700));
    let r = ctx.payme_raw(Method::POST, None, "{not json").await;
    assert_eq!(code(&r.json), Some(-32504));

    // -32600: missing method or params, or params of the wrong type.
    for body in [
        json!({"id": 2, "params": {}}),
        json!({"id": 2, "method": "CheckTransaction"}),
        json!({"id": 2, "method": "CheckTransaction", "params": []}),
        json!({"id": 2, "method": "CheckTransaction", "params": {"id": 5}}),
        json!({"id": 2, "method": "CheckPerformTransaction", "params": {"amount": "x", "account": {}}}),
        json!({"id": 2, "method": "CheckPerformTransaction", "params": {"amount": 100}}),
        json!({"id": 2, "method": "GetStatement", "params": {"from": 10, "to": 1}}),
    ] {
        let r = ctx
            .payme_raw(Method::POST, Some(&auth), &body.to_string())
            .await;
        assert_eq!(code(&r.json), Some(-32600), "{body}");
        assert_eq!(r.json["id"], 2);
    }

    // -32601: unknown method, named in `data`.
    let r = ctx.payme("ChangePassword", json!({})).await;
    assert_eq!(code(&r), Some(-32601));
    assert_eq!(r["error"]["data"], "ChangePassword");
}

#[tokio::test]
async fn check_perform_transaction() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let order = ctx.order(user, "payme", "monthly").await;

    let ok = ctx
        .payme(
            "CheckPerformTransaction",
            json!({"amount": PRO_MONTHLY, "account": account(order)}),
        )
        .await;
    assert_eq!(ok["result"], json!({"allow": true}));
    // A float amount with no fraction is accepted.
    let ok = ctx
        .payme(
            "CheckPerformTransaction",
            json!({"amount": 100000.0, "account": account(order)}),
        )
        .await;
    assert_eq!(ok["result"]["allow"], true);

    // -31001: wrong or non-positive amount.
    for amount in [json!(PRO_MONTHLY - 1), json!(0), json!(-5)] {
        let r = ctx
            .payme(
                "CheckPerformTransaction",
                json!({"amount": amount, "account": account(order)}),
            )
            .await;
        assert_eq!(code(&r), Some(-31001), "{amount}");
    }

    // -31050: unknown, malformed or missing order id, or an order for Click.
    let click_order = ctx.order(user, "click", "monthly").await;
    for acc in [
        account(Uuid::now_v7()),
        json!({"order_id": "123"}),
        json!({"phone": "998901234567"}),
        account(click_order),
    ] {
        let r = ctx
            .payme(
                "CheckPerformTransaction",
                json!({"amount": PRO_MONTHLY, "account": acc}),
            )
            .await;
        assert_eq!(code(&r), Some(-31050), "{acc}");
        assert_eq!(r["error"]["data"], "order_id");
    }
}

#[tokio::test]
async fn create_perform_check_and_statement() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let order = ctx.order(user, "payme", "monthly").await;
    let id = payme_id();
    let time = now_ms();
    let params = json!({"id": id, "time": time, "amount": PRO_MONTHLY, "account": account(order)});

    // CreateTransaction → state 1; a repeat answers exactly the same.
    let created = ctx.payme("CreateTransaction", params.clone()).await;
    let result = created["result"].clone();
    assert_eq!(result["state"], 1);
    assert!(result["create_time"].as_i64().unwrap() >= time - 1000);
    assert!(Uuid::parse_str(result["transaction"].as_str().unwrap()).is_ok());
    assert_eq!(
        ctx.payme("CreateTransaction", params.clone()).await["result"],
        result
    );

    let checked = ctx.payme("CheckTransaction", json!({"id": id})).await;
    assert_eq!(
        checked["result"],
        json!({"create_time": result["create_time"], "perform_time": 0, "cancel_time": 0,
               "transaction": result["transaction"], "state": 1, "reason": null})
    );

    // -31008: another Payme transaction for an order that is waiting for payment.
    let other = ctx
        .payme(
            "CreateTransaction",
            json!({"id": payme_id(), "time": now_ms(), "amount": PRO_MONTHLY, "account": account(order)}),
        )
        .await;
    assert_eq!(code(&other), Some(-31008));
    // -31001 / -31050 also apply to CreateTransaction.
    let wrong = ctx
        .payme(
            "CreateTransaction",
            json!({"id": payme_id(), "time": now_ms(), "amount": 1, "account": account(order)}),
        )
        .await;
    assert_eq!(code(&wrong), Some(-31001));
    let missing = ctx
        .payme(
            "CreateTransaction",
            json!({"id": payme_id(), "time": now_ms(), "amount": PRO_MONTHLY, "account": account(Uuid::now_v7())}),
        )
        .await;
    assert_eq!(code(&missing), Some(-31050));
    assert_eq!(ctx.order_status(order).await, "pending");
    assert_eq!(ctx.billing.plan(user).await.unwrap(), Plan::Free);

    // PerformTransaction → state 2, order paid, access granted; a repeat answers the same.
    let performed = ctx.payme("PerformTransaction", json!({"id": id})).await;
    let done = performed["result"].clone();
    assert_eq!(done["state"], 2);
    assert_eq!(done["transaction"], result["transaction"]);
    assert!(done["perform_time"].as_i64().unwrap() > 0);
    assert_eq!(
        ctx.payme("PerformTransaction", json!({"id": id})).await["result"],
        done
    );
    assert_eq!(ctx.order_status(order).await, "paid");
    assert_eq!(ctx.billing.plan(user).await.unwrap(), Plan::Pro);
    let sub = ctx.subscription(user).await;
    assert_eq!(sub["plan"], "pro");
    assert_eq!(sub["status"], "active");
    assert_eq!(sub["period"], "monthly");
    assert_eq!(sub["priceTiyin"], PRO_MONTHLY);
    let succeeded = ctx.events("payment.succeeded").await;
    assert_eq!(succeeded.len(), 1, "emitted once");
    assert_eq!(succeeded[0]["orderId"], json!(order));
    assert_eq!(succeeded[0]["amountTiyin"], PRO_MONTHLY);
    assert_eq!(succeeded[0]["provider"], "payme");
    let changed = ctx.events("subscription.changed").await;
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0]["plan"], "pro");

    // After payment: CheckTransaction shows state 2; the order is no longer payable (-31051);
    // CreateTransaction with the performed id is -31008.
    let checked = ctx.payme("CheckTransaction", json!({"id": id})).await;
    assert_eq!(checked["result"]["state"], 2);
    assert_eq!(checked["result"]["perform_time"], done["perform_time"]);
    let again = ctx
        .payme(
            "CheckPerformTransaction",
            json!({"amount": PRO_MONTHLY, "account": account(order)}),
        )
        .await;
    assert_eq!(code(&again), Some(-31051));
    assert_eq!(again["error"]["data"], "order_id");
    let new_create = ctx
        .payme(
            "CreateTransaction",
            json!({"id": payme_id(), "time": now_ms(), "amount": PRO_MONTHLY, "account": account(order)}),
        )
        .await;
    assert_eq!(code(&new_create), Some(-31051));
    assert_eq!(
        code(&ctx.payme("CreateTransaction", params).await),
        Some(-31008)
    );

    // GetStatement: by Payme creation time, inclusive, oldest first.
    let statement = ctx
        .payme("GetStatement", json!({"from": time, "to": time}))
        .await;
    let list = statement["result"]["transactions"].as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(
        list[0],
        json!({"id": id, "time": time, "amount": PRO_MONTHLY, "account": account(order),
               "create_time": result["create_time"], "perform_time": done["perform_time"],
               "cancel_time": 0, "transaction": result["transaction"], "state": 2, "reason": null})
    );
    let empty = ctx
        .payme("GetStatement", json!({"from": time + 1, "to": time + 10}))
        .await;
    assert_eq!(empty["result"], json!({"transactions": []}));
}

#[tokio::test]
async fn cancel_before_and_after_perform() {
    let ctx = setup().await;
    let user = Uuid::now_v7();

    // Unknown transaction: -31003 for every method that takes an id.
    for method in ["PerformTransaction", "CheckTransaction"] {
        let r = ctx.payme(method, json!({"id": payme_id()})).await;
        assert_eq!(code(&r), Some(-31003), "{method}");
    }
    let r = ctx
        .payme("CancelTransaction", json!({"id": payme_id(), "reason": 1}))
        .await;
    assert_eq!(code(&r), Some(-31003));

    // Created → cancelled (-1): the order is cancelled; repeats answer the same.
    let first = ctx.order(user, "payme", "monthly").await;
    let a = payme_id();
    ctx.payme(
        "CreateTransaction",
        json!({"id": a, "time": now_ms(), "amount": PRO_MONTHLY, "account": account(first)}),
    )
    .await;
    let cancelled = ctx
        .payme("CancelTransaction", json!({"id": a, "reason": 3}))
        .await;
    let c = cancelled["result"].clone();
    assert_eq!(c["state"], -1);
    assert!(c["cancel_time"].as_i64().unwrap() > 0);
    assert_eq!(
        ctx.payme("CancelTransaction", json!({"id": a, "reason": 3}))
            .await["result"],
        c
    );
    assert_eq!(ctx.order_status(first).await, "cancelled");
    let check = ctx.payme("CheckTransaction", json!({"id": a})).await;
    assert_eq!(check["result"]["state"], -1);
    assert_eq!(check["result"]["reason"], 3);
    assert_eq!(check["result"]["perform_time"], 0);
    // A cancelled transaction cannot be performed.
    assert_eq!(
        code(&ctx.payme("PerformTransaction", json!({"id": a})).await),
        Some(-31008)
    );

    // Performed → cancelled after perform (-2): refund, access removed.
    let second = ctx.order(user, "payme", "monthly").await;
    let b = payme_id();
    ctx.payme(
        "CreateTransaction",
        json!({"id": b, "time": now_ms(), "amount": PRO_MONTHLY, "account": account(second)}),
    )
    .await;
    ctx.payme("PerformTransaction", json!({"id": b})).await;
    assert_eq!(ctx.billing.plan(user).await.unwrap(), Plan::Pro);
    let refunded = ctx
        .payme("CancelTransaction", json!({"id": b, "reason": 5}))
        .await;
    let rr = refunded["result"].clone();
    assert_eq!(rr["state"], -2);
    assert_eq!(
        ctx.payme("CancelTransaction", json!({"id": b, "reason": 5}))
            .await["result"],
        rr
    );
    assert_eq!(ctx.order_status(second).await, "refunded");
    assert_eq!(ctx.billing.plan(user).await.unwrap(), Plan::Free);
    let sub = ctx.subscription(user).await;
    assert_eq!(sub["status"], "none");
    assert_eq!(sub["plan"], "free");
    let refunds = ctx.events("payment.refunded").await;
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0]["orderId"], json!(second));
    let changes = ctx.events("subscription.changed").await;
    assert_eq!(changes.last().unwrap()["plan"], "free");
    assert_eq!(changes.last().unwrap()["currentPeriodEnd"], Value::Null);
    let check = ctx.payme("CheckTransaction", json!({"id": b})).await;
    assert_eq!(check["result"]["state"], -2);
    assert_eq!(check["result"]["reason"], 5);
    assert!(check["result"]["perform_time"].as_i64().unwrap() > 0);
    assert_eq!(
        code(&ctx.payme("PerformTransaction", json!({"id": b})).await),
        Some(-31008)
    );
}

#[tokio::test]
async fn unperformed_transactions_time_out_after_12_hours() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    let old = now_ms() - 43_200_000 - 60_000;

    // PerformTransaction on an expired transaction: -31008, cancelled with reason 4.
    let order = ctx.order(user, "payme", "monthly").await;
    let id = payme_id();
    let created = ctx
        .payme(
            "CreateTransaction",
            json!({"id": id, "time": old, "amount": PRO_MONTHLY, "account": account(order)}),
        )
        .await;
    assert_eq!(created["result"]["state"], 1);
    assert_eq!(
        code(&ctx.payme("PerformTransaction", json!({"id": id})).await),
        Some(-31008)
    );
    let check = ctx.payme("CheckTransaction", json!({"id": id})).await;
    assert_eq!(check["result"]["state"], -1);
    assert_eq!(check["result"]["reason"], 4);
    assert_eq!(ctx.order_status(order).await, "cancelled");
    assert_eq!(ctx.billing.plan(user).await.unwrap(), Plan::Free);

    // A repeated CreateTransaction for an expired transaction: same result.
    let order = ctx.order(user, "payme", "monthly").await;
    let id = payme_id();
    let params = json!({"id": id, "time": old, "amount": PRO_MONTHLY, "account": account(order)});
    ctx.payme("CreateTransaction", params.clone()).await;
    assert_eq!(
        code(&ctx.payme("CreateTransaction", params).await),
        Some(-31008)
    );
    let check = ctx.payme("CheckTransaction", json!({"id": id})).await;
    assert_eq!(check["result"]["state"], -1);
    assert_eq!(check["result"]["reason"], 4);
}

#[tokio::test]
async fn paid_periods_add_up() {
    let ctx = setup().await;
    let user = Uuid::now_v7();
    for _ in 0..2 {
        let order = ctx.order(user, "payme", "monthly").await;
        let id = payme_id();
        ctx.payme(
            "CreateTransaction",
            json!({"id": id, "time": now_ms(), "amount": PRO_MONTHLY, "account": account(order)}),
        )
        .await;
        assert_eq!(
            ctx.payme("PerformTransaction", json!({"id": id})).await["result"]["state"],
            2
        );
    }
    let sub = ctx.subscription(user).await;
    let end = OffsetDateTime::parse(
        sub["currentPeriodEnd"].as_str().unwrap(),
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    let days = (end - OffsetDateTime::now_utc()).whole_days();
    assert!(
        (55..=62).contains(&days),
        "two months ahead, got {days} days"
    );
}

#[tokio::test]
async fn disabled_payme_answers_503() {
    let mut config = common::config();
    config.payme = None;
    let ctx = common::setup_with(config).await;
    let r = ctx
        .payme_raw(Method::POST, Some(&basic(PAYME_LOGIN, PAYME_KEY)), "{}")
        .await;
    assert_eq!(r.status, 503);
}
