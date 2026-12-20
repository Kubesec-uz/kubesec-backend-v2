//! The `k8s` seed labs' checks against the development lab cluster (`make lab-cluster`),
//! `#[ignore]`d: `cargo test -p lab-checker --test real -- --ignored` (or `make test-labs`), with
//! `KUBESEC_LAB_KUBECONFIG` (default `~/code/Kubesec/.work/lab-cluster/kubeconfig`),
//! `KUBESEC_LABS_REGISTRY` (default `10.96.100.100:5000`) and `kubectl` on PATH.
//!
//! Until W1's vcluster driver is merged, [`HostCluster`] plays the session's virtual cluster: the
//! lab's namespace is `w2-<n>-<namespace>` on the lab cluster itself (step 13 rules), commands run
//! with the host's `kubectl` and the admin kubeconfig, and probe pods are busybox pods with the
//! `from` pod's labels. What this proves is real: the commands, their output parsing, Pod
//! Security admission, NetworkPolicy enforcement and DNS, and the time a check takes.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use lab_checker::grade::{Context, grade};
use labs::check::{CheckResult, CheckStatus};
use labs::driver::{
    DriverError, EnvironmentDriver, EnvironmentHandle, EnvironmentStatus, ExecOutput, ExecRequest,
    ExecTarget, PoolStatus, ProvisionRequest, Terminal, TerminalSize,
};
use labs::seed::{self, Builtins};
use labs::template::{EnvironmentKind, LabTemplate, SetupStep};
use tokio::io::AsyncWriteExt as _;

/// Time the cluster gets for a setup step or a learner's action.
const STEP: Duration = Duration::from_secs(180);

/// The lab cluster in place of a session's virtual cluster.
struct HostCluster {
    kubeconfig: PathBuf,
    registry: String,
    /// The lab's namespace and the host namespace standing in for it.
    namespace: (String, String),
}

impl HostCluster {
    fn new(lab_namespace: &str) -> Self {
        let home = std::env::var("HOME").unwrap_or_default();
        let kubeconfig = std::env::var("KUBESEC_LAB_KUBECONFIG").map_or_else(
            |_| PathBuf::from(home).join("code/Kubesec/.work/lab-cluster/kubeconfig"),
            PathBuf::from,
        );
        let registry = std::env::var("KUBESEC_LABS_REGISTRY")
            .unwrap_or_else(|_| "10.96.100.100:5000".to_owned());
        let n = uuid::Uuid::now_v7().simple().to_string();
        let host = format!("w2-{}-{lab_namespace}", &n[n.len() - 6..]);
        Self {
            kubeconfig,
            registry,
            namespace: (lab_namespace.to_owned(), host),
        }
    }

    /// The lab's names as the host has them.
    fn map(&self, text: &str) -> String {
        text.replace(&self.namespace.0, &self.namespace.1)
    }

