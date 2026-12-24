//! JSON tools: format, minify, sort keys, validate, path at a position, string escaping, comments and
//! JSON Lines. Values are copied from the source as written, so number digits, escapes, duplicate
//! names and the order of names stay as they were (sorting aside). Also: the check behind the marks
//! shown while typing, CSV, outline, query by path and comparing two documents.

use std::collections::HashMap;

/// Deeper nesting is refused instead of overflowing the stack.
const MAX_DEPTH: usize = 512;
const INDENT: &str = "  ";

/// Why a text is not JSON, and where (byte offset).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub at: usize,
    pub what: &'static str,
}

impl Error {
    /// Line and column (from 1, in characters) of the place.
    pub fn line_col(&self, text: &str) -> (usize, usize) {
        let before = &text[..self.at.min(text.len())];
        let line = before.matches('\n').count() + 1;
        (line, before.rsplit('\n').next().unwrap_or("").chars().count() + 1)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Punct(u8),
    Str,
    Scalar,
}

#[derive(Clone, Copy, Debug)]
struct Token {
    kind: Kind,
    start: usize,
    end: usize,
}

struct Tokens {
    list: Vec<Token>,
    /// Byte ranges of comments.
    comments: Vec<(usize, usize)>,
}

fn is_number(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = usize::from(b.first() == Some(&b'-'));
    let digits = |i: &mut usize| {
        let from = *i;
        while b.get(*i).is_some_and(u8::is_ascii_digit) {
            *i += 1;
        }
        *i - from
    };
    let leading_zero = b.get(i) == Some(&b'0');
    let n = digits(&mut i);
    if n == 0 || (leading_zero && n > 1) {
        return false;
    }
    if b.get(i) == Some(&b'.') {
        i += 1;
        if digits(&mut i) == 0 {
            return false;
        }
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        i += 1;
        i += usize::from(matches!(b.get(i), Some(b'+' | b'-')));
        if digits(&mut i) == 0 {
            return false;
        }
    }
    i == b.len()
}

fn tokens(text: &str) -> Result<Tokens, Error> {
    let b = text.as_bytes();
    let mut out = Tokens { list: Vec::new(), comments: Vec::new() };
    let mut i = if text.starts_with('\u{feff}') { 3 } else { 0 };
    while i < b.len() {
        let start = i;
        match b[i] {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            c @ (b'{' | b'}' | b'[' | b']' | b':' | b',') => {
                i += 1;
                out.list.push(Token { kind: Kind::Punct(c), start, end: i });
            }
            b'"' => {
                i += 1;
                loop {
                    match b.get(i) {
                        None | Some(b'\n') => return Err(Error { at: start, what: "the string is not closed" }),
                        Some(b'"') => break,
                        Some(b'\\') => match b.get(i + 1) {
                            Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => i += 2,
                            Some(b'u') if b.get(i + 2..i + 6).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)) => i += 6,
                            _ => return Err(Error { at: i, what: "unknown escape in a string" }),
                        },
                        Some(&c) if c < 0x20 => return Err(Error { at: i, what: "control character in a string (use \\t or \\u....)" }),
                        Some(_) => i += 1,
                    }
                }
                i += 1;
                out.list.push(Token { kind: Kind::Str, start, end: i });
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                i += text[i..].find('\n').unwrap_or(text.len() - i);
                out.comments.push((start, i));
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += text[i + 2..].find("*/").map(|p| p + 4).ok_or(Error { at: start, what: "the comment is not closed" })?;
                out.comments.push((start, i));
            }
            _ => {
                while i < b.len() && !matches!(b[i], b' ' | b'\t' | b'\r' | b'\n' | b'{' | b'}' | b'[' | b']' | b':' | b',' | b'"' | b'/') {
                    i += 1;
                }
                let word = &text[start..i.max(start + 1).min(text.len())];
                if !(matches!(word, "true" | "false" | "null") || is_number(word)) {
                    let what = if word.starts_with('\'') { "strings need double quotes" } else { "not a JSON value" };
                    return Err(Error { at: start, what });
                }
                out.list.push(Token { kind: Kind::Scalar, start, end: i });
            }
        }
    }
    Ok(out)
}

/// A parsed value; every part is a byte range of the source.
#[derive(Debug)]
pub enum Value {
    Scalar(usize, usize),
    Array(usize, usize, Vec<Value>),
    Object(usize, usize, Vec<((usize, usize), Value)>),
}

impl Value {
    pub(crate) fn span(&self) -> (usize, usize) {
        match self {
            Value::Scalar(a, b) | Value::Array(a, b, _) | Value::Object(a, b, _) => (*a, *b),
        }
    }
}

struct Parser<'a> {
    list: &'a [Token],
    next: usize,
    len: usize,
    /// Allow a comma before the closing sign (JSONC).
    trailing: bool,
}

