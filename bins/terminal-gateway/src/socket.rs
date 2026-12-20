//! One terminal socket: the ticket, the session, the attach, then bytes both ways (D-124, D-155).
//! Close codes are in `labs::terminal`.

use std::time::Duration;

use axum::body::Bytes;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket};
use futures::stream::{SplitSink, SplitStream};
use futures::{SinkExt as _, StreamExt as _};
use labs::driver::{DriverError, EnvironmentHandle, Terminal, TerminalSize};
use labs::session::SessionState;
use labs::template::EnvironmentKind;
use labs::terminal::{TerminalClientMessage, TerminalServerMessage, TicketClaims};
use sqlx::PgPool;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until};
use uuid::Uuid;

use crate::{Control, Gateway};

const CLOSE_NORMAL: u16 = 1000;
const CLOSE_GOING_AWAY: u16 = 1001;
const CLOSE_ERROR: u16 = 1011;
const CLOSE_BAD_TICKET: u16 = 4401;
const CLOSE_NOT_ALLOWED: u16 = 4403;
const CLOSE_NO_SESSION: u16 = 4404;
const CLOSE_IDLE: u16 = 4408;
const CLOSE_REPLACED: u16 = 4409;
const CLOSE_ENDED: u16 = 4410;

/// The size a terminal starts with until the browser's first `resize`.
const START_SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };
/// Bytes read from the shell at a time (one binary frame at most).
const READ_CHUNK: usize = 16 * 1024;
/// Input frames waiting for the shell; a browser that sends more than the shell takes is closed.
const INPUT_QUEUE: usize = 256;
/// How long to wait for the browser's answer to our close frame.
const CLOSE_GRACE: Duration = Duration::from_secs(2);

type Sink = SplitSink<WebSocket, Message>;
type Stream = SplitStream<WebSocket>;

/// Serves a socket until it closes.
pub(crate) async fn run(socket: WebSocket, gateway: Gateway, session: Uuid, ticket: String) {
    let (mut sink, mut stream) = socket.split();
    match open(&gateway, session, &ticket).await {
        Ok(opened) => {
            let code = serve(&gateway, opened, &mut sink, &mut stream).await;
            if let Some(code) = code {
                close(&mut sink, &mut stream, code).await;
            }
        }
        Err(code) => close(&mut sink, &mut stream, code).await,
    }
}

/// Sends a close frame and waits briefly for the browser's.
async fn close(sink: &mut Sink, stream: &mut Stream, code: u16) {
    let frame = Message::Close(Some(CloseFrame {
        code,
        reason: Utf8Bytes::from_static(""),
    }));
    if sink.send(frame).await.is_err() {
        return;
    }
    let _ = tokio::time::timeout(CLOSE_GRACE, async {
        while let Some(Ok(message)) = stream.next().await {
            if matches!(message, Message::Close(_)) {
                break;
            }
        }
    })
    .await;
}

fn internal(error: &anyhow::Error) -> u16 {
    tracing::error!(error = %format!("{error:#}"), "terminal socket failed");
    CLOSE_ERROR
}

/// A terminal ready to serve.
struct Opened {
    session: Uuid,
    user: Uuid,
    read_only: bool,
    idle: Duration,
    per_user: u32,
    terminal: Terminal,
}

/// True when the session is gone or ended.
pub(crate) async fn session_ended(pool: &PgPool, session: Uuid) -> anyhow::Result<bool> {
    let state: Option<String> = sqlx::query_scalar("SELECT state FROM labs.sessions WHERE id = $1")
        .bind(session)
        .fetch_optional(pool)
        .await?;
    Ok(state.is_none_or(|s| s.parse::<SessionState>().is_ok_and(SessionState::is_ended)))
}

