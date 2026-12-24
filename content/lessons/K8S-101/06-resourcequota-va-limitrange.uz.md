---
kind: lesson
course: K8S-101
module: 3
slug: resourcequota-va-limitrange
locale: uz
title: "ResourceQuota va LimitRange: namespace chegaralari ichida ishlash"
summary: "ResourceQuota namespace dagi umumiy resurs sarfini qanday cheklashi, nega kvota bor joyda podlar requests yoki limits koʻrsatishi shartligi va LimitRange standart qiymatlarni qanday berishi."
duration: 15m
level: 2
goals:
  - "ResourceQuota nimani sanashini va kubectl describe quota chiqishini oʻqish"
  - "Deployment podlari yaratilmayotganining sababini ReplicaSet hodisalaridan topish"
  - "Konteynerga requests va limits berish"
  - "LimitRange bilan namespace uchun standart requests va limits belgilash"
  - "\"must specify\" va \"exceeded quota\" xabarlarini farqlash"
sources:
  - {title: "Resource Quotas", url: "https://kubernetes.io/docs/concepts/policy/resource-quotas/"}
  - {title: "Limit Ranges", url: "https://kubernetes.io/docs/concepts/policy/limit-range/"}
  - {title: "Resource Management for Pods and Containers", url: "https://kubernetes.io/docs/concepts/configuration/manage-resources-containers/"}
  - {title: "Deployments", url: "https://kubernetes.io/docs/concepts/workloads/controllers/deployment/"}
relatedLabs: [k8s-resource-quota]
lastChecked: 2026-12-23
toolVersions: [{tool: kubectl, version: "1.36.8"}, {tool: kubernetes, version: "1.36.4"}]
---
## Avval nimani bilish kerak {#prerequisites}

Deployment, ReplicaSet va `kubectl rollout status` (2-dars), `kubectl describe` hodisalarini oʻqish. CPU `m` (millicore: `500m` — yarim yadro), xotira `Mi` (mebibayt) birliklarida yoziladi.

## Requests va limits {#resources}

Har bir konteyner ikki xil qiymat aytishi mumkin. `requests` ga qarab scheduler podni qaysi tugunga joylashni hal qiladi va kubelet shuncha resursni konteynerga ajratib qoʻyadi. `limits` — konteyner oshib oʻta olmaydigan chegara. Faqat `limits` yozilsa va boshqa hech narsa standart `requests` bermagan boʻlsa, Kubernetes `limits` qiymatini `requests` sifatida ham oladi.

```yaml
          resources:
            requests:
              cpu: 100m
              memory: 64Mi
            limits:
              cpu: 200m
              memory: 128Mi
```

## ResourceQuota nima {#quota}

**ResourceQuota** bitta namespace dagi umumiy resurs sarfini cheklaydi. Kvotani buzadigan soʻrovni API server `403 Forbidden` bilan rad etadi va xabarda qaysi cheklov buzilganini yozadi.

| Kvota kaliti | Nimani cheklaydi |
|---|---|
| `requests.cpu`, `requests.memory` | barcha podlar `requests` larining yigʻindisi |
| `limits.cpu`, `limits.memory` | barcha podlar `limits` larining yigʻindisi |
| `pods` | namespace dagi podlar soni |

Muhim qoida: namespace da `cpu` yoki `memory` uchun kvota yoqilgan boʻlsa, pod shu qiymatni koʻrsatishi shart, aks holda kvota tizimi pod yaratishni rad etishi mumkin. `requests.*` kvotasi `requests` ni, `limits.*` kvotasi `limits` ni talab qiladi.

> [!NOTE] Mavjud podlarga taʼsir qilmaydi
> Kvotani oʻzgartirish allaqachon yaratilgan resurslarga taʼsir qilmaydi: u faqat yangi soʻrovlarni tekshiradi.

## Amaliy misol {#example}

```yaml title="kvota.yaml"
apiVersion: v1
kind: ResourceQuota
metadata:
  name: jamoa-kvota
spec:
  hard:
    requests.cpu: 500m
    requests.memory: 256Mi
    pods: "3"
```

