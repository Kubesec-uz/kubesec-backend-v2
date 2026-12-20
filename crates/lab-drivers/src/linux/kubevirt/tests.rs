//! The driver's configuration and keys, and SSH end to end over the tunnel's framing: an in-process
//! SSH server (russh's) behind an in-memory WebSocket stands in for sshd behind virt-api.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::{Algorithm, PrivateKey, PublicKey};
use russh::server::{self, Auth, Msg, Session as ServerSession, VerifiedPublicKey};
use russh::{Channel, ChannelId};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use labs::driver::{ExecPrincipal, ExecTarget};

use super::*;

fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
    let pairs: Vec<(String, String)> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    move |name| {
        pairs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    }
}

#[test]
fn each_service_needs_only_its_own_keys() {
    let orchestrator = [
        ("KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG", "/k"),
        (CHECKER_KEY, "/keys/checker"),
        (LEARNER_PUBLIC_KEY, "/keys/learner.pub"),
    ];
    let config = KubevirtConfig::from_lookup(Role::Orchestrator, &lookup(&orchestrator)).unwrap();
    assert_eq!(
        config.checker_key.as_deref(),
        Some(Path::new("/keys/checker"))
    );
    assert_eq!(config.learner_key, None);
    assert_eq!(config.pool, "lab-vm-pool-01");
    assert_eq!(config.capacity, 4);
    assert_eq!(config.image_prefix, "quay.io/containerdisks");
    assert_eq!(config.kubevirt_namespace, "kubevirt");
    let err =
        KubevirtConfig::from_lookup(Role::Orchestrator, &lookup(&orchestrator[..2])).unwrap_err();
    assert!(err.to_string().contains(LEARNER_PUBLIC_KEY));

    let checker = lookup(&[("KUBESEC_LAB_CHECKER_KUBECONFIG", "/k")]);
    let err = KubevirtConfig::from_lookup(Role::Checker, &checker).unwrap_err();
    assert!(err.to_string().contains(CHECKER_KEY));

    let gateway = lookup(&[
        ("KUBESEC_LAB_GATEWAY_KUBECONFIG", "/k"),
        (LEARNER_KEY, "/keys/learner"),
        ("KUBESEC_LABS_LINUX_CAPACITY", "9"),
    ]);
    let config = KubevirtConfig::from_lookup(Role::Gateway, &gateway).unwrap();
    assert_eq!(config.checker_key, None);
    assert_eq!(config.capacity, 9);
    let err = KubevirtConfig::from_lookup(Role::Gateway, &lookup(&[])).unwrap_err();
    assert!(err.to_string().contains("KUBESEC_LAB_GATEWAY_KUBECONFIG"));
}

