//! The texts of certificates (D-200, D-205): the PDF's wording, printed in the language the
//! learner had chosen when the certificate was issued, and the verification problem. The holder's
//! name and the course title are printed as issued.

platform::texts! {
    /// Problem detail: `GET /api/v1/certificates/verify/{code}` with a code that names no
    /// certificate.
    not_found() = "certificates.not-found" {
        uz: "Bunday raqamli sertifikat topilmadi.",
        ru: "Сертификат с таким номером не найден.",
        en: "No certificate has this number.",
    }
    /// Certificate PDF: the document title in the PDF's properties; `code` is the certificate
    /// number.
    pdf_document_title(code) = "certificates.pdf.document-title" {
        uz: "KubeSec.uz — Sertifikat {code}",
        ru: "KubeSec.uz — Сертификат {code}",
        en: "KubeSec.uz — Certificate {code}",
    }
    /// Certificate PDF: the heading.
    pdf_heading() = "certificates.pdf.heading" {
        uz: "Sertifikat",
        ru: "Сертификат",
        en: "Certificate",
    }
    /// Certificate PDF: the line above the holder's name, which is set apart in large type (the
    /// sentence goes on in `certificates.pdf.after-holder`).
    pdf_before_holder() = "certificates.pdf.before-holder" {
        uz: "Ushbu sertifikat",
        ru: "Настоящий сертификат подтверждает, что",
        en: "This certificate confirms that",
    }
    /// Certificate PDF: the line between the holder's name and the course title, both set apart
    /// in large type.
    pdf_after_holder() = "certificates.pdf.after-holder" {
        uz: "quyidagi kursni muvaffaqiyatli tamomlaganini tasdiqlaydi:",
        ru: "успешно завершил(а) курс",
        en: "has successfully completed the course",
    }
    /// Certificate PDF: the issue date, bottom left.
    pdf_issued(date) = "certificates.pdf.issued" {
        uz: "Berilgan sana: {date}",
        ru: "Дата выдачи: {date}",
        en: "Issued on: {date}",
    }
    /// Certificate PDF: the certificate number, bottom right.
    pdf_number(code) = "certificates.pdf.number" {
        uz: "Sertifikat raqami: {code}",
        ru: "Номер сертификата: {code}",
        en: "Certificate number: {code}",
    }
    /// Certificate PDF: the public verification link, at the bottom.
    pdf_verify(url) = "certificates.pdf.verify" {
        uz: "Tekshirish: {url}",
        ru: "Проверка: {url}",
        en: "Verify: {url}",
    }
}
