//! A driver without any cluster (step 13 contract, D-125): for tests, CI and frontend development,
//! and for `linux` labs on a machine without `/dev/kvm` (the session then says so; isolation is
//! never weakened instead). Environments are ready at once; the checker's commands get the answers
//! a test scripts with [`FakeDriver::answer`] (unscripted ones succeed with no output); a port
//! reached from outside answers what [`FakeDriver::listen`] scripts (unscripted ones are closed);
//! the terminal echoes input after a prompt. Each process has its own fake: one that did not make an environment
//! still accepts its handle (read from `labs.sessions`) until it destroys it itself.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};
use tokio::sync::mpsc;

use crate::driver::{
    Connection, DriverError, EnvironmentDriver, EnvironmentHandle, EnvironmentStatus, ExecOutput,
    ExecRequest, PoolStatus, ProvisionRequest, Terminal, TerminalSize,
};
use crate::template::EnvironmentKind;

const NAME: &str = "fake";

/// One pool per kind: both fakes are named "fake", and a shared pool name made them overwrite
/// each other's row in `labs.pools` (and its metrics).
fn pool(kind: EnvironmentKind) -> &'static str {
    match kind {
        EnvironmentKind::K8s => "fake-k8s",
        EnvironmentKind::Linux => "fake-linux",
    }
}

#[derive(Debug, Default)]
struct World {
    /// Live environments this driver made, by id (capacity, `list`).
    environments: BTreeMap<uuid::Uuid, EnvironmentHandle>,
    /// Environments this driver destroyed.
    destroyed: BTreeSet<uuid::Uuid>,
    /// Scripted answers: the first whose argv prefix matches wins.
    answers: Vec<(Vec<String>, ExecOutput)>,
    /// Every command run, in order (for assertions).
    log: Vec<Vec<String>>,
    /// Ports that accept connections from outside, with what they answer.
    listening: BTreeMap<u16, Vec<u8>>,
    /// Every port reached from outside, in order (for assertions).
    outside: Vec<u16>,
    /// What each answered connection from outside sent, up to its blank line.
    requests: Vec<String>,
}

/// The fake driver. Clones share one world.
#[derive(Debug, Clone)]
pub struct FakeDriver {
    kind: EnvironmentKind,
    capacity: u32,
    world: Arc<Mutex<World>>,
}

impl FakeDriver {
    /// A fake for `kind` with room for `capacity` environments.
    pub fn new(kind: EnvironmentKind, capacity: u32) -> Self {
        Self {
            kind,
            capacity,
            world: Arc::default(),
        }
    }

    /// From now on, a checker command whose argv starts with `prefix` returns `output`.
    pub fn answer(&self, prefix: &[&str], output: ExecOutput) {
        self.world().answers.insert(
            0,
            (prefix.iter().map(|s| (*s).to_owned()).collect(), output),
        );
    }

    /// Every command the checker or the setup ran, in order.
    pub fn commands(&self) -> Vec<Vec<String>> {
        self.world().log.clone()
    }

    /// From now on, `port` accepts connections from outside the machine: each reads the request
    /// up to its blank line (or the end), gets `response` as written, and is closed.
    pub fn listen(&self, port: u16, response: &str) {
        self.world()
            .listening
            .insert(port, response.as_bytes().to_vec());
    }

    /// From now on, `port` refuses connections from outside (as every port does at first).
    pub fn close_port(&self, port: u16) {
        self.world().listening.remove(&port);
    }

    /// Every port the checker reached from outside, in order.
    pub fn outside_connections(&self) -> Vec<u16> {
        self.world().outside.clone()
    }

    /// What each connection to a listening port sent before its answer, in order.
    pub fn outside_requests(&self) -> Vec<String> {
        self.world().requests.clone()
    }

    /// Ids of the live environments.
    pub fn environments(&self) -> Vec<uuid::Uuid> {
        self.world().environments.keys().copied().collect()
    }

    fn world(&self) -> std::sync::MutexGuard<'_, World> {
        self.world.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl World {
    /// The orchestrator, the checker and the terminal gateway are separate processes, each with its
    /// own fake; what they share is the handle in `labs.sessions`. So any fake handle counts as live
    /// until this driver destroys it.
    fn is_live(&self, env: &EnvironmentHandle) -> bool {
        env.driver == NAME && !self.destroyed.contains(&env.environment_id)
    }
}

/// A successful command with this output.
pub fn ok(stdout: &str) -> ExecOutput {
    ExecOutput {
        exit_code: 0,
        stdout: stdout.as_bytes().to_vec(),
        stderr: Vec::new(),
        timed_out: false,
    }
}

/// A failed command with this error output.
pub fn failed(exit_code: i32, stderr: &str) -> ExecOutput {
    ExecOutput {
        exit_code,
        stdout: Vec::new(),
        stderr: stderr.as_bytes().to_vec(),
        timed_out: false,
    }
}

#[async_trait]
impl EnvironmentDriver for FakeDriver {
    fn name(&self) -> &'static str {
        NAME
    }

