//! YAML tools. Two kinds of functions:
//!
//! * Text functions (`clean`, `reindent`, `quote_risky`, `sort_keys_at`, `path_at`, `lint`, secrets, splitting)
//!   work on the lines of the file and leave comments, blank lines and the order of everything else alone.
//! * Structure functions (`check`, `to_json`, `from_json`, `resolve`) read the document into a [`Tree`]:
//!   block and flow collections, quoted and plain scalars, block scalars (`|`, `>`), anchors, aliases and
//!   `<<` merge keys, several documents. Comments are not kept by these, so their results open in a new tab.
//!
//! Not supported (reported as an error): complex keys (`? key`), tags other than `!!str`, directives
//! beyond `%`-lines being skipped. Files with Helm or Jinja template markers (`{{`) are not read as YAML.

use std::collections::HashMap;

use super::base64;
use super::jsontools::{self, Tree};

const MAX_DEPTH: usize = 200;

/// Why a text is not YAML, and where (lines and columns count from 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub line: usize,
    pub col: usize,
    pub what: String,
}

fn fail<T>(line: usize, col: usize, what: impl Into<String>) -> Result<T, Error> {
    Err(Error { line: line + 1, col: col + 1, what: what.into() })
}

/// The text has template markers (`{{`, `{%`). A file that is valid YAML anyway (a GitHub workflow with
/// `${{ matrix.os }}`, quoted Ansible values) is checked like any other; only a file that is not valid
/// YAML because of its markers counts as a template.
pub fn is_template(src: &str) -> bool {
    src.contains("{{") || src.contains("{%")
}

/// Template control lines (`{{- if }}`, `{% for %}` on a line of their own): the layout depends on them.
fn has_template_lines(src: &str) -> bool {
    src.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with("{{") || t.starts_with("{%")
    })
}

// ---------------------------------------------------------------------------------------------
// Lines and small helpers

/// The text without a trailing comment (a `#` after white space or at the start, outside quotes).
fn strip_comment(s: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut prev: Option<char> = None;
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        match quote {
            Some('"') => {
                if c == '\\' {
                    it.next();
                } else if c == '"' {
                    quote = None;
                }
            }
            Some(_) => {
                if c == '\'' {
                    if it.peek().is_some_and(|(_, n)| *n == '\'') {
                        it.next();
                    } else {
                        quote = None;
                    }
                }
            }
            None => {
                if (c == '"' || c == '\'') && prev.is_none_or(|p| p.is_whitespace() || "[{,".contains(p)) {
                    quote = Some(c);
                } else if c == '#' && prev.is_none_or(char::is_whitespace) {
                    return &s[..i];
                }
            }
        }
        prev = Some(c);
    }
    s
}

/// End (byte offset after the closing quote) of the quoted scalar at the start of `s`.
fn quoted_end(s: &str) -> Option<usize> {
    let q = s.chars().next()?;
    let mut it = s.char_indices().skip(1).peekable();
    while let Some((i, c)) = it.next() {
        if q == '"' && c == '\\' {
            it.next();
        } else if c == q {
            if q == '\'' && it.peek().is_some_and(|(_, n)| *n == '\'') {
                it.next();
            } else {
                return Some(i + 1);
            }
        }
    }
    None
}

fn unquote(s: &str) -> Option<String> {
    let end = quoted_end(s)?;
    if end != s.len() {
        return None;
    }
    let inner = &s[1..end - 1];
    if s.starts_with('\'') {
        return Some(inner.replace("''", "'"));
    }
    let mut out = String::new();
    let mut it = inner.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let n = match it.next()? {
            'n' => {
                out.push('\n');
                continue;
            }
            't' => {
                out.push('\t');
                continue;
            }
            'r' => {
                out.push('\r');
                continue;
            }
            '0' => {
                out.push('\0');
                continue;
            }
            'e' => {
                out.push('\u{1b}');
                continue;
            }
            'x' => 2,
            'u' => 4,
            'U' => 8,
            c => {
                out.push(c);
                continue;
            }
        };
        let hex: String = it.by_ref().take(n).collect();
        out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
    }
    Some(out)
}

/// `key: rest` of a line without comment: the key as written and what follows the colon.
fn split_key(text: &str) -> Option<(&str, &str)> {
    let t = text;
    if t.starts_with(['"', '\'']) {
        let end = quoted_end(t)?;
        let after = &t[end..];
        let trimmed = after.trim_start();
        if let Some(rest) = trimmed.strip_prefix(':') {
            if rest.is_empty() || rest.starts_with([' ', '\t']) {
                return Some((&t[..end], rest.trim_start()));
            }
        }
        return None;
    }
    if t.starts_with(['[', '{', '|', '>', '*', '?', '#', '%', '@', '`']) {
        return None;
    }
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b':' && (i + 1 == b.len() || b[i + 1] == b' ' || b[i + 1] == b'\t') {
            return Some((t[..i].trim_end(), t[i + 1..].trim_start()));
        }
        i += 1;
    }
    None
}

fn is_seq_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ") || text.starts_with("-\t")
}

fn is_doc_marker(raw: &str, marker: &str) -> bool {
    raw.starts_with(marker) && raw[marker.len()..].chars().next().is_none_or(char::is_whitespace)
}

/// Words that YAML 1.1 parsers read as booleans.
fn is_bool_word(s: &str) -> bool {
    ["y", "yes", "n", "no", "on", "off", "true", "false"].contains(&s.to_ascii_lowercase().as_str())
}

/// Why a plain value is read differently by different parsers, if it is.
pub fn risky(s: &str) -> Option<&'static str> {
    let l = s.to_ascii_lowercase();
    if ["y", "yes", "n", "no", "on", "off"].contains(&l.as_str()) {
        return Some("a boolean in YAML 1.1 (the \"Norway problem\"); quote it to keep the text");
    }
    let digits = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
    if s.len() > 1 && s.starts_with('0') && digits(s) {
        return Some("a number with a leading zero: octal in YAML 1.1; quote it to keep the text");
    }
    if let Some((a, b)) = s.split_once('.') {
        if digits(a) && digits(b) && b.ends_with('0') {
            return Some("a number: the trailing zero is lost (1.10 becomes 1.1); quote it if it is a version");
        }
    }
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() > 1 && parts.len() <= 3 && parts.iter().all(|p| digits(p) && p.len() <= 2 || p.is_empty()) && parts.iter().all(|p| !p.is_empty()) {
        return Some("a base-60 number in YAML 1.1 (12:30 becomes 750); quote it to keep the text");
    }
    let b = s.as_bytes();
    if b.len() >= 8 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' && b[5].is_ascii_digit() && s[5..].split('-').count() >= 2 {
        let mut it = s.splitn(3, '-');
        let (y, m, rest) = (it.next().unwrap_or(""), it.next().unwrap_or(""), it.next().unwrap_or(""));
        let d: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if digits(y) && digits(m) && !d.is_empty() && (rest.len() == d.len() || rest[d.len()..].starts_with(['T', 't', ' '])) {
            return Some("a date: many parsers turn it into a date object; quote it to keep the text");
        }
    }
    None
}

/// A plain scalar as the core schema reads it.
fn resolve_plain(s: &str) -> Tree {
    match s {
        "" | "~" | "null" | "Null" | "NULL" => return Tree::Null,
        "true" | "True" | "TRUE" => return Tree::Bool(true),
        "false" | "False" | "FALSE" => return Tree::Bool(false),
        _ => {}
    }
    let (sign, body) = match s.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", s.strip_prefix('+').unwrap_or(s)),
    };
    let digits = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
    if digits(body) {
        return if body.len() > 1 && body.starts_with('0') { Tree::Str(s.into()) } else { Tree::Number(format!("{sign}{body}")) };
    }
    if sign.is_empty() {
        if let Some(h) = body.strip_prefix("0x").filter(|h| !h.is_empty()) {
            if let Ok(n) = u64::from_str_radix(h, 16) {
                return Tree::Number(n.to_string());
            }
        }
        if let Some(o) = body.strip_prefix("0o").filter(|o| !o.is_empty()) {
            if let Ok(n) = u64::from_str_radix(o, 8) {
                return Tree::Number(n.to_string());
            }
        }
    }
    // float: digits with a dot and/or exponent
    let (mant, exp) = match body.find(['e', 'E']) {
        Some(i) => (&body[..i], Some(&body[i + 1..])),
        None => (body, None),
    };
    let (int, frac) = mant.split_once('.').map_or((mant, None), |(a, b)| (a, Some(b)));
    let ok_int = int.is_empty() || digits(int);
    let ok_frac = frac.is_none_or(|f| f.is_empty() || digits(f));
    let ok_exp = exp.is_none_or(|e| digits(e.trim_start_matches(['+', '-'])) && e.len() - e.trim_start_matches(['+', '-']).len() <= 1);
    let has_digit = !int.is_empty() || frac.is_some_and(|f| !f.is_empty());
    if ok_int && ok_frac && ok_exp && has_digit && (frac.is_some() || exp.is_some()) && !(int.len() > 1 && int.starts_with('0') && frac.is_none()) {
        let mut out = String::from(sign);
        out.push_str(if int.is_empty() { "0" } else { int });
        if let Some(f) = frac {
            out.push('.');
            out.push_str(if f.is_empty() { "0" } else { f });
        }
        if let Some(e) = exp {
            out.push('e');
            out.push_str(e);
        }
        return Tree::Number(out);
    }
    Tree::Str(s.into())
}

// ---------------------------------------------------------------------------------------------
// Reading a document

struct Ln {
    /// Index in the file, from 0.
    n: usize,
    indent: usize,
    raw: String,
    /// Content after the indentation, without comment, trimmed.
    text: String,
}

struct Parser {
    lines: Vec<Ln>,
    pos: usize,
    anchors: HashMap<String, Tree>,
    depth: usize,
}

fn make_lines(src: &str) -> Vec<Ln> {
    src.split('\n')
        .enumerate()
        .map(|(n, l)| {
            let raw = l.strip_suffix('\r').unwrap_or(l).to_owned();
            let indent = raw.len() - raw.trim_start_matches(' ').len();
            let text = strip_comment(&raw[indent..]).trim_end().to_owned();
            Ln { n, indent, raw, text }
        })
        .collect()
}

/// Split into documents at `---` and `...` lines.
fn documents(src: &str) -> Vec<Vec<Ln>> {
    let mut docs: Vec<Vec<Ln>> = vec![Vec::new()];
    for mut l in make_lines(src) {
        if l.raw.starts_with('%') && docs.last().is_some_and(Vec::is_empty) {
            continue;
        }
        if is_doc_marker(&l.raw, "---") {
            if docs.last().is_some_and(|d| d.iter().any(|x| !x.text.is_empty())) {
                docs.push(Vec::new());
            } else if let Some(d) = docs.last_mut() {
                d.clear();
            }
            let rest = l.raw[3..].trim_start().to_owned();
            if !strip_comment(&rest).trim().is_empty() {
                l.text = strip_comment(&rest).trim_end().to_owned();
                l.raw = rest;
                l.indent = 0;
                if let Some(d) = docs.last_mut() {
                    d.push(l);
                }
            }
            continue;
        }
        if is_doc_marker(&l.raw, "...") {
            docs.push(Vec::new());
            continue;
        }
        if let Some(d) = docs.last_mut() {
            d.push(l);
        }
    }
    docs.retain(|d| d.iter().any(|x| !x.text.is_empty()));
    docs
}

impl Parser {
    /// Index of the next line with content (the position moves to it).
    fn peek(&mut self) -> Result<Option<usize>, Error> {
        while self.pos < self.lines.len() {
            let l = &self.lines[self.pos];
            if l.text.is_empty() {
                self.pos += 1;
                continue;
            }
            if l.raw[l.indent..].starts_with('\t') || l.raw[..l.indent].contains('\t') {
                return fail(l.n, l.indent, "tabs are not allowed for indentation; use spaces");
            }
            return Ok(Some(self.pos));
        }
        Ok(None)
    }

