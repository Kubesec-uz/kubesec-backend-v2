// KubeSec.uz course certificate (A4 landscape).
//
// Every value comes from `sys.inputs`, never from string interpolation into this file: holder
// names are user input and must not be read as Typst markup. Layout and copy are a placeholder
// until the design has a certificate page (docs/decisions.md).
#let data = sys.inputs

#set document(title: "KubeSec.uz — Sertifikat " + data.code)
#set page(paper: "a4", flipped: true, margin: 2cm)
#set text(font: "Libertinus Serif", size: 14pt)
#set align(center)

#rect(width: 100%, height: 100%, stroke: 1.5pt + rgb("#1f3a8a"), inset: 1.2cm)[
  #v(1fr)
  #text(size: 11pt, tracking: 0.25em)[KUBESEC.UZ]
  #v(0.5cm)
  #text(size: 34pt, weight: "bold")[Sertifikat]
  #v(0.9cm)
  Ushbu sertifikat
  #v(0.2cm)
  #text(size: 26pt, weight: "bold", data.holder)
  #v(0.2cm)
  quyidagi kursni muvaffaqiyatli tamomlaganini tasdiqlaydi:
  #v(0.3cm)
  #text(size: 20pt, data.course)
  #v(1fr)
  #grid(
    columns: (1fr, 1fr),
    align: (left, right),
    [Berilgan sana: #data.issued],
    [Sertifikat raqami: #data.code],
  )
  #v(0.2cm)
  #align(left, text(size: 10pt)[Tekshirish: #data.verify])
]
