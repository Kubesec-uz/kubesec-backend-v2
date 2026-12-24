---
kind: lesson
course: K8S-101
module: 3
slug: resourcequota-va-limitrange
locale: en
title: "ResourceQuota and LimitRange: working inside a namespace's limits"
summary: "How a ResourceQuota limits the total resource use of a namespace, why Pods must state requests or limits where a quota exists, and how a LimitRange supplies default values."
duration: 15m
level: 2
goals:
  - "Know what a ResourceQuota counts and read the output of kubectl describe quota"
  - "Find out from a ReplicaSet's events why a Deployment's Pods are not created"
  - "Give a container requests and limits"
  - "Set default requests and limits for a namespace with a LimitRange"
  - "Tell the \"must specify\" and \"exceeded quota\" messages apart"
sources:
  - {title: "Resource Quotas", url: "https://kubernetes.io/docs/concepts/policy/resource-quotas/"}
  - {title: "Limit Ranges", url: "https://kubernetes.io/docs/concepts/policy/limit-range/"}
  - {title: "Resource Management for Pods and Containers", url: "https://kubernetes.io/docs/concepts/configuration/manage-resources-containers/"}
  - {title: "Deployments", url: "https://kubernetes.io/docs/concepts/workloads/controllers/deployment/"}
relatedLabs: [k8s-resource-quota]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## What you need to know first {#prerequisites}

Deployments, ReplicaSets and `kubectl rollout status` (lesson 2), and reading events in `kubectl describe`. CPU is written in `m` (millicores: `500m` is half a core), memory in `Mi` (mebibytes).

## Requests and limits {#resources}

Every container can state two kinds of values. The scheduler uses `requests` to decide which node to place the Pod on, and the kubelet reserves that amount for the container. `limits` is the boundary the container cannot go over. If only `limits` is given and nothing else has supplied a default `requests`, Kubernetes uses the `limits` value as `requests` too.

```yaml
          resources:
            requests:
              cpu: 100m
              memory: 64Mi
            limits:
              cpu: 200m
              memory: 128Mi
```

## What a ResourceQuota is {#quota}

A **ResourceQuota** limits the total resource consumption of one namespace. The API server rejects a request that would violate the quota with `403 Forbidden`, and the message says which constraint would be violated.

| Quota key | What it limits |
|---|---|
| `requests.cpu`, `requests.memory` | the sum of `requests` of all Pods |
| `limits.cpu`, `limits.memory` | the sum of `limits` of all Pods |
| `pods` | the number of Pods in the namespace |

An important rule: if a quota for `cpu` or `memory` is enabled in a namespace, a Pod must state that value, otherwise the quota system may reject its creation. A `requests.*` quota requires `requests`; a `limits.*` quota requires `limits`.

> [!NOTE] Existing Pods are not affected
> Changing a quota does not affect resources that already exist: it checks only new requests.

## Worked example {#example}

```yaml title="kvota.yaml"
apiVersion: v1
kind: ResourceQuota
metadata:
  name: jamoa-kvota
spec:
  hard:
    requests.cpu: 500m
    requests.memory: 256Mi
    pods: "3"
```

```terminal
$ kubectl -n dars apply -f kvota.yaml
resourcequota/jamoa-kvota created
$ kubectl -n dars describe resourcequota jamoa-kvota
Name:            jamoa-kvota
Namespace:       dars
Resource         Used  Hard
--------         ----  ----
pods             0     3
requests.cpu     0     500m
requests.memory  0     256Mi
```

`Hard` is the limit, `Used` is what is taken now. Now try to create a Pod that states no resources:

```terminal
$ kubectl -n dars run sinov --image=busybox:1.38 -- sleep 86400
Error from server (Forbidden): pods "sinov" is forbidden: failed quota: jamoa-kvota: must specify requests.cpu for: sinov; requests.memory for: sinov
```

The message is exact: the container `sinov` must state `requests.cpu` and `requests.memory`.

## A Deployment stays silent {#deployment}

In the same way, apply the `ishchi` Deployment whose container has no resources (2 replicas, `busybox:1.38`, `sleep 86400`). This time there is no error:

```terminal
$ kubectl -n dars apply -f ishchi.yaml
deployment.apps/ishchi created
$ kubectl -n dars get deployment ishchi
NAME     READY   UP-TO-DATE   AVAILABLE   AGE
ishchi   0/2     0            0           5s
$ kubectl -n dars get pods
No resources found in dars namespace.
$ kubectl -n dars get replicaset
NAME               DESIRED   CURRENT   READY   AGE
ishchi-c758fcbfd   2         0         0       5s
```

Both the Deployment and the ReplicaSet were created, but there is not a single Pod. The ReplicaSet creates the Pods, so the rejection goes to it and is recorded in its events:

