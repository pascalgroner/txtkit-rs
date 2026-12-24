//! Highlighting for log files: line based and stateless (no syntect), so it also works on
//! multi-hundred-megabyte logs. Recognises levels, timestamps, thread/logger brackets, key=value,
//! IPs, GUIDs, URLs, e-mail addresses, quoted strings, HTTP methods and 4xx/5xx status codes
//! (IIS/W3C, Apache), SMTP commands and reply codes, stack-trace lines and `#` directive lines.

use std::sync::OnceLock;

use regex::Regex;

use super::highlight::{Cat, Span};

/// Longest line scanned; the rest of a longer line stays plain.
const MAX_LINE: usize = 4000;

const ERR: &str = "ERROR|Error|FATAL|Fatal|CRITICAL|Critical|CRIT|SEVERE|Severe|EMERG|EMERGENCY|ALERT|PANIC|Exception|EXCEPTION|FAILED|Failed|FAILURE|Failure|ERR";
const WARN: &str = "WARN|WARNING|Warn|Warning";
const INFO: &str = "INFO|Info|INFORMATION|Information|NOTICE|Notice";
const DEBUG: &str = "DEBUG|Debug|TRACE|Trace|VERBOSE|Verbose|FINE|FINER|FINEST";

fn regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let months = "Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec";
        // Group order = priority at the same start; the group number picks the category.
        let alts = [
            format!(r"(?P<err>\[(?:{ERR})\]|\b(?:{ERR})\b)"),                                   // 1
            format!(r"(?P<warn>\[(?:{WARN})\]|\b(?:{WARN})\b)"),                                // 2
            format!(r"(?P<info>\[(?:{INFO})\]|\b(?:{INFO})\b)"),                                // 3
            format!(r"(?P<debug>\[(?:{DEBUG})\]|\b(?:{DEBUG})\b)"),                             // 4
            r"(?P<time>\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(?:[.,]\d+)?(?:Z|[+-]\d{2}:?\d{2})?|\d{2}/[A-Z][a-z]{2}/\d{4}:\d{2}:\d{2}:\d{2}(?: [+-]\d{4})?|\d{1,2}/\d{1,2}/\d{4}[ ,]+\d{1,2}:\d{2}:\d{2}(?:[.,]\d+)?(?: ?[AP]M)?|\d{4}-\d{2}-\d{2}|\d{2}:\d{2}:\d{2}(?:[.,]\d+)?)".to_string(), // 5
            format!(r"(?P<syslog>\b(?:{months})\s+\d{{1,2}}\s+\d{{2}}:\d{{2}}:\d{{2}})"),         // 6
            r"(?P<url>[a-z][a-z0-9+.-]*://[^\s<>']+)".to_string(),                               // 7
            r"(?P<mail>[\w.+-]+@[\w-]+(?:\.[\w-]+)+)".to_string(),                               // 8
            r"(?P<guid>\b[0-9a-fA-F]{8}-(?:[0-9a-fA-F]{4}-){3}[0-9a-fA-F]{12}\b)".to_string(),   // 9
            r"(?P<ip>\b\d{1,3}(?:\.\d{1,3}){3}(?::\d+)?\b)".to_string(),                         // 10
            r#"(?P<str>"[^"\r\n]*"?)"#.to_string(),                                               // 11
            r"(?P<method>\b(?:GET|POST|PUT|DELETE|HEAD|OPTIONS|PATCH|CONNECT)\b|\b(?:HELO|EHLO|MAIL FROM|RCPT TO|DATA|QUIT|RSET|STARTTLS|AUTH|VRFY)\b)".to_string(), // 12
            r"(?:^|\s)(?P<bad>[45]\d{2})(?:\s|$)".to_string(),                                    // 13
            r"(?P<bracket>\[[^\]\r\n]{1,80}\])".to_string(),                                      // 14
            r"(?P<key>\b[A-Za-z_][\w.\-]*)=".to_string(),                                         // 15
            r"(?P<hex>\b0x[0-9a-fA-F]+\b)".to_string(),                                           // 16
        ];
        Regex::new(&alts.join("|")).expect("log pattern")
    })
}

fn line_regexes() -> &'static (Regex, Regex, Regex) {
    static RE: OnceLock<(Regex, Regex, Regex)> = OnceLock::new();
    RE.get_or_init(|| {
        (
            Regex::new(r"^\s*(?:at\s+\S|\.\.\. \d+ (?:more|common)|---\s*End of)").expect("stack"),
            Regex::new(r"^(?P<code>[1-5]\d{2})(?:[ -]|$)").expect("smtp"),
            Regex::new(r"^\s*(?:Caused by|Inner ?Exception|Traceback)").expect("caused"),
        )
    })
}

