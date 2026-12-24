---
kind: lesson
course: K8S-SEC-201
module: 4
slug: secret-yaratish-va-kochirish
locale: uz
title: "Secret: yaratish, podga ulash va ConfigMap dan koʻchirish"
summary: "Maxfiy qiymatni Secret da saqlash: kubectl create secret generic, env orqali podga berish, Secret yoki kalit topilmaganda podning holati hamda ConfigMap da ochiq qolgan qiymatni Secret ga toʻliq koʻchirish."
duration: 25m
level: 2
goals:
  - "ConfigMap bilan Secret ning farqini va base64 shifrlash emasligini tushuntirish"
  - "Fayldan yoki satrdan kerakli kalit nomi bilan Secret yaratish"
  - "Secret yoki uning kaliti topilmagan podni hodisalar orqali aniqlash"
  - "Ilovaning oʻzgaruvchisini ConfigMap dan Secret ga oʻtkazish"
  - "Maxfiy qiymat ConfigMap da hech qanday koʻrinishda qolmaganini tekshirish"
sources:
  - {title: "Secrets", url: "https://kubernetes.io/docs/concepts/configuration/secret/"}
  - {title: "Good practices for Kubernetes Secrets", url: "https://kubernetes.io/docs/concepts/security/secrets-good-practices/"}
  - {title: "Managing Secrets using kubectl", url: "https://kubernetes.io/docs/tasks/configmap-secret/managing-secret-using-kubectl/"}
  - {title: "Distribute Credentials Securely Using Secrets", url: "https://kubernetes.io/docs/tasks/inject-data-application/distribute-credentials-secure/"}
  - {title: "ConfigMaps", url: "https://kubernetes.io/docs/concepts/configuration/configmap/"}