    fn kind(&self) -> EnvironmentKind {
        self.kind
    }

    async fn provision(
        &self,
        request: &ProvisionRequest,
    ) -> Result<EnvironmentHandle, DriverError> {
        let mut world = self.world();
        if let Some(existing) = world.environments.get(&request.environment_id) {
            return Ok(existing.clone());
        }
        if world.environments.len() >= self.capacity as usize {
            return Err(DriverError::NoCapacity);
        }
        let handle = EnvironmentHandle {
            driver: self.name().to_owned(),
            environment_id: request.environment_id,
            pool: pool(self.kind).to_owned(),
            data: serde_json::Value::Null,
        };
        world
            .environments
            .insert(request.environment_id, handle.clone());
        Ok(handle)
    }

    async fn status(&self, env: &EnvironmentHandle) -> Result<EnvironmentStatus, DriverError> {
        Ok(if self.world().is_live(env) {
            EnvironmentStatus::Ready
        } else {
            EnvironmentStatus::Gone
        })
    }

    async fn exec_for_checker(
        &self,
        env: &EnvironmentHandle,
        request: &ExecRequest,
    ) -> Result<ExecOutput, DriverError> {
        let mut world = self.world();
        if !world.is_live(env) {
            return Err(DriverError::Gone);
        }
        world.log.push(request.argv.clone());
        let answer = world
            .answers
            .iter()
            .find(|(prefix, _)| request.argv.starts_with(prefix))
            .map(|(_, output)| output.clone());
        Ok(answer.unwrap_or_else(|| ok("")))
    }