/// Takes the ticket, checks the session and attaches.
async fn open(gateway: &Gateway, session: Uuid, ticket: &str) -> Result<Opened, u16> {
    let claims = take(gateway, ticket)
        .await
        .map_err(|e| internal(&e))?
        .ok_or(CLOSE_BAD_TICKET)?;
    if claims.expires_at < time::OffsetDateTime::now_utc().unix_timestamp() {
        return Err(CLOSE_BAD_TICKET);
    }
    if claims.session_id != session {
        tracing::info!(%session, ticket_session = %claims.session_id, "terminal ticket of another session");
        return Err(CLOSE_NOT_ALLOWED);
    }
    let row: Option<(String, String, Option<serde_json::Value>)> =
        sqlx::query_as("SELECT state, kind, environment FROM labs.sessions WHERE id = $1")
            .bind(session)
            .fetch_optional(gateway.pool())
            .await
            .map_err(|e| internal(&e.into()))?;
    let Some((state, kind, environment)) = row else {
        return Err(CLOSE_NO_SESSION);
    };
    let state: SessionState = state
        .parse()
        .map_err(|_| internal(&anyhow::anyhow!("unknown session state {state}")))?;
    if state.is_ended() {
        return Err(CLOSE_ENDED);
    }
    if !state.is_usable() {
        return Err(CLOSE_NOT_ALLOWED);
    }
    let kind: EnvironmentKind = kind
        .parse()
        .map_err(|_| internal(&anyhow::anyhow!("unknown kind {kind}")))?;
    let handle: EnvironmentHandle = environment
        .ok_or_else(|| anyhow::anyhow!("a usable session without an environment"))
        .and_then(|value| Ok(serde_json::from_value(value)?))
        .map_err(|e| internal(&e))?;
    let driver = gateway
        .driver(kind, &handle.driver)
        .ok_or_else(|| internal(&anyhow::anyhow!("no {} driver for {kind}", handle.driver)))?;
    let (idle, per_user) = gateway.limits().await.map_err(|e| internal(&e))?;
    let terminal = driver
        .attach_terminal(&handle, START_SIZE)
        .await
        .map_err(|e| match e {
            DriverError::Gone => CLOSE_ENDED,
            other => internal(&anyhow::anyhow!("attach failed: {other}")),
        })?;
    Ok(Opened {
        session,
        user: claims.user_id,
        read_only: claims.read_only,
        idle,
        per_user,
        terminal,
    })
}

/// Takes a ticket's claims (`GETDEL`: single use); `None` when unknown, used or expired.
async fn take(gateway: &Gateway, ticket: &str) -> anyhow::Result<Option<TicketClaims>> {
    if ticket.len() != 64 || !ticket.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(None);
    }
    let stored: Option<String> = redis::cmd("GETDEL")
        .arg(gateway.keys().terminal_ticket(ticket))
        .query_async(&mut gateway.redis())
        .await?;
    Ok(stored.and_then(|s| serde_json::from_str(&s).ok()))
}

fn text(message: &TerminalServerMessage) -> Message {
    Message::Text(serde_json::to_string(message).unwrap_or_default().into())
}

fn closing(reason: &str, in_seconds: u32) -> Message {
    text(&TerminalServerMessage::Closing {
        reason: reason.to_owned(),
        in_seconds,
    })
}

/// A size the protocol allows (`labs::terminal::TerminalClientMessage::Resize`).
pub(crate) fn valid_size(cols: u16, rows: u16) -> bool {
    (10..=500).contains(&cols) && (5..=200).contains(&rows)
}

/// The warning before the idle close: 30 s, at most half the timeout.
fn warning(idle: Duration, configured: Duration) -> Duration {
    configured.min(idle / 2)
}

/// Copies bytes both ways until something closes the terminal; returns the close code to send
/// (`None` when the browser left).
async fn serve(
    gateway: &Gateway,
    opened: Opened,
    sink: &mut Sink,
    stream: &mut Stream,
) -> Option<u16> {
    let connection = Uuid::now_v7();
    let Opened {
        session,
        user,
        read_only,
        idle,
        per_user,
        terminal,
    } = opened;
    let (_registered, mut control) = gateway.register(connection, session);
    if let Err(e) = gateway.admit(user, connection, per_user).await {
        return Some(internal(&e));
    }
    let code = pump(
        gateway,
        connection,
        session,
        read_only,
        idle,
        terminal,
        sink,
        stream,
        &mut control,
    )
    .await;
    if let Err(e) = gateway.leave(user, connection).await {
        tracing::warn!(error = %format!("{e:#}"), "terminal-gateway: leaving the registry failed");
    }
    tracing::info!(%session, code = ?code, "terminal closed");
    code
}

