//! The tunnel to a machine's SSH port: KubeVirt's `portforward` subresource, a WebSocket upgrade
//! of `GET /apis/subresources.kubevirt.io/v1/namespaces/{ns}/virtualmachineinstances/{name}/portforward/{port}/tcp`
//! with the subprotocol `plain.kubevirt.io` (https://kubevirt.io/api-reference/v1.10.0/operations.html;
//! KubeVirt v1.10.0 `pkg/virt-api/rest/subresource.go`, read 2026-12-20), and [`WsIo`], which
//! turns its binary messages into a byte stream for SSH.
//!
//! kube's `Client::connect` asks only for Kubernetes' own channel subprotocols, so the upgrade is
//! made here as kube makes it (kube-client 5.3 `Client::connect`: the same headers, the request
//! sent through the client's own stack and credentials, `hyper::upgrade::on`), with KubeVirt's
//! subprotocol. A refusal comes before the upgrade as an HTTP error with a JSON `Status` (`400` the
//! machine is not running, `409` it is paused or failed, `500` virt-api could not dial it).
//!
//! Framing, from KubeVirt's sources: every write is one binary message with no prefix; text
//! messages are ignored; a close is the end of the stream. virt-api pings every second and drops a
//! tunnel that has not answered for 60 s; tungstenite answers pings while it reads, and the SSH
//! session reads all the time.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use futures::{Sink, Stream};
use http::header::{
    CONNECTION, HeaderMap, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_PROTOCOL,
    SEC_WEBSOCKET_VERSION, UPGRADE,
};
use http::{Request, StatusCode};
use http_body_util::{BodyExt, Limited};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Bytes;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::client::generate_key;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::Role;

/// KubeVirt's WebSocket subprotocol.
pub const PROTOCOL: &str = "plain.kubevirt.io";
/// The most of a refusal's body that is read.
const REFUSAL_LIMIT: usize = 64 * 1024;

/// Why a tunnel was not opened.
#[derive(Debug)]
pub enum TunnelError {
    /// The API server or virt-api refused it before the upgrade.
    Refused {
        /// The HTTP status.
        status: StatusCode,
        /// The `Status` message, or the body.
        message: String,
    },
    /// The connection or the handshake failed.
    Other(anyhow::Error),
}

impl std::fmt::Display for TunnelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused { status, message } => write!(f, "{status}: {message}"),
            Self::Other(e) => write!(f, "{e:#}"),
        }
    }
}

/// The path of a machine's port-forward subresource.
pub fn portforward_path(namespace: &str, vmi: &str, port: u16) -> String {
    format!(
        "/apis/subresources.kubevirt.io/v1/namespaces/{namespace}/virtualmachineinstances/{vmi}/portforward/{port}/tcp"
    )
}

/// The upgrade request, as kube-client builds it, with KubeVirt's subprotocol.
pub fn upgrade_request(path: &str, key: &str) -> Result<Request<kube::client::Body>, http::Error> {
    Request::get(path)
        .header(CONNECTION, "Upgrade")
        .header(UPGRADE, "websocket")
        .header(SEC_WEBSOCKET_VERSION, "13")
        .header(SEC_WEBSOCKET_KEY, key)
        .header(SEC_WEBSOCKET_PROTOCOL, PROTOCOL)
        .body(kube::client::Body::empty())
}

fn header<'a>(headers: &'a HeaderMap, name: &http::HeaderName) -> &'a str {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
}

/// Checks a `101` answer to the upgrade (RFC 6455, section 4.1): `Upgrade: websocket`,
/// `Connection: Upgrade`, the accept key derived from ours, and no subprotocol other than ours.
pub fn verify(status: StatusCode, headers: &HeaderMap, key: &str) -> Result<(), String> {
    if status != StatusCode::SWITCHING_PROTOCOLS {
        return Err(format!("{status} instead of 101"));
    }
    if !header(headers, &UPGRADE).eq_ignore_ascii_case("websocket") {
        return Err("no Upgrade: websocket".into());
    }
    let upgrade = header(headers, &CONNECTION)
        .split(',')
        .any(|token| token.trim().eq_ignore_ascii_case("upgrade"));
    if !upgrade {
        return Err("no Connection: Upgrade".into());
    }
    if header(headers, &SEC_WEBSOCKET_ACCEPT) != derive_accept_key(key.as_bytes()) {
        return Err("a wrong Sec-WebSocket-Accept".into());
    }
    match headers.get(SEC_WEBSOCKET_PROTOCOL) {
        Some(protocol) if protocol != PROTOCOL => Err(format!(
            "the subprotocol {}",
            String::from_utf8_lossy(protocol.as_bytes())
        )),
        _ => Ok(()),
    }
}

