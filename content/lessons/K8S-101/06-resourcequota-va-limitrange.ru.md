---
kind: lesson
course: K8S-101
module: 3
slug: resourcequota-va-limitrange
locale: ru
title: "ResourceQuota и LimitRange: работа в пределах namespace"
summary: "Как ResourceQuota ограничивает общий расход ресурсов в namespace, почему при квоте поды обязаны указывать requests или limits и как LimitRange задаёт значения по умолчанию."
duration: 15m
level: 2
goals:
  - "Знать, что считает ResourceQuota, и читать вывод kubectl describe quota"
  - "Находить по событиям ReplicaSet, почему не создаются поды Deployment"
  - "Задавать контейнеру requests и limits"
  - "Задавать для namespace requests и limits по умолчанию с помощью LimitRange"
  - "Различать сообщения \"must specify\" и \"exceeded quota\""
sources:
  - {title: "Resource Quotas", url: "https://kubernetes.io/docs/concepts/policy/resource-quotas/"}
  - {title: "Limit Ranges", url: "https://kubernetes.io/docs/concepts/policy/limit-range/"}
  - {title: "Resource Management for Pods and Containers", url: "https://kubernetes.io/docs/concepts/configuration/manage-resources-containers/"}
  - {title: "Deployments", url: "https://kubernetes.io/docs/concepts/workloads/controllers/deployment/"}
