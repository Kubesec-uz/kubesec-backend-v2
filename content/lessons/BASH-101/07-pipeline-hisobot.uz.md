---
kind: lesson
course: BASH-101
module: 3
slug: pipeline-hisobot
locale: uz
title: "Pipeline: logdan «eng koʻp» hisobotini chiqarish"
summary: "Kichik buyruqlarni | bilan ulab hisobot tuzish: awk bilan maydon boʻyicha saralash, sort va uniq -c bilan sanash, sort -n bilan tartiblash, head bilan cheklash va natijani kerakli koʻrinishga keltirish."
duration: 18m
level: 3
goals:
  - "Pipeline ni bosqichma-bosqich qurish va har bosqich natijasini tekshirish"
  - "sort | uniq -c yordamida takrorlangan qiymatlarni sanash"
  - "sort -n, -r va -k bilan sonlar boʻyicha tartiblash, teng qiymatlar tartibini boshqarish"
  - "uniq -c natijasidagi ortiqcha boʻsh joylarni olib tashlab, chiqishni aniq koʻrinishga keltirish"
  - "Kerakli maydonni aynan tekshirish va boʻsh kirishda ham 0 kodi bilan tugash"
sources:
  - {title: "GNU Coreutils 9.11 Manual: sort invocation, uniq invocation, head invocation", url: "https://www.gnu.org/software/coreutils/manual/coreutils.html"}
  - {title: "GAWK: Effective AWK Programming (Fields, Regexp Usage, Arrays)", url: "https://www.gnu.org/software/gawk/manual/gawk.html"}
  - {title: "Bash Reference Manual (Edition 5.3): Pipelines", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
relatedLabs: [bash-log-top-ips]
lastChecked: 2026-12-23
toolVersions: [{tool: bash, version: "5.3.9"}, {tool: gawk, version: "5.3.2"}, {tool: coreutils, version: "9.11"}]
---
## Avval nimani bilish kerak {#prerequisites}

awk da maydonlar (`$1`, `$2`) va `$N == "…"` sharti, stdin dan oʻqiydigan skript (3-dars).

## Pipeline nima {#pipeline}

`|` belgisi chapdagi buyruqning stdout ini oʻngdagi buyruqning stdin iga ulaydi. Shu tarzda har biri bitta ishni bajaradigan kichik buyruqlardan zanjir tuziladi. Zanjirning chiqish kodi — **oxirgi** buyruqning kodi:

```terminal
$ false | true; echo $?
0
$ true | false; echo $?
1
```

Misol uchun amallar jurnalini olamiz: vaqt, foydalanuvchi, amal, natija va ixtiyoriy izoh.

```text title="amallar.log"
10:00:01 ali deploy OK
10:00:07 vali deploy FAIL image topilmadi
10:01:15 ali backup FAIL diskda joy qolmadi
10:02:30 gani deploy OK oldingi FAIL tuzatildi
10:03:02 vali deploy FAIL image topilmadi
10:04:44 soli restart FAIL vaqt tugadi
10:05:10 vali backup FAIL diskda joy qolmadi
10:06:00 ali deploy FAIL image topilmadi
10:07:21 gani report OK FAIL soni: 0
```

Savol: qaysi ikki foydalanuvchida muvaffaqiyatsiz (`FAIL`) amallar eng koʻp? Javobni `FOYDALANUVCHI: SON` koʻrinishida chiqaramiz.

## 1-bosqich: kerakli qatorlar va kerakli maydon {#filter}

Natija toʻrtinchi maydonda turadi. awk shu maydonni aynan tekshiradi va faqat foydalanuvchi nomini chiqaradi:

```terminal
$ awk '$4 == "FAIL" { print $2 }' amallar.log
vali
ali
vali
soli
vali
ali
```

Maydonlarni sanashda ehtiyot boʻling: awk qatorni faqat boʻsh joylar boʻyicha boʻladi, qavs va qoʻshtirnoqlarni tushunmaydi. Masalan, `[21/Dec/2026 10:00]` — ikkita maydon, `"GET /x"` ham ikkita. Notanish formatda avval maydonlarni raqamlab koʻring:

```terminal
$ echo 'ali [21/Dec/2026 10:00] "GET /x" 200' | awk '{ for (i = 1; i <= NF; i++) print i": "$i }'
1: ali
2: [21/Dec/2026
3: 10:00]
4: "GET
5: /x"
6: 200
```

Maydon aniq bir qiymatga emas, shaklga mos kelishi kerak boʻlsa, `~` operatori maydonni regulyar ifodaga solishtiradi: `$4 ~ /^FA/` — «toʻrtinchi maydon `FA` bilan boshlanadi». `^` va `$` bu yerda maydonning boshi va oxirini bildiradi.

## 2-bosqich: sanash {#count}

`uniq -c` har bir qator necha marta kelganini sanaydi, lekin u faqat **yonma-yon** turgan bir xil qatorlarni birlashtiradi. Shuning uchun undan oldin `sort` kerak:

```terminal
$ awk '$4 == "FAIL" { print $2 }' amallar.log | uniq -c
      1 vali
      1 ali
      1 vali
      1 soli
      1 vali
      1 ali
$ awk '$4 == "FAIL" { print $2 }' amallar.log | sort | uniq -c
      2 ali
      1 soli
      3 vali
```

## 3-bosqich: tartiblash va cheklash {#sort-and-limit}

`sort` odatda qatorlarni matn sifatida solishtiradi; `-n` sonlar boʻyicha, `-r` teskari tartibda saralaydi. Farqi:

```terminal
$ printf '%s\n' 9 10 100 25 | sort
10
100
25
9
$ printf '%s\n' 9 10 100 25 | sort -rn
100
25
10
9
```

`head -n N` birinchi N qatorni qoldiradi (qator kamroq boʻlsa, borini):

```terminal
$ awk '$4 == "FAIL" { print $2 }' amallar.log | sort | uniq -c | sort -rn | head -n 2
      3 vali
      2 ali
```

**Sonlar teng boʻlsa-chi?** `sort` kalitlar teng chiqqan qatorlarni oxirgi chora sifatida butun qator boʻyicha solishtiradi, va `-r` bu solishtirishga ham taʼsir qiladi. `-k1,1nr` «faqat birinchi maydon, son sifatida, teskari» degani; ikkinchi kalit bilan teng qatorlar tartibini oʻzingiz belgilaysiz:

```terminal
$ printf '%s\n' "2 b" "3 z" "2 a" "2 c" | sort -rn
3 z
2 c
2 b
2 a
$ printf '%s\n' "2 b" "3 z" "2 a" "2 c" | sort -k1,1nr -k2,2
3 z
2 a
2 b
2 c
```

Vazifada teng qiymatlar tartibi aytilmagan boʻlsa, u muhim emas; aytilgan boʻlsa — kalitlarni aniq yozing.

## 4-bosqich: chiqish koʻrinishi {#format}

`uniq -c` sonni oʻngga tekislab, oldiga boʻsh joylar qoʻyadi. Natijani boshqa dastur oʻqisa yoki aniq koʻrinish talab qilinsa, bu boʻsh joylar xalaqit beradi. Oxirgi awk maydonlarni qayta yigʻadi:

```terminal
$ awk '$4 == "FAIL" { print $2 }' amallar.log | sort | uniq -c | sort -rn | head -n 2 | awk '{ print $2 ": " $1 }'
vali: 3
ali: 2
```

awk da `print $1, $2` maydonlar orasiga bitta boʻsh joy qoʻyadi, `print $2 ": " $1` esa qismlarni aynan yozilgandek yopishtiradi.

## Amaliy misol: skript {#worked-example}

Uzun pipeline ni har `|` dan keyin yangi qatorga oʻtkazib yozish mumkin:

```bash title="muammoli.sh"
#!/bin/bash
awk '$4 == "FAIL" { print $2 }' |
  sort |
  uniq -c |
  sort -k1,1nr -k2,2 |
  head -n 2 |
  awk '{ print $2 ": " $1 }'
```

```terminal
$ chmod +x muammoli.sh
$ ./muammoli.sh < amallar.log
vali: 3
ali: 2
$ printf '10:00:01 ali deploy FAIL x\n' | ./muammoli.sh
ali: 1
$ printf '10:00:01 ali deploy OK\n' | ./muammoli.sh; echo "kod: $?"
kod: 0
```

Mos qator bitta boʻlsa — bitta qator chiqadi; umuman boʻlmasa — hech narsa, va kod 0: zanjirdagi buyruqlarning hech biri boʻsh kirishni xato demaydi.

## Koʻp uchraydigan xatolar {#common-mistakes}

Eng koʻp uchraydigan xato — maydon oʻrniga butun qatorni `grep` bilan qidirish. `grep FAIL` izohida `FAIL` soʻzi bor `OK` qatorlarni ham oladi va hisobni buzadi:

```terminal
$ grep FAIL amallar.log | awk '{ print $2 }' | sort | uniq -c | sort -rn
      3 vali
      2 gani
      2 ali
      1 soli
```

`gani` da birorta ham muvaffaqiyatsiz amal yoʻq, lekin u roʻyxatda, hatto ikkinchi oʻrinda. Bundan tashqari, `grep` hech narsa topmasa 1 kodi bilan tugaydi. Boshqa xatolar:

- **`sort` siz `uniq -c`.** Har bir qator alohida sanaladi.
- **`sort -r` (`-n` siz).** 9 soni 10 dan «katta» boʻlib qoladi.
- **Boshidagi boʻsh joylar** olib tashlanmaydi, natija kutilgan koʻrinishga mos kelmaydi.
- **Notoʻgʻri maydon raqami.** Qavs yoki qoʻshtirnoq ichidagi boʻsh joylar ham maydonni boʻladi: sanab tekshiring.

## Xulosa {#recap}

- Qolip: `awk 'shart { print maydon }' | sort | uniq -c | sort -rn | head -n N | awk '{ … }'`.
- Har bosqichni alohida ishga tushirib, natijasiga qarang — xato qayerda ekanini shunda koʻrasiz.
- Shartni butun qatorga emas, aniq maydonga qoʻying.
- `uniq -c` dan oldin `sort`; sonlar uchun `sort -n`; oxirida koʻrinishni tuzating.

## Lab {#labs}

Lab da veb-server access logidan shunday hisobot chiqarasiz: qaysi maydon kerakligini oʻzingiz aniqlab, sanaysiz va saralaysiz.

::lab{id=bash-log-top-ips}
