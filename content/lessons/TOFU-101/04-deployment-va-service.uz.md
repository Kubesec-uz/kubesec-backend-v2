---
kind: lesson
course: TOFU-101
module: 2
slug: deployment-va-service
locale: uz
title: "Deployment va Service OpenTofu bilan"
summary: "kubernetes_deployment_v1 va kubernetes_service_v1 resurslari: ConfigMap ni volume sifatida ulash, Service selektorini pod yorliqlariga moslash va apply muvaffaqiyatli oʻtsa ham sayt javob bermasa, sababini topish."
duration: 25m
level: 2
goals:
  - "kubernetes_deployment_v1 da nusxalar soni, selektor va pod shablonini yozish"
  - "ConfigMap ni volume va volume_mount bloklari bilan konteynerga ulash"
  - "kubernetes_service_v1 da selector, port va target_port ni toʻgʻri berish"
  - "Service podlarni topmayotganini EndpointSlice va yorliqlar orqali aniqlash"
sources:
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_deployment_v1 (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/deployment_v1.md"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_service_v1 (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/service_v1.md"}
  - {title: "hashicorp/kubernetes 3.6.0: kubernetes_config_map_v1 (OpenTofu Registry)", url: "https://api.opentofu.org/registry/docs/providers/hashicorp/kubernetes/v3.6.0/resources/config_map_v1.md"}
  - {title: "Kubernetes: Service", url: "https://kubernetes.io/docs/concepts/services-networking/service/"}
  - {title: "Kubernetes: DNS for Services and Pods", url: "https://kubernetes.io/docs/concepts/services-networking/dns-pod-service/"}
  - {title: "OpenTofu: Resource Behavior (dependencies)", url: "https://opentofu.org/docs/language/resources/behavior/"}
  - {title: "OpenTofu: Command validate", url: "https://opentofu.org/docs/cli/commands/validate/"}
relatedLabs: [tofu-deployment-service]
lastChecked: 2026-12-23
toolVersions: [{tool: OpenTofu, version: "1.13.12"}, {tool: "hashicorp/kubernetes provider", version: "3.6.0"}, {tool: kubectl, version: "1.36.8"}]
---
## Avval nimani bilish kerak {#prerequisites}

Deployment, Service va yorliq (label) tushunchalari; oldingi darslardagi `tofu init`, `plan`, `apply`. Misolda `s21-tofu-web` namespace i oldindan yaratilgan va unda sinov uchun `tester` nomli busybox podi (`sleep` bilan) ishlab turibdi. Lablarda shunday pod `client` nomi bilan tayyor beriladi.

## YAML dan HCL ga {#yaml-to-hcl}

`kubernetes_deployment_v1` resursi Deployment manifestining tuzilishini takrorlaydi, faqat ikki qoidani yodda tuting:

- maydon nomlari `snake_case` da yoziladi: `matchLabels` → `match_labels`, `mountPath` → `mount_path`, `targetPort` → `target_port`;
- ichki obyektlar tenglik belgisisiz **blok** sifatida yoziladi (`spec { … }`, `container { … }`), map qiymatlar esa `=` bilan (`labels = { … }`).

## Amaliy misol: hujjatlar sayti {#example}

`docs` nomli sayt yaratamiz: sahifa ConfigMap da, uni nginx koʻrsatadi, Service esa 8080-portda ochadi. `~/tofu/docs/main.tf` (boshidagi `terraform` va `provider` bloklari oldingi darslardagidek):

