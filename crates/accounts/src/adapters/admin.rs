//! Account administration queries.

use time::OffsetDateTime;
use uuid::Uuid;

use super::db::{PgAccounts, SummaryRow};
use crate::app::{AccountDetail, AccountsAdmin, ProfileSummary, UserFilter};
use crate::domain::Locale;
use crate::identity::Role;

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
                   invited_at IS NOT NULL AS "invited!", profile_public, created_at
            FROM accounts.profiles
            WHERE ($1::text IS NULL OR display_name ILIKE $1 OR email ILIKE $1)
              AND ($2::text IS NULL OR $2 = CASE WHEN blocked_at IS NOT NULL THEN 'blocked'
                                                WHEN invited_at IS NOT NULL THEN 'invited'
                                                ELSE 'active' END)
              AND ($3::uuid[] IS NULL OR id = ANY($3))
              AND NOT (id = ANY($4))
              AND ($5::timestamptz IS NULL OR (created_at, id) < ($5, $6::uuid))
              AND ($8::text IS NULL OR roles @> ARRAY[$8::text])
              AND NOT ($9 AND blocked_at IS NOT NULL)
            ORDER BY created_at DESC, id DESC
            LIMIT $7
            "#,
            pattern,
            filter.status.map(|s| s.as_str()),
            filter.only.as_deref(),
            &filter.except,
            after.map(|(at, _)| at),
            after.map(|(_, id)| id),
            fetch,
            filter.role.map(|r| r.as_str()),
            filter.without_blocked,
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(SummaryRow::into_summary).collect()
    }

    async fn account(&self, id: Uuid) -> anyhow::Result<Option<AccountDetail>> {
        let Some(row) = sqlx::query!(
            r#"
            SELECT id, display_name, email, locale, profile_public, created_at, headline, city,
                   blocked_at, blocked_reason, invited_at
            FROM accounts.profiles WHERE id = $1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?
        else {
            return Ok(None);
        };
        let profile = SummaryRow {
            id: row.id,
            display_name: row.display_name,
            email: row.email,
            locale: row.locale,
            blocked: row.blocked_at.is_some(),
            invited: row.invited_at.is_some(),
            profile_public: row.profile_public,
            created_at: row.created_at,
        }
        .into_summary()?;
        Ok(Some(AccountDetail {
            profile,
            headline: row.headline,
            city: row.city,
            blocked_reason: row.blocked_reason,
            blocked_at: row.blocked_at,
            invited_at: row.invited_at,
        }))
    }

    async fn add_invited(
        &self,
        conn: &mut sqlx::PgConnection,
        id: Uuid,
        email: &str,
        display_name: &str,
        roles: &[Role],
        locale: Locale,
    ) -> anyhow::Result<bool> {
        let result = sqlx::query!(
            "INSERT INTO accounts.profiles
                 (id, email, display_name, invited_at, roles, roles_at, locale)
             VALUES ($1, $2, $3, now(), $4, clock_timestamp(), $5) ON CONFLICT (id) DO NOTHING",
            id,
            email,
            display_name,
            &Role::names(|role| roles.contains(&role)),
            locale.as_str(),
        )
        .execute(conn)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    async fn set_roles(
        &self,
        conn: &mut sqlx::PgConnection,
        id: Uuid,
        roles: &[Role],
    ) -> anyhow::Result<bool> {
        // `clock_timestamp()`, not the transaction's start: Keycloak changed before this write.
        let result = sqlx::query!(
            "UPDATE accounts.profiles SET roles = $2, roles_at = clock_timestamp() WHERE id = $1",
            id,
            &Role::names(|role| roles.contains(&role)),
        )
        .execute(conn)
        .await?;
        Ok(result.rows_affected() == 1)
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
