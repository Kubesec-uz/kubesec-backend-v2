//! The `linux` seed lab on a real systemd and journald, `#[ignore]`d:
//! `cargo test -p lab-checker --test real_linux -- --ignored`, with `podman` on PATH (the lead's
//! wrapper) and `KUBESEC_LAB_SYSTEMD_IMAGE` (default `registry.access.redhat.com/ubi9/ubi-init`).
//!
//! KubeVirt cannot run on the development host (D-147), so a systemd container stands in for the
//! lab machine: the setup runs as lab-orchestrator's `setup.rs` turns steps into commands (W1),
//! and the checks run through [`grade`] exactly as on a VM. What this proves is real: the unit
//! file, `systemd-cat` into journald, `systemctl` output, an HTTP request from outside the machine
//! (to the container's port, published on 127.0.0.1, D-168), and the learner's way to the answer
//! (`journalctl`). It is not the VM's isolation.
//!
//! systemd as PID 1 needs inotify instances of its own. With the host's limit of 128 per user,
//! shared by every kind node and desktop program, it sometimes cannot start: the container exits
//! at once with status 255. On 2026-12-20, 121 of the 128 were in use when that happened. The test
//! then fails with that hint; the owner's `sysctl` in D-147 fixes it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use lab_checker::grade::{Context, grade};
use labs::check::{CheckResult, CheckStatus};
use labs::driver::{
    Connection, DriverError, EnvironmentDriver, EnvironmentHandle, EnvironmentStatus, ExecOutput,
    ExecRequest, ExecTarget, PoolStatus, ProvisionRequest, Terminal, TerminalSize,
};
use labs::seed::{self, Builtins};
use labs::template::{EnvironmentKind, LabTemplate, SetupStep};
use tokio::io::AsyncWriteExt as _;

/// As lab-orchestrator's `setup.rs` writes a file (W1).
const WRITE_FILE: &str =
    r#"mkdir -p -- "$(dirname -- "$1")" && cat > "$1" && chmod -- "$2" "$1" && chown -- "$3" "$1""#;
/// As lab-orchestrator's `setup.rs` appends a log line (W1).
const APPEND_LINE: &str = r#"mkdir -p -- "$(dirname -- "$1")" && cat >> "$1""#;
const STEP: Duration = Duration::from_secs(60);

/// A systemd container in place of the lab's VM.
struct Machine {
    name: String,
}

fn owned(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_owned()).collect()
}

