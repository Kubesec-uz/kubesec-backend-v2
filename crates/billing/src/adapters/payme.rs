//! Payme Merchant API: the JSON-RPC endpoint Payme calls (developer.help.paycom.uz, "Протокол
//! Merchant API" and "Методы Merchant API"). Every answer is HTTP 200 with `result` or `error`;
//! business errors use the documented codes.

use axum::body::Bytes;
use axum::http::{HeaderMap, Method, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use platform::outbox::Actor;
use secrecy::ExposeSecret as _;
use serde::Serialize;
use serde_json::{Value, json};
use subtle::ConstantTimeEq as _;
use uuid::Uuid;

use super::db::{
    NewTxn, Order, PgBilling, Txn, cancel, find_txn, insert_txn, lock_order, lock_txn,
    other_created_txn, payme_statement, perform, to_ms,
};
use crate::config::PaymeConfig;
use crate::domain::{OrderStatus, PAYME_REASON_TIMEOUT, PAYME_TIMEOUT_MS, Provider, TxnState};

/// Name of the account field that carries our order id (set the same name in the Payme cash
/// register settings).
pub const ACCOUNT_FIELD: &str = "order_id";

/// A Payme error: code, localized message and optional `data`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RpcError {
    pub code: i32,
    pub data: Option<Value>,
}

impl RpcError {
    fn new(code: i32) -> Self {
        Self { code, data: None }
    }

    fn with_data(code: i32, data: impl Into<Value>) -> Self {
        Self {
            code,
            data: Some(data.into()),
        }
    }

    fn account() -> Self {
        Self::with_data(ORDER_NOT_FOUND, ACCOUNT_FIELD)
    }

    fn message(&self) -> Value {
        let (ru, uz, en) = match self.code {
            NOT_POST => (
                "Метод запроса не POST",
                "Soʻrov usuli POST emas",
                "Request method is not POST",
            ),
            PARSE_ERROR => (
                "Ошибка парсинга JSON",
                "JSON tahlil xatosi",
                "JSON parse error",
            ),
            INVALID_REQUEST => (
                "Отсутствуют обязательные поля или тип полей не соответствует спецификации",
                "Majburiy maydonlar yoʻq yoki ularning turi notoʻgʻri",
                "Required fields are missing or have the wrong type",
            ),
            METHOD_NOT_FOUND => (
                "Запрашиваемый метод не найден",
                "Soʻralgan usul topilmadi",
                "Method not found",
            ),
            INSUFFICIENT_PRIVILEGE => (
                "Недостаточно привилегий для выполнения метода",
                "Usulni bajarish uchun huquq yetarli emas",
                "Insufficient privileges to perform this method",
            ),
            WRONG_AMOUNT => ("Неверная сумма", "Notoʻgʻri summa", "Incorrect amount"),
            TXN_NOT_FOUND => (
                "Транзакция не найдена",
                "Tranzaksiya topilmadi",
                "Transaction not found",
            ),
            CANNOT_PERFORM => (
                "Невозможно выполнить операцию",
                "Amalni bajarib boʻlmaydi",
                "Unable to perform operation",
            ),
            ORDER_NOT_FOUND => ("Заказ не найден", "Buyurtma topilmadi", "Order not found"),
            ORDER_NOT_PAYABLE => (
                "Заказ нельзя оплатить",
                "Buyurtmani toʻlab boʻlmaydi",
                "Order cannot be paid",
            ),
            _ => ("Системная ошибка", "Tizim xatosi", "System error"),
        };
        json!({ "ru": ru, "uz": uz, "en": en })
    }
}

impl From<anyhow::Error> for RpcError {
    fn from(error: anyhow::Error) -> Self {
        tracing::error!(error = %error, "payme: system error");
        Self::new(SYSTEM_ERROR)
    }
}

impl From<sqlx::Error> for RpcError {
    fn from(error: sqlx::Error) -> Self {
        anyhow::Error::from(error).into()
    }
}