#[test]
fn keys_are_unencrypted_ed25519() {
    let (private, public) = host_key().unwrap();
    assert!(private.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----"));
    assert!(public.starts_with("ssh-ed25519 "));
    let key = parse_private(&private).unwrap();
    assert_eq!(key.public_key().to_openssh().unwrap(), public);
    assert!(parse_private("not a key").is_err());
    // Two machines never share a host key.
    assert_ne!(host_key().unwrap().1, public);
}

#[test]
fn keys_are_read_from_their_files() {
    let dir = std::env::temp_dir().join(format!("kubesec-keys-{}", Uuid::now_v7().simple()));
    std::fs::create_dir(&dir).unwrap();
    let (private, public) = host_key().unwrap();
    std::fs::write(dir.join("checker"), &private).unwrap();
    std::fs::write(dir.join("learner.pub"), format!("{public}\n")).unwrap();
    let mut config = KubevirtConfig::from_lookup(
        Role::Orchestrator,
        &lookup(&[
            ("KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG", "/k"),
            (CHECKER_KEY, dir.join("checker").to_str().unwrap()),
            (
                LEARNER_PUBLIC_KEY,
                dir.join("learner.pub").to_str().unwrap(),
            ),
        ]),
    )
    .unwrap();
    let keys = Keys::load(&config).unwrap();
    assert!(keys.checker.is_some() && keys.learner.is_none());
    assert_eq!(keys.learner_public.unwrap().to_openssh().unwrap(), public);
    config.checker_key = Some(dir.join("missing"));
    let err = Keys::load(&config).unwrap_err();
    assert!(err.to_string().contains("missing"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_handle_pins_the_machines_host_key() {
    let driver = KubevirtDriver::new(
        KubevirtConfig::from_lookup(
            Role::Gateway,
            &lookup(&[
                ("KUBESEC_LAB_GATEWAY_KUBECONFIG", "/k"),
                (LEARNER_KEY, "/l"),
            ]),
        )
        .unwrap(),
        Keys::default(),
    );
    let id = Uuid::now_v7();
    let (_, public) = host_key().unwrap();
    let handle = driver.handle(id, Some(&public));
    assert_eq!(handle.driver, "kubevirt");
    assert_eq!(handle.data["namespace"], format!("lab-{}", id.simple()));
    assert_eq!(handle.data["vmi"], "lab");
    assert_eq!(pinned_key(&handle).unwrap().to_openssh().unwrap(), public);
    let listed = driver.handle(id, None);
    assert!(matches!(
        pinned_key(&listed),
        Err(DriverError::Failed {
            code: LabErrorCode::LabHandle,
            ..
        })
    ));
}

#[test]
fn conditions_are_read_from_the_status() {
    let object: DynamicObject = serde_json::from_value(json!({
        "apiVersion": "kubevirt.io/v1",
        "kind": "VirtualMachineInstance",
        "metadata": {"name": "lab"},
        "status": {"phase": "Running", "conditions": [
            {"type": "Paused", "status": "False"},
            {"type": "Ready", "status": "True"},
        ]},
    }))
    .unwrap();
    assert!(condition(&object, "Ready"));
    assert!(!condition(&object, "Paused"));
    assert!(!condition(&object, "Available"));
}

/// What the stand-in machine saw.
#[derive(Debug, Default)]
struct Seen {
    commands: Vec<String>,
    pty: Option<(String, u32, u32)>,
    sizes: Vec<(u32, u32)>,
}

/// A stand-in sshd: one user with one key. An exec answers with its stdin on stdout, a line on
/// stderr and exit status 3 once stdin ends (status 0 for `true`); a shell echoes what it gets.
#[derive(Clone)]
struct Machine {
    user: &'static str,
    key: PublicKey,
    seen: Arc<Mutex<Seen>>,
    stdin: Vec<u8>,
    shell: bool,
}

impl server::Handler for Machine {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        Ok(
            if user == self.user && key.public_key.key_data() == self.key.key_data() {
                Auth::Accept
            } else {
                Auth::reject()
            },
        )
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(data).into_owned();
        self.seen.lock().unwrap().commands.push(command);
        session.channel_success(channel)
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        if self.shell {
            session.data(channel, data.to_vec())
        } else {
            self.stdin.extend_from_slice(data);
            Ok(())
        }
    }

    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        let succeeds = self
            .seen
            .lock()
            .unwrap()
            .commands
            .last()
            .is_some_and(|c| c.ends_with(" true"));
        session.data(channel, std::mem::take(&mut self.stdin))?;
        session.extended_data(channel, 1, b"to stderr".to_vec())?;
        session.exit_status_request(channel, if succeeds { 0 } else { 3 })?;
        session.eof(channel)?;
        session.close(channel)
    }

    async fn pty_request(
        &mut self,
        _channel: ChannelId,
        term: &str,
        col_width: u32,
        row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        _modes: &[(russh::Pty, u32)],
        _session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        self.seen.lock().unwrap().pty = Some((term.to_owned(), col_width, row_height));
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        self.shell = true;
        session.channel_success(channel)?;
        session.data(channel, b"student@lab:~$ ".to_vec())
    }

    async fn window_change_request(
        &mut self,
        _channel: ChannelId,
        col_width: u32,
        row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        _session: &mut ServerSession,
    ) -> Result<(), Self::Error> {
        self.seen
            .lock()
            .unwrap()
            .sizes
            .push((col_width, row_height));
        Ok(())
    }
}

/// A stand-in machine for `user` with `user_key` behind an in-memory WebSocket: the client's side
/// of the tunnel, the machine's host key, and what the machine sees.
async fn machine(
    user: &'static str,
    user_key: &PrivateKey,
) -> (
    tunnel::WsIo<tokio::io::DuplexStream>,
    PublicKey,
    Arc<Mutex<Seen>>,
) {
    let (client, server) = tunnel::tests::pair().await;
    let host = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let host_public = host.public_key().clone();
    let config = Arc::new(server::Config {
        keys: vec![host],
        auth_rejection_time: Duration::ZERO,
        auth_rejection_time_initial: Some(Duration::ZERO),
        ..server::Config::default()
    });
    let seen = Arc::new(Mutex::new(Seen::default()));
    let handler = Machine {
        user,
        key: user_key.public_key().clone(),
        seen: Arc::clone(&seen),
        stdin: Vec::new(),
        shell: false,
    };
    tokio::spawn(async move {
        if let Ok(running) = server::run_stream(config, tunnel::WsIo::new(server), handler).await {
            let _ = running.await;
        }
    });
    (client, host_public, seen)
}

fn user_key() -> Arc<PrivateKey> {
    Arc::new(PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap())
}

fn request(argv: &[&str], stdin: Option<&[u8]>) -> ExecRequest {
    ExecRequest {
        target: ExecTarget::Checker,
        principal: ExecPrincipal::Checker,
        argv: argv.iter().map(|a| (*a).to_owned()).collect(),
        stdin: stdin.map(<[u8]>::to_vec),
        timeout: Duration::from_secs(5),
        memory_limit_mib: None,
    }
}

#[tokio::test]
async fn a_command_runs_over_ssh_through_the_tunnel() {
    let key = user_key();
    let (stream, host, seen) = machine(CHECKER_USER, &key).await;
    let session = ssh::connect(stream, &host, CHECKER_USER, &key)
        .await
        .unwrap();
    let output = ssh::exec(
        &session,
        &request(
            &["sh", "-c", "cat > \"$1\"", "sh", "/x"],
            Some(b"seeded value"),
        ),
    )
    .await
    .unwrap();
    assert_eq!(output.exit_code, 3);
    assert!(!output.timed_out);
    assert_eq!(output.stdout, b"seeded value");
    assert_eq!(output.stderr, b"to stderr");
    let output = ssh::exec(&session, &request(&["true"], None))
        .await
        .unwrap();
    assert_eq!((output.exit_code, output.stdout.len()), (0, 0));
    session.close().await;
    let commands = seen.lock().unwrap().commands.clone();
    assert_eq!(
        commands,
        [
            r#"sudo -n -- timeout -s KILL 5 sh -c 'cat > "$1"' sh /x"#,
            "sudo -n -- timeout -s KILL 5 true",
        ]
    );
}

#[tokio::test]
async fn another_host_key_is_refused() {
    let key = user_key();
    let (stream, _, seen) = machine(CHECKER_USER, &key).await;
    let impostor = user_key().public_key().clone();
    let refused = ssh::connect(stream, &impostor, CHECKER_USER, &key).await;
    assert!(refused.is_err());
    assert!(seen.lock().unwrap().commands.is_empty());
}

#[tokio::test]
async fn another_users_key_is_refused() {
    let key = user_key();
    let (stream, host, _) = machine(LEARNER_USER, &key).await;
    let other_key = user_key();
    let refused = ssh::connect(stream, &host, LEARNER_USER, &other_key).await;
    assert!(refused.unwrap_err().to_string().contains("refused the key"));
}

#[tokio::test]
async fn the_terminal_is_a_pty_shell_that_follows_the_window() {
    let key = user_key();
    let (stream, host, seen) = machine(LEARNER_USER, &key).await;
    let session = ssh::connect(stream, &host, LEARNER_USER, &key)
        .await
        .unwrap();
    let mut terminal = ssh::terminal(
        session,
        TerminalSize {
            cols: 120,
            rows: 40,
        },
    )
    .await
    .unwrap();
    let mut prompt = [0u8; 15];
    terminal.output.read_exact(&mut prompt).await.unwrap();
    assert_eq!(&prompt, b"student@lab:~$ ");
    terminal.input.write_all(b"ls\r").await.unwrap();
    terminal.input.flush().await.unwrap();
    let mut echo = [0u8; 3];
    terminal.output.read_exact(&mut echo).await.unwrap();
    assert_eq!(&echo, b"ls\r");
    terminal
        .resize
        .send(TerminalSize {
            cols: 100,
            rows: 30,
        })
        .await
        .unwrap();
    // The size travels through the terminal's task, apart from the keystrokes: wait for it.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while seen.lock().unwrap().sizes.is_empty() {
        assert!(tokio::time::Instant::now() < deadline, "no window change");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let seen = seen.lock().unwrap();
    assert_eq!(seen.pty, Some(("xterm-256color".to_owned(), 120, 40)));
    assert_eq!(seen.sizes, [(100, 30)]);
}

// --- connections from outside the machine (D-168) -------------------------------------------------

/// What the stand-in virt-api does with a port-forward to a port.
#[derive(Debug, Clone, Copy)]
enum Port {
    /// Upgrades; the machine then answers one HTTP request.
    Serves,
    /// virt-api's 500: it could not connect (KubeVirt v1.10.0 `dialers.go`).
    Refuses,
    /// Another 500.
    Fails,
    /// Never answers.
    Hangs,
}

/// A stand-in API server with virt-api behind it, on 127.0.0.1: port-forwards to the machine of
/// `namespace` do what `port` says; any other path is 404, as for a machine that is gone.
async fn virt_api(namespace: String, port: fn(u16) -> Port) -> kube::Client {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let namespace = namespace.clone();
            tokio::spawn(async move { answer(stream, &namespace, port).await });
        }
    });
    // As `crate::client`: with the whole workspace built, rustls has two providers to choose from.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let config = kube::Config::new(format!("http://{address}").parse().unwrap());
    kube::Client::try_from(config).unwrap()
}

