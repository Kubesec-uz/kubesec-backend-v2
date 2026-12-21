//! What the vcluster driver creates for one environment (D-134, D-135), as plain JSON objects that
//! it applies with server-side apply. Pure functions, so the isolation properties are unit tests.
//!
//! On the host, in the namespace `lab-<id>`:
//! - the namespace, labelled for Pod Security `baseline` enforcement (`restricted` warn and audit)
//!   and with the environment's id;
//! - RoleBindings for the three services' ClusterRoles (`lab-cluster/rbac/*.yaml`), so that none
//!   of them holds rights outside live session namespaces;
//! - a ResourceQuota and a LimitRange from the template's resources;
//! - a default-deny NetworkPolicy for the platform's pods, and one that lets the toolbox reach only
//!   the virtual cluster's API and DNS (the chart's own policies cover the control plane);
//! - the boundary of the learner's pods (D-178). On a cluster with Calico's [`TENANT_TIER`] tier,
//!   that is [`tenant_boundary`], a Calico policy in the tier, and the learner's own NetworkPolicies
//!   are synced to the host and enforced behind it (`chart-tenant-policies.json`). Elsewhere (kind)
//!   it is the chart's `vc-work-vcluster` policy, and the learner's NetworkPolicies stay inside the
//!   virtual cluster (`chart.json`);
//! - the vcluster chart, rendered once (`render.sh`);
//! - the toolbox pod: the checker's and setup's vantage point, holding the virtual cluster's admin
//!   kubeconfig, under Pod Security `restricted`.
//!
//! Inside the virtual cluster ([`inner_manifest`]): the learner's ServiceAccount (administrator of
//! their own virtual cluster), its token Secret, and the shell pod the terminal attaches to.

use serde_json::{Value, json};
use uuid::Uuid;

use labs::template::Resources;

/// The label every environment namespace carries, with the environment's id.
pub const ENVIRONMENT_LABEL: &str = "kubesec.dev/lab-environment";
/// The vcluster release name, fixed per namespace (one virtual cluster per namespace).
pub const RELEASE: &str = "vcluster";
/// The toolbox pod and its container.
pub const TOOLBOX: &str = "toolbox";
/// The learner's shell pod as the host sees it: vcluster names synced pods
/// `<name>-x-<namespace>-x-<release>` (https://www.vcluster.com/docs/vcluster/configure/vcluster-yaml/sync).
pub const HOST_SHELL_POD: &str = "shell-x-default-x-vcluster";
/// The shell pod's container.
pub const SHELL_CONTAINER: &str = "shell";
/// The learner's identity in the virtual cluster, for the checker's `Learner` principal.
pub const LEARNER_USER: &str = "system:serviceaccount:default:learner";
use crate::apply::DRIVER_LABEL;
/// The field manager of every apply.
pub use crate::apply::MANAGER;
/// This driver's value of [`DRIVER_LABEL`].
pub const DRIVER: &str = "vcluster";

/// CPU limits the platform's own pods take per environment besides the learner's share: the
/// control plane and the virtual cluster's CoreDNS (1 CPU each, `values.yaml`), the toolbox and the
/// learner's shell (0.5 each), and two of the checker's probe pods at the [`limit_range`] default
/// (one running, one being removed). Without the shell and the probes in it, a lab's own two pods
/// filled the quota and every probe pod stayed Pending (D-180).
const PLATFORM_MILLICORES: u64 = 4000;
/// Memory limits likewise: control plane 1024 MiB, CoreDNS 170, toolbox 256, shell 512, two probe
/// pods 256 each (2474 MiB), rounded up.
const PLATFORM_MEBIBYTES: u64 = 2560;
/// Pods the platform runs per environment: control plane, CoreDNS, toolbox, shell, two probes.
const PLATFORM_PODS: u64 = 6;

/// The rendered chart (`render.sh`); its namespace is this placeholder.
const CHART: &str = include_str!("chart.json");
/// The same with the learner's NetworkPolicies synced to the host and without the chart's policy
/// for the learner's pods, for a cluster with [`TENANT_TIER`] (D-178).
const CHART_TENANT_POLICIES: &str = include_str!("chart-tenant-policies.json");
const CHART_NAMESPACE: &str = "kubesec-lab-ns-template";

