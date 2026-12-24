---
kind: lesson
course: TOFU-101
module: 2
slug: import-va-kubernetes-backend
locale: ru
title: "Состояние (state): import и backend kubernetes"
summary: "Зачем нужно состояние, как взять под управление объект, созданный вручную, командой tofu import или блоком import, не удаляя его, и как перенести состояние из локального файла в Secret кластера."
duration: 25m
level: 2
goals:
  - "Объяснить, как состояние связывает ресурс конфигурации с объектом в кластере"
  - "Взять существующий объект в состояние командой tofu import и блоком import"
  - "Прочитать, что показывает tofu plan после импорта"
  - "Настроить backend kubernetes и перенести локальное состояние с -migrate-state"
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
## Что нужно знать заранее {#prerequisites}

`init`, `plan`, `apply` и `tofu state list` из первого урока. В примерах namespace `s21-tofu-legacy` и `s21-tofu-state` созданы заранее.

## Зачем нужно состояние {#state}

Состояние связывает каждый ресурс конфигурации с конкретным объектом в кластере. По умолчанию оно лежит в файле `terraform.tfstate` в рабочем каталоге. Если ресурса нет в состоянии, OpenTofu считает, что он ещё не создан, — даже если объект с таким именем в кластере есть.

Посмотрим на это. Кто-то создал ConfigMap вручную:

```terminal
$ kubectl -n s21-tofu-legacy create configmap flags --from-literal=beta=off
configmap/flags created
```

А мы описали его в `~/tofu/legacy/main.tf` (после блоков `terraform` и `provider`) и хотим добавить ещё один ключ:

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

Удалить объект и создать заново — не решение: при удалении namespace удаляется и всё, что в нём есть. Правильный путь — импорт.

## Команда tofu import {#import-command}

Синтаксис: `tofu import АДРЕС ID`. `АДРЕС` — адрес ресурса в конфигурации, `ID` — идентификатор объекта в том виде, которого ждёт провайдер. Вид ID зависит от типа ресурса и описан в разделе «Import» документации провайдера: для `kubernetes_config_map_v1` это `namespace/имя`, для `kubernetes_namespace_v1` — само имя namespace.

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

Импорт меняет только состояние и не трогает кластер. Теперь план показывает не «создание», а «изменение на месте»:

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

То, что объект не пересоздавался, видно по его `uid`: в тестовой среде и до импорта, и после `apply` он был `406ea596-8781-4817-b748-8e77919a1cc8`. А `managedFields` показывает, кто записал каждое поле:

```terminal
$ kubectl -n s21-tofu-legacy get configmap flags -o jsonpath="{.metadata.managedFields[*].manager}"
kubectl-create HashiCorp
```

Ключ `beta` по-прежнему принадлежит `kubectl-create`, а ключ `search`, добавленный OpenTofu, — `HashiCorp`.

## Блок import {#import-block}

Второй способ — записать импорт в самой конфигурации. `to` — адрес ресурса, `id` — идентификатор объекта:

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

Тогда импорт выполняется внутри обычных `plan` и `apply`, то есть вы заранее видите, что произойдёт:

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

После успешного импорта блок `import` больше ничего не делает: его можно убрать или оставить для истории.

## Хранение состояния в кластере {#backend}

Локальный `terraform.tfstate` лежит только в вашем каталоге. Backend определяет, где хранится состояние; если ничего не указано, используется backend `local`. Backend `kubernetes` хранит состояние в Secret Kubernetes, а для блокировки использует объект Lease. Имя Secret имеет вид `tfstate-{workspace}-{secret_suffix}`.

```hcl title="backend.tf"
terraform {
  backend "kubernetes" {
    secret_suffix = "legacy"
    namespace     = "s21-tofu-state"
  }
}
```

> [!NOTE] Подключение из пода
> Backend подключается к кластеру отдельно от провайдера. В тестовой среде он взял файл kubeconfig из переменной окружения `KUBE_CONFIG_PATH`. При работе в поде понадобится аргумент backend `in_cluster_config = true`: по документации, тогда backend подключается к кластеру через service account. [TEKSHIRISH] Терминал лабораторной работает в поде; подключение с `in_cluster_config` в этой среде не испытано.

После изменения backend нужно снова запустить `tofu init`, иначе:

```terminal
$ tofu plan
╷
│ Error: Backend initialization required, please run "tofu init"
│ 
│ Reason: Initial configuration of the requested backend "kubernetes"
…
```

`-migrate-state` переносит существующее состояние в новый backend; `-force-copy` отвечает «yes» на вопрос о переносе (в интерактивном терминале можно и без него — OpenTofu спросит сам):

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

Состояние перенесено: локальный `terraform.tfstate` стал пустым (0 байт), старая копия лежит в `terraform.tfstate.backup`. Secret записал сам OpenTofu:

```terminal
$ kubectl -n s21-tofu-state get secret tfstate-default-legacy -o jsonpath="{.metadata.managedFields[*].manager} {.type}"
OpenTofu Opaque
```

> [!SECURITY] Secret с состоянием
> В состоянии есть все атрибуты ресурсов, в том числе секретные значения. Его может прочитать каждый, кто может читать Secret в namespace, где лежит Secret с состоянием. Этот backend ограничен максимальным размером Secret в Kubernetes — 1MB.

## Частые ошибки {#common-mistakes}

- **Удаление и пересоздание вместо импорта.** Вместе с объектом пропадает и то, что от него зависит.
- **Неверный ID.** Для ресурсов в namespace это `namespace/имя`, для самого namespace — только имя.
- **Импорт без блока ресурса.** Сначала напишите блок `resource`, потом импортируйте.
- **Импорт одного объекта дважды.** Повторный `tofu import` в тестовой среде остановился с `Error: Resource already managed by OpenTofu`; не импортируйте один объект по двум разным адресам.
- **Метка, добавленная через `kubectl label`.** Значение появится, но его записал не OpenTofu.
- **Забыли `tofu init` после блока backend** или использовали `-reconfigure`, не перенеся состояние: он существующее состояние не переносит.

## Итоги {#recap}

- Состояние связывает ресурс с объектом; объект, которого нет в состоянии, OpenTofu попытается создать.
- `tofu import АДРЕС ID` или `import { to, id }` берут существующий объект в состояние, не удаляя его.
- После импорта `tofu plan` показывает разницу как «update in-place».
- `backend "kubernetes"` хранит состояние в Secret `tfstate-{workspace}-{secret_suffix}`; для переноса — `tofu init -migrate-state`.

::lab{id=tofu-import}

::lab{id=tofu-kubernetes-backend}
