---
kind: lesson
course: TOFU-101
module: 3
slug: modullar-va-xatolarni-topish
locale: en
title: "Modules and finding errors"
summary: "How to collect repeated resources into a local module, call it several times with for_each, and find the faults of a broken configuration step by step with tofu init, tofu validate and kubectl."
duration: 30m
level: 3
goals:
  - "Write a module split into the files variables.tf, main.tf and outputs.tf"
  - "Call a module with a module block, give it values and read its result (output)"
  - "Use one module in several instances with for_each"
  - "Find the cause of an error from the stage where it appears (init, validate, apply, run time)"
sources:
  - {title: "OpenTofu: Modules (module blocks)", url: "https://opentofu.org/docs/language/modules/syntax/"}
  - {title: "OpenTofu: Standard Module Structure", url: "https://opentofu.org/docs/language/modules/develop/structure/"}
  - {title: "OpenTofu: The for_each Meta-Argument", url: "https://opentofu.org/docs/language/meta-arguments/for_each/"}
  - {title: "OpenTofu: Output Values", url: "https://opentofu.org/docs/language/values/outputs/"}
  - {title: "OpenTofu: Command init", url: "https://opentofu.org/docs/cli/commands/init/"}
  - {title: "OpenTofu: Command validate", url: "https://opentofu.org/docs/cli/commands/validate/"}
  - {title: "OpenTofu: Provider Requirements", url: "https://opentofu.org/docs/language/providers/requirements/"}
  - {title: "OpenTofu: Version Constraints", url: "https://opentofu.org/docs/language/expressions/version-constraints/"}
  - {title: "OpenTofu: CLI Configuration File (provider_installation)", url: "https://opentofu.org/docs/cli/config/config-file/"}
relatedLabs: [tofu-module, tofu-fix-broken]
lastChecked: 2026-12-23
toolVersions: [{tool: OpenTofu, version: "1.13.12"}, {tool: "hashicorp/kubernetes provider", version: "3.6.0"}, {tool: "hashicorp/random provider", version: "3.9.1"}, {tool: kubectl, version: "1.36.8"}]
---
## What you need to know first {#prerequisites}

Variables and `for_each` (the second lesson), a Deployment with a Service (the fourth lesson). In the examples the namespace `s21-tofu-mod` already exists.

## What a module is {#what-is-a-module}

A module is a set of resources that are used together. In fact you have worked inside a module all along: the directory where `tofu` is run is called the root module. The root module can call a module in another directory; the called module is a child module.

A module's boundary has three parts:

- **input** — `variable` blocks (usually in `variables.tf`);
- **resources** — in `main.tf`;
- **output** — `output` blocks (in `outputs.tf`).

The resources inside a module are encapsulated: the caller cannot access their attributes directly, only through an `output`.

## Worked example: the worker module {#example-module}

Each background worker needs a ServiceAccount and a ConfigMap with its settings. We collect this into the module `~/tofu/modules/worker`.

```hcl title="modules/worker/variables.tf"
variable "name" {
  type        = string
  description = "Ishchi nomi: ServiceAccount shu nom bilan, sozlamalar <name>-config ConfigMap'ida"
}

variable "namespace" {
  type = string
}

variable "schedule" {
  type    = string
  default = "hourly"
}
```

```hcl title="modules/worker/main.tf"
resource "kubernetes_service_account_v1" "worker" {
  metadata {
    name      = var.name
    namespace = var.namespace
  }
}

resource "kubernetes_config_map_v1" "config" {
  metadata {
    name      = "${var.name}-config"
    namespace = var.namespace
  }
  data = {
    schedule        = var.schedule
    service_account = kubernetes_service_account_v1.worker.metadata[0].name
  }
}
```

```hcl title="modules/worker/outputs.tf"
output "config_map" {
  value = kubernetes_config_map_v1.config.metadata[0].name
}
```

No name is hard-coded in the module: everything is built from `var.name`. Otherwise objects with the same names would collide when the module is called a second time.

The root module (`~/tofu/platform/main.tf`, after the `terraform` and `provider` blocks) calls the module with a `module` block. `source` is mandatory; the other arguments correspond to the module's variables:

```hcl title="platform/main.tf"
module "worker" {
  source   = "../modules/worker"
  for_each = toset(["mail", "report"])

  name      = each.key
  namespace = "s21-tofu-mod"
}

output "configs" {
  value = { for k, m in module.worker : k => m.config_map }
}
```

After a `module` block is added, removed or modified, you must run `tofu init` again:

```terminal
$ tofu init -input=false

Initializing the backend...
Initializing modules...
- worker in ../modules/worker

Initializing provider plugins...
- Finding hashicorp/kubernetes versions matching "3.6.0"...
- Installing hashicorp/kubernetes v3.6.0...
…
$ tofu plan | grep -E "will be|Plan:"
  # module.worker["mail"].kubernetes_config_map_v1.config will be created
  # module.worker["mail"].kubernetes_service_account_v1.worker will be created
  # module.worker["report"].kubernetes_config_map_v1.config will be created
  # module.worker["report"].kubernetes_service_account_v1.worker will be created
Plan: 4 to add, 0 to change, 0 to destroy.
$ tofu apply -auto-approve
…
Apply complete! Resources: 4 added, 0 changed, 0 destroyed.

Outputs:

configs = {
  "mail" = "mail-config"
  "report" = "report-config"
}
$ kubectl -n s21-tofu-mod get configmap mail-config -o jsonpath="{.data}"
{"schedule":"hourly","service_account":"mail"}
```

A list of two items gave four objects. The addresses have the form `module.worker["mail"].…`: first the module instance, then the resource inside it.

It also works without `for_each`: write two separate blocks (`module "mail" { … }`, `module "report" { … }`) and give each its `name`. But the addresses change when you switch from one way to the other. In the test environment, switching from `module.mail` to `module.worker["mail"]` made the plan `4 to add, 4 to destroy`, and `apply` stopped with the error `serviceaccounts "mail" already exists`. Choose the way at the start.

## At which stage an error appears {#stages}

A broken configuration usually has several faults, and they show up one after another: you do not see the second until you fix the first.

| Stage | What is checked | Tool |
|---|---|---|
| 1. Installation | provider versions, modules | `tofu init` |
| 2. Configuration | syntax, references, argument names and types | `tofu validate` |
| 3. Apply | whether the API server accepts the object | `tofu apply` |
| 4. Run time | whether the application really answers | `kubectl` |

### Stage 1: init {#stage-init}

In `~/tofu/broken/main.tf` the `random` provider is required with `version = "~> 3.5.0"`:

```terminal
$ tofu init -input=false
…
- Finding hashicorp/random versions matching "~> 3.5.0"...
- Finding hashicorp/kubernetes versions matching "3.6.0"...
- Installing hashicorp/kubernetes v3.6.0...
- Installed hashicorp/kubernetes v3.6.0 (unauthenticated)
╷
│ Error: Failed to resolve provider packages
│ 
│ Could not resolve provider hashicorp/random: no available releases match
│ the given constraints ~> 3.5.0
╵
```

`~>` allows only the rightmost version component to increment: `~> 3.5.0` accepts 3.5.x versions, but not 3.6 or later. A lab has no internet and providers come only from the mirror, so look at what it holds:

```terminal
$ ls /usr/local/share/tofu/providers/registry.opentofu.org/hashicorp/random
3.9.1.json
index.json
terraform-provider-random_3.9.1_linux_amd64.zip
```

After the constraint was changed to fit the version in the mirror (`"~> 3.9"` or exactly `"3.9.1"`), `tofu init` succeeded. `tofu providers` shows which providers the configuration requires.

### Stage 2: validate {#stage-validate}

`tofu validate` checks the configuration's syntax and internal consistency; it does not access the cluster, but it requires an initialized directory.

```terminal
$ tofu validate
╷
│ Error: Reference to undeclared resource
│ 
│   on main.tf line 24, in resource "kubernetes_config_map_v1" "notes":
│   24:     name      = "notes-${random_string.sufix.result}"
│ 
│ There is no managed resource "random_string" "sufix" definition in the root
│ module.
╵
```

The message names the file, the line and the cause: the resource is declared as `suffix`, and the reference says `sufix`. Mistakes in a module call show up here too. When the required argument `namespace` was left out, we got `Error: Missing required argument` (“The argument "namespace" is required, but no definition was found.”), and when an argument `colour` that the module does not have was passed, `Error: Unsupported argument`.

### Stages 3 and 4: apply and run time {#stage-runtime}

A `tofu apply` without errors does not mean the application works. Remember the example in the fourth lesson: the Service selector did not match the pod labels, the EndpointSlice was empty and the request was refused. You find such a fault only by checking the result: send a request from a pod, look at `kubectl get endpointslices`, `kubectl get pods --show-labels` and `kubectl describe`, then fix the cause **in the configuration** and run `apply` again.

## Common mistakes {#common-mistakes}

- **Forgetting `tofu init` after adding a module.** `tofu plan` says `Error: Module not installed`.
- **Hard-coding a name inside the module.** The second instance collides with the first.
- **Calling the module for one value only** and creating the second by hand.
- **Fixing the first fault and stopping.** After each fix, go through the whole chain `init` → `validate` → `apply` → check the result.
- **Requiring a version the mirror does not have.** A lab cannot reach the registry.

## Recap {#recap}

- A module = variables + resources + outputs; a `module` block gives `source` and the values.
- With `for_each` one `module` block creates several instances; the address is `module.NAME["key"]`.
- When a `module` block changes, `tofu init` is needed again.
- Faults show up stage by stage: `init` (versions), `validate` (references and arguments), `apply` (the API), then run time (`kubectl`).

::lab{id=tofu-module}

::lab{id=tofu-fix-broken}
