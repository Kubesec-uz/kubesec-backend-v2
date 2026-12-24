---
kind: lesson
course: GIT-101
module: 2
slug: merge-va-konflikt
locale: uz
title: "Merge va konfliktni hal qilish"
summary: "Ikki shoxchani git merge bilan birlashtiramiz, konflikt belgilarini oʻqishni va konfliktni qoʻlda toʻgʻri hal qilishni oʻrganamiz."
duration: 20m
level: 2
goals:
  - "Fast-forward va merge commit oʻrtasidagi farqni tushuntirish"
  - "Konflikt qachon va nima uchun chiqishini aytish"
  - "Konflikt belgilarini oʻqib, faylni qoʻlda toʻgʻrilash"
  - "git add va git commit bilan merge ni yakunlash yoki git merge --abort bilan bekor qilish"
sources:
  - {title: "git-merge", url: "https://git-scm.com/docs/git-merge"}
  - {title: "Pro Git: Basic Branching and Merging", url: "https://git-scm.com/book/en/v2/Git-Branching-Basic-Branching-and-Merging"}
  - {title: "gitrevisions", url: "https://git-scm.com/docs/gitrevisions"}
  - {title: "git-push", url: "https://git-scm.com/docs/git-push"}
relatedLabs: [git-merge-conflict]
lastChecked: 2026-12-23
toolVersions: [{tool: git, version: "2.56.1"}]
---
## Avval nimani bilish kerak {#prerequisites}

Shoxcha ochish va unga oʻtish (2-dars), `git log --oneline --graph` hamda `git show <commit>:<fayl>` (3-dars).

## Merge nima qiladi {#what-merge-does}

`git merge <shoxcha>` koʻrsatilgan shoxchaning oʻzgarishlarini joriy shoxchaga qoʻshadi. Natija ikki xil boʻlishi mumkin:

- **Fast-forward.** Joriy shoxcha qoʻshilayotgan shoxchaning ajdodi boʻlsa, birlashtiradigan narsa yoʻq: Git shoxcha koʻrsatkichini oldinga suradi, yangi commit yaratmaydi.
- **Merge commit.** Ikkala shoxchada ham yangi commitlar boʻlsa, Git ularni birlashtirib, ikki ota commitga ega yangi commit yaratadi.

Ikki shoxcha bitta faylning turli joylarini oʻzgartirgan boʻlsa, Git ularni oʻzi birlashtiradi. Bitta joyni ikki xil oʻzgartirgan boʻlsa, qaysi biri toʻgʻriligini Git bila olmaydi. Bu **konflikt**: Git toʻxtaydi va qarorni sizga qoldiradi.

## Amaliy misol: taomnoma ombori {#example}

`taomnoma` omborida `main` dan tashqari serverda ikki shoxcha bor:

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

`ichimliklar` shoxchasi yangi fayl qoʻshgan, xolos. Uni `main` ga qoʻshamiz:

```terminal
$ git merge --no-edit origin/ichimliklar
Merge made by the 'ort' strategy.
 ichimliklar.txt | 2 ++
 1 file changed, 2 insertions(+)
 create mode 100644 ichimliklar.txt
```

`main` da ham oʻz commiti borligi uchun merge commit yaratildi. `--no-edit` Git taklif qilgan xabarni muharrir ochmasdan qabul qiladi. `origin/ichimliklar` serverdagi shoxchaning mahalliy nusxasi: uni qoʻshish uchun mahalliy shoxcha ochish shart emas.

## Konflikt {#conflict}

`narxlar` shoxchasi ham, `main` ham `menyu.txt` dagi osh narxini oʻzgartirgan:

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

Merge commit yaratilmadi: jarayon siz konfliktni hal qilguningizcha toʻxtab turibdi. Faylning ichida Git konflikt joyini belgilab qoʻygan:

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

- `<<<<<<< HEAD` va `=======` orasida joriy shoxchadagi (`main`) variant;
- `=======` va `>>>>>>> origin/narxlar` orasida qoʻshilayotgan shoxchadagi variant.

Oxirgi qatorga eʼtibor bering: non narxini faqat `narxlar` oʻzgartirgan edi, shuning uchun Git `non=5000` ni oʻzi qabul qilgan. Konflikt faqat ikkala tomon oʻzgartirgan qatorda chiqdi.

Ikki tomonning toʻliq variantini konfliktsiz koʻrish mumkin:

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

## Hal qilish {#resolve}

Aytaylik, yangi narx `narxlar` dagidek boʻlishi kerak. Faylni muharrirda (`nano menyu.txt` yoki `vi menyu.txt`) oching, kerakli qatorni qoldiring va uchala belgi qatorini oʻchiring. Natija:

```terminal
$ cat menyu.txt
osh=40000
somsa=8000
choy=3000
non=5000
```

Soʻng faylni hal qilingan deb belgilang va merge ni yakunlang:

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

Tarixda ikkala shoxchaning commitlari ham saqlandi:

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

> [!NOTE] Ortga qaytish
> Adashib ketsangiz, `git merge --abort` merge dan oldingi holatni tiklaydi va hammasini qaytadan boshlash mumkin. Shuning uchun merge ni toza ishchi katalogda boshlang: commit qilinmagan oʻzgarishlar boʻlsa, `--abort` ularni har doim ham tiklay olmaydi.

## Koʻp uchraydigan xatolar {#mistakes}

- **Belgilar faylda qoladi.** `<<<<<<<`, `=======`, `>>>>>>>` qatorlari bilan commit qilingan fayl buzilgan fayldir. `git add` dan oldin `cat` bilan tekshiring.
- **Bir tomon koʻr-koʻrona olinadi.** `git merge -X ours` konfliktli joylarda har doim joriy shoxcha variantini tanlaydi. Topshiriq boshqa tomonning qiymatini soʻragan boʻlsa, natija notoʻgʻri chiqadi. Har bir konfliktni oʻqib hal qiling.
- **`git add` siz commit.** Git `error: Committing is not possible because you have unmerged files.` deb rad etadi. Avval `git add <fayl>`.
- **Push unutiladi.** Merge faqat sizning nusxangizda boʻldi. `git push origin main` kerak.

## Xulosa {#recap}

- `git merge <shoxcha>` oʻzgarishlarni joriy shoxchaga qoʻshadi: fast-forward yoki merge commit bilan.
- Konflikt bitta joy ikki xil oʻzgartirilganda chiqadi. Tepada `HEAD` varianti, pastda qoʻshilayotgan shoxchaniki.
- Tartib: faylni tahrirlash → belgilarni oʻchirish → `git add` → `git commit` → `git push`.

## Amaliyot {#practice}

Labda ikki shoxcha bitta sozlama faylini oʻzgartirgan: ularni birlashtirib, har bir qiymatni topshiriqda aytilgan tomondan olasiz.

::lab{id=git-merge-conflict}
