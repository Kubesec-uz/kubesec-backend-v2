//! The `vcluster` driver for `k8s` labs (step 13, W1, D-134, D-135): per environment a host
//! namespace `lab-<id>` holding a virtual cluster (vcluster, the chart rendered once in
//! `chart.json`), a toolbox pod for the checker and the setup, and the learner's shell pod inside
//! the virtual cluster, synced to the host under the gVisor RuntimeClass. See [`objects`] for what
//! is created and why, and docs/labs-notes.md for the documents it relies on.
//!
//! The driver never runs a learner pod without gVisor: vcluster sets the RuntimeClass on every
//! pod it syncs. Where gVisor cannot start a sandbox (a host without the cpuset cgroup controller),
//! the shell pod never starts; the environment fails with `LAB-RUNTIME` and the pool reports
//! unhealthy for [`RUNTIME_BACKOFF`], so sessions wait in the queue instead of failing one by one.
//!
//! Each service builds the driver with its own credentials (D-136). The orchestrator's may do
//! everything; the checker's and the gateway's (kubesec-deploy `lab-cluster/rbac/checker.yaml`,
//! `gateway.yaml`) only read pods and exec into them in session namespaces, which is all that
//! [`EnvironmentDriver::exec_for_checker`] and [`EnvironmentDriver::attach_terminal`] need; the
//! other methods are the orchestrator's.

pub mod objects;
mod remote;

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::api::authentication::v1::SelfSubjectReview;
use k8s_openapi::api::core::v1::{Namespace, Pod};
use k8s_openapi::api::node::v1::RuntimeClass;
use kube::api::{
    Api, ApiResource, DeleteParams, DynamicObject, GroupVersionKind, ListParams, Patch,
    PatchParams, PostParams,
};
use serde_json::{Value, json};
use tokio::sync::OnceCell;
use uuid::Uuid;

use labs::driver::{
    DriverError, EnvironmentDriver, EnvironmentHandle, EnvironmentStatus, ExecOutput,
    ExecPrincipal, ExecRequest, ExecTarget, LabErrorCode, PoolStatus, ProvisionRequest, Terminal,
    TerminalSize,
};
use labs::session::ProvisioningStepKey;
use labs::template::EnvironmentKind;

use crate::Role;
use objects::{ENVIRONMENT_LABEL, HOST_SHELL_POD, MANAGER, TOOLBOX};

/// How long a pool stays unhealthy after gVisor failed to start a sandbox.
pub const RUNTIME_BACKOFF: Duration = Duration::from_secs(600);
/// How long a shell pod may wait for its sandbox before the environment fails.
const SANDBOX_GRACE: Duration = Duration::from_secs(90);
/// The RuntimeClass learner pods run under (lab-cluster, W3).
const RUNTIME_CLASS: &str = "gvisor";
/// How long applying the learner's objects inside the virtual cluster may take.
const INNER_APPLY_TIMEOUT: Duration = Duration::from_secs(60);
/// The namespace annotation recording when the learner's objects were applied.
const INNER_APPLIED: &str = "kubesec.dev/shell-applied-at";
/// Re-apply the learner's objects when the shell pod has not appeared this long after.
const INNER_RETRY: Duration = Duration::from_secs(30);
/// Attempts per object while caches catch up with a new namespace (300 ms apart).
const APPLY_ATTEMPTS: u32 = 10;

/// Configuration, from the environment ([`VclusterConfig::from_env`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VclusterConfig {
    /// The service's own kubeconfig for the lab cluster.
    pub kubeconfig: PathBuf,
    /// The pool's name.
    pub pool: String,
    /// Most environments at once (docs/labs-notes.md, "Capacity: how to measure a host").
    pub capacity: u32,
    /// The learner's shell image (kubectl and a shell), through the registry mirror.
    pub shell_image: String,
    /// The toolbox image (kubectl, `sh`, `timeout`).
    pub toolbox_image: String,
    /// The image of probe pods.
    pub probe_image: String,
}

