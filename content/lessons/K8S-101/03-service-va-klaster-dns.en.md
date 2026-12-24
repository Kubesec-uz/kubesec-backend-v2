---
kind: lesson
course: K8S-101
module: 2
slug: service-va-klaster-dns
locale: en
title: "Services and cluster DNS: a stable address for Pods"
summary: "How a Service finds Pods by label, the difference between port and targetPort, EndpointSlices, DNS names inside the cluster, and creating a Service with a manifest or kubectl expose."
duration: 15m
level: 1
goals:
  - "Explain why you address a Service and not a Pod's IP address"
  - "Write a Service manifest: selector, port and targetPort"
  - "Check through EndpointSlices which Pods a Service sends requests to"
  - "Reach a Service from inside the cluster by its DNS name"
  - "Recognize the sign of a wrong targetPort"
sources:
  - {title: "Service", url: "https://kubernetes.io/docs/concepts/services-networking/service/"}
  - {title: "DNS for Services and Pods", url: "https://kubernetes.io/docs/concepts/services-networking/dns-pod-service/"}
  - {title: "EndpointSlices", url: "https://kubernetes.io/docs/concepts/services-networking/endpoint-slices/"}
  - {title: "kubectl expose", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_expose/"}
  - {title: "Debug Services", url: "https://kubernetes.io/docs/tasks/debug/debug-application/debug-service/"}
relatedLabs: [k8s-service-expose]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## What you need to know first {#prerequisites}

A Deployment and its Pods (lesson 2), labels and selecting with `-l` (lesson 1). You also need to know what a port is and how an HTTP request is sent.

## Why a Service is needed {#why}

Every Pod has its own IP address, but Pods are temporary: when a Deployment replaces a Pod, the new Pod has a different address. A **Service** is a method for exposing a network application that runs in one or more Pods: it gives a set of Pods one stable name and address.

Which Pods a Service serves is usually determined by a **selector**: Pods with a matching label are chosen. The Service's controller keeps scanning for matching Pods and updates the list in **EndpointSlice** objects.

## port and targetPort {#ports}

| Field | Meaning |
|---|---|
| `port` | the Service's own port: the client connects to it |
| `targetPort` | the port the container listens on inside the Pod: the Service sends the request there |

If `targetPort` is omitted, it is taken to be the same as `port`. In `targetPort` you can write the name of the container port instead of a number (if the port has a `name` in the Pod template).

The default Service type is `ClusterIP`: it gets a cluster-internal IP address and is reachable only from inside the cluster.

## Worked example {#example}

In the `dars` namespace the `salom` Deployment from lesson 2 runs with two replicas; the container listens on port 8080 and returns its Pod's name. There is also a Pod `mijoz` to test from (`busybox:1.38`, `sleep 86400`).

```terminal
$ kubectl -n dars get pods -o wide --show-labels
NAME                    READY   STATUS    RESTARTS   AGE   IP            NODE   …   LABELS
mijoz                   1/1     Running   0          2s    10.244.0.86   …          app=mijoz
salom-96f8ff45d-964bc   1/1     Running   0          2s    10.244.0.88   …          app=salom,pod-template-hash=96f8ff45d
salom-96f8ff45d-pv7ld   1/1     Running   0          2s    10.244.0.87   …          app=salom,pod-template-hash=96f8ff45d
```

There is no Service yet, so the name `salom` means nothing:

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom/
wget: bad address 'salom'
command terminated with exit code 1
```

Write a Service: a request to port 80 should go to port 8080 of the `app=salom` Pods.

```yaml title="salom-svc.yaml"
apiVersion: v1
kind: Service
metadata:
  name: salom
spec:
  selector:
    app: salom
  ports:
    - port: 80
      targetPort: 8080
```

```terminal
$ kubectl -n dars apply -f salom-svc.yaml
service/salom created
$ kubectl -n dars get service salom -o wide
NAME    TYPE        CLUSTER-IP      EXTERNAL-IP   PORT(S)   AGE   SELECTOR
salom   ClusterIP   10.96.162.212   <none>        80/TCP    0s    app=salom
$ kubectl -n dars get endpointslices -l kubernetes.io/service-name=salom
NAME          ADDRESSTYPE   PORTS   ENDPOINTS                 AGE
salom-p8st6   IPv4          8080    10.244.0.87,10.244.0.88   1s
```

The addresses in the `ENDPOINTS` column are the IPs of the two `salom` Pods above, and `PORTS` is the `targetPort`. So the Service found the Pods. Now send a request from `mijoz`:

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom/
salom, men salom-96f8ff45d-964bc
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom/
salom, men salom-96f8ff45d-pv7ld
```

Requests are spread across the Pods, but not strictly in turn: in the lesson environment, of four requests in a row the first Pod answered three and the second answered one.

> [!NOTE] Where to test from
> In this lesson the requests were sent from the `mijoz` Pod inside the cluster through `kubectl exec`. From a lab's terminal you can also address the Service name directly. [TEKSHIRISH: that the lab terminal is a Pod inside the cluster is stated in the platform's documentation; in the lesson environment the terminal is outside the cluster, so this could not be tested.]

