---
kind: lesson
course: K8S-SEC-201
module: 2
slug: networkpolicy-default-deny
locale: en
title: "NetworkPolicy: default-deny and DNS"
summary: "How a NetworkPolicy isolates pods, a default-deny policy for a namespace, why DNS stops when outgoing traffic is closed, and how to allow it."
duration: 20m
level: 2
goals:
  - "Explain when a pod becomes isolated for ingress or for egress"
  - "Write a default-deny policy for all pods in a namespace"
  - "Check from inside a pod, with wget and nslookup, that a policy works"
  - "Allow DNS separately when egress is closed"
sources:
  - {title: "Network Policies", url: "https://kubernetes.io/docs/concepts/services-networking/network-policies/"}
  - {title: "Debugging DNS Resolution", url: "https://kubernetes.io/docs/tasks/administer-cluster/dns-debugging-resolution/"}
relatedLabs: [netpol-default-deny]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## What you need to know first {#prerequisites}

You should know what a pod, a Service and a label are, that a Service name turns into an IP address through the cluster's DNS, and how to run a command inside a pod with `kubectl exec`.

## Everything is open by default {#default-open}

When a namespace has no NetworkPolicy at all, all incoming (ingress) and outgoing (egress) traffic is allowed for its pods. If one pod is broken into, it can connect to any other pod in the cluster. A NetworkPolicy closes that path.

> [!WARNING] A network plugin is needed
> NetworkPolicy is carried out by the network plugin. If the plugin does not support NetworkPolicy, the object is created but has no effect.

## How isolation works {#isolation}

Two directions are considered separately for every pod: ingress and egress.

- A pod is **isolated** in a direction when at least one NetworkPolicy selects it with `podSelector` and has that direction in its `policyTypes` list.
- For an isolated pod, the only connections that pass in that direction are those allowed by the `ingress` (or `egress`) lists of the policies that apply to it.
- Policies do not conflict; they **add up**: the result is the union of what all the applicable policies allow. There are no “deny” rules.
- Reply traffic for an allowed connection passes automatically.
- For a connection to pass, **both sides** must allow it: the egress policy of the source pod and the ingress policy of the destination pod.

The main fields of a policy:

| Field | Purpose |
|---|---|
| `spec.podSelector` | which pods the policy applies to; an empty `{}` means every pod in the namespace |
| `spec.policyTypes` | which direction: `Ingress`, `Egress` or both |
| `spec.ingress`, `spec.egress` | the allow rules; with no list, nothing is allowed |

## Worked example {#example}

_Pod names, IP addresses, times and `AGE` values in the output come from the lesson environment; yours will differ. [TEKSHIRISH: the exact values in a lab environment were not seen.]_

The `s21-sec-np` namespace has two pods: `kesh`, which serves a web page on port 8080 (label `app=kesh`, with a Service `kesh` on port 80 in front of it), and `mijoz` for testing. There is no policy yet, and everything works:

```terminal
$ kubectl -n s21-sec-np get networkpolicy
No resources found in s21-sec-np namespace.
$ kubectl -n s21-sec-np exec mijoz -- wget -qO- -T 3 http://kesh
kesh-ok
```

### Closing incoming traffic {#deny-ingress}

```yaml title="deny-ingress.yaml"
apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: default-deny-ingress
  namespace: s21-sec-np
spec:
  podSelector: {}
  policyTypes:
    - Ingress
```

`podSelector: {}` selects every pod, and there is no `ingress` list. So every pod is isolated for ingress and nobody is allowed in.

```terminal
$ kubectl apply -f deny-ingress.yaml
networkpolicy.networking.k8s.io/default-deny-ingress created
$ kubectl -n s21-sec-np exec mijoz -- wget -qO- -T 3 http://kesh
wget: download timed out
command terminated with exit code 1
$ kubectl -n s21-sec-np exec mijoz -- nslookup kubernetes.default.svc.cluster.local
Server:		10.96.0.10
Address:	10.96.0.10:53

Name:	kubernetes.default.svc.cluster.local
Address: 10.96.0.1
```

The connection ends not with a refusal but with a **timeout**: the packets are simply dropped. So always give a short time limit such as `-T 3` when you test. DNS still works, because outgoing traffic was not touched.

### Closing both directions {#deny-all}

Now replace the previous policy with one that closes both directions:

```yaml title="deny-all.yaml"
apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: default-deny-all
  namespace: s21-sec-np
spec:
  podSelector: {}
  policyTypes:
    - Ingress
    - Egress
```

