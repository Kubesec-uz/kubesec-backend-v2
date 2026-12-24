---
kind: lesson
course: GIT-101
module: 3
slug: maxfiy-malumotni-tarixdan-tozalash
locale: uz
title: "Maxfiy maʼlumotni tarixdan tozalash"
summary: "Tarixga tushib qolgan parol yoki kalitni nima uchun avval almashtirish kerakligini, soʻng faylni git filter-branch bilan barcha commit va teglardan qanday olib tashlashni koʻramiz."
duration: 25m
level: 3
goals:
  - "Faylni yangi commitda oʻchirish maxfiy maʼlumotni tarixdan yoʻqotmasligini koʻrsatish"
  - "Sizib chiqqan kalit nima uchun baribir almashtirilishi kerakligini tushuntirish"
  - "git filter-branch bilan faylni barcha commit, shoxcha va teglardan olib tashlash"
  - "Qayta yozilgan tarixni majburiy push bilan yuborish va natijani tekshirish"
  - ".gitignore bilan faylning qayta qoʻshilishining oldini olish"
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
## Avval nimani bilish kerak {#prerequisites}

Tarixni oʻqish va teglar (3-dars), tarixni qayta yozish va majburiy push (5-dars). Bu darsdagi buyruqlar tarixni qaytarib boʻlmaydigan tarzda oʻzgartiradi, shuning uchun har qadamni tushunib bajaring.

## Avval kalitni almashtiring {#rotate-first}

Parol, token yoki API kaliti commitga tushib, serverga yuborilgan boʻlsa, uni **oshkor boʻlgan** deb hisoblang. Birinchi ish Git da emas: kalitni bergan xizmatda uni bekor qiling va yangisini oling.

> [!SECURITY] Tarixni tozalash kalitni qutqarmaydi
> GitHub hujjatlari buni aniq aytadi: sir (parol, token, hisob maʼlumoti) sizib chiqqan boʻlsa, avvalo uni bekor qiling yoki almashtiring. Faqat tarixni qayta yozib, majburiy push qilsangiz, oʻsha commitlar boshqa joylarda qolaveradi: omborning har qanday nusxasida (clone) va forkida. Boshqalarning nusxasidan maʼlumotni oʻchira olmaysiz.

Tarixni tozalash ikkinchi qadam: ombor tartibli boʻlishi va eski kalit koʻzga tashlanib turmasligi uchun. Kalit almashtirilgan boʻlsa, tarixni qayta yozish har doim ham shart emas. Bu darsda uni qanday qilishni oʻrganamiz.

## Nega oddiy oʻchirish yetmaydi {#why-not-rm}

`git rm` faylni faqat **keyingi** commitdan olib tashlaydi. Eski commitlar oʻzgarmaydi, fayl ularda turaveradi. Misol: `portfolio` omborida `db.conf` ikkinchi commitda qoʻshilgan, keyin yana bir marta oʻzgartirilgan, orada `v1.0` tegi qoʻyilgan:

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

Hashni bilgan har kim `git show` bilan parolni oʻqiy oladi. Fayl toʻrtta commitda bor (`e5e9031` dan boshlab), `v1.0` tegi ham shulardan biriga ishora qiladi. Demak, oʻsha commitlarning hammasini qayta yaratish kerak.

## Qaysi vosita bilan {#tool}

Git hujjatlari tarixni filtrlash uchun alohida `git filter-repo` vositasini tavsiya qiladi va `git filter-branch` ning tuzoqlari koʻpligidan ogohlantiradi. Lekin `git filter-repo` Git tarkibiga kirmaydi va lab muhitida oʻrnatilmagan. `git filter-branch` esa Git ning oʻzida bor, shuning uchun shu yerda uni ishlatamiz. Bitta faylni olib tashlash uning hujjatidagi tayyor misol.

## Amaliy misol: tarixni qayta yozish {#example}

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

Ogohlantirishdan keyin Git bir necha soniya kutib turadi, soʻng ishni boshlaydi. Buyruq qismlari:

| Qism | Vazifasi |
|---|---|
| `--index-filter '<buyruq>'` | har bir commitning indeksida `<buyruq>` ni bajaradi |
| `git rm -q --cached --ignore-unmatch db.conf` | faylni indeksdan olib tashlaydi. `--ignore-unmatch` fayl yoʻq commitlarda xato bermaslik uchun |
| `--tag-name-filter cat` | teglarni ham qayta yozilgan commitlarga koʻchiradi, nomini oʻzgartirmaydi |
| `-- --all` | barcha shoxcha va teglarni qayta yozadi |