/// The Calico tier holding [`tenant_boundary`] (kubesec-deploy `lab-cluster/manifests/tenant-tier.yaml`,
/// order 2000, default action Deny). Where it exists, the learner's NetworkPolicies are synced
/// and enforced (D-178).
pub const TENANT_TIER: &str = "kubesec-labs";
/// The label vcluster puts on every pod it syncs to the host: the learner's pods, and the virtual
/// cluster's CoreDNS. The platform's own pods (control plane, toolbox) do not have it.
pub const SYNCED_LABEL: &str = "vcluster.loft.sh/managed-by";
/// The virtual cluster's control plane, in Calico's selector syntax: never a synced pod, whatever
/// labels the learner gives one (vcluster rewrites `release` on synced pods; measured, D-178).
const CONTROL_PLANE: &str =
    "app == 'vcluster' && release == 'vcluster' && !has(vcluster.loft.sh/managed-by)";

/// The ClusterRoles bound in each environment namespace: (RoleBinding name, ClusterRole,
/// ServiceAccount in `kubesec-lab-system`). The orchestrator's own binding is made for the user it
/// authenticates as ([`self_binding`]).
pub const SERVICE_BINDINGS: [(&str, &str, &str); 2] = [
    (
        "terminal-gateway",
        "kubesec-lab-gateway",
        "terminal-gateway",
    ),
    ("lab-checker", "kubesec-lab-checker", "lab-checker"),
];
/// The ClusterRole holding what the orchestrator does inside an environment namespace.
pub const ENVIRONMENT_ROLE: &str = "kubesec-lab-environment";
/// Namespace of the services' ServiceAccounts.
pub const SYSTEM_NAMESPACE: &str = "kubesec-lab-system";

/// The namespace of an environment.
pub fn namespace_name(id: Uuid) -> String {
    format!("lab-{}", id.simple())
}

/// The environment namespace.
pub fn namespace(id: Uuid, template_id: &str, template_version: u32) -> Value {
    json!({
        "apiVersion": "v1",
        "kind": "Namespace",
        "metadata": {
            "name": namespace_name(id),
            "labels": {
                ENVIRONMENT_LABEL: id.to_string(),
                DRIVER_LABEL: DRIVER,
                "app.kubernetes.io/managed-by": MANAGER,
                // Learner workloads are synced into this namespace, so it enforces `baseline`;
                // the platform's own pods are written to `restricted` (D-135).
                "pod-security.kubernetes.io/enforce": "baseline",
                "pod-security.kubernetes.io/enforce-version": "latest",
                "pod-security.kubernetes.io/warn": "restricted",
                "pod-security.kubernetes.io/warn-version": "latest",
                "pod-security.kubernetes.io/audit": "restricted",
                "pod-security.kubernetes.io/audit-version": "latest",
            },
            "annotations": {
                "kubesec.dev/template": format!("{template_id}@{template_version}"),
            },
        },
    })
}

/// RoleBindings for the services' ClusterRoles in the namespace.
pub fn service_bindings(namespace: &str) -> Vec<Value> {
    SERVICE_BINDINGS
        .iter()
        .map(|(name, role, account)| {
            binding(
                namespace,
                name,
                role,
                json!({"kind": "ServiceAccount", "name": account, "namespace": SYSTEM_NAMESPACE}),
            )
        })
        .collect()
}

/// The orchestrator's own RoleBinding, for the user it authenticates as.
pub fn self_binding(namespace: &str, username: &str) -> Value {
    binding(
        namespace,
        "lab-orchestrator",
        ENVIRONMENT_ROLE,
        json!({"apiGroup": "rbac.authorization.k8s.io", "kind": "User", "name": username}),
    )
}

fn binding(namespace: &str, name: &str, role: &str, subject: Value) -> Value {
    json!({
        "apiVersion": "rbac.authorization.k8s.io/v1",
        "kind": "RoleBinding",
        "metadata": {"name": name, "namespace": namespace},
        "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole", "name": role},
        "subjects": [subject],
    })
}