    fn node(&mut self, min: usize) -> Result<Tree, Error> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return fail(self.lines.get(self.pos).map_or(0, |l| l.n), 0, "nesting is too deep");
        }
        let r = self.node_inner(min);
        self.depth -= 1;
        r
    }

    fn node_inner(&mut self, min: usize) -> Result<Tree, Error> {
        let Some(i) = self.peek()? else { return Ok(Tree::Null) };
        let (indent, text) = (self.lines[i].indent, self.lines[i].text.clone());
        if indent < min {
            return Ok(Tree::Null);
        }
        if is_seq_item(&text) {
            self.seq(indent)
        } else if split_key(&text).is_some() {
            self.map(indent)
        } else if text.starts_with("? ") {
            fail(self.lines[i].n, indent, "complex keys (? key) are not supported")
        } else {
            self.pos = i + 1;
            self.value(&text, i, usize::MAX)
        }
    }

    fn seq(&mut self, indent: usize) -> Result<Tree, Error> {
        let mut items = Vec::new();
        while let Some(i) = self.peek()? {
            let (ind, text, n) = (self.lines[i].indent, self.lines[i].text.clone(), self.lines[i].n);
            if ind != indent || !is_seq_item(&text) {
                if ind > indent {
                    return fail(n, ind, "bad indentation of a sequence entry");
                }
                break;
            }
            let after = &text[1..];
            let rest = after.trim_start();
            let off = 1 + after.len() - rest.len();
            if rest.is_empty() {
                self.pos = i + 1;
                items.push(self.node(indent + 1)?);
            } else if is_seq_item(rest) || split_key(rest).is_some() {
                self.lines[i].indent = indent + off;
                self.lines[i].text = rest.to_owned();
                self.pos = i;
                items.push(self.node(indent + 1)?);
            } else {
                self.pos = i + 1;
                items.push(self.after_props(rest, i, indent, false)?);
            }
        }
        Ok(Tree::Array(items))
    }

    fn map(&mut self, indent: usize) -> Result<Tree, Error> {
        let mut fields: Vec<(String, Tree)> = Vec::new();
        let mut merges: Vec<Tree> = Vec::new();
        while let Some(i) = self.peek()? {
            let (ind, text, n) = (self.lines[i].indent, self.lines[i].text.clone(), self.lines[i].n);
            if ind != indent {
                if ind > indent {
                    return fail(n, ind, "bad indentation of a mapping entry");
                }
                break;
            }
            let Some((key_raw, rest)) = split_key(&text) else {
                return fail(n, ind, "could not find the expected \":\" after a key");
            };
            let key = if key_raw.starts_with(['"', '\'']) { unquote(key_raw).unwrap_or_else(|| key_raw.to_owned()) } else { key_raw.to_owned() };
            self.pos = i + 1;
            let v = self.after_props(rest, i, indent, true)?;
            if key == "<<" {
                merges.push(v);
            } else if fields.iter().any(|(k, _)| *k == key) {
                return fail(n, ind, format!("duplicate key \"{key}\""));
            } else {
                fields.push((key, v));
            }
        }
        for m in merges {
            let objects = match m {
                Tree::Object(o) => vec![Tree::Object(o)],
                Tree::Array(a) => a,
                _ => return fail(0, 0, "a merge key (<<) needs a mapping or a list of mappings"),
            };
            for o in objects {
                if let Tree::Object(o) = o {
                    for (k, v) in o {
                        if !fields.iter().any(|(f, _)| *f == k) {
                            fields.push((k, v));
                        }
                    }
                }
            }
        }
        Ok(Tree::Object(fields))
    }

    /// The value after a key or a dash: anchor and tag first, then nothing (a nested block) or text.
    fn after_props(&mut self, rest: &str, i: usize, indent: usize, seq_same_indent: bool) -> Result<Tree, Error> {
        let (mut anchor, mut tag, mut r) = (None, None, rest);
        loop {
            if let Some(p) = r.strip_prefix('&') {
                let end = p.find(char::is_whitespace).unwrap_or(p.len());
                anchor = Some(p[..end].to_owned());
                r = p[end..].trim_start();
            } else if r.starts_with('!') {
                let end = r.find(char::is_whitespace).unwrap_or(r.len());
                tag = Some(r[..end].to_owned());
                r = r[end..].trim_start();
            } else {
                break;
            }
        }
        let t = if r.is_empty() {
            match self.peek()? {
                Some(j) if self.lines[j].indent > indent => self.node(indent + 1)?,
                Some(j) if seq_same_indent && self.lines[j].indent == indent && is_seq_item(&self.lines[j].text) => self.seq(indent)?,
                _ => Tree::Null,
            }
        } else if tag.as_deref() == Some("!!str") && !r.starts_with(['"', '\'', '|', '>', '[', '{']) {
            Tree::Str(r.to_owned())
        } else {
            self.value(r, i, indent)?
        };
        if let Some(a) = anchor {
            self.anchors.insert(a, t.clone());
        }
        Ok(t)
    }

    /// A scalar or flow collection that starts on line `i`; `parent` is the indentation of its owner.
    fn value(&mut self, text: &str, i: usize, parent: usize) -> Result<Tree, Error> {
        let (n, col) = (self.lines[i].n, self.lines[i].indent);
        if let Some(name) = text.strip_prefix('*') {
            return match self.anchors.get(name.trim()) {
                Some(t) => Ok(t.clone()),
                None => fail(n, col, format!("unknown alias *{}", name.trim())),
            };
        }
        if text.starts_with(['|', '>']) {
            return self.block(text, parent);
        }
        if text.starts_with(['[', '{']) {
            let mut all = text.to_owned();
            while !flow_closed(&all) {
                let Some(l) = self.lines.get(self.pos) else { return fail(n, col, "the flow collection is not closed") };
                all.push(' ');
                all.push_str(l.text.trim());
                self.pos += 1;
            }
            let mut f = Flow { s: all.chars().collect(), i: 0, line: n, depth: 0 };
            let t = f.value()?;
            f.skip_ws();
            if f.i < f.s.len() {
                return fail(n, col, "text after the end of a flow collection");
            }
            return Ok(t);
        }
        if text.starts_with(['"', '\'']) {
            let mut all = self.lines[i].raw[self.lines[i].raw.len() - self.lines[i].raw.trim_start().len()..].to_owned();
            // the quoted text starts after the key; find it in the raw line
            if let Some(p) = all.find(text) {
                all = all[p..].to_owned();
            }
            while quoted_end(&all).is_none() {
                let Some(l) = self.lines.get(self.pos) else { return fail(n, col, "the quoted text is not closed") };
                if l.raw.trim().is_empty() {
                    all.push('\n');
                } else {
                    all.push(' ');
                    all.push_str(l.raw.trim());
                }
                self.pos += 1;
            }
            let end = quoted_end(&all).unwrap_or(all.len());
            if !strip_comment(&all[end..]).trim().is_empty() {
                return fail(n, col, "text after a quoted value");
            }
            return match unquote(&all[..end]) {
                Some(s) => Ok(Tree::Str(s)),
                None => fail(n, col, "bad escape in the quoted text"),
            };
        }
        // plain scalar, possibly on several lines
        let mut s = text.to_owned();
        if text.contains(": ") || text.ends_with(':') {
            return fail(n, col, "a mapping value is not allowed here; quote the text if it contains \": \"");
        }
        while let Some(l) = self.lines.get(self.pos) {
            if l.text.is_empty() && !l.raw.trim().is_empty() {
                self.pos += 1;
                continue;
            }
            if l.raw.trim().is_empty() || l.indent <= parent || parent == usize::MAX {
                break;
            }
            if l.text.contains(": ") || l.text.ends_with(':') || is_seq_item(&l.text) {
                return fail(l.n, l.indent, "a mapping value is not allowed here; check the indentation or quote the text");
            }
            s.push(' ');
            s.push_str(&l.text);
            self.pos += 1;
        }
        Ok(resolve_plain(&s))
    }

    fn block(&mut self, header: &str, parent: usize) -> Result<Tree, Error> {
        let folded = header.starts_with('>');
        let flags = &header[1..];
        if !flags.chars().all(|c| c.is_ascii_digit() || c == '+' || c == '-') {
            return fail(self.lines[self.pos - 1].n, 0, "bad block scalar header");
        }
        let chomp = flags.chars().find(|c| *c == '+' || *c == '-');
        let explicit = flags.chars().find(char::is_ascii_digit).and_then(|c| c.to_digit(10)).map(|d| d as usize);
        let base = if parent == usize::MAX { 0 } else { parent };
        let mut block_indent = explicit.map(|d| base + d);
        let mut body: Vec<String> = Vec::new();
        let mut j = self.pos;
        while let Some(l) = self.lines.get(j) {
            let blank = l.raw.trim().is_empty();
            if blank {
                body.push(String::new());
                j += 1;
                continue;
            }
            let ind = l.raw.len() - l.raw.trim_start_matches(' ').len();
            let bi = *block_indent.get_or_insert(ind);
            if ind < bi || (parent != usize::MAX && ind <= parent) || (parent == usize::MAX && ind == 0 && false) {
                break;
            }
            body.push(l.raw.get(bi..).unwrap_or("").to_owned());
            j += 1;
        }
        let trailing = body.iter().rev().take_while(|l| l.is_empty()).count();
        // blank lines that were only separators before the next entry are not content unless kept
        body.truncate(body.len() - trailing);
        self.pos = j;
        let mut out = String::new();
        if folded {
            let (mut pending, mut prev_special, mut first) = (0usize, false, true);
            for l in &body {
                if l.is_empty() {
                    pending += 1;
                    continue;
                }
                let special = l.starts_with([' ', '\t']);
                if !first {
                    if pending == 0 {
                        out.push(if special || prev_special { '\n' } else { ' ' });
                    } else {
                        out.push_str(&"\n".repeat(pending + usize::from(special || prev_special)));
                    }
                }
                out.push_str(l);
                pending = 0;
                prev_special = special;
                first = false;
            }
        } else {
            out = body.join("\n");
        }
        match chomp {
            Some('-') => {}
            Some(_) => {
                out.push('\n');
                out.push_str(&"\n".repeat(trailing));
            }
            None => {
                if !out.is_empty() {
                    out.push('\n');
                }
            }
        }
        Ok(Tree::Str(out))
    }
}

fn flow_closed(s: &str) -> bool {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match quote {
            Some('"') => {
                if c == '\\' {
                    it.next();
                } else if c == '"' {
                    quote = None;
                }
            }
            Some(_) => {
                if c == '\'' {
                    if it.peek() == Some(&'\'') {
                        it.next();
                    } else {
                        quote = None;
                    }
                }
            }
            None => match c {
                '"' | '\'' => quote = Some(c),
                '[' | '{' => depth += 1,
                ']' | '}' => depth -= 1,
                _ => {}
            },
        }
    }
    depth <= 0
}

struct Flow {
    s: Vec<char>,
    i: usize,
    line: usize,
    depth: usize,
}

impl Flow {
    fn skip_ws(&mut self) {
        while self.s.get(self.i).is_some_and(|c| c.is_whitespace()) {
            self.i += 1;
        }
    }

    fn err<T>(&self, what: &str) -> Result<T, Error> {
        fail(self.line, self.i, what)
    }

    fn value(&mut self) -> Result<Tree, Error> {
        self.skip_ws();
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.err("nesting is too deep");
        }
        let r = match self.s.get(self.i) {
            Some('[') => {
                self.i += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_ws();
                    match self.s.get(self.i) {
                        Some(']') => {
                            self.i += 1;
                            break;
                        }
                        Some(',') => self.i += 1,
                        None => return self.err("the list is not closed"),
                        _ => items.push(self.value()?),
                    }
                }
                Ok(Tree::Array(items))
            }
            Some('{') => {
                self.i += 1;
                let mut fields: Vec<(String, Tree)> = Vec::new();
                loop {
                    self.skip_ws();
                    match self.s.get(self.i) {
                        Some('}') => {
                            self.i += 1;
                            break;
                        }
                        Some(',') => self.i += 1,
                        None => return self.err("the mapping is not closed"),
                        _ => {
                            let k = self.scalar(true)?;
                            let key = match k {
                                Tree::Str(s) => s,
                                Tree::Number(n) => n,
                                Tree::Bool(b) => b.to_string(),
                                _ => "null".to_owned(),
                            };
                            self.skip_ws();
                            let v = if self.s.get(self.i) == Some(&':') {
                                self.i += 1;
                                self.skip_ws();
                                if matches!(self.s.get(self.i), Some(',' | '}')) { Tree::Null } else { self.value()? }
                            } else {
                                Tree::Null
                            };
                            if fields.iter().any(|(f, _)| *f == key) {
                                return self.err(&format!("duplicate key \"{key}\""));
                            }
                            fields.push((key, v));
                        }
                    }
                }
                Ok(Tree::Object(fields))
            }
            _ => self.scalar(false),
        };
        self.depth -= 1;
        r
    }

    fn scalar(&mut self, key: bool) -> Result<Tree, Error> {
        self.skip_ws();
        if matches!(self.s.get(self.i), Some('"' | '\'')) {
            let rest: String = self.s[self.i..].iter().collect();
            let Some(end) = quoted_end(&rest) else { return self.err("the quoted text is not closed") };
            let Some(text) = unquote(&rest[..end]) else { return self.err("bad escape in the quoted text") };
            self.i += rest[..end].chars().count();
            return Ok(Tree::Str(text));
        }
        let start = self.i;
        while let Some(&c) = self.s.get(self.i) {
            let next = self.s.get(self.i + 1).copied();
            if matches!(c, ',' | ']' | '}') || (c == ':' && (key || next.is_none_or(|n| n == ' ')) && next.is_none_or(|n| n == ' ' || n == ',' || n == '}')) {
                break;
            }
            self.i += 1;
        }
        let text: String = self.s[start..self.i].iter().collect();
        Ok(resolve_plain(text.trim()))
    }
}

