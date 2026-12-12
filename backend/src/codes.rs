//! Port of backend/codes/codes.go (+ codes_test.go).

pub const ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTUVWXYZ";
pub const CODE_LENGTH: usize = 6;

/// Generates a 6-character party code using cryptographically secure random
/// choice. rand::rngs::OsRng is the OS CSPRNG, the same source Go's crypto/rand
/// reads.
pub fn new_code() -> String {
    let mut out = String::with_capacity(CODE_LENGTH);
    let alphabet = ALPHABET.as_bytes();
    let mut buf = [0u8; CODE_LENGTH];
    getrandom::fill(&mut buf).expect("OS CSPRNG unavailable");
    for b in buf {
        out.push(alphabet[(b as usize) % alphabet.len()] as char);
    }
    out
}

/// Cleans a user-entered code: strips non-alphanumerics, uppercases, and maps
/// commonly confused characters I/L -> 1 and O -> 0.
pub fn normalise(code: &str) -> String {
    let mut out = String::new();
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

/// Checks the code is exactly 6 characters of the alphabet.
pub fn is_valid(code: &str) -> bool {
    if code.len() != CODE_LENGTH {
        return false;
    }
    code.bytes().all(|b| ALPHABET.as_bytes().contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalise() {
        let cases = [
            ("abc123", "ABC123"),
            ("abc-def", "ABCDEF"),
            (" 123 456 ", "123456"),
            ("o 1 l i", "0111"),
            ("OIL", "011"),
            ("a/b.c", "ABC"),
            ("", ""),
        ];
        for (input, want) in cases {
            assert_eq!(normalise(input), want, "normalise({input:?})");
        }
    }

    #[test]
    fn test_is_valid() {
        assert!(is_valid("ABCDEF"));
        for bad in ["", "ABCDE", "ABCDEFG", "ABCDEI", "ABCDEL", "ABCDEO", "abcDEF", "ABC EF"] {
            assert!(!is_valid(bad), "is_valid({bad:?}) = true, want false");
        }
    }

    #[test]
    fn test_new_code() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..100 {
            let code = new_code();
            assert!(is_valid(&code), "new_code() = {code:?}, which is_valid rejects");
            seen.insert(code);
        }
        assert!(seen.len() >= 90, "only {} unique codes in 100 tries", seen.len());
        for r in "ILOilo ".chars() {
            assert!(!ALPHABET.contains(r), "alphabet contains {r:?}, which normalise maps away");
        }
    }
}
