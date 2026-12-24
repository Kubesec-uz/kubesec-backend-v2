---
kind: lesson
course: K8S-SEC-201
module: 2
slug: networkpolicy-ruxsat-qoidalari
locale: en
title: "NetworkPolicy: precise allow rules for incoming and outgoing traffic"
summary: "Writing precise allow rules on top of default-deny: ingress.from and egress.to, pod and namespace selectors, ports, allowing on both sides, and how a single dash in YAML changes what a rule means."
duration: 25m
level: 2
goals:
  - "Allow one group of pods to be reached only from another group and only on one port"
  - "Limit a pod's outgoing traffic to the destination it needs and DNS"
  - "Show in practice that both sides must allow a connection"
  - "Tell AND from OR in a from/to list and check it with kubectl describe"
sources:
  - {title: "Network Policies", url: "https://kubernetes.io/docs/concepts/services-networking/network-policies/"}
  - {title: "Debugging DNS Resolution", url: "https://kubernetes.io/docs/tasks/administer-cluster/dns-debugging-resolution/"}
relatedLabs: [sec-netpol-allow-frontend, sec-netpol-egress]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## What you need to know first {#prerequisites}

You need the default-deny policy, pod isolation and allowing DNS from the previous lesson. In this lesson we open only the paths we need inside a closed namespace.

## How an allow rule is built {#rule-anatomy}

`ingress` and `egress` are lists of rules. Every rule has two parts: **who** (`from` or `to`) and **which port** (`ports`). Traffic matches a rule only when it matches both parts.

Four kinds of selector can be written inside `from`/`to`:

| Selector | Who it selects |
|---|---|
| `podSelector` | pods with a matching label in the policy's own namespace |
| `namespaceSelector` | every pod in namespaces with a matching label |
| both in one element | matching pods in matching namespaces |
| `ipBlock` | a range of IP addresses (CIDR); meant for addresses outside the cluster |

A NetworkPolicy cannot select a Service by name: you always work with pod labels. `ports`, too, takes the **pod's** port, not the Service's port.

## Worked example {#example}

_Pod names, IP addresses, times and `AGE` values in the output come from the lesson environment; yours will differ. [TEKSHIRISH: the exact values in a lab environment were not seen.]_

The `s21-sec-bank` namespace has three pods and a ready-made `default-deny-ingress` policy. `hisob` answers on port 9000 and has a Service `hisob` in front of it. In the `s21-sec-ext` namespace an unrelated Service, `sayt`, is running.

```terminal
$ kubectl -n s21-sec-bank get pods --show-labels
NAME     READY   STATUS    RESTARTS   AGE   LABELS
hisob    1/1     Running   0          1s    tier=backend
kassa    1/1     Running   0          1s    tier=web
mehmon   1/1     Running   0          1s    tier=guest
$ kubectl -n s21-sec-bank exec kassa -- wget -qO- -T 3 http://hisob:9000
wget: download timed out
command terminated with exit code 1
```

The task: only `kassa` may connect to `hisob`, and `kassa` may go out only to `hisob` and to DNS.

### Allowing entry: ingress.from {#allow-ingress}

```yaml title="hisob-from-web.yaml"
apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: hisob-from-web
  namespace: s21-sec-bank
spec:
  podSelector:
    matchLabels:
      tier: backend
  policyTypes:
    - Ingress
  ingress:
    - from:
        - podSelector:
            matchLabels:
              tier: web
      ports:
        - protocol: TCP
          port: 9000
```

Do not mix up the two `podSelector` fields: `spec.podSelector` is **who the policy protects** (`tier=backend`); the one under `ingress.from` is **who is allowed in** (`tier=web`).

```terminal
$ kubectl apply -f hisob-from-web.yaml
networkpolicy.networking.k8s.io/hisob-from-web created
$ kubectl -n s21-sec-bank exec kassa -- wget -qO- -T 3 http://hisob:9000
hisob-ok
$ kubectl -n s21-sec-bank exec mehmon -- wget -qO- -T 3 http://hisob:9000
wget: download timed out
command terminated with exit code 1
$ kubectl -n s21-sec-bank get networkpolicy
NAME                   POD-SELECTOR   AGE
default-deny-ingress   <none>         13s
hisob-from-web         tier=backend   6s
```

We did not touch default-deny. Policies add up: both apply to `hisob`, and the union of what they allow is “only from `tier=web`, on 9000/TCP”.

### Limiting exit: egress.to {#limit-egress}

Incoming traffic is closed, but `kassa` can still go out anywhere:

```terminal
$ kubectl -n s21-sec-bank exec kassa -- wget -qO- -T 3 http://sayt.s21-sec-ext
sayt-ok
```

If `kassa` is broken into, data can leave the cluster this way. Let's write an egress policy with two rules: the first to `hisob`, the second to DNS.

