---
kind: lesson
course: K8S-SEC-201
module: 1
slug: pod-security-baseline
locale: ru
title: "Pod Security Standards: уровень baseline и отклонённый под"
summary: "Три уровня Pod Security Standards, их включение метками namespace, что запрещает baseline и как исправить манифест отклонённого пода по тексту ошибки."
duration: 15m
level: 2
goals:
  - "Различать уровни Pod Security Standards: privileged, baseline и restricted"
  - "Читать по меткам namespace, какой уровень и в каком режиме включён"
  - "Находить в сообщении API-сервера поле, которое нарушает правило"
  - "Приводить манифест к требованиям baseline и запускать под"
  - "Объяснять, почему Deployment создаётся, а его под — нет"
sources:
  - {title: "Pod Security Standards", url: "https://kubernetes.io/docs/concepts/security/pod-security-standards/"}
  - {title: "Pod Security Admission", url: "https://kubernetes.io/docs/concepts/security/pod-security-admission/"}
  - {title: "Enforce Pod Security Standards with Namespace Labels", url: "https://kubernetes.io/docs/tasks/configure-pod-container/enforce-standards-namespace-labels/"}
  - {title: "Configure a Security Context for a Pod or Container", url: "https://kubernetes.io/docs/tasks/configure-pod-container/security-context/"}
