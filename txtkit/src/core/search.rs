//! Search and replace on a rope. One engine for every mode: plain and backslash-escaped
//! text are turned into an escaped regex, so find, replace and "replace all" share one code path.
//!
//! The searcher works on a `&str` snapshot of the document (`rope.to_string()`, cached by the
//! caller per revision) and converts byte offsets to char indices with the rope. Matches are
//! reported as char ranges, the unit the editor uses.
//!
//! Semantics:
//! next starts at the selection end, previous at the selection start, so repeated presses never
//! re-find the current match; replace-next selects first and replaces on the second press;
//! replace-all and replace-in-selection collect all edits for ONE undo step.

use regex::{Regex, RegexBuilder};
use ropey::Rope;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    /// The text is searched literally.
    #[default]
    Plain,
    /// Literal search after turning `\n \r \t \\ \xNN \uNNNN` into characters.
    Backslash,
    /// `regex` crate syntax; `^` and `$` match at every line (CRLF aware).
    Regex,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SearchSpec {
    pub find: String,
    pub replace: String,
    pub mode: Mode,
    pub match_case: bool,
    pub whole_word: bool,
    pub no_wrap: bool,
}

/// A match as char indices into the rope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub start: usize,
    pub end: usize,
}

/// One replacement: char range and its new text.
pub type Edit = (usize, usize, String);

#[derive(Clone)]
pub struct Compiled {
    re: Regex,
    spec: SearchSpec,
    /// Replacement text after backslash transformation (plain/backslash modes) or the raw template.
    template: String,
}

/// Turn `\n \r \t \\ \0 \xNN \uNNNN` into characters. Unknown escapes keep the backslash.
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.peek().copied() {
            Some('n') => {
                it.next();
                out.push('\n');
            }
            Some('r') => {
                it.next();
                out.push('\r');
            }
            Some('t') => {
                it.next();
                out.push('\t');
            }
            Some('0') => {
                it.next();
                out.push('\0');
            }
            Some('\\') => {
                it.next();
                out.push('\\');
            }
            Some(k @ ('x' | 'u')) => {
                let want = if k == 'x' { 2 } else { 4 };
                let mut look = it.clone();
                look.next();
                let hex: String = look.clone().take(want).collect();
                if hex.len() == want && hex.chars().all(|h| h.is_ascii_hexdigit()) {
                    if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                        for _ in 0..=want {
                            it.next();
                        }
                        out.push(ch);
                        continue;
                    }
                }
                out.push('\\');
            }
            _ => out.push('\\'),
        }
    }
    out
}

impl SearchSpec {
    pub fn compile(&self) -> Result<Compiled, String> {
        if self.find.is_empty() {
            return Err("Nothing to search for".into());
        }
        let (pattern, template) = match self.mode {
            Mode::Plain => (regex::escape(&self.find), self.replace.clone()),
            Mode::Backslash => (regex::escape(&unescape(&self.find)), unescape(&self.replace)),
            Mode::Regex => (self.find.clone(), self.replace.clone()),
        };
        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        let pattern = if self.whole_word {
            let literal = match self.mode {
                Mode::Plain => self.find.clone(),
                Mode::Backslash => unescape(&self.find),
                Mode::Regex => String::new(),
            };
            let (pre, post) = if self.mode == Mode::Regex { (true, true) } else { (word(literal.chars().next()), word(literal.chars().next_back())) };
            format!("{}(?:{pattern}){}", if pre { r"\b" } else { "" }, if post { r"\b" } else { "" })
        } else {
            pattern
        };
        let re = RegexBuilder::new(&pattern).case_insensitive(!self.match_case).multi_line(true).crlf(true).build().map_err(|e| match e {
            regex::Error::Syntax(m) => m.lines().last().unwrap_or("invalid pattern").trim().to_owned(),
            other => other.to_string(),
        })?;
        Ok(Compiled { re, spec: self.clone(), template })
    }
}

