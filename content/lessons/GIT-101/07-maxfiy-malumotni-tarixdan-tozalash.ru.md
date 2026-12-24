---
kind: lesson
course: GIT-101
module: 3
slug: maxfiy-malumotni-tarixdan-tozalash
locale: ru
title: "Очистка истории от секретных данных"
summary: "Разбираемся, почему попавший в историю пароль или ключ нужно сначала заменить, а затем — как убрать файл из всех коммитов и тегов командой git filter-branch."
duration: 25m
level: 3
goals:
  - "Показать, что удаление файла новым коммитом не убирает секрет из истории"
  - "Объяснить, почему утёкший ключ всё равно нужно заменить"
  - "Убрать файл из всех коммитов, веток и тегов командой git filter-branch"
  - "Отправить переписанную историю принудительным push и проверить результат"
  - "Предотвратить повторное добавление файла с помощью .gitignore"
sources:
  - {title: "git-filter-branch", url: "https://git-scm.com/docs/git-filter-branch"}
  - {title: "Pro Git: Rewriting History", url: "https://git-scm.com/book/en/v2/Git-Tools-Rewriting-History"}
  - {title: "GitHub Docs: Removing sensitive data from a repository", url: "https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/removing-sensitive-data-from-a-repository"}
  - {title: "gitignore", url: "https://git-scm.com/docs/gitignore"}
  - {title: "git-rm", url: "https://git-scm.com/docs/git-rm"}
  - {title: "git-push", url: "https://git-scm.com/docs/git-push"}
  - {title: "git-check-ignore", url: "https://git-scm.com/docs/git-check-ignore"}
  - {title: "git-rebase (Recovering from upstream rebase)", url: "https://git-scm.com/docs/git-rebase"}
relatedLabs: [git-secret-purge]
lastChecked: 2026-12-23
toolVersions: [{tool: git, version: "2.56.1"}]
---
## Что нужно знать заранее {#prerequisites}

Чтение истории и теги (урок 3), переписывание истории и принудительный push (урок 5). Команды этого урока изменяют историю необратимо, поэтому выполняйте каждый шаг с пониманием.

## Сначала замените ключ {#rotate-first}

Если пароль, токен или ключ API попал в коммит и был отправлен на сервер, считайте его **раскрытым**. Первое действие выполняется не в Git: отзовите ключ в сервисе, который его выдал, и получите новый.

> [!SECURITY] Очистка истории не спасает ключ
> Документация GitHub говорит об этом прямо: если утёк секрет (пароль, токен, учётные данные), сначала отзовите или замените его. Если только переписать историю и сделать принудительный push, те же коммиты останутся в других местах: в любой копии (clone) репозитория и в его форках. Удалить данные из чужих копий вы не можете.

Очистка истории — второй шаг: чтобы репозиторий был в порядке, а старый ключ не лежал на виду. Если ключ заменён, переписывать историю нужно не всегда. В этом уроке мы учимся, как это делается.

## Почему простого удаления мало {#why-not-rm}

`git rm` убирает файл только из **следующего** коммита. Старые коммиты не меняются, и файл в них остаётся. Пример: в репозитории `portfolio` файл `db.conf` добавлен во втором коммите, позже изменён ещё раз, а между этими коммитами поставлен тег `v1.0`:

```terminal
$ cd ~/portfolio
$ git log --oneline --decorate
33e6ddd (HEAD -> main, origin/main, origin/HEAD) Aloqa sahifasi
eebbddc Baza manzili o'zgardi
bc2084b (tag: v1.0) Loyihalar sahifasi
e5e9031 Baza sozlamasi qo'shildi
26217d1 Boshlang'ich commit
$ git show e5e9031:db.conf
DB_HOST=db.misol.local
DB_PAROL=misol-parol-4f9a2c71
```

Любой, кто знает хеш, может прочитать пароль командой `git show`. Файл есть в четырёх коммитах (начиная с `e5e9031`), и тег `v1.0` указывает на один из них. Значит, все эти коммиты нужно создать заново.

## Каким инструментом {#tool}

Документация Git рекомендует для фильтрации истории отдельный инструмент `git filter-repo` и предупреждает, что у `git filter-branch` много ловушек. Но `git filter-repo` не входит в состав Git и в среде лабораторных не установлен. А `git filter-branch` есть в самом Git, поэтому здесь мы используем его. Удаление одного файла — готовый пример из его документации.

## Пример: переписываем историю {#example}

```terminal
$ git filter-branch --index-filter 'git rm -q --cached --ignore-unmatch db.conf' --tag-name-filter cat -- --all
WARNING: git-filter-branch has a glut of gotchas generating mangled history
	 rewrites.  Hit Ctrl-C before proceeding to abort, then use an
	 alternative filtering tool such as 'git filter-repo'
	 (https://github.com/newren/git-filter-repo/) instead.  See the
	 filter-branch manual page for more details; to squelch this warning,
	 set FILTER_BRANCH_SQUELCH_WARNING=1.
Proceeding with filter-branch...

Rewrite 33e6dddf59bb9424523915a41b394f2a6702c9ba (5/5) (0 seconds passed, remaining 0 predicted)
Ref 'refs/heads/main' was rewritten
Ref 'refs/remotes/origin/main' was rewritten
WARNING: Ref 'refs/remotes/origin/main' is unchanged
Ref 'refs/tags/v1.0' was rewritten
v1.0 -> v1.0 (bc2084b84655c9e7a4e7ecb88bfa1c492ddbd67e -> 9d54c7a19477227dffa445cadafc558822b1e063)
```

