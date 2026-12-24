---
kind: lesson
course: K8S-SEC-201
module: 3
slug: rbac-audit
locale: uz
title: "RBAC auditi: ortiqcha huquqni topish va olib tashlash"
summary: "Klaster boʻylab berilgan ortiqcha huquqni izlash: har bir ServiceAccount ni kubectl auth can-i bilan tekshirish, huquq qaysi bogʻlanma va roldan kelayotganini topish va boshqalarning ishini buzmasdan uni toraytirish."
duration: 25m
level: 3
goals:
  - "Bir nechta ServiceAccount orasidan xavfli huquqqa ega boʻlganini topish"
  - "Huquq qaysi ClusterRoleBinding va ClusterRole orqali berilganini aniqlash"
  - "Huquqni ikki usulda toraytirish: rolni tahrirlash yoki bogʻlanmani almashtirish"
  - "Nima uchun ServiceAccount ni oʻchirish yetarli emasligini tushuntirish"
  - "Tuzatishdan keyin kerakli huquqlar saqlanganini tekshirish"
sources:
  - {title: "Using RBAC Authorization", url: "https://kubernetes.io/docs/reference/access-authn-authz/rbac/"}
  - {title: "kubectl auth can-i", url: "https://kubernetes.io/docs/reference/kubectl/generated/kubectl_auth/kubectl_auth_can-i/"}
  - {title: "Good practices for Kubernetes Secrets", url: "https://kubernetes.io/docs/concepts/security/secrets-good-practices/"}
relatedLabs: [sec-rbac-audit]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}, {tool: jq, version: "1.8.2"}]
---
## Avval nimani bilish kerak {#prerequisites}

Oldingi darsdagi Role, RoleBinding va `kubectl auth can-i --as` ni bilishingiz kerak. Bu darsda ularning klaster darajasidagi juftlari — ClusterRole va ClusterRoleBinding bilan ishlaymiz.

## Nega audit kerak {#why}

ClusterRoleBinding huquqni **hamma** namespace da beradi. Bitta ortiqcha soʻz — masalan, rol qoidasidagi `delete` yoki resurslar roʻyxatidagi `secrets` — butun klasterga tarqaladi. Bunday xatoni bogʻlanma nomidan bilib boʻlmaydi: `metrics-…` yoki `…-reader` deb atalgan rol ichida istalgan narsa boʻlishi mumkin. Hujjatlar ayniqsa Secret lar uchun `list` va `watch` huquqini ehtiyot qilishni aytadi: `list` huquqi Secret larning ichini ham oʻqish imkonini beradi.

Audit toʻrt qadamdan iborat: **kimda bor → qayerdan kelgan → toraytirish → qayta tekshirish**.

## Amaliy misol {#example}

_Chiqishdagi pod nomlari, IP manzillar, vaqtlar va `AGE` qiymatlari dars muhitidan olingan; sizda boshqacha boʻladi. [TEKSHIRISH: lab muhitidagi aniq qiymatlar koʻrilmagan.]_

`s21-sec-audit` namespace ida bir nechta ServiceAccount bor. Maʼlumki, ulardan biri butun klasterda podlarni **oʻchira oladi**, aslida esa faqat koʻrishi kerak edi.

```terminal
$ kubectl -n s21-sec-audit get serviceaccounts
NAME      AGE
arxiv     0s
default   0s
kesh      0s
skaner    0s
```

### 1-qadam: kimda bor {#who}

Har bir hisob nomidan bitta savol beramiz. Namespace sifatida oʻziniki emas, begonasini (`kube-system`) olamiz — shunda faqat klaster boʻylab berilgan huquq `yes` beradi:

```terminal
$ for sa in $(kubectl -n s21-sec-audit get serviceaccounts -o jsonpath="{.items[*].metadata.name}"); do echo "$sa: $(kubectl auth can-i delete pods -n kube-system --as=system:serviceaccount:s21-sec-audit:$sa)"; done
arxiv: no
default: no
kesh: no
skaner: yes
```

Aybdor — `skaner`. Uning shu namespace dagi hamma huquqini `--list` koʻrsatadi:

