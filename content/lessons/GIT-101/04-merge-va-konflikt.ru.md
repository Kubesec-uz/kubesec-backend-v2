---
kind: lesson
course: GIT-101
module: 2
slug: merge-va-konflikt
locale: ru
title: "Merge и разрешение конфликта"
summary: "Объединяем две ветки командой git merge, учимся читать маркеры конфликта и правильно разрешать конфликт вручную."
duration: 20m
level: 2
goals:
  - "Объяснить разницу между fast-forward и коммитом слияния"
  - "Сказать, когда и почему возникает конфликт"
  - "Прочитать маркеры конфликта и исправить файл вручную"
  - "Завершить слияние через git add и git commit или отменить его через git merge --abort"
sources:
  - {title: "git-merge", url: "https://git-scm.com/docs/git-merge"}
  - {title: "Pro Git: Basic Branching and Merging", url: "https://git-scm.com/book/en/v2/Git-Branching-Basic-Branching-and-Merging"}
  - {title: "gitrevisions", url: "https://git-scm.com/docs/gitrevisions"}
  - {title: "git-push", url: "https://git-scm.com/docs/git-push"}
relatedLabs: [git-merge-conflict]
lastChecked: 2026-12-23
toolVersions: [{tool: git, version: "2.56.1"}]
---
## Что нужно знать заранее {#prerequisites}

Создание ветки и переключение на неё (урок 2), `git log --oneline --graph` и `git show <коммит>:<файл>` (урок 3).

## Что делает merge {#what-merge-does}

`git merge <ветка>` добавляет изменения указанной ветки в текущую. Результат бывает двух видов:

- **Fast-forward.** Если текущая ветка является предком вливаемой, объединять нечего: Git сдвигает указатель ветки вперёд и не создаёт нового коммита.
- **Коммит слияния** (merge commit). Если новые коммиты есть в обеих ветках, Git объединяет их и создаёт новый коммит с двумя родителями.

Если две ветки изменили разные места одного файла, Git объединит их сам. Если же одно место изменено по-разному, Git не может знать, какой вариант верный. Это **конфликт**: Git останавливается и оставляет решение вам.

## Пример: репозиторий taomnoma {#example}

В репозитории `taomnoma` на сервере, кроме `main`, есть две ветки:

```terminal
$ cd ~/taomnoma
$ git log --oneline --graph --all
* 510f192 Osh narxi va ish vaqti
| * 37f2a18 Narxlar yangilandi
|/  
| * 1a499b6 Ichimliklar ro'yxati
|/  
* a9c9e0f Boshlang'ich commit
```

Ветка `ichimliklar` только добавила новый файл. Вольём её в `main`:

```terminal
$ git merge --no-edit origin/ichimliklar
Merge made by the 'ort' strategy.
 ichimliklar.txt | 2 ++
 1 file changed, 2 insertions(+)
 create mode 100644 ichimliklar.txt
```

Так как в `main` есть и свой коммит, был создан коммит слияния. `--no-edit` принимает предложенное Git сообщение, не открывая редактор. `origin/ichimliklar` — локальная копия ветки сервера: чтобы влить её, создавать локальную ветку не нужно.

## Конфликт {#conflict}

И ветка `narxlar`, и `main` изменили цену плова в `menyu.txt`:

```terminal
$ git merge origin/narxlar
Auto-merging menyu.txt
CONFLICT (content): Merge conflict in menyu.txt
Automatic merge failed; fix conflicts and then commit the result.
$ git status
On branch main
Your branch is ahead of 'origin/main' by 2 commits.
  (use "git push" to publish your local commits)

You have unmerged paths.
  (fix conflicts and run "git commit")
  (use "git merge --abort" to abort the merge)

Unmerged paths:
  (use "git add <file>..." to mark resolution)
	both modified:   menyu.txt

no changes added to commit (use "git add" and/or "git commit -a")
```