/// The kubeconfig variable of each service (D-136).
pub fn kubeconfig_variable(role: Role) -> &'static str {
    match role {
        Role::Orchestrator => "KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG",
        Role::Checker => "KUBESEC_LAB_CHECKER_KUBECONFIG",
        Role::Gateway => "KUBESEC_LAB_GATEWAY_KUBECONFIG",
    }
}

impl VclusterConfig {
    /// Reads the configuration through `var` (`std::env::var` in [`Self::from_env`]).
    pub fn from_lookup(role: Role, var: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let kubeconfig_var = kubeconfig_variable(role);
        let kubeconfig = var(kubeconfig_var)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| anyhow::anyhow!("{kubeconfig_var} is required for the real drivers"))?;
        // The gateway only attaches terminals and never names an image (the contract gives it
        // no registry setting).
        let registry = match var("KUBESEC_LABS_REGISTRY").filter(|v| !v.is_empty()) {
            Some(registry) => registry,
            None if role == Role::Gateway => "registry.invalid".to_owned(),
            None => anyhow::bail!("KUBESEC_LABS_REGISTRY is required for the real drivers"),
        };
        let shell_image = var("KUBESEC_LABS_SHELL_IMAGE")
            .unwrap_or_else(|| format!("{registry}/alpine/k8s:1.36.8"));
        let capacity = match var("KUBESEC_LABS_K8S_CAPACITY") {
            Some(v) => v
                .parse()
                .map_err(|_| anyhow::anyhow!("KUBESEC_LABS_K8S_CAPACITY: not a number: {v}"))?,
            None => 4,
        };
        Ok(Self {
            kubeconfig: PathBuf::from(kubeconfig),
            pool: var("KUBESEC_LABS_K8S_POOL").unwrap_or_else(|| "lab-pool-01".into()),
            capacity,
            toolbox_image: var("KUBESEC_LABS_TOOLBOX_IMAGE").unwrap_or_else(|| shell_image.clone()),
            shell_image,
            probe_image: var("KUBESEC_LABS_PROBE_IMAGE")
                .unwrap_or_else(|| format!("{registry}/library/busybox:1.37")),
        })
    }

    /// Reads the configuration from the process environment.
    pub fn from_env(role: Role) -> anyhow::Result<Self> {
        Self::from_lookup(role, |name| std::env::var(name).ok())
    }
}

/// The vcluster driver.
pub struct VclusterDriver {
    config: VclusterConfig,
    client: OnceCell<kube::Client>,
    username: OnceCell<String>,
    runtime_broken: Mutex<Option<Instant>>,
}

impl std::fmt::Debug for VclusterDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VclusterDriver")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

fn other(error: impl Into<anyhow::Error>) -> DriverError {
    DriverError::Other(error.into())
}

fn failed(code: LabErrorCode, message: impl std::fmt::Display) -> DriverError {
    DriverError::Failed {
        code,
        message: message.to_string(),
    }
}

fn is_not_found(error: &kube::Error) -> bool {
    matches!(error, kube::Error::Api(status) if status.code == 404)
}

/// The API resource of an object to apply, from its `apiVersion` and `kind`.
fn resource_of(object: &Value) -> Result<(ApiResource, bool), DriverError> {
    let api_version = object["apiVersion"].as_str().unwrap_or_default();
    let kind = object["kind"].as_str().unwrap_or_default();
    let (group, version) = api_version.split_once('/').unwrap_or(("", api_version));
    let (plural, namespaced) = match kind {
        "Namespace" => ("namespaces", false),
        "NetworkPolicy" => ("networkpolicies", true),
        "ServiceAccount" => ("serviceaccounts", true),
        "Secret" => ("secrets", true),
        "ConfigMap" => ("configmaps", true),
        "Role" => ("roles", true),
        "RoleBinding" => ("rolebindings", true),
        "Service" => ("services", true),
        "Deployment" => ("deployments", true),
        "StatefulSet" => ("statefulsets", true),
        "ResourceQuota" => ("resourcequotas", true),
        "LimitRange" => ("limitranges", true),
        "Pod" => ("pods", true),
        other => {
            return Err(failed(
                LabErrorCode::LabProvision,
                format!("cannot apply a {other}"),
            ));
        }
    };
    let gvk = GroupVersionKind::gvk(group, version, kind);
    Ok((ApiResource::from_gvk_with_plural(&gvk, plural), namespaced))
}

