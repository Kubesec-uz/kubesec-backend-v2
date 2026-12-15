//! Account administration queries.

use time::OffsetDateTime;
use uuid::Uuid;

use super::db::{PgAccounts, SummaryRow};
use crate::app::{AccountsAdmin, ProfileSummary, UserFilter};

/// `%text%` for ILIKE, with `\`, `%` and `_` escaped.
fn like_pattern(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('%');
    for c in text.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

#[async_trait::async_trait]
impl AccountsAdmin for PgAccounts {
    async fn users(
        &self,
        filter: &UserFilter,
        after: Option<(OffsetDateTime, Uuid)>,
        fetch: i64,
    ) -> anyhow::Result<Vec<ProfileSummary>> {
        let pattern = filter.q.as_deref().map(like_pattern);
        let rows = sqlx::query_as!(
            SummaryRow,
            r#"
            SELECT id, display_name, email, locale, blocked_at IS NOT NULL AS "blocked!",
                   profile_public, created_at
            FROM accounts.profiles
            WHERE ($1::text IS NULL OR display_name ILIKE $1 OR email ILIKE $1)
              AND ($2::bool IS NULL OR (blocked_at IS NOT NULL) = $2)
              AND ($3::uuid[] IS NULL OR id = ANY($3))
              AND NOT (id = ANY($4))
              AND ($5::timestamptz IS NULL OR (created_at, id) < ($5, $6::uuid))
            ORDER BY created_at DESC, id DESC
            LIMIT $7
            "#,
            pattern,
            filter.blocked,
            filter.only.as_deref(),
            &filter.except,
            after.map(|(at, _)| at),
            after.map(|(_, id)| id),
            fetch
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(SummaryRow::into_summary).collect()
    }

    async fn user_count(&self) -> anyhow::Result<i64> {
        let count = sqlx::query_scalar!(r#"SELECT count(*) AS "count!" FROM accounts.profiles"#)
            .fetch_one(&self.pool)
            .await?;
        Ok(count)
    }

    async fn signups_by_month(&self, months: i32) -> anyhow::Result<Vec<(String, i64)>> {
        let rows = sqlx::query!(
            r#"
            SELECT to_char(m, 'YYYY-MM') AS "month!",
                   (SELECT count(*) FROM accounts.profiles p
                    WHERE p.created_at >= (m AT TIME ZONE 'UTC')
                      AND p.created_at < ((m + interval '1 month') AT TIME ZONE 'UTC')) AS "count!"
            FROM generate_series(
                date_trunc('month', now() AT TIME ZONE 'UTC') - make_interval(months => $1 - 1),
                date_trunc('month', now() AT TIME ZONE 'UTC'),
                interval '1 month') AS m
            ORDER BY m
            "#,
            months
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| (r.month, r.count)).collect())
    }

    async fn set_blocked(
        &self,
        conn: &mut sqlx::PgConnection,
        id: Uuid,
        reason: Option<&str>,
    ) -> anyhow::Result<bool> {
        let result = sqlx::query!(
            r#"
            UPDATE accounts.profiles
            SET blocked_at = CASE WHEN $2::text IS NULL THEN NULL ELSE coalesce(blocked_at, now()) END,
                blocked_reason = $2,
                updated_at = now()
            WHERE id = $1
            "#,
            id,
            reason
        )
        .execute(conn)
        .await?;
        Ok(result.rows_affected() == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::like_pattern;

    #[test]
    fn like_patterns_escape_wildcards() {
        assert_eq!(like_pattern("ali"), "%ali%");
        assert_eq!(like_pattern("50%_a\\b"), "%50\\%\\_a\\\\b%");
    }
}
