---
kind: lesson
course: BASH-101
module: 2
slug: parametr-kengaytmalari-funksiyalar
locale: uz
title: "Satrlarni kesish va tekshirish: parametr kengaytmalari va funksiyalar"
summary: "${…} yordamida satrning boshini yoki oxirini kesish, harf registrini oʻzgartirish, chegara holatlarni ushlash hamda tekshiruvni funksiyaga ajratib, shakl va oraliqni alohida tekshirish."
duration: 20m
level: 2
goals:
  - "${x#…}, ${x##…}, ${x%…}, ${x%%…} bilan satrning kerakli qismini ajratish"
  - "${x,,} va ${x^^} bilan harf registrini oʻzgartirish"
  - "Ajratuvchi belgi yoʻq yoki satr boshida turgan chegara holatlarni alohida ishlash"
  - "Funksiya yozib, uning chiqish kodini if ichida ishlatish"
  - "Qiymatning shaklini regex bilan, oraligʻini arifmetika bilan tekshirish"
sources:
  - {title: "Bash Reference Manual (Edition 5.3): Shell Parameter Expansion, Shell Functions, Here Strings, Bash Builtins (read, local)", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
  - {title: "GNU Bash Reference Manual", url: "https://www.gnu.org/software/bash/manual/bash.html"}
  - {title: "GNU Grep Manual", url: "https://www.gnu.org/software/grep/manual/grep.html"}
relatedLabs: [bash-lowercase-ext, bash-valid-ipv4]
lastChecked: 2026-12-23
toolVersions: [{tool: bash, version: "5.3.9"}, {tool: grep, version: "3.12"}]
---
## Avval nimani bilish kerak {#prerequisites}

`while IFS= read -r qator` bilan qatorma-qator oʻqish, `[[ … =~ … ]]`, `(( ))` va `10#` (2- va 3-darslar).

## Satrning boshini va oxirini kesish {#trimming}

`${nom…}` koʻrinishidagi yozuvlar oʻzgaruvchi qiymatini tashqi buyruqlarsiz oʻzgartirib beradi (oʻzgaruvchining oʻzi oʻzgarmaydi). Toʻrtta asosiy shakl andazaga mos qismni kesib tashlaydi:

| Yozuv | Nimani kesadi |
|---|---|
| `${x#andaza}` | boshidan, eng qisqa mos qismni |
| `${x##andaza}` | boshidan, eng uzun mos qismni |
| `${x%andaza}` | oxiridan, eng qisqa mos qismni |
| `${x%%andaza}` | oxiridan, eng uzun mos qismni |

Andazada `*` istalgan belgilar ketma-ketligini bildiradi:

```terminal
$ yol=/var/log/nginx/access.log.gz
$ echo "${yol##*/}"
access.log.gz
$ echo "${yol%/*}"
/var/log/nginx
$ echo "${yol%%.*}"
/var/log/nginx/access
$ echo "${yol#*.}"
log.gz
```

`##*/` oxirgi `/` gacha boʻlgan hamma narsani kesadi — fayl nomi qoladi. `%/*` esa oxirgi `/` dan boshlab kesadi — katalog qoladi. Eslab qolish uchun: AQSH klaviatura tartibida `#` `$` dan chapda (bosh tomon), `%` oʻngda (oxir tomon).

## Harf registri va boshqa shakllar {#case-and-more}

```terminal
$ s="Salom Dunyo"
$ echo "${s,,}"
salom dunyo
$ echo "${s^^}"
SALOM DUNYO
$ echo "${#s}"
11
$ unset port
$ echo "${port:-8080}"
8080
```

`${s,,}` hamma harfni kichik, `${s^^}` katta qiladi; `${#s}` — uzunlik; `${port:-8080}` — oʻzgaruvchi boʻsh yoki yoʻq boʻlsa, oʻrniga `8080`.

## Chegara holatlar {#edge-cases}

Andaza mos kelmasa, hech narsa kesilmaydi va qiymat **butunligicha** qaytadi. Ajratuvchi satr boshida tursa, uning oldidagi qism boʻsh boʻladi:

```terminal
$ q="izoh qatori"
$ echo "[${q%%=*}] [${q#*=}]"
[izoh qatori] [izoh qatori]
$ q="=qiymat"
$ echo "[${q%%=*}] [${q#*=}]"
[] [qiymat]
$ q="TOKEN=a=b"
$ echo "[${q%%=*}] [${q#*=}]"
[TOKEN] [a=b]
```

Shuning uchun kesishdan oldin ikki narsani tekshiring: ajratuvchi umuman bormi (`[[ $q == *=* ]]`) va kerakli qism boʻsh emasmi (`[[ -n … ]]`).

## Amaliy misol 1: kalitni kichik harfga oʻtkazish {#worked-example-keys}

Sozlamalar faylida `KALIT=qiymat` qatorlari bor. Faqat kalitni (birinchi `=` gacha boʻlgan qismni) kichik harfga oʻtkazamiz; qiymat va `=` siz qatorlar oʻzgarmasin.

```text title="sozlama.txt"
DB_HOST=Baza.Ichki
Max Ulanish=20
TOKEN=a=b=C
izoh qatori
=qiymat
```

```bash title="kalit.sh"
#!/bin/bash
while IFS= read -r qator; do
  kalit=${qator%%=*}
  if [[ $qator == *=* && -n $kalit ]]; then
    qiymat=${qator#*=}
    printf '%s=%s\n' "${kalit,,}" "$qiymat"
  else
    printf '%s\n' "$qator"
  fi
done
```

```terminal
$ chmod +x kalit.sh
$ ./kalit.sh < sozlama.txt
db_host=Baza.Ichki
max ulanish=20
token=a=b=C
izoh qatori
=qiymat
```

`IFS= read -r` qatorni boʻsh joylari bilan birga oladi. `printf '%s\n'` uni har doim oʻz holicha chiqaradi; `echo` esa `-n` kabi qatorni oʻziga berilgan parametr deb qabul qiladi.

## Funksiyalar {#functions}

Funksiya — nom berilgan buyruqlar guruhi. U skript kabi argument oladi (`$1`, `$2`, `$#`) va chiqish kodi qaytaradi: bu oxirgi bajarilgan buyruqning kodi yoki `return N`. Demak, funksiyani `if` da bevosita ishlatish mumkin:

```terminal
$ katta() { echo "${1^^}"; }
$ katta salom
SALOM
$ kichikmi() { (( $1 < 10 )); }
$ kichikmi 4; echo $?
0
$ kichikmi 40; echo $?
1
$ if kichikmi 7; then echo "kichik son"; fi
kichik son
```

Funksiya ichidagi oʻzgaruvchilar odatda butun skript uchun umumiy. `local` oʻzgaruvchini faqat shu funksiya ichida koʻrinadigan qiladi:

```terminal
$ f() { local x=ichki; y=ozgardi; }
$ x=asl; y=asl; f; echo "$x $y"
asl ozgardi
```

## Amaliy misol 2: toʻgʻri vaqtlarni ajratish {#worked-example-times}

Kirishdagi qatorlardan faqat toʻgʻri `SOAT:DAQIQA` koʻrinishidagi vaqtlarni chiqaramiz: soat 0–23, daqiqa 0–59.

```text title="vaqtlar.txt"
09:45
24:00
7:05
23:59
12:60
08:09
12:30:15
9.45
```

Faqat shaklni tekshirish yetmaydi — `grep -E` `24:00` va `12:60` ni ham oʻtkazadi:

```terminal
$ grep -E '^[0-9]{1,2}:[0-9]{2}$' vaqtlar.txt
09:45
24:00
7:05
23:59
12:60
08:09
```

Shuning uchun tekshiruv ikki bosqichli: avval shakl, keyin oraliq.

```bash title="vaqt.sh"
#!/bin/bash
togri_vaqt() {
  local soat daqiqa
  [[ $1 =~ ^[0-9]{1,2}:[0-9]{2}$ ]] || return 1
  IFS=: read -r soat daqiqa <<< "$1"
  (( 10#$soat <= 23 && 10#$daqiqa <= 59 ))
}

while IFS= read -r qator; do
  if togri_vaqt "$qator"; then
    printf '%s\n' "$qator"
  fi
done
exit 0
```

`IFS=: read` satrni ikki nuqta boʻyicha boʻladi. `10#` boʻlmasa, `08` va `09` sakkizlik son deb oʻqilib, xato berardi. Funksiyaning oxirgi buyrugʻi `(( … ))` boʻlgani uchun uning natijasi funksiyaning chiqish kodi boʻladi.

```terminal
$ chmod +x vaqt.sh
$ ./vaqt.sh < vaqtlar.txt
09:45
7:05
23:59
08:09
$ printf 'salom\n25:00\n' | ./vaqt.sh; echo "kod: $?"
kod: 0
```

Bitta ham toʻgʻri qator boʻlmasa, skript hech narsa chiqarmaydi va 0 kodi bilan tugaydi.

## Koʻp uchraydigan xatolar {#common-mistakes}

- **`#` va `##` (yoki `%` va `%%`) adashtiriladi.** Bir nechta ajratuvchi boʻlsa natija boshqacha: `TOKEN=a=b` da `${q#*=}` — `a=b`, `${q##*=}` — `b`.
- **Ajratuvchi yoʻq holat unutiladi.** `${q#*=}` butun satrni qaytaradi va skript uni «qiymat» deb oʻylaydi.
- **Butun satr oʻzgartiriladi.** `tr 'A-Z' 'a-z'` yoki `${qator,,}` hamma harfni kichraytiradi, faqat kerakli qismni emas.
- **Faqat shakl tekshiriladi.** Regex `[0-9]{1,3}` 999 ni ham oʻtkazadi: oraliqni `(( ))` bilan alohida tekshiring.
- **Regexda nuqta.** `.` istalgan belgini bildiradi; aynan nuqta kerak boʻlsa `\.` yozing.
- **Sikl oxiridagi `[[ … ]] && buyruq`.** Oxirgi qatorda shart yolgʻon boʻlsa, skript 1 kodi bilan tugaydi. `if` ishlating yoki oxirida `exit 0` yozing.

## Xulosa {#recap}

- `#`/`##` boshidan, `%`/`%%` oxiridan kesadi; bitta belgi — eng qisqa, ikkita — eng uzun moslik.
- Andaza mos kelmasa, qiymat oʻzgarmaydi: ajratuvchi borligini oldindan tekshiring.
- Tekshiruvni funksiyaga chiqaring: uning chiqish kodi `if` uchun tayyor shart.
- Shakl — regex bilan, oraliq — `(( 10#… ))` bilan.

## Lab {#labs}

Birinchi lab da satrning bir qismini oʻzgartirasiz, ikkinchisida qatorlarni shakl va oraliq boʻyicha saralaysiz.

::lab{id=bash-lowercase-ext}

::lab{id=bash-valid-ipv4}
