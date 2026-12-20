//! The KubeVirt driver for `linux` labs (W2's choice, D-127, D-147; built in D-166): per environment
//! a namespace `lab-<id>` holding one VirtualMachineInstance from a containerDisk with cloud-init
//! (see [`objects`]). Setup and checks reach the machine by SSH through the VMI's `portforward`
//! subresource ([`tunnel`], [`ssh`]), as the platform's own user with a key only lab-orchestrator
//! and lab-checker hold; the terminal is SSH too, as the learner, with a key only terminal-gateway
//! holds. KubeVirt has no exec subresource, and the serial console has neither a window size nor
//! room for a second viewer (a second connection closes the first), so the terminal does not use it.
//!
//! The machine's SSH host key is made per environment by the orchestrator, given to the machine in
//! its cloud-init Secret and pinned in the environment's handle: the checker and the gateway
//! accept no other key, and never read the Secret (their roles cannot).
//!
//! It needs a lab cluster with KubeVirt, which the development laptop cannot be (D-147): a
//! bare-metal host set up as kubesec-deploy `docs/lab-host.md` describes, reached through each
//! service's kubeconfig (`LAB_KUBECONFIG` there). Rights: kubesec-deploy `lab-cluster/rbac/*.yaml`.

pub mod objects;
pub mod ssh;
pub mod tunnel;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use k8s_openapi::api::core::v1::{Namespace, Secret};
use kube::api::{Api, ApiResource, DeleteParams, DynamicObject, GroupVersionKind, ListParams};
use russh::keys::ssh_key::LineEnding;
use russh::keys::{Algorithm, PrivateKey, PublicKey};
use serde_json::{Value, json};
use tokio::sync::OnceCell;
use uuid::Uuid;

use labs::driver::{
    Connection, DriverError, EnvironmentDriver, EnvironmentHandle, EnvironmentStatus, ExecOutput,
    ExecRequest, LabErrorCode, PoolStatus, ProvisionRequest, Terminal, TerminalSize,
};
use labs::template::EnvironmentKind;

use crate::Role;
use crate::apply::{apply, failed, is_not_found, other};
use crate::vcluster::objects::{
    ENVIRONMENT_LABEL, default_deny, namespace_name, self_binding, service_bindings,
};
use objects::{
    CHECKER_USER, CLOUD_INIT_SECRET, DRIVER, DRIVER_LABEL, HOST_KEY_ANNOTATION, LEARNER_USER,
    SSH_PORT, VMI,
};
use tunnel::TunnelError;

/// How long opening the tunnel and logging in may take, per attempt.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// Attempts to reach a machine (2 s apart): right after it turns ready, sshd may still be
/// starting, and virt-api answers 500 while it cannot dial the machine.
const CONNECT_ATTEMPTS: u32 = 3;
/// The KubeVirt custom resource, as KubeVirt's `kubevirt-cr.yaml` names it.
const KUBEVIRT_CR: &str = "kubevirt";
/// What virt-api's refusal says when it could not connect to the machine's port: KubeVirt v1.10.0
/// `pkg/virt-api/rest/dialers.go`, `k8serrors.NewInternalError(fmt.Errorf("dialing VM: %w", err))`,
/// an HTTP 500 before the upgrade.
const DIAL_FAILED: &str = "dialing VM";

/// What became of a connection to a port of the machine, from outside it.
enum Reached {
    /// It opened.
    Open(Box<dyn Connection>),
    /// The machine refused it (virt-api could not connect).
    Refused,
    /// Nothing answered in time.
    Silent,
}

/// Whether a refusal of the tunnel means the machine's port refused the connection.
fn port_refused(status: http::StatusCode, message: &str) -> bool {
    status == http::StatusCode::INTERNAL_SERVER_ERROR && message.contains(DIAL_FAILED)
}

