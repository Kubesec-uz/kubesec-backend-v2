---
kind: lesson
course: K8S-SEC-201
module: 1
slug: pod-security-baseline
locale: en
title: "Pod Security Standards: the baseline level and a rejected pod"
summary: "The three Pod Security Standards levels, turning them on with namespace labels, what baseline forbids, and fixing a rejected pod manifest by reading the error message."
duration: 15m
level: 2
goals:
  - "Tell apart the Pod Security Standards levels: privileged, baseline and restricted"
  - "Read from namespace labels which level is on and in which mode"
  - "Find the field that breaks a rule in the API server's error message"
  - "Bring a manifest in line with baseline and start the pod"
  - "Explain why a Deployment is created while its pod is not"
sources:
  - {title: "Pod Security Standards", url: "https://kubernetes.io/docs/concepts/security/pod-security-standards/"}
  - {title: "Pod Security Admission", url: "https://kubernetes.io/docs/concepts/security/pod-security-admission/"}
  - {title: "Enforce Pod Security Standards with Namespace Labels", url: "https://kubernetes.io/docs/tasks/configure-pod-container/enforce-standards-namespace-labels/"}
  - {title: "Configure a Security Context for a Pod or Container", url: "https://kubernetes.io/docs/tasks/configure-pod-container/security-context/"}
relatedLabs: [pss-fix-privileged]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## What you need to know first {#prerequisites}

You should know what a pod and a namespace are, how to apply a manifest with `kubectl apply -f`, and how to read `kubectl get` output. Remember, too, that indentation matters in YAML.

## Why restrict pods {#why}

A container normally runs isolated from its node. A few fields in a pod manifest take that isolation away: `privileged: true`, for example, or `hostNetwork` and `hostPID`, which show the pod the node's network and processes. According to the documentation, a privileged pod disables most security mechanisms. So a cluster should not accept such pods unless that has been allowed on purpose.

## Three levels {#levels}

The Kubernetes documentation defines three ready-made levels, the **Pod Security Standards**. Each one is stricter than the one before:

| Level | Meaning |
|---|---|
| `privileged` | No restrictions: the widest permissions, with known privilege escalations still open |
| `baseline` | Closes known privilege escalations; a plain pod (with no extra settings) passes |
| `restricted` | The strictest level: follows current pod hardening recommendations. Covered in the next lesson |

## Namespace labels and modes {#labels}

The level is checked by **Pod Security Admission** (stable since Kubernetes v1.25). It runs inside the API server and looks at namespace labels:

```text
pod-security.kubernetes.io/<MODE>: <LEVEL>
```

`<LEVEL>` is the name of a level and `<MODE>` is a mode. There are three modes:

| Mode | When a rule is broken |
|---|---|
| `enforce` | the pod is rejected |
| `warn` | the user gets a warning, the pod is accepted |
| `audit` | a record is added to the audit log, the pod is accepted |

One namespace can have several modes, and even a different level for each.

