//! Markdown lint rules MD001-MD008. The rules run on the
//! lines of the document with small hand-written scanners, so no Markdown parser is linked in.
//!
//! | id | level | rule |
//! | --- | --- | --- |
//! | MD001 | warning | heading level skips a level |
//! | MD002 | error | fenced code block never closed |
//! | MD003 | error | reference link without definition |
//! | MD004 | info | reference definition never used |
//! | MD005 | error | table rows with a different number of cells |
//! | MD006 | warning | unclosed code span, bold or strikethrough |
//! | MD007 | warning | relative link or image whose file does not exist |
//! | MD008 | info | duplicate footnote definition |

use std::collections::HashSet;
use std::path::Path;

use super::mdtext;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// One text replacement: from (`line`, `c0`) to (`end_line`, `c1`) (char columns) with `text`;
/// `\n` in `text` stands for the document's line break.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    pub label: String,
    pub line: usize,
    pub c0: usize,
    pub end_line: usize,
    pub c1: usize,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub severity: Severity,
    pub line: usize,
    pub c0: usize,
    pub c1: usize,
    pub message: String,
    pub fix: Option<Fix>,
}

/// Opening fence of a fenced code block: (marker char, run length, offset of the run).
fn fence_open(line: &str) -> Option<(char, usize, usize)> {
    let indent = line.chars().take_while(|&c| c == ' ').count();
    if indent > 3 {
        return None;
    }
    let rest: Vec<char> = line.chars().skip(indent).collect();
    let ch = *rest.first()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let n = rest.iter().take_while(|&&c| c == ch).count();
    if n < 3 || (ch == '`' && rest[n..].contains(&'`')) {
        return None;
    }
    Some((ch, n, indent))
}

fn fence_closes(line: &str, ch: char, len: usize) -> bool {
    let t = line.trim();
    t.chars().count() >= len && t.chars().all(|c| c == ch)
}

/// Replace inline code spans (on one line) by spaces so links inside them are not seen.
fn mask_code(line: &str) -> Vec<char> {
    let mut v: Vec<char> = line.chars().collect();
    let n = v.len();
    let mut i = 0;
    while i < n {
        if v[i] == '`' {
            let run = v[i..].iter().take_while(|&&c| c == '`').count();
            // find a closing run of the same length
            let mut j = i + run;
            let mut close = None;
            while j < n {
                if v[j] == '`' {
                    let r = v[j..].iter().take_while(|&&c| c == '`').count();
                    if r == run {
                        close = Some(j + r);
                        break;
                    }
                    j += r;
                } else {
                    j += 1;
                }
            }
            if let Some(end) = close {
                for c in &mut v[i..end] {
                    *c = ' ';
                }
                i = end;
                continue;
            }
            i += run;
        } else {
            i += 1;
        }
    }
    v
}

struct Def {
    id: String,
    line: usize,
}

struct RefUse {
    id: String,
    line: usize,
    c0: usize,
    c1: usize,
}

struct LinkTarget {
    line: usize,
    c0: usize,
    c1: usize,
    target: String,
}

/// `[id]: url` at the start of a line (not a footnote): the id and its char span.
fn definition(line: &str) -> Option<(String, usize, usize)> {
    let indent = line.chars().take_while(|&c| c == ' ').count();
    if indent > 3 {
        return None;
    }
    let chars: Vec<char> = line.chars().collect();
    if chars.get(indent) != Some(&'[') || chars.get(indent + 1) == Some(&'^') {
        return None;
    }
    let close = (indent + 1..chars.len()).find(|&i| chars[i] == ']')?;
    if chars.get(close + 1) != Some(&':') || close == indent + 1 {
        return None;
    }
    Some((chars[indent + 1..close].iter().collect::<String>().to_lowercase(), indent + 1, close))
}

/// `[^id]:` at the start of a line: the id and its char span.
fn footnote_def(line: &str) -> Option<(String, usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    if !(chars.starts_with(&['[', '^'])) {
        return None;
    }
    let close = (2..chars.len()).find(|&i| chars[i] == ']')?;
    if chars.get(close + 1) != Some(&':') || close == 2 {
        return None;
    }
    Some((chars[2..close].iter().collect(), 2, close))
}

