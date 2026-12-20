//! The vcluster driver against the real lab cluster (step 13, W1). Ignored by default; run with
//! `KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG=<kubeconfig> KUBESEC_LABS_REGISTRY=<mirror>
//! cargo test -p lab-drivers --test vcluster_real -- --ignored --nocapture --test-threads 1`.
//! Each test removes the namespace it creates and prints its timings.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::{Duration, Instant};

use lab_drivers::Role;
use lab_drivers::vcluster::{VclusterConfig, VclusterDriver};
use labs::driver::{
    EnvironmentDriver, EnvironmentHandle, EnvironmentStatus, ExecPrincipal, ExecRequest,
    ExecTarget, ProvisionRequest, TerminalSize,
};
use labs::session::ProvisioningStepKey;
use labs::template::{EnvironmentKind, EnvironmentOptions, Resources};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

fn driver() -> VclusterDriver {
    VclusterDriver::new(VclusterConfig::from_env(Role::Orchestrator).unwrap())
}

fn request() -> ProvisionRequest {
    ProvisionRequest {
        environment_id: Uuid::now_v7(),
        kind: EnvironmentKind::K8s,
        template_id: "w1-real-test".into(),
        template_version: 1,
        resources: Resources {
            cpu: "1".into(),
            memory: "1Gi".into(),
            ttl_minutes: 30,
            extend_minutes: 0,
            max_extends: 0,
        },
        options: EnvironmentOptions::default(),
        outside_ports: Vec::new(),
    }
}

fn exec(principal: ExecPrincipal, argv: &[&str]) -> ExecRequest {
    ExecRequest {
        target: ExecTarget::Checker,
        principal,
        argv: argv.iter().map(|a| (*a).to_string()).collect(),
        stdin: None,
        timeout: Duration::from_secs(30),
        memory_limit_mib: None,
    }
}