```terminal
$ kubectl auth can-i --list -n kube-system --as=system:serviceaccount:s21-sec-audit:skaner
Resources                                       Non-Resource URLs                      Resource Names   Verbs
selfsubjectreviews.authentication.k8s.io        []                                     []               [create]
…
pods/log                                        []                                     []               [get list watch delete]
pods                                            []                                     []               [get list watch delete]
                                                [/api/*]                               []               [get]
…
```

> [!NOTE] Lab muhitida
> `--as` uchun impersonation huquqi kerak. [TEKSHIRISH: dars buyruqlari klaster administratori nomidan bajarildi; lab muhitidagi hisobingiz bilan chiqish farq qilishi mumkin.]

### 2-qadam: huquq qayerdan kelgan {#where-from}

Huquq doim **bogʻlanma** orqali keladi. `-o wide` subyektlarni ham koʻrsatadi:

```terminal
$ kubectl get clusterrolebindings -o wide | grep -e NAME -e s21-sec-audit
NAME                 ROLE                                AGE   USERS   GROUPS   SERVICEACCOUNTS
s21-sec-cache-view   ClusterRole/view                    0s                     s21-sec-audit/kesh
s21-sec-inspector    ClusterRole/s21-sec-pod-inspector   0s                     s21-sec-audit/skaner
```

(Ustunlar orasidagi boʻsh joy bu yerda qisqartirilgan; haqiqiy chiqishda ustunlar ancha keng.)

Bogʻlanmalar koʻp boʻlsa, `jq` bilan aniq subyekt boʻyicha saralash qulay. Bu buyruq ikkala turdagi bogʻlanmani ham qaraydi:

```terminal
$ kubectl get clusterrolebindings,rolebindings -A -o json | jq -r '.items[] | select(any(.subjects[]?; .kind == "ServiceAccount" and .name == "skaner" and .namespace == "s21-sec-audit")) | "\(.kind)/\(.metadata.name) -> \(.roleRef.kind)/\(.roleRef.name)"'
ClusterRoleBinding/s21-sec-inspector -> ClusterRole/s21-sec-pod-inspector
```

Endi rolning ichini koʻramiz:

```terminal
$ kubectl describe clusterrole s21-sec-pod-inspector
Name:         s21-sec-pod-inspector
Labels:       <none>
Annotations:  <none>
PolicyRule:
  Resources  Non-Resource URLs  Resource Names  Verbs
  ---------  -----------------  --------------  -----
  pods/log   []                 []              [get list watch delete]
  pods       []                 []              [get list watch delete]
```

Zanjir topildi: `skaner` → `s21-sec-inspector` (ClusterRoleBinding) → `s21-sec-pod-inspector` (ClusterRole) → `delete`.

### 3-qadam: toraytirish {#narrow}

**Birinchi usul: rolni tahrirlash.** Rol manifestidan ortiqcha amalni olib tashlaymiz:

```yaml title="pod-inspector.yaml"
apiVersion: rbac.authorization.k8s.io/v1
kind: ClusterRole
metadata:
  name: s21-sec-pod-inspector
rules:
  - apiGroups: [""]
    resources: ["pods", "pods/log"]
    verbs: ["get", "list", "watch"]
```

```terminal
$ kubectl apply -f pod-inspector.yaml
clusterrole.rbac.authorization.k8s.io/s21-sec-pod-inspector configured
$ kubectl auth can-i delete pods -n kube-system --as=system:serviceaccount:s21-sec-audit:skaner
no
$ kubectl auth can-i list pods -n kube-system --as=system:serviceaccount:s21-sec-audit:skaner
yes
```

Manifest boʻlmasa, `kubectl edit clusterrole <nom>` bilan ham xuddi shu oʻzgarishni qilish mumkin. Esda tuting: rol oʻzgarsa, unga bogʻlangan **hamma** subyektning huquqi oʻzgaradi. Avval 2-qadamdagi roʻyxatdan rolni yana kim ishlatayotganini koʻring.

**Ikkinchi usul: bogʻlanmani almashtirish.** Rolga tegmasdan, subyektni torroq rolga oʻtkazamiz. Bogʻlanmaning `roleRef` maydonini oʻzgartirib boʻlmaydi:

```terminal
$ kubectl patch clusterrolebinding s21-sec-inspector --type merge -p '{"roleRef":{"apiGroup":"rbac.authorization.k8s.io","kind":"ClusterRole","name":"view"}}'
The ClusterRoleBinding "s21-sec-inspector" is invalid: roleRef: Invalid value: {"APIGroup":"rbac.authorization.k8s.io","Kind":"ClusterRole","Name":"view"}: cannot change roleRef
```

