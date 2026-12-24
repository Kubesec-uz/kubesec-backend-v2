---
kind: lesson
course: K8S-101
module: 1
slug: deployment-kengaytirish-va-qaytarish
locale: en
title: "Deployments: scaling and rolling back an update"
summary: "How a Deployment, a ReplicaSet and Pods are connected, how to change the number of replicas, what rollout history is, and how to roll back a failed update with kubectl rollout undo."
duration: 15m
level: 1
goals:
  - "Explain how a Deployment, a ReplicaSet and a Pod are connected"
  - "Change the number of replicas with kubectl scale and check the result"
  - "Tell which change creates a new revision and which does not"
  - "Go back to an earlier revision with kubectl rollout history and rollout undo"
  - "Know the difference between the RollingUpdate and Recreate strategies"
sources:
  - {title: "Deployments", url: "https://kubernetes.io/docs/concepts/workloads/controllers/deployment/"}
  - {title: "kubectl scale", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_scale/"}
  - {title: "kubectl rollout history", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_rollout/kubectl_rollout_history/"}
  - {title: "kubectl rollout undo", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_rollout/kubectl_rollout_undo/"}
relatedLabs: [k8s-deployment-scale, k8s-rollout-undo]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## What you need to know first {#prerequisites}

You need to know what a Pod is, `kubectl get`, `kubectl logs` and labels (lesson 1).

## Deployment, ReplicaSet, Pod {#chain}

Pods are usually not created by hand. You describe the desired state in a **Deployment**: which image and how many copies. The Deployment controller brings the actual state to that state. It does so through a **ReplicaSet**: a ReplicaSet keeps the required number of identical Pods.

```yaml title="salom.yaml"
apiVersion: apps/v1
kind: Deployment
metadata:
  name: salom
spec:
  replicas: 1
  selector:
    matchLabels:
      app: salom
  template:
    metadata:
      labels:
        app: salom
    spec:
      containers:
        - name: web
          image: busybox:1.38
          command: ["sh", "-c", "mkdir -p /tmp/www && echo \"salom, men $(hostname)\" > /tmp/www/index.html && exec httpd -f -p 8080 -h /tmp/www"]
          ports:
            - containerPort: 8080
```

`spec.replicas` is how many Pods you want (1 if omitted). `spec.template` is the Pod template. `spec.selector` is the label by which the Deployment finds its Pods.

```terminal
$ kubectl -n dars apply -f salom.yaml
deployment.apps/salom created
$ kubectl -n dars rollout status deployment salom --timeout=120s
deployment "salom" successfully rolled out
$ kubectl -n dars get deployment,replicaset,pod
NAME                    READY   UP-TO-DATE   AVAILABLE   AGE
deployment.apps/salom   1/1     1            1           1s

NAME                              DESIRED   CURRENT   READY   AGE
replicaset.apps/salom-96f8ff45d   1         1         1       1s

NAME                        READY   STATUS    RESTARTS   AGE
pod/salom-96f8ff45d-6nfqb   1/1     Running   0          1s
```

Look at the names: the ReplicaSet's name is made of the Deployment's name and a hash of the Pod template, and a Pod's name is made of the ReplicaSet's name.

## Scaling {#scale}

```terminal
$ kubectl -n dars scale deployment salom --replicas=3
deployment.apps/salom scaled
$ kubectl -n dars rollout status deployment salom --timeout=120s
deployment "salom" successfully rolled out
$ kubectl -n dars get deployment salom
NAME    READY   UP-TO-DATE   AVAILABLE   AGE
salom   3/3     3            3           2s
```

`READY 3/3` means three of the three requested Pods are ready. You can read the same two numbers straight from the API: the first is what you asked for, the second is how many Pods are ready.

```terminal
$ kubectl -n dars get deployment salom -o jsonpath='{.spec.replicas} {.status.readyReplicas}{"\n"}'
3 3
```

Instead of `kubectl scale` you can change `replicas` in the manifest and run `kubectl apply`. The requested number changes at once; the number of ready Pods catches up when the Pods have started. That is why waiting with `kubectl rollout status` is useful.

If you delete one of the Pods, the ReplicaSet creates a new one in its place:

```terminal
$ kubectl -n dars delete pod salom-96f8ff45d-6nfqb
pod "salom-96f8ff45d-6nfqb" deleted from dars namespace
$ kubectl -n dars get pods -l app=salom
NAME                    READY   STATUS    RESTARTS   AGE
salom-96f8ff45d-ccqw9   1/1     Running   0          35s
salom-96f8ff45d-dcsf9   1/1     Running   0          35s
salom-96f8ff45d-m9hqb   1/1     Running   0          34s
```

## Rollouts and revisions {#rollout}

A rollout starts only when the Pod template (`spec.template`) changes: for example, the image or an environment variable. Changing the number of replicas is not a rollout. Every rollout creates a new ReplicaSet and a new **revision**.

```terminal
$ kubectl -n dars set env deployment/salom RANG=yashil
deployment.apps/salom env updated
$ kubectl -n dars rollout status deployment salom --timeout=120s
…
deployment "salom" successfully rolled out
$ kubectl -n dars get replicaset
NAME               DESIRED   CURRENT   READY   AGE
salom-695949f788   3         3         3       37s
salom-96f8ff45d    0         0         0       73s
$ kubectl -n dars rollout history deployment salom
deployment.apps/salom 
REVISION  CHANGE-CAUSE
1         <none>
2         <none>

```

The old ReplicaSet was not deleted; it was scaled down to 0 Pods. The configuration of the earlier revision is stored in exactly that ReplicaSet; by default 10 old ReplicaSets are kept (`spec.revisionHistoryLimit`). To look inside a revision: `kubectl rollout history deployment salom --revision=2`.

## A broken rollout {#broken}

Now make a mistake on purpose: give an image tag that does not exist.

```terminal
$ kubectl -n dars set image deployment/salom web=busybox:9.99-yoq
deployment.apps/salom image updated
$ kubectl -n dars rollout status deployment salom --timeout=25s
error: timed out waiting for the condition
$ kubectl -n dars get pods -l app=salom
NAME                     READY   STATUS         RESTARTS   AGE
salom-695949f788-g5gqb   1/1     Running        0          70s
salom-695949f788-j9xcr   1/1     Running        0          72s
salom-695949f788-p72tc   1/1     Running        0          71s
salom-797cb87959-ltbn6   0/1     ErrImagePull   0          35s
```

The rollout is stuck. The new Pod cannot pull the image (`ErrImagePull`, later `ImagePullBackOff`); the events in `kubectl describe pod` tell you why. The old Pods keep running, because this Deployment's strategy is `RollingUpdate`.

| Strategy | How it works |
|---|---|
| `RollingUpdate` (default) | old Pods are scaled down gradually and new ones scaled up; `maxUnavailable` and `maxSurge` default to 25% |
| `Recreate` | all existing Pods are stopped first, then new ones are created |

> [!WARNING] Recreate and a broken version
> With `Recreate`, if the new version does not start, the old Pods are already gone: the application stops answering completely. See the strategy with `kubectl get deployment NAME -o jsonpath='{.spec.strategy}'`.

## Rolling back {#undo}

```terminal
$ kubectl -n dars rollout undo deployment salom
Warning: …
deployment.apps/salom rolled back
$ kubectl -n dars rollout status deployment salom --timeout=120s
deployment "salom" successfully rolled out
$ kubectl -n dars rollout history deployment salom
deployment.apps/salom 
REVISION  CHANGE-CAUSE
1         <none>
3         <none>
4         <none>

$ kubectl -n dars get deployment salom -o jsonpath='{.spec.template.spec.containers[0].image}{"\n"}'
busybox:1.38
```

`rollout undo` goes back one revision. Look at the history: revision 2 disappeared and came back as number 4 — a rollback counts as a new revision too. The `Warning` line appeared because the Deployment was created with `kubectl apply`: a rollback does not update the `last-applied-configuration` annotation, so the next `kubectl apply` may give an unexpected result.

To go back to a specific revision, use `--to-revision`:

```terminal
$ kubectl -n dars rollout undo deployment salom --to-revision=1
Warning: …
deployment.apps/salom rolled back
$ kubectl -n dars rollout status deployment salom --timeout=120s
deployment "salom" successfully rolled out
$ kubectl -n dars get replicaset
NAME               DESIRED   CURRENT   READY   AGE
salom-695949f788   0         0         0       110s
salom-797cb87959   0         0         0       73s
salom-96f8ff45d    3         3         3       2m26s
```

The very first ReplicaSet is in use again.

## Common mistakes {#mistakes}

- **Looking only at the requested number.** `spec.replicas` being 3 does not yet mean three Pods are ready. Check the `READY` column or `status.readyReplicas`.
- **"Fixing" a broken rollout by scaling to 0.** `--replicas=0` hides the error, but the application is gone too. The right way is to go back to the revision that worked.
- **Rolling back without knowing which revision worked.** Look inside the revision first: `rollout history --revision=N`.
- **Changing a ReplicaSet by hand.** ReplicaSets owned by a Deployment are managed by the Deployment; make the change there.

## Recap {#recap}

- Deployment → ReplicaSet → Pods; the wanted number is in `spec.replicas`, the ready ones in `status.readyReplicas`.
- `kubectl scale --replicas=N` changes the number and does not create a new revision.
- Every change to the Pod template is a new revision; the history is in `kubectl rollout history`.
- `kubectl rollout undo` goes back to the previous revision, `--to-revision=N` to a specific one.
- With the `Recreate` strategy a broken rollout stops the application completely.

::lab{id=k8s-deployment-scale}

::lab{id=k8s-rollout-undo}