/// CPU in millicores (`"1"`, `"500m"`, `"0.5"`).
pub fn millicores(cpu: &str) -> Option<u64> {
    let cpu = cpu.trim();
    if let Some(m) = cpu.strip_suffix('m') {
        return m.parse().ok();
    }
    let value: f64 = cpu.parse().ok()?;
    (value.is_finite() && value >= 0.0).then(|| (value * 1000.0).round() as u64)
}

/// Memory in MiB, rounded up (`"512Mi"`, `"1Gi"`, `"1G"`, `"1000M"`, bytes).
pub fn mebibytes(memory: &str) -> Option<u64> {
    const MI: f64 = 1024.0 * 1024.0;
    let memory = memory.trim();
    let units: [(&str, f64); 6] = [
        ("Ki", 1024.0),
        ("Mi", MI),
        ("Gi", 1024.0 * MI),
        ("k", 1e3),
        ("M", 1e6),
        ("G", 1e9),
    ];
    let (number, factor) = units
        .iter()
        .find_map(|(suffix, factor)| memory.strip_suffix(suffix).map(|n| (n, *factor)))
        .unwrap_or((memory, 1.0));
    let value: f64 = number.parse().ok()?;
    (value.is_finite() && value >= 0.0).then(|| (value * factor / MI).ceil() as u64)
}

/// The quota: the template's CPU and memory for the learner's workloads plus a fixed allowance
/// for the platform's pods in the namespace; no NodePort or LoadBalancer services.
pub fn quota(namespace: &str, resources: &Resources) -> Option<Value> {
    let cpu = millicores(&resources.cpu)? + PLATFORM_MILLICORES;
    let memory = mebibytes(&resources.memory)? + PLATFORM_MEBIBYTES;
    Some(json!({
        "apiVersion": "v1",
        "kind": "ResourceQuota",
        "metadata": {"name": "kubesec-lab", "namespace": namespace},
        "spec": {"hard": {
            "limits.cpu": format!("{cpu}m"),
            "requests.cpu": format!("{cpu}m"),
            "limits.memory": format!("{memory}Mi"),
            "requests.memory": format!("{memory}Mi"),
            "pods": (20 + PLATFORM_PODS).to_string(),
            "services.nodeports": "0",
            "services.loadbalancers": "0",
            "persistentvolumeclaims": "5",
            "requests.storage": "5Gi",
        }},
    }))
}

/// Defaults for containers without requests or limits, which the quota requires.
pub fn limit_range(namespace: &str) -> Value {
    json!({
        "apiVersion": "v1",
        "kind": "LimitRange",
        "metadata": {"name": "kubesec-lab", "namespace": namespace},
        "spec": {"limits": [{
            "type": "Container",
            "default": {"cpu": "500m", "memory": "256Mi", "ephemeral-storage": "1Gi"},
            "defaultRequest": {"cpu": "50m", "memory": "64Mi", "ephemeral-storage": "64Mi"},
        }]},
    })
}

/// A default-deny policy for every pod of the namespace that vcluster did not sync: the platform's
/// own, which the chart's policies and [`toolbox_policy`] open only as far as each needs. Synced
/// pods are left to their boundary ([`tenant_boundary`], or the chart's `vc-work-vcluster`) and,
/// behind the tier, to the learner's own policies: selecting them here would deny all their
/// traffic in the tier where the learner's policies are, whatever those say (D-178).
pub fn default_deny(namespace: &str) -> Value {
    json!({
        "apiVersion": "networking.k8s.io/v1",
        "kind": "NetworkPolicy",
        "metadata": {"name": "kubesec-default-deny", "namespace": namespace},
        "spec": {
            "podSelector": {"matchExpressions": [{"key": SYNCED_LABEL, "operator": "DoesNotExist"}]},
            "policyTypes": ["Ingress", "Egress"],
        },
    })
}

