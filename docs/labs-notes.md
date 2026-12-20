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
  `timeout 5 bash -c 'exec 3<>"/dev/tcp/$0/$1"' <host> <port>`; `getent ahosts <name>`;
  `stat -c "%a %U %G" <path>`; `head -c 1048576 <path>`; scripts as `ExecPrincipal::Sandbox`.
- `k8s`, in the checker's pod with the virtual cluster's admin kubeconfig: `kubectl get
  <kind>[.<version>.<group>] [-n <ns> | -A] [<name>] [-l <selector>] -o json --ignore-not-found`;
  `kubectl create -f -` as `ExecPrincipal::Learner` (impersonated), then `kubectl delete -f -
  --ignore-not-found --wait=false` as the checker; `kubectl exec -n <ns> <pod> -- stat|head` for
  files. In a probe pod (`ExecTarget::Probe` with the labels of `from`): busybox `nc -z -w 5 <host>
  <port>`, `nslookup <name>`, `wget -S -O - -T 5 <url>` (GET only).

## Terminal: WebSocket, pods/exec and attach, the linux console (W3)

## Metrics exporter (W1)

## Capacity: how to measure a host (W1)

The defaults in D-126 are not measurements. This section says how to measure what one host
holds (environments per kind, provisioning time, memory and CPU per session) before raising them.
