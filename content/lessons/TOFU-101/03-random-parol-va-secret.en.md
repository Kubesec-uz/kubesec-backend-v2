---
kind: lesson
course: TOFU-101
module: 1
slug: random-parol-va-secret
locale: en
title: "A random value and a Secret"
summary: "How to add a second provider, generate a random value with random_password and random_string, write it to a Kubernetes Secret, and how a sensitive value is kept in the state file."
duration: 20m
level: 1
goals:
  - "Add a second provider to required_providers and install it"
  - "Control the length and the character set of a value with the arguments of random_password"
  - "Write the generated value to a Secret with kubernetes_secret_v1 and check it"
  - "Explain how a sensitive value appears in a plan, in an output and in the state file"
sources:
  - {title: "hashicorp/random 3.9.1: random_password (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/random/v3.9.1/resources/password.md"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_secret_v1 (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/secret_v1.md"}
  - {title: "OpenTofu: Provider Requirements", url: "https://opentofu.org/docs/language/providers/requirements/"}
  - {title: "OpenTofu: Sensitive Data in State", url: "https://opentofu.org/docs/language/state/sensitive-data/"}
  - {title: "OpenTofu: Output Values (sensitive)", url: "https://opentofu.org/docs/language/values/outputs/"}
  - {title: "OpenTofu: Command init", url: "https://opentofu.org/docs/cli/commands/init/"}
relatedLabs: [tofu-random-secret]
lastChecked: 2026-12-23
toolVersions: [{tool: OpenTofu, version: "1.13.12"}, {tool: "hashicorp/kubernetes provider", version: "3.6.0"}, {tool: "hashicorp/random provider", version: "3.9.1"}, {tool: kubectl, version: "1.36.8"}]
---
## What you need to know first {#prerequisites}

`tofu init`, `plan`, `apply` and references between resources (the first lesson). It helps to know what a Kubernetes Secret is and that the API returns its values in base64. In the example the namespace `s21-tofu-secret` already exists.

## Why let OpenTofu generate the password {#why}

If you make up a password by hand and write it into a file, it often ends up in the repository together with the code. The `random` provider generates the value itself, keeps it in the state and does not change it on later `apply` runs. This provider creates nothing in the cluster: the value appears only in the state.

It has two similar resources:

| Resource | Result (`result`) |
|---|---|
| `random_string` | a plain value, shown in the console |
| `random_password` | marked as sensitive, not displayed in console output |

Their main arguments are the same:

| Argument | Meaning | Default |
|---|---|---|
| `length` | the length (required) | — |
| `upper` | uppercase letters | `true` |
| `lower` | lowercase letters | `true` |
| `numeric` | digits | `true` |
| `special` | special characters (`!@#$%&*()-_=+[]{}<>:?`) | `true` |
| `override_special` | your own list of special characters | — |
| `min_upper`, `min_lower`, `min_numeric`, `min_special` | the minimum number of each kind | `0` |

So if you set nothing, the password also contains special characters. If the value must consist of letters and digits only, you have to turn the matching argument off.

## Worked example: an API token {#example}

The task: generate a token of 12 characters, lowercase letters and digits only, and write it to the key `token` of the Secret `api-token`. `~/tofu/token/main.tf`:

```hcl title="main.tf"
terraform {
  required_providers {
    kubernetes = {
      source  = "hashicorp/kubernetes"
      version = "3.6.0"
    }
    random = {
      source  = "hashicorp/random"
      version = "3.9.1"
    }
  }
}

provider "kubernetes" {}

resource "random_password" "api" {
  length  = 12
  upper   = false
  special = false
}

resource "kubernetes_secret_v1" "api" {
  metadata {
    name      = "api-token"
    namespace = "s21-tofu-secret"
  }
  data = {
    token = random_password.api.result
  }
}
```

There is no `provider` block for the `random` provider: it needs no settings. But it must be listed in `required_providers` and installed with `tofu init`:

```terminal
$ tofu init -input=false
…
- Finding hashicorp/kubernetes versions matching "3.6.0"...
- Finding hashicorp/random versions matching "3.9.1"...
- Installing hashicorp/kubernetes v3.6.0...
- Installing hashicorp/random v3.9.1...
- Installed hashicorp/random v3.9.1 (unauthenticated)
- Installed hashicorp/kubernetes v3.6.0 (unauthenticated)
…
OpenTofu has been successfully initialized!
```

The plan hides the sensitive values:

```terminal
$ tofu plan
…
  # kubernetes_secret_v1.api will be created
  + resource "kubernetes_secret_v1" "api" {
      + binary_data_wo                 = (write-only attribute)
      + data                           = (sensitive value)
…
  # random_password.api will be created
  + resource "random_password" "api" {
      + bcrypt_hash = (sensitive value)
      + id          = (known after apply)
      + length      = 12
      + lower       = true
…
      + result      = (sensitive value)
      + special     = false
      + upper       = false
    }

Plan: 2 to add, 0 to change, 0 to destroy.
```

We apply and check the result in the cluster:

```terminal
$ tofu apply -auto-approve
…
random_password.api: Creation complete after 0s [id=none]
kubernetes_secret_v1.api: Creating...
kubernetes_secret_v1.api: Creation complete after 0s [id=s21-tofu-secret/api-token]

Apply complete! Resources: 2 added, 0 changed, 0 destroyed.
$ kubectl -n s21-tofu-secret get secret api-token
NAME        TYPE     DATA   AGE
api-token   Opaque   1      0s
$ kubectl -n s21-tofu-secret get secret api-token -o jsonpath="{.data.token}"
Z25nMWp2N2d2dXAw
$ kubectl -n s21-tofu-secret get secret api-token -o jsonpath="{.data.token}" | base64 -d
gng1jv7gvup0
$ kubectl -n s21-tofu-secret get secret api-token -o jsonpath="{.data.token}" | base64 -d | wc -c
12
```

Note that `data` was given plain text (`random_password.api.result`), and the API returned it in base64. Do not base64-encode the value for the `data` field of `kubernetes_secret_v1` yourself, or the Secret will hold a value that is encoded twice. Your token will be different: it is random.

Another `tofu plan` proposes nothing — the value is kept in the state and is not generated again:

```terminal
$ tofu plan | tail -n 3

No changes. Your infrastructure matches the configuration.
```

If an argument changes, the value is generated anew. When we set `length = 20`:

```terminal
$ tofu plan | grep -E "must be|will be|forces|Plan:"
  # kubernetes_secret_v1.api will be updated in-place
  # random_password.api must be replaced
      ~ length      = 12 -> 20 # forces replacement
Plan: 1 to add, 1 to change, 1 to destroy.
```

## Where a sensitive value is visible {#sensitive}

If you want to export a sensitive value from the root module as an `output`, OpenTofu requires you to confirm it explicitly:

```terminal
$ tofu validate
╷
│ Error: Output refers to sensitive values
│ 
│   on main.tf line 32:
│   32: output "token" {
…
│ If you do intend to export this data, annotate the output value as
│ sensitive by adding the following argument:
│     sensitive = true
╵
```

After adding `sensitive = true`:

```terminal
$ tofu output
token = <sensitive>
$ tofu output -raw token
gng1jv7gvup0
```

> [!SECURITY] The state file is a secret too
> The `sensitive` mark hides the value only in console output. In the state it is in plain text: the documentation of `kubernetes_secret_v1` warns “All arguments including the secret data will be stored in the raw state as plain-text”, and local state is a plain JSON file. In the test environment the command `grep '"result"' terraform.tfstate` printed the line `"result": "gng1jv7gvup0",`. Keep the state file as you would keep a password, and do not add it to a Git repository.

## Common mistakes {#common-mistakes}

- **Forgetting `special`.** It is `true` by default, so the requirement “letters and digits only” is broken.
- **Guessing the length.** Read the required length exactly from its source (for example, from a ConfigMap with `kubectl get configmap … -o jsonpath=…`) and use `base64 -d | wc -c` to check.
- **Passing `base64encode(...)` to `data`.** For `kubernetes_secret_v1` it is not needed.
- **Creating the Secret with `kubectl create secret`.** Even if the value is right, OpenTofu did not write it.
- **Forgetting `tofu init` after adding a provider.**

## Recap {#recap}

- Each provider is declared in `required_providers` and installed with `tofu init`.
- `random_password` generates the value once and keeps it in the state; when an argument changes, it generates a new one.
- `length`, `upper`, `lower`, `numeric` and `special` set the character set.
- `kubernetes_secret_v1.data` takes plain text.
- `sensitive` hides only the output; in the state file the value is in the clear.

::lab{id=tofu-random-secret}
