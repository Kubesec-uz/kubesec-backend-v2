//! terminal-gateway (step 13, W3; D-124, D-155 to D-157): the lab terminal socket. A browser opens
//! `GET /terminal/v1/sessions/{id}?ticket=…` with a ticket from core-api; the gateway takes the
//! ticket's claims from Redis (single use), checks the session in Postgres, attaches to the
//! session's shell through its environment driver and copies bytes both ways until the browser
//! leaves, the learner is idle, the user opens too many terminals, or the session ends. The
//! protocol is `labs::terminal`. The binary is in `main.rs`.
#![forbid(unsafe_code)]

mod bus;
mod limit;
mod socket;

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use labs::app::LabSettings;
use labs::driver::EnvironmentDriver;
use labs::keys::RedisKeys;
use labs::template::EnvironmentKind;
use serde::Deserialize;
use sqlx::PgPool;
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

pub use limit::LIMIT_SCRIPT;

/// Largest frame a browser may send (keystrokes and pastes; resize and ping are tiny).
const MAX_FRAME: usize = 64 * 1024;

/// What the gateway is configured with.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Origins a socket may come from: `KUBESEC_CORS_ALLOWED_ORIGINS` and the public web URL.
    pub allowed_origins: Vec<String>,
    /// Prefix of every Redis key (`KUBESEC_REDIS_PREFIX`).
    pub redis_prefix: String,
    /// Idle timeout and terminals per user when `labs.settings` leaves them NULL
    /// (`KUBESEC_TERMINAL_IDLE_SECONDS`, `KUBESEC_TERMINALS_PER_USER`).
    pub defaults: LabSettings,
    /// Overrides the idle timeout from the settings (tests only).
    pub idle_override: Option<Duration>,
    /// How long before the idle close the `closing` warning goes out (30 s, at most half the
    /// timeout).
    pub idle_warning: Duration,
    /// How often an open terminal renews its entry in the per-user registry and looks at the
    /// session again (a lost nudge only delays the close).
    pub heartbeat: Duration,
}

impl Settings {
    /// Origins from the shared configuration, the defaults from the labs configuration.
    pub fn new(
        cors_allowed_origins: &[String],
        public_web_url: &str,
        redis_prefix: &str,
        defaults: LabSettings,
    ) -> Self {
        let mut allowed_origins: Vec<String> = cors_allowed_origins
            .iter()
            .map(|o| o.trim_end_matches('/').to_owned())
            .collect();
        let web = public_web_url.trim_end_matches('/');
        if !web.is_empty() && !allowed_origins.iter().any(|o| o.eq_ignore_ascii_case(web)) {
            allowed_origins.push(web.to_owned());
        }
        Self {
            allowed_origins,
            redis_prefix: redis_prefix.to_owned(),
            defaults,
            idle_override: None,
            idle_warning: Duration::from_secs(30),
            heartbeat: Duration::from_secs(20),
        }
    }

    /// Whether a socket may come from `origin` (a missing origin may not).
    pub fn origin_allowed(&self, origin: Option<&str>) -> bool {
        origin.is_some_and(|origin| {
            let origin = origin.trim_end_matches('/');
            self.allowed_origins
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(origin))
        })
    }
}

/// Why the gateway closes a terminal from outside its own loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Control {
    /// The user opened more terminals than allowed; this is the oldest (4409).
    Replaced,
    /// The session ended (4410).
    SessionEnded,
    /// The gateway is stopping (1001).
    Shutdown,
}

/// A terminal open on this instance.
struct Local {
    session: Uuid,
    control: mpsc::Sender<Control>,
}

struct Inner {
    pool: PgPool,
    redis: redis::aio::ConnectionManager,
    client: redis::Client,
    keys: RedisKeys,
    drivers: lab_drivers::Drivers,
    settings: Settings,
    local: Mutex<HashMap<Uuid, Local>>,
    open: AtomicI64,
}

