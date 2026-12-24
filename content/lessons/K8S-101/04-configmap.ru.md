---
kind: lesson
course: K8S-101
module: 2
slug: configmap
locale: ru
title: "ConfigMap: настройки отдельно от image"
summary: "Как создать ConfigMap из литерала и из файла, передать его в под как переменную окружения или файл и найти причину, по которой под не запускается из-за отсутствующего ConfigMap."
duration: 15m
level: 1
goals:
  - "Объяснять, зачем нужен ConfigMap и что в нём хранить нельзя"
  - "Создавать ConfigMap из литерала и из файла командой kubectl create configmap и управлять именем ключа"
  - "Передавать ключ ConfigMap в контейнер как переменную окружения"
  - "Подключать ConfigMap как volume и получать ключи в виде файлов"
  - "Находить причину состояния CreateContainerConfigError"
sources:
  - {title: "ConfigMaps", url: "https://kubernetes.io/docs/concepts/configuration/configmap/"}
  - {title: "Configure a Pod to Use a ConfigMap", url: "https://kubernetes.io/docs/tasks/configure-pod-container/configure-pod-configmap/"}
relatedLabs: [k8s-configmap-env]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Что нужно знать заранее {#prerequisites}

Нужно уметь смотреть состояние Deployment и пода через `kubectl get` и `kubectl describe` и знать `kubectl rollout status` (урок 2). Вспомните также, что такое переменная окружения (environment variable).

## Что такое ConfigMap {#what}

Чтобы один image работал в разных средах с разными настройками, настройки не записывают в сам image. **ConfigMap** — объект API, который хранит неконфиденциальные данные в виде пар `ключ: значение`. Под может использовать его тремя способами: как переменную окружения, как аргумент команды или как файл в volume.

Запомните:

- ConfigMap и под, который его использует, должны находиться в **одном namespace**.
- Данные в ConfigMap не должны превышать 1 MiB.
- В имени ключа допустимы только буквы, цифры, `-`, `_` и `.`.

> [!SECURITY] Не для секретных данных
> ConfigMap не обеспечивает ни секретности, ни шифрования. Для паролей, токенов и ключей используется Secret.

## Создание ConfigMap {#create}

| Способ | Команда | Имя ключа |
|---|---|---|
| Литерал | `--from-literal=key=value` | задаёте вы |
| Файл | `--from-file=file.txt` | имя файла (`file.txt`) |
| Файл со своим ключом | `--from-file=key=file.txt` | задаёте вы |

Разница между второй и третьей строкой важна. При создании из файла ключ по умолчанию равен имени файла, а значение — содержимому файла:

```terminal
$ echo 'Xush kelibsiz!' > tabrik.txt
$ kubectl -n dars create configmap sinov --from-file=tabrik.txt
configmap/sinov created
$ kubectl -n dars get configmap sinov -o jsonpath='{.data}{"\n"}'
{"tabrik.txt":"Xush kelibsiz!\n"}
$ kubectl -n dars create configmap sinov2 --from-file=matn=tabrik.txt
configmap/sinov2 created
$ kubectl -n dars get configmap sinov2 -o jsonpath='{.data}{"\n"}'
{"matn":"Xush kelibsiz!\n"}
```

Символ новой строки в конце файла (`\n`) тоже входит в значение.

## Как переменная окружения {#env}

Deployment `xabar` берёт переменную `XABAR` из ключа `matn` в ConfigMap `xabar-sozlama` и пишет её в лог:

```yaml title="xabar.yaml"
apiVersion: apps/v1
kind: Deployment
metadata:
  name: xabar
spec:
  replicas: 1
  selector:
    matchLabels:
      app: xabar
  template:
    metadata:
      labels:
        app: xabar
    spec:
      containers:
        - name: xabar
          image: busybox:1.38
          command: ["sh", "-c", "echo \"xabar: $XABAR\"; exec sleep 86400"]
          env:
            - name: XABAR
              valueFrom:
                configMapKeyRef:
                  name: xabar-sozlama
                  key: matn
```

ConfigMap ещё нет. Всё равно применим Deployment и посмотрим, что произойдёт:

```terminal
$ kubectl -n dars apply -f xabar.yaml
deployment.apps/xabar created
$ kubectl -n dars get pods
NAME                     READY   STATUS                       RESTARTS   AGE
xabar-7cf9858c94-lk29w   0/1     CreateContainerConfigError   0          6s
```

`CreateContainerConfigError` — kubelet не смог собрать конфигурацию контейнера. Причина записана в конце событий (events) пода:

```terminal
$ kubectl -n dars describe pod xabar-7cf9858c94-lk29w | tail -n 1
  Warning  Failed     6s (x2 over 6s)  kubelet            spec.containers{xabar}: Error: configmap "xabar-sozlama" not found
```

То же сказано в документации: под, который ссылается на несуществующий ConfigMap (или на отсутствующий в нём ключ), не запустится, если ссылка не помечена как `optional`. Создадим ConfigMap:

```terminal
$ kubectl -n dars create configmap xabar-sozlama --from-literal=matn='Assalomu alaykum'
configmap/xabar-sozlama created
$ kubectl -n dars rollout status deployment xabar --timeout=150s
Waiting for deployment "xabar" rollout to finish: 0 of 1 updated replicas are available...
deployment "xabar" successfully rolled out
$ kubectl -n dars get pods
NAME                     READY   STATUS    RESTARTS   AGE
xabar-7cf9858c94-lk29w   1/1     Running   0          14s
$ kubectl -n dars logs deployment/xabar
xabar: Assalomu alaykum
```

Имя пода не изменилось: kubelet раз за разом пытался запустить тот же под и справился, когда появился ConfigMap. Между попытками есть пауза, поэтому приходится подождать несколько секунд.

## Если значение изменилось {#update}

Заменим значение в ConfigMap и посмотрим на работающий контейнер:

```terminal
$ kubectl -n dars create configmap xabar-sozlama --from-literal=matn='Xayrli kun' --dry-run=client -o yaml | kubectl -n dars apply -f -
…
configmap/xabar-sozlama configured
$ kubectl -n dars exec deployment/xabar -- sh -c 'echo $XABAR'
Assalomu alaykum
$ kubectl -n dars rollout restart deployment xabar
deployment.apps/xabar restarted
$ kubectl -n dars rollout status deployment xabar --timeout=150s
…
deployment "xabar" successfully rolled out
$ kubectl -n dars exec deployment/xabar -- sh -c 'echo $XABAR'
Xayrli kun
```

> [!WARNING] Переменная окружения сама не обновляется
> Значение ConfigMap, полученное как переменная окружения, автоматически не обновляется: под нужно перезапустить. Удобный способ — `kubectl rollout restart`.

Приём `--dry-run=client -o yaml | kubectl apply -f -` из первой команды нужен, чтобы перезаписать существующий ConfigMap: сам `kubectl create` существующий объект не меняет. На месте `…` выводится предупреждение `kubectl apply`, потому что ConfigMap изначально был создан не через `apply`.

## Как файл (volume) {#volume}

Когда ConfigMap подключён как volume, каждый ключ становится файлом в этом каталоге: имя файла — ключ, содержимое — значение.

```yaml title="sahifa.yaml"
apiVersion: v1
kind: Pod
metadata:
  name: sahifa
spec:
  containers:
    - name: web
      image: busybox:1.38
      command: ["httpd", "-f", "-p", "8080", "-h", "/www"]
      volumeMounts:
        - name: sayt
          mountPath: /www
  volumes:
    - name: sayt
      configMap:
        name: sayt-fayllari
```

```terminal
$ kubectl -n dars create configmap sayt-fayllari --from-literal=index.html='<h1>Bosh sahifa</h1>' --from-literal=aloqa.txt='tel: 000'
configmap/sayt-fayllari created
$ kubectl -n dars apply -f sahifa.yaml
pod/sahifa created
$ kubectl -n dars wait pod/sahifa --for=condition=Ready --timeout=120s
pod/sahifa condition met
$ kubectl -n dars exec sahifa -- ls /www
aloqa.txt
index.html
$ kubectl -n dars exec sahifa -- wget -qO- http://localhost:8080/
<h1>Bosh sahifa</h1>
```

Если файлу нужно другое имя, в списке `items` указывают ключ и путь (`path`). Тогда в каталоге появляются только перечисленные ключи:

```yaml
  volumes:
    - name: sayt
      configMap:
        name: sayt-fayllari
        items:
          - key: aloqa.txt
            path: kontakt.txt
```

```terminal
$ kubectl -n dars exec sahifa2 -- ls /www
kontakt.txt
```

## Частые ошибки {#mistakes}

**Неверное имя ключа.** Если ConfigMap есть, но в нём нет ключа, который запросил под, состояние то же — `CreateContainerConfigError`, а сообщение другое:

```terminal
$ kubectl -n dars describe pod kalit-xato | tail -n 1
  Warning  Failed     5s (x2 over 5s)  kubelet            spec.containers{c}: Error: couldn't find key xabar in ConfigMap dars/xabar-sozlama
```

Эта ошибка часто появляется после `--from-file=file.txt`: ключом стало имя файла, а не то имя, которого вы ждали. После создания проверьте ключи командой `kubectl get configmap NAME -o jsonpath='{.data}'`.

**ConfigMap создан в другом namespace.** Если забыть `-n`, ConfigMap попадёт в `default`, и под его не найдёт.

**Значение изменили, а под не перезапустили.** Переменная окружения остаётся со старым значением.

## Итоги {#recap}

- ConfigMap хранит неконфиденциальные настройки в виде `ключ: значение` и находится в одном namespace с подом.
- `--from-literal=key=value` и `--from-file=key=file` — способы, где имя ключа задаёте вы; при `--from-file=file` ключ равен имени файла.
- Нет ConfigMap или нет ключа — `CreateContainerConfigError`; точную причину называют события в `kubectl describe pod`.
- Чтобы переменная окружения обновилась, под перезапускают; в volume каждый ключ — отдельный файл.

::lab{id=k8s-configmap-env}
