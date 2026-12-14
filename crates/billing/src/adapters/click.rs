//! Click SHOP API: the Prepare (`action = 0`) and Complete (`action = 1`) callbacks.
//!
//! Click's documentation site could not be read by automated clients, so field names, the
//! signature and the error codes follow Click LLC's reference implementation
//! (`github.com/click-llc/click-integration-php`, commit `1ca66fe`, `BasicPaymentsErrors.php`
//! and `BasicPaymentMethods.php`). See docs/decisions.md D-06 and D-38.

use std::collections::HashMap;

use axum::body::Bytes;
use axum::http::{HeaderMap, header};
use platform::outbox::Actor;
use secrecy::ExposeSecret as _;
use serde::Serialize;
use uuid::Uuid;

use super::db::{
    NewTxn, Order, PgBilling, cancel, find_txn, insert_txn, lock_click_txn, lock_order,
    other_created_txn, perform, supersede,
};
use crate::config::ClickConfig;
use crate::domain::{
    ClickSigned, OrderStatus, Provider, TxnState, click_sign_matches, soums_to_tiyin,
};

/// Click error codes and notes, as in the reference implementation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClickError {
    /// -1 "SIGN CHECK FAILED!"
    SignCheckFailed,
    /// -2 "Incorrect parameter amount"
    IncorrectAmount,
    /// -3 "Action not found"
    ActionNotFound,
    /// -4 "Already paid"
    AlreadyPaid,
    /// -5 "User does not exist" (the order in `merchant_trans_id`)
    UserDoesNotExist,
    /// -6 "Transaction does not exist"
    TransactionDoesNotExist,
    /// -8 "Error in request from click"
    BadRequest,
    /// -9 "Transaction cancelled"
    TransactionCancelled,
}

impl ClickError {
    pub(crate) fn code(self) -> i32 {
        match self {
            Self::SignCheckFailed => -1,
            Self::IncorrectAmount => -2,
            Self::ActionNotFound => -3,
            Self::AlreadyPaid => -4,
            Self::UserDoesNotExist => -5,
            Self::TransactionDoesNotExist => -6,
            Self::BadRequest => -8,
            Self::TransactionCancelled => -9,
        }
    }

    fn note(self) -> &'static str {
        match self {
            Self::SignCheckFailed => "SIGN CHECK FAILED!",
            Self::IncorrectAmount => "Incorrect parameter amount",
            Self::ActionNotFound => "Action not found",
            Self::AlreadyPaid => "Already paid",
            Self::UserDoesNotExist => "User does not exist",
            Self::TransactionDoesNotExist => "Transaction does not exist",
            Self::BadRequest => "Error in request from click",
            Self::TransactionCancelled => "Transaction cancelled",
        }
    }
}

/// Response body of both callbacks.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ClickResponse {
    click_trans_id: String,
    merchant_trans_id: String,
    merchant_prepare_id: Option<i64>,
    merchant_confirm_id: Option<i64>,
    error: i32,
    error_note: String,
}

/// Which callback was called.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Prepare,
    Complete,
}

impl Action {
    fn code(self) -> &'static str {
        match self {
            Self::Prepare => "0",
            Self::Complete => "1",
        }
    }
}

/// Request fields: form-urlencoded (as Click sends them), or a JSON object as the reference
/// also accepts. JSON numbers are kept in their textual form.
fn fields(headers: &HeaderMap, body: &Bytes) -> Option<HashMap<String, String>> {
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    if is_json {
        let object: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(body).ok()?;
        Some(
            object
                .into_iter()
                .map(|(k, v)| {
                    let text = match v {
                        serde_json::Value::String(s) => s,
                        other => other.to_string(),
                    };
                    (k, text)
                })
                .collect(),
        )
    } else {
        serde_urlencoded::from_bytes::<Vec<(String, String)>>(body)
            .ok()
            .map(|pairs| pairs.into_iter().collect())
    }
}

