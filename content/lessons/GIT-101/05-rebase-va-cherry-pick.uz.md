---
kind: lesson
course: GIT-101
module: 2
slug: rebase-va-cherry-pick
locale: uz
title: "Commitlarni koʻchirish: rebase va cherry-pick"
summary: "Shoxchani main ustiga rebase bilan koʻchiramiz, qayta yozilgan shoxchani xavfsiz yuboramiz va bitta commitni cherry-pick bilan boshqa shoxchaga oʻtkazamiz."
duration: 25m
level: 2
goals:
  - "Rebase commitlarni qayta yaratishini va tarix chiziqli boʻlishini tushuntirish"
  - "git rebase bilan shoxchani yangi asos ustiga koʻchirish"
  - "Qayta yozilgan shoxchani --force-with-lease bilan yuborish"
  - "git cherry-pick bilan tanlangan commitni oʻtkazish va konfliktni hal qilish"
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
## Avval nimani bilish kerak {#prerequisites}

Merge va konfliktni hal qilish (4-dars): konflikt belgilari, `git add` bilan «hal qilindi» deb belgilash. Shoxchani serverga yuborish (2-dars).

## Rebase nima qiladi {#what-rebase-does}

Shoxchangiz `main` ning eski commitidan boshlangan, `main` esa oldinga ketgan. Merge ikki chiziqni merge commit bilan bogʻlaydi. Rebase boshqacha yoʻl tutadi: shoxchangizdagi commitlarni birma-bir, tartibi bilan yangi asos ustiga **qayta yaratadi**. Natijada tarix chiziqli boʻladi, goʻyo ishni hozirgi `main` dan boshlagandek.

Fayllarning yakuniy holati merge dagidek chiqadi, faqat tarix boshqacha. Lekin bir narsa muhim: qayta yaratilgan commitlar **yangi commitlar**, ularning hashlari boshqa. Eski commitlar shoxchadan tushib qoladi.

> [!WARNING] Boshqalar ishlatayotgan tarixni qayta yozmang
> Rebase tarixni qayta yozadi. Boshqalar oʻz ishini asoslagan shoxchani rebase qilsangiz, ular oʻz tarixini qoʻlda tuzatishga majbur boʻladi. Rebase oʻzingizning shaxsiy shoxchangiz uchun.

## Amaliy misol: blog ombori {#example}

`izohlar` shoxchasi `main` ning birinchi commitidan boshlangan, `main` da esa undan keyin uchta commit paydo boʻlgan:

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

Shoxchaga oʻtamiz va uni serverdagi `main` ustiga koʻchiramiz:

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

Tarix bitta chiziq boʻldi. Ikki commitning xabarlari va tartibi saqlandi, lekin hashlari oʻzgardi: `8544df6` oʻrniga `1a26a9e`, `a2eb686` oʻrniga `57a6363`.

Rebase paytida konflikt chiqsa, Git toʻxtaydi. Faylni 4-darsdagidek toʻgʻrilab, `git add` qilasiz va `git rebase --continue` bilan davom etasiz (u ham commit xabari uchun muharrirni ochadi). `git rebase --abort` shoxchani avvalgi holatiga qaytaradi.

## Qayta yozilgan shoxchani yuborish {#force-with-lease}

Serverda `izohlar` hali eski commitlarda turibdi. Oddiy push rad etiladi:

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

Git odatda serverdagi shoxchani faqat oldinga suradi. Bu yerda esa eski commitlarni yangilari bilan almashtirish kerak. Maslahatdagi `git pull` bu holatda kerak emas: serverdagi eski commitlar aynan biz almashtirmoqchi boʻlgan narsa. Bizga majburiy push kerak:

```terminal
$ git push --force-with-lease origin izohlar
To git://git.git.svc.cluster.local/blog.git
 + a2eb686...57a6363 izohlar -> izohlar (forced update)
```

`--force-with-lease` serverdagi shoxcha siz oxirgi marta koʻrgan holatda (`origin/izohlar`) turgan boʻlsagina uni almashtiradi. Orada kimdir oʻsha shoxchaga commit yuborgan boʻlsa, push rad etiladi va uning ishi yoʻqolmaydi. `--force` bunday tekshiruvsiz ustidan yozadi, shuning uchun `--force-with-lease` xavfsizroq. `main` ga bu buyruqlarning hech biri tegmadi.

## Cherry-pick: bitta commitni oʻtkazish {#cherry-pick}

Baʼzan shoxchaning hammasi emas, bitta commiti kerak boʻladi. Misol: `barqaror` shoxchasiga `main` dagi faqat tuzatish (`cfc0696`) kerak, qidiruv va hujjat esa kerak emas. `git cherry-pick <commit>` oʻsha commit kiritgan oʻzgarishni joriy shoxchaga yangi commit qilib qoʻllaydi:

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

Konflikt chiqdi, chunki `barqaror` birinchi qatorni oʻzgartirgan, tuzatish esa uning yonidagi ikkinchi qatorni. Tepada joriy shoxcha (`HEAD`), pastda koʻchirilayotgan commit. Bu yerda ikkalasidan bittadan qator kerak: sarlavha izohi `barqaror` niki, `sarlavha=` qiymati tuzatishniki. Faylni muharrirda shunday qoldiramiz va davom etamiz:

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

Terminalda `git cherry-pick --continue` commit xabarini tasdiqlash uchun muharrirni (lab muhitida `vi`) ochishi mumkin `[TEKSHIRISH]`: xabarni oʻzgartirmasdan saqlab chiqish uchun `:wq` yozing. `barqaror` ga faqat tuzatish tushdi, `qidiruv.sh` unda yoʻq. Bu oddiy push: shoxcha faqat oldinga surildi. Bir nechta commit kerak boʻlsa, ularni ketma-ket, tarixdagi tartibida oʻtkazing. `git cherry-pick --abort` hammasini bekor qiladi.

## Koʻp uchraydigan xatolar {#mistakes}

- **Rebase oʻrniga merge.** `git merge origin/main` ham shoxchani yangilaydi, lekin merge commit qoʻshadi va tarix chiziqli boʻlmaydi.
- **Rebase dan keyin `git pull`.** Push rad etilganda Git `git pull` ni maslahat beradi, lekin rebase dan keyin serverdagi eski commitlar kerak emas. Kerakli buyruq: `git push --force-with-lease origin <shoxcha>`.
- **Notoʻgʻri shoxchada rebase.** Rebase joriy shoxchani koʻchiradi. Avval `git switch <shoxcha>`.
- **Cherry-pick oʻrniga merge.** `git merge main` hamma commitni olib keladi, tanlanganini emas.
- **Bogʻliq commit unutiladi.** Tuzatishning testi alohida commitda boʻlsa, uni ham oʻtkazing.

## Xulosa {#recap}

- `git rebase <asos>` joriy shoxcha commitlarini `<asos>` ustiga qayta yaratadi: tarix chiziqli, hashlar yangi.
- Qayta yozilgan shoxcha `git push --force-with-lease origin <shoxcha>` bilan yuboriladi.
- `git cherry-pick <commit>` bitta commitning oʻzgarishini joriy shoxchaga oʻtkazadi. Konfliktdan keyin: tahrirlash, `git add`, `git cherry-pick --continue`.

## Amaliyot {#practice}

Birinchi labda shoxchani hozirgi `main` ustiga koʻchirasiz, ikkinchisida reliz shoxchasiga faqat kerakli commitlarni oʻtkazasiz.

::lab{id=git-rebase-linear}

::lab{id=git-cherry-pick-hotfix}
