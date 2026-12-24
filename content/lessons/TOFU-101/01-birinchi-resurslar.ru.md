---
kind: lesson
course: TOFU-101
module: 1
slug: birinchi-resurslar
locale: ru
title: "Первые ресурсы: init, plan, apply"
summary: "Из чего состоит конфигурация OpenTofu, что делают tofu init, plan и apply, как прочитать существующий объект кластера через источник данных и где увидеть, кто создал ресурс."
duration: 20m
level: 1
goals:
  - "Объяснить назначение блоков terraform, provider, resource и data"
  - "Использовать tofu init, tofu plan и tofu apply в правильном порядке"
  - "Использовать значение одного ресурса в другом ресурсе и в источнике данных"
  - "Читать список состояния (state) и запись managedFields объекта"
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
## Что нужно знать заранее {#prerequisites}

Достаточно знать команды `kubectl get` и `kubectl create` и понимать, что такое namespace и ConfigMap. Опыт работы с OpenTofu не нужен.

## Что делает OpenTofu {#what-it-does}

В OpenTofu вы описываете нужный результат в файлах, а OpenTofu сравнивает его с тем, что есть в кластере, и устраняет разницу. Работа состоит из трёх шагов:

1. `tofu init` готовит рабочий каталог: находит и устанавливает нужные плагины провайдеров. Эту команду безопасно запускать несколько раз.
2. `tofu plan` читает текущее состояние существующих объектов, сравнивает его с конфигурацией и предлагает список изменений. Сама команда ничего не меняет.
3. `tofu apply` строит план, просит подтверждение и выполняет изменения.

Какие объекты создал он сам, OpenTofu запоминает в файле состояния (state). По умолчанию это файл `terraform.tfstate` в рабочем каталоге.

## Блоки конфигурации {#blocks}

Файлы `.tf` состоят из блоков:

| Блок | Назначение |
|---|---|
| `terraform { required_providers { … } }` | Какой провайдер нужен, откуда (`source`) и какой версии |
| `provider "kubernetes" {}` | Настройка провайдера (как подключаться к кластеру) |
| `resource "ТИП" "ИМЯ" { … }` | Объект, который OpenTofu создаёт и которым управляет |
| `data "ТИП" "ИМЯ" { … }` | Только чтение существующего объекта |

В записи `source = "hashicorp/kubernetes"` хост не указан, поэтому берётся `registry.opentofu.org`.

> [!NOTE] Как провайдер подключается в лабораторной
> Провайдер Kubernetes определяет, что он работает внутри кластера, по переменным окружения `KUBERNETES_SERVICE_HOST` и `KUBERNETES_SERVICE_PORT`, и тогда в блоке provider ничего писать не нужно. Терминал лабораторной работает в поде, поэтому там должно хватать `provider "kubernetes" {}`. [TEKSHIRISH] Команды этого урока выполнялись не в поде, а в тестовой среде с подключением через файл kubeconfig.

## Пример: создаём namespace {#example-namespace}

В каталоге `~/tofu/demo` создайте файл `main.tf`:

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

Сначала `tofu init`:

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

В лабораторной нет интернета: провайдеры устанавливаются из зеркала внутри образа (`/usr/local/share/tofu/providers`). Поэтому в тестовой среде появились пометка `(unauthenticated)` и предупреждение о lock-файле `Warning: Incomplete lock file information for providers`. Ни то, ни другое не ошибка, init завершается успешно.

Теперь план:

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

Знак `+` означает новый объект, а `(known after apply)` — что значение станет известно только после создания. `tofu apply` показывает этот же план ещё раз и спрашивает `Enter a value:` — принимается только ответ `yes`. С флагом `-auto-approve` подтверждение не запрашивается.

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

Второй `tofu plan` ничего не предлагает: кластер соответствует конфигурации.

## Чтение существующего объекта: источник данных {#data-source}

Допустим, в кластере в namespace `s21-tofu-src` есть ConfigMap `release`, и в его ключе `version` записано `2.4.1`. Перенесём это значение в ConfigMap, который создадим сами. Добавьте в конец `main.tf`:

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

Здесь две разные ссылки. `kubernetes_namespace_v1.demo.metadata[0].name` берёт значение другого ресурса, и так OpenTofu узнаёт, что сначала нужно создать namespace, а потом ConfigMap. `data.kubernetes_config_map_v1.release.data.version` — значение, прочитанное из кластера: блок data только читает объект и не меняет его.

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

## Кто записал объект {#managed-fields}

API-сервер Kubernetes в `metadata.managedFields` каждого объекта отмечает, какой клиент (manager) установил какое поле. В тестовой среде ConfigMap, созданный OpenTofu, выглядел так:

```terminal
$ kubectl -n s21-tofu-demo get configmap info -o jsonpath="{.metadata.managedFields[*].manager}"
HashiCorp
```

У объекта, созданного через `kubectl create`, здесь стоит `kubectl-create`. Проверка лабораторных смотрит не только на то, что объект существует, но и на то, что его записал OpenTofu, поэтому создать такой же объект через `kubectl` — не решение задания. [TEKSHIRISH] Результат проверки в этой среде увидеть нельзя; так сказано в описании лабораторной.

## Уборка {#destroy}

`tofu destroy` удаляет все объекты, которыми управляет эта конфигурация (это короткое имя для `tofu apply -destroy`):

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

ConfigMap `release`, прочитанный через источник данных, не удаляется: OpenTofu им не управляет.

## Частые ошибки {#common-mistakes}

- **`tofu plan` без `tofu init`.** В тестовой среде появилась ошибка `Error: Inconsistent dependency lock file`, и само сообщение предложило запустить `tofu init`.
- **Создание объекта через `kubectl`.** Он не попадает в состояние, и в `managedFields` нет OpenTofu.
- **Имя namespace, написанное вручную в двух местах.** Ссылка на ресурс (`kubernetes_namespace_v1.demo.metadata[0].name`) гарантирует и порядок, и одинаковое имя.
- **Удаление или ручная правка `terraform.tfstate`.** Без состояния OpenTofu не узнаёт объекты, которые сам создал.

## Итоги {#recap}

- `init` устанавливает провайдеры, `plan` показывает разницу, `apply` её применяет, `destroy` удаляет.
- `resource` управляет объектом, `data` только читает.
- Ссылки между ресурсами задают порядок создания.
- Состояние (`tofu state list`) показывает, чем управляет OpenTofu, а `managedFields` — кто записал поле.

::lab{id=tofu-first-apply}