#[allow(clippy::too_many_arguments)]
async fn pump(
    gateway: &Gateway,
    connection: Uuid,
    session: Uuid,
    read_only: bool,
    idle: Duration,
    terminal: Terminal,
    sink: &mut Sink,
    stream: &mut Stream,
    control: &mut mpsc::Receiver<Control>,
) -> Option<u16> {
    let Terminal {
        input,
        mut output,
        resize,
    } = terminal;
    let ready = TerminalServerMessage::Ready {
        idle_timeout_seconds: u32::try_from(idle.as_secs().max(1)).unwrap_or(u32::MAX),
        read_only,
    };
    if sink.send(text(&ready)).await.is_err() {
        return None;
    }
    tracing::info!(%session, read_only, "terminal attached");

    // The shell's output, read in its own task so that a slow shell never blocks the browser.
    let (out_tx, mut out_rx) = mpsc::channel::<Bytes>(64);
    let reader = tokio::spawn(async move {
        let mut buf = vec![0u8; READ_CHUNK];
        loop {
            match output.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if out_tx
                        .send(Bytes::copy_from_slice(&buf[..n]))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
    });
    // Keystrokes to the shell, written in their own task for the same reason.
    let (in_tx, mut in_rx) = mpsc::channel::<Bytes>(INPUT_QUEUE);
    let writer = tokio::spawn(async move {
        let mut input = input;
        while let Some(bytes) = in_rx.recv().await {
            if input.write_all(&bytes).await.is_err() || input.flush().await.is_err() {
                break;
            }
        }
    });

    let warn_before = warning(idle, gateway.settings().idle_warning);
    let mut deadline = Instant::now() + idle;
    let mut warned = false;
    let mut heartbeat = tokio::time::interval(gateway.settings().heartbeat);
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    heartbeat.tick().await;

    let code = loop {
        tokio::select! {
            frame = stream.next() => match frame {
                Some(Ok(Message::Binary(bytes))) => {
                    deadline = Instant::now() + idle;
                    warned = false;
                    if !read_only && in_tx.try_send(bytes).is_err() {
                        tracing::warn!(%session, "terminal input overflow");
                        break Some(CLOSE_ERROR);
                    }
                }
                Some(Ok(Message::Text(body))) => {
                    match serde_json::from_str::<TerminalClientMessage>(body.as_str()) {
                        Ok(TerminalClientMessage::Resize { cols, rows }) if valid_size(cols, rows) => {
                            let _ = resize.try_send(TerminalSize { cols, rows });
                        }
                        Ok(TerminalClientMessage::Ping) => {
                            if sink.send(text(&TerminalServerMessage::Pong)).await.is_err() {
                                break None;
                            }
                        }
                        Ok(TerminalClientMessage::Resize { .. }) | Err(_) => {}
                    }
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Close(_)) | Err(_)) | None => break None,
            },
            bytes = out_rx.recv() => match bytes {
                Some(bytes) => {
                    if sink.send(Message::Binary(bytes)).await.is_err() {
                        break None;
                    }
                }
                // The shell exited (or the environment went away): the browser may open a new one.
                None => break Some(CLOSE_NORMAL),
            },
            () = sleep_until(deadline - warn_before), if !warned => {
                warned = true;
                let seconds = u32::try_from(warn_before.as_secs()).unwrap_or(u32::MAX);
                if sink.send(closing("idle", seconds)).await.is_err() {
                    break None;
                }
            }
            () = sleep_until(deadline) => break Some(CLOSE_IDLE),
            command = control.recv() => match command {
                Some(Control::Replaced) => break Some(CLOSE_REPLACED),
                Some(Control::SessionEnded) => {
                    let _ = sink.send(closing("session_ended", 0)).await;
                    break Some(CLOSE_ENDED);
                }
                Some(Control::Shutdown) | None => {
                    let _ = sink.send(closing("shutdown", 0)).await;
                    break Some(CLOSE_GOING_AWAY);
                }
            },
            _ = heartbeat.tick() => {
                if let Err(e) = gateway.renew(connection).await {
                    tracing::warn!(error = %format!("{e:#}"), "terminal-gateway: renewing failed");
                }
                match session_ended(gateway.pool(), session).await {
                    Ok(true) => {
                        let _ = sink.send(closing("session_ended", 0)).await;
                        break Some(CLOSE_ENDED);
                    }
                    Ok(false) => {}
                    Err(e) => tracing::warn!(error = %format!("{e:#}"), "terminal-gateway: session lookup failed"),
                }
            }
        }
    };
    reader.abort();
    writer.abort();
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_warnings() {
        assert!(valid_size(80, 24));
        assert!(valid_size(10, 5) && valid_size(500, 200));
        assert!(!valid_size(9, 24) && !valid_size(80, 201) && !valid_size(0, 0));
        let thirty = Duration::from_secs(30);
        assert_eq!(warning(Duration::from_secs(900), thirty), thirty);
        assert_eq!(
            warning(Duration::from_secs(20), thirty),
            Duration::from_secs(10)
        );
    }
}