```hcl title="main.tf"
locals {
  nginx_image = "{registry}/library/nginx:1.30-alpine@sha256:83cc137be6094da4a311e2882a048eb15d463ff06250f4c05dd611d27468bdce"
  labels      = { app = "docs" }
}

resource "kubernetes_config_map_v1" "page" {
  metadata {
    name      = "docs-page"
    namespace = "s21-tofu-web"
  }
  data = {
    "index.html" = "<h1>Hujjatlar</h1>\n"
  }
}

resource "kubernetes_deployment_v1" "docs" {
  metadata {
    name      = "docs"
    namespace = "s21-tofu-web"
  }
  spec {
    replicas = 2
    selector {
      match_labels = local.labels
    }
    template {
      metadata {
        labels = local.labels
      }
      spec {
        container {
          name  = "nginx"
          image = local.nginx_image
          port {
            container_port = 80
          }
          volume_mount {
            name       = "page"
            mount_path = "/usr/share/nginx/html"
          }
        }
        volume {
          name = "page"
          config_map {
            name = kubernetes_config_map_v1.page.metadata[0].name
          }
        }
      }
    }
  }
}

resource "kubernetes_service_v1" "docs" {
  metadata {
    name      = "docs"
    namespace = "s21-tofu-web"
  }
  spec {
    selector = { app = "hujjat" }
    port {
      port        = 8080
      target_port = 80
    }
  }
}
```

> [!NOTE] Tasvir manzili
> Lab ichida internet yoʻq, tasvirlar faqat ichki koʻzgudan olinadi. `{registry}` oʻrnida lab bergan `main.tf` dagi tayyor manzil turadi (lablarda `local.nginx_image` oldindan yozilgan). Sinov muhitida shu tasvir `docker.io` dan olingan.

Uch narsaga qarang:

- `volume` blokidagi `name` bilan `volume_mount` dagi `name` bir xil (`page`) boʻlishi shart. ConfigMap dagi `index.html` kaliti konteynerda `/usr/share/nginx/html` ichida fayl boʻlib koʻrinadi.
- `selector.match_labels` va `template.metadata.labels` bitta `local.labels` dan olingan, shuning uchun ular hech qachon farq qilmaydi.
- Service da `port` — Service ochadigan port, `target_port` — podlardagi port.

Service ning `selector` qiymatida ataylab xato qoldirilgan. Qoʻllaymiz:

```terminal
$ tofu validate
Success! The configuration is valid.
$ tofu apply -auto-approve
…
Plan: 3 to add, 0 to change, 0 to destroy.
kubernetes_config_map_v1.page: Creating...
kubernetes_service_v1.docs: Creating...
kubernetes_config_map_v1.page: Creation complete after 0s [id=s21-tofu-web/docs-page]
kubernetes_service_v1.docs: Creation complete after 0s [id=s21-tofu-web/docs]
kubernetes_deployment_v1.docs: Creating...
kubernetes_deployment_v1.docs: Creation complete after 2s [id=s21-tofu-web/docs]

Apply complete! Resources: 3 added, 0 changed, 0 destroyed.
```

Deployment ConfigMap dan keyin yaratildi, chunki unga havola qiladi. `kubernetes_deployment_v1` sukut boʻyicha rollout tugashini kutadi (`wait_for_rollout`, sukut qiymati `true`), shuning uchun `Creation complete` podlar tayyor boʻlganini ham bildiradi.

## Apply oʻtdi, sayt javob bermayapti {#debugging}

`tofu validate` ham, `tofu apply` ham xatosiz oʻtdi. Lekin:

```terminal
$ kubectl -n s21-tofu-web exec tester -- wget -qO- -T 5 http://docs:8080/
wget: can't connect to remote host (10.96.176.81): Connection refused
command terminated with exit code 1
```

OpenTofu konfiguratsiyaning mantiqan toʻgʻriligini tekshirmaydi: Service yaratildi, lekin u hech bir podga yoʻnaltirmayapti. Buni Service ning EndpointSlice idan koʻrish mumkin:

```terminal
$ kubectl -n s21-tofu-web get endpointslices -l kubernetes.io/service-name=docs
NAME         ADDRESSTYPE   PORTS     ENDPOINTS   AGE
docs-ps6cs   IPv4          <unset>   <unset>     3s
$ kubectl -n s21-tofu-web get service docs -o jsonpath="{.spec.selector}"
{"app":"hujjat"}
$ kubectl -n s21-tofu-web get pods --show-labels
NAME                   READY   STATUS    RESTARTS   AGE   LABELS
docs-fd5596bbf-9pztm   1/1     Running   0          2s    app=docs,pod-template-hash=fd5596bbf
docs-fd5596bbf-wqdmw   1/1     Running   0          2s    app=docs,pod-template-hash=fd5596bbf
tester                 1/1     Running   0          4s    run=tester
```

