---
kind: lesson
course: K8S-SEC-201
module: 1
slug: pod-security-restricted
locale: en
title: "The restricted level: writing securityContext correctly"
summary: "What the restricted level requires, securityContext at the pod and container level, checking compliance without changing the namespace, and bringing a running Deployment in line with restricted."
duration: 20m
level: 2
goals:
  - "List what restricted requires on top of baseline"
  - "Know which field is set at the pod level and which at the container level"
  - "Check existing pods against restricted with kubectl label --dry-run=server"
  - "Bring a Deployment's pod template in line with restricted while the app keeps working"
sources:
  - {title: "Pod Security Standards", url: "https://kubernetes.io/docs/concepts/security/pod-security-standards/"}
  - {title: "Pod Security Admission", url: "https://kubernetes.io/docs/concepts/security/pod-security-admission/"}
  - {title: "Enforce Pod Security Standards with Namespace Labels", url: "https://kubernetes.io/docs/tasks/configure-pod-container/enforce-standards-namespace-labels/"}
  - {title: "Configure a Security Context for a Pod or Container", url: "https://kubernetes.io/docs/tasks/configure-pod-container/security-context/"}
relatedLabs: [sec-pss-restricted]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## What you need to know first {#prerequisites}

You need the Pod Security levels and namespace labels from the previous lesson, as well as Deployments, their pod template (`spec.template`) and the `kubectl rollout status` command.

## What restricted requires {#requirements}

`baseline` **forbids** dangerous fields: a plain pod with nothing set passes it. `restricted` adds to all the baseline rules by **requiring some fields to be set explicitly**. That is why a plain pod does not pass restricted.

| Requirement | Field | Required value | Where it is set |
|---|---|---|---|
| No privilege escalation | `allowPrivilegeEscalation` | `false` | container only |
| Non-root user | `runAsNonRoot` | `true` | pod or container |
| User is not 0 | `runAsUser` | any non-zero number, or not set | pod or container |
| Seccomp profile | `seccompProfile.type` | `RuntimeDefault` or `Localhost` | pod or container |
| Capabilities dropped | `capabilities.drop` | the list includes `ALL` | container only |
| Added capabilities | `capabilities.add` | not set, or only `NET_BIND_SERVICE` | container only |
| Volume types | `spec.volumes[*]` | `configMap`, `csi`, `downwardAPI`, `emptyDir`, `ephemeral`, `persistentVolumeClaim`, `projected`, `secret` | pod |

What these fields do:

- `allowPrivilegeEscalation` controls whether a process can gain more privileges than its parent process (through a setuid file, for example). When it is not set, its value is `true`.
- `runAsNonRoot: true` means the container must not start as root (UID 0).
- `seccompProfile` filters the system calls a process can make. `RuntimeDefault` is the container runtime's default profile.
- `capabilities` are separate pieces of root's privileges. `drop: ["ALL"]` takes all of them away.

## Pod level and container level {#pod-vs-container}

`securityContext` is written in two places. `spec.securityContext` applies to every container in the pod. A container's own `securityContext` applies to that container only, and when both set the same field, the container's value wins.

`allowPrivilegeEscalation` and `capabilities` do not exist at the pod level: set them in **every** container (init containers too).

## Worked example: the hisobot app {#example}

_Pod names, IP addresses, times and `AGE` values in the output come from the lesson environment; yours will differ. [TEKSHIRISH: the exact values in a lab environment were not seen.]_

A Deployment named `hisobot` is running in the `s21-sec-res` namespace. The part of its pod template that matters:

```yaml title="hisobot.yaml"
    spec:
      containers:
        - name: hisobot
          image: {registry}/library/busybox:1.38@sha256:850f8d5ddea5167d5818f023fbbf809d9dcffc9d3c844e597e26b27b401ab7d5
          command: ["sh", "-c", "mkdir -p /tmp/www && echo hisobot-v1 > /tmp/www/index.html && exec httpd -f -p 8080 -h /tmp/www"]
          ports:
            - containerPort: 8080
```

