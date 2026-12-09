//! Party codes, ported from `codes/codes.go`: a 31-character unambiguous
//! alphabet (no 0/O, 1/I/L), cryptographically secure choice, and the
//! normalisation that forgives the characters people misread.

use rand::RngCore;

pub const ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTUVWXYZ";
pub const CODE_LENGTH: usize = 6;

/// Generates a 6-character party code using cryptographically secure random
/// choice.
pub fn new_code() -> String {
    let mut out = String::with_capacity(CODE_LENGTH);
    for _ in 0..CODE_LENGTH {
        // Rejection sampling keeps the choice uniform over the alphabet.
        loop {
            let byte = rand::rngs::OsRng.next_u32() as u8;
            if (byte as usize) < 256 / ALPHABET.len() * ALPHABET.len() {
                out.push(ALPHABET[(byte as usize) % ALPHABET.len()] as char);
                break;
            }
        }
    }
    out
}

/// Cleans a user-entered code: removes spaces, hyphens and other
/// non-alphanumerics, uppercases, and maps commonly confused characters
/// (`I`/`L` -> `1`, `O` -> `0`).
pub fn normalise(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    for r in code.trim().to_uppercase().chars() {
        if !r.is_alphanumeric() {
            continue;
        }
        match r {
            'I' | 'L' => out.push('1'),
            'O' => out.push('0'),
            _ => out.push(r),
        }
    }
    out
}

/// Whether the code is exactly 6 characters of the alphabet.
pub fn is_valid(code: &str) -> bool {
    code.len() == CODE_LENGTH
        && code
            .bytes()
            .all(|b| ALPHABET.contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_from_the_alphabet() {
        for _ in 0..200 {
            let code = new_code();
            assert_eq!(code.len(), 6);
            assert!(is_valid(&code));
        }
    }

    #[test]
    fn normalisation_forgives_misreadings() {
        assert_eq!(normalise(" o1iIl "), "01111");
        assert_eq!(normalise("ab-cd ef"), "ABCDEF");
        assert_eq!(normalise("oO0"), "000");
    }
}
