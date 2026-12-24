---
kind: lesson
course: GIT-101
module: 1
slug: tarix-va-teglar
locale: ru
title: "Чтение истории и теги: git log, git show, git tag"
summary: "Учимся находить нужный коммит в истории, смотреть старое состояние файла, отмечать важный коммит аннотированным тегом и отправлять тег на сервер."
duration: 20m
level: 1
goals:
  - "Фильтровать git log по файлу, автору и сообщению"
  - "Читать буквы A, M, D в выводе --name-status"
  - "Смотреть коммит и старое состояние файла через git show"
  - "Создать аннотированный тег и отличить его от лёгкого (lightweight)"
  - "Отправить тег на сервер отдельной командой"
sources:
  - {title: "git-log", url: "https://git-scm.com/docs/git-log"}
  - {title: "git-show", url: "https://git-scm.com/docs/git-show"}
  - {title: "gitrevisions", url: "https://git-scm.com/docs/gitrevisions"}
  - {title: "git-tag", url: "https://git-scm.com/docs/git-tag"}
  - {title: "Pro Git: Tagging", url: "https://git-scm.com/book/en/v2/Git-Basics-Tagging"}
  - {title: "git-ls-remote", url: "https://git-scm.com/docs/git-ls-remote"}
  - {title: "git (pager)", url: "https://git-scm.com/docs/git"}
relatedLabs: [git-log-find, git-tag-release]
lastChecked: 2026-12-23
toolVersions: [{tool: git, version: "2.56.1"}]
---
## Что нужно знать заранее {#prerequisites}

Что такое коммит и push (урок 1) и как читать вывод `git log --oneline`.

## История отвечает на вопросы {#why}

История — не просто список. В ней находят ответы на вопросы вроде «кто и когда удалил этот файл?» или «каким раньше было это значение?». Для этого нужны две команды: `git log` отбирает коммиты, `git show` показывает содержимое одного коммита или файла.

> [!NOTE] Длинный вывод
> В терминале Git открывает длинный вывод в программе постраничного просмотра (в среде лабораторных это `less`). Вниз листаете клавишей `Space`, выходите клавишей `q`.

## Пример: репозиторий oshxona {#example}

В репозитории `oshxona` семь коммитов трёх авторов:

```terminal
$ cd ~/oshxona
$ git log --oneline
bcfa667 README to'ldirildi
7493041 Palov: guruch yana ko'paytirildi
a8db5b9 Somsa: pishirish vaqti
36ff567 Keraksiz fayl olib tashlandi
0412d63 Palov: guruch ko'paytirildi
9f6cfa3 Somsa retsepti qo'shildi
157de8d Boshlang'ich tuzilma
```

Самый новый коммит сверху. Способы сузить список:

```terminal
$ git log --oneline -- palov.txt
7493041 Palov: guruch yana ko'paytirildi
0412d63 Palov: guruch ko'paytirildi
157de8d Boshlang'ich tuzilma
$ git log --oneline --author=Sardor
a8db5b9 Somsa: pishirish vaqti
9f6cfa3 Somsa retsepti qo'shildi
$ git log --oneline --reverse -- palov.txt
157de8d Boshlang'ich tuzilma
0412d63 Palov: guruch ko'paytirildi
7493041 Palov: guruch yana ko'paytirildi
```

| Вариант | Что делает |
|---|---|
| `-- <файл>` | только коммиты, относящиеся к этому файлу |
| `--author=<шаблон>` | по автору |
| `--grep=<шаблон>` | по сообщению коммита |
| `-<число>` | только первые `<число>` коммитов |
| `--reverse` | выбранные коммиты в обратном порядке, самый старый сверху |

## Что изменилось в каждом коммите {#name-status}

`--name-status` под каждым коммитом пишет изменённые файлы и букву состояния:

```terminal
$ git log --oneline --name-status -- qaydlar.txt
36ff567 Keraksiz fayl olib tashlandi
D	qaydlar.txt
157de8d Boshlang'ich tuzilma
A	qaydlar.txt
```

`A` (Added) — файл добавлен, `M` (Modified) — изменён, `D` (Deleted) — удалён. Значит, `qaydlar.txt` появился в первом коммите и был удалён в `36ff567`. `--diff-filter` отбирает по этим буквам: например, `git log --oneline --diff-filter=A -- somsa.txt` выводит только тот коммит, в котором добавлен `somsa.txt` (`9f6cfa3`).

## Коммит и старое состояние файла {#show}

`git show <коммит>` показывает сообщение коммита и его изменения:

```terminal
$ git show 0412d63
commit 0412d63e874e41bda6de2d06341d16fd87603798
Author: Kamola <kamola@misol.local>
Date:   Thu Nov 12 10:00:00 2026 +0000

    Palov: guruch ko'paytirildi

diff --git a/palov.txt b/palov.txt
index 449aa6a..6737ec4 100644
--- a/palov.txt
+++ b/palov.txt
@@ -1,3 +1,3 @@
-guruch=1kg
+guruch=1.2kg
 sabzi=1kg
 gosht=800g
```

