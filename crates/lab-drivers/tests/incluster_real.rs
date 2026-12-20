//! The in-cluster credentials (D-174), from inside a pod on the lab cluster. Ignored by default,
//! and meaningful only there: the test binary is copied into a pod in `kubesec-lab-system` whose
//! ServiceAccount is a lab service's (`automountServiceAccountToken: true` on the pod; the
//! ServiceAccounts turn it off), with none of the services' kubeconfig variables set, and run with
//! `--ignored`. `KUBESEC_TEST_ROLE` names the service (orchestrator, checker or gateway).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use kube::Api;
use kube::api::PostParams;
use lab_drivers::k8s_openapi::api::authentication::v1::SelfSubjectReview;
use lab_drivers::vcluster::{VclusterConfig, VclusterDriver};
use lab_drivers::{Credentials, Role};
use labs::driver::EnvironmentDriver;

#[tokio::test]
#[ignore = "runs only in a pod on the lab cluster, under a lab service's ServiceAccount (D-174)"]
async fn a_pod_uses_its_service_account() {
    let (role, account) = match std::env::var("KUBESEC_TEST_ROLE").as_deref() {
        Ok("checker") => (Role::Checker, "lab-checker"),
        Ok("gateway") => (Role::Gateway, "terminal-gateway"),
        _ => (Role::Orchestrator, "lab-orchestrator"),
    };
    let credentials = Credentials::from_env(role).unwrap();
    assert_eq!(credentials, Credentials::InCluster);

    let client = lab_drivers::client(&credentials).await.unwrap();
    let review = Api::<SelfSubjectReview>::all(client)
        .create(&PostParams::default(), &SelfSubjectReview::default())
        .await
        .unwrap();
    let username = review
        .status
        .and_then(|s| s.user_info)
        .and_then(|u| u.username)
        .unwrap_or_default();
    println!("authenticated as {username}");
    assert_eq!(
        username,
        format!("system:serviceaccount:kubesec-lab-system:{account}")
    );

    // The driver, configured as the service would be, works with the same credentials.
    let driver = VclusterDriver::new(VclusterConfig::from_env(role).unwrap());
    let pools = driver.pools().await.unwrap();
    println!("the vcluster driver's pools: {pools:?}");
    assert!(!pools.is_empty());
}
