//! PostgreSQL access to the `billing` schema: plans, orders, provider transactions and the
//! subscription derived from paid orders. Every state change runs in one transaction that locks
//! the order first, then its transactions.

use platform::outbox::{Actor, enqueue};
use platform::vocab::{Plan, decode};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::SCHEMA;
use crate::app::{BillingQueries, PaymentRefunded, PaymentSucceeded, SubscriptionChanged};
use crate::domain::{
    Derived, OrderStatus, PaidOrder, Period, Provider, TxnState, effective_plan, replay,
};

/// Billing storage.
#[derive(Debug, Clone)]
pub struct PgBilling {
    pub(crate) pool: PgPool,
}

/// A plan with its prices.
#[derive(Debug, Clone)]
pub(crate) struct PlanRow {
    pub code: String,
    pub name: String,
    pub features: Vec<String>,
    pub prices: Vec<(Period, i64)>,
}

/// An order.
#[derive(Debug, Clone)]
pub(crate) struct Order {
    pub id: Uuid,
    pub user_id: Uuid,
    pub plan: Plan,
    pub period: Period,
    pub provider: Provider,
    pub amount_tiyin: i64,
    pub status: OrderStatus,
    pub created_at: OffsetDateTime,
    pub paid_at: Option<OffsetDateTime>,
}

struct OrderRow {
    id: Uuid,
    user_id: Uuid,
    plan: String,
    period: String,
    provider: String,
    amount_tiyin: i64,
    status: String,
    created_at: OffsetDateTime,
    paid_at: Option<OffsetDateTime>,
}

impl TryFrom<OrderRow> for Order {
    type Error = anyhow::Error;
    fn try_from(r: OrderRow) -> anyhow::Result<Self> {
        Ok(Self {
            id: r.id,
            user_id: r.user_id,
            plan: decode(&r.plan)?,
            period: decode(&r.period)?,
            provider: decode(&r.provider)?,
            amount_tiyin: r.amount_tiyin,
            status: decode(&r.status)?,
            created_at: r.created_at,
            paid_at: r.paid_at,
        })
    }
}

/// A provider transaction.
#[derive(Debug, Clone)]
pub(crate) struct Txn {
    pub id: Uuid,
    pub provider_txn_id: String,
    pub order_id: Uuid,
    pub amount_tiyin: i64,
    pub state: TxnState,
    pub provider_time_ms: Option<i64>,
    pub create_time: OffsetDateTime,
    pub perform_time: Option<OffsetDateTime>,
    pub cancel_time: Option<OffsetDateTime>,
    pub cancel_reason: Option<i32>,
    pub click_prepare_id: Option<i64>,
}

struct TxnRow {
    id: Uuid,
    provider_txn_id: String,
    order_id: Uuid,
    amount_tiyin: i64,
    state: String,
    provider_time_ms: Option<i64>,
    create_time: OffsetDateTime,
    perform_time: Option<OffsetDateTime>,
    cancel_time: Option<OffsetDateTime>,
    cancel_reason: Option<i32>,
    click_prepare_id: Option<i64>,
}

impl TryFrom<TxnRow> for Txn {
    type Error = anyhow::Error;
    fn try_from(r: TxnRow) -> anyhow::Result<Self> {
        Ok(Self {
            id: r.id,
            provider_txn_id: r.provider_txn_id,
            order_id: r.order_id,
            amount_tiyin: r.amount_tiyin,
            state: decode(&r.state)?,
            provider_time_ms: r.provider_time_ms,
            create_time: r.create_time,
            perform_time: r.perform_time,
            cancel_time: r.cancel_time,
            cancel_reason: r.cancel_reason,
            click_prepare_id: r.click_prepare_id,
        })
    }
}

/// A new provider transaction.
#[derive(Debug, Clone)]
pub(crate) struct NewTxn<'a> {
    pub provider: Provider,
    pub provider_txn_id: &'a str,
    pub order: &'a Order,
    pub provider_time_ms: Option<i64>,
    pub click_paydoc_id: Option<i64>,
}