/// The gateway's state: connections, drivers and the terminals open on this instance. Clones
/// share it.
#[derive(Clone)]
pub struct Gateway {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Gateway {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gateway")
            .field("settings", &self.inner.settings)
            .field("open", &self.open_terminals())
            .finish_non_exhaustive()
    }
}

impl Gateway {
    /// A gateway over the labs tables, Redis (a connection and a client for pub/sub) and the
    /// drivers of `lab_drivers::build(…, Role::Gateway)`.
    pub fn new(
        pool: PgPool,
        redis: redis::aio::ConnectionManager,
        client: redis::Client,
        drivers: lab_drivers::Drivers,
        settings: Settings,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                pool,
                redis,
                client,
                keys: RedisKeys::new(settings.redis_prefix.clone()),
                drivers,
                settings,
                local: Mutex::default(),
                open: AtomicI64::new(0),
            }),
        }
    }

    /// Subscribes to the session nudges and the per-user evictions; returns when subscribed. The
    /// listener stops when `stop` resolves.
    pub async fn start(
        &self,
        stop: impl Future<Output = ()> + Send + 'static,
    ) -> anyhow::Result<()> {
        let (ready_tx, ready_rx) = oneshot::channel();
        tokio::spawn(bus::listen(self.clone(), ready_tx, stop));
        match tokio::time::timeout(Duration::from_secs(5), ready_rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) | Err(_) => anyhow::bail!("terminal-gateway: Redis subscription timed out"),
        }
    }

    /// Terminals open on this instance (`kubesec_lab_terminals`).
    pub fn open_terminals(&self) -> i64 {
        self.inner.open.load(Ordering::Relaxed)
    }

    /// Closes every terminal of this instance with `closing` and 1001 (on shutdown).
    pub fn close_all(&self) {
        for local in self.locals().values() {
            let _ = local.control.try_send(Control::Shutdown);
        }
    }

    fn locals(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Local>> {
        self.inner
            .local
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends `control` to the terminal `connection` if it is open here.
    pub(crate) fn tell(&self, connection: Uuid, control: Control) {
        if let Some(local) = self.locals().get(&connection) {
            let _ = local.control.try_send(control);
        }
    }

    /// Sends `control` to every terminal of `session` open here; false when there is none.
    pub(crate) fn tell_session(&self, session: Uuid, control: Control) -> bool {
        let locals = self.locals();
        let mut any = false;
        for local in locals.values().filter(|l| l.session == session) {
            any = true;
            let _ = local.control.try_send(control);
        }
        any
    }

    /// Whether a terminal of `session` is open here.
    pub(crate) fn has_session(&self, session: Uuid) -> bool {
        self.locals().values().any(|l| l.session == session)
    }

    /// Registers a terminal open here; the guard removes it.
    pub(crate) fn register(
        &self,
        connection: Uuid,
        session: Uuid,
    ) -> (Registered, mpsc::Receiver<Control>) {
        let (control, rx) = mpsc::channel(4);
        self.locals().insert(connection, Local { session, control });
        self.inner.open.fetch_add(1, Ordering::Relaxed);
        (
            Registered {
                gateway: self.clone(),
                connection,
            },
            rx,
        )
    }

    /// The driver of a session's kind and handle.
    pub(crate) fn driver(
        &self,
        kind: EnvironmentKind,
        name: &str,
    ) -> Option<Arc<dyn EnvironmentDriver>> {
        self.inner
            .drivers
            .iter()
            .find(|d| d.kind() == kind && d.name() == name)
            .cloned()
    }

    pub(crate) fn pool(&self) -> &PgPool {
        &self.inner.pool
    }

    pub(crate) fn redis(&self) -> redis::aio::ConnectionManager {
        self.inner.redis.clone()
    }

    pub(crate) fn client(&self) -> &redis::Client {
        &self.inner.client
    }

    pub(crate) fn keys(&self) -> &RedisKeys {
        &self.inner.keys
    }

    pub(crate) fn settings(&self) -> &Settings {
        &self.inner.settings
    }

    /// The idle timeout and the per-user limit in effect (`labs.settings`, else the defaults).
    pub(crate) async fn limits(&self) -> anyhow::Result<(Duration, u32)> {
        let stored: Option<(Option<i32>, Option<i32>)> = sqlx::query_as(
            "SELECT terminal_idle_seconds, terminals_per_user FROM labs.settings WHERE singleton",
        )
        .fetch_optional(&self.inner.pool)
        .await?;
        let (idle, per_user) = stored.unwrap_or_default();
        let defaults = &self.inner.settings.defaults;
        let idle = idle
            .and_then(|s| u64::try_from(s).ok())
            .unwrap_or(u64::from(defaults.terminal_idle_seconds));
        let per_user = per_user
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(defaults.terminals_per_user)
            .max(1);
        let idle = self
            .inner
            .settings
            .idle_override
            .unwrap_or(Duration::from_secs(idle));
        Ok((idle, per_user))
    }

    /// Prometheus text of this instance (https://prometheus.io/docs/instrumenting/exposition_formats/).
    pub fn metrics(&self) -> String {
        format!(
            "# HELP kubesec_lab_terminals Lab terminals open on this terminal-gateway instance.\n\
             # TYPE kubesec_lab_terminals gauge\n\
             kubesec_lab_terminals {}\n",
            self.open_terminals()
        )
    }
}

/// Removes a terminal from this instance's list when dropped.
pub(crate) struct Registered {
    gateway: Gateway,
    connection: Uuid,
}

impl Drop for Registered {
    fn drop(&mut self) {
        if self.gateway.locals().remove(&self.connection).is_some() {
            self.gateway.inner.open.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

/// The socket's query.
#[derive(Debug, Deserialize)]
struct SocketQuery {
    /// The ticket from core-api; a missing one closes with 4401 like a wrong one.
    ticket: Option<String>,
}

/// The gateway's routes: the socket, `/metrics`, and `/healthz` and `/readyz` (`health`).
pub fn router(gateway: Gateway, health: Router) -> Router {
    Router::new()
        .route("/terminal/v1/sessions/{id}", get(socket_route))
        .route("/metrics", get(metrics_route))
        .with_state(gateway)
        .merge(health)
}

async fn metrics_route(State(gateway): State<Gateway>) -> Response {
    (
        [(header::CONTENT_TYPE, "text/plain; version=0.0.4")],
        gateway.metrics(),
    )
        .into_response()
}

async fn socket_route(
    State(gateway): State<Gateway>,
    Path(id): Path<Uuid>,
    Query(query): Query<SocketQuery>,
    headers: HeaderMap,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let upgrade = match upgrade {
        Ok(upgrade) => upgrade,
        Err(rejection) => return rejection.into_response(),
    };
    let origin = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok());
    if !gateway.settings().origin_allowed(origin) {
        tracing::info!(session = %id, "terminal socket refused: origin not allowed");
        return (StatusCode::FORBIDDEN, "origin not allowed").into_response();
    }
    let ticket = query.ticket.unwrap_or_default();
    upgrade
        .max_message_size(MAX_FRAME)
        .max_frame_size(MAX_FRAME)
        .on_upgrade(move |socket| socket::run(socket, gateway, id, ticket))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_are_the_cors_list_and_the_web_url() {
        let settings = Settings::new(
            &["https://admin.kubesec.test/".to_owned()],
            "https://kubesec.test/",
            "kubesec",
            LabSettings::conservative(),
        );
        assert!(settings.origin_allowed(Some("https://kubesec.test")));
        assert!(settings.origin_allowed(Some("https://ADMIN.kubesec.test")));
        assert!(!settings.origin_allowed(Some("https://kubesec.test.evil.example")));
        assert!(!settings.origin_allowed(Some("null")));
        assert!(!settings.origin_allowed(None));
    }
}
