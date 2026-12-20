//! SSH to a lab machine over the port-forward tunnel (russh: https://docs.rs/russh/0.66.2), with
//! the machine's host key pinned from the environment's handle and the platform's keys.
//!
//! The checker and setup log in as `kubesec` and run each command through [`command_line`]:
//! as root (`sudo`), as the learner (`runuser`, as the contract says), or, for a learner's script,
//! as the sandbox user in a transient systemd service with the request's memory and time limits
//! (`systemd-run`). The terminal logs in as `student` with a pseudo-terminal and a login shell.

use std::sync::Arc;
use std::time::{Duration, Instant};

use russh::keys::{PrivateKey, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{ChannelMsg, Disconnect, client};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

use labs::driver::{
    DriverError, ExecOutput, ExecPrincipal, ExecRequest, ExecTarget, LabErrorCode, Terminal,
    TerminalSize,
};

use super::objects::{LEARNER_USER, SANDBOX_USER};
use crate::apply::failed;

/// Output kept per stream (the contract: 1 MiB).
pub const OUTPUT_LIMIT: usize = 1024 * 1024;
/// Extra wall-clock time over the command's own `timeout` before the session is dropped.
pub const GRACE: Duration = Duration::from_secs(10);
/// Memory of a sandboxed script when the request names none.
const SANDBOX_MEBIBYTES: u32 = 256;
/// The terminal type the gateway's xterm.js speaks.
const TERM: &str = "xterm-256color";

/// The SSH client's configuration: russh's defaults (ed25519 host keys, curve25519 key exchange,
/// AEAD ciphers from aws-lc-rs), no inactivity timeout of its own (the exec deadline and the
/// gateway's idle rules govern).
pub fn config() -> Arc<client::Config> {
    Arc::new(client::Config::default())
}

/// Accepts exactly the host key in the environment's handle.
#[derive(Debug)]
struct Pinned(PublicKey);

impl client::Handler for Pinned {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(matches!(
            server_public_key,
            PublicKeyOrCertificate::PublicKey { key, .. } if key.key_data() == self.0.key_data()
        ))
    }
}

/// An authenticated SSH session.
pub struct Session {
    handle: client::Handle<Pinned>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").finish_non_exhaustive()
    }
}

/// Logs in as `user` with `key` over `stream`, if the server shows `host_key`.
pub async fn connect<S>(
    stream: S,
    host_key: &PublicKey,
    user: &str,
    key: &Arc<PrivateKey>,
) -> anyhow::Result<Session>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut handle = client::connect_stream(config(), stream, Pinned(host_key.clone()))
        .await
        .map_err(|e| anyhow::anyhow!("SSH handshake: {e}"))?;
    let auth = handle
        .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::clone(key), None))
        .await?;
    if !auth.success() {
        anyhow::bail!("the machine refused the key of {user}");
    }
    Ok(Session { handle })
}

impl Session {
    /// Ends the session.
    pub async fn close(self) {
        let _ = self
            .handle
            .disconnect(Disconnect::ByApplication, "", "en")
            .await;
    }
}