async fn run(argv: &[String], stdin: Option<&[u8]>, timeout: Duration) -> ExecOutput {
    let (program, args) = argv.split_first().expect("a program");
    let mut child = tokio::process::Command::new(program)
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn");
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

impl Machine {
    /// A machine whose `ports` are reachable from outside it, on 127.0.0.1.
    async fn start(ports: &[u16]) -> Self {
        let image = std::env::var("KUBESEC_LAB_SYSTEMD_IMAGE")
            .unwrap_or_else(|_| "registry.access.redhat.com/ubi9/ubi-init:latest".to_owned());
        let n = uuid::Uuid::now_v7().simple().to_string();
        let machine = Self {
            name: format!("w2-linux-{}", &n[n.len() - 6..]),
        };
        let mut argv = owned(&["podman", "run", "-d", "--name", &machine.name]);
        for port in ports {
            argv.extend(owned(&["-p", &format!("127.0.0.1::{port}")]));
        }
        argv.extend(owned(&["--systemd=always", &image]));
        let started = run(&argv, None, Duration::from_secs(300)).await;
        assert_eq!(
            started.exit_code,
            0,
            "{}",
            String::from_utf8_lossy(&started.stderr)
        );
        let state = run(
            &owned(&[
                "podman",
                "inspect",
                "-f",
                "{{.State.Status}}",
                &machine.name,
            ]),
            None,
            STEP,
        )
        .await;
        let state = String::from_utf8_lossy(&state.stdout).trim().to_owned();
        let instances =
            std::fs::read_to_string("/proc/sys/fs/inotify/max_user_instances").unwrap_or_default();
        assert_eq!(
            state,
            "running",
            "systemd did not start; are inotify instances left? (max_user_instances {})",
            instances.trim()
        );
        let booted = std::time::Instant::now();
        let up = machine
            .exec(&["systemctl", "is-system-running", "--wait"], None)
            .await;
        eprintln!(
            "systemd: {} in {} ms",
            String::from_utf8_lossy(&up.stdout).trim(),
            booted.elapsed().as_millis()
        );
        machine
    }

    async fn exec(&self, argv: &[&str], stdin: Option<&str>) -> ExecOutput {
        let mut all = owned(&["podman", "exec"]);
        if stdin.is_some() {
            all.push("-i".to_owned());
        }
        all.push(self.name.clone());
        all.extend(owned(argv));
        run(&all, stdin.map(str::as_bytes), STEP).await
    }

    async fn must(&self, argv: &[&str], stdin: Option<&str>) -> String {
        let out = self.exec(argv, stdin).await;
        assert_eq!(
            out.exit_code,
            0,
            "{argv:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// The template's `setup`, as lab-orchestrator's `setup.rs` turns it into commands (W1).
    async fn setup(
        &self,
        template: &LabTemplate,
        seeds: &BTreeMap<String, String>,
        builtins: &Builtins,
    ) {
        let f = |text: &str| seed::fill(text, seeds, builtins).unwrap();
        for step in &template.setup {
            match step {
                SetupStep::WriteFile {
                    path,
                    content,
                    mode,
                    owner,
                } => {
                    let mode = mode.clone().unwrap_or_else(|| "0644".to_owned());
                    let owner = owner.clone().unwrap_or_else(|| "root:root".to_owned());
                    self.must(
                        &["sh", "-c", WRITE_FILE, "sh", &f(path), &mode, &owner],
                        Some(&f(content)),
                    )
                    .await;
                }
                SetupStep::WriteLog {
                    unit,
                    journald,
                    file,
                    line,
                } => {
                    let line = format!("{}\n", f(line));
                    if *journald {
                        self.must(&["systemd-cat", "-t", &f(unit)], Some(&line))
                            .await;
                    }
                    if let Some(file) = file {
                        self.must(&["sh", "-c", APPEND_LINE, "sh", &f(file)], Some(&line))
                            .await;
                    }
                }
                SetupStep::StopService(unit) => {
                    self.must(&["systemctl", "stop", "--", &f(unit)], None)
                        .await;
                }
                SetupStep::Run { command, .. } => {
                    let command: Vec<String> = command.iter().map(|part| f(part)).collect();
                    let command: Vec<&str> = command.iter().map(String::as_str).collect();
                    self.must(&command, None).await;
                }
                other => panic!("this test does not run {other:?}"),
            }
        }
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = std::process::Command::new("podman")
            .args(["rm", "-f", "-t", "2", &self.name])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[async_trait]
impl EnvironmentDriver for Machine {
    fn name(&self) -> &'static str {
        "systemd-container"
    }

    fn kind(&self) -> EnvironmentKind {
        EnvironmentKind::Linux
    }

    async fn provision(&self, _: &ProvisionRequest) -> Result<EnvironmentHandle, DriverError> {
        unimplemented!("the test starts the machine itself")
    }

    async fn status(&self, _: &EnvironmentHandle) -> Result<EnvironmentStatus, DriverError> {
        Ok(EnvironmentStatus::Ready)
    }

    async fn exec_for_checker(
        &self,
        _: &EnvironmentHandle,
        request: &ExecRequest,
    ) -> Result<ExecOutput, DriverError> {
        assert_eq!(request.target, ExecTarget::Checker);
        let mut all = owned(&["podman", "exec"]);
        if request.stdin.is_some() {
            all.push("-i".to_owned());
        }
        all.push(self.name.clone());
        all.extend(request.argv.iter().cloned());
        Ok(run(&all, request.stdin.as_deref(), request.timeout).await)
    }

    /// Through the port podman published on 127.0.0.1. Podman's port forwarder accepts first and
    /// then closes when nothing listens in the container, so a stopped service reads as an
    /// answer-less connection, not a refused one: enough for `http` checks.
    async fn connect_outside(
        &self,
        _: &EnvironmentHandle,
        port: u16,
        timeout: Duration,
    ) -> Result<Option<Box<dyn Connection>>, DriverError> {
        let mapped = run(
            &owned(&["podman", "port", &self.name, &format!("{port}/tcp")]),
            None,
            STEP,
        )
        .await;
        let address = String::from_utf8_lossy(&mapped.stdout)
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned();
        if mapped.exit_code != 0 || address.is_empty() {
            return Ok(None);
        }
        match tokio::time::timeout(timeout, tokio::net::TcpStream::connect(&address)).await {
            Ok(Ok(stream)) => Ok(Some(Box::new(stream))),
            _ => Ok(None),
        }
    }

    async fn attach_terminal(
        &self,
        _: &EnvironmentHandle,
        _: TerminalSize,
    ) -> Result<Terminal, DriverError> {
        unimplemented!("no terminal in these tests")
    }

    async fn destroy(&self, _: &EnvironmentHandle) -> Result<(), DriverError> {
        Ok(())
    }

    async fn list(&self) -> Result<Vec<EnvironmentHandle>, DriverError> {
        Ok(Vec::new())
    }

    async fn pools(&self) -> Result<Vec<PoolStatus>, DriverError> {
        Ok(Vec::new())
    }
}

/// Every check with the learner's answer; the points and each result.
async fn check(
    machine: &Machine,
    template: &LabTemplate,
    seeds: &BTreeMap<String, String>,
    builtins: &Builtins,
    error_id: &str,
) -> (u32, BTreeMap<String, CheckResult>) {
    let env = EnvironmentHandle {
        driver: "systemd-container".to_owned(),
        environment_id: uuid::Uuid::now_v7(),
        pool: "real".to_owned(),
        data: serde_json::Value::Null,
    };
    let answers = BTreeMap::from([("found-cause".to_owned(), error_id.to_owned())]);
    let ctx = Context {
        env: &env,
        kind: EnvironmentKind::Linux,
        seeds,
        builtins,
        answers: &answers,
    };
    let mut points = 0;
    let mut results = BTreeMap::new();
    for check in &template.checks {
        let result = grade(machine, check, &ctx).await.expect("reachable");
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
        results.insert(check.id.clone(), result);
    }
    (points, results)
}

#[tokio::test]
#[ignore = "needs podman and a systemd image"]
async fn logs_find_crash_on_a_real_systemd() {
    let source = std::fs::read_to_string(format!(
        "{}/../../labs/logs-find-crash.yaml",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let template = labs::validate::validate(&source).expect("valid").template;
    let seeds = seed::draw(&template.seed).unwrap();
    let builtins = Builtins::new("registry.invalid:5000", uuid::Uuid::now_v7());
    let machine = Machine::start(&template.outside_ports()).await;
    machine.setup(&template, &seeds, &builtins).await;

    // The learner's way to the answer: the journal, and the log file.
    let journal = machine
        .must(
            &["journalctl", "-t", "payment-api", "--no-pager", "-o", "cat"],
            None,
        )
        .await;
    let found = journal
        .split_whitespace()
        .find_map(|word| word.strip_prefix("id="))
        .expect("the error id in the journal")
        .to_owned();
    assert_eq!(found, seeds["error_id"]);
    let file = machine
        .must(&["cat", "/var/log/payment/app.log"], None)
        .await;
    assert!(file.contains(&found));

    // Before: a wrong id, the service stopped.
    let (points, results) = check(&machine, &template, &seeds, &builtins, "ERR-00000").await;
    assert_eq!(points, 0, "{results:?}");
    assert_eq!(
        results["fixed"].message,
        "payment-api xizmati ishlamayapti."
    );

    // Wrong: the right id, but the service is still stopped (40 < pass 90).
    let (points, _) = check(&machine, &template, &seeds, &builtins, &found).await;
    assert_eq!(points, 40);

    // Wrong, and lying (D-166): root puts a `systemctl` that says "active" first on the PATH. The
    // check in the machine believes it; the one from outside does not (40 + 10 < pass 90).
    machine
        .must(
            &[
                "sh",
                "-c",
                "printf '#!/bin/sh\\necho active\\n' > /usr/local/bin/systemctl \
                 && chmod 755 /usr/local/bin/systemctl",
            ],
            None,
        )
        .await;
    let (points, results) = check(&machine, &template, &seeds, &builtins, &found).await;
    assert_eq!(points, 50, "{results:?}");
    assert_eq!(
        results["fixed"].status,
        CheckStatus::Passed,
        "the lie works"
    );
    assert_eq!(
        results["responds"].message,
        "http://machine:8080/health manzili javob bermadi."
    );
    machine
        .must(&["rm", "/usr/local/bin/systemctl"], None)
        .await;

    // Right, one way: start it.
    machine
        .must(&["systemctl", "start", "payment-api"], None)
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let (points, results) = check(&machine, &template, &seeds, &builtins, &found).await;
    assert_eq!(points, 100, "{results:?}");

    // Right, another way: stopped again, then enabled and started at once.
    machine
        .must(&["systemctl", "stop", "payment-api"], None)
        .await;
    machine
        .must(&["systemctl", "enable", "--now", "payment-api"], None)
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let (points, results) = check(&machine, &template, &seeds, &builtins, &found).await;
    assert_eq!(points, 100, "{results:?}");
}