struct Request {
    click_trans_id: String,
    service_id: String,
    click_paydoc_id: String,
    merchant_trans_id: String,
    merchant_prepare_id: Option<String>,
    amount: String,
    action: String,
    error: String,
    sign_time: String,
    sign_string: String,
}

const REQUIRED: [&str; 10] = [
    "click_trans_id",
    "service_id",
    "click_paydoc_id",
    "merchant_trans_id",
    "amount",
    "action",
    "error",
    "error_note",
    "sign_time",
    "sign_string",
];

fn parse(map: &HashMap<String, String>, action: Action) -> Option<Request> {
    if REQUIRED.iter().any(|k| !map.contains_key(*k)) {
        return None;
    }
    let get = |k: &str| map.get(k).cloned().unwrap_or_default();
    let merchant_prepare_id = map.get("merchant_prepare_id").cloned();
    if action == Action::Complete && merchant_prepare_id.is_none() {
        return None;
    }
    Some(Request {
        click_trans_id: get("click_trans_id"),
        service_id: get("service_id"),
        click_paydoc_id: get("click_paydoc_id"),
        merchant_trans_id: get("merchant_trans_id"),
        merchant_prepare_id,
        amount: get("amount"),
        action: get("action"),
        error: get("error"),
        sign_time: get("sign_time"),
        sign_string: get("sign_string"),
    })
}

fn click_actor() -> Actor {
    Actor::Provider {
        name: Provider::Click.as_str().to_owned(),
    }
}

/// Handles one callback. Click errors are answered in the body; only storage failures return
/// `Err` (the caller answers 500 so Click retries).
pub(crate) async fn handle(
    db: &PgBilling,
    config: &ClickConfig,
    action: Action,
    headers: &HeaderMap,
    body: &Bytes,
) -> anyhow::Result<ClickResponse> {
    let map = fields(headers, body).unwrap_or_default();
    let echo = |key: &str| map.get(key).cloned().unwrap_or_default();
    let mut response = ClickResponse {
        click_trans_id: echo("click_trans_id"),
        merchant_trans_id: echo("merchant_trans_id"),
        merchant_prepare_id: None,
        merchant_confirm_id: None,
        error: 0,
        error_note: "Success".to_owned(),
    };
    let outcome = match parse(&map, action) {
        None => Err(ClickError::BadRequest),
        Some(request) => process(db, config, action, &request).await?,
    };
    match outcome {
        Ok(prepare_id) => {
            response.merchant_prepare_id = Some(prepare_id);
            if action == Action::Complete {
                response.merchant_confirm_id = Some(prepare_id);
            }
        }
        Err(error) => {
            response.error = error.code();
            response.error_note = error.note().to_owned();
        }
    }
    Ok(response)
}

async fn process(
    db: &PgBilling,
    config: &ClickConfig,
    action: Action,
    r: &Request,
) -> anyhow::Result<Result<i64, ClickError>> {
    let signed = ClickSigned {
        click_trans_id: &r.click_trans_id,
        service_id: &r.service_id,
        merchant_trans_id: &r.merchant_trans_id,
        // As in the reference: the request's own `action` decides whether the prepare id is
        // signed; a mismatch with the endpoint is reported as -3 below.
        merchant_prepare_id: if r.action == "1" {
            r.merchant_prepare_id.as_deref()
        } else {
            None
        },
        amount: &r.amount,
        action: &r.action,
        sign_time: &r.sign_time,
    };
    if !click_sign_matches(&signed, config.secret_key.expose_secret(), &r.sign_string) {
        return Ok(Err(ClickError::SignCheckFailed));
    }
    if r.action != action.code() {
        return Ok(Err(ClickError::ActionNotFound));
    }
    // A signed request for another service of the same merchant is not ours.
    if r.service_id != config.service_id || r.click_trans_id.is_empty() {
        return Ok(Err(ClickError::BadRequest));
    }
    let Ok(order_id) = Uuid::parse_str(&r.merchant_trans_id) else {
        return Ok(Err(ClickError::UserDoesNotExist));
    };
    let mut tx = db.begin().await?;
    let Some(order) = lock_order(&mut tx, order_id, Provider::Click).await? else {
        return Ok(Err(ClickError::UserDoesNotExist));
    };
    let outcome = match action {
        Action::Prepare => prepare(&mut tx, &order, r).await?,
        Action::Complete => complete(&mut tx, &order, r).await?,
    };
    tx.commit().await?;
    Ok(outcome)
}