relatedLabs: [sec-secret-create, sec-secret-leak]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Avval nimani bilish kerak {#prerequisites}

Deployment va uning pod shablonini, konteynerga muhit oʻzgaruvchisi (`env`) berishni hamda ConfigMap nima ekanini bilishingiz kerak. RBAC darsidagi `kubectl auth can-i` ham kerak boʻladi.

## ConfigMap va Secret {#configmap-vs-secret}

Ikkalasi ham kalit–qiymat juftlarini saqlaydi va podga bir xil yoʻl bilan beriladi. Farqi — vazifasida. Hujjatlarga koʻra, ConfigMap maxfiylikni ham, shifrlashni ham taʼminlamaydi; maxfiy maʼlumot uchun Secret ishlatiladi.

Amaldagi eng muhim farq — **huquqlar alohida**. Secret alohida resurs turi, shuning uchun RBAC da unga alohida ruxsat beriladi. Masalan, tayyor `view` roli ConfigMap larni koʻrsatadi, Secret larni esa yoʻq.

> [!SECURITY] base64 — shifrlash emas
> Secret qiymati base64 koʻrinishida saqlanadi. Bu kodlash, uni istalgan odam ortga qaytaradi. Sukut boʻyicha Secret lar klaster omborida (etcd) shifrlanmagan holda turadi. Himoya — Secret ni oʻqish huquqi kimda borligida. Secret manifestini Git omboriga qoʻymang.

## Secret yaratish {#create}

Ikki asosiy usul:

```bash
kubectl create secret generic <nom> --from-literal=<kalit>=<qiymat>
kubectl create secret generic <nom> --from-file=<kalit>=<fayl>
```

`--from-file=<fayl>` deb, kalitsiz yozilsa, kalit nomi **fayl nomi** boʻladi. Ilova esa aniq bitta kalit nomini kutadi — bu eng koʻp uchraydigan xato manbai.

## Amaliy misol: Secret ni kutayotgan pod {#example}

_Chiqishdagi pod nomlari, IP manzillar, vaqtlar va `AGE` qiymatlari dars muhitidan olingan; sizda boshqacha boʻladi. [TEKSHIRISH: lab muhitidagi aniq qiymatlar koʻrilmagan.]_

`s21-sec-sec` namespace idagi `xabar` Deployment i uchta oʻzgaruvchi oladi:

```yaml title="xabar.yaml"
          env:
            - name: SMTP_HOST
              valueFrom:
                configMapKeyRef: { name: xabar-config, key: SMTP_HOST }
            - name: WEBHOOK_TOKEN
              valueFrom:
                configMapKeyRef: { name: xabar-config, key: WEBHOOK_TOKEN }
            - name: SMTP_PASSWORD
              valueFrom:
                secretKeyRef: { name: smtp-auth, key: parol }
```

`smtp-auth` Secret i hali yoʻq. Pod yaratiladi, lekin konteyner ishga tushmaydi:

```terminal
$ kubectl -n s21-sec-sec get pods
NAME                     READY   STATUS                       RESTARTS   AGE
xabar-866888b65f-jktc9   0/1     CreateContainerConfigError   0          10s
$ kubectl -n s21-sec-sec describe pod -l app=xabar | tail -n 5
…
  Warning  Failed     9s (x2 over 9s)  kubelet            spec.containers{xabar}: Error: secret "smtp-auth" not found
```

Parol `smtp-parol.txt` faylida. Avval ataylab xato qilamiz — kalit nomini yozmaymiz:

```terminal
$ kubectl -n s21-sec-sec create secret generic smtp-auth --from-file=smtp-parol.txt
secret/smtp-auth created
$ kubectl -n s21-sec-sec describe secret smtp-auth
Name:         smtp-auth
Namespace:    s21-sec-sec
Labels:       <none>
Annotations:  <none>

Type:  Opaque

Data
====
smtp-parol.txt:  15 bytes
```

`describe` qiymatni koʻrsatmaydi, faqat kalit nomi va hajmini. Kalit `smtp-parol.txt` boʻlib qolgan, ilova esa `parol` ni kutadi. Pod hodisasi oʻzgaradi, lekin pod baribir ishlamaydi:

```terminal
$ kubectl -n s21-sec-sec describe pod -l app=xabar | tail -n 3
…
  Warning  Failed     4s (x2 over 19s)   kubelet            spec.containers{xabar}: Error: couldn't find key parol in Secret s21-sec-sec/smtp-auth
```

Toʻgʻrilaymiz — `<kalit>=<fayl>` shaklida:

```terminal
$ kubectl -n s21-sec-sec delete secret smtp-auth
secret "smtp-auth" deleted from s21-sec-sec namespace
$ kubectl -n s21-sec-sec create secret generic smtp-auth --from-file=parol=smtp-parol.txt
secret/smtp-auth created
$ kubectl -n s21-sec-sec rollout status deployment xabar --timeout=180s
Waiting for deployment "xabar" rollout to finish: 0 of 1 updated replicas are available...
deployment "xabar" successfully rolled out
$ kubectl -n s21-sec-sec get pods
NAME                     READY   STATUS    RESTARTS   AGE
xabar-866888b65f-jktc9   1/1     Running   0          41s
```

Podning nomi oʻzgarmadi: uni oʻchirish shart boʻlmadi. kubelet vaqti-vaqti bilan qayta urinadi va Secret paydo boʻlgach konteynerni ishga tushiradi (dars muhitida taxminan 10 soniya ichida).

Saqlangan qiymatni koʻrish (bunga Secret ni oʻqish huquqi kerak):

```terminal
$ kubectl -n s21-sec-sec get secret smtp-auth -o jsonpath="{.data.parol}" | base64 -d; echo
S3hrli-parol!42
```

> [!WARNING] Satr oxiridagi yangi qator
> `echo parol > fayl` fayl oxiriga yangi qator belgisini qoʻshadi va u ham Secret ga tushadi: dars muhitida 15 baytli parol shunday fayldan 16 bayt boʻlib oʻqildi. Faylni `printf '%s'` yoki `echo -n` bilan yozing.

## Ochiq qolgan qiymatni koʻchirish {#move}

`WEBHOOK_TOKEN` — maxfiy qiymat, lekin ConfigMap da turibdi. Faqat `view` roli berilgan `kuzatuvchi` hisobi uni oʻqiy oladi, Secret ni esa yoʻq:

```terminal
$ kubectl -n s21-sec-sec get configmap xabar-config -o jsonpath="{.data.WEBHOOK_TOKEN}" --as=system:serviceaccount:s21-sec-sec:kuzatuvchi; echo
tok-3f9a1c7e55d2
$ kubectl auth can-i get secrets -n s21-sec-sec --as=system:serviceaccount:s21-sec-sec:kuzatuvchi
no
```

Koʻchirish uch qismdan iborat va uchalasi ham shart.

**1. Secret yaratish.** Qiymatni ekranga chiqarmasdan, toʻgʻridan-toʻgʻri ConfigMap dan olamiz:

```terminal
$ kubectl -n s21-sec-sec create secret generic xabar-token --from-literal=WEBHOOK_TOKEN="$(kubectl -n s21-sec-sec get configmap xabar-config -o jsonpath="{.data.WEBHOOK_TOKEN}")"
secret/xabar-token created
```

**2. Ilovani Secret ga qaratish.** Manifestda `configMapKeyRef` oʻrniga `secretKeyRef` yozamiz:

```yaml title="xabar.yaml"
            - name: WEBHOOK_TOKEN
              valueFrom:
                secretKeyRef: { name: xabar-token, key: WEBHOOK_TOKEN }
```

**3. Qiymatni ConfigMap dan olib tashlash.** Shu manifestdagi ConfigMap dan `WEBHOOK_TOKEN` qatorini oʻchiramiz va hammasini qoʻllaymiz:

```terminal
$ kubectl apply -f xabar.yaml
namespace/s21-sec-sec unchanged
configmap/xabar-config configured
deployment.apps/xabar configured
$ kubectl -n s21-sec-sec rollout status deployment xabar --timeout=180s
Waiting for deployment "xabar" rollout to finish: 1 old replicas are pending termination...
Waiting for deployment "xabar" rollout to finish: 1 old replicas are pending termination...
deployment "xabar" successfully rolled out
```

Tekshiruv — ilova qiymatni olyaptimi, manbasi Secret mi, ConfigMap larda iz qoldimi:

```terminal
$ kubectl -n s21-sec-sec exec deploy/xabar -- sh -c "echo \$WEBHOOK_TOKEN \$SMTP_HOST"
tok-3f9a1c7e55d2 smtp.example.com
$ kubectl -n s21-sec-sec get deployment xabar -o jsonpath="{.spec.template.spec.containers[0].env[1]}"; echo
{"name":"WEBHOOK_TOKEN","valueFrom":{"secretKeyRef":{"key":"WEBHOOK_TOKEN","name":"xabar-token"}}}
$ kubectl -n s21-sec-sec get configmaps -o yaml | grep -c "tok-3f9a1c7e55d2"
0
```

Secret ning hamma kalitini birdaniga oʻzgaruvchiga aylantirish uchun `env` oʻrniga `envFrom` ishlatiladi: `envFrom: [{secretRef: {name: xabar-token}}]`. Bunda kalit nomi oʻzgaruvchi nomiga aylanadi.

> [!WARNING] patch iz qoldirishi mumkin
> ConfigMap `kubectl apply` bilan yaratilgan boʻlsa, uning `kubectl.kubernetes.io/last-applied-configuration` annotatsiyasida avvalgi manifest toʻliq saqlanadi. Dars muhitida kalit `kubectl patch` bilan oʻchirilganda `.data` tozalandi, lekin token shu annotatsiyada qoldi; tuzatilgan manifest `kubectl apply` qilingach yoʻqoldi. Shuning uchun faqat `.data` ni emas, butun `-o yaml` chiqishini `grep` bilan tekshiring.

Yana bir narsa: ochiq turgan qiymatni kimdir allaqachon koʻchirib olgan boʻlishi mumkin. Haqiqiy tizimda bunday kalit koʻchirilgandan keyin yangisiga almashtiriladi.

## Koʻp uchraydigan xatolar {#mistakes}

- **Kalit nomi mos emas.** `secretKeyRef.key` bilan Secret dagi kalit harfma-harf bir xil boʻlishi kerak.
- **Boshqa namespace.** Pod faqat oʻz namespace idagi Secret ni oʻqiydi; `-n` ni unutmang.
- **Yarim koʻchirish.** Secret yaratildi, ilova unga qaratildi, lekin qiymat ConfigMap da qoldi — sizib chiqish davom etmoqda.
- **Yangi qiymat koʻrinmayapti.** Muhit oʻzgaruvchisi konteyner ishga tushganda oʻqiladi. Secret oʻzgargach, dars muhitida pod eski qiymatni koʻrsatdi; `kubectl rollout restart deployment xabar` dan keyin yangisini.
- **Qiymatni buyruq satrida yozish.** `--from-literal=…=<parol>` shell tarixida qoladi; fayldan yoki buyruq natijasidan oling.

## Xulosa {#recap}

- Maxfiy qiymat — Secret da; ConfigMap maxfiylikni taʼminlamaydi.
- `kubectl create secret generic <nom> --from-file=<kalit>=<fayl>` — kalit nomini doim aniq yozing.
- `CreateContainerConfigError` → `kubectl describe pod`: Secret yoʻqmi yoki kalitmi — hodisada yozilgan.
- Koʻchirish = Secret yaratish + `secretKeyRef` + ConfigMap dan oʻchirish + tekshirish.
- base64 himoya emas; himoya — RBAC.

::lab{id=sec-secret-create}

::lab{id=sec-secret-leak}
