---
kind: lesson
course: GIT-101
module: 3
slug: revert-va-bisect
locale: ru
title: "Найти и отменить ошибку: bisect и revert"
summary: "Отменяем ошибочный коммит командой git revert, не ломая опубликованную историю, и находим коммит, который внёс ошибку, с помощью git bisect."
duration: 25m
level: 2
goals:
  - "Объяснить, что git revert не удаляет историю, а создаёт обратный коммит"
  - "Отменить коммит из середины истории и сохранить последующие коммиты"
  - "Найти первый коммит, который внёс ошибку, с помощью git bisect"
  - "Поручить поиск тестовому скрипту через git bisect run"
sources:
  - {title: "git-revert", url: "https://git-scm.com/docs/git-revert"}
  - {title: "git: Reset, restore and revert", url: "https://git-scm.com/docs/git"}
  - {title: "git-bisect", url: "https://git-scm.com/docs/git-bisect"}
  - {title: "Pro Git: Rewriting History", url: "https://git-scm.com/book/en/v2/Git-Tools-Rewriting-History"}
  - {title: "git-show", url: "https://git-scm.com/docs/git-show"}
relatedLabs: [git-revert-bad, git-bisect]
lastChecked: 2026-12-23
toolVersions: [{tool: git, version: "2.56.1"}]
---
## Что нужно знать заранее {#prerequisites}

`git log --oneline` и `git show <коммит>` (урок 3), коммит и push (урок 1). Код завершения скрипта (`echo $?`): 0 — успех, другое число — ошибка.

## Revert: отменить, не удаляя {#revert}

Коммит, попавший в `main` и отправленный на сервер, оказался ошибочным. Удалять его из истории — плохая идея: отправленная история есть и у других, её нужно считать окончательной. `git reset` сдвигает вершину ветки и убирает коммиты, то есть изменяет историю.

`git revert <коммит>` работает иначе: он записывает новым коммитом изменения, **обратные** тем, что внёс указанный коммит. Старые коммиты остаются на месте, история только растёт вперёд, и результат можно отправить обычным `git push`.

## Пример: репозиторий harorat {#example}

В репозитории `harorat` 16 коммитов. Один из них, `Salomlashuv qisqartirildi`, испортил текст в `xabar.txt`. Он в середине истории, после него ещё десять коммитов:

```terminal
$ cd ~/harorat
$ git log --oneline
d020408 Qayd 15 qo'shildi
1cec97d Qayd 14 qo'shildi
…
2edc9f3 Qayd 6 qo'shildi
9f14961 Salomlashuv qisqartirildi
9b24f0e Qayd 4 qo'shildi
…
8a3716f Boshlang'ich commit
$ cat xabar.txt
Salom.
```

Сначала посмотрите командой `git show 9f14961`, что именно изменил коммит: revert вернёт всё это. Затем:

```terminal
$ git revert --no-edit 9f14961
[main b1f7fed] Revert "Salomlashuv qisqartirildi"
 Date: Wed Dec 23 16:36:15 2026 +0000
 2 files changed, 1 insertion(+), 2 deletions(-)
 delete mode 100644 qayd/05.txt
$ git log --oneline -3
b1f7fed Revert "Salomlashuv qisqartirildi"
d020408 Qayd 15 qo'shildi
1cec97d Qayd 14 qo'shildi
$ cat xabar.txt
Assalomu alaykum! Harorat xizmatiga xush kelibsiz.
```

В историю добавился один новый коммит, старый `9f14961` и коммиты после него на месте. Сообщение восстановлено. Обратите внимание: тот коммит добавил ещё и файл `qayd/05.txt`, и revert убрал его тоже. Revert возвращает не часть коммита, а **все** его изменения.

`--no-edit` принимает готовое сообщение (`Revert "..."`), не открывая редактор. В терминале без этого параметра Git открывает редактор для правки сообщения.

> [!NOTE] Revert тоже может дать конфликт
> Если последующие коммиты снова изменили те же строки, revert остановится с конфликтом. Разрешите его, как в уроке 4: правка, `git add`, затем `git revert --continue`. `git revert --abort` отменяет всё.

## Bisect: в каком коммите появилась ошибка {#bisect}

Теперь случай сложнее: ошибка есть, но какой коммит её внёс, неизвестно. В репозитории `aylantir.sh` переводит градусы Цельсия в градусы Фаренгейта, а `tekshir.sh` его проверяет:

```terminal
$ sh tekshir.sh; echo $?
1
$ sh aylantir.sh 100
203
```

Тест падает: для 100 °C должно получаться 212. Известно, что в первом коммите всё работало правильно. Вместо проверки коммитов по одному `git bisect` делает двоичный поиск: на каждом шаге он открывает коммит из середины диапазона и ждёт от вас ответа «хороший» или «плохой».

