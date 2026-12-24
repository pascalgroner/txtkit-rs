//! Syntax highlighting: language table, detection and a line-state cached highlighter.
//!
//! syntect only parses (no colour themes): its scopes are folded into a few
//! categories that the UI maps to theme colours. Parse state is checkpointed every
//! `STEP` lines, so an edit re-parses from the nearest checkpoint above it.

use std::sync::OnceLock;

use ropey::Rope;
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

/// Do not highlight documents larger than this many bytes (kept responsive).
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
const STEP: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cat {
    Plain,
    Comment,
    String,
    Number,
    Keyword,
    Type,
    Function,
    Constant,
    Operator,
    Tag,
    Heading,
    Emphasis,
    Link,
    Error,
    Warn,
}

impl Cat {
    /// All categories, in colour-table order (`index()`).
    pub const ALL: [Cat; 15] = [Cat::Plain, Cat::Comment, Cat::String, Cat::Number, Cat::Keyword, Cat::Type, Cat::Function, Cat::Constant, Cat::Operator, Cat::Tag, Cat::Heading, Cat::Emphasis, Cat::Link, Cat::Error, Cat::Warn];

    pub fn index(self) -> usize {
        self as usize
    }

    /// Key used in theme files.
    pub fn key(self) -> &'static str {
        match self {
            Cat::Plain => "plain",
            Cat::Comment => "comment",
            Cat::String => "string",
            Cat::Number => "number",
            Cat::Keyword => "keyword",
            Cat::Type => "type",
            Cat::Function => "function",
            Cat::Constant => "constant",
            Cat::Operator => "operator",
            Cat::Tag => "tag",
            Cat::Heading => "heading",
            Cat::Emphasis => "emphasis",
            Cat::Link => "link",
            Cat::Error => "error",
            Cat::Warn => "warn",
        }
    }
}

/// A coloured run inside one line, in char columns (`start..end`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub cat: Cat,
}

/// Selectable language: display name, syntect syntax name, extensions.
pub struct Lang {
    pub name: &'static str,
    pub syntax: &'static str,
    pub exts: &'static [&'static str],
}

pub const LANGS: &[Lang] = &[
    Lang { name: "Plain Text", syntax: "", exts: &["txt", "text"] },
    Lang { name: "Log File", syntax: "@log", exts: &["log", "logs", "errlog", "trace"] },
    Lang { name: "Markdown", syntax: "Markdown", exts: &["md", "markdown", "mdown"] },
    Lang { name: "Rust", syntax: "Rust", exts: &["rs"] },
    Lang { name: "C", syntax: "C", exts: &["c", "h"] },
    Lang { name: "C++", syntax: "C++", exts: &["cpp", "cc", "cxx", "hpp", "hh", "hxx"] },
    Lang { name: "C#", syntax: "C#", exts: &["cs"] },
    Lang { name: "Java", syntax: "Java", exts: &["java"] },
    Lang { name: "JavaScript", syntax: "JavaScript", exts: &["js", "mjs", "cjs", "jsx"] },
    Lang { name: "TypeScript", syntax: "JavaScript", exts: &["ts", "tsx"] },
    Lang { name: "Python", syntax: "Python", exts: &["py", "pyw"] },
    Lang { name: "Go", syntax: "Go", exts: &["go"] },
    Lang { name: "PHP", syntax: "PHP", exts: &["php"] },
    Lang { name: "Ruby", syntax: "Ruby", exts: &["rb"] },
    Lang { name: "Shell", syntax: "Bourne Again Shell (bash)", exts: &["sh", "bash", "zsh"] },
    Lang { name: "Batch", syntax: "Batch File", exts: &["bat", "cmd"] },
    Lang { name: "PowerShell", syntax: "", exts: &["ps1", "psm1"] },
    Lang { name: "SQL", syntax: "SQL", exts: &["sql", "ddl", "dml", "tsql", "pgsql", "psql", "pks", "pkb", "pls", "plsql", "mysql", "mariadb"] },
    Lang { name: "HTML", syntax: "HTML", exts: &["html", "htm", "xhtml"] },
    Lang { name: "XML", syntax: "XML", exts: &["xml", "xsd", "xsl", "svg", "csproj", "config", "resx"] },
    Lang { name: "CSS", syntax: "CSS", exts: &["css"] },
    Lang { name: "JSON", syntax: "JSON", exts: &["json", "jsonc", "jsonl", "ndjson"] },
    Lang { name: "CSV / TSV", syntax: "@csv", exts: &["csv", "tsv", "tab", "psv"] },
    Lang { name: "YAML", syntax: "YAML", exts: &["yml", "yaml"] },
    Lang { name: "TOML", syntax: "", exts: &["toml"] },
    Lang { name: "INI / Config", syntax: "", exts: &["ini", "cfg", "conf"] },
    Lang { name: "Diff", syntax: "Diff", exts: &["diff", "patch"] },
    Lang { name: "Makefile", syntax: "Makefile", exts: &["mk", "mak"] },
    Lang { name: "Lua", syntax: "Lua", exts: &["lua"] },
    Lang { name: "Perl", syntax: "Perl", exts: &["pl", "pm"] },
    Lang { name: "LaTeX", syntax: "LaTeX", exts: &["tex"] },
];

