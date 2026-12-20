# Labs: notes from external documentation

Step 13. Each external document is read once, by the worker that needs it, and summarised here
with links, so the others read this page instead. Write what the code relies on (fields, flags,
limits, versions) and the page it comes from; never a flag or limit from memory. Decisions that
follow from a page go to `docs/decisions.md` and cite it.

Format per entry: the fact, then the link and the date it was read.

## vcluster (W1)

What the `vcluster` driver (`crates/lab-drivers/src/vcluster/`, D-134) relies on; all read 2026-12-20.

- Version 0.38.1 (chart and `ghcr.io/loft-sh/vcluster-oss:0.38.1`; virtual Kubernetes
  `ghcr.io/loft-sh/kubernetes:v1.36.8`), supports host clusters 1.35 and 1.36.
  https://github.com/loft-sh/vcluster/releases, https://www.vcluster.com/docs/vcluster/deploy/basics
- Deployed with `helm upgrade --install NAME vcluster --repo https://charts.loft.sh -n NS`; "No
  cluster-admin or cluster-wide permissions are required". The driver renders the chart once with
  `helm template` (`render.sh`, helm 3.22.2 checked against its published sha256) and applies the
  objects itself per namespace (server-side apply), so the orchestrator needs no helm.
  https://vcluster.com/docs/vcluster/deploy/basics
- The control plane runs as root by default (`controlPlane.statefulSet.security.containerSecurityContext.runAsUser: 0`);
  Pod Security `restricted` needs rootless mode (`runAsUser`/`runAsGroup` 12345, `runAsNonRoot`,
  `fsGroup` 12345), set at first deploy. The init container's context is
  `controlPlane.distro.k8s.securityContext`. https://www.vcluster.com/docs/vcluster/deploy/control-plane/kubernetes-pod/security/rootless-mode,
  https://www.vcluster.com/docs/vcluster/reference/vcluster-yaml/control-plane
- `controlPlane.statefulSet.persistence.volumeClaim.enabled: false` gives a Deployment with
  `emptyDir` data (SQLite): nothing outlives the namespace. Default resources: requests 200m CPU,
  256Mi; limit 4Gi memory (values.yaml lowers it to 1 CPU, 1Gi).
- `sync.toHost.pods.runtimeClassName`: "the runtime class to set for synced pods" — every pod
  the learner creates gets `gvisor` on the host. https://www.vcluster.com/docs/vcluster/reference/vcluster-yaml/sync
- Synced pods are named `<name>-x-<namespace>-x-<vcluster>` on the host (hashed past 63
  characters); the shell is `shell-x-default-x-vcluster`. Same page.
