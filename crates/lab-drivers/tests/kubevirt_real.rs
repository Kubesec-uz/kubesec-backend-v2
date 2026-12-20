//! The KubeVirt driver against a real lab host (D-166), ignored by default: a host set up as
//! kubesec-deploy `docs/lab-host.md`, whose service kubeconfigs and keys `make lab-cluster
//! LAB_KUBECONFIG=…` wrote; then `make test-labs-kubevirt` here. Three drivers, each with its own
//! service's kubeconfig and keys as in production, so the test also proves each role's rights:
//! the orchestrator's provisions, reads and destroys, the checker's runs commands, the gateway's
//! opens the terminal. One machine for the whole test; it is destroyed at the end, also on a
//! failure, and the test prints its timings (boot time sizes the warm pool, D-147).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::panic::AssertUnwindSafe;
use std::time::{Duration, Instant};

use futures::FutureExt;
use lab_drivers::Role;
use lab_drivers::linux::kubevirt::{KubevirtConfig, KubevirtDriver};
use labs::driver::{
    EnvironmentDriver, EnvironmentHandle, EnvironmentStatus, ExecOutput, ExecPrincipal,
    ExecRequest, ExecTarget, ProvisionRequest, TerminalSize,
};
use labs::template::{EnvironmentKind, EnvironmentOptions, Resources};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

fn driver(role: Role) -> KubevirtDriver {
    KubevirtDriver::load(KubevirtConfig::from_env(role).unwrap()).unwrap()
}

fn request() -> ProvisionRequest {
    ProvisionRequest {
        environment_id: Uuid::now_v7(),
        kind: EnvironmentKind::Linux,
        template_id: "kubevirt-real-test".into(),
        template_version: 1,
        resources: Resources {
            cpu: "1".into(),
            memory: "1Gi".into(),
            ttl_minutes: 30,
            extend_minutes: 0,
            max_extends: 0,
        },
        options: EnvironmentOptions {
            kubernetes_version: None,
            image: std::env::var("KUBESEC_LAB_TEST_IMAGE").ok(),
        },
        // Outside connections (D-168): 8080 answers on every address, 8081 on 127.0.0.1 only,
        // 6379 has no listener; 9090 answers but is not named here, so the policy closes it.
        outside_ports: vec![8080, 8081, 6379],
    }
}