/// Comment syntax of a language: line comment token (and whether markers align at the
/// minimum indent instead of column 0) and the block comment pair.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Comments {
    pub line: Option<&'static str>,
    pub at_indent: bool,
    pub block: Option<(&'static str, &'static str)>,
}

pub fn comments(lang_name: &str) -> Comments {
    let c = |line, at_indent, block| Comments { line, at_indent, block };
    const C: Option<(&str, &str)> = Some(("/*", "*/"));
    const HTML: Option<(&str, &str)> = Some(("<!--", "-->"));
    match lang_name {
        "Rust" | "C" | "C++" | "C#" | "Java" | "JavaScript" | "TypeScript" | "Go" | "PHP" => c(Some("//"), true, C),
        "CSS" => c(None, false, C),
        "HTML" | "XML" | "Markdown" => c(None, false, HTML),
        "Python" | "Ruby" | "Shell" | "Perl" | "Makefile" | "YAML" | "TOML" | "PowerShell" => c(Some("#"), false, None),
        "SQL" => c(Some("--"), false, C),
        "Lua" => c(Some("--"), false, Some(("--[[", "]]"))),
        "Batch" => c(Some("rem "), false, None),
        "INI / Config" => c(Some(";"), false, None),
        "LaTeX" => c(Some("%"), false, None),
        _ => Comments::default(),
    }
}

fn set() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

/// Pick a language index (into `LANGS`) from a file name, else from a first-line shebang / `<?xml`.
pub fn detect(file_name: Option<&str>, first_line: &str) -> Option<usize> {
    if let Some(name) = file_name {
        let lower = name.to_lowercase();
        if lower == "makefile" || lower == "gnumakefile" {
            return LANGS.iter().position(|l| l.name == "Makefile");
        }
        // Rotated logs: app.log.1, app.log.2024-01-01, app.log.gz.
        if lower.contains(".log.") {
            return LANGS.iter().position(|l| l.syntax == "@log");
        }
        if let Some((_, ext)) = lower.rsplit_once('.') {
            if let Some(i) = LANGS.iter().position(|l| l.exts.contains(&ext)) {
                return Some(i);
            }
        }
    }
    let f = first_line.trim_start();
    let find = |n: &str| LANGS.iter().position(|l| l.name == n);
    if let Some(rest) = f.strip_prefix("#!") {
        let r = rest.to_lowercase();
        for (key, lang) in [("python", "Python"), ("node", "JavaScript"), ("bash", "Shell"), ("sh", "Shell"), ("ruby", "Ruby"), ("perl", "Perl"), ("php", "PHP"), ("lua", "Lua")] {
            if r.contains(key) {
                return find(lang);
            }
        }
    }
    if super::logfmt::looks_like_log(f) {
        return find("Log File");
    }
    if f.starts_with("<?xml") {
        return find("XML");
    }
    if f.to_lowercase().starts_with("<!doctype html") {
        return find("HTML");
    }
    None
}

