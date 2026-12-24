---
kind: lesson
course: K8S-101
module: 3
slug: cronjob-va-statefulset
locale: uz
title: "CronJob va StatefulSet: jadval boʻyicha ishlar va barqaror nomli podlar"
summary: "CronJob jadvali, suspend va Job tarixi; StatefulSet, headless Service va har bir replikaning oʻz DNS nomi."
duration: 20m
level: 2
goals:
  - "CronJob jadvalining besh maydonini oʻqish va yozish"
  - "CronJob nega ishlamayotganini kubectl get cronjob ustunlaridan va Job podidan aniqlash"
  - "CronJob ni toʻxtatib qoʻyish, davom ettirish va qoʻlda bir marta ishga tushirish"
  - "StatefulSet Deployment dan nimasi bilan farq qilishini tushuntirish"
  - "Headless Service yozish va replikaga uning DNS nomi orqali murojaat qilish"
sources:
  - {title: "CronJob", url: "https://kubernetes.io/docs/concepts/workloads/controllers/cron-jobs/"}
  - {title: "StatefulSets", url: "https://kubernetes.io/docs/concepts/workloads/controllers/statefulset/"}
  - {title: "Service (Headless Services)", url: "https://kubernetes.io/docs/concepts/services-networking/service/"}
  - {title: "DNS for Services and Pods", url: "https://kubernetes.io/docs/concepts/services-networking/dns-pod-service/"}
