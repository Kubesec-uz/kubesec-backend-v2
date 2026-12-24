---
kind: lesson
course: K8S-101
module: 1
slug: pod-loglari-va-yorliqlar
locale: uz
title: "Pod, uning loglari va yorliqlar"
summary: "Pod nima ekani, kubectl logs bilan konteyner yozgan satrlarni oʻqish va kubectl label bilan obyektga yorliq qoʻshish, oʻzgartirish hamda olib tashlash."
duration: 12m
level: 1
goals:
  - "Pod nima ekanini va uning holatini kubectl get chiqishidan oʻqishni bilish"
  - "kubectl logs bilan pod loglarini toʻliq, oxirgi satrlari yoki yorliq boʻyicha oʻqish"
  - "Loglardan kerakli satrni grep yordamida ajratib olish"
  - "kubectl label bilan yorliq qoʻshish, almashtirish va olib tashlash"
  - "Yorliq boʻyicha obyektlarni tanlash (-l)"
sources:
  - {title: "Pods", url: "https://kubernetes.io/docs/concepts/workloads/pods/"}
  - {title: "Logging Architecture", url: "https://kubernetes.io/docs/concepts/cluster-administration/logging/"}
  - {title: "kubectl logs", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_logs/"}
  - {title: "Labels and Selectors", url: "https://kubernetes.io/docs/concepts/overview/working-with-objects/labels/"}
  - {title: "kubectl label", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_label/"}
relatedLabs: [k8s-pod-logs]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Avval nimani bilish kerak {#prerequisites}

Terminalda buyruq yozishni va YAML faylini oʻqishni bilsangiz, yetarli. Konteyner nima ekani haqida umumiy tasavvur ham kerak: bu bitta image dan ishga tushgan, ajratilgan jarayon.

## Pod nima {#pod}

Kubernetes konteynerni yakka holda emas, **pod** ichida ishga tushiradi. Hujjatlarga koʻra, pod Kubernetes da yaratish va boshqarish mumkin boʻlgan eng kichik birlik: u bitta yoki bir nechta konteynerdan iborat boʻlib, ular saqlash va tarmoq resurslarini boʻlishadi.

Har bir pod biror **namespace** ichida turadi. `kubectl` da namespace `-n` bilan koʻrsatiladi; koʻrsatilmasa, buyruq `default` namespace ga qaraydi. Bu darsdagi barcha misollar `dars` namespace ida bajarilgan.

## Loglar qayerdan keladi {#logs}

Konteyner ichidagi dastur standart chiqish (`stdout`) va xatolar oqimiga (`stderr`) yozgan hamma narsani konteyner runtime ushlab oladi. `kubectl logs` shu yozuvlarni koʻrsatadi. Demak, dastur faylga yozsa, `kubectl logs` uni koʻrmaydi.

| Buyruq | Nima qiladi |
|---|---|
| `kubectl logs POD` | podning barcha loglari |
| `kubectl logs POD --tail=N` | faqat oxirgi N satr |
| `kubectl logs POD -f` | loglarni uzluksiz kuzatish (toʻxtatish: Ctrl+C) |
| `kubectl logs POD -c KONTEYNER` | pod ichidagi aniq bir konteyner |
| `kubectl logs POD --previous` | konteynerning avvalgi (qayta ishga tushishdan oldingi) nusxasi |
| `kubectl logs -l KALIT=QIYMAT` | yorligʻi mos kelgan podlar |

> [!NOTE] Yorliq bilan chaqirganda
> Pod nomi berilganda `--tail` ning standart qiymati `-1`, yaʼni barcha satrlar. `-l` bilan tanlaganda esa standart boʻyicha faqat oxirgi 10 satr chiqadi. Hammasini koʻrish uchun `--tail=-1` qoʻshing.

## Yorliqlar {#labels}

**Yorliq** (label) obyektga biriktirilgan `kalit=qiymat` juftligi. Yorliqlar obyektlarni tartibga solish va ularning bir qismini tanlash uchun ishlatiladi. Nomdan farqli ravishda yorliq yagona boʻlishi shart emas: bir xil yorliq koʻp obyektda turishi mumkin. Keyingi darslarda koʻrasiz: Deployment ham, Service ham oʻz podlarini aynan yorliq orqali topadi.

Kalit ham, qiymat ham harf yoki raqam bilan boshlanadi, ichida harf, raqam, `-`, `_` va `.` boʻlishi mumkin, uzunligi 63 belgidan oshmaydi.

| Buyruq | Nima qiladi |
|---|---|
| `kubectl label pod POD kalit=qiymat` | yorliq qoʻshadi |
| `kubectl label pod POD kalit=yangi --overwrite` | mavjud yorliq qiymatini almashtiradi |
| `kubectl label pod POD kalit-` | yorliqni olib tashlaydi (oxirida minus) |
| `kubectl get pods --show-labels` | yorliqlarni koʻrsatadi |
| `kubectl get pods -l kalit=qiymat` | faqat mos podlarni tanlaydi |

## Amaliy misol {#example}

`hisobchi` nomli pod ishga tushganda bir necha satr yozadi va keyin uxlab qoladi:

```yaml title="hisobchi.yaml"
apiVersion: v1
kind: Pod
metadata:
  name: hisobchi
  labels:
    app: hisobchi
spec:
  containers:
    - name: hisobchi
      image: busybox:1.38
      command: ["sh", "-c", "echo 'hisobchi ishga tushdi'; i=1; while [ $i -le 5 ]; do echo \"qadam $i\"; i=$((i+1)); done; echo 'hisob tugadi'; exec sleep 86400"]
```

> [!NOTE] Image nomi
> Lab muhitida internet yoʻq, imagelar ichki registry dan olinadi; lab tayyorlab bergan obyektlarda image nomi shu registry manzili bilan uzunroq yozilgan boʻladi. [TEKSHIRISH: qisqa `busybox:1.38` nomi lab ichida ham ishlashi lab topshirigʻi matnidan olingan; dars buyruqlari `docker.io` dan olingan image bilan tekshirildi.]

> [!NOTE] Sizda chiqish biroz boshqacha boʻladi
> Bu kursdagi chiqishlarda pod nomlarining oxiri, IP manzillar, `AGE` va vaqtlar dars muhitidan olingan; sizda ular boshqacha boʻladi. [TEKSHIRISH: lab klasteri (Kubernetes v1.36.8) dagi aniq qiymatlar va xabar matnlari dars muhitida (v1.36.4) koʻrilmadi.]

Podni yaratamiz va tayyor boʻlishini kutamiz:

```terminal
$ kubectl -n dars apply -f hisobchi.yaml
pod/hisobchi created
$ kubectl -n dars wait pod/hisobchi --for=condition=Ready --timeout=120s
pod/hisobchi condition met
$ kubectl -n dars get pods
NAME       READY   STATUS    RESTARTS   AGE
hisobchi   1/1     Running   0          2s
```

`READY 1/1` — poddagi bitta konteynerning bittasi tayyor; `STATUS Running` — pod ishlayapti. Endi loglarni oʻqiymiz:

```terminal
$ kubectl -n dars logs hisobchi
hisobchi ishga tushdi
qadam 1
qadam 2
qadam 3
qadam 4
qadam 5
hisob tugadi
$ kubectl -n dars logs hisobchi --tail=2
qadam 5
hisob tugadi
$ kubectl -n dars logs -l app=hisobchi --tail=-1
hisobchi ishga tushdi
qadam 1
…
hisob tugadi
```

Log uzun boʻlsa, kerakli satrni `grep` bilan ajratib oling:

```terminal
$ kubectl -n dars logs hisobchi | grep 'qadam 3'
qadam 3
```

Endi yorliqlar. Podda hozir bitta yorliq bor; ikkinchisini qoʻshamiz:

```terminal
$ kubectl -n dars get pods --show-labels
NAME       READY   STATUS    RESTARTS   AGE   LABELS
hisobchi   1/1     Running   0          2s    app=hisobchi
$ kubectl -n dars label pod hisobchi muhit=sinov
pod/hisobchi labeled
$ kubectl -n dars get pods --show-labels
NAME       READY   STATUS    RESTARTS   AGE   LABELS
hisobchi   1/1     Running   0          3s    app=hisobchi,muhit=sinov
```

Mavjud yorliqni oddiy buyruq bilan almashtirib boʻlmaydi, `--overwrite` kerak:

```terminal
$ kubectl -n dars label pod hisobchi muhit=ishlab-chiqarish
error: 'muhit' already has a value (sinov), and --overwrite is false
$ kubectl -n dars label pod hisobchi muhit=ishlab-chiqarish --overwrite
pod/hisobchi labeled
$ kubectl -n dars get pods -l muhit=ishlab-chiqarish
NAME       READY   STATUS    RESTARTS   AGE
hisobchi   1/1     Running   0          3s
$ kubectl -n dars get pods -l muhit=sinov
No resources found in dars namespace.
```

Bitta yorliq qiymatini tekshirish va yorliqni olib tashlash:

```terminal
$ kubectl -n dars get pod hisobchi -o jsonpath='{.metadata.labels.muhit}{"\n"}'
ishlab-chiqarish
$ kubectl -n dars label pod hisobchi muhit-
pod/hisobchi unlabeled
```

## Koʻp uchraydigan xatolar {#mistakes}

**Namespace unutilgan.** `-n` yozilmasa, `kubectl` podni `default` dan qidiradi:

```terminal
$ kubectl logs hisobchi
error: error from server (NotFound): pods "hisobchi" not found in namespace "default"
```

**Yorliq qiymati taxminan toʻgʻri.** Yorliq qiymati oddiy matn va aynan solishtiriladi: `yes` bilan `true` yoki `sinov` bilan `Sinov` — boshqa-boshqa qiymatlar. Topshiriqda qanday yozilgan boʻlsa, shunday yozing.

**Manifestda qoʻshtirnoqsiz `yes` yoki `true`.** YAML bunday soʻzlarni mantiqiy qiymat deb oʻqiydi, yorliq qiymati esa matn boʻlishi shart. `labels` ichida `tekshirildi: yes` deb yozilgan manifest rad etiladi:

```terminal
$ kubectl apply --dry-run=server -f p.yaml
error: unable to decode "p.yaml": json: cannot unmarshal bool into Go struct field ObjectMeta.metadata.labels of type string
```

Manifestda bunday qiymatni qoʻshtirnoqqa oling: `tekshirildi: "yes"`. `kubectl label` buyrugʻida bu muammo yoʻq, u qiymatni doim matn sifatida yuboradi.

**`--previous` har doim ham ishlamaydi.** Konteyner hali qayta ishga tushmagan boʻlsa, avvalgi nusxa yoʻq:

```terminal
$ kubectl -n dars logs hisobchi --previous
Error from server (BadRequest): previous terminated container "hisobchi" in pod "hisobchi" not found
```

## Xulosa {#recap}

- Pod — Kubernetes dagi eng kichik ishga tushiriladigan birlik; u doim biror namespace da turadi.
- `kubectl logs` konteyner `stdout` va `stderr` ga yozgan satrlarni koʻrsatadi; `--tail`, `-f`, `--previous` va `-l` bilan aniqlashtiriladi.
- Yorliq — `kalit=qiymat`; `kubectl label` bilan qoʻshiladi, `--overwrite` bilan almashtiriladi, `kalit-` bilan olib tashlanadi.
- `-l kalit=qiymat` yorliq boʻyicha tanlaydi; qiymat aynan mos kelishi kerak.

Endi shu koʻnikmalarni labda sinab koʻring:

::lab{id=k8s-pod-logs}
