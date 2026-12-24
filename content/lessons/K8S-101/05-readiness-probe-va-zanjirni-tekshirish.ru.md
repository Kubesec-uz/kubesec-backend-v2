---
kind: lesson
course: K8S-101
module: 2
slug: readiness-probe-va-zanjirni-tekshirish
locale: ru
title: "Readiness probe и проверка Service, который не отвечает"
summary: "Что делает readiness probe и как неверная проверка останавливает Service; порядок проверки цепочки от клиента до приложения звено за звеном."
duration: 18m
level: 2
goals:
  - "Объяснять назначение readiness probe и три её вида"
  - "Находить по событиям kubectl describe, почему под не Ready"
  - "Исправлять probe, не удаляя её"
  - "Когда Service не отвечает, по очереди проверять DNS, selector, порт и приложение"
  - "По сообщению об ошибке wget предполагать, в каком звене неисправность"
sources:
  - {title: "Liveness, Readiness, and Startup Probes", url: "https://kubernetes.io/docs/concepts/configuration/liveness-readiness-startup-probes/"}
  - {title: "Configure Liveness, Readiness and Startup Probes", url: "https://kubernetes.io/docs/tasks/configure-pod-container/configure-liveness-readiness-startup-probes/"}
  - {title: "Pod Lifecycle", url: "https://kubernetes.io/docs/concepts/workloads/pods/pod-lifecycle/"}
  - {title: "Debug Services", url: "https://kubernetes.io/docs/tasks/debug/debug-application/debug-service/"}
  - {title: "EndpointSlices", url: "https://kubernetes.io/docs/concepts/services-networking/endpoint-slices/"}
  - {title: "Service", url: "https://kubernetes.io/docs/concepts/services-networking/service/"}