```terminal
$ kubectl delete -f deny-ingress.yaml
networkpolicy.networking.k8s.io "default-deny-ingress" deleted from s21-sec-np namespace
$ kubectl apply -f deny-all.yaml
networkpolicy.networking.k8s.io/default-deny-all created
$ kubectl -n s21-sec-np exec mijoz -- nslookup kesh.s21-sec-np.svc.cluster.local
;; connection timed out; no servers could be reached

command terminated with exit code 1
$ kubectl -n s21-sec-np exec mijoz -- wget -qO- -T 3 http://kesh
wget: bad address 'kesh'
command terminated with exit code 1
```

The error has changed: it is now `bad address`. The pod cannot turn the name into an IP address, because a DNS query is outgoing traffic too. The documentation warns about exactly this: a policy that closes all egress also blocks DNS.

### Allowing DNS {#allow-dns}

The cluster's DNS is the pods labeled `k8s-app=kube-dns` in the `kube-system` namespace (CoreDNS uses the same label). Its Service opens port 53 on UDP and TCP:

```terminal
$ kubectl -n kube-system get service kube-dns -o jsonpath="{.spec.selector} {.spec.ports[*].protocol} {.spec.ports[*].port}"
{"k8s-app":"kube-dns"} UDP TCP TCP 53 53 9153
$ kubectl get namespace kube-system --show-labels
NAME          STATUS   AGE   LABELS
kube-system   Active   22m   kubernetes.io/metadata.name=kube-system
```

A NetworkPolicy cannot select a namespace by its name, only by a label. For that, every namespace has the `kubernetes.io/metadata.name` label, whose value is the namespace's name. Add a second policy (the first one stays):

```yaml title="allow-dns.yaml"
apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: allow-dns
  namespace: s21-sec-np
spec:
  podSelector: {}
  policyTypes:
    - Egress
  egress:
    - to:
        - namespaceSelector:
            matchLabels:
              kubernetes.io/metadata.name: kube-system
          podSelector:
            matchLabels:
              k8s-app: kube-dns
      ports:
        - protocol: UDP
          port: 53
        - protocol: TCP
          port: 53
```

```terminal
$ kubectl apply -f allow-dns.yaml
networkpolicy.networking.k8s.io/allow-dns created
$ kubectl -n s21-sec-np exec mijoz -- nslookup kesh.s21-sec-np.svc.cluster.local
Server:		10.96.0.10
Address:	10.96.0.10:53

Name:	kesh.s21-sec-np.svc.cluster.local
Address: 10.96.231.71

$ kubectl -n s21-sec-np exec mijoz -- wget -qO- -T 3 http://kesh
wget: download timed out
command terminated with exit code 1
$ kubectl -n s21-sec-np get networkpolicy
NAME               POD-SELECTOR   AGE
allow-dns          <none>         6s
default-deny-all   <none>         36s
```

This is exactly the state we want: names resolve, and connections between pods are closed. The two policies added up: one closed everything, the other opened only DNS.

> [!NOTE] In a lab environment
> In a lab cluster the names, number and IP addresses of the DNS pods differ from the ones shown here. [TEKSHIRISH: the label of the DNS pods in a lab cluster was not seen in the lesson environment; check it yourself with `kubectl -n kube-system get pods -l k8s-app=kube-dns`.]

## Common mistakes {#mistakes}

- **Applying only default-deny.** With egress closed, DNS stops too, and apps cannot find Service names.
- **Opening only UDP.** The DNS Service offers port 53 on both UDP and TCP; open both.
- **Opening only one side.** In the lesson environment, with `default-deny-all` in place, a policy that opens ingress to every pod was added, and `wget` still printed `download timed out`, because the egress of `mijoz` was closed.
- **Leaving out `policyTypes`.** When it is not set, `Ingress` is always set, and `Egress` only if the policy has `egress` rules. It is better to name the direction explicitly.
- **Creating the policy in another namespace.** A NetworkPolicy selects only pods in its own namespace.

## Recap {#recap}

- No policy means all traffic is open; as soon as a policy selects a pod, the pod is isolated in that direction.
- `podSelector: {}` + `policyTypes` with no rules = default-deny for the namespace.
- Policies add up; there are no deny rules.
- When egress is closed, allow DNS separately (`kube-system`, `k8s-app=kube-dns`, 53/UDP and 53/TCP).
- After every change, test from inside a pod with `wget -T 3` and `nslookup`.

::lab{id=netpol-default-deny}
