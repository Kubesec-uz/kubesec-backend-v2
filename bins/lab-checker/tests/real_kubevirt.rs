//! The `linux` seed lab on a real KubeVirt machine (D-166), `#[ignore]`d: on a lab host set up as
//! kubesec-deploy `docs/lab-host.md`, with the service kubeconfigs and keys `make lab-cluster
//! LAB_KUBECONFIG=…` wrote, run `make test-labs-kubevirt` (it runs this and lab-drivers'
//! `kubevirt_real`).
//!
//! As in production, three drivers with three identities: lab-orchestrator's provisions the
//! machine and runs the template's setup with `setup::commands` (the orchestrator's own code), the
//! checker's grades, and the learner works in the gateway's terminal: finds the error id with
//! `journalctl` and restarts the service with `sudo`. `real_linux.rs` proves the same lab on a
//! systemd container where KubeVirt cannot run; this is the VM.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::time::{Duration, Instant};

use futures::FutureExt;
use lab_checker::grade::{Context, grade};
use lab_drivers::Role;
use lab_drivers::linux::kubevirt::{KubevirtConfig, KubevirtDriver};
use labs::check::CheckStatus;
use labs::driver::{
    EnvironmentDriver, EnvironmentHandle, EnvironmentStatus, ProvisionRequest, Terminal,
    TerminalSize,
};
use labs::seed::{self, Builtins};
use labs::template::{EnvironmentKind, LabTemplate};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn driver(role: Role) -> KubevirtDriver {
    KubevirtDriver::load(KubevirtConfig::from_env(role).unwrap()).unwrap()
}

/// Types `line` in the terminal and reads until `needle` appears (30 s at most).
async fn type_line(terminal: &mut Terminal, line: &str, needle: &str) -> String {
    terminal
        .input
        .write_all(format!("{line}\r").as_bytes())
        .await
        .unwrap();
    let mut seen = Vec::new();
    let read = async {
        let mut buffer = [0u8; 4096];
        loop {
            let n = terminal.output.read(&mut buffer).await.unwrap();
            assert!(n > 0, "the terminal ended");
            seen.extend_from_slice(&buffer[..n]);
            // The echo of the typed line holds the needle too; count what follows it.
            let shown = String::from_utf8_lossy(&seen);
            if let Some((_, after)) = shown.split_once(line)
                && after.contains(needle)
            {
                return after.to_owned();
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), read)
        .await
        .unwrap_or_else(|_| panic!("no {needle:?} after {line:?}"))
}

/// Every check with the learner's answer; the points.
async fn points(
    checker: &KubevirtDriver,
    env: &EnvironmentHandle,
    template: &LabTemplate,
    seeds: &BTreeMap<String, String>,
    builtins: &Builtins,
    answer: &str,
) -> u32 {
    let answers = BTreeMap::from([("found-cause".to_owned(), answer.to_owned())]);
    let ctx = Context {
        env,
        kind: EnvironmentKind::Linux,
        seeds,
        builtins,
        answers: &answers,
    };
    let mut points = 0;
    for check in &template.checks {
        let result = grade(checker, check, &ctx).await.expect("reachable");
        eprintln!(
            "{}: {:?} {}/{} in {} ms {}",
            check.id,
            result.status,
            result.points,
            result.max_points,
            result.duration_ms,
            result.message
        );
        assert_ne!(result.status, CheckStatus::Error, "{result:?}");
        points += result.points;
    }
    points
}

async fn the_lab_works(
    orchestrator: &KubevirtDriver,
    env: &EnvironmentHandle,
    template: &LabTemplate,
    started: Instant,
) {
    loop {
        match orchestrator.status(env).await.unwrap() {
            EnvironmentStatus::Ready => break,
            EnvironmentStatus::Provisioning(_) => {}
            other => panic!("{other:?}"),
        }
        assert!(started.elapsed() < Duration::from_secs(600), "not ready");
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    eprintln!("ready {} s after provision", started.elapsed().as_secs());

    let seeds = seed::draw(&template.seed).unwrap();
    let builtins = Builtins::new("registry.invalid:5000", env.environment_id);
    let setup = Instant::now();
    for step in &template.setup {
        let commands =
            lab_orchestrator::setup::commands(EnvironmentKind::Linux, step, &seeds, &builtins)
                .unwrap();
        for command in commands {
            let out = orchestrator.exec_for_checker(env, &command).await.unwrap();
            assert!(
                out.exit_code == 0 && !out.timed_out,
                "setup {:?}: {}",
                command.argv.first(),
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
    eprintln!("setup in {} ms", setup.elapsed().as_millis());

    let checker = driver(Role::Checker);
    assert_eq!(
        points(&checker, env, template, &seeds, &builtins, "ERR-00000").await,
        0
    );

    // The learner: the journal holds the id; the service comes back with sudo.
    let gateway = driver(Role::Gateway);
    let mut terminal = gateway
        .attach_terminal(
            env,
            TerminalSize {
                cols: 120,
                rows: 40,
            },
        )
        .await
        .unwrap();
    let journal = type_line(
        &mut terminal,
        "sudo journalctl -t payment-api --no-pager -o cat",
        "id=ERR-",
    )
    .await;
    let found = journal
        .split_whitespace()
        .find_map(|word| word.strip_prefix("id="))
        .expect("the error id")
        .to_owned();
    assert_eq!(found, seeds["error_id"]);
    assert_eq!(
        points(&checker, env, template, &seeds, &builtins, &found).await,
        40
    );
    type_line(
        &mut terminal,
        "sudo systemctl start payment-api && echo started",
        "started",
    )
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(
        points(&checker, env, template, &seeds, &builtins, &found).await,
        100
    );
}

#[tokio::test]
#[ignore = "needs a lab host with KubeVirt (kubesec-deploy docs/lab-host.md; make test-labs-kubevirt)"]
async fn logs_find_crash_on_a_kubevirt_machine() {
    let source = std::fs::read_to_string(format!(
        "{}/../../labs/logs-find-crash.yaml",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let template = labs::validate::validate(&source).expect("valid").template;
    let orchestrator = driver(Role::Orchestrator);
    let request = ProvisionRequest {
        environment_id: uuid::Uuid::now_v7(),
        kind: EnvironmentKind::Linux,
        template_id: template.id.clone(),
        template_version: template.version,
        resources: template.resources.clone(),
        options: template.environment.clone(),
        outside_ports: template.outside_ports(),
    };
    let started = Instant::now();
    let env = orchestrator.provision(&request).await.unwrap();
    let outcome = AssertUnwindSafe(the_lab_works(&orchestrator, &env, &template, started))
        .catch_unwind()
        .await;
    orchestrator.destroy(&env).await.unwrap();
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}