impl Parser<'_> {
    fn peek(&self) -> Option<Token> {
        self.list.get(self.next).copied()
    }

    fn take(&mut self, what: &'static str) -> Result<Token, Error> {
        let t = self.peek().ok_or(Error { at: self.len, what })?;
        self.next += 1;
        Ok(t)
    }

    /// After an item: `true` for another one, `false` at the closing sign.
    fn more(&mut self, close: u8) -> Result<bool, Error> {
        let what = if close == b'}' { "expected , or }" } else { "expected , or ]" };
        let t = self.take(what)?;
        match t.kind {
            Kind::Punct(c) if c == close => Ok(false),
            Kind::Punct(b',') => match self.peek() {
                Some(n) if n.kind == Kind::Punct(close) && self.trailing => {
                    self.next += 1;
                    Ok(false)
                }
                Some(n) if n.kind == Kind::Punct(close) => Err(Error { at: t.start, what: "comma before the end" }),
                _ => Ok(true),
            },
            _ => Err(Error { at: t.start, what }),
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, Error> {
        let t = self.take("a value is missing")?;
        if depth > MAX_DEPTH {
            return Err(Error { at: t.start, what: "nested too deeply" });
        }
        match t.kind {
            Kind::Str | Kind::Scalar => Ok(Value::Scalar(t.start, t.end)),
            Kind::Punct(b'[') => {
                let mut items = Vec::new();
                let mut more = !matches!(self.peek(), Some(n) if n.kind == Kind::Punct(b']'));
                if !more {
                    self.next += 1;
                }
                while more {
                    items.push(self.value(depth + 1)?);
                    more = self.more(b']')?;
                }
                Ok(Value::Array(t.start, self.list[self.next - 1].end, items))
            }
            Kind::Punct(b'{') => {
                let mut items = Vec::new();
                let mut more = !matches!(self.peek(), Some(n) if n.kind == Kind::Punct(b'}'));
                if !more {
                    self.next += 1;
                }
                while more {
                    let name = self.take("a name is missing")?;
                    if name.kind != Kind::Str {
                        return Err(Error { at: name.start, what: "names need double quotes" });
                    }
                    let colon = self.take("expected :")?;
                    if colon.kind != Kind::Punct(b':') {
                        return Err(Error { at: colon.start, what: "expected :" });
                    }
                    items.push(((name.start, name.end), self.value(depth + 1)?));
                    more = self.more(b'}')?;
                }
                Ok(Value::Object(t.start, self.list[self.next - 1].end, items))
            }
            _ => Err(Error { at: t.start, what: "a value is missing" }),
        }
    }
}

/// Parse strict JSON.
pub fn parse(text: &str) -> Result<Value, Error> {
    parse_as(text, false)
}

/// Parse JSON, or with `jsonc` also comments and commas before a closing sign.
pub(crate) fn parse_as(text: &str, jsonc: bool) -> Result<Value, Error> {
    let t = tokens(text)?;
    if let Some(&(at, _)) = t.comments.first().filter(|_| !jsonc) {
        return Err(Error { at, what: "JSON has no comments (use Remove Comments)" });
    }
    let mut p = Parser { list: &t.list, next: 0, len: text.len(), trailing: jsonc };
    let v = p.value(0)?;
    match p.peek() {
        Some(extra) => Err(Error { at: extra.start, what: "more text after the value" }),
        None => Ok(v),
    }
}

/// The name a quoted string stands for.
pub(crate) fn unquoted(quoted: &str) -> String {
    serde_json::from_str(quoted).unwrap_or_else(|_| quoted.trim_matches('"').to_owned())
}

pub(crate) fn write(v: &Value, src: &str, depth: Option<usize>, sort: bool, out: &mut String) {
    let line = |out: &mut String, d: usize| {
        out.push('\n');
        (0..d).for_each(|_| out.push_str(INDENT));
    };
    match v {
        Value::Scalar(a, b) => out.push_str(&src[*a..*b]),
        Value::Array(_, _, items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if let Some(d) = depth {
                    line(out, d + 1);
                }
                write(item, src, depth.map(|d| d + 1), sort, out);
            }
            if let (Some(d), false) = (depth, items.is_empty()) {
                line(out, d);
            }
            out.push(']');
        }
        Value::Object(_, _, items) => {
            let mut order: Vec<&((usize, usize), Value)> = items.iter().collect();
            if sort {
                order.sort_by_cached_key(|((a, b), _)| unquoted(&src[*a..*b]));
            }
            out.push('{');
            for (i, ((a, b), item)) in order.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if let Some(d) = depth {
                    line(out, d + 1);
                }
                out.push_str(&src[*a..*b]);
                out.push_str(if depth.is_some() { ": " } else { ":" });
                write(item, src, depth.map(|d| d + 1), sort, out);
            }
            if let (Some(d), false) = (depth, items.is_empty()) {
                line(out, d);
            }
            out.push('}');
        }
    }
}

fn render(text: &str, pretty: bool, sort: bool) -> Result<String, Error> {
    let v = parse(text)?;
    let mut out = String::with_capacity(text.len());
    write(&v, text, pretty.then_some(0), sort, &mut out);
    Ok(out)
}

/// One item per line, indented by two spaces.
pub fn format(text: &str) -> Result<String, Error> {
    render(text, true, false)
}

pub fn minify(text: &str) -> Result<String, Error> {
    render(text, false, false)
}

/// Formatted, with the names of every object in order.
pub fn sort_keys(text: &str) -> Result<String, Error> {
    render(text, true, true)
}

/// Take out comments and commas before a closing sign (JSONC to JSON); everything else stays.
pub fn strip_comments(text: &str) -> Result<String, Error> {
    let t = tokens(text)?;
    let mut cut = t.comments.clone();
    for pair in t.list.windows(2) {
        if pair[0].kind == Kind::Punct(b',') && matches!(pair[1].kind, Kind::Punct(b'}' | b']')) {
            cut.push((pair[0].start, pair[0].end));
        }
    }
    cut.sort_unstable();
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (a, b) in cut {
        out.push_str(&text[from..a]);
        from = b;
    }
    out.push_str(&text[from..]);
    // Lines that held only a comment go; blank lines that were there before stay.
    let kept: Vec<&str> = out.split('\n').zip(text_lines_after_cut(text, &t.comments)).filter(|(l, only_comment)| !(*only_comment && l.trim().is_empty())).map(|(l, _)| l.trim_end()).collect();
    Ok(kept.join("\n"))
}

/// For each line that is left after the cuts: whether a comment was on it.
fn text_lines_after_cut(text: &str, comments: &[(usize, usize)]) -> Vec<bool> {
    let mut flags = vec![false];
    for (i, c) in text.bytes().enumerate() {
        let inside = comments.iter().any(|&(a, b)| (a..b).contains(&i));
        if inside {
            if let Some(f) = flags.last_mut() {
                *f = true;
            }
        } else if c == b'\n' {
            flags.push(false);
        }
    }
    flags
}

