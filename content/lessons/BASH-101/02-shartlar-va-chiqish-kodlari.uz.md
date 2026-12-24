---
kind: lesson
course: BASH-101
module: 1
slug: shartlar-va-chiqish-kodlari
locale: uz
title: "Shartlar: if, [[ ]], regex va arifmetika"
summary: "if qanday ishlashi, [[ ]] ichida satr va regex tekshiruvi, (( )) ichida sonlar bilan ishlash, case va kiritilgan qiymatni tekshirib, notoʻgʻri boʻlsa kerakli kod bilan tugash."
duration: 18m
level: 1
goals:
  - "if buyruqning chiqish kodiga qarab ishlashini tushuntirish"
  - "[[ ]] ichida satrlarni solishtirish va =~ bilan qiymat shaklini tekshirish"
  - "(( )) ichida arifmetik amallar va solishtirishlarni yozish"
  - "Nol bilan boshlangan son (08) keltirib chiqaradigan xatoni oldini olish"
  - "Notoʻgʻri kiritishda stderr ga xabar yozib, belgilangan kod bilan tugash"
sources:
  - {title: "Bash Reference Manual (Edition 5.3): Conditional Constructs, Shell Arithmetic, Bash Conditional Expressions", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
  - {title: "GNU Bash Reference Manual", url: "https://www.gnu.org/software/bash/manual/bash.html"}
relatedLabs: [bash-even-odd]
lastChecked: 2026-12-23
toolVersions: [{tool: bash, version: "5.3.9"}]
---
## Avval nimani bilish kerak {#prerequisites}

Oldingi darsdagi mavzular: skriptni ishga tushirish, `$1` va `$#`, qoʻshtirnoq, `$?` va `exit`, xabarni `>&2` bilan stderr ga yozish.

## if chiqish kodiga qaraydi {#if-and-exit-status}

`if` dan keyin shart emas, **buyruq** yoziladi. Buyruq 0 kodi bilan tugasa, `then` qismi, aks holda `else` qismi bajariladi. Masalan, `grep -q` hech narsa chiqarmaydi, faqat topgan-topmaganini kod bilan bildiradi:

```terminal
$ if grep -q student /etc/passwd; then echo "bor"; else echo "topilmadi"; fi
bor
$ if grep -q mehmon /etc/passwd; then echo "bor"; else echo "topilmadi"; fi
topilmadi
```

`[[ … ]]` va `(( … ))` ham shunday buyruqlar: ular shartni hisoblab, rost boʻlsa 0, yolgʻon boʻlsa 1 kodi bilan tugaydi.

## [[ ]]: satrlarni tekshirish {#double-brackets}

```terminal
$ [[ olma == olma ]]; echo $?
0
$ [[ olma == anor ]]; echo $?
1
$ n=""
$ [[ -z $n ]]; echo $?
0
$ [[ -n $n ]]; echo $?
1
```

| Yozuv | Qachon rost |
|---|---|
| `[[ $a == "$b" ]]` | satrlar bir xil |
| `[[ $a != "$b" ]]` | satrlar har xil |
| `[[ -z $a ]]` | satr boʻsh |
| `[[ -n $a ]]` | satr boʻsh emas |
| `[[ -e fayl ]]` | fayl mavjud |
| `[[ ! shart ]]` | shart yolgʻon |

`[[ ]]` ichida oʻzgaruvchi soʻzlarga boʻlinmaydi, shuning uchun boʻsh qiymat ham xato bermaydi. Eski `[ ]` buyrugʻida esa qoʻshtirnoqsiz boʻsh oʻzgaruvchi sintaksis xatosiga olib keladi:

```terminal
$ [ $n = abc ]; echo $?
bash: [: =: unary operator expected
2
$ [ "$n" = abc ]; echo $?
1
```

> [!NOTE]
> `==` ning oʻng tomoni qoʻshtirnoqsiz yozilsa, u andaza (pattern) deb oʻqiladi: `[[ olma == o* ]]` rost. Aynan solishtirish uchun oʻng tomonni qoʻshtirnoqqa oling: `[[ $a == "$b" ]]`.

## =~ bilan shaklni tekshirish {#regex}

`=~` operatori chap tomondagi satrni oʻng tomondagi kengaytirilgan regulyar ifodaga (POSIX ERE) solishtiradi. `^` satr boshini, `$` oxirini, `[0-9]+` bir yoki bir nechta raqamni, `-?` esa «minus boʻlishi ham, boʻlmasligi ham mumkin» degan shartni bildiradi:

```terminal
$ for v in 42 -7 4.5 12a - 007; do if [[ $v =~ ^-?[0-9]+$ ]]; then echo "$v: butun son"; else echo "$v: butun son emas"; fi; done
42: butun son
-7: butun son
4.5: butun son emas
12a: butun son emas
-: butun son emas
007: butun son
```

`^` va `$` boʻlmasa, ifoda satrning istalgan boʻlagiga mos kelsa yetarli — bu eng koʻp uchraydigan xato. Ikkinchi nozik joy: regex qoʻshtirnoqsiz yoziladi, qoʻshtirnoq ichidagi qism oddiy matn sifatida solishtiriladi:

```terminal
$ [[ abc123 =~ [0-9]+ ]]; echo $?
0
$ [[ abc123 =~ ^[0-9]+$ ]]; echo $?
1
$ [[ 42 =~ "^[0-9]+$" ]]; echo $?
1
```

## (( )): sonlar bilan ishlash {#arithmetic}

`$(( … ))` ifodani hisoblab, natijasini qoʻyadi; `(( … ))` esa shart sifatida ishlatiladi: natija noldan farqli boʻlsa, kod 0 (rost). Ichkarida oʻzgaruvchi nomi oldiga `$` yozish shart emas. Bash faqat butun sonlar bilan ishlaydi:

```terminal
$ echo $(( 7 + 5 )) $(( 7 / 2 )) $(( 7 % 2 ))
12 3 1
$ a=15
$ (( a > 10 )); echo $?
0
$ (( a % 2 == 0 )); echo $?
1
```

`%` — boʻlishdan qolgan qoldiq. Solishtirish amallari: `<`, `<=`, `>`, `>=`, `==`, `!=`.

> [!WARNING] 08 sakkizlik son emas
> Bash arifmetikasida nol bilan boshlangan son sakkizlik sanoq tizimida oʻqiladi. `08` va `09` da esa sakkizlikda yoʻq raqam bor, shuning uchun xato chiqadi. `10#` old qoʻshimchasi sonni oʻnlik deb oʻqishga majbur qiladi.

```terminal
$ echo $(( 010 + 1 ))
9
$ echo $(( 08 + 1 ))
bash: 08: value too great for base (error token is "08")
$ echo $(( 10#08 + 1 ))
9
```

Arifmetikaga son boʻlmagan qiymat tushsa ham yaxshi boʻlmaydi: `4.5` xato beradi, harflardan iborat soʻz esa oʻzgaruvchi nomi deb olinadi va (bunday oʻzgaruvchi boʻlmasa) 0 ga aylanadi. Shuning uchun **avval shaklni `=~` bilan tekshiring, keyin hisoblang**.

## case: bir nechta variantdan biri {#case}

`case` qiymatni andazalarga navbat bilan solishtiradi va birinchi mos kelgan tarmoqni bajaradi. `|` — «yoki», `*` — qolgan hamma hol:

```terminal
$ for j in ha H yoq balki; do case $j in ha|H) echo "$j: rozi" ;; yoq) echo "$j: rozi emas" ;; *) echo "$j: tushunarsiz" ;; esac; done
ha: rozi
H: rozi
yoq: rozi emas
balki: tushunarsiz
```

## Amaliy misol: yosh guruhi {#worked-example}

Skript yoshni (manfiy boʻlmagan butun son) olib, guruhni aytsin: 7 dan kichik — `kichik`, 18 dan kichik — `maktab`, qolganlari — `katta`. Boshqa har qanday kiritishda stdout boʻsh qolsin, xabar stderr ga chiqsin va kod 2 boʻlsin.

```bash title="yosh.sh"
#!/bin/bash
if [[ ! ${1-} =~ ^[0-9]+$ ]]; then
  echo "xato: yosh raqamlardan iborat butun son, masalan: $0 12" >&2
  exit 2
fi
yosh=$(( 10#$1 ))

if (( yosh < 7 )); then
  echo "kichik"
elif (( yosh < 18 )); then
  echo "maktab"
else
  echo "katta"
fi
```

`${1-}` — «`$1`, u berilmagan boʻlsa boʻsh satr». Boʻsh satr regexga mos kelmaydi, demak argumentsiz chaqiruv ham shu tekshiruvda ushlanadi. `10#$1` esa `08` kabi kiritishni oʻnlik son sifatida oʻqiydi.

```terminal
$ chmod +x yosh.sh
$ ./yosh.sh 5
kichik
$ ./yosh.sh 08
maktab
$ ./yosh.sh 18; echo "kod: $?"
katta
kod: 0
$ ./yosh.sh 4.5; echo "kod: $?"
xato: yosh raqamlardan iborat butun son, masalan: ./yosh.sh 12
kod: 2
$ ./yosh.sh; echo "kod: $?"
xato: yosh raqamlardan iborat butun son, masalan: ./yosh.sh 12
kod: 2
$ ./yosh.sh -3 2>/dev/null; echo "kod: $?"
kod: 2
```

Oxirgi buyruqda stderr yashirilgan: ekranda hech narsa yoʻq, demak notoʻgʻri kiritishda skript stdout ga hech narsa yozmagan.

## Koʻp uchraydigan xatolar {#common-mistakes}

- **Tekshiruvsiz arifmetika.** `(( $1 % 2 ))` kabi yozuv `abc` ni 0 deb hisoblaydi, `4.5` da esa xato xabarini chiqarib, ishni davom ettiradi. Natijada skript notoʻgʻri javob beradi va 0 kodi bilan tugaydi.
- **`^` va `$` siz regex.** `[[ $1 =~ [0-9]+ ]]` `12a` ni ham oʻtkazadi.
- **Regex qoʻshtirnoq ichida.** `"^[0-9]+$"` oddiy matn sifatida qidiriladi.
- **`08` va `09`.** Regex ularni toʻgʻri son deb oʻtkazadi, arifmetika esa xato beradi: `10#` qoʻshing yoki sonni hisoblamasdan, satr sifatida tekshiring (masalan, `case` bilan oxirgi belgisini).
- **Manfiy son va `10#`.** `10#-8` xato beradi: minusni avval ajratib oling.
- **Xato xabari stdout ga yoziladi** yoki `exit` kodi unutiladi.

## Xulosa {#recap}

- `if` buyruqning chiqish kodiga qaraydi; `[[ ]]` va `(( ))` ham buyruqlar.
- Qiymat shaklini `[[ $x =~ ^…$ ]]` bilan, sonlarni `(( ))` bilan tekshiring.
- Avval tekshiruv, keyin hisob; notoʻgʻri kiritishda xabar stderr ga va `exit` kerakli kod bilan.
- Nol bilan boshlangan sonlardan ehtiyot boʻling: `10#`.

## Lab {#labs}

Lab da son haqida javob beradigan va notoʻgʻri kiritishni rad etadigan skript yozasiz.

::lab{id=bash-even-odd}