Коммит слияния не создан: процесс стоит на паузе, пока вы не разрешите конфликт. Внутри файла Git отметил место конфликта:

```terminal
$ cat menyu.txt
<<<<<<< HEAD
osh=38000
=======
osh=40000
>>>>>>> origin/narxlar
somsa=8000
choy=3000
non=5000
```

- между `<<<<<<< HEAD` и `=======` — вариант текущей ветки (`main`);
- между `=======` и `>>>>>>> origin/narxlar` — вариант вливаемой ветки.

Обратите внимание на последнюю строку: цену лепёшки меняла только `narxlar`, поэтому Git сам принял `non=5000`. Конфликт возник только в строке, которую изменили обе стороны.

Полный вариант каждой стороны можно посмотреть без маркеров:

```terminal
$ git show main:menyu.txt
osh=38000
somsa=8000
choy=3000
non=4000
$ git show origin/narxlar:menyu.txt
osh=40000
somsa=8000
choy=3000
non=5000
```

## Разрешение {#resolve}

Допустим, новая цена должна быть как в `narxlar`. Откройте файл в редакторе (`nano menyu.txt` или `vi menyu.txt`), оставьте нужную строку и удалите все три строки с маркерами. Результат:

```terminal
$ cat menyu.txt
osh=40000
somsa=8000
choy=3000
non=5000
```

Затем отметьте файл как разрешённый и завершите слияние:

```terminal
$ git add menyu.txt
$ git status
On branch main
Your branch is ahead of 'origin/main' by 2 commits.
  (use "git push" to publish your local commits)

All conflicts fixed but you are still merging.
  (use "git commit" to conclude merge)

Changes to be committed:
	modified:   menyu.txt

$ git commit --no-edit
[main f31a67b] Merge remote-tracking branch 'origin/narxlar'
$ git push origin main
To git://git.git.svc.cluster.local/taomnoma.git
   510f192..f31a67b  main -> main
```

В истории сохранились коммиты обеих веток:

```terminal
$ git log --oneline --graph
*   f31a67b Merge remote-tracking branch 'origin/narxlar'
|\  
| * 37f2a18 Narxlar yangilandi
* |   fdae127 Merge remote-tracking branch 'origin/ichimliklar'
|\ \  
| * | 1a499b6 Ichimliklar ro'yxati
| |/  
* / 510f192 Osh narxi va ish vaqti
|/  
* a9c9e0f Boshlang'ich commit
```

> [!NOTE] Путь назад
> Если запутались, `git merge --abort` восстанавливает состояние до слияния, и всё можно начать заново. Поэтому начинайте слияние с чистым рабочим каталогом: если есть незакоммиченные изменения, `--abort` не всегда сможет их восстановить.

## Частые ошибки {#mistakes}

- **Маркеры остались в файле.** Файл, закоммиченный со строками `<<<<<<<`, `=======`, `>>>>>>>`, испорчен. Перед `git add` проверьте его командой `cat`.
- **Одну сторону берут вслепую.** `git merge -X ours` в конфликтных местах всегда выбирает вариант текущей ветки. Если задание требует значение другой стороны, результат будет неверным. Читайте и разрешайте каждый конфликт.
- **Коммит без `git add`.** Git отказывает: `error: Committing is not possible because you have unmerged files.` Сначала `git add <файл>`.
- **Забыли push.** Слияние произошло только в вашей копии. Нужен `git push origin main`.

## Итоги {#recap}

- `git merge <ветка>` добавляет изменения в текущую ветку: через fast-forward или коммит слияния.
- Конфликт возникает, когда одно место изменено по-разному. Сверху вариант `HEAD`, снизу вариант вливаемой ветки.
- Порядок: правка файла → удаление маркеров → `git add` → `git commit` → `git push`.

## Практика {#practice}

В лабораторной две ветки изменили один файл настроек: вы объедините их и возьмёте каждое значение с той стороны, которая указана в задании.

::lab{id=git-merge-conflict}
