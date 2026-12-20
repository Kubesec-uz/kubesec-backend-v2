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

## Template parsing: YAML with positions, JSON Schema, regex (W2)

## Rego / OPA (W2)

## Terminal: WebSocket, pods/exec and attach, the linux console (W3)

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
   `resources` are the quota on top of the platform's 3 CPU / 2 GiB allowance). Capacity is the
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