/// The boundary of the learner's pods on a cluster with [`TENANT_TIER`] (D-178): a Calico policy
/// in that tier for every synced pod of the namespace. It passes on to the learner's own policies
/// (Calico's next tier) only traffic between the namespace's synced pods, from the control plane,
/// to the control plane's API and DNS ports, and to the registry mirror, which is what the chart's
/// `vc-work-vcluster` allows elsewhere. Everything else ends in the tier's Deny before any policy
/// of the learner's is read, so an allow-all or an `ipBlock` of theirs opens nothing more. A
/// namespaced policy's selectors match only its own namespace, so other sessions are out of reach
/// (https://docs.tigera.io/calico/latest/reference/resources/networkpolicy). Pods the tier selects
/// nothing for (the platform's) skip it: "if no policies within a tier apply to endpoints, the tier
/// is skipped" (https://docs.tigera.io/calico/latest/network-policy/policy-tiers/tiered-policy).
pub fn tenant_boundary(namespace: &str) -> Value {
    let control_plane = |protocol: &str, ports: &[u16]| {
        json!({
            "action": "Pass",
            "protocol": protocol,
            "destination": {"selector": CONTROL_PLANE, "ports": ports},
        })
    };
    let synced = format!("has({SYNCED_LABEL})");
    json!({
        "apiVersion": "projectcalico.org/v3",
        "kind": "NetworkPolicy",
        "metadata": {
            "name": format!("{TENANT_TIER}.tenant-boundary"),
            "namespace": namespace,
        },
        "spec": {
            "tier": TENANT_TIER,
            "order": 100,
            "selector": synced,
            "types": ["Ingress", "Egress"],
            "ingress": [
                {"action": "Pass", "source": {"selector": synced}},
                {"action": "Pass", "source": {"selector": CONTROL_PLANE}},
            ],
            "egress": [
                {"action": "Pass", "destination": {"selector": synced}},
                control_plane("TCP", &[8443, 1053]),
                control_plane("UDP", &[1053]),
                {
                    "action": "Pass",
                    "protocol": "TCP",
                    "destination": {
                        "namespaceSelector": "kubernetes.io/metadata.name == 'kubesec-lab-registry'",
                        "selector": "app.kubernetes.io/name == 'lab-registry'",
                        "ports": [5000],
                    },
                },
            ],
        },
    })
}

/// The toolbox reaches the virtual cluster's API (the control plane pod, 8443) and the host's
/// DNS, nothing else; nothing reaches it.
pub fn toolbox_policy(namespace: &str) -> Value {
    json!({
        "apiVersion": "networking.k8s.io/v1",
        "kind": "NetworkPolicy",
        "metadata": {"name": "kubesec-toolbox", "namespace": namespace},
        "spec": {
            "podSelector": {"matchLabels": {"app.kubernetes.io/name": "kubesec-lab-toolbox"}},
            "policyTypes": ["Ingress", "Egress"],
            "egress": [
                {
                    "to": [{"podSelector": {"matchLabels": {"app": RELEASE, "release": RELEASE}}}],
                    "ports": [{"protocol": "TCP", "port": 8443}],
                },
                {
                    "to": [{
                        "namespaceSelector": {"matchLabels": {"kubernetes.io/metadata.name": "kube-system"}},
                        "podSelector": {"matchLabels": {"k8s-app": "kube-dns"}},
                    }],
                    "ports": [{"protocol": "UDP", "port": 53}, {"protocol": "TCP", "port": 53}],
                },
            ],
        },
    })
}

/// The chart's objects for the namespace; `tenant_policies` on a cluster with [`TENANT_TIER`].
pub fn chart(namespace: &str, tenant_policies: bool) -> serde_json::Result<Vec<Value>> {
    let chart = if tenant_policies {
        CHART_TENANT_POLICIES
    } else {
        CHART
    };
    serde_json::from_str(&chart.replace(CHART_NAMESPACE, namespace))
}

