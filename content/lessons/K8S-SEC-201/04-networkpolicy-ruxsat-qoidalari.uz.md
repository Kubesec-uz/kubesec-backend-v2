---
kind: lesson
course: K8S-SEC-201
module: 2
slug: networkpolicy-ruxsat-qoidalari
locale: uz
title: "NetworkPolicy: kiruvchi va chiquvchi trafikka aniq ruxsat"
summary: "default-deny ustiga aniq ruxsat qoidalarini yozish: ingress.from va egress.to, pod va namespace selektorlari, portlar, ikki tomonlama ruxsat hamda YAML dagi bitta chiziqcha qoidaning maʼnosini qanday oʻzgartirishi."
duration: 25m
level: 2
goals:
  - "Bitta podlar guruhiga faqat boshqa bir guruhdan, faqat bitta portga kirishga ruxsat berish"
  - "Podning chiquvchi trafigini kerakli manzil va DNS bilan cheklash"
  - "Ulanish uchun ikkala tomon ham ruxsat berishi kerakligini amalda koʻrsatish"
  - "from/to roʻyxatida «VA» bilan «YOKI» ni farqlash va kubectl describe orqali tekshirish"
sources:
  - {title: "Network Policies", url: "https://kubernetes.io/docs/concepts/services-networking/network-policies/"}
  - {title: "Debugging DNS Resolution", url: "https://kubernetes.io/docs/tasks/administer-cluster/dns-debugging-resolution/"}