/// The message of a refusal: a Kubernetes `Status`'s `message`, or the body as text.
pub fn refusal_message(body: &[u8]) -> String {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["message"].as_str().map(str::to_owned))
        .unwrap_or_else(|| String::from_utf8_lossy(body).trim().to_owned())
}

/// Opens the tunnel to `port` of the machine `vmi` in `namespace`.
pub async fn portforward(
    client: &kube::Client,
    namespace: &str,
    vmi: &str,
    port: u16,
) -> Result<WsIo<TokioIo<hyper::upgrade::Upgraded>>, TunnelError> {
    let key = generate_key();
    let request = upgrade_request(&portforward_path(namespace, vmi, port), &key)
        .map_err(|e| TunnelError::Other(e.into()))?;
    let response = client
        .send(request)
        .await
        .map_err(|e| TunnelError::Other(e.into()))?;
    let status = response.status();
    if status != StatusCode::SWITCHING_PROTOCOLS {
        let body = Limited::new(response.into_body(), REFUSAL_LIMIT)
            .collect()
            .await
            .map(|b| b.to_bytes())
            .unwrap_or_default();
        return Err(TunnelError::Refused {
            status,
            message: refusal_message(&body),
        });
    }
    verify(status, response.headers(), &key)
        .map_err(|e| TunnelError::Other(anyhow::anyhow!("the tunnel's upgrade: {e}")))?;
    let upgraded = hyper::upgrade::on(response)
        .await
        .map_err(|e| TunnelError::Other(e.into()))?;
    let stream = WebSocketStream::from_raw_socket(TokioIo::new(upgraded), Role::Client, None).await;
    Ok(WsIo::new(stream))
}

/// A byte stream over KubeVirt's WebSocket framing: each write one binary message, reads the
/// binary messages' bytes in order, text and control messages skipped, a close the end.
pub struct WsIo<S> {
    stream: WebSocketStream<S>,
    /// What is left of the last binary message.
    pending: Bytes,
    ended: bool,
}

impl<S> std::fmt::Debug for WsIo<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WsIo")
            .field("pending", &self.pending.len())
            .field("ended", &self.ended)
            .finish_non_exhaustive()
    }
}

impl<S> WsIo<S> {
    /// A byte stream over an open WebSocket.
    pub fn new(stream: WebSocketStream<S>) -> Self {
        Self {
            stream,
            pending: Bytes::new(),
            ended: false,
        }
    }
}

