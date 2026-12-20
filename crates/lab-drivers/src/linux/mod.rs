//! The `linux` driver (W2, D-127, D-147, D-166). It is KubeVirt by decision ([`kubevirt`]): a VMI
//! per session from a containerDisk with cloud-init, the masquerade binding and a default-deny
//! NetworkPolicy; setup, checks and the terminal over SSH through the VMI's `portforward`
//! subresource, with keys only the platform's services hold.
//!
//! KubeVirt cannot run on the development lab cluster: its node is rootless, so virt-handler
//! cannot set `/dev/kvm`'s mode, and the host's inotify limit stops virt-controller (D-147). It
//! runs on a separate lab host (kubesec-deploy `docs/lab-host.md`). Which driver a service builds
//! is [`DRIVER_VARIABLE`]: `kubevirt` there, `fake` (the default) elsewhere, whose sessions
//! lab-orchestrator marks `simulated` (it marks every session of a driver named `fake`).

pub mod kubevirt;

use std::sync::Arc;

use labs::driver::EnvironmentDriver;
use labs::fake::FakeDriver;
use labs::template::EnvironmentKind;

use crate::Role;

/// Fake machines one orchestrator holds before linux sessions queue.
const SIMULATED_CAPACITY: u32 = 10;
/// The variable choosing the `linux` driver: `kubevirt` or `fake` (the default).
pub const DRIVER_VARIABLE: &str = "KUBESEC_LABS_LINUX_DRIVER";

/// The `linux` driver for `KUBESEC_LABS_DRIVER=real`, read through `var` (`std::env::var` in
/// [`driver`]): KubeVirt ([`kubevirt::KubevirtConfig::from_lookup`], its keys read now) or the fake.
pub fn from_lookup(
    role: Role,
    var: &dyn Fn(&str) -> Option<String>,
) -> anyhow::Result<Arc<dyn EnvironmentDriver>> {
    let chosen = var(DRIVER_VARIABLE).filter(|v| !v.is_empty());
    match chosen.as_deref().unwrap_or("fake") {
        "fake" => Ok(Arc::new(FakeDriver::new(
            EnvironmentKind::Linux,
            SIMULATED_CAPACITY,
        ))),
        "kubevirt" => {
            let config = kubevirt::KubevirtConfig::from_lookup(role, var)?;
            Ok(Arc::new(kubevirt::KubevirtDriver::load(config)?))
        }
        other => {
            anyhow::bail!("{DRIVER_VARIABLE}: unknown linux driver {other} (kubevirt or fake)")
        }
    }
}

/// The `linux` driver from the process environment.
pub fn driver(role: Role) -> anyhow::Result<Arc<dyn EnvironmentDriver>> {
    from_lookup(role, &|name| std::env::var(name).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_sessions_are_simulated_unless_kubevirt_is_chosen() {
        for role in [Role::Orchestrator, Role::Checker, Role::Gateway] {
            let linux = from_lookup(role, &|_| None).unwrap();
            assert_eq!(linux.kind(), EnvironmentKind::Linux);
            // lab-orchestrator sets `simulated` for the driver named `fake`.
            assert_eq!(linux.name(), "fake");
        }
        let unknown = from_lookup(Role::Checker, &|name| {
            (name == DRIVER_VARIABLE).then(|| "qemu".to_owned())
        });
        assert!(unknown.is_err());
    }

    #[test]
    fn kubevirt_needs_its_configuration_and_keys() {
        let missing_key = from_lookup(Role::Gateway, &|name| match name {
            DRIVER_VARIABLE => Some("kubevirt".into()),
            "KUBESEC_LAB_GATEWAY_KUBECONFIG" => Some("/k".into()),
            _ => None,
        });
        let error = missing_key.err().unwrap().to_string();
        assert!(error.contains(kubevirt::LEARNER_KEY), "{error}");
        let unreadable = from_lookup(Role::Gateway, &|name| match name {
            DRIVER_VARIABLE => Some("kubevirt".into()),
            "KUBESEC_LAB_GATEWAY_KUBECONFIG" => Some("/k".into()),
            kubevirt::LEARNER_KEY => Some("/nonexistent/learner".into()),
            _ => None,
        });
        assert!(
            unreadable
                .err()
                .unwrap()
                .to_string()
                .contains("/nonexistent/learner")
        );
    }
}
