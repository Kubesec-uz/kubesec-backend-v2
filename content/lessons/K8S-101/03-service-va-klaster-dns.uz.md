---
kind: lesson
course: K8S-101
module: 2
slug: service-va-klaster-dns
locale: uz
title: "Service va klaster DNS: podlarga barqaror manzil"
summary: "Service podlarni yorliq orqali qanday topishi, port va targetPort farqi, EndpointSlice, klaster ichidagi DNS nomlari hamda Service ni manifest yoki kubectl expose bilan yaratish."
duration: 15m
level: 1
goals:
  - "Nima uchun pod IP manziliga emas, Service ga murojaat qilinishini tushuntirish"
  - "Service manifestini yozish: selector, port va targetPort"
  - "Service qaysi podlarga yuborayotganini EndpointSlice orqali tekshirish"
  - "Service ga klaster ichidan DNS nomi bilan murojaat qilish"
  - "Notoʻgʻri targetPort belgisini tanib olish"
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
## Avval nimani bilish kerak {#prerequisites}

Deployment va uning podlari (2-dars), yorliqlar va `-l` bilan tanlash (1-dars). Port nima ekanini va HTTP soʻrovi qanday yuborilishini ham bilishingiz kerak.

## Nega Service kerak {#why}

Har bir podning oʻz IP manzili bor, lekin podlar vaqtinchalik: Deployment podni almashtirsa, yangi podning manzili boshqa boʻladi. **Service** — bir yoki bir nechta podda ishlayotgan tarmoq ilovasini ochish usuli: u podlar toʻplamiga bitta barqaror nom va manzil beradi.

Service qaysi podlarga xizmat qilishini odatda **selector** belgilaydi: yorligʻi mos kelgan podlar tanlanadi. Service kontrolleri mos podlarni uzluksiz qidiradi va roʻyxatni **EndpointSlice** obyektlarida yangilab turadi.

## Port va targetPort {#ports}

| Maydon | Maʼnosi |
|---|---|
| `port` | Service ning oʻz porti: mijoz shu portga murojaat qiladi |
| `targetPort` | pod ichida konteyner tinglayotgan port: Service soʻrovni shu yerga yuboradi |

`targetPort` yozilmasa, u `port` bilan bir xil deb olinadi. `targetPort` da raqam oʻrniga konteyner portining nomini ham yozish mumkin (pod andozasida portga `name` berilgan boʻlsa).

Service ning standart turi — `ClusterIP`: u klaster ichki IP manzilini oladi va faqat klaster ichidan ochiq boʻladi.

## Amaliy misol {#example}

`dars` namespace ida 2-darsdagi `salom` Deploymenti ikki replika bilan ishlayapti; konteyner 8080-portda tinglaydi va oʻz pod nomini qaytaradi. Sinash uchun yana bitta `mijoz` podi bor (`busybox:1.38`, `sleep 86400`).

```terminal
$ kubectl -n dars get pods -o wide --show-labels
NAME                    READY   STATUS    RESTARTS   AGE   IP            NODE   …   LABELS
mijoz                   1/1     Running   0          2s    10.244.0.86   …          app=mijoz
salom-96f8ff45d-964bc   1/1     Running   0          2s    10.244.0.88   …          app=salom,pod-template-hash=96f8ff45d
salom-96f8ff45d-pv7ld   1/1     Running   0          2s    10.244.0.87   …          app=salom,pod-template-hash=96f8ff45d
```

Service hali yoʻq, shuning uchun `salom` nomi hech narsani anglatmaydi:

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom/
wget: bad address 'salom'
command terminated with exit code 1
```

Service yozamiz: 80-portga kelgan soʻrov `app=salom` podlarining 8080-portiga borsin.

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

`ENDPOINTS` ustunidagi manzillar — yuqoridagi ikki `salom` podining IP lari, `PORTS` — `targetPort`. Demak, Service podlarni topdi. Endi `mijoz` dan soʻrov yuboramiz:

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom/
salom, men salom-96f8ff45d-964bc
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom/
salom, men salom-96f8ff45d-pv7ld
```