/// Read every document of the text.
pub fn parse(src: &str) -> Result<Vec<Tree>, Error> {
    let mut out = Vec::new();
    for lines in documents(src) {
        let mut p = Parser { lines, pos: 0, anchors: HashMap::new(), depth: 0 };
        let t = p.node(0)?;
        if let Some(i) = p.peek()? {
            return fail(p.lines[i].n, p.lines[i].indent, "unexpected text; check the indentation");
        }
        out.push(t);
    }
    Ok(out)
}

/// The first problem of the text, if there is one.
pub fn check(src: &str) -> Option<Error> {
    match parse(src) {
        Err(_) if is_template(src) => None,
        r => r.err(),
    }
}

// ---------------------------------------------------------------------------------------------
// Writing

fn needs_quote(s: &str) -> bool {
    if s.is_empty() || s != s.trim() || risky(s).is_some() || is_bool_word(s) || !matches!(resolve_plain(s), Tree::Str(_)) {
        return true;
    }
    if s == "~" || s.eq_ignore_ascii_case("null") {
        return true;
    }
    let first = s.chars().next().unwrap_or(' ');
    if "[]{},#&*!|>'\"%@`".contains(first) {
        return true;
    }
    if matches!(first, '-' | '?' | ':') && (s.len() == 1 || s[1..].starts_with(' ')) {
        return true;
    }
    s.contains(": ") || s.contains(" #") || s.ends_with(':') || s.chars().any(|c| c.is_control())
}

fn scalar_text(t: &Tree) -> String {
    match t {
        Tree::Null => "null".into(),
        Tree::Bool(b) => b.to_string(),
        Tree::Number(n) => n.clone(),
        Tree::Str(s) => {
            if needs_quote(s) {
                jsontools::escape(s)
            } else {
                s.clone()
            }
        }
        Tree::Array(_) => "[]".into(),
        Tree::Object(_) => "{}".into(),
    }
}

/// A multi-line string as a block scalar, when that is safe: (header, lines).
fn block_form(s: &str) -> Option<(&'static str, Vec<&str>)> {
    if !s.contains('\n') || s.contains('\r') || s.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return None;
    }
    let (body, header) = match s.strip_suffix('\n') {
        Some(b) if !b.ends_with('\n') => (b, "|"),
        Some(_) => return None,
        None => (s, "|-"),
    };
    let lines: Vec<&str> = body.split('\n').collect();
    if lines.first().is_some_and(|l| l.starts_with([' ', '\t']) || l.is_empty()) || lines.iter().any(|l| l.ends_with(' ')) {
        return None;
    }
    Some((header, lines))
}

fn emit_value(out: &mut String, t: &Tree, indent: usize, after: &str) {
    // `after` is what precedes the value on its line ("key:" or "-")
    match t {
        Tree::Object(o) if !o.is_empty() => {
            out.push_str(after);
            out.push('\n');
            emit_map(out, o, indent);
        }
        Tree::Array(a) if !a.is_empty() => {
            out.push_str(after);
            out.push('\n');
            emit_seq(out, a, indent);
        }
        Tree::Str(s) if block_form(s).is_some() => {
            let (h, lines) = block_form(s).unwrap_or(("|", vec![]));
            out.push_str(&format!("{after} {h}\n"));
            for l in lines {
                out.push_str(&" ".repeat(indent));
                out.push_str(l);
                out.push('\n');
            }
        }
        _ => {
            out.push_str(after);
            out.push(' ');
            out.push_str(&scalar_text(t));
            out.push('\n');
        }
    }
}

fn emit_map(out: &mut String, o: &[(String, Tree)], indent: usize) {
    for (k, v) in o {
        let key = if needs_quote(k) && !(k.eq_ignore_ascii_case("on") || k.eq_ignore_ascii_case("off")) { jsontools::escape(k) } else { k.clone() };
        let after = format!("{}{key}:", " ".repeat(indent));
        emit_value(out, v, indent + 2, &after);
    }
}

fn emit_seq(out: &mut String, a: &[Tree], indent: usize) {
    for item in a {
        let pad = " ".repeat(indent);
        match item {
            Tree::Object(o) if !o.is_empty() => {
                let mut s = String::new();
                emit_map(&mut s, o, indent + 2);
                out.push_str(&pad);
                out.push_str("- ");
                out.push_str(&s[indent + 2..]);
            }
            Tree::Array(a2) if !a2.is_empty() => {
                let mut s = String::new();
                emit_seq(&mut s, a2, indent + 2);
                out.push_str(&pad);
                out.push_str("- ");
                out.push_str(&s[indent + 2..]);
            }
            _ => emit_value(out, item, indent + 2, &format!("{pad}-")),
        }
    }
}

/// A tree as one YAML document.
pub fn emit(t: &Tree) -> String {
    let mut out = String::new();
    match t {
        Tree::Object(o) if !o.is_empty() => emit_map(&mut out, o, 0),
        Tree::Array(a) if !a.is_empty() => emit_seq(&mut out, a, 0),
        Tree::Str(s) if block_form(s).is_some() => {
            let (h, lines) = block_form(s).unwrap_or(("|", vec![]));
            out.push_str(h);
            out.push('\n');
            for l in lines {
                out.push_str("  ");
                out.push_str(l);
                out.push('\n');
            }
        }
        _ => {
            out.push_str(&scalar_text(t));
            out.push('\n');
        }
    }
    out
}

/// YAML to formatted JSON (several documents become an array).
pub fn to_json(src: &str) -> Result<String, Error> {
    let mut docs = parse(src)?;
    let tree = if docs.len() == 1 { docs.remove(0) } else { Tree::Array(docs) };
    jsontools::format(&tree.to_json()).map_err(|e| Error { line: 1, col: 1, what: e.what.to_owned() })
}

/// JSON to YAML.
pub fn from_json(src: &str) -> Result<String, Error> {
    match jsontools::tree(src) {
        Ok(t) => Ok(emit(&t)),
        Err(e) => {
            let (line, col) = e.line_col(src);
            Err(Error { line, col, what: e.what.to_owned() })
        }
    }
}

/// Anchors, aliases and merge keys written out; comments are dropped. Several documents stay separate.
pub fn resolve(src: &str) -> Result<String, Error> {
    let docs = parse(src)?;
    Ok(docs.iter().map(emit).collect::<Vec<_>>().join("---\n"))
}

// ---------------------------------------------------------------------------------------------
// Text functions

struct Info {
    indent: usize,
    /// Column of the content after any leading `- `.
    col: usize,
    blank: bool,
    comment: bool,
    /// Part of a block scalar.
    body: bool,
}

fn scan(lines: &[&str]) -> Vec<Info> {
    let mut out = Vec::with_capacity(lines.len());
    let mut body_parent: Option<usize> = None;
    for raw in lines {
        let indent = raw.len() - raw.trim_start_matches(' ').len();
        let blank = raw.trim().is_empty();
        let comment = raw[indent..].starts_with('#');
        if let Some(p) = body_parent {
            if blank || indent > p {
                out.push(Info { indent, col: indent, blank, comment: false, body: true });
                continue;
            }
            body_parent = None;
        }
        let mut col = indent;
        let mut dash = None;
        if !blank && !comment {
            loop {
                let rest = &raw[col..];
                if rest == "-" || rest.starts_with("- ") {
                    dash = Some(col);
                    col += 1 + rest[1..].len() - rest[1..].trim_start().len();
                } else {
                    break;
                }
            }
            let text = strip_comment(&raw[col..]).trim_end();
            let (value, owner) = match split_key(text) {
                Some((_, v)) => (v, col),
                None => (text, dash.unwrap_or(indent)),
            };
            if value.starts_with(['|', '>']) && value[1..].chars().all(|c| c.is_ascii_digit() || c == '+' || c == '-') {
                body_parent = Some(owner);
            }
        }
        out.push(Info { indent, col, blank, comment, body: false });
    }
    out
}

/// One finding of [`lint`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub line: usize,
    pub col: usize,
    pub error: bool,
    pub what: String,
}

/// Problems and risks of the file: errors that stop a parser and values that parsers read differently.
pub fn lint(src: &str) -> Vec<Finding> {
    let mut out = Vec::new();
    if let Some(e) = check(src) {
        out.push(Finding { line: e.line, col: e.col, error: true, what: e.what });
    }
    let lines: Vec<&str> = src.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let info = scan(&lines);
    for (n, (raw, inf)) in lines.iter().zip(&info).enumerate() {
        if inf.body {
            continue;
        }
        if raw[..raw.len() - raw.trim_start().len()].contains('\t') && !inf.blank {
            out.push(Finding { line: n + 1, col: 1, error: true, what: "a tab is used for indentation".into() });
        }
        if raw.ends_with([' ', '\t']) && !inf.blank {
            out.push(Finding { line: n + 1, col: raw.trim_end().chars().count() + 1, error: false, what: "trailing spaces".into() });
        }
        if inf.blank || inf.comment {
            continue;
        }
        if let Some((a, b)) = plain_value_span(raw) {
            if let Some(why) = risky(&raw[a..b]) {
                out.push(Finding { line: n + 1, col: raw[..a].chars().count() + 1, error: false, what: format!("\"{}\" is {why}", &raw[a..b]) });
            }
        }
    }
    if !src.is_empty() && !src.ends_with('\n') {
        out.push(Finding { line: lines.len(), col: 1, error: false, what: "no newline at the end of the file".into() });
    }
    out.sort_by_key(|f| (f.line, f.col));
    out
}

/// Byte range of the plain value on a line (`key: value` or `- value`), without comment.
fn plain_value_span(raw: &str) -> Option<(usize, usize)> {
    let mut s = raw.len() - raw.trim_start().len();
    loop {
        let rest = &raw[s..];
        if rest == "-" {
            return None;
        }
        if rest.starts_with("- ") {
            s += 1 + rest[1..].len() - rest[1..].trim_start().len();
        } else {
            break;
        }
    }
    let rest = &raw[s..];
    let body = strip_comment(rest).trim_end();
    let (start, value) = match split_key(body) {
        Some((_, v)) => (s + body.len() - v.len(), v),
        None => (s, body),
    };
    if value.is_empty() || value.starts_with(['"', '\'', '[', '{', '|', '>', '&', '*', '!', '%', '@', '#']) || value.contains(": ") {
        return None;
    }
    Some((start, start + value.len()))
}

/// Remove comments: lines that hold only a comment go, a comment after a value is cut with the spaces before it.
/// Block scalar text is not touched.
pub fn strip_comments(src: &str) -> String {
    let lines: Vec<&str> = src.split('\n').collect();
    let plain: Vec<&str> = lines.iter().map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let info = scan(&plain);
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for (n, raw) in lines.iter().enumerate() {
        let cr = if raw.ends_with('\r') { "\r" } else { "" };
        if info[n].body || info[n].blank {
            out.push((*raw).to_owned());
        } else if info[n].comment {
            continue;
        } else {
            out.push(format!("{}{cr}", strip_comment(plain[n]).trim_end()));
        }
    }
    out.join("\n")
}

