---
kind: lesson
course: K8S-SEC-201
module: 2
slug: networkpolicy-ruxsat-qoidalari
locale: ru
title: "NetworkPolicy: точные разрешения для входящего и исходящего трафика"
summary: "Точные разрешающие правила поверх default-deny: ingress.from и egress.to, селекторы подов и namespace, порты, разрешение с обеих сторон и то, как один дефис в YAML меняет смысл правила."
duration: 25m
level: 2
goals:
  - "Разрешать вход в одну группу подов только из другой группы и только на один порт"
  - "Ограничивать исходящий трафик пода нужным адресатом и DNS"
  - "Показывать на практике, что соединение должны разрешить обе стороны"
  - "Различать «И» и «ИЛИ» в списке from/to и проверять это через kubectl describe"
sources:
  - {title: "Network Policies", url: "https://kubernetes.io/docs/concepts/services-networking/network-policies/"}
  - {title: "Debugging DNS Resolution", url: "https://kubernetes.io/docs/tasks/administer-cluster/dns-debugging-resolution/"}
relatedLabs: [sec-netpol-allow-frontend, sec-netpol-egress]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Что нужно знать заранее {#prerequisites}

Вам понадобятся политика default-deny, изоляция пода и разрешение DNS из предыдущего урока. В этом уроке мы открываем внутри закрытого namespace только нужные пути.

## Как устроено разрешающее правило {#rule-anatomy}

`ingress` и `egress` — это списки правил. В каждом правиле две части: **кто** (`from` или `to`) и **какой порт** (`ports`). Трафик соответствует правилу, только если подходит под обе части.

Внутри `from`/`to` бывает четыре вида селекторов:

| Селектор | Кого выбирает |
|---|---|
| `podSelector` | поды с подходящей меткой в namespace самой политики |
| `namespaceSelector` | все поды в namespace с подходящей меткой |
| оба в одном элементе | подходящие поды в подходящих namespace |
| `ipBlock` | диапазон IP-адресов (CIDR); для адресов вне кластера |

NetworkPolicy не может выбрать Service по имени: вы всегда работаете с метками подов. В `ports` тоже указывается порт **пода**, а не порт Service.

## Практический пример {#example}

_Имена подов, IP-адреса, время и значения `AGE` в выводе взяты из среды урока; у вас они будут другими. [TEKSHIRISH: точные значения в среде лабораторной не проверялись.]_

В namespace `s21-sec-bank` три пода и готовая политика `default-deny-ingress`. `hisob` отвечает на порту 9000, перед ним стоит Service `hisob`. А в namespace `s21-sec-ext` работает посторонний Service `sayt`.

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

Задача: к `hisob` должен подключаться только `kassa`; а `kassa` должен выходить только к `hisob` и к DNS.

### Разрешаем вход: ingress.from {#allow-ingress}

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

Не путайте два `podSelector`: `spec.podSelector` — **кого защищает** политика (`tier=backend`), а тот, что в `ingress.from`, — **кому разрешено** (`tier=web`).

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

default-deny мы не трогали. Политики складываются: к `hisob` относятся обе, а объединение разрешений — «только от `tier=web`, на 9000/TCP».

### Ограничиваем выход: egress.to {#limit-egress}

Входящий трафик закрыт, но `kassa` пока может выходить куда угодно:

```terminal
$ kubectl -n s21-sec-bank exec kassa -- wget -qO- -T 3 http://sayt.s21-sec-ext
sayt-ok
```

Если `kassa` взломают, этим путём можно вывести данные наружу. Напишем egress-политику. Два правила: первое — к `hisob`, второе — к DNS.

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

`kassa` определяет имя, но подключиться к `sayt` не может. К `mehmon` эта политика не относится (у него не `tier=web`), поэтому он по-прежнему может выходить.

> [!WARNING] Если забыть правило для DNS
> В среде урока сначала применили вариант без правила для DNS: `wget http://hisob:9000` сразу выдал `wget: bad address 'hisob:9000'`, а соединение по IP-адресу пода прошло. То есть разрешение было, но имя не определялось.

### Разрешить должны обе стороны {#both-sides}

Чтобы соединение прошло, его должны разрешить и egress-политика источника, и ingress-политика получателя. Удалим `hisob-from-web` — `kassa-egress` остаётся на месте:

```terminal
$ kubectl -n s21-sec-bank delete networkpolicy hisob-from-web
networkpolicy.networking.k8s.io "hisob-from-web" deleted from s21-sec-bank namespace
$ kubectl -n s21-sec-bank exec kassa -- wget -qO- -T 3 http://hisob:9000
wget: download timed out
command terminated with exit code 1
```

Поэтому требование «A выходит только к B, а в B входит только A» — это две отдельные политики: Egress для A и Ingress для B.

## «И» и «ИЛИ»: один дефис {#and-or}

Каждый элемент списка `from` начинается с `-`. Между элементами действует «ИЛИ», а внутри одного элемента — «И». Две записи ниже отличаются всего одним дефисом. Первая — «ИЛИ» (два элемента):

```yaml
    - from:
        - namespaceSelector:
            matchLabels:
              kubernetes.io/metadata.name: s21-sec-ext
        - podSelector:
            matchLabels:
              tier: admin
```

Вторая — «И» (один элемент):

```yaml
    - from:
        - namespaceSelector:
            matchLabels:
              kubernetes.io/metadata.name: s21-sec-ext
          podSelector:
            matchLabels:
              tier: admin
```

Первая разрешает вход **всем** подам из `s21-sec-ext` (и ещё подам `tier=admin` из namespace самой политики). Вторая — только подам `tier=admin` из `s21-sec-ext`. Как Kubernetes понял политику, показывает `kubectl describe` — в первом варианте выводятся два отдельных `From:`:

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

У пода `sayt` нет метки `tier=admin`, но он прошёл. После замены на второй вариант та же команда выдала `wget: download timed out`.

## Частые ошибки {#mistakes}

- **Слишком широкое разрешение.** `ingress: [{}]` (пустое правило) разрешает вход из любого источника; default-deny для этих подов теряет смысл.
- **Удалить default-deny.** Чтобы открыть один путь, не убирайте общую политику — добавьте рядом новую.
- **Указать порт Service.** В среде урока проверено: когда Service на порту 80, а под на порту 8080 (с именем `http`), с политикой `port: 80` соединение не прошло, а с `port: 8080` и `port: http` — прошло.
- **Описать только одну сторону.** Если egress открыт, а ingress закрыт, соединение всё равно не пройдёт — и наоборот.
- **Забыть про DNS в egress.**

## Итоги {#recap}

- `spec.podSelector` — кого защищаем; `from`/`to` — кому разрешаем; `ports` — на какой порт пода.
- Чтобы открыть новый путь, рядом с default-deny добавляют узкую политику.
- При ограничении egress нужно правило для DNS.
- Соединение должны разрешить обе стороны.
- Элементы списка — «ИЛИ», селекторы внутри одного элемента — «И». Если сомневаетесь — `kubectl describe networkpolicy`.

::lab{id=sec-netpol-allow-frontend}

::lab{id=sec-netpol-egress}
