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
- Probe pods must wait about 3 s after Ready before use. kindnet (the lab cluster's CNI) began
  enforcing NetworkPolicy on a new pod about 1.7 s after it was Ready. Until then its traffic was
  open: a DNS query that a policy denies was answered. Measured twice, 2026-12-20. This applies
  to the vcluster driver's probe pods; `bins/lab-checker/tests/real.rs` waits 3 s.

## Terminal: WebSocket, pods/exec and attach, the linux console (W3)

## Metrics exporter (W1)

## Capacity: how to measure a host (W1)

The defaults in D-126 are not measurements. This section says how to measure what one host
holds (environments per kind, provisioning time, memory and CPU per session) before raising them.
