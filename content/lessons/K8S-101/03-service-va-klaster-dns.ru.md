---
kind: lesson
course: K8S-101
module: 2
slug: service-va-klaster-dns
locale: ru
title: "Service и DNS кластера: постоянный адрес для подов"
summary: "Как Service находит поды по меткам, чем port отличается от targetPort, что такое EndpointSlice, какие DNS-имена действуют внутри кластера и как создать Service манифестом или командой kubectl expose."
duration: 15m
level: 1
goals:
  - "Объяснять, почему обращаются к Service, а не к IP-адресу пода"
  - "Писать манифест Service: selector, port и targetPort"
  - "Проверять по EndpointSlice, каким подам Service отправляет запросы"
  - "Обращаться к Service изнутри кластера по DNS-имени"
  - "Узнавать признак неверного targetPort"
sources:
  - {title: "Service", url: "https://kubernetes.io/docs/concepts/services-networking/service/"}
  - {title: "DNS for Services and Pods", url: "https://kubernetes.io/docs/concepts/services-networking/dns-pod-service/"}
  - {title: "EndpointSlices", url: "https://kubernetes.io/docs/concepts/services-networking/endpoint-slices/"}
  - {title: "kubectl expose", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_expose/"}
  - {title: "Debug Services", url: "https://kubernetes.io/docs/tasks/debug/debug-application/debug-service/"}
relatedLabs: [k8s-service-expose]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Что нужно знать заранее {#prerequisites}

Deployment и его поды (урок 2), метки и выбор через `-l` (урок 1). Нужно также понимать, что такое порт и как отправляется HTTP-запрос.

## Зачем нужен Service {#why}

У каждого пода свой IP-адрес, но поды временны: когда Deployment заменяет под, у нового пода другой адрес. **Service** — способ открыть доступ к сетевому приложению, которое работает в одном или нескольких подах: он даёт набору подов одно постоянное имя и адрес.

Каким подам служит Service, обычно определяет **selector**: выбираются поды с подходящей меткой. Контроллер Service непрерывно ищет подходящие поды и обновляет их список в объектах **EndpointSlice**.

## port и targetPort {#ports}

| Поле | Значение |
|---|---|
| `port` | собственный порт Service: к нему обращается клиент |
| `targetPort` | порт, который слушает контейнер в поде: туда Service отправляет запрос |

Если `targetPort` не указан, он считается равным `port`. В `targetPort` вместо числа можно написать имя порта контейнера (если порту в шаблоне пода задано `name`).

Тип Service по умолчанию — `ClusterIP`: он получает внутренний IP-адрес кластера и доступен только изнутри кластера.

## Практический пример {#example}

В namespace `dars` работает Deployment `salom` из урока 2 с двумя репликами; контейнер слушает порт 8080 и возвращает имя своего пода. Для проверки есть ещё под `mijoz` (`busybox:1.38`, `sleep 86400`).

```terminal
$ kubectl -n dars get pods -o wide --show-labels
NAME                    READY   STATUS    RESTARTS   AGE   IP            NODE   …   LABELS
mijoz                   1/1     Running   0          2s    10.244.0.86   …          app=mijoz
salom-96f8ff45d-964bc   1/1     Running   0          2s    10.244.0.88   …          app=salom,pod-template-hash=96f8ff45d
salom-96f8ff45d-pv7ld   1/1     Running   0          2s    10.244.0.87   …          app=salom,pod-template-hash=96f8ff45d
```

Service ещё нет, поэтому имя `salom` ничего не значит:

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom/
wget: bad address 'salom'
command terminated with exit code 1
```

Напишем Service: запрос на порт 80 должен попадать на порт 8080 подов `app=salom`.

```yaml title="salom-svc.yaml"
apiVersion: v1
kind: Service
metadata:
  name: salom
spec:
  selector:
    app: salom
  ports:
    - port: 80
      targetPort: 8080
```

```terminal
$ kubectl -n dars apply -f salom-svc.yaml
service/salom created
$ kubectl -n dars get service salom -o wide
NAME    TYPE        CLUSTER-IP      EXTERNAL-IP   PORT(S)   AGE   SELECTOR
salom   ClusterIP   10.96.162.212   <none>        80/TCP    0s    app=salom
$ kubectl -n dars get endpointslices -l kubernetes.io/service-name=salom
NAME          ADDRESSTYPE   PORTS   ENDPOINTS                 AGE
salom-p8st6   IPv4          8080    10.244.0.87,10.244.0.88   1s
```

Адреса в столбце `ENDPOINTS` — это IP двух подов `salom` из вывода выше, `PORTS` — это `targetPort`. Значит, Service нашёл поды. Теперь отправим запрос из `mijoz`:

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom/
salom, men salom-96f8ff45d-964bc
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom/
salom, men salom-96f8ff45d-pv7ld
```

Запросы распределяются между подами, но не строго по очереди: в учебной среде из четырёх запросов подряд на три ответил первый под и на один — второй.

> [!NOTE] Откуда проверять
> В этом уроке запросы отправлялись из пода `mijoz` внутри кластера через `kubectl exec`. Из терминала лабораторной к имени Service можно обращаться и напрямую. [TEKSHIRISH: то, что терминал лабораторной — под внутри кластера, написано в документации платформы; в учебной среде терминал находится вне кластера, поэтому проверить не удалось.]

## DNS-имена {#dns}

DNS кластера создаёт запись для каждого Service. Полное имя имеет вид `<service>.<namespace>.svc.<домен-кластера>`; домен кластера обычно `cluster.local`.

| Откуда | Какого имени достаточно |
|---|---|
| Из пода в том же namespace | `salom` |
| Из пода в другом namespace | `salom.dars` |
| Откуда угодно | `salom.dars.svc.cluster.local` |

Имя без namespace ищется только в namespace самого пода.

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom.dars.svc.cluster.local/
salom, men salom-96f8ff45d-pv7ld
$ kubectl -n dars exec mijoz -- nslookup salom.dars.svc.cluster.local
Server:		10.96.0.10
Address:	10.96.0.10:53


Name:	salom.dars.svc.cluster.local
Address: 10.96.162.212

```

Имя превращается в адрес `CLUSTER-IP` самого Service, а не в адрес пода.

## kubectl expose {#expose}

Service можно создать и без манифеста. `kubectl expose` берёт selector из указанного ресурса (здесь — из Deployment):

```terminal
$ kubectl -n dars expose deployment salom --name=salom2 --port=80 --target-port=8080
service/salom2 exposed
$ kubectl -n dars get service salom2 -o jsonpath='{.spec.selector}{"\n"}'
{"app":"salom"}
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom2/
salom, men salom-96f8ff45d-pv7ld
```

Если `--name` не задан, имя Service совпадает с именем ресурса.

## Частые ошибки {#mistakes}

**`targetPort` не равен порту контейнера.** Изменим `targetPort` на 80 (контейнер слушает 8080):

```terminal
$ kubectl -n dars patch service salom --type merge -p '{"spec":{"ports":[{"port":80,"targetPort":80}]}}'
service/salom patched
$ kubectl -n dars get endpointslices -l kubernetes.io/service-name=salom
NAME          ADDRESSTYPE   PORTS   ENDPOINTS                 AGE
salom-p8st6   IPv4          80      10.244.0.87,10.244.0.88   11s
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom/
wget: can't connect to remote host (10.96.162.212): Connection refused
command terminated with exit code 1
```

Поды найдены, но в столбце `PORTS` стоит 80, а там никто не слушает. Существование объекта Service не означает, что приложение отвечает: всегда проверяйте запросом.

**Обращение к порту контейнера, а не к порту Service.** Service слушает только `port`:

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom:8080/
wget: download timed out
command terminated with exit code 1
```

**Selector не подходит ни одному поду.** Тогда `ENDPOINTS` пуст; этот случай подробно разобран в уроке 5.

> [!NOTE] Изменение может сработать не сразу
> После создания или изменения Service сетевым правилам может понадобиться секунда-другая на обновление. В учебной среде запрос, отправленный сразу после изменения, иногда возвращал прежний результат.

## Итоги {#recap}

- Service даёт набору подов постоянное имя и адрес; поды он находит через selector (метки).
- `port` — для клиента, `targetPort` — порт, который слушает контейнер.
- `kubectl get endpointslices -l kubernetes.io/service-name=NAME` показывает, куда Service отправляет запросы на самом деле.
- Внутри кластера имя Service работает через DNS: `name`, `name.namespace` или полное `name.namespace.svc.cluster.local`.
- После создания проверьте запросом из пода внутри кластера.

::lab{id=k8s-service-expose}