relatedLabs: [sec-netpol-allow-frontend, sec-netpol-egress]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Avval nimani bilish kerak {#prerequisites}

Oldingi darsdagi default-deny siyosati, podning ajratilishi va DNS ga ruxsat berishni bilishingiz kerak. Bu darsda yopiq namespace ichida faqat kerakli yoʻllarni ochamiz.

## Ruxsat qoidasining tuzilishi {#rule-anatomy}

`ingress` va `egress` — qoidalar roʻyxati. Har bir qoidada ikki qism bor: **kim** (`from` yoki `to`) va **qaysi port** (`ports`). Trafik qoidaga mos kelishi uchun ikkalasiga ham mos boʻlishi kerak.

`from`/`to` ichida toʻrt xil selektor yoziladi:

| Selektor | Kimni tanlaydi |
|---|---|
| `podSelector` | siyosat turgan namespace dagi, yorligʻi mos podlar |
| `namespaceSelector` | yorligʻi mos namespace lardagi hamma pod |
| ikkalasi bitta elementda | mos namespace lardagi mos podlar |
| `ipBlock` | IP manzillar oraligʻi (CIDR); klaster tashqarisidagi manzillar uchun |

NetworkPolicy Service ni nomi bilan tanlay olmaydi: doim podlar yorligʻi bilan ishlaysiz. `ports` da ham Service porti emas, **podning** porti yoziladi.

## Amaliy misol {#example}

_Chiqishdagi pod nomlari, IP manzillar, vaqtlar va `AGE` qiymatlari dars muhitidan olingan; sizda boshqacha boʻladi. [TEKSHIRISH: lab muhitidagi aniq qiymatlar koʻrilmagan.]_

`s21-sec-bank` namespace ida uchta pod va tayyor `default-deny-ingress` siyosati bor. `hisob` 9000-portda javob beradi, oldida `hisob` Service i turibdi. `s21-sec-ext` namespace ida esa begona `sayt` Service i ishlaydi.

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

Vazifa: `hisob` ga faqat `kassa` ulansin; `kassa` esa faqat `hisob` ga va DNS ga chiqa olsin.

### Kirishga ruxsat: ingress.from {#allow-ingress}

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

Ikki `podSelector` ni adashtirmang: `spec.podSelector` — siyosat **kimni himoya qiladi** (`tier=backend`), `ingress.from` dagisi — **kimga ruxsat** (`tier=web`).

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

default-deny ga tegmadik. Siyosatlar qoʻshiladi: `hisob` ga ikkalasi tegishli, ruxsatlar yigʻindisi — «faqat `tier=web` dan, 9000/TCP ga».

### Chiqishni cheklash: egress.to {#limit-egress}

Kiruvchi trafik yopildi, lekin `kassa` hali istalgan joyga chiqa oladi:

```terminal
$ kubectl -n s21-sec-bank exec kassa -- wget -qO- -T 3 http://sayt.s21-sec-ext
sayt-ok
```

`kassa` buzib kirilsa, maʼlumotni tashqariga shu yoʻl bilan chiqarish mumkin. Egress siyosatini yozamiz. Ikki qoida: birinchisi `hisob` ga, ikkinchisi DNS ga.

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

`kassa` nomni aniqlay oladi, lekin `sayt` ga ulana olmaydi. `mehmon` ga bu siyosat tegishli emas (`tier=web` emas), shuning uchun u hali ham chiqa oladi.

> [!WARNING] DNS qoidasi unutilsa
> Dars muhitida avval DNS qoidasisiz variant qoʻllab koʻrildi: `wget http://hisob:9000` darhol `wget: bad address 'hisob:9000'` berdi, podning IP manziliga esa ulanish oʻtdi. Yaʼni ruxsat bor edi, lekin nom aniqlanmadi.

### Ikkala tomon ham ruxsat berishi kerak {#both-sides}

Ulanish oʻtishi uchun manbaning egress siyosati ham, qabul qiluvchining ingress siyosati ham ruxsat berishi shart. `hisob-from-web` ni oʻchirib koʻramiz — `kassa-egress` joyida:

```terminal
$ kubectl -n s21-sec-bank delete networkpolicy hisob-from-web
networkpolicy.networking.k8s.io "hisob-from-web" deleted from s21-sec-bank namespace
$ kubectl -n s21-sec-bank exec kassa -- wget -qO- -T 3 http://hisob:9000
wget: download timed out
command terminated with exit code 1
```

Shuning uchun «A faqat B ga chiqsin, B ga faqat A kirsin» degan talab — ikkita alohida siyosat: A uchun Egress, B uchun Ingress.

## «VA» bilan «YOKI»: bitta chiziqcha {#and-or}

`from` roʻyxatining har bir elementi `-` bilan boshlanadi. Elementlar orasida «YOKI», bitta element ichida esa «VA» amal qiladi. Quyidagi ikki yozuv faqat bitta chiziqcha bilan farq qiladi. Birinchisi — «YOKI» (ikki element):

```yaml
    - from:
        - namespaceSelector:
            matchLabels:
              kubernetes.io/metadata.name: s21-sec-ext
        - podSelector:
            matchLabels:
              tier: admin
```

Ikkinchisi — «VA» (bitta element):

```yaml
    - from:
        - namespaceSelector:
            matchLabels:
              kubernetes.io/metadata.name: s21-sec-ext
          podSelector:
            matchLabels:
              tier: admin
```

Birinchisi `s21-sec-ext` dagi **hamma** podga ruxsat beradi (va yana siyosat turgan namespace dagi `tier=admin` podlarga). Ikkinchisi faqat `s21-sec-ext` dagi `tier=admin` podlarga. Kubernetes siyosatni qanday tushunganini `kubectl describe` koʻrsatadi — birinchi variantda ikkita alohida `From:` chiqadi:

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

`sayt` podida `tier=admin` yorligʻi yoʻq, lekin u oʻtib ketdi. Ikkinchi variantga almashtirilgach, xuddi shu buyruq `wget: download timed out` berdi.

## Koʻp uchraydigan xatolar {#mistakes}

- **Juda keng ruxsat.** `ingress: [{}]` (boʻsh qoida) hamma manbaga ruxsat beradi; default-deny shu podlar uchun maʼnosini yoʻqotadi.
- **default-deny ni oʻchirish.** Bitta yoʻlni ochish uchun umumiy siyosatni olib tashlamang — yoniga yangi siyosat qoʻshing.
- **Service portini yozish.** Dars muhitida sinab koʻrildi: Service 80-portda, pod 8080-portda (`http` nomli) boʻlganda `port: 80` yozilgan siyosat bilan ulanish oʻtmadi, `port: 8080` va `port: http` bilan oʻtdi.
- **Faqat bir tomonni yozish.** Egress ochiq, ingress yopiq boʻlsa, ulanish baribir oʻtmaydi — va aksincha.
- **Egress da DNS ni unutish.**

## Xulosa {#recap}

- `spec.podSelector` — kim himoyalanadi; `from`/`to` — kimga ruxsat; `ports` — podning qaysi portiga.
- Yangi yoʻl ochish uchun default-deny yoniga tor siyosat qoʻshiladi.
- Egress ni cheklaganda DNS qoidasi kerak.
- Ulanish uchun ikkala tomon ruxsati shart.
- Roʻyxatdagi elementlar — «YOKI», bitta element ichidagi selektorlar — «VA». Shubha boʻlsa, `kubectl describe networkpolicy`.

::lab{id=sec-netpol-allow-frontend}

::lab{id=sec-netpol-egress}
