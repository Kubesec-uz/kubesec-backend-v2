//! Storage of the closed beta: since when it runs, its invite codes and their uses.

use platform::codes::{normalise_code, random_code};
use sha2::{Digest as _, Sha256};
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use super::db::PgAccounts;
use crate::app::{
    AccountsAdmin as _, InviteCode, InviteCodeDraft, InviteCodes, InviteUse, SignUpAudit,
};
use crate::domain::{AccountStatus, INVITE_CODE_LEN, Locale};

/// Seconds after which a sign-up that neither ended nor failed was cut off (the process died): its
/// use goes back to the code. The person has no way in then: the e-mail goes out only after the
/// account is stored.
const CUT_OFF_AFTER_SECONDS: i32 = 600;

/// Records whether the closed beta is on, at each start of core-api: returns since when it has
/// been on, or `None` when it is off. Accounts made before that moment keep working.
pub async fn record_invite_only(pool: &PgPool, on: bool) -> anyhow::Result<Option<OffsetDateTime>> {
    if !on {
        sqlx::query!("DELETE FROM accounts.invite_only")
            .execute(pool)
            .await?;
        return Ok(None);
    }
    sqlx::query!("INSERT INTO accounts.invite_only DEFAULT VALUES ON CONFLICT DO NOTHING")
        .execute(pool)
        .await?;
    let since = sqlx::query_scalar!("SELECT since FROM accounts.invite_only")
        .fetch_one(pool)
        .await?;
    Ok(Some(since))
}

/// How a code is stored. It is long and random, so its plain hash cannot be guessed back.
fn hash(code: &str) -> Vec<u8> {
    Sha256::digest(normalise_code(code).as_bytes()).to_vec()
}

/// A use of a code, taken for a sign-up that is under way.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TakenUse {
    /// The use, and its audit entry.
    pub id: Uuid,
    code: Uuid,
}

/// The account of a sign-up.
#[derive(Debug)]
pub(crate) struct SignedUp<'a> {
    pub id: Uuid,
    pub email: &'a str,
    pub display_name: &'a str,
    pub locale: Locale,
}