/// Configuration, from the environment ([`KubevirtConfig::from_env`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KubevirtConfig {
    /// The service's own kubeconfig for the lab cluster (the vcluster driver's variable).
    pub kubeconfig: PathBuf,
    /// The pool's name.
    pub pool: String,
    /// Most machines at once.
    pub capacity: u32,
    /// Where the containerDisk images are (`quay.io/containerdisks`, or a mirror of it).
    pub image_prefix: String,
    /// KubeVirt's namespace, for the SSH NetworkPolicy and the pool's health.
    pub kubevirt_namespace: String,
    /// The private key of the platform's user (orchestrator: setup; checker: checks).
    pub checker_key: Option<PathBuf>,
    /// The learner's private key (gateway).
    pub learner_key: Option<PathBuf>,
    /// The learner's public key, given to each machine (orchestrator).
    pub learner_public_key: Option<PathBuf>,
}

/// The variable naming the platform user's private key.
pub const CHECKER_KEY: &str = "KUBESEC_LABS_LINUX_CHECKER_KEY";
/// The variable naming the learner's private key.
pub const LEARNER_KEY: &str = "KUBESEC_LABS_LINUX_LEARNER_KEY";
/// The variable naming the learner's public key.
pub const LEARNER_PUBLIC_KEY: &str = "KUBESEC_LABS_LINUX_LEARNER_PUBLIC_KEY";

impl KubevirtConfig {
    /// Reads the configuration through `var`. Each service needs only its own keys: the
    /// orchestrator the platform's private key and the learner's public key, the checker the
    /// platform's private key, the gateway the learner's private key.
    pub fn from_lookup(role: Role, var: &dyn Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let get = |name: &str| var(name).filter(|v| !v.is_empty());
        let kubeconfig_var = crate::vcluster::kubeconfig_variable(role);
        let kubeconfig = get(kubeconfig_var).ok_or_else(|| {
            anyhow::anyhow!("{kubeconfig_var} is required for the KubeVirt driver")
        })?;
        let path = |name: &str, needed: bool| -> anyhow::Result<Option<PathBuf>> {
            match get(name) {
                Some(value) => Ok(Some(PathBuf::from(value))),
                None if needed => anyhow::bail!("{name} is required for the KubeVirt driver"),
                None => Ok(None),
            }
        };
        let capacity = match get("KUBESEC_LABS_LINUX_CAPACITY") {
            Some(v) => v
                .parse()
                .map_err(|_| anyhow::anyhow!("KUBESEC_LABS_LINUX_CAPACITY: not a number: {v}"))?,
            None => 4,
        };
        Ok(Self {
            kubeconfig: PathBuf::from(kubeconfig),
            pool: get("KUBESEC_LABS_LINUX_POOL").unwrap_or_else(|| "lab-vm-pool-01".into()),
            capacity,
            image_prefix: get("KUBESEC_LABS_LINUX_IMAGE_PREFIX")
                .unwrap_or_else(|| "quay.io/containerdisks".into()),
            kubevirt_namespace: get("KUBESEC_LABS_KUBEVIRT_NAMESPACE")
                .unwrap_or_else(|| "kubevirt".into()),
            checker_key: path(CHECKER_KEY, role != Role::Gateway)?,
            learner_key: path(LEARNER_KEY, role == Role::Gateway)?,
            learner_public_key: path(LEARNER_PUBLIC_KEY, role == Role::Orchestrator)?,
        })
    }

    /// Reads the configuration from the process environment.
    pub fn from_env(role: Role) -> anyhow::Result<Self> {
        Self::from_lookup(role, &|name| std::env::var(name).ok())
    }
}

/// The keys a service holds, read once at start.
#[derive(Clone, Default)]
pub struct Keys {
    /// The platform user's private key.
    pub checker: Option<Arc<PrivateKey>>,
    /// The learner's private key.
    pub learner: Option<Arc<PrivateKey>>,
    /// The learner's public key.
    pub learner_public: Option<PublicKey>,
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keys")
            .field("checker", &self.checker.is_some())
            .field("learner", &self.learner.is_some())
            .field("learner_public", &self.learner_public.is_some())
            .finish()
    }
}

/// An unencrypted ed25519 private key in OpenSSH format (`ssh-keygen -t ed25519 -N ''`).
pub fn parse_private(text: &str) -> anyhow::Result<PrivateKey> {
    let key = PrivateKey::from_openssh(text)?;
    if key.is_encrypted() {
        anyhow::bail!("the key is encrypted; the driver reads unencrypted keys only");
    }
    if key.algorithm() != Algorithm::Ed25519 {
        anyhow::bail!("an ed25519 key is required, not {}", key.algorithm());
    }
    Ok(key)
}