/// The toolbox pod (Pod Security `restricted`, no service-account token, the virtual cluster's
/// admin kubeconfig from the secret vcluster exports, `vc-vcluster`).
pub fn toolbox(namespace: &str, image: &str) -> Value {
    json!({
        "apiVersion": "v1",
        "kind": "Pod",
        "metadata": {
            "name": TOOLBOX,
            "namespace": namespace,
            "labels": {"app.kubernetes.io/name": "kubesec-lab-toolbox", "app.kubernetes.io/managed-by": MANAGER},
        },
        "spec": {
            "automountServiceAccountToken": false,
            "enableServiceLinks": false,
            "terminationGracePeriodSeconds": 1,
            "securityContext": {
                "runAsNonRoot": true,
                "runAsUser": 65532,
                "runAsGroup": 65532,
                "seccompProfile": {"type": "RuntimeDefault"},
            },
            "containers": [{
                "name": TOOLBOX,
                "image": image,
                "command": ["sleep", "infinity"],
                "env": [
                    {"name": "KUBECONFIG", "value": "/kube/config"},
                    {"name": "HOME", "value": "/tmp"},
                ],
                "securityContext": {
                    "allowPrivilegeEscalation": false,
                    "readOnlyRootFilesystem": true,
                    "capabilities": {"drop": ["ALL"]},
                },
                "resources": {
                    "requests": {"cpu": "20m", "memory": "64Mi"},
                    "limits": {"cpu": "500m", "memory": "256Mi"},
                },
                "volumeMounts": [
                    {"name": "kube", "mountPath": "/kube", "readOnly": true},
                    {"name": "tmp", "mountPath": "/tmp"},
                ],
            }],
            "volumes": [
                {"name": "kube", "secret": {"secretName": format!("vc-{RELEASE}")}},
                {"name": "tmp", "emptyDir": {"sizeLimit": "64Mi"}},
            ],
        },
    })
}

/// What the toolbox applies inside the virtual cluster once its API answers: the learner's
/// ServiceAccount (cluster-admin of their own virtual cluster, never of the host), its token, and
/// the shell pod. The shell has no automounted token: it gets exactly the learner's token, at the
/// path kubectl reads in a pod. vcluster sets the gVisor RuntimeClass on the synced pod
/// (`values.yaml`, `sync.toHost.pods.runtimeClassName`). The learner's home is `/home/student`, as
/// on a `linux` lab's machine, so a template's `write_file` paths mean the same in both kinds; it is
/// the shell's only writable directory, and the shell runs as uid 1000 without root (D-177).
pub fn inner_manifest(shell_image: &str) -> String {
    format!(
        r#"apiVersion: v1
kind: ServiceAccount
metadata: {{name: learner, namespace: default}}
automountServiceAccountToken: false
---
apiVersion: rbac.authorization.k8s.io/v1
kind: ClusterRoleBinding
metadata: {{name: kubesec-learner}}
roleRef: {{apiGroup: rbac.authorization.k8s.io, kind: ClusterRole, name: cluster-admin}}
subjects: [{{kind: ServiceAccount, name: learner, namespace: default}}]
---
apiVersion: v1
kind: Secret
metadata:
  name: learner-token
  namespace: default
  annotations: {{kubernetes.io/service-account.name: learner}}
type: kubernetes.io/service-account-token
---
apiVersion: v1
kind: Pod
metadata:
  name: shell
  namespace: default
  labels: {{app.kubernetes.io/name: kubesec-shell}}
spec:
  serviceAccountName: learner
  automountServiceAccountToken: false
  enableServiceLinks: false
  terminationGracePeriodSeconds: 1
  securityContext: {{runAsNonRoot: true, runAsUser: 1000, runAsGroup: 1000, fsGroup: 1000, seccompProfile: {{type: RuntimeDefault}}}}
  containers:
  - name: {SHELL_CONTAINER}
    image: "{shell_image}"
    command: [sleep, infinity]
    env: [{{name: HOME, value: /home/student}}]
    workingDir: /home/student
    securityContext: {{allowPrivilegeEscalation: false, capabilities: {{drop: [ALL]}}}}
    resources: {{requests: {{cpu: 50m, memory: 64Mi}}, limits: {{cpu: 500m, memory: 512Mi}}}}
    volumeMounts:
    - {{name: learner-token, mountPath: /var/run/secrets/kubernetes.io/serviceaccount, readOnly: true}}
    - {{name: home, mountPath: /home/student}}
  volumes:
  - {{name: learner-token, secret: {{secretName: learner-token}}}}
  - {{name: home, emptyDir: {{sizeLimit: 256Mi}}}}
"#
    )
}

