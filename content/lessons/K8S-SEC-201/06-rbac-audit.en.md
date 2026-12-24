---
kind: lesson
course: K8S-SEC-201
module: 3
slug: rbac-audit
locale: en
title: "RBAC audit: finding and removing an excessive permission"
summary: "Looking for an excessive permission given cluster-wide: checking every ServiceAccount with kubectl auth can-i, finding the binding and the role the permission comes from, and narrowing it without breaking anyone else."
duration: 25m
level: 3
goals:
  - "Find, among several ServiceAccounts, the one that has a dangerous permission"
  - "Work out which ClusterRoleBinding and ClusterRole give the permission"
  - "Narrow the permission in two ways: editing the role or replacing the binding"
  - "Explain why deleting the ServiceAccount is not enough"
  - "Check after the fix that the permissions that are needed are still there"
sources:
  - {title: "Using RBAC Authorization", url: "https://kubernetes.io/docs/reference/access-authn-authz/rbac/"}
  - {title: "kubectl auth can-i", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_auth/kubectl_auth_can-i/"}
  - {title: "Good practices for Kubernetes Secrets", url: "https://kubernetes.io/docs/concepts/security/secrets-good-practices/"}
relatedLabs: [sec-rbac-audit]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}, {tool: jq, version: "1.8.2"}]
---
## What you need to know first {#prerequisites}

You need Role, RoleBinding and `kubectl auth can-i --as` from the previous lesson. This lesson works with their cluster-level counterparts, ClusterRole and ClusterRoleBinding.

## Why audit {#why}

A ClusterRoleBinding gives permissions in **every** namespace. One extra word, such as `delete` in a role's rule or `secrets` in its list of resources, spreads across the whole cluster. You cannot spot such a mistake from the binding's name: a role called `metrics-…` or `…-reader` can hold anything. The documentation asks for particular care with `list` and `watch` on Secrets: `list` lets the subject read the contents of the Secrets as well.

An audit has four steps: **who has it → where it comes from → narrow it → check again**.

## Worked example {#example}

_Pod names, IP addresses, times and `AGE` values in the output come from the lesson environment; yours will differ. [TEKSHIRISH: the exact values in a lab environment were not seen.]_

The `s21-sec-audit` namespace has several ServiceAccounts. We know that one of them **can delete** pods across the whole cluster, though it was only supposed to view them.

```terminal
$ kubectl -n s21-sec-audit get serviceaccounts
NAME      AGE
arxiv     0s
default   0s
kesh      0s
skaner    0s
```

### Step 1: who has it {#who}

Ask one question as each account. For the namespace, take not its own but a foreign one (`kube-system`): then only a cluster-wide permission answers `yes`.

```terminal
$ for sa in $(kubectl -n s21-sec-audit get serviceaccounts -o jsonpath="{.items[*].metadata.name}"); do echo "$sa: $(kubectl auth can-i delete pods -n kube-system --as=system:serviceaccount:s21-sec-audit:$sa)"; done
arxiv: no
default: no
kesh: no
skaner: yes
```

The culprit is `skaner`. `--list` shows all of its permissions in that namespace:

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

