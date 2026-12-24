---
kind: lesson
course: TOFU-101
module: 2
slug: import-va-kubernetes-backend
locale: en
title: "State: import and the kubernetes backend"
summary: "Why state is needed, how to bring a hand-made object under management with the tofu import command or an import block without deleting it, and how to move the state from a local file into a Secret in the cluster."
duration: 25m
level: 2
goals:
  - "Explain how the state binds a resource in the configuration to an object in the cluster"
  - "Bring an existing object into the state with the tofu import command and with an import block"
  - "Read what tofu plan shows after an import"
  - "Configure the kubernetes backend and move local state with -migrate-state"
sources:
  - {title: "OpenTofu: State", url: "https://opentofu.org/docs/language/state/"}
  - {title: "OpenTofu: Command import", url: "https://opentofu.org/docs/cli/commands/import/"}
  - {title: "OpenTofu: Import (import block)", url: "https://opentofu.org/docs/language/import/"}
  - {title: "OpenTofu: Backend Configuration", url: "https://opentofu.org/docs/language/settings/backends/configuration/"}
  - {title: "OpenTofu: Backend Type kubernetes", url: "https://opentofu.org/docs/language/settings/backends/kubernetes/"}
  - {title: "OpenTofu: Command init (-migrate-state, -reconfigure, -force-copy)", url: "https://opentofu.org/docs/cli/commands/init/"}
  - {title: "OpenTofu: Command state list", url: "https://opentofu.org/docs/cli/commands/state/list/"}
  - {title: "OpenTofu: Sensitive Data in State", url: "https://opentofu.org/docs/language/state/sensitive-data/"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_config_map_v1, Import (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/config_map_v1.md"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_namespace_v1, Import (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/namespace_v1.md"}
  - {title: "Kubernetes: Server-Side Apply (field management)", url: "https://kubernetes.io/docs/reference/using-api/server-side-apply/"}
  - {title: "Kubernetes: Share a Cluster with Namespaces (deleting a namespace)", url: "https://kubernetes.io/docs/tasks/administer-cluster/namespaces/"}
relatedLabs: [tofu-import, tofu-kubernetes-backend]
lastChecked: 2026-12-23
toolVersions: [{tool: OpenTofu, version: "1.13.12"}, {tool: "hashicorp/kubernetes provider", version: "3.6.0"}, {tool: kubectl, version: "1.36.8"}]
---
## What you need to know first {#prerequisites}

`init`, `plan`, `apply` and `tofu state list` from the first lesson. In the examples the namespaces `s21-tofu-legacy` and `s21-tofu-state` already exist.

## Why state is needed {#state}

The state binds each resource of the configuration to one particular object in the cluster. By default it is in the file `terraform.tfstate` in the working directory. If a resource is not in the state, OpenTofu considers it not yet created — even if an object with that name exists in the cluster.

Let's see it. Someone created a ConfigMap by hand:

```terminal
$ kubectl -n s21-tofu-legacy create configmap flags --from-literal=beta=off
configmap/flags created
```

And we described it in `~/tofu/legacy/main.tf` (after the `terraform` and `provider` blocks) and want to add one more key:

```hcl title="main.tf"
resource "kubernetes_config_map_v1" "flags" {
  metadata {
    name      = "flags"
    namespace = "s21-tofu-legacy"
  }
  data = {
    beta   = "off"
    search = "on"
  }
}
```

```terminal
$ tofu plan | grep -E "will be|Plan:"
  # kubernetes_config_map_v1.flags will be created
Plan: 1 to add, 0 to change, 0 to destroy.
$ tofu apply -auto-approve
…
kubernetes_config_map_v1.flags: Creating...
╷
│ Error: configmaps "flags" already exists
│ 
│   with kubernetes_config_map_v1.flags,
│   on main.tf line 12, in resource "kubernetes_config_map_v1" "flags":
│   12: resource "kubernetes_config_map_v1" "flags" {
│ 
╵
```

Deleting the object and creating it again is not a solution: when a namespace is deleted, everything in it is deleted too. The right way is an import.

## The tofu import command {#import-command}

The syntax is `tofu import ADDRESS ID`. `ADDRESS` is the resource's address in the configuration, and `ID` is the object's identifier in the form the provider expects. The form of the ID depends on the resource type and is given in the “Import” section of the provider's documentation: for `kubernetes_config_map_v1` it is `namespace/name`, for `kubernetes_namespace_v1` it is the namespace's name itself.

```terminal
$ tofu import kubernetes_config_map_v1.flags s21-tofu-legacy/flags
kubernetes_config_map_v1.flags: Importing from ID "s21-tofu-legacy/flags"...
kubernetes_config_map_v1.flags: Import prepared!
  Prepared kubernetes_config_map_v1 for import
kubernetes_config_map_v1.flags: Refreshing state... [id=s21-tofu-legacy/flags]

Import successful!
…
$ tofu state list
kubernetes_config_map_v1.flags
```

An import changes only the state and does not touch the cluster. Now the plan shows an in-place update, not a creation:

```terminal
$ tofu plan
…
  # kubernetes_config_map_v1.flags will be updated in-place
  ~ resource "kubernetes_config_map_v1" "flags" {
      ~ data        = {
          + "search" = "on"
            # (1 unchanged element hidden)
        }
…
Plan: 0 to add, 1 to change, 0 to destroy.
…
$ tofu apply -auto-approve
…
Apply complete! Resources: 0 added, 1 changed, 0 destroyed.
```

You can tell that the object was not re-created from its `uid`: in the test environment it was `406ea596-8781-4817-b748-8e77919a1cc8` both before the import and after `apply`. And `managedFields` shows who wrote each field:

```terminal
$ kubectl -n s21-tofu-legacy get configmap flags -o jsonpath="{.metadata.managedFields[*].manager}"
kubectl-create HashiCorp
```

The key `beta` still belongs to `kubectl-create`, and the key `search`, which OpenTofu added, belongs to `HashiCorp`.

## The import block {#import-block}

The second way is to write the import in the configuration itself. `to` is the resource's address and `id` is the object's identifier:

```hcl title="limits.tf"
import {
  to = kubernetes_config_map_v1.limits
  id = "s21-tofu-legacy/limits"
}

resource "kubernetes_config_map_v1" "limits" {
  metadata {
    name      = "limits"
    namespace = "s21-tofu-legacy"
  }
  data = {
    rps = "100"
  }
}
```

The import is then done inside the usual `plan` and `apply`, so you see beforehand what will happen:

```terminal
$ tofu plan
…
  # kubernetes_config_map_v1.limits will be imported
  # (imported from "s21-tofu-legacy/limits")
…
Plan: 1 to import, 0 to add, 0 to change, 0 to destroy.
…
$ tofu apply -auto-approve
…
Apply complete! Resources: 1 imported, 0 added, 0 changed, 0 destroyed.
```

After a successful import the `import` block does nothing more: you may remove it or keep it as a record.

## Keeping the state in the cluster {#backend}

A local `terraform.tfstate` exists only in your directory. A backend defines where the state is stored; if nothing is configured, the `local` backend is used. The `kubernetes` backend stores the state in a Kubernetes Secret and uses a Lease object for locking. The Secret is named in the format `tfstate-{workspace}-{secret_suffix}`.

```hcl title="backend.tf"
terraform {
  backend "kubernetes" {
    secret_suffix = "legacy"
    namespace     = "s21-tofu-state"
  }
}
```

> [!NOTE] Connecting from a pod
> The backend connects to the cluster separately from the provider. In the test environment it took the kubeconfig file from the environment variable `KUBE_CONFIG_PATH`. When running in a pod, the backend's argument `in_cluster_config = true` is needed: according to the documentation the backend then uses a service account to access the cluster. [TEKSHIRISH] The lab terminal runs in a pod; connecting with `in_cluster_config` was not tested in this environment.

After the backend changes you must run `tofu init` again, otherwise:

```terminal
$ tofu plan
╷
│ Error: Backend initialization required, please run "tofu init"
│ 
│ Reason: Initial configuration of the requested backend "kubernetes"
…
```

`-migrate-state` copies the existing state to the new backend; `-force-copy` answers “yes” to the migration question (in an interactive terminal you can leave it out — OpenTofu asks you itself):

```terminal
$ tofu init -input=false -migrate-state -force-copy

Initializing the backend...

Successfully configured the backend "kubernetes"! OpenTofu will automatically
use this backend unless the backend configuration changes.
…
$ kubectl -n s21-tofu-state get secrets,leases
NAME                            TYPE     DATA   AGE
secret/tfstate-default-legacy   Opaque   1      0s

NAME                                                    HOLDER   AGE
lease.coordination.k8s.io/lock-tfstate-default-legacy            0s
$ tofu state list
kubernetes_config_map_v1.flags
kubernetes_config_map_v1.limits
$ tofu plan | tail -n 3

No changes. Your infrastructure matches the configuration.
```

The state has moved: the local `terraform.tfstate` is now empty (0 bytes), and the old copy is in `terraform.tfstate.backup`. OpenTofu itself wrote the Secret:

```terminal
$ kubectl -n s21-tofu-state get secret tfstate-default-legacy -o jsonpath="{.metadata.managedFields[*].manager} {.type}"
OpenTofu Opaque
```

> [!SECURITY] The state Secret
> The state holds all attributes of the resources, sensitive values included. Anyone who can read Secrets in the namespace of the state Secret can read it too. This backend is limited by Kubernetes' maximum Secret size of 1MB.

## Common mistakes {#common-mistakes}

- **Deleting and re-creating instead of importing.** Everything that depends on the object is lost with it.
- **A wrong ID.** For namespaced resources it is `namespace/name`; for a namespace itself, only the name.
- **Importing without a resource block.** Write the `resource` block first, then import.
- **Importing one object twice.** A repeated `tofu import` stopped in the test environment with `Error: Resource already managed by OpenTofu`; do not import one object to two different addresses.
- **Adding a label with `kubectl label`.** The value appears, but OpenTofu did not write it.
- **Forgetting `tofu init` after adding the backend block**, or using `-reconfigure` without moving the state: it does not migrate the existing state.

## Recap {#recap}

- The state binds a resource to an object; OpenTofu tries to create an object that is not in the state.
- `tofu import ADDRESS ID` or `import { to, id }` brings an existing object into the state without deleting it.
- After an import, `tofu plan` shows the difference as “update in-place”.
- `backend "kubernetes"` stores the state in the Secret `tfstate-{workspace}-{secret_suffix}`; to move it, use `tofu init -migrate-state`.

::lab{id=tofu-import}

::lab{id=tofu-kubernetes-backend}