impl PgAccounts {
    /// Takes one use of `code`; `None` when the code is unknown, used up, expired or revoked. The
    /// row lock on the code makes sign-ups with the same code wait for each other here, so the
    /// last use goes to one of them.
    pub(crate) async fn take_use(
        &self,
        code: &str,
        audit: &dyn SignUpAudit,
    ) -> anyhow::Result<Option<TakenUse>> {
        let mut tx = self.pool.begin().await?;
        let Some(code) = sqlx::query_scalar!(
            "SELECT id FROM accounts.invite_codes WHERE code_hash = $1 FOR UPDATE",
            hash(code)
        )
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok(None);
        };
        let cut_off = sqlx::query_scalar!(
            "UPDATE accounts.invite_uses SET state = 'returned'
             WHERE code_id = $1 AND state = 'pending'
               AND started_at < now() - make_interval(secs => $2::int)
             RETURNING id",
            code,
            CUT_OFF_AFTER_SECONDS,
        )
        .fetch_all(&mut *tx)
        .await?;
        for entry in &cut_off {
            audit.end(&mut tx, *entry, None).await?;
        }
        let taken = sqlx::query!(
            "UPDATE accounts.invite_codes SET used = used - $2 + 1
             WHERE id = $1 AND revoked_at IS NULL AND expires_at > now() AND used - $2 < max_uses",
            code,
            i32::try_from(cut_off.len())?,
        )
        .execute(&mut *tx)
        .await?;
        if taken.rows_affected() == 0 {
            // Nothing is kept, the returned uses neither: the code is of no use to anybody.
            return Ok(None);
        }
        let taken = TakenUse {
            id: Uuid::now_v7(),
            code,
        };
        sqlx::query!(
            "INSERT INTO accounts.invite_uses (id, code_id) VALUES ($1, $2)",
            taken.id,
            taken.code
        )
        .execute(&mut *tx)
        .await?;
        audit.begin(&mut tx, taken.id, taken.code).await?;
        tx.commit().await?;
        Ok(Some(taken))
    }

    /// Gives a use back: no account was made with it.
    pub(crate) async fn return_use(
        &self,
        taken: TakenUse,
        audit: &dyn SignUpAudit,
    ) -> anyhow::Result<()> {
        let mut tx = self.pool.begin().await?;
        // The code first, as `take_use` does: two locks in one order.
        sqlx::query!(
            "SELECT id FROM accounts.invite_codes WHERE id = $1 FOR UPDATE",
            taken.code
        )
        .fetch_one(&mut *tx)
        .await?;
        let returned = sqlx::query!(
            "UPDATE accounts.invite_uses SET state = 'returned' WHERE id = $1 AND state = 'pending'",
            taken.id
        )
        .execute(&mut *tx)
        .await?;
        if returned.rows_affected() == 1 {
            sqlx::query!(
                "UPDATE accounts.invite_codes SET used = used - 1 WHERE id = $1",
                taken.code
            )
            .execute(&mut *tx)
            .await?;
            audit.end(&mut tx, taken.id, None).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Stores the new account as invited, and its use as done. `false` when the account has a
    /// profile already (a second sign-up with the same address was faster): nothing is stored.
    pub(crate) async fn finish_use(
        &self,
        taken: TakenUse,
        account: &SignedUp<'_>,
        audit: &dyn SignUpAudit,
    ) -> anyhow::Result<bool> {
        let mut tx = self.pool.begin().await?;
        let added = self
            .add_invited(
                &mut tx,
                account.id,
                account.email,
                account.display_name,
                &[],
                account.locale,
            )
            .await?;
        if !added {
            return Ok(false);
        }
        let done = sqlx::query!(
            "UPDATE accounts.invite_uses SET state = 'done', user_id = $2
             WHERE id = $1 AND state = 'pending'",
            taken.id,
            account.id
        )
        .execute(&mut *tx)
        .await?;
        anyhow::ensure!(
            done.rows_affected() == 1,
            "the use was given back meanwhile"
        );
        audit.end(&mut tx, taken.id, Some(account.id)).await?;
        tx.commit().await?;
        Ok(true)
    }
}

#[async_trait::async_trait]
impl InviteCodes for PgAccounts {
    async fn create(
        &self,
        conn: &mut PgConnection,
        by: Uuid,
        draft: &InviteCodeDraft,
    ) -> anyhow::Result<(InviteCode, String)> {
        let code = random_code(INVITE_CODE_LEN);
        let stored = sqlx::query_as!(
            InviteCode,
            "INSERT INTO accounts.invite_codes
                 (id, code_hash, note, max_uses, expires_at, created_by)
             VALUES ($1, $2, $3, $4, now() + make_interval(days => $5::int), $6)
             RETURNING id, note, max_uses, used, expires_at, created_by, created_at, revoked_at",
            Uuid::now_v7(),
            hash(&code),
            draft.note,
            draft.max_uses,
            draft.days,
            by,
        )
        .fetch_one(conn)
        .await?;
        Ok((stored, code))
    }

    async fn codes(&self, before: Option<Uuid>, fetch: i64) -> anyhow::Result<Vec<InviteCode>> {
        Ok(sqlx::query_as!(
            InviteCode,
            "SELECT id, note, max_uses, used, expires_at, created_by, created_at, revoked_at
             FROM accounts.invite_codes WHERE ($1::uuid IS NULL OR id < $1)
             ORDER BY id DESC LIMIT $2",
            before,
            fetch
        )
        .fetch_all(&self.pool)
        .await?)
    }

    async fn code(&self, id: Uuid) -> anyhow::Result<Option<InviteCode>> {
        Ok(sqlx::query_as!(
            InviteCode,
            "SELECT id, note, max_uses, used, expires_at, created_by, created_at, revoked_at
             FROM accounts.invite_codes WHERE id = $1",
            id
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    async fn uses(&self, code: Uuid) -> anyhow::Result<Vec<InviteUse>> {
        let rows = sqlx::query!(
            r#"
            SELECT p.id, p.display_name, p.email, p.blocked_at IS NOT NULL AS "blocked!",
                   p.invited_at IS NOT NULL AS "invited!", u.started_at
            FROM accounts.invite_uses u JOIN accounts.profiles p ON p.id = u.user_id
            WHERE u.code_id = $1 AND u.state = 'done'
            ORDER BY u.started_at DESC, u.id DESC
            "#,
            code
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| InviteUse {
                user_id: row.id,
                display_name: row.display_name,
                email: row.email,
                status: AccountStatus::of(row.blocked, row.invited),
                at: row.started_at,
            })
            .collect())
    }

    async fn revoke(&self, conn: &mut PgConnection, id: Uuid) -> anyhow::Result<bool> {
        let revoked = sqlx::query!(
            "UPDATE accounts.invite_codes SET revoked_at = now()
             WHERE id = $1 AND revoked_at IS NULL",
            id
        )
        .execute(conn)
        .await?;
        Ok(revoked.rows_affected() == 1)
    }
}