fn condition(pod: &Pod, kind: &str) -> Option<bool> {
    let conditions = pod.status.as_ref()?.conditions.as_ref()?;
    conditions
        .iter()
        .find(|c| c.type_ == kind)
        .map(|c| c.status == "True")
}

fn age(pod: &Pod) -> Duration {
    let created = pod.metadata.creation_timestamp.as_ref().map(|t| t.0);
    created.map_or(Duration::ZERO, |at| {
        let now = k8s_openapi::jiff::Timestamp::now();
        let seconds = now.duration_since(at).as_secs().max(0);
        Duration::from_secs(u64::try_from(seconds).unwrap_or(0))
    })
}

impl VclusterDriver {
    /// A driver with the given configuration; the client is created on first use.
    pub fn new(config: VclusterConfig) -> Self {
        Self {
            config,
            client: OnceCell::new(),
            username: OnceCell::new(),
            runtime_broken: Mutex::new(None),
        }
    }

    async fn client(&self) -> Result<kube::Client, DriverError> {
        self.client
            .get_or_try_init(|| crate::client(&self.config.kubeconfig))
            .await
            .cloned()
            .map_err(DriverError::Other)
    }

    /// The user this driver authenticates as (a SelfSubjectReview, which every authenticated user
    /// may create through the default `system:basic-user` role).
    async fn username(&self) -> Result<String, DriverError> {
        let client = self.client().await?;
        self.username
            .get_or_try_init(|| async move {
                let reviews: Api<SelfSubjectReview> = Api::all(client);
                let review = reviews
                    .create(&PostParams::default(), &SelfSubjectReview::default())
                    .await
                    .map_err(other)?;
                review
                    .status
                    .and_then(|s| s.user_info)
                    .and_then(|u| u.username)
                    .ok_or_else(|| {
                        failed(
                            LabErrorCode::LabProvision,
                            "SelfSubjectReview without a username",
                        )
                    })
            })
            .await
            .cloned()
    }

