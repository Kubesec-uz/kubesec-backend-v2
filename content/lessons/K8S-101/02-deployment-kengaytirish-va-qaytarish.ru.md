---
kind: lesson
course: K8S-101
module: 1
slug: deployment-kengaytirish-va-qaytarish
locale: ru
title: "Deployment: масштабирование и откат обновления"
summary: "Как связаны Deployment, ReplicaSet и под, как менять число реплик, что такое история обновлений (rollout) и как откатить неудачное обновление командой kubectl rollout undo."
duration: 15m
level: 1
goals:
  - "Объяснять, как связаны Deployment, ReplicaSet и под"
  - "Менять число реплик командой kubectl scale и проверять результат"
  - "Различать, какое изменение создаёт новую ревизию, а какое нет"
  - "Возвращаться к прежней ревизии с помощью kubectl rollout history и rollout undo"
  - "Знать разницу между стратегиями RollingUpdate и Recreate"
sources:
  - {title: "Deployments", url: "https://kubernetes.io/docs/concepts/workloads/controllers/deployment/"}
  - {title: "kubectl scale", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_scale/"}
  - {title: "kubectl rollout history", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_rollout/kubectl_rollout_history/"}
  - {title: "kubectl rollout undo", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_rollout/kubectl_rollout_undo/"}
relatedLabs: [k8s-deployment-scale, k8s-rollout-undo]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Что нужно знать заранее {#prerequisites}

Нужно знать, что такое под, команды `kubectl get`, `kubectl logs` и метки (урок 1).

## Deployment, ReplicaSet, под {#chain}

Поды обычно не создают вручную. Вы описываете желаемое состояние в **Deployment**: какой image и сколько копий. Контроллер Deployment приводит фактическое состояние к желаемому. Делает он это через **ReplicaSet**: ReplicaSet поддерживает нужное число одинаковых подов.

```yaml title="salom.yaml"
apiVersion: apps/v1
kind: Deployment
metadata:
  name: salom
spec:
  replicas: 1
  selector:
    matchLabels:
      app: salom
  template:
    metadata:
      labels:
        app: salom
    spec:
      containers:
        - name: web
          image: busybox:1.38
          command: ["sh", "-c", "mkdir -p /tmp/www && echo \"salom, men $(hostname)\" > /tmp/www/index.html && exec httpd -f -p 8080 -h /tmp/www"]
          ports:
            - containerPort: 8080
```

`spec.replicas` — сколько подов нужно (если не указано, 1). `spec.template` — шаблон пода. `spec.selector` — по какой метке Deployment находит свои поды.

```terminal
$ kubectl -n dars apply -f salom.yaml
deployment.apps/salom created
$ kubectl -n dars rollout status deployment salom --timeout=120s
deployment "salom" successfully rolled out
$ kubectl -n dars get deployment,replicaset,pod
NAME                    READY   UP-TO-DATE   AVAILABLE   AGE
deployment.apps/salom   1/1     1            1           1s

NAME                              DESIRED   CURRENT   READY   AGE
replicaset.apps/salom-96f8ff45d   1         1         1       1s

NAME                        READY   STATUS    RESTARTS   AGE
pod/salom-96f8ff45d-6nfqb   1/1     Running   0          1s
```

Посмотрите на имена: имя ReplicaSet составлено из имени Deployment и хеша шаблона пода, а имя пода — из имени ReplicaSet.

## Масштабирование {#scale}

```terminal
$ kubectl -n dars scale deployment salom --replicas=3
deployment.apps/salom scaled
$ kubectl -n dars rollout status deployment salom --timeout=120s
deployment "salom" successfully rolled out
$ kubectl -n dars get deployment salom
NAME    READY   UP-TO-DATE   AVAILABLE   AGE
salom   3/3     3            3           2s
```

`READY 3/3` — из трёх запрошенных подов готовы три. Те же два числа можно прочитать прямо из API: первое — сколько вы запросили, второе — сколько подов готово.

```terminal
$ kubectl -n dars get deployment salom -o jsonpath='{.spec.replicas} {.status.readyReplicas}{"\n"}'
3 3
```

Вместо `kubectl scale` можно изменить `replicas` в манифесте и выполнить `kubectl apply`. Запрошенное число меняется сразу, а число готовых подов догоняет его, когда поды запустятся. Поэтому полезно дождаться с помощью `kubectl rollout status`.

Если удалить один из подов, ReplicaSet создаст вместо него новый:

```terminal
$ kubectl -n dars delete pod salom-96f8ff45d-6nfqb
pod "salom-96f8ff45d-6nfqb" deleted from dars namespace
$ kubectl -n dars get pods -l app=salom
NAME                    READY   STATUS    RESTARTS   AGE
salom-96f8ff45d-ccqw9   1/1     Running   0          35s
salom-96f8ff45d-dcsf9   1/1     Running   0          35s
salom-96f8ff45d-m9hqb   1/1     Running   0          34s
```

## Обновление и ревизии {#rollout}

Обновление (rollout) начинается, только когда меняется шаблон пода (`spec.template`): например, image или переменная окружения. Изменение числа реплик обновлением не считается. Каждое обновление создаёт новый ReplicaSet и новую **ревизию**.

```terminal
$ kubectl -n dars set env deployment/salom RANG=yashil
deployment.apps/salom env updated
$ kubectl -n dars rollout status deployment salom --timeout=120s
…
deployment "salom" successfully rolled out
$ kubectl -n dars get replicaset
NAME               DESIRED   CURRENT   READY   AGE
salom-695949f788   3         3         3       37s
salom-96f8ff45d    0         0         0       73s
$ kubectl -n dars rollout history deployment salom
deployment.apps/salom 
REVISION  CHANGE-CAUSE
1         <none>
2         <none>

```

Старый ReplicaSet не удалён, он уменьшен до 0 подов. Настройки прежней ревизии хранятся именно в нём; по умолчанию сохраняется 10 старых ReplicaSet (`spec.revisionHistoryLimit`). Посмотреть содержимое ревизии: `kubectl rollout history deployment salom --revision=2`.

## Сломанное обновление {#broken}

Теперь ошибёмся намеренно: укажем несуществующий тег image.

```terminal
$ kubectl -n dars set image deployment/salom web=busybox:9.99-yoq
deployment.apps/salom image updated
$ kubectl -n dars rollout status deployment salom --timeout=25s
error: timed out waiting for the condition
$ kubectl -n dars get pods -l app=salom
NAME                     READY   STATUS         RESTARTS   AGE
salom-695949f788-g5gqb   1/1     Running        0          70s
salom-695949f788-j9xcr   1/1     Running        0          72s
salom-695949f788-p72tc   1/1     Running        0          71s
salom-797cb87959-ltbn6   0/1     ErrImagePull   0          35s
```

Обновление остановилось. Новый под не может скачать image (`ErrImagePull`, позже `ImagePullBackOff`); причину называют события в `kubectl describe pod`. Старые поды при этом работают, потому что стратегия этого Deployment — `RollingUpdate`.

| Стратегия | Как работает |
|---|---|
| `RollingUpdate` (по умолчанию) | старые поды постепенно убираются, новые добавляются; по умолчанию `maxUnavailable` и `maxSurge` равны 25% |
| `Recreate` | сначала останавливаются все существующие поды, затем создаются новые |

> [!WARNING] Recreate и сломанная версия
> При `Recreate`, если новая версия не запускается, старых подов уже нет: приложение перестаёт отвечать полностью. Стратегию показывает `kubectl get deployment NAME -o jsonpath='{.spec.strategy}'`.

## Откат {#undo}

```terminal
$ kubectl -n dars rollout undo deployment salom
Warning: …
deployment.apps/salom rolled back
$ kubectl -n dars rollout status deployment salom --timeout=120s
deployment "salom" successfully rolled out
$ kubectl -n dars rollout history deployment salom
deployment.apps/salom 
REVISION  CHANGE-CAUSE
1         <none>
3         <none>
4         <none>

$ kubectl -n dars get deployment salom -o jsonpath='{.spec.template.spec.containers[0].image}{"\n"}'
busybox:1.38
```

`rollout undo` возвращает на одну ревизию назад. Обратите внимание на историю: ревизия 2 исчезла и вернулась под номером 4 — откат тоже считается новой ревизией. Строка `Warning` появилась, потому что Deployment создан через `kubectl apply`: откат не обновляет аннотацию `last-applied-configuration`, поэтому следующий `kubectl apply` может дать неожиданный результат.

Чтобы вернуться к конкретной ревизии, используйте `--to-revision`:

```terminal
$ kubectl -n dars rollout undo deployment salom --to-revision=1
Warning: …
deployment.apps/salom rolled back
$ kubectl -n dars rollout status deployment salom --timeout=120s
deployment "salom" successfully rolled out
$ kubectl -n dars get replicaset
NAME               DESIRED   CURRENT   READY   AGE
salom-695949f788   0         0         0       110s
salom-797cb87959   0         0         0       73s
salom-96f8ff45d    3         3         3       2m26s
```

Самый первый ReplicaSet снова в работе.

## Частые ошибки {#mistakes}

- **Смотреть только на запрошенное число.** `spec.replicas`, равное 3, ещё не значит, что три пода готовы. Проверяйте столбец `READY` или `status.readyReplicas`.
- **«Чинить» сломанное обновление уменьшением до 0.** `--replicas=0` прячет ошибку, но и приложения больше нет. Правильный путь — вернуться к работавшей ревизии.
- **Откатываться, не зная, какая ревизия работала.** Сначала посмотрите содержимое ревизии: `rollout history --revision=N`.
- **Менять ReplicaSet вручную.** ReplicaSet, принадлежащими Deployment, управляет Deployment; вносите изменения в него.

## Итоги {#recap}

- Deployment → ReplicaSet → поды; нужное число в `spec.replicas`, готовые — в `status.readyReplicas`.
- `kubectl scale --replicas=N` меняет число и не создаёт новую ревизию.
- Каждое изменение шаблона пода — новая ревизия; история в `kubectl rollout history`.
- `kubectl rollout undo` возвращает к предыдущей ревизии, `--to-revision=N` — к конкретной.
- При стратегии `Recreate` сломанное обновление полностью останавливает приложение.

::lab{id=k8s-deployment-scale}

::lab{id=k8s-rollout-undo}
