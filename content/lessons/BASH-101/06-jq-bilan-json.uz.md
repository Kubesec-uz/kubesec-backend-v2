---
kind: lesson
course: BASH-101
module: 3
slug: jq-bilan-json
locale: uz
title: "jq bilan JSON ni filtrlash"
summary: "jq filtrlari: massiv elementlarini aylanish, select bilan saralash, mantiqiy qiymat va matn farqi, yoʻq maydonlar, massiv ichidan qidirish hamda buzilgan JSON da skriptni toʻgʻri kod bilan tugatish."
duration: 22m
level: 3
goals:
  - "jq da .[] , .maydon va | yordamida massiv elementlaridan kerakli maydonni olish"
  - "select bilan elementlarni shart boʻyicha saralash va -r bilan oddiy matn chiqarish"
  - "true bilan \"true\" va son bilan matn farqini hisobga olib, aynan solishtirish"
  - "Yoʻq maydonni // va []? bilan xatosiz ishlash"
  - "jq ning chiqish kodiga qarab, skriptni oʻz xabari va kodi bilan tugatish"
sources:
  - {title: "jq 1.8 Manual", url: "https://jqlang.org/manual/v1.8/"}
  - {title: "Bash Reference Manual (Edition 5.3): Command Substitution, Conditional Constructs", url: "https://tiswww.case.edu/php/chet/bash/bashref.html"}
relatedLabs: [bash-jq-admins]
lastChecked: 2026-12-23
toolVersions: [{tool: jq, version: "1.8.2"}, {tool: bash, version: "5.3.9"}]
---
## Avval nimani bilish kerak {#prerequisites}

Stdin dan oʻqiydigan skript yozish, `if`, chiqish kodlari va stderr (1–3-darslar). JSON ning tuzilishi: obyekt `{…}`, massiv `[…]`, satr, son, `true`/`false`/`null`.

## jq filtri {#filters}

`jq` JSON ni oʻqiydi, unga **filtr** qoʻllaydi va natijani chiqaradi. Misollar uchun xizmatlar roʻyxatini yarating. Maʼlumot ataylab «notekis»: bir joyda port matn boʻlib yozilgan, bir joyda `debug` matn, bir xizmatda `labels` umuman yoʻq — haqiqiy maʼlumotlarda ham shunday boʻladi.

```json title="xizmatlar.json"
[
  {"name": "web", "port": 443, "debug": false, "labels": ["public", "frontend"]},
  {"name": "api", "port": 8080, "debug": "false", "labels": ["internal"]},
  {"name": "ssh-gw", "port": 22, "debug": false},
  {"name": "metrics", "port": "80", "debug": true, "labels": ["internal-only"]},
  {"name": "dns", "port": 53, "debug": false, "labels": ["internal", "core"]}
]
```

Eng kerakli filtrlar:

| Filtr | Maʼnosi |
|---|---|
| `.` | kirishning oʻzi |
| `.[]` | massivning har bir elementi alohida natija sifatida |
| `.name` | obyektning `name` maydoni; maydon boʻlmasa `null` |
| `select(shart)` | shart rost boʻlsa elementni oʻtkazadi, aks holda hech narsa chiqarmaydi |

Filtrlar `|` belgisi bilan ulanadi: chapdagi filtrning har bir natijasi oʻngdagisiga kirish boʻladi.

```terminal
$ jq 'length' xizmatlar.json
5
$ jq '.[] | .name' xizmatlar.json
"web"
"api"
"ssh-gw"
"metrics"
"dns"
$ jq -r '.[] | select(.port == 22) | .name' xizmatlar.json
ssh-gw
```

Filtr bittalik tirnoq ichida yoziladi (ichidagi `"…"` va `$` ga Bash tegmasligi uchun). `-r` satrni JSON qoʻshtirnogʻisiz, oddiy matn sifatida chiqaradi — skript natijasi uchun deyarli har doim shu kerak.

## Rost qiymat va aynan true {#truthiness}

