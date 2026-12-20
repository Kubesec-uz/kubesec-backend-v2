//! How many environments one lab host runs at once before provisioning slows down (step 14;
//! docs/labs-notes.md, "Capacity"). Ignored by default; `make test-labs-capacity
//! LAB_KUBECONFIG=…` runs it against a lab host set up as kubesec-deploy `docs/lab-host.md`.
//!
//! For each count in `KUBESEC_CAPACITY_STEPS` (default `1,2,4,6`), a round provisions that many
//! environments at once and times each until it is Ready. With all of them Ready, it reads the
//! node's use from the kubelet's summary and the pods' requests, then destroys them all and waits
//! until they are gone. A kind stops at the first round where an environment fails or is not Ready
//! within ten minutes. The mixed test runs `KUBESEC_CAPACITY_MIX` (`<k8s>:<linux>`, default `2:2`)
//! of both kinds at once.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::{Duration, Instant};

use futures::future::join_all;
use lab_drivers::Role;
use lab_drivers::linux::kubevirt::{KubevirtConfig, KubevirtDriver};
use lab_drivers::vcluster::{VclusterConfig, VclusterDriver};
use labs::driver::{EnvironmentDriver, EnvironmentHandle, EnvironmentStatus, ProvisionRequest};
use labs::template::{EnvironmentKind, EnvironmentOptions, Resources};
use uuid::Uuid;

/// How long one environment may take to be Ready.
const LIMIT: Duration = Duration::from_secs(600);

fn steps() -> Vec<usize> {
    std::env::var("KUBESEC_CAPACITY_STEPS")
        .unwrap_or_else(|_| "1,2,4,6".into())
        .split(',')
        .map(|s| {
            s.trim()
                .parse()
                .expect("KUBESEC_CAPACITY_STEPS: counts separated by commas")
        })
        .collect()
}

