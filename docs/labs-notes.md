# Labs: notes from external documentation

Step 13. Each external document is read once, by the worker that needs it, and summarised here
with links, so the others read this page instead. Write what the code relies on (fields, flags,
limits, versions) and the page it comes from; never a flag or limit from memory. Decisions that
follow from a page go to `docs/decisions.md` and cite it.

Format per entry: the fact, then the link and the date it was read.

## vcluster (W1)

## gVisor and the RuntimeClass (W3: the lab cluster)

The lab cluster's gVisor (D-151). Read 2026-12-20.

- Install: `https://storage.googleapis.com/gvisor/releases/release/<yyyymmdd>[.<n>]/x86_64/gvisor.tar.zstd`
  with `gvisor.tar.zstd.sha512` next to it (`sha512sum -c`); the tarball holds `runsc`,
  `containerd-shim-runsc-v1` and a `gvisor-bin/` directory, which must stay next to `runsc`.
  Requires Linux 5.9+. Release used: 20261214.0.
  https://gvisor.dev/docs/user_guide/install/
- containerd: a runtime with `runtime_type = "io.containerd.runsc.v1"`; RuntimeClass `handler: runsc`.
  Shim options in a TOML file named by the runtime's `options.ConfigPath` (with
  `TypeUrl = "io.containerd.runsc.v1.options"`); values under `[runsc_config]` become runsc flags.
  https://gvisor.dev/docs/user_guide/containerd/quick_start/,
  https://gvisor.dev/docs/user_guide/containerd/configuration/