/// Polls until `done` holds for the status, or panics after `limit`.
async fn wait(
    driver: &VclusterDriver,
    env: &EnvironmentHandle,
    limit: Duration,
    done: impl Fn(&EnvironmentStatus) -> bool,
) -> EnvironmentStatus {
    let start = Instant::now();
    loop {
        let status = driver.status(env).await.unwrap();
        if done(&status) {
            return status;
        }
        assert!(start.elapsed() < limit, "still {status:?} after {limit:?}");
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn checker_ready(driver: &VclusterDriver, env: &EnvironmentHandle) -> bool {
    let out = driver
        .exec_for_checker(
            env,
            &exec(ExecPrincipal::Checker, &["kubectl", "get", "ns"]),
        )
        .await;
    matches!(out, Ok(out) if out.exit_code == 0)
}

async fn destroy(driver: &VclusterDriver, env: &EnvironmentHandle) {
    let start = Instant::now();
    driver.destroy(env).await.unwrap();
    wait(driver, env, Duration::from_secs(180), |s| {
        *s == EnvironmentStatus::Gone
    })
    .await;
    while driver
        .list()
        .await
        .unwrap()
        .iter()
        .any(|h| h.environment_id == env.environment_id)
    {
        assert!(
            start.elapsed() < Duration::from_secs(180),
            "namespace not removed"
        );
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    println!("destroyed in {:.1} s", start.elapsed().as_secs_f64());
}

/// The namespaces of a test's sessions, deleted with the admin kubeconfig if the test panics
/// before `destroy`: a failed run leaves no session on the lab host. The whole session lives in
/// its namespace.
#[derive(Default)]
struct Leftovers(Vec<String>);

impl Leftovers {
    fn track(&mut self, env: &EnvironmentHandle) {
        self.0.push(namespace(env));
    }
}

impl Drop for Leftovers {
    fn drop(&mut self) {
        if std::thread::panicking() && !self.0.is_empty() {
            let deleted = std::process::Command::new("kubectl")
                .env("KUBECONFIG", admin_kubeconfig())
                .args(["delete", "namespace", "--ignore-not-found", "--wait=false"])
                .args(&self.0)
                .status();
            eprintln!("test failed: deleting {:?}: {deleted:?}", self.0);
        }
    }
}

/// Needs no gVisor: the control plane, the toolbox and the checker's commands are platform pods.
#[tokio::test]
#[ignore = "needs the lab cluster (KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG, KUBESEC_LABS_REGISTRY)"]
async fn the_control_plane_and_the_toolbox_come_up_and_go() {
    let driver = driver();
    let pools = driver.pools().await.unwrap();
    println!("pools: {pools:?}");
    let request = request();
    let start = Instant::now();
    let env = driver.provision(&request).await.unwrap();
    let mut leftovers = Leftovers::default();
    leftovers.track(&env);
    println!("objects applied in {:.1} s", start.elapsed().as_secs_f64());
    assert_eq!(
        driver.provision(&request).await.unwrap(),
        env,
        "provision is idempotent"
    );
    assert!(driver.list().await.unwrap().contains(&env));

    let limit = Duration::from_secs(300);
    wait(&driver, &env, limit, |s| {
        *s != EnvironmentStatus::Provisioning(ProvisioningStepKey::Environment)
    })
    .await;
    println!(
        "control plane ready in {:.1} s",
        start.elapsed().as_secs_f64()
    );
    while !checker_ready(&driver, &env).await {
        assert!(start.elapsed() < limit, "the toolbox never answered");
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    println!("toolbox answers in {:.1} s", start.elapsed().as_secs_f64());

    // The status call applies the learner's objects; the learner may act, the checker sees it.
    let whoami = exec(
        ExecPrincipal::Learner,
        &[
            "kubectl",
            "auth",
            "whoami",
            "-o",
            "jsonpath={.status.userInfo.username}",
        ],
    );
    let start_learner = Instant::now();
    loop {
        driver.status(&env).await.unwrap();
        let out = driver.exec_for_checker(&env, &whoami).await.unwrap();
        if out.exit_code == 0 {
            assert_eq!(
                String::from_utf8_lossy(&out.stdout),
                "system:serviceaccount:default:learner"
            );
            break;
        }
        assert!(start_learner.elapsed() < Duration::from_secs(60), "{out:?}");
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    let refused = driver
        .exec_for_checker(&env, &exec(ExecPrincipal::Checker, &["sh", "-c", "exit 3"]))
        .await
        .unwrap();
    assert_eq!(refused.exit_code, 3);
    let slow = ExecRequest {
        timeout: Duration::from_secs(2),
        ..exec(ExecPrincipal::Checker, &["sleep", "30"])
    };
    let out = driver.exec_for_checker(&env, &slow).await.unwrap();
    assert!(out.timed_out && out.exit_code == -1, "{out:?}");
    let applied = ExecRequest {
        stdin: Some(b"apiVersion: v1\nkind: Namespace\nmetadata: {name: team-a}\n".to_vec()),
        ..exec(ExecPrincipal::Checker, &["kubectl", "apply", "-f", "-"])
    };
    let out = driver.exec_for_checker(&env, &applied).await.unwrap();
    assert_eq!(out.exit_code, 0, "{}", String::from_utf8_lossy(&out.stderr));

    destroy(&driver, &env).await;
}

/// Needs gVisor on the node: the learner's shell runs only under the `gvisor` RuntimeClass. On a
/// host where runsc cannot start (no cpuset cgroup controller for the rootless node) the status
/// turns to `Failed { LAB-RUNTIME }` after 90 s and the pool reports unhealthy.
#[tokio::test]
#[ignore = "needs the lab cluster with a working gVisor RuntimeClass"]
async fn a_learner_shell_runs_under_gvisor_and_takes_a_terminal() {
    let driver = driver();
    let start = Instant::now();
    let env = driver.provision(&request()).await.unwrap();
    let mut leftovers = Leftovers::default();
    leftovers.track(&env);
    let status = wait(&driver, &env, Duration::from_secs(420), |s| {
        matches!(
            s,
            EnvironmentStatus::Ready | EnvironmentStatus::Failed { .. }
        )
    })
    .await;
    println!("{status:?} in {:.1} s", start.elapsed().as_secs_f64());
    if status != EnvironmentStatus::Ready {
        let pools = driver.pools().await.unwrap();
        destroy(&driver, &env).await;
        assert!(
            !pools[0].healthy,
            "a failed sandbox marks the pool unhealthy"
        );
        panic!("{status:?}: gVisor did not start the shell (see the pod's FailedCreatePodSandBox)");
    }
    let mut terminal = driver
        .attach_terminal(
            &env,
            TerminalSize {
                cols: 100,
                rows: 30,
            },
        )
        .await
        .unwrap();
    terminal
        .input
        .write_all(b"echo kubesec-$((40+2)); dmesg 2>&1 | head -1\n")
        .await
        .unwrap();
    let mut seen = Vec::new();
    let mut buffer = [0u8; 4096];
    while !String::from_utf8_lossy(&seen).contains("kubesec-42") {
        let n = tokio::time::timeout(Duration::from_secs(20), terminal.output.read(&mut buffer))
            .await
            .unwrap()
            .unwrap();
        assert!(n > 0, "the terminal closed");
        seen.extend_from_slice(&buffer[..n]);
    }
    terminal
        .resize
        .send(TerminalSize { cols: 80, rows: 24 })
        .await
        .unwrap();
    drop(terminal);
    destroy(&driver, &env).await;
}

/// The lab cluster's admin, for what the test itself sets up (the probe below); the driver keeps
/// its own least-privilege kubeconfig. `KUBESEC_LAB_KUBECONFIG`, default the one `make lab-cluster`
/// writes.
fn admin_kubeconfig() -> String {
    std::env::var("KUBESEC_LAB_KUBECONFIG").unwrap_or_else(|_| {
        format!(
            "{}/code/Kubesec/.work/lab-cluster/kubeconfig",
            std::env::var("HOME").unwrap()
        )
    })
}

fn admin(args: &[&str], stdin: Option<&str>) -> String {
    use std::io::Write as _;
    let mut child = std::process::Command::new("kubectl")
        .env("KUBECONFIG", admin_kubeconfig())
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("kubectl on PATH");
    if let Some(input) = stdin {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "kubectl {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn namespace(env: &EnvironmentHandle) -> String {
    env.data["namespace"].as_str().unwrap().to_owned()
}

/// The pod IP of the session's virtual control plane.
fn control_plane_ip(namespace: &str) -> String {
    admin(
        &[
            "-n",
            namespace,
            "get",
            "pod",
            "-l",
            "release=vcluster",
            "-o",
            "jsonpath={.items[0].status.podIP}",
        ],
        None,
    )
}

async fn up(driver: &VclusterDriver, leftovers: &mut Leftovers) -> EnvironmentHandle {
    let env = driver.provision(&request()).await.unwrap();
    leftovers.track(&env);
    let start = Instant::now();
    while !checker_ready(driver, &env).await {
        assert!(
            start.elapsed() < Duration::from_secs(300),
            "the toolbox never answered"
        );
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    env
}

/// The learner's network position, without gVisor: what a learner's pod may reach is decided by
/// the policies that select it on the host (by label), not by its runtime. The probe is a real
/// learner's pod: busybox, made inside session A's virtual cluster through its toolbox and synced
/// to the host by vcluster (`probe-x-default-x-vcluster`), so it carries the labels and policies a
/// learner's pod gets. Two sessions, so that one can try the other. On a host with Calico's
/// kubesec-labs tier (D-178) the learner's own default-deny must close its own API as well.
#[tokio::test]
#[ignore = "needs the lab cluster (KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG, KUBESEC_LAB_KUBECONFIG, KUBESEC_LABS_REGISTRY)"]
async fn a_learners_pod_reaches_its_own_cluster_and_nothing_else() {
    let driver = driver();
    let registry = std::env::var("KUBESEC_LABS_REGISTRY").unwrap();
    let mut leftovers = Leftovers::default();
    let a = up(&driver, &mut leftovers).await;
    let b = up(&driver, &mut leftovers).await;
    let (ns_a, ns_b) = (namespace(&a), namespace(&b));

    // A learner's pod, made inside the virtual cluster as the learner would make it, under the
    // learner's worst NetworkPolicy: everything in and out, every address. On a cluster with
    // Calico's kubesec-labs tier the policy is synced and enforced behind the session's boundary
    // (D-178); elsewhere it stays inside the virtual cluster. Either way the boundary decides.
    let in_vcluster = |args: &[&str], stdin: Option<&str>| {
        let mut full = vec![
            "-n",
            ns_a.as_str(),
            "exec",
            "-i",
            "toolbox",
            "--",
            "kubectl",
        ];
        full.extend_from_slice(args);
        admin(&full, stdin)
    };
    let pod = serde_json::json!({
        "apiVersion": "v1",
        "kind": "Pod",
        "metadata": {"name": "probe", "namespace": "default", "labels": {"kubesec.test/probe": "learner"}},
        "spec": {
            "automountServiceAccountToken": false,
            "terminationGracePeriodSeconds": 0,
            "securityContext": {"runAsNonRoot": true, "runAsUser": 65534, "seccompProfile": {"type": "RuntimeDefault"}},
            "containers": [{
                "name": "probe",
                "image": format!("{registry}/library/busybox:1.37"),
                "command": ["sleep", "600"],
                "securityContext": {"allowPrivilegeEscalation": false, "capabilities": {"drop": ["ALL"]}},
            }],
        },
    });
    let allow_all = serde_json::json!({
        "apiVersion": "networking.k8s.io/v1",
        "kind": "NetworkPolicy",
        "metadata": {"name": "allow-everything", "namespace": "default"},
        "spec": {
            "podSelector": {},
            "policyTypes": ["Ingress", "Egress"],
            "ingress": [{}],
            "egress": [{}, {"to": [{"ipBlock": {"cidr": "0.0.0.0/0"}}]}],
        },
    });
    in_vcluster(&["apply", "-f", "-"], Some(&allow_all.to_string()));
    in_vcluster(&["apply", "-f", "-"], Some(&pod.to_string()));
    in_vcluster(
        &[
            "wait",
            "pod/probe",
            "--for=condition=Ready",
            "--timeout=180s",
        ],
        None,
    );
    // vcluster names the synced pod <name>-x-<namespace>-x-<release>.
    let probe = "probe-x-default-x-vcluster";

    let node_ip = admin(
        &[
            "get",
            "nodes",
            "-o",
            "jsonpath={.items[0].status.addresses[?(@.type==\"InternalIP\")].address}",
        ],
        None,
    );
    let api_service = admin(
        &[
            "-n",
            "default",
            "get",
            "service",
            "kubernetes",
            "-o",
            "jsonpath={.spec.clusterIP}",
        ],
        None,
    );
    let dns_service = admin(
        &[
            "-n",
            "kube-system",
            "get",
            "service",
            "kube-dns",
            "-o",
            "jsonpath={.spec.clusterIP}",
        ],
        None,
    );
    let (own_api, other_api) = (control_plane_ip(&ns_a), control_plane_ip(&ns_b));
    let registry_host = registry.split(':').next().unwrap().to_owned();
    let open = |host: &str, port: &str| -> bool {
        let out = std::process::Command::new("kubectl")
            .env("KUBECONFIG", admin_kubeconfig())
            .args([
                "-n", &ns_a, "exec", probe, "--", "timeout", "6", "nc", "-z", "-w", "4", host, port,
            ])
            .output()
            .unwrap();
        out.status.success()
    };
    let cases = [
        // Controls: what a learner needs, so a closed port below means the policy closed it.
        (
            "its own virtual cluster's API",
            own_api.as_str(),
            "8443",
            true,
        ),
        ("the registry mirror", registry_host.as_str(), "5000", true),
        // What a learner must not reach.
        ("the cloud metadata address", "169.254.169.254", "80", false),
        (
            "the host cluster's API (Service)",
            api_service.as_str(),
            "443",
            false,
        ),
        (
            "the host cluster's API (node)",
            node_ip.as_str(),
            "6443",
            false,
        ),
        ("the node's kubelet", node_ip.as_str(), "10250", false),
        ("the host cluster's DNS", dns_service.as_str(), "53", false),
        (
            "another session's virtual cluster",
            other_api.as_str(),
            "8443",
            false,
        ),
    ];
    let mut wrong = Vec::new();
    for (what, host, port, expected) in cases {
        let got = open(host, port);
        println!(
            "{what} ({host}:{port}): {}",
            if got { "open" } else { "closed" }
        );
        if got != expected {
            wrong.push(what);
        }
    }
    // Behind the tier the learner's own policies take effect: their default-deny closes even the
    // way to their own API. Without the tier (kind) they stay inside the virtual cluster.
    let tiered = std::process::Command::new("kubectl")
        .env("KUBECONFIG", admin_kubeconfig())
        .args([
            "-n",
            &ns_a,
            "get",
            "networkpolicies.projectcalico.org",
            "-o",
            "name",
        ])
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains("tenant-boundary"));
    let deny = serde_json::json!({
        "apiVersion": "networking.k8s.io/v1",
        "kind": "NetworkPolicy",
        "metadata": {"name": "default-deny", "namespace": "default"},
        "spec": {"podSelector": {}, "policyTypes": ["Ingress", "Egress"]},
    });
    in_vcluster(&["delete", "networkpolicy", "allow-everything"], None);
    in_vcluster(&["apply", "-f", "-"], Some(&deny.to_string()));
    tokio::time::sleep(Duration::from_secs(6)).await;
    let own = open(own_api.as_str(), "8443");
    println!(
        "the learner's default-deny ({}): its own API {}",
        if tiered { "behind the tier" } else { "no tier" },
        if own { "open" } else { "closed" }
    );
    if own == tiered {
        wrong.push("the learner's default-deny");
    }

    // The credentials: the toolbox's kubeconfig (secret vc-vcluster) and the services' tokens
    // live in the host namespace; a learner, admin of the virtual cluster at most, sees neither.
    // The status call applies the learner's objects (as in the first test); wait for them.
    let whoami = exec(ExecPrincipal::Learner, &["kubectl", "auth", "whoami"]);
    let start = Instant::now();
    loop {
        driver.status(&a).await.unwrap();
        if driver
            .exec_for_checker(&a, &whoami)
            .await
            .unwrap()
            .exit_code
            == 0
        {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "no learner");
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    for resource in ["secrets", "pods", "serviceaccounts"] {
        let list = exec(
            ExecPrincipal::Learner,
            &["kubectl", "get", resource, "-A", "-o", "name"],
        );
        let out = driver.exec_for_checker(&a, &list).await.unwrap();
        let seen = String::from_utf8_lossy(&out.stdout).into_owned();
        let refused = String::from_utf8_lossy(&out.stderr).contains("Forbidden");
        println!(
            "the learner lists {resource}: {}",
            if out.exit_code == 0 {
                format!("{} names", seen.split_whitespace().count())
            } else {
                String::from_utf8_lossy(&out.stderr).trim().to_owned()
            }
        );
        assert!(out.exit_code == 0 || refused, "{out:?}");
        for name in [
            "vc-vcluster",
            "toolbox",
            "lab-orchestrator",
            "lab-checker",
            "terminal-gateway",
        ] {
            assert!(!seen.contains(name), "the learner sees {name}: {seen}");
        }
    }

    destroy(&driver, &a).await;
    destroy(&driver, &b).await;
    assert!(wrong.is_empty(), "not as expected: {wrong:?}");
}
