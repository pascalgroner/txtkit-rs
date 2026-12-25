//! Pure text transformations behind the block, convert and encode commands.
//! They work on plain strings so they are easy to test; `Editor` applies them to the
//! selection (or the whole document for line commands) as one undo step.

use std::cmp::Ordering;

/// Commands that rewrite a block of lines (given without line breaks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineOp {
    CompressWhitespace,
    RemoveBlankLines,
    MergeBlankLines,
    StripFirstChar,
    StripLastChar,
    PadWithSpaces,
    Tabify,
    Untabify,
    RemoveDuplicates,
    /// Keep only the lines that appear exactly once.
    SingleOccurrence,
    SortNatural,
    SortNaturalDesc,
}

/// Commands that rewrite the selected text itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextOp {
    InvertCase,
    TitleCase,
    SentenceCase,
    UrlEncode,
    UrlDecode,
    EscapeC,
    UnescapeC,
    CharToHex,
    HexToChar,
    IncreaseNumber,
    DecreaseNumber,
}

pub const TAB_WIDTH: usize = 4;

pub fn apply_lines(op: LineOp, lines: Vec<String>) -> Vec<String> {
    match op {
        LineOp::CompressWhitespace => lines.iter().map(|l| compress_ws(l)).collect(),
        LineOp::RemoveBlankLines => lines.into_iter().filter(|l| !l.trim().is_empty()).collect(),
        LineOp::MergeBlankLines => {
            let mut out: Vec<String> = Vec::new();
            for l in lines {
                if l.trim().is_empty() && out.last().is_some_and(|p| p.trim().is_empty()) {
                    continue;
                }
                out.push(l);
            }
            out
        }
        LineOp::StripFirstChar => lines.into_iter().map(|l| l.chars().skip(1).collect()).collect(),
        LineOp::StripLastChar => lines
            .into_iter()
            .map(|l| {
                let n = l.chars().count();
                l.chars().take(n.saturating_sub(1)).collect()
            })
            .collect(),
        LineOp::PadWithSpaces => {
            let w = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
            lines.into_iter().map(|l| format!("{l}{}", " ".repeat(w - l.chars().count()))).collect()
        }
        LineOp::Tabify => lines.iter().map(|l| tabify(l)).collect(),
        LineOp::Untabify => lines.iter().map(|l| untabify(l)).collect(),
        LineOp::RemoveDuplicates => {
            let mut seen = std::collections::HashSet::new();
            lines.into_iter().filter(|l| seen.insert(l.clone())).collect()
        }
        LineOp::SingleOccurrence => {
            let mut count = std::collections::HashMap::new();
            for l in &lines {
                *count.entry(l.clone()).or_insert(0_usize) += 1;
            }
            lines.into_iter().filter(|l| count[l] == 1).collect()
        }
        LineOp::SortNatural | LineOp::SortNaturalDesc => {
            let mut l = lines;
            l.sort_by(|a, b| natural_cmp(a, b));
            if op == LineOp::SortNaturalDesc {
                l.reverse();
            }
            l
        }
    }
}

/// Runs of blanks inside a line become one space; leading indent is kept.
fn compress_ws(line: &str) -> String {
    let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let rest = &line[indent.len()..];
    let mut out = indent;
    let mut prev_blank = false;
    for c in rest.chars() {
        let blank = c == ' ' || c == '\t';
        if blank && prev_blank {
            continue;
        }
        out.push(if blank { ' ' } else { c });
        prev_blank = blank;
    }
    out
}

/// Leading groups of `TAB_WIDTH` spaces become tabs.
fn tabify(line: &str) -> String {
    let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let width = indent.chars().fold(0, |w, c| if c == '\t' { w + TAB_WIDTH - w % TAB_WIDTH } else { w + 1 });
    format!("{}{}{}", "\t".repeat(width / TAB_WIDTH), " ".repeat(width % TAB_WIDTH), &line[indent.len()..])
}

/// Every tab becomes spaces up to the next tab stop.
fn untabify(line: &str) -> String {
    let mut out = String::new();
    let mut col = 0;
    for c in line.chars() {
        if c == '\t' {
            let n = TAB_WIDTH - col % TAB_WIDTH;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            out.push(c);
            col += 1;
        }
    }
    out
}