// General errors ("Общие ошибки").
pub(crate) const NOT_POST: i32 = -32300;
pub(crate) const PARSE_ERROR: i32 = -32700;
pub(crate) const INVALID_REQUEST: i32 = -32600;
pub(crate) const METHOD_NOT_FOUND: i32 = -32601;
pub(crate) const INSUFFICIENT_PRIVILEGE: i32 = -32504;
pub(crate) const SYSTEM_ERROR: i32 = -32400;
// Method errors.
pub(crate) const WRONG_AMOUNT: i32 = -31001;
pub(crate) const TXN_NOT_FOUND: i32 = -31003;
pub(crate) const CANNOT_PERFORM: i32 = -31008;
// Account errors: the merchant uses codes from -31050 to -31099 (docs/decisions.md).
pub(crate) const ORDER_NOT_FOUND: i32 = -31050;
pub(crate) const ORDER_NOT_PAYABLE: i32 = -31051;

#[derive(Serialize)]
struct RpcErrorBody {
    code: i32,
    message: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
}

fn reply(id: Value, outcome: Result<Value, RpcError>) -> Response {
    let body = match outcome {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(error) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": RpcErrorBody { code: error.code, message: error.message(), data: error.data },
        }),
    };
    // Always HTTP 200: Payme treats any other status as -32400.
    (
        [(header::CONTENT_TYPE, "application/json; charset=UTF-8")],
        body.to_string(),
    )
        .into_response()
}

fn authorized(headers: &HeaderMap, config: &PaymeConfig) -> bool {
    let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let Some((scheme, encoded)) = value.split_once(' ') else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("basic") {
        return false;
    }
    let Ok(decoded) = STANDARD.decode(encoded.trim()) else {
        return false;
    };
    let expected = format!("{}:{}", config.login, config.key.expose_secret());
    expected.as_bytes().ct_eq(&decoded).into()
}

/// Handles one Payme request. `config` is `None` when Payme is disabled (the caller answers 503
/// before reaching this).
pub(crate) async fn handle(
    db: &PgBilling,
    config: &PaymeConfig,
    method: &Method,
    headers: &HeaderMap,
    body: &Bytes,
) -> Response {
    if method != Method::POST {
        return reply(Value::Null, Err(RpcError::new(NOT_POST)));
    }
    let request: Value = match serde_json::from_slice(body) {
        Ok(value) => value,
        Err(_) => {
            // Without a parsed id there is nothing to echo; still check auth first.
            let code = if authorized(headers, config) {
                PARSE_ERROR
            } else {
                INSUFFICIENT_PRIVILEGE
            };
            return reply(Value::Null, Err(RpcError::new(code)));
        }
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    if !authorized(headers, config) {
        return reply(id, Err(RpcError::new(INSUFFICIENT_PRIVILEGE)));
    }
    let (Some(name), Some(params)) = (
        request.get("method").and_then(Value::as_str),
        request.get("params").filter(|p| p.is_object()),
    ) else {
        return reply(id, Err(RpcError::new(INVALID_REQUEST)));
    };
    let outcome = match name {
        "CheckPerformTransaction" => check_perform(db, params).await,
        "CreateTransaction" => create(db, params).await,
        "PerformTransaction" => perform_transaction(db, params).await,
        "CancelTransaction" => cancel_transaction(db, params).await,
        "CheckTransaction" => check(db, params).await,
        "GetStatement" => statement(db, params).await,
        other => Err(RpcError::with_data(METHOD_NOT_FOUND, other)),
    };
    reply(id, outcome)
}

// --- parameters -------------------------------------------------------------------------------

fn invalid() -> RpcError {
    RpcError::new(INVALID_REQUEST)
}

/// An integer, also when sent as a JSON number with a zero fraction.
fn integer(params: &Value, name: &str) -> Result<i64, RpcError> {
    let value = params.get(name).ok_or_else(invalid)?;
    if let Some(i) = value.as_i64() {
        return Ok(i);
    }
    match value.as_f64() {
        Some(f) if f.fract() == 0.0 && f.abs() < 9.0e15 => Ok(f as i64),
        _ => Err(invalid()),
    }
}

fn text<'a>(params: &'a Value, name: &str) -> Result<&'a str, RpcError> {
    params
        .get(name)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 64)
        .ok_or_else(invalid)
}

