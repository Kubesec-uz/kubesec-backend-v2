---
kind: lesson
course: K8S-101
module: 2
slug: readiness-probe-va-zanjirni-tekshirish
locale: en
title: "Readiness probes and checking a Service that does not answer"
summary: "What a readiness probe does and how a wrong probe stops a Service; how to check the chain from the client to the application link by link."
duration: 18m
level: 2
goals:
  - "Explain what a readiness probe is for and its three kinds"
  - "Find out from the events in kubectl describe why a Pod is not Ready"
  - "Fix a probe without removing it"
  - "When a Service does not answer, check DNS, the selector, the port and the application in turn"
  - "Guess from a wget error message which link is broken"
sources:
  - {title: "Liveness, Readiness, and Startup Probes", url: "https://kubernetes.io/docs/concepts/configuration/liveness-readiness-startup-probes/"}
  - {title: "Configure Liveness, Readiness and Startup Probes", url: "https://kubernetes.io/docs/tasks/configure-pod-container/configure-liveness-readiness-startup-probes/"}
  - {title: "Pod Lifecycle", url: "https://kubernetes.io/docs/concepts/workloads/pods/pod-lifecycle/"}
  - {title: "Debug Services", url: "https://kubernetes.io/docs/tasks/debug/debug-application/debug-service/"}
  - {title: "EndpointSlices", url: "https://kubernetes.io/docs/concepts/services-networking/endpoint-slices/"}
  - {title: "Service", url: "https://kubernetes.io/docs/concepts/services-networking/service/"}
relatedLabs: [k8s-readiness-probe, k8s-broken-chain]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## What you need to know first {#prerequisites}

Services, selectors, `port` and `targetPort`, EndpointSlices (lesson 3), mounting a ConfigMap as a volume (lesson 4), and reading the output of `kubectl describe`.

## What a readiness probe is {#probe}

A started container does not mean the application is ready to take requests. A **readiness probe** determines when a container can accept traffic. The kubelet repeats the check during the container's whole life. If the check fails, the Pod is not `Ready` and Services do not send it requests. The container is not restarted (that is the job of a liveness probe).

| Kind | Succeeds when |
|---|---|
| `httpGet` | the HTTP response code is from 200 to 399 |
| `tcpSocket` | a connection to the given port can be opened |
| `exec` | the command inside the container exits with code 0 |

| Field | Meaning | Default |
|---|---|---|
| `periodSeconds` | time between checks | 10 |
| `timeoutSeconds` | how long one check waits | 1 |
| `failureThreshold` | how many failures in a row make the probe failed | 3 |
| `successThreshold` | how many successes in a row make the container ready | 1 |

## Worked example: a wrong probe {#example}

The `katalog` application listens on port 8080 (port name `http`), but the probe asks port 8081:

```yaml title="katalog.yaml (part of the Pod template)"
      containers:
        - name: web
          image: busybox:1.38
          command: ["sh", "-c", "mkdir -p /tmp/www && echo katalog > /tmp/www/index.html && exec httpd -f -p 8080 -h /tmp/www"]
          ports:
            - name: http
              containerPort: 8080
          readinessProbe:
            httpGet:
              path: /
              port: 8081
            periodSeconds: 5
            failureThreshold: 2
```

In front of it is the `katalog` Service (`port: 80`, `targetPort: http`). After twenty seconds:

```terminal
$ kubectl -n dars get pods
NAME                      READY   STATUS    RESTARTS   AGE
katalog-6949649f4-p7872   0/1     Running   0          21s
katalog-6949649f4-pkcdk   0/1     Running   0          21s
mijoz                     1/1     Running   0          21s
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://katalog/
wget: can't connect to remote host (10.96.103.102): Connection refused
command terminated with exit code 1
```

`STATUS Running`, but `READY 0/1` and `RESTARTS 0`: the container is running, it is just not considered ready. The reason is in the Pod's events:

```terminal
$ kubectl -n dars describe pod katalog-6949649f4-p7872 | grep -E 'Readiness|Ready '
    Readiness:      http-get http://:8081/ delay=0s timeout=1s period=5s #success=1 #failure=2
  Ready                       False 
  ContainersReady             False 
  Warning  Unhealthy  0s (x6 over 21s)  kubelet            spec.containers{web}: Readiness probe failed: Get "http://10.244.0.93:8081/": dial tcp 10.244.0.93:8081: connect: connection refused
```

It says exactly what the probe asked for (`http://…:8081/`) and what answer it got (`connection refused`). Now check from inside the container what the application really answers:

```terminal
$ kubectl -n dars exec katalog-6949649f4-p7872 -- wget -qO- -T 3 http://localhost:8080/
katalog
$ kubectl -n dars exec katalog-6949649f4-p7872 -- wget -qO- -T 3 http://localhost:8081/
wget: can't connect to remote host (127.0.0.1): Connection refused
command terminated with exit code 1
```

The application is healthy; the probe looks in the wrong place. The EndpointSlice has the Pods' addresses, but they are marked not ready; and in `kubectl describe service`, `Endpoints` is empty:

```terminal
$ kubectl -n dars get endpointslices -l kubernetes.io/service-name=katalog -o jsonpath='{range .items[*].endpoints[*]}{.addresses[0]} ready={.conditions.ready}{"\n"}{end}'
10.244.0.92 ready=false
10.244.0.93 ready=false
```

