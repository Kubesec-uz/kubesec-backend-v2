---
kind: lesson
course: K8S-SEC-201
module: 1
slug: pod-security-restricted
locale: ru
title: "Уровень restricted: как правильно написать securityContext"
summary: "Требования уровня restricted, securityContext на уровне пода и контейнера, проверка соответствия без изменения namespace и приведение работающего Deployment к restricted."
duration: 20m
level: 2
goals:
  - "Перечислять, что restricted требует сверх baseline"
  - "Знать, какое поле задаётся на уровне пода, а какое — на уровне контейнера"
  - "Проверять соответствие существующих подов уровню restricted командой kubectl label --dry-run=server"
  - "Приводить шаблон пода Deployment к требованиям restricted так, чтобы приложение продолжало работать"
sources:
  - {title: "Pod Security Standards", url: "https://kubernetes.io/docs/concepts/security/pod-security-standards/"}
  - {title: "Pod Security Admission", url: "https://kubernetes.io/docs/concepts/security/pod-security-admission/"}
  - {title: "Enforce Pod Security Standards with Namespace Labels", url: "https://kubernetes.io/docs/tasks/configure-pod-container/enforce-standards-namespace-labels/"}
  - {title: "Configure a Security Context for a Pod or Container", url: "https://kubernetes.io/docs/tasks/configure-pod-container/security-context/"}
