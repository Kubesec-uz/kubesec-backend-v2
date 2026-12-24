---
kind: lesson
course: GIT-101
module: 1
slug: shoxchalar
locale: ru
title: "Ветки: создание, переключение и отправка на сервер"
summary: "Разбираемся, что такое ветка, как в ней работать и как отправить её на сервер, не трогая main."
duration: 15m
level: 1
goals:
  - "Объяснить, что ветка — это подвижный указатель на коммит"
  - "Создать ветку командой git switch -c и переключаться между ветками"
  - "Отправить ветку на сервер командой git push -u origin <ветка>"
  - "Проверить результат через git branch -vv и git ls-remote"
sources:
  - {title: "Pro Git: Branches in a Nutshell", url: "https://git-scm.com/book/en/v2/Git-Branching-Branches-in-a-Nutshell"}
  - {title: "Pro Git: Remote Branches", url: "https://git-scm.com/book/en/v2/Git-Branching-Remote-Branches"}
  - {title: "git-branch", url: "https://git-scm.com/docs/git-branch"}
  - {title: "git-switch", url: "https://git-scm.com/docs/git-switch"}
  - {title: "git-push", url: "https://git-scm.com/docs/git-push"}
  - {title: "git-ls-remote", url: "https://git-scm.com/docs/git-ls-remote"}
relatedLabs: [git-branch-push]
lastChecked: 2026-12-23
toolVersions: [{tool: git, version: "2.56.1"}]
---
## Что нужно знать заранее {#prerequisites}

Три шага из прошлого урока: `git add`, `git commit`, `git push`. Нужно уметь читать вывод `git status` и `git log --oneline`.

## Что такое ветка {#what-is-a-branch}

Ветка (branch) в Git — это лёгкий подвижный указатель на какой-либо коммит. Когда вы создаёте новый коммит, текущая ветка сама сдвигается вперёд, на него. На какой ветке вы находитесь, Git знает по особому указателю `HEAD`.

Создать ветку дёшево: файлы не копируются, появляется лишь ещё один указатель. Поэтому отдельная ветка под каждую задачу — обычное дело. `main` остаётся в стабильном состоянии, а эксперименты идут в ветке.

Локальные ветки не синхронизируются с сервером сами. Ветку, которую должны увидеть другие, вы отправляете сами, называя её по имени.

## Пример: репозиторий sayohat {#example}

В репозитории `sayohat` два коммита и одна ветка `main`:

```terminal
$ cd ~/sayohat
$ git branch
* main
$ git log --oneline
15c4748 Shaharlar ro'yxati
7d87980 Boshlang'ich commit
```

Звёздочка отмечает текущую ветку. Создадим новую ветку и сразу перейдём на неё:

```terminal
$ git switch -c samarqand
Switched to a new branch 'samarqand'
$ git branch
  main
* samarqand
```

`git switch -c <имя>` делает два дела сразу: создаёт ветку и переключается на неё. `git branch <имя>` только создаёт, но не переключает. Команда `git checkout -b <имя>` из старых руководств работает так же, как `git switch -c`.

Теперь коммит попадает в эту ветку:

```terminal
$ echo "Registon maydoni" > samarqand.txt
$ git add samarqand.txt
$ git commit -m "Samarqand rejasi"
[samarqand e06892e] Samarqand rejasi
 1 file changed, 1 insertion(+)
 create mode 100644 samarqand.txt
```

## Отправка ветки на сервер {#push-branch}

Новая ветка пока есть только у вас. Обычный `git push` её не отправит:

```terminal
$ git push
fatal: The current branch samarqand has no upstream branch.
To push the current branch and set the remote as upstream, use

    git push --set-upstream origin samarqand

To have this happen automatically for branches without a tracking
upstream, see 'push.autoSetupRemote' in 'git help config'.

```

Git сообщает, что у ветки нет пары на сервере (upstream). Укажем имя ветки явно. `-u` (`--set-upstream`) запоминает эту пару:

```terminal
$ git push -u origin samarqand
To git://git.git.svc.cluster.local/sayohat.git
 * [new branch]      samarqand -> samarqand
branch 'samarqand' set up to track 'origin/samarqand'.
```

Знак `*` означает, что на сервере появилась новая ветка. Проверим результат с двух сторон:

```terminal
$ git branch -vv
  main      15c4748 [origin/main] Shaharlar ro'yxati
* samarqand e06892e [origin/samarqand] Samarqand rejasi
$ git ls-remote origin
15c4748750a7ca529ff26ef076e80c830bb9facf	HEAD
15c4748750a7ca529ff26ef076e80c830bb9facf	refs/heads/main
e06892ebe8056bc3fc1f1efae6a1283db2592262	refs/heads/samarqand
```

`git branch -vv` показывает для каждой локальной ветки её пару на сервере. `git ls-remote origin` спрашивает сам сервер: там `main` осталась на старом коммите (`15c4748`), а `samarqand` стоит на новом (`e06892e`).

## main не изменилась {#main-untouched}

Если вернуться на `main`, новый файл исчезнет из рабочего каталога, потому что он есть только в коммите ветки `samarqand`:

```terminal
$ git switch main
Switched to branch 'main'
Your branch is up to date with 'origin/main'.
$ ls
README.md
shaharlar.txt
$ git switch samarqand
Switched to branch 'samarqand'
Your branch is up to date with 'origin/samarqand'.
$ ls
README.md
samarqand.txt
shaharlar.txt
```

При переключении Git приводит рабочий каталог к последнему коммиту выбранной ветки. Файл не удалён: он хранится в коммите.

> [!NOTE] git switch -
> `git switch -` возвращает на предыдущую ветку. Удобно, когда часто переходите между двумя ветками.

## Частые ошибки {#mistakes}

- **Коммит сделан без создания ветки.** Он попадает в `main`. Перед коммитом проверьте, где вы находитесь: `git branch` или `git status`.
- **Отправлена не та ветка.** `git push origin main` отправляет только `main`. Ваша новая ветка на сервер не попадёт. А если в `main` есть лишний коммит, уйдёт и он. Пишите имя ветки, которую отправляете.
- **После `git branch <имя>` забыли переключиться.** Ветка создана, но вы всё ещё на старой.
- **Попытка перейти на несуществующую ветку.** Команда `git switch yoq-shoxcha` отвечает `fatal: invalid reference: yoq-shoxcha`. Для новой ветки нужен `-c`.

## Итоги {#recap}

- Ветка — указатель на коммит. Коммит сдвигает текущую ветку вперёд.
- `git switch -c <имя>` создаёт и переключает, `git switch <имя>` переходит на существующую ветку.
- О сервере всегда пишите явно: `git push -u origin <ветка>`.
- Проверка: `git branch -vv` (локальная сторона), `git ls-remote origin` (сторона сервера).

## Практика {#practice}

В лабораторной вы создадите ветку, сделаете в ней коммит и отправите на сервер только эту ветку.

::lab{id=git-branch-push}