```terminal
$ kubectl -n dars apply -f kvota.yaml
resourcequota/jamoa-kvota created
$ kubectl -n dars describe resourcequota jamoa-kvota
Name:            jamoa-kvota
Namespace:       dars
Resource         Used  Hard
--------         ----  ----
pods             0     3
requests.cpu     0     500m
requests.memory  0     256Mi
```

`Hard` — chegara, `Used` — hozir band qilingani. Endi resurs koʻrsatmagan pod yaratib koʻramiz:

```terminal
$ kubectl -n dars run sinov --image=busybox:1.38 -- sleep 86400
Error from server (Forbidden): pods "sinov" is forbidden: failed quota: jamoa-kvota: must specify requests.cpu for: sinov; requests.memory for: sinov
```

Xabar aniq: `sinov` konteyneri `requests.cpu` va `requests.memory` ni aytishi kerak.

## Deployment jim turadi {#deployment}

Xuddi shunday, resurssiz konteynerli `ishchi` Deploymentini (2 replika, `busybox:1.38`, `sleep 86400`) qoʻllaymiz. Bu safar xato chiqmaydi:

```terminal
$ kubectl -n dars apply -f ishchi.yaml
deployment.apps/ishchi created
$ kubectl -n dars get deployment ishchi
NAME     READY   UP-TO-DATE   AVAILABLE   AGE
ishchi   0/2     0            0           5s
$ kubectl -n dars get pods
No resources found in dars namespace.
$ kubectl -n dars get replicaset
NAME               DESIRED   CURRENT   READY   AGE
ishchi-c758fcbfd   2         0         0       5s
```

Deployment ham, ReplicaSet ham yaratildi, lekin birorta pod yoʻq. Podni ReplicaSet yaratadi, shuning uchun rad javobi ham unga keladi va uning hodisalarida turadi:

```terminal
$ kubectl -n dars describe replicaset -l app=ishchi | tail -n 2
  Warning  FailedCreate  4s               replicaset-controller  Error creating: pods "ishchi-c758fcbfd-cw4df" is forbidden: failed quota: jamoa-kvota: must specify requests.cpu for: ishchi; requests.memory for: ishchi
  Warning  FailedCreate  1s (x2 over 3s)  replicaset-controller  (combined from similar events): Error creating: pods "ishchi-c758fcbfd-fffr9" is forbidden: failed quota: jamoa-kvota: must specify requests.cpu for: ishchi; requests.memory for: ishchi
```

> [!NOTE] Pod yoʻq boʻlsa, podga qarab boʻlmaydi
> `kubectl describe pod` va `kubectl logs` bu yerda yordam bermaydi: pod umuman yaratilmagan. Bir pogʻona yuqoriga — ReplicaSet ga qarang yoki `kubectl get events` ni ishlating.

## Birinchi yoʻl: Deployment ga resurs berish {#fix-resources}

Manifestdagi konteynerga `resources` qoʻshish yoki `kubectl set resources` ishlatish mumkin:

```terminal
$ kubectl -n dars set resources deployment ishchi --requests=cpu=100m,memory=64Mi
deployment.apps/ishchi resource requirements updated
$ kubectl -n dars rollout status deployment ishchi --timeout=150s
…
deployment "ishchi" successfully rolled out
$ kubectl -n dars describe resourcequota jamoa-kvota
Name:            jamoa-kvota
Namespace:       dars
Resource         Used   Hard
--------         ----   ----
pods             2      3
requests.cpu     200m   500m
requests.memory  128Mi  256Mi
```

Ikki pod, har biri 100m va 64Mi: `Used` aynan shuni koʻrsatyapti.

## Ikkinchi yoʻl: LimitRange {#limitrange}

**LimitRange** namespace dagi har bir konteyner uchun standart `requests` va `limits` ni belgilay oladi. Resurs koʻrsatmagan konteynerga bu qiymatlar pod yaratilayotgan paytda avtomatik qoʻyiladi.

