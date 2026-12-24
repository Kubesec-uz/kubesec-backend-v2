---
kind: lesson
course: K8S-101
module: 3
slug: cronjob-va-statefulset
locale: en
title: "CronJobs and StatefulSets: scheduled work and Pods with stable names"
summary: "A CronJob's schedule, suspend and Job history; a StatefulSet, a headless Service and each replica's own DNS name."
duration: 20m
level: 2
goals:
  - "Read and write the five fields of a CronJob schedule"
  - "Work out from the columns of kubectl get cronjob and from the Job's Pod why a CronJob does not run"
  - "Suspend and resume a CronJob and run it once by hand"
  - "Explain how a StatefulSet differs from a Deployment"
  - "Write a headless Service and reach a replica by its DNS name"
sources:
  - {title: "CronJob", url: "https://kubernetes.io/docs/concepts/workloads/controllers/cron-jobs/"}
  - {title: "StatefulSets", url: "https://kubernetes.io/docs/concepts/workloads/controllers/statefulset/"}
  - {title: "Service (Headless Services)", url: "https://kubernetes.io/docs/concepts/services-networking/service/"}
  - {title: "DNS for Services and Pods", url: "https://kubernetes.io/docs/concepts/services-networking/dns-pod-service/"}
relatedLabs: [k8s-cronjob-schedule, k8s-statefulset-headless]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## What you need to know first {#prerequisites}

Pod logs (lesson 1), Deployments (lesson 2), Services and DNS names (lesson 3), mounting a ConfigMap as a volume (lesson 4).

## CronJob: Jobs on a schedule {#cronjob}

A **Job** is one-time work: its Pod does the work and finishes. A **CronJob** creates such Jobs on a repeating schedule. The schedule is written in `spec.schedule` with five fields:

```text
┌───────────── minute (0 - 59)
│ ┌───────────── hour (0 - 23)
│ │ ┌───────────── day of the month (1 - 31)
│ │ │ ┌───────────── month (1 - 12)
│ │ │ │ ┌───────────── day of the week (0 - 6, Sunday to Saturday)
│ │ │ │ │
* * * * *
```

| Schedule | Meaning |
|---|---|
| `0 3 * * 1` | every Monday at 03:00 |
| `*/2 * * * *` | every two minutes |
| `@hourly` | at the beginning of every hour |
| `@daily` | every day at midnight |

`*` means "any value", `*/N` means "every Nth". If no time zone is given, the schedule is read in the local time of the kube-controller-manager.

```yaml title="eslatma.yaml"
apiVersion: batch/v1
kind: CronJob
metadata:
  name: eslatma
spec:
  schedule: "*/2 * * * *"
  jobTemplate:
    spec:
      template:
        spec:
          restartPolicy: Never
          containers:
            - name: eslatma
              image: busybox:1.38
              command: ["sh", "-c", "echo eslatma yuborildi"]
```

`jobTemplate` is the template of the Jobs to create, and the `template` inside it is the Pod template.

```terminal
$ kubectl -n dars apply -f eslatma.yaml
cronjob.batch/eslatma created
$ kubectl -n dars get cronjob eslatma
NAME      SCHEDULE      TIMEZONE   SUSPEND   ACTIVE   LAST SCHEDULE   AGE
eslatma   */2 * * * *   <none>     False     0        <none>          0s
```

`LAST SCHEDULE <none>` means it has not run even once yet. Wait for an even minute (78 seconds passed in this example):

```terminal
$ kubectl -n dars get cronjob eslatma
NAME      SCHEDULE      TIMEZONE   SUSPEND   ACTIVE   LAST SCHEDULE   AGE
eslatma   */2 * * * *   <none>     False     0        4s              78s
$ kubectl -n dars get jobs
NAME               STATUS     COMPLETIONS   DURATION   AGE
eslatma-29967418   Complete   1/1           3s         4s
$ kubectl -n dars logs job/eslatma-29967418
eslatma yuborildi
$ kubectl -n dars get cronjob eslatma -o jsonpath='{.status.lastScheduleTime} {.status.lastSuccessfulTime}{"\n"}'
2026-12-23T16:58:00Z 2026-12-23T16:58:03Z
```

