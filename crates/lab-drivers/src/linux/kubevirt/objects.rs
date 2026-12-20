//! What the KubeVirt driver creates for one environment (D-166), as plain JSON objects that it
//! applies with server-side apply. Pure functions, so the isolation properties are unit tests.
//!
//! In the namespace `lab-<id>`, which only lab-orchestrator writes:
//! - the namespace, labelled with the environment's id and the driver, and enforcing Pod Security
//!   `restricted`: "KubeVirt VMs are designed to work with the restricted PSL"
//!   (https://kubevirt.io/user-guide/architecture/general_technical_review/, read 2026-12-20), so a
//!   learner never gets a privileged pod; the learner has no Kubernetes identity at all;
//! - the RoleBindings of the checker, the gateway and the orchestrator itself, as for vcluster;
//! - a default-deny NetworkPolicy and [`ingress_policy`]: only virt-api reaches the machine, and
//!   only on port 22 and the ports the template's outside checks name (D-168). The port-forward
//!   tunnel starts in the virt-api pod and dials the launcher pod's IP (KubeVirt v1.10.0
//!   `pkg/virt-api/rest/dialers.go`), and VMI labels are copied to that pod, so a policy selects
//!   the machine by them (https://kubevirt.io/user-guide/network/networkpolicy/). No egress: a lab
//!   machine reaches nothing;
//! - the Secret with the machine's cloud-init user data ([`user_data`]);
//! - the VirtualMachineInstance [`VMI`] ([`machine`]).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use uuid::Uuid;

use labs::driver::EnvironmentStatus;
use labs::session::ProvisioningStepKey;
use labs::template::Resources;

use crate::apply::MANAGER;
use crate::vcluster::objects::{ENVIRONMENT_LABEL, mebibytes, millicores};

pub use crate::apply::DRIVER_LABEL;
/// This driver's value of [`DRIVER_LABEL`].
pub const DRIVER: &str = "kubevirt";
/// The machine's name in its namespace, and its hostname (the learner's prompt is `student@lab`).
pub const VMI: &str = "lab";
/// The label of the machine (and of its launcher pod) that [`ingress_policy`] selects.
pub const MACHINE_LABEL: &str = "kubesec.dev/lab-machine";
/// The Secret holding the user data.
pub const CLOUD_INIT_SECRET: &str = "lab-cloud-init";
/// The Secret's annotation with the machine's public host key, read again when a provision is
/// retried so the key in the handle matches the machine's.
pub const HOST_KEY_ANNOTATION: &str = "kubesec.dev/ssh-host-key";
/// The SSH port.
pub const SSH_PORT: u16 = 22;
/// The platform's user on the machine: the checker's key, password-less sudo. Setup and checks
/// log in as this user and become root or the learner with `sudo` (`ssh::command_line`).
pub const CHECKER_USER: &str = "kubesec";
/// The learner's user: the gateway's key, password-less sudo (the machine is theirs: the seed lab
/// asks them to restart a system service).
pub const LEARNER_USER: &str = "student";
/// The unprivileged user that runs learner scripts for `script_test` checks.
pub const SANDBOX_USER: &str = "kubesec-sandbox";

/// The machine images the driver offers as a template's `options.image`, with their repository
/// and tag under the image prefix (`quay.io/containerdisks` by default). Tags as quay.io listed
/// them on 2026-12-20 (docs/labs-notes.md, "KubeVirt"); `latest` is never used, so a machine does
/// not change under a published template.
pub const IMAGES: [(&str, &str); 11] = [
    ("ubuntu-24.04", "ubuntu:24.04"),
    ("ubuntu-26.04", "ubuntu:26.04"),
    ("ubuntu-22.04", "ubuntu:22.04"),
    ("debian-13", "debian:13"),
    ("debian-12", "debian:12"),
    ("fedora-45", "fedora:45"),
    ("fedora-44", "fedora:44"),
    ("centos-stream-10", "centos-stream:10"),
    ("centos-stream-9", "centos-stream:9"),
    ("almalinux-10", "almalinux:10"),
    ("almalinux-9", "almalinux:9"),
];
/// The image of templates that do not name one.
pub const DEFAULT_IMAGE: &str = "ubuntu-24.04";