fn amount(params: &Value) -> Result<i64, RpcError> {
    let amount = integer(params, "amount")?;
    if amount <= 0 {
        return Err(RpcError::new(WRONG_AMOUNT));
    }
    Ok(amount)
}

/// The order id from `account.order_id`; anything else is an account error (-31050).
fn account_order(params: &Value) -> Result<Uuid, RpcError> {
    let account = params
        .get("account")
        .filter(|a| a.is_object())
        .ok_or_else(invalid)?;
    account
        .get(ACCOUNT_FIELD)
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(RpcError::account)
}

fn payme_actor() -> Actor {
    Actor::Provider {
        name: Provider::Payme.as_str().to_owned(),
    }
}

/// Order checks shared by CheckPerformTransaction and CreateTransaction.
fn payable(order: Option<Order>, amount: i64) -> Result<Order, RpcError> {
    let order = order.ok_or_else(RpcError::account)?;
    if order.status != OrderStatus::Pending {
        return Err(RpcError::with_data(ORDER_NOT_PAYABLE, ACCOUNT_FIELD));
    }
    if order.amount_tiyin != amount {
        return Err(RpcError::new(WRONG_AMOUNT));
    }
    Ok(order)
}

fn ms(at: Option<time::OffsetDateTime>) -> i64 {
    at.map(to_ms).unwrap_or(0)
}

fn expired(txn: &Txn) -> bool {
    let created = txn
        .provider_time_ms
        .unwrap_or_else(|| to_ms(txn.create_time));
    to_ms(time::OffsetDateTime::now_utc()) - created > PAYME_TIMEOUT_MS
}

// --- methods ----------------------------------------------------------------------------------

async fn check_perform(db: &PgBilling, params: &Value) -> Result<Value, RpcError> {
    let amount = amount(params)?;
    let order_id = account_order(params)?;
    let mut tx = db.begin().await?;
    let order = lock_order(&mut tx, order_id, Provider::Payme).await?;
    payable(order, amount)?;
    tx.commit().await?;
    Ok(json!({ "allow": true }))
}

fn created_result(txn: &Txn) -> Value {
    json!({
        "create_time": to_ms(txn.create_time),
        "transaction": txn.id.to_string(),
        "state": txn.state.payme_code(),
    })
}

