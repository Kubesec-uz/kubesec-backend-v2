//! Commands in the toolbox and the learner's terminal, through `pods/exec` on the host
//! (kube-rs `Api::exec`, WebSocket: https://docs.rs/kube/latest/kube/api/struct.Api.html#method.exec).

use std::time::Instant;

use futures::SinkExt;
use k8s_openapi::api::core::v1::Pod;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::Status;
use kube::api::{Api, AttachParams, AttachedProcess};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use uuid::Uuid;

use labs::driver::{
    DriverError, ExecOutput, ExecPrincipal, ExecRequest, ExecTarget, LabErrorCode, SANDBOX_START,
    Terminal, TerminalSize,
};

use super::objects::{self, HOST_SHELL_POD, LEARNER_USER, SHELL_CONTAINER};

/// Output kept per stream (the contract: 1 MiB).
const OUTPUT_LIMIT: usize = 1024 * 1024;
/// Extra wall-clock time over the command's own `timeout` before the connection is dropped.
const GRACE: std::time::Duration = std::time::Duration::from_secs(10);

fn failed(code: LabErrorCode, message: impl std::fmt::Display) -> DriverError {
    DriverError::Failed {
        code,
        message: message.to_string(),
    }
}

/// What a sandbox pod writes to standard output before the command: its absence means that the
/// command never ran (the pod did not start, or `kubectl run` failed), not that it failed.
pub const SANDBOX_MARK: &str = "kubesec-sandbox-started";

/// What a sandbox pod runs (`sh -c SANDBOX_RUN sh <mark> <seconds> <argv…>`). It first reads all
/// of its standard input, which ends only once `kubectl run -i` has attached: the command then
/// writes to an attached stdout, and a pod that ends before the attach (when `kubectl run` prints
/// the logs instead, standard error mixed in) cannot happen. `timeout` (coreutils in the track
/// image) ends with 124 when the command outlives its seconds.
pub const SANDBOX_RUN: &str = r#"cat > /tmp/.kubesec-stdin || exit 125
printf '%s\n' "$1"
seconds=$2
shift 2
exec timeout -k 1 "$seconds" "$@" < /tmp/.kubesec-stdin"#;

/// The command the toolbox runs for a checker or setup request: `Learner` impersonates the
/// learner's ServiceAccount (kubectl only); a probe is a throw-away pod in the virtual cluster with
/// the request's labels (`kubectl run --rm`), under gVisor like every synced pod; `Sandbox` is a
/// throw-away pod of the shell image in `default`, as the learner's Unix user without a token,
/// with the request's memory (D-187): its seconds run inside the pod, and the request's `timeout`
/// must allow for the pod's start ([`sandbox_request`]).
pub fn checker_argv(
    request: &ExecRequest,
    probe_image: &str,
    shell_image: &str,
) -> Result<Vec<String>, DriverError> {
    if request.argv.is_empty() {
        return Err(failed(LabErrorCode::LabExec, "an empty command"));
    }
    match (&request.target, request.principal) {
        (ExecTarget::Checker, ExecPrincipal::Sandbox) => {
            let name = format!("sandbox-{}", &Uuid::new_v4().simple().to_string()[..8]);
            let memory = request.memory_limit_mib.unwrap_or(128);
            let seconds = request
                .timeout
                .saturating_sub(SANDBOX_START)
                .as_secs()
                .max(1);
            let mut argv = vec![
                "kubectl".to_string(),
                "run".into(),
                name.clone(),
                "--namespace=default".into(),
                format!("--image={shell_image}"),
                "--restart=Never".into(),
                "--rm".into(),
                "-i".into(),
                "--quiet".into(),
                "--override-type=strategic".into(),
                format!("--overrides={}", objects::sandbox_overrides(&name, memory)),
                format!("--pod-running-timeout={}s", SANDBOX_START.as_secs()),
                "--command".into(),
                "--".into(),
                "sh".into(),
                "-c".into(),
                SANDBOX_RUN.into(),
                "sh".into(),
                SANDBOX_MARK.into(),
                seconds.to_string(),
            ];
            argv.extend(request.argv.iter().cloned());
            Ok(argv)
        }
        (_, ExecPrincipal::Sandbox) => Err(failed(
            LabErrorCode::LabExec,
            "a sandbox runs at the checker's vantage point only",
        )),
        (ExecTarget::Checker, principal) => {
            let mut argv = request.argv.clone();
            if principal == ExecPrincipal::Learner {
                if argv[0] != "kubectl" {
                    return Err(failed(
                        LabErrorCode::LabExec,
                        "as the learner, only kubectl runs",
                    ));
                }
                argv.insert(1, format!("--as={LEARNER_USER}"));
            }
            Ok(argv)
        }
        (ExecTarget::Probe { namespace, labels }, _) => {
            let name = format!("probe-{}", &Uuid::new_v4().simple().to_string()[..8]);
            let labels: Vec<String> = labels.iter().map(|(k, v)| format!("{k}={v}")).collect();
            let mut argv = vec![
                "kubectl".to_string(),
                "run".into(),
                name,
                format!("--namespace={namespace}"),
                format!("--image={probe_image}"),
                "--restart=Never".into(),
                "--rm".into(),
                "-i".into(),
                "--quiet".into(),
                format!("--overrides={}", objects::probe_overrides()),
                format!(
                    "--pod-running-timeout={}s",
                    request.timeout.as_secs().max(1)
                ),
            ];
            if !labels.is_empty() {
                argv.push(format!("--labels={}", labels.join(",")));
            }
            argv.push("--command".into());
            argv.push("--".into());
            argv.extend(request.argv.iter().cloned());
            Ok(argv)
        }
    }
}