/// Compare with digit runs as numbers: "a2" < "a10". Case-insensitive, ties broken by raw text.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut ia, mut ib) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ia.peek().copied(), ib.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ia.peek().copied().filter(char::is_ascii_digit) {
                    na.push(c);
                    ia.next();
                }
                let mut nb = String::new();
                while let Some(c) = ib.peek().copied().filter(char::is_ascii_digit) {
                    nb.push(c);
                    ib.next();
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let o = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                let o = x.to_lowercase().cmp(y.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                ia.next();
                ib.next();
            }
        }
    }
}

pub fn apply_text(op: TextOp, s: &str) -> String {
    match op {
        TextOp::InvertCase => s
            .chars()
            .map(|c| if c.is_uppercase() { c.to_lowercase().collect::<String>() } else { c.to_uppercase().collect() })
            .collect(),
        TextOp::TitleCase => {
            let mut out = String::new();
            let mut start = true;
            for c in s.chars() {
                if c.is_alphanumeric() || c == '\'' {
                    if start {
                        out.extend(c.to_uppercase());
                    } else {
                        out.extend(c.to_lowercase());
                    }
                    start = false;
                } else {
                    out.push(c);
                    start = true;
                }
            }
            out
        }
        TextOp::SentenceCase => {
            let mut out = String::new();
            let mut start = true;
            for c in s.chars() {
                if c.is_alphabetic() {
                    if start {
                        out.extend(c.to_uppercase());
                    } else {
                        out.extend(c.to_lowercase());
                    }
                    start = false;
                } else {
                    out.push(c);
                    if matches!(c, '.' | '!' | '?' | '\n') {
                        start = true;
                    }
                }
            }
            out
        }
        TextOp::UrlEncode => url_encode(s),
        TextOp::UrlDecode => url_decode(s),
        TextOp::EscapeC => escape_c(s),
        TextOp::UnescapeC => unescape_c(s),
        TextOp::CharToHex => s.chars().map(|c| format!("{:02X}", c as u32)).collect::<Vec<_>>().join(" "),
        TextOp::HexToChar => hex_to_char(s),
        TextOp::IncreaseNumber => bump_number(s, 1),
        TextOp::DecreaseNumber => bump_number(s, -1),
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn url_decode(s: &str) -> String {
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
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn escape_c(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\'' => out.push_str("\\'"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn unescape_c(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('0') => out.push('\0'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some('\'') => out.push('\''),
            Some('x') => {
                let h: String = std::iter::from_fn(|| it.next_if(char::is_ascii_hexdigit)).take(2).collect();
                match u32::from_str_radix(&h, 16).ok().and_then(char::from_u32) {
                    Some(ch) => out.push(ch),
                    None => out.push_str("\\x"),
                }
            }
            Some(o) => {
                out.push('\\');
                out.push(o);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn hex_to_char(s: &str) -> String {
    let digits: String = s.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()).map(|t| t.trim_start_matches("0x")).collect::<Vec<_>>().join(" ");
    digits.split(' ').filter(|t| !t.is_empty()).filter_map(|t| u32::from_str_radix(t, 16).ok().and_then(char::from_u32)).collect()
}

/// Add `delta` to every integer in the text (digits keep their zero padding).
fn bump_number(s: &str, delta: i64) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let digits: String = chars[start..i].iter().collect();
            let neg = start > 0 && chars[start - 1] == '-' && (start == 1 || !chars[start - 2].is_alphanumeric());
            let v: i64 = digits.parse().unwrap_or(0) * if neg { -1 } else { 1 };
            let n = v.saturating_add(delta);
            if neg {
                out.pop(); // the '-' is part of the number
            }
            let width = if digits.starts_with('0') && digits.len() > 1 { digits.len() } else { 0 };
            if n < 0 {
                out.push('-');
            }
            out.push_str(&format!("{:0width$}", n.unsigned_abs(), width = width));
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Enclose text: `before` + text + `after`.
pub fn enclose(text: &str, before: &str, after: &str) -> String {
    format!("{before}{text}{after}")
}

/// Expand `$(I)`, `$(0I)`, `$(N)`, `$(0N)`, `$(L)`, `$(0L)` once (the first placeholder only).
/// `index` counts from 0 within the block, `line` is the real 1-based line number, `width` is the
/// digit count of the last value for the zero-padded variants.
fn expand_placeholder(tpl: &str, index: usize, line: usize, width_i: usize, width_n: usize, width_l: usize) -> String {
    for (tok, value, width) in [
        ("$(0I)", index, width_i),
        ("$(I)", index, 0),
        ("$(0N)", index + 1, width_n),
        ("$(N)", index + 1, 0),
        ("$(0L)", line, width_l),
        ("$(L)", line, 0),
    ] {
        if let Some(pos) = tpl.find(tok) {
            return format!("{}{:0w$}{}", &tpl[..pos], value, &tpl[pos + tok.len()..], w = width);
        }
    }
    tpl.to_owned()
}

/// Insert `prefix` at the start and `append` at the end of every line, expanding numbering placeholders.
/// `first_line` is the 1-based number of the first line.
pub fn modify_lines(lines: &[String], first_line: usize, prefix: &str, append: &str) -> Vec<String> {
    let n = lines.len();
    let digits = |v: usize| v.to_string().len();
    let (wi, wn, wl) = (digits(n.saturating_sub(1)), digits(n), digits(first_line + n.saturating_sub(1)));
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| format!("{}{l}{}", expand_placeholder(prefix, i, first_line + i, wi, wn, wl), expand_placeholder(append, i, first_line + i, wi, wn, wl)))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignMode {
    Left,
    Right,
    Center,
    Justify,
    JustifyParagraph,
}

fn display_width(s: &str) -> usize {
    s.chars().fold(0, |w, c| if c == '\t' { w + TAB_WIDTH - w % TAB_WIDTH } else { w + 1 })
}

/// Re-flow every line independently inside the block width (widest line minus the smallest indent).
pub fn align_lines(lines: &[String], mode: AlignMode) -> Vec<String> {
    let blank = |l: &String| l.trim().is_empty();
    let indent = |l: &String| display_width(&l[..l.len() - l.trim_start_matches([' ', '\t']).len()]);
    let min_indent = lines.iter().filter(|l| !blank(l)).map(indent).min().unwrap_or(0);
    let max_end = lines.iter().filter(|l| !blank(l)).map(|l| display_width(l.trim_end())).max().unwrap_or(0);
    let width = max_end.saturating_sub(min_indent);
    let single = lines.len() == 1;
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            if blank(l) {
                return String::new();
            }
            let words: Vec<&str> = l.split([' ', '\t']).filter(|w| !w.is_empty()).collect();
            let joined = words.join(" ");
            let len = joined.chars().count();
            let slack = width.saturating_sub(len);
            let lead = |n: usize| " ".repeat(min_indent + n);
            match mode {
                AlignMode::Left => format!("{}{joined}", lead(0)),
                AlignMode::Right => format!("{}{joined}", lead(slack)),
                AlignMode::Center => format!("{}{joined}", lead(slack / 2)),
                AlignMode::Justify | AlignMode::JustifyParagraph => {
                    let last_of_paragraph = i + 1 == lines.len() || blank(&lines[i + 1]);
                    let keep_short = mode == AlignMode::JustifyParagraph && !single && last_of_paragraph && len * 4 <= width * 3;
                    if words.len() < 2 || len < 2 || keep_short {
                        return format!("{}{joined}", lead(0));
                    }
                    let gaps = words.len() - 1;
                    let letters: usize = words.iter().map(|w| w.chars().count()).sum();
                    let spaces = width.saturating_sub(letters).max(gaps);
                    let (base, extra) = (spaces / gaps, spaces % gaps);
                    let mut out = lead(0);
                    for (g, w) in words.iter().enumerate() {
                        out.push_str(w);
                        if g < gaps {
                            // The extra spaces go to the last gaps.
                            let more = usize::from(g >= gaps - extra);
                            out.push_str(&" ".repeat(base + more));
                        }
                    }
                    out
                }
            }
        })
        .collect()
}

/// Hard-wrap text so no line is longer than `n` characters. Existing line breaks stay, runs of
/// blanks between words collapse to one space, words are never broken, indentation is kept on
/// the original line only.
pub fn wrap_to_column(text: &str, n: usize, eol: &str) -> String {
    let n = n.max(1);
    let mut out: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let mut cur = indent.clone();
        let mut fresh = true;
        let mut any = false;
        for w in line.split([' ', '\t']).filter(|w| !w.is_empty()) {
            any = true;
            let wl = w.chars().count();
            if fresh {
                cur.push_str(w);
                fresh = false;
            } else if cur.chars().count() + 1 + wl > n {
                out.push(std::mem::take(&mut cur));
                cur.push_str(w);
            } else {
                cur.push(' ');
                cur.push_str(w);
            }
        }
        out.push(if any { cur } else { String::new() });
    }
    out.join(eol)
}

/// Words (letters, digits, `_`) of `text` that start with `prefix` (case-insensitive), unique,
/// sorted, never the prefix itself. At most `limit` entries.
pub fn word_candidates(text: &str, prefix: &str, limit: usize) -> Vec<String> {
    let p = prefix.to_lowercase();
    let mut seen = std::collections::BTreeSet::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, seen: &mut std::collections::BTreeSet<String>| {
        if cur.chars().count() > prefix.chars().count() && cur.to_lowercase().starts_with(&p) {
            seen.insert(cur.clone());
        }
        cur.clear();
    };
    for c in text.chars() {
        if c.is_alphanumeric() || c == '_' {
            cur.push(c);
        } else {
            flush(&mut cur, &mut seen);
        }
    }
    flush(&mut cur, &mut seen);
    seen.into_iter().take(limit).collect()
}

/// "div class=x" gives ("<div class=x>", "</div>"); a trailing "/" or an empty input gives no closing tag.
pub fn tag_pair(input: &str) -> Option<(String, String)> {
    let t = input.trim().trim_start_matches('<').trim_end_matches('>').trim();
    if t.is_empty() {
        return None;
    }
    let name = t.split_whitespace().next()?;
    if t.ends_with('/') {
        return Some((format!("<{t}>"), String::new()));
    }
    Some((format!("<{t}>"), format!("</{name}>")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn block_cleanup_commands() {
        assert_eq!(apply_lines(LineOp::CompressWhitespace, v(&["  a   b\t\tc"])), v(&["  a b c"]));
        assert_eq!(apply_lines(LineOp::RemoveBlankLines, v(&["a", "", "  ", "b"])), v(&["a", "b"]));
        assert_eq!(apply_lines(LineOp::MergeBlankLines, v(&["a", "", "", " ", "b", ""])), v(&["a", "", "b", ""]));
        assert_eq!(apply_lines(LineOp::StripFirstChar, v(&["abc", ""])), v(&["bc", ""]));
        assert_eq!(apply_lines(LineOp::StripLastChar, v(&["abc", ""])), v(&["ab", ""]));
        assert_eq!(apply_lines(LineOp::PadWithSpaces, v(&["a", "abc"])), v(&["a  ", "abc"]));
        assert_eq!(apply_lines(LineOp::RemoveDuplicates, v(&["a", "b", "a", "c", "b"])), v(&["a", "b", "c"]));
        assert_eq!(apply_lines(LineOp::SingleOccurrence, v(&["1", "2", "2", "3", "3", "4", "5"])), v(&["1", "4", "5"]));
    }

    #[test]
    fn tabify_and_untabify() {
        assert_eq!(apply_lines(LineOp::Tabify, v(&["        x", "      y", "  z"])), v(&["\t\tx", "\t  y", "  z"]));
        assert_eq!(apply_lines(LineOp::Untabify, v(&["\tx", "a\tb"])), v(&["    x", "a   b"]));
    }

    #[test]
    fn natural_sort_orders_numbers_by_value() {
        let sorted = apply_lines(LineOp::SortNatural, v(&["a10", "a2", "A1", "a02b", "b"]));
        assert_eq!(sorted, v(&["A1", "a2", "a02b", "a10", "b"]));
        assert_eq!(natural_cmp("a2", "a10"), Ordering::Less);
        assert_eq!(natural_cmp("x", "x"), Ordering::Equal);
    }

    #[test]
    fn case_conversions() {
        assert_eq!(apply_text(TextOp::InvertCase, "aBc É"), "AbC é");
        assert_eq!(apply_text(TextOp::TitleCase, "hello wORLD it's"), "Hello World It's");
        assert_eq!(apply_text(TextOp::SentenceCase, "hELLO. wORLD! ok"), "Hello. World! Ok");
    }

    #[test]
    fn url_and_c_escapes_round_trip() {
        let s = "a b&ü=1/2";
        assert_eq!(apply_text(TextOp::UrlEncode, s), "a%20b%26%C3%BC%3D1%2F2");
        assert_eq!(apply_text(TextOp::UrlDecode, "a%20b%26%C3%BC%3D1%2F2+x"), "a b&ü=1/2 x");
        assert_eq!(apply_text(TextOp::UrlDecode, "100%"), "100%");
        let t = "line1\n\t\"q\"\\ \u{1}";
        let e = apply_text(TextOp::EscapeC, t);
        assert_eq!(e, "line1\\n\\t\\\"q\\\"\\\\ \\x01");
        assert_eq!(apply_text(TextOp::UnescapeC, &e), t);
    }

    #[test]
    fn hex_conversions() {
        assert_eq!(apply_text(TextOp::CharToHex, "Aé"), "41 E9");
        assert_eq!(apply_text(TextOp::HexToChar, "41 E9, 0x42"), "AéB");
    }

    #[test]
    fn number_increase_and_decrease() {
        assert_eq!(apply_text(TextOp::IncreaseNumber, "a9 b -1 007 x10"), "a10 b 0 008 x11");
        assert_eq!(apply_text(TextOp::DecreaseNumber, "0 5 010"), "-1 4 009");
    }

    #[test]
    fn enclose_wraps_text() {
        assert_eq!(enclose("x", "<b>", "</b>"), "<b>x</b>");
    }

    #[test]
    fn modify_lines_placeholders() {
        let l = v(&["a", "b", "c"]);
        assert_eq!(modify_lines(&l, 9, "$(N). ", ";"), v(&["1. a;", "2. b;", "3. c;"]));
        assert_eq!(modify_lines(&l, 9, "$(0L) ", ""), v(&["09 a", "10 b", "11 c"]));
        assert_eq!(modify_lines(&l, 1, "$(I)$(I)", " $(0N)"), v(&["0$(I)a 1", "1$(I)b 2", "2$(I)c 3"]));
        let many: Vec<String> = (0..100).map(|_| String::new()).collect();
        let r = modify_lines(&many, 1, "$(0N)", "");
        assert_eq!((r[0].as_str(), r[99].as_str()), ("001", "100"));
    }

    #[test]
    fn align_left_right_center() {
        let l = v(&["  aa   b", "  cccccc", "", "   d"]);
        assert_eq!(align_lines(&l, AlignMode::Left), v(&["  aa b", "  cccccc", "", "  d"]));
        assert_eq!(align_lines(&l, AlignMode::Right), v(&["    aa b", "  cccccc", "", "       d"]));
        assert_eq!(align_lines(&l, AlignMode::Center), v(&["   aa b", "  cccccc", "", "    d"]));
    }

    #[test]
    fn align_justify_fills_width_with_extra_spaces_in_the_last_gaps() {
        let l = v(&["aa bb cc dd", "x y z", "short", ""]);
        let j = align_lines(&l, AlignMode::Justify);
        assert_eq!(j[1], "x    y    z");
        assert_eq!(j[0], "aa bb cc dd");
        assert_eq!(j[2], "short");
        let p = align_lines(&v(&["aa bb cc dd", "x y"]), AlignMode::JustifyParagraph);
        assert_eq!(p[1], "x y"); // short last line of the paragraph is not stretched
        assert_eq!(align_lines(&v(&["x y"]), AlignMode::JustifyParagraph)[0], "x y");
        assert_eq!(align_lines(&v(&["a b c d", "xxxxxxxxx"]), AlignMode::Justify)[0], "a b  c  d");
    }

    #[test]
    fn wrap_keeps_breaks_and_never_splits_words() {
        let t = "aaa bbb  ccc ddd\n\nexceedinglylongword x\r\n  indented text here";
        assert_eq!(wrap_to_column(t, 8, "\n"), "aaa bbb\nccc ddd\n\nexceedinglylongword\nx\n  indented\ntext\nhere");
        assert_eq!(wrap_to_column("a b\n", 80, "\r\n"), "a b\r\n");
    }

    #[test]
    fn word_candidates_are_unique_sorted_and_exclude_the_prefix() {
        let t = "foo foobar Foo_x fo foobar bar";
        assert_eq!(word_candidates(t, "fo", 10), v(&["Foo_x", "foo", "foobar"]));
        assert_eq!(word_candidates(t, "foo", 10), v(&["Foo_x", "foobar"]));
        assert_eq!(word_candidates(t, "foo", 1), v(&["Foo_x"]));
        assert!(word_candidates(t, "zz", 10).is_empty());
    }

    #[test]
    fn tag_pairs() {
        assert_eq!(tag_pair("div class=\"x\""), Some(("<div class=\"x\">".into(), "</div>".into())));
        assert_eq!(tag_pair("<b>"), Some(("<b>".into(), "</b>".into())));
        assert_eq!(tag_pair("br /"), Some(("<br />".into(), String::new())));
        assert_eq!(tag_pair("  "), None);
    }
}