fn read(path: &Path) -> anyhow::Result<String> {
    std::fs::read_to_string(path).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))
}

impl Keys {
    /// Reads the keys the configuration names.
    pub fn load(config: &KubevirtConfig) -> anyhow::Result<Self> {
        let private = |path: &Option<PathBuf>| -> anyhow::Result<Option<Arc<PrivateKey>>> {
            path.as_deref()
                .map(|p| {
                    parse_private(&read(p)?)
                        .map(Arc::new)
                        .map_err(|e| anyhow::anyhow!("{}: {e}", p.display()))
                })
                .transpose()
        };
        let learner_public = config
            .learner_public_key
            .as_deref()
            .map(|p| {
                PublicKey::from_openssh(read(p)?.trim())
                    .map_err(|e| anyhow::anyhow!("{}: {e}", p.display()))
            })
            .transpose()?;
        Ok(Self {
            checker: private(&config.checker_key)?,
            learner: private(&config.learner_key)?,
            learner_public,
        })
    }
}

/// A new machine's host key: (private key, public key), OpenSSH formats.
pub fn host_key() -> anyhow::Result<(String, String)> {
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)?;
    let private = key.to_openssh(LineEnding::LF)?.to_string();
    let public = key.public_key().to_openssh()?;
    Ok((private, public))
}

/// The host key a handle pins.
pub fn pinned_key(env: &EnvironmentHandle) -> Result<PublicKey, DriverError> {
    env.data["hostKey"]
        .as_str()
        .and_then(|key| PublicKey::from_openssh(key).ok())
        .ok_or_else(|| failed(LabErrorCode::LabHandle, "the handle pins no SSH host key"))
}

fn vmi_resource() -> ApiResource {
    let gvk = GroupVersionKind::gvk("kubevirt.io", "v1", "VirtualMachineInstance");
    ApiResource::from_gvk_with_plural(&gvk, "virtualmachineinstances")
}

fn kubevirt_resource() -> ApiResource {
    let gvk = GroupVersionKind::gvk("kubevirt.io", "v1", "KubeVirt");
    ApiResource::from_gvk_with_plural(&gvk, "kubevirts")
}

/// Whether an object's `status.conditions` has `kind` with status `True`.
fn condition(object: &DynamicObject, kind: &str) -> bool {
    object.data["status"]["conditions"]
        .as_array()
        .is_some_and(|conditions| {
            conditions
                .iter()
                .any(|c| c["type"] == kind && c["status"] == "True")
        })
}

/// The KubeVirt driver.
pub struct KubevirtDriver {
    config: KubevirtConfig,
    keys: Keys,
    client: OnceCell<kube::Client>,
    username: OnceCell<String>,
}

impl std::fmt::Debug for KubevirtDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KubevirtDriver")
            .field("config", &self.config)
            .field("keys", &self.keys)
            .finish_non_exhaustive()
    }
}

impl KubevirtDriver {
    /// A driver with the configuration and the keys it names (read now, so a service with a
    /// missing or wrong key does not start).
    pub fn load(config: KubevirtConfig) -> anyhow::Result<Self> {
        let keys = Keys::load(&config)?;
        Ok(Self::new(config, keys))
    }

    /// A driver with the given keys; the client is created on first use.
    pub fn new(config: KubevirtConfig, keys: Keys) -> Self {
        Self {
            config,
            keys,
            client: OnceCell::new(),
            username: OnceCell::new(),
        }
    }

    /// A driver that uses `client` (tests: a stand-in API server).
    #[cfg(test)]
    fn with_client(config: KubevirtConfig, keys: Keys, client: kube::Client) -> Self {
        Self {
            config,
            keys,
            client: OnceCell::new_with(Some(client)),
            username: OnceCell::new(),
        }
    }

    async fn client(&self) -> Result<kube::Client, DriverError> {
        self.client
            .get_or_try_init(|| crate::client(&self.config.kubeconfig))
            .await
            .cloned()
            .map_err(DriverError::Other)
    }

