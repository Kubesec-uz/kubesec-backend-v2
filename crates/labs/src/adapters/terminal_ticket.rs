//! Terminal tickets (step 13, W3; D-124, D-154): core-api's half of the terminal socket. After the
//! access check, a random ticket's claims go to Redis for 60 s under the ticket's SHA-256
//! ([`crate::keys::RedisKeys::terminal_ticket`]); terminal-gateway takes them with `GETDEL`.

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use platform::auth::{AuthUser, Authenticator};
use platform::error::{ApiError, ApiResult};
use platform::time_fmt::rfc3339;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::codes::LabProblemCode;
use crate::keys::RedisKeys;
use crate::session::{SessionState, TerminalTicket};
use crate::terminal::TicketClaims;

/// How long a ticket works (D-124).
pub const TICKET_SECONDS: i64 = 60;

/// Tickets one user may get per minute (D-154); more answer 429.
pub const TICKETS_PER_MINUTE: u32 = 10;

/// Random bytes in a ticket (hex in the URL).
const TICKET_BYTES: usize = 32;

/// Issues terminal tickets: reads the session, keeps the rate limit and stores the claims.
#[derive(Clone)]
pub struct TerminalTickets {
    pool: PgPool,
    redis: redis::aio::ConnectionManager,
    keys: RedisKeys,
    prefix: String,
}

impl std::fmt::Debug for TerminalTickets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalTickets")
            .field("keys", &self.keys)
            .finish_non_exhaustive()
    }
}

/// The caller of the ticket route and whether they hold the administrator role.
#[derive(Debug, Clone)]
pub(crate) struct TicketCaller {
    pub user: AuthUser,
    pub admin: bool,
}

impl<S: Send + Sync> FromRequestParts<S> for TicketCaller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        let admin = parts
            .extensions
            .get::<Authenticator>()
            .map(Authenticator::admin_role)
            .is_some_and(|role| !role.is_empty() && user.has_role(role));
        Ok(Self { user, admin })
    }
}

impl TerminalTickets {
    /// Tickets over the labs tables, the shared Redis and the key prefix (`KUBESEC_REDIS_PREFIX`).
    pub fn new(pool: PgPool, redis: redis::aio::ConnectionManager, prefix: &str) -> Self {
        Self {
            pool,
            redis,
            keys: RedisKeys::new(prefix),
            prefix: prefix.to_owned(),
        }
    }

    /// A ticket for `session`: only its owner, or an administrator (read-only unless the session
    /// is their own, such as their test run), and only while the session is usable.
    pub(crate) async fn issue(
        &self,
        public_url: &str,
        caller: &TicketCaller,
        session: Uuid,
    ) -> ApiResult<TerminalTicket> {
        let row: Option<(Uuid, String)> =
            sqlx::query_as("SELECT user_id, state FROM labs.sessions WHERE id = $1")
                .bind(session)
                .fetch_optional(&self.pool)
                .await?;
        let Some((owner, state)) = row else {
            return Err(ApiError::not_found(crate::texts::session_not_found()));
        };
        let own = owner == caller.user.id;
        if !own && !caller.admin {
            return Err(ApiError::not_found(crate::texts::session_not_found()));
        }
        let usable = state
            .parse::<SessionState>()
            .is_ok_and(SessionState::is_usable);
        if !usable {
            return Err(LabProblemCode::LabNotUsable
                .on(ApiError::Conflict(crate::texts::session_not_usable())));
        }
        if !self.within_rate(caller.user.id).await? {
            return Err(LabProblemCode::LabTerminalRateLimit.on(ApiError::TooManyRequests));
        }

        let ticket = hex::encode(rand::random::<[u8; TICKET_BYTES]>());
        let expires = OffsetDateTime::now_utc() + time::Duration::seconds(TICKET_SECONDS);
        let claims = TicketClaims {
            session_id: session,
            user_id: caller.user.id,
            read_only: !own,
            expires_at: expires.unix_timestamp(),
        };
        let json = serde_json::to_string(&claims).map_err(anyhow::Error::from)?;
        let _: () = redis::cmd("SET")
            .arg(self.keys.terminal_ticket(&ticket))
            .arg(json)
            .arg("EX")
            .arg(TICKET_SECONDS)
            .query_async(&mut self.redis.clone())
            .await
            .map_err(anyhow::Error::from)?;
        tracing::info!(%session, read_only = !own, "terminal ticket issued");
        Ok(TerminalTicket {
            url: format!(
                "{}/terminal/v1/sessions/{session}?ticket={ticket}",
                public_url.trim_end_matches('/')
            ),
            expires_at: rfc3339(expires),
        })
    }

    /// Counts a ticket in the user's current minute (a fixed window); false beyond the limit.
    async fn within_rate(&self, user: Uuid) -> ApiResult<bool> {
        let minute = OffsetDateTime::now_utc().unix_timestamp() / 60;
        let key = format!("{}:labs:terminal-rate:{user}:{minute}", self.prefix);
        let (count, _): (u32, bool) = redis::pipe()
            .atomic()
            .cmd("INCR")
            .arg(&key)
            .cmd("EXPIRE")
            .arg(&key)
            .arg(120)
            .query_async(&mut self.redis.clone())
            .await
            .map_err(anyhow::Error::from)?;
        Ok(count <= TICKETS_PER_MINUTE)
    }
}