    async fn apply(&self, object: &Value) -> Result<(), DriverError> {
        let client = self.client().await?;
        let (resource, namespaced) = resource_of(object)?;
        let name = object["metadata"]["name"].as_str().unwrap_or_default();
        let api: Api<DynamicObject> = if namespaced {
            let namespace = object["metadata"]["namespace"].as_str().unwrap_or_default();
            Api::namespaced_with(client, namespace, &resource)
        } else {
            Api::all_with(client, &resource)
        };
        let params = PatchParams::apply(MANAGER).force();
        let mut attempt = 1;
        loop {
            match api.patch(name, &params, &Patch::Apply(object)).await {
                Ok(_) => return Ok(()),
                // Right after the namespace and the orchestrator's RoleBinding are created, the
                // API server's RBAC and admission caches may not know them yet (403, 404, 422).
                Err(kube::Error::Api(status))
                    if attempt < APPLY_ATTEMPTS && matches!(status.code, 403 | 404 | 422) =>
                {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                Err(e) => {
                    let message = format!("{} {name}: {e}", resource.kind);
                    return Err(failed(LabErrorCode::LabProvision, message));
                }
            }
        }
    }

    fn handle(&self, id: Uuid) -> EnvironmentHandle {
        EnvironmentHandle {
            driver: self.name().into(),
            environment_id: id,
            pool: self.config.pool.clone(),
            data: json!({ "namespace": objects::namespace_name(id) }),
        }
    }

    fn runtime_broken(&self) -> bool {
        let broken = self
            .runtime_broken
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        broken.is_some_and(|at| at.elapsed() < RUNTIME_BACKOFF)
    }

    fn set_runtime_broken(&self, broken: bool) {
        let mut state = self
            .runtime_broken
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *state = broken.then(Instant::now);
    }

    async fn environments(&self) -> Result<Vec<Namespace>, DriverError> {
        let namespaces: Api<Namespace> = Api::all(self.client().await?);
        let list = namespaces
            .list(&ListParams::default().labels(ENVIRONMENT_LABEL))
            .await
            .map_err(other)?;
        Ok(list.items)
    }

    /// Applies the learner's objects inside the virtual cluster through the toolbox, at most once
    /// per [`INNER_RETRY`].
    async fn apply_inner(&self, namespace: &Namespace) -> Result<(), DriverError> {
        let name = namespace.metadata.name.clone().unwrap_or_default();
        let applied = namespace
            .metadata
            .annotations
            .as_ref()
            .and_then(|a| a.get(INNER_APPLIED))
            .and_then(|at| at.parse::<i64>().ok());
        let now = k8s_openapi::jiff::Timestamp::now().as_second();
        let retry = i64::try_from(INNER_RETRY.as_secs()).unwrap_or(30);
        if applied.is_some_and(|at| now - at < retry) {
            return Ok(());
        }
        let request = ExecRequest {
            target: ExecTarget::Checker,
            principal: ExecPrincipal::Checker,
            argv: ["kubectl", "apply", "-f", "-"].map(String::from).to_vec(),
            stdin: Some(objects::inner_manifest(&self.config.shell_image).into_bytes()),
            timeout: INNER_APPLY_TIMEOUT,
            memory_limit_mib: None,
        };
        let output = remote::run(&self.client().await?, &name, TOOLBOX, &request).await?;
        if output.exit_code != 0 {
            tracing::warn!(
                namespace = %name,
                stderr = %String::from_utf8_lossy(&output.stderr),
                "applying the learner's objects failed; retrying"
            );
            return Ok(());
        }
        let namespaces: Api<Namespace> = Api::all(self.client().await?);
        let patch = json!({"metadata": {"annotations": {INNER_APPLIED: now.to_string()}}});
        namespaces
            .patch(&name, &PatchParams::default(), &Patch::Merge(&patch))
            .await
            .map_err(other)?;
        Ok(())
    }
}

#[async_trait]
impl EnvironmentDriver for VclusterDriver {
    fn name(&self) -> &'static str {
        "vcluster"
    }

    fn kind(&self) -> EnvironmentKind {
        EnvironmentKind::K8s
    }

    async fn provision(
        &self,
        request: &ProvisionRequest,
    ) -> Result<EnvironmentHandle, DriverError> {
        let id = request.environment_id;
        let name = objects::namespace_name(id);
        let existing = self.environments().await?;
        let exists = existing
            .iter()
            .any(|n| n.metadata.name.as_deref() == Some(&name));
        if !exists && existing.len() >= self.config.capacity as usize {
            return Err(DriverError::NoCapacity);
        }
        let quota = objects::quota(&name, &request.resources).ok_or_else(|| {
            failed(
                LabErrorCode::LabProvision,
                format!(
                    "resources {} / {} are not quantities",
                    request.resources.cpu, request.resources.memory
                ),
            )
        })?;
        let chart = objects::chart(&name).map_err(|e| failed(LabErrorCode::LabProvision, e))?;
        self.apply(&objects::namespace(
            id,
            &request.template_id,
            request.template_version,
        ))
        .await?;
        self.apply(&objects::self_binding(&name, &self.username().await?))
            .await?;
        for object in objects::service_bindings(&name)
            .into_iter()
            .chain([
                quota,
                objects::limit_range(&name),
                objects::default_deny(&name),
                objects::toolbox_policy(&name),
            ])
            .chain(chart)
            .chain([objects::toolbox(&name, &self.config.toolbox_image)])
        {
            self.apply(&object).await?;
        }
        Ok(self.handle(id))
    }