Who is the container running as right now?

```terminal
$ kubectl -n s21-sec-res exec deploy/hisobot -- id
uid=0(root) gid=0(root) groups=0(root),10(wheel)
```

### Checking without changing the namespace {#dry-run}

When an `enforce` label is added to a namespace or changed, the API server tests the existing pods in that namespace against the new level and returns violations as warnings. With `--dry-run=server` this check runs and the label does not change:

```terminal
$ kubectl label --dry-run=server --overwrite ns s21-sec-res pod-security.kubernetes.io/enforce=restricted
Warning: existing pods in namespace "s21-sec-res" violate the new PodSecurity enforce level "restricted:latest"
Warning: hisobot-d695d9f7c-5jzxq: allowPrivilegeEscalation != false, unrestricted capabilities, runAsNonRoot != true, seccompProfile
namespace/s21-sec-res labeled (server dry run)
```

Four violations are listed. Each matches one row of the table above.

> [!NOTE] In KubeSec labs
> In a lab environment the platform manages namespace labels, so you cannot really set `enforce=restricted`; `--dry-run=server`, however, changes nothing. [TEKSHIRISH: it was not tested that this command prints the same output in a lab environment as in the lesson environment.]

### Fixing the template {#fix}

Set the user and seccomp at the pod level, and the other two fields in the container:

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

Once the old pod is completely gone, repeat the check. There is no warning: the pods comply with restricted.

```terminal
$ kubectl -n s21-sec-res get pods
NAME                       READY   STATUS    RESTARTS   AGE
hisobot-6cf74dd77d-zwmnq   1/1     Running   0          44s
$ kubectl label --dry-run=server --overwrite ns s21-sec-res pod-security.kubernetes.io/enforce=restricted
namespace/s21-sec-res labeled (server dry run)
```

### Is the app still working {#still-works}

A security setting must not break the app. Send a request through the Service from another pod in the same namespace (`mijoz`):

```terminal
$ kubectl -n s21-sec-res exec mijoz -- wget -qO- -T 3 http://hisobot.s21-sec-res.svc.cluster.local/
hisobot-v1
```

This app writes only to `/tmp` and listens on port 8080; it kept working as a non-root user. Always check this for your own app: a program that relies on root privileges may fail to start after a change like this.

## Common mistakes {#mistakes}

**`runAsNonRoot: true` is set, `runAsUser` is not, and the image runs as root.** The pod passes the Pod Security check, but the container does not start:

```terminal
$ kubectl -n s21-sec-res get pods -l app=hisobot2
NAME                        READY   STATUS                       RESTARTS   AGE
hisobot2-548bf4c858-fcjwg   0/1     CreateContainerConfigError   0          8s
```

The pod's events give the reason: `Error: container has runAsNonRoot and image will run as root`. The fix is to give `runAsUser` a non-zero number (or to build the image so that it runs as a non-root user itself).

**Fixing only a part.** If you add only `runAsNonRoot`, the other three violations stay:

```terminal
Warning: hisobot-67cf5c4cc4-jzj44: allowPrivilegeEscalation != false, unrestricted capabilities, seccompProfile
```

**Forgetting the old pod.** After an update the old pod stays in the `Terminating` state for a while and keeps showing up in the warning during that time. Wait until `kubectl get pods` shows only the new pod.

**Writing `capabilities` at the pod level.** There is no such field there; set it in every container.

## Recap {#recap}

- `restricted` = baseline + fields that must be set explicitly.
- The four main fields: `runAsNonRoot: true`, `allowPrivilegeEscalation: false`, `capabilities.drop: ["ALL"]`, `seccompProfile.type: RuntimeDefault`.
- The first and the last can be set at the pod level; the second and the third only in the container.
- `kubectl label --dry-run=server … enforce=restricted` tells you which pod fails which rule without changing the namespace.
- After the fix, check that the rollout has finished and the app answers.

::lab{id=sec-pss-restricted}
