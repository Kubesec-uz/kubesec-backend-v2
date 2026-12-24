---
kind: lesson
course: GIT-101
module: 1
slug: birinchi-commit-va-push
locale: ru
title: "Первый коммит и push"
summary: "Шаг за шагом смотрим, как изменение попадает из рабочего каталога в индекс, оттуда в коммит и, наконец, на сервер."
duration: 15m
level: 1
goals:
  - "Объяснить разницу между рабочим каталогом, индексом и репозиторием"
  - "По выводу git status сказать, в каком состоянии находится файл"
  - "Создать коммит с помощью git add и git commit"
  - "Отправить коммит на сервер через git push и проверить результат"
sources:
  - {title: "Pro Git: What is Git? (The Three States)", url: "https://git-scm.com/book/en/v2/Getting-Started-What-is-Git%3F"}
  - {title: "Pro Git: Recording Changes to the Repository", url: "https://git-scm.com/book/en/v2/Git-Basics-Recording-Changes-to-the-Repository"}
  - {title: "git-status", url: "https://git-scm.com/docs/git-status"}
  - {title: "git-add", url: "https://git-scm.com/docs/git-add"}
  - {title: "git-commit", url: "https://git-scm.com/docs/git-commit"}
  - {title: "git-push", url: "https://git-scm.com/docs/git-push"}
  - {title: "git-clone", url: "https://git-scm.com/docs/git-clone"}
  - {title: "Pro Git: Remote Branches", url: "https://git-scm.com/book/en/v2/Git-Branching-Remote-Branches"}
relatedLabs: [git-first-commit]
lastChecked: 2026-12-23
toolVersions: [{tool: git, version: "2.56.1"}]
---
## Что нужно знать заранее {#prerequisites}

Достаточно уметь переходить между каталогами в терминале (`cd`), создавать файл и смотреть его содержимое (`echo`, `cat`). Знать что-либо о Git заранее не требуется.

## Три места: рабочий каталог, индекс, репозиторий {#three-places}

В проекте Git файл живёт в трёх местах:

- **Рабочий каталог** (working tree): обычные файлы на диске. Именно их вы редактируете.
- **Индекс** (staging area): место, где записано, что войдёт в следующий коммит.
- **Репозиторий** (каталог Git, `.git`): база данных, в которой лежат коммиты, то есть сохранённые состояния проекта.

Порядок работы состоит из тех же трёх шагов: вы изменяете файл, добавляете нужное изменение в индекс командой `git add`, затем `git commit` навсегда сохраняет состояние индекса в репозитории.

Git делит файлы на два вида. **Отслеживаемые** (tracked) файлы есть в последнем коммите или добавлены в индекс. Все остальные **неотслеживаемые** (untracked): Git их видит, но не включает в коммит, пока вы сами их не добавите.

Есть и четвёртое место: **сервер**. `git clone` копирует репозиторий с сервера на ваш компьютер и запоминает сервер под именем `origin`. Коммит записывается только в вашу копию. Чтобы его увидели другие, нужен `git push`.

## Пример: репозиторий daftar {#example}

Для примера на сервере есть репозиторий `daftar` с одним коммитом. Клонируем его и смотрим состояние:

```terminal
$ git clone git://git.git.svc.cluster.local/daftar.git ~/daftar
Cloning into '/home/student/daftar'...
$ cd ~/daftar
$ git status
On branch main
Your branch is up to date with 'origin/main'.

nothing to commit, working tree clean
$ git log --oneline
c093178 Boshlang'ich commit
```

> [!NOTE] В лабораторных репозиторий уже готов
> В лабораторных по Git репозиторий заранее клонирован в ваш домашний каталог, поэтому писать `git clone` не нужно. Автор коммитов тоже настроен: команда `git config user.name` выводит `Talaba`.

Создадим новый файл и посмотрим, что скажет `git status`:

```terminal
$ echo "1. Git asoslarini o'rganish" > reja.txt
$ git status
On branch main
Your branch is up to date with 'origin/main'.

Untracked files:
  (use "git add <file>..." to include in what will be committed)
	reja.txt

nothing added to commit but untracked files present (use "git add" to track)
```