    async fn username(&self) -> Result<String, DriverError> {
        let client = self.client().await?;
        self.username
            .get_or_try_init(|| crate::apply::username(client))
            .await
            .cloned()
    }

    fn handle(&self, id: Uuid, host_key: Option<&str>) -> EnvironmentHandle {
        let mut data = json!({"namespace": namespace_name(id), "vmi": VMI});
        if let Some(key) = host_key {
            data["hostKey"] = Value::from(key);
        }
        EnvironmentHandle {
            driver: self.name().into(),
            environment_id: id,
            pool: self.config.pool.clone(),
            data,
        }
    }

    async fn environments(&self) -> Result<Vec<Namespace>, DriverError> {
        let namespaces: Api<Namespace> = Api::all(self.client().await?);
        let selector = format!("{ENVIRONMENT_LABEL},{DRIVER_LABEL}={DRIVER}");
        let list = namespaces
            .list(&ListParams::default().labels(&selector))
            .await
            .map_err(other)?;
        Ok(list.items)
    }

    /// The machine's public host key: the one a previous attempt gave it, or a new one with the
    /// Secret that gives it to the machine.
    async fn host_key(&self, namespace: &str) -> Result<String, DriverError> {
        let client = self.client().await?;
        let secrets: Api<Secret> = Api::namespaced(client.clone(), namespace);
        let existing = secrets.get_opt(CLOUD_INIT_SECRET).await.map_err(other)?;
        if let Some(key) = existing
            .and_then(|s| s.metadata.annotations)
            .and_then(|mut a| a.remove(HOST_KEY_ANNOTATION))
        {
            return Ok(key);
        }
        let missing = |what: &str| other(anyhow::anyhow!("lab-orchestrator needs {what}"));
        let checker = self
            .keys
            .checker
            .as_ref()
            .ok_or_else(|| missing(CHECKER_KEY))?
            .public_key()
            .to_openssh()
            .map_err(other)?;
        let learner = self
            .keys
            .learner_public
            .as_ref()
            .ok_or_else(|| missing(LEARNER_PUBLIC_KEY))?
            .to_openssh()
            .map_err(other)?;
        let (private, public) = host_key().map_err(other)?;
        let user_data = objects::user_data(&objects::MachineKeys {
            host_private: &private,
            host_public: &public,
            checker: &checker,
            learner: &learner,
        });
        apply(
            &client,
            &objects::cloud_init_secret(namespace, &user_data, &public),
        )
        .await?;
        Ok(public)
    }

    /// A connection to `port` of the machine from outside it: virt-api connects from its pod to
    /// the launcher pod's address, and the masquerade binding passes it to the machine (D-168).
    async fn reach(
        &self,
        client: &kube::Client,
        namespace: &str,
        port: u16,
        timeout: Duration,
    ) -> Result<Reached, DriverError> {
        let open = tunnel::portforward(client, namespace, VMI, port);
        match tokio::time::timeout(timeout, open).await {
            Err(_) => Ok(Reached::Silent),
            Ok(Ok(stream)) => Ok(Reached::Open(Box::new(stream))),
            Ok(Err(TunnelError::Refused { status, .. })) if status.as_u16() == 404 => {
                Err(DriverError::Gone)
            }
            Ok(Err(TunnelError::Refused { status, message })) if port_refused(status, &message) => {
                Ok(Reached::Refused)
            }
            Ok(Err(e)) => Err(failed(
                LabErrorCode::LabExec,
                format!("port {port} from outside the machine: {e}"),
            )),
        }
    }

