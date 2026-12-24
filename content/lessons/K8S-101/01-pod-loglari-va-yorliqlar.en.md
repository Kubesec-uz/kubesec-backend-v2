---
kind: lesson
course: K8S-101
module: 1
slug: pod-loglari-va-yorliqlar
locale: en
title: "A Pod, its logs and labels"
summary: "What a Pod is, how to read the lines a container writes with kubectl logs, and how to add, change and remove an object's labels with kubectl label."
duration: 12m
level: 1
goals:
  - "Know what a Pod is and read its state in the output of kubectl get"
  - "Read Pod logs with kubectl logs: all of them, the last lines, or by label"
  - "Pick the line you need out of the logs with grep"
  - "Add, replace and remove labels with kubectl label"
  - "Select objects by label (-l)"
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
## What you need to know first {#prerequisites}

It is enough to be able to type commands in a terminal and read a YAML file. You also need a general idea of a container: an isolated process started from one image.

## What a Pod is {#pod}

Kubernetes does not run a container on its own; it runs it inside a **Pod**. According to the documentation, a Pod is the smallest unit you can create and manage in Kubernetes: one or more containers that share storage and network resources.

Every Pod lives in a **namespace**. In `kubectl` you name the namespace with `-n`; without it, the command looks at the `default` namespace. All examples in this lesson were run in the `dars` namespace.

## Where logs come from {#logs}

Everything the program in a container writes to standard output (`stdout`) and the error stream (`stderr`) is captured by the container runtime. `kubectl logs` shows those records. So if the program writes to a file, `kubectl logs` does not see it.

| Command | What it does |
|---|---|
| `kubectl logs POD` | all logs of the Pod |
| `kubectl logs POD --tail=N` | only the last N lines |
| `kubectl logs POD -f` | follow the logs (stop with Ctrl+C) |
| `kubectl logs POD -c CONTAINER` | one specific container in the Pod |
| `kubectl logs POD --previous` | the previous instance of the container (before a restart) |
| `kubectl logs -l KEY=VALUE` | Pods whose label matches |

> [!NOTE] When you call it with a label
> With a Pod name, `--tail` defaults to `-1`, that is, all lines. When you select with `-l`, only the last 10 lines are printed by default. Add `--tail=-1` to see everything.

## Labels {#labels}

A **label** is a `key=value` pair attached to an object. Labels are used to organize objects and to select subsets of them. Unlike a name, a label does not have to be unique: many objects can carry the same label. In the next lessons you will see that both a Deployment and a Service find their Pods by label.

Both the key and the value begin with a letter or a number, may contain letters, numbers, `-`, `_` and `.`, and are at most 63 characters long.

| Command | What it does |
|---|---|
| `kubectl label pod POD key=value` | adds a label |
| `kubectl label pod POD key=new --overwrite` | replaces the value of an existing label |
| `kubectl label pod POD key-` | removes the label (trailing minus) |
| `kubectl get pods --show-labels` | shows the labels |
| `kubectl get pods -l key=value` | selects only matching Pods |

## Worked example {#example}

The Pod `hisobchi` writes a few lines when it starts and then sleeps:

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

> [!NOTE] The image name
> A lab environment has no internet; images come from an internal registry, and in the objects a lab prepares for you the image name is longer and includes that registry's address. [TEKSHIRISH: that the short name `busybox:1.38` also works inside a lab is taken from a lab's task text; the lesson's commands were checked with the image from `docker.io`.]

> [!NOTE] Your output will differ a little
> In this course's output, the endings of Pod names, IP addresses, `AGE` and times come from the lesson environment; yours will differ. [TEKSHIRISH: the exact values and message texts of a lab cluster (Kubernetes v1.36.8) were not seen in the lesson environment (v1.36.4).]

Create the Pod and wait until it is ready:

```terminal
$ kubectl -n dars apply -f hisobchi.yaml
pod/hisobchi created
$ kubectl -n dars wait pod/hisobchi --for=condition=Ready --timeout=120s
pod/hisobchi condition met
$ kubectl -n dars get pods
NAME       READY   STATUS    RESTARTS   AGE
hisobchi   1/1     Running   0          2s
```

`READY 1/1` means one container out of one is ready; `STATUS Running` means the Pod is running. Now read the logs:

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

When the log is long, pick out the line you need with `grep`:

```terminal
$ kubectl -n dars logs hisobchi | grep 'qadam 3'
qadam 3
```

Now labels. The Pod has one label so far; add a second one:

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

You cannot replace an existing label with the plain command; you need `--overwrite`:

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

Checking the value of one label, and removing a label:

```terminal
$ kubectl -n dars get pod hisobchi -o jsonpath='{.metadata.labels.muhit}{"\n"}'
ishlab-chiqarish
$ kubectl -n dars label pod hisobchi muhit-
pod/hisobchi unlabeled
```

## Common mistakes {#mistakes}

**The namespace is missing.** Without `-n`, `kubectl` looks for the Pod in `default`:

```terminal
$ kubectl logs hisobchi
error: error from server (NotFound): pods "hisobchi" not found in namespace "default"
```

**The label value is "roughly right".** A label value is plain text and is compared exactly: `yes` and `true`, or `sinov` and `Sinov`, are different values. Write it the way the task writes it.

**An unquoted `yes` or `true` in a manifest.** YAML reads such words as booleans, and a label value must be a string. A manifest with `tekshirildi: yes` under `labels` is rejected:

```terminal
$ kubectl apply --dry-run=server -f p.yaml
error: unable to decode "p.yaml": json: cannot unmarshal bool into Go struct field ObjectMeta.metadata.labels of type string
```

In a manifest, put such a value in quotes: `tekshirildi: "yes"`. The `kubectl label` command does not have this problem: it always sends the value as a string.

**`--previous` does not always work.** If the container has not restarted yet, there is no previous instance:

```terminal
$ kubectl -n dars logs hisobchi --previous
Error from server (BadRequest): previous terminated container "hisobchi" in pod "hisobchi" not found
```

## Recap {#recap}

- A Pod is the smallest unit Kubernetes runs; it always lives in a namespace.
- `kubectl logs` shows the lines a container wrote to `stdout` and `stderr`; narrow it with `--tail`, `-f`, `--previous` and `-l`.
- A label is `key=value`; add it with `kubectl label`, replace it with `--overwrite`, remove it with `key-`.
- `-l key=value` selects by label; the value must match exactly.

Now try these skills in the lab:

::lab{id=k8s-pod-logs}
