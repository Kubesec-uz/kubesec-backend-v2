---
kind: lesson
course: K8S-SEC-201
module: 4
slug: secret-yaratish-va-kochirish
locale: en
title: "Secrets: creating one, giving it to a pod, and moving a value out of a ConfigMap"
summary: "Keeping a confidential value in a Secret: kubectl create secret generic, passing it to a pod through env, what a pod looks like when a Secret or a key is missing, and fully moving a value left in plain sight in a ConfigMap into a Secret."
duration: 25m
level: 2
goals:
  - "Explain how a ConfigMap differs from a Secret and that base64 is not encryption"
  - "Create a Secret from a file or a string under the key name that is needed"
  - "Use events to spot a pod whose Secret or key was not found"
  - "Switch an app's variable from a ConfigMap to a Secret"
  - "Check that no copy of the confidential value is left in a ConfigMap in any form"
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
## What you need to know first {#prerequisites}

You should know what a Deployment and its pod template are, how to give a container an environment variable (`env`), and what a ConfigMap is. `kubectl auth can-i` from the RBAC lesson will be useful too.

## ConfigMap and Secret {#configmap-vs-secret}

Both keep key-value pairs and are passed to a pod in the same way. The difference is in what they are for. According to the documentation, a ConfigMap provides neither secrecy nor encryption; confidential data belongs in a Secret.

The difference that matters most in practice is that **permissions are separate**. A Secret is a resource type of its own, so RBAC gives access to it separately. The built-in `view` role, for example, shows ConfigMaps but not Secrets.

> [!SECURITY] base64 is not encryption
> A Secret's value is stored as base64. That is an encoding, and anyone can reverse it. By default Secrets sit unencrypted in the cluster's data store (etcd). The protection lies in who has permission to read the Secret. Do not put a Secret's manifest in a Git repository.

## Creating a Secret {#create}

The two main ways:

```bash
kubectl create secret generic <name> --from-literal=<key>=<value>
kubectl create secret generic <name> --from-file=<key>=<file>
```

If you write `--from-file=<file>` with no key, the key's name becomes the **file name**. The app, however, expects one exact key name, and this is the most common source of mistakes.

## Worked example: a pod waiting for its Secret {#example}

_Pod names, IP addresses, times and `AGE` values in the output come from the lesson environment; yours will differ. [TEKSHIRISH: the exact values in a lab environment were not seen.]_

The `xabar` Deployment in the `s21-sec-sec` namespace takes three variables:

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

The `smtp-auth` Secret does not exist yet. The pod is created, but its container does not start:

```terminal
$ kubectl -n s21-sec-sec get pods
NAME                     READY   STATUS                       RESTARTS   AGE
xabar-866888b65f-jktc9   0/1     CreateContainerConfigError   0          10s
$ kubectl -n s21-sec-sec describe pod -l app=xabar | tail -n 5
…
  Warning  Failed     9s (x2 over 9s)  kubelet            spec.containers{xabar}: Error: secret "smtp-auth" not found
```

The password is in the file `smtp-parol.txt`. First we make a mistake on purpose and leave out the key name:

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

`describe` does not show the value, only the key's name and size. The key ended up as `smtp-parol.txt`, while the app expects `parol`. The pod's event changes, but the pod still does not run:

```terminal
$ kubectl -n s21-sec-sec describe pod -l app=xabar | tail -n 3
…
  Warning  Failed     4s (x2 over 19s)   kubelet            spec.containers{xabar}: Error: couldn't find key parol in Secret s21-sec-sec/smtp-auth
```

Fix it with the `<key>=<file>` form:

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

The pod's name did not change: there was no need to delete it. The kubelet retries from time to time and starts the container once the Secret appears (within about 10 seconds in the lesson environment).

To see the stored value (this needs permission to read the Secret):

```terminal
$ kubectl -n s21-sec-sec get secret smtp-auth -o jsonpath="{.data.parol}" | base64 -d; echo
S3hrli-parol!42
```

> [!WARNING] The newline at the end
> `echo parol > fayl` adds a newline character to the end of the file, and it ends up in the Secret too: in the lesson environment a 15-byte password was read from such a file as 16 bytes. Write the file with `printf '%s'` or `echo -n`.

