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
    DriverError, ExecOutput, ExecPrincipal, ExecRequest, ExecTarget, LabErrorCode, Terminal,
    TerminalSize,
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

/// The command the toolbox runs for a checker or setup request: `Learner` impersonates the
/// learner's ServiceAccount (kubectl only); a probe is a throw-away pod in the virtual cluster with
/// the request's labels (`kubectl run --rm`), under gVisor like every synced pod; `Sandbox` has no
/// meaning in a virtual cluster.
pub fn checker_argv(request: &ExecRequest, probe_image: &str) -> Result<Vec<String>, DriverError> {
    if request.argv.is_empty() {
        return Err(failed(LabErrorCode::LabExec, "an empty command"));
    }
    if request.principal == ExecPrincipal::Sandbox {
        return Err(failed(
            LabErrorCode::LabExec,
            "the vcluster driver has no sandbox principal",
        ));
    }
    match &request.target {
        ExecTarget::Checker => {
            let mut argv = request.argv.clone();
            if request.principal == ExecPrincipal::Learner {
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
        ExecTarget::Probe { namespace, labels } => {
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
        assert!(checker_argv(&as_learner, "busybox").is_err());
        let sandbox = request(ExecTarget::Checker, ExecPrincipal::Sandbox, &["sh"]);
        assert!(checker_argv(&sandbox, "busybox").is_err());
        let checker = request(
            ExecTarget::Checker,
            ExecPrincipal::Checker,
            &["kubectl", "get"],
        );
        assert_eq!(
            checker_argv(&checker, "busybox").unwrap(),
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
