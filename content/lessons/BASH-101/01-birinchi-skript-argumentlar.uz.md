---
kind: lesson
course: BASH-101
module: 1
slug: birinchi-skript-argumentlar
locale: uz
title: "Birinchi skript: argumentlar, qoʻshtirnoq va chiqish kodi"
summary: "Bash skriptini yaratish va ishga tushirish, argumentlarni oʻqish, qoʻshtirnoqning vazifasi, stdout bilan stderr farqi va chiqish kodi."
duration: 15m
level: 1
goals:
  - "Skript faylini yaratib, uni bajariladigan qilish va ishga tushirish"
  - "$1, $2, $# va $0 yordamida argumentlarni oʻqish"
  - "Qoʻshtirnoq boʻsh joyli qiymatni qanday saqlashini tushuntirish"
  - "Xato xabarini stderr ga yozish va skriptni kerakli chiqish kodi bilan tugatish"
sources:
  - {title: "Bash Reference Manual (Edition 5.3): Shell Scripts, Positional Parameters, Special Parameters, Quoting, Exit Status, Redirections", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
  - {title: "GNU Bash Reference Manual", url: "https://www.gnu.org/software/bash/manual/bash.html"}
relatedLabs: [bash-hello-args]
lastChecked: 2026-12-23
toolVersions: [{tool: bash, version: "5.3.9"}]
---
## Avval nimani bilish kerak {#prerequisites}

Terminalda buyruq yozishni, `ls` va `cat` kabi oddiy buyruqlarni hamda matn muharririda (masalan, `nano`) fayl saqlashni bilsangiz yetarli. Dasturlash tajribasi shart emas.

## Skript nima {#what-is-a-script}

Skript — ketma-ket bajariladigan buyruqlar yozilgan matn fayli. Faylning birinchi qatori `#!` belgilari bilan boshlansa, qatorning qolgan qismi shu faylni bajaradigan dasturni koʻrsatadi. Bizda bu Bash: `#!/bin/bash`.

`sanoq.sh` nomli fayl yarating (`nano sanoq.sh`) va ichiga quyidagini yozing:

```bash title="sanoq.sh"
#!/bin/bash
echo "Skript nomi: $0"
echo "Argumentlar soni: $#"
echo "Birinchi: $1"
echo "Ikkinchi: $2"
```

Yangi fayl oddiy matn fayli, uni hali buyruq sifatida ishga tushirib boʻlmaydi:

```terminal
$ ./sanoq.sh olma
bash: ./sanoq.sh: Permission denied
$ chmod +x sanoq.sh
$ ./sanoq.sh olma "qizil anor"
Skript nomi: ./sanoq.sh
Argumentlar soni: 2
Birinchi: olma
Ikkinchi: qizil anor
```

`chmod +x` faylga bajarish huquqini beradi. `./` esa «shu katalogdagi fayl» degani: Bash buyruqni faqat `PATH` dagi kataloglardan qidiradi, joriy katalog esa odatda ular orasida yoʻq.

## Argumentlar {#arguments}

Skript nomidan keyin yozilgan soʻzlar — argumentlar. Skript ichida ular maxsus nomlar orqali oʻqiladi:

| Yozuv | Maʼnosi |
|---|---|
| `$1`, `$2`, … | birinchi, ikkinchi, … argument |
| `$#` | argumentlar soni |
| `$0` | skript qanday nom bilan chaqirilgani |

Yuqoridagi misolda `"qizil anor"` qoʻshtirnoq ichida yozilgani uchun bitta argument boʻlib bordi. Argument berilmasa, `$1` shunchaki boʻsh boʻladi, xato chiqmaydi:

```terminal
$ ./sanoq.sh
Skript nomi: ./sanoq.sh
Argumentlar soni: 0
Birinchi: 
Ikkinchi: 
```

## Qoʻshtirnoq nima uchun kerak {#quoting}

Bash oʻzgaruvchi qiymatini qoʻyib boʻlgach, qoʻshtirnoqsiz natijani boʻsh joylar boʻyicha soʻzlarga boʻladi. Qoʻshtirnoq (`"…"`) ichida esa qiymat bir butun qoladi. `printf '<%s>\n'` har bir argumentni alohida qatorda koʻrsatadi, shuning uchun farq yaqqol koʻrinadi:

```terminal
$ ism="Vali   Aliyev"
$ printf '<%s>\n' $ism
<Vali>
<Aliyev>
$ printf '<%s>\n' "$ism"
<Vali   Aliyev>
```

Bittalik tirnoq (`'…'`) ichida hamma belgi oʻz holicha qoladi, `$` ham. Qoʻshtirnoq ichida esa `$` ishlayveradi:

```terminal
$ echo 'Qiymat: $ism'
Qiymat: $ism
$ echo "Qiymat: $ism"
Qiymat: Vali   Aliyev
```

Qoida oddiy: oʻzgaruvchi va argumentni deyarli har doim qoʻshtirnoq ichida yozing — `"$1"`, `"$ism"`.

## Chiqish kodi {#exit-status}

Har bir buyruq tugaganda 0 dan 255 gacha son qaytaradi: chiqish kodi. 0 — muvaffaqiyat, boshqa har qanday son — xato. Oxirgi buyruqning kodi `$?` da turadi:

```terminal
$ true
$ echo $?
0
$ ls /yoq-katalog
ls: cannot access '/yoq-katalog': No such file or directory
$ echo $?
2
$ mavjud-emas
bash: mavjud-emas: command not found
$ echo $?
127
```

Bash topilmagan buyruq uchun 127 ni, topilgan, lekin bajarib boʻlmaydigan fayl uchun 126 ni qaytaradi (yuqoridagi `Permission denied` aynan shu holat). Skript `exit N` bilan oʻzi tanlagan kod bilan tugaydi. `exit` yozilmasa, skriptning kodi — oxirgi bajarilgan buyruqning kodi.

## stdout va stderr {#stdout-stderr}

Dasturning ikkita chiqish oqimi bor: natija uchun stdout va xato xabarlari uchun stderr. Terminalda ikkalasi ham ekranga chiqadi, lekin ularni alohida yoʻnaltirish mumkin. `echo` odatda stdout ga yozadi; `>&2` uni stderr ga yoʻnaltiradi:

```terminal
$ echo "natija"
natija
$ echo "xato xabari" >&2
xato xabari
$ ls /yoq-katalog 2>/dev/null
$ echo $?
2
```

Oxirgi misolda `2>/dev/null` stderr ni «yoʻq joyga» yubordi: `ls` ning xabari koʻrinmadi, chiqish kodi esa 2 ligicha qoldi. Bu ajratish muhim: skript natijasini boshqa dastur oʻqiganda xato xabari natijaga aralashib ketmasligi kerak.

## Amaliy misol: toʻlov haqida xabar {#worked-example}

Skript aynan ikkita argument olsin: mijoz va summa. Argumentlar soni boshqacha boʻlsa, foydalanish qoidasini stderr ga yozib, 2 kodi bilan tugasin.

```bash title="tolov.sh"
#!/bin/bash
if [ "$#" -ne 2 ]; then
  echo "foydalanish: $0 MIJOZ SUMMA" >&2
  exit 2
fi
echo "Mijoz: $1, summa: $2"
```

`[ "$#" -ne 2 ]` — «argumentlar soni 2 ga teng emas» sharti (shartlar keyingi darsda batafsil). Sinab koʻramiz:

```terminal
$ chmod +x tolov.sh
$ ./tolov.sh "Anvar Karimov" 5000
Mijoz: Anvar Karimov, summa: 5000
$ echo $?
0
$ ./tolov.sh Anvar Karimov 5000
foydalanish: ./tolov.sh MIJOZ SUMMA
$ echo $?
2
$ ./tolov.sh > natija.txt
foydalanish: ./tolov.sh MIJOZ SUMMA
$ wc -c < natija.txt
0
```

Qoʻshtirnoqsiz `Anvar Karimov 5000` uchta argument boʻldi, shuning uchun skript rad etdi. Oxirgi ikki buyruq stdout bilan stderr ajralganini koʻrsatadi: stdout `natija.txt` ga yoʻnaltirilgan, fayl esa boʻsh (0 bayt), chunki xabar stderr orqali ekranga chiqdi.

## Koʻp uchraydigan xatolar {#common-mistakes}

- **`chmod +x` unutiladi.** Natija: `Permission denied`, kod 126.
- **Argument tekshirilmaydi.** `$1` boʻsh boʻlsa ham skript ishlayveradi va 0 kodi bilan tugaydi, chaqirgan tomon xatoni sezmaydi.
- **Xato xabari stdout ga yoziladi.** `>&2` qoʻyilmasa, xabar natija bilan aralashadi.
- **Qoʻshtirnoq qoʻyilmaydi.** `$1` oʻrniga `"$1"` yozing, aks holda boʻsh joyli qiymat boʻlinib ketadi.
- **`exit` kodsiz qoldiriladi.** Xato xabaridan keyingi `echo` muvaffaqiyatli bajarilgani uchun skript 0 bilan tugashi mumkin. Xatoda kodni aniq yozing: `exit 1` yoki `exit 2`.

> [!NOTE]
> Qaysi kod nimani bildirishini skript muallifi belgilaydi; faqat 0 har doim muvaffaqiyat. Keng tarqalgan odat: 1 — umumiy xato, 2 — notoʻgʻri foydalanish. Vazifa matnida kod aytilgan boʻlsa, aynan oʻshani qaytaring.

## Xulosa {#recap}

- Skript `#!/bin/bash` bilan boshlanadi va `chmod +x` dan keyin `./nom.sh` koʻrinishida ishga tushadi.
- `$1`, `$2` — argumentlar, `$#` — ularning soni, `$?` — oxirgi buyruqning chiqish kodi.
- `"$1"` qiymatni bir butun saqlaydi.
- Natija stdout ga, xato xabari `>&2` bilan stderr ga yoziladi; xatoda `exit` noldan farqli kod bilan.

## Lab {#labs}

Endi shu bilimni lab da sinang: oʻz skriptingizni yozasiz, u argumentini ishlatadi va argumentsiz chaqirilganda xato bilan tugaydi.

::lab{id=bash-hello-args}
