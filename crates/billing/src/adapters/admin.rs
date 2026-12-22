//! Billing administration queries.

use platform::vocab::{Plan, decode};
use sqlx::PgConnection;
use uuid::Uuid;

use super::db::PgBilling;
use super::refund::apply_refund;
use crate::app::{BillingAdmin, BillingStats, OrderDetail, OrderSummary, RefundRequest};
use crate::domain::{OrderStatus, RefundRefusal};

struct SummaryRow {
    id: Uuid,
    user_id: Uuid,
    plan: String,
    period: String,
    provider: String,
    amount_tiyin: i64,
    status: String,
    created_at: time::OffsetDateTime,
}

impl SummaryRow {
    fn into_summary(self) -> anyhow::Result<OrderSummary> {
        Ok(OrderSummary {
            id: self.id,
            user_id: self.user_id,
            plan: decode(&self.plan)?,
            period: decode(&self.period)?,
            provider: decode(&self.provider)?,
            amount_tiyin: self.amount_tiyin,
            status: decode(&self.status)?,
            created_at: self.created_at,
        })
    }
}

#[async_trait::async_trait]
impl BillingAdmin for PgBilling {
    async fn orders(
        &self,
        status: Option<OrderStatus>,
        before: Option<Uuid>,
        fetch: i64,
    ) -> anyhow::Result<Vec<OrderSummary>> {
        let rows = sqlx::query_as!(
            SummaryRow,
            r#"
            SELECT id, user_id, plan, period, provider, amount_tiyin, status, created_at
            FROM billing.orders
            WHERE ($1::text IS NULL OR status = $1) AND ($2::uuid IS NULL OR id < $2)
            ORDER BY id DESC
            LIMIT $3
            "#,
            status.map(|s| s.as_str()),
            before,
            fetch
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(SummaryRow::into_summary).collect()
    }

    async fn orders_of(&self, user: Uuid, limit: i64) -> anyhow::Result<Vec<OrderSummary>> {
        let rows = sqlx::query_as!(
            SummaryRow,
            r#"
            SELECT id, user_id, plan, period, provider, amount_tiyin, status, created_at
            FROM billing.orders WHERE user_id = $1
            ORDER BY id DESC
            LIMIT $2
            "#,
            user,
            limit
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(SummaryRow::into_summary).collect()
    }

    async fn stats(&self) -> anyhow::Result<BillingStats> {
        let row = sqlx::query!(
            r#"
            SELECT
              coalesce(sum(amount_tiyin) FILTER (WHERE status = 'paid'), 0)::bigint AS "revenue!",
              coalesce(sum(amount_tiyin) FILTER (
                  WHERE status = 'paid' AND paid_at > now() - interval '30 days'), 0)::bigint
                  AS "revenue_30d!",
              count(*) FILTER (WHERE status = 'cancelled') AS "cancelled!",
              count(*) FILTER (WHERE status = 'refunded') AS "refunded!",
              (SELECT count(*) FROM billing.subscriptions WHERE current_period_end > now())
                  AS "active!"
            FROM billing.orders
            "#
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(BillingStats {
            revenue_tiyin: row.revenue,
            revenue_30d_tiyin: row.revenue_30d,
            active_subscriptions: row.active,
            cancelled: row.cancelled,
            refunded: row.refunded,
        })
    }

    async fn paid_plans(&self, users: &[Uuid]) -> anyhow::Result<Vec<(Uuid, Plan)>> {
        let rows = sqlx::query!(
            "SELECT user_id, plan FROM billing.subscriptions
             WHERE user_id = ANY($1) AND current_period_end > now()",
            users
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| Ok((r.user_id, decode(&r.plan)?)))
            .collect()
    }

    async fn subscribers(&self, plan: Option<Plan>) -> anyhow::Result<Vec<Uuid>> {
        let ids = sqlx::query_scalar!(
            "SELECT user_id FROM billing.subscriptions
             WHERE current_period_end > now() AND ($1::text IS NULL OR plan = $1)",
            plan.map(|p| p.as_str())
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(ids)
    }

    async fn order_detail(&self, id: Uuid) -> anyhow::Result<Option<OrderDetail>> {
        let row = sqlx::query_as!(
            SummaryRow,
            r#"
            SELECT id, user_id, plan, period, provider, amount_tiyin, status, created_at
            FROM billing.orders WHERE id = $1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?;
        match row {
            Some(row) => Ok(Some(self.detail(row.into_summary()?).await?)),
            None => Ok(None),
        }
    }

    async fn begin_refund(
        &self,
        order: Uuid,
        admin: Uuid,
        reason: &str,
    ) -> anyhow::Result<Option<RefundRequest>> {
        self.register_refund(order, admin, reason).await
    }

    async fn fail_refund(&self, refund: Uuid, failure: RefundRefusal) -> anyhow::Result<()> {
        self.mark_refund_failed(refund, failure.as_str()).await
    }

    async fn finish_refund(
        &self,
        conn: &mut PgConnection,
        refund: Uuid,
        admin: Uuid,
    ) -> anyhow::Result<()> {
        apply_refund(conn, refund, admin).await
    }
}