/// A sandbox pod's `kubectl run` overrides (strategic merge, so `name` is the container's): the
/// learner's Unix user and home as in the shell, no token, the request's memory (D-187).
pub fn sandbox_overrides(name: &str, memory_mib: u32) -> Value {
    json!({
        "apiVersion": "v1",
        "spec": {
            "automountServiceAccountToken": false,
            "enableServiceLinks": false,
            "terminationGracePeriodSeconds": 0,
            "securityContext": {
                "runAsNonRoot": true,
                "runAsUser": 1000,
                "runAsGroup": 1000,
                "fsGroup": 1000,
                "seccompProfile": {"type": "RuntimeDefault"},
            },
            "containers": [{
                "name": name,
                "env": [{"name": "HOME", "value": "/home/student"}],
                "workingDir": "/home/student",
                "securityContext": {
                    "allowPrivilegeEscalation": false,
                    "capabilities": {"drop": ["ALL"]},
                },
                "resources": {
                    "requests": {"cpu": "50m", "memory": format!("{}Mi", memory_mib.min(64))},
                    "limits": {"cpu": "500m", "memory": format!("{memory_mib}Mi")},
                },
                "volumeMounts": [{"name": "home", "mountPath": "/home/student"}],
            }],
            "volumes": [{"name": "home", "emptyDir": {"sizeLimit": "64Mi"}}],
        },
    })
}

