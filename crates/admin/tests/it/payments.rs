//! One payment and its refund: order, subscription, refund row and audit entry stay consistent.

use axum::http::{Method, StatusCode};
use billing::app::RefundError;
use billing::domain::RefundRefusal;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::{
    ADMIN_ROLE, Ctx, app, audit_outcomes, cancelled_order, paid_order, profile, setup,
};

/// Order status, refund statuses, number of subscriptions, number of `payment.refunded` events.
type Books = (String, Vec<String>, i64, i64);

fn books_are(order: &str, refunds: &[&str], subscriptions: i64, events: i64) -> Books {
    let refunds = refunds.iter().map(|s| (*s).to_owned()).collect();
    (order.to_owned(), refunds, subscriptions, events)
}

async fn books(pool: &PgPool, order: Uuid) -> Books {
    let status = sqlx::query_scalar("SELECT status FROM billing.orders WHERE id = $1")
        .bind(order)
        .fetch_one(pool)
        .await
        .unwrap();
    let refunds = sqlx::query_scalar("SELECT status FROM billing.refunds ORDER BY created_at")
        .fetch_all(pool)
        .await
        .unwrap();
    let (subscriptions, events) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM billing.subscriptions), \
                (SELECT count(*) FROM billing.outbox WHERE type = 'payment.refunded')",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    (status, refunds, subscriptions, events)
}

fn reason() -> Option<Value> {
    Some(json!({"reason": "xato toʻlov"}))
}

async fn order(ctx: &Ctx) -> (Uuid, String) {
    let user = profile(&ctx.db.pool, "Xaridor", "buyer@example.test").await;
    let order = paid_order(&ctx.db.pool, user, "pro", 100_000).await;
    (order, format!("/api/v1/admin/payments/{order}"))
}

#[tokio::test]
async fn a_payment_is_shown_and_refunded_once() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let (order, uri) = order(&ctx).await;
    let shown = ctx.get(&uri).await;
    assert_eq!(shown.status, StatusCode::OK);
    assert_eq!(shown.json["payment"]["userName"], "Xaridor");
    assert_eq!(shown.json["payment"]["amountTiyin"], 100_000);
    assert_eq!(shown.json["userEmail"], "buyer@example.test");
    assert_eq!(shown.json["refundable"], true);
    assert_eq!(shown.json["transactions"][0]["state"], "performed");
    assert_eq!(shown.json["refunds"], json!([]));

    let refund = format!("{uri}/refund");
    let done = ctx.post(&refund, reason()).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.json);
    assert_eq!(done.json["payment"]["status"], "refunded");
    assert_eq!(done.json["refundable"], false);
    assert_eq!(done.json["transactions"][0]["state"], "refunded");
    assert_eq!(done.json["refunds"][0]["status"], "done");
    let admin = ctx.admin.to_string();
    assert_eq!(done.json["refunds"][0]["requestedBy"], admin);
    assert_eq!(
        books(pool, order).await,
        books_are("refunded", &["done"], 0, 1)
    );
    {
        let calls = ctx.refunds.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].provider_txn_id, format!("payme-{order}"));
        assert_eq!(calls[0].amount_tiyin, 100_000);
    }
    let again = ctx.post(&refund, reason()).await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    assert_eq!(ctx.refunds.calls.lock().unwrap().len(), 1);
    let target = format!("order:{order}");
    assert_eq!(
        audit_outcomes(pool).await,
        [("payment.refund".to_owned(), target, "done".to_owned())]
    );
}

#[tokio::test]
async fn a_refused_refund_changes_nothing_and_can_be_tried_again() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let (order, uri) = order(&ctx).await;
    let refund = format!("{uri}/refund");
    let refused = RefundError::Refused(RefundRefusal::InsufficientFunds);
    *ctx.refunds.next.lock().unwrap() = Some(refused);
    let res = ctx.post(&refund, reason()).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(
        res.json["detail"],
        "Provayder qaytarishni rad etdi: provayderdagi hisobda mablagʻ yetarli emas."
    );
    assert_eq!(
        books(pool, order).await,
        books_are("paid", &["failed"], 1, 0)
    );
    let shown = ctx.get(&uri).await;
    assert_eq!(shown.json["refunds"][0]["failure"], "insufficient-funds");

    let res = ctx.post(&refund, reason()).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        books(pool, order).await,
        books_are("refunded", &["failed", "done"], 0, 1)
    );
    let calls = ctx.refunds.calls.lock().unwrap();
    assert_ne!(calls[0].id, calls[1].id, "a refused refund is over");
}