- With the systemd cgroup driver (kind's kubelet and containerd use it) runsc needs
  `--systemd-cgroup` (`systemd-cgroup = "true"`), systemd >= 244 and cgroup v2.
  https://gvisor.dev/docs/user_guide/systemd/
- A pod runs under gVisor when its `dmesg` starts with "Starting gVisor..." (the quick start's check).
- Found here, not in the docs: runsc treats `cpuset` as a mandatory cgroup v2 controller
  (`runsc/cgroup/cgroup_v2.go`, release-20261214.0: "mandatory cgroup controller %q is missing").
  Rootless Podman nodes get only the controllers systemd delegates to the user; the default is
  `cpu io memory pids`, so gVisor pods fail until `cpuset` is delegated
  (https://rootlesscontaine.rs/getting-started/common/cgroup2/: `Delegate=cpu cpuset io memory pids`
  in `/etc/systemd/system/user@.service.d/delegate.conf`). `runsc --ignore-cgroups` would run them
  without any resource limit, so it is not used (D-151). `runsc do` in the node works (systrap).


## kind or k3s on rootless Podman (W3: the lab cluster)

`make lab-cluster` in kubesec-deploy (D-150). Read 2026-12-20.

- kind v0.33.0 (2026-08-26) defaults to Kubernetes 1.37.0 and lists node images built for it,
  which must be pinned by digest ("You *must* use the `@sha256` digest"); the lab cluster uses
  `kindest/node:v1.36.4@sha256:099e0493…` from that list. Published checksums:
  `kind-linux-amd64.sha256sum` next to the binary.
  https://github.com/kubernetes-sigs/kind/releases/tag/v0.33.0
- Rootless Podman: `KIND_EXPERIMENTAL_PROVIDER=podman`; cgroup v2 with delegation (systemd >= 252
  needs nothing more for `cpu io memory pids`); the iptables modules (`ip6_tables`, `ip6table_nat`,
  `ip_tables`, `iptable_nat`); `pids_limit = 65536` in containers.conf; inotify
  `max_user_watches = 524288`, `max_user_instances = 512`; the `k8s-file` log driver if kind cannot
  see the node's log line. Restrictions: no block storage, no NFS.
  https://kind.sigs.k8s.io/docs/user/rootless/
  On this machine (Fedora, kernel 7.3) nf_tables was enough without the `ip_tables` modules, and
  `max_user_instances` is 128 (not raised; README).
- The Podman network: `KIND_EXPERIMENTAL_PODMAN_NETWORK` names it (default `kind`); kind runs the
  node `--privileged --cgroupns=private` with `/var` on a volume and `/lib/modules` read-only
  (source: `pkg/cluster/internal/providers/podman/provision.go`, v0.33.0).
- Configuration (`kind.x-k8s.io/v1alpha4`): `nodes[].image`, `nodes[].extraMounts` (`hostPath`,
  `containerPath`, `readOnly`, `selinuxRelabel`, `propagation`), `networking.apiServerAddress` and
  `apiServerPort`, `kubeadmConfigPatches` (here `ClusterConfiguration.apiServer.certSANs`),
  `containerdConfigPatches`. https://kind.sigs.k8s.io/docs/user/configuration/
- The node's containerd (2.3.4) uses config `version = 2`, so patches use the plugin
  `io.containerd.grpc.v1.cri` (seen in the node's `/etc/containerd/config.toml`).
- Containers config override: `CONTAINERS_CONF_OVERRIDE` is loaded last, even when
  `CONTAINERS_CONF` is set (containers.conf(5)); the scripts use it for `pids_limit` only.

## The CNI: kindnet and NetworkPolicy (W3: the lab cluster)

Read 2026-12-20 (D-150).

- kind ships kindnetd; kind v0.24.0 added "out-of-the-box support for network policy via
  sigs.k8s.io/kube-network-policies". kindnet "implements Kubernetes Network Policies" through
  kube-network-policies (first packet evaluated in user space, then the verdict is cached).
  https://github.com/kubernetes-sigs/kind/releases/tag/v0.24.0,
  https://kindnet.sigs.k8s.io/docs/user/network-policies/
- kube-network-policies uses NFQUEUE with nftables and captures only packets of pods that a policy
  selects. https://kube-network-policies.sigs.k8s.io/docs/concepts/architecture/
- Measured on the lab cluster: before any policy the host had no `nfnetlink_queue`; the first
  policy made the kernel load `nfnetlink_queue` and `nft_queue` itself. Default-deny (Ingress and
  Egress) blocked pod-to-pod traffic, DNS and the registry; an egress rule to `kube-system` pods
  `k8s-app=kube-dns` on UDP and TCP 53 let DNS through while traffic stayed blocked; a rule to the
  registry's pods opened it (`make lab-cluster-verify`, netpol).

## The registry mirror (W3: the lab cluster)

Read 2026-12-20 (D-152).

- CNCF distribution as a pull-through cache: `proxy.remoteurl` (one upstream per instance),
  `ttl`; storage `filesystem`, with `delete.enabled: true` so the scheduler can remove expired
  content; config file `/etc/distribution/config.yml`.
  https://distribution.github.io/distribution/recipes/mirror/
- The image `registry:3` runs `/entrypoint.sh /etc/distribution/config.yml` as root with a volume
  at `/var/lib/registry` (its image config); the lab cluster runs `registry serve` as uid 65532.
- containerd registry hosts: `config_path = "/etc/containerd/certs.d"`; one directory per registry
  host (`certs.d/<host:port>/hosts.toml`) with `server` and `[host."<url>"]` entries, tried in
  order. https://kind.sigs.k8s.io/docs/user/local-registry/,
  https://github.com/containerd/containerd/blob/main/docs/hosts.md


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
- RBAC for exec over a WebSocket: with `AuthorizePodWebsocketUpgradeCreatePermission` (beta and on
  by default from Kubernetes 1.35, GA in 1.38) "clients must be authorized to create Pod
  subresources even when triggering their creation using a WebSocket" (`pods/exec`, `pods/attach`,
  `pods/portforward`); the upgrade itself is a GET. `gateway.yaml` grants `get` and `create` on
  `pods/exec`. https://kubernetes.io/docs/reference/command-line-tools-reference/feature-gates/
- KubeVirt's serial console is the subresource `virtualmachineinstances/console` in
  `subresources.kubevirt.io`, verb `get` (VNC: `virtualmachineinstances/vnc`, `get`;
  port-forward: `virtualmachineinstances/portforward`, `update`), as in KubeVirt's sample role.
  https://kubevirt.io/user-guide/user_workloads/accessing_virtual_machines/ (D-158)

## Metrics exporter (W1)

## Capacity: how to measure a host (W1)

The defaults in D-126 are not measurements. This section says how to measure what one host
holds (environments per kind, provisioning time, memory and CPU per session) before raising them.
