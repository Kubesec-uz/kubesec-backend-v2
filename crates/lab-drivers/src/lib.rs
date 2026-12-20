//! The real environment drivers (step 13 contract, D-119, D-125), apart from `labs` so that
//! core-api and the worker never compile a cluster client: `vcluster` for `k8s` labs (W1) and the
//! `linux` driver, KubeVirt (W2's choice from the docs, D-166). lab-orchestrator, lab-checker and terminal-gateway
//! build their drivers here, each with its own credentials.
#![forbid(unsafe_code)]

use std::sync::Arc;

use labs::driver::EnvironmentDriver;
use labs::fake::FakeDriver;
use labs::template::EnvironmentKind;

mod apply;
pub mod linux;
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
/// kind. `real`: `vcluster` and the `linux` driver configured for the role (W1, W2); the `linux`
/// driver is KubeVirt with `KUBESEC_LABS_LINUX_DRIVER=kubevirt` (a lab host with KubeVirt), the fake
/// otherwise, whose sessions are `simulated` ([`linux::driver`]). Both read their configuration
/// from the environment ([`vcluster::VclusterConfig::from_env`]: the role's kubeconfig variable,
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
                linux::driver(role)?,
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

    /// A kubeconfig as kubesec-deploy's `sa_kubeconfig` writes it (D-170): the token in `token`
    /// beside it, named by a relative `tokenFile`. Returns the kubeconfig's path.
    fn service_files(server: &str, token: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kubesec-token-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("token"), token).unwrap();
        let kubeconfig = format!(
            "apiVersion: v1\nkind: Config\n\
             clusters:\n- name: lab\n  cluster: {{ server: \"{server}\" }}\n\
             users:\n- name: lab-checker\n  user: {{ tokenFile: token }}\n\
             contexts:\n- name: lab-checker@lab\n  context: {{ cluster: lab, user: lab-checker }}\n\
             current-context: lab-checker@lab\n"
        );
        std::fs::write(dir.join("kubeconfig"), kubeconfig).unwrap();
        dir.join("kubeconfig")
    }

    /// A stand-in API server on localhost: answers every request with `ok` and hands the test the
    /// request's Authorization header.
    async fn api_server() -> (String, tokio::sync::mpsc::UnboundedReceiver<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (headers, received) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let headers = headers.clone();
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        if stream.read(&mut byte).await.unwrap_or(0) == 0 {
                            return;
                        }
                        head.push(byte[0]);
                    }
                    let head = String::from_utf8_lossy(&head).into_owned();
                    let authorization = head
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.eq_ignore_ascii_case("authorization")
                                .then(|| value.trim().to_owned())
                        })
                        .unwrap_or_default();
                    let _ = headers.send(authorization);
                    let response = "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: 2\r\n\
                                    connection: close\r\n\r\nok";
                    let _ = stream.write_all(response.as_bytes()).await;
                });
            }
        });
        (url, received)
    }

    async fn livez(client: &kube::Client) -> kube::Result<String> {
        client
            .request_text(http::Request::get("/livez").body(Vec::new()).unwrap())
            .await
    }

    #[tokio::test]
    async fn the_token_is_read_from_the_file_beside_the_kubeconfig() {
        let (server, mut headers) = api_server().await;
        let kubeconfig = service_files(&server, "token-one");
        let client = client(&kubeconfig).await.unwrap();
        assert_eq!(livez(&client).await.unwrap(), "ok");
        assert_eq!(headers.recv().await.unwrap(), "Bearer token-one");
        std::fs::remove_dir_all(kubeconfig.parent().unwrap()).unwrap();
    }

    /// Why `sa_token` writes no newline: kube-client sends the file's content as it is, and a
    /// header value cannot hold one.
    #[tokio::test]
    async fn a_token_file_ending_in_a_newline_is_refused() {
        let (server, _headers) = api_server().await;
        let kubeconfig = service_files(&server, "token-one\n");
        let error = match client(&kubeconfig).await {
            Ok(client) => livez(&client).await.unwrap_err().to_string(),
            Err(error) => error.to_string(),
        };
        assert!(error.to_lowercase().contains("bearer"), "{error}");
        std::fs::remove_dir_all(kubeconfig.parent().unwrap()).unwrap();
    }

    /// What lets `make lab-tokens` renew a running service's token (D-170): kube-client re-reads
    /// the token file once its copy is 50 seconds old, so a token renamed into place is used from
    /// the first request after that. Waits 51 seconds.
    #[tokio::test]
    #[ignore = "waits 51 s for kube-client to read the token file again"]
    async fn a_renewed_token_file_is_used_within_a_minute() {
        let (server, mut headers) = api_server().await;
        let kubeconfig = service_files(&server, "token-one");
        let dir = kubeconfig.parent().unwrap().to_owned();
        let client = client(&kubeconfig).await.unwrap();
        livez(&client).await.unwrap();
        assert_eq!(headers.recv().await.unwrap(), "Bearer token-one");

        std::fs::write(dir.join("token.tmp"), "token-two").unwrap();
        std::fs::rename(dir.join("token.tmp"), dir.join("token")).unwrap();
        livez(&client).await.unwrap();
        assert_eq!(
            headers.recv().await.unwrap(),
            "Bearer token-one",
            "kept for up to 50 s"
        );

        tokio::time::sleep(std::time::Duration::from_secs(51)).await;
        livez(&client).await.unwrap();
        assert_eq!(headers.recv().await.unwrap(), "Bearer token-two");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