async fn create(db: &PgBilling, params: &Value) -> Result<Value, RpcError> {
    let payme_id = text(params, "id")?;
    let time = integer(params, "time")?;
    let amount = amount(params)?;
    let order_id = account_order(params)?;
    let mut tx = db.begin().await?;

    if let Some(existing) = find_txn(&mut tx, Provider::Payme, payme_id).await? {
        let order = lock_order(&mut tx, existing.order_id, Provider::Payme)
            .await?
            .ok_or_else(|| anyhow::anyhow!("order of transaction {} missing", existing.id))?;
        let existing = lock_txn(&mut tx, existing.id).await?;
        if existing.state != TxnState::Created {
            return Err(RpcError::new(CANNOT_PERFORM));
        }
        if expired(&existing) {
            cancel(
                &mut tx,
                &existing,
                &order,
                Some(PAYME_REASON_TIMEOUT),
                payme_actor(),
            )
            .await?;
            tx.commit().await?;
            return Err(RpcError::new(CANNOT_PERFORM));
        }
        tx.commit().await?;
        return Ok(created_result(&existing));
    }

    let order = payable(
        lock_order(&mut tx, order_id, Provider::Payme).await?,
        amount,
    )?;
    if other_created_txn(&mut tx, order.id, payme_id)
        .await?
        .is_some()
    {
        // Another Payme transaction is waiting for this order.
        return Err(RpcError::new(CANNOT_PERFORM));
    }
    let txn = insert_txn(
        &mut tx,
        &NewTxn {
            provider: Provider::Payme,
            provider_txn_id: payme_id,
            order: &order,
            provider_time_ms: Some(time),
            click_paydoc_id: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(created_result(&txn))
}

/// Finds a Payme transaction and locks it with its order (order first).
async fn locked(tx: &mut sqlx::PgConnection, payme_id: &str) -> Result<(Txn, Order), RpcError> {
    let found = find_txn(tx, Provider::Payme, payme_id)
        .await?
        .ok_or_else(|| RpcError::new(TXN_NOT_FOUND))?;
    let order = lock_order(tx, found.order_id, Provider::Payme)
        .await?
        .ok_or_else(|| anyhow::anyhow!("order of transaction {} missing", found.id))?;
    let txn = lock_txn(tx, found.id).await?;
    Ok((txn, order))
}

fn performed_result(txn: &Txn) -> Value {
    json!({
        "transaction": txn.id.to_string(),
        "perform_time": ms(txn.perform_time),
        "state": txn.state.payme_code(),
    })
}

async fn perform_transaction(db: &PgBilling, params: &Value) -> Result<Value, RpcError> {
    let payme_id = text(params, "id")?;
    let mut tx = db.begin().await?;
    let (txn, order) = locked(&mut tx, payme_id).await?;
    match txn.state {
        TxnState::Performed => Ok(performed_result(&txn)),
        TxnState::Cancelled | TxnState::Refunded => Err(RpcError::new(CANNOT_PERFORM)),
        TxnState::Created if expired(&txn) => {
            cancel(
                &mut tx,
                &txn,
                &order,
                Some(PAYME_REASON_TIMEOUT),
                payme_actor(),
            )
            .await?;
            tx.commit().await?;
            Err(RpcError::new(CANNOT_PERFORM))
        }
        TxnState::Created => {
            if order.status != OrderStatus::Pending {
                return Err(RpcError::new(CANNOT_PERFORM));
            }
            let done = perform(&mut tx, &txn, &order, payme_actor()).await?;
            tx.commit().await?;
            Ok(performed_result(&done))
        }
    }
}

fn cancelled_result(txn: &Txn) -> Value {
    json!({
        "transaction": txn.id.to_string(),
        "cancel_time": ms(txn.cancel_time),
        "state": txn.state.payme_code(),
    })
}

async fn cancel_transaction(db: &PgBilling, params: &Value) -> Result<Value, RpcError> {
    let payme_id = text(params, "id")?;
    let reason = i32::try_from(integer(params, "reason")?).map_err(|_| invalid())?;
    let mut tx = db.begin().await?;
    let (txn, order) = locked(&mut tx, payme_id).await?;
    // Repeated cancels answer like the first (cancel() leaves cancelled ones unchanged).
    let done = cancel(&mut tx, &txn, &order, Some(reason), payme_actor()).await?;
    tx.commit().await?;
    Ok(cancelled_result(&done))
}

async fn check(db: &PgBilling, params: &Value) -> Result<Value, RpcError> {
    let payme_id = text(params, "id")?;
    let mut conn = db.pool.acquire().await?;
    let txn = find_txn(&mut conn, Provider::Payme, payme_id)
        .await?
        .ok_or_else(|| RpcError::new(TXN_NOT_FOUND))?;
    Ok(json!({
        "create_time": to_ms(txn.create_time),
        "perform_time": ms(txn.perform_time),
        "cancel_time": ms(txn.cancel_time),
        "transaction": txn.id.to_string(),
        "state": txn.state.payme_code(),
        "reason": txn.cancel_reason,
    }))
}

async fn statement(db: &PgBilling, params: &Value) -> Result<Value, RpcError> {
    let from = integer(params, "from")?;
    let to = integer(params, "to")?;
    if from > to {
        return Err(invalid());
    }
    let transactions: Vec<Value> = payme_statement(&db.pool, from, to)
        .await?
        .into_iter()
        .map(|txn| {
            json!({
                "id": txn.provider_txn_id,
                "time": txn.provider_time_ms,
                "amount": txn.amount_tiyin,
                "account": { ACCOUNT_FIELD: txn.order_id.to_string() },
                "create_time": to_ms(txn.create_time),
                "perform_time": ms(txn.perform_time),
                "cancel_time": ms(txn.cancel_time),
                "transaction": txn.id.to_string(),
                "state": txn.state.payme_code(),
                "reason": txn.cancel_reason,
            })
        })
        .collect();
    Ok(json!({ "transactions": transactions }))
}