relatedLabs: [k8s-resource-quota]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Что нужно знать заранее {#prerequisites}

Deployment, ReplicaSet и `kubectl rollout status` (урок 2), чтение событий в `kubectl describe`. CPU записывается в `m` (millicore: `500m` — половина ядра), память — в `Mi` (мебибайты).

## Requests и limits {#resources}

Каждый контейнер может назвать два вида значений. По `requests` scheduler решает, на какой узел поместить под, а kubelet резервирует для контейнера столько ресурса. `limits` — граница, которую контейнер превысить не может. Если указаны только `limits` и ничто другое не задало `requests` по умолчанию, Kubernetes берёт значение `limits` и как `requests`.

```yaml
          resources:
            requests:
              cpu: 100m
              memory: 64Mi
            limits:
              cpu: 200m
              memory: 128Mi
```

## Что такое ResourceQuota {#quota}

**ResourceQuota** ограничивает общий расход ресурсов в одном namespace. Запрос, нарушающий квоту, API-сервер отклоняет с кодом `403 Forbidden` и пишет в сообщении, какое ограничение нарушено.

| Ключ квоты | Что ограничивает |
|---|---|
| `requests.cpu`, `requests.memory` | сумму `requests` всех подов |
| `limits.cpu`, `limits.memory` | сумму `limits` всех подов |
| `pods` | число подов в namespace |

Важное правило: если в namespace включена квота на `cpu` или `memory`, под обязан указать это значение, иначе система квот может отклонить его создание. Квота `requests.*` требует `requests`, квота `limits.*` — `limits`.

> [!NOTE] На существующие поды не влияет
> Изменение квоты не затрагивает уже созданные ресурсы: она проверяет только новые запросы.

## Практический пример {#example}

```yaml title="kvota.yaml"
apiVersion: v1
kind: ResourceQuota
metadata:
  name: jamoa-kvota
spec:
  hard:
    requests.cpu: 500m
    requests.memory: 256Mi
    pods: "3"
```

```terminal
$ kubectl -n dars apply -f kvota.yaml
resourcequota/jamoa-kvota created
$ kubectl -n dars describe resourcequota jamoa-kvota
Name:            jamoa-kvota
Namespace:       dars
Resource         Used  Hard
--------         ----  ----
pods             0     3
requests.cpu     0     500m
requests.memory  0     256Mi
```

`Hard` — предел, `Used` — сколько занято сейчас. Теперь попробуем создать под, который не указал ресурсы:

```terminal
$ kubectl -n dars run sinov --image=busybox:1.38 -- sleep 86400
Error from server (Forbidden): pods "sinov" is forbidden: failed quota: jamoa-kvota: must specify requests.cpu for: sinov; requests.memory for: sinov
```

Сообщение точное: контейнер `sinov` должен указать `requests.cpu` и `requests.memory`.

## Deployment молчит {#deployment}

Точно так же применим Deployment `ishchi` с контейнером без ресурсов (2 реплики, `busybox:1.38`, `sleep 86400`). На этот раз ошибки нет:

```terminal
$ kubectl -n dars apply -f ishchi.yaml
deployment.apps/ishchi created
$ kubectl -n dars get deployment ishchi
NAME     READY   UP-TO-DATE   AVAILABLE   AGE
ishchi   0/2     0            0           5s
$ kubectl -n dars get pods
No resources found in dars namespace.
$ kubectl -n dars get replicaset
NAME               DESIRED   CURRENT   READY   AGE
ishchi-c758fcbfd   2         0         0       5s
```

И Deployment, и ReplicaSet созданы, но нет ни одного пода. Под создаёт ReplicaSet, поэтому отказ получает он, и записан отказ в его событиях:

```terminal
$ kubectl -n dars describe replicaset -l app=ishchi | tail -n 2
  Warning  FailedCreate  4s               replicaset-controller  Error creating: pods "ishchi-c758fcbfd-cw4df" is forbidden: failed quota: jamoa-kvota: must specify requests.cpu for: ishchi; requests.memory for: ishchi
  Warning  FailedCreate  1s (x2 over 3s)  replicaset-controller  (combined from similar events): Error creating: pods "ishchi-c758fcbfd-fffr9" is forbidden: failed quota: jamoa-kvota: must specify requests.cpu for: ishchi; requests.memory for: ishchi
```

> [!NOTE] Если пода нет, смотреть на под бессмысленно
> `kubectl describe pod` и `kubectl logs` здесь не помогут: под вообще не создан. Поднимитесь на ступень выше — к ReplicaSet — или используйте `kubectl get events`.

## Первый путь: задать ресурсы в Deployment {#fix-resources}

Можно добавить `resources` контейнеру в манифесте или воспользоваться `kubectl set resources`:

```terminal
$ kubectl -n dars set resources deployment ishchi --requests=cpu=100m,memory=64Mi
deployment.apps/ishchi resource requirements updated
$ kubectl -n dars rollout status deployment ishchi --timeout=150s
…
deployment "ishchi" successfully rolled out
$ kubectl -n dars describe resourcequota jamoa-kvota
Name:            jamoa-kvota
Namespace:       dars
Resource         Used   Hard
--------         ----   ----
pods             2      3
requests.cpu     200m   500m
requests.memory  128Mi  256Mi
```

Два пода, каждый по 100m и 64Mi: `Used` показывает именно это.

## Второй путь: LimitRange {#limitrange}

**LimitRange** может задать `requests` и `limits` по умолчанию для каждого контейнера в namespace. Контейнеру, который не указал ресурсы, эти значения подставляются автоматически в момент создания пода.

```yaml title="standart.yaml"
apiVersion: v1
kind: LimitRange
metadata:
  name: standart
spec:
  limits:
    - type: Container
      defaultRequest:
        cpu: 50m
        memory: 32Mi
      default:
        cpu: 200m
        memory: 64Mi
```

`defaultRequest` — `requests` по умолчанию, `default` — `limits` по умолчанию. Теперь под `sinov`, отклонённый раньше, проходит:

```terminal
$ kubectl -n dars apply -f standart.yaml
limitrange/standart created
$ kubectl -n dars run sinov --image=busybox:1.38 -- sleep 86400
pod/sinov created
$ kubectl -n dars get pod sinov -o jsonpath='{.spec.containers[0].resources}{"\n"}'
{"limits":{"cpu":"200m","memory":"64Mi"},"requests":{"cpu":"50m","memory":"32Mi"}}
```

LimitRange действует только в момент приёма пода: уже существующие поды не меняются. Если Deployment без ресурсов стоит из-за квоты, то после добавления LimitRange очередная попытка ReplicaSet проходит. В учебной среде поды появились сами через несколько секунд после `kubectl apply -f standart.yaml`; если ждать не хочется, можно начать новое обновление командой `kubectl rollout restart deployment NAME`. [TEKSHIRISH: действие `rollout restart` именно на Deployment, остановленный квотой, в учебной среде не проверялось.]

## Когда квота исчерпана {#exceeded}

Сейчас в namespace три пода (`pods: 3/3`). Если масштабировать Deployment ещё:

```terminal
$ kubectl -n dars scale deployment ishchi --replicas=3
deployment.apps/ishchi scaled
$ kubectl -n dars get deployment ishchi
NAME     READY   UP-TO-DATE   AVAILABLE   AGE
ishchi   2/3     2            2           13s
$ kubectl -n dars get events --field-selector reason=FailedCreate --sort-by=.lastTimestamp | tail -n 1
1s          Warning   FailedCreate   replicaset/ishchi-85858cc6fc   (combined from similar events): Error creating: pods "ishchi-85858cc6fc-kw9tt" is forbidden: exceeded quota: jamoa-kvota, requested: pods=1, used: pods=3, limited: pods=3
```

Это другое сообщение: `exceeded quota` — значение указано, но выходит за предел. `requested`, `used` и `limited` говорят, чего не хватает.

## Частые ошибки {#mistakes}

- **Удалить или увеличить квоту.** Квоту обычно задаёт администратор кластера; задача — уложиться в неё.
- **Искать ошибку в поде.** Если под не создан, причина — в событиях ReplicaSet.
- **Указать значение не того вида.** Если квота считает `limits.*`, одних `requests` мало (и наоборот). Смотрите список `must specify …` в сообщении.
- **Указать слишком большое значение.** Значение каждого пода умножается на число реплик; сумма не должна превышать `Hard`.

## Итоги {#recap}

- ResourceQuota ограничивает сумму по namespace; `kubectl describe resourcequota` показывает `Used` и `Hard`.
- Там, где есть квота на вычислительные ресурсы, каждый контейнер обязан указать соответствующие `requests` или `limits`.
- Если под Deployment не создаётся, прочитайте событие `FailedCreate` в `kubectl describe replicaset`.
- Решений два: задать контейнеру `resources` или задать namespace значения по умолчанию через LimitRange.

::lab{id=k8s-resource-quota}
