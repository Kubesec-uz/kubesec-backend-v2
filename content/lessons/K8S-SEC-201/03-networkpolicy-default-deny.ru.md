---
kind: lesson
course: K8S-SEC-201
module: 2
slug: networkpolicy-default-deny
locale: ru
title: "NetworkPolicy: default-deny и DNS"
summary: "Как NetworkPolicy изолирует поды, политика default-deny для namespace, почему при закрытом исходящем трафике перестаёт работать DNS и как его разрешить."
duration: 20m
level: 2
goals:
  - "Объяснять, когда под становится изолированным (isolated) для ingress или egress"
  - "Писать политику default-deny для всех подов namespace"
  - "Проверять работу политики изнутри пода командами wget и nslookup"
  - "Отдельно разрешать DNS, когда egress закрыт"
sources:
  - {title: "Network Policies", url: "https://kubernetes.io/docs/concepts/services-networking/network-policies/"}
  - {title: "Debugging DNS Resolution", url: "https://kubernetes.io/docs/tasks/administer-cluster/dns-debugging-resolution/"}
relatedLabs: [netpol-default-deny]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Что нужно знать заранее {#prerequisites}

Вы должны знать, что такое под, Service и метка (label), что имя Service превращается в IP-адрес через DNS кластера, и уметь выполнять команды внутри пода с помощью `kubectl exec`.

## По умолчанию открыто всё {#default-open}

Если в namespace нет ни одной NetworkPolicy, для его подов разрешён весь входящий (ingress) и исходящий (egress) трафик. Если взломан один под, из него можно подключиться к любому другому поду кластера. NetworkPolicy закрывает этот путь.

> [!WARNING] Нужен сетевой плагин
> NetworkPolicy выполняет сетевой плагин. Если плагин не поддерживает NetworkPolicy, объект создаётся, но ни на что не влияет.

## Как работает изоляция {#isolation}

Для каждого пода два направления рассматриваются отдельно: ingress и egress.

- Под **изолирован** в каком-то направлении, если есть хотя бы одна NetworkPolicy, которая выбирает его через `podSelector` и в списке `policyTypes` которой указано это направление.
- К изолированному поду в этом направлении проходят только соединения, разрешённые списками `ingress` (или `egress`) политик, которые к нему относятся.
- Политики не противоречат друг другу, они **складываются**: результат — объединение разрешений всех политик, относящихся к поду. «Запрещающих» правил нет.
- Ответный трафик разрешённого соединения проходит автоматически.
- Чтобы соединение прошло, разрешить его должны **обе стороны**: и egress-политика пода-источника, и ingress-политика пода-получателя.

Основные поля политики:

| Поле | Назначение |
|---|---|
| `spec.podSelector` | к каким подам относится политика; пустой `{}` — ко всем подам namespace |
| `spec.policyTypes` | какое направление: `Ingress`, `Egress` или оба |
| `spec.ingress`, `spec.egress` | разрешающие правила; если списка нет, не разрешено ничего |

## Практический пример {#example}

_Имена подов, IP-адреса, время и значения `AGE` в выводе взяты из среды урока; у вас они будут другими. [TEKSHIRISH: точные значения в среде лабораторной не проверялись.]_

В namespace `s21-sec-np` два пода: `kesh`, который отдаёт веб-страницу на порту 8080 (метка `app=kesh`, перед ним Service `kesh` с портом 80), и `mijoz` для проверок. Политик пока нет, всё работает:

```terminal
$ kubectl -n s21-sec-np get networkpolicy
No resources found in s21-sec-np namespace.
$ kubectl -n s21-sec-np exec mijoz -- wget -qO- -T 3 http://kesh
kesh-ok
```

### Закрываем входящий трафик {#deny-ingress}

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

`podSelector: {}` выбирает все поды, а списка `ingress` нет. Значит, все поды изолированы для ingress и никому ничего не разрешено.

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

Соединение заканчивается не отказом, а **истечением времени ожидания** (timeout): пакеты просто отбрасываются. Поэтому в проверках всегда задавайте короткое время, например `-T 3`. А DNS работает, потому что исходящий трафик мы не трогали.

### Закрываем оба направления {#deny-all}

Теперь вместо прежней политики поставим ту, что закрывает оба направления:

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

Ошибка изменилась: теперь `bad address`. Под не может превратить имя в IP-адрес, потому что DNS-запрос — тоже исходящий трафик. В документации об этом есть отдельное предупреждение: политика, полностью закрывающая egress, блокирует и DNS.

### Разрешаем DNS {#allow-dns}

DNS кластера — это поды с меткой `k8s-app=kube-dns` в namespace `kube-system` (CoreDNS использует ту же метку). Его Service открывает порт 53 по UDP и TCP:

```terminal
$ kubectl -n kube-system get service kube-dns -o jsonpath="{.spec.selector} {.spec.ports[*].protocol} {.spec.ports[*].port}"
{"k8s-app":"kube-dns"} UDP TCP TCP 53 53 9153
$ kubectl get namespace kube-system --show-labels
NAME          STATUS   AGE   LABELS
kube-system   Active   22m   kubernetes.io/metadata.name=kube-system
```

NetworkPolicy не может выбрать namespace по имени, только по метке. Для этого у каждого namespace есть метка `kubernetes.io/metadata.name`: её значение — имя namespace. Добавим вторую политику (первая остаётся на месте):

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

Именно это и нужно: имя определяется, а соединения между подами закрыты. Две политики сложились: одна закрыла всё, вторая открыла только DNS.

> [!NOTE] В среде лабораторной
> В кластере лабораторной имена, количество и IP-адреса подов DNS отличаются от показанных здесь. [TEKSHIRISH: метка подов DNS в кластере лабораторной в среде урока не проверялась; проверьте сами командой `kubectl -n kube-system get pods -l k8s-app=kube-dns`.]

## Частые ошибки {#mistakes}

- **Поставить только default-deny.** Если egress закрыт, DNS тоже перестаёт работать, и приложения не находят имена Service.
- **Открыть только UDP.** Service DNS отдаёт порт 53 и по UDP, и по TCP; откройте оба.
- **Открыть только одну сторону.** В среде урока при действующей `default-deny-all` добавляли политику, открывающую ingress всем подам, — `wget` всё равно выдавал `download timed out`, потому что egress пода `mijoz` был закрыт.
- **Не писать `policyTypes`.** Если поле не задано, `Ingress` ставится всегда, а `Egress` — только когда в политике есть правила `egress`. Лучше указывать направление явно.
- **Создать политику в другом namespace.** NetworkPolicy выбирает только поды своего namespace.

## Итоги {#recap}

- Политик нет — весь трафик открыт; как только появляется политика, выбирающая под, он изолируется в этом направлении.
- `podSelector: {}` + `policyTypes` без правил = default-deny для namespace.
- Политики складываются; запрещающих правил нет.
- Когда egress закрыт, отдельно разрешите DNS (`kube-system`, `k8s-app=kube-dns`, 53/UDP и 53/TCP).
- После каждого изменения проверяйте изнутри пода командами `wget -T 3` и `nslookup`.

::lab{id=netpol-default-deny}
