# Labs: notes from external documentation

Step 13. Each external document is read once, by the worker that needs it, and summarised here
with links, so the others read this page instead. Write what the code relies on (fields, flags,
limits, versions) and the page it comes from; never a flag or limit from memory. Decisions that
follow from a page go to `docs/decisions.md` and cite it.

Format per entry: the fact, then the link and the date it was read.

## vcluster (W1)

## gVisor and the RuntimeClass (W1)

## kind or k3s on rootless Podman (W1)

## kube-rs: client, exec, attach, impersonation (W1; W2 and W3 read it)

## Network policies, ResourceQuota, LimitRange, Pod Security (W1)

## The `linux` driver: KubeVirt, Kata Containers, a hardened systemd container (W2)

## Template parsing: YAML with positions, JSON Schema, regex (W2)

## Rego / OPA (W2)

## Terminal: WebSocket, pods/exec and attach, the linux console (W3)

terminal-gateway's socket (D-155 to D-157). Read 2026-12-20.

- axum 0.8.9 (the workspace's version, `Cargo.lock`), `axum::extract::ws`:
  `WebSocketUpgrade::on_upgrade` hands over the socket; `max_message_size` defaults to 64 MB and
  `max_frame_size` to 16 MB (the gateway sets 64 KiB for both); read and write buffers default to
  128 KiB. "Ping messages will be automatically responded to by the server", so the gateway never
  answers WebSocket pings itself (the protocol's JSON `ping`/`pong` is separate, for proxies).
  Closing: after sending a close frame "you may still read messages, but attempts to send another
  message will error"; on receiving one, axum answers it. The gateway sends its close frame and
  waits up to 2 s for the browser's.
  https://docs.rs/axum/0.8.9/axum/extract/ws/struct.WebSocketUpgrade.html,
  https://docs.rs/axum/0.8.9/axum/extract/ws/enum.Message.html
- redis 1.8.5, `redis::aio::PubSub`: `psubscribe(pattern)`, `subscribe(channel)`,
  `into_on_message()` (a stream of `Msg`); a connection dedicated to RESP2 pub/sub. The gateway
  uses one per instance with a pattern for every session's channel and resubscribes with backoff
  when it drops (as the live chat hub does). Glob characters (`*`, `?`, `[`) in
  `KUBESEC_REDIS_PREFIX` would widen the pattern; the prefix is plain text.
  https://docs.rs/redis/1.8.5/redis/aio/struct.PubSub.html
- Prometheus text format: `Content-Type: text/plain; version=0.0.4`; one `# HELP` and one
  `# TYPE <name> gauge` line before the first sample; the last line ends with a line feed.
  https://prometheus.io/docs/instrumenting/exposition_formats/
- How a real driver attaches (`pods/exec` for `k8s`, the console for `linux`) is the driver's
  (W1, W2); the gateway only calls `EnvironmentDriver::attach_terminal`. The gateway's RBAC is
  `lab-cluster/rbac/gateway.yaml` in kubesec-deploy.

## Metrics exporter (W1)

## Capacity: how to measure a host (W1)

The defaults in D-126 are not measurements. This section says how to measure what one host
holds (environments per kind, provisioning time, memory and CPU per session) before raising them.
