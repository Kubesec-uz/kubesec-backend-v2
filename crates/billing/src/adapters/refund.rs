//! Refunds started by an administrator. The refund row is committed before the provider is called;
//! the result is applied through the same code as a refund reported by a webhook.

use platform::outbox::Actor;
use platform::vocab::decode;
use sqlx::PgConnection;
use uuid::Uuid;

use super::db::{PgBilling, Txn, cancel, lock_order, lock_txn};
use crate::app::{OrderDetail, OrderSummary, RefundRequest, RefundSummary, TransactionSummary};
use crate::domain::{OrderStatus, Provider, RefundRefusal, TxnState};

/// The performed transaction of an order, under lock (call after locking the order).
async fn performed_txn(conn: &mut PgConnection, order: Uuid) -> anyhow::Result<Option<Txn>> {
    let id = sqlx::query_scalar!(
        "SELECT id FROM billing.payment_transactions WHERE order_id = $1 AND state = 'performed'",
        order
    )
    .fetch_optional(&mut *conn)
    .await?;
    match id {
        Some(id) => Ok(Some(lock_txn(conn, id).await?)),
        None => Ok(None),
    }
}

async fn provider_of(conn: &mut PgConnection, order: Uuid) -> anyhow::Result<Option<Provider>> {
    sqlx::query_scalar!("SELECT provider FROM billing.orders WHERE id = $1", order)
        .fetch_optional(conn)
        .await?
        .map(|p| decode(&p))
        .transpose()
}

impl PgBilling {
    pub(crate) async fn detail(&self, order: OrderSummary) -> anyhow::Result<OrderDetail> {
        let times = sqlx::query!(
            "SELECT paid_at, cancelled_at, refunded_at FROM billing.orders WHERE id = $1",
            order.id
        )
        .fetch_one(&self.pool)
        .await?;
        let transactions = sqlx::query!(
            "SELECT id, provider_txn_id, state, create_time, perform_time, cancel_time, cancel_reason
             FROM billing.payment_transactions WHERE order_id = $1
             ORDER BY create_time DESC, id DESC",
            order.id
        )
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(|t| {
            Ok(TransactionSummary {
                id: t.id,
                provider_txn_id: t.provider_txn_id,
                state: decode(&t.state)?,
                created_at: t.create_time,
                performed_at: t.perform_time,
                cancelled_at: t.cancel_time,
                cancel_reason: t.cancel_reason,
            })
        })
        .collect::<anyhow::Result<_>>()?;
        let refunds = sqlx::query!(
            "SELECT id, status, reason, requested_by, created_at, finished_at, failure
             FROM billing.refunds WHERE order_id = $1 ORDER BY created_at DESC, id DESC",
            order.id
        )
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(|r| {
            Ok(RefundSummary {
                id: r.id,
                status: decode(&r.status)?,
                reason: r.reason,
                requested_by: r.requested_by,
                created_at: r.created_at,
                finished_at: r.finished_at,
                // Rows from before D-217 hold the provider's words.
                failure: r.failure.map(|f| f.parse().unwrap_or(RefundRefusal::Other)),
            })
        })
        .collect::<anyhow::Result<_>>()?;
        Ok(OrderDetail {
            order,
            paid_at: times.paid_at,
            cancelled_at: times.cancelled_at,
            refunded_at: times.refunded_at,
            transactions,
            refunds,
        })
    }

    pub(crate) async fn register_refund(
        &self,
        order: Uuid,
        admin: Uuid,
        reason: &str,
    ) -> anyhow::Result<Option<RefundRequest>> {
        let mut tx = self.begin().await?;
        let Some(provider) = provider_of(&mut tx, order).await? else {
            return Ok(None);
        };
        let order = lock_order(&mut tx, order, provider)
            .await?
            .filter(|o| o.status == OrderStatus::Paid);
        let Some(order) = order else {
            return Ok(None);
        };
        let Some(txn) = performed_txn(&mut tx, order.id).await? else {
            return Ok(None);
        };
        let open = sqlx::query_scalar!(
            "SELECT id FROM billing.refunds WHERE order_id = $1 AND status = 'requested'",
            order.id
        )
        .fetch_optional(&mut *tx)
        .await?;
        let id = match open {
            Some(id) => id,
            None => {
                let id = Uuid::now_v7();
                sqlx::query!(
                    "INSERT INTO billing.refunds (id, order_id, amount_tiyin, reason, requested_by)
                     VALUES ($1, $2, $3, $4, $5)",
                    id,
                    order.id,
                    txn.amount_tiyin,
                    reason,
                    admin
                )
                .execute(&mut *tx)
                .await?;
                id
            }
        };
        tx.commit().await?;
        Ok(Some(RefundRequest {
            id,
            provider,
            provider_txn_id: txn.provider_txn_id,
            amount_tiyin: txn.amount_tiyin,
        }))
    }

    pub(crate) async fn mark_refund_failed(
        &self,
        refund: Uuid,
        failure: &str,
    ) -> anyhow::Result<()> {
        sqlx::query!(
            "UPDATE billing.refunds SET status = 'failed', failure = $2, finished_at = now()
             WHERE id = $1 AND status = 'requested'",
            refund,
            failure
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

/// Applies a confirmed refund. Nothing changes when a webhook refunded the order meanwhile.
pub(crate) async fn apply_refund(
    conn: &mut PgConnection,
    refund: Uuid,
    admin: Uuid,
) -> anyhow::Result<()> {
    let order_id =
        sqlx::query_scalar!("SELECT order_id FROM billing.refunds WHERE id = $1", refund)
            .fetch_one(&mut *conn)
            .await?;
    let provider = provider_of(conn, order_id).await?;
    let provider = provider.ok_or_else(|| anyhow::anyhow!("refund {refund} has no order"))?;
    let order = lock_order(conn, order_id, provider)
        .await?
        .ok_or_else(|| anyhow::anyhow!("order {order_id} is gone"))?;
    if let Some(txn) = performed_txn(conn, order_id).await? {
        let done = cancel(conn, &txn, &order, None, Actor::User { id: admin }).await?;
        anyhow::ensure!(
            done.state == TxnState::Refunded,
            "refund {refund} had no effect"
        );
    }
    sqlx::query!(
        "UPDATE billing.refunds SET status = 'done', finished_at = now()
         WHERE id = $1 AND status = 'requested'",
        refund
    )
    .execute(conn)
    .await?;
    Ok(())
}