`status.lastScheduleTime` is when the CronJob was last started; `status.lastSuccessfulTime` is when it last finished successfully. If the second is empty, no run has succeeded.

## Suspending and running by hand {#suspend}

`spec.suspend: true` suspends the following runs (it does not touch Jobs that have started). The default is `false`.

```terminal
$ kubectl -n dars patch cronjob eslatma -p '{"spec":{"suspend":true}}'
cronjob.batch/eslatma patched
$ kubectl -n dars get cronjob eslatma
NAME      SCHEDULE      TIMEZONE   SUSPEND   ACTIVE   LAST SCHEDULE   AGE
eslatma   */2 * * * *   <none>     True      0        5s              79s
```

To test the template without waiting for the schedule, you can create a Job from the CronJob by hand (this worked on a suspended CronJob too):

```terminal
$ kubectl -n dars create job eslatma-qolda --from=cronjob/eslatma
job.batch/eslatma-qolda created
$ kubectl -n dars wait job/eslatma-qolda --for=condition=Complete --timeout=90s
job.batch/eslatma-qolda condition met
```

Several fields can be changed with one patch. The API server checks the schedule's syntax:

```terminal
$ kubectl -n dars patch cronjob eslatma -p '{"spec":{"schedule":"*/5 * * * *","suspend":false}}'
cronjob.batch/eslatma patched
$ kubectl -n dars patch cronjob eslatma -p '{"spec":{"schedule":"61 * * * *"}}'
The CronJob "eslatma" is invalid: spec.schedule: Invalid value: "61 * * * *": end of range (61) above maximum (59): 61
```

A change to a CronJob applies only to Jobs created after it.

> [!WARNING] When a CronJob does not run, look in three places
> 1. Is the `SUSPEND` column `True`? 2. Does `SCHEDULE` really describe a time that will come? A syntactically correct schedule can name a date that is not in the calendar: compare every field with the diagram above. 3. Was a Job created but does not finish? Look at `kubectl get pods` and `kubectl describe pod`: for example, an image that does not exist gives the `ErrImagePull` from lesson 2. Replace the image with `kubectl set image cronjob/NAME CONTAINER=IMAGE` or with a patch. [TEKSHIRISH: `kubectl set image` on a CronJob was not tested in the lesson environment; changing fields with a patch was.]

## StatefulSet: every Pod has its own name {#statefulset}

A Deployment's Pods are interchangeable and their names are random. A **StatefulSet** gives every Pod a sticky identity: the Pods are created from the same template but are not interchangeable.

- Pod name: `<statefulset name>-<ordinal>`, ordinals start at 0 (`kv-0`, `kv-1`).
- By default Pods are created in order (0, then 1, …): the next one starts when the one before it is `Running` and `Ready`. Deletion goes in reverse order.
- The Pods' network names need a **headless Service**, and you create it yourself. The StatefulSet points to it through `spec.serviceName`.

A **headless Service** is a Service with `clusterIP: None`. No cluster IP is allocated for it and requests are not load-balanced; DNS returns the Pods' addresses directly for the Service name. Every Pod gets this name:

```text
<pod name>.<service name>.<namespace>.svc.cluster.local
```

```yaml title="kv.yaml"
apiVersion: v1
kind: Service
metadata:
  name: kv
spec:
  clusterIP: None
  selector:
    app: kv
  ports:
    - name: http
      port: 8080
---
apiVersion: apps/v1
kind: StatefulSet
metadata:
  name: kv
spec:
  serviceName: kv
  replicas: 2
  selector:
    matchLabels:
      app: kv
  template:
    metadata:
      labels:
        app: kv
    spec:
      containers:
        - name: kv
          image: busybox:1.38
          command: ["sh", "-c", "mkdir -p /tmp/www && echo \"men $(hostname)\" > /tmp/www/index.html && exec httpd -f -p 8080 -h /tmp/www"]
          ports:
            - name: http
              containerPort: 8080
```

