---
kind: lesson
course: BASH-101
module: 2
slug: stdin-read-awk
locale: uz
title: "Kirishni qatorma-qator oʻqish: read va awk"
summary: "Skript stdin dan qanday oʻqiydi, while read qatorni maydonlarga qanday boʻladi, awk bilan maydon boʻyicha sanash va yigʻindi hisoblash, grep -c ning ikkita tuzogʻi."
duration: 20m
level: 1
goals:
  - "Skriptga maʼlumotni stdin orqali berish va uni while read -r bilan oʻqish"
  - "IFS yordamida qatorni vergul yoki boshqa ajratuvchi boʻyicha maydonlarga boʻlish"
  - "awk da maydonni aynan solishtirib, qatorlarni sanash va ustun yigʻindisini hisoblash"
  - "Bash oʻzgaruvchisini awk ga -v bilan uzatish"
  - "Hech narsa topilmagan holatda ham toʻgʻri natija va 0 kodi qaytarish"
sources:
  - {title: "Bash Reference Manual (Edition 5.3): Redirections, Bash Builtins (read), Word Splitting, Pipelines", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
  - {title: "GAWK: Effective AWK Programming (Fields, Field Separators, Options, BEGIN/END, Built-in Variables)", url: "https://www.gnu.org/software/gawk/manual/gawk.html"}
  - {title: "GNU Grep Manual: Exit Status, General Output Control", url: "https://www.gnu.org/software/grep/manual/grep.html"}
relatedLabs: [bash-count-errors, bash-csv-total]
lastChecked: 2026-12-23
toolVersions: [{tool: bash, version: "5.3.9"}, {tool: gawk, version: "5.3.2"}, {tool: grep, version: "3.12"}]
---
## Avval nimani bilish kerak {#prerequisites}

Skript yozish va ishga tushirish, `if`, `[[ ]]`, `$(( ))` va chiqish kodlari (oldingi ikki dars).

## Stdin: skriptga maʼlumot berish {#stdin}

Koʻp buyruqlar fayl nomi berilmasa, standart kirishdan (stdin) oʻqiydi. `<` faylni stdin ga ulaydi, `|` esa oldingi buyruqning chiqishini. Misollar uchun ishlar jurnalini yarating: har qatorda ish nomi, holati, davomiyligi (soniya) va izoh bor.

```text title="ishlar.log"
backup OK 12 tugadi
deploy FAILED 3 image topilmadi
report OK 40 FAILED testlar qayta ishladi
FAILED-alert OK 1 xabar yuborildi
backup FAILED 7 diskda joy qolmadi
```

```terminal
$ wc -l < ishlar.log
5
$ cat ishlar.log | wc -l
5
```

Skript ichidagi buyruqlar skriptning stdin ini meros qilib oladi. Demak, skript ichida `wc -l` yoki `awk '…'` fayl nomisiz yozilsa, `./skript.sh < ishlar.log` deb chaqirilganda oʻsha buyruq aynan shu faylni oʻqiydi.

## while read: Bash ning oʻzida oʻqish {#while-read}

`read` stdin dan bitta qator oʻqiydi, uni soʻzlarga boʻladi va oʻzgaruvchilarga tarqatadi; ortib qolgan soʻzlar oxirgi oʻzgaruvchiga tushadi. Qatorlar tugaganda `read` noldan farqli kod qaytaradi va `while` toʻxtaydi:

```terminal
$ while read -r ish holat soniya izoh; do echo "$ish -> $holat"; done < ishlar.log
backup -> OK
deploy -> FAILED
report -> OK
FAILED-alert -> OK
backup -> FAILED
```

`-r` ni har doim yozing: usiz `read` teskari chiziqni (`\`) maxsus belgi deb oladi va matnni buzadi.

Soʻzlar qaysi belgida boʻlinishini `IFS` oʻzgaruvchisi belgilaydi (odatda boʻsh joy, tab va yangi qator). Uni faqat bitta `read` uchun oʻzgartirish mumkin:

```terminal
$ IFS=, read -r a b c <<< "Aziza Karimova,k1,70"; echo "[$a] [$b] [$c]"
[Aziza Karimova] [k1] [70]
$ read -r a b c <<< "Aziza Karimova,k1,70"; echo "[$a] [$b] [$c]"
[Aziza] [Karimova,k1,70] []
```

`<<<` oʻng tomondagi satrni buyruqning stdin iga beradi. Qatorni boʻlmasdan, butunligicha olish uchun `while IFS= read -r qator` yoziladi.

## awk: maydonlar bilan ishlash {#awk-fields}

`awk` har bir qatorni maydonlarga boʻladi: `$1` — birinchi maydon, `$2` — ikkinchi, `$0` — butun qator, `NF` — maydonlar soni, `NR` — qator raqami. Dastur `shart { amal }` juftliklaridan iborat; amal yozilmasa, shartga mos qator chop etiladi:

```terminal
$ awk '{ print $1, $3 }' ishlar.log
backup 12
deploy 3
report 40
FAILED-alert 1
backup 7
$ awk '$2 == "FAILED"' ishlar.log
deploy FAILED 3 image topilmadi
backup FAILED 7 diskda joy qolmadi
```

awk dasturi bittalik tirnoq ichida yoziladi, shunda `$2` ni Bash emas, awk oʻqiydi. `$2 == "FAILED"` maydonni **aynan** solishtiradi: izohida `FAILED` soʻzi bor `report` qatori ham, nomi `FAILED-alert` boʻlgan ish ham chiqmadi.

Sanash uchun oʻzgaruvchi va `END` bloki kerak. `END` hamma qatorlar oʻqib boʻlingach bir marta bajariladi:

```terminal
$ awk '$2 == "FAILED" { n++ } END { print n }' ishlar.log
2
$ awk '$2 == "XATO" { n++ } END { print n }' ishlar.log

$ awk '$2 == "XATO" { n++ } END { print n + 0 }' ishlar.log
0
```

awk da qiymat berilmagan oʻzgaruvchi boʻsh satrga teng, songa aylantirilsa — nolga. Shuning uchun birorta qator mos kelmasa, `print n` boʻsh qator chiqaradi, `print n + 0` esa `0` ni.

## grep -c ning ikkita tuzogʻi {#grep-count}

`grep -c` mos kelgan qatorlarni sanaydi, lekin u maydonni emas, butun qatorni qidiradi. Bundan tashqari, birorta qator topilmasa, `grep` 1 kodi bilan tugaydi:

```terminal
$ grep -c FAILED ishlar.log
4
$ grep -c XATO ishlar.log; echo "kod: $?"
0
kod: 1
```

Birinchi natija notoʻgʻri (aslida ikkita ish yiqilgan). Ikkinchisida son toʻgʻri, lekin skriptning oxirgi buyrugʻi shu boʻlsa, skript ham 1 kodi bilan tugaydi. Buni `grep -c XATO || true` bilan tuzatish mumkin, maydon muammosi esa qoladi.

## CSV: ajratuvchi va tashqaridan qiymat {#csv}

```text title="baholar.csv"
talaba,guruh,ball
Aziza,k1,80
Bekzod,k10,95
Aziza Karimova,k1,70
Dilshod,k2,60
```

`-F,` awk ga maydonlar vergul bilan ajratilganini aytadi. `NR > 1` birinchi qatorni (sarlavhani) oʻtkazib yuboradi. `-v nom=qiymat` esa dastur boshlanishidan oldin awk oʻzgaruvchisiga qiymat beradi — Bash oʻzgaruvchisini awk ga uzatishning toʻgʻri yoʻli shu:

```terminal
$ awk -F, 'NR > 1 { print $1 }' baholar.csv
Aziza
Bekzod
Aziza Karimova
Dilshod
$ g=k1
$ awk -F, -v g="$g" 'NR > 1 && $2 == g { s += $3 } END { print s + 0 }' baholar.csv
150
$ awk -F, '$2 == "$g" { s += $3 } END { print s + 0 }' baholar.csv
0
$ grep -c k1 baholar.csv
3
```

Uchinchi buyruq nima uchun 0 berdi? Bittalik tirnoq ichida `$g` ni Bash almashtirmaydi, awk esa uni `"$g"` matni deb oʻqiydi. Oxirgi buyruq yana bir tuzoqni koʻrsatadi: `k1` matni `k10` ichida ham bor.

## Amaliy misol: ikki xil yechim {#worked-example}

**Birinchi skript** yiqilgan ishlar sonini Bash sikli bilan sanaydi:

```bash title="yiqilgan.sh"
#!/bin/bash
son=0
while read -r ish holat soniya izoh; do
  if [[ $holat == FAILED ]]; then
    son=$(( son + 1 ))
  fi
done
echo "$son"
```

**Ikkinchi skript** argumentda berilgan guruhning ballari yigʻindisini awk bilan hisoblaydi:

```bash title="guruh.sh"
#!/bin/bash
awk -F, -v g="$1" 'NR > 1 && $2 == g { s += $3 } END { print s + 0 }'
```

```terminal
$ chmod +x yiqilgan.sh guruh.sh
$ ./yiqilgan.sh < ishlar.log
2
$ ./yiqilgan.sh < /dev/null; echo "kod: $?"
0
kod: 0
$ ./guruh.sh k1 < baholar.csv
150
$ ./guruh.sh k10 < baholar.csv
95
$ ./guruh.sh k9 < baholar.csv; echo "kod: $?"
0
kod: 0
```

`/dev/null` — boʻsh kirish. Ikkala skript ham boʻsh kirishda va «hech narsa topilmadi» holatida `0` chiqarib, 0 kodi bilan tugaydi: sikldan keyingi `echo` va awk ning `END` bloki har doim bajariladi.

## Koʻp uchraydigan xatolar {#common-mistakes}

- **Maydon oʻrniga butun qatorni qidirish.** `grep SOʻZ` soʻz qatorning istalgan joyida boʻlsa ham topadi. Maydonni `$2 == "…"` yoki `[[ $holat == … ]]` bilan solishtiring.
- **Nomning bir qismi mos kelishi.** `grep "^Aziza"` `Aziza Karimova` qatorini ham oladi, `$2 ~ /k1/` esa `k10` ni; `==` aynan solishtiradi.
- **Bash oʻzgaruvchisi bittalik tirnoq ichida.** `-v` dan foydalaning.
- **Sarlavha unutiladi.** awk da `NR > 1`; Bash siklida sikldan oldin bitta `read -r sarlavha`.
- **Boʻsh natija.** `print s` boʻsh qator beradi, `print s + 0` — `0`.
- **Sikl pipeline ichida.** `cat fayl | while read …; do son=…; done` da sikl alohida jarayonda (subshell) ishlaydi va `son` sikldan keyin eski qiymatida qoladi. Skript stdin dan oʻqisa yoki `done < fayl` yozilsa, bu muammo yoʻq.

## Xulosa {#recap}

- Fayl nomisiz yozilgan buyruq skriptning stdin ini oʻqiydi.
- `while read -r a b c` qatorni maydonlarga boʻladi; ajratuvchi `IFS` da.
- awk: `-F` ajratuvchi, `-v` tashqi qiymat, `$N == "…"` aynan solishtirish, `END { print n + 0 }` natija.
- `grep -c` butun qatorni qidiradi va topmasa 1 kodi bilan tugaydi.

## Lab {#labs}

Ikkita lab shu darsga tayanadi: birinchisida log qatorlarini maydon boʻyicha sanaysiz, ikkinchisida CSV ustunini yigʻasiz.

::lab{id=bash-count-errors}

::lab{id=bash-csv-total}