async fn answer(mut stream: tokio::net::TcpStream, namespace: &str, port: fn(u16) -> Port) {
    use futures::{SinkExt as _, StreamExt as _};
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
    use tokio_tungstenite::tungstenite::protocol::Role as WsRole;

    let mut head = Vec::new();
    let mut buf = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut buf).await {
            Ok(0) | Err(_) => return,
            Ok(n) => head.extend_from_slice(&buf[..n]),
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let path = head
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_owned();
    let key = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("sec-websocket-key")
                .then(|| value.trim().to_owned())
        })
        .unwrap_or_default();
    let prefix = format!(
        "/apis/subresources.kubevirt.io/v1/namespaces/{namespace}/virtualmachineinstances/{VMI}/portforward/"
    );
    let asked = path
        .strip_prefix(&prefix)
        .and_then(|rest| rest.strip_suffix("/tcp"))
        .and_then(|number| number.parse::<u16>().ok());
    let Some(asked) = asked else {
        return refuse(
            stream,
            404,
            "virtualmachineinstances.kubevirt.io \"lab\" not found",
        )
        .await;
    };
    match port(asked) {
        Port::Serves => {
            let upgrade = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
                 Sec-WebSocket-Accept: {}\r\nSec-WebSocket-Protocol: {}\r\n\r\n",
                derive_accept_key(key.as_bytes()),
                tunnel::PROTOCOL
            );
            if stream.write_all(upgrade.as_bytes()).await.is_err() {
                return;
            }
            let mut ws =
                tokio_tungstenite::WebSocketStream::from_raw_socket(stream, WsRole::Server, None)
                    .await;
            let mut request = Vec::new();
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match ws.next().await {
                    Some(Ok(Message::Binary(bytes))) => request.extend_from_slice(&bytes),
                    Some(Ok(_)) => {}
                    _ => return,
                }
            }
            let reply = format!(
                "HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\n\r\nok {}\n",
                String::from_utf8_lossy(&request)
                    .lines()
                    .next()
                    .unwrap_or_default()
            );
            let _ = ws.send(Message::binary(reply.into_bytes())).await;
            let _ = ws.close(None).await;
        }
        Port::Refuses => {
            let message = format!(
                "Internal error occurred: dialing VM: dial tcp 10.244.0.9:{asked}: connect: \
                 connection refused"
            );
            refuse(stream, 500, &message).await;
        }
        Port::Fails => refuse(stream, 500, "Internal error occurred: no launcher pod").await,
        Port::Hangs => tokio::time::sleep(Duration::from_secs(30)).await,
    }
}