> [!WARNING] Do not rely on the ENDPOINTS column
> The `ENDPOINTS` column of `kubectl get endpointslices` also showed the addresses of Pods that were not ready. Read readiness from the `READY` column of `kubectl get pods` or from `conditions.ready` as above.

Fix the probe: write the container port's name instead of the port number. A JSON patch is used here; editing the manifest and running `kubectl apply` gives the same result:

```terminal
$ kubectl -n dars patch deployment katalog --type json -p '[{"op":"replace","path":"/spec/template/spec/containers/0/readinessProbe/httpGet/port","value":"http"}]'
deployment.apps/katalog patched
$ kubectl -n dars rollout status deployment katalog --timeout=150s
…
deployment "katalog" successfully rolled out
$ kubectl -n dars get pods -l app=katalog
NAME                       READY   STATUS    RESTARTS   AGE
katalog-7bcdcd8f4d-w5ztp   1/1     Running   0          36s
katalog-7bcdcd8f4d-xscdw   1/1     Running   0          36s
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://katalog/
katalog
```

> [!WARNING] Removing the probe is not a fix
> If the probe is removed, the Pods become `Ready`, but the cluster no longer checks that the application really answers. Point the probe at a check the application does answer.

## Checking the chain link by link {#chain}

The path of a request: client → DNS name → Service → EndpointSlice → Pod port → application. When no answer comes, check in this order:

| Question | Command |
|---|---|
| Does the Service exist, does its name resolve? | `kubectl get service`, and inside the client `nslookup NAME.NAMESPACE.svc.cluster.local` |
| Does the selector match the Pods? | `kubectl get service NAME -o wide`, `kubectl get pods --show-labels` |
| Are the Pods ready? | `kubectl get pods` |
| Is `targetPort` the container's port? | `kubectl describe service NAME`, `ports` in the Pod template |
| Does the Pod itself answer? | from the client `wget http://POD_IP:PORT/`, or inside the Pod `wget http://localhost:PORT/` |

Example: suppose the selector of the `katalog` Service has a mistake (`app=catalog`).

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://katalog/
wget: can't connect to remote host (10.96.103.102): Connection refused
command terminated with exit code 1
$ kubectl -n dars get endpointslices -l kubernetes.io/service-name=katalog
NAME            ADDRESSTYPE   PORTS     ENDPOINTS   AGE
katalog-74djj   IPv4          <unset>   <unset>     66s
$ kubectl -n dars get service katalog -o wide
NAME      TYPE        CLUSTER-IP      EXTERNAL-IP   PORT(S)   AGE   SELECTOR
katalog   ClusterIP   10.96.103.102   <none>        80/TCP    66s   app=catalog
$ kubectl -n dars get pods --show-labels
NAME                       READY   STATUS    RESTARTS   AGE   LABELS
katalog-7bcdcd8f4d-w5ztp   1/1     Running   0          43s   app=katalog,pod-template-hash=7bcdcd8f4d
katalog-7bcdcd8f4d-xscdw   1/1     Running   0          43s   app=katalog,pod-template-hash=7bcdcd8f4d
mijoz                      1/1     Running   0          66s   app=mijoz
```

The name resolves (wget found the IP address), but `ENDPOINTS` is empty: the selector is `app=catalog`, and the Pods have `app=katalog`. Addressed directly, a Pod answers — so the fault is in the Service:

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://10.244.0.96:8080/
katalog
$ kubectl -n dars patch service katalog --type merge -p '{"spec":{"selector":{"app":"katalog"}}}'
service/katalog patched
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://katalog/
katalog
```

After fixing one fault, repeat the check from the start: there may be more than one.

## What the error message tells you {#symptoms}

The messages in this table were obtained in the examples of this lesson and lesson 3:

| `wget` answer | Where to look |
|---|---|
| `bad address 'NAME'` | there is no such Service, or the name/namespace is wrong |
| `Connection refused` (with the Service's IP) | no ready endpoint (selector, readiness) or a wrong `targetPort` |
| `download timed out` | the Service has no such `port` |
| `server returned error: HTTP/1.1 404 Not Found` | the request reached the application, but it has no such page (file) |

In the last case the network is fine: look inside the Pod at what the application serves (for example, `kubectl exec POD -- ls DIR`) and check that the files have the name the application expects.

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://katalog/yoq.html
wget: server returned error: HTTP/1.1 404 Not Found
command terminated with exit code 1
```

## Common mistakes {#mistakes}

- **Stopping after the first fault.** After every fix, send the request from the client again.
- **Looking only at the Service.** Even with a correct Service there is no answer if the Pods are not ready or the application cannot find the page.
- **Turning the probe off**, or pointing it at a path/port the application does not answer on.
- **Changing the Pod template and not waiting.** The change takes effect with new Pods: wait for `kubectl rollout status`.

## Recap {#recap}

- A readiness probe decides whether a Pod is ready for traffic; if it fails, the Pod runs but the Service does not use it.
- The reason is in the events of `kubectl describe pod`: what the probe asked for and what it got.
- The chain: DNS → Service → selector/EndpointSlice → `targetPort` → application. Check every link separately.
- The `wget` message points to the link: `bad address`, `Connection refused`, `timed out`, `404`.

::lab{id=k8s-readiness-probe}

::lab{id=k8s-broken-chain}
