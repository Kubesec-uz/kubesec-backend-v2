---
kind: lesson
course: K8S-SEC-201
module: 3
slug: rbac-audit
locale: ru
title: "Аудит RBAC: найти и убрать лишние права"
summary: "Поиск лишних прав, выданных на весь кластер: проверка каждого ServiceAccount командой kubectl auth can-i, поиск привязки и роли, из которых приходит право, и его сужение без ущерба для остальных."
duration: 25m
level: 3
goals:
  - "Находить среди нескольких ServiceAccount тот, у которого есть опасное право"
  - "Определять, через какие ClusterRoleBinding и ClusterRole выдано право"
  - "Сужать право двумя способами: правкой роли или заменой привязки"
  - "Объяснять, почему недостаточно удалить ServiceAccount"
  - "Проверять после исправления, что нужные права сохранились"
sources:
  - {title: "Using RBAC Authorization", url: "https://kubernetes.io/docs/reference/access-authn-authz/rbac/"}
  - {title: "kubectl auth can-i", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_auth/kubectl_auth_can-i/"}
  - {title: "Good practices for Kubernetes Secrets", url: "https://kubernetes.io/docs/concepts/security/secrets-good-practices/"}
relatedLabs: [sec-rbac-audit]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}, {tool: jq, version: "1.8.2"}]
---
## Что нужно знать заранее {#prerequisites}

Вам понадобятся Role, RoleBinding и `kubectl auth can-i --as` из предыдущего урока. В этом уроке мы работаем с их парами уровня кластера — ClusterRole и ClusterRoleBinding.

## Зачем нужен аудит {#why}

ClusterRoleBinding выдаёт права во **всех** namespace. Одно лишнее слово — например, `delete` в правиле роли или `secrets` в списке ресурсов — распространяется на весь кластер. По имени привязки такую ошибку не увидеть: в роли с названием `metrics-…` или `…-reader` может быть что угодно. Документация особенно советует беречь права `list` и `watch` для Secret: право `list` позволяет прочитать и содержимое Secret.

Аудит состоит из четырёх шагов: **у кого есть → откуда пришло → сузить → проверить заново**.

## Практический пример {#example}

_Имена подов, IP-адреса, время и значения `AGE` в выводе взяты из среды урока; у вас они будут другими. [TEKSHIRISH: точные значения в среде лабораторной не проверялись.]_

В namespace `s21-sec-audit` несколько ServiceAccount. Известно, что один из них может **удалять** поды во всём кластере, хотя должен был только смотреть.

```terminal
$ kubectl -n s21-sec-audit get serviceaccounts
NAME      AGE
arxiv     0s
default   0s
kesh      0s
skaner    0s
```

### Шаг 1: у кого есть право {#who}

Зададим один вопрос от имени каждого аккаунта. В качестве namespace возьмём не свой, а чужой (`kube-system`) — тогда `yes` даст только право, выданное на весь кластер:

```terminal
$ for sa in $(kubectl -n s21-sec-audit get serviceaccounts -o jsonpath="{.items[*].metadata.name}"); do echo "$sa: $(kubectl auth can-i delete pods -n kube-system --as=system:serviceaccount:s21-sec-audit:$sa)"; done
arxiv: no
default: no
kesh: no
skaner: yes
```

Виновник — `skaner`. Все его права в этом namespace показывает `--list`:

```terminal
$ kubectl auth can-i --list -n kube-system --as=system:serviceaccount:s21-sec-audit:skaner
Resources                                       Non-Resource URLs                      Resource Names   Verbs
selfsubjectreviews.authentication.k8s.io        []                                     []               [create]
…
pods/log                                        []                                     []               [get list watch delete]
pods                                            []                                     []               [get list watch delete]
                                                [/api/*]                               []               [get]
…
```

> [!NOTE] В среде лабораторной
> Для `--as` нужно право impersonation. [TEKSHIRISH: команды урока выполнялись от имени администратора кластера; с вашим аккаунтом в среде лабораторной вывод может отличаться.]

### Шаг 2: откуда пришло право {#where-from}

Право всегда приходит через **привязку**. `-o wide` показывает и субъекты:

```terminal
$ kubectl get clusterrolebindings -o wide | grep -e NAME -e s21-sec-audit
NAME                 ROLE                                AGE   USERS   GROUPS   SERVICEACCOUNTS
s21-sec-cache-view   ClusterRole/view                    0s                     s21-sec-audit/kesh
s21-sec-inspector    ClusterRole/s21-sec-pod-inspector   0s                     s21-sec-audit/skaner
```

(Пробелы между столбцами здесь сокращены; в настоящем выводе столбцы гораздо шире.)

Когда привязок много, удобно отфильтровать их по конкретному субъекту с помощью `jq`. Эта команда просматривает привязки обоих видов:

```terminal
$ kubectl get clusterrolebindings,rolebindings -A -o json | jq -r '.items[] | select(any(.subjects[]?; .kind == "ServiceAccount" and .name == "skaner" and .namespace == "s21-sec-audit")) | "\(.kind)/\(.metadata.name) -> \(.roleRef.kind)/\(.roleRef.name)"'
ClusterRoleBinding/s21-sec-inspector -> ClusterRole/s21-sec-pod-inspector
```

Теперь посмотрим, что внутри роли:

```terminal
$ kubectl describe clusterrole s21-sec-pod-inspector
Name:         s21-sec-pod-inspector
Labels:       <none>
Annotations:  <none>
PolicyRule:
  Resources  Non-Resource URLs  Resource Names  Verbs
  ---------  -----------------  --------------  -----
  pods/log   []                 []              [get list watch delete]
  pods       []                 []              [get list watch delete]
```

Цепочка найдена: `skaner` → `s21-sec-inspector` (ClusterRoleBinding) → `s21-sec-pod-inspector` (ClusterRole) → `delete`.

### Шаг 3: сужаем {#narrow}

**Первый способ: правка роли.** Уберём лишнее действие из манифеста роли:

```yaml title="pod-inspector.yaml"
apiVersion: rbac.authorization.k8s.io/v1
kind: ClusterRole
metadata:
  name: s21-sec-pod-inspector
rules:
  - apiGroups: [""]
    resources: ["pods", "pods/log"]
    verbs: ["get", "list", "watch"]
```

```terminal
$ kubectl apply -f pod-inspector.yaml
clusterrole.rbac.authorization.k8s.io/s21-sec-pod-inspector configured
$ kubectl auth can-i delete pods -n kube-system --as=system:serviceaccount:s21-sec-audit:skaner
no
$ kubectl auth can-i list pods -n kube-system --as=system:serviceaccount:s21-sec-audit:skaner
yes
```

Если манифеста нет, то же изменение можно сделать командой `kubectl edit clusterrole <имя>`. Помните: когда меняется роль, меняются права **всех** субъектов, которые к ней привязаны. Сначала посмотрите в списке из шага 2, кто ещё использует эту роль.

**Второй способ: замена привязки.** Не трогая роль, переведём субъект на более узкую роль. Поле `roleRef` привязки изменить нельзя:

```terminal
$ kubectl patch clusterrolebinding s21-sec-inspector --type merge -p '{"roleRef":{"apiGroup":"rbac.authorization.k8s.io","kind":"ClusterRole","name":"view"}}'
The ClusterRoleBinding "s21-sec-inspector" is invalid: roleRef: Invalid value: {"APIGroup":"rbac.authorization.k8s.io","Kind":"ClusterRole","Name":"view"}: cannot change roleRef
```

Поэтому привязку удаляют и создают новую:

```terminal
$ kubectl delete clusterrolebinding s21-sec-inspector
clusterrolebinding.rbac.authorization.k8s.io "s21-sec-inspector" deleted
$ kubectl create clusterrole s21-sec-pod-viewer --verb=get,list,watch --resource=pods,pods/log
clusterrole.rbac.authorization.k8s.io/s21-sec-pod-viewer created
$ kubectl create clusterrolebinding s21-sec-inspector --clusterrole=s21-sec-pod-viewer --serviceaccount=s21-sec-audit:skaner
clusterrolebinding.rbac.authorization.k8s.io/s21-sec-inspector created
```

Между удалением и созданием субъект остаётся вообще без прав — в работающей системе это нужно учитывать.

### Шаг 4: проверяем заново {#recheck}

Лишнее право ушло, нужное осталось, права остальных не изменились — проверяем все три условия:

```terminal
$ for sa in $(kubectl -n s21-sec-audit get serviceaccounts -o jsonpath="{.items[*].metadata.name}"); do echo "$sa: delete=$(kubectl auth can-i delete pods -n kube-system --as=system:serviceaccount:s21-sec-audit:$sa) list=$(kubectl auth can-i list pods -n kube-system --as=system:serviceaccount:s21-sec-audit:$sa)"; done
arxiv: delete=no list=no
default: delete=no list=no
kesh: delete=no list=yes
skaner: delete=no list=yes
```

## Удалить ServiceAccount — не решение {#delete-is-not-a-fix}

Может возникнуть мысль: «удалю-ка я виновный аккаунт». **До** исправления попробовали сделать именно так:

```terminal
$ kubectl -n s21-sec-audit delete serviceaccount skaner
serviceaccount "skaner" deleted from s21-sec-audit namespace
$ kubectl auth can-i delete pods -n kube-system --as=system:serviceaccount:s21-sec-audit:skaner
yes
$ kubectl -n s21-sec-audit create serviceaccount skaner
serviceaccount/skaner created
$ kubectl auth can-i delete pods -n kube-system --as=system:serviceaccount:s21-sec-audit:skaner
yes
```

Привязка запоминает субъект по **имени** и не исчезает при удалении аккаунта. Как только создаётся новый аккаунт с тем же именем, старое право переходит к нему.

## Частые ошибки {#mistakes}

- **Верить названию.** Имя роли или привязки не говорит о том, что внутри, — читайте через `describe`.
- **Убрать все права.** Если удалить привязку и ничего не поставить взамен, пропадёт и нужное право.
- **Править общую роль, не подумав.** Готовыми ролями вроде `view` пользуются многие; не меняйте их.
- **Проверять только в своём namespace.** Права на весь кластер проверяйте в чужом namespace (`-n kube-system`) или с `--all-namespaces`.
- **Не проверить заново.** После каждого исправления повторяйте шаг 4.

## Итоги {#recap}

- Аудит: у кого есть → какая привязка → какая роль → сузить → проверить заново.
- `kubectl auth can-i <действие> <ресурс> -n <чужой namespace> --as=…` — самый надёжный вопрос.
- `kubectl get clusterrolebindings -o wide` и `jq` ведут от субъекта к привязке.
- `roleRef` не меняется: привязку удаляют и создают заново.
- Удаление аккаунта не убирает право — привязка остаётся.

::lab{id=sec-rbac-audit}
