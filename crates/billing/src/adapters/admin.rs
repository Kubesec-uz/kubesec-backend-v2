//! Billing administration queries.

use platform::vocab::{Plan, decode};
use uuid::Uuid;

use super::db::PgBilling;
use crate::app::{BillingAdmin, BillingStats, OrderSummary};
use crate::domain::OrderStatus;

#[async_trait::async_trait]
impl BillingAdmin for PgBilling {
    async fn orders(
        &self,
        status: Option<OrderStatus>,
        before: Option<Uuid>,
        fetch: i64,
    ) -> anyhow::Result<Vec<OrderSummary>> {
        let rows = sqlx::query!(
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
        rows.into_iter()
            .map(|r| {
                Ok(OrderSummary {
                    id: r.id,
                    user_id: r.user_id,
                    plan: decode(&r.plan)?,
                    period: decode(&r.period)?,
                    provider: decode(&r.provider)?,
                    amount_tiyin: r.amount_tiyin,
                    status: decode(&r.status)?,
                    created_at: r.created_at,
                })
            })
            .collect()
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
}