relatedLabs: [k8s-readiness-probe, k8s-broken-chain]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Что нужно знать заранее {#prerequisites}

Service, selector, `port` и `targetPort`, EndpointSlice (урок 3), подключение ConfigMap как volume (урок 4) и чтение вывода `kubectl describe`.

## Что такое readiness probe {#probe}

То, что контейнер запущен, ещё не значит, что приложение готово принимать запросы. **Readiness probe** определяет, когда контейнер может принимать трафик. Kubelet повторяет проверку на протяжении всей жизни контейнера. Если проверка не проходит, под не становится `Ready`, и Service не отправляют ему запросы. Контейнер при этом не перезапускается (это задача liveness probe).

| Вид | Когда успешна |
|---|---|
| `httpGet` | код ответа HTTP от 200 до 399 |
| `tcpSocket` | удаётся открыть соединение с указанным портом |
| `exec` | команда внутри контейнера завершается с кодом 0 |

| Поле | Значение | По умолчанию |
|---|---|---|
| `periodSeconds` | интервал между проверками | 10 |
| `timeoutSeconds` | сколько ждёт одна проверка | 1 |
| `failureThreshold` | после скольких неудач подряд проверка считается проваленной | 3 |
| `successThreshold` | после скольких успехов подряд контейнер считается готовым | 1 |

## Практический пример: неверная probe {#example}

Приложение `katalog` слушает порт 8080 (имя порта `http`), а probe обращается к порту 8081:

```yaml title="katalog.yaml (фрагмент шаблона пода)"
      containers:
        - name: web
          image: busybox:1.38
          command: ["sh", "-c", "mkdir -p /tmp/www && echo katalog > /tmp/www/index.html && exec httpd -f -p 8080 -h /tmp/www"]
          ports:
            - name: http
              containerPort: 8080
          readinessProbe:
            httpGet:
              path: /
              port: 8081
            periodSeconds: 5
            failureThreshold: 2
```

Перед ним стоит Service `katalog` (`port: 80`, `targetPort: http`). Через двадцать секунд:

```terminal
$ kubectl -n dars get pods
NAME                      READY   STATUS    RESTARTS   AGE
katalog-6949649f4-p7872   0/1     Running   0          21s
katalog-6949649f4-pkcdk   0/1     Running   0          21s
mijoz                     1/1     Running   0          21s
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://katalog/
wget: can't connect to remote host (10.96.103.102): Connection refused
command terminated with exit code 1
```

`STATUS Running`, но `READY 0/1` и `RESTARTS 0`: контейнер работает, просто не считается готовым. Причина — в событиях пода:

```terminal
$ kubectl -n dars describe pod katalog-6949649f4-p7872 | grep -E 'Readiness|Ready '
    Readiness:      http-get http://:8081/ delay=0s timeout=1s period=5s #success=1 #failure=2
  Ready                       False 
  ContainersReady             False 
  Warning  Unhealthy  0s (x6 over 21s)  kubelet            spec.containers{web}: Readiness probe failed: Get "http://10.244.0.93:8081/": dial tcp 10.244.0.93:8081: connect: connection refused
```

Записано, что именно запросила probe (`http://…:8081/`) и какой ответ получила (`connection refused`). Теперь проверим изнутри контейнера, на что приложение отвечает на самом деле:

```terminal
$ kubectl -n dars exec katalog-6949649f4-p7872 -- wget -qO- -T 3 http://localhost:8080/
katalog
$ kubectl -n dars exec katalog-6949649f4-p7872 -- wget -qO- -T 3 http://localhost:8081/
wget: can't connect to remote host (127.0.0.1): Connection refused
command terminated with exit code 1
```

Приложение исправно, probe смотрит не туда. В EndpointSlice адреса подов есть, но они помечены как неготовые; а в `kubectl describe service` поле `Endpoints` пустое:

```terminal
$ kubectl -n dars get endpointslices -l kubernetes.io/service-name=katalog -o jsonpath='{range .items[*].endpoints[*]}{.addresses[0]} ready={.conditions.ready}{"\n"}{end}'
10.244.0.92 ready=false
10.244.0.93 ready=false
```

> [!WARNING] Не полагайтесь на столбец ENDPOINTS
> Столбец `ENDPOINTS` в `kubectl get endpointslices` показал и адреса неготовых подов. Готовность подов смотрите в столбце `READY` команды `kubectl get pods` или в `conditions.ready`, как выше.

Исправим probe: вместо номера порта напишем имя порта контейнера. Здесь использован JSON patch; тот же результат даст правка манифеста и `kubectl apply`:

```terminal
$ kubectl -n dars patch deployment katalog --type json -p '[{"op":"replace","path":"/spec/template/spec/containers/0/readinessProbe/httpGet/port","value":"http"}]'
deployment.apps/katalog patched
$ kubectl -n dars rollout status deployment katalog --timeout=150s
…
deployment "katalog" successfully rolled out
$ kubectl -n dars get pods -l app=katalog
NAME                       READY   STATUS    RESTARTS   AGE
katalog-7bcdcd8f4d-w5ztp   1/1     Running   0          36s
katalog-7bcdcd8f4d-xscdw   1/1     Running   0          36s
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://katalog/
katalog
```

> [!WARNING] Удалить probe — не решение
> Если удалить probe, поды станут `Ready`, но кластер больше не проверяет, отвечает ли приложение на самом деле. Настройте probe на проверку, на которую приложение действительно отвечает.

## Проверка цепочки звено за звеном {#chain}

Путь запроса: клиент → DNS-имя → Service → EndpointSlice → порт пода → приложение. Если ответа нет, проверяйте в этом порядке:

| Вопрос | Команда |
|---|---|
| Есть ли Service, разрешается ли имя? | `kubectl get service`, внутри клиента `nslookup NAME.NAMESPACE.svc.cluster.local` |
| Подходит ли selector подам? | `kubectl get service NAME -o wide`, `kubectl get pods --show-labels` |
| Готовы ли поды? | `kubectl get pods` |
| Равен ли `targetPort` порту контейнера? | `kubectl describe service NAME`, `ports` в шаблоне пода |
| Отвечает ли сам под? | из клиента `wget http://POD_IP:PORT/` или внутри пода `wget http://localhost:PORT/` |

Пример: допустим, в selector Service `katalog` ошибка (`app=catalog`).

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://katalog/
wget: can't connect to remote host (10.96.103.102): Connection refused
command terminated with exit code 1
$ kubectl -n dars get endpointslices -l kubernetes.io/service-name=katalog
NAME            ADDRESSTYPE   PORTS     ENDPOINTS   AGE
katalog-74djj   IPv4          <unset>   <unset>     66s
$ kubectl -n dars get service katalog -o wide
NAME      TYPE        CLUSTER-IP      EXTERNAL-IP   PORT(S)   AGE   SELECTOR
katalog   ClusterIP   10.96.103.102   <none>        80/TCP    66s   app=catalog
$ kubectl -n dars get pods --show-labels
NAME                       READY   STATUS    RESTARTS   AGE   LABELS
katalog-7bcdcd8f4d-w5ztp   1/1     Running   0          43s   app=katalog,pod-template-hash=7bcdcd8f4d
katalog-7bcdcd8f4d-xscdw   1/1     Running   0          43s   app=katalog,pod-template-hash=7bcdcd8f4d
mijoz                      1/1     Running   0          66s   app=mijoz
```

Имя разрешается (wget нашёл IP-адрес), но `ENDPOINTS` пуст: selector — `app=catalog`, а у подов `app=katalog`. Если обратиться к поду напрямую, он отвечает — значит, неисправность в Service:

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://10.244.0.96:8080/
katalog
$ kubectl -n dars patch service katalog --type merge -p '{"spec":{"selector":{"app":"katalog"}}}'
service/katalog patched
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://katalog/
katalog
```

Исправив одну неисправность, повторите проверку с начала: неисправностей может быть несколько.

## О чём говорит сообщение об ошибке {#symptoms}

Сообщения в этой таблице получены в примерах этого урока и урока 3:

| Ответ `wget` | Куда смотреть |
|---|---|
| `bad address 'NAME'` | такого Service нет или неверно имя/namespace |
| `Connection refused` (с IP Service) | нет готовых endpoint (selector, readiness) или неверен `targetPort` |
| `download timed out` | у Service нет такого `port` |
| `server returned error: HTTP/1.1 404 Not Found` | запрос дошёл до приложения, но такой страницы (файла) в нём нет |

В последнем случае сеть в порядке: посмотрите изнутри пода, что отдаёт приложение (например, `kubectl exec POD -- ls DIR`), и проверьте, что файлы лежат под тем именем, которого ждёт приложение.

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://katalog/yoq.html
wget: server returned error: HTTP/1.1 404 Not Found
command terminated with exit code 1
```

## Частые ошибки {#mistakes}

- **Найти одну неисправность и остановиться.** После каждого исправления снова отправляйте запрос из клиента.
- **Смотреть только на Service.** Даже при верном Service ответа не будет, если поды не готовы или приложение не находит страницу.
- **Отключить probe** или направить её на путь/порт, на который приложение не отвечает.
- **Изменить шаблон пода и не дождаться.** Изменение вступает в силу с новыми подами: дождитесь `kubectl rollout status`.

## Итоги {#recap}

- Readiness probe определяет, готов ли под принимать трафик; если она не проходит, под работает, но Service его не использует.
- Причина — в событиях `kubectl describe pod`: что запросила probe и какой получила ответ.
- Цепочка: DNS → Service → selector/EndpointSlice → `targetPort` → приложение. Проверяйте каждое звено отдельно.
- Сообщение `wget` указывает на звено: `bad address`, `Connection refused`, `timed out`, `404`.

::lab{id=k8s-readiness-probe}

::lab{id=k8s-broken-chain}