jq da faqat `false` va `null` «yolgʻon» hisoblanadi, qolgan hamma narsa — rost, jumladan `"false"` matni ham. Shuning uchun `select(.debug)` va `select(.debug == true)` har xil natija beradi:

```terminal
$ jq -r '.[] | select(.debug) | .name' xizmatlar.json
api
metrics
$ jq -r '.[] | select(.debug == true) | .name' xizmatlar.json
metrics
$ jq -r '.[] | "\(.name): \(.debug | type)"' xizmatlar.json
web: boolean
api: string
ssh-gw: boolean
metrics: boolean
dns: boolean
```

`api` da `debug` — matn (`string`), mantiqiy qiymat emas. `==` turni ham solishtiradi: satr hech qachon songa yoki mantiqiy qiymatga teng boʻlmaydi. `"\(…)"` — satr ichiga ifoda natijasini qoʻyish; `type` qiymat turini aytadi.

Sonlarda ham shu tuzoq bor. jq har xil turlarni ham tartiblay oladi, va bu tartibda har qanday satr har qanday sondan «katta»:

```terminal
$ jq -r '.[] | select(.port < 1024) | .name' xizmatlar.json
web
ssh-gw
dns
$ jq -r '.[] | select(.port > 1024) | .name' xizmatlar.json
api
metrics
```

`metrics` ning porti `"80"` — matn, shuning uchun u «1024 dan katta» boʻlib chiqdi. Turni aniq talab qilish mumkin: `(.port | type) == "number" and .port < 1024`. Shartlar `and`, `or`, `not` bilan birlashtiriladi.

## Yoʻq maydon {#missing-fields}

`ssh-gw` da `labels` yoʻq, demak `.labels` — `null`. `null` ni massiv kabi aylanib boʻlmaydi:

```terminal
$ jq -r '.[] | select(.labels[] == "internal") | .name' xizmatlar.json
api
jq: error (at xizmatlar.json:7): Cannot iterate over null (null)
$ echo $?
5
```

Ikki yechim bor. `a // b` — «`a`, lekin u `null` yoki `false` boʻlsa `b`»: `(.labels // [])` yoʻq roʻyxatni boʻsh roʻyxatga aylantiradi. `.labels[]?` esa aylanib boʻlmaydigan qiymatda xato bermay, shunchaki hech narsa chiqarmaydi:

```terminal
$ jq -c '.[] | (.labels // [])' xizmatlar.json
["public","frontend"]
["internal"]
[]
["internal-only"]
["internal","core"]
```

(`-c` har bir natijani bir qatorda chiqaradi.)

## Massiv ichidan qidirish {#searching-arrays}

Massivda aynan shu qiymat bor-yoʻqligini ikki usulda tekshirish mumkin: `index("x")` massivda elementning oʻrnini beradi (topilmasa `null`), `any(generator; shart)` esa natijalardan birortasi shartga mos kelsa `true` qaytaradi.

```terminal
$ jq -r '.[] | select((.labels // []) | index("internal") != null) | .name' xizmatlar.json
api
dns
$ jq -r '.[] | select(any(.labels[]?; . == "internal")) | .name' xizmatlar.json
api
dns
$ jq -r '.[] | select((.labels // []) | contains(["internal"])) | .name' xizmatlar.json
api
metrics
dns
```

> [!WARNING] contains aynan solishtirmaydi
> Qoʻllanmaga koʻra `contains` satrlar uchun «ichida bor» (qism satr) maʼnosida ishlaydi, shuning uchun `"internal-only"` ham mos keldi. Aynan tenglik uchun `index(…) != null` yoki `any(…; . == …)` dan foydalaning. `index` ni ham faqat **massivga** qoʻllang: satrga qoʻllansa, u ham qism satrni qidiradi.

## Xatolar va chiqish kodi {#errors}

Kirish buzilgan boʻlsa, jq xabarni stderr ga yozadi va noldan farqli kod bilan tugaydi. Boʻsh massiv esa xato emas:

```terminal
$ echo '[{"name": "web"' | jq -r '.[].name'; echo "kod: $?"
jq: parse error: Unfinished JSON term at EOF at line 2, column 0
kod: 5
$ echo '[]' | jq -r '.[].name'; echo "kod: $?"
kod: 0
```

Bu yerdagi 5 — shu versiyada (jq 1.8.2) kuzatilgan qiymat; qoʻllanmaning chiqish kodlari boʻlimida faqat 0, 2 va 3 kodlari hamda `-e` parametri tasvirlangan. Shuning uchun skriptda aniq songa emas, «0 yoki 0 emas» ga tayaning va chaqiruvchiga oʻzingiz belgilagan kodni qaytaring.

## Amaliy misol: imtiyozli portlar {#worked-example}

Vazifa: porti **son** boʻlib, 1024 dan kichik va `internal` yorligʻi **yoʻq** xizmatlarni `NOM PORT` koʻrinishida chiqarish. JSON oʻqilmasa: stdout boʻsh, xabar stderr ga, kod 3.

```bash title="imtiyozli.sh"
#!/bin/bash
filtr='.[]
  | select((.port | type) == "number" and .port < 1024)
  | select((.labels // []) | index("internal") == null)
  | "\(.name) \(.port)"'

if ! natija=$(jq -r "$filtr" 2>/dev/null); then
  echo "xato: kirishni JSON sifatida oqib bolmadi" >&2
  exit 3
fi
if [[ -n $natija ]]; then
  printf '%s\n' "$natija"
fi
```

`natija=$(…)` jq ning chiqishini oʻzgaruvchiga yigʻadi; oʻzlashtirishning chiqish kodi — ichidagi buyruqning kodi, shuning uchun uni `if !` bilan tekshirish mumkin. Natija avval toʻliq yigʻilib, keyin chiqarilgani sababli jq yarim yoʻlda xatoga uchrasa ham stdout ga hech narsa tushmaydi.

```terminal
$ chmod +x imtiyozli.sh
$ ./imtiyozli.sh < xizmatlar.json
web 443
ssh-gw 22
$ echo '[]' | ./imtiyozli.sh; echo "kod: $?"
kod: 0
$ echo '[{"name": "web", "port": 443' | ./imtiyozli.sh; echo "kod: $?"
xato: kirishni JSON sifatida oqib bolmadi
kod: 3
```

`dns` (port 53) `internal` boʻlgani uchun, `metrics` esa porti matn boʻlgani uchun chiqmadi.

## Koʻp uchraydigan xatolar {#common-mistakes}

- **`select(.maydon)`** — `"false"`, `"true"`, `0` va boʻsh satr ham rost. Mantiqiy qiymat kerak boʻlsa `== true` yozing.
- **Yoʻq maydon unutiladi.** `.labels[]` `null` da xato beradi va jq toʻxtaydi: `// []` yoki `[]?`.
- **Oʻxshash nom.** `contains`, `test` va satrdagi `index` qism satrni topadi: `internal-only` `internal` emas.
- **`-r` unutiladi** — natija qoʻshtirnoq ichida chiqadi.
- **jq ning kodi oʻzgarishsiz qaytariladi.** Vazifada aniq kod soʻralgan boʻlsa, uni oʻzingiz `exit` bilan bering.
- **Qisman natija.** jq xatoga uchraguncha topganlarini chiqarib ulguradi (yuqoridagi `api` kabi): avval oʻzgaruvchiga yigʻing.

## Xulosa {#recap}

- `jq -r '.[] | select(shart) | .maydon'` — asosiy qolip.
- `== true` aynan mantiqiy qiymatni tekshiradi; satr songa ham, `true` ga ham teng emas.
- `// []` va `[]?` yoʻq maydondan himoya qiladi; massivda aynan qidirish — `index(…) != null` yoki `any(…)`.
- jq ning kodini tekshiring va skriptni oʻz kodingiz bilan tugating.

## Lab {#labs}

Lab da JSON roʻyxatidan bir nechta shartga mos elementlarni ajratadigan va buzilgan kirishni toʻgʻri rad etadigan skript yozasiz.

::lab{id=bash-jq-admins}