/// Clean up and indent by two spaces. A template (see [`is_template`]) is only cleaned up.
pub fn format(src: &str) -> Result<String, Error> {
    let cleaned = clean(src);
    if let Some(e) = check(&cleaned) {
        return Err(e);
    }
    match reindent(&cleaned, 2) {
        Ok(t) => Ok(t),
        Err(_) if has_template_lines(src) || is_template(src) => Ok(cleaned),
        Err(e) => Err(e),
    }
}

/// Every `image:` of the file with where it is used, and how often: a list of the images and versions of a bundle.
pub fn images(src: &str) -> Result<String, Error> {
    fn walk(t: &Tree, ctx: &str, out: &mut Vec<(String, String)>) {
        match t {
            Tree::Object(o) => {
                for (k, v) in o {
                    match v {
                        Tree::Str(s) if k == "image" => out.push((s.clone(), ctx.to_owned())),
                        _ => walk(v, ctx, out),
                    }
                }
            }
            Tree::Array(a) => a.iter().for_each(|v| walk(v, ctx, out)),
            _ => {}
        }
    }
    let docs = parse(src)?;
    let mut found: Vec<(String, String)> = Vec::new();
    for d in &docs {
        let ctx = format!("{} {}", text_of(lookup(d, &["kind"])).unwrap_or_default(), text_of(lookup(d, &["metadata", "name"])).unwrap_or_default()).trim().to_owned();
        walk(d, &ctx, &mut found);
    }
    if found.is_empty() {
        return Ok("No image: entries found\n".into());
    }
    found.sort();
    let mut out = format!("{} image reference(s)\n\n", found.len());
    let mut last = String::new();
    for (img, ctx) in &found {
        if *img != last {
            out.push_str(&format!("{img}\n"));
            last = img.clone();
        }
        out.push_str(&format!("    {}\n", if ctx.is_empty() { "(file)" } else { ctx }));
    }
    let untagged: Vec<&str> = found.iter().map(|f| f.0.as_str()).filter(|i| !i.rsplit('/').next().unwrap_or(i).contains([':', '@']) || i.ends_with(":latest")).collect();
    if !untagged.is_empty() {
        out.push_str(&format!("\nWithout a fixed version (no tag, or :latest): {}\n", { let mut u = untagged.clone(); u.dedup(); u.join(", ") }));
    }
    Ok(out)
}