/// `text` as one shell word (POSIX single quotes; plain words stay as they are).
pub fn quote(text: &str) -> String {
    let plain = !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-./=:,+@%".contains(&b));
    if plain {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

fn words(argv: &[String]) -> String {
    argv.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ")
}

/// The command line the checker's user runs for a request (sshd hands it to the user's shell):
/// `timeout -s KILL <seconds>` around the request's program, under
/// - `Checker`: root, `sudo -n`;
/// - `Learner`: the learner's user, `sudo -n runuser -u student --`;
/// - `Sandbox`: the sandbox user in a transient service, `sudo -n systemd-run` with `--pipe`
///   (the session's stdin, stdout and stderr), `--wait` (its exit status: "the return value will be
///   propagated from the service"), `--collect`, `MemoryMax=` and `MemorySwapMax=0` from the
///   request, `RuntimeMaxSec=` past the timeout, `NoNewPrivileges=`, `PrivateTmp=`,
///   `ProtectSystem=strict` and `ProtectHome=read-only`
///   (https://www.freedesktop.org/software/systemd/man/latest/systemd-run.html, `systemd.exec`,
///   `systemd.resource-control`, `systemd.service`, read 2026-12-20).
///
/// A probe target is the `k8s` driver's; a machine has none.
pub fn command_line(request: &ExecRequest) -> Result<String, DriverError> {
    if request.argv.is_empty() {
        return Err(failed(LabErrorCode::LabExec, "an empty command"));
    }
    if let ExecTarget::Probe { .. } = request.target {
        return Err(failed(
            LabErrorCode::LabExec,
            "a linux machine has no probe target",
        ));
    }
    let seconds = request.timeout.as_secs().max(1);
    let program = format!("timeout -s KILL {seconds} {}", words(&request.argv));
    Ok(match request.principal {
        ExecPrincipal::Checker => format!("sudo -n -- {program}"),
        ExecPrincipal::Learner => format!("sudo -n -- runuser -u {LEARNER_USER} -- {program}"),
        ExecPrincipal::Sandbox => {
            let mebibytes = request.memory_limit_mib.unwrap_or(SANDBOX_MEBIBYTES).max(1);
            let properties = [
                format!("User={SANDBOX_USER}"),
                format!("MemoryMax={mebibytes}M"),
                "MemorySwapMax=0".to_owned(),
                format!("RuntimeMaxSec={}", seconds + 5),
                "NoNewPrivileges=yes".to_owned(),
                "PrivateTmp=yes".to_owned(),
                "ProtectSystem=strict".to_owned(),
                "ProtectHome=read-only".to_owned(),
            ];
            let properties: Vec<String> = properties.iter().map(|p| format!("-p {p}")).collect();
            format!(
                "sudo -n -- systemd-run --quiet --pipe --wait --collect --service-type=exec {} -- {program}",
                properties.join(" ")
            )
        }
    })
}

fn keep(kept: &mut Vec<u8>, data: &[u8]) {
    let room = OUTPUT_LIMIT.saturating_sub(kept.len());
    kept.extend_from_slice(&data[..data.len().min(room)]);
}

/// Runs `command` with `stdin`; the caller bounds the time. `None` as the exit code: the session
/// ended without one (a signal, or the command was refused).
pub async fn run(
    session: &Session,
    command: &str,
    stdin: Option<&[u8]>,
) -> anyhow::Result<(Option<i32>, Vec<u8>, Vec<u8>)> {
    let channel = session.handle.channel_open_session().await?;
    channel.exec(true, command).await?;
    let (mut read, write) = channel.split();
    let send = async {
        if let Some(input) = stdin {
            write.data(input).await?;
        }
        write.eof().await
    };
    let receive = async {
        let (mut stdout, mut stderr, mut code) = (Vec::new(), Vec::new(), None);
        while let Some(message) = read.wait().await {
            match message {
                ChannelMsg::Data { data } => keep(&mut stdout, &data),
                ChannelMsg::ExtendedData { data, ext: 1 } => keep(&mut stderr, &data),
                ChannelMsg::ExitStatus { exit_status } => {
                    code = Some(i32::try_from(exit_status).unwrap_or(i32::MAX));
                }
                ChannelMsg::Failure => anyhow::bail!("the machine refused the command"),
                ChannelMsg::Close => break,
                _ => {}
            }
        }
        Ok((code, stdout, stderr))
    };
    let (sent, received) = tokio::join!(send, receive);
    let received = received?;
    // A command that exits before reading its input closes the channel under the sender.
    if let Err(e) = sent
        && received.0.is_none()
    {
        return Err(e.into());
    }
    Ok(received)
}

/// Runs a checker or setup request with its timeout (plus [`GRACE`]) and the contract's output
/// caps; `timed_out` when it ran for its whole timeout.
pub async fn exec(session: &Session, request: &ExecRequest) -> Result<ExecOutput, DriverError> {
    let command = command_line(request)?;
    let started = Instant::now();
    let work = run(session, &command, request.stdin.as_deref());
    match tokio::time::timeout(request.timeout + GRACE, work).await {
        Err(_) => Ok(ExecOutput {
            exit_code: -1,
            stdout: Vec::new(),
            stderr: Vec::new(),
            timed_out: true,
        }),
        Ok(Err(e)) => Err(failed(LabErrorCode::LabExec, format!("{e:#}"))),
        Ok(Ok((code, stdout, stderr))) => {
            let timed_out = started.elapsed() >= request.timeout;
            match code {
                Some(code) => Ok(ExecOutput {
                    exit_code: if timed_out { -1 } else { code },
                    stdout,
                    stderr,
                    timed_out,
                }),
                None if timed_out => Ok(ExecOutput {
                    exit_code: -1,
                    stdout,
                    stderr,
                    timed_out,
                }),
                None => Err(failed(LabErrorCode::LabExec, "no exit status")),
            }
        }
    }
}

/// The learner's terminal: a pseudo-terminal of `size` and a login shell. A task owns the session:
/// it copies the shell's output to [`Terminal::output`] and size changes to the machine, and ends
/// the session when the shell exits or the terminal is dropped.
pub async fn terminal(session: Session, size: TerminalSize) -> Result<Terminal, DriverError> {
    let open = async {
        let channel = session.handle.channel_open_session().await?;
        channel
            .request_pty(
                false,
                TERM,
                u32::from(size.cols),
                u32::from(size.rows),
                0,
                0,
                &[],
            )
            .await?;
        channel.request_shell(true).await?;
        Ok::<_, russh::Error>(channel)
    };
    let channel = open
        .await
        .map_err(|e| failed(LabErrorCode::LabTerminal, e))?;
    let (mut read, write) = channel.split();
    let input = write.make_writer();
    let (mut output, shown) = tokio::io::duplex(64 * 1024);
    let (resize, mut resizes) = mpsc::channel::<TerminalSize>(8);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                message = read.wait() => match message {
                    Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                        if output.write_all(&data).await.is_err() {
                            break;
                        }
                    }
                    Some(ChannelMsg::Failure) => {
                        tracing::warn!("the lab machine refused the learner's shell");
                        break;
                    }
                    Some(ChannelMsg::Close) | None => break,
                    Some(_) => {}
                },
                next = resizes.recv() => match next {
                    Some(size) => {
                        let (cols, rows) = (u32::from(size.cols), u32::from(size.rows));
                        if write.window_change(cols, rows, 0, 0).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                },
            }
        }
        drop(output);
        session.close().await;
    });
    Ok(Terminal {
        input: Box::new(input),
        output: Box::new(shown),
        resize,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn request(principal: ExecPrincipal, argv: &[&str]) -> ExecRequest {
        ExecRequest {
            target: ExecTarget::Checker,
            principal,
            argv: argv.iter().map(|a| (*a).to_owned()).collect(),
            stdin: None,
            timeout: Duration::from_secs(20),
            memory_limit_mib: Some(128),
        }
    }

    #[test]
    fn words_are_quoted_for_the_shell() {
        assert_eq!(quote("systemctl"), "systemctl");
        assert_eq!(quote("/opt/payment-api/health"), "/opt/payment-api/health");
        assert_eq!(quote(""), "''");
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote("$(reboot)"), "'$(reboot)'");
        assert_eq!(quote("x;y"), "'x;y'");
        assert_eq!(quote("line\nnext"), "'line\nnext'");
    }

    #[test]
    fn the_checker_runs_as_root_with_a_hard_timeout() {
        let line = command_line(&request(
            ExecPrincipal::Checker,
            &["sh", "-c", "cat > \"$1\"", "sh", "/etc/x"],
        ))
        .unwrap();
        assert_eq!(
            line,
            r#"sudo -n -- timeout -s KILL 20 sh -c 'cat > "$1"' sh /etc/x"#
        );
    }

    #[test]
    fn the_learner_principal_is_the_learners_user() {
        let line = command_line(&request(ExecPrincipal::Learner, &["id", "-un"])).unwrap();
        assert_eq!(
            line,
            "sudo -n -- runuser -u student -- timeout -s KILL 20 id -un"
        );
    }

    #[test]
    fn a_learner_script_runs_unprivileged_with_its_limits() {
        let line = command_line(&request(
            ExecPrincipal::Sandbox,
            &["/home/student/solve.sh", "a b"],
        ))
        .unwrap();
        assert!(line.starts_with(
            "sudo -n -- systemd-run --quiet --pipe --wait --collect --service-type=exec "
        ));
        for property in [
            "-p User=kubesec-sandbox",
            "-p MemoryMax=128M",
            "-p MemorySwapMax=0",
            "-p RuntimeMaxSec=25",
            "-p NoNewPrivileges=yes",
            "-p PrivateTmp=yes",
            "-p ProtectSystem=strict",
            "-p ProtectHome=read-only",
        ] {
            assert!(line.contains(property), "{property} in {line}");
        }
        assert!(line.ends_with("-- timeout -s KILL 20 /home/student/solve.sh 'a b'"));
        let mut default = request(ExecPrincipal::Sandbox, &["x"]);
        default.memory_limit_mib = None;
        assert!(
            command_line(&default)
                .unwrap()
                .contains("-p MemoryMax=256M")
        );
    }

    #[test]
    fn empty_commands_and_probes_are_refused() {
        assert!(command_line(&request(ExecPrincipal::Checker, &[])).is_err());
        let mut probe = request(ExecPrincipal::Checker, &["true"]);
        probe.target = ExecTarget::Probe {
            namespace: "default".into(),
            labels: BTreeMap::new(),
        };
        assert!(command_line(&probe).is_err());
    }

    #[test]
    fn output_is_capped() {
        let mut kept = Vec::new();
        keep(&mut kept, &vec![b'a'; OUTPUT_LIMIT - 1]);
        keep(&mut kept, b"bcd");
        assert_eq!(kept.len(), OUTPUT_LIMIT);
        assert_eq!(kept.last(), Some(&b'b'));
    }
}
