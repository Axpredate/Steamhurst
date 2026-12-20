//! Small redaction helpers. They are used before text is written to logs or error output.

/// Masks `user:password@` in URLs. Text without URL credentials is returned unchanged.
pub fn redact_url_credentials(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(sep) = rest.find("://") {
        let split = sep + 3;
        out.push_str(&rest[..split]);
        let after = &rest[split..];
        let end = after
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']' | ',')
            })
            .unwrap_or(after.len());
        let authority = &after[..end];
        if let Some(at) = authority.rfind('@') {
            out.push_str("***@");
            out.push_str(&authority[at + 1..]);
        } else {
            out.push_str(authority);
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// Removes control characters except tab, CR and LF, then masks URL credentials.
pub fn redact(input: &str) -> String {
    let cleaned: String = input
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\t' | '\r' | '\n'))
        .collect();
    redact_url_credentials(&cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_url_credentials_only() {
        assert_eq!(
            redact_url_credentials("GET https://alice:secret@example.test/path?q=1 failed"),
            "GET https://***@example.test/path?q=1 failed"
        );
        assert_eq!(
            redact_url_credentials("https://example.test/path"),
            "https://example.test/path"
        );
    }

    #[test]
    fn masks_multiple_urls_in_one_line() {
        assert_eq!(
            redact_url_credentials("a https://u:p@one.test b http://x:y@two.test/z"),
            "a https://***@one.test b http://***@two.test/z"
        );
    }

    #[test]
    fn strips_control_characters_but_keeps_newlines() {
        assert_eq!(redact("line\u{0007}\nnext"), "line\nnext");
        assert_eq!(redact("x"), "x");
    }
}
