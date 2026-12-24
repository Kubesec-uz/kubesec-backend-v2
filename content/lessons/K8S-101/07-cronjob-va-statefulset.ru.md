---
kind: lesson
course: K8S-101
module: 3
slug: cronjob-va-statefulset
locale: ru
title: "CronJob и StatefulSet: задания по расписанию и поды с постоянными именами"
summary: "Расписание CronJob, suspend и история Job; StatefulSet, headless Service и собственное DNS-имя каждой реплики."
duration: 20m
level: 2
goals:
  - "Читать и писать пять полей расписания CronJob"
  - "Определять по столбцам kubectl get cronjob и по поду Job, почему CronJob не работает"
  - "Приостанавливать и возобновлять CronJob, запускать его один раз вручную"
  - "Объяснять, чем StatefulSet отличается от Deployment"
  - "Писать headless Service и обращаться к реплике по её DNS-имени"
sources:
  - {title: "CronJob", url: "https://kubernetes.io/docs/concepts/workloads/controllers/cron-jobs/"}
  - {title: "StatefulSets", url: "https://kubernetes.io/docs/concepts/workloads/controllers/statefulset/"}
  - {title: "Service (Headless Services)", url: "https://kubernetes.io/docs/concepts/services-networking/service/"}
  - {title: "DNS for Services and Pods", url: "https://kubernetes.io/docs/concepts/services-networking/dns-pod-service/"}