pub fn lint(lines: &[String], base: Option<&Path>) -> Vec<Diagnostic> {
    let n = lines.len();
    let mut out: Vec<Diagnostic> = Vec::new();
    let last_len = lines.last().map_or(0, |l| l.chars().count());
    let eof_fix = |label: String, text: String| -> Fix {
        let (line, c0) = (n.saturating_sub(1), last_len);
        // A last line that is empty takes the text without a leading line break.
        let text = if last_len == 0 { text.trim_start_matches('\n').to_owned() } else { text };
        Fix { label, line, c0, end_line: line, c1: c0, text }
    };

    // ---- pass 1: structure ----
    let mut in_code = vec![false; n];
    let mut fence: Option<(char, usize, usize)> = None; // (char, len, opening line)
    let mut headings: Vec<(usize, usize, usize)> = Vec::new(); // (line, level, hash count)
    let mut defs: Vec<Def> = Vec::new();
    let mut fn_defs: Vec<(String, usize, usize, usize)> = Vec::new(); // id, line, c0, c1
    let mut fn_refs: Vec<String> = Vec::new();
    let mut used: HashSet<String> = HashSet::new();
    let mut refs: Vec<RefUse> = Vec::new();
    let mut targets: Vec<LinkTarget> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if let Some((ch, len, _)) = fence {
            in_code[i] = true;
            if fence_closes(line, ch, len) {
                fence = None;
            }
            continue;
        }
        if let Some(f) = fence_open(line) {
            in_code[i] = true;
            fence = Some((f.0, f.1, i));
            continue;
        }
        if line.starts_with("    ") && !line.trim().is_empty() && i > 0 && (lines[i - 1].trim().is_empty() || in_code[i - 1]) {
            in_code[i] = true; // indented code block
            continue;
        }
        if let Some((level, _)) = mdtext::heading(line) {
            headings.push((i, level, level));
        }
        if let Some((id, c0, c1)) = footnote_def(line) {
            fn_defs.push((id, i, c0, c1));
        }
        if let Some((id, _, _)) = definition(line) {
            defs.push(Def { id, line: i });
            // targets in the definition (images/links) are not scanned; the definition is not a use
            continue;
        }
        let v = mask_code(line);
        let n_chars = v.len();
        let mut k = 0;
        while k < n_chars {
            if v[k] == '\\' {
                k += 2;
                continue;
            }
            if v[k] != '[' {
                k += 1;
                continue;
            }
            let Some(close) = (k + 1..n_chars).find(|&j| v[j] == ']' && v[j - 1] != '\\') else { break };
            let text: String = v[k + 1..close].iter().collect();
            if let Some(id) = text.strip_prefix('^') {
                fn_refs.push(id.to_owned());
                k = close + 1;
                continue;
            }
            match v.get(close + 1) {
                Some('(') => {
                    // inline link or image: balanced parentheses
                    let mut depth = 0;
                    let mut end = None;
                    for (j, &c) in v.iter().enumerate().skip(close + 1) {
                        if c == '(' {
                            depth += 1;
                        } else if c == ')' {
                            depth -= 1;
                            if depth == 0 {
                                end = Some(j);
                                break;
                            }
                        }
                    }
                    if let Some(e) = end {
                        let inner: String = v[close + 2..e].iter().collect();
                        let lead = inner.chars().take_while(|c| c.is_whitespace()).count();
                        let body = inner.trim();
                        let target = body.split_whitespace().next().unwrap_or("").trim_matches(['<', '>']).to_owned();
                        if !target.is_empty() {
                            let c0 = close + 2 + lead + usize::from(body.starts_with('<'));
                            targets.push(LinkTarget { line: i, c0, c1: c0 + target.chars().count(), target });
                        }
                        k = e + 1;
                        continue;
                    }
                    k = close + 1;
                }
                Some('[') => {
                    if let Some(c2) = (close + 2..n_chars).find(|&j| v[j] == ']') {
                        let id: String = v[close + 2..c2].iter().collect();
                        let id = if id.is_empty() { text.clone() } else { id };
                        let id = id.to_lowercase();
                        used.insert(id.clone());
                        refs.push(RefUse { id, line: i, c0: close + 1, c1: c2 + 1 });
                        k = c2 + 1;
                        continue;
                    }
                    k = close + 1;
                }
                _ => {
                    // shortcut reference `[id]` (not a task box)
                    let t = text.trim();
                    if !t.is_empty() && t != "x" && t != "X" {
                        used.insert(t.to_lowercase());
                    }
                    k = close + 1;
                }
            }
        }
    }

    // MD002: fence still open at the end.
    if let Some((ch, len, at)) = fence {
        let mark: String = std::iter::repeat_n(ch, len).collect();
        let c0 = lines[at].chars().take_while(|&c| c == ' ').count();
        out.push(Diagnostic {
            code: "MD002",
            severity: Severity::Error,
            line: at,
            c0,
            c1: c0 + len,
            message: "The fenced code block is never closed".into(),
            fix: Some(eof_fix("Add the closing fence at the end".into(), format!("\n{mark}"))),
        });
    }

    // MD001: heading levels.
    let mut prev = 0usize;
    for &(line, level, hashes) in &headings {
        if prev > 0 && level > prev + 1 {
            out.push(Diagnostic {
                code: "MD001",
                severity: Severity::Warning,
                line,
                c0: 0,
                c1: hashes,
                message: format!("Heading level jumps from {prev} to {level}"),
                fix: Some(Fix { label: format!("Make it a level {} heading", prev + 1), line, c0: 0, end_line: line, c1: hashes, text: "#".repeat(prev + 1) }),
            });
        }
        prev = level;
    }

    // MD003: reference without definition. MD004: definition never used.
    let defined: HashSet<&str> = defs.iter().map(|d| d.id.as_str()).collect();
    // A definition added behind a fence that is never closed would be code, not a definition: close it first.
    let close_first = fence.map_or(String::new(), |(ch, len, _)| format!("\n{}", std::iter::repeat_n(ch, len).collect::<String>()));
    for r in &refs {
        if !defined.contains(r.id.as_str()) {
            out.push(Diagnostic {
                code: "MD003",
                severity: Severity::Error,
                line: r.line,
                c0: r.c0,
                c1: r.c1,
                message: format!("No definition for the reference [{}]", r.id),
                fix: Some(eof_fix(format!("Add a stub definition [{}]: at the end", r.id), format!("{close_first}\n[{}]: ", r.id))),
            });
        }
    }
    for d in &defs {
        if !used.contains(&d.id) {
            let len = lines[d.line].chars().count();
            let fix = if d.line + 1 < n {
                Fix { label: "Remove the definition".into(), line: d.line, c0: 0, end_line: d.line + 1, c1: 0, text: String::new() }
            } else if d.line > 0 {
                Fix { label: "Remove the definition".into(), line: d.line - 1, c0: lines[d.line - 1].chars().count(), end_line: d.line, c1: len, text: String::new() }
            } else {
                Fix { label: "Remove the definition".into(), line: 0, c0: 0, end_line: 0, c1: len, text: String::new() }
            };
            out.push(Diagnostic { code: "MD004", severity: Severity::Info, line: d.line, c0: 0, c1: len.max(1), message: format!("The reference [{}] is never used", d.id), fix: Some(fix) });
        }
    }

    // MD008: duplicate footnote definitions.
    let mut seen: HashSet<&str> = HashSet::new();
    let mut next_free = fn_defs.iter().map(|d| d.0.as_str()).chain(fn_refs.iter().map(String::as_str)).filter_map(|s| s.parse::<u64>().ok()).max().unwrap_or(0) + 1;
    for (id, line, c0, c1) in &fn_defs {
        if !seen.insert(id.as_str()) {
            out.push(Diagnostic {
                code: "MD008",
                severity: Severity::Info,
                line: *line,
                c0: *c0,
                c1: *c1,
                message: format!("Footnote [^{id}] is defined more than once"),
                fix: Some(Fix { label: format!("Renumber this footnote to [^{next_free}]"), line: *line, c0: *c0, end_line: *line, c1: *c1, text: next_free.to_string() }),
            });
            next_free += 1;
        }
    }

    // MD005: tables.
    let has_pipe = |i: usize| !in_code[i] && !lines[i].trim().is_empty() && lines[i].contains('|');
    let mut i = 0;
    while i < n {
        if !has_pipe(i) {
            i += 1;
            continue;
        }
        let a = i;
        while i + 1 < n && has_pipe(i + 1) {
            i += 1;
        }
        let b = i;
        i += 1;
        let Some(d) = (a + 1..=b).find(|&l| mdtext::is_delimiter_row(&lines[l])) else { continue };
        let first = d - 1;
        let want = mdtext::split_cells(&lines[first]).len();
        let mut bad: Vec<usize> = Vec::new();
        for (l, row) in lines.iter().enumerate().take(b + 1).skip(first + 1) {
            if mdtext::split_cells(row).len() != want {
                bad.push(l);
            }
        }
        if let Some(&l0) = bad.first() {
            let tbl: Vec<String> = lines[first..=b].to_vec();
            let fix = mdtext::parse_table(&tbl).map(|t| Fix {
                label: "Format and repair the table".into(),
                line: first,
                c0: 0,
                end_line: b,
                c1: lines[b].chars().count(),
                text: mdtext::format_table(&t).join("\n"),
            });
            let got = mdtext::split_cells(&lines[l0]).len();
            out.push(Diagnostic {
                code: "MD005",
                severity: Severity::Error,
                line: l0,
                c0: 0,
                c1: lines[l0].chars().count().max(1),
                message: format!("Table row has {got} cells but the header has {want}{}", if bad.len() > 1 { format!(" ({} rows differ)", bad.len()) } else { String::new() }),
                fix,
            });
        }
    }

    // MD006: unclosed inline markers, per paragraph.
    let mut p = 0;
    while p < n {
        let blank = |i: usize| lines[i].trim().is_empty() || in_code[i] || mdtext::heading(&lines[i]).is_some();
        if blank(p) {
            p += 1;
            continue;
        }
        let start = p;
        while p < n && !blank(p) {
            p += 1;
        }
        paragraph_markers(lines, start, p, &mut out);
    }

    // MD007: relative links to missing files.
    if let Some(base) = base {
        let mut budget = 300;
        for t in &targets {
            if budget == 0 {
                break;
            }
            let tg = t.target.as_str();
            let lower = tg.to_ascii_lowercase();
            if tg.is_empty() || tg.starts_with('#') || lower.contains("://") || ["mailto:", "tel:", "data:", "javascript:"].iter().any(|p| lower.starts_with(p)) {
                continue;
            }
            let path_part = tg.split(['#', '?']).next().unwrap_or("");
            if path_part.is_empty() {
                continue;
            }
            let decoded = percent_decode(path_part);
            let p = Path::new(&decoded);
            let full = if p.is_absolute() { p.to_path_buf() } else { base.join(p) };
            budget -= 1;
            if !full.exists() {
                out.push(Diagnostic { code: "MD007", severity: Severity::Warning, line: t.line, c0: t.c0, c1: t.c1, message: format!("File not found: {decoded}"), fix: None });
            }
        }
    }

    out.sort_by_key(|d| (d.line, d.c0));
    out
}