```yaml title="kassa-egress.yaml"
apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: kassa-egress
  namespace: s21-sec-bank
spec:
  podSelector:
    matchLabels:
      tier: web
  policyTypes:
    - Egress
  egress:
    - to:
        - podSelector:
            matchLabels:
              tier: backend
      ports:
        - protocol: TCP
          port: 9000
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
$ kubectl apply -f kassa-egress.yaml
networkpolicy.networking.k8s.io/kassa-egress configured
$ kubectl -n s21-sec-bank exec kassa -- wget -qO- -T 3 http://hisob:9000
hisob-ok
$ kubectl -n s21-sec-bank exec kassa -- nslookup sayt.s21-sec-ext.svc.cluster.local
Server:		10.96.0.10
Address:	10.96.0.10:53

Name:	sayt.s21-sec-ext.svc.cluster.local
Address: 10.96.70.191

$ kubectl -n s21-sec-bank exec kassa -- wget -qO- -T 3 http://sayt.s21-sec-ext
wget: download timed out
command terminated with exit code 1
$ kubectl -n s21-sec-bank exec mehmon -- wget -qO- -T 3 http://sayt.s21-sec-ext
sayt-ok
```

`kassa` can resolve the name but cannot connect to `sayt`. The policy does not apply to `mehmon` (it is not `tier=web`), so that pod can still go out.

> [!WARNING] If you forget the DNS rule
> In the lesson environment a version without the DNS rule was applied first: `wget http://hisob:9000` failed at once with `wget: bad address 'hisob:9000'`, while a connection to the pod's IP address went through. The connection was allowed, but the name did not resolve.

### Both sides must allow it {#both-sides}

For a connection to pass, both the source's egress policy and the destination's ingress policy must allow it. Delete `hisob-from-web` and leave `kassa-egress` in place:

```terminal
$ kubectl -n s21-sec-bank delete networkpolicy hisob-from-web
networkpolicy.networking.k8s.io "hisob-from-web" deleted from s21-sec-bank namespace
$ kubectl -n s21-sec-bank exec kassa -- wget -qO- -T 3 http://hisob:9000
wget: download timed out
command terminated with exit code 1
```

That is why a requirement like “A may go out only to B, and only A may come into B” takes two separate policies: Egress for A and Ingress for B.

## AND and OR: a single dash {#and-or}

Every element of the `from` list starts with `-`. Elements are joined by OR; selectors inside one element are joined by AND. The two snippets below differ by a single dash. The first is OR (two elements):

```yaml
    - from:
        - namespaceSelector:
            matchLabels:
              kubernetes.io/metadata.name: s21-sec-ext
        - podSelector:
            matchLabels:
              tier: admin
```

The second is AND (one element):

```yaml
    - from:
        - namespaceSelector:
            matchLabels:
              kubernetes.io/metadata.name: s21-sec-ext
          podSelector:
            matchLabels:
              tier: admin
```

The first lets in **every** pod from `s21-sec-ext` (and also `tier=admin` pods in the policy's own namespace). The second lets in only `tier=admin` pods from `s21-sec-ext`. `kubectl describe` shows how Kubernetes understood the policy: the first version prints two separate `From:` entries.

```terminal
$ kubectl -n s21-sec-bank describe networkpolicy or-trap
…
  Allowing ingress traffic:
    To Port: 9000/TCP
    From:
      NamespaceSelector: kubernetes.io/metadata.name=s21-sec-ext
    From:
      PodSelector: tier=admin
…
$ kubectl -n s21-sec-ext exec sayt -- wget -qO- -T 3 http://hisob.s21-sec-bank:9000
hisob-ok
```

The `sayt` pod has no `tier=admin` label, yet it got through. After switching to the second version, the same command printed `wget: download timed out`.

## Common mistakes {#mistakes}

- **Allowing too much.** `ingress: [{}]` (an empty rule) allows every source; default-deny no longer means anything for those pods.
- **Deleting default-deny.** To open one path, do not remove the general policy; add a new policy next to it.
- **Writing the Service port.** Tested in the lesson environment: with a Service on port 80 and the pod on port 8080 (named `http`), the connection did not pass with a policy saying `port: 80`, and it passed with `port: 8080` and with `port: http`.
- **Writing only one side.** If egress is open and ingress is closed, the connection still does not pass, and the other way round.
- **Forgetting DNS in egress.**

## Recap {#recap}

- `spec.podSelector` is who is protected; `from`/`to` is who is allowed; `ports` is which port of the pod.
- To open a new path, add a narrow policy next to default-deny.
- Limiting egress needs a DNS rule.
- Both sides must allow a connection.
- List elements are OR; selectors inside one element are AND. When in doubt, use `kubectl describe networkpolicy`.

::lab{id=sec-netpol-allow-frontend}

::lab{id=sec-netpol-egress}
