//! The environment driver (step 13 contract, D-125): the only code that touches a lab cluster or
//! machine. The orchestrator provisions, runs `setup` and destroys through it; the checker runs its
//! probes through [`EnvironmentDriver::exec_for_checker`]; the terminal gateway attaches through
//! [`EnvironmentDriver::attach_terminal`]. Drivers: `vcluster` (kind `k8s`, W1), the `linux` driver
//! (W2 chooses it from the docs, decisions.md), and [`crate::fake::FakeDriver`] (tests, CI and
//! frontend development).
//!
//! Isolation is the driver's duty and is never relaxed to make something run: per session its own
//! virtual cluster or machine, learner workloads under gVisor (`k8s`), default-deny egress except
//! DNS and the internal registry mirror, quotas from [`ProvisionRequest::resources`], no
//! service-account token for learner workloads, the platform's own pods under Pod Security
//! `restricted`. The checker's and the platform's credentials never enter the learner's
//! environment.

use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use uuid::Uuid;

pub use crate::codes::LabErrorCode;
use crate::session::ProvisioningStepKey;
use crate::template::{EnvironmentKind, EnvironmentOptions, Resources};

/// What to create. A warm environment is created without a session and claimed later; its
/// `environment_id` stays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisionRequest {
    /// The environment's id; drivers use it in resource names (`lab-<id>`) and labels.
    pub environment_id: Uuid,
    /// Kind (a driver serves one kind).
    pub kind: EnvironmentKind,
    /// Template id and version, for labels and logs.
    pub template_id: String,
    /// Template version.
    pub template_version: u32,
    /// Limits.
    pub resources: Resources,
    /// Version or image.
    pub options: EnvironmentOptions,
    /// `linux`: the machine's ports its template's outside checks connect to
    /// ([`crate::template::LabTemplate::outside_ports`]); the driver opens them to the checker's
    /// path ([`EnvironmentDriver::connect_outside`]) and to nothing else. Empty for `k8s`.
    pub outside_ports: Vec<u16>,
}

/// A driver's reference to a live environment, stored in `labs.sessions.environment`. Opaque to
/// everything but its driver; never sent to browsers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentHandle {
    /// Driver name ([`EnvironmentDriver::name`]).
    pub driver: String,
    /// The environment's id.
    pub environment_id: Uuid,
    /// The pool (host or lab cluster) it runs on.
    pub pool: String,
    /// Driver-specific data (namespace, VM name…).
    #[serde(default)]
    pub data: serde_json::Value,
}

/// What a driver reports about an environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvironmentStatus {
    /// Being created; the step in progress (`setup` is the orchestrator's, not the driver's).
    Provisioning(ProvisioningStepKey),
    /// Ready for setup, checks and the terminal.
    Ready,
    /// Creation failed; `code` goes to the session's `errorCode` (`LAB-…`).
    Failed {
        /// Support code.
        code: LabErrorCode,
    },
    /// No such environment (destroyed, or never created).
    Gone,
}

/// Whose rights a checker command uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecPrincipal {
    /// The checker's own credentials: administrator of the session's virtual cluster (`k8s`), root
    /// on the machine (`linux`).
    Checker,
    /// The learner's rights, assumed by the checker (Kubernetes impersonation; `runuser` to the
    /// learner's Unix user), so that a probe meets what the learner's actions meet. The learner's
    /// own credentials are never used.
    Learner,
    /// A throw-away unprivileged user with the request's limits, for learner scripts
    /// (`script_test`) and the checker's own scripts (`probe_script`): on a `linux` machine a
    /// transient user; in a `k8s` session a throw-away pod of the track image, as the learner's
    /// Unix user without Kubernetes credentials (D-187). `timeout` is the command's own; the
    /// driver may take [`SANDBOX_START`] more to start it.
    Sandbox,
}

/// Time a driver may add to a [`ExecPrincipal::Sandbox`] command's `timeout` to start it (a pod in
/// a `k8s` session's virtual cluster: 1–3 s on the lab host, D-187).
pub const SANDBOX_START: Duration = Duration::from_secs(15);

/// Where a checker command runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecTarget {
    /// The checker's vantage point: its pod in the session's host namespace, holding the virtual
    /// cluster's admin kubeconfig (`k8s`); the machine itself (`linux`).
    Checker,
    /// `k8s`: a probe pod the driver starts in `namespace` of the virtual cluster with `labels`
    /// (and removes afterwards), for traffic and DNS seen "from team-a/test".
    Probe {
        /// Namespace in the virtual cluster.
        namespace: String,
        /// Labels of the probe pod (copied from the pod named in `from`).
        labels: BTreeMap<String, String>,
    },
}

/// A command for the checker or the setup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecRequest {
    /// Where.
    pub target: ExecTarget,
    /// As whom.
    pub principal: ExecPrincipal,
    /// Program and arguments.
    pub argv: Vec<String>,
    /// Standard input.
    pub stdin: Option<Vec<u8>>,
    /// Wall-clock limit; the command is killed after it.
    pub timeout: Duration,
    /// Memory limit (`Sandbox`).
    pub memory_limit_mib: Option<u32>,
}

