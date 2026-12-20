//! Server-side apply of the drivers' plain JSON objects (vcluster and KubeVirt alike), with the
//! errors they share.

use std::time::Duration;

use k8s_openapi::api::authentication::v1::SelfSubjectReview;
use kube::api::{
    Api, ApiResource, DynamicObject, GroupVersionKind, Patch, PatchParams, PostParams,
};
use serde_json::Value;

use labs::driver::{DriverError, LabErrorCode};

/// The field manager of every apply.
pub const MANAGER: &str = "kubesec-lab-orchestrator";
/// The label that tells the drivers' namespaces apart: `vcluster` or `kubevirt`. vcluster
/// namespaces made before it have none, so the vcluster driver lists every environment namespace
/// but KubeVirt's.
pub const DRIVER_LABEL: &str = "kubesec.dev/lab-driver";
/// Attempts per object while caches catch up with a new namespace (300 ms apart).
const APPLY_ATTEMPTS: u32 = 10;

/// An error the orchestrator retries (`DriverError::Other`).
pub fn other(error: impl Into<anyhow::Error>) -> DriverError {
    DriverError::Other(error.into())
}

/// An error with the session's code.
pub fn failed(code: LabErrorCode, message: impl std::fmt::Display) -> DriverError {
    DriverError::Failed {
        code,
        message: message.to_string(),
    }
}

/// Whether the API server answered 404.
pub fn is_not_found(error: &kube::Error) -> bool {
    matches!(error, kube::Error::Api(status) if status.code == 404)
}

/// The user a client authenticates as (a SelfSubjectReview, which every authenticated user may
/// create through the default `system:basic-user` role), for the orchestrator's own RoleBinding.
pub async fn username(client: kube::Client) -> Result<String, DriverError> {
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
}

/// The API resource of an object to apply, from its `apiVersion` and `kind`, and whether it is
/// namespaced.
pub fn resource_of(object: &Value) -> Result<(ApiResource, bool), DriverError> {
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
        "VirtualMachineInstance" => ("virtualmachineinstances", true),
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

/// Applies `object` (server-side apply, [`MANAGER`], forced).
pub async fn apply(client: &kube::Client, object: &Value) -> Result<(), DriverError> {
    let (resource, namespaced) = resource_of(object)?;
    let name = object["metadata"]["name"].as_str().unwrap_or_default();
    let api: Api<DynamicObject> = if namespaced {
        let namespace = object["metadata"]["namespace"].as_str().unwrap_or_default();
        Api::namespaced_with(client.clone(), namespace, &resource)
    } else {
        Api::all_with(client.clone(), &resource)
    };
    let params = PatchParams::apply(MANAGER).force();
    let mut attempt = 1;
    loop {
        match api.patch(name, &params, &Patch::Apply(object)).await {
            Ok(_) => return Ok(()),
            // Right after the namespace and the orchestrator's RoleBinding are created, the API
            // server's RBAC and admission caches may not know them yet (403, 404, 422).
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_machine_is_a_namespaced_kubevirt_resource() {
        let vmi = json!({"apiVersion": "kubevirt.io/v1", "kind": "VirtualMachineInstance"});
        let (resource, namespaced) = resource_of(&vmi).unwrap();
        assert_eq!(
            (resource.group.as_str(), resource.version.as_str()),
            ("kubevirt.io", "v1")
        );
        assert_eq!(resource.plural, "virtualmachineinstances");
        assert!(namespaced);
        assert!(resource_of(&json!({"apiVersion": "v1", "kind": "Node"})).is_err());
    }
}
