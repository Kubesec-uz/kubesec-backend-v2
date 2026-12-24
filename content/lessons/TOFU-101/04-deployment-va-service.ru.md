---
kind: lesson
course: TOFU-101
module: 2
slug: deployment-va-service
locale: ru
title: "Deployment и Service через OpenTofu"
summary: "Ресурсы kubernetes_deployment_v1 и kubernetes_service_v1: как подключить ConfigMap как том, согласовать селектор Service с метками подов и найти причину, если apply прошёл, а сайт не отвечает."
duration: 25m
level: 2
goals:
  - "Описать в kubernetes_deployment_v1 число реплик, селектор и шаблон пода"
  - "Подключить ConfigMap к контейнеру блоками volume и volume_mount"
  - "Правильно задать selector, port и target_port в kubernetes_service_v1"
  - "По EndpointSlice и меткам определить, что Service не находит поды"
sources:
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_deployment_v1 (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/deployment_v1.md"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_service_v1 (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/service_v1.md"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_config_map_v1 (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/config_map_v1.md"}
  - {title: "Kubernetes: Service", url: "https://kubernetes.io/docs/concepts/services-networking/service/"}
  - {title: "Kubernetes: DNS for Services and Pods", url: "https://kubernetes.io/docs/concepts/services-networking/dns-pod-service/"}
  - {title: "OpenTofu: Resource Behavior (dependencies)", url: "https://opentofu.org/docs/language/resources/behavior/"}
  - {title: "OpenTofu: Command validate", url: "https://opentofu.org/docs/cli/commands/validate/"}
relatedLabs: [tofu-deployment-service]
lastChecked: 2026-12-23
toolVersions: [{tool: OpenTofu, version: "1.13.12"}, {tool: "hashicorp/kubernetes provider", version: "3.6.0"}, {tool: kubectl, version: "1.36.8"}]
---
## Что нужно знать заранее {#prerequisites}

Понятия Deployment, Service и метка (label); `tofu init`, `plan`, `apply` из предыдущих уроков. В примере namespace `s21-tofu-web` создан заранее, и в нём для проверки работает под `tester` с busybox (команда `sleep`). В лабораторных такой под уже есть и называется `client`.

## Из YAML в HCL {#yaml-to-hcl}

Ресурс `kubernetes_deployment_v1` повторяет структуру манифеста Deployment, нужно помнить только два правила:

- имена полей пишутся в `snake_case`: `matchLabels` → `match_labels`, `mountPath` → `mount_path`, `targetPort` → `target_port`;
- вложенные объекты пишутся как **блоки** без знака равенства (`spec { … }`, `container { … }`), а значения-map — через `=` (`labels = { … }`).

## Пример: сайт документации {#example}

Создадим сайт `docs`: страница лежит в ConfigMap, её отдаёт nginx, а Service открывает её на порту 8080. `~/tofu/docs/main.tf` (блоки `terraform` и `provider` в начале такие же, как в предыдущих уроках):

```hcl title="main.tf"
locals {
  nginx_image = "{registry}/library/nginx:1.30-alpine@sha256:83cc137be6094da4a311e2882a048eb15d463ff06250f4c05dd611d27468bdce"
  labels      = { app = "docs" }
}

resource "kubernetes_config_map_v1" "page" {
  metadata {
    name      = "docs-page"
    namespace = "s21-tofu-web"
  }
  data = {
    "index.html" = "<h1>Hujjatlar</h1>\n"
  }
}

resource "kubernetes_deployment_v1" "docs" {
  metadata {
    name      = "docs"
    namespace = "s21-tofu-web"
  }
  spec {
    replicas = 2
    selector {
      match_labels = local.labels
    }
    template {
      metadata {
        labels = local.labels
      }
      spec {
        container {
          name  = "nginx"
          image = local.nginx_image
          port {
            container_port = 80
          }
          volume_mount {
            name       = "page"
            mount_path = "/usr/share/nginx/html"
          }
        }
        volume {
          name = "page"
          config_map {
            name = kubernetes_config_map_v1.page.metadata[0].name
          }
        }
      }
    }
  }
}

resource "kubernetes_service_v1" "docs" {
  metadata {
    name      = "docs"
    namespace = "s21-tofu-web"
  }
  spec {
    selector = { app = "hujjat" }
    port {
      port        = 8080
      target_port = 80
    }
  }
}
```

> [!NOTE] Адрес образа
> В лабораторной нет интернета, образы берутся только из внутреннего зеркала. Вместо `{registry}` стоит готовый адрес из `main.tf`, который даёт лабораторная (в лабораторных `local.nginx_image` написан заранее). В тестовой среде этот образ был взят с `docker.io`.

Обратите внимание на три вещи:

- `name` в блоке `volume` и `name` в `volume_mount` должны совпадать (`page`). Ключ `index.html` из ConfigMap виден в контейнере как файл в `/usr/share/nginx/html`.
- `selector.match_labels` и `template.metadata.labels` взяты из одного `local.labels`, поэтому они никогда не расходятся.
- В Service `port` — порт, который открывает Service, `target_port` — порт на подах.

В значении `selector` у Service намеренно оставлена ошибка. Применяем:

```terminal
$ tofu validate
Success! The configuration is valid.
$ tofu apply -auto-approve
…
Plan: 3 to add, 0 to change, 0 to destroy.
kubernetes_config_map_v1.page: Creating...
kubernetes_service_v1.docs: Creating...
kubernetes_config_map_v1.page: Creation complete after 0s [id=s21-tofu-web/docs-page]
kubernetes_service_v1.docs: Creation complete after 0s [id=s21-tofu-web/docs]
kubernetes_deployment_v1.docs: Creating...
kubernetes_deployment_v1.docs: Creation complete after 2s [id=s21-tofu-web/docs]

Apply complete! Resources: 3 added, 0 changed, 0 destroyed.
```

Deployment создан после ConfigMap, потому что ссылается на него. `kubernetes_deployment_v1` по умолчанию ждёт окончания rollout (`wait_for_rollout`, по умолчанию `true`), поэтому `Creation complete` означает и то, что поды готовы.

## Apply прошёл, сайт не отвечает {#debugging}

И `tofu validate`, и `tofu apply` прошли без ошибок. Но:

```terminal
$ kubectl -n s21-tofu-web exec tester -- wget -qO- -T 5 http://docs:8080/
wget: can't connect to remote host (10.96.176.81): Connection refused
command terminated with exit code 1
```

OpenTofu не проверяет, верна ли конфигурация по смыслу: Service создан, но не направляет трафик ни на один под. Это видно по EndpointSlice этого Service:

```terminal
$ kubectl -n s21-tofu-web get endpointslices -l kubernetes.io/service-name=docs
NAME         ADDRESSTYPE   PORTS     ENDPOINTS   AGE
docs-ps6cs   IPv4          <unset>   <unset>     3s
$ kubectl -n s21-tofu-web get service docs -o jsonpath="{.spec.selector}"
{"app":"hujjat"}
$ kubectl -n s21-tofu-web get pods --show-labels
NAME                   READY   STATUS    RESTARTS   AGE   LABELS
docs-fd5596bbf-9pztm   1/1     Running   0          2s    app=docs,pod-template-hash=fd5596bbf
docs-fd5596bbf-wqdmw   1/1     Running   0          2s    app=docs,pod-template-hash=fd5596bbf
tester                 1/1     Running   0          4s    run=tester
```

Селектор ищет `app=hujjat`, а у подов `app=docs`. `kubectl get endpoints docs` показывает то же самое (в столбце `ENDPOINTS` стоит `<none>`), но в Kubernetes 1.36 выводит предупреждение `Warning: v1 Endpoints is deprecated in v1.33+; use discovery.k8s.io/v1 EndpointSlice`.

Исправление делается в конфигурации: `selector = local.labels`.

```terminal
$ tofu plan
…
  # kubernetes_service_v1.docs will be updated in-place
  ~ resource "kubernetes_service_v1" "docs" {
        id                     = "s21-tofu-web/docs"
        # (2 unchanged attributes hidden)

      ~ spec {
          ~ selector                          = {
              ~ "app" = "hujjat" -> "docs"
            }
…
Plan: 0 to add, 1 to change, 0 to destroy.
…
$ tofu apply -auto-approve
…
Apply complete! Resources: 0 added, 1 changed, 0 destroyed.
$ kubectl -n s21-tofu-web get endpointslices -l kubernetes.io/service-name=docs
NAME         ADDRESSTYPE   PORTS   ENDPOINTS                 AGE
docs-ps6cs   IPv4          80      10.244.0.27,10.244.0.28   4s
$ kubectl -n s21-tofu-web exec tester -- wget -qO- -T 5 http://docs:8080/
<h1>Hujjatlar</h1>
$ kubectl -n s21-tofu-web exec tester -- wget -qO- -T 5 http://docs.s21-tofu-web.svc.cluster.local:8080/
<h1>Hujjatlar</h1>
```

Полное DNS-имя Service имеет вид `ИМЯ.NAMESPACE.svc.cluster.local`; поду из того же namespace достаточно короткого имени (`docs`), потому что в списке поиска DNS пода есть его собственный namespace. IP-адреса и имена подов у вас будут другими.

> [!WARNING] Откуда проверять
> Отправляйте запрос из пода внутри кластера (`kubectl exec`). Проверка лабораторной тоже запрашивает страницу из пода `client` в этом namespace. [TEKSHIRISH] Обращение к Service из самого терминала лабораторной и результат проверки в этой среде испытать не удалось.

## Частые ошибки {#common-mistakes}

- **Селектор не совпадает с метками подов.** Apply успешен, EndpointSlice пуст, соединение отклоняется.
- **Разные имена в `volume` и `volume_mount`** или неверное имя ConfigMap.
- **Страница подключена в другой каталог.** Образ nginx берёт страницы из `/usr/share/nginx/html`.
- **Перепутаны `port` и `target_port`.** Клиент обращается к `port`, контейнер слушает `target_port`.
- **Deployment, созданный через `kubectl apply`.** Сайт работает, но его записал не OpenTofu.

## Итоги {#recap}

- В HCL поля пишутся в `snake_case`, вложенные объекты — блоками.
- Если селектор, метки подов и селектор Service берутся из одного значения `locals`, они остаются согласованными.
- Успешный `tofu apply` не означает, что приложение работает: проверяйте EndpointSlice и запросом из пода.
- Исправляйте ошибку не в кластере, а в конфигурации, и снова выполняйте `apply`.

::lab{id=tofu-deployment-service}