```terminal
$ kubectl -n dars describe replicaset -l app=ishchi | tail -n 2
  Warning  FailedCreate  4s               replicaset-controller  Error creating: pods "ishchi-c758fcbfd-cw4df" is forbidden: failed quota: jamoa-kvota: must specify requests.cpu for: ishchi; requests.memory for: ishchi
  Warning  FailedCreate  1s (x2 over 3s)  replicaset-controller  (combined from similar events): Error creating: pods "ishchi-c758fcbfd-fffr9" is forbidden: failed quota: jamoa-kvota: must specify requests.cpu for: ishchi; requests.memory for: ishchi
```

> [!NOTE] With no Pod, there is no Pod to look at
> `kubectl describe pod` and `kubectl logs` do not help here: the Pod was never created. Go one level up, to the ReplicaSet, or use `kubectl get events`.

## First way: give the Deployment resources {#fix-resources}

You can add `resources` to the container in the manifest or use `kubectl set resources`:

```terminal
$ kubectl -n dars set resources deployment ishchi --requests=cpu=100m,memory=64Mi
deployment.apps/ishchi resource requirements updated
$ kubectl -n dars rollout status deployment ishchi --timeout=150s
…
deployment "ishchi" successfully rolled out
$ kubectl -n dars describe resourcequota jamoa-kvota
Name:            jamoa-kvota
Namespace:       dars
Resource         Used   Hard
--------         ----   ----
pods             2      3
requests.cpu     200m   500m
requests.memory  128Mi  256Mi
```

Two Pods, each with 100m and 64Mi: `Used` shows exactly that.

## Second way: a LimitRange {#limitrange}

A **LimitRange** can set default `requests` and `limits` for every container in a namespace. A container that states no resources gets these values automatically at the moment its Pod is created.

```yaml title="standart.yaml"
apiVersion: v1
kind: LimitRange
metadata:
  name: standart
spec:
  limits:
    - type: Container
      defaultRequest:
        cpu: 50m
        memory: 32Mi
      default:
        cpu: 200m
        memory: 64Mi
```

`defaultRequest` is the default `requests`, `default` is the default `limits`. Now the `sinov` Pod that was rejected before is accepted:

```terminal
$ kubectl -n dars apply -f standart.yaml
limitrange/standart created
$ kubectl -n dars run sinov --image=busybox:1.38 -- sleep 86400
pod/sinov created
$ kubectl -n dars get pod sinov -o jsonpath='{.spec.containers[0].resources}{"\n"}'
{"limits":{"cpu":"200m","memory":"64Mi"},"requests":{"cpu":"50m","memory":"32Mi"}}
```

A LimitRange acts only when a Pod is admitted: Pods that already exist are not changed. If a Deployment without resources is held back by a quota, the ReplicaSet's next attempt succeeds once the LimitRange is added. In the lesson environment the Pods appeared on their own a few seconds after `kubectl apply -f standart.yaml`; if you do not want to wait, you can start a new rollout with `kubectl rollout restart deployment NAME`. [TEKSHIRISH: the effect of `rollout restart` on a Deployment held back by a quota was not tested in the lesson environment.]

## When the quota is used up {#exceeded}

The namespace now has three Pods (`pods: 3/3`). If you scale the Deployment further:

```terminal
$ kubectl -n dars scale deployment ishchi --replicas=3
deployment.apps/ishchi scaled
$ kubectl -n dars get deployment ishchi
NAME     READY   UP-TO-DATE   AVAILABLE   AGE
ishchi   2/3     2            2           13s
$ kubectl -n dars get events --field-selector reason=FailedCreate --sort-by=.lastTimestamp | tail -n 1
1s          Warning   FailedCreate   replicaset/ishchi-85858cc6fc   (combined from similar events): Error creating: pods "ishchi-85858cc6fc-kw9tt" is forbidden: exceeded quota: jamoa-kvota, requested: pods=1, used: pods=3, limited: pods=3
```

This is a different message: `exceeded quota` means the value is stated but goes over the limit. `requested`, `used` and `limited` tell you what is short.

## Common mistakes {#mistakes}

- **Deleting or raising the quota.** A quota is usually set by the cluster administrator; the task is to fit inside it.
- **Looking for the error in the Pod.** If the Pod was not created, the reason is in the ReplicaSet's events.
- **Giving the wrong kind of value.** If the quota counts `limits.*`, `requests` alone is not enough (and the other way round). Read the `must specify …` list in the message.
- **Giving a value that is too large.** Each Pod's value is multiplied by the number of replicas; the sum must not exceed `Hard`.

## Recap {#recap}

- A ResourceQuota limits the total of a namespace; `kubectl describe resourcequota` shows `Used` and `Hard`.
- Where compute resources have a quota, every container must state the matching `requests` or `limits`.
- If a Deployment's Pod is not created, read the `FailedCreate` event in `kubectl describe replicaset`.
- There are two fixes: give the container `resources`, or give the namespace defaults with a LimitRange.

::lab{id=k8s-resource-quota}
