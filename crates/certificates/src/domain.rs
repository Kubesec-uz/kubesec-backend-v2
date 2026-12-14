//! Certificate codes, object keys and printed dates.

use time::{OffsetDateTime, UtcOffset};
use uuid::Uuid;

/// Crockford base32 alphabet (no `I`, `L`, `O`, `U`): easy to read aloud and to type.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Random bits in a code: 12 characters × 5 bits.
pub const CODE_BITS: u32 = 60;

/// Uzbekistan time (UTC+5, no daylight saving time): the date printed on a certificate.
pub const TASHKENT: UtcOffset = match UtcOffset::from_hms(5, 0, 0) {
    Ok(offset) => offset,
    Err(_) => UtcOffset::UTC,
};

/// A new certificate code `KS-XXXX-XXXX-XXXX` from the thread-local CSPRNG.
///
/// The code is the public verification key, so it must not be guessable: 60 random bits make
/// enumeration impractical. Signing codes with Vault Transit (spec §9) is a later step.
pub fn new_code() -> String {
    code_from_bits(rand::random::<u64>())
}

/// The code for the low [`CODE_BITS`] of `bits`.
pub fn code_from_bits(bits: u64) -> String {
    let mut out = String::with_capacity(17);
    out.push_str("KS");
    for i in 0..12 {
        if i % 4 == 0 {
            out.push('-');
        }
        let shift = CODE_BITS - 5 * (i + 1);
        let index = usize::try_from((bits >> shift) & 0x1f).unwrap_or(0);
        out.push(char::from(ALPHABET[index]));
    }
    out
}

/// A code as typed by a person: trimmed and upper-cased. `None` when it cannot be a code, so
/// lookups for malformed input never reach the database.
pub fn normalize_code(input: &str) -> Option<String> {
    let code = input.trim().to_ascii_uppercase();
    let bytes = code.as_bytes();
    let well_formed = bytes.len() == 17
        && code.starts_with("KS")
        && bytes.iter().enumerate().skip(2).all(|(i, b)| {
            if (i - 2) % 5 == 0 {
                *b == b'-'
            } else {
                ALPHABET.contains(b)
            }
        });
    well_formed.then_some(code)
}

/// Object key of a certificate's PDF.
pub fn pdf_key(id: Uuid) -> String {
    format!("certificates/{id}.pdf")
}

/// The issue date as printed: `DD.MM.YYYY` in Tashkent time.
pub fn printed_date(at: OffsetDateTime) -> String {
    let local = at.to_offset(TASHKENT);
    format!(
        "{:02}.{:02}.{}",
        local.day(),
        u8::from(local.month()),
        local.year()
    )
}

/// Public verification page of a code.
pub fn verify_url(public_web_url: &str, code: &str) -> String {
    format!("{}/verify/{code}", public_web_url.trim_end_matches('/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn codes_have_the_documented_shape() {
        assert_eq!(code_from_bits(0), "KS-0000-0000-0000");
        assert_eq!(code_from_bits(u64::MAX), "KS-ZZZZ-ZZZZ-ZZZZ");
        assert_eq!(code_from_bits(1), "KS-0000-0000-0001");
        for _ in 0..100 {
            let code = new_code();
            assert_eq!(normalize_code(&code).as_deref(), Some(code.as_str()));
        }
        assert_ne!(new_code(), new_code());
    }

    #[test]
    fn normalization_accepts_lower_case_and_rejects_noise() {
        assert_eq!(
            normalize_code(" ks-ab12-cd34-ef56 ").as_deref(),
            Some("KS-AB12-CD34-EF56")
        );
        for bad in [
            "",
            "KS-AB12-CD34-EF5",
            "KS-AB12-CD34-EF567",
            "KX-AB12-CD34-EF56",
            "KS-AB12-CD34-EFI6",
            "KS_AB12-CD34-EF56",
            "KS-AB12CD34-EF56-",
            "KS-ÄB12-CD34-EF56",
            "' OR 1=1 --       ",
        ] {
            assert_eq!(normalize_code(bad), None, "{bad}");
        }
    }

    #[test]
    fn dates_are_printed_in_tashkent_time() {
        assert_eq!(printed_date(datetime!(2026-12-31 19:30 UTC)), "01.01.2027");
        assert_eq!(printed_date(datetime!(2026-03-05 10:00 UTC)), "05.03.2026");
    }

    #[test]
    fn verify_url_joins_without_double_slashes() {
        assert_eq!(
            verify_url("https://kubesec.example/", "KS-0000-0000-0001"),
            "https://kubesec.example/verify/KS-0000-0000-0001"
        );
    }
}