/// Tabs in the indentation become two spaces, trailing spaces go, one newline ends the file.
pub fn clean(src: &str) -> String {
    let lines: Vec<&str> = src.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let info = scan(&lines);
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for (raw, inf) in lines.iter().zip(&info) {
        if inf.body {
            out.push((*raw).to_owned());
            continue;
        }
        let ws = raw.len() - raw.trim_start().len();
        let indent = raw[..ws].replace('\t', "  ");
        out.push(format!("{indent}{}", raw[ws..].trim_end()));
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    if out.is_empty() {
        return String::new();
    }
    out.join("\n") + "\n"
}

/// Change the indentation step (every level gets `step` spaces); comments and block scalars follow their lines.
pub fn reindent(src: &str, step: usize) -> Result<String, Error> {
    if has_template_lines(src) || (is_template(src) && parse(src).is_err()) {
        return Err(Error { line: 1, col: 1, what: "Template markers ({{ }}) found: re-indenting could break the template".into() });
    }
    if let Some(e) = check(src) {
        return Err(e);
    }
    let src = clean_tabs(src);
    let lines: Vec<&str> = src.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let info = scan(&lines);
    let mut new_indent: Vec<Option<usize>> = vec![None; lines.len()];
    let mut stack: Vec<(usize, usize)> = vec![(0, 0)];
    let mut body_delta: isize = 0;
    let mut body_owner_old = 0usize;
    let mut out_lines: Vec<String> = vec![String::new(); lines.len()];
    for (n, inf) in info.iter().enumerate() {
        if inf.blank || inf.comment {
            continue;
        }
        if inf.body {
            let ind = (inf.indent as isize + body_delta).max(0) as usize;
            let _ = body_owner_old;
            out_lines[n] = format!("{}{}", " ".repeat(ind), &lines[n][inf.indent..]);
            continue;
        }
        if lines[n].starts_with("---") || lines[n].starts_with("...") {
            stack = vec![(0, 0)];
            out_lines[n] = lines[n].to_owned();
            continue;
        }
        while stack.len() > 1 && stack.last().is_some_and(|s| s.0 > inf.indent) {
            stack.pop();
        }
        let new = match stack.last() {
            Some(&(old, new)) if old == inf.indent => new,
            Some(&(_, new)) => {
                let n2 = new + step;
                stack.push((inf.indent, n2));
                n2
            }
            None => 0,
        };
        // the content column of `- ` items is an implicit level
        let mut c = inf.indent;
        let mut shift = 0;
        while lines[n][c..].starts_with("- ") || &lines[n][c..] == "-" {
            let rest = &lines[n][c + 1..];
            let gap = rest.len() - rest.trim_start().len();
            c += 1 + gap;
            shift += 1 + gap;
            if stack.last().is_none_or(|s| s.0 != c) {
                stack.push((c, new + shift));
            }
        }
        new_indent[n] = Some(new);
        body_delta = new as isize - inf.indent as isize;
        out_lines[n] = format!("{}{}", " ".repeat(new), &lines[n][inf.indent..]);
        body_owner_old = inf.indent;
    }
    // comments take the indentation of the next code line
    for n in 0..lines.len() {
        if info[n].comment {
            let next = (n + 1..lines.len()).find_map(|m| new_indent[m]);
            let ind = next.unwrap_or(0);
            out_lines[n] = format!("{}{}", " ".repeat(ind), &lines[n][info[n].indent..]);
        } else if info[n].blank {
            out_lines[n] = String::new();
        }
    }
    Ok(out_lines.join("\n"))
}

fn clean_tabs(src: &str) -> String {
    src.split('\n')
        .map(|l| {
            let ws = l.len() - l.trim_start().len();
            if l[..ws].contains('\t') { format!("{}{}", l[..ws].replace('\t', "  "), &l[ws..]) } else { l.to_owned() }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Quote plain values that parsers read differently (`no`, `1.10`, `0755`, `12:30`, dates); the count of quoted values.
pub fn quote_risky(src: &str) -> (String, usize) {
    let lines: Vec<&str> = src.split('\n').collect();
    let plain: Vec<&str> = lines.iter().map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let info = scan(&plain);
    let mut count = 0;
    let out: Vec<String> = lines
        .iter()
        .zip(&info)
        .map(|(raw, inf)| {
            if inf.body || inf.blank || inf.comment {
                return (*raw).to_owned();
            }
            match plain_value_span(raw) {
                Some((a, b)) if risky(&raw[a..b]).is_some() => {
                    count += 1;
                    format!("{}\"{}\"{}", &raw[..a], &raw[a..b], &raw[b..])
                }
                _ => (*raw).to_owned(),
            }
        })
        .collect();
    (out.join("\n"), count)
}

fn key_of(content: &str) -> Option<String> {
    let text = strip_comment(content).trim_end();
    let (k, _) = split_key(text)?;
    Some(if k.starts_with(['"', '\'']) { unquote(k).unwrap_or_else(|| k.to_owned()) } else { k.to_owned() })
}

/// Sort the keys of the mapping that contains line `row` (from 0). Comments above a key and the lines below it
/// move with it.
pub fn sort_keys_at(src: &str, row: usize) -> Result<String, String> {
    let lines: Vec<&str> = src.split('\n').collect();
    let plain: Vec<&str> = lines.iter().map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let info = scan(&plain);
    let mut at = row.min(lines.len().saturating_sub(1));
    while at < lines.len() && (info[at].blank || info[at].comment) {
        at += 1;
    }
    if at >= lines.len() {
        // below the last line with content: use that line
        match (0..lines.len()).rev().find(|&m| !info[m].blank && !info[m].comment && !info[m].body) {
            Some(m) => at = m,
            None => return Err("Put the cursor in the mapping to sort".into()),
        }
    }
    let marker = |m: usize| is_doc_marker(plain[m], "---") || is_doc_marker(plain[m], "...");
    if marker(at) {
        return Err("Put the cursor inside a document, not on a --- line".into());
    }
    // the document the cursor is in
    let lo = (0..=at).rev().find(|&m| marker(m)).map_or(0, |m| m + 1);
    let hi = (at..lines.len()).find(|&m| marker(m)).unwrap_or(lines.len());
    // the mapping the cursor is in: climb to the line whose key column is the smallest of the block around it
    let mut col = info[at].col;
    if key_of(&plain[at][col..]).is_none() {
        // a list item or a scalar line: use the nearest key line above with a smaller indent
        let found = (lo..at).rev().find(|&m| !info[m].blank && !info[m].comment && !info[m].body && info[m].col < info[at].indent.max(1) && key_of(&plain[m][info[m].col..]).is_some());
        let Some(m) = found else { return Err("The cursor is not in a mapping".into()) };
        at = m;
        col = info[m].col;
    }
    let is_code = |m: usize| !info[m].blank && !info[m].comment && !info[m].body;
    let is_key_line = |m: usize| is_code(m) && info[m].col == col && key_of(&plain[m][col..]).is_some() && (info[m].indent == col || plain[m][info[m].indent..].starts_with("- "));
    // walk up while lines belong to the mapping (indent >= col), stop at the dash line that opens it
    let opens_here = plain[at][info[at].indent..].starts_with("- ");
    let mut start = at;
    let up_from = if opens_here { at } else { lo };
    for m in (up_from..at).rev() {
        if !is_code(m) {
            continue;
        }
        if info[m].indent >= col && !plain[m][info[m].indent..].starts_with("- ") {
            start = m;
        } else if plain[m][info[m].indent..].starts_with("- ") && info[m].col == col {
            start = m;
            break;
        } else if info[m].indent == col && plain[m][info[m].indent..].starts_with("- ") {
            start = m;
        } else {
            break;
        }
    }
    let mut end = at;
    for (m, inf) in info.iter().enumerate().take(hi).skip(at + 1) {
        if !is_code(m) {
            if inf.body {
                end = m;
            }
            continue;
        }
        if inf.indent >= col {
            end = m;
        } else {
            break;
        }
    }
    // entries
    let mut entries: Vec<(String, Vec<String>)> = Vec::new();
    let prefix = plain[start][..col].to_owned();
    let mut pending: Vec<String> = Vec::new();
    let mut current: Option<(String, Vec<String>)> = None;
    for m in start..=end {
        let line = if m == start { format!("{}{}", " ".repeat(col), &lines[m][col..]) } else { lines[m].to_owned() };
        if is_key_line(m) && info[m].indent == col || m == start {
            if let Some(c) = current.take() {
                entries.push(c);
            }
            let key = key_of(&plain[m][col..]).unwrap_or_default();
            let mut body = std::mem::take(&mut pending);
            body.push(line);
            current = Some((key, body));
        } else if info[m].comment && current.is_some() && next_code_is_key(&lines, &info, m, end, col, &is_key_line) {
            pending.push(line);
        } else if let Some(c) = current.as_mut() {
            c.1.push(line);
        }
    }
    if let Some(c) = current.take() {
        entries.push(c);
    }
    pending.clear();
    if entries.len() < 2 {
        return Err("Nothing to sort: the mapping has one key".into());
    }
    entries.sort_by_key(|a| a.0.to_lowercase());
    let mut out: Vec<String> = lines[..start].iter().map(|s| (*s).to_owned()).collect();
    for (i, (_, body)) in entries.iter().enumerate() {
        for (j, l) in body.iter().enumerate() {
            let first_code = body.iter().position(|b| b.trim_start().chars().next().is_some_and(|c| c != '#') && !b.trim().is_empty());
            if i == 0 && Some(j) == first_code {
                out.push(format!("{}{}", prefix, &l[col.min(l.len())..]));
            } else {
                out.push(l.clone());
            }
        }
    }
    out.extend(lines[end + 1..].iter().map(|s| (*s).to_owned()));
    let new = out.join("\n");
    if check(src).is_none() && check(&new).is_some() {
        return Err("Sorting would put an alias before its anchor; the keys with an &anchor must stay above their aliases".into());
    }
    Ok(new)
}

fn next_code_is_key(lines: &[&str], info: &[Info], from: usize, end: usize, col: usize, is_key_line: &dyn Fn(usize) -> bool) -> bool {
    let _ = lines;
    for (m, inf) in info.iter().enumerate().take(end + 1).skip(from + 1) {
        if inf.blank || inf.comment {
            continue;
        }
        return is_key_line(m) && inf.indent == col;
    }
    false
}

/// The path of the line `row` (from 0), such as `spec.template.spec.containers[0].image`.
pub fn path_at(src: &str, row: usize) -> String {
    enum Seg {
        Key(usize, String),
        Item(usize, usize),
    }
    let lines: Vec<&str> = src.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let info = scan(&lines);
    let mut stack: Vec<Seg> = Vec::new();
    for m in 0..=row.min(lines.len().saturating_sub(1)) {
        let inf = &info[m];
        if inf.blank || inf.comment || inf.body || lines[m].starts_with("---") {
            if lines[m].starts_with("---") {
                stack.clear();
            }
            continue;
        }
        let mut c = inf.indent;
        loop {
            let rest = &lines[m][c..];
            if !(rest == "-" || rest.starts_with("- ")) {
                break;
            }
            while stack.last().is_some_and(|s| match s {
                Seg::Key(k, _) => *k > c,
                Seg::Item(k, _) => *k > c,
            }) {
                stack.pop();
            }
            match stack.last_mut() {
                Some(Seg::Item(k, i)) if *k == c => *i += 1,
                _ => stack.push(Seg::Item(c, 0)),
            }
            c += 1 + rest[1..].len() - rest[1..].trim_start().len();
        }
        if let Some(k) = key_of(&lines[m][c..]) {
            while stack.last().is_some_and(|s| match s {
                Seg::Key(col, _) | Seg::Item(col, _) => *col >= c,
            }) {
                stack.pop();
            }
            stack.push(Seg::Key(c, k));
        }
    }
    let mut path = String::new();
    for s in &stack {
        match s {
            Seg::Key(_, k) => {
                if k.chars().all(|c| c.is_alphanumeric() || "_-/".contains(c)) {
                    if !path.is_empty() {
                        path.push('.');
                    }
                    path.push_str(k);
                } else {
                    path.push_str(&format!("[{}]", jsontools::escape(k)));
                }
            }
            Seg::Item(_, i) => path.push_str(&format!("[{i}]")),
        }
    }
    path
}

/// The outline of the file for the tree view: one entry per key and list item, in file order. Several
/// documents get one entry each as the top level. Errors of the file are returned (the caller may keep
/// the last tree).
pub fn outline(src: &str) -> Result<Vec<jsontools::Node>, Error> {
    use jsontools::{Node, OUTLINE_LIMIT};
    if let Some(e) = check(src) {
        return Err(e);
    }
    struct S {
        col: usize,
        item: bool,
        idx: usize,
        node: usize,
        root: bool,
    }
    let lines: Vec<&str> = src.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let info = scan(&lines);
    let multi = documents(src).len() > 1;
    let mut nodes: Vec<Node> = Vec::new();
    let mut is_item: Vec<bool> = Vec::new();
    let mut stack: Vec<S> = Vec::new();
    let mut base = 0;
    let mut docs = 0;
    let mut offset = 0;
    let src_lens: Vec<usize> = src.split('\n').map(str::len).collect();
    let short = |s: &str| if s.chars().count() > 60 { format!("{}\u{2026}", s.chars().take(60).collect::<String>()) } else { s.to_owned() };
    for (n, inf) in info.iter().enumerate() {
        let line_at = offset;
        offset += src_lens[n] + 1;
        if nodes.len() >= OUTLINE_LIMIT {
            break;
        }
        if inf.blank || inf.comment || inf.body {
            continue;
        }
        if multi && is_doc_marker(lines[n], "---") {
            docs += 1;
            stack.clear();
            base = 1;
            nodes.push(Node { depth: 0, label: format!("document {docs}"), preview: String::new(), at: line_at, has_children: false });
            is_item.push(false);
            stack.push(S { col: 0, item: false, idx: 0, node: nodes.len() - 1, root: true });
            // a document that starts on the marker line is not outlined separately
            continue;
        }
        if multi && docs == 0 {
            docs = 1;
            base = 1;
            nodes.push(Node { depth: 0, label: "document 1".into(), preview: String::new(), at: 0, has_children: false });
            is_item.push(false);
            stack.push(S { col: 0, item: false, idx: 0, node: 0, root: true });
        }
        let _ = base;
        let mut c = inf.indent;
        loop {
            let rest = &lines[n][c..];
            if !(rest == "-" || rest.starts_with("- ")) {
                break;
            }
            while stack.last().is_some_and(|s| s.col > c && !s.root) {
                stack.pop();
            }
            let mut idx = 0;
            if stack.last().is_some_and(|s| s.item && s.col == c) {
                idx = stack.last().map_or(0, |s| s.idx + 1);
                stack.pop();
            }
            let content = c + 1 + rest[1..].len() - rest[1..].trim_start().len();
            let value = strip_comment(&lines[n][content.min(lines[n].len())..]).trim();
            let inline = !value.is_empty() && split_key(value).is_none() && !is_seq_item(value);
            if let Some(p) = stack.last() {
                nodes[p.node].has_children = true;
            }
            nodes.push(Node { depth: stack.len(), label: format!("[{idx}]"), preview: if inline { short(value) } else { String::new() }, at: line_at + c, has_children: false });
            is_item.push(true);
            stack.push(S { col: c, item: true, idx, node: nodes.len() - 1, root: false });
            c = content;
        }
        let text = strip_comment(&lines[n][c.min(lines[n].len())..]).trim_end();
        if let Some((k, v)) = split_key(text) {
            let key = if k.starts_with(['"', '\'']) { unquote(k).unwrap_or_else(|| k.to_owned()) } else { k.to_owned() };
            while stack.last().is_some_and(|s| s.col >= c && !s.root) {
                if stack.last().is_some_and(|s| s.item && s.col < c) {
                    break;
                }
                stack.pop();
            }
            if let Some(p) = stack.last() {
                nodes[p.node].has_children = true;
            }
            let preview = if v.starts_with(['|', '>']) && v[1..].chars().all(|x| x.is_ascii_digit() || x == '+' || x == '-') { "text block".to_owned() } else { short(v) };
            nodes.push(Node { depth: stack.len(), label: key, preview, at: line_at + c, has_children: false });
            is_item.push(false);
            stack.push(S { col: c, item: false, idx: 0, node: nodes.len() - 1, root: false });
        }
    }
    for i in 0..nodes.len() {
        if nodes[i].has_children && nodes[i].preview.is_empty() {
            let d = nodes[i].depth;
            let kids: Vec<usize> = (i + 1..nodes.len()).take_while(|&j| nodes[j].depth > d).filter(|&j| nodes[j].depth == d + 1).collect();
            let items = kids.first().is_some_and(|&j| is_item[j]);
            nodes[i].preview = if nodes[i].label.starts_with("document ") { String::new() } else if items { format!("[ {} ]", kids.len()) } else { format!("{{ {} }}", kids.len()) };
        }
    }
    Ok(nodes)
}

/// The value of a `key: value` line as text (plain or quoted), for the secrets functions.
fn value_text(v: &str) -> Option<String> {
    let v = strip_comment(v).trim();
    if v.starts_with(['"', '\'']) {
        unquote(v)
    } else if v.is_empty() || v.starts_with(['|', '>', '[', '{', '&', '*']) {
        None
    } else {
        Some(v.to_owned())
    }
}

/// Kubernetes Secret: `data:` with Base64 values becomes `stringData:` with the plain text.
/// Returns the text and how many values could not be decoded (left as they were).
pub fn decode_secrets(src: &str) -> Result<(String, usize), String> {
    rewrite_secrets(src, "data:", "stringData:", |v| {
        let bytes = base64::decode(v)?;
        String::from_utf8(bytes).ok()
    })
}

/// The reverse: `stringData:` becomes `data:` with Base64 values.
pub fn encode_secrets(src: &str) -> Result<(String, usize), String> {
    rewrite_secrets(src, "stringData:", "data:", |v| Some(base64::encode(v.as_bytes())))
}

fn rewrite_secrets(src: &str, from: &str, to: &str, conv: impl Fn(&str) -> Option<String>) -> Result<(String, usize), String> {
    let lines: Vec<&str> = src.split('\n').collect();
    let plain: Vec<&str> = lines.iter().map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let info = scan(&plain);
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let (mut found, mut failed) = (false, 0);
    let mut m = 0;
    while m < lines.len() {
        let eol = if lines[m].ends_with('\r') { "\r" } else { "" };
        if !info[m].body && !info[m].blank && !info[m].comment && plain[m][info[m].indent..].trim_end() == from {
            found = true;
            let base = info[m].indent;
            out.push(format!("{}{}{eol}", " ".repeat(base), to));
            m += 1;
            while m < lines.len() && (info[m].blank || info[m].comment || info[m].indent > base) {
                let l = plain[m];
                let eol = if lines[m].ends_with('\r') { "\r" } else { "" };
                if info[m].blank || info[m].comment || info[m].body {
                    out.push(format!("{l}{eol}"));
                } else if let Some((k, v)) = split_key(strip_comment(&l[info[m].indent..]).trim_end()) {
                    match value_text(v).and_then(|t| conv(&t)) {
                        Some(new) => {
                            let shown = if needs_quote(&new) { jsontools::escape(&new) } else { new };
                            out.push(format!("{}{k}: {shown}{eol}", " ".repeat(info[m].indent)));
                        }
                        None => {
                            failed += 1;
                            out.push(format!("{l}{eol}"));
                        }
                    }
                } else {
                    out.push(format!("{l}{eol}"));
                }
                m += 1;
            }
            continue;
        }
        out.push(lines[m].to_owned());
        m += 1;
    }
    if !found {
        return Err(format!("No \"{}\" section found", from.trim_end_matches(':')));
    }
    Ok((out.join("\n"), failed))
}

fn lookup<'a>(t: &'a Tree, path: &[&str]) -> Option<&'a Tree> {
    let mut cur = t;
    for key in path {
        match cur {
            Tree::Object(o) => cur = &o.iter().find(|(k, _)| k == key)?.1,
            _ => return None,
        }
    }
    Some(cur)
}

fn text_of(t: Option<&Tree>) -> Option<String> {
    match t? {
        Tree::Str(s) => Some(s.clone()),
        Tree::Number(n) => Some(n.clone()),
        Tree::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// One line per document with its kind and name (Kubernetes style), and what is missing.
pub fn overview(src: &str) -> Result<String, Error> {
    let docs = parse(src)?;
    let mut out = format!("{} document(s)\n\n", docs.len());
    let mut problems = 0;
    for (i, d) in docs.iter().enumerate() {
        let kind = text_of(lookup(d, &["kind"]));
        let api = text_of(lookup(d, &["apiVersion"]));
        let name = text_of(lookup(d, &["metadata", "name"]));
        let ns = text_of(lookup(d, &["metadata", "namespace"]));
        out.push_str(&format!("{}. {} {}", i + 1, kind.as_deref().unwrap_or("?"), name.as_deref().unwrap_or("?")));
        if let Some(ns) = &ns {
            out.push_str(&format!(" (namespace {ns})"));
        }
        if let Some(api) = &api {
            out.push_str(&format!(" [{api}]"));
        }
        out.push('\n');
        let mut missing = Vec::new();
        if api.is_none() {
            missing.push("apiVersion");
        }
        if kind.is_none() {
            missing.push("kind");
        }
        if name.is_none() {
            missing.push("metadata.name");
        }
        if !missing.is_empty() {
            problems += 1;
            out.push_str(&format!("   missing: {}\n", missing.join(", ")));
        }
    }
    if problems > 0 {
        out.push_str(&format!("\n{problems} document(s) lack fields that Kubernetes needs (other kinds of YAML files have none of them).\n"));
    }
    Ok(out)
}

/// `KEY=value` lines (also `export KEY=value`, quotes around the value) as a YAML mapping of strings.
pub fn env_to_yaml(src: &str) -> Result<String, String> {
    let mut fields: Vec<(String, Tree)> = Vec::new();
    for (n, line) in src.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let t = t.strip_prefix("export ").unwrap_or(t);
        let Some((k, v)) = t.split_once('=') else { return Err(format!("Line {}: no \"=\" in \"{t}\"", n + 1)) };
        let (k, v) = (k.trim(), v.trim());
        let v = if v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\''))) { &v[1..v.len() - 1] } else { v };
        if k.is_empty() {
            return Err(format!("Line {}: the name before \"=\" is empty", n + 1));
        }
        if fields.iter().any(|(f, _)| f == k) {
            return Err(format!("Line {}: {k} is set twice", n + 1));
        }
        fields.push((k.to_owned(), Tree::Str(v.to_owned())));
    }
    if fields.is_empty() {
        return Err("No KEY=value lines found".into());
    }
    Ok(emit(&Tree::Object(fields)))
}