#[tokio::test]
async fn a_refund_with_an_unknown_outcome_is_finished_with_the_same_id() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let (order, uri) = order(&ctx).await;
    let refund = format!("{uri}/refund");
    let timeout = std::io::Error::other("timed out");
    *ctx.refunds.next.lock().unwrap() = Some(RefundError::Unknown(timeout.into()));
    let res = ctx.post(&refund, reason()).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
    let open = books_are("paid", &["requested"], 1, 0);
    assert_eq!(books(pool, order).await, open);
    let (_, _, outcome) = &audit_outcomes(pool).await[0];
    assert_eq!(outcome, "pending", "somebody has to look");

    // The database fails after the provider confirmed: still open.
    for sql in [
        "CREATE FUNCTION billing.fail() RETURNS trigger LANGUAGE plpgsql AS \
         $$ BEGIN RAISE EXCEPTION 'disk full'; END $$",
        "CREATE TRIGGER fail BEFORE INSERT ON billing.outbox \
         FOR EACH ROW EXECUTE FUNCTION billing.fail()",
    ] {
        sqlx::query(sql).execute(pool).await.unwrap();
    }
    let res = ctx.post(&refund, reason()).await;
    assert_eq!(res.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(books(pool, order).await, open);
    sqlx::query("DROP TRIGGER fail ON billing.outbox")
        .execute(pool)
        .await
        .unwrap();

    let res = ctx.post(&refund, reason()).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        books(pool, order).await,
        books_are("refunded", &["done"], 0, 1)
    );
    let calls = ctx.refunds.calls.lock().unwrap();
    assert_eq!(calls.len(), 3);
    assert!(
        calls.iter().all(|c| c.id == calls[0].id),
        "one refund for the provider"
    );
}

#[tokio::test]
async fn refunds_need_the_sandbox_a_paid_order_and_a_reason() {
    let ctx = setup().await;
    let pool = &ctx.db.pool;
    let (order, uri) = order(&ctx).await;
    let refund = format!("{uri}/refund");
    for bad in [
        json!({"reason": " "}),
        json!({"reason": "x", "amountTiyin": 1}),
    ] {
        let res = ctx.post(&refund, Some(bad.clone())).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    let unknown = format!("/api/v1/admin/payments/{}", Uuid::now_v7());
    assert_eq!(ctx.get(&unknown).await.status, StatusCode::NOT_FOUND);
    let res = ctx.post(&format!("{unknown}/refund"), reason()).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    let other = profile(pool, "Boshqa", "other@example.test").await;
    cancelled_order(pool, other).await;
    let cancelled: Uuid =
        sqlx::query_scalar("SELECT id FROM billing.orders WHERE status = 'cancelled'")
            .fetch_one(pool)
            .await
            .unwrap();
    let uri_of_cancelled = format!("/api/v1/admin/payments/{cancelled}/refund");
    let res = ctx.post(&uri_of_cancelled, reason()).await;
    assert_eq!(res.status, StatusCode::CONFLICT);

    let student = ctx.issuer.token(Uuid::now_v7(), &["student", "support"]);
    for (method, uri) in [(Method::GET, &uri), (Method::POST, &refund)] {
        let res = ctx.client.json(method, uri, Some(&student), reason()).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{uri}");
    }

    let (issuer, client) = app(pool, None, None);
    let token = issuer.token(ctx.admin, &[ADMIN_ROLE]);
    let shown = client.get(&uri, Some(&token)).await;
    assert_eq!(shown.json["refundable"], false);
    let res = client
        .json(Method::POST, &refund, Some(&token), reason())
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "not in sandbox mode");

    assert!(ctx.refunds.calls.lock().unwrap().is_empty());
    assert!(audit_outcomes(pool).await.is_empty());
    assert_eq!(books(pool, order).await, books_are("paid", &[], 1, 0));
}