Shuning uchun bogʻlanma oʻchirilib, yangisi yaratiladi:

```terminal
$ kubectl delete clusterrolebinding s21-sec-inspector
clusterrolebinding.rbac.authorization.k8s.io "s21-sec-inspector" deleted
$ kubectl create clusterrole s21-sec-pod-viewer --verb=get,list,watch --resource=pods,pods/log
clusterrole.rbac.authorization.k8s.io/s21-sec-pod-viewer created
$ kubectl create clusterrolebinding s21-sec-inspector --clusterrole=s21-sec-pod-viewer --serviceaccount=s21-sec-audit:skaner
clusterrolebinding.rbac.authorization.k8s.io/s21-sec-inspector created
```

Oʻchirish bilan yaratish orasida subyekt umuman huquqsiz qoladi — ishlab turgan tizimda buni hisobga oling.

### 4-qadam: qayta tekshirish {#recheck}

Ortiqcha huquq ketdi, kerakligi qoldi, boshqalarniki oʻzgarmadi — uchalasini ham tekshiramiz:

```terminal
$ for sa in $(kubectl -n s21-sec-audit get serviceaccounts -o jsonpath="{.items[*].metadata.name}"); do echo "$sa: delete=$(kubectl auth can-i delete pods -n kube-system --as=system:serviceaccount:s21-sec-audit:$sa) list=$(kubectl auth can-i list pods -n kube-system --as=system:serviceaccount:s21-sec-audit:$sa)"; done
arxiv: delete=no list=no
default: delete=no list=no
kesh: delete=no list=yes
skaner: delete=no list=yes
```

## ServiceAccount ni oʻchirish yechim emas {#delete-is-not-a-fix}

«Aybdor hisobni oʻchirib qoʻya qolay» degan fikr tugʻilishi mumkin. Tuzatishdan **oldin** shunday qilib koʻrildi:

```terminal
$ kubectl -n s21-sec-audit delete serviceaccount skaner
serviceaccount "skaner" deleted from s21-sec-audit namespace
$ kubectl auth can-i delete pods -n kube-system --as=system:serviceaccount:s21-sec-audit:skaner
yes
$ kubectl -n s21-sec-audit create serviceaccount skaner
serviceaccount/skaner created
$ kubectl auth can-i delete pods -n kube-system --as=system:serviceaccount:s21-sec-audit:skaner
yes
```

Bogʻlanma subyektni **nomi** bilan eslab qoladi va hisob oʻchirilganda yoʻqolmaydi. Shu nomli yangi hisob yaratilishi bilan eski huquq unga oʻtadi.

## Koʻp uchraydigan xatolar {#mistakes}

- **Nomga ishonish.** Rol yoki bogʻlanma nomi uning ichida nima borligini bildirmaydi — `describe` bilan oʻqing.
- **Hamma huquqni olib tashlash.** Bogʻlanmani oʻchirib, oʻrniga hech narsa qoʻymaslik kerakli huquqni ham yoʻq qiladi.
- **Umumiy rolni oʻylamay tahrirlash.** Tayyor `view` kabi rollarni koʻpchilik ishlatadi; ularni oʻzgartirmang.
- **Faqat oʻz namespace ida tekshirish.** Klaster boʻylab huquqni begona namespace da (`-n kube-system`) yoki `--all-namespaces` bilan sinang.
- **Qayta tekshirmaslik.** Har bir tuzatishdan keyin 4-qadamni takrorlang.

## Xulosa {#recap}

- Audit: kimda bor → qaysi bogʻlanma → qaysi rol → toraytirish → qayta tekshirish.
- `kubectl auth can-i <amal> <resurs> -n <begona namespace> --as=…` — eng ishonchli savol.
- `kubectl get clusterrolebindings -o wide` va `jq` subyektdan bogʻlanmaga olib boradi.
- `roleRef` oʻzgarmaydi: bogʻlanma oʻchirib, qayta yaratiladi.
- Hisobni oʻchirish huquqni olib tashlamaydi — bogʻlanma qoladi.

::lab{id=sec-rbac-audit}