/// The text as one JSON string, quotes included.
pub fn escape(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// The content of a JSON string, given with or without its quotes.
pub fn unescape(text: &str) -> Result<String, Error> {
    let t = text.trim().trim_end_matches(',');
    let quoted = if t.len() > 1 && t.starts_with('"') && t.ends_with('"') { t.to_owned() } else { format!("\"{t}\"") };
    serde_json::from_str(&quoted).map_err(|_| Error { at: 0, what: "this is not an escaped string" })
}

/// JSON Lines (one value per line) to a formatted array.
pub fn lines_to_array(text: &str) -> Result<String, Error> {
    let mut items = Vec::new();
    let mut at = 0;
    for line in text.split('\n') {
        if !line.trim().is_empty() {
            items.push(minify(line).map_err(|e| Error { at: at + e.at, ..e })?);
        }
        at += line.len() + 1;
    }
    format(&format!("[{}]", items.join(",")))
}

/// An array to JSON Lines.
pub fn array_to_lines(text: &str) -> Result<String, Error> {
    match parse(text)? {
        Value::Array(_, _, items) => Ok(items
            .iter()
            .map(|v| {
                let mut out = String::new();
                write(v, text, None, false, &mut out);
                out
            })
            .collect::<Vec<_>>()
            .join("\n")),
        v => Err(Error { at: v.span().0, what: "the text is not an array" }),
    }
}

/// The path to the value at byte offset `at`, like `$.items[2].name`.
pub fn path_at(text: &str, at: usize) -> Result<String, Error> {
    let t = tokens(text)?;
    let mut p = Parser { list: &t.list, next: 0, len: text.len(), trailing: false };
    let mut v = &p.value(0)?;
    let mut path = String::from("$");
    loop {
        match v {
            Value::Array(_, _, items) => match items.iter().position(|i| (i.span().0..=i.span().1).contains(&at)) {
                Some(n) => {
                    path.push_str(&format!("[{n}]"));
                    v = &items[n];
                }
                None => return Ok(path),
            },
            Value::Object(_, _, items) => match items.iter().find(|((a, _), i)| (*a..=i.span().1).contains(&at)) {
                Some(((a, b), item)) => {
                    let name = unquoted(&text[*a..*b]);
                    let plain = name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') && name.chars().all(|c| c.is_alphanumeric() || c == '_');
                    path.push_str(&if plain { format!(".{name}") } else { format!("[{}]", escape(&name)) });
                    v = item;
                }
                None => return Ok(path),
            },
            Value::Scalar(..) => return Ok(path),
        }
    }
}

/// Which rules a file follows while it is checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavor {
    Json,
    /// Comments and trailing commas are fine.
    Jsonc,
    /// One value per line.
    Lines,
}

/// The first place where the text is not what its flavor asks for. Empty text is fine.
pub fn check(text: &str, flavor: Flavor) -> Option<Error> {
    if text.trim_start_matches('\u{feff}').trim().is_empty() {
        return None;
    }
    if flavor != Flavor::Lines {
        return parse_as(text, flavor == Flavor::Jsonc).err();
    }
    let mut at = 0;
    for line in text.split('\n') {
        if !line.trim().is_empty() {
            if let Err(e) = parse(line) {
                return Some(Error { at: at + e.at, ..e });
            }
        }
        at += line.len() + 1;
    }
    None
}

/// The text as a JSON string that may also stand inside an HTML `<script>` element.
pub fn html_to_string(text: &str) -> String {
    escape(text).replace("</", "<\\/")
}

fn compact(v: &Value, src: &str) -> String {
    let mut out = String::new();
    write(v, src, None, false, &mut out);
    out
}

/// A document with decoded strings, for converting to other formats; numbers keep their digits.
#[derive(Debug, Clone, PartialEq)]
pub enum Tree {
    Null,
    Bool(bool),
    Number(String),
    Str(String),
    Array(Vec<Tree>),
    Object(Vec<(String, Tree)>),
}

impl Tree {
    /// The value as compact JSON.
    pub fn to_json(&self) -> String {
        match self {
            Tree::Null => "null".into(),
            Tree::Bool(b) => b.to_string(),
            Tree::Number(n) => n.clone(),
            Tree::Str(s) => escape(s),
            Tree::Array(a) => format!("[{}]", a.iter().map(Tree::to_json).collect::<Vec<_>>().join(",")),
            Tree::Object(o) => format!("{{{}}}", o.iter().map(|(k, v)| format!("{}:{}", escape(k), v.to_json())).collect::<Vec<_>>().join(",")),
        }
    }
}

fn tree_of(v: &Value, src: &str) -> Tree {
    match v {
        Value::Scalar(a, b) => match &src[*a..*b] {
            "null" => Tree::Null,
            "true" => Tree::Bool(true),
            "false" => Tree::Bool(false),
            raw if raw.starts_with('"') => Tree::Str(unquoted(raw)),
            raw => Tree::Number(raw.to_owned()),
        },
        Value::Array(_, _, items) => Tree::Array(items.iter().map(|i| tree_of(i, src)).collect()),
        Value::Object(_, _, fields) => Tree::Object(fields.iter().map(|((a, b), v)| (unquoted(&src[*a..*b]), tree_of(v, src))).collect()),
    }
}

/// Parse a document into a `Tree`.
pub fn tree(text: &str) -> Result<Tree, Error> {
    Ok(tree_of(&parse(text)?, text))
}

/// Would this bare CSV field be read back as something else than a string?
pub fn looks_typed(s: &str) -> bool {
    matches!(s, "true" | "false" | "null") || is_number(s)
}

/// Is this text an object or array?
pub fn is_structure(s: &str) -> bool {
    s.starts_with(['{', '[']) && parse(s).is_ok()
}