Строка, начинающаяся с `-`, удалена, а с `+` — добавлена. Чтобы увидеть файл целиком в каком-либо коммите, используется форма `<коммит>:<файл>`:

```terminal
$ git show 157de8d:palov.txt
guruch=1kg
sabzi=1kg
gosht=800g
$ git show 36ff567^:qaydlar.txt
Retseptlarni tekshirish kerak.
```

`36ff567^` обозначает родительский коммит: в самом коммите, который удалил файл, файла уже нет, а в предыдущем он ещё есть. `git log -p -- <файл>` показывает все изменения подряд.

## Теги {#tags}

Тег — постоянное имя, которое дают важному коммиту, обычно релизу. Тегов два вида:

- **Лёгкий** (lightweight) тег — просто имя, поставленное на коммит.
- **Аннотированный** (annotated) тег хранится в репозитории как отдельный объект: в нём есть автор тега, дата и сообщение. Для релизов предназначен именно этот вид.

В репозитории один тег. Поставим новый аннотированный тег на коммит `a8db5b9`:

```terminal
$ git tag -n
v0.1.0          Birinchi nashr
$ git tag -a v0.2.0 -m "Ikkinchi nashr" a8db5b9
$ git show --no-patch v0.2.0
tag v0.2.0
Tagger: Talaba <talaba@lab.local>
Date:   Wed Dec 23 16:34:16 2026 +0000

Ikkinchi nashr

commit a8db5b979114d9a3036322c31c93e95aa12927be
Author: Sardor <sardor@misol.local>
Date:   Sat Nov 14 10:00:00 2026 +0000

    Somsa: pishirish vaqti
```

`-a` создаёт аннотированный тег, `-m` задаёт его сообщение. Последний аргумент говорит, какой коммит отмечается. Если его не написать, тег ставится на `HEAD`, то есть на текущий коммит. Вид тега сообщает `git cat-file -t`:

```terminal
$ git tag sinov
$ git cat-file -t sinov
commit
$ git cat-file -t v0.2.0
tag
$ git tag -d sinov
Deleted tag 'sinov' (was bcfa667)
```

Тег `sinov`, созданный без `-a` и `-m`, лёгкий: он указывает прямо на коммит.

## Отправка тега на сервер {#push-tag}

`git push` сам теги не отправляет:

```terminal
$ git push
Everything up-to-date
$ git push origin v0.2.0
To git://git.git.svc.cluster.local/oshxona.git
 * [new tag]         v0.2.0 -> v0.2.0
$ git ls-remote --tags origin
b197f29729864debcc2a59deadc491b120cf7a35	refs/tags/v0.1.0
9f6cfa39c283d6248dd6f6ddb5077c5d5d4f6bdb	refs/tags/v0.1.0^{}
2db7e0bc2d3eba390d2f75a9ecddd4abea4db457	refs/tags/v0.2.0
a8db5b979114d9a3036322c31c93e95aa12927be	refs/tags/v0.2.0^{}
```

Для аннотированного тега выводятся две строки: сам тег и, с суффиксом `^{}`, коммит, на который он указывает. Старый тег `v0.1.0` остался на месте.

## Частые ошибки {#mistakes}

- **Текущее значение принимают за «первое».** `cat palov.txt` показывает только сегодняшнее состояние. За старым значением идите в историю: `git log --reverse -- <файл>` и `git show <коммит>:<файл>`.
- **Удалённый файл ищут в самом коммите, который его удалил.** Команда `git show 36ff567:qaydlar.txt` отвечает `fatal: path 'qaydlar.txt' does not exist in '36ff567'`. Смотрите родительский коммит: `36ff567^`.
- **Тег ставят, не указав коммит.** Тег попадает на последний коммит. Пишите хеш нужного коммита последним аргументом.
- **Забыли `-a`.** Получается лёгкий тег. Проверьте командой `git cat-file -t <тег>`: для аннотированного тега ответ `tag`.
- **Тег не отправили.** Выполните `git push origin <тег>` отдельно.

## Итоги {#recap}

- `git log` отбирает коммиты (`-- файл`, `--author`, `--grep`, `--name-status`), `git show` показывает содержимое.
- `<коммит>:<файл>` — состояние файла в этом коммите, `<коммит>^` — его родительский коммит.
- Для релиза: `git tag -a <имя> -m <сообщение> <коммит>`, затем `git push origin <имя>`.

## Практика {#practice}

В первой лабораторной вы найдёте ответы в истории, во второй поставите тег релиза на нужный коммит.

::lab{id=git-log-find}

::lab{id=git-tag-release}