> [!NOTE] In KubeSec labs
> In a lab environment the platform itself puts the `enforce=baseline` and `warn=baseline` labels on every namespace and puts them back if they are changed. [TEKSHIRISH: this behavior is described in the platform's documentation; it could not be tested in the lesson environment.] So the `kubectl label` command in the example below is not needed in a lab, but it does no harm.

## What baseline forbids {#baseline}

The baseline rules you will meet most often:

| Rule | Field | Allowed value |
|---|---|---|
| Privileged container | `securityContext.privileged` | not set, or `false` |
| Host namespaces | `spec.hostNetwork`, `spec.hostPID`, `spec.hostIPC` | not set, or `false` |
| Added capabilities | `securityContext.capabilities.add` | only those on a short list (for example `CHOWN`, `KILL`, `NET_BIND_SERVICE`) |
| hostPath volume | `spec.volumes[*].hostPath` | not set |
| Host port | `ports[*].hostPort` | not set, or `0` |
| Seccomp | `securityContext.seccompProfile.type` | not `Unconfined` |

The full list (AppArmor, SELinux, sysctls and more) is on the “Pod Security Standards” page in the sources.

## Worked example {#example}

_Pod names, IP addresses, times and `AGE` values in the output come from the lesson environment; yours will differ. [TEKSHIRISH: the exact values in a lab environment were not seen.]_

Create a namespace, turn baseline on, and look at the labels:

```terminal
$ kubectl create namespace s21-sec-pss
namespace/s21-sec-pss created
$ kubectl label namespace s21-sec-pss pod-security.kubernetes.io/enforce=baseline pod-security.kubernetes.io/warn=baseline
namespace/s21-sec-pss labeled
$ kubectl get namespace s21-sec-pss --show-labels
NAME          STATUS   AGE   LABELS
s21-sec-pss   Active   0s    kubernetes.io/metadata.name=s21-sec-pss,pod-security.kubernetes.io/enforce=baseline,pod-security.kubernetes.io/warn=baseline
```

Here is a pod manifest written for checking the network. To make things “convenient”, its author gave it the node's network, the node's processes and the `NET_ADMIN` capability:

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

> [!NOTE] What {registry} is
> A lab environment has no internet; images come from an internal registry. `{registry}` stands for that registry's address: copy it from the ready-made manifest the lab gives you. [TEKSHIRISH: the address is different in every environment; the lesson's commands were checked with `docker.io`.]

```terminal
$ kubectl apply -f tools-pod.yaml
Error from server (Forbidden): error when creating "tools-pod.yaml": pods "tools" is forbidden: violates PodSecurity "baseline:latest": non-default capabilities (container "tools" must not include "NET_ADMIN" in securityContext.capabilities.add), host namespaces (hostNetwork=true, hostPID=true)
$ kubectl -n s21-sec-pss get pods
No resources found in s21-sec-pss namespace.
```

Read the message piece by piece:

- `violates PodSecurity "baseline:latest"` is the level that was broken;
- `non-default capabilities (container "tools" must not include "NET_ADMIN" …)` is the first reason: which container and which field;
- `host namespaces (hostNetwork=true, hostPID=true)` is the second reason.

The API server lists every violation in one message. So the fix is to remove the fields it lists. Delete the `hostNetwork` and `hostPID` lines and the whole `securityContext` block:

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

You can try it first with `--dry-run=server`: the check runs, but nothing is created.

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

> [!SECURITY] Do not turn the protection off
> Changing the namespace label to `privileged` so that a rejected pod “gets through” does not solve the problem; it removes the protection. The thing to fix is the manifest.

## What happens with a Deployment {#workloads}

Pods are usually created not directly but through a Deployment or a Job. The `enforce` mode applies only to pod objects, while `warn` and `audit` also apply to objects such as a Deployment. As a result, a Deployment that breaks a rule **is created**, but its pod is not. A Deployment whose pod template has `hostPID: true`:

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

When you see a Deployment stuck at `READY 0/1`, look for the reason in the namespace's events (`kubectl get events`) or in `kubectl describe replicaset`.

## Common mistakes {#mistakes}

- **Missing the warning.** The line `Warning: would violate PodSecurity …` is followed by `created`, but no pod appears.
- **Fixing only one reason.** The message lists several violations separated by commas; fix all of them.
- **A field in the wrong place.** `hostNetwork` and `hostPID` belong at the pod level (`spec`); `privileged` and `capabilities` belong in the container's `securityContext`.
- **Writing a capability with `CAP_`.** A manifest says `NET_ADMIN`, not `CAP_NET_ADMIN`.

## Recap {#recap}

- The Pod Security Standards are three levels: `privileged`, `baseline`, `restricted`.
- A level is turned on with a namespace label: `pod-security.kubernetes.io/enforce=baseline`.
- `enforce` rejects the pod; the error message names every field that breaks a rule.
- The fix is to remove the dangerous fields from the manifest or give them an allowed value.
- A Deployment is created, but a pod that breaks a rule is not: check the events.

::lab{id=pss-fix-privileged}