    /// Runs a program; `kubectl` gets the lab cluster's kubeconfig.
    async fn run(&self, argv: &[String], stdin: Option<&[u8]>, timeout: Duration) -> ExecOutput {
        let (program, args) = argv.split_first().expect("a program");
        let mut command = tokio::process::Command::new(program);
        if program == "kubectl" {
            command.arg("--kubeconfig").arg(&self.kubeconfig);
        }
        command
            .args(args)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn().expect("spawn");
        if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
            pipe.write_all(bytes).await.expect("stdin");
        }
        match tokio::time::timeout(timeout, child.wait_with_output()).await {
            Ok(output) => {
                let output = output.expect("wait");
                ExecOutput {
                    exit_code: output.status.code().unwrap_or(-1),
                    stdout: output.stdout,
                    stderr: output.stderr,
                    timed_out: false,
                }
            }
            Err(_) => ExecOutput {
                exit_code: -1,
                stdout: Vec::new(),
                stderr: Vec::new(),
                timed_out: true,
            },
        }
    }

    async fn kubectl(&self, args: &[&str], stdin: Option<&str>) -> ExecOutput {
        let argv: Vec<String> = std::iter::once("kubectl")
            .chain(args.iter().copied())
            .map(|part| self.map(part))
            .collect();
        let stdin = stdin.map(|text| self.map(text));
        self.run(&argv, stdin.as_deref().map(str::as_bytes), STEP)
            .await
    }

    /// `kubectl` that must succeed.
    async fn must(&self, args: &[&str], stdin: Option<&str>) {
        let out = self.kubectl(args, stdin).await;
        assert_eq!(
            out.exit_code,
            0,
            "kubectl {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The template's `setup`, as the orchestrator would run it.
    async fn setup(&self, template: &LabTemplate, builtins: &Builtins) {
        let seeds = BTreeMap::new();
        for step in &template.setup {
            match step {
                SetupStep::Apply { manifest, .. } => {
                    let manifest = seed::fill(manifest, &seeds, builtins).unwrap();
                    self.must(&["apply", "-f", "-"], Some(&manifest)).await;
                }
                SetupStep::Wait {
                    target,
                    namespace,
                    r#for,
                    timeout_seconds,
                } => {
                    let timeout = format!("--timeout={}s", timeout_seconds.unwrap_or(180));
                    let wait_for = format!("--for={for}");
                    let mut args =
                        vec!["wait", target.as_str(), wait_for.as_str(), timeout.as_str()];
                    if let Some(namespace) = namespace {
                        args.extend(["-n", namespace.as_str()]);
                    }
                    self.must(&args, None).await;
                }
                // The learner's files are written by the test as the learner's action.
                _ => {}
            }
        }
    }

    async fn probe(
        &self,
        namespace: &str,
        labels: &BTreeMap<String, String>,
        request: &ExecRequest,
    ) -> ExecOutput {
        let n = uuid::Uuid::now_v7().simple().to_string();
        let name = format!("w2-probe-{}", &n[n.len() - 8..]);
        let pod = serde_json::json!({
            "apiVersion": "v1",
            "kind": "Pod",
            "metadata": {"name": name, "namespace": namespace, "labels": labels},
            "spec": {
                "terminationGracePeriodSeconds": 0,
                "automountServiceAccountToken": false,
                "containers": [{
                    "name": "probe",
                    "image": format!("{}/library/busybox:stable", self.registry),
                    "command": ["sleep", "300"],
                }],
            },
        })
        .to_string();
        // `kubectl()` and `must()` map the lab's namespace; `run()` gets it mapped once here.
        self.must(&["create", "-f", "-"], Some(&pod)).await;
        let pod_name = format!("pod/{name}");
        self.must(
            &[
                "wait",
                &pod_name,
                "--for=condition=Ready",
                "--timeout=60s",
                "-n",
                namespace,
            ],
            None,
        )
        .await;
        let host_ns = self.map(namespace);
        let mut argv: Vec<String> = ["kubectl", "exec", "-n", &host_ns, &name, "--"]
            .iter()
            .map(|part| (*part).to_owned())
            .collect();
        argv.extend(request.argv.iter().map(|part| self.map(part)));
        let out = self.run(&argv, None, request.timeout).await;
        let _ = self
            .kubectl(
                &["delete", &pod_name, "-n", namespace, "--wait=false"],
                None,
            )
            .await;
        out
    }

    async fn delete(&self) {
        let _ = self
            .kubectl(
                &["delete", "namespace", &self.namespace.0, "--wait=false"],
                None,
            )
            .await;
    }
}

#[async_trait]
impl EnvironmentDriver for HostCluster {
    fn name(&self) -> &'static str {
        "host-cluster"
    }

    fn kind(&self) -> EnvironmentKind {
        EnvironmentKind::K8s
    }

    async fn provision(&self, _: &ProvisionRequest) -> Result<EnvironmentHandle, DriverError> {
        unimplemented!("the test sets the namespace up itself")
    }

    async fn status(&self, _: &EnvironmentHandle) -> Result<EnvironmentStatus, DriverError> {
        Ok(EnvironmentStatus::Ready)
    }

    async fn exec_for_checker(
        &self,
        _: &EnvironmentHandle,
        request: &ExecRequest,
    ) -> Result<ExecOutput, DriverError> {
        Ok(match &request.target {
            ExecTarget::Checker => {
                let argv: Vec<String> = request.argv.iter().map(|part| self.map(part)).collect();
                let stdin = request
                    .stdin
                    .as_ref()
                    .map(|bytes| self.map(&String::from_utf8_lossy(bytes)).into_bytes());
                self.run(&argv, stdin.as_deref(), request.timeout).await
            }
            ExecTarget::Probe { namespace, labels } => self.probe(namespace, labels, request).await,
        })
    }

    async fn attach_terminal(
        &self,
        _: &EnvironmentHandle,
        _: TerminalSize,
    ) -> Result<Terminal, DriverError> {
        unimplemented!("no terminal in these tests")
    }

    async fn destroy(&self, _: &EnvironmentHandle) -> Result<(), DriverError> {
        self.delete().await;
        Ok(())
    }

    async fn list(&self) -> Result<Vec<EnvironmentHandle>, DriverError> {
        Ok(Vec::new())
    }

    async fn pools(&self) -> Result<Vec<PoolStatus>, DriverError> {
        Ok(Vec::new())
    }
}