    async fn status(&self, env: &EnvironmentHandle) -> Result<EnvironmentStatus, DriverError> {
        let client = self.client().await?;
        let name = objects::namespace_name(env.environment_id);
        let namespaces: Api<Namespace> = Api::all(client.clone());
        let namespace = match namespaces.get_opt(&name).await.map_err(other)? {
            Some(n) if n.metadata.deletion_timestamp.is_none() => n,
            _ => return Ok(EnvironmentStatus::Gone),
        };
        let deployments: Api<Deployment> = Api::namespaced(client.clone(), &name);
        let available = deployments
            .get_opt(objects::RELEASE)
            .await
            .map_err(other)?
            .and_then(|d| d.status)
            .and_then(|s| s.available_replicas)
            .unwrap_or(0);
        if available < 1 {
            return Ok(EnvironmentStatus::Provisioning(
                ProvisioningStepKey::Environment,
            ));
        }
        let pods: Api<Pod> = Api::namespaced(client, &name);
        let toolbox = pods.get_opt(TOOLBOX).await.map_err(other)?;
        if toolbox.as_ref().and_then(|p| condition(p, "Ready")) != Some(true) {
            return Ok(EnvironmentStatus::Provisioning(
                ProvisioningStepKey::Network,
            ));
        }
        let Some(shell) = pods.get_opt(HOST_SHELL_POD).await.map_err(other)? else {
            self.apply_inner(&namespace).await?;
            return Ok(EnvironmentStatus::Provisioning(
                ProvisioningStepKey::Network,
            ));
        };
        if condition(&shell, "Ready") == Some(true) {
            self.set_runtime_broken(false);
            return Ok(EnvironmentStatus::Ready);
        }
        let runtime = shell
            .spec
            .as_ref()
            .and_then(|s| s.runtime_class_name.as_deref());
        if runtime != Some(RUNTIME_CLASS) {
            // Never reached with values.yaml; a shell outside gVisor is never offered.
            return Ok(EnvironmentStatus::Failed {
                code: LabErrorCode::LabRuntime,
            });
        }
        if condition(&shell, "PodReadyToStartContainers") == Some(false)
            && age(&shell) > SANDBOX_GRACE
        {
            tracing::warn!(
                namespace = %name,
                "gVisor could not start the shell pod's sandbox (FailedCreatePodSandBox; on a \
                 rootless host runsc needs the cpuset cgroup controller); the pool is unhealthy \
                 for {} s",
                RUNTIME_BACKOFF.as_secs()
            );
            self.set_runtime_broken(true);
            return Ok(EnvironmentStatus::Failed {
                code: LabErrorCode::LabRuntime,
            });
        }
        Ok(EnvironmentStatus::Provisioning(
            ProvisioningStepKey::Network,
        ))
    }

    async fn exec_for_checker(
        &self,
        env: &EnvironmentHandle,
        request: &ExecRequest,
    ) -> Result<ExecOutput, DriverError> {
        let argv = remote::checker_argv(request, &self.config.probe_image)?;
        let request = ExecRequest {
            argv,
            ..request.clone()
        };
        let name = objects::namespace_name(env.environment_id);
        let client = self.client().await?;
        let pods: Api<Pod> = Api::namespaced(client.clone(), &name);
        if pods.get_opt(TOOLBOX).await.map_err(other)?.is_none() {
            return Err(DriverError::Gone);
        }
        remote::run(&client, &name, TOOLBOX, &request).await
    }

    async fn attach_terminal(
        &self,
        env: &EnvironmentHandle,
        size: TerminalSize,
    ) -> Result<Terminal, DriverError> {
        let name = objects::namespace_name(env.environment_id);
        let client = self.client().await?;
        let pods: Api<Pod> = Api::namespaced(client.clone(), &name);
        match pods.get_opt(HOST_SHELL_POD).await.map_err(other)? {
            Some(pod) if condition(&pod, "Ready") == Some(true) => {}
            Some(_) => {
                return Err(failed(
                    LabErrorCode::LabTerminal,
                    "the shell pod is not ready",
                ));
            }
            None => return Err(DriverError::Gone),
        }
        remote::attach(&client, &name, size).await
    }