## Moving a value left in plain sight {#move}

`WEBHOOK_TOKEN` is a confidential value, but it sits in a ConfigMap. The `kuzatuvchi` account, which has only the `view` role, can read it, but cannot read a Secret:

```terminal
$ kubectl -n s21-sec-sec get configmap xabar-config -o jsonpath="{.data.WEBHOOK_TOKEN}" --as=system:serviceaccount:s21-sec-sec:kuzatuvchi; echo
tok-3f9a1c7e55d2
$ kubectl auth can-i get secrets -n s21-sec-sec --as=system:serviceaccount:s21-sec-sec:kuzatuvchi
no
```

The move has three parts, and all three are required.

**1. Create the Secret.** Take the value straight from the ConfigMap, without printing it on the screen:

```terminal
$ kubectl -n s21-sec-sec create secret generic xabar-token --from-literal=WEBHOOK_TOKEN="$(kubectl -n s21-sec-sec get configmap xabar-config -o jsonpath="{.data.WEBHOOK_TOKEN}")"
secret/xabar-token created
```

**2. Point the app at the Secret.** In the manifest, write `secretKeyRef` in place of `configMapKeyRef`:

```yaml title="xabar.yaml"
            - name: WEBHOOK_TOKEN
              valueFrom:
                secretKeyRef: { name: xabar-token, key: WEBHOOK_TOKEN }
```

**3. Remove the value from the ConfigMap.** Delete the `WEBHOOK_TOKEN` line from the ConfigMap in the same manifest and apply everything:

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

Now check: does the app get the value, does it come from the Secret, and is any trace left in the ConfigMaps?

```terminal
$ kubectl -n s21-sec-sec exec deploy/xabar -- sh -c "echo \$WEBHOOK_TOKEN \$SMTP_HOST"
tok-3f9a1c7e55d2 smtp.example.com
$ kubectl -n s21-sec-sec get deployment xabar -o jsonpath="{.spec.template.spec.containers[0].env[1]}"; echo
{"name":"WEBHOOK_TOKEN","valueFrom":{"secretKeyRef":{"key":"WEBHOOK_TOKEN","name":"xabar-token"}}}
$ kubectl -n s21-sec-sec get configmaps -o yaml | grep -c "tok-3f9a1c7e55d2"
0
```

To turn every key of a Secret into a variable at once, use `envFrom` instead of `env`: `envFrom: [{secretRef: {name: xabar-token}}]`. The key name then becomes the variable name.

> [!WARNING] A patch can leave a trace
> If a ConfigMap was created with `kubectl apply`, its `kubectl.kubernetes.io/last-applied-configuration` annotation keeps the whole previous manifest. In the lesson environment, when the key was removed with `kubectl patch`, `.data` was cleaned but the token stayed in that annotation; it disappeared once the corrected manifest was applied with `kubectl apply`. So check the whole `-o yaml` output with `grep`, not only `.data`.

One more thing: someone may already have copied a value that was lying in the open. On a real system such a key is replaced with a new one after the move.

## Common mistakes {#mistakes}

- **The key name does not match.** `secretKeyRef.key` and the key in the Secret must be the same, letter for letter.
- **Another namespace.** A pod reads a Secret only from its own namespace; do not forget `-n`.
- **Half a move.** The Secret was created and the app points at it, but the value stayed in the ConfigMap: the leak goes on.
- **The new value does not show.** An environment variable is read when the container starts. After the Secret was changed, the pod in the lesson environment showed the old value, and the new one after `kubectl rollout restart deployment xabar`.
- **Typing the value on the command line.** `--from-literal=…=<password>` stays in the shell history; take the value from a file or from a command's output.

## Recap {#recap}

- A confidential value belongs in a Secret; a ConfigMap does not provide secrecy.
- `kubectl create secret generic <name> --from-file=<key>=<file>`: always write the key name explicitly.
- `CreateContainerConfigError` → `kubectl describe pod`: the event says whether the Secret or the key is missing.
- A move = create the Secret + `secretKeyRef` + remove from the ConfigMap + check.
- base64 is not protection; RBAC is.

::lab{id=sec-secret-create}

::lab{id=sec-secret-leak}