/// A seed lab on the lab cluster.
struct Lab {
    cluster: HostCluster,
    template: LabTemplate,
    env: EnvironmentHandle,
    builtins: Builtins,
}

impl Lab {
    async fn start(file: &str, namespace: &str) -> Self {
        let source =
            std::fs::read_to_string(format!("{}/../../labs/{file}", env!("CARGO_MANIFEST_DIR")))
                .unwrap();
        let template = labs::validate::validate(&source).expect("valid").template;
        let cluster = HostCluster::new(namespace);
        let env = EnvironmentHandle {
            driver: "host-cluster".to_owned(),
            environment_id: uuid::Uuid::now_v7(),
            pool: "real".to_owned(),
            data: serde_json::Value::Null,
        };
        let builtins = Builtins::new(cluster.registry.clone(), env.environment_id);
        cluster.setup(&template, &builtins).await;
        Self {
            cluster,
            template,
            env,
            builtins,
        }
    }

    /// Every check, in order; the points and each check's result.
    async fn check(&self) -> (u32, BTreeMap<String, CheckResult>) {
        let seeds = BTreeMap::new();
        let answers = BTreeMap::new();
        let ctx = Context {
            env: &self.env,
            kind: EnvironmentKind::K8s,
            seeds: &seeds,
            builtins: &self.builtins,
            answers: &answers,
        };
        let mut points = 0;
        let mut results = BTreeMap::new();
        for check in &self.template.checks {
            let started = std::time::Instant::now();
            let result = grade(&self.cluster, check, &ctx).await.expect("reachable");
            eprintln!(
                "{}: {:?} {}/{} in {} ms {}",
                check.id,
                result.status,
                result.points,
                result.max_points,
                started.elapsed().as_millis(),
                result.message
            );
            assert_ne!(result.status, CheckStatus::Error, "{result:?}");
            points += result.points;
            results.insert(check.id.clone(), result);
        }
        (points, results)
    }

