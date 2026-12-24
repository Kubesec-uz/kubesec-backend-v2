---
kind: lesson
course: K8S-SEC-201
module: 4
slug: secret-yaratish-va-kochirish
locale: ru
title: "Secret: создание, подключение к поду и перенос из ConfigMap"
summary: "Хранение секретного значения в Secret: kubectl create secret generic, передача поду через env, состояние пода, когда Secret или ключ не найден, и полный перенос в Secret значения, оставшегося открытым в ConfigMap."
duration: 25m
level: 2
goals:
  - "Объяснять разницу между ConfigMap и Secret и то, что base64 — не шифрование"
  - "Создавать Secret из файла или строки с нужным именем ключа"
  - "По событиям находить под, у которого не найден Secret или его ключ"
  - "Переводить переменную приложения с ConfigMap на Secret"
  - "Проверять, что секретное значение ни в каком виде не осталось в ConfigMap"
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
## Что нужно знать заранее {#prerequisites}

Вы должны знать, что такое Deployment и его шаблон пода, как передать контейнеру переменную окружения (`env`) и что такое ConfigMap. Пригодится и `kubectl auth can-i` из урока про RBAC.

## ConfigMap и Secret {#configmap-vs-secret}

Оба хранят пары «ключ — значение» и передаются поду одинаково. Разница — в назначении. Согласно документации, ConfigMap не обеспечивает ни секретности, ни шифрования; для конфиденциальных данных используется Secret.

Самое важное на практике отличие — **права отдельные**. Secret — отдельный вид ресурса, поэтому в RBAC доступ к нему выдаётся отдельно. Например, готовая роль `view` показывает ConfigMap, а Secret — нет.

> [!SECURITY] base64 — не шифрование
> Значение Secret хранится в виде base64. Это кодирование, обратить его может кто угодно. По умолчанию Secret лежат в хранилище кластера (etcd) незашифрованными. Защита — в том, у кого есть право читать Secret. Не кладите манифест Secret в репозиторий Git.

## Создание Secret {#create}

Два основных способа:

```bash
kubectl create secret generic <имя> --from-literal=<ключ>=<значение>
kubectl create secret generic <имя> --from-file=<ключ>=<файл>
```

Если написать `--from-file=<файл>` без ключа, именем ключа станет **имя файла**. А приложение ждёт один конкретный ключ — это самый частый источник ошибок.

## Практический пример: под, который ждёт Secret {#example}

_Имена подов, IP-адреса, время и значения `AGE` в выводе взяты из среды урока; у вас они будут другими. [TEKSHIRISH: точные значения в среде лабораторной не проверялись.]_

Deployment `xabar` в namespace `s21-sec-sec` получает три переменные:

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

Secret `smtp-auth` ещё не создан. Под создаётся, но контейнер не запускается:

```terminal
$ kubectl -n s21-sec-sec get pods
NAME                     READY   STATUS                       RESTARTS   AGE
xabar-866888b65f-jktc9   0/1     CreateContainerConfigError   0          10s
$ kubectl -n s21-sec-sec describe pod -l app=xabar | tail -n 5
…
  Warning  Failed     9s (x2 over 9s)  kubelet            spec.containers{xabar}: Error: secret "smtp-auth" not found
```

Пароль лежит в файле `smtp-parol.txt`. Сначала намеренно ошибёмся — не укажем имя ключа:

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

`describe` не показывает значение, только имя ключа и размер. Ключ получился `smtp-parol.txt`, а приложение ждёт `parol`. Событие пода меняется, но под всё равно не работает:

```terminal
$ kubectl -n s21-sec-sec describe pod -l app=xabar | tail -n 3
…
  Warning  Failed     4s (x2 over 19s)   kubelet            spec.containers{xabar}: Error: couldn't find key parol in Secret s21-sec-sec/smtp-auth
```

Исправляем — в виде `<ключ>=<файл>`:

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

Имя пода не изменилось: удалять его не пришлось. kubelet периодически повторяет попытку и запускает контейнер, когда Secret появляется (в среде урока — примерно за 10 секунд).

Посмотреть сохранённое значение (для этого нужно право читать Secret):

```terminal
$ kubectl -n s21-sec-sec get secret smtp-auth -o jsonpath="{.data.parol}" | base64 -d; echo
S3hrli-parol!42
```

> [!WARNING] Перевод строки в конце
> `echo parol > fayl` добавляет в конец файла символ перевода строки, и он тоже попадает в Secret: в среде урока пароль из 15 байт был прочитан из такого файла как 16 байт. Записывайте файл через `printf '%s'` или `echo -n`.