fn io_error(error: tokio_tungstenite::tungstenite::Error) -> io::Error {
    match error {
        tokio_tungstenite::tungstenite::Error::Io(e) => e,
        other => io::Error::other(other),
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncRead for WsIo<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        loop {
            if !self.pending.is_empty() {
                let n = self.pending.len().min(buf.remaining());
                let chunk = self.pending.split_to(n);
                buf.put_slice(&chunk);
                return Poll::Ready(Ok(()));
            }
            if self.ended {
                return Poll::Ready(Ok(()));
            }
            match ready!(Pin::new(&mut self.stream).poll_next(cx)) {
                Some(Ok(Message::Binary(data))) => self.pending = data,
                Some(Ok(Message::Close(_))) | None => self.ended = true,
                // Text is not part of the stream; pings are answered by tungstenite.
                Some(Ok(_)) => {}
                Some(Err(tokio_tungstenite::tungstenite::Error::ConnectionClosed)) => {
                    self.ended = true;
                }
                Some(Err(e)) => return Poll::Ready(Err(io_error(e))),
            }
        }
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for WsIo<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        ready!(Pin::new(&mut self.stream).poll_ready(cx)).map_err(io_error)?;
        Pin::new(&mut self.stream)
            .start_send(Message::Binary(Bytes::copy_from_slice(buf)))
            .map_err(io_error)?;
        // Sent at once where the socket allows; otherwise the next write or flush sends it.
        if let Poll::Ready(Err(e)) = Pin::new(&mut self.stream).poll_flush(cx) {
            return Poll::Ready(Err(io_error(e)));
        }
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx).map_err(io_error)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match ready!(Pin::new(&mut self.stream).poll_close(cx)) {
            Ok(()) | Err(tokio_tungstenite::tungstenite::Error::ConnectionClosed) => {
                Poll::Ready(Ok(()))
            }
            Err(e) => Poll::Ready(Err(io_error(e))),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use futures::{SinkExt, StreamExt};
    use http::HeaderValue;
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

    use super::*;

    /// Both ends of a WebSocket in memory: the client side as [`WsIo`], the server side raw.
    pub(crate) async fn pair() -> (WsIo<DuplexStream>, WebSocketStream<DuplexStream>) {
        let (client, server) = tokio::io::duplex(256 * 1024);
        let client = WebSocketStream::from_raw_socket(client, Role::Client, None).await;
        let server = WebSocketStream::from_raw_socket(server, Role::Server, None).await;
        (WsIo::new(client), server)
    }

    #[test]
    fn the_request_asks_for_kubevirts_subprotocol() {
        let path = portforward_path("lab-x", "lab", 22);
        assert_eq!(
            path,
            "/apis/subresources.kubevirt.io/v1/namespaces/lab-x/virtualmachineinstances/lab/portforward/22/tcp"
        );
        let request = upgrade_request(&path, "dGhlIHNhbXBsZSBub25jZQ==").unwrap();
        assert_eq!(request.method(), http::Method::GET);
        let headers = request.headers();
        assert_eq!(headers[SEC_WEBSOCKET_PROTOCOL], "plain.kubevirt.io");
        assert_eq!(headers[UPGRADE], "websocket");
        assert_eq!(headers[CONNECTION], "Upgrade");
        assert_eq!(headers[SEC_WEBSOCKET_VERSION], "13");
    }

    #[test]
    fn only_a_proper_switch_is_accepted() {
        // RFC 6455's example key and accept value.
        let key = "dGhlIHNhbXBsZSBub25jZQ==";
        let mut headers = HeaderMap::new();
        headers.insert(UPGRADE, HeaderValue::from_static("websocket"));
        headers.insert(CONNECTION, HeaderValue::from_static("keep-alive, Upgrade"));
        headers.insert(
            SEC_WEBSOCKET_ACCEPT,
            HeaderValue::from_static("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="),
        );
        assert_eq!(
            verify(StatusCode::SWITCHING_PROTOCOLS, &headers, key),
            Ok(())
        );
        assert!(verify(StatusCode::OK, &headers, key).is_err());
        assert!(verify(StatusCode::SWITCHING_PROTOCOLS, &headers, "other").is_err());
        headers.insert(SEC_WEBSOCKET_PROTOCOL, HeaderValue::from_static(PROTOCOL));
        assert_eq!(
            verify(StatusCode::SWITCHING_PROTOCOLS, &headers, key),
            Ok(())
        );
        headers.insert(
            SEC_WEBSOCKET_PROTOCOL,
            HeaderValue::from_static("v5.channel.k8s.io"),
        );
        assert!(verify(StatusCode::SWITCHING_PROTOCOLS, &headers, key).is_err());
        headers.remove(SEC_WEBSOCKET_PROTOCOL);
        headers.insert(UPGRADE, HeaderValue::from_static("h2c"));
        assert!(verify(StatusCode::SWITCHING_PROTOCOLS, &headers, key).is_err());
    }

    #[test]
    fn a_refusal_says_why() {
        let status =
            br#"{"kind":"Status","status":"Failure","message":"VMI is not running","code":400}"#;
        assert_eq!(refusal_message(status), "VMI is not running");
        assert_eq!(refusal_message(b" dial failed \n"), "dial failed");
    }

    #[tokio::test]
    async fn writes_are_binary_messages_and_reads_skip_text() {
        let (mut io, mut server) = pair().await;
        io.write_all(b"SSH-2.0-test\r\n").await.unwrap();
        io.flush().await.unwrap();
        let first = server.next().await.unwrap().unwrap();
        assert_eq!(
            first,
            Message::Binary(Bytes::from_static(b"SSH-2.0-test\r\n"))
        );

        server.send(Message::text("ignored")).await.unwrap();
        server
            .send(Message::Binary(Bytes::from_static(b"hello ")))
            .await
            .unwrap();
        server
            .send(Message::Binary(Bytes::from_static(b"world")))
            .await
            .unwrap();
        server.close(None).await.unwrap();
        let mut read = Vec::new();
        io.read_to_end(&mut read).await.unwrap();
        assert_eq!(read, b"hello world");
    }

    #[tokio::test]
    async fn a_reader_answers_pings() {
        let (mut io, mut server) = pair().await;
        server
            .send(Message::Ping(Bytes::from_static(b"keepalive")))
            .await
            .unwrap();
        server
            .send(Message::Binary(Bytes::from_static(b"x")))
            .await
            .unwrap();
        let mut byte = [0u8; 1];
        io.read_exact(&mut byte).await.unwrap();
        // Reading on sends the pong queued while reading the ping.
        let reader = tokio::spawn(async move {
            let mut rest = Vec::new();
            let _ = io.read_to_end(&mut rest).await;
        });
        let pong = server.next().await.unwrap().unwrap();
        assert_eq!(pong, Message::Pong(Bytes::from_static(b"keepalive")));
        server.close(None).await.unwrap();
        reader.await.unwrap();
    }
}
