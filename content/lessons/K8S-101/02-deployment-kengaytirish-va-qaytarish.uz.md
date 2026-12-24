---
kind: lesson
course: K8S-101
module: 1
slug: deployment-kengaytirish-va-qaytarish
locale: uz
title: "Deployment: kengaytirish va yangilanishni qaytarish"
summary: "Deployment, ReplicaSet va pod orasidagi bogʻlanish, replikalar sonini oʻzgartirish, yangilanish (rollout) tarixi va muvaffaqiyatsiz yangilanishni kubectl rollout undo bilan qaytarish."
duration: 15m
level: 1
goals:
  - "Deployment, ReplicaSet va pod bir-biriga qanday bogʻlanganini tushuntirish"
  - "kubectl scale bilan replikalar sonini oʻzgartirish va natijani tekshirish"
  - "Qaysi oʻzgarish yangi reviziya yaratishini, qaysi biri yaratmasligini farqlash"
  - "kubectl rollout history va rollout undo bilan avvalgi reviziyaga qaytish"
  - "RollingUpdate va Recreate strategiyalarining farqini bilish"
sources:
  - {title: "Deployments", url: "https://kubernetes.io/docs/concepts/workloads/controllers/deployment/"}
  - {title: "kubectl scale", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_scale/"}
  - {title: "kubectl rollout history", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_rollout/kubectl_rollout_history/"}
  - {title: "kubectl rollout undo", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_rollout/kubectl_rollout_undo/"}
relatedLabs: [k8s-deployment-scale, k8s-rollout-undo]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Avval nimani bilish kerak {#prerequisites}

Pod nima ekanini, `kubectl get`, `kubectl logs` va yorliqlarni bilishingiz kerak (1-dars).

## Deployment, ReplicaSet, pod {#chain}

Podlar odatda qoʻlda yaratilmaydi. Siz **Deployment** da istalgan holatni yozasiz: qaysi image, nechta nusxa. Deployment kontrolleri haqiqiy holatni shu holatga keltiradi. U buni **ReplicaSet** orqali qiladi: ReplicaSet bir xil podlarning kerakli sonini ushlab turadi.

```yaml title="salom.yaml"
apiVersion: apps/v1
kind: Deployment
metadata:
  name: salom
spec:
  replicas: 1
  selector:
    matchLabels:
      app: salom
  template:
    metadata:
      labels:
        app: salom
    spec:
      containers:
        - name: web
          image: busybox:1.38
          command: ["sh", "-c", "mkdir -p /tmp/www && echo \"salom, men $(hostname)\" > /tmp/www/index.html && exec httpd -f -p 8080 -h /tmp/www"]
          ports:
            - containerPort: 8080
```

`spec.replicas` — nechta pod kerakligi (yozilmasa, 1). `spec.template` — pod andozasi. `spec.selector` — Deployment oʻz podlarini qaysi yorliq boʻyicha topishi.

```terminal
$ kubectl -n dars apply -f salom.yaml
deployment.apps/salom created
$ kubectl -n dars rollout status deployment salom --timeout=120s
deployment "salom" successfully rolled out
$ kubectl -n dars get deployment,replicaset,pod
NAME                    READY   UP-TO-DATE   AVAILABLE   AGE
deployment.apps/salom   1/1     1            1           1s

NAME                              DESIRED   CURRENT   READY   AGE
replicaset.apps/salom-96f8ff45d   1         1         1       1s

NAME                        READY   STATUS    RESTARTS   AGE
pod/salom-96f8ff45d-6nfqb   1/1     Running   0          1s
```

Nomlarga qarang: ReplicaSet nomi Deployment nomidan va pod andozasining xeshidan, pod nomi esa ReplicaSet nomidan yasalgan.

## Kengaytirish {#scale}

```terminal
$ kubectl -n dars scale deployment salom --replicas=3
deployment.apps/salom scaled
$ kubectl -n dars rollout status deployment salom --timeout=120s
deployment "salom" successfully rolled out
$ kubectl -n dars get deployment salom
NAME    READY   UP-TO-DATE   AVAILABLE   AGE
salom   3/3     3            3           2s
```

`READY 3/3` — soʻralgan uchta podning uchtasi tayyor. Xuddi shu ikki sonni API dan toʻgʻridan-toʻgʻri oʻqish mumkin: birinchisi siz soʻragan son, ikkinchisi tayyor podlar soni.

```terminal
$ kubectl -n dars get deployment salom -o jsonpath='{.spec.replicas} {.status.readyReplicas}{"\n"}'
3 3
```

`kubectl scale` oʻrniga manifestdagi `replicas` ni oʻzgartirib, `kubectl apply` qilish ham mumkin. Soʻralgan son darhol oʻzgaradi, tayyor podlar soni esa podlar ishga tushgach yetib oladi. Shuning uchun `kubectl rollout status` bilan kutish foydali.

Podlardan birini oʻchirsangiz, ReplicaSet oʻrniga yangisini yaratadi:

```terminal
$ kubectl -n dars delete pod salom-96f8ff45d-6nfqb
pod "salom-96f8ff45d-6nfqb" deleted from dars namespace
$ kubectl -n dars get pods -l app=salom
NAME                    READY   STATUS    RESTARTS   AGE
salom-96f8ff45d-ccqw9   1/1     Running   0          35s
salom-96f8ff45d-dcsf9   1/1     Running   0          35s
salom-96f8ff45d-m9hqb   1/1     Running   0          34s
```

## Yangilanish va reviziyalar {#rollout}

Yangilanish (rollout) faqat pod andozasi (`spec.template`) oʻzgarganda boshlanadi: masalan, image yoki muhit oʻzgaruvchisi almashganda. Replikalar sonini oʻzgartirish yangilanish emas. Har bir yangilanish yangi ReplicaSet va yangi **reviziya** yaratadi.

```terminal
$ kubectl -n dars set env deployment/salom RANG=yashil
deployment.apps/salom env updated
$ kubectl -n dars rollout status deployment salom --timeout=120s
…
deployment "salom" successfully rolled out
$ kubectl -n dars get replicaset
NAME               DESIRED   CURRENT   READY   AGE
salom-695949f788   3         3         3       37s
salom-96f8ff45d    0         0         0       73s
$ kubectl -n dars rollout history deployment salom
deployment.apps/salom 
REVISION  CHANGE-CAUSE
1         <none>
2         <none>

```

Eski ReplicaSet oʻchirilmadi, u 0 ta podga tushirildi. Avvalgi reviziyaning sozlamasi aynan shu ReplicaSet da saqlanadi; standart boʻyicha 10 ta eski ReplicaSet saqlab qolinadi (`spec.revisionHistoryLimit`). Biror reviziyaning ichini koʻrish uchun: `kubectl rollout history deployment salom --revision=2`.

## Buzilgan yangilanish {#broken}

Endi ataylab xato qilamiz: mavjud boʻlmagan image tegini beramiz.

```terminal
$ kubectl -n dars set image deployment/salom web=busybox:9.99-yoq
deployment.apps/salom image updated
$ kubectl -n dars rollout status deployment salom --timeout=25s
error: timed out waiting for the condition
$ kubectl -n dars get pods -l app=salom
NAME                     READY   STATUS         RESTARTS   AGE
salom-695949f788-g5gqb   1/1     Running        0          70s
salom-695949f788-j9xcr   1/1     Running        0          72s
salom-695949f788-p72tc   1/1     Running        0          71s
salom-797cb87959-ltbn6   0/1     ErrImagePull   0          35s
```

Yangilanish toʻxtab qoldi. Yangi pod image ni tortib ololmayapti (`ErrImagePull`, keyinroq `ImagePullBackOff`); sababini `kubectl describe pod` hodisalari aytadi. Eski podlar esa ishlab turibdi, chunki bu Deployment ning strategiyasi `RollingUpdate`.

| Strategiya | Qanday ishlaydi |
|---|---|
| `RollingUpdate` (standart) | eski podlar asta-sekin kamaytiriladi, yangilari koʻpaytiriladi; standart boʻyicha `maxUnavailable` va `maxSurge` 25% |
| `Recreate` | avval barcha mavjud podlar toʻxtatiladi, keyin yangilari yaratiladi |

> [!WARNING] Recreate va buzilgan versiya
> `Recreate` da yangi versiya ishga tushmasa, eski podlar allaqachon yoʻq boʻladi: ilova butunlay javob bermay qoladi. Strategiyani `kubectl get deployment NOM -o jsonpath='{.spec.strategy}'` bilan koʻring.

## Qaytarish {#undo}

```terminal
$ kubectl -n dars rollout undo deployment salom
Warning: …
deployment.apps/salom rolled back
$ kubectl -n dars rollout status deployment salom --timeout=120s
deployment "salom" successfully rolled out
$ kubectl -n dars rollout history deployment salom
deployment.apps/salom 
REVISION  CHANGE-CAUSE
1         <none>
3         <none>
4         <none>

$ kubectl -n dars get deployment salom -o jsonpath='{.spec.template.spec.containers[0].image}{"\n"}'
busybox:1.38
```

`rollout undo` bitta oldingi reviziyaga qaytaradi. Tarixga eʼtibor bering: 2-reviziya yoʻqoldi va 4 raqami bilan qaytib keldi — qaytarish ham yangi reviziya hisoblanadi. `Warning` satri Deployment `kubectl apply` bilan yaratilgani uchun chiqdi: qaytarish `last-applied-configuration` izohini yangilamaydi, shuning uchun keyingi `kubectl apply` kutilmagan natija berishi mumkin.

Aniq bir reviziyaga qaytish uchun `--to-revision` ishlatiladi:

```terminal
$ kubectl -n dars rollout undo deployment salom --to-revision=1
Warning: …
deployment.apps/salom rolled back
$ kubectl -n dars rollout status deployment salom --timeout=120s
deployment "salom" successfully rolled out
$ kubectl -n dars get replicaset
NAME               DESIRED   CURRENT   READY   AGE
salom-695949f788   0         0         0       110s
salom-797cb87959   0         0         0       73s
salom-96f8ff45d    3         3         3       2m26s
```

Eng birinchi ReplicaSet yana ishga tushdi.

## Koʻp uchraydigan xatolar {#mistakes}

- **Faqat soʻralgan songa qarash.** `spec.replicas` 3 boʻlishi hali uchta pod tayyor degani emas. `READY` ustunini yoki `status.readyReplicas` ni tekshiring.
- **Buzilgan yangilanishni 0 ga tushirib "tuzatish".** `--replicas=0` xatoni yashiradi, lekin ilova ham yoʻq boʻladi. Toʻgʻri yoʻl — ishlagan reviziyaga qaytish.
- **Qaysi reviziya ishlaganini bilmay qaytish.** Avval `rollout history --revision=N` bilan reviziya ichini koʻring.
- **ReplicaSet ni qoʻlda oʻzgartirish.** Deployment ga tegishli ReplicaSet larni Deployment boshqaradi; oʻzgarishni Deployment ga kiriting.

## Xulosa {#recap}

- Deployment → ReplicaSet → podlar; kerakli son `spec.replicas` da, tayyorlari `status.readyReplicas` da.
- `kubectl scale --replicas=N` sonni oʻzgartiradi va yangi reviziya yaratmaydi.
- Pod andozasidagi har bir oʻzgarish — yangi reviziya; tarix `kubectl rollout history` da.
- `kubectl rollout undo` oldingi reviziyaga, `--to-revision=N` aniq reviziyaga qaytaradi.
- `Recreate` strategiyasida buzilgan yangilanish ilovani toʻliq toʻxtatadi.

::lab{id=k8s-deployment-scale}

::lab{id=k8s-rollout-undo}
