//! A template's `setup` as commands (D-128, D-132): each step becomes one command that the driver
//! runs with `exec_for_checker` as the platform (`ExecTarget::Checker`, `ExecPrincipal::Checker`):
//! root on the machine for `linux`, the virtual cluster's administrator in the toolbox (kubectl)
//! for `k8s`. Placeholders are filled with the session's seeds and the built-ins first. No shell
//! sees a seeded value: values reach `sh -c` scripts as positional arguments or on stdin.

use std::collections::BTreeMap;
use std::time::Duration;

use labs::driver::{ExecPrincipal, ExecRequest, ExecTarget};
use labs::seed::{Builtins, SeedError, fill};
use labs::template::{EnvironmentKind, SetupStep};

/// Namespace of the learner's shell pod in a `k8s` environment (the vcluster driver creates it).
pub const SHELL_NAMESPACE: &str = "default";
/// Name of the learner's shell pod in a `k8s` environment.
pub const SHELL_POD: &str = "shell";

/// Seconds a step may take when the template does not say.
const STEP_SECONDS: u64 = 60;
/// Seconds a `wait` step may take when the template does not say (kubectl's own limit; the
/// command gets 15 s more).
const WAIT_SECONDS: u32 = 120;

/// Writes stdin to `$1` (parents created), then sets mode `$2` and owner `$3`.
const WRITE_FILE: &str =
    r#"mkdir -p -- "$(dirname -- "$1")" && cat > "$1" && chmod -- "$2" "$1" && chown -- "$3" "$1""#;
/// [`WRITE_FILE`] in a `k8s` lab's shell container: no owner, because the shell runs as the
/// learner (uid 1000) without root, so the file is already the learner's and `chown` to anyone else
/// is refused (D-177; validation refuses `owner` in `k8s` labs).
const WRITE_FILE_AS_LEARNER: &str =
    r#"mkdir -p -- "$(dirname -- "$1")" && cat > "$1" && chmod -- "$2" "$1""#;
/// Appends stdin (one line) to `$1` (parents created).
const APPEND_LINE: &str = r#"mkdir -p -- "$(dirname -- "$1")" && cat >> "$1""#;

