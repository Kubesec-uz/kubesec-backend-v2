//! Codes people read and type: invitations to an event, a team or the closed beta.

/// Without look-alikes: no 0, O, 1, I, L.
const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

/// A new code of `length` characters, each worth almost 5 bits.
pub fn random_code(length: usize) -> String {
    (0..length)
        .map(|_| char::from(ALPHABET[rand::random_range(0..ALPHABET.len())]))
        .collect()
}

/// A code as compared: without spaces and hyphens, upper case.
pub fn normalise_code(code: &str) -> String {
    code.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(char::to_uppercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_code_equals_the_made_one() {
        let code = random_code(16);
        assert_eq!(code.len(), 16);
        assert!(code.bytes().all(|b| ALPHABET.contains(&b)));
        let typed = format!(" {}-{} ", code[..8].to_lowercase(), &code[8..]);
        assert_eq!(normalise_code(&typed), code);
    }
}
