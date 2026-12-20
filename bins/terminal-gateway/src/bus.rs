//! The gateway's Redis subscription: session nudges (`labs::events::LabNudge` on every session's
//! channel, one pattern for all) and the per-user evictions. One connection per instance.

use std::time::Duration;

use futures::StreamExt as _;
use labs::events::{LabEventKind, LabNudge};
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::{Control, Gateway};

/// Receives the channels and dispatches them to this instance's terminals until `stop`.
pub(crate) async fn listen(
    gateway: Gateway,
    ready: oneshot::Sender<anyhow::Result<()>>,
    stop: impl Future<Output = ()> + Send + 'static,
) {
    tokio::pin!(stop);
    let prefix = gateway.settings().redis_prefix.clone();
    let sessions = gateway
        .keys()
        .session(Uuid::nil())
        .replace(&Uuid::nil().to_string(), "*");
    let evictions = crate::limit::evict_channel(&prefix);
    let mut ready = Some(ready);
    let mut backoff = Duration::from_millis(200);
    loop {
        let subscribed = async {
            let mut pubsub = gateway.client().get_async_pubsub().await?;
            pubsub.psubscribe(&sessions).await?;
            pubsub.subscribe(&evictions).await?;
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
                tracing::warn!(error = %format!("{error:#}"), "terminal-gateway: resubscribing failed");
                tokio::select! {
                    () = tokio::time::sleep(backoff) => {}
                    () = &mut stop => return,
                }
                backoff = (backoff * 2).min(Duration::from_secs(10));
                continue;
            }
        };
        if let Some(ready) = ready.take() {
            let _ = ready.send(Ok(()));
        }
        backoff = Duration::from_millis(200);
        let mut messages = pubsub.into_on_message();
        loop {
            tokio::select! {
                message = messages.next() => {
                    let Some(message) = message else { break };
                    if message.get_channel_name() == evictions {
                        match std::str::from_utf8(message.get_payload_bytes()).ok().and_then(|s| s.parse().ok()) {
                            Some(connection) => gateway.tell(connection, Control::Replaced),
                            None => tracing::warn!("terminal-gateway: undecodable eviction"),
                        }
                        continue;
                    }
                    match serde_json::from_slice::<LabNudge>(message.get_payload_bytes()) {
                        Ok(nudge) => nudged(&gateway, nudge),
                        Err(error) => tracing::warn!(%error, "terminal-gateway: undecodable nudge"),
                    }
                }
                () = &mut stop => return,
            }
        }
        tracing::warn!("terminal-gateway: Redis subscription lost; resubscribing");
    }
}

/// An ended session closes its terminals here; a state change is looked up first.
fn nudged(gateway: &Gateway, nudge: LabNudge) {
    match nudge.kind {
        LabEventKind::Ended => {
            gateway.tell_session(nudge.session_id, Control::SessionEnded);
        }
        LabEventKind::State if gateway.has_session(nudge.session_id) => {
            let gateway = gateway.clone();
            tokio::spawn(async move {
                match crate::socket::session_ended(gateway.pool(), nudge.session_id).await {
                    Ok(true) => {
                        gateway.tell_session(nudge.session_id, Control::SessionEnded);
                    }
                    Ok(false) => {}
                    Err(error) => {
                        tracing::warn!(error = %format!("{error:#}"), "terminal-gateway: session lookup failed");
                    }
                }
            });
        }
        _ => {}
    }
}
