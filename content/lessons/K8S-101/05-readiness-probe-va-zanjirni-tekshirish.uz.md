---
kind: lesson
course: K8S-101
module: 2
slug: readiness-probe-va-zanjirni-tekshirish
locale: uz
title: "Readiness probe va javob bermayotgan Service ni tekshirish"
summary: "Readiness probe nima qilishi va notoʻgʻri probe Service ni qanday toʻxtatib qoʻyishi; mijozdan ilovagacha boʻlgan zanjirni boʻgʻinma-boʻgʻin tekshirish tartibi."
duration: 18m
level: 2
goals:
  - "Readiness probe ning vazifasini va uning uch turini tushuntirish"
  - "Pod nega Ready emasligini kubectl describe hodisalaridan topish"
  - "Probe ni olib tashlamasdan tuzatish"
  - "Service javob bermaganda DNS, selector, port va ilovani ketma-ket tekshirish"
  - "wget xato xabariga qarab nosozlik qaysi boʻgʻinda ekanini taxmin qilish"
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
## Avval nimani bilish kerak {#prerequisites}

Service, selector, `port` va `targetPort`, EndpointSlice (3-dars), ConfigMap ni volume sifatida ulash (4-dars) hamda `kubectl describe` chiqishini oʻqish.

## Readiness probe nima {#probe}

Konteyner ishga tushgani ilova soʻrov qabul qilishga tayyor degani emas. **Readiness probe** konteyner qachon trafik qabul qila olishini aniqlaydi. Kubelet tekshiruvni konteynerning butun umri davomida takrorlab turadi. Tekshiruv muvaffaqiyatsiz boʻlsa, pod `Ready` boʻlmaydi va Service lar unga soʻrov yubormaydi. Konteyner esa qayta ishga tushirilmaydi (bu liveness probe ning ishi).

| Tur | Qachon muvaffaqiyatli |
|---|---|
| `httpGet` | HTTP javob kodi 200 dan 399 gacha |
| `tcpSocket` | koʻrsatilgan portga ulanish ochilsa |
| `exec` | konteyner ichidagi buyruq 0 kodi bilan tugasa |

| Maydon | Maʼnosi | Standart |
|---|---|---|
| `periodSeconds` | tekshiruvlar orasidagi vaqt | 10 |
| `timeoutSeconds` | bitta tekshiruv qancha kutadi | 1 |
| `failureThreshold` | ketma-ket nechta xatodan keyin muvaffaqiyatsiz hisoblanadi | 3 |
| `successThreshold` | ketma-ket nechta muvaffaqiyatdan keyin tayyor hisoblanadi | 1 |

## Amaliy misol: notoʻgʻri probe {#example}

`katalog` ilovasi 8080-portda tinglaydi (port nomi `http`), probe esa 8081-portni soʻraydi:

```yaml title="katalog.yaml (pod andozasidan parcha)"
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

Oldida `katalog` Service i turibdi (`port: 80`, `targetPort: http`). Yigirma soniyadan keyin:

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

`STATUS Running`, lekin `READY 0/1` va `RESTARTS 0`: konteyner ishlayapti, faqat tayyor deb hisoblanmayapti. Sabab pod hodisalarida:

```terminal
$ kubectl -n dars describe pod katalog-6949649f4-p7872 | grep -E 'Readiness|Ready '
    Readiness:      http-get http://:8081/ delay=0s timeout=1s period=5s #success=1 #failure=2
  Ready                       False 
  ContainersReady             False 
  Warning  Unhealthy  0s (x6 over 21s)  kubelet            spec.containers{web}: Readiness probe failed: Get "http://10.244.0.93:8081/": dial tcp 10.244.0.93:8081: connect: connection refused
```

Probe aniq nimani soʻragani (`http://…:8081/`) va nima javob olgani (`connection refused`) yozilgan. Endi ilova aslida nimaga javob berishini konteyner ichidan tekshiramiz:

```terminal
$ kubectl -n dars exec katalog-6949649f4-p7872 -- wget -qO- -T 3 http://localhost:8080/
katalog
$ kubectl -n dars exec katalog-6949649f4-p7872 -- wget -qO- -T 3 http://localhost:8081/
wget: can't connect to remote host (127.0.0.1): Connection refused
command terminated with exit code 1
```

Ilova sogʻlom, probe notoʻgʻri joyga qarayapti. EndpointSlice da podlarning manzili bor, lekin ular tayyor emas deb belgilangan; `kubectl describe service` da esa `Endpoints` boʻsh:

```terminal
$ kubectl -n dars get endpointslices -l kubernetes.io/service-name=katalog -o jsonpath='{range .items[*].endpoints[*]}{.addresses[0]} ready={.conditions.ready}{"\n"}{end}'
10.244.0.92 ready=false
10.244.0.93 ready=false
```