pub(crate) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Code spans, `**` and `~~` that are opened but not closed inside one paragraph (lines `a..b`).
fn paragraph_markers(lines: &[String], a: usize, b: usize, out: &mut Vec<Diagnostic>) {
    // Flatten to (line, col, char) so spans may cross line breaks.
    let mut cs: Vec<(usize, usize, char)> = Vec::new();
    for (off, l) in lines[a..b].iter().enumerate() {
        for (c, ch) in l.chars().enumerate() {
            cs.push((a + off, c, ch));
        }
        cs.push((a + off, l.chars().count(), '\n'));
    }
    let n = cs.len();
    let mut in_text = vec![true; n];
    // Code spans (CommonMark: a closing run of the same length).
    let mut i = 0;
    while i < n {
        if cs[i].2 == '`' && (i == 0 || cs[i - 1].2 != '\\') {
            let run = cs[i..].iter().take_while(|c| c.2 == '`').count();
            let mut j = i + run;
            let mut close = None;
            while j < n {
                if cs[j].2 == '`' {
                    let r = cs[j..].iter().take_while(|c| c.2 == '`').count();
                    if r == run {
                        close = Some(j + r);
                        break;
                    }
                    j += r;
                } else {
                    j += 1;
                }
            }
            match close {
                Some(end) => {
                    for t in &mut in_text[i..end] {
                        *t = false;
                    }
                    i = end;
                }
                None => {
                    let (line, c0, _) = cs[i];
                    out.push(Diagnostic { code: "MD006", severity: Severity::Warning, line, c0, c1: c0 + run, message: "Unclosed code span (missing closing backticks)".into(), fix: None });
                    i += run;
                }
            }
        } else {
            i += 1;
        }
    }
    // Bold and strikethrough: an odd number of markers (`***` is one bold marker plus an italic star).
    for (pat, name) in [('*', "bold (**)"), ('~', "strikethrough (~~)")] {
        let mut marks: Vec<usize> = Vec::new();
        let mut i = 0;
        while i < n {
            if cs[i].2 == '\\' {
                i += 2;
                continue;
            }
            if in_text[i] && cs[i].2 == pat {
                let run = cs[i..].iter().take_while(|c| c.2 == pat).count();
                marks.extend(std::iter::repeat_n(i, run / 2));
                i += run;
                continue;
            }
            i += 1;
        }
        if marks.len() % 2 == 1 {
            let (line, c0, _) = cs[*marks.last().unwrap()];
            out.push(Diagnostic { code: "MD006", severity: Severity::Warning, line, c0, c1: c0 + 2, message: format!("Unclosed {name}"), fix: None });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Vec<Diagnostic> {
        let lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
        lint(&lines, None)
    }

    fn codes(text: &str) -> Vec<&'static str> {
        run(text).iter().map(|d| d.code).collect()
    }

    /// Apply a fix the way the editor does, for checking the result.
    fn apply(text: &str, f: &Fix) -> String {
        let lines: Vec<&str> = text.split('\n').collect();
        let pos = |l: usize, c: usize| -> usize { lines[..l].iter().map(|s| s.len() + 1).sum::<usize>() + lines[l].char_indices().nth(c).map_or(lines[l].len(), |(b, _)| b) };
        let (a, b) = (pos(f.line, f.c0), pos(f.end_line, f.c1));
        format!("{}{}{}", &text[..a], f.text, &text[b..])
    }

    #[test]
    fn a_clean_document_has_no_findings() {
        let doc = "# Title\n\nSome **bold** and `code` text with a [link](#top) and [ref][r1].\n\n## Part\n\n- [ ] task\n- item\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n```rust\nlet a = [1][0]; // **not markdown\n```\n\n[r1]: https://example.com\n";
        assert_eq!(codes(doc), Vec::<&str>::new());
    }

    #[test]
    fn md001_heading_skips() {
        let doc = "# A\n\n### C\n\n#### D";
        let d = run(doc);
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!((d[0].code, d[0].line), ("MD001", 2));
        assert_eq!(apply(doc, d[0].fix.as_ref().unwrap()), "# A\n\n## C\n\n#### D");
        assert!(codes("## first\n\n### ok").is_empty(), "the first heading may be any level");
    }

    #[test]
    fn md002_unclosed_fence_is_closed_at_the_end() {
        let doc = "text\n\n```rust\nfn x() {}";
        let d = run(doc);
        assert_eq!((d[0].code, d[0].line, d[0].severity), ("MD002", 2, Severity::Error));
        assert_eq!(apply(doc, d[0].fix.as_ref().unwrap()), "text\n\n```rust\nfn x() {}\n```");
        assert!(codes("~~~\nx\n~~~\n").is_empty());
        assert_eq!(codes("````\n```\nstill code\n````"), Vec::<&str>::new(), "a longer fence closes only with a long fence");
    }

    #[test]
    fn md003_and_md004_reference_links() {
        let doc = "See [the docs][docs] and [other][].\n\n[docs]: https://a.b\n[unused]: https://c.d\n";
        let d = run(doc);
        let got: Vec<(&str, usize)> = d.iter().map(|d| (d.code, d.line)).collect();
        assert_eq!(got, [("MD003", 0), ("MD004", 3)], "{d:?}");
        // MD003: stub definition at the end (the last line is empty, so no extra line break).
        assert_eq!(apply(doc, d[0].fix.as_ref().unwrap()), "See [the docs][docs] and [other][].\n\n[docs]: https://a.b\n[unused]: https://c.d\n[other]: ");
        // MD004: the definition line is removed.
        assert_eq!(apply(doc, d[1].fix.as_ref().unwrap()), "See [the docs][docs] and [other][].\n\n[docs]: https://a.b\n");
        // Shortcut references count as use; ids are case-insensitive.
        assert!(codes("A [Docs] link.\n\n[docs]: https://a.b").is_empty());
    }

    #[test]
    fn md003_stub_after_an_unclosed_fence_closes_the_fence_first() {
        let doc = "See [x][undefined].\n\n```\ncode";
        let d = run(doc);
        let stub = d.iter().find(|d| d.code == "MD003").and_then(|d| d.fix.as_ref()).unwrap();
        let fixed = apply(doc, stub);
        assert_eq!(fixed, "See [x][undefined].\n\n```\ncode\n```\n[undefined]: ");
        assert!(!run(&fixed).iter().any(|d| d.code == "MD003"), "the definition now counts");
    }

    #[test]
    fn md005_table_columns() {
        let doc = "| a | b |\n| - | - |\n| 1 | 2 | 3 |\n| 4 |";
        let d = run(doc);
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!((d[0].code, d[0].line), ("MD005", 2));
        assert!(d[0].message.contains("2 rows differ"), "{}", d[0].message);
        let fixed = apply(doc, d[0].fix.as_ref().unwrap());
        assert!(run(&fixed).is_empty(), "{fixed}");
        assert!(codes("a | b\nnot a table").is_empty());
    }

    #[test]
    fn md006_unclosed_markers() {
        assert_eq!(codes("A `code span\nthat never ends."), ["MD006"]);
        assert_eq!(codes("This is **bold but not closed."), ["MD006"]);
        assert_eq!(codes("Some ~~struck text."), ["MD006"]);
        assert!(codes("A `code **inside** span` and **bold**.").is_empty());
        assert!(codes("A ``double ` backtick`` span.").is_empty());
        assert!(codes("Line one `spans\nlines` fine.").is_empty());
        assert!(codes("Escaped \\*\\*stars.").is_empty());
        assert!(codes("Plain *italic* and ***both***.").is_empty());
        let d = run("ok\n\nx **y");
        assert_eq!((d[0].line, d[0].c0), (2, 2));
    }

    #[test]
    fn md007_missing_relative_files() {
        let dir = std::env::temp_dir().join(format!("tklint{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("here.png"), b"x").unwrap();
        let lines: Vec<String> = "![ok](here.png) ![bad](./gone.png) [web](https://x.y/z.png) [a](#top) [m](mailto:a@b.c) [q](here.png?v=1#f) [sp](my%20file.md) `[c](none.md)`".split('\n').map(str::to_owned).collect();
        let d = lint(&lines, Some(&dir));
        let msgs: Vec<&str> = d.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(msgs, ["File not found: ./gone.png", "File not found: my file.md"], "{msgs:?}");
        assert_eq!(d[0].code, "MD007");
        assert!(d[0].fix.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn md008_duplicate_footnotes() {
        let doc = "a[^1] b[^2]\n\n[^1]: one\n[^2]: two\n[^1]: again";
        let d = run(doc);
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!((d[0].code, d[0].line), ("MD008", 4));
        assert_eq!(apply(doc, d[0].fix.as_ref().unwrap()), "a[^1] b[^2]\n\n[^1]: one\n[^2]: two\n[^3]: again");
    }

    #[test]
    fn code_blocks_and_columns_are_respected() {
        let d = run("```\n# no heading\n[x][nodef]\n```\n\n    [y][nodef]\n\n`[z][nodef]`");
        assert!(d.is_empty(), "{d:?}");
        let d = run("héllo [a][nö]");
        assert_eq!((d[0].c0, d[0].c1), (9, 13));
    }
}