/// Amount and order checks in the reference's order: paid (-4), amount (-2), cancelled (-9).
fn order_checks(order: &Order, amount: &str) -> Result<(), ClickError> {
    if order.status == OrderStatus::Paid {
        return Err(ClickError::AlreadyPaid);
    }
    if soums_to_tiyin(amount) != Some(order.amount_tiyin) {
        return Err(ClickError::IncorrectAmount);
    }
    if matches!(order.status, OrderStatus::Cancelled | OrderStatus::Refunded) {
        return Err(ClickError::TransactionCancelled);
    }
    Ok(())
}

async fn prepare(
    tx: &mut sqlx::PgConnection,
    order: &Order,
    r: &Request,
) -> anyhow::Result<Result<i64, ClickError>> {
    // A repeated Prepare for the same Click transaction gets the same answer.
    if let Some(existing) = find_txn(tx, Provider::Click, &r.click_trans_id).await? {
        if existing.order_id != order.id {
            return Ok(Err(ClickError::BadRequest));
        }
        return Ok(match existing.state {
            TxnState::Created => existing.click_prepare_id.ok_or(ClickError::BadRequest),
            TxnState::Performed => Err(ClickError::AlreadyPaid),
            TxnState::Cancelled | TxnState::Refunded => Err(ClickError::TransactionCancelled),
        });
    }
    if let Err(error) = order_checks(order, &r.amount) {
        return Ok(Err(error));
    }
    // A new attempt replaces an abandoned one for the same order.
    if let Some(old) = other_created_txn(tx, order.id, &r.click_trans_id).await? {
        supersede(tx, &old).await?;
    }
    let txn = insert_txn(
        tx,
        &NewTxn {
            provider: Provider::Click,
            provider_txn_id: &r.click_trans_id,
            order,
            provider_time_ms: None,
            click_paydoc_id: r.click_paydoc_id.parse().ok(),
        },
    )
    .await?;
    Ok(txn.click_prepare_id.ok_or(ClickError::BadRequest))
}

async fn complete(
    tx: &mut sqlx::PgConnection,
    order: &Order,
    r: &Request,
) -> anyhow::Result<Result<i64, ClickError>> {
    let prepare_id = r
        .merchant_prepare_id
        .as_deref()
        .and_then(|s| s.parse::<i64>().ok());
    let txn = match prepare_id {
        Some(id) => lock_click_txn(tx, id).await?,
        None => None,
    };
    let Some(txn) = txn.filter(|t| t.order_id == order.id && t.provider_txn_id == r.click_trans_id)
    else {
        return Ok(Err(ClickError::TransactionDoesNotExist));
    };
    let Some(prepare_id) = txn.click_prepare_id else {
        return Ok(Err(ClickError::TransactionDoesNotExist));
    };
    let Ok(click_error) = r.error.trim().parse::<i64>() else {
        return Ok(Err(ClickError::BadRequest));
    };
    // A repeated Complete for a performed transaction gets the same answer.
    if txn.state == TxnState::Performed {
        return Ok(if click_error < 0 {
            Err(ClickError::AlreadyPaid)
        } else {
            Ok(prepare_id)
        });
    }
    if let Err(error) = order_checks(order, &r.amount) {
        return Ok(Err(error));
    }
    if txn.state != TxnState::Created {
        return Ok(Err(ClickError::TransactionCancelled));
    }
    if click_error < 0 {
        // Click reports that the payment failed: the attempt and the order are cancelled.
        cancel(tx, &txn, order, None, click_actor()).await?;
        return Ok(Err(ClickError::TransactionCancelled));
    }
    perform(tx, &txn, order, click_actor()).await?;
    Ok(Ok(prepare_id))
}
