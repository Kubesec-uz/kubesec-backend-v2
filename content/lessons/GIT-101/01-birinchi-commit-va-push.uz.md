---
kind: lesson
course: GIT-101
module: 1
slug: birinchi-commit-va-push
locale: uz
title: "Birinchi commit va push"
summary: "Oʻzgarish qanday qilib ishchi katalogdan indeksga, undan commitga va nihoyat serverga yetib borishini bosqichma-bosqich koʻramiz."
duration: 15m
level: 1
goals:
  - "Ishchi katalog, indeks va ombor oʻrtasidagi farqni tushuntirish"
  - "git status chiqishini oʻqib, fayl qaysi holatda ekanini aytish"
  - "git add va git commit bilan commit yaratish"
  - "git push bilan commitni serverga yuborish va natijani tekshirish"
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
## Avval nimani bilish kerak {#prerequisites}

Terminalda katalogdan katalogga oʻtish (`cd`), fayl yaratish va uning mazmunini koʻrish (`echo`, `cat`) yetarli. Git haqida oldindan hech narsa bilish shart emas.

## Uch joy: ishchi katalog, indeks, ombor {#three-places}

Git loyihasida fayl uch joyda yashaydi:

- **Ishchi katalog** (working tree): diskdagi oddiy fayllar. Siz aynan shularni tahrirlaysiz.
- **Indeks** (staging area): keyingi commitga nima kirishi yozib qoʻyiladigan joy.
- **Ombor** (Git katalogi, `.git`): commitlar, yaʼni loyihaning saqlab qoʻyilgan holatlari turadigan maʼlumotlar bazasi.

Ish tartibi ham shu uch qadamdan iborat: faylni oʻzgartirasiz, kerakli oʻzgarishni `git add` bilan indeksga qoʻshasiz, soʻng `git commit` indeksdagi holatni omborga doimiy saqlaydi.

Git fayllarni ikki turga ajratadi. **Kuzatiladigan** (tracked) fayllar oxirgi commitda bor yoki indeksga qoʻshilgan. Qolgan hammasi **kuzatilmaydigan** (untracked): Git ularni koʻradi, lekin oʻzingiz qoʻshmaguningizcha commitga kiritmaydi.

Toʻrtinchi joy ham bor: **server**. `git clone` serverdagi omborning nusxasini kompyuteringizga koʻchiradi va serverni `origin` nomi bilan eslab qoladi. Commit faqat sizning nusxangizga yoziladi. Boshqalar uni koʻrishi uchun `git push` kerak.

## Amaliy misol: daftar ombori {#example}

Misol uchun serverda `daftar` nomli ombor bor, unda bitta commit. Uni klonlaymiz va holatini koʻramiz:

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

> [!NOTE] Lablarda ombor tayyor
> Git lablarida ombor uy katalogingizga oldindan klonlangan boʻladi, shuning uchun `git clone` yozishingiz shart emas. Commit muallifi ham sozlangan: `git config user.name` buyrugʻi `Talaba` ni chiqaradi.

Yangi fayl yaratamiz va `git status` nima deyishini koʻramiz:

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

Fayl `Untracked files` roʻyxatida: Git uni koʻrdi, lekin hali kuzatmayapti. Uni indeksga qoʻshamiz:

```terminal
$ git add reja.txt
$ git status
On branch main
Your branch is up to date with 'origin/main'.

Changes to be committed:
  (use "git restore --staged <file>..." to unstage)
	new file:   reja.txt

```

Endi fayl `Changes to be committed` ostida: keyingi commitga aynan shu kiradi. Commit yaratamiz. `-m` dan keyin commit xabari yoziladi:

```terminal
$ git commit -m "Reja qo'shildi"
[main fc43a45] Reja qo'shildi
 1 file changed, 1 insertion(+)
 create mode 100644 reja.txt
$ git log --oneline
fc43a45 Reja qo'shildi
c093178 Boshlang'ich commit
```

`fc43a45` commitning qisqartirilgan hashi, yaʼni uning nomi. Oʻzingiz yaratgan commitda hash boshqacha boʻladi.

## Commit hali serverda emas {#local-vs-server}

`git status` endi yangi narsa aytadi:

```terminal
$ git status
On branch main
Your branch is ahead of 'origin/main' by 1 commit.
  (use "git push" to publish your local commits)

nothing to commit, working tree clean
$ git log --oneline origin/main
c093178 Boshlang'ich commit
```

`origin/main` serverdagi `main` shoxchasining siz oxirgi marta koʻrgan holati. U sizning `main` dan bitta commit orqada. Commitni serverga yuboramiz:

```terminal
$ git push origin main
To git://git.git.svc.cluster.local/daftar.git
   c093178..fc43a45  main -> main
$ git status
On branch main
Your branch is up to date with 'origin/main'.

nothing to commit, working tree clean
```

`git push origin main` buyrugʻida `origin` qayerga yuborilishini, `main` qaysi shoxcha yuborilishini bildiradi. `c093178..fc43a45  main -> main` qatori serverdagi `main` eski commitdan yangisiga oʻtganini koʻrsatadi. Terminalda Git bu qatorlardan oldin yuborish jarayoni haqidagi satrlarni ham chiqaradi.

## Mavjud faylni oʻzgartirish {#modify}

Kuzatiladigan faylni oʻzgartirsangiz ham, oʻzgarish indeksga oʻzi tushmaydi:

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

Qisqa formatda ikki ustun bor: chapdagisi indeks holati, oʻngdagisi ishchi katalog holati. ` M` oʻzgarish faqat ishchi katalogda ekanini bildiradi. `git diff` hali indeksga qoʻshilmagan oʻzgarishlarni koʻrsatadi, `git diff --staged` esa indeksdagi, yaʼni commitga tayyor oʻzgarishlarni. Shundan soʻng yana oʻsha uch qadam: `git add reja.txt`, `git commit -m "..."`, `git push`.

## Koʻp uchraydigan xatolar {#mistakes}

- **`git add` unutiladi.** Bunda `git commit` hech narsa yaratmaydi va `no changes added to commit` deb javob beradi. Avval `git add`, keyin commit.
- **Push unutiladi.** Commit yaratildi, lekin server eski holatda qoladi. Belgisi: `git status` dagi `Your branch is ahead of 'origin/main'` qatori.
- **`git add` dan keyin fayl yana oʻzgartiriladi.** Indeksda faylning `git add` paytidagi holati turadi. Keyingi oʻzgarish commitga kirishi uchun `git add` ni qayta bajaring.
- **`-m` yozilmaydi.** Shunda Git xabar yozish uchun muharrirni ochadi (lab muhitida `vi`). Qisqa xabar uchun `-m "xabar"` qulayroq.

## Xulosa {#recap}

- Oʻzgarish yoʻli: ishchi katalog → `git add` → indeks → `git commit` → ombor → `git push` → server.
- `git status` har qadamda fayl qayerda turganini aytadi, `git log --oneline` esa tarixni.
- `origin/main` serverning siz bilgan holati. `git log --oneline origin/main` bilan push yetib borganini tekshirasiz.

## Amaliyot {#practice}

Endi shu qadamlarni labda oʻzingiz bajaring: yangi fayl, commit va push.

::lab{id=git-first-commit}