/// One line of the outline tree, in document order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub depth: usize,
    /// Name or `[index]`; `$` for the whole document.
    pub label: String,
    /// The value, or the size of an object or array.
    pub preview: String,
    /// Byte offset where the entry starts.
    pub at: usize,
    pub has_children: bool,
}

/// More entries than this are left out of the outline.
pub const OUTLINE_LIMIT: usize = 20_000;

fn outline_of(v: &Value, src: &str, label: String, at: usize, depth: usize, out: &mut Vec<Node>) {
    if out.len() >= OUTLINE_LIMIT {
        return;
    }
    let (preview, has_children) = match v {
        Value::Scalar(a, b) => {
            let raw = &src[*a..*b];
            (if raw.chars().count() > 60 { format!("{}…", raw.chars().take(60).collect::<String>()) } else { raw.to_owned() }, false)
        }
        Value::Array(_, _, items) => (format!("[ {} ]", items.len()), !items.is_empty()),
        Value::Object(_, _, items) => (format!("{{ {} }}", items.len()), !items.is_empty()),
    };
    out.push(Node { depth, label, preview, at, has_children });
    match v {
        Value::Array(_, _, items) => items.iter().enumerate().for_each(|(i, item)| outline_of(item, src, format!("[{i}]"), item.span().0, depth + 1, out)),
        Value::Object(_, _, items) => items.iter().for_each(|((a, b), item)| outline_of(item, src, unquoted(&src[*a..*b]), *a, depth + 1, out)),
        Value::Scalar(..) => {}
    }
}

/// The document as a flat tree.
pub fn outline(text: &str) -> Result<Vec<Node>, Error> {
    let v = parse_as(text, true)?;
    let mut out = Vec::new();
    outline_of(&v, text, "$".into(), v.span().0, 0, &mut out);
    Ok(out)
}

pub(crate) enum Step {
    Name(String),
    Index(i64),
    All,
    /// `..name`: the name at any depth (`..*`: everything).
    Deep(Option<String>),
}

pub(crate) fn steps(path: &str) -> Option<Vec<Step>> {
    let mut rest = path.trim();
    rest = rest.strip_prefix('$').unwrap_or(rest);
    // A path may start with a bare name.
    let owned;
    if !rest.is_empty() && !rest.starts_with(['.', '[']) {
        owned = format!(".{rest}");
        rest = &owned;
    }
    let name_end = |s: &str| s.find(['.', '[']).unwrap_or(s.len());
    let mut out = Vec::new();
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("..") {
            let end = name_end(r);
            let name = &r[..end];
            if name.is_empty() {
                return None;
            }
            out.push(Step::Deep((name != "*").then(|| name.to_owned())));
            rest = &r[end..];
        } else if let Some(r) = rest.strip_prefix('.') {
            let end = name_end(r);
            match &r[..end] {
                "" => return None,
                "*" => out.push(Step::All),
                name => out.push(Step::Name(name.to_owned())),
            }
            rest = &r[end..];
        } else {
            let r = rest.strip_prefix('[')?;
            if let Some(q) = r.chars().next().filter(|c| matches!(c, '"' | '\'')) {
                // the closing quote is the first one that is not escaped and is followed by `]`
                let mut end = None;
                let mut chars = r.char_indices().skip(1);
                while let Some((i, c)) = chars.next() {
                    if c == '\\' && q == '"' {
                        chars.next();
                    } else if c == q && r[i + 1..].starts_with(']') {
                        end = Some(i);
                        break;
                    }
                }
                let end = end?;
                let raw = &r[1..end];
                let name = if q == '"' { unescape(&format!("\"{raw}\"")).ok()? } else { raw.to_owned() };
                out.push(Step::Name(name));
                rest = &r[end + 2..];
            } else {
                let end = r.find(']')?;
                match r[..end].trim() {
                    "*" => out.push(Step::All),
                    n => out.push(Step::Index(n.parse().ok()?)),
                }
                rest = &r[end + 1..];
            }
        }
    }
    Some(out)
}

fn children(v: &Value) -> Vec<&Value> {
    match v {
        Value::Array(_, _, items) => items.iter().collect(),
        Value::Object(_, _, items) => items.iter().map(|(_, v)| v).collect(),
        Value::Scalar(..) => Vec::new(),
    }
}

fn deep<'a>(v: &'a Value, src: &str, name: Option<&str>, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(_, _, items) => {
            for ((a, b), item) in items {
                if name.is_none_or(|n| unquoted(&src[*a..*b]) == n) {
                    out.push(item);
                }
                deep(item, src, name, out);
            }
        }
        Value::Array(_, _, items) => {
            for item in items {
                if name.is_none() {
                    out.push(item);
                }
                deep(item, src, name, out);
            }
        }
        Value::Scalar(..) => {}
    }
}

/// The values a path selects: `$.items[0].name`, `items[*].id`, `..price`, `["x y"]`. A path to one
/// place gives that value; a path with `*` or `..` gives an array of the matches. The second part
/// of the answer is the number of matches.
pub fn query(text: &str, path: &str) -> Result<(String, usize), Error> {
    let root = parse_as(text, true)?;
    let steps = steps(path).ok_or(Error { at: 0, what: "this path cannot be read (examples: $.items[0].name, items[*].id, ..price)" })?;
    let many = steps.iter().any(|s| matches!(s, Step::All | Step::Deep(_)));
    let mut found: Vec<&Value> = vec![&root];
    for step in &steps {
        let mut next = Vec::new();
        for v in found {
            match (step, v) {
                (Step::Name(n), Value::Object(_, _, items)) => next.extend(items.iter().rev().find(|((a, b), _)| unquoted(&text[*a..*b]) == *n).map(|(_, v)| v)),
                (Step::Index(i), Value::Array(_, _, items)) => {
                    let i = if *i < 0 { items.len() as i64 + i } else { *i };
                    next.extend(usize::try_from(i).ok().and_then(|i| items.get(i)));
                }
                (Step::All, v) => next.extend(children(v)),
                (Step::Deep(n), v) => deep(v, text, n.as_deref(), &mut next),
                _ => {}
            }
        }
        found = next;
    }
    let count = found.len();
    let mut out = String::new();
    if many {
        let list = found.iter().map(|v| compact(v, text)).collect::<Vec<_>>().join(",");
        out = format(&format!("[{list}]"))?;
    } else if let Some(v) = found.first() {
        write(v, text, Some(0), false, &mut out);
    }
    Ok((out, count))
}

