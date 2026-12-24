---
kind: lesson
course: GIT-101
module: 1
slug: tarix-va-teglar
locale: uz
title: "Tarixni oʻqish va teg qoʻyish: git log, git show, git tag"
summary: "Tarixdan kerakli commitni topishni, faylning eski holatini koʻrishni va muhim commitni annotated teg bilan belgilab, tegni serverga yuborishni oʻrganamiz."
duration: 20m
level: 1
goals:
  - "git log ni fayl, muallif va xabar boʻyicha filtrlash"
  - "--name-status chiqishidagi A, M, D harflarini oʻqish"
  - "git show bilan commitni va faylning eski holatini koʻrish"
  - "Annotated teg yaratish va uni lightweight tegdan farqlash"
  - "Tegni serverga alohida yuborish"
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
## Avval nimani bilish kerak {#prerequisites}

Commit va push nima ekanini (1-dars) hamda `git log --oneline` chiqishini bilishingiz kerak.

## Tarix savollarga javob beradi {#why}

Tarix shunchaki roʻyxat emas. Undan «bu faylni kim va qachon oʻchirgan?», «bu sozlama avval qanday edi?» kabi savollarga javob olinadi. Buning uchun ikki buyruq kerak: `git log` commitlarni tanlaydi, `git show` bitta commit yoki faylning ichini koʻrsatadi.

> [!NOTE] Uzun chiqish
> Terminalda Git uzun chiqishni sahifalovchi dasturda (lab muhitida `less`) ochadi. Pastga `Space` bilan yurasiz, `q` bilan chiqasiz.

## Amaliy misol: oshxona ombori {#example}

`oshxona` omborida uch muallifning yetti commiti bor:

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

Eng yangi commit tepada. Roʻyxatni toraytirish usullari:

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

| Variant | Nima qiladi |
|---|---|
| `-- <fayl>` | faqat shu faylga tegishli commitlar |
| `--author=<andoza>` | muallif boʻyicha |
| `--grep=<andoza>` | commit xabari boʻyicha |
| `-<son>` | faqat birinchi `<son>` ta commit |
| `--reverse` | tanlangan commitlarni teskari tartibda, eng eskisi tepada |

## Har commitda nima oʻzgargan {#name-status}

`--name-status` har bir commit ostiga oʻzgargan fayllar va holat harfini yozadi:

```terminal
$ git log --oneline --name-status -- qaydlar.txt
36ff567 Keraksiz fayl olib tashlandi
D	qaydlar.txt
157de8d Boshlang'ich tuzilma
A	qaydlar.txt
```

`A` (Added) fayl qoʻshilgan, `M` (Modified) oʻzgartirilgan, `D` (Deleted) oʻchirilgan. Demak, `qaydlar.txt` birinchi commitda paydo boʻlgan va `36ff567` da oʻchirilgan. `--diff-filter` shu harflar boʻyicha saralaydi: masalan, `git log --oneline --diff-filter=A -- somsa.txt` faqat `somsa.txt` qoʻshilgan commitni (`9f6cfa3`) chiqaradi.

## Commit va faylning eski holati {#show}

`git show <commit>` commit xabari va oʻzgarishlarini koʻrsatadi:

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

`-` bilan boshlangan qator olib tashlangan, `+` bilan boshlangani qoʻshilgan. Faylning biror commitdagi toʻliq holati uchun `<commit>:<fayl>` shakli ishlatiladi:

```terminal
$ git show 157de8d:palov.txt
guruch=1kg
sabzi=1kg
gosht=800g
$ git show 36ff567^:qaydlar.txt
Retseptlarni tekshirish kerak.
```

`36ff567^` shu commitning ota commitini bildiradi: faylni oʻchirgan commitning oʻzida fayl endi yoʻq, undan bitta oldingisida esa hali bor. `git log -p -- <fayl>` barcha oʻzgarishlarni ketma-ket koʻrsatadi.

## Teglar {#tags}

Teg muhim commitga, odatda relizga beriladigan doimiy nom. Ikki turi bor:

- **Lightweight** teg commitga qoʻyilgan oddiy nom, xolos.
- **Annotated** teg omborda alohida obyekt sifatida saqlanadi: unda teg muallifi, sanasi va xabari bor. Relizlar uchun aynan shu turi moʻljallangan.

Omborda bitta teg bor. `a8db5b9` commitiga yangi annotated teg qoʻyamiz:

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

`-a` annotated teg yaratadi, `-m` uning xabarini beradi. Oxirgi argument qaysi commit belgilanishini aytadi. U yozilmasa, teg `HEAD` ga, yaʼni joriy commitga qoʻyiladi. Teg turini `git cat-file -t` aytadi:

```terminal
$ git tag sinov
$ git cat-file -t sinov
commit
$ git cat-file -t v0.2.0
tag
$ git tag -d sinov
Deleted tag 'sinov' (was bcfa667)
```

`-a` va `-m` siz yaratilgan `sinov` lightweight teg: u toʻgʻridan-toʻgʻri commitga ishora qiladi.

## Tegni serverga yuborish {#push-tag}

`git push` teglarni oʻzi yubormaydi:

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

Annotated teg uchun ikki qator chiqadi: tegning oʻzi va `^{}` bilan u koʻrsatgan commit. Eski `v0.1.0` tegi joyida qoldi.

## Koʻp uchraydigan xatolar {#mistakes}

- **Hozirgi qiymat «birinchi» deb olinadi.** `cat palov.txt` faqat bugungi holatni koʻrsatadi. Eski qiymat uchun tarixga qarang: `git log --reverse -- <fayl>` va `git show <commit>:<fayl>`.
- **Oʻchirilgan fayl oʻchirgan commitning oʻzidan izlanadi.** `git show 36ff567:qaydlar.txt` buyrugʻi `fatal: path 'qaydlar.txt' does not exist in '36ff567'` deb javob beradi. Ota commitga qarang: `36ff567^`.
- **Commit koʻrsatilmay teg qoʻyiladi.** Teg oxirgi commitga tushadi. Kerakli commit hashini oxirgi argument qilib yozing.
- **`-a` unutiladi.** Natijada lightweight teg hosil boʻladi. `git cat-file -t <teg>` bilan tekshiring: annotated teg uchun javob `tag`.
- **Teg yuborilmaydi.** `git push origin <teg>` ni alohida bajaring.

## Xulosa {#recap}

- `git log` commitlarni tanlaydi (`-- fayl`, `--author`, `--grep`, `--name-status`), `git show` ichini koʻrsatadi.
- `<commit>:<fayl>` faylning oʻsha commitdagi holati, `<commit>^` uning ota commiti.
- Reliz uchun `git tag -a <nom> -m <xabar> <commit>`, keyin `git push origin <nom>`.

## Amaliyot {#practice}

Birinchi labda javoblarni tarixdan qidirib topasiz, ikkinchisida kerakli commitga reliz tegini qoʻyasiz.

::lab{id=git-log-find}

::lab{id=git-tag-release}