fn category(stack: &ScopeStack) -> Cat {
    // The innermost scope that matches a rule wins.
    static SCOPES: OnceLock<Vec<(Scope, Cat)>> = OnceLock::new();
    let table = SCOPES.get_or_init(|| {
        [
            ("comment", Cat::Comment),
            ("string", Cat::String),
            ("constant.numeric", Cat::Number),
            ("constant", Cat::Constant),
            ("markup.heading", Cat::Heading),
            ("markup.bold", Cat::Emphasis),
            ("markup.italic", Cat::Emphasis),
            ("markup.underline.link", Cat::Link),
            ("meta.tag", Cat::Tag),
            ("entity.name.tag", Cat::Tag),
            ("entity.other.attribute-name", Cat::Type),
            ("keyword.operator", Cat::Operator),
            ("keyword", Cat::Keyword),
            ("storage", Cat::Keyword),
            ("entity.name.function", Cat::Function),
            ("support.function", Cat::Function),
            ("entity.name", Cat::Type),
            ("support.type", Cat::Type),
            ("support.class", Cat::Type),
            ("storage.type", Cat::Type),
            ("variable.function", Cat::Function),
        ]
        .into_iter()
        .filter_map(|(s, c)| Scope::new(s).ok().map(|s| (s, c)))
        .collect()
    });
    for scope in stack.as_slice().iter().rev() {
        for (pat, cat) in table {
            if pat.is_prefix_of(*scope) {
                return *cat;
            }
        }
    }
    Cat::Plain
}

fn syntax_for(lang: usize) -> Option<&'static SyntaxReference> {
    let l = LANGS.get(lang)?;
    if l.syntax.is_empty() || l.syntax.starts_with('@') {
        return None;
    }
    set().find_syntax_by_name(l.syntax)
}

/// Highlights one document. Create one per tab; call `lines` for the visible range.
pub struct Highlighter {
    lang: Option<usize>,
    /// State at the start of line `k * STEP`.
    checkpoints: Vec<(ParseState, ScopeStack)>,
    /// Spans of the lines parsed last, keyed by line number.
    cache: std::collections::HashMap<usize, Vec<Span>>,
    rev: u64,
}

impl Highlighter {
    pub fn new() -> Self {
        Highlighter { lang: None, checkpoints: Vec::new(), cache: Default::default(), rev: 0 }
    }

    pub fn language(&self) -> Option<usize> {
        self.lang
    }

    pub fn set_language(&mut self, lang: Option<usize>) {
        if self.lang != lang {
            self.lang = lang;
            self.reset();
        }
    }

    fn reset(&mut self) {
        self.checkpoints.clear();
        self.cache.clear();
        self.rev = 0;
    }