fn exec(argv: Vec<String>, stdin: Option<String>, seconds: u64) -> ExecRequest {
    ExecRequest {
        target: ExecTarget::Checker,
        principal: ExecPrincipal::Checker,
        argv,
        stdin: stdin.map(String::into_bytes),
        timeout: Duration::from_secs(seconds),
        memory_limit_mib: None,
    }
}

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// The commands of one step, in order, with the placeholders filled.
pub fn commands(
    kind: EnvironmentKind,
    step: &SetupStep,
    seeds: &BTreeMap<String, String>,
    builtins: &Builtins,
) -> Result<Vec<ExecRequest>, SeedError> {
    let f = |text: &str| fill(text, seeds, builtins);
    Ok(match step {
        SetupStep::Apply {
            manifest,
            namespace,
        } => {
            let mut argv = args(&["kubectl", "apply", "-f", "-"]);
            if let Some(ns) = namespace {
                argv.extend(["--namespace".to_owned(), f(ns)?]);
            }
            vec![exec(argv, Some(f(manifest)?), STEP_SECONDS)]
        }
        SetupStep::Wait {
            target,
            namespace,
            r#for,
            timeout_seconds,
        } => {
            let seconds = timeout_seconds.unwrap_or(WAIT_SECONDS);
            let mut argv = vec![
                "kubectl".to_owned(),
                "wait".to_owned(),
                f(target)?,
                format!("--for={}", f(r#for)?),
                format!("--timeout={seconds}s"),
            ];
            if let Some(ns) = namespace {
                argv.extend(["--namespace".to_owned(), f(ns)?]);
            }
            vec![exec(argv, None, u64::from(seconds) + 15)]
        }
        SetupStep::WriteFile {
            path,
            content,
            mode,
            owner,
        } => {
            let mode = mode.clone().unwrap_or_else(|| "0644".to_owned());
            let argv = match kind {
                EnvironmentKind::Linux => vec![
                    "sh".to_owned(),
                    "-c".to_owned(),
                    WRITE_FILE.to_owned(),
                    "sh".to_owned(),
                    f(path)?,
                    mode,
                    owner.clone().unwrap_or_else(|| "root:root".to_owned()),
                ],
                // Into the learner's shell container, where the learner works on the files.
                EnvironmentKind::K8s => {
                    let mut argv = args(&[
                        "kubectl",
                        "exec",
                        "-i",
                        "--namespace",
                        SHELL_NAMESPACE,
                        SHELL_POD,
                        "--",
                        "sh",
                        "-c",
                        WRITE_FILE_AS_LEARNER,
                        "sh",
                    ]);
                    argv.extend([f(path)?, mode]);
                    argv
                }
            };
            vec![exec(argv, Some(f(content)?), STEP_SECONDS)]
        }
        SetupStep::WriteLog {
            unit,
            journald,
            file,
            line,
        } => {
            let line = format!("{}\n", f(line)?);
            let mut out = Vec::new();
            if *journald {
                out.push(exec(
                    vec!["systemd-cat".to_owned(), "-t".to_owned(), f(unit)?],
                    Some(line.clone()),
                    STEP_SECONDS,
                ));
            }
            if let Some(file) = file {
                out.push(exec(
                    vec![
                        "sh".to_owned(),
                        "-c".to_owned(),
                        APPEND_LINE.to_owned(),
                        "sh".to_owned(),
                        f(file)?,
                    ],
                    Some(line),
                    STEP_SECONDS,
                ));
            }
            out
        }
        SetupStep::StartService(unit) => systemctl("start", &f(unit)?),
        SetupStep::StopService(unit) => systemctl("stop", &f(unit)?),
        SetupStep::EnableService(unit) => systemctl("enable", &f(unit)?),
        SetupStep::DisableService(unit) => systemctl("disable", &f(unit)?),
        SetupStep::Run {
            command,
            timeout_seconds,
        } => vec![exec(
            command
                .iter()
                .map(|part| f(part))
                .collect::<Result<_, _>>()?,
            None,
            u64::from(timeout_seconds.unwrap_or(60)),
        )],
    })
}

fn systemctl(verb: &str, unit: &str) -> Vec<ExecRequest> {
    vec![exec(
        args(&["systemctl", verb, "--", unit]),
        None,
        STEP_SECONDS,
    )]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seeds() -> BTreeMap<String, String> {
        BTreeMap::from([("error_id".to_owned(), "ERR-AB12C".to_owned())])
    }

    fn builtins() -> Builtins {
        Builtins::new("registry.invalid:5000", uuid::Uuid::nil())
    }

    #[test]
    fn the_brief_example_becomes_journal_file_and_systemctl_commands() {
        let log = SetupStep::WriteLog {
            unit: "payment-api".to_owned(),
            journald: true,
            file: Some("/var/log/payment/app.log".to_owned()),
            line: "FATAL db connection refused id={error_id}".to_owned(),
        };
        let cmds = commands(EnvironmentKind::Linux, &log, &seeds(), &builtins()).unwrap();
        assert_eq!(cmds[0].argv, ["systemd-cat", "-t", "payment-api"]);
        assert_eq!(
            cmds[0].stdin.as_deref(),
            Some(&b"FATAL db connection refused id=ERR-AB12C\n"[..])
        );
        assert_eq!(cmds[1].argv[4], "/var/log/payment/app.log");
        assert!(!cmds[1].argv[2].contains("ERR-"), "seeds only on stdin");
        let stop = SetupStep::StopService("payment-api".to_owned());
        let cmds = commands(EnvironmentKind::Linux, &stop, &seeds(), &builtins()).unwrap();
        assert_eq!(cmds[0].argv, ["systemctl", "stop", "--", "payment-api"]);
        assert_eq!(cmds[0].principal, ExecPrincipal::Checker);
    }

    #[test]
    fn k8s_steps_use_kubectl_and_fill_the_registry() {
        let apply = SetupStep::Apply {
            manifest: "image: {registry}/busybox  # labels: { app: web }".to_owned(),
            namespace: Some("team-a".to_owned()),
        };
        let cmds = commands(EnvironmentKind::K8s, &apply, &seeds(), &builtins()).unwrap();
        assert_eq!(
            cmds[0].argv,
            ["kubectl", "apply", "-f", "-", "--namespace", "team-a"]
        );
        assert_eq!(
            cmds[0].stdin.as_deref(),
            Some(&b"image: registry.invalid:5000/busybox  # labels: { app: web }"[..])
        );
        let wait = SetupStep::Wait {
            target: "pod/web".to_owned(),
            namespace: None,
            r#for: "condition=Ready".to_owned(),
            timeout_seconds: None,
        };
        let cmds = commands(EnvironmentKind::K8s, &wait, &seeds(), &builtins()).unwrap();
        assert_eq!(
            cmds[0].argv,
            [
                "kubectl",
                "wait",
                "pod/web",
                "--for=condition=Ready",
                "--timeout=120s"
            ]
        );
        assert_eq!(cmds[0].timeout, Duration::from_secs(135));
        let file = SetupStep::WriteFile {
            path: "/home/student/pod.yaml".to_owned(),
            content: "kind: Pod\n".to_owned(),
            mode: None,
            owner: None,
        };
        let cmds = commands(EnvironmentKind::K8s, &file, &seeds(), &builtins()).unwrap();
        assert_eq!(
            cmds[0].argv[..7],
            args(&[
                "kubectl",
                "exec",
                "-i",
                "--namespace",
                "default",
                "shell",
                "--"
            ])
        );
        // As the learner: mode, no owner (D-177).
        assert_eq!(cmds[0].argv[9], WRITE_FILE_AS_LEARNER);
        assert_eq!(
            cmds[0].argv[11..],
            args(&["/home/student/pod.yaml", "0644"])
        );
        let unknown = SetupStep::Run {
            command: vec!["echo".to_owned(), "{nope}".to_owned()],
            timeout_seconds: None,
        };
        assert!(commands(EnvironmentKind::K8s, &unknown, &seeds(), &builtins()).is_err());
    }
}