После предупреждения Git ждёт несколько секунд и затем начинает работу. Части команды:

| Часть | Назначение |
|---|---|
| `--index-filter '<команда>'` | выполняет `<команда>` в индексе каждого коммита |
| `git rm -q --cached --ignore-unmatch db.conf` | убирает файл из индекса. `--ignore-unmatch` нужен, чтобы не было ошибки в коммитах, где файла нет |
| `--tag-name-filter cat` | переносит и теги на переписанные коммиты, не меняя их имён |
| `-- --all` | переписывает все ветки и теги |

Результат: первый коммит не изменился (в нём файла не было), остальные получили новые хеши, `v1.0` переехал на новый коммит, а файл исчез и из рабочего каталога:

```terminal
$ git log --oneline --decorate
4aa5fcc (HEAD -> main, origin/main, origin/HEAD) Aloqa sahifasi
b560610 Baza manzili o'zgardi
9d54c7a (tag: v1.0) Loyihalar sahifasi
2450a58 Baza sozlamasi qo'shildi
26217d1 Boshlang'ich commit
```

Сообщения коммитов и остальные файлы сохранились. Теперь, чтобы файл случайно не добавили снова, запишем его в `.gitignore`:

```terminal
$ echo "db.conf" >> .gitignore
$ git add .gitignore
$ git commit -m "db.conf e'tiborsiz qoldirildi"
[main cb0e687] db.conf e'tiborsiz qoldirildi
 1 file changed, 1 insertion(+)
 create mode 100644 .gitignore
$ git check-ignore -v db.conf
.gitignore:1:db.conf	db.conf
```

`.gitignore` действует только на неотслеживаемые файлы. Поэтому мы сначала убрали файл из истории, а потом добавили его в список игнорируемых.

## Обновление сервера {#force-push}

Сервер всё ещё на старой истории. Обычный push отклоняется, потому что новая история не является продолжением старой. Принудительно отправляем и ветку, и тег:

```terminal
$ git push --force origin main v1.0
To git://git.git.svc.cluster.local/portfolio.git
 + 33e6ddd...cb0e687 main -> main (forced update)
 + 483b226...b598645 v1.0 -> v1.0 (forced update)
```

Тег нужно указать отдельно: если его не отправить, `v1.0` на сервере так и будет указывать на старый коммит с паролем.

> [!WARNING] Здесь --force-with-lease не сработает
> `-- --all` переписал и локальную метку `origin/main`, поэтому она больше не отражает настоящее состояние сервера. Команда `git push --force-with-lease origin main v1.0` отклоняется с сообщением `! [rejected] main -> main (stale info)`. `--force` перезаписывает без проверки: используйте его, только когда точно знаете, что делаете.

## Проверка {#verify}

Возьмём с сервера чистую копию и проверим, что в ней не осталось ни файла, ни пароля:

```terminal
$ git clone -q --mirror git://git.git.svc.cluster.local/portfolio.git ~/tekshiruv.git
$ git -C ~/tekshiruv.git log --oneline --all -- db.conf
$ git -C ~/tekshiruv.git log --oneline --decorate --all
cb0e687 (HEAD -> main) db.conf e'tiborsiz qoldirildi
4aa5fcc Aloqa sahifasi
b560610 Baza manzili o'zgardi
9d54c7a (tag: v1.0) Loyihalar sahifasi
2450a58 Baza sozlamasi qo'shildi
26217d1 Boshlang'ich commit
```

Первый `git log` ничего не вывел: в коммитах, достижимых через ветки и теги сервера, файла `db.conf` нет.

А в вашей копии старые коммиты всё ещё есть. `git filter-branch` сохраняет исходное состояние в резерве под `refs/original/`:

```terminal
$ git grep -c "misol-parol" refs/original/refs/heads/main
refs/original/refs/heads/main:db.conf:1
```

В том числе поэтому ключ нужно заменить: и после переписывания истории старые коммиты остаются в вашей копии и в копиях других людей. Коллегам нужно отказаться от старой копии и клонировать репозиторий заново.

## Частые ошибки {#mistakes}

- **Файл удалён только новым коммитом.** `git rm db.conf` и коммит: пароль остаётся в старых коммитах.
- **Забыли про теги.** Если не написать `--tag-name-filter cat` или не отправить тег принудительно, тег продолжает держать старый коммит.
- **Переписана только одна ветка.** Через другую ветку или тег файл по-прежнему находится. Используйте `-- --all`.
- **Забыли принудительный push.** Очистка остаётся только в вашей копии.
- **Забыли `.gitignore`.** При следующем `git add` файл может снова попасть в историю.
- **Ключ не заменён.** Самая опасная ошибка: история выглядит чистой, а ключ у кого-то есть.

## Итоги {#recap}

- Сначала отзовите и замените ключ, потом чистите историю.
- `git filter-branch --index-filter 'git rm -q --cached --ignore-unmatch <файл>' --tag-name-filter cat -- --all` убирает файл из всех коммитов и тегов.
- Затем `.gitignore`, принудительный push (ветка и теги) и проверка на чистой копии.

## Практика {#practice}

В лабораторной вы уберёте попавший в историю секретный файл из всех коммитов и тегов и обновите сервер.

::lab{id=git-secret-purge}