```terminal
$ git bisect start
status: waiting for both 'good' and 'bad' commits
$ git bisect bad
status: waiting for 'good' commit(s), 'bad' commit known
$ git bisect good 8a3716f
Bisecting: 7 revisions left to test after this (roughly 3 steps)
[3bbc5e585761311df6d1ef98d1283ef0f49b920f] Qayd 8 qo'shildi
```

`git bisect bad` сообщает, что текущий коммит плохой, `git bisect good 8a3716f` — что первый коммит хороший. Git открыл коммит из середины (`Qayd 8`). Проверяем его и отвечаем:

```terminal
$ sh tekshir.sh; echo $?
0
$ git bisect good
Bisecting: 3 revisions left to test after this (roughly 2 steps)
[33597790a9e6a406158a515b8fc96f561252b94d] Qayd 12 qo'shildi
$ sh tekshir.sh; echo $?
1
$ git bisect bad
Bisecting: 1 revision left to test after this (roughly 1 step)
[77e0700f862524fe66d78725ff9227925d4f7293] Qayd 10 qo'shildi
```

После каждого ответа диапазон сокращается вдвое. Раз есть тестовый скрипт, остальное можно поручить Git. `git bisect run <команда>` запускает команду на каждом шаге: код завершения 0 значит, что коммит хороший, от 1 до 127 (кроме 125) — плохой.

```terminal
$ git bisect run sh tekshir.sh
running 'sh' 'tekshir.sh'
Bisecting: 0 revisions left to test after this (roughly 0 steps)
[5566e0aefcf554f1bd79695e5513ef9a6f374691] Hisob soddalashtirildi
running 'sh' 'tekshir.sh'
5566e0aefcf554f1bd79695e5513ef9a6f374691 is the first 'bad' commit
commit 5566e0aefcf554f1bd79695e5513ef9a6f374691
Author: Talaba <talaba@lab.local>
Date:   Tue Dec 1 09:33:00 2026 +0000

    Hisob soddalashtirildi

 aylantir.sh | 2 +-
 qayd/11.txt | 1 +
 2 files changed, 2 insertions(+), 1 deletion(-)
 create mode 100644 qayd/11.txt
bisect found first 'bad' commit
```

Ответ найден: `5566e0a`, `Hisob soddalashtirildi`. Во время bisect рабочий каталог стоит на старом коммите, поэтому после поиска обязательно вернитесь:

```terminal
$ git bisect reset
Previous HEAD position was 5566e0a Hisob soddalashtirildi
Switched to branch 'main'
Your branch is ahead of 'origin/main' by 1 commit.
  (use "git push" to publish your local commits)
```

## Исправление найденной ошибки {#fix}

`git show 5566e0a` показывает причину: вместо `+ 32` написано `+ 23`. Когда коммит известен, отменяем его способом, описанным выше, и отправляем:

```terminal
$ git revert --no-edit 5566e0a
[main 194578d] Revert "Hisob soddalashtirildi"
 Date: Wed Dec 23 16:36:15 2026 +0000
 2 files changed, 1 insertion(+), 2 deletions(-)
 delete mode 100644 qayd/11.txt
$ sh tekshir.sh; echo $?
0
$ git push origin main
To git://git.git.svc.cluster.local/harorat.git
   d020408..194578d  main -> main
```

В истории полностью остались прежние 16 коммитов, поверх добавились два коммита revert. Вместо revert можно исправить ошибочную строку вручную и создать обычный новый коммит: главное, что старые коммиты не затрагиваются.

## Частые ошибки {#mistakes}

- **Отменён не тот коммит.** `git revert HEAD` отменяет последний коммит, а ошибочный может быть в середине истории. Берите хеш из `git log --oneline`.
- **`git reset` или rebase на опубликованной `main`.** Они переписывают историю. Для отправленной истории используется revert.
- **Перепутаны «хороший» и «плохой».** Bisect находит **первый** коммит, помеченный как «плохой». Коммит перед ним — последний хороший, это не ответ.
- **Забыли `git bisect reset`.** Вы остаётесь на старом коммите, и ваша дальнейшая работа не попадёт в `main`. Проверьте командой `git status`.
- **Ошибка найдена, но не исправлена или не отправлена.** Bisect только ищет. Исправление и `git push` — отдельные шаги.

## Итоги {#recap}

- `git revert <коммит>` создаёт обратный коммит: история сохраняется, достаточно обычного push.
- `git bisect start` → `bad` → `good <коммит>` → проверка и ответ, или `git bisect run <команда>`.
- В конце `git bisect reset`, затем исправьте ошибку новым коммитом и отправьте.

## Практика {#practice}

В первой лабораторной вы отмените ошибочный коммит, название которого известно. Во второй сначала сами найдёте ошибочный коммит.

::lab{id=git-revert-bad}

::lab{id=git-bisect}
