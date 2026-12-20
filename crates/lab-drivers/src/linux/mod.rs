//! The `linux` driver (W2, D-127, D-147). It is KubeVirt by decision: a VMI per session from a
//! containerDisk with cloud-init, the masquerade binding and a default-deny NetworkPolicy; setup
//! and checks as SSH root sessions through the VMI `portforward` subresource with a key only the
//! platform holds (KubeVirt has no exec subresource); the terminal on the `console` subresource
//! (terminal-gateway's RBAC already grants it); warm machines from a `VirtualMachinePool`.
//!
//! KubeVirt cannot run on the development lab cluster: its node is rootless, so virt-handler
//! cannot set `/dev/kvm`'s mode, and the host's inotify limit stops virt-controller (D-147, with
//! the owner's commands). Until a rootful cluster exists, [`driver`] is the fake, whose sessions
//! lab-orchestrator marks `simulated` (it marks every session of a driver named `fake`).

use std::sync::Arc;

use labs::driver::EnvironmentDriver;
use labs::fake::FakeDriver;
use labs::template::EnvironmentKind;

use crate::Role;

/// Fake machines one orchestrator holds before linux sessions queue.
const SIMULATED_CAPACITY: u32 = 10;

/// The `linux` driver for `KUBESEC_LABS_DRIVER=real`, for any role: the fake until KubeVirt runs
/// (D-147). Its sessions are `simulated`.
#[must_use]
pub fn driver(_role: Role) -> Arc<dyn EnvironmentDriver> {
    Arc::new(FakeDriver::new(EnvironmentKind::Linux, SIMULATED_CAPACITY))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_sessions_are_simulated_until_kubevirt_runs() {
        for role in [Role::Orchestrator, Role::Checker, Role::Gateway] {
            let linux = driver(role);
            assert_eq!(linux.kind(), EnvironmentKind::Linux);
            // lab-orchestrator sets `simulated` for the driver named `fake`.
            assert_eq!(linux.name(), "fake");
        }
    }
}
