//! Session updates on Redis (step 13, W1; D-123, D-128): the nudges core-api publishes after its
//! own changes, the wake-ups of lab-orchestrator, and the fan-out of every session's channel to
//! this instance's event streams. One pattern subscription per core-api instance feeds every
//! stream; each stream keeps only its session's nudges and reads the session from the database.

use std::sync::{Arc, Weak};
use std::time::Duration;

use futures::StreamExt as _;
use redis::aio::ConnectionManager;
use tokio::sync::{OnceCell, broadcast, oneshot};
use uuid::Uuid;

use crate::events::{LabEventKind, LabNudge, publish};
use crate::keys::RedisKeys;

/// Publishes nudges and wake-ups; failures only delay an update, so they are logged.
#[derive(Clone)]
pub struct Notifier {
    redis: ConnectionManager,
    keys: RedisKeys,
}

impl std::fmt::Debug for Notifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notifier")
            .field("keys", &self.keys)
            .finish_non_exhaustive()
    }
}

impl Notifier {
    /// Over a Redis connection and the module's names.
    pub fn new(redis: ConnectionManager, keys: RedisKeys) -> Self {
        Self { redis, keys }
    }

    /// Tells the session's streams what happened.
    pub async fn nudge(&self, kind: LabEventKind, session: Uuid) {
        self.send(&LabNudge {
            kind,
            session_id: session,
            check_run_id: None,
            minutes_left: None,
        })
        .await;
    }

    /// Publishes a nudge.
    pub async fn send(&self, nudge: &LabNudge) {
        if let Err(error) = publish(&mut self.redis.clone(), &self.keys, nudge).await {
            tracing::warn!(session = %nudge.session_id, error = %format!("{error:#}"),
                "labs: nudge not published");
        }
    }

    /// Wakes lab-orchestrator (a session was queued, stopped or extended).
    pub async fn wake_orchestrator(&self) {
        use redis::AsyncCommands as _;
        let sent: redis::RedisResult<i64> = self
            .redis
            .clone()
            .publish(self.keys.wake_orchestrator(), "1")
            .await;
        if let Err(error) = sent {
            tracing::warn!(%error, "labs: orchestrator wake-up not published");
        }
    }
}

/// Nudges received on this instance, for its event streams. Cheap to clone.
#[derive(Clone)]
pub struct SessionEvents {
    inner: Arc<Inner>,
}

struct Inner {
    client: redis::Client,
    pattern: String,
    sender: broadcast::Sender<LabNudge>,
    started: OnceCell<()>,
}

impl std::fmt::Debug for SessionEvents {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionEvents")
            .field("pattern", &self.inner.pattern)
            .finish_non_exhaustive()
    }
}

impl SessionEvents {
    /// Over `client` (the pub/sub connection is opened at the first stream).
    pub fn new(client: redis::Client, keys: &RedisKeys) -> Self {
        // Every session channel: the contract's name with the id replaced by a wildcard.
        let nil = Uuid::nil().to_string();
        let sample = keys.session(Uuid::nil());
        let pattern = format!("{}*", &sample[..sample.len() - nil.len()]);
        let (sender, _) = broadcast::channel(1024);
        Self {
            inner: Arc::new(Inner {
                client,
                pattern,
                sender,
                started: OnceCell::new(),
            }),
        }
    }

    /// A receiver of every nudge from now on (the subscription is confirmed when this returns).
    pub async fn subscribe(&self) -> anyhow::Result<broadcast::Receiver<LabNudge>> {
        let receiver = self.inner.sender.subscribe();
        self.inner
            .started
            .get_or_try_init(|| async {
                let (ready, confirmed) = oneshot::channel();
                tokio::spawn(listen(
                    Arc::downgrade(&self.inner),
                    self.inner.client.clone(),
                    self.inner.pattern.clone(),
                    ready,
                ));
                match tokio::time::timeout(Duration::from_secs(5), confirmed).await {
                    Ok(Ok(Ok(()))) => Ok(()),
                    Ok(Ok(Err(error))) => Err(error),
                    Ok(Err(_)) | Err(_) => anyhow::bail!("labs: Redis subscription timed out"),
                }
            })
            .await?;
        Ok(receiver)
    }
}

/// Receives the session channels until the hub is gone, resubscribing after a lost connection.
async fn listen(
    hub: Weak<Inner>,
    client: redis::Client,
    pattern: String,
    ready: oneshot::Sender<anyhow::Result<()>>,
) {
    let mut ready = Some(ready);
    let mut backoff = Duration::from_millis(200);
    loop {
        let subscribed = async {
            let mut pubsub = client.get_async_pubsub().await?;
            pubsub.psubscribe(&pattern).await?;
            anyhow::Ok(pubsub)
        }
        .await;
        let pubsub = match subscribed {
            Ok(pubsub) => pubsub,
            Err(error) => {
                if let Some(ready) = ready.take() {
                    let _ = ready.send(Err(error));
                    return;
                }
                tracing::warn!(error = %format!("{error:#}"), "labs: resubscribing failed");
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(10));
                if hub.strong_count() == 0 {
                    return;
                }
                continue;
            }
        };
        if let Some(ready) = ready.take() {
            let _ = ready.send(Ok(()));
        }
        backoff = Duration::from_millis(200);
        let mut messages = pubsub.into_on_message();
        while let Some(message) = messages.next().await {
            let Some(hub) = hub.upgrade() else { return };
            match serde_json::from_slice::<LabNudge>(message.get_payload_bytes()) {
                Ok(nudge) => {
                    let _ = hub.sender.send(nudge);
                }
                Err(error) => tracing::warn!(%error, "labs: undecodable nudge"),
            }
        }
        if hub.strong_count() == 0 {
            return;
        }
        tracing::warn!("labs: Redis subscription lost; resubscribing");
    }
}