/// A probe pod's `kubectl run` overrides: no token, unprivileged.
pub fn probe_overrides() -> Value {
    json!({
        "apiVersion": "v1",
        "spec": {
            "automountServiceAccountToken": false,
            "enableServiceLinks": false,
            "terminationGracePeriodSeconds": 0,
            "securityContext": {
                "runAsNonRoot": true,
                "runAsUser": 65534,
                "runAsGroup": 65534,
                "seccompProfile": {"type": "RuntimeDefault"},
            },
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: Uuid = Uuid::from_u128(0x0193_0000_0000_7000_8000_0000_0000_0001);

    fn resources(cpu: &str, memory: &str) -> Resources {
        Resources {
            cpu: cpu.into(),
            memory: memory.into(),
            ttl_minutes: 30,
            extend_minutes: 15,
            max_extends: 2,
        }
    }

    /// Pod Security `restricted` for one pod spec
    /// (https://kubernetes.io/docs/concepts/security/pod-security-standards/).
    fn assert_restricted(spec: &Value) {
        let pod = &spec["securityContext"];
        assert_eq!(pod["runAsNonRoot"], true, "{spec}");
        assert_eq!(pod["seccompProfile"]["type"], "RuntimeDefault", "{spec}");
        let containers = spec["containers"].as_array().unwrap().iter();
        let init = spec["initContainers"].as_array().into_iter().flatten();
        for container in containers.chain(init) {
            let security = &container["securityContext"];
            assert_eq!(security["allowPrivilegeEscalation"], false, "{container}");
            assert_eq!(
                security["capabilities"]["drop"],
                json!(["ALL"]),
                "{container}"
            );
            assert!(security.get("privileged").is_none_or(|p| p == false));
            assert_ne!(security["runAsUser"], 0, "{container}");
        }
        assert!(spec.get("hostNetwork").is_none() && spec.get("hostPID").is_none());
        for volume in spec["volumes"].as_array().unwrap() {
            assert!(volume.get("hostPath").is_none(), "{volume}");
        }
    }

    #[test]
    fn quantities_are_parsed() {
        assert_eq!(millicores("1"), Some(1000));
        assert_eq!(millicores("500m"), Some(500));
        assert_eq!(millicores("0.25"), Some(250));
        assert_eq!(millicores("lots"), None);
        assert_eq!(mebibytes("512Mi"), Some(512));
        assert_eq!(mebibytes("1Gi"), Some(1024));
        assert_eq!(mebibytes("1G"), Some(954));
        assert_eq!(mebibytes("1048576"), Some(1));
        assert_eq!(mebibytes("-1Gi"), None);
    }

    #[test]
    fn the_namespace_enforces_baseline_and_carries_the_id() {
        let ns = namespace(ID, "k8s-netpol", 3);
        let labels = &ns["metadata"]["labels"];
        assert_eq!(ns["metadata"]["name"], format!("lab-{}", ID.simple()));
        assert_eq!(labels[ENVIRONMENT_LABEL], ID.to_string());
        assert_eq!(labels["pod-security.kubernetes.io/enforce"], "baseline");
        assert_eq!(labels["pod-security.kubernetes.io/warn"], "restricted");
        assert!(namespace_name(ID).len() <= 63);
    }

    #[test]
    fn the_quota_is_the_template_plus_the_platform() {
        let q = quota("lab-x", &resources("1", "1Gi")).unwrap();
        let hard = &q["spec"]["hard"];
        assert_eq!(hard["limits.cpu"], "5000m");
        assert_eq!(hard["limits.memory"], "3584Mi");
        assert_eq!(hard["pods"], "26");
        assert_eq!(hard["services.nodeports"], "0");
        assert_eq!(hard["services.loadbalancers"], "0");
        assert!(quota("lab-x", &resources("one", "1Gi")).is_none());
    }

    #[test]
    fn every_platform_pod_is_denied_by_default_and_the_toolbox_reaches_only_the_api_and_dns() {
        let deny = default_deny("lab-x");
        assert_eq!(
            deny["spec"]["podSelector"],
            json!({"matchExpressions": [{"key": SYNCED_LABEL, "operator": "DoesNotExist"}]})
        );
        assert_eq!(deny["spec"]["policyTypes"], json!(["Ingress", "Egress"]));
        assert!(deny["spec"].get("egress").is_none() && deny["spec"].get("ingress").is_none());
        let toolbox = toolbox_policy("lab-x");
        assert!(toolbox["spec"].get("ingress").is_none());
        let ports: Vec<_> = toolbox["spec"]["egress"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|rule| rule["ports"].as_array().unwrap().clone())
            .map(|port| port["port"].as_u64().unwrap())
            .collect();
        assert_eq!(ports, [8443, 53, 53]);
    }

    fn named<'a>(objects: &'a [Value], kind: &str, name: &str) -> Option<&'a Value> {
        objects
            .iter()
            .find(|o| o["kind"] == kind && o["metadata"]["name"] == name)
    }

    /// The vcluster configuration (`vcluster.yaml`) the chart stores in its Secret.
    fn vcluster_config(objects: &[Value]) -> String {
        use base64::Engine;
        let secret = named(objects, "Secret", "vc-config-vcluster").unwrap();
        let encoded = secret["data"]["config.yaml"].as_str().unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn learner_egress_is_only_dns_the_virtual_cluster_and_the_registry_mirror() {
        let objects = chart("lab-x", false).unwrap();
        let work = named(&objects, "NetworkPolicy", "vc-work-vcluster").expect("vc-work");
        assert_eq!(
            work["spec"]["podSelector"]["matchLabels"][SYNCED_LABEL],
            RELEASE
        );
        let text = work["spec"]["egress"].to_string();
        assert!(!text.contains("ipBlock"), "no public egress: {text}");
        assert!(text.contains("kubesec-lab-registry") && text.contains("5000"));
        // The learner's NetworkPolicies stay in the virtual cluster: the syncer may not write any.
        let role = named(&objects, "Role", "vc-vcluster").unwrap();
        assert!(!role["rules"].to_string().contains("networkpolicies"));
    }

    #[test]
    fn behind_the_tier_learner_pods_pass_only_what_the_chart_allows_elsewhere() {
        let objects = chart("lab-x", true).unwrap();
        assert!(named(&objects, "NetworkPolicy", "vc-work-vcluster").is_none());
        let role = named(&objects, "Role", "vc-vcluster").unwrap();
        assert!(role["rules"].to_string().contains("networkpolicies"));
        assert!(vcluster_config(&objects).contains("networkPolicies:\n      enabled: true"));
        assert!(
            vcluster_config(&chart("lab-x", false).unwrap())
                .contains("networkPolicies:\n      enabled: false")
        );

        let boundary = tenant_boundary("lab-x");
        assert_eq!(boundary["apiVersion"], "projectcalico.org/v3");
        assert_eq!(boundary["metadata"]["namespace"], "lab-x");
        let spec = &boundary["spec"];
        assert_eq!(spec["tier"], TENANT_TIER);
        assert_eq!(spec["selector"], format!("has({SYNCED_LABEL})"));
        assert_eq!(spec["types"], json!(["Ingress", "Egress"]));
        let rules: Vec<&Value> = ["ingress", "egress"]
            .iter()
            .flat_map(|d| spec[*d].as_array().unwrap())
            .collect();
        for rule in &rules {
            // Only Pass: the learner's policies decide within what the tier lets through.
            assert_eq!(rule["action"], "Pass", "{rule}");
            let text = rule.to_string();
            assert!(!text.contains("nets") && !text.contains("Nets"), "{text}");
            assert!(
                !text.contains("global()") && !text.contains("all()"),
                "{text}"
            );
        }
        // Peers outside the namespace: only the registry mirror's port.
        let other_namespaces: Vec<_> = rules
            .iter()
            .filter(|r| r["destination"].get("namespaceSelector").is_some())
            .collect();
        assert_eq!(other_namespaces.len(), 1);
        assert_eq!(other_namespaces[0]["destination"]["ports"], json!([5000]));
        // The control plane is never a synced pod, whatever labels the learner sets.
        assert!(CONTROL_PLANE.contains(&format!("!has({SYNCED_LABEL})")));
    }

    #[test]
    fn the_virtual_clusters_dns_is_kube_dns_on_port_53() {
        for tenant_policies in [false, true] {
            let config = vcluster_config(&chart("lab-x", tenant_policies).unwrap());
            // controlPlane.coredns.overwriteManifests, up to the next key (sorted by helm).
            let start = config
                .find("overwriteManifests: |")
                .expect("the CoreDNS manifests");
            let length = config[start..].find("priorityClassName").unwrap();
            let config = &config[start..start + length];
            assert!(config.contains("labels: {k8s-app: kube-dns}"));
            assert!(config.contains("selector: {k8s-app: kube-dns}"));
            assert!(config.contains(".:53 {"));
            assert!(config.contains("{name: dns, port: 53, protocol: UDP, targetPort: 53}"));
            assert!(!config.contains("vcluster-kube-dns"));
            assert!(!config.contains("forward ."), "labs are offline");
        }
    }

    #[test]
    fn the_chart_lives_in_the_namespace_and_its_pods_are_restricted() {
        for tenant_policies in [false, true] {
            let objects = chart("lab-x", tenant_policies).unwrap();
            assert!(!objects.is_empty());
            for object in &objects {
                assert_eq!(
                    object["metadata"]["namespace"], "lab-x",
                    "{}",
                    object["kind"]
                );
                assert_ne!(object["kind"], "ClusterRole");
                assert_ne!(object["kind"], "ClusterRoleBinding");
            }
            let deployment = objects.iter().find(|o| o["kind"] == "Deployment").unwrap();
            assert_restricted(&deployment["spec"]["template"]["spec"]);
        }
        let values = include_str!("values.yaml");
        assert!(values.contains("runtimeClassName: gvisor"));
        assert!(values.contains("publicEgress:\n        enabled: false"));
    }

    #[test]
    fn the_toolbox_is_restricted_and_has_no_token() {
        let pod = toolbox("lab-x", "registry.invalid/alpine/k8s:1");
        assert_restricted(&pod["spec"]);
        assert_eq!(pod["spec"]["automountServiceAccountToken"], false);
        assert_eq!(
            pod["spec"]["volumes"][0]["secret"]["secretName"],
            "vc-vcluster"
        );
    }

    #[test]
    fn the_shell_has_only_the_learner_token() {
        let manifest = inner_manifest("registry.invalid/alpine/k8s:1");
        assert!(manifest.contains("automountServiceAccountToken: false\n---"));
        assert!(manifest.contains("  automountServiceAccountToken: false\n  enableServiceLinks"));
        assert!(manifest.contains("secretName: learner-token"));
        assert!(manifest.contains("runAsNonRoot: true"));
        assert!(manifest.contains("allowPrivilegeEscalation: false"));
        assert_eq!(LEARNER_USER, "system:serviceaccount:default:learner");
    }

    #[test]
    fn every_service_is_bound_only_in_the_namespace() {
        let bindings = service_bindings("lab-x");
        assert_eq!(bindings.len(), 2);
        for b in bindings.iter().chain([&self_binding("lab-x", "someone")]) {
            assert_eq!(b["kind"], "RoleBinding");
            assert_eq!(b["metadata"]["namespace"], "lab-x");
            assert_eq!(b["roleRef"]["kind"], "ClusterRole");
        }
    }
}