/// The containerDisk image for a template's `options.image`, or `None` when the driver does not
/// offer it.
pub fn image(prefix: &str, option: Option<&str>) -> Option<String> {
    let name = option.unwrap_or(DEFAULT_IMAGE);
    IMAGES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, tag)| format!("{}/{tag}", prefix.trim_end_matches('/')))
}

/// The environment namespace.
pub fn namespace(id: Uuid, template_id: &str, template_version: u32) -> Value {
    json!({
        "apiVersion": "v1",
        "kind": "Namespace",
        "metadata": {
            "name": crate::vcluster::objects::namespace_name(id),
            "labels": {
                ENVIRONMENT_LABEL: id.to_string(),
                DRIVER_LABEL: DRIVER,
                "app.kubernetes.io/managed-by": MANAGER,
                "pod-security.kubernetes.io/enforce": "restricted",
                "pod-security.kubernetes.io/enforce-version": "latest",
            },
            "annotations": {
                "kubesec.dev/template": format!("{template_id}@{template_version}"),
            },
        },
    })
}

/// Lets virt-api, and nothing else, reach the machine's SSH port and the ports its template's
/// outside checks connect to (`outside_ports`, D-168); the default-deny policy closes the rest.
/// Only principals allowed `virtualmachineinstances/portforward` in the namespace (the platform's
/// three services) can make virt-api connect. `kubevirt_namespace` is where KubeVirt runs (`kubevirt` by its manifests); its
/// virt-api pods carry `kubevirt.io: virt-api` (KubeVirt v1.10.0 `deployments.go`).
pub fn ingress_policy(namespace: &str, kubevirt_namespace: &str, outside_ports: &[u16]) -> Value {
    let ports: std::collections::BTreeSet<u16> = std::iter::once(SSH_PORT)
        .chain(outside_ports.iter().copied())
        .collect();
    let ports: Vec<Value> = ports
        .into_iter()
        .map(|port| json!({"protocol": "TCP", "port": port}))
        .collect();
    json!({
        "apiVersion": "networking.k8s.io/v1",
        "kind": "NetworkPolicy",
        "metadata": {"name": "kubesec-lab-ingress", "namespace": namespace},
        "spec": {
            "podSelector": {"matchLabels": {MACHINE_LABEL: VMI}},
            "policyTypes": ["Ingress"],
            "ingress": [{
                "from": [{
                    "namespaceSelector": {
                        "matchLabels": {"kubernetes.io/metadata.name": kubevirt_namespace},
                    },
                    "podSelector": {"matchLabels": {"kubevirt.io": "virt-api"}},
                }],
                "ports": ports,
            }],
        },
    })
}

/// The keys in a machine's user data (OpenSSH formats).
#[derive(Debug, Clone, Copy)]
pub struct MachineKeys<'a> {
    /// The machine's ed25519 host key, private half.
    pub host_private: &'a str,
    /// Its public half, which the handle pins.
    pub host_public: &'a str,
    /// The public key of the checker's (and setup's) user.
    pub checker: &'a str,
    /// The public key of the learner's user (the gateway holds the private half).
    pub learner: &'a str,
}

/// The cloud-config of a machine (https://cloudinit.readthedocs.io/en/latest/reference/modules.html,
/// read 2026-12-20), written as JSON, which YAML reads as it is, so no value needs YAML quoting.
///
/// - `ssh_keys`: the host key the handle pins; "if this config option is used, then separate keys
///   will not be automatically generated", and `ssh_deletekeys` removes the image's own.
/// - `users` without `default`: no image user (`ubuntu`, `fedora`…) exists. [`CHECKER_USER`] and
///   [`LEARNER_USER`] log in with their keys only (`lock_passwd`, `ssh_pwauth: false`);
///   `disable_root` keeps root out of SSH.
/// - [`SANDBOX_USER`]: a system user without a home or a login shell. `runcmd` adds it to the
///   learner's group and opens the learner's home to that group (read and search, no write), so a
///   learner's script under `/home/student` can run as it.
pub fn user_data(keys: &MachineKeys<'_>) -> String {
    let sudo = "ALL=(ALL) NOPASSWD:ALL";
    let config = json!({
        "ssh_pwauth": false,
        "disable_root": true,
        "ssh_deletekeys": true,
        "ssh_keys": {
            "ed25519_private": keys.host_private,
            "ed25519_public": keys.host_public,
        },
        "users": [
            {
                "name": CHECKER_USER,
                "shell": "/bin/bash",
                "sudo": sudo,
                "lock_passwd": true,
                "ssh_authorized_keys": [keys.checker],
            },
            {
                "name": LEARNER_USER,
                "shell": "/bin/bash",
                "sudo": sudo,
                "lock_passwd": true,
                "ssh_authorized_keys": [keys.learner],
            },
            {
                "name": SANDBOX_USER,
                "system": true,
                "shell": "/usr/sbin/nologin",
                "lock_passwd": true,
            },
        ],
        "runcmd": [
            ["usermod", "-a", "-G", LEARNER_USER, SANDBOX_USER],
            ["chmod", "0750", format!("/home/{LEARNER_USER}")],
        ],
    });
    format!("#cloud-config\n{config:#}\n")
}