## DNS names {#dns}

The cluster DNS creates a record for every Service. The full name has the form `<service>.<namespace>.svc.<cluster-domain>`; the cluster domain is usually `cluster.local`.

| From where | Which name is enough |
|---|---|
| A Pod in the same namespace | `salom` |
| A Pod in another namespace | `salom.dars` |
| Anywhere | `salom.dars.svc.cluster.local` |

A name without a namespace is looked up only in the Pod's own namespace.

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom.dars.svc.cluster.local/
salom, men salom-96f8ff45d-pv7ld
$ kubectl -n dars exec mijoz -- nslookup salom.dars.svc.cluster.local
Server:		10.96.0.10
Address:	10.96.0.10:53


Name:	salom.dars.svc.cluster.local
Address: 10.96.162.212

```

The name resolves to the Service's `CLUSTER-IP` address, not to a Pod's address.

## kubectl expose {#expose}

You can also create a Service without a manifest. `kubectl expose` takes the selector from the resource you name (here, the Deployment):

```terminal
$ kubectl -n dars expose deployment salom --name=salom2 --port=80 --target-port=8080
service/salom2 exposed
$ kubectl -n dars get service salom2 -o jsonpath='{.spec.selector}{"\n"}'
{"app":"salom"}
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom2/
salom, men salom-96f8ff45d-pv7ld
```

Without `--name`, the Service gets the same name as the resource.

## Common mistakes {#mistakes}

**`targetPort` is not the container's port.** Change `targetPort` to 80 (the container listens on 8080):

```terminal
$ kubectl -n dars patch service salom --type merge -p '{"spec":{"ports":[{"port":80,"targetPort":80}]}}'
service/salom patched
$ kubectl -n dars get endpointslices -l kubernetes.io/service-name=salom
NAME          ADDRESSTYPE   PORTS   ENDPOINTS                 AGE
salom-p8st6   IPv4          80      10.244.0.87,10.244.0.88   11s
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom/
wget: can't connect to remote host (10.96.162.212): Connection refused
command terminated with exit code 1
```

The Pods are found, but the `PORTS` column shows 80, and nothing listens there. A Service object existing does not mean the application answers: always test with a request.

**Addressing the container's port instead of the Service's port.** A Service listens only on `port`:

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom:8080/
wget: download timed out
command terminated with exit code 1
```

**The selector matches no Pod.** Then `ENDPOINTS` is empty; lesson 5 covers this case in detail.

> [!NOTE] A change may not take effect at once
> After a Service is created or changed, the network rules can take a second or two to update. In the lesson environment a request sent right after a change sometimes returned the old result.

## Recap {#recap}

- A Service gives a set of Pods a stable name and address; it finds the Pods through its selector (labels).
- `port` is for the client; `targetPort` is the port the container listens on.
- `kubectl get endpointslices -l kubernetes.io/service-name=NAME` shows where the Service really sends requests.
- Inside the cluster a Service name works through DNS: `name`, `name.namespace` or the full `name.namespace.svc.cluster.local`.
- After creating it, test with a request from a Pod inside the cluster.

::lab{id=k8s-service-expose}