/// What a command returned. Output is cut at 1 MiB per stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOutput {
    /// Exit code (-1 when killed).
    pub exit_code: i32,
    /// Standard output.
    pub stdout: Vec<u8>,
    /// Standard error.
    pub stderr: Vec<u8>,
    /// Killed at the timeout.
    pub timed_out: bool,
}

/// A byte stream to a port of a machine ([`EnvironmentDriver::connect_outside`]).
pub trait Connection: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Connection for T {}

/// A terminal size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalSize {
    /// Columns.
    pub cols: u16,
    /// Rows.
    pub rows: u16,
}

/// A terminal attached to the learner's shell (`k8s`: `pods/exec` into the learner's shell pod;
/// `linux`: the driver's console). Dropping it detaches; the shell keeps running.
pub struct Terminal {
    /// Keystrokes to the shell.
    pub input: Box<dyn AsyncWrite + Send + Unpin>,
    /// The shell's output.
    pub output: Box<dyn AsyncRead + Send + Unpin>,
    /// Size changes.
    pub resize: mpsc::Sender<TerminalSize>,
}

impl std::fmt::Debug for Terminal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Terminal").finish_non_exhaustive()
    }
}

/// Capacity of one pool, for the queue and the admin overview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolStatus {
    /// Pool name (`lab-pool-01`).
    pub name: String,
    /// Kind it serves.
    pub kind: EnvironmentKind,
    /// Reachable and able to create environments.
    pub healthy: bool,
    /// Environments on it now (sessions and warm ones).
    pub environments: u32,
    /// Most environments it may hold (configuration, see docs/labs-notes.md on measuring it).
    pub capacity: u32,
    /// Kubernetes version of the host cluster, or the image family.
    pub version: Option<String>,
}

/// Why a driver call failed.
#[derive(Debug, thiserror::Error)]
pub enum DriverError {
    /// Every pool is full; the session stays queued.
    #[error("no capacity left")]
    NoCapacity,
    /// The environment does not exist (any more).
    #[error("the environment is gone")]
    Gone,
    /// The operation did not finish in time.
    #[error("timed out: {0}")]
    Timeout(String),
    /// A failure with a support code for the learner (`LAB-…`) and a message for the logs.
    #[error("{code}: {message}")]
    Failed {
        /// Support code.
        code: LabErrorCode,
        /// For logs, never for browsers.
        message: String,
    },
    /// Anything else (logged, shown as a generic code).
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

/// An environment driver. Every method is safe to retry: calls are idempotent per environment.
#[async_trait]
pub trait EnvironmentDriver: Send + Sync + 'static {
    /// The name stored in handles (`vcluster`, `fake`, …).
    fn name(&self) -> &'static str;

    /// The kind it serves.
    fn kind(&self) -> EnvironmentKind;

    /// Starts creating an environment and returns its handle without waiting; [`Self::status`]
    /// reports progress. A second call with the same `environment_id` returns the same handle.
    async fn provision(&self, request: &ProvisionRequest)
    -> Result<EnvironmentHandle, DriverError>;

    /// Where the environment is.
    async fn status(&self, env: &EnvironmentHandle) -> Result<EnvironmentStatus, DriverError>;

    /// Runs a command for the checker or the setup, never reachable from the learner's shell.
    async fn exec_for_checker(
        &self,
        env: &EnvironmentHandle,
        request: &ExecRequest,
    ) -> Result<ExecOutput, DriverError>;

    /// Opens a TCP connection to `port` of a `linux` machine from outside it, as a client on the
    /// network reaches it (outside checks, D-168): nothing in the machine takes part but its network
    /// stack and the program that answers, so the learner's root cannot make it say what is not so.
    /// `Ok(None)`: the machine refused the connection or did not answer within `timeout`, which a
    /// client outside reads as a closed port. Only ports in [`ProvisionRequest::outside_ports`]
    /// are reachable. Drivers without machines refuse it.
    async fn connect_outside(
        &self,
        env: &EnvironmentHandle,
        port: u16,
        timeout: Duration,
    ) -> Result<Option<Box<dyn Connection>>, DriverError> {
        let _ = (env, port, timeout);
        Err(DriverError::Failed {
            code: LabErrorCode::LabExec,
            message: format!(
                "the {} driver opens no connections from outside a machine",
                self.name()
            ),
        })
    }

    /// Attaches a terminal to the learner's shell.
    async fn attach_terminal(
        &self,
        env: &EnvironmentHandle,
        size: TerminalSize,
    ) -> Result<Terminal, DriverError>;

    /// Removes everything of the environment. A gone environment is not an error.
    async fn destroy(&self, env: &EnvironmentHandle) -> Result<(), DriverError>;

    /// Every environment of this driver on its pools, with or without a session. The reaper
    /// compares it with the database, at startup and periodically, and destroys leftovers.
    async fn list(&self) -> Result<Vec<EnvironmentHandle>, DriverError>;

    /// The pools and their use.
    async fn pools(&self) -> Result<Vec<PoolStatus>, DriverError>;
}