/// The Secret with the user data, under the key KubeVirt reads for `cloudInitNoCloud.secretRef`
/// (`userdata`, KubeVirt v1.10.0 `pkg/cloud-init/cloud-init.go`), annotated with the public host key.
pub fn cloud_init_secret(namespace: &str, user_data: &str, host_public: &str) -> Value {
    json!({
        "apiVersion": "v1",
        "kind": "Secret",
        "metadata": {
            "name": CLOUD_INIT_SECRET,
            "namespace": namespace,
            "annotations": {HOST_KEY_ANNOTATION: host_public},
        },
        "type": "Opaque",
        "data": {"userdata": STANDARD.encode(user_data)},
    })
}

/// The machine: the image as a containerDisk, cloud-init from the Secret, the masquerade binding on
/// the pod network (the default is bridge), the template's CPU (whole vCPUs, the template's value
/// as the CPU limit) and memory (guest memory and request; KubeVirt adds its overhead to the
/// request, and no memory limit is set because one below request + overhead is refused:
/// https://kubevirt.io/user-guide/compute/resources_requests_and_limits/, read 2026-12-20). The
/// readiness probe on port 22 makes `Ready` mean that sshd answers
/// (https://kubevirt.io/user-guide/user_workloads/liveness_and_readiness_probes/). `None` when the
/// resources are not quantities.
pub fn machine(namespace: &str, id: Uuid, image: &str, resources: &Resources) -> Option<Value> {
    let millicores = millicores(&resources.cpu).filter(|m| *m > 0)?;
    let memory = mebibytes(&resources.memory).filter(|m| *m > 0)?;
    let cores = millicores.div_ceil(1000);
    Some(json!({
        "apiVersion": "kubevirt.io/v1",
        "kind": "VirtualMachineInstance",
        "metadata": {
            "name": VMI,
            "namespace": namespace,
            "labels": {ENVIRONMENT_LABEL: id.to_string(), MACHINE_LABEL: VMI},
        },
        "spec": {
            "hostname": VMI,
            "terminationGracePeriodSeconds": 0,
            "domain": {
                "cpu": {"cores": cores},
                "memory": {"guest": format!("{memory}Mi")},
                "resources": {
                    "requests": {"memory": format!("{memory}Mi")},
                    "limits": {"cpu": format!("{millicores}m")},
                },
                "devices": {
                    "disks": [
                        {"name": "root", "disk": {"bus": "virtio"}},
                        {"name": "cloud-init", "disk": {"bus": "virtio"}},
                    ],
                    "interfaces": [{"name": "default", "masquerade": {}}],
                    "rng": {},
                    "autoattachGraphicsDevice": false,
                },
            },
            "networks": [{"name": "default", "pod": {}}],
            "volumes": [
                {"name": "root", "containerDisk": {"image": image, "imagePullPolicy": "IfNotPresent"}},
                {"name": "cloud-init", "cloudInitNoCloud": {"secretRef": {"name": CLOUD_INIT_SECRET}}},
            ],
            "readinessProbe": {
                "tcpSocket": {"port": SSH_PORT},
                "initialDelaySeconds": 5,
                "periodSeconds": 3,
                "timeoutSeconds": 2,
                "failureThreshold": 3,
            },
        },
    }))
}