/// A sandbox request as the toolbox runs it: [`SANDBOX_START`] more time, for the pod to start
/// (the command's own seconds run inside it), and a standard input that ends, which the pod waits
/// for ([`SANDBOX_RUN`]).
pub fn sandbox_request(request: &ExecRequest) -> ExecRequest {
    ExecRequest {
        timeout: request.timeout + SANDBOX_START,
        stdin: Some(request.stdin.clone().unwrap_or_default()),
        ..request.clone()
    }
}

/// A sandbox's output as the command's: without [`SANDBOX_MARK`] the command never ran (an error
/// of the environment, not the command's result); exit 124 is `timeout`'s, the command outlived
/// its seconds.
pub fn sandbox_output(output: ExecOutput) -> Result<ExecOutput, DriverError> {
    let mark = format!("{SANDBOX_MARK}\n");
    let Some(stdout) = output.stdout.strip_prefix(mark.as_bytes()) else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(failed(
            LabErrorCode::LabExec,
            format!(
                "the sandbox pod did not run the command (exit {}{}): {}",
                output.exit_code,
                if output.timed_out { ", timed out" } else { "" },
                stderr.trim()
            ),
        ));
    };
    let timed_out = output.timed_out || output.exit_code == 124;
    Ok(ExecOutput {
        exit_code: if timed_out { -1 } else { output.exit_code },
        stdout: stdout.to_vec(),
        stderr: output.stderr,
        timed_out,
    })
}

async fn read_capped(reader: Option<impl AsyncRead + Unpin>) -> Vec<u8> {
    let mut kept = Vec::new();
    let Some(mut reader) = reader else {
        return kept;
    };
    let mut buffer = [0u8; 16 * 1024];
    loop {
        match reader.read(&mut buffer).await {
            Ok(0) | Err(_) => return kept,
            Ok(n) => {
                let room = OUTPUT_LIMIT.saturating_sub(kept.len());
                kept.extend_from_slice(&buffer[..n.min(room)]);
            }
        }
    }
}

/// The exit code of a finished exec: `Success`, or a `NonZeroExitCode` status whose cause
/// `ExitCode` holds it (the remotecommand protocol).
fn exit_code(status: Option<&Status>) -> Option<i32> {
    let status = status?;
    if status.status.as_deref() == Some("Success") {
        return Some(0);
    }
    status
        .details
        .as_ref()?
        .causes
        .as_ref()?
        .iter()
        .find(|c| c.reason.as_deref() == Some("ExitCode"))?
        .message
        .as_deref()?
        .parse()
        .ok()
}

/// Runs `request.argv` in the pod's container of the same name, killed (`timeout -s KILL`) at
/// its timeout.
pub async fn run(
    client: &kube::Client,
    namespace: &str,
    pod: &str,
    request: &ExecRequest,
) -> Result<ExecOutput, DriverError> {
    let pods: Api<Pod> = Api::namespaced(client.clone(), namespace);
    let seconds = request.timeout.as_secs().max(1).to_string();
    let argv: Vec<String> = ["timeout", "-s", "KILL", seconds.as_str()]
        .into_iter()
        .map(String::from)
        .chain(request.argv.iter().cloned())
        .collect();
    let params = AttachParams::default()
        .container(pod)
        .stdin(request.stdin.is_some())
        .stdout(true)
        .stderr(true);
    let started = Instant::now();
    let work = async {
        let mut process = pods
            .exec(pod, argv, &params)
            .await
            .map_err(|e| failed(LabErrorCode::LabExec, e))?;
        if let (Some(input), Some(mut writer)) = (&request.stdin, process.stdin()) {
            writer
                .write_all(input)
                .await
                .map_err(|e| failed(LabErrorCode::LabExec, e))?;
            writer
                .shutdown()
                .await
                .map_err(|e| failed(LabErrorCode::LabExec, e))?;
        }
        let status = process.take_status();
        let (stdout, stderr) =
            tokio::join!(read_capped(process.stdout()), read_capped(process.stderr()));
        let status = match status {
            Some(status) => status.await,
            None => None,
        };
        Ok::<_, DriverError>((stdout, stderr, status))
    };
    match tokio::time::timeout(request.timeout + GRACE, work).await {
        Err(_) => Ok(ExecOutput {
            exit_code: -1,
            stdout: Vec::new(),
            stderr: Vec::new(),
            timed_out: true,
        }),
        Ok(Err(e)) => Err(e),
        Ok(Ok((stdout, stderr, status))) => {
            let timed_out = started.elapsed() >= request.timeout;
            match exit_code(status.as_ref()) {
                Some(code) => Ok(ExecOutput {
                    exit_code: if timed_out { -1 } else { code },
                    stdout,
                    stderr,
                    timed_out,
                }),
                None => Err(failed(
                    LabErrorCode::LabExec,
                    status
                        .and_then(|s| s.message)
                        .unwrap_or_else(|| "no exit status".into()),
                )),
            }
        }
    }
}