fn next_boundary(text: &str, byte: usize) -> usize {
    let mut b = byte + 1;
    while b < text.len() && !text.is_char_boundary(b) {
        b += 1;
    }
    b.min(text.len() + 1)
}

impl Compiled {
    pub fn spec(&self) -> &SearchSpec {
        &self.spec
    }

    pub fn regex(&self) -> &Regex {
        &self.re
    }

    fn to_match(rope: &Rope, m: regex::Match<'_>) -> Match {
        Match { start: rope.byte_to_char(m.start()), end: rope.byte_to_char(m.end()) }
    }

    /// First match at or after `from` (char index); empty matches at `from` are skipped so
    /// repeated Find Next always moves on. Wraps to the start unless `no_wrap`.
    pub fn find_next(&self, rope: &Rope, text: &str, from: usize) -> Option<(Match, bool)> {
        let from_byte = rope.char_to_byte(from.min(rope.len_chars()));
        let found = self.first_at(text, from_byte, from_byte);
        if let Some(m) = found {
            return Some((Self::to_match(rope, m), false));
        }
        if self.spec.no_wrap || from_byte == 0 {
            return None;
        }
        self.first_at(text, 0, usize::MAX).map(|m| (Self::to_match(rope, m), true))
    }

    fn first_at<'t>(&self, text: &'t str, mut pos: usize, skip_empty_at: usize) -> Option<regex::Match<'t>> {
        while pos <= text.len() {
            let m = self.re.find_at(text, pos)?;
            if m.is_empty() && m.start() == skip_empty_at {
                pos = next_boundary(text, m.start());
                continue;
            }
            return Some(m);
        }
        None
    }

    /// Last match that ends at or before `from`. Searches backwards in growing windows so a
    /// nearby match is found without scanning the whole document.
    pub fn find_prev(&self, rope: &Rope, text: &str, from: usize) -> Option<(Match, bool)> {
        let from_byte = rope.char_to_byte(from.min(rope.len_chars()));
        let last_before = |limit: usize| self.last_before(text, limit, from_byte);
        let mut window = 64 * 1024usize;
        let found = loop {
            let ws = from_byte.saturating_sub(window);
            let ws = (0..=ws).rev().find(|&b| text.is_char_boundary(b)).unwrap_or(0);
            if let Some(m) = last_before(ws) {
                break Some(m);
            }
            if ws == 0 {
                break None;
            }
            window *= 8;
        };
        if let Some(m) = found {
            return Some((Self::to_match(rope, m), false));
        }
        if self.spec.no_wrap || from_byte >= text.len() {
            return None;
        }
        self.last_before(text, from_byte, usize::MAX).map(|m| (Self::to_match(rope, m), true))
    }

    /// Last match starting at or after `ws` and ending at or before `end`.
    fn last_before<'t>(&self, text: &'t str, ws: usize, end: usize) -> Option<regex::Match<'t>> {
        let mut pos = ws;
        let mut last = None;
        while pos <= text.len() {
            let Some(m) = self.re.find_at(text, pos) else { break };
            if m.end() > end {
                break;
            }
            if !(m.is_empty() && m.start() == end) {
                last = Some(m);
            }
            pos = if m.is_empty() { next_boundary(text, m.start()) } else { m.end() };
        }
        last
    }

    /// Number of matches, stopping at `limit`.
    pub fn count(&self, text: &str, limit: usize) -> usize {
        self.re.find_iter(text).take(limit).count()
    }

    /// Matches inside `text[byte_range]` as char ranges, for highlighting the visible part.
    pub fn matches_in(&self, text: &str, limit: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut chars = 0usize;
        let mut last_byte = 0usize;
        for m in self.re.find_iter(text).take(limit) {
            chars += text[last_byte..m.start()].chars().count();
            let len = text[m.start()..m.end()].chars().count();
            out.push((chars, chars + len));
            chars += len;
            last_byte = m.end();
        }
        out
    }

    /// Every match in `text` as byte range and replacement text, in ascending order, at most
    /// `limit`. The same matches and replacements as `replace_edits`, without a rope.
    pub fn replacements(&self, text: &str, limit: usize) -> Vec<(usize, usize, String)> {
        self.re
            .captures_iter(text)
            .take(limit)
            .filter_map(|caps| {
                let m = caps.get(0)?;
                let mut out = String::new();
                if self.spec.mode == Mode::Regex {
                    expand_template(&self.template, &caps, &mut out);
                } else {
                    out.push_str(&self.template);
                }
                Some((m.start(), m.end(), out))
            })
            .collect()
    }

    /// Expand the replacement for the match that starts at char `start`.
    fn expand(&self, text: &str, byte_start: usize) -> Option<(usize, usize, String)> {
        let caps = self.re.captures_at(text, byte_start)?;
        let m = caps.get(0)?;
        let mut out = String::new();
        if self.spec.mode == Mode::Regex {
            expand_template(&self.template, &caps, &mut out);
        } else {
            out.push_str(&self.template);
        }
        Some((m.start(), m.end(), out))
    }

    /// Replace Next, step 1: is the selection exactly a match? Returns the replacement for it.
    pub fn replacement_for_selection(&self, rope: &Rope, text: &str, sel: (usize, usize)) -> Option<Edit> {
        let (a, b) = sel;
        if a == b {
            return None;
        }
        let bs = rope.char_to_byte(a);
        let (ms, me, repl) = self.expand(text, bs)?;
        (ms == bs && me == rope.char_to_byte(b)).then_some((a, b, repl))
    }

    /// All replacements in `range` (char indices) or in the whole text, in ascending order.
    /// A match counts only if it lies completely inside the range. Empty matches advance by one
    /// character so patterns such as `^` or `$` terminate.
    pub fn replace_edits(&self, rope: &Rope, text: &str, range: Option<(usize, usize)>) -> Vec<Edit> {
        let (bs, be) = match range {
            Some((a, b)) => (rope.char_to_byte(a), rope.char_to_byte(b)),
            None => (0, text.len()),
        };
        let mut edits = Vec::new();
        let mut pos = bs;
        while pos <= text.len() {
            let Some((ms, me, repl)) = self.expand(text, pos) else { break };
            if me > be {
                break;
            }
            edits.push((rope.byte_to_char(ms), rope.byte_to_char(me), repl));
            pos = if me == ms { next_boundary(text, me) } else { me };
        }
        edits
    }
}

