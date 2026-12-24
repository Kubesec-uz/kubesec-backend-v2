---
kind: lesson
course: GIT-101
module: 1
slug: shoxchalar
locale: uz
title: "Shoxchalar: yaratish, oʻtish va serverga yuborish"
summary: "Shoxcha nima ekanini, unda qanday ishlashni va main ga tegmasdan uni serverga qanday yuborishni oʻrganamiz."
duration: 15m
level: 1
goals:
  - "Shoxcha commitga qoʻyilgan koʻchma koʻrsatkich ekanini tushuntirish"
  - "git switch -c bilan yangi shoxcha ochish va shoxchalar orasida oʻtish"
  - "Shoxchani git push -u origin <shoxcha> bilan serverga yuborish"
  - "git branch -vv va git ls-remote bilan natijani tekshirish"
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
## Avval nimani bilish kerak {#prerequisites}

Oldingi darsdagi uch qadam: `git add`, `git commit`, `git push`. `git status` va `git log --oneline` chiqishini oʻqiy olishingiz kerak.

## Shoxcha nima {#what-is-a-branch}

Git da shoxcha (branch) biror commitga qoʻyilgan yengil, koʻchma koʻrsatkichdir. Yangi commit yaratganingizda joriy shoxcha oʻzi oldinga, yangi commitga suriladi. Qaysi shoxchada turganingizni Git `HEAD` nomli maxsus koʻrsatkich orqali biladi.

Shoxcha ochish arzon: fayllar nusxalanmaydi, faqat yana bitta koʻrsatkich paydo boʻladi. Shuning uchun har bir vazifa uchun alohida shoxcha ochish odatiy ish. `main` barqaror holatda qoladi, tajriba esa shoxchada oʻtadi.

Mahalliy shoxchalar server bilan oʻz-oʻzidan tenglashmaydi. Boshqalar koʻrishi kerak boʻlgan shoxchani oʻzingiz, nomini aytib yuborasiz.

## Amaliy misol: sayohat ombori {#example}

`sayohat` omborida ikkita commit va bitta `main` shoxchasi bor:

```terminal
$ cd ~/sayohat
$ git branch
* main
$ git log --oneline
15c4748 Shaharlar ro'yxati
7d87980 Boshlang'ich commit
```

Yulduzcha joriy shoxchani bildiradi. Yangi shoxcha ochamiz va shu zahoti unga oʻtamiz:

```terminal
$ git switch -c samarqand
Switched to a new branch 'samarqand'
$ git branch
  main
* samarqand
```

`git switch -c <nom>` ikki ishni birga qiladi: shoxcha yaratadi va unga oʻtadi. `git branch <nom>` esa faqat yaratadi, oʻtmaydi. Eski qoʻllanmalarda uchraydigan `git checkout -b <nom>` ham `git switch -c` kabi ishlaydi.

Endi commit shu shoxchaga tushadi:

```terminal
$ echo "Registon maydoni" > samarqand.txt
$ git add samarqand.txt
$ git commit -m "Samarqand rejasi"
[samarqand e06892e] Samarqand rejasi
 1 file changed, 1 insertion(+)
 create mode 100644 samarqand.txt
```

## Shoxchani serverga yuborish {#push-branch}

Yangi shoxcha hali faqat sizda. Oddiy `git push` uni yubormaydi:

```terminal
$ git push
fatal: The current branch samarqand has no upstream branch.
To push the current branch and set the remote as upstream, use

    git push --set-upstream origin samarqand

To have this happen automatically for branches without a tracking
upstream, see 'push.autoSetupRemote' in 'git help config'.

```

Git shoxchaning serverdagi jufti (upstream) yoʻqligini aytmoqda. Shoxcha nomini aniq koʻrsatamiz. `-u` (`--set-upstream`) juftlikni eslab qoladi:

```terminal
$ git push -u origin samarqand
To git://git.git.svc.cluster.local/sayohat.git
 * [new branch]      samarqand -> samarqand
branch 'samarqand' set up to track 'origin/samarqand'.
```

`*` belgisi serverda yangi shoxcha paydo boʻlganini bildiradi. Natijani ikki tomondan tekshiramiz:

```terminal
$ git branch -vv
  main      15c4748 [origin/main] Shaharlar ro'yxati
* samarqand e06892e [origin/samarqand] Samarqand rejasi
$ git ls-remote origin
15c4748750a7ca529ff26ef076e80c830bb9facf	HEAD
15c4748750a7ca529ff26ef076e80c830bb9facf	refs/heads/main
e06892ebe8056bc3fc1f1efae6a1283db2592262	refs/heads/samarqand
```

`git branch -vv` har bir mahalliy shoxchaning serverdagi juftini koʻrsatadi. `git ls-remote origin` serverning oʻzidan soʻraydi: unda `main` eski commitda (`15c4748`) qolgan, `samarqand` esa yangi commitda (`e06892e`) turibdi.

## main oʻzgarmadi {#main-untouched}

`main` ga qaytsak, yangi fayl ishchi katalogdan yoʻqoladi, chunki u faqat `samarqand` shoxchasidagi commitda bor:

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

Shoxchaga oʻtganda Git ishchi katalogni oʻsha shoxchaning oxirgi commitiga moslaydi. Fayl oʻchmadi: u commitda saqlanib turibdi.

> [!NOTE] git switch -
> `git switch -` avvalgi shoxchaga qaytaradi. Ikki shoxcha orasida tez-tez oʻtganda qulay.

## Koʻp uchraydigan xatolar {#mistakes}

- **Shoxcha ochilmasdan commit qilinadi.** Commit `main` ga tushadi. Commitdan oldin `git branch` yoki `git status` bilan qayerda turganingizni tekshiring.
- **Notoʻgʻri shoxcha yuboriladi.** `git push origin main` faqat `main` ni yuboradi. Yangi shoxchangiz serverga bormaydi. Agar `main` da ortiqcha commit boʻlsa, u ham ketadi. Qaysi shoxchani yuborayotganingizni nomi bilan yozing.
- **`git branch <nom>` dan keyin oʻtish unutiladi.** Shoxcha yaratildi, lekin siz hali eski shoxchadasiz.
- **Yoʻq shoxchaga oʻtishga urinish.** `git switch yoq-shoxcha` buyrugʻi `fatal: invalid reference: yoq-shoxcha` deb javob beradi. Yangi shoxcha uchun `-c` kerak.

## Xulosa {#recap}

- Shoxcha commitga qoʻyilgan koʻrsatkich. Commit joriy shoxchani oldinga suradi.
- `git switch -c <nom>` yaratadi va oʻtadi, `git switch <nom>` mavjud shoxchaga oʻtadi.
- Server haqida har doim aniq yozing: `git push -u origin <shoxcha>`.
- Tekshirish: `git branch -vv` (mahalliy tomon), `git ls-remote origin` (server tomon).

## Amaliyot {#practice}

Labda yangi shoxcha ochib, unda commit qilasiz va faqat shu shoxchani serverga yuborasiz.

::lab{id=git-branch-push}