/// Spans of one log line, in char columns.
pub fn spans(line: &str) -> Vec<Span> {
    let line = line.trim_end_matches(['\n', '\r']);
    let mut out = Vec::new();
    let cut = line.char_indices().nth(MAX_LINE).map_or(line.len(), |(i, _)| i);
    let line = &line[..cut];
    let n_chars = line.chars().count();
    if line.starts_with('#') {
        // IIS / W3C directives: #Software, #Version, #Date, #Fields.
        out.push(Span { start: 0, end: n_chars, cat: Cat::Comment });
        return out;
    }
    let (stack, smtp, caused) = line_regexes();
    if stack.is_match(line) {
        out.push(Span { start: 0, end: n_chars, cat: Cat::Comment });
        return out;
    }
    let mut start_at = 0usize;
    if let Some(c) = smtp.captures(line).and_then(|c| c.name("code")) {
        let cat = if line.starts_with(['4', '5']) { Cat::Error } else { Cat::Constant };
        out.push(Span { start: 0, end: 3, cat });
        start_at = c.end();
    }
    if let Some(m) = caused.find(line) {
        out.push(Span { start: 0, end: line[..m.end()].chars().count(), cat: Cat::Error });
        start_at = start_at.max(m.end());
    }
    // Byte offset -> char column, advancing monotonically.
    let (mut b, mut col) = (0usize, 0usize);
    let mut to_col = |at: usize| {
        col += line[b..at].chars().count();
        b = at;
        col
    };
    let mut prev_end = start_at;
    for c in regex().captures_iter(&line[start_at..]) {
        let hit = [
            ("err", Cat::Error),
            ("warn", Cat::Warn),
            ("info", Cat::Type),
            ("debug", Cat::Comment),
            ("time", Cat::Number),
            ("syslog", Cat::Number),
            ("url", Cat::Link),
            ("mail", Cat::Link),
            ("guid", Cat::Constant),
            ("ip", Cat::Constant),
            ("str", Cat::String),
            ("method", Cat::Keyword),
            ("bad", Cat::Warn),
            ("bracket", Cat::Function),
            ("key", Cat::Type),
            ("hex", Cat::Number),
        ]
        .into_iter()
        .find_map(|(name, cat)| c.name(name).map(|m| (m, cat)));
        let Some((m, mut cat)) = hit else { continue };
        let (s, mut e) = (m.start() + start_at, m.end() + start_at);
        if cat == Cat::Warn && c.name("bad").is_some() && line[s..e].starts_with('5') {
            cat = Cat::Error;
        }
        if c.name("key").is_some() {
            e = s + m.as_str().len(); // the name only, not the '='
        }
        if s < prev_end {
            continue;
        }
        prev_end = e;
        let (cs, ce) = (to_col(s), to_col(e));
        out.push(Span { start: cs, end: ce, cat });
    }
    out.sort_by_key(|s| s.start);
    out
}

/// Does the first line look like a log header (IIS/W3C, `#Fields`)?
pub fn looks_like_log(first_line: &str) -> bool {
    let f = first_line.trim_start();
    f.starts_with("#Software:") || f.starts_with("#Fields:") || f.starts_with("#Version:") && f.contains("1.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cats(line: &str) -> Vec<(String, Cat)> {
        let chars: Vec<char> = line.chars().collect();
        spans(line).iter().map(|s| (chars[s.start..s.end].iter().collect(), s.cat)).collect()
    }

    #[test]
    fn log4j_style_line() {
        let c = cats("2024-03-05 14:22:31,123 [main] ERROR com.acme.Foo - failed id=42 from 10.0.0.7:8080");
        assert!(c.contains(&("2024-03-05 14:22:31,123".into(), Cat::Number)), "{c:?}");
        assert!(c.contains(&("[main]".into(), Cat::Function)));
        assert!(c.contains(&("ERROR".into(), Cat::Error)));
        assert!(c.contains(&("id".into(), Cat::Type)));
        assert!(c.contains(&("10.0.0.7:8080".into(), Cat::Constant)));
    }

    #[test]
    fn bracketed_levels_and_levels_in_other_styles() {
        assert_eq!(cats("[ERROR] x")[0], ("[ERROR]".into(), Cat::Error));
        assert_eq!(cats("[Warning] x")[0], ("[Warning]".into(), Cat::Warn));
        assert!(cats("INFO started").contains(&("INFO".into(), Cat::Type)));
        assert!(cats("12:00:01 DEBUG x").contains(&("DEBUG".into(), Cat::Comment)));
        assert!(cats("an information leak").is_empty(), "lower case words are plain");
    }

    #[test]
    fn iis_w3c_and_apache() {
        assert_eq!(cats("#Fields: date time cs-method")[0].1, Cat::Comment);
        let c = cats("2024-01-01 12:00:00 10.1.1.1 GET /index.aspx - 80 - 203.0.113.9 Mozilla/5.0 - 404 0 0 15");
        assert!(c.contains(&("GET".into(), Cat::Keyword)), "{c:?}");
        assert!(c.contains(&("404".into(), Cat::Warn)));
        assert!(cats("x - - [10/Oct/2023:13:55:36 +0000] \"GET /a HTTP/1.1\" 500 2326").contains(&("500".into(), Cat::Error)));
    }

    #[test]
    fn smtp_lines_and_stack_traces() {
        let c = cats("250 2.1.0 Sender OK");
        assert_eq!(c[0], ("250".into(), Cat::Constant));
        assert_eq!(cats("550 5.7.1 rejected")[0].1, Cat::Error);
        let c = cats("RCPT TO:<bob@example.com>");
        assert!(c.contains(&("RCPT TO".into(), Cat::Keyword)) && c.contains(&("bob@example.com".into(), Cat::Link)), "{c:?}");
        assert_eq!(cats("    at com.acme.Foo.bar(Foo.java:12)")[0].1, Cat::Comment);
        assert_eq!(cats("Caused by: java.io.IOException")[0].1, Cat::Error);
    }

    #[test]
    fn unicode_columns_and_long_lines_do_not_panic() {
        let c = cats("é 2024-03-05 ERROR ü");
        assert!(c.contains(&("ERROR".into(), Cat::Error)));
        let long = format!("{} ERROR", "ä".repeat(10_000));
        let _ = spans(&long);
        assert!(spans("").is_empty());
    }

    #[test]
    fn header_detection() {
        assert!(looks_like_log("#Software: Microsoft Internet Information Services 10.0"));
        assert!(!looks_like_log("# Title"));
    }
}