Selektor `app=hujjat` ni qidiryapti, podlarda esa `app=docs`. `kubectl get endpoints docs` ham shuni koʻrsatadi (`ENDPOINTS` ustunida `<none>`), lekin Kubernetes 1.36 da u `Warning: v1 Endpoints is deprecated in v1.33+; use discovery.k8s.io/v1 EndpointSlice` ogohlantirishini chiqaradi.

Tuzatish konfiguratsiyada qilinadi: `selector = local.labels`.

```terminal
$ tofu plan
…
  # kubernetes_service_v1.docs will be updated in-place
  ~ resource "kubernetes_service_v1" "docs" {
        id                     = "s21-tofu-web/docs"
        # (2 unchanged attributes hidden)

      ~ spec {
          ~ selector                          = {
              ~ "app" = "hujjat" -> "docs"
            }
…
Plan: 0 to add, 1 to change, 0 to destroy.
…
$ tofu apply -auto-approve
…
Apply complete! Resources: 0 added, 1 changed, 0 destroyed.
$ kubectl -n s21-tofu-web get endpointslices -l kubernetes.io/service-name=docs
NAME         ADDRESSTYPE   PORTS   ENDPOINTS                 AGE
docs-ps6cs   IPv4          80      10.244.0.27,10.244.0.28   4s
$ kubectl -n s21-tofu-web exec tester -- wget -qO- -T 5 http://docs:8080/
<h1>Hujjatlar</h1>
$ kubectl -n s21-tofu-web exec tester -- wget -qO- -T 5 http://docs.s21-tofu-web.svc.cluster.local:8080/
<h1>Hujjatlar</h1>
```

Service ning toʻliq DNS nomi `NOM.NAMESPACE.svc.cluster.local` koʻrinishida; shu namespace dagi pod uchun qisqa nom (`docs`) ham yetarli, chunki podning DNS qidiruv roʻyxatida oʻz namespace i bor. IP manzillar va pod nomlari sizda boshqacha boʻladi.

> [!WARNING] Tekshirish joyi
> Soʻrovni klaster ichidagi poddan yuboring (`kubectl exec`). Lab tekshiruvi ham sahifani namespace dagi `client` podidan soʻraydi. [TEKSHIRISH] Lab terminalining oʻzidan Service ga murojaat qilishni va tekshiruv natijasini bu muhitda sinab boʻlmadi.

## Koʻp uchraydigan xatolar {#common-mistakes}

- **Selektor pod yorliqlariga mos emas.** Apply muvaffaqiyatli, EndpointSlice boʻsh, ulanish rad etiladi.
- **`volume` va `volume_mount` nomlari har xil** yoki ConfigMap nomi notoʻgʻri.
- **Sahifa boshqa katalogga ulangan.** nginx tasviri sahifalarni `/usr/share/nginx/html` dan oladi.
- **`port` va `target_port` ni almashtirib qoʻyish.** Mijoz `port` ga murojaat qiladi, konteyner `target_port` da tinglaydi.
- **Deployment ni `kubectl apply` bilan yaratish.** Sayt ishlaydi, lekin uni OpenTofu yozmagan boʻladi.

## Xulosa {#recap}

- HCL da maydonlar `snake_case`, ichki obyektlar blok.
- Bitta `locals` qiymatidan selektor ham, pod yorliqlari ham, Service selektori ham olinsa, ular bir-biriga mos qoladi.
- `tofu apply` ning muvaffaqiyati ilovaning ishlashini bildirmaydi: EndpointSlice va poddan yuborilgan soʻrov bilan tekshiring.
- Xatoni klasterda emas, konfiguratsiyada tuzating va qayta `apply` qiling.

::lab{id=tofu-deployment-service}
