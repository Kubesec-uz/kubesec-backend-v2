---
kind: lesson
course: TOFU-101
module: 3
slug: drift-chetlanish
locale: ru
title: "Дрейф конфигурации (drift)"
summary: "Что происходит, когда кто-то меняет через kubectl объект, которым управляет OpenTofu: как найти дрейф с tofu plan, что делает -refresh-only и как вернуть кластер к конфигурации сохранённым планом и -replace."
duration: 25m
level: 3
goals:
  - "Читать дрейф в выводе tofu plan (текущее значение -> значение по плану)"
  - "Объяснить разницу между обычным планом и планом -refresh-only"
  - "Сохранить план через -out и применить именно его"
  - "Проверить по managedFields, что поле вернул OpenTofu, и назвать, когда нужен -replace"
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
## Что нужно знать заранее {#prerequisites}

Состояние (state) и `managedFields` (первый и пятый уроки), `kubectl scale` и `kubectl patch`. В примере namespace `s21-tofu-drift` создан заранее.

## Что такое дрейф {#what-is-drift}

Конфигурация говорит одно, а в кластере другое — это и есть дрейф (drift). Обычно он появляется, когда кто-то меняет объект через `kubectl` в обход OpenTofu. Сам OpenTofu этого не замечает: он смотрит на кластер только при запуске команды. `tofu plan` сначала читает текущее состояние существующих объектов, а потом сравнивает его с конфигурацией.

## Исходное состояние {#baseline}

В `~/tofu/cache/main.tf` есть ConfigMap и Deployment (блоки `terraform` и `provider` как обычно):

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

`{registry}` — адрес внутреннего зеркала лабораторной; в тестовой среде образ был взят с `docker.io`. После применения план пуст:

```terminal
$ tofu apply -auto-approve | tail -n 2
Apply complete! Resources: 2 added, 0 changed, 0 destroyed.
$ tofu plan | tail -n 2
No changes. Your infrastructure matches the configuration.
```

## Коллега изменил вручную {#drift-happens}

```terminal
$ kubectl -n s21-tofu-drift scale deployment cache --replicas=3
deployment.apps/cache scaled
$ kubectl -n s21-tofu-drift patch configmap cache-config --type merge -p '{"data":{"ttl_seconds":"5"}}'
configmap/cache-config patched
```

Теперь у полей другой владелец. Посмотрим, кто записал `spec.replicas`:

```terminal
$ kubectl -n s21-tofu-drift get deployment cache --show-managed-fields -o json | jq -c '.metadata.managedFields[] | {manager, operation, subresource, replicas: (.fieldsV1["f:spec"]["f:replicas"] != null)}'
{"manager":"kubectl","operation":"Update","subresource":"scale","replicas":true}
{"manager":"HashiCorp","operation":"Update","subresource":null,"replicas":false}
{"manager":"kube-controller-manager","operation":"Update","subresource":"status","replicas":false}
```

Когда значение поля меняется, владение переходит к клиенту, который его изменил: `replicas` теперь принадлежит `kubectl`. А файл состояния ещё помнит старое значение (`tofu state show kubernetes_deployment_v1.cache | grep replicas` → `replicas = "1"`).

## Как найти дрейф {#detect}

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

Читайте так: слева текущее значение в кластере, справа значение из конфигурации. Конфигурация не менялась, значит, эта разница — дрейф. Полезный флаг для скриптов: `-detailed-exitcode`. До дрейфа `tofu plan -detailed-exitcode` завершился с кодом 0, после — с кодом 2 (0 — изменений нет, 1 — ошибка, 2 — изменения есть).

## -refresh-only: меняет состояние, а не кластер {#refresh-only}

Режим `-refresh-only` отвечает на другой вопрос: «Что изменилось вне OpenTofu?»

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

Направление обратное: `"60" -> "5"`. Применение такого плана (`tofu apply -refresh-only`) обновляет только файл состояния. В тестовой среде после этого в состоянии стало `replicas = "3"`, в кластере тоже остались 3 реплики, а обычный `tofu plan` по-прежнему предлагал `"3" -> "1"`. То есть `-refresh-only` дрейф **не исправляет**, а только фиксирует его.

## Исправление: сохранённый план {#fix}

Чтобы вернуть кластер к конфигурации, достаточно обычного `tofu apply`. Осторожный путь — сохранить план в файл, просмотреть его и применить именно его:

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

Сохранённый план применяется без запроса подтверждения. Проверим результат и владельца:

```terminal
$ kubectl -n s21-tofu-drift get deployment cache -o jsonpath="{.spec.replicas} {.status.readyReplicas}"
1 1
$ kubectl -n s21-tofu-drift get deployment cache --show-managed-fields -o json | jq -c '.metadata.managedFields[] | {manager, operation, subresource, replicas: (.fieldsV1["f:spec"]["f:replicas"] != null)}'
{"manager":"HashiCorp","operation":"Update","subresource":null,"replicas":true}
{"manager":"kube-controller-manager","operation":"Update","subresource":"status","replicas":false}
```

`replicas` снова принадлежит `HashiCorp`, записи `kubectl` больше нет.

## Почему «исправить» через kubectl недостаточно {#why-not-kubectl}

Если вернуть значение через `kubectl scale`, кластер будет соответствовать конфигурации, и `tofu plan` скажет `No changes`. Но владельцем поля останется `kubectl`. В тестовой среде (с Deployment, который снова изменили на 3):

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

В этом случае OpenTofu не находит, что менять. Чтобы объект заново создал именно OpenTofu, есть `-replace`:

```terminal
$ tofu plan -replace=kubernetes_deployment_v1.cache | grep -E "will be|Plan:"
  # kubernetes_deployment_v1.cache will be replaced, as requested
Plan: 1 to add, 0 to change, 1 to destroy.
$ tofu apply -auto-approve -replace=kubernetes_deployment_v1.cache
…
Apply complete! Resources: 1 added, 0 changed, 1 destroyed.
```

После этого поле `replicas` снова стало принадлежать `HashiCorp`.

> [!WARNING] -replace удаляет объект
> Deployment удаляется и создаётся заново (в тестовой среде `uid` изменился), то есть поды тоже перезапускаются. Обычный `tofu apply` меняет объект на месте.

Проверка лабораторной смотрит не только на значения, но и на то, что их вернул OpenTofu. [TEKSHIRISH] Результат проверки в этой среде увидеть нельзя; по описанию лабораторной владелец поля берётся из `managedFields`.

## Частые ошибки {#common-mistakes}

- **Возврат дрейфа через `kubectl`.** Значение верное, владелец неверный.
- **Считать `tofu apply -refresh-only` исправлением.** Он записывает дрейф в состояние, кластер не меняется.
- **Менять конфигурацию под кластер.** Если задача — вернуть кластер к конфигурации, не трогайте файлы `.tf`.
- **Применение устаревшего плана.** Когда мы повторно применили старый `fix.plan` после изменения состояния, появилась ошибка `Error: Saved plan is stale`. Постройте новый план.

## Итоги {#recap}

- `tofu plan` каждый раз читает кластер и показывает дрейф в виде `текущее -> по плану`.
- `-refresh-only` приводит состояние к кластеру; обычный `apply` приводит кластер к конфигурации.
- План, сохранённый через `-out`, выполняет именно те изменения, которые вы видели.
- `-replace=АДРЕС` принудительно пересоздаёт объект.
- Кто записал поле, показывает `managedFields`.

::lab{id=tofu-drift}