relatedLabs: [k8s-cronjob-schedule, k8s-statefulset-headless]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Avval nimani bilish kerak {#prerequisites}

Pod loglari (1-dars), Deployment (2-dars), Service va DNS nomlari (3-dars), ConfigMap ni volume sifatida ulash (4-dars).

## CronJob: jadval boʻyicha Job {#cronjob}

**Job** — bir martalik ish: uning podi ishini bajarib, tugaydi. **CronJob** takrorlanuvchi jadval boʻyicha shunday Job lar yaratadi. Jadval `spec.schedule` da besh maydon bilan yoziladi:

```text
┌───────────── daqiqa (0 - 59)
│ ┌───────────── soat (0 - 23)
│ │ ┌───────────── oy kuni (1 - 31)
│ │ │ ┌───────────── oy (1 - 12)
│ │ │ │ ┌───────────── hafta kuni (0 - 6, yakshanbadan shanbagacha)
│ │ │ │ │
* * * * *
```

| Jadval | Maʼnosi |
|---|---|
| `0 3 * * 1` | har dushanba soat 03:00 da |
| `*/2 * * * *` | har ikki daqiqada |
| `@hourly` | har soat boshida |
| `@daily` | har kuni yarim tunda |

`*` — "har qanday qiymat", `*/N` — "har N-chisi". Vaqt mintaqasi koʻrsatilmagan boʻlsa, jadval kube-controller-manager ning mahalliy vaqti boʻyicha oʻqiladi.

```yaml title="eslatma.yaml"
apiVersion: batch/v1
kind: CronJob
metadata:
  name: eslatma
spec:
  schedule: "*/2 * * * *"
  jobTemplate:
    spec:
      template:
        spec:
          restartPolicy: Never
          containers:
            - name: eslatma
              image: busybox:1.38
              command: ["sh", "-c", "echo eslatma yuborildi"]
```

`jobTemplate` — yaratiladigan Job larning andozasi, uning ichidagi `template` esa pod andozasi.

```terminal
$ kubectl -n dars apply -f eslatma.yaml
cronjob.batch/eslatma created
$ kubectl -n dars get cronjob eslatma
NAME      SCHEDULE      TIMEZONE   SUSPEND   ACTIVE   LAST SCHEDULE   AGE
eslatma   */2 * * * *   <none>     False     0        <none>          0s
```

`LAST SCHEDULE <none>` — hali bir marta ham ishga tushmagan. Juft daqiqa kelishini kutamiz (bu misolda 78 soniya oʻtdi):

```terminal
$ kubectl -n dars get cronjob eslatma
NAME      SCHEDULE      TIMEZONE   SUSPEND   ACTIVE   LAST SCHEDULE   AGE
eslatma   */2 * * * *   <none>     False     0        4s              78s
$ kubectl -n dars get jobs
NAME               STATUS     COMPLETIONS   DURATION   AGE
eslatma-29967418   Complete   1/1           3s         4s
$ kubectl -n dars logs job/eslatma-29967418
eslatma yuborildi
$ kubectl -n dars get cronjob eslatma -o jsonpath='{.status.lastScheduleTime} {.status.lastSuccessfulTime}{"\n"}'
2026-12-23T16:58:00Z 2026-12-23T16:58:03Z
```

`status.lastScheduleTime` — oxirgi marta qachon ishga tushirilgani, `status.lastSuccessfulTime` — oxirgi marta qachon muvaffaqiyatli tugagani. Ikkinchisi boʻsh boʻlsa, birorta ish ham muvaffaqiyatli tugamagan.

## Toʻxtatish va qoʻlda ishga tushirish {#suspend}

`spec.suspend: true` keyingi ishga tushirishlarni toʻxtatadi (boshlangan Job larga tegmaydi). Standart qiymat — `false`.

```terminal
$ kubectl -n dars patch cronjob eslatma -p '{"spec":{"suspend":true}}'
cronjob.batch/eslatma patched
$ kubectl -n dars get cronjob eslatma
NAME      SCHEDULE      TIMEZONE   SUSPEND   ACTIVE   LAST SCHEDULE   AGE
eslatma   */2 * * * *   <none>     True      0        5s              79s
```

Jadvalni kutmasdan andozani sinash uchun CronJob dan qoʻlda Job yaratish mumkin (toʻxtatilgan CronJob da ham ishladi):

```terminal
$ kubectl -n dars create job eslatma-qolda --from=cronjob/eslatma
job.batch/eslatma-qolda created
$ kubectl -n dars wait job/eslatma-qolda --for=condition=Complete --timeout=90s
job.batch/eslatma-qolda condition met
```

Bir nechta maydonni bitta patch bilan oʻzgartirsa boʻladi. API server jadval sintaksisini tekshiradi:

```terminal
$ kubectl -n dars patch cronjob eslatma -p '{"spec":{"schedule":"*/5 * * * *","suspend":false}}'
cronjob.batch/eslatma patched
$ kubectl -n dars patch cronjob eslatma -p '{"spec":{"schedule":"61 * * * *"}}'
The CronJob "eslatma" is invalid: spec.schedule: Invalid value: "61 * * * *": end of range (61) above maximum (59): 61
```

CronJob ga kiritilgan oʻzgarish faqat keyin yaratiladigan Job larga taʼsir qiladi.

> [!WARNING] CronJob ishlamasa, uch joyga qarang
> 1. `SUSPEND` ustuni `True` emasmi? 2. `SCHEDULE` rostdan ham keladigan vaqtni bildiradimi? Sintaksisi toʻgʻri jadval ham taqvimda yoʻq sanani koʻrsatishi mumkin: har bir maydonni yuqoridagi sxema bilan solishtiring. 3. Job yaratilgan, lekin tugamayaptimi? `kubectl get pods` va `kubectl describe pod` ga qarang: masalan, mavjud boʻlmagan image da 2-darsdagi `ErrImagePull` chiqadi. Image ni `kubectl set image cronjob/NOM KONTEYNER=IMAGE` yoki patch bilan almashtiring. [TEKSHIRISH: `kubectl set image` ning CronJob bilan ishlashi dars muhitida sinalmadi; patch bilan maydon oʻzgartirish sinaldi.]

## StatefulSet: har bir podning oʻz nomi {#statefulset}

Deployment podlari bir-birining oʻrnini bosa oladi va nomlari tasodifiy. **StatefulSet** esa har bir podga barqaror shaxsiyat beradi: podlar bir xil andozadan yaratiladi, lekin oʻrin almasha olmaydi.

- Pod nomi: `<statefulset nomi>-<tartib raqami>`, raqamlar 0 dan boshlanadi (`kv-0`, `kv-1`).
- Standart boʻyicha podlar tartib bilan yaratiladi (0, keyin 1, …): navbatdagisi oldingisi `Running` va `Ready` boʻlgach boshlanadi. Oʻchirish teskari tartibda.
- Podlarning tarmoq nomi uchun **headless Service** kerak va uni oʻzingiz yaratasiz. StatefulSet uni `spec.serviceName` orqali koʻrsatadi.

**Headless Service** — `clusterIP: None` yozilgan Service. Unga klaster IP si ajratilmaydi va soʻrovlar taqsimlanmaydi; DNS esa Service nomiga toʻgʻridan-toʻgʻri podlarning manzillarini qaytaradi. Har bir pod quyidagi nomni oladi:

```text
<pod nomi>.<service nomi>.<namespace>.svc.cluster.local
```

```yaml title="kv.yaml"
apiVersion: v1
kind: Service
metadata:
  name: kv
spec:
  clusterIP: None
  selector:
    app: kv
  ports:
    - name: http
      port: 8080
---
apiVersion: apps/v1
kind: StatefulSet
metadata:
  name: kv
spec:
  serviceName: kv
  replicas: 2
  selector:
    matchLabels:
      app: kv
  template:
    metadata:
      labels:
        app: kv
    spec:
      containers:
        - name: kv
          image: busybox:1.38
          command: ["sh", "-c", "mkdir -p /tmp/www && echo \"men $(hostname)\" > /tmp/www/index.html && exec httpd -f -p 8080 -h /tmp/www"]
          ports:
            - name: http
              containerPort: 8080
```

Uch narsa bir-biriga mos kelishi kerak: Service ning `selector` i va pod andozasining yorligʻi; `serviceName` va Service nomi; Service porti va konteyner porti.

```terminal
$ kubectl -n dars apply -f kv.yaml
service/kv created
statefulset.apps/kv created
$ kubectl -n dars rollout status statefulset kv --timeout=150s
Waiting for 2 pods to be ready...
Waiting for 1 pods to be ready...
Waiting for 1 pods to be ready...
partitioned roll out complete: 2 new pods have been updated...
$ kubectl -n dars get statefulset kv
NAME   READY   AGE
kv     2/2     1s
$ kubectl -n dars get service kv
NAME   TYPE        CLUSTER-IP   EXTERNAL-IP   PORT(S)    AGE
kv     ClusterIP   None         <none>        8080/TCP   1s
```

Endi `mijoz` podidan (3-darsdagidek) nomlarni tekshiramiz. Service nomi ikkala podning manzilini, pod nomi esa bitta podnikini qaytaradi:

```terminal
$ kubectl -n dars exec mijoz -- nslookup kv.dars.svc.cluster.local
Server:		10.96.0.10
Address:	10.96.0.10:53


Name:	kv.dars.svc.cluster.local
Address: 10.244.0.106
Name:	kv.dars.svc.cluster.local
Address: 10.244.0.105

$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://kv-0.kv:8080/
men kv-0
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://kv-1.kv.dars.svc.cluster.local:8080/
men kv-1
```

Podni oʻchirsak, u oʻsha nom bilan qaytadi; IP manzili oʻzgaradi (10.244.0.105 edi), nom esa ishlayveradi:

```terminal
$ kubectl -n dars delete pod kv-0
pod "kv-0" deleted from dars namespace
$ kubectl -n dars get pods -l app=kv -o wide
NAME   READY   STATUS    RESTARTS   AGE   IP             …
kv-0   1/1     Running   0          0s    10.244.0.107   …
kv-1   1/1     Running   0          37s   10.244.0.106   …
$ kubectl -n dars exec mijoz -- wget -qO- -T 3 http://kv-0.kv:8080/
men kv-0
```

> [!NOTE] Nom darhol ochilmasligi mumkin
> Hujjatlarga koʻra, yangi podning DNS nomi darhol ochilmasligi mumkin: pod yaratilishidan oldin yuborilgan muvaffaqiyatsiz soʻrov natijasi bir necha soniya keshda turadi. Bir oz kutib, qayta urining.

## Koʻp uchraydigan xatolar {#mistakes}

- **CronJob ni oʻchirib, qaytadan yaratish.** Odatda shart emas: `suspend`, `schedule` va image — hammasi mavjud obyektda oʻzgartiriladi.
- **Faqat jadvalni tuzatish.** Job podi ishga tusha olmasa, `lastSuccessfulTime` baribir boʻsh qoladi.
- **Service da `clusterIP: None` unutilgan.** U holda Service oddiy `ClusterIP` boʻladi va headless emas. `kubectl get service` ning `CLUSTER-IP` ustunida `None` turishi kerak. `clusterIP` ni mavjud Service da oʻzgartirib boʻlmaydi: Service ni oʻchirib, qayta yarating.
- **`serviceName` Service nomiga teng emas** yoki selector pod yorligʻiga mos emas. Pod DNS nomi `serviceName` da koʻrsatilgan Service orqali beriladi, shuning uchun bu ikki moslikni tekshiring. [TEKSHIRISH: bu ikki xato holatidagi aniq DNS javobi dars muhitida sinalmadi.]

## Xulosa {#recap}

- CronJob = jadval (`schedule`) + Job andozasi (`jobTemplate`); `suspend: true` uni toʻxtatib turadi.
- `kubectl get cronjob` dagi `SUSPEND` va `LAST SCHEDULE`, `status.lastSuccessfulTime` va Job podining holati — tashxisning uch tayanchi.
- StatefulSet podlari `nom-0`, `nom-1`, … deb ataladi va tartib bilan yaratiladi.
- Headless Service (`clusterIP: None`) + `serviceName` har bir podga `pod.service.namespace.svc.cluster.local` nomini beradi.

::lab{id=k8s-cronjob-schedule}

::lab{id=k8s-statefulset-headless}