/// A request like the seed labs': 1 CPU and 1 GiB for the learner's own workloads.
fn request(kind: EnvironmentKind) -> ProvisionRequest {
    ProvisionRequest {
        environment_id: Uuid::now_v7(),
        kind,
        template_id: "capacity-test".into(),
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

/// The seconds until Ready, or what it ended as.
async fn ready(
    driver: &dyn EnvironmentDriver,
    env: &EnvironmentHandle,
    start: Instant,
) -> Result<f64, String> {
    loop {
        match driver.status(env).await {
            Ok(EnvironmentStatus::Ready) => return Ok(start.elapsed().as_secs_f64()),
            Ok(status @ (EnvironmentStatus::Failed { .. } | EnvironmentStatus::Gone)) => {
                return Err(format!("{status:?}"));
            }
            Ok(status) if start.elapsed() > LIMIT => {
                return Err(format!("still {status:?} after {} s", LIMIT.as_secs()));
            }
            // A failed status call (the API server busy) is tried again, within the limit.
            Err(error) if start.elapsed() > LIMIT => return Err(error.to_string()),
            _ => tokio::time::sleep(Duration::from_secs(2)).await,
        }
    }
}

/// Destroys the environment and waits until the driver no longer lists it.
async fn gone(driver: &dyn EnvironmentDriver, env: &EnvironmentHandle) -> f64 {
    let start = Instant::now();
    driver.destroy(env).await.unwrap();
    while driver
        .list()
        .await
        .map(|all| all.iter().any(|h| h.environment_id == env.environment_id))
        .unwrap_or(true)
    {
        assert!(
            start.elapsed() < Duration::from_secs(300),
            "{} not gone after 300 s",
            env.environment_id
        );
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    start.elapsed().as_secs_f64()
}

fn admin(args: &[&str]) -> String {
    let kubeconfig = std::env::var("KUBESEC_LAB_KUBECONFIG")
        .expect("KUBESEC_LAB_KUBECONFIG: the lab host's admin kubeconfig");
    let out = std::process::Command::new("kubectl")
        .env("KUBECONFIG", kubeconfig)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "kubectl {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn gib(bytes: f64) -> f64 {
    bytes / f64::from(1u32 << 30)
}

/// CPU in cores from a Kubernetes quantity (`250m`, `2`).
fn cores(quantity: &str) -> f64 {
    quantity.strip_suffix('m').map_or_else(
        || quantity.parse().unwrap_or(0.0),
        |milli| milli.parse::<f64>().unwrap_or(0.0) / 1000.0,
    )
}

/// Memory in bytes from a Kubernetes quantity (`512Mi`, `1Gi`, `1G`, bytes).
fn bytes(quantity: &str) -> f64 {
    const UNITS: [(&str, f64); 6] = [
        ("Ki", 1024.0),
        ("Mi", 1_048_576.0),
        ("Gi", 1_073_741_824.0),
        ("k", 1e3),
        ("M", 1e6),
        ("G", 1e9),
    ];
    UNITS
        .iter()
        .find_map(|(suffix, factor)| {
            quantity
                .strip_suffix(suffix)
                .map(|n| n.parse::<f64>().unwrap_or(0.0) * factor)
        })
        .unwrap_or_else(|| quantity.parse().unwrap_or(0.0))
}

/// The node's use now: working set and CPU from the kubelet's summary, the running pods' requests
/// against the node's allocatable, and the pod count.
fn node_use() -> String {
    let node = admin(&["get", "nodes", "-o", "jsonpath={.items[0].metadata.name}"]);
    let summary: serde_json::Value = serde_json::from_str(&admin(&[
        "get",
        "--raw",
        &format!("/api/v1/nodes/{node}/proxy/stats/summary"),
    ]))
    .unwrap();
    let memory = summary["node"]["memory"]["workingSetBytes"]
        .as_f64()
        .unwrap_or(0.0);
    let cpu = summary["node"]["cpu"]["usageNanoCores"]
        .as_f64()
        .unwrap_or(0.0);
    let allocatable: serde_json::Value = serde_json::from_str(&admin(&[
        "get",
        "node",
        &node,
        "-o",
        "jsonpath={.status.allocatable}",
    ]))
    .unwrap();
    let pods: serde_json::Value = serde_json::from_str(&admin(&[
        "get",
        "pods",
        "-A",
        "--field-selector",
        "status.phase!=Succeeded,status.phase!=Failed",
        "-o",
        "json",
    ]))
    .unwrap();
    let items = pods["items"].as_array().cloned().unwrap_or_default();
    let (mut cpu_requested, mut memory_requested) = (0.0, 0.0);
    for pod in &items {
        for container in pod["spec"]["containers"].as_array().into_iter().flatten() {
            let requests = &container["resources"]["requests"];
            cpu_requested += requests["cpu"].as_str().map_or(0.0, cores);
            memory_requested += requests["memory"].as_str().map_or(0.0, bytes);
        }
    }
    format!(
        "node working set {:.1} GiB, CPU in use {:.2} cores; requests {:.2} of {:.0} cores, \
         {:.1} of {:.1} GiB; {} pods",
        gib(memory),
        cpu / 1e9,
        cpu_requested,
        allocatable["cpu"].as_str().map_or(0.0, cores),
        gib(memory_requested),
        gib(allocatable["memory"].as_str().map_or(0.0, bytes)),
        items.len(),
    )
}

/// One round: `count` environments of each driver at once. True when all were Ready in time.
async fn round(drivers: &[(&str, &dyn EnvironmentDriver, EnvironmentKind, usize)]) -> bool {
    let start = Instant::now();
    let mut envs = Vec::new();
    for (name, driver, kind, count) in drivers {
        for _ in 0..*count {
            let env = driver.provision(&request(*kind)).await.unwrap();
            envs.push((*name, *driver, env));
        }
    }
    println!(
        "  {} environments asked for in {:.1} s",
        envs.len(),
        start.elapsed().as_secs_f64()
    );
    let results = join_all(
        envs.iter()
            .map(|(_, driver, env)| ready(*driver, env, start)),
    )
    .await;
    let mut all_ready = true;
    for ((name, _, _), result) in envs.iter().zip(&results) {
        match result {
            Ok(seconds) => println!("  {name} Ready after {seconds:.1} s"),
            Err(why) => {
                all_ready = false;
                println!("  {name} NOT Ready: {why}");
            }
        }
    }
    let times: Vec<f64> = results
        .iter()
        .filter_map(|r| r.as_ref().ok().copied())
        .collect();
    if !times.is_empty() {
        let mut sorted = times.clone();
        sorted.sort_by(f64::total_cmp);
        println!(
            "  Ready: first {:.1} s, median {:.1} s, last {:.1} s",
            sorted[0],
            sorted[sorted.len() / 2],
            sorted[sorted.len() - 1]
        );
    }
    println!("  with all up: {}", node_use());
    let destroyed = join_all(envs.iter().map(|(_, driver, env)| gone(*driver, env))).await;
    println!(
        "  all gone; slowest removal {:.1} s",
        destroyed.iter().copied().fold(0.0, f64::max)
    );
    all_ready
}

async fn rounds(name: &str, driver: &dyn EnvironmentDriver, kind: EnvironmentKind) {
    println!("before: {}", node_use());
    for count in steps() {
        println!("{count} {name} environment(s) at once");
        if !round(&[(name, driver, kind, count)]).await {
            println!("stopped: not every environment was Ready");
            break;
        }
    }
}

fn vcluster() -> VclusterDriver {
    VclusterDriver::new(VclusterConfig::from_env(Role::Orchestrator).unwrap())
}

fn kubevirt() -> KubevirtDriver {
    KubevirtDriver::load(KubevirtConfig::from_env(Role::Orchestrator).unwrap()).unwrap()
}

#[tokio::test]
#[ignore = "needs a lab host (make test-labs-capacity LAB_KUBECONFIG=…); takes minutes per round"]
async fn k8s_environments_at_once() {
    rounds("k8s", &vcluster(), EnvironmentKind::K8s).await;
}

#[tokio::test]
#[ignore = "needs a lab host with KubeVirt (make test-labs-capacity LAB_KUBECONFIG=…)"]
async fn linux_machines_at_once() {
    rounds("linux", &kubevirt(), EnvironmentKind::Linux).await;
}

#[tokio::test]
#[ignore = "needs a lab host with KubeVirt (make test-labs-capacity LAB_KUBECONFIG=…)"]
async fn both_kinds_at_once() {
    let mix = std::env::var("KUBESEC_CAPACITY_MIX").unwrap_or_else(|_| "2:2".into());
    let (k8s, linux) = mix
        .split_once(':')
        .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
        .expect("KUBESEC_CAPACITY_MIX: <k8s>:<linux>, such as 4:4");
    let (vcluster, kubevirt) = (vcluster(), kubevirt());
    println!("before: {}", node_use());
    println!("{k8s} k8s and {linux} linux environments at once");
    let all_ready = round(&[
        ("k8s", &vcluster, EnvironmentKind::K8s, k8s),
        ("linux", &kubevirt, EnvironmentKind::Linux, linux),
    ])
    .await;
    assert!(all_ready, "not every environment was Ready");
}
