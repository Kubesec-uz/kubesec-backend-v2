---
kind: lesson
course: TOFU-101
module: 1
slug: ozgaruvchilar-va-for-each
locale: en
title: "Variables and for_each"
summary: "How to declare an input variable, give it a value with -var, a tfvars file or TF_VAR_, which source wins, and how for_each creates several resources from one block."
duration: 20m
level: 1
goals:
  - "Declare a type and a default value in a variable block"
  - "Give a value with -var, terraform.tfvars, *.auto.tfvars and TF_VAR_, and say which one wins"
  - "Create a resource for each element of a map or a set with for_each"
  - "Use each.key, each.value and the address of a resource instance (RESOURCE[\"key\"])"
sources:
  - {title: "OpenTofu: Input Variables", url: "https://opentofu.org/docs/language/values/variables/"}
  - {title: "OpenTofu: The for_each Meta-Argument", url: "https://opentofu.org/docs/language/meta-arguments/for_each/"}
  - {title: "OpenTofu: Command plan (-var, -var-file, -input)", url: "https://opentofu.org/docs/cli/commands/plan/"}
  - {title: "OpenTofu: Command apply", url: "https://opentofu.org/docs/cli/commands/apply/"}
  - {title: "OpenTofu: Output Values", url: "https://opentofu.org/docs/language/values/outputs/"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_config_map_v1 (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/config_map_v1.md"}
relatedLabs: [tofu-variables, tofu-for-each]
lastChecked: 2026-12-23
toolVersions: [{tool: OpenTofu, version: "1.13.12"}, {tool: "hashicorp/kubernetes provider", version: "3.6.0"}, {tool: kubectl, version: "1.36.8"}]
---
## What you need to know first {#prerequisites}

The commands `tofu init`, `tofu plan`, `tofu apply` and the `resource` block from the previous lesson. In the examples the namespace `s21-tofu-vars` already exists (`kubectl create namespace s21-tofu-vars`), each directory has the `terraform` and `provider "kubernetes" {}` blocks, and `tofu init` has been run.

## An input variable {#variables}

A variable lets you give the configuration a value from outside without changing the configuration. You declare it in a `variable` block and use it as `var.NAME`:

```hcl title="main.tf"
variable "log_level" {
  type        = string
  description = "Ilovaning log darajasi"
}

variable "max_connections" {
  type    = number
  default = 50
}

resource "kubernetes_config_map_v1" "settings" {
  metadata {
    name      = "settings"
    namespace = "s21-tofu-vars"
  }
  data = {
    LOG_LEVEL       = var.log_level
    MAX_CONNECTIONS = var.max_connections
  }
}
```

A variable with a `default` is optional. `log_level` has no `default`, so you must give it a value. If `type` is not set, a value of any type is accepted.

What happens if no value is given? The `-input=false` flag stops OpenTofu from asking questions, so the error shows at once:

```terminal
$ tofu plan -input=false
╷
│ Error: No value for required variable
│ 
│   on main.tf line 12:
│   12: variable "log_level" {
│ 
│ The root module input variable "log_level" is not set, and has no default
│ value. Use a -var or -var-file command line argument to provide a value for
│ this variable.
╵
```

## Three ways to give a value {#assigning}

**1. The `-var` flag** — for a single variable, on the command line:

```terminal
$ tofu apply -auto-approve -var "log_level=debug"
…
Apply complete! Resources: 1 added, 0 changed, 0 destroyed.
$ kubectl -n s21-tofu-vars get configmap settings -o jsonpath="{.data}"
{"LOG_LEVEL":"debug","MAX_CONNECTIONS":"50"}
```

**2. A tfvars file.** A file named `terraform.tfvars` and files whose names end in `.auto.tfvars` are read automatically; a file with another name is passed with `-var-file`.

```hcl title="terraform.tfvars"
log_level       = "info"
max_connections = 80
```

```terminal
$ tofu apply -auto-approve
…
  ~ resource "kubernetes_config_map_v1" "settings" {
      ~ data        = {
          ~ "LOG_LEVEL"       = "debug" -> "info"
          ~ "MAX_CONNECTIONS" = "50" -> "80"
        }
…
Apply complete! Resources: 0 added, 1 changed, 0 destroyed.
```

The `~` sign means the object is changed in place, without being re-created.

**3. An environment variable** — its name is `TF_VAR_` followed by the variable's name, for example `TF_VAR_log_level`.

## Which value wins {#precedence}

OpenTofu reads the sources in this order, and a later one takes precedence over an earlier one:

1. environment variables (`TF_VAR_…`);
2. `terraform.tfvars`;
3. `terraform.tfvars.json`;
4. `*.auto.tfvars` and `*.auto.tfvars.json` (in the order of the file names);
5. `-var` and `-var-file` on the command line.

Let's check. `terraform.tfvars` holds `info`:

```terminal
$ TF_VAR_log_level=warn tofu plan | tail -n 4
kubernetes_config_map_v1.settings: Refreshing state... [id=s21-tofu-vars/settings]

No changes. Your infrastructure matches the configuration.
$ TF_VAR_log_level=warn tofu plan -var "log_level=error" | grep LOG_LEVEL
          ~ "LOG_LEVEL"       = "info" -> "error"
```

In the first command the file won over the environment variable (no changes); in the second, `-var` won over everything.

A value of the wrong type does not get as far as a plan:

```terminal
$ tofu plan -var "log_level=debug" -var "max_connections=ko`p"
…
│ Error: Invalid value for input variable
…
│ Unsuitable value for var.max_connections set using
│ -var="max_connections=...": a number is required.
```

## for_each: one block, several resources {#for-each}

When `for_each` is given a map or a set of strings, OpenTofu creates a separate instance for each element. Inside the block, `each.key` is the map key (or the set member) and `each.value` is the map value.

In the directory `~/tofu/queues` the list of queues is in a tfvars file:

```hcl title="queues.auto.tfvars"
# Navbat nomi = bir vaqtda ishlaydigan ishchilar soni
queues = {
  mail    = "2"
  reports = "1"
  backup  = "4"
}
```

The file is read automatically, but if the variable is not declared, the value is not used and a warning appears:

```terminal
$ tofu plan

No changes. Your infrastructure matches the configuration.
╷
│ Warning: Value for undeclared variable
│ 
│ The root module does not declare a variable named "queues" but a value was
│ found in file "queues.auto.tfvars". If you meant to use this value, add a
│ "variable" block to the configuration.
…
```

We declare the variable and create a ConfigMap for each queue:

```hcl title="queues.tf"
variable "queues" {
  type = map(string)
}

resource "kubernetes_config_map_v1" "queue" {
  for_each = var.queues

  metadata {
    name      = "queue-${each.key}"
    namespace = "s21-tofu-vars"
    labels = {
      queue = each.key
    }
  }
  data = {
    workers = each.value
  }
}

output "queue_names" {
  value = [for q in kubernetes_config_map_v1.queue : q.metadata[0].name]
}
```

```terminal
$ tofu plan | grep -E "will be|Plan:"
  # kubernetes_config_map_v1.queue["backup"] will be created
  # kubernetes_config_map_v1.queue["mail"] will be created
  # kubernetes_config_map_v1.queue["reports"] will be created
Plan: 3 to add, 0 to change, 0 to destroy.
$ tofu apply -auto-approve
…
Apply complete! Resources: 3 added, 0 changed, 0 destroyed.

Outputs:

queue_names = [
  "queue-backup",
  "queue-mail",
  "queue-reports",
]
$ kubectl -n s21-tofu-vars get configmap -L queue
NAME               DATA   AGE   QUEUE
kube-root-ca.crt   1      5s    
queue-backup       1      1s    backup
queue-mail         1      1s    mail
queue-reports      1      1s    reports
```

Each instance has its own address: `kubernetes_config_map_v1.queue["mail"]`. So if you remove one key from the map, only that instance is deleted and the others are not touched:

```terminal
$ tofu plan | grep -E "will be|Plan:"
  # kubernetes_config_map_v1.queue["reports"] will be destroyed
Plan: 0 to add, 0 to change, 1 to destroy.
```

This result was obtained after the `reports` line was removed from `queues.auto.tfvars`.

## Common mistakes {#common-mistakes}

- **Giving `for_each` a list.** For `for_each = ["a", "b"]`, `tofu validate` printed `Error: Invalid for_each argument`: “the "for_each" argument must be a map, or set of strings, and you have provided a value of type tuple”. Convert the list to a set with `toset(["a", "b"])`. `toset` does not keep the order and removes duplicates.
- **A value in a tfvars file but no `variable` block.** The warning above appears and nothing is created.
- **Fixing a value with `kubectl` instead of OpenTofu** (for example, `kubectl scale`). The cluster changes, but OpenTofu is no longer the owner of the field; the lesson on drift covers this.
- **Forgetting the precedence.** If `terraform.tfvars` has a value, `TF_VAR_…` cannot change it; `-var` can.

## Recap {#recap}

- If a `variable` block has no `default`, you must give a value.
- Sources of values: `TF_VAR_…` → `terraform.tfvars` → `*.auto.tfvars` → `-var`/`-var-file`; a later one wins.
- `for_each` takes a map or a set of strings; `each.key` and `each.value` are the values of the current instance.
- Instances are addressed by key, so adding or removing one element does not affect the others.

::lab{id=tofu-variables}

::lab{id=tofu-for-each}