Soʻrovlar podlar orasida taqsimlanadi, lekin navbatma-navbat emas: dars muhitida ketma-ket toʻrt soʻrovning uchtasiga birinchi pod, bittasiga ikkinchisi javob berdi.

> [!NOTE] Qayerdan tekshirish kerak
> Bu darsda soʻrovlar klaster ichidagi `mijoz` podidan `kubectl exec` orqali yuborildi. Lab terminalining oʻzidan Service nomiga toʻgʻridan-toʻgʻri murojaat qilish ham mumkin. [TEKSHIRISH: lab terminali klaster ichidagi pod ekani platforma hujjatida yozilgan; dars muhitida terminal klasterdan tashqarida boʻlgani uchun sinab boʻlmadi.]

## DNS nomlari {#dns}

Klaster DNS i har bir Service uchun yozuv yaratadi. Toʻliq nom shakli: `<service>.<namespace>.svc.<klaster-domeni>`; klaster domeni odatda `cluster.local`.

| Qayerdan | Qanday nom yetarli |
|---|---|
| Oʻsha namespace dagi poddan | `salom` |
| Boshqa namespace dagi poddan | `salom.dars` |
| Har qayerdan | `salom.dars.svc.cluster.local` |

Namespace koʻrsatilmagan nom faqat podning oʻz namespace idan qidiriladi.

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom.dars.svc.cluster.local/
salom, men salom-96f8ff45d-pv7ld
$ kubectl -n dars exec mijoz -- nslookup salom.dars.svc.cluster.local
Server:		10.96.0.10
Address:	10.96.0.10:53


Name:	salom.dars.svc.cluster.local
Address: 10.96.162.212

```

Nom Service ning `CLUSTER-IP` manziliga aylanadi, pod manziliga emas.

## kubectl expose {#expose}

Manifest yozmasdan ham Service yaratish mumkin. `kubectl expose` selector ni koʻrsatilgan resursdan (bu yerda Deployment dan) oladi:

```terminal
$ kubectl -n dars expose deployment salom --name=salom2 --port=80 --target-port=8080
service/salom2 exposed
$ kubectl -n dars get service salom2 -o jsonpath='{.spec.selector}{"\n"}'
{"app":"salom"}
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom2/
salom, men salom-96f8ff45d-pv7ld
```

`--name` berilmasa, Service nomi resurs nomi bilan bir xil boʻladi.

## Koʻp uchraydigan xatolar {#mistakes}

**`targetPort` konteyner portiga teng emas.** `targetPort` ni 80 ga oʻzgartirib koʻramiz (konteyner 8080 da tinglaydi):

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

Podlar topilgan, lekin `PORTS` ustunida 80 turibdi, u yerda esa hech kim tinglamaydi. Service obyekti mavjudligi ilova javob berayotganini anglatmaydi: har doim soʻrov yuborib tekshiring.

**Service portiga emas, konteyner portiga murojaat.** Service faqat `port` da tinglaydi:

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://salom:8080/
wget: download timed out
command terminated with exit code 1
```

**Selector hech bir podga mos kelmaydi.** Bunda `ENDPOINTS` boʻsh boʻladi; bu holatni 5-darsda batafsil koʻramiz.

> [!NOTE] Oʻzgarish darhol sezilmasligi mumkin
> Service yaratilgan yoki oʻzgartirilgandan soʻng tarmoq qoidalari yangilanishiga bir-ikki soniya ketishi mumkin. Dars muhitida oʻzgarishdan keyin darhol yuborilgan soʻrov baʼzan eski natijani qaytardi.

## Xulosa {#recap}

- Service podlar toʻplamiga barqaror nom va manzil beradi; podlarni selector (yorliq) orqali topadi.
- `port` — mijoz uchun, `targetPort` — konteyner tinglaydigan port.
- `kubectl get endpointslices -l kubernetes.io/service-name=NOM` Service aslida qayerga yuborayotganini koʻrsatadi.
- Klaster ichida Service nomi DNS orqali ishlaydi: `nom`, `nom.namespace` yoki toʻliq `nom.namespace.svc.cluster.local`.
- Yaratgandan keyin klaster ichidagi poddan soʻrov yuborib tekshiring.

::lab{id=k8s-service-expose}
