---
kind: lesson
course: BASH-101
module: 3
slug: getopts-argumentlarni-uzatish
locale: uz
title: "Parametrlar va buyruqni uzatish: getopts, \"$@\" va sikllar"
summary: "getopts bilan -n N va -r kabi parametrlarni oʻqish, shift, argumentlarni \"$@\" orqali boshqa buyruqqa oʻzgartirmasdan uzatish, buyruqning chiqish kodini saqlash va sanoqli sikl."
duration: 22m
level: 2
goals:
  - "getopts yordamida qiymatli va qiymatsiz parametrlarni istalgan tartibda oʻqish"
  - "Nomaʼlum parametr va qiymatsiz qolgan parametrni ushlab, foydalanish xabari bilan tugash"
  - "\"$@\" bilan $* farqini tushuntirish va argumentlarni buyruqqa oʻzgartirmasdan uzatish"
  - "Buyruqning chiqish kodini oʻzgaruvchida saqlab, skriptni shu kod bilan tugatish"
  - "for (( )) sikli bilan amalni cheklangan marta takrorlash"
sources:
  - {title: "Bash Reference Manual (Edition 5.3): Bourne Shell Builtins (getopts, shift, break, exit), Special Parameters, Looping Constructs", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
  - {title: "GNU Bash Reference Manual", url: "https://www.gnu.org/software/bash/manual/bash.html"}
  - {title: "POSIX.1-2024: getopts", url: "https://pubs.opengroup.org/onlinepubs/9799919799/utilities/getopts.html"}
relatedLabs: [bash-getopts-head, bash-retry]
lastChecked: 2026-12-23
toolVersions: [{tool: bash, version: "5.3.9"}]
---
## Avval nimani bilish kerak {#prerequisites}

Argumentlar (`$1`, `$#`), `case`, `[[ =~ ]]`, `(( ))`, funksiyalar va chiqish kodlari (1-, 2- va 4-darslar).

## getopts qanday ishlaydi {#getopts}

`ls -l`, `head -n 5` dagi `-l` va `-n 5` — parametrlar (options). Ularni `$1`, `$2` orqali qoʻlda oʻqish noqulay: foydalanuvchi `-r -n 5`, `-n5 -r` yoki `-rn 5` deb yozishi mumkin. Bash ning ichki `getopts` buyrugʻi bu shakllarning hammasini tushunadi.

`getopts 'SATR' nom` har chaqirilganda navbatdagi parametr harfini `nom` oʻzgaruvchisiga yozadi; parametrlar tugaganda noldan farqli kod qaytaradi, shuning uchun u `while` bilan ishlatiladi. Satrda ruxsat etilgan harflar sanaladi; harfdan keyingi `:` «bu parametr qiymat oladi» degani, qiymat `OPTARG` ga tushadi. `OPTIND` — navbatdagi oʻqiladigan argumentning tartib raqami.

```bash title="iz.sh"
#!/bin/bash
while getopts ':t:k' p; do
  echo "p=$p OPTARG=${OPTARG-}"
done
shift $(( OPTIND - 1 ))
echo "qolgan argumentlar: $#"
```

```terminal
$ chmod +x iz.sh
$ ./iz.sh -k -t 5 fayl.txt
p=k OPTARG=
p=t OPTARG=5
qolgan argumentlar: 1
$ ./iz.sh -kt5 fayl.txt
p=k OPTARG=
p=t OPTARG=5
qolgan argumentlar: 1
$ ./iz.sh -x -t
p=? OPTARG=x
p=: OPTARG=t
qolgan argumentlar: 0
```

Uchta narsaga eʼtibor bering:

- **Satr boshidagi `:`** «jim» rejimni yoqadi: `getopts` oʻzi xabar chiqarmaydi. Nomaʼlum parametrda `p` ga `?`, qiymati yetishmagan parametrda `:` yoziladi, harfning oʻzi esa `OPTARG` da boʻladi. Xabarni oʻzingiz yozasiz.
- **`shift $(( OPTIND - 1 ))`** oʻqib boʻlingan parametrlarni tashlab yuboradi; shundan keyin `$1`, `$#` va `"$@"` faqat qolgan argumentlarni bildiradi. `shift N` argumentlarni N ta chapga suradi, `shift` ning oʻzi — bitta.
- `getopts` parametr boʻlmagan birinchi argumentda yoki `--` da toʻxtaydi.

## Amaliy misol 1: matnni takrorlash {#worked-example-options}

`takror.sh [-t N] [-k] MATN...`: matnni N marta (standart 1) chiqaradi, `-k` boʻlsa katta harflar bilan. Notoʻgʻri chaqiruvda — foydalanish xabari stderr ga va kod 2.

```bash title="takror.sh"
#!/bin/bash
foydalanish() {
  echo "foydalanish: $0 [-t N] [-k] MATN..." >&2
  exit 2
}

marta=1
katta=yoq
while getopts ':t:k' p; do
  case $p in
    t) marta=$OPTARG ;;
    k) katta=ha ;;
    *) foydalanish ;;
  esac
done
shift $(( OPTIND - 1 ))

[[ $marta =~ ^[0-9]+$ ]] && (( 10#$marta > 0 )) || foydalanish
(( $# > 0 )) || foydalanish

matn="$*"
if [[ $katta == ha ]]; then
  matn=${matn^^}
fi
for (( i = 1; i <= 10#$marta; i++ )); do
  echo "$i: $matn"
done
```

`case` dagi `*)` tarmogʻi `?` ni ham, `:` ni ham ushlaydi. `getopts` faqat parametr bor-yoʻqligini tekshiradi; qiymatning mazmunini (musbat butun son) sikldan keyin oʻzimiz tekshiramiz. `for (( i = 1; i <= N; i++ ))` — sanoqli sikl: `i` 1 dan N gacha oʻsadi.

```terminal
$ chmod +x takror.sh
$ ./takror.sh -t 2 salom dunyo
1: salom dunyo
2: salom dunyo
$ ./takror.sh -kt 2 salom
1: SALOM
2: SALOM
$ ./takror.sh -t2 -k salom
1: SALOM
2: SALOM
$ ./takror.sh -x salom; echo "kod: $?"
foydalanish: ./takror.sh [-t N] [-k] MATN...
kod: 2
$ ./takror.sh -t; echo "kod: $?"
foydalanish: ./takror.sh [-t N] [-k] MATN...
kod: 2
$ ./takror.sh -t nol salom 2>/dev/null; echo "kod: $?"
kod: 2
```

## "$@": argumentlarni oʻzgartirmasdan uzatish {#passing-arguments}

Skript oʻz argumentlarini boshqa buyruqqa uzatishi kerak boʻlsa, yagona toʻgʻri yozuv — `"$@"`: u har bir argumentni alohida soʻz sifatida, aynan berilgandek beradi. Qoʻshtirnoqsiz `$*` (va `$@`) boʻsh joylarda boʻlinadi, `*` ni fayl nomlariga aylantiradi va boʻsh argumentni yoʻqotadi; `"$*"` esa hammasini bitta soʻzga yopishtiradi.

```bash title="arg.sh"
#!/bin/bash
echo "1-usul:"; printf '  <%s>\n' "$@"
echo "2-usul:"; printf '  <%s>\n' $*
echo "3-usul:"; printf '  <%s>\n' "$*"
```

```terminal
$ chmod +x arg.sh
$ mkdir bosh && cd bosh && touch a.txt b.txt
$ ../arg.sh "qizil  olma" '*' ""
1-usul:
  <qizil  olma>
  <*>
  <>
2-usul:
  <qizil>
  <olma>
  <a.txt>
  <b.txt>
3-usul:
  <qizil  olma * >
$ cd ..
```

`"$@"` ning oʻzi buyruq sifatida ham yozilishi mumkin: birinchi soʻz buyruq nomi, qolganlari uning argumentlari boʻladi.

## Chiqish kodini saqlash {#keeping-exit-status}

`$?` faqat **oxirgi** buyruqning kodini saqlaydi — keyingi har qanday buyruq, hatto `echo` ham uni almashtiradi. `buyruq && …` yoki `if buyruq; then …; fi` dan keyin ham `$?` siz kutgan qiymat boʻlmasligi mumkin:

```terminal
$ false; echo "birinchi: $?"; echo "ikkinchi: $?"
birinchi: 1
ikkinchi: 0
$ if sh -c 'exit 7'; then echo ok; fi; echo "if dan keyin: $?"
if dan keyin: 0
$ if sh -c 'exit 7'; then echo ok; else echo "else ichida: $?"; fi
else ichida: 7
```

Shuning uchun kod kerak boʻlsa, uni buyruqdan keyingi birinchi qatorda oʻzgaruvchiga oling.

## Amaliy misol 2: buyruqni ishga tushirib, kodini aytish {#worked-example-wrapper}

```bash title="kod.sh"
#!/bin/bash
if (( $# == 0 )); then
  echo "foydalanish: $0 BUYRUQ [ARGUMENT...]" >&2
  exit 2
fi
"$@"
kod=$?
echo "chiqish kodi: $kod" >&2
exit "$kod"
```

```terminal
$ chmod +x kod.sh
$ ./kod.sh printf '[%s]\n' "bir  ikki" uch
[bir  ikki]
[uch]
chiqish kodi: 0
$ ./kod.sh sh -c 'exit 7'; echo "kod: $?"
chiqish kodi: 7
kod: 7
```

`"bir  ikki"` ichidagi ikkita boʻsh joy saqlandi, skript esa buyruqning oʻz kodi bilan tugadi.

## Sikl: cheklangan marta tekshirish {#loops}

Koʻpincha amalni «koʻpi bilan N marta, natija chiqishi bilan toʻxta» tarzida bajarish kerak. Sikl ichida `exit` skriptni, `break` esa faqat siklni toʻxtatadi:

```bash title="kut.sh"
#!/bin/bash
for (( i = 1; i <= 3; i++ )); do
  if [[ -e $1 ]]; then
    echo "$i-tekshiruv: $1 topildi"
    exit 0
  fi
  echo "$i-tekshiruv: $1 topilmadi"
  sleep 1
done
exit 1
```

```terminal
$ chmod +x kut.sh
$ ./kut.sh kod.sh; echo "kod: $?"
1-tekshiruv: kod.sh topildi
kod: 0
$ ./kut.sh mavjud-emas.txt; echo "kod: $?"
1-tekshiruv: mavjud-emas.txt topilmadi
2-tekshiruv: mavjud-emas.txt topilmadi
3-tekshiruv: mavjud-emas.txt topilmadi
kod: 1
```

## Koʻp uchraydigan xatolar {#common-mistakes}

- **Parametrlar oʻrin boʻyicha oʻqiladi** (`$1` — `-n`, `$2` — son). `-r -n 2` yoki `-n2` kelganda skript adashadi.
- **Satr boshidagi `:` unutiladi** — `getopts` oʻz xabarini chiqaradi va qiymati yetishmagan parametrda ham `?` beradi.
- **`shift $(( OPTIND - 1 ))` unutiladi** — `$1` hali ham parametrni koʻrsatadi.
- **Qiymat tekshirilmaydi.** `-t nol` yoki `-t 0` ni `getopts` xato demaydi.
- **`$*` yoki `$@` qoʻshtirnoqsiz.** Boʻsh joyli argument boʻlinadi, `*` fayl nomlariga aylanadi.
- **Kod kech olinadi.** `echo` dan keyin `$?` — `echo` ning kodi.

## Xulosa {#recap}

- `while getopts ':n:r' p; do case $p in …; esac; done`, keyin `shift $(( OPTIND - 1 ))`.
- `?` — nomaʼlum parametr, `:` — qiymat yetishmaydi (jim rejimda).
- Argumentlarni uzatish: faqat `"$@"`.
- Kodni darhol saqlang: `kod=$?`, oxirida `exit "$kod"`.

## Lab {#labs}

Birinchi lab da parametrli skript yozasiz. Ikkinchisida boshqa buyruqni argumentlari bilan ishga tushiradigan va uning kodiga qarab ish tutadigan skript yozasiz.

::lab{id=bash-getopts-head}

::lab{id=bash-retry}