fn exec(principal: ExecPrincipal, argv: &[&str], seconds: u64) -> ExecRequest {
    ExecRequest {
        target: ExecTarget::Checker,
        principal,
        argv: argv.iter().map(|a| (*a).to_owned()).collect(),
        stdin: None,
        timeout: Duration::from_secs(seconds),
        memory_limit_mib: None,
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_owned()
}

async fn must(checker: &KubevirtDriver, env: &EnvironmentHandle, request: ExecRequest) -> String {
    let out: ExecOutput = checker.exec_for_checker(env, &request).await.unwrap();
    assert_eq!(
        out.exit_code,
        0,
        "{:?}: {}",
        request.argv,
        text(&out.stderr)
    );
    text(&out.stdout)
}

/// Reads the terminal until `needle` appears, or panics after 30 s.
async fn read_until(output: &mut (dyn AsyncRead + Send + Unpin), needle: &str) -> String {
    let mut seen = Vec::new();
    let read = async {
        let mut buffer = [0u8; 4096];
        while !String::from_utf8_lossy(&seen).contains(needle) {
            let n = output.read(&mut buffer).await.unwrap();
            assert!(n > 0, "the terminal ended before {needle:?}");
            seen.extend_from_slice(&buffer[..n]);
        }
    };
    tokio::time::timeout(Duration::from_secs(30), read)
        .await
        .unwrap_or_else(|_| panic!("no {needle:?} in {:?}", String::from_utf8_lossy(&seen)));
    String::from_utf8_lossy(&seen).into_owned()
}

async fn wait(
    driver: &KubevirtDriver,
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

async fn the_machine_works(
    orchestrator: &KubevirtDriver,
    checker: &KubevirtDriver,
    gateway: &KubevirtDriver,
    request: &ProvisionRequest,
    env: &EnvironmentHandle,
    started: Instant,
) {
    // A retried provision changes nothing, and keeps the host key.
    let again = orchestrator.provision(request).await.unwrap();
    assert_eq!(again.data["hostKey"], env.data["hostKey"]);

    wait(orchestrator, env, Duration::from_secs(600), |s| {
        matches!(s, EnvironmentStatus::Ready)
    })
    .await;
    eprintln!("ready {} s after provision", started.elapsed().as_secs());

    // The three principals.
    let root = must(
        checker,
        env,
        exec(ExecPrincipal::Checker, &["id", "-un"], 30),
    )
    .await;
    assert_eq!(root, "root");
    let learner = must(
        checker,
        env,
        exec(ExecPrincipal::Learner, &["id", "-un"], 30),
    )
    .await;
    assert_eq!(learner, "student");
    let sandbox = must(
        checker,
        env,
        exec(ExecPrincipal::Sandbox, &["id", "-un"], 30),
    )
    .await;
    assert_eq!(sandbox, "kubesec-sandbox");
    eprintln!(
        "first commands done {} s after provision",
        started.elapsed().as_secs()
    );

    // Input on stdin, as setup writes files.
    let mut write = exec(
        ExecPrincipal::Checker,
        &[
            "sh",
            "-c",
            "cat > \"$1\" && cat \"$1\"",
            "sh",
            "/root/seeded",
        ],
        30,
    );
    write.stdin = Some(b"a seeded value\n".to_vec());
    assert_eq!(must(checker, env, write).await, "a seeded value");

    // The timeout kills, and says so.
    let slow = checker
        .exec_for_checker(env, &exec(ExecPrincipal::Checker, &["sleep", "30"], 2))
        .await
        .unwrap();
    assert!(slow.timed_out && slow.exit_code == -1, "{slow:?}");

    // A sandboxed script gets its memory limit (python3 is in every cloud image: cloud-init).
    let mut hungry = exec(
        ExecPrincipal::Sandbox,
        &["python3", "-c", "bytearray(512 * 1024 * 1024)"],
        30,
    );
    hungry.memory_limit_mib = Some(64);
    let out = checker.exec_for_checker(env, &hungry).await.unwrap();
    assert_ne!(out.exit_code, 0, "512 MiB under a 64 MiB limit: {out:?}");
    // The sandbox cannot write the learner's home or the system.
    let write_home = exec(
        ExecPrincipal::Sandbox,
        &["touch", "/home/student/from-sandbox"],
        30,
    );
    let out = checker.exec_for_checker(env, &write_home).await.unwrap();
    assert_ne!(out.exit_code, 0, "{out:?}");

    // From outside the machine (D-168): the ports the request names, through virt-api.
    for (port, bind) in [(8080, "0.0.0.0"), (8081, "127.0.0.1"), (9090, "0.0.0.0")] {
        let unit = format!("--unit=kubesec-test-{port}");
        let port = port.to_string();
        must(
            checker,
            env,
            exec(
                ExecPrincipal::Checker,
                &[
                    "systemd-run",
                    &unit,
                    "/usr/bin/python3",
                    "-m",
                    "http.server",
                    &port,
                    "--bind",
                    bind,
                    "--directory",
                    "/root",
                ],
                30,
            ),
        )
        .await;
    }
    let outside = Duration::from_secs(5);
    let mut stream = None;
    for _ in 0..20 {
        stream = checker.connect_outside(env, 8080, outside).await.unwrap();
        if stream.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let mut stream = stream.expect("8080 opens from outside");
    stream
        .write_all(b"GET /seeded HTTP/1.0\r\nHost: machine:8080\r\n\r\n")
        .await
        .unwrap();
    let mut reply = String::new();
    tokio::time::timeout(Duration::from_secs(10), stream.read_to_string(&mut reply))
        .await
        .unwrap()
        .unwrap();
    assert!(
        reply.starts_with("HTTP/1.0 200") && reply.ends_with("a seeded value\n"),
        "{reply}"
    );
    for port in [8081, 6379, 9090] {
        let asked = Instant::now();
        let reached = checker.connect_outside(env, port, outside).await.unwrap();
        assert!(reached.is_none(), "{port} is open from outside");
        eprintln!(
            "port {port} closed from outside in {} ms",
            asked.elapsed().as_millis()
        );
    }

    // No egress: the machine reaches nothing (the default-deny NetworkPolicy).
    let out = checker
        .exec_for_checker(
            env,
            &exec(
                ExecPrincipal::Checker,
                &["bash", "-c", "echo > /dev/tcp/1.1.1.1/443"],
                10,
            ),
        )
        .await
        .unwrap();
    assert_ne!(out.exit_code, 0, "egress is open: {out:?}");

    // The learner's terminal: a login shell on `lab`, sudo, and the window size.
    let mut terminal = gateway
        .attach_terminal(
            env,
            TerminalSize {
                cols: 100,
                rows: 30,
            },
        )
        .await
        .unwrap();
    read_until(&mut *terminal.output, "student@lab").await;
    terminal.input.write_all(b"stty size\r").await.unwrap();
    read_until(&mut *terminal.output, "30 100").await;
    terminal
        .resize
        .send(TerminalSize {
            cols: 132,
            rows: 40,
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    terminal.input.write_all(b"stty size\r").await.unwrap();
    read_until(&mut *terminal.output, "40 132").await;
    terminal.input.write_all(b"sudo -n id -un\r").await.unwrap();
    read_until(&mut *terminal.output, "root").await;
    drop(terminal);

    // The orchestrator lists it and the pool is healthy.
    let listed = orchestrator.list().await.unwrap();
    assert!(
        listed
            .iter()
            .any(|h| h.environment_id == env.environment_id)
    );
    let pools = orchestrator.pools().await.unwrap();
    assert!(pools[0].healthy, "{pools:?}");
    assert!(pools[0].environments >= 1);
}

#[tokio::test]
#[ignore = "needs a lab host with KubeVirt (kubesec-deploy docs/lab-host.md; make test-labs-kubevirt)"]
async fn a_machine_boots_runs_commands_takes_a_terminal_and_goes() {
    let orchestrator = driver(Role::Orchestrator);
    let checker = driver(Role::Checker);
    let gateway = driver(Role::Gateway);
    let pools = orchestrator.pools().await.unwrap();
    eprintln!("{pools:?}");
    assert!(pools[0].healthy, "KubeVirt is not available: {pools:?}");

    let request = request();
    let started = Instant::now();
    let env = orchestrator.provision(&request).await.unwrap();
    eprintln!("provisioned in {} ms", started.elapsed().as_millis());
    let outcome = AssertUnwindSafe(the_machine_works(
        &orchestrator,
        &checker,
        &gateway,
        &request,
        &env,
        started,
    ))
    .catch_unwind()
    .await;

    orchestrator.destroy(&env).await.unwrap();
    let gone = Instant::now();
    wait(&orchestrator, &env, Duration::from_secs(300), |s| {
        matches!(s, EnvironmentStatus::Gone)
    })
    .await;
    eprintln!("gone in {} ms", gone.elapsed().as_millis());
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}
