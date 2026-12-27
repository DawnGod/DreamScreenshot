//! Heuristics that keep likely secrets out of the history. They reduce risk but
//! cannot catch everything; pausing monitoring is the reliable option.

use std::sync::LazyLock;

use regex::{Regex, RegexBuilder};

static SECRETS: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    [
        ("private key", r"-----BEGIN [A-Z ]*PRIVATE KEY"),
        ("AWS access key", r"\bAKIA[0-9A-Z]{16}\b"),
        ("GitHub token", r"\b(gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{40,})"),
        ("API key", r"\bsk-[A-Za-z0-9_-]{20,}"),
        ("Slack token", r"\bxox[baprs]-[A-Za-z0-9-]{10,}"),
        ("JWT", r"\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}"),
        (
            "credential assignment",
            r"(?i)(password|passwd|pwd|secret|api[_-]?key|token|密码|パスワード)\s*[:=：]\s*\S+",
        ),
    ]
    .into_iter()
    .map(|(name, pattern)| (name, Regex::new(pattern).unwrap()))
    .collect()
});

fn luhn(digits: &[u32]) -> bool {
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &d)| if i % 2 == 1 { (d * 2) / 10 + (d * 2) % 10 } else { d })
        .sum();
    sum % 10 == 0
}

fn has_card_number(text: &str) -> bool {
    static CARD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:\d[ -]?){13,19}\b").unwrap());
    CARD.find_iter(text).any(|m| {
        let digits: Vec<u32> = m.as_str().chars().filter_map(|c| c.to_digit(10)).collect();
        (13..=19).contains(&digits.len()) && luhn(&digits)
    })
}

fn looks_like_password(text: &str) -> bool {
    let t = text.trim();
    (8..=64).contains(&t.len())
        && t.is_ascii()
        && !t.contains(char::is_whitespace)
        && !t.contains("://")
        && t.chars().any(|c| c.is_ascii_uppercase())
        && t.chars().any(|c| c.is_ascii_lowercase())
        && t.chars().any(|c| c.is_ascii_digit())
        && t.chars().any(|c| "!@#$%^&*+=?".contains(c))
}

/// Why `text` must not be stored, if it must not. User patterns are
/// case-insensitive regexes, falling back to plain substrings if invalid.
pub fn sensitive_reason(text: &str, user_patterns: &[String]) -> Option<&'static str> {
    let lower = text.to_lowercase();
    for pattern in user_patterns.iter().filter(|p| !p.is_empty()) {
        let hit = match RegexBuilder::new(pattern).case_insensitive(true).build() {
            Ok(re) => re.is_match(text),
            Err(_) => lower.contains(&pattern.to_lowercase()),
        };
        if hit {
            return Some("exclusion rule");
        }
    }
    if let Some((name, _)) = SECRETS.iter().find(|(_, re)| re.is_match(text)) {
        return Some(name);
    }
    if has_card_number(text) {
        return Some("card number");
    }
    looks_like_password(text).then_some("possible password")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_secrets() {
        // Built at runtime so secret scanners do not flag the source.
        let samples = [
            format!("ghp_{}", "a".repeat(36)),
            format!("AKIA{}", "B".repeat(16)),
            format!("-----BEGIN {} KEY-----", "PRIVATE"),
            format!("password = {}", "hunter2"),
            "4111 1111 1111 1111".to_string(),
            "Tr0ub4dor&3x".to_string(),
        ];
        for sample in samples {
            assert!(sensitive_reason(&sample, &[]).is_some(), "{sample}");
        }
    }

    #[test]
    fn keeps_normal_text_and_applies_user_rules() {
        for ok in ["hello world", "https://example.com/A1?b=2", "order 1234 5678 9012 3456", "截图工具"] {
            assert_eq!(sensitive_reason(ok, &[]), None, "{ok}");
        }
        assert!(sensitive_reason("Project Nimbus", &["nimbus".into()]).is_some());
        assert!(sensitive_reason("a (b", &["(b".into()]).is_some());
    }
}
