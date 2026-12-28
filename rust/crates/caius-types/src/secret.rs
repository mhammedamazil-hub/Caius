//! Secret detection and redaction, shared by logs, memory and tool output.
use regex::Regex;
use std::sync::LazyLock;

static PATTERNS: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    [
        ("private key", r"-----BEGIN [A-Z ]*PRIVATE KEY-----"),
        ("API key", r"\b(?:sk|pk|rk)-[A-Za-z0-9_\-]{16,}"),
        ("GitHub token", r"\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,})"),
        ("AWS access key", r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
        ("Slack token", r"\bxox[abprs]-[A-Za-z0-9\-]{10,}"),
        ("Google API key", r"\bAIza[0-9A-Za-z_\-]{30,}"),
        ("JWT", r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}"),
        ("authorization header", r"(?i)\b(?:bearer|basic)\s+[A-Za-z0-9._\-+/=]{12,}"),
        (
            "credential assignment",
            r#"(?i)\b[a-z0-9_\-]*(?:password|passwd|secret|api[_\-]?key|access[_\-]?token|auth[_\-]?token)[a-z0-9_\-]*["']?\s*(?:=|:|\bis\b)\s*["']?[^\s"',;]{6,}"#,
        ),
    ]
    .into_iter()
    .map(|(n, p)| (n, Regex::new(p).expect("static pattern")))
    .collect()
});

static CARD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:\d[ \-]?){12,18}\d\b").expect("static pattern"));
static ID_NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b\d{3}-\d{2}-\d{4}\b").expect("static pattern"));

fn luhn(digits: &[u32]) -> bool {
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, d)| {
            if i % 2 == 1 {
                let x = d * 2;
                if x > 9 { x - 9 } else { x }
            } else {
                *d
            }
        })
        .sum();
    (13..=19).contains(&digits.len()) && sum.is_multiple_of(10)
}

/// Kinds of secret found in `text`. Empty means none were recognised.
pub fn scan(text: &str) -> Vec<&'static str> {
    let mut found: Vec<&'static str> = PATTERNS.iter().filter(|(_, r)| r.is_match(text)).map(|(n, _)| *n).collect();
    if ID_NUM.is_match(text) {
        found.push("ID number");
    }
    if CARD.find_iter(text).any(|m| luhn(&m.as_str().chars().filter_map(|c| c.to_digit(10)).collect::<Vec<_>>())) {
        found.push("card number");
    }
    found
}

/// Replace recognised secrets with a marker.
pub fn redact(text: &str) -> String {
    PATTERNS.iter().fold(text.to_string(), |acc, (name, re)| {
        if re.is_match(&acc) { re.replace_all(&acc, format!("[redacted {name}]")).into_owned() } else { acc }
    })
}

/// Like `redact`, but leaves `password = ...` style lines alone: in source code those are
/// usually variable names, and hiding them would break edits. Returns what was hidden.
pub fn redact_tokens(text: &str) -> (String, Vec<&'static str>) {
    let mut hit = vec![];
    let out =
        PATTERNS.iter().filter(|(n, _)| *n != "credential assignment").fold(text.to_string(), |acc, (name, re)| {
            if re.is_match(&acc) {
                hit.push(*name);
                re.replace_all(&acc, format!("[redacted {name}]")).into_owned()
            } else {
                acc
            }
        });
    (out, hit)
}

/// Paths whose contents are credentials.
pub fn is_secret_path(path: &str) -> bool {
    let p = path.replace('\\', "/").to_lowercase();
    let name = p.rsplit('/').next().unwrap_or("");
    let example = name.ends_with(".example") || name.ends_with(".sample") || name.ends_with(".template");
    (name.starts_with(".env") && !example)
        || matches!(
            name,
            ".netrc"
                | "_netrc"
                | ".npmrc"
                | ".pypirc"
                | ".git-credentials"
                | "credentials"
                | "credentials.json"
                | "credentials.toml"
                | ".htpasswd"
                | "shadow"
                | "id_rsa"
                | "id_ed25519"
                | "id_ecdsa"
                | "id_dsa"
        )
        || [".pem", ".key", ".p12", ".pfx", ".keystore", ".jks", ".kdbx"].iter().any(|e| name.ends_with(e))
        || p.split('/').any(|part| matches!(part, ".ssh" | ".gnupg" | ".aws" | ".kube"))
        || p.contains("/proc/") && name == "environ"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_and_redacts() {
        let t = "key sk-abcdefghijklmnopqrstuv and Authorization: Bearer abcdefghijklmnop";
        assert!(scan(t).contains(&"API key"));
        let r = redact(t);
        assert!(!r.contains("abcdefghijklmnop"), "{r}");
        assert!(!scan("my password is hunter2hunter").is_empty());
        assert!(scan("card 4111 1111 1111 1111").contains(&"card number"));
        assert!(scan("prefers short answers; uses SQLite").is_empty());
    }

    #[test]
    fn secret_paths() {
        for p in [".env", "a/.env.local", "/home/u/.ssh/config", "certs/x.pem", "C:\\u\\.aws\\credentials"] {
            assert!(is_secret_path(p), "{p}");
        }
        for p in [".env.example", "src/environment.rs", "keyboard.rs"] {
            assert!(!is_secret_path(p), "{p}");
        }
    }
}
