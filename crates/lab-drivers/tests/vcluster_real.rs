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