relatedLabs: [k8s-cronjob-schedule, k8s-statefulset-headless]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Что нужно знать заранее {#prerequisites}

Логи пода (урок 1), Deployment (урок 2), Service и DNS-имена (урок 3), подключение ConfigMap как volume (урок 4).

## CronJob: Job по расписанию {#cronjob}

**Job** — разовое задание: его под выполняет работу и завершается. **CronJob** создаёт такие Job по повторяющемуся расписанию. Расписание записывается в `spec.schedule` пятью полями:

```text
┌───────────── минута (0 - 59)
│ ┌───────────── час (0 - 23)
│ │ ┌───────────── день месяца (1 - 31)
│ │ │ ┌───────────── месяц (1 - 12)
│ │ │ │ ┌───────────── день недели (0 - 6, с воскресенья по субботу)
│ │ │ │ │
* * * * *
```

| Расписание | Значение |
|---|---|
| `0 3 * * 1` | каждый понедельник в 03:00 |
| `*/2 * * * *` | каждые две минуты |
| `@hourly` | в начале каждого часа |
| `@daily` | каждый день в полночь |

`*` — «любое значение», `*/N` — «каждое N-е». Если часовой пояс не указан, расписание читается по местному времени kube-controller-manager.

```yaml title="eslatma.yaml"
apiVersion: batch/v1
kind: CronJob
metadata:
  name: eslatma
spec:
  schedule: "*/2 * * * *"
  jobTemplate:
    spec:
      template:
        spec:
          restartPolicy: Never
          containers:
            - name: eslatma
              image: busybox:1.38
              command: ["sh", "-c", "echo eslatma yuborildi"]
```

`jobTemplate` — шаблон создаваемых Job, а `template` внутри него — шаблон пода.

```terminal
$ kubectl -n dars apply -f eslatma.yaml
cronjob.batch/eslatma created
$ kubectl -n dars get cronjob eslatma
NAME      SCHEDULE      TIMEZONE   SUSPEND   ACTIVE   LAST SCHEDULE   AGE
eslatma   */2 * * * *   <none>     False     0        <none>          0s
```

`LAST SCHEDULE <none>` — ещё ни разу не запускался. Дождёмся чётной минуты (в этом примере прошло 78 секунд):

```terminal
$ kubectl -n dars get cronjob eslatma
NAME      SCHEDULE      TIMEZONE   SUSPEND   ACTIVE   LAST SCHEDULE   AGE
eslatma   */2 * * * *   <none>     False     0        4s              78s
$ kubectl -n dars get jobs
NAME               STATUS     COMPLETIONS   DURATION   AGE
eslatma-29967418   Complete   1/1           3s         4s
$ kubectl -n dars logs job/eslatma-29967418
eslatma yuborildi
$ kubectl -n dars get cronjob eslatma -o jsonpath='{.status.lastScheduleTime} {.status.lastSuccessfulTime}{"\n"}'
2026-12-23T16:58:00Z 2026-12-23T16:58:03Z
```

`status.lastScheduleTime` — когда CronJob запускался в последний раз, `status.lastSuccessfulTime` — когда он в последний раз завершился успешно. Если второе поле пусто, ни одно задание успешно не завершилось.

## Приостановка и ручной запуск {#suspend}

`spec.suspend: true` приостанавливает следующие запуски (уже начатые Job не затрагивает). Значение по умолчанию — `false`.

```terminal
$ kubectl -n dars patch cronjob eslatma -p '{"spec":{"suspend":true}}'
cronjob.batch/eslatma patched
$ kubectl -n dars get cronjob eslatma
NAME      SCHEDULE      TIMEZONE   SUSPEND   ACTIVE   LAST SCHEDULE   AGE
eslatma   */2 * * * *   <none>     True      0        5s              79s
```

Чтобы проверить шаблон, не дожидаясь расписания, можно вручную создать Job из CronJob (сработало и при приостановленном CronJob):

```terminal
$ kubectl -n dars create job eslatma-qolda --from=cronjob/eslatma
job.batch/eslatma-qolda created
$ kubectl -n dars wait job/eslatma-qolda --for=condition=Complete --timeout=90s
job.batch/eslatma-qolda condition met
```

Несколько полей можно изменить одним patch. API-сервер проверяет синтаксис расписания:

```terminal
$ kubectl -n dars patch cronjob eslatma -p '{"spec":{"schedule":"*/5 * * * *","suspend":false}}'
cronjob.batch/eslatma patched
$ kubectl -n dars patch cronjob eslatma -p '{"spec":{"schedule":"61 * * * *"}}'
The CronJob "eslatma" is invalid: spec.schedule: Invalid value: "61 * * * *": end of range (61) above maximum (59): 61
```

Изменение CronJob действует только на Job, созданные после него.

> [!WARNING] Если CronJob не работает, проверьте три места
> 1. Не стоит ли в столбце `SUSPEND` значение `True`? 2. Действительно ли `SCHEDULE` означает время, которое наступит? Синтаксически верное расписание может указывать на дату, которой нет в календаре: сверьте каждое поле со схемой выше. 3. Job создан, но не завершается? Посмотрите `kubectl get pods` и `kubectl describe pod`: например, при несуществующем image появится `ErrImagePull` из урока 2. Замените image командой `kubectl set image cronjob/NAME CONTAINER=IMAGE` или через patch. [TEKSHIRISH: работа `kubectl set image` с CronJob в учебной среде не проверялась; изменение полей через patch проверено.]

## StatefulSet: у каждого пода своё имя {#statefulset}

Поды Deployment взаимозаменяемы, и имена у них случайные. **StatefulSet** даёт каждому поду постоянную идентичность: поды создаются по одному шаблону, но не взаимозаменяемы.

- Имя пода: `<имя statefulset>-<порядковый номер>`, номера начинаются с 0 (`kv-0`, `kv-1`).
- По умолчанию поды создаются по порядку (0, затем 1, …): следующий начинается, когда предыдущий стал `Running` и `Ready`. Удаление — в обратном порядке.
- Для сетевых имён подов нужен **headless Service**, и создаёте его вы сами. StatefulSet указывает на него через `spec.serviceName`.

**Headless Service** — это Service с `clusterIP: None`. Ему не выделяется IP кластера, и запросы не распределяются; DNS на имя Service возвращает непосредственно адреса подов. Каждый под получает имя:

```text
<имя пода>.<имя service>.<namespace>.svc.cluster.local
```

```yaml title="kv.yaml"
apiVersion: v1
kind: Service
metadata:
  name: kv
spec:
  clusterIP: None
  selector:
    app: kv
  ports:
    - name: http
      port: 8080
---
apiVersion: apps/v1
kind: StatefulSet
metadata:
  name: kv
spec:
  serviceName: kv
  replicas: 2
  selector:
    matchLabels:
      app: kv
  template:
    metadata:
      labels:
        app: kv
    spec:
      containers:
        - name: kv
          image: busybox:1.38
          command: ["sh", "-c", "mkdir -p /tmp/www && echo \"men $(hostname)\" > /tmp/www/index.html && exec httpd -f -p 8080 -h /tmp/www"]
          ports:
            - name: http
              containerPort: 8080
```

Три вещи должны соответствовать друг другу: `selector` у Service и метка в шаблоне пода; `serviceName` и имя Service; порт Service и порт контейнера.

```terminal
$ kubectl -n dars apply -f kv.yaml
service/kv created
statefulset.apps/kv created
$ kubectl -n dars rollout status statefulset kv --timeout=150s
Waiting for 2 pods to be ready...
Waiting for 1 pods to be ready...
Waiting for 1 pods to be ready...
partitioned roll out complete: 2 new pods have been updated...
$ kubectl -n dars get statefulset kv
NAME   READY   AGE
kv     2/2     1s
$ kubectl -n dars get service kv
NAME   TYPE        CLUSTER-IP   EXTERNAL-IP   PORT(S)    AGE
kv     ClusterIP   None         <none>        8080/TCP   1s
```

Теперь проверим имена из пода `mijoz` (как в уроке 3). Имя Service возвращает адреса обоих подов, имя пода — адрес одного:

```terminal
$ kubectl -n dars exec mijoz -- nslookup kv.dars.svc.cluster.local
Server:		10.96.0.10
Address:	10.96.0.10:53


Name:	kv.dars.svc.cluster.local
Address: 10.244.0.106
Name:	kv.dars.svc.cluster.local
Address: 10.244.0.105

$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://kv-0.kv:8080/
men kv-0
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://kv-1.kv.dars.svc.cluster.local:8080/
men kv-1
```

Если удалить под, он вернётся с тем же именем; IP-адрес изменится (был 10.244.0.105), а имя продолжит работать:

```terminal
$ kubectl -n dars delete pod kv-0
pod "kv-0" deleted from dars namespace
$ kubectl -n dars get pods -l app=kv -o wide
NAME   READY   STATUS    RESTARTS   AGE   IP             …
kv-0   1/1     Running   0          0s    10.244.0.107   …
kv-1   1/1     Running   0          37s   10.244.0.106   …
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://kv-0.kv:8080/
men kv-0
```

> [!NOTE] Имя может разрешиться не сразу
> Согласно документации, DNS-имя нового пода может разрешиться не сразу: результат неудачного запроса, отправленного до создания пода, несколько секунд хранится в кеше. Немного подождите и повторите.

## Частые ошибки {#mistakes}

- **Удалить CronJob и создать заново.** Обычно это не нужно: `suspend`, `schedule` и image меняются в существующем объекте.
- **Исправить только расписание.** Если под Job не может запуститься, `lastSuccessfulTime` всё равно останется пустым.
- **Забыли `clusterIP: None` в Service.** Тогда Service — обычный `ClusterIP`, а не headless. В столбце `CLUSTER-IP` команды `kubectl get service` должно стоять `None`. Изменить `clusterIP` у существующего Service нельзя: удалите Service и создайте заново.
- **`serviceName` не равен имени Service** или selector не подходит метке пода. DNS-имя пода выдаётся через Service, указанный в `serviceName`, поэтому проверьте оба соответствия. [TEKSHIRISH: точный ответ DNS при этих двух ошибках в учебной среде не проверялся.]

## Итоги {#recap}

- CronJob = расписание (`schedule`) + шаблон Job (`jobTemplate`); `suspend: true` его приостанавливает.
- `SUSPEND` и `LAST SCHEDULE` в `kubectl get cronjob`, `status.lastSuccessfulTime` и состояние пода Job — три опоры диагностики.
- Поды StatefulSet называются `name-0`, `name-1`, … и создаются по порядку.
- Headless Service (`clusterIP: None`) + `serviceName` дают каждому поду имя `pod.service.namespace.svc.cluster.local`.

::lab{id=k8s-cronjob-schedule}

::lab{id=k8s-statefulset-headless}