Natija: birinchi commit oʻzgarmadi (unda fayl yoʻq edi), qolganlari yangi hash oldi, `v1.0` yangi commitga koʻchdi, fayl ishchi katalogdan ham yoʻqoldi:

```terminal
$ git log --oneline --decorate
4aa5fcc (HEAD -> main, origin/main, origin/HEAD) Aloqa sahifasi
b560610 Baza manzili o'zgardi
9d54c7a (tag: v1.0) Loyihalar sahifasi
2450a58 Baza sozlamasi qo'shildi
26217d1 Boshlang'ich commit
```

Commit xabarlari va boshqa fayllar saqlandi. Endi fayl tasodifan qayta qoʻshilmasligi uchun uni `.gitignore` ga yozamiz:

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

`.gitignore` faqat kuzatilmaydigan fayllarga taʼsir qiladi. Shuning uchun avval faylni tarixdan chiqardik, keyin eʼtiborsiz qoldirdik.

## Serverni yangilash {#force-push}

Server hali eski tarixda. Oddiy push rad etiladi, chunki yangi tarix eskisining davomi emas. Shoxchani ham, tegni ham majburan yuboramiz:

```terminal
$ git push --force origin main v1.0
To git://git.git.svc.cluster.local/portfolio.git
 + 33e6ddd...cb0e687 main -> main (forced update)
 + 483b226...b598645 v1.0 -> v1.0 (forced update)
```

Tegni alohida koʻrsatish shart: yuborilmasa, serverdagi `v1.0` eski, parolli commitga ishora qilib qolaveradi.

> [!WARNING] Bu yerda --force-with-lease ishlamaydi
> `-- --all` mahalliy `origin/main` belgisini ham qayta yozdi, shuning uchun u endi serverning haqiqiy holatini aks ettirmaydi. `git push --force-with-lease origin main v1.0` buyrugʻi `! [rejected] main -> main (stale info)` deb rad etiladi. `--force` tekshiruvsiz ustidan yozadi: uni faqat nima qilayotganingizni aniq bilganingizda ishlating.

## Tekshirish {#verify}

Serverdan toza nusxa olib, unda fayl ham, parol ham qolmaganini tekshiramiz:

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

Birinchi `git log` hech narsa chiqarmadi: serverdagi shoxcha va teglar orqali yetib boriladigan commitlarda `db.conf` yoʻq.

Oʻz nusxangizda esa eski commitlar hali turibdi. `git filter-branch` asl holatni `refs/original/` ostida zaxiraga oladi:

```terminal
$ git grep -c "misol-parol" refs/original/refs/heads/main
refs/original/refs/heads/main:db.conf:1
```

Shu sabab ham kalitni almashtirish shart: tarix qayta yozilgandan keyin ham eski commitlar sizning va boshqalarning nusxalarida qoladi. Hamkasblar eski nusxasidan voz kechib, omborni qayta klonlashi kerak.

## Koʻp uchraydigan xatolar {#mistakes}

- **Fayl faqat yangi commitda oʻchiriladi.** `git rm db.conf` va commit: parol eski commitlarda qoladi.
- **Teglar unutiladi.** `--tag-name-filter cat` yozilmasa yoki teg majburan yuborilmasa, teg eski commitni ushlab turadi.
- **Faqat bitta shoxcha qayta yoziladi.** Boshqa shoxcha yoki teg orqali fayl hali ham topiladi. `-- --all` ishlating.
- **Majburiy push unutiladi.** Tozalash faqat sizning nusxangizda qoladi.
- **`.gitignore` unutiladi.** Fayl keyingi `git add` da yana tarixga tushishi mumkin.
- **Kalit almashtirilmaydi.** Eng xavfli xato: tarix toza koʻrinadi, kalit esa kimdadir bor.

## Xulosa {#recap}

- Avval kalitni bekor qiling va almashtiring, keyin tarixni tozalang.
- `git filter-branch --index-filter 'git rm -q --cached --ignore-unmatch <fayl>' --tag-name-filter cat -- --all` faylni barcha commit va teglardan olib tashlaydi.
- Soʻng `.gitignore`, majburiy push (shoxcha va teglar) va toza nusxada tekshiruv.

## Amaliyot {#practice}

Labda tarixga tushib qolgan maxfiy faylni barcha commit va teglardan olib tashlab, serverni yangilaysiz.

::lab{id=git-secret-purge}