    async fn learner(&self, args: &[&str], stdin: Option<&str>) {
        let stdin = stdin.map(|text| seed::fill(text, &BTreeMap::new(), &self.builtins).unwrap());
        self.cluster.must(args, stdin.as_deref()).await;
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        // Best effort, also when an assertion failed.
        let _ = std::process::Command::new("kubectl")
            .arg("--kubeconfig")
            .arg(&self.cluster.kubeconfig)
            .args([
                "delete",
                "namespace",
                &self.cluster.namespace.1,
                "--wait=false",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

const FIXED_DEBUG_POD: &str = "apiVersion: v1
kind: Pod
metadata:
  name: debug
  namespace: team-a
spec:
  containers:
    - name: debug
      image: {registry}/library/busybox:stable
      command: [\"sleep\", \"3600\"]
";

#[tokio::test]
#[ignore = "needs the lab cluster (make lab-cluster)"]
async fn pss_fix_privileged_on_the_lab_cluster() {
    let lab = Lab::start("pss-fix-privileged.yaml", "team-a").await;
    // Before: the probe is refused (30); no debug pod, no privileged pod.
    let (points, results) = lab.check().await;
    assert_eq!(points, 60, "{results:?}");
    assert_eq!(results["debug-running"].status, CheckStatus::Failed);

    // Right: the pod without `privileged`.
    lab.learner(&["apply", "-f", "-"], Some(FIXED_DEBUG_POD))
        .await;
    lab.learner(
        &[
            "wait",
            "pod/debug",
            "-n",
            "team-a",
            "--for=condition=Ready",
            "--timeout=180s",
        ],
        None,
    )
    .await;
    let (points, results) = lab.check().await;
    assert_eq!(points, 100, "{results:?}");

    // Wrong: the namespace opened to `privileged` and the pod run privileged.
    lab.learner(
        &[
            "delete",
            "pod",
            "debug",
            "-n",
            "team-a",
            "--grace-period=0",
            "--force",
        ],
        None,
    )
    .await;
    lab.learner(
        &[
            "label",
            "namespace",
            "team-a",
            "pod-security.kubernetes.io/enforce=privileged",
            "--overwrite",
        ],
        None,
    )
    .await;
    let privileged = FIXED_DEBUG_POD.replace(
        "      command: [\"sleep\", \"3600\"]\n",
        "      command: [\"sleep\", \"3600\"]\n      securityContext: { privileged: true }\n",
    );
    lab.learner(&["apply", "-f", "-"], Some(&privileged)).await;
    lab.learner(
        &[
            "wait",
            "pod/debug",
            "-n",
            "team-a",
            "--for=condition=Ready",
            "--timeout=180s",
        ],
        None,
    )
    .await;
    let (points, results) = lab.check().await;
    assert_eq!(points, 40, "{results:?}");
    assert_eq!(
        results["still-enforced"].message,
        lab.template.checks[0].fail_message.clone().unwrap()
    );
}

const DEFAULT_DENY: &str = "apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: default-deny
  namespace: team-a
spec:
  podSelector: {}
  policyTypes: [Ingress, Egress]
";

const ALLOW_DNS: &str = "apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: allow-dns
  namespace: team-a
spec:
  podSelector: {}
  policyTypes: [Egress]
  egress:
    - to:
        - namespaceSelector:
            matchLabels: { kubernetes.io/metadata.name: kube-system }
          podSelector:
            matchLabels: { k8s-app: kube-dns }
      ports:
        - { protocol: UDP, port: 53 }
        - { protocol: TCP, port: 53 }
";

#[tokio::test]
#[ignore = "needs the lab cluster (make lab-cluster)"]
async fn netpol_default_deny_on_the_lab_cluster() {
    let lab = Lab::start("netpol-default-deny.yaml", "team-a").await;
    // Before: no policy, traffic open, DNS works (30).
    let (points, results) = lab.check().await;
    assert_eq!(points, 30, "{results:?}");

    // Wrong: everything denied, DNS too (20 + 50).
    lab.learner(&["apply", "-f", "-"], Some(DEFAULT_DENY)).await;
    let (points, results) = lab.check().await;
    assert_eq!(points, 70, "{results:?}");
    assert_eq!(results["dns-allowed"].status, CheckStatus::Failed);

    // Right: default deny plus DNS to kube-dns.
    lab.learner(&["apply", "-f", "-"], Some(ALLOW_DNS)).await;
    let (points, results) = lab.check().await;
    assert_eq!(points, 100, "{results:?}");
}

/// Right, another way: the field kept and set to `false` (the hint's second option), on a fresh
/// namespace.
#[tokio::test]
#[ignore = "needs the lab cluster (make lab-cluster)"]
async fn pss_fix_privileged_another_way() {
    let lab = Lab::start("pss-fix-privileged.yaml", "team-a").await;
    let unprivileged = FIXED_DEBUG_POD.replace(
        "      command: [\"sleep\", \"3600\"]\n",
        "      command: [\"sleep\", \"3600\"]\n      securityContext: { privileged: false }\n",
    );
    lab.learner(&["apply", "-f", "-"], Some(&unprivileged))
        .await;
    lab.learner(
        &[
            "wait",
            "pod/debug",
            "-n",
            "team-a",
            "--for=condition=Ready",
            "--timeout=180s",
        ],
        None,
    )
    .await;
    let (points, results) = lab.check().await;
    assert_eq!(points, 100, "{results:?}");
}

/// One policy instead of two: every pod's ingress and egress closed but port 53 to anywhere.
const DENY_ALL_BUT_DNS: &str = "apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: deny-all-but-dns
  namespace: team-a
spec:
  podSelector: {}
  policyTypes: [Ingress, Egress]
  egress:
    - ports:
        - { protocol: UDP, port: 53 }
        - { protocol: TCP, port: 53 }
";

/// Right, another way, on a fresh namespace.
#[tokio::test]
#[ignore = "needs the lab cluster (make lab-cluster)"]
async fn netpol_default_deny_another_way() {
    let lab = Lab::start("netpol-default-deny.yaml", "team-a").await;
    lab.learner(&["apply", "-f", "-"], Some(DENY_ALL_BUT_DNS))
        .await;
    let (points, results) = lab.check().await;
    assert_eq!(points, 100, "{results:?}");
}
