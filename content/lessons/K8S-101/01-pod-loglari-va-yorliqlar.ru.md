---
kind: lesson
course: K8S-101
module: 1
slug: pod-loglari-va-yorliqlar
locale: ru
title: "Pod, его логи и метки"
summary: "Что такое Pod, как читать строки, которые пишет контейнер, командой kubectl logs и как добавлять, менять и удалять метки объекта командой kubectl label."
duration: 12m
level: 1
goals:
  - "Знать, что такое Pod, и читать его состояние в выводе kubectl get"
  - "Читать логи пода командой kubectl logs: целиком, последние строки или по метке"
  - "Выделять нужную строку из логов с помощью grep"
  - "Добавлять, заменять и удалять метки командой kubectl label"
  - "Выбирать объекты по метке (-l)"
sources:
  - {title: "Pods", url: "https://kubernetes.io/docs/concepts/workloads/pods/"}
  - {title: "Logging Architecture", url: "https://kubernetes.io/docs/concepts/cluster-administration/logging/"}
  - {title: "kubectl logs", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_logs/"}
  - {title: "Labels and Selectors", url: "https://kubernetes.io/docs/concepts/overview/working-with-objects/labels/"}
  - {title: "kubectl label", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_label/"}
relatedLabs: [k8s-pod-logs]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Что нужно знать заранее {#prerequisites}

Достаточно уметь вводить команды в терминале и читать файл YAML. Нужно и общее представление о контейнере: это изолированный процесс, запущенный из одного image.

## Что такое Pod {#pod}

Kubernetes запускает контейнер не сам по себе, а внутри **пода**. Согласно документации, Pod — наименьшая единица, которую можно создать и которой можно управлять в Kubernetes: он состоит из одного или нескольких контейнеров с общими ресурсами хранения и сети.

Каждый под находится в каком-то **namespace**. В `kubectl` namespace задаётся флагом `-n`; если его не указать, команда обращается к namespace `default`. Все примеры этого урока выполнены в namespace `dars`.

## Откуда берутся логи {#logs}

Всё, что программа в контейнере пишет в стандартный вывод (`stdout`) и поток ошибок (`stderr`), перехватывает container runtime. `kubectl logs` показывает эти записи. Значит, если программа пишет в файл, `kubectl logs` этого не увидит.

| Команда | Что делает |
|---|---|
| `kubectl logs POD` | все логи пода |
| `kubectl logs POD --tail=N` | только последние N строк |
| `kubectl logs POD -f` | непрерывно следить за логами (остановить: Ctrl+C) |
| `kubectl logs POD -c CONTAINER` | конкретный контейнер в поде |
| `kubectl logs POD --previous` | предыдущий экземпляр контейнера (до перезапуска) |
| `kubectl logs -l KEY=VALUE` | поды с подходящей меткой |

> [!NOTE] Вызов с меткой
> Если указано имя пода, значение `--tail` по умолчанию равно `-1`, то есть все строки. При выборе через `-l` по умолчанию выводятся только последние 10 строк. Чтобы увидеть всё, добавьте `--tail=-1`.

## Метки {#labels}

**Метка** (label) — пара `ключ=значение`, прикреплённая к объекту. Метки нужны, чтобы упорядочивать объекты и выбирать их подмножества. В отличие от имени, метка не обязана быть уникальной: одна и та же метка может стоять на многих объектах. В следующих уроках вы увидите, что и Deployment, и Service находят свои поды именно по меткам.

И ключ, и значение начинаются с буквы или цифры, могут содержать буквы, цифры, `-`, `_` и `.`, длина не больше 63 символов.

| Команда | Что делает |
|---|---|
| `kubectl label pod POD key=value` | добавляет метку |
| `kubectl label pod POD key=new --overwrite` | заменяет значение существующей метки |
| `kubectl label pod POD key-` | удаляет метку (минус в конце) |
| `kubectl get pods --show-labels` | показывает метки |
| `kubectl get pods -l key=value` | выбирает только подходящие поды |

## Практический пример {#example}

Под `hisobchi` при запуске пишет несколько строк и затем засыпает:

```yaml title="hisobchi.yaml"
apiVersion: v1
kind: Pod
metadata:
  name: hisobchi
  labels:
    app: hisobchi
spec:
  containers:
    - name: hisobchi
      image: busybox:1.38
      command: ["sh", "-c", "echo 'hisobchi ishga tushdi'; i=1; while [ $i -le 5 ]; do echo \"qadam $i\"; i=$((i+1)); done; echo 'hisob tugadi'; exec sleep 86400"]
```

> [!NOTE] Имя image
> В среде лабораторной нет интернета, image берутся из внутреннего registry; в объектах, которые подготовила лабораторная, имя image записано длиннее, с адресом этого registry. [TEKSHIRISH: то, что короткое имя `busybox:1.38` работает и в лабораторной, взято из текста задания; команды урока проверены с image из `docker.io`.]

> [!NOTE] У вас вывод будет немного другим
> В выводе команд этого курса окончания имён подов, IP-адреса, `AGE` и время взяты из учебной среды; у вас они будут другими. [TEKSHIRISH: точные значения и тексты сообщений в кластере лабораторной (Kubernetes v1.36.8) в учебной среде (v1.36.4) не проверялись.]

Создадим под и дождёмся его готовности:

```terminal
$ kubectl -n dars apply -f hisobchi.yaml
pod/hisobchi created
$ kubectl -n dars wait pod/hisobchi --for=condition=Ready --timeout=120s
pod/hisobchi condition met
$ kubectl -n dars get pods
NAME       READY   STATUS    RESTARTS   AGE
hisobchi   1/1     Running   0          2s
```

`READY 1/1` — готов один контейнер из одного; `STATUS Running` — под работает. Теперь прочитаем логи:

```terminal
$ kubectl -n dars logs hisobchi
hisobchi ishga tushdi
qadam 1
qadam 2
qadam 3
qadam 4
qadam 5
hisob tugadi
$ kubectl -n dars logs hisobchi --tail=2
qadam 5
hisob tugadi
$ kubectl -n dars logs -l app=hisobchi --tail=-1
hisobchi ishga tushdi
qadam 1
…
hisob tugadi
```

Если лог длинный, выделите нужную строку с помощью `grep`:

```terminal
$ kubectl -n dars logs hisobchi | grep 'qadam 3'
qadam 3
```

Теперь метки. Сейчас у пода одна метка; добавим вторую:

```terminal
$ kubectl -n dars get pods --show-labels
NAME       READY   STATUS    RESTARTS   AGE   LABELS
hisobchi   1/1     Running   0          2s    app=hisobchi
$ kubectl -n dars label pod hisobchi muhit=sinov
pod/hisobchi labeled
$ kubectl -n dars get pods --show-labels
NAME       READY   STATUS    RESTARTS   AGE   LABELS
hisobchi   1/1     Running   0          3s    app=hisobchi,muhit=sinov
```

Существующую метку обычной командой заменить нельзя, нужен `--overwrite`:

```terminal
$ kubectl -n dars label pod hisobchi muhit=ishlab-chiqarish
error: 'muhit' already has a value (sinov), and --overwrite is false
$ kubectl -n dars label pod hisobchi muhit=ishlab-chiqarish --overwrite
pod/hisobchi labeled
$ kubectl -n dars get pods -l muhit=ishlab-chiqarish
NAME       READY   STATUS    RESTARTS   AGE
hisobchi   1/1     Running   0          3s
$ kubectl -n dars get pods -l muhit=sinov
No resources found in dars namespace.
```

Проверка значения одной метки и удаление метки:

```terminal
$ kubectl -n dars get pod hisobchi -o jsonpath='{.metadata.labels.muhit}{"\n"}'
ishlab-chiqarish
$ kubectl -n dars label pod hisobchi muhit-
pod/hisobchi unlabeled
```

## Частые ошибки {#mistakes}

**Забыли namespace.** Без `-n` `kubectl` ищет под в `default`:

```terminal
$ kubectl logs hisobchi
error: error from server (NotFound): pods "hisobchi" not found in namespace "default"
```

**Значение метки «примерно верное».** Значение метки — обычный текст, и сравнивается оно точно: `yes` и `true` или `sinov` и `Sinov` — разные значения. Пишите так, как написано в задании.

**`yes` или `true` без кавычек в манифесте.** YAML читает такие слова как логические значения, а значение метки обязано быть строкой. Манифест, где в `labels` написано `tekshirildi: yes`, отклоняется:

```terminal
$ kubectl apply --dry-run=server -f p.yaml
error: unable to decode "p.yaml": json: cannot unmarshal bool into Go struct field ObjectMeta.metadata.labels of type string
```

В манифесте берите такое значение в кавычки: `tekshirildi: "yes"`. У команды `kubectl label` этой проблемы нет: она всегда отправляет значение как строку.

**`--previous` работает не всегда.** Если контейнер ещё не перезапускался, предыдущего экземпляра нет:

```terminal
$ kubectl -n dars logs hisobchi --previous
Error from server (BadRequest): previous terminated container "hisobchi" in pod "hisobchi" not found
```

## Итоги {#recap}

- Pod — наименьшая запускаемая единица в Kubernetes; он всегда находится в каком-то namespace.
- `kubectl logs` показывает строки, которые контейнер написал в `stdout` и `stderr`; уточняется флагами `--tail`, `-f`, `--previous` и `-l`.
- Метка — это `ключ=значение`; добавляется командой `kubectl label`, заменяется с `--overwrite`, удаляется записью `key-`.
- `-l key=value` выбирает по метке; значение должно совпадать точно.

Теперь проверьте эти навыки в лабораторной:

::lab{id=k8s-pod-logs}
