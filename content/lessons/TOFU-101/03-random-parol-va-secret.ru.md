---
kind: lesson
course: TOFU-101
module: 1
slug: random-parol-va-secret
locale: ru
title: "Случайное значение и Secret"
summary: "Как подключить второй провайдер, создать случайное значение с random_password и random_string, записать его в Secret Kubernetes и как секретное значение хранится в файле состояния (state)."
duration: 20m
level: 1
goals:
  - "Добавить второй провайдер в required_providers и установить его"
  - "Управлять длиной и набором символов значения через аргументы random_password"
  - "Записать созданное значение в Secret через kubernetes_secret_v1 и проверить его"
  - "Объяснить, как секретное (sensitive) значение выглядит в плане, в output и в файле состояния"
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
## Что нужно знать заранее {#prerequisites}

`tofu init`, `plan`, `apply` и ссылки между ресурсами (первый урок). Полезно знать, что такое Secret в Kubernetes и что API возвращает его значения в base64. В примере namespace `s21-tofu-secret` создан заранее.

## Почему пароль создаёт OpenTofu {#why}

Если придумать пароль вручную и записать его в файл, он часто попадает в репозиторий вместе с кодом. Провайдер `random` создаёт значение сам, хранит его в состоянии и при следующих `apply` не меняет. Этот провайдер ничего не создаёт в кластере: значение появляется только в состоянии.

В нём есть два похожих ресурса:

| Ресурс | Результат (`result`) |
|---|---|
| `random_string` | обычное значение, видно в консоли |
| `random_password` | помечается как секретное (sensitive), в выводе консоли не показывается |

Основные аргументы у них одинаковые:

| Аргумент | Значение | По умолчанию |
|---|---|---|
| `length` | длина (обязателен) | — |
| `upper` | заглавные буквы | `true` |
| `lower` | строчные буквы | `true` |
| `numeric` | цифры | `true` |
| `special` | специальные символы (`!@#$%&*()-_=+[]{}<>:?`) | `true` |
| `override_special` | ваш собственный список специальных символов | — |
| `min_upper`, `min_lower`, `min_numeric`, `min_special` | минимум символов каждого вида | `0` |

Значит, если ничего не указать, в пароле будут и специальные символы. Если значение должно состоять только из букв и цифр, нужно отключить соответствующий аргумент.

## Пример: токен API {#example}

Задача: создать токен из 12 символов, только строчные буквы и цифры, и записать его в ключ `token` Secret `api-token`. `~/tofu/token/main.tf`:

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

Для провайдера `random` блок `provider` не написан: настройка ему не нужна. Но он должен быть в `required_providers` и установлен командой `tofu init`:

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

В плане секретные значения скрыты:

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

Применяем и проверяем результат в кластере:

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

Обратите внимание: в `data` передан обычный текст (`random_password.api.result`), а API вернул его в base64. Не кодируйте значение для поля `data` ресурса `kubernetes_secret_v1` в base64 сами, иначе в Secret окажется значение, закодированное дважды. У вас токен будет другим: он случайный.

Повторный `tofu plan` ничего не предлагает — значение сохранено в состоянии и заново не создаётся:

```terminal
$ tofu plan | tail -n 3

No changes. Your infrastructure matches the configuration.
```

Если изменить аргумент, значение создаётся заново. Когда мы поставили `length = 20`:

```terminal
$ tofu plan | grep -E "must be|will be|forces|Plan:"
  # kubernetes_secret_v1.api will be updated in-place
  # random_password.api must be replaced
      ~ length      = 12 -> 20 # forces replacement
Plan: 1 to add, 1 to change, 1 to destroy.
```

## Где видно секретное значение {#sensitive}

Если вы хотите вывести секретное значение из root-модуля через `output`, OpenTofu требует явно это подтвердить:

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

После добавления `sensitive = true`:

```terminal
$ tofu output
token = <sensitive>
$ tofu output -raw token
gng1jv7gvup0
```

> [!SECURITY] Файл состояния тоже секрет
> Пометка `sensitive` скрывает значение только в выводе консоли. В состоянии оно лежит открытым текстом: документация `kubernetes_secret_v1` предупреждает «All arguments including the secret data will be stored in the raw state as plain-text», а локальное состояние — обычный JSON-файл. В тестовой среде команда `grep '"result"' terraform.tfstate` показала строку `"result": "gng1jv7gvup0",`. Храните файл состояния как пароль и не добавляйте его в репозиторий Git.

## Частые ошибки {#common-mistakes}

- **Забыли про `special`.** По умолчанию `true`, поэтому требование «только буквы и цифры» нарушается.
- **Длина, написанная на глаз.** Точно прочитайте требуемую длину из источника (например, из ConfigMap командой `kubectl get configmap … -o jsonpath=…`) и при проверке используйте `base64 -d | wc -c`.
- **`base64encode(...)` в `data`.** Для `kubernetes_secret_v1` это лишнее.
- **Secret, созданный через `kubectl create secret`.** Даже если значение верное, его записал не OpenTofu.
- **Забыли `tofu init` после нового провайдера.**

## Итоги {#recap}

- Каждый провайдер объявляется в `required_providers` и устанавливается командой `tofu init`.
- `random_password` создаёт значение один раз и хранит его в состоянии; при изменении аргумента создаёт новое.
- `length`, `upper`, `lower`, `numeric`, `special` задают набор символов.
- `kubernetes_secret_v1.data` принимает обычный текст.
- `sensitive` скрывает только вывод; в файле состояния значение открыто.

::lab{id=tofu-random-secret}
