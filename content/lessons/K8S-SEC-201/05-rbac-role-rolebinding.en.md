---
kind: lesson
course: K8S-SEC-201
module: 3
slug: rbac-role-rolebinding
locale: en
title: "RBAC: Role, RoleBinding and least privilege"
summary: "Giving a ServiceAccount precise permissions inside one namespace: Role rules, RoleBinding, API groups, the built-in view and edit roles, and checking the result with kubectl auth can-i."
duration: 25m
level: 2
goals:
  - "Read and write the three parts of a Role rule: apiGroups, resources, verbs"
  - "Bind a Role to a ServiceAccount with a RoleBinding"
  - "Check allowed and refused actions with kubectl auth can-i --as"
  - "Find which API group a resource is in"
  - "Know what the built-in view and edit roles allow, and choose least privilege"
sources:
  - {title: "Using RBAC Authorization", url: "https://kubernetes.io/docs/reference/access-authn-authz/rbac/"}
  - {title: "Service Accounts", url: "https://kubernetes.io/docs/concepts/security/service-accounts/"}
  - {title: "kubectl auth can-i", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_auth/kubectl_auth_can-i/"}
relatedLabs: [sec-rbac-read-pods, sec-rbac-deployer]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## What you need to know first {#prerequisites}

You should know what a namespace, a pod and a Deployment are, and how to use `kubectl get` and `kubectl apply`. About a ServiceAccount, this much is enough: it is an account that a program (a pod, a CI system), not a person, uses to talk to the API server.

## Who, what, where {#model}

RBAC (Role-Based Access Control) asks three questions about every request: **who** is asking, **which action**, and **on which resource**. The answer is kept in four kinds of object:

| Object | Purpose | Scope |
|---|---|---|
| Role | a list of permissions | one namespace |
| ClusterRole | a list of permissions | the whole cluster |
| RoleBinding | binds a role to a subject | one namespace |
| ClusterRoleBinding | binds a role to a subject | the whole cluster |

Two important rules:

- Permissions only **add up**. There are no “deny” rules: what is not written is not allowed.
- A new ServiceAccount has no permissions (apart from the very basic ones needed for API discovery).

The full name of a ServiceAccount on the API server is `system:serviceaccount:<namespace>:<name>`.

## Role and RoleBinding {#role-and-binding}

_Pod names, IP addresses, times and `AGE` values in the output come from the lesson environment; yours will differ. [TEKSHIRISH: the exact values in a lab environment were not seen.]_

The `hisobotchi` ServiceAccount in the `s21-sec-rbac` namespace must be able to read ConfigMaps and nothing else.

```terminal
$ kubectl -n s21-sec-rbac create serviceaccount hisobotchi
serviceaccount/hisobotchi created
$ kubectl auth can-i list configmaps -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:hisobotchi
no
```

`kubectl auth can-i` asks the API server whether an action is allowed; `--as` asks the question as another account.

> [!NOTE] Permission for --as
> For `--as` to work, you yourself need permission to act as another account (impersonation). [TEKSHIRISH: the lesson's commands were run as the cluster administrator; whether your account has this permission in a lab environment was not tested.]

Create a Role and look inside it:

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

The three parts of a rule: `apiGroups` is the API group the resource is in (`""` is the core group), `resources` is which resources, and `verbs` is which actions (`get`, `list`, `watch`, `create`, `update`, `patch`, `delete`).

A Role on its own gives nothing to anybody. A RoleBinding binds it to a subject:

```terminal
$ kubectl -n s21-sec-rbac create rolebinding hisobotchi-configmap-reader --role=configmap-reader --serviceaccount=s21-sec-rbac:hisobotchi
rolebinding.rbac.authorization.k8s.io/hisobotchi-configmap-reader created
$ kubectl -n s21-sec-rbac get rolebinding -o wide
NAME                          ROLE                    AGE   USERS   GROUPS   SERVICEACCOUNTS
hisobotchi-configmap-reader   Role/configmap-reader   0s                     s21-sec-rbac/hisobotchi
```

## Checking: both allowed and refused {#verify}

Check not only that it “works” but also that there is “nothing extra”:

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

It can read, it cannot delete, and in another namespace (`s21-sec-rbac2`) it can do nothing. A real request shows the same:

```terminal
$ kubectl -n s21-sec-rbac get pods --as=system:serviceaccount:s21-sec-rbac:hisobotchi
Error from server (Forbidden): pods is forbidden: User "system:serviceaccount:s21-sec-rbac:hisobotchi" cannot list resource "pods" in API group "" in the namespace "s21-sec-rbac"
```

The error message has everything you need: who, which action, which resource, which API group, which namespace.

## API groups {#api-groups}

Not every resource is in the core group. `kubectl api-resources` shows the group (the part before `/` in the `APIVERSION` column):

```terminal
$ kubectl api-resources --api-group=batch
NAME       SHORTNAMES   APIVERSION   NAMESPACED   KIND
cronjobs   cj           batch/v1     true         CronJob
jobs                    batch/v1     true         Job
```

The `rejalashtiruvchi` ServiceAccount must create and update CronJobs. The manifest has the wrong group, `""`:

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

The manifest applies without an error, but the permission does not appear:

```terminal
$ kubectl apply -f cron-role.yaml
role.rbac.authorization.k8s.io/cronjob-manager created
rolebinding.rbac.authorization.k8s.io/rejalashtiruvchi-cronjob-manager created
$ kubectl auth can-i create cronjobs.batch -n s21-sec-rbac --as=system:serviceaccount:s21-sec-rbac:rejalashtiruvchi
no
```

After changing it to `apiGroups: ["batch"]` and applying again:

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

`kubectl create role … --resource=cronjobs` finds and writes the group for you; when you write the YAML by hand, it is up to you. In `can-i`, too, write `resource.group`: `cronjobs.batch`, `deployments.apps`.

## Built-in roles: view and edit {#builtin-roles}

A cluster comes with ready-made ClusterRoles: `view`, `edit`, `admin`, `cluster-admin`. A RoleBinding can point to a ClusterRole as well; the permissions are then given only inside the namespace the RoleBinding is in. `view` was bound to `kuzatuvchi`, and `edit` to `muharrir`:

```terminal
$ kubectl -n s21-sec-rbac create rolebinding kuzatuvchi-view --clusterrole=view --serviceaccount=s21-sec-rbac:kuzatuvchi
rolebinding.rbac.authorization.k8s.io/kuzatuvchi-view created
$ kubectl -n s21-sec-rbac create rolebinding muharrir-edit --clusterrole=edit --serviceaccount=s21-sec-rbac:muharrir
rolebinding.rbac.authorization.k8s.io/muharrir-edit created
```

| Question (`can-i`) | `kuzatuvchi` (view) | `muharrir` (edit) |
|---|---|---|
| `list pods -n s21-sec-rbac` | yes | yes |
| `get secrets -n s21-sec-rbac` | no | yes |
| `create deployments.apps -n s21-sec-rbac` | no | yes |
| `list pods -n s21-sec-rbac2` | no | no |

> [!SECURITY] edit opens Secrets too
> According to the documentation, the `edit` role allows accessing Secrets in the namespace and running pods as any ServiceAccount. `view` does not show Secrets. For a task like “let it manage Deployments”, `edit` is too much: create your own Role that names the exact resources.

If you bind the same `view` with a ClusterRoleBinding instead of a RoleBinding, the permissions spread to every namespace: in the lesson environment `list pods -n kube-system` then answered `yes` too.

## Common mistakes {#mistakes}

- **Binding to a name that does not exist.** `kubectl create rolebinding` created a binding without any error both to a Role that does not exist (`--role=yoq-role`) and to a misspelled ServiceAccount. Only `can-i` shows the mistake.
- **Leaving the namespace out of `--serviceaccount`.** The form is `<namespace>:<name>`; otherwise you get `error: serviceaccount must be <namespace>:<name>`.
- **Using a ClusterRoleBinding.** When the permission is needed in one namespace, use a RoleBinding.
- **The wrong API group.** Deployment is `apps`, CronJob is `batch`, pod and ConfigMap are `""`.
- **Checking only for `yes`.** Least privilege means the actions that must be refused really answer `no`.

## Recap {#recap}

- A Role says what may be done; a RoleBinding says who may do it; both work inside one namespace.
- A rule = `apiGroups` + `resources` + `verbs`; what is not written is refused.
- RoleBinding + ClusterRole = a ready-made role, but only in that namespace.
- `view` does not show Secrets; `edit` does.
- Always check both sides: `kubectl auth can-i … --as=system:serviceaccount:<namespace>:<name>`.

::lab{id=sec-rbac-read-pods}

::lab{id=sec-rbac-deployer}