/// Attaches to the learner's shell: `pods/exec` with a TTY into the synced shell pod, a login
/// shell (`bash` where the image has it). The process lives as long as the returned terminal.
pub async fn attach(
    client: &kube::Client,
    namespace: &str,
    size: TerminalSize,
) -> Result<Terminal, DriverError> {
    let pods: Api<Pod> = Api::namespaced(client.clone(), namespace);
    let shell = [
        "sh",
        "-c",
        "if command -v bash >/dev/null 2>&1; then exec bash -l; else exec sh -l; fi",
    ];
    let params = AttachParams::interactive_tty().container(SHELL_CONTAINER);
    let mut process: AttachedProcess = pods
        .exec(HOST_SHELL_POD, shell, &params)
        .await
        .map_err(|e| failed(LabErrorCode::LabTerminal, e))?;
    let (Some(input), Some(output), Some(mut sizes)) =
        (process.stdin(), process.stdout(), process.terminal_size())
    else {
        return Err(failed(
            LabErrorCode::LabTerminal,
            "the exec stream has no TTY",
        ));
    };
    let initial = kube::api::TerminalSize {
        width: size.cols,
        height: size.rows,
    };
    sizes
        .send(initial)
        .await
        .map_err(|e| failed(LabErrorCode::LabTerminal, e))?;
    let (resize, mut resizes) = mpsc::channel::<TerminalSize>(8);
    // The task owns the process: it forwards size changes until the terminal is dropped (its
    // sender closes) or the shell exits, then drops the process, which closes the stream.
    tokio::spawn(async move {
        let finished = process.take_status();
        let finished = async move {
            if let Some(status) = finished {
                status.await;
            }
        };
        tokio::pin!(finished);
        loop {
            tokio::select! {
                () = &mut finished => break,
                next = resizes.recv() => match next {
                    Some(size) => {
                        let size = kube::api::TerminalSize { width: size.cols, height: size.rows };
                        if sizes.send(size).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                },
            }
        }
        drop(process);
    });
    Ok(Terminal {
        input: Box::new(input),
        output: Box::new(output),
        resize,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use k8s_openapi::apimachinery::pkg::apis::meta::v1::{StatusCause, StatusDetails};

    use super::*;

    fn request(target: ExecTarget, principal: ExecPrincipal, argv: &[&str]) -> ExecRequest {
        ExecRequest {
            target,
            principal,
            argv: argv.iter().map(|a| (*a).to_string()).collect(),
            stdin: None,
            timeout: Duration::from_secs(20),
            memory_limit_mib: None,
        }
    }

    #[test]
    fn the_learner_principal_impersonates_the_learner() {
        let argv = checker_argv(
            &request(
                ExecTarget::Checker,
                ExecPrincipal::Learner,
                &["kubectl", "get", "pods"],
            ),
            "busybox",
            "shell",
        )
        .unwrap();
        assert_eq!(
            argv[..2],
            ["kubectl", "--as=system:serviceaccount:default:learner"]
        );
        let as_learner = request(
            ExecTarget::Checker,
            ExecPrincipal::Learner,
            &["cat", "/etc/passwd"],
        );
        assert!(checker_argv(&as_learner, "busybox", "shell").is_err());
        let checker = request(
            ExecTarget::Checker,
            ExecPrincipal::Checker,
            &["kubectl", "get"],
        );
        assert_eq!(
            checker_argv(&checker, "busybox", "shell").unwrap(),
            ["kubectl", "get"]
        );
    }

    #[test]
    fn a_probe_is_a_labelled_pod_without_a_token_that_is_removed() {
        let labels = BTreeMap::from([("app".to_string(), "test".to_string())]);
        let probe = ExecTarget::Probe {
            namespace: "team-a".into(),
            labels,
        };
        let argv = checker_argv(
            &request(
                probe,
                ExecPrincipal::Checker,
                &["wget", "-qO-", "http://api"],
            ),
            "mirror/library/busybox:1.37",
            "shell",
        )
        .unwrap();
        assert_eq!(argv[..2], ["kubectl", "run"]);
        assert!(argv.contains(&"--namespace=team-a".to_string()));
        assert!(argv.contains(&"--labels=app=test".to_string()));
        assert!(argv.contains(&"--rm".to_string()));
        assert!(
            argv.iter()
                .any(|a| a.contains("\"automountServiceAccountToken\":false"))
        );
        assert_eq!(argv[argv.len() - 3..], ["wget", "-qO-", "http://api"]);
    }

    #[test]
    fn a_sandbox_is_a_pod_of_the_shell_image_as_the_learner_without_a_token() {
        let mut sandbox = request(
            ExecTarget::Checker,
            ExecPrincipal::Sandbox,
            &["bash", "-c", "git clone git://git.git/app"],
        );
        sandbox.timeout = Duration::from_secs(7);
        sandbox.memory_limit_mib = Some(96);
        let sent = sandbox_request(&sandbox);
        assert_eq!(sent.timeout, Duration::from_secs(7) + SANDBOX_START);
        assert_eq!(sent.stdin.as_deref(), Some(&b""[..]), "a stdin that ends");
        let argv = checker_argv(&sent, "busybox", "registry/lab-k8s@sha256:ab").unwrap();
        assert_eq!(argv[..2], ["kubectl", "run"]);
        assert!(argv[2].starts_with("sandbox-"));
        for flag in [
            "--namespace=default",
            "--image=registry/lab-k8s@sha256:ab",
            "--rm",
            "-i",
            "--override-type=strategic",
        ] {
            assert!(argv.contains(&flag.to_string()), "{flag}: {argv:?}");
        }
        let overrides: serde_json::Value = serde_json::from_str(
            argv.iter()
                .find_map(|a| a.strip_prefix("--overrides="))
                .unwrap(),
        )
        .unwrap();
        let spec = &overrides["spec"];
        assert_eq!(spec["automountServiceAccountToken"], false);
        assert_eq!(spec["securityContext"]["runAsUser"], 1000);
        assert_eq!(spec["containers"][0]["name"], argv[2].as_str());
        assert_eq!(
            spec["containers"][0]["resources"]["limits"]["memory"],
            "96Mi"
        );
        // The seconds run in the pod; the pod's start is the toolbox's extra time.
        assert_eq!(
            argv[argv.len() - 6..],
            [
                "sh",
                SANDBOX_MARK,
                "7",
                "bash",
                "-c",
                "git clone git://git.git/app"
            ]
        );
        let probe = ExecTarget::Probe {
            namespace: "a".into(),
            labels: BTreeMap::new(),
        };
        assert!(
            checker_argv(
                &request(probe, ExecPrincipal::Sandbox, &["sh"]),
                "busybox",
                "shell"
            )
            .is_err()
        );
    }

    #[test]
    fn a_sandbox_without_its_mark_never_ran_and_124_is_its_timeout() {
        let out = |stdout: &str, exit_code: i32| ExecOutput {
            exit_code,
            stdout: stdout.as_bytes().to_vec(),
            stderr: b"Error from server (Forbidden): exceeded quota".to_vec(),
            timed_out: false,
        };
        let ran = sandbox_output(out(&format!("{SANDBOX_MARK}\n42\n"), 3)).unwrap();
        assert_eq!((ran.exit_code, ran.stdout.as_slice()), (3, &b"42\n"[..]));
        assert!(!ran.timed_out);
        let slow = sandbox_output(out(&format!("{SANDBOX_MARK}\npart"), 124)).unwrap();
        assert!(slow.timed_out);
        assert_eq!(slow.exit_code, -1);
        let never = sandbox_output(out("", 1)).unwrap_err();
        assert!(format!("{never:?}").contains("exceeded quota"), "{never:?}");
    }

    #[test]
    fn exit_codes_come_from_the_status() {
        let success = Status {
            status: Some("Success".into()),
            ..Status::default()
        };
        assert_eq!(exit_code(Some(&success)), Some(0));
        let failure = Status {
            status: Some("Failure".into()),
            reason: Some("NonZeroExitCode".into()),
            details: Some(StatusDetails {
                causes: Some(vec![StatusCause {
                    reason: Some("ExitCode".into()),
                    message: Some("3".into()),
                    ..StatusCause::default()
                }]),
                ..StatusDetails::default()
            }),
            ..Status::default()
        };
        assert_eq!(exit_code(Some(&failure)), Some(3));
        assert_eq!(exit_code(None), None);
    }
}