Three things must agree with each other: the Service's `selector` and the label in the Pod template; `serviceName` and the Service's name; the Service's port and the container's port.

```terminal
$ kubectl -n dars apply -f kv.yaml
service/kv created
statefulset.apps/kv created
$ kubectl -n dars rollout status statefulset kv --timeout=150s
Waiting for 2 pods to be ready...
Waiting for 1 pods to be ready...
Waiting for 1 pods to be ready...
partitioned roll out complete: 2 new pods have been updated...
$ kubectl -n dars get statefulset kv
NAME   READY   AGE
kv     2/2     1s
$ kubectl -n dars get service kv
NAME   TYPE        CLUSTER-IP   EXTERNAL-IP   PORT(S)    AGE
kv     ClusterIP   None         <none>        8080/TCP   1s
```

Now check the names from the `mijoz` Pod (as in lesson 3). The Service name returns the addresses of both Pods, a Pod name returns one:

```terminal
$ kubectl -n dars exec mijoz -- nslookup kv.dars.svc.cluster.local
Server:		10.96.0.10
Address:	10.96.0.10:53


Name:	kv.dars.svc.cluster.local
Address: 10.244.0.106
Name:	kv.dars.svc.cluster.local
Address: 10.244.0.105

$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://kv-0.kv:8080/
men kv-0
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://kv-1.kv.dars.svc.cluster.local:8080/
men kv-1
```

If you delete a Pod, it comes back with the same name; its IP address changes (it was 10.244.0.105), and the name keeps working:

```terminal
$ kubectl -n dars delete pod kv-0
pod "kv-0" deleted from dars namespace
$ kubectl -n dars get pods -l app=kv -o wide
NAME   READY   STATUS    RESTARTS   AGE   IP             …
kv-0   1/1     Running   0          0s    10.244.0.107   …
kv-1   1/1     Running   0          37s   10.244.0.106   …
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://kv-0.kv:8080/
men kv-0
```

> [!NOTE] A name may not resolve at once
> According to the documentation, a new Pod's DNS name may not resolve immediately: the result of a failed lookup sent before the Pod was created stays cached for a few seconds. Wait a little and try again.

## Common mistakes {#mistakes}

- **Deleting the CronJob and creating it again.** Usually not needed: `suspend`, `schedule` and the image are all changed in the existing object.
- **Fixing only the schedule.** If the Job's Pod cannot start, `lastSuccessfulTime` still stays empty.
- **`clusterIP: None` is missing in the Service.** Then the Service is an ordinary `ClusterIP` one, not headless. The `CLUSTER-IP` column of `kubectl get service` must show `None`. `clusterIP` cannot be changed on an existing Service: delete the Service and create it again.
- **`serviceName` is not the Service's name**, or the selector does not match the Pod's label. A Pod's DNS name is given through the Service named in `serviceName`, so check both. [TEKSHIRISH: the exact DNS answer in these two error cases was not tested in the lesson environment.]

## Recap {#recap}

- CronJob = a schedule (`schedule`) + a Job template (`jobTemplate`); `suspend: true` pauses it.
- `SUSPEND` and `LAST SCHEDULE` in `kubectl get cronjob`, `status.lastSuccessfulTime`, and the state of the Job's Pod are the three supports of a diagnosis.
- A StatefulSet's Pods are named `name-0`, `name-1`, … and are created in order.
- A headless Service (`clusterIP: None`) + `serviceName` give every Pod the name `pod.service.namespace.svc.cluster.local`.

::lab{id=k8s-cronjob-schedule}

::lab{id=k8s-statefulset-headless}
