//! Keeps likely secrets out of clipboard history. This is a heuristic safety
//! net: it cannot recognise every secret, and it does not inspect images.

use regex::Regex;

pub struct Filter {
    patterns: Vec<Regex>,
}

impl Filter {
    pub fn new(custom: &[String]) -> Self {
        let builtin = [
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----",
            r"\b(ghp|gho|ghu|ghs|github_pat)_[A-Za-z0-9_]{20,}",
            r"\bsk-[A-Za-z0-9_-]{20,}",
            r"\bAKIA[0-9A-Z]{16}\b",
            r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
            r"\bAIza[0-9A-Za-z_-]{35}",
            r"\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]+",
            r"(?i)(password|passwd|pwd|secret|api[_-]?key|access[_-]?token)\s*[:=]\s*\S{4,}",
            r"(\u{5bc6}\u{7801}|\u{30d1}\u{30b9}\u{30ef}\u{30fc}\u{30c9})\s*[:=\u{ff1a}]\s*\S{4,}",
        ];
        let patterns = builtin
            .iter()
            .map(|p| p.to_string())
            .chain(custom.iter().cloned())
            .filter_map(|p| match Regex::new(&p) {
                Ok(re) => Some(re),
                Err(err) => {
                    eprintln!("ignoring invalid exclusion pattern {p:?}: {err}");
                    None
                }
            })
            .collect();
        Self { patterns }
    }

    pub fn is_sensitive(&self, text: &str) -> bool {
        self.patterns.iter().any(|re| re.is_match(text)) || has_card_number(text) || looks_like_password(text)
    }
}

fn luhn(digits: &[u32]) -> bool {
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &d)| match (i % 2, d * 2) {
            (0, _) => d,
            (_, x) if x > 9 => x - 9,
            (_, x) => x,
        })
        .sum();
    sum % 10 == 0
}

fn has_card_number(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_digit() || c == ' ' || c == '-'))
        .any(|run| {
            let d: Vec<u32> = run.chars().filter_map(|c| c.to_digit(10)).collect();
            (13..=19).contains(&d.len()) && d.iter().any(|&x| x != 0) && luhn(&d)
        })
}

/// A single mixed-class token, the usual shape of a generated password.
fn looks_like_password(text: &str) -> bool {
    let t = text.trim();
    (8..=64).contains(&t.len())
        && t.is_ascii()
        && !t.contains(char::is_whitespace)
        && !t.contains("://")
        && !t.starts_with('/')
        && !t.contains('\\')
        && t.chars().any(|c| c.is_ascii_uppercase())
        && t.chars().any(|c| c.is_ascii_lowercase())
        && t.chars().any(|c| c.is_ascii_digit())
        && t.chars().any(|c| "!@#$%^&*".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_secrets_and_spares_ordinary_text() {
        let f = Filter::new(&["internal-only".into()]);
        for secret in [
            "password: hunter2000",
            "4111 1111 1111 1111",
            "Tr0ub4dor&3xyz",
            "an internal-only memo",
            "-----BEGIN RSA PRIVATE KEY-----",
        ] {
            assert!(f.is_sensitive(secret), "{secret}");
        }
        for fine in ["hello world", "https://Example.com/a1#x", "order 1234567890"] {
            assert!(!f.is_sensitive(fine), "{fine}");
        }
    }
}