```yaml title="standart.yaml"
apiVersion: v1
kind: LimitRange
metadata:
  name: standart
spec:
  limits:
    - type: Container
      defaultRequest:
        cpu: 50m
        memory: 32Mi
      default:
        cpu: 200m
        memory: 64Mi
```

`defaultRequest` — standart `requests`, `default` — standart `limits`. Endi avval rad etilgan `sinov` podi oʻtadi:

```terminal
$ kubectl -n dars apply -f standart.yaml
limitrange/standart created
$ kubectl -n dars run sinov --image=busybox:1.38 -- sleep 86400
pod/sinov created
$ kubectl -n dars get pod sinov -o jsonpath='{.spec.containers[0].resources}{"\n"}'
{"limits":{"cpu":"200m","memory":"64Mi"},"requests":{"cpu":"50m","memory":"32Mi"}}
```

LimitRange faqat pod qabul qilinayotgan paytda ishlaydi: allaqachon mavjud podlar oʻzgarmaydi. Resurssiz Deployment kvota tufayli toʻxtab turgan boʻlsa, LimitRange qoʻshilgach ReplicaSet ning navbatdagi urinishi oʻtadi. Dars muhitida podlar `kubectl apply -f standart.yaml` dan keyin bir necha soniyada oʻzi paydo boʻldi; kutishni istamasangiz, `kubectl rollout restart deployment NOM` bilan yangi yangilanish boshlash mumkin. [TEKSHIRISH: `rollout restart` ning aynan kvota tufayli toʻxtagan Deployment ga taʼsiri dars muhitida sinalmadi.]

## Kvota toʻlganda {#exceeded}

Hozir namespace da uchta pod bor (`pods: 3/3`). Deployment ni yana kengaytirsak:

```terminal
$ kubectl -n dars scale deployment ishchi --replicas=3
deployment.apps/ishchi scaled
$ kubectl -n dars get deployment ishchi
NAME     READY   UP-TO-DATE   AVAILABLE   AGE
ishchi   2/3     2            2           13s
$ kubectl -n dars get events --field-selector reason=FailedCreate --sort-by=.lastTimestamp | tail -n 1
1s          Warning   FailedCreate   replicaset/ishchi-85858cc6fc   (combined from similar events): Error creating: pods "ishchi-85858cc6fc-kw9tt" is forbidden: exceeded quota: jamoa-kvota, requested: pods=1, used: pods=3, limited: pods=3
```

Bu boshqa xabar: `exceeded quota` — qiymat koʻrsatilgan, lekin chegaradan oshib ketyapti. `requested`, `used` va `limited` nima yetmayotganini aytadi.

## Koʻp uchraydigan xatolar {#mistakes}

- **Kvotani oʻchirish yoki kattalashtirish.** Kvotani odatda klaster maʼmuri qoʻyadi; vazifa — uning ichiga sigʻish.
- **Xatoni poddan qidirish.** Pod yaratilmagan boʻlsa, sabab ReplicaSet hodisalarida.
- **Notoʻgʻri turdagi qiymat berish.** Kvota `limits.*` ni sanasa, `requests` ning oʻzi yetmaydi (va aksincha). Xabardagi `must specify …` roʻyxatiga qarang.
- **Juda katta qiymat berish.** Har bir pod qiymati replikalar soniga koʻpaytiriladi; yigʻindi `Hard` dan oshmasligi kerak.

## Xulosa {#recap}

- ResourceQuota namespace dagi yigʻindini cheklaydi; `kubectl describe resourcequota` `Used` va `Hard` ni koʻrsatadi.
- Hisoblash resurslariga kvota bor joyda har bir konteyner tegishli `requests` yoki `limits` ni aytishi shart.
- Deployment podi yaratilmasa, `kubectl describe replicaset` dagi `FailedCreate` hodisasini oʻqing.
- Yechim ikki xil: konteynerga `resources` berish yoki LimitRange bilan namespace ga standart qiymat qoʻyish.

::lab{id=k8s-resource-quota}
