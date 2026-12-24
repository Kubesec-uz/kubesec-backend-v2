---
kind: lesson
course: TOFU-101
module: 2
slug: deployment-va-service
locale: en
title: "A Deployment and a Service with OpenTofu"
summary: "The kubernetes_deployment_v1 and kubernetes_service_v1 resources: mounting a ConfigMap as a volume, matching the Service selector to the pod labels, and finding the cause when apply succeeds but the site does not answer."
duration: 25m
level: 2
goals:
  - "Write the replica count, the selector and the pod template in kubernetes_deployment_v1"
  - "Mount a ConfigMap into a container with the volume and volume_mount blocks"
  - "Set selector, port and target_port correctly in kubernetes_service_v1"
  - "Use the EndpointSlice and the labels to see that a Service finds no pods"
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
## What you need to know first {#prerequisites}

What a Deployment, a Service and a label are; `tofu init`, `plan`, `apply` from the earlier lessons. In the example the namespace `s21-tofu-web` already exists, and a busybox pod named `tester` (running `sleep`) runs in it for testing. In the labs such a pod is provided under the name `client`.

## From YAML to HCL {#yaml-to-hcl}

The `kubernetes_deployment_v1` resource follows the structure of a Deployment manifest; just remember two rules:

- field names are written in `snake_case`: `matchLabels` → `match_labels`, `mountPath` → `mount_path`, `targetPort` → `target_port`;
- nested objects are written as **blocks** without an equals sign (`spec { … }`, `container { … }`), and map values with `=` (`labels = { … }`).

## Worked example: a documentation site {#example}

We create a site named `docs`: the page is in a ConfigMap, nginx serves it, and a Service exposes it on port 8080. `~/tofu/docs/main.tf` (the `terraform` and `provider` blocks at the top are the same as in the earlier lessons):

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

> [!NOTE] The image address
> A lab has no internet; images come only from the internal mirror. In place of `{registry}` there is the ready address from the `main.tf` that the lab gives you (in the labs `local.nginx_image` is already written). In the test environment this image was pulled from `docker.io`.

Look at three things:

- The `name` in the `volume` block and the `name` in `volume_mount` must be the same (`page`). The ConfigMap's key `index.html` appears in the container as a file in `/usr/share/nginx/html`.
- `selector.match_labels` and `template.metadata.labels` come from one `local.labels`, so they can never differ.
- In the Service, `port` is the port the Service exposes and `target_port` is the port on the pods.

The Service's `selector` has a mistake left in it on purpose. We apply:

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

The Deployment was created after the ConfigMap because it refers to it. By default `kubernetes_deployment_v1` waits for the rollout to complete (`wait_for_rollout`, `true` by default), so `Creation complete` also means the pods are ready.

## Apply succeeded, the site does not answer {#debugging}

Both `tofu validate` and `tofu apply` passed without errors. But:

```terminal
$ kubectl -n s21-tofu-web exec tester -- wget -qO- -T 5 http://docs:8080/
wget: can't connect to remote host (10.96.176.81): Connection refused
command terminated with exit code 1
```

OpenTofu does not check whether the configuration makes sense: the Service was created, but it routes to no pod. You can see this in the Service's EndpointSlice:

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

The selector looks for `app=hujjat`, and the pods have `app=docs`. `kubectl get endpoints docs` shows the same (`<none>` in the `ENDPOINTS` column), but in Kubernetes 1.36 it prints the warning `Warning: v1 Endpoints is deprecated in v1.33+; use discovery.k8s.io/v1 EndpointSlice`.

The fix is made in the configuration: `selector = local.labels`.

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

The full DNS name of a Service has the form `NAME.NAMESPACE.svc.cluster.local`; for a pod in the same namespace the short name (`docs`) is enough, because the pod's DNS search list includes its own namespace. Your IP addresses and pod names will be different.

> [!WARNING] Where to test from
> Send the request from a pod inside the cluster (`kubectl exec`). The lab's check also requests the page from the `client` pod in the namespace. [TEKSHIRISH] Reaching a Service from the lab terminal itself, and the check's result, could not be tested in this environment.

## Common mistakes {#common-mistakes}

- **The selector does not match the pod labels.** Apply succeeds, the EndpointSlice is empty, the connection is refused.
- **Different names in `volume` and `volume_mount`**, or a wrong ConfigMap name.
- **The page is mounted into another directory.** The nginx image serves pages from `/usr/share/nginx/html`.
- **Swapping `port` and `target_port`.** The client connects to `port`; the container listens on `target_port`.
- **Creating the Deployment with `kubectl apply`.** The site works, but OpenTofu did not write it.

## Recap {#recap}

- In HCL, fields are in `snake_case` and nested objects are blocks.
- When the selector, the pod labels and the Service selector all come from one `locals` value, they stay in agreement.
- A successful `tofu apply` does not mean the application works: check the EndpointSlice and send a request from a pod.
- Fix the mistake in the configuration, not in the cluster, and run `apply` again.

::lab{id=tofu-deployment-service}