relatedLabs: [sec-pss-restricted]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Что нужно знать заранее {#prerequisites}

Вам понадобятся уровни Pod Security и метки namespace из предыдущего урока, а также Deployment, его шаблон пода (`spec.template`) и команда `kubectl rollout status`.

## Что требует restricted {#requirements}

`baseline` **запрещает** опасные поля: обычный под, в котором ничего не задано, его проходит. `restricted` в дополнение ко всем правилам baseline **требует явно задать** некоторые поля. Поэтому обычный под restricted не проходит.

| Требование | Поле | Нужное значение | Где задаётся |
|---|---|---|---|
| Повышение привилегий запрещено | `allowPrivilegeEscalation` | `false` | только в контейнере |
| Пользователь не root | `runAsNonRoot` | `true` | в поде или контейнере |
| Пользователь не 0 | `runAsUser` | любое число, кроме 0, или не задано | в поде или контейнере |
| Профиль seccomp | `seccompProfile.type` | `RuntimeDefault` или `Localhost` | в поде или контейнере |
| Capability сброшены | `capabilities.drop` | в списке есть `ALL` | только в контейнере |
| Добавляемые capability | `capabilities.add` | не задано или только `NET_BIND_SERVICE` | только в контейнере |
| Типы томов | `spec.volumes[*]` | `configMap`, `csi`, `downwardAPI`, `emptyDir`, `ephemeral`, `persistentVolumeClaim`, `projected`, `secret` | в поде |

Что делают эти поля:

- `allowPrivilegeEscalation` определяет, может ли процесс получить больше привилегий, чем его родительский процесс (например, через setuid-файл). Если поле не задано, его значение — `true`.
- `runAsNonRoot: true` — контейнер не должен запускаться от root (UID 0).
- `seccompProfile` фильтрует системные вызовы (syscall), доступные процессу. `RuntimeDefault` — стандартный профиль среды выполнения контейнеров.
- `capabilities` — отдельные части прав root. `drop: ["ALL"]` убирает их все.

## Уровень пода и уровень контейнера {#pod-vs-container}

`securityContext` задаётся в двух местах. `spec.securityContext` относится ко всем контейнерам пода. Собственный `securityContext` контейнера относится только к нему, и если одно и то же поле задано в обоих местах, действует значение контейнера.

Полей `allowPrivilegeEscalation` и `capabilities` на уровне пода нет: их нужно задать в **каждом** контейнере (и в init-контейнерах тоже).

## Практический пример: приложение hisobot {#example}

_Имена подов, IP-адреса, время и значения `AGE` в выводе взяты из среды урока; у вас они будут другими. [TEKSHIRISH: точные значения в среде лабораторной не проверялись.]_

В namespace `s21-sec-res` работает Deployment `hisobot`. Нужная часть шаблона пода:

```yaml title="hisobot.yaml"
    spec:
      containers:
        - name: hisobot
          image: {registry}/library/busybox:1.38@sha256:850f8d5ddea5167d5818f023fbbf809d9dcffc9d3c844e597e26b27b401ab7d5
          command: ["sh", "-c", "mkdir -p /tmp/www && echo hisobot-v1 > /tmp/www/index.html && exec httpd -f -p 8080 -h /tmp/www"]
          ports:
            - containerPort: 8080
```

От чьего имени сейчас работает контейнер?

```terminal
$ kubectl -n s21-sec-res exec deploy/hisobot -- id
uid=0(root) gid=0(root) groups=0(root),10(wheel)
```

### Проверка без изменения namespace {#dry-run}

Когда namespace получает метку `enforce` или она меняется, API-сервер сравнивает существующие поды этого namespace с новым уровнем и возвращает нарушения в виде предупреждений. С `--dry-run=server` эта проверка выполняется, а метка не меняется:

```terminal
$ kubectl label --dry-run=server --overwrite ns s21-sec-res pod-security.kubernetes.io/enforce=restricted
Warning: existing pods in namespace "s21-sec-res" violate the new PodSecurity enforce level "restricted:latest"
Warning: hisobot-d695d9f7c-5jzxq: allowPrivilegeEscalation != false, unrestricted capabilities, runAsNonRoot != true, seccompProfile
namespace/s21-sec-res labeled (server dry run)
```

Перечислено четыре нарушения. Каждое соответствует одной строке таблицы выше.

> [!NOTE] В лабораторных KubeSec
> В среде лабораторной метками namespace управляет платформа, поэтому на самом деле поставить `enforce=restricted` нельзя; `--dry-run=server` же ничего не меняет. [TEKSHIRISH: не проверено, что в среде лабораторной вывод этой команды такой же, как в среде урока.]

### Исправляем шаблон {#fix}

На уровне пода задаём пользователя и seccomp, в контейнере — два оставшихся поля:

```yaml title="hisobot.yaml"
    spec:
      securityContext:
        runAsNonRoot: true
        runAsUser: 10001
        runAsGroup: 10001
        seccompProfile:
          type: RuntimeDefault
      containers:
        - name: hisobot
          image: {registry}/library/busybox:1.38@sha256:850f8d5ddea5167d5818f023fbbf809d9dcffc9d3c844e597e26b27b401ab7d5
          command: ["sh", "-c", "mkdir -p /tmp/www && echo hisobot-v1 > /tmp/www/index.html && exec httpd -f -p 8080 -h /tmp/www"]
          ports:
            - containerPort: 8080
          securityContext:
            allowPrivilegeEscalation: false
            capabilities:
              drop: ["ALL"]
```

```terminal
$ kubectl apply -f hisobot.yaml
deployment.apps/hisobot configured
$ kubectl -n s21-sec-res rollout status deployment hisobot --timeout=120s
Waiting for deployment "hisobot" rollout to finish: 1 old replicas are pending termination...
Waiting for deployment "hisobot" rollout to finish: 1 old replicas are pending termination...
deployment "hisobot" successfully rolled out
$ kubectl -n s21-sec-res exec deploy/hisobot -- id
uid=10001 gid=10001 groups=10001
```

Когда старый под полностью удалён, повторяем проверку. Предупреждений нет — поды соответствуют restricted:

```terminal
$ kubectl -n s21-sec-res get pods
NAME                       READY   STATUS    RESTARTS   AGE
hisobot-6cf74dd77d-zwmnq   1/1     Running   0          44s
$ kubectl label --dry-run=server --overwrite ns s21-sec-res pod-security.kubernetes.io/enforce=restricted
namespace/s21-sec-res labeled (server dry run)
```

### Работает ли приложение {#still-works}

Настройка безопасности не должна ломать приложение. Отправим запрос через Service из другого пода этого namespace (`mijoz`):

```terminal
$ kubectl -n s21-sec-res exec mijoz -- wget -qO- -T 3 http://hisobot.s21-sec-res.svc.cluster.local/
hisobot-v1
```

Это приложение пишет только в `/tmp` и слушает порт 8080; от пользователя без прав root оно продолжило работать. В своём приложении обязательно проверьте это: программа, которая рассчитывает на права root, после такого изменения может не запуститься.

## Частые ошибки {#mistakes}

**`runAsNonRoot: true` есть, `runAsUser` нет, а образ запускается от root.** Проверку Pod Security под проходит, но контейнер не запускается:

```terminal
$ kubectl -n s21-sec-res get pods -l app=hisobot2
NAME                        READY   STATUS                       RESTARTS   AGE
hisobot2-548bf4c858-fcjwg   0/1     CreateContainerConfigError   0          8s
```

Причина записана в событиях пода: `Error: container has runAsNonRoot and image will run as root`. Решение — задать в `runAsUser` число, отличное от 0 (или собрать образ, который сам запускается не от root).

**Исправить только часть.** Если добавить только `runAsNonRoot`, остальные три нарушения остаются:

```terminal
Warning: hisobot-67cf5c4cc4-jzj44: allowPrivilegeEscalation != false, unrestricted capabilities, seccompProfile
```

**Забыть про старый под.** После обновления старый под некоторое время находится в состоянии `Terminating` и всё это время попадает в предупреждение. Дождитесь, когда в `kubectl get pods` останется только новый под.

**Написать `capabilities` на уровне пода.** Такого поля там нет; задайте его в каждом контейнере.

## Итоги {#recap}

- `restricted` = baseline + поля, которые нужно задать явно.
- Четыре основных поля: `runAsNonRoot: true`, `allowPrivilegeEscalation: false`, `capabilities.drop: ["ALL"]`, `seccompProfile.type: RuntimeDefault`.
- Первое и последнее можно задать на уровне пода; второе и третье — только в контейнере.
- `kubectl label --dry-run=server … enforce=restricted` сообщает, какой под чему не соответствует, не меняя namespace.
- После исправления проверьте, что rollout завершился и приложение отвечает.

::lab{id=sec-pss-restricted}
