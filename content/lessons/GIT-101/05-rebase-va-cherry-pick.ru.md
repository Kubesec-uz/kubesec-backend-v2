---
kind: lesson
course: GIT-101
module: 2
slug: rebase-va-cherry-pick
locale: ru
title: "Перенос коммитов: rebase и cherry-pick"
summary: "Переносим ветку поверх main командой rebase, безопасно отправляем переписанную ветку и переносим один коммит в другую ветку через cherry-pick."
duration: 25m
level: 2
goals:
  - "Объяснить, что rebase создаёт коммиты заново и делает историю линейной"
  - "Перенести ветку на новую основу командой git rebase"
  - "Отправить переписанную ветку с --force-with-lease"
  - "Перенести выбранный коммит через git cherry-pick и разрешить конфликт"
sources:
  - {title: "git-rebase", url: "https://git-scm.com/docs/git-rebase"}
  - {title: "Pro Git: Rebasing", url: "https://git-scm.com/book/en/v2/Git-Branching-Rebasing"}
  - {title: "git-push", url: "https://git-scm.com/docs/git-push"}
  - {title: "git-cherry-pick", url: "https://git-scm.com/docs/git-cherry-pick"}
  - {title: "git-commit", url: "https://git-scm.com/docs/git-commit"}
relatedLabs: [git-rebase-linear, git-cherry-pick-hotfix]
lastChecked: 2026-12-23
toolVersions: [{tool: git, version: "2.56.1"}]
---
## Что нужно знать заранее {#prerequisites}

Merge и разрешение конфликта (урок 4): маркеры конфликта, отметка «разрешено» через `git add`. Отправка ветки на сервер (урок 2).

## Что делает rebase {#what-rebase-does}

Ваша ветка началась от старого коммита `main`, а `main` ушла вперёд. Merge связывает две линии коммитом слияния. Rebase поступает иначе: коммиты вашей ветки по одному, по порядку **создаются заново** поверх новой основы. История получается линейной, как будто вы начали работу от нынешней `main`.

Итоговое состояние файлов получается таким же, как при merge, отличается только история. Но важно одно: созданные заново коммиты — это **новые коммиты**, у них другие хеши. Старые коммиты из ветки выпадают.

> [!WARNING] Не переписывайте историю, которой пользуются другие
> Rebase переписывает историю. Если сделать rebase ветки, на которой другие основали свою работу, им придётся вручную исправлять свою историю. Rebase — для вашей личной ветки.

## Пример: репозиторий blog {#example}

Ветка `izohlar` началась от первого коммита `main`, а в `main` после этого появились три коммита:

```terminal
$ cd ~/blog
$ git log --oneline --graph --all
* 0948f27 Hujjat yangilandi
* cfc0696 Sarlavha xatosi tuzatildi
* 1b4a378 Qidiruv qo'shildi
| * a2eb686 Izohlar uchun test
| * 8544df6 Izohlar qo'shildi
|/  
| * f54dcb1 Barqaror 1.0 tayyorlandi
|/  
* c649a76 Boshlang'ich commit
```

Переходим на ветку и переносим её поверх `main` с сервера:

```terminal
$ git switch izohlar
branch 'izohlar' set up to track 'origin/izohlar'.
Switched to a new branch 'izohlar'
$ git rebase origin/main
Successfully rebased and updated refs/heads/izohlar.
$ git log --oneline --graph
* 57a6363 Izohlar uchun test
* 1a26a9e Izohlar qo'shildi
* 0948f27 Hujjat yangilandi
* cfc0696 Sarlavha xatosi tuzatildi
* 1b4a378 Qidiruv qo'shildi
* c649a76 Boshlang'ich commit
```

История стала одной линией. Сообщения и порядок двух коммитов сохранились, но хеши изменились: вместо `8544df6` теперь `1a26a9e`, вместо `a2eb686` — `57a6363`.

Если во время rebase возникает конфликт, Git останавливается. Вы исправляете файл, как в уроке 4, делаете `git add` и продолжаете командой `git rebase --continue` (она тоже открывает редактор для сообщения коммита). `git rebase --abort` возвращает ветку в прежнее состояние.

## Отправка переписанной ветки {#force-with-lease}

На сервере `izohlar` всё ещё стоит на старых коммитах. Обычный push отклоняется:

```terminal
$ git push origin izohlar
To git://git.git.svc.cluster.local/blog.git
 ! [rejected]        izohlar -> izohlar (non-fast-forward)
error: failed to push some refs to 'git://git.git.svc.cluster.local/blog.git'
hint: Updates were rejected because the tip of your current branch is behind
hint: its remote counterpart. If you want to integrate the remote changes,
hint: use 'git pull' before pushing again.
hint: See the 'Note about fast-forwards' in 'git push --help' for details.
```

Обычно Git сдвигает ветку на сервере только вперёд. Здесь же нужно заменить старые коммиты новыми. `git pull` из подсказки в этом случае не нужен: старые коммиты на сервере — как раз то, что мы хотим заменить. Нам нужен принудительный push:

```terminal
$ git push --force-with-lease origin izohlar
To git://git.git.svc.cluster.local/blog.git
 + a2eb686...57a6363 izohlar -> izohlar (forced update)
```

`--force-with-lease` заменяет ветку на сервере, только если она находится в том состоянии, которое вы видели в последний раз (`origin/izohlar`). Если за это время кто-то отправил в эту ветку коммит, push отклоняется и чужая работа не теряется. `--force` перезаписывает без такой проверки, поэтому `--force-with-lease` безопаснее. Ни одна из этих команд не тронула `main`.

## Cherry-pick: перенос одного коммита {#cherry-pick}

Иногда нужна не вся ветка, а один её коммит. Пример: в ветку `barqaror` из `main` нужно только исправление (`cfc0696`), а поиск и документация не нужны. `git cherry-pick <коммит>` применяет изменение, внесённое этим коммитом, к текущей ветке в виде нового коммита:

```terminal
$ git switch barqaror
branch 'barqaror' set up to track 'origin/barqaror'.
Switched to a new branch 'barqaror'
$ git cherry-pick cfc0696
Auto-merging sahifa.sh
CONFLICT (content): Merge conflict in sahifa.sh
error: could not apply cfc0696... Sarlavha xatosi tuzatildi
hint: After resolving the conflicts, mark them with
hint: "git add/rm <pathspec>", then run
hint: "git cherry-pick --continue".
…
$ cat sahifa.sh
<<<<<<< HEAD
# sahifa.sh: blog sahifasi (barqaror 1.0)
sarlavha="Blog"
=======
# sahifa.sh: blog sahifasi (ishlab chiqish)
sarlavha="Mening blogim"
>>>>>>> cfc0696 (Sarlavha xatosi tuzatildi)
echo "$sarlavha: $1"
```

Конфликт возник потому, что `barqaror` изменила первую строку, а исправление — соседнюю вторую. Сверху текущая ветка (`HEAD`), снизу переносимый коммит. Здесь нужно по одной строке с каждой стороны: комментарий-заголовок от `barqaror`, значение `sarlavha=` от исправления. Оставляем файл в редакторе в таком виде и продолжаем:

```terminal
$ cat sahifa.sh
# sahifa.sh: blog sahifasi (barqaror 1.0)
sarlavha="Mening blogim"
echo "$sarlavha: $1"
$ git add sahifa.sh
$ git cherry-pick --continue
[barqaror 6c8f524] Sarlavha xatosi tuzatildi
 Date: Tue Dec 1 09:40:00 2026 +0000
 1 file changed, 1 insertion(+), 1 deletion(-)
$ git log --oneline
6c8f524 Sarlavha xatosi tuzatildi
f54dcb1 Barqaror 1.0 tayyorlandi
c649a76 Boshlang'ich commit
$ git push origin barqaror
To git://git.git.svc.cluster.local/blog.git
   f54dcb1..6c8f524  barqaror -> barqaror
```

В терминале `git cherry-pick --continue` может открыть редактор (в среде лабораторных это `vi`) для подтверждения сообщения коммита `[TEKSHIRISH]`: чтобы сохранить сообщение без изменений и выйти, введите `:wq`. В `barqaror` попало только исправление, файла `qidiruv.sh` там нет. Это обычный push: ветка сдвинулась только вперёд. Если нужно несколько коммитов, переносите их по очереди, в том порядке, в котором они идут в истории. `git cherry-pick --abort` отменяет всё.

## Частые ошибки {#mistakes}

- **Merge вместо rebase.** `git merge origin/main` тоже обновляет ветку, но добавляет коммит слияния, и история не будет линейной.
- **`git pull` после rebase.** Когда push отклонён, Git советует `git pull`, но после rebase старые коммиты с сервера не нужны. Нужная команда: `git push --force-with-lease origin <ветка>`.
- **Rebase не на той ветке.** Rebase переносит текущую ветку. Сначала `git switch <ветка>`.
- **Merge вместо cherry-pick.** `git merge main` приносит все коммиты, а не выбранный.
- **Забыли связанный коммит.** Если тест для исправления лежит в отдельном коммите, перенесите и его.

## Итоги {#recap}

- `git rebase <основа>` заново создаёт коммиты текущей ветки поверх `<основа>`: история линейная, хеши новые.
- Переписанная ветка отправляется командой `git push --force-with-lease origin <ветка>`.
- `git cherry-pick <коммит>` переносит изменение одного коммита в текущую ветку. После конфликта: правка, `git add`, `git cherry-pick --continue`.

## Практика {#practice}

В первой лабораторной вы перенесёте ветку поверх нынешней `main`, во второй перенесёте в релизную ветку только нужные коммиты.

::lab{id=git-rebase-linear}

::lab{id=git-cherry-pick-hotfix}
