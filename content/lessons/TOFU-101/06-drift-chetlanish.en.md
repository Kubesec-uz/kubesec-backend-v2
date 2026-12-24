---
kind: lesson
course: TOFU-101
module: 3
slug: drift-chetlanish
locale: en
title: "Drift from the configuration"
summary: "What happens when someone changes an object that OpenTofu manages with kubectl: finding the drift with tofu plan, what -refresh-only does, and bringing the cluster back to the configuration with a saved plan and -replace."
duration: 25m
level: 3
goals:
  - "Read drift in the output of tofu plan (current value -> planned value)"
  - "Explain the difference between a normal plan and a -refresh-only plan"
  - "Save a plan with -out and apply exactly that plan"
  - "Check in managedFields that OpenTofu set the field back, and say when -replace is needed"
sources:
  - {title: "OpenTofu: Command plan (planning modes, -refresh-only, -replace, -out, -detailed-exitcode)", url: "https://opentofu.org/docs/cli/commands/plan/"}
  - {title: "OpenTofu: Command apply (saved plan)", url: "https://opentofu.org/docs/cli/commands/apply/"}
  - {title: "OpenTofu: State", url: "https://opentofu.org/docs/language/state/"}
  - {title: "OpenTofu: Resource Behavior", url: "https://opentofu.org/docs/language/resources/behavior/"}
  - {title: "Kubernetes: Server-Side Apply (field management)", url: "https://kubernetes.io/docs/reference/using-api/server-side-apply/"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_deployment_v1 (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/deployment_v1.md"}
relatedLabs: [tofu-drift]
lastChecked: 2026-12-23
toolVersions: [{tool: OpenTofu, version: "1.13.12"}, {tool: "hashicorp/kubernetes provider", version: "3.6.0"}, {tool: kubectl, version: "1.36.8"}, {tool: jq, version: "1.8.2"}]
---
## What you need to know first {#prerequisites}

State and `managedFields` (the first and fifth lessons), `kubectl scale` and `kubectl patch`. In the example the namespace `s21-tofu-drift` already exists.

## What drift is {#what-is-drift}

The configuration says one thing and the cluster holds another — that is drift. It usually appears when someone changes an object with `kubectl`, bypassing OpenTofu. OpenTofu does not notice this by itself: it looks at the cluster only when a command is run. `tofu plan` first reads the current state of the existing objects and then compares it with the configuration.

## The starting point {#baseline}

`~/tofu/cache/main.tf` has a ConfigMap and a Deployment (the `terraform` and `provider` blocks are as usual):

```hcl title="main.tf"
resource "kubernetes_config_map_v1" "cache" {
  metadata {
    name      = "cache-config"
    namespace = "s21-tofu-drift"
  }
  data = {
    ttl_seconds = "60"
  }
}

resource "kubernetes_deployment_v1" "cache" {
  metadata {
    name      = "cache"
    namespace = "s21-tofu-drift"
  }
  spec {
    replicas = 1
    selector {
      match_labels = { app = "cache" }
    }
    template {
      metadata {
        labels = { app = "cache" }
      }
      spec {
        termination_grace_period_seconds = 1
        container {
          name    = "cache"
          image   = "{registry}/library/busybox:1.38@sha256:850f8d5ddea5167d5818f023fbbf809d9dcffc9d3c844e597e26b27b401ab7d5"
          command = ["sleep", "86400"]
        }
      }
    }
  }
}
```

`{registry}` is the address of the lab's internal mirror; in the test environment the image was pulled from `docker.io`. After the apply the plan is empty:

```terminal
$ tofu apply -auto-approve | tail -n 2
Apply complete! Resources: 2 added, 0 changed, 0 destroyed.
$ tofu plan | tail -n 2
No changes. Your infrastructure matches the configuration.
```

## A colleague changed it by hand {#drift-happens}

```terminal
$ kubectl -n s21-tofu-drift scale deployment cache --replicas=3
deployment.apps/cache scaled
$ kubectl -n s21-tofu-drift patch configmap cache-config --type merge -p '{"data":{"ttl_seconds":"5"}}'
configmap/cache-config patched
```

Now the fields have another owner. Let's see who wrote `spec.replicas`:

```terminal
$ kubectl -n s21-tofu-drift get deployment cache --show-managed-fields -o json | jq -c '.metadata.managedFields[] | {manager, operation, subresource, replicas: (.fieldsV1["f:spec"]["f:replicas"] != null)}'
{"manager":"kubectl","operation":"Update","subresource":"scale","replicas":true}
{"manager":"HashiCorp","operation":"Update","subresource":null,"replicas":false}
{"manager":"kube-controller-manager","operation":"Update","subresource":"status","replicas":false}
```

When a field's value changes, ownership moves to the client that made the change: `replicas` now belongs to `kubectl`. The state file still remembers the old value (`tofu state show kubernetes_deployment_v1.cache | grep replicas` → `replicas = "1"`).

## Finding the drift {#detect}

```terminal
$ tofu plan
kubernetes_config_map_v1.cache: Refreshing state... [id=s21-tofu-drift/cache-config]
kubernetes_deployment_v1.cache: Refreshing state... [id=s21-tofu-drift/cache]

OpenTofu used the selected providers to generate the following execution
plan. Resource actions are indicated with the following symbols:
  ~ update in-place (current -> planned)

OpenTofu will perform the following actions:

  # kubernetes_config_map_v1.cache will be updated in-place
  ~ resource "kubernetes_config_map_v1" "cache" {
      ~ data        = {
          ~ "ttl_seconds" = "5" -> "60"
        }
…
  # kubernetes_deployment_v1.cache will be updated in-place
  ~ resource "kubernetes_deployment_v1" "cache" {
…
      ~ spec {
          ~ replicas                  = "3" -> "1"
…
Plan: 0 to add, 2 to change, 0 to destroy.
…
```

Read it like this: on the left is the current value in the cluster, on the right the value in the configuration. The configuration has not changed, so this difference is drift. A useful flag for scripts is `-detailed-exitcode`. Before the drift, `tofu plan -detailed-exitcode` exited with code 0, and after it with code 2 (0 — no changes, 1 — error, 2 — changes present).

## -refresh-only: changes the state, not the cluster {#refresh-only}

The `-refresh-only` mode answers another question: “What has changed outside of OpenTofu?”

```terminal
$ tofu plan -refresh-only
…
Note: Objects have changed outside of OpenTofu

OpenTofu detected the following changes made outside of OpenTofu since the
last "tofu apply" which may have affected this plan:

  # kubernetes_config_map_v1.cache has changed
  ~ resource "kubernetes_config_map_v1" "cache" {
…
          ~ "ttl_seconds" = "60" -> "5"
…
          ~ replicas                  = "1" -> "3"
…
This is a refresh-only plan, so OpenTofu will not take any actions to undo
these. If you were expecting these changes then you can apply this plan to
record the updated values in the OpenTofu state without changing any remote
objects.
```

The direction is reversed: `"60" -> "5"`. Applying such a plan (`tofu apply -refresh-only`) updates only the state file. In the test environment the state then had `replicas = "3"`, the cluster still had 3 replicas, and a normal `tofu plan` still proposed `"3" -> "1"`. So `-refresh-only` does **not fix** drift; it only records it.

## The fix: a saved plan {#fix}

A normal `tofu apply` is enough to bring the cluster back to the configuration. The careful way is to save the plan to a file, review it and apply exactly that plan:

```terminal
$ tofu plan -out=fix.plan
…
Plan: 0 to add, 2 to change, 0 to destroy.

─────────────────────────────────────────────────────────────────────────────

Saved the plan to: fix.plan

To perform exactly these actions, run the following command to apply:
    tofu apply "fix.plan"
$ tofu apply fix.plan
kubernetes_config_map_v1.cache: Modifying... [id=s21-tofu-drift/cache-config]
kubernetes_config_map_v1.cache: Modifications complete after 0s [id=s21-tofu-drift/cache-config]
kubernetes_deployment_v1.cache: Modifying... [id=s21-tofu-drift/cache]
kubernetes_deployment_v1.cache: Modifications complete after 1s [id=s21-tofu-drift/cache]

Apply complete! Resources: 0 added, 2 changed, 0 destroyed.
```

A saved plan is applied without asking for confirmation. We check the result and the owner:

```terminal
$ kubectl -n s21-tofu-drift get deployment cache -o jsonpath="{.spec.replicas} {.status.readyReplicas}"
1 1
$ kubectl -n s21-tofu-drift get deployment cache --show-managed-fields -o json | jq -c '.metadata.managedFields[] | {manager, operation, subresource, replicas: (.fieldsV1["f:spec"]["f:replicas"] != null)}'
{"manager":"HashiCorp","operation":"Update","subresource":null,"replicas":true}
{"manager":"kube-controller-manager","operation":"Update","subresource":"status","replicas":false}
```

`replicas` belongs to `HashiCorp` again, and the `kubectl` entry is gone.

## Why “fixing” with kubectl is not enough {#why-not-kubectl}

If you set the value back with `kubectl scale`, the cluster matches the configuration and `tofu plan` says `No changes`. But `kubectl` stays the owner of the field. In the test environment (with the Deployment changed to 3 once more):

```terminal
$ kubectl -n s21-tofu-drift scale deployment cache --replicas=1
deployment.apps/cache scaled
$ kubectl -n s21-tofu-drift get deployment cache --show-managed-fields -o json | jq -c '.metadata.managedFields[] | {manager, operation, subresource, replicas: (.fieldsV1["f:spec"]["f:replicas"] != null)}'
{"manager":"kubectl","operation":"Update","subresource":"scale","replicas":true}
{"manager":"HashiCorp","operation":"Update","subresource":null,"replicas":false}
{"manager":"kube-controller-manager","operation":"Update","subresource":"status","replicas":false}
$ tofu plan | tail -n 2
No changes. Your infrastructure matches the configuration.
```

In this case OpenTofu finds nothing to change. To have OpenTofu itself create the object again, there is `-replace`:

```terminal
$ tofu plan -replace=kubernetes_deployment_v1.cache | grep -E "will be|Plan:"
  # kubernetes_deployment_v1.cache will be replaced, as requested
Plan: 1 to add, 0 to change, 1 to destroy.
$ tofu apply -auto-approve -replace=kubernetes_deployment_v1.cache
…
Apply complete! Resources: 1 added, 0 changed, 1 destroyed.
```

After that the `replicas` field belonged to `HashiCorp` again.

> [!WARNING] -replace deletes the object
> The Deployment is deleted and created again (in the test environment its `uid` changed), so the pods restart too. A normal `tofu apply` changes the object in place.

The lab's check looks not only at the values but also at whether OpenTofu set them back. [TEKSHIRISH] The check's result cannot be seen in this environment; according to the lab's description the owner of a field is taken from `managedFields`.

## Common mistakes {#common-mistakes}

- **Undoing the drift with `kubectl`.** The value is right, the owner is wrong.
- **Taking `tofu apply -refresh-only` for a fix.** It writes the drift into the state; the cluster does not change.
- **Changing the configuration to match the cluster.** If the task is to bring the cluster back to the configuration, leave the `.tf` files alone.
- **Applying a stale plan.** When we applied the old `fix.plan` again after the state had changed, we got `Error: Saved plan is stale`. Make a new plan.

## Recap {#recap}

- `tofu plan` reads the cluster every time and shows drift as `current -> planned`.
- `-refresh-only` brings the state in line with the cluster; a normal `apply` brings the cluster in line with the configuration.
- A plan saved with `-out` performs exactly the changes you reviewed.
- `-replace=ADDRESS` forces the object to be re-created.
- `managedFields` shows who wrote a field.

::lab{id=tofu-drift}
