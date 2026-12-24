---
kind: lesson
course: K8S-101
module: 2
slug: configmap
locale: uz
title: "ConfigMap: sozlamani imagedan ajratish"
summary: "ConfigMap ni literal qiymatdan va fayldan yaratish, uni podga muhit oʻzgaruvchisi yoki fayl sifatida berish hamda yoʻq ConfigMap tufayli ishga tushmayotgan podni tashxislash."
duration: 15m
level: 1
goals:
  - "ConfigMap nima uchun kerakligini va unda nimani saqlab boʻlmasligini tushuntirish"
  - "kubectl create configmap bilan literal qiymatdan va fayldan ConfigMap yaratish, kalit nomini boshqarish"
  - "ConfigMap kalitini konteynerga muhit oʻzgaruvchisi sifatida berish"
  - "ConfigMap ni volume sifatida ulab, kalitlarni fayl koʻrinishida olish"
  - "CreateContainerConfigError holatidagi podning sababini topish"
sources:
  - {title: "ConfigMaps", url: "https://kubernetes.io/docs/concepts/configuration/configmap/"}
  - {title: "Configure a Pod to Use a ConfigMap", url: "https://kubernetes.io/docs/tasks/configure-pod-container/configure-pod-configmap/"}
relatedLabs: [k8s-configmap-env]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Avval nimani bilish kerak {#prerequisites}

Deployment va pod holatini `kubectl get` hamda `kubectl describe` bilan koʻrishni, `kubectl rollout status` ni bilishingiz kerak (2-dars). Muhit oʻzgaruvchisi (environment variable) nima ekanini ham eslang.

## ConfigMap nima {#what}

Bitta image ni turli muhitda turli sozlama bilan ishlatish uchun sozlamani image ichiga yozmaslik kerak. **ConfigMap** — maxfiy boʻlmagan maʼlumotni `kalit: qiymat` juftliklari sifatida saqlaydigan API obyekti. Pod undan uch xil foydalanishi mumkin: muhit oʻzgaruvchisi, buyruq argumenti yoki volume ichidagi fayl sifatida.

Esda tuting:

- ConfigMap va undan foydalanadigan pod **bitta namespace** da boʻlishi shart.
- ConfigMap dagi maʼlumot 1 MiB dan oshmasligi kerak.
- Kalit nomida faqat harf, raqam, `-`, `_` va `.` boʻlishi mumkin.

> [!SECURITY] Maxfiy maʼlumot uchun emas
> ConfigMap maxfiylikni ham, shifrlashni ham taʼminlamaydi. Parol, token va kalitlar uchun Secret ishlatiladi.

## ConfigMap yaratish {#create}

| Usul | Buyruq | Kalit nomi |
|---|---|---|
| Literal qiymat | `--from-literal=kalit=qiymat` | oʻzingiz yozasiz |
| Fayl | `--from-file=fayl.txt` | fayl nomi (`fayl.txt`) |
| Fayl, oʻz kalitingiz bilan | `--from-file=kalit=fayl.txt` | oʻzingiz yozasiz |

Ikkinchi va uchinchi qator orasidagi farq muhim. Fayldan yaratganda kalit standart boʻyicha fayl nomiga teng boʻladi, qiymat esa fayl mazmuni:

```terminal
$ echo 'Xush kelibsiz!' > tabrik.txt
$ kubectl -n dars create configmap sinov --from-file=tabrik.txt
configmap/sinov created
$ kubectl -n dars get configmap sinov -o jsonpath='{.data}{"\n"}'
{"tabrik.txt":"Xush kelibsiz!\n"}
$ kubectl -n dars create configmap sinov2 --from-file=matn=tabrik.txt
configmap/sinov2 created
$ kubectl -n dars get configmap sinov2 -o jsonpath='{.data}{"\n"}'
{"matn":"Xush kelibsiz!\n"}
```

Fayl oxiridagi yangi satr belgisi (`\n`) ham qiymatga kiradi.

## Muhit oʻzgaruvchisi sifatida {#env}

`xabar` Deploymenti `XABAR` oʻzgaruvchisini `xabar-sozlama` ConfigMap ining `matn` kalitidan oladi va uni logga yozadi:

```yaml title="xabar.yaml"
apiVersion: apps/v1
kind: Deployment
metadata:
  name: xabar
spec:
  replicas: 1
  selector:
    matchLabels:
      app: xabar
  template:
    metadata:
      labels:
        app: xabar
    spec:
      containers:
        - name: xabar
          image: busybox:1.38
          command: ["sh", "-c", "echo \"xabar: $XABAR\"; exec sleep 86400"]
          env:
            - name: XABAR
              valueFrom:
                configMapKeyRef:
                  name: xabar-sozlama
                  key: matn
```

ConfigMap hali yoʻq. Deployment ni baribir qoʻllaymiz va nima boʻlishini koʻramiz:

```terminal
$ kubectl -n dars apply -f xabar.yaml
deployment.apps/xabar created
$ kubectl -n dars get pods
NAME                     READY   STATUS                       RESTARTS   AGE
xabar-7cf9858c94-lk29w   0/1     CreateContainerConfigError   0          6s
```

`CreateContainerConfigError` — kubelet konteyner sozlamasini yigʻa olmadi. Sabab pod hodisalarining (events) oxirida yozilgan:

```terminal
$ kubectl -n dars describe pod xabar-7cf9858c94-lk29w | tail -n 1
  Warning  Failed     6s (x2 over 6s)  kubelet            spec.containers{xabar}: Error: configmap "xabar-sozlama" not found
```

Hujjatlarda ham shunday deyilgan: mavjud boʻlmagan ConfigMap ga (yoki unda yoʻq kalitga) murojaat qilgan pod ishga tushmaydi, agar murojaat `optional` deb belgilanmagan boʻlsa. ConfigMap ni yaratamiz:

```terminal
$ kubectl -n dars create configmap xabar-sozlama --from-literal=matn='Assalomu alaykum'
configmap/xabar-sozlama created
$ kubectl -n dars rollout status deployment xabar --timeout=150s
Waiting for deployment "xabar" rollout to finish: 0 of 1 updated replicas are available...
deployment "xabar" successfully rolled out
$ kubectl -n dars get pods
NAME                     READY   STATUS    RESTARTS   AGE
xabar-7cf9858c94-lk29w   1/1     Running   0          14s
$ kubectl -n dars logs deployment/xabar
xabar: Assalomu alaykum
```

Pod nomi oʻzgarmadi: kubelet oʻsha podni qayta-qayta ishga tushirishga urinib turgan edi va ConfigMap paydo boʻlgach, uddaladi. Urinishlar orasida tanaffus boʻladi, shuning uchun bir necha soniya kutishga toʻgʻri keladi.

## Qiymat oʻzgarsa {#update}

ConfigMap dagi qiymatni almashtiramiz va ishlab turgan konteynerga qaraymiz:

```terminal
$ kubectl -n dars create configmap xabar-sozlama --from-literal=matn='Xayrli kun' --dry-run=client -o yaml | kubectl -n dars apply -f -
…
configmap/xabar-sozlama configured
$ kubectl -n dars exec deployment/xabar -- sh -c 'echo $XABAR'
Assalomu alaykum
$ kubectl -n dars rollout restart deployment xabar
deployment.apps/xabar restarted
$ kubectl -n dars rollout status deployment xabar --timeout=150s
…
deployment "xabar" successfully rolled out
$ kubectl -n dars exec deployment/xabar -- sh -c 'echo $XABAR'
Xayrli kun
```

> [!WARNING] Muhit oʻzgaruvchisi oʻzi yangilanmaydi
> Muhit oʻzgaruvchisi sifatida olingan ConfigMap qiymati avtomatik yangilanmaydi: pod qayta ishga tushirilishi kerak. Buning qulay yoʻli — `kubectl rollout restart`.

Birinchi buyruqdagi `--dry-run=client -o yaml | kubectl apply -f -` usuli mavjud ConfigMap ni qayta yozish uchun ishlatiladi: `kubectl create` oʻzi mavjud obyektni oʻzgartirmaydi. `…` oʻrnida `kubectl apply` ning ogohlantirishi chiqadi, chunki ConfigMap dastlab `apply` bilan yaratilmagan edi.

## Fayl sifatida (volume) {#volume}

ConfigMap volume sifatida ulanganida har bir kalit shu katalogdagi faylga aylanadi: fayl nomi — kalit, mazmuni — qiymat.

```yaml title="sahifa.yaml"
apiVersion: v1
kind: Pod
metadata:
  name: sahifa
spec:
  containers:
    - name: web
      image: busybox:1.38
      command: ["httpd", "-f", "-p", "8080", "-h", "/www"]
      volumeMounts:
        - name: sayt
          mountPath: /www
  volumes:
    - name: sayt
      configMap:
        name: sayt-fayllari
```

```terminal
$ kubectl -n dars create configmap sayt-fayllari --from-literal=index.html='<h1>Bosh sahifa</h1>' --from-literal=aloqa.txt='tel: 000'
configmap/sayt-fayllari created
$ kubectl -n dars apply -f sahifa.yaml
pod/sahifa created
$ kubectl -n dars wait pod/sahifa --for=condition=Ready --timeout=120s
pod/sahifa condition met
$ kubectl -n dars exec sahifa -- ls /www
aloqa.txt
index.html
$ kubectl -n dars exec sahifa -- wget -qO- http://localhost:8080/
<h1>Bosh sahifa</h1>
```

Faylga boshqa nom berish kerak boʻlsa, `items` roʻyxatida kalit va yoʻl (`path`) koʻrsatiladi. Shunda katalogda faqat sanab oʻtilgan kalitlar paydo boʻladi:

```yaml
  volumes:
    - name: sayt
      configMap:
        name: sayt-fayllari
        items:
          - key: aloqa.txt
            path: kontakt.txt
```

```terminal
$ kubectl -n dars exec sahifa2 -- ls /www
kontakt.txt
```

## Koʻp uchraydigan xatolar {#mistakes}

**Kalit nomi notoʻgʻri.** ConfigMap bor, lekin pod soʻragan kalit unda yoʻq boʻlsa, holat oʻsha `CreateContainerConfigError`, xabar esa boshqacha:

```terminal
$ kubectl -n dars describe pod kalit-xato | tail -n 1
  Warning  Failed     5s (x2 over 5s)  kubelet            spec.containers{c}: Error: couldn't find key xabar in ConfigMap dars/xabar-sozlama
```

Bu xato koʻpincha `--from-file=fayl.txt` dan keyin chiqadi: kalit siz kutgan nom emas, fayl nomi boʻlib qolgan. Yaratgandan soʻng `kubectl get configmap NOM -o jsonpath='{.data}'` bilan kalitlarni tekshiring.

**ConfigMap boshqa namespace da yaratilgan.** `-n` unutilsa, ConfigMap `default` ga tushadi va pod uni topa olmaydi.

**Qiymat oʻzgartirildi, pod qayta ishga tushirilmadi.** Muhit oʻzgaruvchisi eski qiymatda qoladi.

## Xulosa {#recap}

- ConfigMap maxfiy boʻlmagan sozlamani `kalit: qiymat` koʻrinishida saqlaydi va pod bilan bir namespace da turadi.
- `--from-literal=kalit=qiymat` va `--from-file=kalit=fayl` kalit nomini siz belgilaydigan usullar; `--from-file=fayl` da kalit fayl nomiga teng.
- Yoʻq ConfigMap yoki yoʻq kalit — `CreateContainerConfigError`; aniq sababni `kubectl describe pod` hodisalari aytadi.
- Muhit oʻzgaruvchisi yangilanishi uchun pod qayta ishga tushiriladi; volume da har bir kalit alohida fayl.

::lab{id=k8s-configmap-env}