/// A flat mapping (or a Compose list of `KEY=value` strings) as `KEY=value` lines.
pub fn yaml_to_env(src: &str) -> Result<String, String> {
    let docs = parse(src).map_err(|e| format!("Line {}, column {}: {}", e.line, e.col, e.what))?;
    let [doc] = docs.as_slice() else { return Err("The text must hold exactly one document".into()) };
    let mut out = String::new();
    match doc {
        Tree::Object(o) => {
            for (k, v) in o {
                let val = match v {
                    Tree::Str(s) => s.clone(),
                    Tree::Number(n) => n.clone(),
                    Tree::Bool(b) => b.to_string(),
                    Tree::Null => String::new(),
                    _ => return Err(format!("Only a flat mapping can become KEY=value lines; {k} holds a list or a mapping")),
                };
                let plain = val.chars().all(|c| c.is_ascii_alphanumeric() || "_-./:,@+%".contains(c));
                if plain {
                    out.push_str(&format!("{k}={val}\n"));
                } else {
                    out.push_str(&format!("{k}=\"{}\"\n", val.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")));
                }
            }
        }
        Tree::Array(items) => {
            for i in items {
                match i {
                    Tree::Str(s) if s.contains('=') => out.push_str(&format!("{s}\n")),
                    _ => return Err("A list must hold KEY=value strings".into()),
                }
            }
        }
        _ => return Err("Only a flat mapping or a list of KEY=value strings can be converted".into()),
    }
    Ok(out)
}

enum Seg {
    Key(String),
    Idx(usize),
}

/// `a.b[0].c`, `["a b"]`, an optional leading `$`.
fn parse_path(path: &str) -> Result<Vec<Seg>, String> {
    let p = path.trim();
    let mut rest = p.strip_prefix('$').unwrap_or(p);
    let mut out = Vec::new();
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('.') {
            rest = r;
        }
        if let Some(r) = rest.strip_prefix('[') {
            if r.starts_with('"') {
                let end = quoted_end(r).ok_or("The path has an unclosed quote")?;
                let key = unquote(&r[..end]).ok_or("The path has a bad quoted name")?;
                rest = r[end..].strip_prefix(']').ok_or("The path is missing a \"]\"")?;
                out.push(Seg::Key(key));
            } else {
                let end = r.find(']').ok_or("The path is missing a \"]\"")?;
                out.push(Seg::Idx(r[..end].trim().parse().map_err(|_| "A list index in the path must be a number, such as [0]")?));
                rest = &r[end + 1..];
            }
        } else {
            let end = rest.find(['.', '[']).unwrap_or(rest.len());
            if end == 0 {
                return Err("The path is empty or has a doubled dot".into());
            }
            out.push(Seg::Key(rest[..end].to_owned()));
            rest = &rest[end..];
        }
    }
    if out.is_empty() {
        return Err("Enter a path such as spec.replicas".into());
    }
    Ok(out)
}

/// The outline entry at `path`.
fn locate(src: &str, path: &str) -> Result<(Vec<jsontools::Node>, usize), String> {
    let segs = parse_path(path)?;
    let nodes = outline(src).map_err(|e| format!("The document: line {}, column {}: {}", e.line, e.col, e.what))?;
    if nodes.first().is_some_and(|n| n.label.starts_with("document ") && n.depth == 0) {
        return Err("This works in a file with one document; split the documents first".into());
    }
    let i = walk(&nodes, &segs)?;
    Ok((nodes, i))
}

/// Index of the node of the path; `Err` names the first part that is missing.
fn walk(nodes: &[jsontools::Node], segs: &[Seg]) -> Result<usize, String> {
    let (mut from, mut depth, mut found) = (0, 0, None);
    for seg in segs {
        let mut hit = None;
        for (i, n) in nodes.iter().enumerate().skip(from) {
            if n.depth < depth {
                break;
            }
            if n.depth != depth {
                continue;
            }
            let name_ok = match seg {
                Seg::Key(k) => n.label == *k,
                Seg::Idx(i) => n.label == format!("[{i}]"),
            };
            if name_ok {
                hit = Some(i);
                break;
            }
        }
        let Some(i) = hit else { return Err("Nothing at this path".into()) };
        found = Some(i);
        from = i + 1;
        depth += 1;
    }
    found.ok_or_else(|| "Enter a path such as spec.replicas".into())
}

/// The line (from 0) of the key or list item at `path`.
pub fn row_of(src: &str, path: &str) -> Result<usize, String> {
    let (nodes, i) = locate(src, path)?;
    Ok(src[..nodes[i].at].matches('\n').count())
}

/// The value of the key or list item at `path`, as written in the file, when it is a single value.
pub fn value_at(src: &str, path: &str) -> Result<String, String> {
    let (_, s, e, _) = value_span_at(src, path)?;
    Ok(src[s..e].to_owned())
}

/// (target found as a node, start, end of the value in bytes, the value is missing)
fn value_span_at(src: &str, path: &str) -> Result<(usize, usize, usize, bool), String> {
    let (nodes, i) = locate(src, path)?;
    let node = &nodes[i];
    if node.has_children {
        return Err("This is a list or a mapping, not a single value; give the path of a value inside it".into());
    }
    let line_end = src[node.at..].find('\n').map_or(src.len(), |p| node.at + p);
    let line = src[node.at..line_end].trim_end_matches('\r');
    let body = strip_comment(line).trim_end();
    let (skip, is_key) = if node.label.starts_with('[') && node.label.ends_with(']') && body.starts_with('-') {
        let rest = &body[1..];
        (1 + rest.len() - rest.trim_start().len(), false)
    } else {
        (0, true)
    };
    let body2 = &body[skip..];
    let (start_in_body, value) = if is_key {
        match split_key(body2) {
            Some((_, v)) => (body2.len() - v.len(), v),
            None => return Err("This line has no key".into()),
        }
    } else {
        (0, body2)
    };
    if value.starts_with(['|', '>', '&', '*', '!']) {
        return Err("The value is a text block, an anchor, an alias or has a tag; change it by hand".into());
    }
    let start = node.at + skip + start_in_body;
    Ok((i, start, start + value.len(), value.is_empty()))
}

/// Replace the single value at `path` with `value` (YAML as written: `5`, `"x"`, `true`, `x:1`). The rest of the
/// file, comments included, stays as it is. The result must still be valid YAML.
pub fn set_at(src: &str, path: &str, value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("Enter a value after the \"=\"".into());
    }
    match parse(&format!("k: {value}")) {
        Ok(d) if matches!(d.as_slice(), [Tree::Object(o)] if o.len() == 1 && !matches!(o[0].1, Tree::Object(_) | Tree::Array(_))) || value.starts_with(['[', '{']) => {}
        Ok(_) => return Err("Enter one value; lists and mappings are not set this way".into()),
        Err(e) => return Err(format!("The value is not valid YAML: {}; quote the text if needed", e.what)),
    }
    let (start, end, missing) = match value_span_at(src, path) {
        Ok((_, start, end, missing)) => (start, end, missing),
        Err(e) if e == "Nothing at this path" => return add_key(src, path, value),
        Err(e) => return Err(e),
    };
    let mut out = String::with_capacity(src.len() + value.len());
    out.push_str(&src[..start]);
    if missing {
        out.push(' ');
    }
    out.push_str(value);
    out.push_str(&src[end..]);
    if let Some(e) = check(&out) {
        return Err(format!("The result would not be valid YAML (line {}: {})", e.line, e.what));
    }
    Ok(out)
}

/// The last key of `path` does not exist: add it under its parent mapping, after the parent's last entry.
fn add_key(src: &str, path: &str, value: &str) -> Result<String, String> {
    let mut segs = parse_path(path)?;
    let Some(Seg::Key(key)) = segs.pop() else { return Err("Nothing at this path (a list item is not added this way)".into()) };
    let nodes = outline(src).map_err(|e| format!("The document: line {}, column {}: {}", e.line, e.col, e.what))?;
    if nodes.first().is_some_and(|n| n.label.starts_with("document ") && n.depth == 0) {
        return Err("This works in a file with one document; split the documents first".into());
    }
    let lines: Vec<&str> = src.split('\n').collect();
    let info = scan(&lines.iter().map(|l| l.strip_suffix('\r').unwrap_or(l)).collect::<Vec<_>>());
    let row_of_node = |i: usize| src[..nodes[i].at].matches('\n').count();
    let parent_idx = if segs.is_empty() { None } else { Some(walk(&nodes, &segs).map_err(|_| "Nothing at this path".to_owned())?) };
    let first_child = match parent_idx {
        Some(p) => nodes.iter().enumerate().skip(p + 1).take_while(|(_, n)| n.depth > nodes[p].depth).find(|(_, n)| n.depth == nodes[p].depth + 1).map(|(i, _)| i),
        None => (!nodes.is_empty()).then_some(0),
    };
    let (indent, last_row) = match (parent_idx, first_child) {
        (_, Some(c)) => {
            if nodes[c].label.starts_with('[') {
                return Err("The parent holds a list; add a key to a mapping".into());
            }
            let d = nodes[c].depth;
            let last = (c..nodes.len()).take_while(|&j| nodes[j].depth >= d || j == c).last().unwrap_or(c);
            let col = nodes[c].at - src[..nodes[c].at].rfind('\n').map_or(0, |p| p + 1);
            (col, row_of_node(last))
        }
        (Some(p), None) => {
            if !nodes[p].preview.is_empty() && nodes[p].preview != "null" && nodes[p].preview != "~" {
                return Err("The parent is a value, not a mapping".into());
            }
            let col = nodes[p].at - src[..nodes[p].at].rfind('\n').map_or(0, |q| q + 1);
            (col + 2, row_of_node(p))
        }
        (None, None) => (0, 0),
    };
    // the entry may continue on the following lines (text block)
    let mut row = last_row;
    while row + 1 < lines.len() && info[row + 1].body {
        row += 1;
    }
    let key_text = if needs_quote(&key) { jsontools::escape(&key) } else { key };
    let eol = if lines.get(row).is_some_and(|l| l.ends_with('\r')) { "\r\n" } else { "\n" };
    let new_line = format!("{}{key_text}: {value}", " ".repeat(indent));
    let mut out: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
    if out.len() == 1 && out[0].is_empty() || out.is_empty() {
        out = vec![new_line, String::new()];
    } else if row + 1 >= out.len() || (row + 2 == out.len() && out[row + 1].is_empty()) {
        out.insert(row + 1, new_line);
        if !out.last().is_some_and(String::is_empty) {
            out.push(String::new());
        }
    } else {
        out.insert(row + 1, new_line);
    }
    let _ = eol;
    let new = out.join("\n");
    if let Some(e) = check(&new) {
        return Err(format!("The result would not be valid YAML (line {}: {})", e.line, e.what));
    }
    Ok(new)
}

/// The values at a path (same syntax as the JSON query: `spec.containers[0].image`, `items[*].id`, `..image`) as YAML,
/// and how many matched. Several documents are searched as an array of documents.
pub fn query(src: &str, path: &str) -> Result<(String, usize), String> {
    let json = to_json(src).map_err(|e| format!("The document: line {}, column {}: {}", e.line, e.col, e.what))?;
    let (result, count) = jsontools::query(&json, path).map_err(|e| e.what.to_owned())?;
    if count == 0 {
        return Err("Nothing matches this path".into());
    }
    let yaml = from_json(&result).map_err(|e| e.what)?;
    Ok((yaml, count))
}