/// A Kubernetes `Status` refusal, and the connection closed.
async fn refuse(mut stream: tokio::net::TcpStream, code: u16, message: &str) {
    let body = serde_json::json!({
        "kind": "Status", "apiVersion": "v1", "metadata": {}, "status": "Failure",
        "message": message, "code": code,
    })
    .to_string();
    let reason = if code == 404 {
        "Not Found"
    } else {
        "Internal Server Error"
    };
    let reply = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(reply.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// The checker's driver with a machine whose ports do what `port` says.
async fn outside(port: fn(u16) -> Port) -> (KubevirtDriver, EnvironmentHandle) {
    let config = KubevirtConfig::from_lookup(
        Role::Checker,
        &lookup(&[
            ("KUBESEC_LAB_CHECKER_KUBECONFIG", "/unused"),
            (CHECKER_KEY, "/unused"),
        ]),
    )
    .unwrap();
    let id = Uuid::now_v7();
    let client = virt_api(namespace_name(id), port).await;
    let driver = KubevirtDriver::with_client(config, Keys::default(), client);
    let env = driver.handle(id, None);
    (driver, env)
}

const WAIT: Duration = Duration::from_millis(500);

#[tokio::test]
async fn an_open_port_is_a_stream_to_the_machine() {
    let (driver, env) = outside(|_| Port::Serves).await;
    let mut stream = driver
        .connect_outside(&env, 8080, WAIT)
        .await
        .unwrap()
        .expect("open");
    stream
        .write_all(b"GET /health HTTP/1.1\r\nHost: machine:8080\r\n\r\n")
        .await
        .unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).await.unwrap();
    assert_eq!(
        reply,
        "HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\n\r\nok GET /health HTTP/1.1\n"
    );
}

#[tokio::test]
async fn a_refused_or_silent_port_is_closed() {
    let (driver, env) = outside(|port| match port {
        8080 => Port::Refuses,
        _ => Port::Serves,
    })
    .await;
    assert!(
        driver
            .connect_outside(&env, 8080, WAIT)
            .await
            .unwrap()
            .is_none()
    );

    // Silent, while SSH answers through the same path: the machine drops the packets.
    let (driver, env) = outside(|port| match port {
        SSH_PORT => Port::Serves,
        _ => Port::Hangs,
    })
    .await;
    assert!(
        driver
            .connect_outside(&env, 6379, WAIT)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_path_that_does_not_work_is_never_read_as_a_closed_port() {
    // Nothing answers, SSH neither: the check cannot decide.
    let (driver, env) = outside(|_| Port::Hangs).await;
    let error = driver
        .connect_outside(&env, 6379, WAIT)
        .await
        .err()
        .unwrap();
    assert!(
        matches!(&error, DriverError::Failed { code: LabErrorCode::LabExec, message }
            if message.contains("nor did SSH")),
        "{error}"
    );
    // Another failure of virt-api.
    let (driver, env) = outside(|_| Port::Fails).await;
    let error = driver
        .connect_outside(&env, 8080, WAIT)
        .await
        .err()
        .unwrap();
    assert!(
        matches!(&error, DriverError::Failed { code: LabErrorCode::LabExec, message }
            if message.contains("no launcher pod")),
        "{error}"
    );
    // The machine is gone.
    let (driver, _) = outside(|_| Port::Serves).await;
    let other = driver.handle(Uuid::now_v7(), None);
    assert!(matches!(
        driver.connect_outside(&other, 8080, WAIT).await,
        Err(DriverError::Gone)
    ));
}

#[test]
fn only_virt_apis_dial_failure_means_a_refused_port() {
    let refused =
        "Internal error occurred: dialing VM: dial tcp 10.244.0.9:22: connect: connection refused";
    assert!(port_refused(
        http::StatusCode::INTERNAL_SERVER_ERROR,
        refused
    ));
    assert!(!port_refused(http::StatusCode::BAD_GATEWAY, refused));
    assert!(!port_refused(
        http::StatusCode::INTERNAL_SERVER_ERROR,
        "Internal error occurred: something else"
    ));
}
