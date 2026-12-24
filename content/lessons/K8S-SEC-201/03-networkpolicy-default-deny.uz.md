---
kind: lesson
course: K8S-SEC-201
module: 2
slug: networkpolicy-default-deny
locale: uz
title: "NetworkPolicy: default-deny va DNS"
summary: "NetworkPolicy podlarni qanday ajratishi, namespace uchun default-deny siyosati, chiquvchi trafik yopilganda DNS nega toʻxtashi va unga qanday ruxsat berilishi."
duration: 20m
level: 2
goals:
  - "Pod qachon ingress yoki egress uchun ajratilgan (isolated) boʻlishini tushuntirish"
  - "Namespace dagi barcha podlar uchun default-deny siyosatini yozish"
  - "Siyosat ishlayotganini pod ichidan wget va nslookup bilan tekshirish"
  - "Egress yopilganda DNS ga alohida ruxsat berish"
sources:
  - {title: "Network Policies", url: "https://kubernetes.io/docs/concepts/services-networking/network-policies/"}
  - {title: "Debugging DNS Resolution", url: "https://kubernetes.io/docs/tasks/administer-cluster/dns-debugging-resolution/"}
relatedLabs: [netpol-default-deny]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Avval nimani bilish kerak {#prerequisites}

Pod, Service va yorliq (label) tushunchalarini, Service nomi klaster DNS i orqali IP manzilga aylanishini hamda `kubectl exec` bilan pod ichida buyruq bajarishni bilishingiz kerak.

## Sukut boʻyicha hamma narsa ochiq {#default-open}

Namespace da birorta ham NetworkPolicy boʻlmasa, undagi podlarga kiruvchi (ingress) va ulardan chiquvchi (egress) trafikning hammasiga ruxsat bor. Bitta pod buzib kirilsa, undan klasterdagi istalgan boshqa podga ulanish mumkin. NetworkPolicy shu yoʻlni yopadi.

> [!WARNING] Tarmoq plagini kerak
> NetworkPolicy ni tarmoq plagini bajaradi. Plagin NetworkPolicy ni qoʻllab-quvvatlamasa, obyekt yaratiladi, lekin hech qanday taʼsir qilmaydi.

## Ajratish qanday ishlaydi {#isolation}

Har bir pod uchun ikki yoʻnalish alohida koʻriladi: ingress va egress.

- Pod biror yoʻnalishda **ajratilgan** boʻladi, agar uni `podSelector` orqali tanlaydigan va `policyTypes` roʻyxatida shu yoʻnalish yozilgan kamida bitta NetworkPolicy boʻlsa.
- Ajratilgan podga shu yoʻnalishda faqat unga tegishli siyosatlarning `ingress` (yoki `egress`) roʻyxatlari ruxsat bergan ulanishlar oʻtadi.
- Siyosatlar bir-biriga zid kelmaydi, ular **qoʻshiladi**: natija — hamma tegishli siyosatlar ruxsatlarining yigʻindisi. «Taqiqlovchi» qoida yoʻq.
- Ruxsat etilgan ulanishning javob trafigi oʻz-oʻzidan oʻtadi.
- Ulanish oʻtishi uchun **ikkala tomon** ham ruxsat berishi kerak: manba podning egress siyosati ham, qabul qiluvchi podning ingress siyosati ham.

Siyosatning asosiy maydonlari:

| Maydon | Vazifasi |
|---|---|
| `spec.podSelector` | siyosat qaysi podlarga tegishli; boʻsh `{}` — namespace dagi hamma pod |
| `spec.policyTypes` | qaysi yoʻnalish: `Ingress`, `Egress` yoki ikkalasi |
| `spec.ingress`, `spec.egress` | ruxsat qoidalari; roʻyxat yoʻq boʻlsa, hech narsaga ruxsat yoʻq |

## Amaliy misol {#example}

_Chiqishdagi pod nomlari, IP manzillar, vaqtlar va `AGE` qiymatlari dars muhitidan olingan; sizda boshqacha boʻladi. [TEKSHIRISH: lab muhitidagi aniq qiymatlar koʻrilmagan.]_

`s21-sec-np` namespace ida ikkita pod bor: 8080-portda veb-sahifa beradigan `kesh` (yorligʻi `app=kesh`, oldida 80-portli `kesh` Service) va sinov uchun `mijoz`. Hozircha siyosat yoʻq, hammasi ishlaydi:

```terminal
$ kubectl -n s21-sec-np get networkpolicy
No resources found in s21-sec-np namespace.
$ kubectl -n s21-sec-np exec mijoz -- wget -qO- -T 3 http://kesh
kesh-ok
```

### Kiruvchi trafikni yopish {#deny-ingress}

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

`podSelector: {}` hamma podni tanlaydi, `ingress` roʻyxati esa yoʻq. Demak, hamma pod ingress uchun ajratildi va hech kimga ruxsat berilmadi.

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

Ulanish rad javobi bilan emas, **vaqt tugashi** (timeout) bilan tugaydi: paketlar shunchaki tashlab yuboriladi. Shuning uchun sinovda doim `-T 3` kabi qisqa muddat bering. DNS esa ishlayapti, chunki chiquvchi trafikka tegilmadi.

### Ikkala yoʻnalishni yopish {#deny-all}

Endi oldingi siyosat oʻrniga ikkala yoʻnalishni yopadiganini qoʻyamiz:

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

Xato oʻzgardi: endi `bad address`. Pod nomni IP ga aylantira olmayapti, chunki DNS soʻrovi ham chiquvchi trafik. Hujjatlarda bu alohida ogohlantirilgan: egress ni toʻliq yopadigan siyosat DNS ni ham toʻsadi.

### DNS ga ruxsat berish {#allow-dns}

Klaster DNS i — `kube-system` namespace idagi, `k8s-app=kube-dns` yorligʻli podlar (CoreDNS ham shu yorliqni ishlatadi). Uning Service i 53-portni UDP va TCP da ochadi:

```terminal
$ kubectl -n kube-system get service kube-dns -o jsonpath="{.spec.selector} {.spec.ports[*].protocol} {.spec.ports[*].port}"
{"k8s-app":"kube-dns"} UDP TCP TCP 53 53 9153
$ kubectl get namespace kube-system --show-labels
NAME          STATUS   AGE   LABELS
kube-system   Active   22m   kubernetes.io/metadata.name=kube-system
```

NetworkPolicy namespace ni nomi bilan tanlay olmaydi, faqat yorligʻi bilan. Buning uchun har bir namespace da `kubernetes.io/metadata.name` yorligʻi bor: uning qiymati — namespace nomi. Ikkinchi siyosat qoʻshamiz (birinchisi joyida qoladi):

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

Aynan kerakli holat: nom aniqlanadi, podlar orasidagi ulanish esa yopiq. Ikki siyosat qoʻshildi: biri hammasini yopdi, ikkinchisi faqat DNS ni ochdi.

> [!NOTE] Lab muhitida
> Lab klasterida DNS podlarining nomi, soni va IP manzillari bu yerdagidan farq qiladi. [TEKSHIRISH: lab klasteridagi DNS podlarining yorligʻi dars muhitida koʻrilmadi; `kubectl -n kube-system get pods -l k8s-app=kube-dns` bilan oʻzingiz tekshiring.]

## Koʻp uchraydigan xatolar {#mistakes}

- **Faqat default-deny qoʻyish.** Egress yopilsa, DNS ham toʻxtaydi va ilovalar Service nomlarini topa olmaydi.
- **Faqat UDP ni ochish.** DNS Service i 53-portni UDP da ham, TCP da ham beradi; ikkalasini oching.
- **Faqat bir tomonni ochish.** Dars muhitida `default-deny-all` turganda hamma podga ingress ni ochadigan siyosat qoʻshib koʻrildi — `wget` baribir `download timed out` berdi, chunki `mijoz` ning egress i yopiq edi.
- **`policyTypes` ni yozmaslik.** Yozilmasa, `Ingress` doim qoʻyiladi, `Egress` esa faqat siyosatda `egress` qoidalari boʻlsa. Yoʻnalishni aniq yozgan maʼqul.
- **Boshqa namespace ga qoʻyish.** NetworkPolicy faqat oʻzi turgan namespace dagi podlarni tanlaydi.

## Xulosa {#recap}

- Siyosat yoʻq — hamma trafik ochiq; podni tanlaydigan siyosat paydo boʻlishi bilan u shu yoʻnalishda ajratiladi.
- `podSelector: {}` + qoidasiz `policyTypes` = namespace uchun default-deny.
- Siyosatlar qoʻshiladi; taqiqlovchi qoida yoʻq.
- Egress yopilganda DNS ga (`kube-system`, `k8s-app=kube-dns`, 53/UDP va 53/TCP) alohida ruxsat bering.
- Har bir oʻzgarishdan keyin pod ichidan `wget -T 3` va `nslookup` bilan tekshiring.

::lab{id=netpol-default-deny}