/// One difference between two documents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Removed(String, String),
    Added(String, String),
    Changed(String, String, String),
}

pub(crate) fn child_path(path: &str, name: &str) -> String {
    let plain = name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    if plain { format!("{path}.{name}") } else { format!("{path}[{}]", escape(name)) }
}

fn same_scalar(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    if a.starts_with('"') || b.starts_with('"') {
        return a.starts_with('"') && b.starts_with('"') && unquoted(a) == unquoted(b);
    }
    // 1, 1.0 and 1e0 are one value; long integers are compared digit by digit (above).
    let whole = |s: &str| !s.contains(['.', 'e', 'E']);
    !(whole(a) && whole(b)) && matches!((a.parse::<f64>(), b.parse::<f64>()), (Ok(x), Ok(y)) if x == y)
}

fn diff(a: &Value, sa: &str, b: &Value, sb: &str, path: &str, out: &mut Vec<Change>) {
    let shown = |v: &Value, s: &str| {
        let text = compact(v, s);
        if text.chars().count() > 120 { format!("{}…", text.chars().take(120).collect::<String>()) } else { text }
    };
    match (a, b) {
        (Value::Object(_, _, x), Value::Object(_, _, y)) => {
            // A name used twice counts with its last value, as most readers do.
            let map = |items: &'_ [((usize, usize), Value)], s: &str| items.iter().enumerate().map(|(i, ((p, q), _))| (unquoted(&s[*p..*q]), i)).collect::<HashMap<_, _>>();
            let (mx, my) = (map(x, sa), map(y, sb));
            for (i, ((p, q), v)) in x.iter().enumerate() {
                let name = unquoted(&sa[*p..*q]);
                if mx.get(&name) != Some(&i) {
                    continue;
                }
                match my.get(&name) {
                    Some(&j) => diff(v, sa, &y[j].1, sb, &child_path(path, &name), out),
                    None => out.push(Change::Removed(child_path(path, &name), shown(v, sa))),
                }
            }
            for (j, ((p, q), v)) in y.iter().enumerate() {
                let name = unquoted(&sb[*p..*q]);
                if my.get(&name) == Some(&j) && !mx.contains_key(&name) {
                    out.push(Change::Added(child_path(path, &name), shown(v, sb)));
                }
            }
        }
        (Value::Array(_, _, x), Value::Array(_, _, y)) => {
            for i in 0..x.len().max(y.len()) {
                let p = format!("{path}[{i}]");
                match (x.get(i), y.get(i)) {
                    (Some(v), Some(w)) => diff(v, sa, w, sb, &p, out),
                    (Some(v), None) => out.push(Change::Removed(p, shown(v, sa))),
                    (None, Some(w)) => out.push(Change::Added(p, shown(w, sb))),
                    (None, None) => {}
                }
            }
        }
        (Value::Scalar(p, q), Value::Scalar(r, t)) if same_scalar(&sa[*p..*q], &sb[*r..*t]) => {}
        _ => out.push(Change::Changed(path.to_owned(), shown(a, sa), shown(b, sb))),
    }
}

/// What differs from the first to the second document. Layout and the order of names do not count;
/// the order of array items does. The `bool` of an error: it is in the second document.
pub fn compare(a: &str, b: &str) -> Result<Vec<Change>, (bool, Error)> {
    let x = parse_as(a, true).map_err(|e| (false, e))?;
    let y = parse_as(b, true).map_err(|e| (true, e))?;
    let mut out = Vec::new();
    diff(&x, a, &y, b, "$", &mut out);
    Ok(out)
}

/// A problem or risk found by [`lint`]: line and column from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub line: usize,
    pub col: usize,
    pub what: String,
}

fn find_at(text: &str, at: usize, what: impl Into<String>) -> Finding {
    let (line, col) = Error { at, what: "" }.line_col(text);
    Finding { line, col, what: what.into() }
}

/// Risks in a document that parses: a name used twice in an object (most readers keep the last one), an integer
/// that a JavaScript reader rounds (beyond 2^53), a byte order mark, a number written as `1.0`-style text that
/// loses its form in some readers is not reported. A text that does not parse gives its error.
pub fn lint(text: &str) -> Vec<Finding> {
    let root = match parse_as(text, true) {
        Ok(r) => r,
        Err(e) => return vec![find_at(text, e.at, e.what)],
    };
    let mut out = Vec::new();
    if text.starts_with('\u{feff}') {
        out.push(Finding { line: 1, col: 1, what: "the text starts with a byte order mark; many JSON readers refuse it".into() });
    }
    fn walk(v: &Value, src: &str, out: &mut Vec<Finding>) {
        match v {
            Value::Scalar(a, b) => {
                let raw = &src[*a..*b];
                let digits = raw.trim_start_matches('-');
                if digits.len() >= 16 && digits.bytes().all(|c| c.is_ascii_digit()) && digits.parse::<u64>().map_or(true, |n| n > 9_007_199_254_740_991) {
                    out.push(find_at(src, *a, format!("the integer {raw} is larger than 2^53: JavaScript readers round it (keep it as a string)")));
                }
                if digits.split_once('.').is_some_and(|(_, f)| !f.is_empty() && f.bytes().all(|c| c == b'0')) {
                    out.push(find_at(src, *a, format!("{raw} is often written back without the decimals (keep it as a string if the form matters)")));
                }
            }
            Value::Array(_, _, items) => items.iter().for_each(|i| walk(i, src, out)),
            Value::Object(_, _, items) => {
                let mut seen: Vec<String> = Vec::new();
                for ((a, b), item) in items {
                    let name = unquoted(&src[*a..*b]);
                    if seen.contains(&name) {
                        out.push(find_at(src, *a, format!("the name \"{name}\" is used twice in this object; most readers keep only the last value")));
                    } else {
                        seen.push(name);
                    }
                    walk(item, src, out);
                }
            }
        }
    }
    walk(&root, text, &mut out);
    out.sort_by_key(|f| (f.line, f.col));
    out
}