/// The current time with millisecond precision (Payme timestamps are milliseconds; storing the
/// same precision makes repeated answers identical).
pub(crate) fn now_ms() -> OffsetDateTime {
    let now = OffsetDateTime::now_utc();
    now.replace_nanosecond(now.nanosecond() / 1_000_000 * 1_000_000)
        .unwrap_or(now)
}

/// Milliseconds since the Unix epoch.
pub(crate) fn to_ms(at: OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX)
}

impl PgBilling {
    /// Storage over the shared pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub(crate) async fn plans(&self) -> anyhow::Result<Vec<PlanRow>> {
        let plans =
            sqlx::query!("SELECT code, name, features FROM billing.plans ORDER BY position, code")
                .fetch_all(&self.pool)
                .await?;
        let prices = sqlx::query!(
            "SELECT plan, period, amount_tiyin FROM billing.plan_prices ORDER BY plan, period"
        )
        .fetch_all(&self.pool)
        .await?;
        plans
            .into_iter()
            .map(|p| {
                let mut own = Vec::new();
                for price in prices.iter().filter(|price| price.plan == p.code) {
                    own.push((decode::<Period>(&price.period)?, price.amount_tiyin));
                }
                Ok(PlanRow {
                    code: p.code,
                    name: p.name,
                    features: p.features,
                    prices: own,
                })
            })
            .collect()
    }

    pub(crate) async fn price(&self, plan: Plan, period: Period) -> anyhow::Result<Option<i64>> {
        Ok(sqlx::query_scalar!(
            "SELECT amount_tiyin FROM billing.plan_prices WHERE plan = $1 AND period = $2",
            plan.as_str(),
            period.as_str()
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Creates an order, or returns the caller's existing order for the same idempotency key.
    /// The flag is `true` when the order is new.
    pub(crate) async fn create_order(
        &self,
        user: Uuid,
        key: &str,
        plan: Plan,
        period: Period,
        provider: Provider,
        amount_tiyin: i64,
    ) -> anyhow::Result<(Order, bool)> {
        let inserted = sqlx::query_scalar!(
            r#"
            INSERT INTO billing.orders (id, user_id, plan, period, provider, amount_tiyin, idempotency_key)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            ON CONFLICT (user_id, idempotency_key) DO NOTHING
            RETURNING id
            "#,
            Uuid::now_v7(),
            user,
            plan.as_str(),
            period.as_str(),
            provider.as_str(),
            amount_tiyin,
            key
        )
        .fetch_optional(&self.pool)
        .await?;
        let row = sqlx::query_as!(
            OrderRow,
            r#"
            SELECT id, user_id, plan, period, provider, amount_tiyin, status, created_at, paid_at
            FROM billing.orders WHERE user_id = $1 AND idempotency_key = $2
            "#,
            user,
            key
        )
        .fetch_one(&self.pool)
        .await?;
        Ok((row.try_into()?, inserted.is_some()))
    }

    pub(crate) async fn orders_of(&self, user: Uuid) -> anyhow::Result<Vec<Order>> {
        sqlx::query_as!(
            OrderRow,
            r#"
            SELECT id, user_id, plan, period, provider, amount_tiyin, status, created_at, paid_at
            FROM billing.orders WHERE user_id = $1 ORDER BY created_at DESC, id DESC LIMIT 100
            "#,
            user
        )
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(Order::try_from)
        .collect()
    }

    pub(crate) async fn subscription(&self, user: Uuid) -> anyhow::Result<Option<Derived>> {
        let row = sqlx::query!(
            "SELECT plan, period, current_period_end FROM billing.subscriptions WHERE user_id = $1",
            user
        )
        .fetch_optional(&self.pool)
        .await?;
        row.map(|r| {
            Ok(Derived {
                plan: decode(&r.plan)?,
                period: decode(&r.period)?,
                current_period_end: r.current_period_end,
            })
        })
        .transpose()
    }

    pub(crate) async fn begin(&self) -> anyhow::Result<Transaction<'static, Postgres>> {
        Ok(self.pool.begin().await?)
    }
}

/// Locks an order of `provider` (orders are tied to the provider chosen at checkout).
pub(crate) async fn lock_order(
    conn: &mut PgConnection,
    id: Uuid,
    provider: Provider,
) -> anyhow::Result<Option<Order>> {
    sqlx::query_as!(
        OrderRow,
        r#"
        SELECT id, user_id, plan, period, provider, amount_tiyin, status, created_at, paid_at
        FROM billing.orders WHERE id = $1 AND provider = $2 FOR UPDATE
        "#,
        id,
        provider.as_str()
    )
    .fetch_optional(&mut *conn)
    .await?
    .map(Order::try_from)
    .transpose()
}

/// A transaction by the provider's id, without locking (to find its order first).
pub(crate) async fn find_txn(
    conn: &mut PgConnection,
    provider: Provider,
    provider_txn_id: &str,
) -> anyhow::Result<Option<Txn>> {
    sqlx::query_as!(
        TxnRow,
        r#"
        SELECT id, provider_txn_id, order_id, amount_tiyin, state, provider_time_ms, create_time,
               perform_time, cancel_time, cancel_reason, click_prepare_id
        FROM billing.payment_transactions WHERE provider = $1 AND provider_txn_id = $2
        "#,
        provider.as_str(),
        provider_txn_id
    )
    .fetch_optional(&mut *conn)
    .await?
    .map(Txn::try_from)
    .transpose()
}

/// Re-reads a transaction under lock (call after locking its order).
pub(crate) async fn lock_txn(conn: &mut PgConnection, id: Uuid) -> anyhow::Result<Txn> {
    sqlx::query_as!(
        TxnRow,
        r#"
        SELECT id, provider_txn_id, order_id, amount_tiyin, state, provider_time_ms, create_time,
               perform_time, cancel_time, cancel_reason, click_prepare_id
        FROM billing.payment_transactions WHERE id = $1 FOR UPDATE
        "#,
        id
    )
    .fetch_one(&mut *conn)
    .await?
    .try_into()
}

/// Locks a Click transaction by `merchant_prepare_id`.
pub(crate) async fn lock_click_txn(
    conn: &mut PgConnection,
    prepare_id: i64,
) -> anyhow::Result<Option<Txn>> {
    sqlx::query_as!(
        TxnRow,
        r#"
        SELECT id, provider_txn_id, order_id, amount_tiyin, state, provider_time_ms, create_time,
               perform_time, cancel_time, cancel_reason, click_prepare_id
        FROM billing.payment_transactions
        WHERE provider = 'click' AND click_prepare_id = $1 FOR UPDATE
        "#,
        prepare_id
    )
    .fetch_optional(&mut *conn)
    .await?
    .map(Txn::try_from)
    .transpose()
}

/// The order's live (created) transaction other than `except`, if any.
pub(crate) async fn other_created_txn(
    conn: &mut PgConnection,
    order: Uuid,
    except_provider_txn_id: &str,
) -> anyhow::Result<Option<Txn>> {
    sqlx::query_as!(
        TxnRow,
        r#"
        SELECT id, provider_txn_id, order_id, amount_tiyin, state, provider_time_ms, create_time,
               perform_time, cancel_time, cancel_reason, click_prepare_id
        FROM billing.payment_transactions
        WHERE order_id = $1 AND state = 'created' AND provider_txn_id <> $2
        FOR UPDATE
        "#,
        order,
        except_provider_txn_id
    )
    .fetch_optional(&mut *conn)
    .await?
    .map(Txn::try_from)
    .transpose()
}

/// Marks an abandoned created transaction cancelled without touching its order (a newer
/// attempt for the same order replaces it).
pub(crate) async fn supersede(conn: &mut PgConnection, txn: &Txn) -> anyhow::Result<()> {
    sqlx::query!(
        r#"
        UPDATE billing.payment_transactions SET state = 'cancelled', cancel_time = $2
        WHERE id = $1 AND state = 'created'
        "#,
        txn.id,
        now_ms()
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Inserts a created transaction.
pub(crate) async fn insert_txn(conn: &mut PgConnection, new: &NewTxn<'_>) -> anyhow::Result<Txn> {
    let prepare_id = match new.provider {
        Provider::Click => Some(
            sqlx::query_scalar!(r#"SELECT nextval('billing.click_prepare_id_seq') AS "id!""#)
                .fetch_one(&mut *conn)
                .await?,
        ),
        Provider::Payme => None,
    };
    sqlx::query_as!(
        TxnRow,
        r#"
        INSERT INTO billing.payment_transactions
            (id, provider, provider_txn_id, order_id, amount_tiyin, provider_time_ms, create_time,
             click_prepare_id, click_paydoc_id)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
        RETURNING id, provider_txn_id, order_id, amount_tiyin, state, provider_time_ms,
                  create_time, perform_time, cancel_time, cancel_reason, click_prepare_id
        "#,
        Uuid::now_v7(),
        new.provider.as_str(),
        new.provider_txn_id,
        new.order.id,
        new.order.amount_tiyin,
        new.provider_time_ms,
        now_ms(),
        prepare_id,
        new.click_paydoc_id
    )
    .fetch_one(&mut *conn)
    .await?
    .try_into()
}

/// Performs a created transaction: the order is paid, the subscription is recomputed and
/// `payment.succeeded` + `subscription.changed` are written to the outbox.
pub(crate) async fn perform(
    conn: &mut PgConnection,
    txn: &Txn,
    order: &Order,
    actor: Actor,
) -> anyhow::Result<Txn> {
    let at = now_ms();
    let updated: Txn = sqlx::query_as!(
        TxnRow,
        r#"
        UPDATE billing.payment_transactions SET state = 'performed', perform_time = $2
        WHERE id = $1 AND state = 'created'
        RETURNING id, provider_txn_id, order_id, amount_tiyin, state, provider_time_ms,
                  create_time, perform_time, cancel_time, cancel_reason, click_prepare_id
        "#,
        txn.id,
        at
    )
    .fetch_one(&mut *conn)
    .await?
    .try_into()?;
    sqlx::query!(
        "UPDATE billing.orders SET status = 'paid', paid_at = $2 WHERE id = $1 AND status = 'pending'",
        order.id,
        at
    )
    .execute(&mut *conn)
    .await?;
    enqueue(
        conn,
        SCHEMA,
        actor.clone(),
        &PaymentSucceeded {
            order_id: order.id,
            user_id: order.user_id,
            plan: order.plan,
            period: order.period,
            amount_tiyin: order.amount_tiyin,
            provider: order.provider,
        },
    )
    .await?;
    recompute_subscription(conn, order.user_id, actor).await?;
    Ok(updated)
}

/// Cancels a transaction. A created one becomes `cancelled` and cancels its order; a performed
/// one becomes `refunded`, refunds its order, recomputes the subscription and writes
/// `payment.refunded`. Returns the updated transaction; other states are returned unchanged.
pub(crate) async fn cancel(
    conn: &mut PgConnection,
    txn: &Txn,
    order: &Order,
    reason: Option<i32>,
    actor: Actor,
) -> anyhow::Result<Txn> {
    let at = now_ms();
    let (next, order_status) = match txn.state {
        TxnState::Created => (TxnState::Cancelled, OrderStatus::Cancelled),
        TxnState::Performed => (TxnState::Refunded, OrderStatus::Refunded),
        TxnState::Cancelled | TxnState::Refunded => return Ok(txn.clone()),
    };
    let updated: Txn = sqlx::query_as!(
        TxnRow,
        r#"
        UPDATE billing.payment_transactions
        SET state = $2, cancel_time = $3, cancel_reason = $4
        WHERE id = $1
        RETURNING id, provider_txn_id, order_id, amount_tiyin, state, provider_time_ms,
                  create_time, perform_time, cancel_time, cancel_reason, click_prepare_id
        "#,
        txn.id,
        next.as_str(),
        at,
        reason
    )
    .fetch_one(&mut *conn)
    .await?
    .try_into()?;
    match order_status {
        OrderStatus::Refunded => {
            sqlx::query!(
                "UPDATE billing.orders SET status = 'refunded', refunded_at = $2 WHERE id = $1 AND status = 'paid'",
                order.id,
                at
            )
            .execute(&mut *conn)
            .await?;
            enqueue(
                conn,
                SCHEMA,
                actor.clone(),
                &PaymentRefunded {
                    order_id: order.id,
                    user_id: order.user_id,
                    amount_tiyin: order.amount_tiyin,
                    provider: order.provider,
                },
            )
            .await?;
            recompute_subscription(conn, order.user_id, actor).await?;
        }
        _ => {
            sqlx::query!(
                "UPDATE billing.orders SET status = 'cancelled', cancelled_at = $2 WHERE id = $1 AND status = 'pending'",
                order.id,
                at
            )
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(updated)
}

/// Rewrites the user's subscription from their paid orders and emits `subscription.changed`.
async fn recompute_subscription(
    conn: &mut PgConnection,
    user: Uuid,
    actor: Actor,
) -> anyhow::Result<()> {
    let rows = sqlx::query!(
        r#"
        SELECT id, plan, period, paid_at AS "paid_at!"
        FROM billing.orders WHERE user_id = $1 AND status = 'paid' ORDER BY paid_at, id
        "#,
        user
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut paid = Vec::with_capacity(rows.len());
    for r in &rows {
        paid.push(PaidOrder {
            paid_at: r.paid_at,
            plan: decode(&r.plan)?,
            period: decode(&r.period)?,
        });
    }
    let derived = replay(&paid);
    match (derived, rows.last()) {
        (Some(d), Some(last)) => {
            sqlx::query!(
                r#"
                INSERT INTO billing.subscriptions (user_id, plan, period, current_period_end, last_order_id)
                VALUES ($1, $2, $3, $4, $5)
                ON CONFLICT (user_id) DO UPDATE SET plan = $2, period = $3,
                    current_period_end = $4, last_order_id = $5, updated_at = now()
                "#,
                user,
                d.plan.as_str(),
                d.period.as_str(),
                d.current_period_end,
                last.id
            )
            .execute(&mut *conn)
            .await?;
        }
        _ => {
            sqlx::query!("DELETE FROM billing.subscriptions WHERE user_id = $1", user)
                .execute(&mut *conn)
                .await?;
        }
    }
    enqueue(
        conn,
        SCHEMA,
        actor,
        &SubscriptionChanged {
            user_id: user,
            plan: effective_plan(derived.as_ref(), OffsetDateTime::now_utc()),
            current_period_end: derived.map(|d| d.current_period_end),
        },
    )
    .await?;
    Ok(())
}

/// Payme transactions created in `[from, to]` (Payme time, ms), oldest first, with their orders.
pub(crate) async fn payme_statement(pool: &PgPool, from: i64, to: i64) -> anyhow::Result<Vec<Txn>> {
    sqlx::query_as!(
        TxnRow,
        r#"
        SELECT id, provider_txn_id, order_id, amount_tiyin, state, provider_time_ms, create_time,
               perform_time, cancel_time, cancel_reason, click_prepare_id
        FROM billing.payment_transactions
        WHERE provider = 'payme' AND provider_time_ms BETWEEN $1 AND $2
        ORDER BY provider_time_ms, id
        "#,
        from,
        to
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(Txn::try_from)
    .collect()
}

#[async_trait::async_trait]
impl BillingQueries for PgBilling {
    async fn plan(&self, user: Uuid) -> anyhow::Result<Plan> {
        Ok(effective_plan(
            self.subscription(user).await?.as_ref(),
            OffsetDateTime::now_utc(),
        ))
    }
}