> [!NOTE] In a lab environment
> `--as` needs the impersonation permission. [TEKSHIRISH: the lesson's commands were run as the cluster administrator; with your account in a lab environment the output may differ.]

### Step 2: where the permission comes from {#where-from}

A permission always comes through a **binding**. `-o wide` shows the subjects as well:

```terminal
$ kubectl get clusterrolebindings -o wide | grep -e NAME -e s21-sec-audit
NAME                 ROLE                                AGE   USERS   GROUPS   SERVICEACCOUNTS
s21-sec-cache-view   ClusterRole/view                    0s                     s21-sec-audit/kesh
s21-sec-inspector    ClusterRole/s21-sec-pod-inspector   0s                     s21-sec-audit/skaner
```

(The spacing between columns is shortened here; in the real output the columns are much wider.)

When there are many bindings, filtering by one subject with `jq` is handy. This command looks at both kinds of binding:

```terminal
$ kubectl get clusterrolebindings,rolebindings -A -o json | jq -r '.items[] | select(any(.subjects[]?; .kind == "ServiceAccount" and .name == "skaner" and .namespace == "s21-sec-audit")) | "\(.kind)/\(.metadata.name) -> \(.roleRef.kind)/\(.roleRef.name)"'
ClusterRoleBinding/s21-sec-inspector -> ClusterRole/s21-sec-pod-inspector
```

Now look inside the role:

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

The chain is found: `skaner` → `s21-sec-inspector` (ClusterRoleBinding) → `s21-sec-pod-inspector` (ClusterRole) → `delete`.

### Step 3: narrowing {#narrow}

**First way: edit the role.** Take the extra verb out of the role's manifest:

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

Without a manifest, `kubectl edit clusterrole <name>` makes the same change. Keep in mind that when a role changes, the permissions of **every** subject bound to it change. First look at the list from step 2 to see who else uses the role.

**Second way: replace the binding.** Leave the role alone and move the subject to a narrower role. A binding's `roleRef` field cannot be changed:

```terminal
$ kubectl patch clusterrolebinding s21-sec-inspector --type merge -p '{"roleRef":{"apiGroup":"rbac.authorization.k8s.io","kind":"ClusterRole","name":"view"}}'
The ClusterRoleBinding "s21-sec-inspector" is invalid: roleRef: Invalid value: {"APIGroup":"rbac.authorization.k8s.io","Kind":"ClusterRole","Name":"view"}: cannot change roleRef
```

So the binding is deleted and a new one is created:

```terminal
$ kubectl delete clusterrolebinding s21-sec-inspector
clusterrolebinding.rbac.authorization.k8s.io "s21-sec-inspector" deleted
$ kubectl create clusterrole s21-sec-pod-viewer --verb=get,list,watch --resource=pods,pods/log
clusterrole.rbac.authorization.k8s.io/s21-sec-pod-viewer created
$ kubectl create clusterrolebinding s21-sec-inspector --clusterrole=s21-sec-pod-viewer --serviceaccount=s21-sec-audit:skaner
clusterrolebinding.rbac.authorization.k8s.io/s21-sec-inspector created
```

Between the delete and the create the subject has no permissions at all; take that into account on a running system.

### Step 4: checking again {#recheck}

The extra permission is gone, the needed one stays, and nobody else's changed. Check all three:

```terminal
$ for sa in $(kubectl -n s21-sec-audit get serviceaccounts -o jsonpath="{.items[*].metadata.name}"); do echo "$sa: delete=$(kubectl auth can-i delete pods -n kube-system --as=system:serviceaccount:s21-sec-audit:$sa) list=$(kubectl auth can-i list pods -n kube-system --as=system:serviceaccount:s21-sec-audit:$sa)"; done
arxiv: delete=no list=no
default: delete=no list=no
kesh: delete=no list=yes
skaner: delete=no list=yes
```

## Deleting the ServiceAccount is not a fix {#delete-is-not-a-fix}

You may be tempted to simply delete the offending account. That was tried **before** the fix:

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

A binding remembers its subject by **name** and does not go away when the account is deleted. As soon as a new account with the same name is created, the old permission passes to it.

## Common mistakes {#mistakes}

- **Trusting the name.** The name of a role or a binding does not tell you what is inside; read it with `describe`.
- **Removing every permission.** Deleting the binding and putting nothing in its place takes away the needed permission too.
- **Editing a shared role without thinking.** Built-in roles such as `view` are used by many; do not change them.
- **Checking only in your own namespace.** Test a cluster-wide permission in a foreign namespace (`-n kube-system`) or with `--all-namespaces`.
- **Not checking again.** Repeat step 4 after every fix.

## Recap {#recap}

- An audit: who has it → which binding → which role → narrow it → check again.
- `kubectl auth can-i <verb> <resource> -n <foreign namespace> --as=…` is the most reliable question.
- `kubectl get clusterrolebindings -o wide` and `jq` lead from the subject to the binding.
- `roleRef` does not change: the binding is deleted and created again.
- Deleting the account does not remove the permission; the binding stays.

::lab{id=sec-rbac-audit}