/// Turn what other languages write into JSON: single quotes and curly quotes around strings, names without
/// quotes, `True`, `False`, `None` and `undefined`, comments and trailing commas. Text that is JSON already is
/// returned unchanged.
pub fn repair(text: &str) -> String {
    let ch: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 8);
    let mut i = 0;
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    while i < ch.len() {
        let c = ch[i];
        match c {
            '"' | '\'' | '\u{201c}' | '\u{2018}' => {
                let close = match c {
                    '\u{201c}' => '\u{201d}',
                    '\u{2018}' => '\u{2019}',
                    q => q,
                };
                out.push('"');
                i += 1;
                while i < ch.len() && ch[i] != close {
                    if ch[i] == '\\' && i + 1 < ch.len() {
                        if ch[i + 1] == '\'' {
                            out.push('\'');
                        } else {
                            out.push('\\');
                            out.push(ch[i + 1]);
                        }
                        i += 2;
                        continue;
                    }
                    if ch[i] == '"' {
                        out.push('\\');
                    }
                    out.push(ch[i]);
                    i += 1;
                }
                out.push('"');
                i += 1;
            }
            '/' if ch.get(i + 1) == Some(&'/') => {
                while i < ch.len() && ch[i] != '\n' {
                    i += 1;
                }
            }
            '/' if ch.get(i + 1) == Some(&'*') => {
                i += 2;
                while i + 1 < ch.len() && !(ch[i] == '*' && ch[i + 1] == '/') {
                    i += 1;
                }
                i += 2;
            }
            ',' => {
                let next = ch[i + 1..].iter().find(|c| !c.is_whitespace());
                if !matches!(next, Some('}' | ']')) {
                    out.push(',');
                }
                i += 1;
            }
            c if ident(c) && !c.is_ascii_digit() => {
                let start = i;
                while i < ch.len() && ident(ch[i]) {
                    i += 1;
                }
                let word: String = ch[start..i].iter().collect();
                let after = ch[i..].iter().find(|c| !c.is_whitespace());
                match word.as_str() {
                    "True" | "true" => out.push_str("true"),
                    "False" | "false" => out.push_str("false"),
                    "None" | "null" | "undefined" | "NULL" => out.push_str("null"),
                    _ if after == Some(&':') => out.push_str(&format!("\"{word}\"")),
                    _ => out.push_str(&word),
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "{\"b\":[1.50,1e400,12345678901234567890],\"a\":{\"x y\":null,\"é\":\"\\u0041\"},\"e\":{},\"f\":[]}";

    #[test]
    fn format_keeps_order_and_values_and_minify_reverses_it() {
        let f = format(SRC).unwrap();
        assert!(f.starts_with("{\n  \"b\": [\n    1.50,\n    1e400,\n    12345678901234567890\n  ],"), "{f}");
        assert!(f.ends_with("\"e\": {},\n  \"f\": []\n}"), "{f}");
        assert_eq!(minify(&f).unwrap(), SRC);
        assert!(sort_keys(SRC).unwrap().starts_with("{\n  \"a\""));
    }

    #[test]
    fn errors_name_the_place() {
        for (text, line, col, part) in [
            ("{\n  \"a\": 1,\n}", 2, 9, "comma before"),
            ("{a:1}", 1, 2, "not a JSON value"),
            ("[1 2]", 1, 4, "expected"),
            ("[01]", 1, 2, "not a JSON"),
            ("\"abc", 1, 1, "not closed"),
            ("{} x", 1, 4, "not a JSON"),
            ("[] []", 1, 4, "more text"),
            ("// c\n1", 1, 1, "comments"),
            ("", 1, 1, "missing"),
        ] {
            let e = parse(text).unwrap_err();
            assert_eq!(e.line_col(text), (line, col), "{text}: {}", e.what);
            assert!(e.what.contains(part), "{text}: {}", e.what);
        }
        assert!(parse(&"[".repeat(100_000)).is_err());
    }

    #[test]
    fn comments_and_trailing_commas_go() {
        let text = "// head\n{\n  \"u\": \"http://x\", /* why */\n\n  \"a\": [1, 2,],\n}";
        let clean = strip_comments(text).unwrap();
        assert_eq!(clean, "{\n  \"u\": \"http://x\",\n\n  \"a\": [1, 2]\n}");
        parse(&clean).unwrap();
    }

    #[test]
    fn strings_and_lines() {
        assert_eq!(escape("a \"b\"\n\tc"), "\"a \\\"b\\\"\\n\\tc\"");
        assert_eq!(unescape("\"a\\nb\",").unwrap(), "a\nb");
        assert_eq!(unescape("x\\u0041").unwrap(), "xA");
        assert!(unescape("a\nb").is_err());
        let arr = lines_to_array("{\"a\": 1}\n\n[2]\n").unwrap();
        assert_eq!(array_to_lines(&arr).unwrap(), "{\"a\":1}\n[2]");
        assert!(array_to_lines("{}").is_err());
        assert_eq!(lines_to_array("1\n{\n").unwrap_err().line_col("1\n{\n").0, 2);
    }

    #[test]
    fn check_follows_the_flavor() {
        assert!(check("  \n", Flavor::Json).is_none());
        assert!(check("// c\n[1,]", Flavor::Jsonc).is_none());
        assert_eq!(check("[1,]", Flavor::Json).unwrap().at, 2);
        assert!(check("{}\n\n[1]\n", Flavor::Lines).is_none());
        assert_eq!(check("{}\n{x}\n", Flavor::Lines).unwrap().at, 4);
        assert_eq!(html_to_string("<a href=\"x\">\n</a>"), "\"<a href=\\\"x\\\">\\n<\\/a>\"");
        assert_eq!(unescape(&html_to_string("</p>")).unwrap(), "</p>");
    }

    #[test]
    fn query_and_outline() {
        let t = r#"{"items":[{"id":1,"p":{"price":2}},{"id":3,"price":4}],"x y":true}"#;
        let q = |p: &str| query(t, p).map(|(s, n)| (minify(&s).unwrap_or_default(), n)).unwrap();
        assert_eq!(q("$.items[0].id"), ("1".into(), 1));
        assert_eq!(q("items[*].id"), ("[1,3]".into(), 2));
        assert_eq!(q("..price"), ("[2,4]".into(), 2));
        assert_eq!(q("items[-1].price"), ("4".into(), 1));
        assert_eq!(q("$[\"x y\"]"), ("true".into(), 1));
        assert_eq!(query(t, "$.none").unwrap(), (String::new(), 0));
        assert!(query(t, "items[").is_err() && query(t, "a..").is_err());
        let o = outline(t).unwrap();
        assert_eq!((o[0].label.as_str(), o[0].preview.as_str()), ("$", "{ 2 }"));
        assert_eq!((o[1].label.as_str(), o[1].depth, o[1].at), ("items", 1, 1));
        assert_eq!(o.last().unwrap().preview, "true");
    }

    #[test]
    fn compare_ignores_order_and_layout() {
        assert_eq!(compare("{\"a\":1.0,\"b\":\"\\u0041\"}", "{\n \"b\": \"A\", \"a\": 1 }").unwrap(), vec![]);
        let c = compare("{\"a\":[1,2],\"g\":1,\"n\":12345678901234567890}", "{\"a\":[1,3,4],\"h\":{},\"n\":12345678901234567891}").unwrap();
        assert_eq!(c, vec![
            Change::Changed("$.a[1]".into(), "2".into(), "3".into()),
            Change::Added("$.a[2]".into(), "4".into()),
            Change::Removed("$.g".into(), "1".into()),
            Change::Changed("$.n".into(), "12345678901234567890".into(), "12345678901234567891".into()),
            Change::Added("$.h".into(), "{}".into()),
        ]);
        assert!(compare("{}", "{").unwrap_err().0);
    }

    #[test]
    fn path_of_a_place() {
        let text = "{\"items\": [ {\"n\": 1}, {\"x y\": [true]} ]}";
        let at = |s: &str| text.find(s).unwrap();
        assert_eq!(path_at(text, at("1}")).unwrap(), "$.items[0].n");
        assert_eq!(path_at(text, at("true")).unwrap(), "$.items[1][\"x y\"][0]");
        assert_eq!(path_at(text, 0).unwrap(), "$");
    }

    // ----- realistic files -----

    const SAMPLES: &[(&str, &str, Flavor)] = &[
        ("package", include_str!("../../tests/fixtures/json/package.json"), Flavor::Json),
        ("tsconfig", include_str!("../../tests/fixtures/json/tsconfig.jsonc"), Flavor::Jsonc),
        ("api", include_str!("../../tests/fixtures/json/api-response.json"), Flavor::Json),
        ("geojson", include_str!("../../tests/fixtures/json/geojson.json"), Flavor::Json),
        ("odd-keys", include_str!("../../tests/fixtures/json/odd-keys.json"), Flavor::Json),
    ];

    fn same_data(a: &str, b: &str) -> bool {
        compare(a, b).is_ok_and(|c| c.is_empty())
    }

    fn path_of(labels: &[String]) -> String {
        let mut p = String::from("$");
        for l in labels {
            if l.starts_with('[') && l.ends_with(']') && l[1..l.len() - 1].chars().all(|c| c.is_ascii_digit()) {
                p.push_str(l);
            } else {
                let plain = l.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') && l.chars().all(|c| c.is_alphanumeric() || c == '_');
                p.push_str(&if plain { format!(".{l}") } else { format!("[{}]", escape(l)) });
            }
        }
        p
    }

    #[test]
    fn samples_survive_every_text_function() {
        for (name, src, flavor) in SAMPLES {
            assert_eq!(check(src, *flavor), None, "{name}");
            let plain = if *flavor == Flavor::Jsonc { strip_comments(src).unwrap_or_else(|e| panic!("{name}: strip {e:?}")) } else { (*src).to_owned() };
            assert_eq!(check(&plain, Flavor::Json), None, "{name}: no comments or trailing commas left");
            assert!(same_data(src, &plain), "{name}: stripping keeps the data");
            let f = format(&plain).unwrap_or_else(|e| panic!("{name}: format {e:?}"));
            assert!(same_data(&plain, &f), "{name}: format keeps the data");
            assert_eq!(format(&f).unwrap_or_default(), f, "{name}: format twice is the same");
            let m = minify(&f).unwrap_or_default();
            assert_eq!(minify(&plain).unwrap_or_default(), m, "{name}: minify of the original and of the formatted text agree");
            assert!(same_data(&m, &f), "{name}: minify keeps the data");
            let sorted = sort_keys(&plain).unwrap_or_else(|e| panic!("{name}: sort {e:?}"));
            assert!(same_data(&plain, &sorted), "{name}: sort keeps the data");
            assert_eq!(sort_keys(&sorted).unwrap_or_default(), sorted, "{name}: sorting twice is the same");
            assert_eq!(unescape(&escape(src)).unwrap_or_default(), *src, "{name}: escape and unescape");
            let crlf = plain.replace('\n', "\r\n");
            assert!(same_data(&format(&crlf).unwrap_or_default(), &plain), "{name}: CRLF");
        }
    }

    #[test]
    fn samples_outline_paths_and_queries_agree() {
        for (name, src, flavor) in SAMPLES {
            let plain = if *flavor == Flavor::Jsonc { strip_comments(src).unwrap_or_default() } else { (*src).to_owned() };
            for text in [plain.clone(), format(&plain).unwrap_or_default(), minify(&plain).unwrap_or_default()] {
                let nodes = outline(&text).unwrap_or_else(|e| panic!("{name}: outline {e:?}"));
                assert!(nodes.len() > 1, "{name}");
                let mut labels: Vec<String> = Vec::new();
                for n in nodes.iter().skip(1) {
                    labels.truncate(n.depth - 1);
                    labels.push(n.label.clone());
                    let want = path_of(&labels);
                    assert_eq!(path_at(&text, n.at).as_deref(), Ok(want.as_str()), "{name}: path at byte {}", n.at);
                    let (_, count) = query(&text, &want).unwrap_or_else(|e| panic!("{name}: query {want}: {e:?}"));
                    assert!(count >= 1, "{name}: query {want} finds the entry");
                }
            }
        }
    }

    #[test]
    fn samples_go_through_yaml_and_back() {
        for (name, src, flavor) in SAMPLES {
            let plain = if *flavor == Flavor::Jsonc { strip_comments(src).unwrap_or_default() } else { (*src).to_owned() };
            let y = crate::core::yamltools::from_json(&plain).unwrap_or_else(|e| panic!("{name}: to yaml {e:?}"));
            let back = crate::core::yamltools::to_json(&y).unwrap_or_else(|e| panic!("{name}: from yaml {e:?}\n{y}"));
            assert!(same_data(&plain, &back), "{name}: YAML round trip\n{y}\n{back}");
        }
    }

    #[test]
    fn json_lines_round_trip() {
        let l = include_str!("../../tests/fixtures/json/events.jsonl");
        assert_eq!(check(l, Flavor::Lines), None);
        let a = lines_to_array(l).unwrap_or_default();
        assert_eq!(check(&a, Flavor::Json), None);
        let back = array_to_lines(&a).unwrap_or_default();
        assert_eq!(back.lines().count(), 3);
        assert!(back.lines().zip(l.lines()).all(|(x, y)| same_data(x, y)), "{back}");
    }

    #[test]
    fn a_large_document_is_handled_quickly() {
        let rows: Vec<String> = (0..4000).map(|i| format!("{{\"id\":{i},\"name\":\"item {i}\",\"tags\":[\"a\",\"b\"],\"price\":{i}.5,\"meta\":{{\"k\":{{\"x\":[1,2,3]}}}}}}")).collect();
        let big = format!("[{}]", rows.join(","));
        let start = std::time::Instant::now();
        let f = format(&big).unwrap_or_default();
        assert!(f.lines().count() > 25_000, "{} lines", f.lines().count());
        assert_eq!(check(&f, Flavor::Json), None);
        assert!(outline(&f).is_ok_and(|o| o.len() > 20_000 || o.len() == jsontools_limit()));
        assert!(sort_keys(&f).is_ok());
        assert!(query(&f, "$[*].id").is_ok_and(|r| r.1 == 4000));
        assert!(path_at(&f, f.len() - 10).is_ok());
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "took {:?}", start.elapsed());
        eprintln!("large JSON ({} lines): {:?}", f.lines().count(), start.elapsed());
    }

    fn jsontools_limit() -> usize {
        OUTLINE_LIMIT
    }

    #[test]
    fn queries_read_escaped_names() {
        let src = r#"{"quote\"d":1,"a\\b":2,"it's":3,"x":{"y z":4}}"#;
        assert_eq!(query(src, r#"$["quote\"d"]"#).map(|r| r.1), Ok(1));
        assert_eq!(query(src, r#"$["a\\b"]"#).map(|r| r.1), Ok(1));
        assert_eq!(query(src, "$[\"it's\"]").map(|r| r.1), Ok(1));
        assert_eq!(query(src, "$['it\\'s']").map(|r| r.1), Ok(0), "single quotes are taken as written");
        assert_eq!(query(src, "x[\"y z\"]").map(|r| r.1), Ok(1));
    }

    #[test]
    fn lint_finds_duplicate_names_and_big_integers() {
        let f = lint("{\n  \"a\": 1,\n  \"a\": 2,\n  \"id\": 12345678901234567890,\n  \"ok\": 9007199254740991\n}");
        assert_eq!(f.len(), 2, "{f:?}");
        assert_eq!((f[0].line, f[0].col), (3, 3));
        assert!(f[0].what.contains("used twice") && f[1].what.contains("larger than 2^53") && f[1].line == 4);
        assert!(lint("{\"a\":{\"a\":1}}").is_empty(), "the same name at two levels is fine");
        assert!(lint("{\"a\":").first().is_some_and(|f| f.line == 1));
    }

    #[test]
    fn repair_turns_python_and_javascript_into_json() {
        let src = "{'name': 'it\\'s', \"q\": \u{201c}curly\u{201d}, ok: True, no: False, none: None, // c\n list: [1, 2,], /* b */ 'x': \"y\",}";
        let fixed = repair(src);
        assert_eq!(check(&fixed, Flavor::Json), None, "{fixed}");
        assert!(same_data(&fixed, r#"{"name":"it's","q":"curly","ok":true,"no":false,"none":null,"list":[1,2],"x":"y"}"#), "{fixed}");
        let json = "{\"a\": [1, 2.5, \"x, y\", null, true]}";
        assert_eq!(repair(json), json, "JSON stays as it is");
    }
}