    /// Spans for lines `first..=last` (clamped); empty vectors when there is no language.
    pub fn lines(&mut self, rope: &Rope, rev: u64, dirty_line: usize, first: usize, last: usize) -> Vec<Vec<Span>> {
        let total = rope.len_lines();
        let last = last.min(total.saturating_sub(1));
        let none = || vec![Vec::new(); last + 1 - first.min(last + 1)];
        if self.lang.and_then(|l| LANGS.get(l)).is_some_and(|l| l.syntax == "@log") {
            // Stateless: only the requested lines are scanned, whatever the file size.
            return (first..=last).map(|l| if l < total { super::logfmt::spans(&rope.line(l).to_string()) } else { Vec::new() }).collect();
        }
        if self.lang.and_then(|l| LANGS.get(l)).is_some_and(|l| l.syntax == "@csv") {
            // One colour per column; the delimiter and quote character come from the first lines.
            let head: String = (0..total.min(3)).map(|l| rope.line(l).to_string()).collect();
            let f = super::csvtools::detect(&head);
            return (first..=last).map(|l| if l < total { super::csvtools::color_spans(&rope.line(l).to_string(), f) } else { Vec::new() }).collect();
        }
        let Some(syntax) = self.lang.and_then(syntax_for) else { return none() };
        if rope.len_bytes() > MAX_BYTES {
            return none();
        }
        if rev != self.rev {
            // Keep checkpoints at or before the earliest changed line.
            let keep = dirty_line / STEP + 1;
            self.checkpoints.truncate(keep);
            self.cache.clear();
            self.rev = rev;
        }
        let ss = set();
        if self.checkpoints.is_empty() {
            self.checkpoints.push((ParseState::new(syntax), ScopeStack::new()));
        }
        // Start from the last valid checkpoint at or before `first`.
        let mut k = (first / STEP).min(self.checkpoints.len() - 1);
        let (mut state, mut stack) = self.checkpoints[k].clone();
        let mut line = k * STEP;
        let mut out = Vec::new();
        while line <= last && line < total {
            let text = rope.line(line).to_string();
            let ops = state.parse_line(&text, ss).unwrap_or_default();
            if line >= first {
                let mut spans = Vec::new();
                let mut pos_bytes = 0usize;
                let mut col = 0usize;
                let mut cur = category(&stack);
                let mut emit = |from_b: usize, to_b: usize, cat: Cat, col: &mut usize| {
                    let n = text[from_b..to_b].chars().count();
                    if n > 0 && cat != Cat::Plain {
                        spans.push(Span { start: *col, end: *col + n, cat });
                    }
                    *col += n;
                };
                for (at, op) in &ops {
                    let at = (*at).min(text.len());
                    emit(pos_bytes, at, cur, &mut col);
                    pos_bytes = at;
                    let _ = stack.apply(op);
                    cur = category(&stack);
                }
                emit(pos_bytes, text.len(), cur, &mut col);
                out.push(spans);
            } else {
                for (_, op) in &ops {
                    let _ = stack.apply(op);
                }
            }
            line += 1;
            if line.is_multiple_of(STEP) && line / STEP == self.checkpoints.len() {
                self.checkpoints.push((state.clone(), stack.clone()));
            }
        }
        k = out.len();
        while k < last + 1 - first.min(last + 1) {
            out.push(Vec::new());
            k += 1;
        }
        for (i, s) in out.iter().enumerate() {
            self.cache.insert(first + i, s.clone());
        }
        out
    }
}

impl Default for Highlighter {
    fn default() -> Self {
        Self::new()
    }
}

