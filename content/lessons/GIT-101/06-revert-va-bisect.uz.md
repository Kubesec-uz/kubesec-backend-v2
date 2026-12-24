---
kind: lesson
course: GIT-101
module: 3
slug: revert-va-bisect
locale: uz
title: "Xatoni topish va bekor qilish: bisect va revert"
summary: "Eʼlon qilingan tarixni buzmasdan xato commitni git revert bilan bekor qilamiz va qaysi commit xato kiritganini git bisect bilan topamiz."
duration: 25m
level: 2
goals:
  - "git revert tarixni oʻchirmasdan, teskari commit yaratishini tushuntirish"
  - "Tarix oʻrtasidagi commitni revert qilish va keyingi commitlarni saqlab qolish"
  - "git bisect bilan xatoni kiritgan birinchi commitni topish"
  - "git bisect run bilan qidiruvni test skriptiga topshirish"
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
## Avval nimani bilish kerak {#prerequisites}

`git log --oneline` va `git show <commit>` (3-dars), commit va push (1-dars). Skriptning chiqish kodi (`echo $?`): 0 muvaffaqiyat, boshqa son xato.

## Revert: oʻchirmasdan bekor qilish {#revert}

`main` ga tushgan va serverga yuborilgan commit xato chiqdi. Uni tarixdan oʻchirib tashlash yaxshi fikr emas: yuborilgan tarix boshqalarda ham bor, uni yakuniy deb hisoblash kerak. `git reset` shoxcha uchini surib, commitlarni olib tashlaydi, yaʼni tarixni oʻzgartiradi.

`git revert <commit>` boshqacha ishlaydi: koʻrsatilgan commit kiritgan oʻzgarishlarning **teskarisini** yangi commit qilib yozadi. Eski commitlar joyida qoladi, tarix faqat oldinga oʻsadi, natijani oddiy `git push` bilan yuborsa boʻladi.

## Amaliy misol: harorat ombori {#example}

`harorat` omborida 16 ta commit bor. Ulardan biri, `Salomlashuv qisqartirildi`, `xabar.txt` matnini buzgan. U tarixning oʻrtasida, undan keyin yana oʻnta commit bor:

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

Avval commit aynan nimani oʻzgartirganini `git show 9f14961` bilan koʻring: revert shularning hammasini qaytaradi. Soʻng:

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

Tarixga bitta yangi commit qoʻshildi, eski `9f14961` va undan keyingi commitlar joyida. Xabar tiklandi. Eʼtibor bering: oʻsha commit `qayd/05.txt` faylini ham qoʻshgan edi, revert uni ham olib tashladi. Revert commitning bir qismini emas, **hamma** oʻzgarishini qaytaradi.

`--no-edit` tayyor xabarni (`Revert "..."`) muharrir ochmasdan qabul qiladi. Terminalda bu variantsiz Git xabarni tahrirlash uchun muharrirni ochadi.

> [!NOTE] Revert ham konflikt berishi mumkin
> Keyingi commitlar oʻsha qatorlarni yana oʻzgartirgan boʻlsa, revert konflikt bilan toʻxtaydi. Uni 4-darsdagidek hal qiling: tahrirlash, `git add`, soʻng `git revert --continue`. `git revert --abort` hammasini bekor qiladi.

## Bisect: xato qaysi commitda paydo boʻlgan {#bisect}

Endi qiyinroq holat: xato bor, lekin qaysi commit kiritgani nomaʼlum. Omborda `aylantir.sh` Selsiyni Farengeytga oʻgiradi, `tekshir.sh` esa uni sinaydi:

```terminal
$ sh tekshir.sh; echo $?
1
$ sh aylantir.sh 100
203
```

Test yiqilmoqda: 100 °C uchun 212 chiqishi kerak. Birinchi commitda hammasi toʻgʻri ishlagani maʼlum. Commitlarni birma-bir tekshirish oʻrniga `git bisect` ikkilik qidiruv qiladi: har qadamda oraliqning oʻrtasidagi commitni ochadi va sizdan «yaxshi» yoki «yomon» degan javobni kutadi.

```terminal
$ git bisect start
status: waiting for both 'good' and 'bad' commits
$ git bisect bad
status: waiting for 'good' commit(s), 'bad' commit known
$ git bisect good 8a3716f
Bisecting: 7 revisions left to test after this (roughly 3 steps)
[3bbc5e585761311df6d1ef98d1283ef0f49b920f] Qayd 8 qo'shildi
```

`git bisect bad` joriy commit yomon ekanini, `git bisect good 8a3716f` birinchi commit yaxshi ekanini bildiradi. Git oʻrtadagi commitni (`Qayd 8`) ochdi. Uni sinaymiz va javob beramiz:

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

Har javobdan keyin oraliq ikki baravar qisqaradi. Test skripti bor ekan, qolganini Git ga topshirish mumkin. `git bisect run <buyruq>` har qadamda buyruqni ishga tushiradi: chiqish kodi 0 boʻlsa commit yaxshi, 1 dan 127 gacha (125 dan tashqari) boʻlsa yomon.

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

Javob topildi: `5566e0a`, `Hisob soddalashtirildi`. Bisect paytida ishchi katalog eski commitda turadi, shuning uchun qidiruv tugagach albatta qayting:

```terminal
$ git bisect reset
Previous HEAD position was 5566e0a Hisob soddalashtirildi
Switched to branch 'main'
Your branch is ahead of 'origin/main' by 1 commit.
  (use "git push" to publish your local commits)
```

## Topilgan xatoni tuzatish {#fix}

`git show 5566e0a` sababni koʻrsatadi: `+ 32` oʻrniga `+ 23` yozilgan. Commit maʼlum boʻlgach, uni yuqoridagi usul bilan bekor qilamiz va yuboramiz:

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

Tarixda avvalgi 16 commit toʻliq qoldi, ustiga ikkita revert commiti qoʻshildi. Revert oʻrniga xato qatorni qoʻlda tuzatib, oddiy yangi commit yaratish ham mumkin: muhimi, eski commitlarga tegilmaydi.

## Koʻp uchraydigan xatolar {#mistakes}

- **Notoʻgʻri commit revert qilinadi.** `git revert HEAD` oxirgi commitni bekor qiladi, xato commit esa tarix oʻrtasida boʻlishi mumkin. Hashni `git log --oneline` dan oling.
- **Eʼlon qilingan `main` da `git reset` yoki rebase.** Ular tarixni qayta yozadi. Yuborilgan tarix uchun revert ishlatiladi.
- **Yaxshi va yomon chalkashtiriladi.** Bisect «yomon» deb belgilangan **birinchi** commitni topadi. Undan bitta oldingisi oxirgi yaxshi commit, u javob emas.
- **`git bisect reset` unutiladi.** Siz eski commitda qolasiz va keyingi ishingiz `main` ga tushmaydi. `git status` bilan tekshiring.
- **Xato topiladi, lekin tuzatilmaydi yoki yuborilmaydi.** Bisect faqat qidiradi. Tuzatish va `git push` alohida qadamlar.

## Xulosa {#recap}

- `git revert <commit>` teskari commit yaratadi: tarix saqlanadi, oddiy push yetarli.
- `git bisect start` → `bad` → `good <commit>` → sinash va javob berish, yoki `git bisect run <buyruq>`.
- Oxirida `git bisect reset`, soʻng xatoni yangi commit bilan tuzatib, yuboring.

## Amaliyot {#practice}

Birinchi labda nomi maʼlum xato commitni bekor qilasiz. Ikkinchisida xato commitni avval oʻzingiz topasiz.

::lab{id=git-revert-bad}

::lab{id=git-bisect}