    async fn connect_outside(
        &self,
        env: &EnvironmentHandle,
        port: u16,
        _timeout: std::time::Duration,
    ) -> Result<Option<Box<dyn Connection>>, DriverError> {
        let response = {
            let mut world = self.world();
            if !world.is_live(env) {
                return Err(DriverError::Gone);
            }
            world.outside.push(port);
            world.listening.get(&port).cloned()
        };
        let Some(response) = response else {
            return Ok(None);
        };
        let (client, mut server) = duplex(64 * 1024);
        let world = Arc::clone(&self.world);
        tokio::spawn(async move {
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            while request.len() < 64 * 1024 && !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match server.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&buf[..n]),
                }
            }
            world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .requests
                .push(String::from_utf8_lossy(&request).into_owned());
            let _ = server.write_all(&response).await;
            let _ = server.shutdown().await;
        });
        Ok(Some(Box::new(client)))
    }

    async fn attach_terminal(
        &self,
        env: &EnvironmentHandle,
        _size: TerminalSize,
    ) -> Result<Terminal, DriverError> {
        if !self.world().is_live(env) {
            return Err(DriverError::Gone);
        }
        // The browser's side writes into `input` and reads `output`; the shell side echoes.
        let (browser_in, mut shell_in) = duplex(64 * 1024);
        let (mut shell_out, browser_out) = duplex(64 * 1024);
        let (resize, mut sizes) = mpsc::channel::<TerminalSize>(8);
        tokio::spawn(async move {
            if shell_out.write_all(b"student@lab:~$ ").await.is_err() {
                return;
            }
            let _ = tokio::io::copy(&mut shell_in, &mut shell_out).await;
        });
        tokio::spawn(async move { while sizes.recv().await.is_some() {} });
        Ok(Terminal {
            input: Box::new(browser_in),
            output: Box::new(browser_out),
            resize,
        })
    }

    async fn destroy(&self, env: &EnvironmentHandle) -> Result<(), DriverError> {
        let mut world = self.world();
        world.environments.remove(&env.environment_id);
        world.destroyed.insert(env.environment_id);
        Ok(())
    }

    async fn list(&self) -> Result<Vec<EnvironmentHandle>, DriverError> {
        Ok(self.world().environments.values().cloned().collect())
    }

    async fn pools(&self) -> Result<Vec<PoolStatus>, DriverError> {
        let environments = u32::try_from(self.world().environments.len()).unwrap_or(u32::MAX);
        Ok(vec![PoolStatus {
            name: pool(self.kind).to_owned(),
            kind: self.kind,
            healthy: true,
            environments,
            capacity: self.capacity,
            version: None,
        }])
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;
    use crate::driver::{ExecPrincipal, ExecTarget};
    use crate::template::{EnvironmentOptions, Resources};

    fn request() -> ProvisionRequest {
        ProvisionRequest {
            environment_id: uuid::Uuid::now_v7(),
            kind: EnvironmentKind::K8s,
            template_id: "netpol-default-deny".to_owned(),
            template_version: 1,
            resources: Resources {
                cpu: "1".to_owned(),
                memory: "1Gi".to_owned(),
                ttl_minutes: 45,
                extend_minutes: 15,
                max_extends: 2,
            },
            options: EnvironmentOptions::default(),
            outside_ports: Vec::new(),
        }
    }

    fn exec(argv: &[&str]) -> ExecRequest {
        ExecRequest {
            target: ExecTarget::Checker,
            principal: ExecPrincipal::Checker,
            argv: argv.iter().map(|s| (*s).to_owned()).collect(),
            stdin: None,
            timeout: Duration::from_secs(5),
            memory_limit_mib: None,
        }
    }

    #[tokio::test]
    async fn the_whole_life_of_an_environment() {
        let driver = FakeDriver::new(EnvironmentKind::K8s, 1);
        let first = request();
        let env = driver.provision(&first).await.unwrap();
        assert_eq!(driver.provision(&first).await.unwrap(), env, "idempotent");
        assert!(matches!(
            driver.provision(&request()).await,
            Err(DriverError::NoCapacity)
        ));
        assert_eq!(driver.status(&env).await.unwrap(), EnvironmentStatus::Ready);

        driver.answer(&["kubectl", "get"], ok("networkpolicy/default-deny\n"));
        let out = driver
            .exec_for_checker(&env, &exec(&["kubectl", "get", "netpol", "-n", "team-a"]))
            .await
            .unwrap();
        assert_eq!(out.stdout, b"networkpolicy/default-deny\n");
        assert_eq!(driver.commands().len(), 1);

        let mut terminal = driver
            .attach_terminal(&env, TerminalSize { cols: 80, rows: 24 })
            .await
            .unwrap();
        terminal.input.write_all(b"ls\n").await.unwrap();
        let mut seen = vec![0; 64];
        let mut got = Vec::new();
        while !got.ends_with(b"ls\n") {
            let n = terminal.output.read(&mut seen).await.unwrap();
            got.extend_from_slice(&seen[..n]);
        }
        assert_eq!(got, b"student@lab:~$ ls\n");

        assert_eq!(driver.list().await.unwrap().len(), 1);
        driver.destroy(&env).await.unwrap();
        driver.destroy(&env).await.unwrap();
        assert_eq!(driver.status(&env).await.unwrap(), EnvironmentStatus::Gone);
        assert!(driver.list().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn ports_answer_from_outside_as_scripted() {
        let driver = FakeDriver::new(EnvironmentKind::Linux, 1);
        let env = driver.provision(&request()).await.unwrap();
        let wait = Duration::from_secs(1);
        assert!(
            driver
                .connect_outside(&env, 8080, wait)
                .await
                .unwrap()
                .is_none(),
            "closed at first"
        );

        driver.listen(8080, "HTTP/1.0 200 OK\r\n\r\nok\n");
        let mut connection = driver
            .connect_outside(&env, 8080, wait)
            .await
            .unwrap()
            .expect("open");
        connection
            .write_all(b"GET /health HTTP/1.1\r\nHost: machine\r\n\r\n")
            .await
            .unwrap();
        let mut answer = String::new();
        connection.read_to_string(&mut answer).await.unwrap();
        assert_eq!(answer, "HTTP/1.0 200 OK\r\n\r\nok\n");
        assert_eq!(
            driver.outside_requests(),
            ["GET /health HTTP/1.1\r\nHost: machine\r\n\r\n"]
        );

        driver.close_port(8080);
        assert!(
            driver
                .connect_outside(&env, 8080, wait)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(driver.outside_connections(), [8080, 8080, 8080]);
        driver.destroy(&env).await.unwrap();
        assert!(matches!(
            driver.connect_outside(&env, 8080, wait).await,
            Err(DriverError::Gone)
        ));
    }

    #[tokio::test]
    async fn another_process_uses_the_handle_from_the_database() {
        let orchestrator = FakeDriver::new(EnvironmentKind::K8s, 1);
        let checker = FakeDriver::new(EnvironmentKind::K8s, 1);
        let env = orchestrator.provision(&request()).await.unwrap();

        assert_eq!(
            checker.status(&env).await.unwrap(),
            EnvironmentStatus::Ready
        );
        assert_eq!(
            checker
                .exec_for_checker(&env, &exec(&["true"]))
                .await
                .unwrap(),
            ok("")
        );
        assert!(
            checker.list().await.unwrap().is_empty(),
            "only what it made"
        );

        let other = EnvironmentHandle {
            driver: "vcluster".to_owned(),
            ..env.clone()
        };
        assert_eq!(
            checker.status(&other).await.unwrap(),
            EnvironmentStatus::Gone
        );
        checker.destroy(&env).await.unwrap();
        assert!(matches!(
            checker.exec_for_checker(&env, &exec(&["true"])).await,
            Err(DriverError::Gone)
        ));
    }
}
