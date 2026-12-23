//! The event stream's nudges on Redis (step 20 contract, 3.7): after a change has committed, the
//! instance that made it publishes what changed on `<prefix>:ctf:event:<id>`; one pattern
//! subscription per core-api instance feeds every open stream, and the browser reads the data
//! again. The database stays the source of truth: a lost nudge only delays an update.

use std::sync::{Arc, Weak};
use std::time::Duration;

use futures::StreamExt as _;
use redis::aio::ConnectionManager;
use serde::{Deserialize, Serialize};
use tokio::sync::{OnceCell, broadcast, oneshot};
use uuid::Uuid;

use crate::app::StreamEventKind;

/// What is published: the event and what to read again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Nudge {
    pub event_id: Uuid,
    pub kind: StreamEventKind,
}

/// The pub/sub channel of one event's nudges.
pub fn channel(prefix: &str, event: Uuid) -> String {
    format!("{prefix}:ctf:event:{event}")
}

/// Publishes nudges and fans the received ones out to this instance's streams. Cheap to clone.
#[derive(Clone)]
pub(crate) struct EventNudges {
    redis: ConnectionManager,
    prefix: String,
    inner: Arc<Inner>,
}

struct Inner {
    client: redis::Client,
    pattern: String,
    sender: broadcast::Sender<Nudge>,
    started: OnceCell<()>,
}

impl std::fmt::Debug for EventNudges {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventNudges")
            .field("pattern", &self.inner.pattern)
            .finish_non_exhaustive()
    }
}

impl EventNudges {
    /// Over the shared connection (publishing) and `client` (the subscription, opened at the
    /// first stream).
    pub(crate) fn new(redis: ConnectionManager, client: redis::Client, prefix: &str) -> Self {
        let (sender, _) = broadcast::channel(1024);
        Self {
            redis,
            prefix: prefix.to_owned(),
            inner: Arc::new(Inner {
                client,
                pattern: format!("{prefix}:ctf:event:*"),
                sender,
                started: OnceCell::new(),
            }),
        }
    }

    /// Tells the event's streams what changed; a failure only delays them, so it is logged.
    pub(crate) async fn publish(&self, event: Uuid, kind: StreamEventKind) {
        use redis::AsyncCommands as _;
        let nudge = Nudge {
            event_id: event,
            kind,
        };
        let Ok(body) = serde_json::to_string(&nudge) else {
            return;
        };
        let sent: redis::RedisResult<i64> = self
            .redis
            .clone()
            .publish(channel(&self.prefix, event), body)
            .await;
        if let Err(error) = sent {
            tracing::warn!(%event, %error, "ctf: nudge not published");
        }
    }

    /// A receiver of every nudge from now on (the subscription is confirmed when this returns).
    pub(crate) async fn subscribe(&self) -> anyhow::Result<broadcast::Receiver<Nudge>> {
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
                    Ok(Err(_)) | Err(_) => anyhow::bail!("ctf: Redis subscription timed out"),
                }
            })
            .await?;
        Ok(receiver)
    }
}

/// Receives the event channels until the hub is gone, resubscribing after a lost connection.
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
                tracing::warn!(error = %format!("{error:#}"), "ctf: resubscribing failed");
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
            match serde_json::from_slice::<Nudge>(message.get_payload_bytes()) {
                Ok(nudge) => {
                    let _ = hub.sender.send(nudge);
                }
                Err(error) => tracing::warn!(%error, "ctf: undecodable nudge"),
            }
        }
        if hub.strong_count() == 0 {
            return;
        }
        tracing::warn!("ctf: Redis subscription lost; resubscribing");
    }
}