> [!WARNING] ENDPOINTS ustuniga ishonib qolmang
> `kubectl get endpointslices` ning `ENDPOINTS` ustuni tayyor boʻlmagan podlarning manzilini ham koʻrsatdi. Podlar tayyorligini `kubectl get pods` ning `READY` ustunidan yoki yuqoridagi `conditions.ready` dan biling.

Probe ni tuzatamiz: port raqami oʻrniga konteyner portining nomini yozamiz. Bu yerda JSON patch ishlatilgan; manifestni tahrirlab, `kubectl apply` qilish ham shu natijani beradi:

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

> [!WARNING] Probe ni olib tashlash yechim emas
> Probe oʻchirilsa, podlar `Ready` boʻladi, lekin klaster ilova haqiqatan javob berayotganini endi tekshirmaydi. Probe ni ilova rostdan javob beradigan tekshiruvga moslang.

## Zanjirni boʻgʻinma-boʻgʻin tekshirish {#chain}

Soʻrov yoʻli: mijoz → DNS nomi → Service → EndpointSlice → pod porti → ilova. Javob kelmasa, shu tartibda tekshiring:

| Savol | Buyruq |
|---|---|
| Service bormi, nomi ochiladimi? | `kubectl get service`, mijoz ichida `nslookup NOM.NAMESPACE.svc.cluster.local` |
| Selector podlarga mosmi? | `kubectl get service NOM -o wide`, `kubectl get pods --show-labels` |
| Podlar tayyormi? | `kubectl get pods` |
| `targetPort` konteyner portiga tengmi? | `kubectl describe service NOM`, pod andozasidagi `ports` |
| Pod oʻzi javob beradimi? | mijozdan `wget http://POD_IP:PORT/` yoki pod ichida `wget http://localhost:PORT/` |

Misol: `katalog` Service ining selectorida xato bor deb faraz qilaylik (`app=catalog`).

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

Nom ochilyapti (wget IP manzilni topdi), lekin `ENDPOINTS` boʻsh: selector `app=catalog`, podlarda esa `app=katalog`. Podga toʻgʻridan-toʻgʻri murojaat qilsak, u javob beradi — demak, nosozlik Service da:

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://10.244.0.96:8080/
katalog
$ kubectl -n dars patch service katalog --type merge -p '{"spec":{"selector":{"app":"katalog"}}}'
service/katalog patched
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://katalog/
katalog
```

Bitta nosozlikni tuzatgach, tekshiruvni boshidan takrorlang: nosozliklar bir nechta boʻlishi mumkin.

## Xato xabari nimani aytadi {#symptoms}

Bu jadvaldagi xabarlar shu va 3-darsdagi misollarda olingan:

| `wget` javobi | Qayerga qarash kerak |
|---|---|
| `bad address 'NOM'` | bunday Service yoʻq yoki nom/namespace notoʻgʻri |
| `Connection refused` (Service IP si bilan) | tayyor endpoint yoʻq (selector, readiness) yoki `targetPort` notoʻgʻri |
| `download timed out` | Service da bunday `port` yoʻq |
| `server returned error: HTTP/1.1 404 Not Found` | soʻrov ilovagacha yetdi, lekin ilovada bunday sahifa (fayl) yoʻq |

Oxirgi holatda tarmoq joyida: ilova nimani berishini pod ichidan koʻring (masalan, `kubectl exec POD -- ls KATALOG`) va fayllar ilova kutgan nom bilan turganini tekshiring.

```terminal
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://katalog/yoq.html
wget: server returned error: HTTP/1.1 404 Not Found
command terminated with exit code 1
```

## Koʻp uchraydigan xatolar {#mistakes}

- **Bitta nosozlikni topib toʻxtash.** Har tuzatishdan keyin mijozdan qayta soʻrov yuboring.
- **Faqat Service ga qarash.** Service toʻgʻri boʻlsa ham, podlar tayyor boʻlmasa yoki ilova sahifani topa olmasa, javob kelmaydi.
- **Probe ni oʻchirib qoʻyish** yoki uni ilova javob bermaydigan yoʻl/portga qoʻyish.
- **Pod andozasini oʻzgartirib, kutmaslik.** Oʻzgarish yangi podlar bilan kuchga kiradi: `kubectl rollout status` ni kuting.

## Xulosa {#recap}

- Readiness probe pod trafik olishga tayyorligini belgilaydi; muvaffaqiyatsiz boʻlsa, pod ishlaydi, lekin Service undan foydalanmaydi.
- Sabab `kubectl describe pod` hodisalarida: probe nimani soʻragani va nima javob olgani.
- Zanjir: DNS → Service → selector/EndpointSlice → `targetPort` → ilova. Har boʻgʻinni alohida tekshiring.
- `wget` xabari boʻgʻinni koʻrsatadi: `bad address`, `Connection refused`, `timed out`, `404`.

::lab{id=k8s-readiness-probe}

::lab{id=k8s-broken-chain}