    /// An SSH session on the machine as `user`, through the port-forward tunnel.
    async fn session(
        &self,
        env: &EnvironmentHandle,
        user: &str,
        key: Option<&Arc<PrivateKey>>,
        code: LabErrorCode,
    ) -> Result<ssh::Session, DriverError> {
        let key = key.ok_or_else(|| {
            other(anyhow::anyhow!(
                "this service holds no key for the machine's user {user}"
            ))
        })?;
        let host_key = pinned_key(env)?;
        let namespace = namespace_name(env.environment_id);
        let client = self.client().await?;
        let mut attempt = 1;
        loop {
            let connect = async {
                let stream = tunnel::portforward(&client, &namespace, VMI, SSH_PORT).await?;
                ssh::connect(stream, &host_key, user, key)
                    .await
                    .map_err(TunnelError::Other)
            };
            let error = match tokio::time::timeout(CONNECT_TIMEOUT, connect).await {
                Ok(Ok(session)) => return Ok(session),
                Ok(Err(TunnelError::Refused { status, .. })) if status.as_u16() == 404 => {
                    return Err(DriverError::Gone);
                }
                Ok(Err(e @ TunnelError::Refused { status, .. }))
                    if !matches!(status.as_u16(), 500 | 502 | 503) =>
                {
                    return Err(failed(code, format!("the machine's tunnel: {e}")));
                }
                Ok(Err(e)) => e.to_string(),
                Err(_) => "no SSH session in time".to_owned(),
            };
            if attempt >= CONNECT_ATTEMPTS {
                return Err(failed(code, error));
            }
            attempt += 1;
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
}

#[async_trait]
impl EnvironmentDriver for KubevirtDriver {
    fn name(&self) -> &'static str {
        "kubevirt"
    }

    fn kind(&self) -> EnvironmentKind {
        EnvironmentKind::Linux
    }

    async fn provision(
        &self,
        request: &ProvisionRequest,
    ) -> Result<EnvironmentHandle, DriverError> {
        let id = request.environment_id;
        let name = namespace_name(id);
        let image = objects::image(&self.config.image_prefix, request.options.image.as_deref())
            .ok_or_else(|| {
                failed(
                    LabErrorCode::LabTemplate,
                    format!(
                        "the KubeVirt driver has no image {}",
                        request.options.image.as_deref().unwrap_or_default()
                    ),
                )
            })?;
        let machine = objects::machine(&name, id, &image, &request.resources).ok_or_else(|| {
            failed(
                LabErrorCode::LabProvision,
                format!(
                    "resources {} / {} are not quantities",
                    request.resources.cpu, request.resources.memory
                ),
            )
        })?;
        let existing = self.environments().await?;
        let exists = existing
            .iter()
            .any(|n| n.metadata.name.as_deref() == Some(&name));
        if !exists && existing.len() >= self.config.capacity as usize {
            return Err(DriverError::NoCapacity);
        }
        let client = self.client().await?;
        apply(
            &client,
            &objects::namespace(id, &request.template_id, request.template_version),
        )
        .await?;
        apply(&client, &self_binding(&name, &self.username().await?)).await?;
        for object in service_bindings(&name).into_iter().chain([
            default_deny(&name),
            objects::ingress_policy(
                &name,
                &self.config.kubevirt_namespace,
                &request.outside_ports,
            ),
        ]) {
            apply(&client, &object).await?;
        }
        let host_key = self.host_key(&name).await?;
        apply(&client, &machine).await?;
        Ok(self.handle(id, Some(&host_key)))
    }

    async fn status(&self, env: &EnvironmentHandle) -> Result<EnvironmentStatus, DriverError> {
        let client = self.client().await?;
        let name = namespace_name(env.environment_id);
        let namespaces: Api<Namespace> = Api::all(client.clone());
        match namespaces.get_opt(&name).await.map_err(other)? {
            Some(n) if n.metadata.deletion_timestamp.is_none() => {}
            _ => return Ok(EnvironmentStatus::Gone),
        }
        let machines: Api<DynamicObject> = Api::namespaced_with(client, &name, &vmi_resource());
        let Some(machine) = machines.get_opt(VMI).await.map_err(other)? else {
            return Ok(EnvironmentStatus::Gone);
        };
        let phase = machine.data["status"]["phase"].as_str();
        Ok(objects::status(phase, condition(&machine, "Ready")))
    }

    async fn exec_for_checker(
        &self,
        env: &EnvironmentHandle,
        request: &ExecRequest,
    ) -> Result<ExecOutput, DriverError> {
        // Refuse what cannot run before reaching the machine.
        ssh::command_line(request)?;
        let session = self
            .session(
                env,
                CHECKER_USER,
                self.keys.checker.as_ref(),
                LabErrorCode::LabExec,
            )
            .await?;
        let output = ssh::exec(&session, request).await;
        session.close().await;
        output
    }

    /// Through the port-forward subresource, which the checker may use and the learner cannot. A
    /// port that does not answer in time reads as closed only when SSH answers through the same
    /// path: otherwise a slow or broken path would pass a check that expects the port closed.
    async fn connect_outside(
        &self,
        env: &EnvironmentHandle,
        port: u16,
        timeout: Duration,
    ) -> Result<Option<Box<dyn Connection>>, DriverError> {
        let client = self.client().await?;
        let namespace = namespace_name(env.environment_id);
        match self.reach(&client, &namespace, port, timeout).await? {
            Reached::Open(stream) => Ok(Some(stream)),
            Reached::Refused => Ok(None),
            Reached::Silent => match self.reach(&client, &namespace, SSH_PORT, timeout).await? {
                Reached::Open(_) => Ok(None),
                Reached::Refused | Reached::Silent => Err(failed(
                    LabErrorCode::LabExec,
                    format!("port {port} did not answer from outside the machine, nor did SSH"),
                )),
            },
        }
    }

    async fn attach_terminal(
        &self,
        env: &EnvironmentHandle,
        size: TerminalSize,
    ) -> Result<Terminal, DriverError> {
        let session = self
            .session(
                env,
                LEARNER_USER,
                self.keys.learner.as_ref(),
                LabErrorCode::LabTerminal,
            )
            .await?;
        ssh::terminal(session, size).await
    }

    async fn destroy(&self, env: &EnvironmentHandle) -> Result<(), DriverError> {
        let namespaces: Api<Namespace> = Api::all(self.client().await?);
        let name = namespace_name(env.environment_id);
        match namespaces.delete(&name, &DeleteParams::background()).await {
            Ok(_) => Ok(()),
            Err(e) if is_not_found(&e) => Ok(()),
            Err(e) => Err(other(e)),
        }
    }

    /// The driver's environments, for the reaper (their handles pin no host key: the reaper only
    /// destroys).
    async fn list(&self) -> Result<Vec<EnvironmentHandle>, DriverError> {
        Ok(self
            .environments()
            .await?
            .iter()
            .filter_map(|n| {
                n.metadata
                    .labels
                    .as_ref()?
                    .get(ENVIRONMENT_LABEL)?
                    .parse()
                    .ok()
            })
            .map(|id| self.handle(id, None))
            .collect())
    }

    async fn pools(&self) -> Result<Vec<PoolStatus>, DriverError> {
        let mut pool = PoolStatus {
            name: self.config.pool.clone(),
            kind: EnvironmentKind::Linux,
            healthy: false,
            environments: 0,
            capacity: self.config.capacity,
            version: None,
        };
        let Ok(client) = self.client().await else {
            return Ok(vec![pool]);
        };
        let version = client.apiserver_version().await;
        let kubevirt: Api<DynamicObject> = Api::namespaced_with(
            client,
            &self.config.kubevirt_namespace,
            &kubevirt_resource(),
        );
        // `kubectl -n kubevirt wait kv kubevirt --for condition=Available`
        // (https://kubevirt.io/user-guide/cluster_admin/installation/, read 2026-12-20).
        let available = match kubevirt.get_opt(KUBEVIRT_CR).await {
            Ok(Some(cr)) => condition(&cr, "Available"),
            Ok(None) => false,
            Err(e) => {
                tracing::warn!(error = %e, "cannot read the KubeVirt resource");
                false
            }
        };
        if !available {
            tracing::warn!(
                "KubeVirt is not available on the lab cluster; the linux pool is unhealthy"
            );
        }
        let environments = self.environments().await;
        pool.version = version.as_ref().ok().map(|v| v.git_version.clone());
        pool.environments = environments
            .as_ref()
            .map_or(0, |e| u32::try_from(e.len()).unwrap_or(u32::MAX));
        pool.healthy = version.is_ok() && environments.is_ok() && available;
        Ok(vec![pool])
    }
}

#[cfg(test)]
mod tests;