Файл находится в списке `Untracked files`: Git его увидел, но пока не отслеживает. Добавим его в индекс:

```terminal
$ git add reja.txt
$ git status
On branch main
Your branch is up to date with 'origin/main'.

Changes to be committed:
  (use "git restore --staged <file>..." to unstage)
	new file:   reja.txt

```

Теперь файл стоит под `Changes to be committed`: именно это войдёт в следующий коммит. Создаём коммит. После `-m` пишется сообщение коммита:

```terminal
$ git commit -m "Reja qo'shildi"
[main fc43a45] Reja qo'shildi
 1 file changed, 1 insertion(+)
 create mode 100644 reja.txt
$ git log --oneline
fc43a45 Reja qo'shildi
c093178 Boshlang'ich commit
```

`fc43a45` — это сокращённый хеш коммита, то есть его имя. У коммита, который создадите вы, хеш будет другим.

## Коммит ещё не на сервере {#local-vs-server}

Теперь `git status` сообщает кое-что новое:

```terminal
$ git status
On branch main
Your branch is ahead of 'origin/main' by 1 commit.
  (use "git push" to publish your local commits)

nothing to commit, working tree clean
$ git log --oneline origin/main
c093178 Boshlang'ich commit
```

`origin/main` — это состояние ветки `main` на сервере, каким вы видели его в последний раз. Оно отстаёт от вашей `main` на один коммит. Отправим коммит на сервер:

```terminal
$ git push origin main
To git://git.git.svc.cluster.local/daftar.git
   c093178..fc43a45  main -> main
$ git status
On branch main
Your branch is up to date with 'origin/main'.

nothing to commit, working tree clean
```

В команде `git push origin main` слово `origin` говорит, куда отправлять, а `main` — какую ветку. Строка `c093178..fc43a45  main -> main` показывает, что `main` на сервере перешла со старого коммита на новый. В терминале Git перед этими строками выводит ещё и строки о ходе отправки.

## Изменение существующего файла {#modify}

Даже если изменить отслеживаемый файл, изменение само в индекс не попадёт:

```terminal
$ echo "2. Shoxchalar bilan ishlash" >> reja.txt
$ git status --short
 M reja.txt
$ git diff
diff --git a/reja.txt b/reja.txt
index 7e01fe7..2b3bffd 100644
--- a/reja.txt
+++ b/reja.txt
@@ -1 +1,2 @@
 1. Git asoslarini o'rganish
+2. Shoxchalar bilan ishlash
```

В коротком формате два столбца: левый показывает состояние индекса, правый — состояние рабочего каталога. ` M` значит, что изменение есть только в рабочем каталоге. `git diff` показывает изменения, ещё не добавленные в индекс, а `git diff --staged` — изменения в индексе, то есть готовые к коммиту. Дальше те же три шага: `git add reja.txt`, `git commit -m "..."`, `git push`.

## Частые ошибки {#mistakes}

- **Забыли `git add`.** Тогда `git commit` ничего не создаёт и отвечает `no changes added to commit`. Сначала `git add`, потом коммит.
- **Забыли push.** Коммит создан, но сервер остался в старом состоянии. Признак: строка `Your branch is ahead of 'origin/main'` в `git status`.
- **Файл изменили ещё раз после `git add`.** В индексе лежит состояние файла на момент `git add`. Чтобы новое изменение вошло в коммит, выполните `git add` ещё раз.
- **Не указали `-m`.** Тогда Git открывает редактор для сообщения (в среде лабораторных это `vi`). Для короткого сообщения удобнее `-m "сообщение"`.

## Итоги {#recap}

- Путь изменения: рабочий каталог → `git add` → индекс → `git commit` → репозиторий → `git push` → сервер.
- `git status` на каждом шаге говорит, где находится файл, а `git log --oneline` показывает историю.
- `origin/main` — известное вам состояние сервера. Командой `git log --oneline origin/main` вы проверяете, что push дошёл.

## Практика {#practice}

Теперь выполните эти шаги сами в лабораторной: новый файл, коммит и push.

::lab{id=git-first-commit}