- `policies.networkPolicy.enabled: true` creates `vc-work-<name>` (selects
  `vcluster.loft.sh/managed-by=<name>`: the learner's pods), `vc-cp-<name>` and
  `vc-kube-dns-<name>`; workload DNS is the virtual CoreDNS on port 1053;
  `workload.publicEgress.enabled: false` removes the 0.0.0.0/0 rule and `workload.egress` adds
  rules (the registry mirror). https://vcluster.com/docs/vcluster/configure/vcluster-yaml/policies/network-policy
- `policies.podSecurityStandard` (baseline, restricted, privileged) is enforced inside the virtual
  cluster; "risk-reduction controls, not a security boundary".
  https://www.vcluster.com/docs/vcluster/reference/vcluster-yaml/policies,
  https://vcluster.com/docs/vcluster/deploy/worker-nodes/host-nodes/isolated-workloads
- The admin kubeconfig is exported to the host Secret `vc-<name>`, key `config`, server
  `https://localhost:8443` unless `exportKubeConfig.server` is set (the driver sets
  `https://vcluster:443`, the Service in the same namespace; its certificate names it — measured).
  https://www.vcluster.com/docs/vcluster/configure/vcluster-yaml/export-kube-config
- Startup time is not documented; measured below (Capacity).

## gVisor and the RuntimeClass (W1)

- A RuntimeClass names a CRI handler; gVisor's is `runsc`. A pod selects it with
  `spec.runtimeClassName`; an unknown class makes the pod fail admission. Pod overhead can be set on
  the class. https://kubernetes.io/docs/concepts/containers/runtime-class/,
  https://gvisor.dev/docs/user_guide/containerd/quick_start/,
  https://kubernetes.io/docs/concepts/scheduling-eviction/pod-overhead/ (2026-12-20)
- Platforms: systrap is the default, ptrace is no longer supported.
  https://gvisor.dev/docs/architecture_guide/platforms/ (2026-12-20)
- Inside the sandbox "resource limits are not enforced" (the host cgroup of the pod is); iptables
  support is partial. https://gvisor.dev/docs/user_guide/compatibility/ (2026-12-20)
- On this machine runsc fails every sandbox: "mandatory cgroup controller cpuset is missing"
  (rootless kind; systemd delegates only cpu, io, memory and pids to the user). The pod stays
  `ContainerCreating` with `PodReadyToStartContainers=False` and `FailedCreatePodSandBox` events;
  the driver turns that into `LAB-RUNTIME` after 90 s and reports the pool unhealthy for 10 minutes
  (D-135). Measured 2026-12-20 (W3's verify, and `tests/vcluster_real.rs`). Fix: the owner's commands in
  kubesec-deploy's README ("Lab cluster").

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

## kind or k3s on rootless Podman (W1)

W3 built the cluster (kind v0.33.0, node `kindest/node:v1.36.4`, rootless Podman); see
kubesec-deploy `lab-cluster/` and its README. The driver needs only: an API it can reach with its
kubeconfig, the `gvisor` RuntimeClass, a CNI that enforces NetworkPolicy (kindnet does, verified by
W3) and the registry mirror's containerd configuration (`certs.d`).

## kube-rs: client, exec, attach, impersonation (W1; W2 and W3 read it)

kube 5.3 (features `ws`, `runtime`), k8s-openapi 0.29 (`v1_33`), read 2026-12-20.

- `Api::exec(name, command, &AttachParams) -> AttachedProcess` (feature `ws`).
  `AttachParams::default()` is stdout and stderr; `.stdin(true)`, `.container(..)`;
  `interactive_tty()` is stdin, stdout and TTY; stderr and TTY cannot both be set.
  https://docs.rs/kube/latest/kube/api/struct.Api.html#method.exec,
  https://docs.rs/kube/latest/kube/api/struct.AttachParams.html
- `AttachedProcess`: `stdin()` (write, then `shutdown()` for EOF), `stdout()`, `stderr()`
  (each once), `take_status()` (a future of the final `Status`: `Success`, or `Failure` with
  reason `NonZeroExitCode` and a cause `ExitCode` holding the code), `terminal_size()` (a futures
  `Sender<TerminalSize { width, height }>`, TTY only). Dropping it aborts the stream, so the
  driver's terminal task owns it. https://docs.rs/kube/latest/kube/api/struct.AttachedProcess.html
- Over a WebSocket, `pods/exec` is authorized as `get` and, with
  AuthorizePodWebsocketUpgradeCreatePermission (beta, on from 1.35), also `create`.
  https://kubernetes.io/docs/reference/command-line-tools-reference/feature-gates/
- Server-side apply: `Api::patch(name, &PatchParams::apply(manager).force(), &Patch::Apply(obj))`;
  untyped objects through `DynamicObject` with `ApiResource::from_gvk_with_plural`.
  https://docs.rs/kube/latest/kube/api/struct.PatchParams.html
- The client is made from a kubeconfig file (`Kubeconfig::read_from`,
  `Config::from_custom_kubeconfig`). The workspace links rustls with both aws-lc-rs and ring, so
  `lab_drivers::client` installs aws-lc-rs as the process provider first, or the first TLS
  connection panics (measured 2026-12-20).
- Impersonation: the checker's `Learner` principal runs `kubectl --as=system:serviceaccount:default:learner`
  in the toolbox, as the virtual cluster's admin (who may impersonate); `kubectl auth whoami`
  answers the learner's name (verified on the lab cluster 2026-12-20).
- The driver learns its own user name with a SelfSubjectReview (`authentication.k8s.io/v1`), for
  the RoleBinding it gives itself in each namespace (verified on the lab cluster 2026-12-20).

## Network policies, ResourceQuota, LimitRange, Pod Security (W1)

Read 2026-12-20.

- NetworkPolicies are additive allow lists; a pod selected by any policy of a type is denied what
  no policy allows. A default deny of egress also blocks DNS, which must be allowed (kube-dns:
  `k8s-app=kube-dns`, port 53 UDP and TCP). Namespaces carry `kubernetes.io/metadata.name`.
  https://kubernetes.io/docs/concepts/services-networking/network-policies/,
  https://kubernetes.io/docs/tasks/administer-cluster/dns-debugging-resolution/
- The driver's set per namespace: `kubesec-default-deny` (all pods, ingress and egress), the
  chart's `vc-work`, `vc-cp`, `vc-kube-dns` (learner pods reach only the virtual cluster's API and
  CoreDNS, each other, and the mirror: namespace `kubesec-lab-registry`, pods
  `app.kubernetes.io/name=lab-registry`, TCP 5000), and `kubesec-toolbox` (the toolbox reaches only
  the control plane's 8443 and host DNS).
- ResourceQuota `limits.cpu`, `limits.memory`, `requests.*`, `pods`, `services.nodeports`,
  `services.loadbalancers`, `persistentvolumeclaims`, `requests.storage`; with a cpu or memory
  quota every container must declare them, so a LimitRange gives defaults.
  https://kubernetes.io/docs/concepts/policy/resource-quotas/,
  https://kubernetes.io/docs/concepts/policy/limit-range/
- Pod Security Admission labels: `pod-security.kubernetes.io/<enforce|audit|warn>` and
  `-version`. `restricted` needs `runAsNonRoot`, `seccompProfile` RuntimeDefault or Localhost,
  `allowPrivilegeEscalation: false`, `capabilities.drop: [ALL]`, no host namespaces or hostPath.
  https://kubernetes.io/docs/concepts/security/pod-security-admission/,
  https://kubernetes.io/docs/concepts/security/pod-security-standards/
- `automountServiceAccountToken` on the pod overrides the ServiceAccount's.
  https://kubernetes.io/docs/tasks/configure-pod-container/configure-service-account/
- RBAC: creating a Role or RoleBinding needs every right it grants, or `escalate`/`bind`.
  https://kubernetes.io/docs/reference/access-authn-authz/rbac/#privilege-escalation-prevention-and-bootstrapping

## The `linux` driver: KubeVirt, Kata Containers, a hardened systemd container (W2)

The choice is KubeVirt (owner's preference, D-127; D-147). Kata Containers and a hardened systemd
container were not read further. All pages below were read on 2026-12-20.

Release and install:
- The latest stable release is v1.10.0 (2026-11-18). It "is built for Kubernetes v1.37 and
  additionally supported for the previous two versions", so it supports the lab cluster's 1.36.
  https://github.com/kubevirt/kubevirt/releases/tag/v1.10.0, https://kubevirt.io/user-guide/release_notes/
- The install steps are: the operator, then the CR, each with `kubectl apply --server-side -f
  …/releases/download/<v>/kubevirt-{operator,cr}.yaml`, then `kubectl -n kubevirt wait kv kubevirt
  --for condition=Available`.
  - The apiserver needs `--allow-privileged=true`, because virt-handler is a privileged DaemonSet.
  - `spec.configuration.developerConfiguration.useEmulation: true` is "only if hardware
    virtualization is not available". https://kubevirt.io/user-guide/cluster_admin/installation/
- The kind quickstart adds nothing for kind nodes: no `/dev/kvm` passthrough, no rootless, no
  Podman. https://kubevirt.io/quickstart_kind/
- Uninstall in this order: delete the CR (wait), then the `v1.subresources.kubevirt.io`
  APIService, the `virt-api-mutator` and `virt-operator-validator` / `virt-api-validator`
  webhooks, then the operator manifest.
  https://kubevirt.io/user-guide/cluster_admin/updating_and_deletion/
- Rootless Podman: a rootless container "cannot have more privileges than the user that launched
  it". https://docs.podman.io/en/latest/markdown/podman-run.1.html
- Rootless kind needs cgroup v2 and `Delegate=yes`. https://kind.sigs.k8s.io/docs/user/rootless/
- kind's "too many open files" known issue: raise `fs.inotify.max_user_instances` to 512 and
  `max_user_watches` to 524288.
  https://kind.sigs.k8s.io/docs/user/known-issues/#pod-errors-due-to-too-many-open-files

Measured on this machine, 2026-12-20, with v1.10.0 on the rootless kind cluster `kubesec-lab`
(Kubernetes v1.36.4, Podman 6.2.1, `/dev/kvm` mode 666 and mounted into the node). KubeVirt does
not come up, and it was uninstalled again:
- virt-controller and virt-exportproxy exit with "Failed to create an inotify watcher … too many
  open files". The host has `fs.inotify.max_user_instances=128`.
- The virt-handler init container `virt-launcher` fails on `chmod o+rw /dev/kvm` with
  "Operation not permitted". Inside the node's user namespace the device belongs to an unmapped
  host root, so even a privileged pod may not change its mode. This needs a rootful node, not a
  setting.
- `spec.customizeComponents.patches[]` (`resourceType`, `resourceName`, `patch`, `type`: json or
  strategic) patches KubeVirt's own objects. The valid resource types include Deployment and
  DaemonSet. "If the patch created is invalid KubeVirt will not be able to update or deploy the
  system." https://kubevirt.io/user-guide/cluster_admin/customize_components/

The stand-in for tests, measured 2026-12-20: `registry.access.redhat.com/ubi9/ubi-init` under the
lead's rootless Podman (`--systemd=always`) runs systemd 252 with journald. It has python3, curl,
getent, bash and `systemd-cat`. A unit with `DynamicUser=yes` fails there with status
217/USER, while `User=nobody` works. `bins/lab-checker/tests/real_linux.rs` uses it.

Machines (from these pages; nothing here ran):
- containerDisk is ephemeral, which is right for a lab: it is "not a good solution for any
  workload that requires persistent root disks across VM restarts".
- Images: `quay.io/containerdisks/fedora:latest` (the docs' examples) and the containerdisks
  project's centos-stream, fedora, ubuntu, debian, almalinux and others. "Images which don't work
  out of the box for kubevirt will not be published."
  - No KubeVirt page says which images have systemd and journald. This must be checked on the
    image chosen.
  - https://kubevirt.io/user-guide/storage/disks_and_volumes/, https://github.com/kubevirt/containerdisks
- cloud-init: use `volumes[].cloudInitNoCloud.userData` (`#cloud-config`) or `secretRef` (Secret key
  `userdata`). NoCloud is preferred. https://kubevirt.io/user-guide/user_workloads/startup_scripts/
- Root commands from outside:
  - The v1.10.0 API has no exec or guest-exec subresource. The guest-agent subresources
    (`guestosinfo`, `userlist`, `filesystemlist`) are read-only.
    https://kubevirt.io/api-reference/v1.10.0/operations.html,
    https://kubevirt.io/user-guide/user_workloads/guest_agent_information/
  - The documented way is SSH through the `portforward/{port}` subresource (GET, a WebSocket
    tunnel), with a key put in by `accessCredentials[].sshPublicKey` (`propagationMethod.noCloud`
    or `qemuGuestAgent`). So the driver's `exec_for_checker` and setup are SSH as root over that
    tunnel, with a key only the platform holds.
  - The serial console is `GET …/virtualmachineinstances/{name}/console` (the terminal).
  - https://kubevirt.io/user-guide/user_workloads/accessing_virtual_machines/
- Isolation:
  - VMI labels pass to the virt-launcher pod, and NetworkPolicy alone controls network isolation.
    By default every VMI in a namespace is reachable.
    https://kubevirt.io/user-guide/network/networkpolicy/
  - Use the masquerade binding (NAT behind the pod IP), because without `interfaces` the default
    is bridge. https://kubevirt.io/user-guide/network/interfaces_and_networks/
- Resources:
  - Memory is `domain.memory.guest` or `resources.requests.memory`, plus overhead.
  - The CPU request is 1/10 per vCPU by default, and there are no limits unless the namespace's
    ResourceQuota has limits; then KubeVirt sets 1 CPU per vCPU and twice the memory.
  - https://kubevirt.io/user-guide/compute/resources_requests_and_limits/
- Pools:
  - `VirtualMachinePool` keeps a number of VMs ready. The v1.10.0 API has
    `pool.kubevirt.io/v1beta1`, although the guide still shows v1alpha1.
  - A VM leaves its pool when its `ownerReferences` are removed, which is how a warm VM is given
    to a session. https://kubevirt.io/user-guide/user_workloads/pool/
  - No official page gives a boot or start time.
- Rights: KubeVirt v1.10.0's `kubevirt.io:edit` grants `get` on `virtualmachineinstances/console`,
  `vnc` and `portforward`. The checker's own role grants only what it uses
  (kubesec-deploy `lab-cluster/rbac/checker.yaml`).
  https://kubevirt.io/user-guide/cluster_admin/authorization/

## The KubeVirt driver (D-166)

Read on 2026-12-20, from KubeVirt v1.10.0's source. `RAW` stands for
`https://raw.githubusercontent.com/kubevirt/kubevirt/v1.10.0`. The facts below are what
`crates/lab-drivers/src/linux/kubevirt/` relies on.

**The port-forward tunnel**, `GET /apis/subresources.kubevirt.io/v1/namespaces/{ns}/virtualmachineinstances/{name}/portforward/{port}/tcp`:
- It is a WebSocket upgrade. The client offers the subprotocol `plain.kubevirt.io`, and virt-api's
  Upgrader echoes it (`RAW/staging/src/kubevirt.io/client-go/subresources/constants.go`,
  `.../kubevirt/typed/core/v1/websocket.go`).
- Each write is one binary message holding the raw bytes, with no channel byte. The reader drops
  other data messages, and a close is EOF (`websocket.go`: `binaryWriter`, `binaryReader`).
- virt-api decodes the WebSocket itself on this path. It pings every second ("keep alive"), and its
  read deadline of one minute is extended only by pongs. A client that does not answer pings loses
  the tunnel after about a minute (`RAW/pkg/virt-api/rest/streamer.go`, `keepAliveClientStream`).
  tokio-tungstenite queues the pong when it reads a ping and sends it on its next read or flush, so
  the driver's reader keeps polling while a session is open.
- virt-api fetches, validates and dials before it upgrades. A refusal is therefore a plain HTTP
  error with a JSON `Status` body: 400 when the VMI is not running or not on the pod network, 409
  when it is paused, 404 when it is not found, and 500 "dialing VM" when the machine does not answer
  (`streamer.go`, `RAW/pkg/virt-api/rest/portforward.go`, `dialers.go`). The driver retries 500,
  502 and 503, and treats 404 as gone.
- virt-api dials the virt-launcher pod's IP from its own pod in namespace `kubevirt`. The guest's
  own address is never used (`RAW/pkg/virt-api/rest/dialers.go`, `resolveTargetIP`). virt-api pods
  carry `kubevirt.io: virt-api` (`RAW/pkg/virt-operator/resource/generate/components/deployments.go`),
  and a VMI's labels are copied to its launcher pod (`RAW/pkg/virt-controller/services/template.go`).
  So the machine's NetworkPolicy admits TCP 22 from exactly those pods, and the ports of the
  template's outside checks (D-168).
- The masquerade binding passes every port to the guest when the interface lists no `ports`: "If
  the ports section is missing, all ports forwarded into the VM"
  (https://kubevirt.io/user-guide/network/interfaces_and_networks/, read 2026-12-20). The
  driver's interface lists none, so the NetworkPolicy alone decides which ports virt-api reaches.
- An outside check (D-168) uses the same tunnel to the check's port. The upgrade means the
  machine accepted the connection. virt-api's 500 with "dialing VM" means it refused it
  (`dialers.go`: `k8serrors.NewInternalError(fmt.Errorf("dialing VM: %w", err))`, made before the
  upgrade). Other refusals are the check's error, and 404 means the machine is gone. virt-api's
  `net.Dial` sets no timeout of its own, so a port behind a dropping firewall gives no answer at
  all. The driver then opens port 22 the same way, and reads the port as closed only if SSH
  answers.
- The RBAC verb is `get`: the authorizer maps GET and HEAD on the subresource to `get`
  (`RAW/pkg/virt-api/rest/authorizer.go`), and the shipped admin and edit roles grant `get`
  (`RAW/pkg/virt-operator/resource/generate/rbac/cluster.go`). The user guide's custom-role example
  (https://kubevirt.io/user-guide/user_workloads/accessing_virtual_machines/) says `update`; the
  source wins.
- The containerdisks project verifies every image it publishes by logging in over SSH through this
  same tunnel on port 22 (https://github.com/kubevirt/containerdisks, `pkg/tests/ssh.go`).

**The serial console, and why the terminal does not use it.** A new console connection closes the
previous one without a close frame (`RAW/pkg/virt-handler/rest/console.go`, `newStopChan`). The
console carries no window size.

**The machine:**
- The masquerade binding has to be named. Without `interfaces` the default is bridge
  (https://kubevirt.io/user-guide/network/interfaces_and_networks/).
- cloud-init `secretRef`: the Secret's key is `userdata` or `userData` (`RAW/pkg/cloud-init/cloud-init.go`).
- Images are `quay.io/containerdisks/<name>:<tag>` on fixed release tags. ubuntu (26.04, 24.04,
  22.04), centos-stream (10, 9) and almalinux (10, 9) have no `latest` tag at all; fedora and debian
  do, and it moves (quay.io tag API).
- Resources: with no limits set and no ResourceQuota limits, KubeVirt sets none. A memory limit "has
  to be more than memory requests + overhead", and only the 32Mi default overhead is published
  (https://kubevirt.io/user-guide/compute/resources_requests_and_limits/).
- Readiness: a `readinessProbe` with `tcpSocket` on the VMI
  (https://kubevirt.io/user-guide/user_workloads/liveness_and_readiness_probes/).

**Inside the machine** (cloud-init and systemd man pages, read for D-166):
- cloud-init: `ssh_pwauth: false`, `disable_root: true`, `ssh_deletekeys: true`, `ssh_keys` with
  `ed25519_private` and `ed25519_public` (the per-environment host key), and `users` (giving a list
  replaces the image's default user). https://cloudinit.readthedocs.io/en/latest/reference/modules.html
- `systemd-run --pipe --wait`: "If systemd-run waits for the service to terminate, the return value
  will be propagated from the service". `--collect` and `-p` take unit properties: `User=`,
  `MemoryMax=`, `MemorySwapMax=`, `RuntimeMaxSec=`, `NoNewPrivileges=`, `PrivateTmp=`,
  `ProtectSystem=strict`, `ProtectHome=read-only`
  (https://www.freedesktop.org/software/systemd/man/latest/systemd-run.html, `systemd.exec.html`,
  `systemd.resource-control.html`, `systemd.service.html`).

## Template parsing: YAML with positions, JSON Schema, regex (W2)

- saphyr 0.4.1 (YAML 1.2): `MarkedYaml::load_from_str(&str) -> Result<Vec<MarkedYaml>, ScanError>`
  (trait `LoadableYamlNode`), one node per document; each node has `span.start: Marker` with
  `line()` 1-based and `col()` 0-based (in characters); `data: YamlData` (`Value(Scalar)`,
  `Sequence`, `Mapping` as an insertion-ordered `LinkedHashMap`, `Tagged`, `Alias`, `BadValue`,
  `Representation`). `ScanError::marker()`, `info()`. Duplicate keys are an error by default.
  Aliases are expanded by cloning the anchor's subtree, bounded by an alias budget of 100 000 nodes
  (the "billion laughs" guard). https://docs.rs/saphyr/0.4.1/saphyr/struct.MarkedYaml.html and
  the crate source (`loader.rs`, saphyr-parser `scanner.rs`), read 2026-12-20.
- jsonschema 0.66.1: `jsonschema::draft7::new(&Value) -> Result<Validator, _>`;
  `validator.iter_errors(&instance)` yields every error; `error.instance_path().as_str()` is a JSON
  Pointer (`/checks/2/expect`); `Display` is the message. Default features resolve remote `$ref`
  over HTTP and files; `default-features = false` (what we use: the schema is embedded and has
  only local `#/definitions` refs) turns that off. https://docs.rs/jsonschema/0.66.1/jsonschema/,
  read 2026-12-20.
- regex 1: no look-around and no backreferences (linear time); `RegexBuilder::size_limit` bounds
  a compiled program (we use 1 MiB). https://docs.rs/regex/1/regex/#syntax, read 2026-12-20.
- serde_json_path 0.7.2: JSONPath per RFC 9535; `JsonPath::parse("$.a")?.query(&value).all()`.
  https://docs.rs/serde_json_path/0.7.2/serde_json_path/, read 2026-12-20.

## Rego / OPA (W2)

- regorus 0.15.0 (a Rego interpreter in Rust, used instead of the OPA binary): `Engine::new()`,
  `add_policy(path: String, rego: String) -> Result<String>` (returns the package, `data.lab`),
  `set_input(Value)` with `Value::from_json_str`, `eval_rule(rule: String) -> Result<Value>`. "Evaluating
  a non-existent rule is an error"; a rule that exists but does not hold is `Value::Undefined`.
  The engine "defaults to v1" of Rego (`contains`, `if`, `some x in` work; `set_rego_v0(true)` for
  old syntax). `set_execution_timer_config(ExecutionTimerConfig { limit, check_interval })` bounds
  the wall-clock time of an evaluation (we use 2 s). "By default all features are enabled"; we
  build with `default-features = false, features = ["std", "arc", "regex"]` (no HTTP, no
  coverage). https://docs.rs/regorus/0.15.0/regorus/ and
  https://docs.rs/regorus/0.15.0/regorus/struct.Engine.html, read 2026-12-20.
- A `policy` check passes when `data.lab.deny` is an empty set over
  `input.objects` (the objects of `collect`, as `kubectl get -o json` returns them). Placeholders
  apply to Rego too, so a Rego set literal `{x}` is written `{{x}}` (D-128).

## Commands the checker runs (W2; W1's and W3's drivers and probe images provide them)

Every check becomes commands through `EnvironmentDriver::exec_for_checker`
(`bins/lab-checker/src/grade.rs`); the fake driver's scripted answers match their argv prefixes.

- `linux`, as root on the machine (`ExecTarget::Checker`): `systemctl is-active|is-enabled <unit>`;
  `curl -sS -o - -w "\n%{http_code}" --max-time 5 -X <method> <url>`;
  `timeout 5 bash -c 'exec 3<>"/dev/tcp/$0/$1"' <host> <port>`; `timeout 6 getent ahosts <name>`;
  `stat -c "%a %U %G" <path>`; `head -c 1048576 <path>`; scripts as `ExecPrincipal::Sandbox`.
- `linux`, `http` and `tcp` checks `from: outside` (D-168): no command. The driver opens a
  connection to the machine's port from outside it (`EnvironmentDriver::connect_outside`, 5 s);
  `tcp` asks only whether it opens, and `http` sends `METHOD <path> HTTP/1.1` with `Host:
  machine:<port>`, `User-Agent: kubesec-lab-checker` and `Connection: close` (hyper's HTTP/1.1
  client, 5 s) and reads up to 64 Ki characters of the body. The fake driver answers what
  `FakeDriver::listen` scripts; unscripted ports are closed.
- `k8s`, in the checker's pod with the virtual cluster's admin kubeconfig: `kubectl get
  <kind>[.<version>.<group>] [-n <ns> | -A] [<name>] [-l <selector>] -o json --ignore-not-found`;
  `kubectl create -f -` as `ExecPrincipal::Learner` (impersonated), then `kubectl delete -f -
  --ignore-not-found --wait=false` as the checker; `kubectl exec -n <ns> <pod> -- stat|head` for
  files. In a probe pod (`ExecTarget::Probe` with the labels of `from`): busybox `timeout 6 nc -z
  -w 5 <host> <port>`, `timeout 6 nslookup <name>`, `timeout 6 wget -S -O - -T 5 <url>` (GET
  only). Images come from the mirror as `{registry}/library/<name>:<tag>`; without `library/`
  the pull fails (measured on the lab cluster, 2026-12-20).
- `timeout 6` is there because a name lookup is not bounded by `nc -w`, `wget -T` or `getent`.
  When a NetworkPolicy blocks DNS, the lookup outlasted the check's 10 s on the lab cluster, so a
  correct block was scored as the environment's error. Measured 2026-12-20.
- On the vcluster driver a probe command gets 18 s, not 10 (D-180): `kubectl run --rm -i` starts a
  pod in the virtual cluster, synced and run under gVisor (1.1 s on an idle lab host). With the
  3 s wait and a 6 s blocked lookup, the whole took 11.1–11.8 s. Measured 2026-12-21.
- Probe pods must wait about 3 s after Ready before use. kindnet (the lab cluster's CNI) began
  enforcing NetworkPolicy on a new pod about 1.7 s after it was Ready. Until then its traffic was
  open: a DNS query that a policy denies was answered. Measured twice, 2026-12-20. So every
  probe command is sent as `sh -c 'sleep 3; exec "$@"' sh <command>`.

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
  port-forward: `virtualmachineinstances/portforward`, `get` in KubeVirt's source and shipped roles;
  the user guide's sample role says `update`).
  https://kubevirt.io/user-guide/user_workloads/accessing_virtual_machines/ (D-158). Since D-166,
  the gateway uses port-forward (SSH), not the console.

## Metrics exporter (W1)

- Prometheus text format 0.0.4: `Content-Type: text/plain; version=0.0.4`, `# HELP` and `# TYPE`
  lines before the samples of a family, histograms as `_bucket{le=..}` (cumulative, ending with
  `+Inf`), `_sum` and `_count`. https://prometheus.io/docs/instrumenting/exposition_formats/ (2026-12-20)
- lab-orchestrator's `/metrics`: `kubesec_lab_sessions{state}`, `kubesec_lab_queue_length`,
  `kubesec_lab_environments{pool}`, `kubesec_lab_capacity{pool}`,
  `kubesec_lab_provisioning_seconds{kind}` (histogram, 1–600 s). Written by hand (D-132).

## Capacity: how to measure a host (W1)

The defaults in D-126 are not measurements. This section says how to measure what one host
holds (environments per kind, provisioning time, memory and CPU per session) before raising them.

Method (k8s pool):
1. Run `cargo test -p lab-drivers --test vcluster_real -- --ignored --nocapture --test-threads 1`
   with `KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG` and `KUBESEC_LABS_REGISTRY`; it prints the time to
   the objects, to the control plane, to the toolbox answering, and to the namespace being gone.
   Run it twice: the first run pulls the images (cold), the second shows the steady state.
2. While an environment lives, read the kubelet's summary (there is no metrics-server on the lab
   cluster): `kubectl get --raw /api/v1/nodes/<node>/proxy/stats/summary`, the pods of the
   namespace: `memory.workingSetBytes`, `cpu.usageNanoCores`, `ephemeral-storage.usedBytes`
   (used 2026-12-20 on the lab cluster).
3. Read the node's allocatable (`kubectl get node -o jsonpath='{.status.allocatable}'`).
4. Per session = control plane + toolbox + CoreDNS + shell + the template's own workloads (its
   `resources` are the quota on top of the platform's allowance, 4 CPU / 2.5 GiB of limits since D-180). Capacity is the
   smallest of: allocatable memory / per-session memory, allocatable CPU / per-session CPU under
   load, `pods` (110 per node by default) / pods per session; keep 20 % free. Set it with
   `KUBESEC_LABS_K8S_CAPACITY`.

Measured 2026-12-20 on this machine (kind, one node: 22 CPU, 62 GiB allocatable, 110 pods):
- Cold (images pulled through the internet and the mirror): control plane ready 48.6 s; toolbox
  ready 25 s more.
- Warm: objects applied 0.1 s; control plane ready 19.4 s; toolbox answering 33.4–34.5 s
  (waits for the exported kubeconfig Secret); namespace gone 11.1 s after the delete (42.9 s
  with a running CoreDNS).
- Whole flow through lab-orchestrator (`KUBESEC_LABS_DRIVER=real`, capacity 1, two queued
  sessions): the first left the queue at once, failed with `LAB-RUNTIME` 125 s later (gVisor) and
  its namespace was gone; the pool turned unhealthy and the second stayed queued.
- Idle use: control plane 281–286 MiB working set, 25–73 mCPU; 446 MiB ephemeral storage (the
  Kubernetes binaries copied into `emptyDir`); toolbox under 1 MiB.
- Not measured here: the shell, CoreDNS and learner pods under gVisor (runsc cannot start on this
  host, see gVisor above). Until they are, plan about 0.5 GiB of platform memory per session
  plus the template's memory; on this node that is far above the pod limit, so pods bound
  capacity: about 9 pods per session (3 platform, shell, about 5 of the lab) gives 12 per node at
  most, 9 with 20 % free. The default stays 4 until gVisor runs here and the numbers are
  re-measured.

Measured 2026-12-21 on the step 14 test lab host, labelled **8 vCPU / 19 GiB nested-virt test VM**
(VirtualBox VM "kuber", k3s, one node: 8 cores, 19.3 GiB allocatable, gVisor shell). The test is
`make test-labs-capacity LAB_KUBECONFIG=… KUBESEC_CAPACITY_STEPS=1,2,4,6,8,10
CAPACITY_TEST=k8s_environments_at_once` (`crates/lab-drivers/tests/capacity_real.rs`), with images
cached:
- Ready (control plane, CoreDNS, toolbox and the learner's shell under gVisor): 37.6 s alone;
  37.7–39.7 s for 6 at once; at 8 and 10 most took 41–47 s and one to four took 69.7–73.5 s.
- Per idle session: about 0.44 GiB working set, requests 0.29 CPU and 0.44 GiB, 4 pods. Idle host
  5.5 GiB working set and 23 pods; 10 sessions 9.9 GiB and 63 pods.
- Removal: 12.1–21.1 s.
- Limits proposed from these numbers: D-179 (6 sessions at once, warm pools 2 in all). Linux
  machines could not be measured there: a lab VM's boot stopped the whole VirtualBox VM (D-176).