/// Colour spans per line of a fenced code block; an empty or unknown language gives none (plain).
pub fn fence_spans(lang: &str, text: &str) -> Vec<Vec<Span>> {
    let lang = lang.trim();
    let found = LANGS.iter().position(|l| l.name.eq_ignore_ascii_case(lang) || l.exts.iter().any(|e| e.eq_ignore_ascii_case(lang)));
    let Some(found) = found.filter(|_| !lang.is_empty()) else { return Vec::new() };
    let mut h = Highlighter::new();
    h.set_language(Some(found));
    let rope = Rope::from_str(text);
    h.lines(&rope, 1, 0, 0, rope.len_lines().saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idx(name: &str) -> usize {
        LANGS.iter().position(|l| l.name == name).unwrap()
    }

    #[test]
    fn the_language_menu_has_thirty_one_entries() {
        assert_eq!(LANGS.len(), 31);
    }

    #[test]
    fn every_listed_syntax_exists_in_the_bundle() {
        for l in LANGS.iter().filter(|l| !l.syntax.is_empty() && !l.syntax.starts_with('@')) {
            assert!(set().find_syntax_by_name(l.syntax).is_some(), "missing syntax {}", l.syntax);
        }
    }

    #[test]
    fn detects_by_extension_and_shebang() {
        assert_eq!(detect(Some("main.rs"), ""), Some(idx("Rust")));
        assert_eq!(detect(Some("README.MD"), ""), Some(idx("Markdown")));
        assert_eq!(detect(Some("Makefile"), ""), Some(idx("Makefile")));
        assert_eq!(detect(None, "#!/usr/bin/env python3"), Some(idx("Python")));
        assert_eq!(detect(Some("x.unknown"), ""), None);
        assert_eq!(detect(Some("server.LOG"), ""), Some(idx("Log File")));
        assert_eq!(detect(Some("app.log.2024-01-01"), ""), Some(idx("Log File")));
        assert_eq!(detect(Some("u_ex240101"), "#Software: Microsoft Internet Information Services 10.0"), Some(idx("Log File")));
        assert_eq!(detect(Some("notes.txt"), ""), Some(idx("Plain Text")));
    }

    #[test]
    fn log_language_highlights_without_syntect_and_beyond_the_size_cap() {
        let mut h = Highlighter::new();
        h.set_language(Some(idx("Log File")));
        let rope = Rope::from_str("2024-01-01 10:00:00 ERROR boom\nok\n");
        let lines = h.lines(&rope, 1, 0, 0, 1);
        assert!(lines[0].iter().any(|s| s.cat == Cat::Error));
        assert!(lines[1].is_empty());
    }

    #[test]
    fn rust_comment_string_and_keyword_are_found() {
        let rope = Rope::from_str("let s = \"hi\"; // note\nfn main() {}\n");
        let mut h = Highlighter::new();
        h.set_language(Some(idx("Rust")));
        let lines = h.lines(&rope, 1, 0, 0, 1);
        assert!(lines[0].iter().any(|s| s.cat == Cat::Keyword));
        assert!(lines[0].iter().any(|s| s.cat == Cat::String));
        assert!(lines[0].iter().any(|s| s.cat == Cat::Comment));
        assert!(lines[1].iter().any(|s| s.cat == Cat::Keyword));
    }

    #[test]
    fn block_comment_state_carries_across_lines_and_checkpoints() {
        let mut text = String::from("/* start\n");
        for _ in 0..200 {
            text.push_str("still comment\n");
        }
        text.push_str("*/ let x = 1;\n");
        let rope = Rope::from_str(&text);
        let mut h = Highlighter::new();
        h.set_language(Some(idx("Rust")));
        let far = h.lines(&rope, 1, 0, 150, 150);
        assert!(far[0].iter().any(|s| s.cat == Cat::Comment), "line 150 is inside the comment");
        // Cached checkpoints give the same answer on a second call.
        let again = h.lines(&rope, 1, usize::MAX, 150, 150);
        assert_eq!(far, again);
    }

    #[test]
    fn no_language_gives_empty_lines() {
        let rope = Rope::from_str("a\nb\n");
        let mut h = Highlighter::new();
        let lines = h.lines(&rope, 1, 0, 0, 1);
        assert!(lines.iter().all(Vec::is_empty));
    }

    #[test]
    fn edit_invalidates_from_dirty_line() {
        let mut rope = Rope::from_str("/* a\nb\n*/ c\n");
        let mut h = Highlighter::new();
        h.set_language(Some(idx("Rust")));
        let l1 = h.lines(&rope, 1, 0, 1, 1);
        assert!(l1[0].iter().any(|s| s.cat == Cat::Comment));
        rope.remove(0..2); // "/*" removed from line 0
        let l1 = h.lines(&rope, 2, 0, 1, 1);
        assert!(!l1[0].iter().any(|s| s.cat == Cat::Comment));
    }

    #[test]
    fn md8_fenced_code_gets_colours_and_unknown_languages_stay_plain() {
        let spans = fence_spans("rust", "fn main() {}\n");
        assert!(spans.first().is_some_and(|l| l.iter().any(|s| s.cat != Cat::Plain)), "{spans:?}");
        assert!(!fence_spans("RS", "let x = 1;\n").is_empty(), "extensions and case work");
        assert!(fence_spans("nonsense-lang", "fn main() {}\n").is_empty());
        assert!(fence_spans("", "fn main() {}\n").is_empty());
    }
}
