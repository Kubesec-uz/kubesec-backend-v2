---
kind: lesson
course: K8S-101
module: 2
slug: configmap
locale: en
title: "ConfigMaps: keeping configuration out of the image"
summary: "Creating a ConfigMap from a literal value and from a file, giving it to a Pod as an environment variable or as a file, and diagnosing a Pod that does not start because its ConfigMap is missing."
duration: 15m
level: 1
goals:
  - "Explain what a ConfigMap is for and what must not be stored in it"
  - "Create a ConfigMap from a literal and from a file with kubectl create configmap, and control the key name"
  - "Give a ConfigMap key to a container as an environment variable"
  - "Mount a ConfigMap as a volume and get its keys as files"
  - "Find the cause of a Pod in CreateContainerConfigError"
sources:
  - {title: "ConfigMaps", url: "https://kubernetes.io/docs/concepts/configuration/configmap/"}
  - {title: "Configure a Pod to Use a ConfigMap", url: "https://kubernetes.io/docs/tasks/configure-pod-container/configure-pod-configmap/"}
relatedLabs: [k8s-configmap-env]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## What you need to know first {#prerequisites}

You should be able to look at a Deployment and a Pod with `kubectl get` and `kubectl describe`, and know `kubectl rollout status` (lesson 2). Also recall what an environment variable is.

## What a ConfigMap is {#what}

To use one image in different environments with different settings, you do not write the settings into the image. A **ConfigMap** is an API object that stores non-confidential data as `key: value` pairs. A Pod can consume it in three ways: as an environment variable, as a command-line argument, or as a file in a volume.

Keep in mind:

- A ConfigMap and the Pod that uses it must be in the **same namespace**.
- The data in a ConfigMap cannot exceed 1 MiB.
- A key name may contain only letters, numbers, `-`, `_` and `.`.

> [!SECURITY] Not for secrets
> A ConfigMap provides neither secrecy nor encryption. Use a Secret for passwords, tokens and keys.

## Creating a ConfigMap {#create}

| Way | Command | Key name |
|---|---|---|
| Literal value | `--from-literal=key=value` | you choose it |
| File | `--from-file=file.txt` | the file name (`file.txt`) |
| File, with your own key | `--from-file=key=file.txt` | you choose it |

The difference between the second and third rows matters. When you create from a file, the key defaults to the file's name and the value is the file's content:

```terminal
$ echo 'Xush kelibsiz!' > tabrik.txt
$ kubectl -n dars create configmap sinov --from-file=tabrik.txt
configmap/sinov created
$ kubectl -n dars get configmap sinov -o jsonpath='{.data}{"\n"}'
{"tabrik.txt":"Xush kelibsiz!\n"}
$ kubectl -n dars create configmap sinov2 --from-file=matn=tabrik.txt
configmap/sinov2 created
$ kubectl -n dars get configmap sinov2 -o jsonpath='{.data}{"\n"}'
{"matn":"Xush kelibsiz!\n"}
```

The newline at the end of the file (`\n`) is part of the value too.

## As an environment variable {#env}

The `xabar` Deployment takes the variable `XABAR` from the key `matn` of the ConfigMap `xabar-sozlama` and writes it to its log:

```yaml title="xabar.yaml"
apiVersion: apps/v1
kind: Deployment
metadata:
  name: xabar
spec:
  replicas: 1
  selector:
    matchLabels:
      app: xabar
  template:
    metadata:
      labels:
        app: xabar
    spec:
      containers:
        - name: xabar
          image: busybox:1.38
          command: ["sh", "-c", "echo \"xabar: $XABAR\"; exec sleep 86400"]
          env:
            - name: XABAR
              valueFrom:
                configMapKeyRef:
                  name: xabar-sozlama
                  key: matn
```

The ConfigMap does not exist yet. Apply the Deployment anyway and see what happens:

```terminal
$ kubectl -n dars apply -f xabar.yaml
deployment.apps/xabar created
$ kubectl -n dars get pods
NAME                     READY   STATUS                       RESTARTS   AGE
xabar-7cf9858c94-lk29w   0/1     CreateContainerConfigError   0          6s
```

`CreateContainerConfigError` means the kubelet could not put the container's configuration together. The reason is at the end of the Pod's events:

```terminal
$ kubectl -n dars describe pod xabar-7cf9858c94-lk29w | tail -n 1
  Warning  Failed     6s (x2 over 6s)  kubelet            spec.containers{xabar}: Error: configmap "xabar-sozlama" not found
```

The documentation says the same: a Pod that references a ConfigMap that does not exist (or a key that is not in it) will not start, unless the reference is marked `optional`. Create the ConfigMap:

