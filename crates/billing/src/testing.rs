//! Test helpers (feature `test-support`).
#![allow(clippy::expect_used)]

use sqlx::PgPool;

/// Sets a plan price (prices are business data; tests and seeds set them).
pub async fn set_price(pool: &PgPool, plan: &str, period: &str, amount_tiyin: i64) {
    sqlx::query(
        "INSERT INTO billing.plan_prices (plan, period, amount_tiyin) VALUES ($1, $2, $3) \
         ON CONFLICT (plan, period) DO UPDATE SET amount_tiyin = $3",
    )
    .bind(plan)
    .bind(period)
    .bind(amount_tiyin)
    .execute(pool)
    .await
    .expect("set price");
}