/// An environment's status from its machine's `status.phase` and `Ready` condition (KubeVirt
/// v1.10.0 `types.go`). A machine the learner powered off (`Succeeded`) is gone; `Failed` is the
/// runtime's failure; everything before `Running` and ready is still provisioning.
pub fn status(phase: Option<&str>, ready: bool) -> EnvironmentStatus {
    match phase {
        Some("Running") if ready => EnvironmentStatus::Ready,
        Some("Running") => EnvironmentStatus::Provisioning(ProvisioningStepKey::Network),
        Some("Succeeded") => EnvironmentStatus::Gone,
        Some("Failed") => EnvironmentStatus::Failed {
            code: labs::driver::LabErrorCode::LabRuntime,
        },
        _ => EnvironmentStatus::Provisioning(ProvisioningStepKey::Environment),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use labs::driver::LabErrorCode;

    fn resources(cpu: &str, memory: &str) -> Resources {
        Resources {
            cpu: cpu.into(),
            memory: memory.into(),
            ttl_minutes: 45,
            extend_minutes: 15,
            max_extends: 2,
        }
    }

    #[test]
    fn images_are_pinned_tags_under_the_prefix() {
        assert_eq!(
            image("quay.io/containerdisks", None).as_deref(),
            Some("quay.io/containerdisks/ubuntu:24.04")
        );
        assert_eq!(
            image("mirror:5000/containerdisks/", Some("fedora-45")).as_deref(),
            Some("mirror:5000/containerdisks/fedora:45")
        );
        assert_eq!(image("q", Some("alpine-3")), None);
        assert!(IMAGES.iter().all(|(_, tag)| !tag.ends_with(":latest")));
        assert!(IMAGES.iter().any(|(name, _)| *name == DEFAULT_IMAGE));
    }

    #[test]
    fn the_namespace_is_restricted_and_names_its_driver() {
        let id = Uuid::now_v7();
        let ns = namespace(id, "logs-find-crash", 1);
        let labels = &ns["metadata"]["labels"];
        assert_eq!(ns["metadata"]["name"], format!("lab-{}", id.simple()));
        assert_eq!(labels[ENVIRONMENT_LABEL], id.to_string());
        assert_eq!(labels[DRIVER_LABEL], DRIVER);
        assert_eq!(labels["pod-security.kubernetes.io/enforce"], "restricted");
    }

    #[test]
    fn only_virt_api_reaches_the_machine_and_only_on_its_ports() {
        let policy = ingress_policy("lab-x", "kubevirt", &[]);
        let spec = &policy["spec"];
        assert_eq!(spec["podSelector"]["matchLabels"][MACHINE_LABEL], VMI);
        assert_eq!(spec["policyTypes"], json!(["Ingress"]));
        let rules = spec["ingress"].as_array().unwrap();
        assert_eq!(rules.len(), 1);
        let peers = rules[0]["from"].as_array().unwrap();
        assert_eq!(peers.len(), 1);
        assert_eq!(
            peers[0]["namespaceSelector"]["matchLabels"]["kubernetes.io/metadata.name"],
            "kubevirt"
        );
        assert_eq!(
            peers[0]["podSelector"]["matchLabels"]["kubevirt.io"],
            "virt-api"
        );
        assert_eq!(rules[0]["ports"], json!([{"protocol": "TCP", "port": 22}]));
        // The outside checks' ports, sorted and once each, and SSH.
        let policy = ingress_policy("lab-x", "kubevirt", &[8080, 22, 443, 8080]);
        assert_eq!(
            policy["spec"]["ingress"][0]["ports"],
            json!([
                {"protocol": "TCP", "port": 22},
                {"protocol": "TCP", "port": 443},
                {"protocol": "TCP", "port": 8080}
            ])
        );
        assert_eq!(policy["spec"]["ingress"][0]["from"], rules[0]["from"]);
        // The machine carries the label the policy selects.
        let vmi = machine("lab-x", Uuid::nil(), "i", &resources("1", "1Gi")).unwrap();
        assert_eq!(vmi["metadata"]["labels"][MACHINE_LABEL], VMI);
    }

    #[test]
    fn user_data_pins_the_host_key_and_has_only_the_platforms_users() {
        let keys = MachineKeys {
            host_private: "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----\n",
            host_public: "ssh-ed25519 HOST",
            checker: "ssh-ed25519 CHECKER",
            learner: "ssh-ed25519 LEARNER",
        };
        let text = user_data(&keys);
        let (header, body) = text.split_once('\n').unwrap();
        assert_eq!(header, "#cloud-config");
        let config: Value = serde_json::from_str(body).unwrap();
        assert_eq!(config["ssh_keys"]["ed25519_private"], keys.host_private);
        assert_eq!(config["ssh_keys"]["ed25519_public"], keys.host_public);
        assert_eq!(config["ssh_pwauth"], false);
        assert_eq!(config["disable_root"], true);
        assert_eq!(config["ssh_deletekeys"], true);
        let users = config["users"].as_array().unwrap();
        let names: Vec<&str> = users.iter().map(|u| u["name"].as_str().unwrap()).collect();
        // No `default`: the image's own user is never created.
        assert_eq!(names, [CHECKER_USER, LEARNER_USER, SANDBOX_USER]);
        assert_eq!(users[0]["ssh_authorized_keys"], json!([keys.checker]));
        assert_eq!(users[1]["ssh_authorized_keys"], json!([keys.learner]));
        assert!(users.iter().all(|u| u["lock_passwd"] == true));
        assert!(users[2].get("sudo").is_none());
        assert!(users[2].get("ssh_authorized_keys").is_none());
    }

    #[test]
    fn the_secret_is_what_kubevirt_reads() {
        let secret = cloud_init_secret("lab-x", "#cloud-config\n{}", "ssh-ed25519 HOST");
        let encoded = secret["data"]["userdata"].as_str().unwrap();
        assert_eq!(STANDARD.decode(encoded).unwrap(), b"#cloud-config\n{}");
        assert_eq!(
            secret["metadata"]["annotations"][HOST_KEY_ANNOTATION],
            "ssh-ed25519 HOST"
        );
        let vmi = machine("lab-x", Uuid::nil(), "i", &resources("1", "1Gi")).unwrap();
        let volumes = vmi["spec"]["volumes"].as_array().unwrap();
        assert!(
            volumes
                .iter()
                .any(|v| { v["cloudInitNoCloud"]["secretRef"]["name"] == CLOUD_INIT_SECRET })
        );
    }

    #[test]
    fn the_machine_has_the_templates_size_and_the_masquerade_binding() {
        let vmi = machine(
            "lab-x",
            Uuid::nil(),
            "quay.io/containerdisks/ubuntu:24.04",
            &resources("1500m", "2Gi"),
        )
        .unwrap();
        let spec = &vmi["spec"];
        assert_eq!(spec["hostname"], "lab");
        assert_eq!(spec["domain"]["cpu"]["cores"], 2);
        assert_eq!(spec["domain"]["resources"]["limits"]["cpu"], "1500m");
        assert_eq!(spec["domain"]["memory"]["guest"], "2048Mi");
        assert_eq!(spec["domain"]["resources"]["requests"]["memory"], "2048Mi");
        assert!(
            spec["domain"]["resources"]["limits"]
                .get("memory")
                .is_none()
        );
        assert_eq!(
            spec["domain"]["devices"]["interfaces"],
            json!([{"name": "default", "masquerade": {}}])
        );
        assert_eq!(spec["networks"], json!([{"name": "default", "pod": {}}]));
        assert_eq!(spec["readinessProbe"]["tcpSocket"]["port"], 22);
        assert_eq!(
            spec["volumes"][0]["containerDisk"]["image"],
            "quay.io/containerdisks/ubuntu:24.04"
        );
        assert!(machine("lab-x", Uuid::nil(), "i", &resources("lots", "1Gi")).is_none());
        assert!(machine("lab-x", Uuid::nil(), "i", &resources("0", "1Gi")).is_none());
    }

    #[test]
    fn the_status_follows_the_phase_and_readiness() {
        assert_eq!(status(Some("Running"), true), EnvironmentStatus::Ready);
        assert_eq!(
            status(Some("Running"), false),
            EnvironmentStatus::Provisioning(ProvisioningStepKey::Network)
        );
        for phase in [None, Some("Pending"), Some("Scheduling"), Some("Scheduled")] {
            assert_eq!(
                status(phase, false),
                EnvironmentStatus::Provisioning(ProvisioningStepKey::Environment)
            );
        }
        assert_eq!(status(Some("Succeeded"), false), EnvironmentStatus::Gone);
        assert_eq!(
            status(Some("Failed"), false),
            EnvironmentStatus::Failed {
                code: LabErrorCode::LabRuntime
            }
        );
    }
}