relatedLabs: [pss-fix-privileged]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Что нужно знать заранее {#prerequisites}

Вы должны знать, что такое под и namespace, уметь применять манифест командой `kubectl apply -f` и читать вывод `kubectl get`. Помните также, что в YAML важны отступы.

## Зачем ограничивать поды {#why}

Обычно контейнер работает изолированно от узла (node). Но несколько полей в манифесте пода снимают эту изоляцию: например, `privileged: true` или `hostNetwork` и `hostPID`, которые открывают поду сеть и процессы узла. Согласно документации, привилегированный под отключает большинство механизмов безопасности. Поэтому кластер не должен принимать такие поды, если это не разрешено отдельно.

## Три уровня {#levels}

Документация Kubernetes определяет три готовых уровня — **Pod Security Standards**. Каждый следующий строже предыдущего:

| Уровень | Что означает |
|---|---|
| `privileged` | Ограничений нет: самые широкие права, известные пути повышения привилегий тоже открыты |
| `baseline` | Закрывает известные пути повышения привилегий; обычный под (без дополнительных настроек) проходит |
| `restricted` | Самый строгий уровень: соответствует текущим рекомендациям по защите подов. О нём — следующий урок |

## Метки namespace и режимы {#labels}

Уровень проверяет **Pod Security Admission** (стабилен начиная с Kubernetes v1.25). Он работает внутри API-сервера и смотрит на метки namespace:

```text
pod-security.kubernetes.io/<MODE>: <LEVEL>
```

`<LEVEL>` — название уровня, `<MODE>` — режим. Режимов три:

| Режим | Что происходит при нарушении |
|---|---|
| `enforce` | под отклоняется |
| `warn` | пользователь видит предупреждение, под принимается |
| `audit` | в журнал аудита добавляется запись, под принимается |

В одном namespace можно включить несколько режимов и даже задать каждому свой уровень.

> [!NOTE] В лабораторных KubeSec
> В среде лабораторной платформа сама ставит каждому namespace метки `enforce=baseline` и `warn=baseline` и возвращает их, если их изменить. [TEKSHIRISH: это поведение описано в документации платформы, в среде урока его проверить не удалось.] Поэтому команда `kubectl label` из примера ниже в лабораторной лишняя, но вреда от неё нет.

## Что запрещает baseline {#baseline}

Правила baseline, которые встречаются чаще всего:

| Правило | Поле | Допустимое значение |
|---|---|---|
| Привилегированный контейнер | `securityContext.privileged` | не задано или `false` |
| Пространства имён узла | `spec.hostNetwork`, `spec.hostPID`, `spec.hostIPC` | не задано или `false` |
| Дополнительные capability | `securityContext.capabilities.add` | только из короткого списка (например, `CHOWN`, `KILL`, `NET_BIND_SERVICE`) |
| Том hostPath | `spec.volumes[*].hostPath` | не задано |
| Порт узла | `ports[*].hostPort` | не задано или `0` |
| Seccomp | `securityContext.seccompProfile.type` | не `Unconfined` |

Полный список (AppArmor, SELinux, sysctl и другие) — на странице «Pod Security Standards» из источников.

## Практический пример {#example}

_Имена подов, IP-адреса, время и значения `AGE` в выводе взяты из среды урока; у вас они будут другими. [TEKSHIRISH: точные значения в среде лабораторной не проверялись.]_

Создадим namespace, включим baseline и посмотрим на метки:

```terminal
$ kubectl create namespace s21-sec-pss
namespace/s21-sec-pss created
$ kubectl label namespace s21-sec-pss pod-security.kubernetes.io/enforce=baseline pod-security.kubernetes.io/warn=baseline
namespace/s21-sec-pss labeled
$ kubectl get namespace s21-sec-pss --show-labels
NAME          STATUS   AGE   LABELS
s21-sec-pss   Active   0s    kubernetes.io/metadata.name=s21-sec-pss,pod-security.kubernetes.io/enforce=baseline,pod-security.kubernetes.io/warn=baseline
```

Вот манифест пода для проверки сети. Автор «для удобства» дал ему сеть узла, процессы узла и capability `NET_ADMIN`:

```yaml title="tools-pod.yaml"
apiVersion: v1
kind: Pod
metadata:
  name: tools
  namespace: s21-sec-pss
spec:
  hostNetwork: true
  hostPID: true
  containers:
    - name: tools
      image: {registry}/library/busybox:1.38@sha256:850f8d5ddea5167d5818f023fbbf809d9dcffc9d3c844e597e26b27b401ab7d5
      command: ["sleep", "3600"]
      securityContext:
        capabilities:
          add: ["NET_ADMIN"]
```

> [!NOTE] Что такое {registry}
> В среде лабораторной нет интернета, образы берутся из внутреннего registry. Вместо `{registry}` пишется адрес этого registry: скопируйте его из готового манифеста, который дан в лабораторной. [TEKSHIRISH: адрес в каждой среде свой; команды урока проверялись с `docker.io`.]

```terminal
$ kubectl apply -f tools-pod.yaml
Error from server (Forbidden): error when creating "tools-pod.yaml": pods "tools" is forbidden: violates PodSecurity "baseline:latest": non-default capabilities (container "tools" must not include "NET_ADMIN" in securityContext.capabilities.add), host namespaces (hostNetwork=true, hostPID=true)
$ kubectl -n s21-sec-pss get pods
No resources found in s21-sec-pss namespace.
```

Прочитайте сообщение по частям:

- `violates PodSecurity "baseline:latest"` — какой уровень нарушен;
- `non-default capabilities (container "tools" must not include "NET_ADMIN" …)` — первая причина: какой контейнер и какое поле;
- `host namespaces (hostNetwork=true, hostPID=true)` — вторая причина.

API-сервер перечисляет все нарушения в одном сообщении. Значит, исправление — убрать перечисленные поля. Удаляем строки `hostNetwork`, `hostPID` и весь блок `securityContext`:

```yaml title="tools-pod.yaml"
apiVersion: v1
kind: Pod
metadata:
  name: tools
  namespace: s21-sec-pss
spec:
  containers:
    - name: tools
      image: {registry}/library/busybox:1.38@sha256:850f8d5ddea5167d5818f023fbbf809d9dcffc9d3c844e597e26b27b401ab7d5
      command: ["sleep", "3600"]
```

Сначала можно проверить с `--dry-run=server`: проверка выполняется, но ничего не создаётся.

```terminal
$ kubectl apply -f tools-pod.yaml --dry-run=server
pod/tools created (server dry run)
$ kubectl apply -f tools-pod.yaml
pod/tools created
$ kubectl -n s21-sec-pss wait pod/tools --for=condition=Ready --timeout=120s
pod/tools condition met
$ kubectl -n s21-sec-pss get pod tools
NAME    READY   STATUS    RESTARTS   AGE
tools   1/1     Running   0          1s
```

> [!SECURITY] Не отключайте защиту
> Заменить метку namespace на `privileged`, чтобы отклонённый под «прошёл», — это не решение, а снятие защиты. Исправлять нужно манифест.

## Что происходит с Deployment {#workloads}

Поды чаще создаются не напрямую, а через Deployment или Job. Режим `enforce` применяется только к объектам Pod, а `warn` и `audit` — также к объектам вроде Deployment. В итоге Deployment, нарушающий правило, **создаётся**, а его под — нет. Deployment, в шаблоне пода которого стоит `hostPID: true`:

```terminal
$ kubectl apply -f agent-deploy.yaml
Warning: would violate PodSecurity "baseline:latest": host namespaces (hostPID=true)
deployment.apps/agent created
$ kubectl -n s21-sec-pss get deployment agent
NAME    READY   UP-TO-DATE   AVAILABLE   AGE
agent   0/1     0            0           5s
$ kubectl -n s21-sec-pss get events --field-selector reason=FailedCreate -o jsonpath="{.items[0].message}"
Error creating: pods "agent-7575c54d75-92287" is forbidden: violates PodSecurity "baseline:latest": host namespaces (hostPID=true)
```

Если вы видите Deployment с `READY 0/1`, ищите причину в событиях namespace (`kubectl get events`) или в `kubectl describe replicaset`.

## Частые ошибки {#mistakes}

- **Пропустить предупреждение.** После строки `Warning: would violate PodSecurity …` выводится `created`, но под не появляется.
- **Исправить только одну причину.** В сообщении несколько нарушений перечислены через запятую; исправьте все.
- **Поле не на своём месте.** `hostNetwork` и `hostPID` задаются на уровне пода (`spec`), а `privileged` и `capabilities` — в `securityContext` контейнера.
- **Писать capability с `CAP_`.** В манифесте пишут `NET_ADMIN`, а не `CAP_NET_ADMIN`.

## Итоги {#recap}

- Pod Security Standards — три уровня: `privileged`, `baseline`, `restricted`.
- Уровень включается меткой namespace: `pod-security.kubernetes.io/enforce=baseline`.
- `enforce` отклоняет под; в тексте ошибки названо каждое поле, нарушающее правило.
- Исправление — убрать опасные поля из манифеста или задать им допустимое значение.
- Deployment создаётся, но под, нарушающий правило, — нет: проверяйте события.

::lab{id=pss-fix-privileged}