```terminal
$ kubectl -n dars create configmap xabar-sozlama --from-literal=matn='Assalomu alaykum'
configmap/xabar-sozlama created
$ kubectl -n dars rollout status deployment xabar --timeout=150s
Waiting for deployment "xabar" rollout to finish: 0 of 1 updated replicas are available...
deployment "xabar" successfully rolled out
$ kubectl -n dars get pods
NAME                     READY   STATUS    RESTARTS   AGE
xabar-7cf9858c94-lk29w   1/1     Running   0          14s
$ kubectl -n dars logs deployment/xabar
xabar: Assalomu alaykum
```

The Pod's name did not change: the kubelet kept retrying the same Pod and succeeded once the ConfigMap appeared. There is a pause between attempts, so you may have to wait a few seconds.

## When the value changes {#update}

Replace the value in the ConfigMap and look at the running container:

```terminal
$ kubectl -n dars create configmap xabar-sozlama --from-literal=matn='Xayrli kun' --dry-run=client -o yaml | kubectl -n dars apply -f -
…
configmap/xabar-sozlama configured
$ kubectl -n dars exec deployment/xabar -- sh -c 'echo $XABAR'
Assalomu alaykum
$ kubectl -n dars rollout restart deployment xabar
deployment.apps/xabar restarted
$ kubectl -n dars rollout status deployment xabar --timeout=150s
…
deployment "xabar" successfully rolled out
$ kubectl -n dars exec deployment/xabar -- sh -c 'echo $XABAR'
Xayrli kun
```

> [!WARNING] An environment variable does not update itself
> A ConfigMap value consumed as an environment variable is not updated automatically: the Pod has to be restarted. A convenient way is `kubectl rollout restart`.

The `--dry-run=client -o yaml | kubectl apply -f -` idiom in the first command is used to overwrite an existing ConfigMap: `kubectl create` on its own does not change an existing object. In place of `…` there is a warning from `kubectl apply`, because the ConfigMap was not created with `apply` in the first place.

## As a file (volume) {#volume}

When a ConfigMap is mounted as a volume, every key becomes a file in that directory: the file name is the key, the content is the value.

```yaml title="sahifa.yaml"
apiVersion: v1
kind: Pod
metadata:
  name: sahifa
spec:
  containers:
    - name: web
      image: busybox:1.38
      command: ["httpd", "-f", "-p", "8080", "-h", "/www"]
      volumeMounts:
        - name: sayt
          mountPath: /www
  volumes:
    - name: sayt
      configMap:
        name: sayt-fayllari
```

```terminal
$ kubectl -n dars create configmap sayt-fayllari --from-literal=index.html='<h1>Bosh sahifa</h1>' --from-literal=aloqa.txt='tel: 000'
configmap/sayt-fayllari created
$ kubectl -n dars apply -f sahifa.yaml
pod/sahifa created
$ kubectl -n dars wait pod/sahifa --for=condition=Ready --timeout=120s
pod/sahifa condition met
$ kubectl -n dars exec sahifa -- ls /www
aloqa.txt
index.html
$ kubectl -n dars exec sahifa -- wget -qO- http://localhost:8080/
<h1>Bosh sahifa</h1>
```

If the file needs a different name, list the key and a `path` under `items`. Then only the listed keys appear in the directory:

```yaml
  volumes:
    - name: sayt
      configMap:
        name: sayt-fayllari
        items:
          - key: aloqa.txt
            path: kontakt.txt
```

```terminal
$ kubectl -n dars exec sahifa2 -- ls /www
kontakt.txt
```

## Common mistakes {#mistakes}

**The key name is wrong.** If the ConfigMap exists but does not have the key the Pod asks for, the state is the same `CreateContainerConfigError`, but the message differs:

```terminal
$ kubectl -n dars describe pod kalit-xato | tail -n 1
  Warning  Failed     5s (x2 over 5s)  kubelet            spec.containers{c}: Error: couldn't find key xabar in ConfigMap dars/xabar-sozlama
```

This error often follows `--from-file=file.txt`: the key became the file's name, not the name you expected. After creating, check the keys with `kubectl get configmap NAME -o jsonpath='{.data}'`.

**The ConfigMap was created in another namespace.** If you forget `-n`, the ConfigMap lands in `default` and the Pod cannot find it.

**The value was changed but the Pod was not restarted.** The environment variable keeps the old value.

## Recap {#recap}

- A ConfigMap stores non-confidential settings as `key: value` and lives in the same namespace as the Pod.
- `--from-literal=key=value` and `--from-file=key=file` let you choose the key name; with `--from-file=file` the key is the file's name.
- A missing ConfigMap or a missing key gives `CreateContainerConfigError`; the events in `kubectl describe pod` give the exact reason.
- A Pod is restarted for an environment variable to update; in a volume every key is a separate file.

::lab{id=k8s-configmap-env}