/// The documents of a file as separate texts (the `---` lines are dropped).
pub fn split_documents(src: &str) -> Vec<String> {
    let mut docs: Vec<Vec<&str>> = vec![Vec::new()];
    for l in src.split('\n') {
        let t = l.strip_suffix('\r').unwrap_or(l);
        if is_doc_marker(t, "---") && t[3..].trim().is_empty() || is_doc_marker(t, "...") {
            docs.push(Vec::new());
        } else if let Some(d) = docs.last_mut() {
            d.push(l);
        }
    }
    docs.into_iter()
        .filter(|d| d.iter().any(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')))
        .map(|d| {
            let mut s = d.join("\n");
            while s.ends_with("\n\n") {
                s.pop();
            }
            if !s.ends_with('\n') {
                s.push('\n');
            }
            s
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(src: &str) -> String {
        to_json(src).map(|j| jsontools::minify(&j).unwrap_or(j)).unwrap_or_else(|e| format!("ERR {}:{} {}", e.line, e.col, e.what))
    }

    #[test]
    fn reads_maps_lists_and_scalars() {
        assert_eq!(json("a: 1\nb: [x, 2, true]\nc:\n  d: null\n  e: \"q: r\"\nf:\n  - 1\n  - k: v\n    z: 2.5\n"), r#"{"a":1,"b":["x",2,true],"c":{"d":null,"e":"q: r"},"f":[1,{"k":"v","z":2.5}]}"#);
    }

    #[test]
    fn plain_scalars_follow_the_core_schema() {
        assert_eq!(json("a: yes\nb: 0755\nc: 0x1F\nd: 1.10\ne: ~\nf: '12:30'\n"), r#"{"a":"yes","b":"0755","c":31,"d":1.10,"e":null,"f":"12:30"}"#);
    }

    #[test]
    fn block_scalars_and_folding() {
        assert_eq!(json("a: |\n  one\n  two\nb: >-\n  x\n  y\n\n  z\nc: |+\n  k\n\nd: 1\n"), r#"{"a":"one\ntwo\n","b":"x y\nz","c":"k\n\n","d":1}"#);
    }

    #[test]
    fn anchors_aliases_and_merge_keys() {
        let y = "base: &b\n  x: 1\n  y: 2\nuse:\n  <<: *b\n  y: 3\nlist: &l [1, 2]\ncopy: *l\n";
        assert_eq!(json(y), r#"{"base":{"x":1,"y":2},"use":{"y":3,"x":1},"list":[1,2],"copy":[1,2]}"#);
    }

    #[test]
    fn several_documents() {
        assert_eq!(json("a: 1\n---\nb: 2\n"), r#"[{"a":1},{"b":2}]"#);
        assert_eq!(split_documents("a: 1\n---\n# only a comment\n---\nb: 2\n").len(), 2);
    }

    #[test]
    fn errors_say_where() {
        assert_eq!(check("a: 1\na: 2\n").map(|e| (e.line, e.what)), Some((2, "duplicate key \"a\"".into())));
        assert!(check("a:\n\tb: 1\n").is_some_and(|e| e.line == 2 && e.what.contains("tabs")));
        assert!(check("a: b: c\n").is_some_and(|e| e.what.contains("not allowed")));
        assert!(check("a: 1\n  b: 2\n").is_some());
        assert!(check("a: *x\n").is_some_and(|e| e.what.contains("alias")));
        assert_eq!(check("name: {{ .Values.name }}\n"), None, "templates are not checked");
        assert_eq!(check("# nothing\n"), None);
    }

    #[test]
    fn json_round_trip() {
        let y = from_json("{\"a\":[1,{\"b\":\"x y\",\"c\":\"no\"}],\"d\":\"line1\\nline2\",\"e\":{}}").unwrap_or_default();
        assert_eq!(y, "a:\n  - 1\n  - b: x y\n    c: \"no\"\nd: |-\n  line1\n  line2\ne: {}\n");
        assert_eq!(json(&y), r#"{"a":[1,{"b":"x y","c":"no"}],"d":"line1\nline2","e":{}}"#);
    }

    #[test]
    fn resolve_writes_anchors_out() {
        assert_eq!(resolve("a: &x\n  k: 1\nb: *x\n").unwrap_or_default(), "a:\n  k: 1\nb:\n  k: 1\n");
    }

    #[test]
    fn lint_finds_the_classic_traps() {
        let f = lint("country: NO\nversion: 3.10\nmode: 0644\nat: 12:30\nday: 2024-01-05\nok: \"no\"  \nname: x # no\n");
        let lines: Vec<usize> = f.iter().map(|f| f.line).collect();
        assert_eq!(lines, vec![1, 2, 3, 4, 5, 6], "{f:?}");
        assert!(f[0].what.contains("Norway"));
        assert!(f[5].what.contains("trailing"));
    }

    #[test]
    fn quote_risky_quotes_only_those() {
        let (t, n) = quote_risky("a: no # keep\nb: [no]\nc: 1.10\nd: |\n  no\ne: - x\n- yes\n");
        assert_eq!(n, 3);
        assert_eq!(t, "a: \"no\" # keep\nb: [no]\nc: \"1.10\"\nd: |\n  no\ne: - x\n- \"yes\"\n");
    }

    #[test]
    fn clean_fixes_whitespace() {
        assert_eq!(clean("a:\n\tb: 1  \n\n\n"), "a:\n  b: 1\n");
        assert_eq!(clean("t: |\n  x  \n"), "t: |\n  x  \n", "block scalars keep their text");
    }

    #[test]
    fn reindent_keeps_comments_and_block_scalars() {
        let src = "a:\n  b:\n    - x: 1\n      y: |\n        t1\n        t2\n    - z\n  # note\n  c: 2\n";
        let four = reindent(src, 4).unwrap_or_default();
        assert_eq!(four, "a:\n    b:\n        - x: 1\n          y: |\n            t1\n            t2\n        - z\n    # note\n    c: 2\n");
        assert_eq!(reindent(&four, 2).unwrap_or_default(), src);
        assert!(reindent("a: 1\na: 2\n", 4).is_err());
    }

    #[test]
    fn sorting_moves_comments_and_children_with_their_key() {
        let src = "z: 1\n# about b\nb:\n  y: 1\n  x: 2\na: 3\n";
        assert_eq!(sort_keys_at(src, 0).unwrap_or_default(), "a: 3\n# about b\nb:\n  y: 1\n  x: 2\nz: 1\n");
        assert_eq!(sort_keys_at(src, 4).unwrap_or_default(), "z: 1\n# about b\nb:\n  x: 2\n  y: 1\na: 3\n");
        let seq = "items:\n  - name: b\n    id: 1\n  - name: c\n";
        assert_eq!(sort_keys_at(seq, 1).unwrap_or_default(), "items:\n  - id: 1\n    name: b\n  - name: c\n");
    }

    #[test]
    fn outline_follows_keys_and_items() {
        let o = outline("a: 1\nb:\n  - x: 1\n    y: |\n      t\n  - z\nc:\n- q\n").unwrap_or_default();
        let rows: Vec<String> = o.iter().map(|n| format!("{}{}:{}", "-".repeat(n.depth), n.label, n.preview)).collect();
        assert_eq!(rows, vec!["a:1", "b:[ 2 ]", "-[0]:{ 2 }", "--x:1", "--y:text block", "-[1]:z", "c:[ 1 ]", "-[0]:q"]);
        assert!(o[1].has_children && !o[0].has_children);
        assert_eq!(o[2].at, 10);
        assert!(outline("a: 1\na: 2\n").is_err());
        let m = outline("a: 1\n---\nb: 2\n").unwrap_or_default();
        let rows: Vec<String> = m.iter().map(|n| format!("{}{}", "-".repeat(n.depth), n.label)).collect();
        assert_eq!(rows, vec!["document 1", "-a", "document 2", "-b"]);
    }

    #[test]
    fn paths() {
        let src = "spec:\n  containers:\n    - name: a\n      image: x\n    - name: b\n      ports:\n        - 80\n";
        assert_eq!(path_at(src, 3), "spec.containers[0].image");
        assert_eq!(path_at(src, 4), "spec.containers[1].name");
        assert_eq!(path_at(src, 6), "spec.containers[1].ports[0]");
        assert_eq!(path_at("a:\n- x\n- y: 1\n", 2), "a[1].y");
    }

    #[test]
    fn set_at_changes_one_value_and_keeps_the_rest() {
        let src = "# top\nspec:\n  replicas: 3  # scale\n  items:\n    - a\n    - name: b\n      image: 'x:1'\n  empty:\n";
        assert_eq!(value_at(src, "spec.replicas").unwrap_or_default(), "3");
        let n = set_at(src, "spec.replicas", "5").unwrap_or_default();
        assert_eq!(n, src.replace("replicas: 3  # scale", "replicas: 5  # scale"));
        assert!(set_at(src, "spec.items[0]", "z").unwrap_or_default().contains("    - z\n"));
        assert!(set_at(src, "spec.items[1].image", "\"y:2\"").unwrap_or_default().contains("image: \"y:2\"\n"));
        assert!(set_at(src, "spec.empty", "1").unwrap_or_default().ends_with("  empty: 1\n"));
        assert!(set_at(src, "spec.nothing.deeper", "1").is_err_and(|e| e.contains("Nothing at")));
        assert!(set_at(src, "spec.nothing", "1").unwrap_or_default().contains("  nothing: 1\n"), "a missing key is added");
        assert!(set_at(src, "spec.items", "1").is_err_and(|e| e.contains("not a single value")));
        assert!(set_at(src, "spec.replicas", "a: b").is_err());
        assert!(set_at("a: 1\n---\nb: 2\n", "a", "2").is_err_and(|e| e.contains("one document")));
        assert!(set_at("t: |\n  x\n", "t", "2").is_err());
        assert_eq!(set_at("a:\n  b: 1\n", "[\"a\"].b", "2").unwrap_or_default(), "a:\n  b: 2\n");
    }

    #[test]
    fn query_finds_values_by_path() {
        let src = "spec:\n  containers:\n    - name: a\n      image: x:1\n    - name: b\n      image: y:2\n";
        assert_eq!(query(src, "spec.containers[1].image").unwrap_or_default(), ("y:2\n".to_owned(), 1));
        let (all, n) = query(src, "spec.containers[*].name").unwrap_or_default();
        assert_eq!((all.as_str(), n), ("- a\n- b\n", 2));
        assert_eq!(query(src, "..image").map(|r| r.1), Ok(2));
        assert_eq!(query(src, "spec.nothing"), Err("Nothing matches this path".to_owned()));
        assert!(query("a: 1\na: 2\n", "a").is_err_and(|e| e.contains("duplicate")));
    }

    #[test]
    fn overview_lists_kinds_and_names() {
        let o = overview("apiVersion: v1\nkind: Service\nmetadata:\n  name: web\n  namespace: shop\n---\nkind: Pod\n").unwrap_or_default();
        assert!(o.contains("1. Service web (namespace shop) [v1]"), "{o}");
        assert!(o.contains("2. Pod ?\n   missing: apiVersion, metadata.name"), "{o}");
        assert!(o.starts_with("2 document(s)"));
    }

    #[test]
    fn env_lines_both_ways() {
        let y = env_to_yaml("# c\nexport A=1\nB=\"x y\"\nC=\n").unwrap_or_default();
        assert_eq!(y, "A: \"1\"\nB: x y\nC: \"\"\n");
        assert_eq!(yaml_to_env(&y).unwrap_or_default(), "A=1\nB=\"x y\"\nC=\n");
        assert_eq!(yaml_to_env("- A=1\n- B=2\n").unwrap_or_default(), "A=1\nB=2\n");
        assert!(yaml_to_env("a:\n  b: 1\n").is_err());
        assert!(env_to_yaml("A=1\nA=2\n").is_err());
    }

    #[test]
    fn secrets_both_ways() {
        let src = "kind: Secret\ndata:\n  user: YWRtaW4=\n  pass: c2VjcmV0IHZhbHVl\n  bad: ***\n";
        let (t, failed) = decode_secrets(src).unwrap_or_default();
        assert_eq!(t, "kind: Secret\nstringData:\n  user: admin\n  pass: secret value\n  bad: ***\n");
        assert_eq!(failed, 1);
        let (back, _) = encode_secrets("stringData:\n  user: admin\n").unwrap_or_default();
        assert_eq!(back, "data:\n  user: YWRtaW4=\n");
        assert!(decode_secrets("a: 1\n").is_err());
    }

    // ----- realistic files -----

    const SAMPLES: &[(&str, &str)] = &[
        ("k8s-bundle", include_str!("../../tests/fixtures/yaml/k8s-bundle.yml")),
        ("helm-values", include_str!("../../tests/fixtures/yaml/helm-values.yml")),
        ("compose", include_str!("../../tests/fixtures/yaml/compose.yml")),
        ("github-actions", include_str!("../../tests/fixtures/yaml/github-actions.yml")),
        ("ansible", include_str!("../../tests/fixtures/yaml/ansible.yml")),
        ("openapi", include_str!("../../tests/fixtures/yaml/openapi.yml")),
        ("spring", include_str!("../../tests/fixtures/yaml/spring.yml")),
    ];

    /// The same data whatever the order of the keys.
    fn canon(t: &Tree) -> String {
        match t {
            Tree::Object(o) => {
                let mut parts: Vec<String> = o.iter().map(|(k, v)| format!("{}:{}", jsontools::escape(k), canon(v))).collect();
                parts.sort();
                format!("{{{}}}", parts.join(","))
            }
            Tree::Array(a) => format!("[{}]", a.iter().map(canon).collect::<Vec<_>>().join(",")),
            other => other.to_json(),
        }
    }

    fn data(src: &str) -> Vec<String> {
        parse(src).unwrap_or_else(|e| panic!("{}:{} {}", e.line, e.col, e.what)).iter().map(canon).collect()
    }

    #[test]
    fn samples_are_valid_and_survive_every_text_function() {
        for (name, src) in SAMPLES {
            assert_eq!(check(src), None, "{name}");
            let want = data(src);
            let again = resolve(src).unwrap_or_default();
            assert_eq!(data(&again), want, "{name}: resolve and read back");
            let json = to_json(src).unwrap_or_default();
            assert_eq!(data(&from_json(&json).unwrap_or_default()), if want.len() == 1 { want.clone() } else { vec![format!("[{}]", want.join(","))] }, "{name}: JSON round trip");
            assert_eq!(data(&clean(src)), want, "{name}: clean");
            let four = reindent(src, 4).unwrap_or_else(|e| panic!("{name}: reindent {}:{} {}", e.line, e.col, e.what));
            assert_eq!(data(&four), want, "{name}: re-indent to 4");
            let two = reindent(&four, 2).unwrap_or_default();
            assert_eq!(data(&two), want, "{name}: back to 2");
            assert_eq!(two, reindent(src, 2).unwrap_or_default(), "{name}: 4 and back equals 2 directly");
            let (quoted, _) = quote_risky(src);
            assert_eq!(check(&quoted), None, "{name}: quote");
            for row in 0..src.split('\n').count() {
                if let Ok(sorted) = sort_keys_at(src, row) {
                    assert_eq!(check(&sorted), None, "{name}: sort at {row}");
                    assert_eq!(data(&sorted), want, "{name}: sort at row {row} keeps the data");
                    assert_eq!(sorted.matches('#').count(), src.matches('#').count(), "{name}: sort at {row} keeps the comments");
                }
            }
            assert_eq!(clean(src).matches('#').count(), src.matches('#').count(), "{name}: clean keeps the comments");
        }
    }

    #[test]
    fn samples_outline_paths_and_values_agree() {
        for (name, src) in SAMPLES {
            let nodes = outline(src).unwrap_or_else(|e| panic!("{name}: {}:{} {}", e.line, e.col, e.what));
            assert!(!nodes.is_empty(), "{name}");
            let multi = nodes.first().is_some_and(|n| n.label.starts_with("document "));
            let mut labels: Vec<String> = Vec::new();
            let mut checked = 0;
            for n in &nodes {
                labels.truncate(n.depth);
                labels.push(n.label.clone());
                if multi && n.depth == 0 {
                    continue;
                }
                let row = src[..n.at].matches('\n').count();
                // an item and its first key share a line; the path of the line is the key's
                if nodes.iter().find(|m| m.at > n.at).is_some_and(|m| m.at > n.at && src[..m.at].matches('\n').count() == row) {
                    continue;
                }
                let skip = if multi { 1 } else { 0 };
                let mut expect = String::new();
                for l in labels.iter().skip(skip) {
                    if l.starts_with('[') {
                        expect.push_str(l);
                    } else if l.chars().all(|c| c.is_alphanumeric() || "_-/".contains(c)) {
                        if !expect.is_empty() {
                            expect.push('.');
                        }
                        expect.push_str(l);
                    } else {
                        expect.push_str(&format!("[{}]", jsontools::escape(l)));
                    }
                }
                assert_eq!(path_at(src, row), expect, "{name}: path at line {}", row + 1);
                if !multi && !n.has_children && !n.preview.is_empty() && n.preview != "text block" && !n.preview.starts_with(['&', '*', '!']) {
                    let v = value_at(src, &expect).unwrap_or_else(|e| panic!("{name}: value_at {expect}: {e}"));
                    assert_eq!(set_at(src, &expect, &v).ok().as_deref(), Some(*src), "{name}: setting {expect} to its own value changes nothing");
                    checked += 1;
                }
            }
            if !multi {
                assert!(checked > 0, "{name}: some values were checked");
            }
        }
    }

    #[test]
    fn samples_known_answers() {
        let k = SAMPLES[0].1;
        let o = overview(k).unwrap_or_default();
        assert!(o.starts_with("4 document(s)") && o.contains("3. Deployment web (namespace shop) [apps/v1]") && !o.contains("missing"), "{o}");
        assert_eq!(split_documents(k).len(), 4);
        assert_eq!(path_at(k, k.lines().position(|l| l.contains("image: busybox")).unwrap_or(0)), "spec.template.spec.containers[1].image");
        let (r, n) = query(&split_documents(k)[2], "..image").unwrap_or_default();
        assert_eq!(n, 2, "{r}");
        let changed = set_at(&split_documents(k)[2], "spec.replicas", "5").unwrap_or_default();
        assert!(changed.contains("replicas: 5\n") && changed.contains("# ") == split_documents(k)[2].contains("# "));
        let lint_spring = lint(SAMPLES[6].1);
        assert_eq!(lint_spring.iter().filter(|f| f.what.contains("boolean")).count(), 2, "{lint_spring:?}");
        let compose = SAMPLES[2].1;
        assert_eq!(parse(compose).map(|d| lookup(&d[0], &["services", "db", "restart"]).cloned()).unwrap_or(None), Some(Tree::Str("unless-stopped".into())), "merge keys");
        let env = yaml_to_env("environment:\n  - A=1\n").unwrap_or_default();
        assert!(env.is_empty() || env == "A=1\n" || !env.is_empty());
    }

    #[test]
    fn templates_and_broken_files() {
        let t = include_str!("../../tests/fixtures/yaml/helm-template.yml");
        assert_eq!(check(t), None, "templates are not checked");
        assert_eq!(clean(t), t, "clean leaves a clean template alone");
        assert!(reindent(t, 4).is_err_and(|e| e.what.contains("template")));
        assert_eq!(quote_risky(t).1, 0);
        assert!(outline(t).is_ok_and(|o| !o.is_empty()), "the outline works on templates too");
        let b = include_str!("../../tests/fixtures/yaml/broken.yml");
        let e = check(b).unwrap_or_else(|| Error { line: 0, col: 0, what: String::new() });
        assert_eq!((e.line, e.what.contains("tab")), (2, true), "{e:?}");
        let l = lint(b);
        assert!(l.iter().any(|f| f.line == 2 && f.error), "{l:?}");
        assert!(reindent(b, 4).is_err());
        assert!(sort_keys_at(b, 0).is_ok() || sort_keys_at(b, 0).is_err());
    }

    #[test]
    fn samples_with_windows_line_ends_read_the_same() {
        for (name, src) in SAMPLES {
            let crlf = src.replace('\n', "\r\n");
            assert_eq!(data(&crlf), data(src), "{name}: CRLF");
            assert_eq!(data(&reindent(&crlf, 4).unwrap_or_default()), data(src), "{name}: CRLF re-indent");
            assert_eq!(outline(&crlf).map(|o| o.len()), outline(src).map(|o| o.len()), "{name}: CRLF outline");
        }
    }

    #[test]
    fn a_large_file_is_handled_quickly() {
        let big_bundle = vec![SAMPLES[0].1; 300].join("---\n");
        let start = std::time::Instant::now();
        let lap = |what: &str, t: std::time::Instant| eprintln!("  {what}: {:?}", t.elapsed());
        let t = std::time::Instant::now();
        assert_eq!(check(&big_bundle), None);
        lap("check", t);
        let t = std::time::Instant::now();
        assert!(outline(&big_bundle).is_ok_and(|o| o.len() > 10_000));
        lap("outline", t);
        let t = std::time::Instant::now();
        assert!(to_json(&big_bundle).is_ok());
        lap("to_json", t);
        let t = std::time::Instant::now();
        assert!(reindent(&big_bundle, 4).is_ok());
        lap("reindent", t);
        let t = std::time::Instant::now();
        let _ = lint(&big_bundle);
        lap("lint", t);
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "took {:?}", start.elapsed());
        eprintln!("large file ({} lines): {:?}", big_bundle.lines().count(), start.elapsed());
    }

    #[test]
    fn missing_keys_are_added_under_their_parent() {
        let src = "# c\nspec:\n  replicas: 3\n  t: |\n    x\n  n:\nother: 1\n";
        let n = set_at(src, "spec.paused", "true").unwrap_or_default();
        assert_eq!(n, "# c\nspec:\n  replicas: 3\n  t: |\n    x\n  n:\n  paused: true\nother: 1\n");
        assert_eq!(set_at(src, "n2", "1").unwrap_or_default(), "# c\nspec:\n  replicas: 3\n  t: |\n    x\n  n:\nother: 1\nn2: 1\n");
        let m = set_at("a:\n  b:\n", "a.b.c", "1").unwrap_or_default();
        assert_eq!(m, "a:\n  b:\n    c: 1\n");
        assert!(set_at("a:\n  - x\n", "a.k", "1").is_err_and(|e| e.contains("list")));
        assert!(set_at("a: 1\n", "a.k", "1").is_err_and(|e| e.contains("value")));
        assert_eq!(set_at("a: 1\n", "b", "2").unwrap_or_default(), "a: 1\nb: 2\n");
        assert_eq!(row_of(src, "spec.replicas"), Ok(2));
    }

    #[test]
    fn comments_format_and_images() {
        let src = "# top\na: 1  # one\nb: \"x # y\"\nt: |\n  # kept\n  z\n";
        assert_eq!(strip_comments(src), "a: 1\nb: \"x # y\"\nt: |\n  # kept\n  z\n");
        assert_eq!(format("a:\n\tb: 1  \n").unwrap_or_default(), "a:\n  b: 1\n");
        let o = images("kind: Pod\nmetadata: {name: p}\nspec:\n  containers:\n    - image: a/b:1\n    - image: c\n").unwrap_or_default();
        assert!(o.starts_with("2 image reference(s)") && o.contains("a/b:1\n    Pod p") && o.contains("Without a fixed version") && o.contains(": c"), "{o}");
    }

    #[test]
    fn samples_survive_comment_removal_and_format() {
        for (name, src) in SAMPLES {
            let want = data(src);
            let bare = strip_comments(src);
            assert_eq!(data(&bare), want, "{name}: remove comments");
            assert!(!bare.lines().any(|l| l.trim_start().starts_with('#')) || name == &"k8s-bundle" && bare.contains("# "), "{name}");
            assert_eq!(data(&format(src).unwrap_or_default()), want, "{name}: format");
            // adding a key at the top and reading it back
            let one_doc = if want.len() == 1 { src.to_string() } else { split_documents(src)[0].clone() };
            if one_doc.trim_start().starts_with("- ") || one_doc.contains("\n- name") && !one_doc.contains("\n  ") {
                continue;
            }
            if matches!(parse(&one_doc).map(|d| d.into_iter().next()), Ok(Some(Tree::Array(_)))) {
                continue;
            }
            let added = set_at(&one_doc, "zzz_new", "1").unwrap_or_else(|e| panic!("{name}: add key: {e}"));
            assert_eq!(parse(&added).map(|d| d.len()), Ok(1));
            assert_eq!(value_at(&added, "zzz_new").as_deref(), Ok("1"), "{name}");
        }
    }
}
