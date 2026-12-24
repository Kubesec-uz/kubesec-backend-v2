---
kind: lesson
course: K8S-SEC-201
module: 3
slug: rbac-role-rolebinding
locale: ru
title: "RBAC: Role, RoleBinding и минимальные права"
summary: "Как дать ServiceAccount точные права внутри одного namespace: правила Role, RoleBinding, группы API, готовые роли view и edit и проверка результата командой kubectl auth can-i."
duration: 25m
level: 2
goals:
  - "Читать и писать три части правила Role: apiGroups, resources, verbs"
  - "Привязывать Role к ServiceAccount через RoleBinding"
  - "Проверять разрешённые и запрещённые действия командой kubectl auth can-i --as"
  - "Находить, в какой группе API находится ресурс"
  - "Знать, что разрешают готовые роли view и edit, и выбирать минимальные права"
sources:
  - {title: "Using RBAC Authorization", url: "https://kubernetes.io/docs/reference/access-authn-authz/rbac/"}
  - {title: "Service Accounts", url: "https://kubernetes.io/docs/concepts/security/service-accounts/"}
  - {title: "kubectl auth can-i", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_auth/kubectl_auth_can-i/"}
relatedLabs: [sec-rbac-read-pods, sec-rbac-deployer]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Что нужно знать заранее {#prerequisites}

Вы должны знать, что такое namespace, под и Deployment, и уметь пользоваться `kubectl get` и `kubectl apply`. О ServiceAccount достаточно знать одно: это аккаунт, от имени которого к API-серверу обращается не человек, а программа (под, система CI).

## Кто, что и где {#model}

RBAC (Role-Based Access Control) задаёт каждому запросу три вопроса: **кто** спрашивает, **какое действие** и **над каким ресурсом**. Ответ хранится в объектах четырёх видов:

| Объект | Назначение | Область действия |
|---|---|---|
| Role | список прав | один namespace |
| ClusterRole | список прав | весь кластер |
| RoleBinding | привязывает роль к субъекту | один namespace |
| ClusterRoleBinding | привязывает роль к субъекту | весь кластер |

Два важных правила:

- Права только **складываются**. «Запрещающих» правил нет: что не записано, то не разрешено.
- У нового ServiceAccount нет никаких прав (кроме самых простых, нужных для обнаружения API).

Полное имя ServiceAccount на API-сервере: `system:serviceaccount:<namespace>:<имя>`.

## Role и RoleBinding {#role-and-binding}

_Имена подов, IP-адреса, время и значения `AGE` в выводе взяты из среды урока; у вас они будут другими. [TEKSHIRISH: точные значения в среде лабораторной не проверялись.]_

ServiceAccount `hisobotchi` в namespace `s21-sec-rbac` должен читать ConfigMap и больше ничего.

```terminal
$ kubectl -n s21-sec-rbac create serviceaccount hisobotchi
serviceaccount/hisobotchi created
$ kubectl auth can-i list configmaps -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:hisobotchi
no
```

`kubectl auth can-i` спрашивает у API-сервера, разрешено ли действие; `--as` задаёт этот вопрос от имени другого аккаунта.

> [!NOTE] Право на --as
> Чтобы `--as` работал, у вас самих должно быть право действовать от имени другого аккаунта (impersonation). [TEKSHIRISH: команды урока выполнялись от имени администратора кластера; есть ли это право у вашего аккаунта в среде лабораторной, не проверялось.]

Создадим Role и посмотрим, что внутри:

```terminal
$ kubectl -n s21-sec-rbac create role configmap-reader --verb=get,list --resource=configmaps
role.rbac.authorization.k8s.io/configmap-reader created
$ kubectl -n s21-sec-rbac get role configmap-reader -o yaml
apiVersion: rbac.authorization.k8s.io/v1
kind: Role
metadata:
  creationTimestamp: "2026-12-23T16:45:57Z"
  name: configmap-reader
  namespace: s21-sec-rbac
  resourceVersion: "5333"
  uid: 52ed3fac-6f59-4556-893d-8ab29af38a23
rules:
- apiGroups:
  - ""
  resources:
  - configmaps
  verbs:
  - get
  - list
```

Три части правила: `apiGroups` — в какой группе API находится ресурс (`""` — основная, «core»-группа), `resources` — какие ресурсы, `verbs` — какие действия (`get`, `list`, `watch`, `create`, `update`, `patch`, `delete`).

Сама по себе Role никому ничего не даёт. К субъекту её привязывает RoleBinding:

```terminal
$ kubectl -n s21-sec-rbac create rolebinding hisobotchi-configmap-reader --role=configmap-reader --serviceaccount=s21-sec-rbac:hisobotchi
rolebinding.rbac.authorization.k8s.io/hisobotchi-configmap-reader created
$ kubectl -n s21-sec-rbac get rolebinding -o wide
NAME                          ROLE                    AGE   USERS   GROUPS   SERVICEACCOUNTS
hisobotchi-configmap-reader   Role/configmap-reader   0s                     s21-sec-rbac/hisobotchi
```

## Проверка: и разрешение, и отказ {#verify}

Проверяйте не только то, что «работает», но и то, что «лишнего нет»:

```terminal
$ kubectl auth can-i list configmaps -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:hisobotchi
yes
$ kubectl auth can-i delete configmaps -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:hisobotchi
no
$ kubectl auth can-i list configmaps -n s21-sec-rbac2 --as=system:serviceaccount:s21-sec-rbac:hisobotchi
no
$ kubectl auth can-i list secrets -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:hisobotchi
no
```

Читать может, удалять не может, в другом namespace (`s21-sec-rbac2`) не может ничего. Настоящий запрос показывает то же самое:

```terminal
$ kubectl -n s21-sec-rbac get pods --as=system:serviceaccount:s21-sec-rbac:hisobotchi
Error from server (Forbidden): pods is forbidden: User "system:serviceaccount:s21-sec-rbac:hisobotchi" cannot list resource "pods" in API group "" in the namespace "s21-sec-rbac"
```

В сообщении об ошибке есть всё нужное: кто, какое действие, какой ресурс, какая группа API, какой namespace.

## Группы API {#api-groups}

Не все ресурсы находятся в основной группе. Группу показывает `kubectl api-resources` (в столбце `APIVERSION` — часть до `/`):

```terminal
$ kubectl api-resources --api-group=batch
NAME       SHORTNAMES   APIVERSION   NAMESPACED   KIND
cronjobs   cj           batch/v1     true         CronJob
jobs                    batch/v1     true         Job
```

ServiceAccount `rejalashtiruvchi` должен создавать и обновлять CronJob. В манифесте указана неправильная группа — `""`:

```yaml title="cron-role.yaml"
apiVersion: rbac.authorization.k8s.io/v1
kind: Role
metadata:
  name: cronjob-manager
  namespace: s21-sec-rbac
rules:
  - apiGroups: [""]
    resources: ["cronjobs"]
    verbs: ["get", "list", "watch", "create", "update", "patch"]
```

Манифест применяется без ошибок, но право не появляется:

```terminal
$ kubectl apply -f cron-role.yaml
role.rbac.authorization.k8s.io/cronjob-manager created
rolebinding.rbac.authorization.k8s.io/rejalashtiruvchi-cronjob-manager created
$ kubectl auth can-i create cronjobs.batch -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:rejalashtiruvchi
no
```

После исправления на `apiGroups: ["batch"]` и повторного применения:

```terminal
$ kubectl auth can-i create cronjobs.batch -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:rejalashtiruvchi
yes
$ kubectl auth can-i delete cronjobs.batch -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:rejalashtiruvchi
no
$ kubectl -n s21-sec-rbac describe role cronjob-manager
Name:         cronjob-manager
Labels:       <none>
Annotations:  <none>
PolicyRule:
  Resources       Non-Resource URLs  Resource Names  Verbs
  ---------       -----------------  --------------  -----
  cronjobs.batch  []                 []              [get list watch create update patch]
```

Команда `kubectl create role … --resource=cronjobs` находит и записывает группу сама; когда вы пишете YAML вручную, это ваша забота. В `can-i` тоже пишите в виде `ресурс.группа`: `cronjobs.batch`, `deployments.apps`.

## Готовые роли: view и edit {#builtin-roles}

В кластере есть готовые ClusterRole: `view`, `edit`, `admin`, `cluster-admin`. RoleBinding может ссылаться и на ClusterRole — тогда права даются только внутри namespace, в котором находится RoleBinding. Аккаунту `kuzatuvchi` привязали `view`, аккаунту `muharrir` — `edit`:

```terminal
$ kubectl -n s21-sec-rbac create rolebinding kuzatuvchi-view --clusterrole=view --serviceaccount=s21-sec-rbac:kuzatuvchi
rolebinding.rbac.authorization.k8s.io/kuzatuvchi-view created
$ kubectl -n s21-sec-rbac create rolebinding muharrir-edit --clusterrole=edit --serviceaccount=s21-sec-rbac:muharrir
rolebinding.rbac.authorization.k8s.io/muharrir-edit created
```

| Вопрос (`can-i`) | `kuzatuvchi` (view) | `muharrir` (edit) |
|---|---|---|
| `list pods -n s21-sec-rbac` | yes | yes |
| `get secrets -n s21-sec-rbac` | no | yes |
| `create deployments.apps -n s21-sec-rbac` | no | yes |
| `list pods -n s21-sec-rbac2` | no | no |

> [!SECURITY] edit открывает и Secret
> Согласно документации, роль `edit` разрешает доступ к Secret в namespace и запуск подов от имени любого ServiceAccount. А `view` не показывает Secret. Для задачи «пусть управляет Deployment» роль `edit` избыточна: создайте собственную Role с точным списком ресурсов.

Если тот же `view` привязать не через RoleBinding, а через ClusterRoleBinding, права распространятся на все namespace: в среде урока после этого `list pods -n kube-system` тоже выдал `yes`.

## Частые ошибки {#mistakes}

- **Привязка к несуществующему имени.** `kubectl create rolebinding` без ошибок создал привязку и к несуществующей Role (`--role=yoq-role`), и к ServiceAccount с опечаткой в имени. Ошибку покажет только `can-i`.
- **Пропустить namespace в `--serviceaccount`.** Формат — `<namespace>:<имя>`; иначе `error: serviceaccount must be <namespace>:<name>`.
- **Использовать ClusterRoleBinding.** Если права нужны в одном namespace — это RoleBinding.
- **Неправильная группа API.** Deployment — `apps`, CronJob — `batch`, под и ConfigMap — `""`.
- **Проверять только `yes`.** Минимальные права означают, что действия, которые должны быть запрещены, действительно выдают `no`.

## Итоги {#recap}

- Role — что можно делать; RoleBinding — кому; оба действуют внутри одного namespace.
- Правило = `apiGroups` + `resources` + `verbs`; что не записано, запрещено.
- RoleBinding + ClusterRole = готовая роль, но только в этом namespace.
- `view` не показывает Secret, `edit` показывает.
- Всегда проверяйте обе стороны: `kubectl auth can-i … --as=system:serviceaccount:<namespace>:<имя>`.

::lab{id=sec-rbac-read-pods}

::lab{id=sec-rbac-deployer}
