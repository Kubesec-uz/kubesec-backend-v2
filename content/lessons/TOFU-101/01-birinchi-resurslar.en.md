---
kind: lesson
course: TOFU-101
module: 1
slug: birinchi-resurslar
locale: en
title: "First resources: init, plan, apply"
summary: "What an OpenTofu configuration is made of, what tofu init, plan and apply do, how to read an existing cluster object with a data source, and where to see who created a resource."
duration: 20m
level: 1
goals:
  - "Explain what the terraform, provider, resource and data blocks are for"
  - "Use tofu init, tofu plan and tofu apply in the right order"
  - "Use a value of one resource in another resource and in a data source"
  - "Read the state list and an object's managedFields entry"
sources:
  - {title: "OpenTofu: Command init", url: "https://opentofu.org/docs/cli/commands/init/"}
  - {title: "OpenTofu: Command plan", url: "https://opentofu.org/docs/cli/commands/plan/"}
  - {title: "OpenTofu: Command apply", url: "https://opentofu.org/docs/cli/commands/apply/"}
  - {title: "OpenTofu: Command destroy", url: "https://opentofu.org/docs/cli/commands/destroy/"}
  - {title: "OpenTofu: Provider Requirements", url: "https://opentofu.org/docs/language/providers/requirements/"}
  - {title: "OpenTofu: Data Sources", url: "https://opentofu.org/docs/language/data-sources/"}
  - {title: "OpenTofu: Resource Behavior (dependencies)", url: "https://opentofu.org/docs/language/resources/behavior/"}
  - {title: "OpenTofu: State", url: "https://opentofu.org/docs/language/state/"}
  - {title: "OpenTofu: CLI Configuration File (provider_installation)", url: "https://opentofu.org/docs/cli/config/config-file/"}
  - {title: "hashicorp/kubernetes 3.6.0 provider: overview (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/index.md"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_config_map_v1 (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/config_map_v1.md"}
  - {title: "Kubernetes: Server-Side Apply (field management)", url: "https://kubernetes.io/docs/reference/using-api/server-side-apply/"}
relatedLabs: [tofu-first-apply]
lastChecked: 2026-12-23
toolVersions: [{tool: OpenTofu, version: "1.13.12"}, {tool: "hashicorp/kubernetes provider", version: "3.6.0"}, {tool: kubectl, version: "1.36.8"}]
---
## What you need to know first {#prerequisites}

It is enough to know `kubectl get` and `kubectl create`, and what a namespace and a ConfigMap are. You don't need any experience with OpenTofu.

## What OpenTofu does {#what-it-does}

With OpenTofu you describe the result you want in files, and OpenTofu compares it with what is really in the cluster and removes the difference. The work has three steps:

1. `tofu init` prepares the working directory: it finds and installs the provider plugins you need. It is safe to run this command several times.
2. `tofu plan` reads the current state of the existing objects, compares it with the configuration and proposes a list of changes. It changes nothing itself.
3. `tofu apply` makes a plan, asks you to approve it and carries out the changes.

OpenTofu remembers which objects it created in the state. By default this is the file `terraform.tfstate` in the working directory.

## Configuration blocks {#blocks}

`.tf` files are made of blocks:

| Block | Purpose |
|---|---|
| `terraform { required_providers { … } }` | Which provider is needed, from where (`source`) and in which version |
| `provider "kubernetes" {}` | The provider's settings (how to connect to the cluster) |
| `resource "TYPE" "NAME" { … }` | An object that OpenTofu creates and manages |
| `data "TYPE" "NAME" { … }` | Only reads an existing object |

`source = "hashicorp/kubernetes"` names no host, so `registry.opentofu.org` is used.

> [!NOTE] How the provider connects in a lab
> The Kubernetes provider detects that it runs inside a cluster from the environment variables `KUBERNETES_SERVICE_HOST` and `KUBERNETES_SERVICE_PORT`, and then the provider block needs no arguments. The lab terminal runs in a pod, so `provider "kubernetes" {}` should be enough there. [TEKSHIRISH] The commands of this lesson were run in a test environment connected through a kubeconfig file, not in a pod.

## Worked example: creating a namespace {#example-namespace}

Create the file `main.tf` in the directory `~/tofu/demo`:

```hcl title="main.tf"
terraform {
  required_providers {
    kubernetes = {
      source  = "hashicorp/kubernetes"
      version = "3.6.0"
    }
  }
}

provider "kubernetes" {}

resource "kubernetes_namespace_v1" "demo" {
  metadata {
    name = "s21-tofu-demo"
  }
}
```

First `tofu init`:

```terminal
$ tofu init

Initializing the backend...

Initializing provider plugins...
- Finding hashicorp/kubernetes versions matching "3.6.0"...
- Installing hashicorp/kubernetes v3.6.0...
- Installed hashicorp/kubernetes v3.6.0 (unauthenticated)

OpenTofu has created a lock file .terraform.lock.hcl to record the provider
selections it made above. Include this file in your version control repository
so that OpenTofu can guarantee to make the same selections by default when
you run "tofu init" in the future.
…
OpenTofu has been successfully initialized!
…
```

A lab has no internet: providers are installed from a mirror inside the image (`/usr/local/share/tofu/providers`). That is why the test environment printed `(unauthenticated)` and the warning about the lock file, `Warning: Incomplete lock file information for providers`. Neither is an error; init finishes successfully.

Now the plan:

```terminal
$ tofu plan

OpenTofu used the selected providers to generate the following execution
plan. Resource actions are indicated with the following symbols:
  + create

OpenTofu will perform the following actions:

  # kubernetes_namespace_v1.demo will be created
  + resource "kubernetes_namespace_v1" "demo" {
      + id                               = (known after apply)
      + wait_for_default_service_account = false

      + metadata {
          + generation       = (known after apply)
          + name             = "s21-tofu-demo"
          + resource_version = (known after apply)
          + uid              = (known after apply)
        }
    }

Plan: 1 to add, 0 to change, 0 to destroy.
…
```

The `+` sign means a new object, and `(known after apply)` means the value will be known only after the object is created. `tofu apply` shows the same plan again and asks `Enter a value:` — only the answer `yes` is accepted. With the `-auto-approve` flag it does not ask.

```terminal
$ tofu apply -auto-approve
…
kubernetes_namespace_v1.demo: Creating...
kubernetes_namespace_v1.demo: Creation complete after 0s [id=s21-tofu-demo]

Apply complete! Resources: 1 added, 0 changed, 0 destroyed.
$ tofu plan
kubernetes_namespace_v1.demo: Refreshing state... [id=s21-tofu-demo]

No changes. Your infrastructure matches the configuration.
```

The second `tofu plan` proposes nothing: the cluster matches the configuration.

## Reading an existing object: a data source {#data-source}

Suppose the cluster has a ConfigMap named `release` in the namespace `s21-tofu-src`, and its key `version` holds `2.4.1`. We copy this value into a ConfigMap that we create ourselves. Add this to the end of `main.tf`:

```hcl title="main.tf"
data "kubernetes_config_map_v1" "release" {
  metadata {
    name      = "release"
    namespace = "s21-tofu-src"
  }
}

resource "kubernetes_config_map_v1" "info" {
  metadata {
    name      = "info"
    namespace = kubernetes_namespace_v1.demo.metadata[0].name
  }
  data = {
    owner   = "platform"
    version = data.kubernetes_config_map_v1.release.data.version
  }
}
```

There are two kinds of reference here. `kubernetes_namespace_v1.demo.metadata[0].name` takes a value of another resource, and this is how OpenTofu knows that the namespace must be created before the ConfigMap. `data.kubernetes_config_map_v1.release.data.version` is a value read from the cluster: a data block only reads the object and does not change it.

```terminal
$ tofu apply -auto-approve
data.kubernetes_config_map_v1.release: Reading...
kubernetes_namespace_v1.demo: Refreshing state... [id=s21-tofu-demo]
data.kubernetes_config_map_v1.release: Read complete after 0s [id=s21-tofu-src/release]
…
  # kubernetes_config_map_v1.info will be created
  + resource "kubernetes_config_map_v1" "info" {
      + data = {
          + "owner"   = "platform"
          + "version" = "2.4.1"
        }
…
Plan: 1 to add, 0 to change, 0 to destroy.
kubernetes_config_map_v1.info: Creating...
kubernetes_config_map_v1.info: Creation complete after 0s [id=s21-tofu-demo/info]

Apply complete! Resources: 1 added, 0 changed, 0 destroyed.
$ kubectl -n s21-tofu-demo get configmap info -o jsonpath="{.data}"
{"owner":"platform","version":"2.4.1"}
$ tofu state list
data.kubernetes_config_map_v1.release
kubernetes_config_map_v1.info
kubernetes_namespace_v1.demo
```

## Who wrote the object {#managed-fields}

In each object's `metadata.managedFields` the Kubernetes API server records which client (manager) set which field. In the test environment the ConfigMap that OpenTofu created looked like this:

```terminal
$ kubectl -n s21-tofu-demo get configmap info -o jsonpath="{.metadata.managedFields[*].manager}"
HashiCorp
```

An object created with `kubectl create` has `kubectl-create` here. The labs' check looks not only at whether the object exists but also at whether OpenTofu wrote it, so creating the same object with `kubectl` does not solve the task. [TEKSHIRISH] The check's result cannot be seen in this environment; this is what the lab's description says.

## Cleaning up {#destroy}

`tofu destroy` deletes all objects that this configuration manages (it is a short name for `tofu apply -destroy`):

```terminal
$ tofu destroy -auto-approve
…
Plan: 0 to add, 0 to change, 2 to destroy.
kubernetes_config_map_v1.info: Destroying... [id=s21-tofu-demo/info]
kubernetes_config_map_v1.info: Destruction complete after 0s
kubernetes_namespace_v1.demo: Destroying... [id=s21-tofu-demo]
kubernetes_namespace_v1.demo: Destruction complete after 6s

Destroy complete! Resources: 2 destroyed.
```

The ConfigMap `release`, which was read through the data source, is not deleted: OpenTofu does not manage it.

## Common mistakes {#common-mistakes}

- **`tofu plan` without `tofu init`.** The test environment printed `Error: Inconsistent dependency lock file`, and the message itself said to run `tofu init`.
- **Creating the object with `kubectl`.** It does not get into the state, and `managedFields` does not show OpenTofu.
- **Typing the namespace name by hand in two places.** A reference to the resource (`kubernetes_namespace_v1.demo.metadata[0].name`) guarantees both the order and the same name.
- **Deleting or hand-editing `terraform.tfstate`.** Without the state OpenTofu does not recognize the objects it created.

## Recap {#recap}

- `init` installs providers, `plan` shows the difference, `apply` carries it out, `destroy` deletes.
- `resource` manages an object, `data` only reads one.
- References between resources set the order of creation.
- The state (`tofu state list`) shows what OpenTofu manages, and `managedFields` shows who wrote a field.

::lab{id=tofu-first-apply}