fn expand_template(t: &str, caps: &regex::Captures<'_>, out: &mut String) {
    let group = |i: usize, out: &mut String| out.push_str(caps.get(i).map_or("", |m| m.as_str()));
    let mut it = t.chars().peekable();
    while let Some(c) = it.next() {
        match (c, it.peek().copied()) {
            ('\\', Some(d)) if d.is_ascii_digit() => {
                it.next();
                group(d as usize - '0' as usize, out);
            }
            ('\\', Some('n')) => {
                it.next();
                out.push('\n');
            }
            ('\\', Some('r')) => {
                it.next();
                out.push('\r');
            }
            ('\\', Some('t')) => {
                it.next();
                out.push('\t');
            }
            ('\\', Some('\\')) => {
                it.next();
                out.push('\\');
            }
            ('$', Some('$')) => {
                it.next();
                out.push('$');
            }
            ('$', Some(d)) if d.is_ascii_digit() => {
                it.next();
                group(d as usize - '0' as usize, out);
            }
            ('$', Some('{')) => {
                it.next();
                let name: String = it.by_ref().take_while(|&ch| ch != '}').collect();
                match name.parse::<usize>() {
                    Ok(i) => group(i, out),
                    Err(_) => out.push_str(caps.name(&name).map_or("", |m| m.as_str())),
                }
            }
            _ => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(find: &str) -> SearchSpec {
        SearchSpec { find: find.into(), ..Default::default() }
    }

    fn setup(text: &str) -> (Rope, String) {
        (Rope::from_str(text), text.to_owned())
    }

    fn apply(text: &str, mut edits: Vec<Edit>) -> String {
        let mut chars: Vec<char> = text.chars().collect();
        edits.reverse();
        for (a, b, r) in edits {
            chars.splice(a..b, r.chars());
        }
        chars.into_iter().collect()
    }

    #[test]
    fn unescape_handles_known_and_unknown_sequences() {
        assert_eq!(unescape(r"a\nb\t\x41é\\ \q \xZZ"), "a\nb\tAé\\ \\q \\xZZ");
        assert_eq!(unescape("trailing\\"), "trailing\\");
    }

    #[test]
    fn plain_search_is_literal_and_case_option_works() {
        let (r, t) = setup("a.b A.B a+b");
        let c = spec("a.b").compile().unwrap();
        assert_eq!(c.find_next(&r, &t, 0).unwrap().0, Match { start: 0, end: 3 });
        assert_eq!(c.find_next(&r, &t, 1).unwrap().0, Match { start: 4, end: 7 }); // case-insensitive by default
        let cs = SearchSpec { match_case: true, ..spec("a.b") }.compile().unwrap();
        let (m, wrapped) = cs.find_next(&r, &t, 1).unwrap();
        assert_eq!((m.start, wrapped), (0, true)); // only the first matches, found after wrapping
    }

    #[test]
    fn whole_word_respects_word_edges_only_when_needle_has_them() {
        let (r, t) = setup("cat concat cat_x cat.");
        let c = SearchSpec { whole_word: true, ..spec("cat") }.compile().unwrap();
        let all = c.matches_in(&t, 10);
        assert_eq!(all, vec![(0, 3), (17, 20)]);
        let c2 = SearchSpec { whole_word: true, ..spec(".") }.compile().unwrap();
        assert_eq!(c2.find_next(&r, &t, 0).unwrap().0.start, 20);
    }

    #[test]
    fn find_next_skips_the_current_match_and_wraps() {
        let (r, t) = setup("x1 x2 x3");
        let c = spec("x").compile().unwrap();
        let mut at = 0;
        let mut seen = vec![];
        for _ in 0..4 {
            let (m, w) = c.find_next(&r, &t, at).unwrap();
            seen.push((m.start, w));
            at = m.end;
        }
        assert_eq!(seen, vec![(0, false), (3, false), (6, false), (0, true)]);
        let nw = SearchSpec { no_wrap: true, ..spec("x") }.compile().unwrap();
        assert!(nw.find_next(&r, &t, 7).is_none());
    }

    #[test]
    fn find_prev_goes_backwards_and_wraps() {
        let (r, t) = setup("x1 x2 x3");
        let c = spec("x").compile().unwrap();
        assert_eq!(c.find_prev(&r, &t, 8).unwrap().0.start, 6);
        assert_eq!(c.find_prev(&r, &t, 6).unwrap().0.start, 3);
        assert_eq!(c.find_prev(&r, &t, 3).unwrap().0.start, 0);
        let (m, w) = c.find_prev(&r, &t, 0).unwrap();
        assert_eq!((m.start, w), (6, true));
    }

    #[test]
    fn find_prev_in_a_large_text_uses_growing_windows() {
        let mut text = String::from("needle\n");
        text.push_str(&"filler line\n".repeat(50_000)); // about 600 KB after the match
        let (r, t) = (Rope::from_str(&text), text);
        let c = spec("needle").compile().unwrap();
        let (m, w) = c.find_prev(&r, &t, r.len_chars()).unwrap();
        assert_eq!((m.start, w), (0, false));
    }

    #[test]
    fn regex_anchors_work_on_crlf_and_lf_lines() {
        let (r, t) = setup("one\r\ntwo\nthree");
        let c = SearchSpec { mode: Mode::Regex, ..spec("^t\\w+$") }.compile().unwrap();
        assert_eq!(c.matches_in(&t, 10), vec![(5, 8), (9, 14)]);
        let e = c.replace_edits(&r, &t, None);
        assert_eq!(e.len(), 2);
    }

    #[test]
    fn bad_regex_reports_a_short_message() {
        let err = SearchSpec { mode: Mode::Regex, ..spec("(unclosed") }.compile().err().unwrap();
        assert!(!err.is_empty() && !err.contains('\n'), "{err}");
        assert!(spec("").compile().is_err());
    }

    #[test]
    fn replace_all_with_groups_and_legacy_backrefs() {
        let (r, t) = setup("john smith, jane doe");
        let c = SearchSpec { mode: Mode::Regex, replace: r"\2 $1".into(), ..spec(r"(\w+) (\w+)") }.compile().unwrap();
        assert_eq!(apply(&t, c.replace_edits(&r, &t, None)), "smith john, doe jane");
        let named = SearchSpec { mode: Mode::Regex, replace: "${last}: $$".into(), ..spec(r"(?P<first>\w+) (?P<last>\w+)") }.compile().unwrap();
        assert_eq!(apply(&t, named.replace_edits(&r, &t, None)), "smith: $, doe: $");
    }

    #[test]
    fn replace_all_handles_empty_matches_and_line_anchors() {
        let (r, t) = setup("a\nb\r\nc");
        let c = SearchSpec { mode: Mode::Regex, replace: "> ".into(), ..spec("^") }.compile().unwrap();
        assert_eq!(apply(&t, c.replace_edits(&r, &t, None)), "> a\n> b\r\n> c");
        let end = SearchSpec { mode: Mode::Regex, replace: ";".into(), ..spec("$") }.compile().unwrap();
        assert_eq!(apply(&t, end.replace_edits(&r, &t, None)), "a;\nb;\r\nc;");
    }

    #[test]
    fn backslash_mode_transforms_find_and_replace() {
        let (r, t) = setup("a\tb\nc");
        let c = SearchSpec { mode: Mode::Backslash, replace: r"\x2D".into(), ..spec(r"\t") }.compile().unwrap();
        assert_eq!(apply(&t, c.replace_edits(&r, &t, None)), "a-b\nc");
        let nl = SearchSpec { mode: Mode::Backslash, replace: " ".into(), ..spec(r"\n") }.compile().unwrap();
        assert_eq!(apply(&t, nl.replace_edits(&r, &t, None)), "a\tb c");
    }

    #[test]
    fn replace_in_selection_only_counts_matches_fully_inside() {
        let (r, t) = setup("aa aa aa aa");
        let c = SearchSpec { replace: "X".into(), ..spec("aa") }.compile().unwrap();
        // Selection covers chars 3..10: "aa aa a" -> the second and third "aa" start inside, the third crosses the end.
        let e = c.replace_edits(&r, &t, Some((3, 10)));
        assert_eq!(apply(&t, e), "aa X X aa");
    }

    #[test]
    fn replace_next_replaces_only_when_the_selection_is_the_match() {
        let (r, t) = setup("foo bar foo");
        let c = SearchSpec { replace: "X".into(), ..spec("foo") }.compile().unwrap();
        assert!(c.replacement_for_selection(&r, &t, (0, 0)).is_none());
        assert!(c.replacement_for_selection(&r, &t, (0, 2)).is_none());
        assert_eq!(c.replacement_for_selection(&r, &t, (8, 11)), Some((8, 11, "X".into())));
    }

    #[test]
    fn positions_are_char_indices_with_multibyte_text() {
        let (r, t) = setup("é😀 needle €");
        let c = spec("needle").compile().unwrap();
        assert_eq!(c.find_next(&r, &t, 0).unwrap().0, Match { start: 3, end: 9 });
        assert_eq!(c.find_prev(&r, &t, r.len_chars()).unwrap().0, Match { start: 3, end: 9 });
    }
}