## Перенос значения, оставшегося открытым {#move}

`WEBHOOK_TOKEN` — секретное значение, но лежит оно в ConfigMap. Аккаунт `kuzatuvchi`, у которого есть только роль `view`, может его прочитать, а Secret — нет:

```terminal
$ kubectl -n s21-sec-sec get configmap xabar-config -o jsonpath="{.data.WEBHOOK_TOKEN}" --as=system:serviceaccount:s21-sec-sec:kuzatuvchi; echo
tok-3f9a1c7e55d2
$ kubectl auth can-i get secrets -n s21-sec-sec --as=system:serviceaccount:s21-sec-sec:kuzatuvchi
no
```

Перенос состоит из трёх частей, и все три обязательны.

**1. Создать Secret.** Не выводя значение на экран, берём его прямо из ConfigMap:

```terminal
$ kubectl -n s21-sec-sec create secret generic xabar-token --from-literal=WEBHOOK_TOKEN="$(kubectl -n s21-sec-sec get configmap xabar-config -o jsonpath="{.data.WEBHOOK_TOKEN}")"
secret/xabar-token created
```

**2. Направить приложение на Secret.** В манифесте вместо `configMapKeyRef` пишем `secretKeyRef`:

```yaml title="xabar.yaml"
            - name: WEBHOOK_TOKEN
              valueFrom:
                secretKeyRef: { name: xabar-token, key: WEBHOOK_TOKEN }
```

**3. Убрать значение из ConfigMap.** Удаляем строку `WEBHOOK_TOKEN` из ConfigMap в том же манифесте и применяем всё:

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

Проверка — получает ли приложение значение, из Secret ли оно, остался ли след в ConfigMap:

```terminal
$ kubectl -n s21-sec-sec exec deploy/xabar -- sh -c "echo \$WEBHOOK_TOKEN \$SMTP_HOST"
tok-3f9a1c7e55d2 smtp.example.com
$ kubectl -n s21-sec-sec get deployment xabar -o jsonpath="{.spec.template.spec.containers[0].env[1]}"; echo
{"name":"WEBHOOK_TOKEN","valueFrom":{"secretKeyRef":{"key":"WEBHOOK_TOKEN","name":"xabar-token"}}}
$ kubectl -n s21-sec-sec get configmaps -o yaml | grep -c "tok-3f9a1c7e55d2"
0
```

Чтобы превратить в переменные сразу все ключи Secret, вместо `env` используют `envFrom`: `envFrom: [{secretRef: {name: xabar-token}}]`. Тогда имя ключа становится именем переменной.

> [!WARNING] patch может оставить след
> Если ConfigMap создан через `kubectl apply`, в его аннотации `kubectl.kubernetes.io/last-applied-configuration` целиком хранится прежний манифест. В среде урока при удалении ключа командой `kubectl patch` поле `.data` очистилось, но токен остался в этой аннотации; он исчез после `kubectl apply` исправленного манифеста. Поэтому проверяйте через `grep` не только `.data`, а весь вывод `-o yaml`.

И ещё одно: значение, которое лежало открыто, кто-то уже мог скопировать. В настоящей системе такой ключ после переноса заменяют новым.

## Частые ошибки {#mistakes}

- **Имя ключа не совпадает.** `secretKeyRef.key` и ключ в Secret должны совпадать буква в букву.
- **Другой namespace.** Под читает Secret только из своего namespace; не забывайте `-n`.
- **Перенос наполовину.** Secret создан, приложение направлено на него, но значение осталось в ConfigMap — утечка продолжается.
- **Новое значение не видно.** Переменная окружения читается при запуске контейнера. После изменения Secret под в среде урока показывал старое значение, а после `kubectl rollout restart deployment xabar` — новое.
- **Писать значение в командной строке.** `--from-literal=…=<пароль>` остаётся в истории shell; берите значение из файла или из вывода команды.

## Итоги {#recap}

- Секретное значение хранится в Secret; ConfigMap секретности не обеспечивает.
- `kubectl create secret generic <имя> --from-file=<ключ>=<файл>` — всегда явно указывайте имя ключа.
- `CreateContainerConfigError` → `kubectl describe pod`: нет Secret или нет ключа — написано в событии.
- Перенос = создать Secret + `secretKeyRef` + удалить из ConfigMap + проверить.
- base64 — не защита; защита — это RBAC.

::lab{id=sec-secret-create}

::lab{id=sec-secret-leak}
