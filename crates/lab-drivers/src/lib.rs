//! The real environment drivers (step 13 contract, D-119, D-125), apart from `labs` so that
//! core-api and the worker never compile a cluster client: `vcluster` for `k8s` labs (W1) and the
//! `linux` driver (W2, chosen from the docs). lab-orchestrator, lab-checker and terminal-gateway
//! build their drivers here, each with its own credentials.
#![forbid(unsafe_code)]

use std::sync::Arc;

use labs::driver::EnvironmentDriver;
use labs::fake::FakeDriver;
use labs::template::EnvironmentKind;

pub mod vcluster;

/// The Kubernetes API types, at the level the workspace pins (D-128).
pub use k8s_openapi;

/// Fake environments one orchestrator holds per kind before sessions queue (development only).
const FAKE_CAPACITY: u32 = 10;

/// A client for the lab cluster from the kubeconfig file a service is given; each service has its
/// own file, with its own least-privilege identity (D-119).
pub async fn client(kubeconfig: &std::path::Path) -> anyhow::Result<kube::Client> {
    // The workspace links rustls with both aws-lc-rs (sqlx, lettre) and ring (kube), so rustls
    // cannot choose a process-wide provider by itself; aws-lc-rs, as elsewhere (D-136). An error
    // only means a provider is already installed.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let file = kube::config::Kubeconfig::read_from(kubeconfig)?;
    let options = kube::config::KubeConfigOptions::default();
    let config = kube::Config::from_custom_kubeconfig(file, &options).await?;
    Ok(kube::Client::try_from(config)?)
}

/// The service a driver works for; each has its own credentials on the lab cluster (D-119).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// lab-orchestrator: creates, sets up and destroys environments.
    Orchestrator,
    /// lab-checker: reads state and runs probes.
    Checker,
    /// terminal-gateway: attaches terminals.
    Gateway,
}

/// One driver per environment kind.
pub type Drivers = Vec<Arc<dyn EnvironmentDriver>>;

/// The drivers for `KUBESEC_LABS_DRIVER` (`labs::app::LabsConfig::driver`). `fake`: a fake per
/// kind. `real`: `vcluster` and the `linux` driver configured for the role (W1, W2); where the
/// `linux` driver cannot run (no `/dev/kvm`), the fake stands in and its sessions are `simulated`.
/// The vcluster driver reads its configuration from the environment
/// ([`vcluster::VclusterConfig::from_env`]: the role's kubeconfig variable,
/// `KUBESEC_LABS_REGISTRY`, …).
pub fn build(driver: &str, role: Role) -> anyhow::Result<Drivers> {
    match driver {
        "fake" => Ok(vec![
            Arc::new(FakeDriver::new(EnvironmentKind::K8s, FAKE_CAPACITY)),
            Arc::new(FakeDriver::new(EnvironmentKind::Linux, FAKE_CAPACITY)),
        ]),
        "real" => {
            let config = vcluster::VclusterConfig::from_env(role)?;
            Ok(vec![
                Arc::new(vcluster::VclusterDriver::new(config)),
                // W2's `linux` driver takes this place.
                Arc::new(FakeDriver::new(EnvironmentKind::Linux, FAKE_CAPACITY)),
            ])
        }
        other => anyhow::bail!("unknown lab driver {other} (fake or real)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fake_has_both_kinds() {
        let drivers = build("fake", Role::Checker).unwrap();
        let kinds: Vec<_> = drivers.iter().map(|d| d.kind()).collect();
        assert_eq!(kinds, [EnvironmentKind::K8s, EnvironmentKind::Linux]);
        assert!(build("other", Role::Checker).is_err());
    }

    #[tokio::test]
    async fn a_missing_kubeconfig_is_an_error() {
        let missing = std::path::Path::new("/nonexistent/kubeconfig");
        assert!(client(missing).await.is_err());
    }
}