    async fn destroy(&self, env: &EnvironmentHandle) -> Result<(), DriverError> {
        let namespaces: Api<Namespace> = Api::all(self.client().await?);
        let name = objects::namespace_name(env.environment_id);
        match namespaces.delete(&name, &DeleteParams::background()).await {
            Ok(_) => Ok(()),
            Err(e) if is_not_found(&e) => Ok(()),
            Err(e) => Err(other(e)),
        }
    }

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
            .map(|id| self.handle(id))
            .collect())
    }

    async fn pools(&self) -> Result<Vec<PoolStatus>, DriverError> {
        let mut pool = PoolStatus {
            name: self.config.pool.clone(),
            kind: EnvironmentKind::K8s,
            healthy: false,
            environments: 0,
            capacity: self.config.capacity,
            version: None,
        };
        let Ok(client) = self.client().await else {
            return Ok(vec![pool]);
        };
        let version = client.apiserver_version().await;
        let runtime = Api::<RuntimeClass>::all(client)
            .get_opt(RUNTIME_CLASS)
            .await;
        let environments = self.environments().await;
        pool.version = version.as_ref().ok().map(|v| v.git_version.clone());
        pool.environments = environments
            .as_ref()
            .map_or(0, |e| u32::try_from(e.len()).unwrap_or(u32::MAX));
        let has_runtime = matches!(runtime, Ok(Some(_)));
        if !has_runtime {
            tracing::warn!(
                "the lab cluster has no RuntimeClass {RUNTIME_CLASS}; the k8s pool is unhealthy"
            );
        }
        pool.healthy =
            version.is_ok() && environments.is_ok() && has_runtime && !self.runtime_broken();
        Ok(vec![pool])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        move |name| {
            pairs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
        }
    }

    #[test]
    fn configuration_needs_the_role_kubeconfig_and_the_registry() {
        let err = VclusterConfig::from_lookup(Role::Gateway, lookup(&[])).unwrap_err();
        assert!(err.to_string().contains("KUBESEC_LAB_GATEWAY_KUBECONFIG"));
        let gateway = lookup(&[("KUBESEC_LAB_GATEWAY_KUBECONFIG", "/k")]);
        assert!(VclusterConfig::from_lookup(Role::Gateway, gateway).is_ok());
        let err = VclusterConfig::from_lookup(
            Role::Orchestrator,
            lookup(&[("KUBESEC_LAB_ORCHESTRATOR_KUBECONFIG", "/k")]),
        )
        .unwrap_err();
        assert!(err.to_string().contains("KUBESEC_LABS_REGISTRY"));
        let config = VclusterConfig::from_lookup(
            Role::Checker,
            lookup(&[
                ("KUBESEC_LAB_CHECKER_KUBECONFIG", "/k"),
                ("KUBESEC_LABS_REGISTRY", "10.0.0.1:5000"),
                ("KUBESEC_LABS_K8S_CAPACITY", "7"),
            ]),
        )
        .unwrap();
        assert_eq!(config.capacity, 7);
        assert_eq!(config.pool, "lab-pool-01");
        assert_eq!(config.shell_image, "10.0.0.1:5000/alpine/k8s:1.36.8");
        assert_eq!(config.toolbox_image, config.shell_image);
        assert_eq!(config.probe_image, "10.0.0.1:5000/library/busybox:1.37");
    }

    #[test]
    fn every_object_kind_maps_to_its_resource() {
        for object in objects::chart("lab-x").unwrap() {
            let (resource, namespaced) = resource_of(&object).unwrap();
            assert!(namespaced, "{}", resource.kind);
        }
        let (namespace, namespaced) =
            resource_of(&objects::namespace(Uuid::nil(), "t", 1)).unwrap();
        assert_eq!(
            (namespace.plural.as_str(), namespaced),
            ("namespaces", false)
        );
        assert!(resource_of(&json!({"apiVersion": "v1", "kind": "Node"})).is_err());
    }

    #[test]
    fn the_runtime_backoff_marks_the_pool_unhealthy() {
        let driver = VclusterDriver::new(VclusterConfig {
            kubeconfig: "/nonexistent".into(),
            pool: "p".into(),
            capacity: 1,
            shell_image: "s".into(),
            toolbox_image: "t".into(),
            probe_image: "p".into(),
        });
        assert!(!driver.runtime_broken());
        driver.set_runtime_broken(true);
        assert!(driver.runtime_broken());
        driver.set_runtime_broken(false);
        assert!(!driver.runtime_broken());
    }
}
