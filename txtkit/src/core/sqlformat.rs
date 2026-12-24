//! SQL text tools that need to know what is a string, a comment, a quoted name and a word:
//! upper or lower case keywords, quoting and unquoting names, removing comments, indenting a
//! statement, and turning a script into a string of a programming language and back. Not a full
//! parser: statements with unusual syntax may be laid out plainly, but the text of strings,
//! comments and names is never changed except by the commands that say so. No UI code.

use super::sqltools::Dialect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Space,
    LineComment,
    BlockComment,
    /// `'text'`, also after `N` or `E`.
    Str,
    /// `"name"`, `[name]`, `` `name` ``.
    Quoted,
    Word,
    Number,
    Punct,
}

#[derive(Debug, Clone, Copy)]
struct Tok<'a> {
    kind: Kind,
    text: &'a str,
}

fn tokenize(src: &str) -> Vec<Tok<'_>> {
    let mut toks = Vec::new();
    let b = src.as_bytes();
    let mut i = 0;
    let end_of = |from: usize, close: u8, double: bool| -> usize {
        let mut j = from;
        while j < b.len() {
            if b[j] == close {
                if double && b.get(j + 1) == Some(&close) {
                    j += 2;
                    continue;
                }
                return j + 1;
            }
            j += 1;
        }
        b.len()
    };
    while i < b.len() {
        let c = b[i];
        let start = i;
        let kind = if c.is_ascii_whitespace() {
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            Kind::Space
        } else if c == b'-' && b.get(i + 1) == Some(&b'-') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            Kind::LineComment
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i = src[i + 2..].find("*/").map_or(b.len(), |p| i + 2 + p + 2);
            Kind::BlockComment
        } else if c == b'\'' {
            i = end_of(i + 1, b'\'', true);
            Kind::Str
        } else if c == b'"' || c == b'`' {
            i = end_of(i + 1, c, true);
            Kind::Quoted
        } else if c == b'[' {
            i = end_of(i + 1, b']', true);
            Kind::Quoted
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.') {
                i += 1;
            }
            Kind::Number
        } else if c.is_ascii_alphabetic() || c == b'_' || c == b'#' || c == b'@' || c >= 0x80 {
            i += src[i..].chars().next().map_or(1, char::len_utf8);
            while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'$' | b'#' | b'@') || b[i] >= 0x80) {
                i += src[i..].chars().next().map_or(1, char::len_utf8);
            }
            Kind::Word
        } else {
            i += src[i..].chars().next().map_or(1, char::len_utf8);
            Kind::Punct
        };
        toks.push(Tok { kind, text: &src[start..i] });
    }
    // A prefix such as N or E belongs to the string after it.
    let mut merged: Vec<Tok> = Vec::with_capacity(toks.len());
    for t in toks {
        if t.kind == Kind::Str {
            if let Some(p) = merged.last().copied().filter(|p| p.kind == Kind::Word && matches!(p.text, "N" | "n" | "E" | "e" | "B" | "b" | "X" | "x") && std::ptr::eq(p.text.as_ptr().wrapping_add(p.text.len()), t.text.as_ptr())) {
                let start = p.text.as_ptr() as usize - src.as_ptr() as usize;
                merged.pop();
                merged.push(Tok { kind: Kind::Str, text: &src[start..start + p.text.len() + t.text.len()] });
                continue;
            }
        }
        merged.push(t);
    }
    merged
}

const KEYWORDS: &[&str] = &[
    "ADD", "ALL", "ALTER", "AND", "ANY", "AS", "ASC", "BEGIN", "BETWEEN", "BY", "CASE", "CAST", "CHECK", "COLUMN", "COMMIT", "CONSTRAINT", "CREATE", "CROSS", "CURRENT", "DATABASE", "DECLARE", "DEFAULT",
    "DELETE", "DESC", "DISTINCT", "DROP", "ELSE", "END", "ESCAPE", "EXCEPT", "EXEC", "EXECUTE", "EXISTS", "FALSE", "FETCH", "FOR", "FOREIGN", "FROM", "FULL", "FUNCTION", "GRANT", "GROUP", "HAVING", "IF",
    "ILIKE", "IN", "INDEX", "INNER", "INSERT", "INTERSECT", "INTO", "IS", "JOIN", "KEY", "LEFT", "LIKE", "LIMIT", "MERGE", "NATURAL", "NOT", "NULL", "OFFSET", "ON", "OR", "ORDER", "OUTER", "OVER",
    "PARTITION", "PRIMARY", "PROCEDURE", "REFERENCES", "RETURN", "RETURNS", "REVOKE", "RIGHT", "ROLLBACK", "ROW", "ROWS", "SELECT", "SET", "TABLE", "THEN", "TOP", "TRIGGER", "TRUE", "TRUNCATE", "UNION",
    "UNIQUE", "UPDATE", "USING", "VALUES", "VIEW", "WHEN", "WHERE", "WHILE", "WITH",
];

fn is_keyword(w: &str) -> bool {
    let up = w.to_ascii_uppercase();
    KEYWORDS.binary_search(&up.as_str()).is_ok()
}

/// Keywords in upper or lower case; strings, comments, names and other words stay as written.
pub fn keyword_case(sql: &str, upper: bool) -> String {
    let toks = tokenize(sql);
    toks.iter()
        .map(|t| match t.kind {
            Kind::Word if is_keyword(t.text) => if upper { t.text.to_uppercase() } else { t.text.to_lowercase() },
            _ => t.text.to_owned(),
        })
        .collect()
}

/// The text without comments. A line that held only a comment goes with it; at the end of a
/// line the blanks before the comment go too.
pub fn strip_comments(sql: &str) -> String {
    let toks = tokenize(sql);
    let mut out = String::new();
    let mut drop_break = false;
    for (i, t) in toks.iter().enumerate() {
        if matches!(t.kind, Kind::LineComment | Kind::BlockComment) {
            let line_start = out.rfind('\n').map_or(0, |p| p + 1);
            let at_end = toks.get(i + 1).is_none_or(|n| n.kind == Kind::Space && n.text.contains('\n') && n.text.trim_start_matches([' ', '\t', '\r']).starts_with('\n'));
            if at_end && out[line_start..].trim().is_empty() {
                out.truncate(line_start);
                drop_break = true;
            } else if at_end {
                let kept = out.trim_end_matches([' ', '\t']).len();
                out.truncate(kept);
            }
            continue;
        }
        if t.kind == Kind::Space && drop_break {
            drop_break = false;
            // Remove the line break that ended the comment line.
            if let Some(p) = t.text.find('\n') {
                out.push_str(&t.text[p + 1..]);
                continue;
            }
        }
        drop_break = false;
        out.push_str(t.text);
    }
    out
}

fn plain_word(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') && s.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// The inner text of a quoted name.
fn unquoted(t: &str) -> String {
    let inner = &t[1..t.len().saturating_sub(1).max(1)];
    match t.as_bytes()[0] {
        b'"' => inner.replace("\"\"", "\""),
        b'`' => inner.replace("``", "`"),
        _ => inner.replace("]]", "]"),
    }
}

fn quote_name(name: &str, d: Dialect) -> String {
    match d {
        Dialect::TSql => format!("[{}]", name.replace(']', "]]")),
        Dialect::MySql | Dialect::MariaDb => format!("`{}`", name.replace('`', "``")),
        _ => format!("\"{}\"", name.replace('"', "\"\"")),
    }
}

/// Names written in quotes lose them when they are plain words and no keyword. Returns the text
/// and how many names changed.
pub fn unquote_names(sql: &str) -> (String, usize) {
    let mut n = 0;
    let out = tokenize(sql)
        .iter()
        .map(|t| {
            if t.kind == Kind::Quoted {
                let name = unquoted(t.text);
                if plain_word(&name) && !is_keyword(&name) {
                    n += 1;
                    return name;
                }
            }
            t.text.to_owned()
        })
        .collect();
    (out, n)
}

/// Names written in the quotes of another dialect, or in none, are written in the quotes of `d`.
/// With `all` every bare word that is no keyword, number or function name is quoted too (meant for
/// lists of column names). Returns the text and how many names changed.
pub fn quote_names(sql: &str, d: Dialect, all: bool) -> (String, usize) {
    let toks = tokenize(sql);
    let mut n = 0;
    let mut out = String::new();
    for (i, t) in toks.iter().enumerate() {
        let next = toks[i + 1..].iter().find(|x| x.kind != Kind::Space);
        match t.kind {
            Kind::Quoted => {
                let q = quote_name(&unquoted(t.text), d);
                n += usize::from(q != t.text);
                out.push_str(&q);
            }
            Kind::Word if all && !is_keyword(t.text) && !next.is_some_and(|x| x.text == "(") && !matches!(t.text.to_ascii_uppercase().as_str(), "DUAL" | "N") => {
                n += 1;
                out.push_str(&quote_name(t.text, d));
            }
            _ => out.push_str(t.text),
        }
    }
    (out, n)
}

// ---- indenting ----

/// Number of words of the clause keyword at `at` (`GROUP BY` is two), or `None`.
fn clause_len(words: &[String], at: usize) -> Option<usize> {
    let w = |k: usize| words.get(at + k).map(String::as_str).unwrap_or("");
    match w(0) {
        "SELECT" | "FROM" | "WHERE" | "HAVING" | "VALUES" | "SET" | "UPDATE" | "LIMIT" | "OFFSET" | "WITH" | "ON" | "USING" | "RETURNING" => Some(1),
        "GROUP" | "ORDER" if w(1) == "BY" => Some(2),
        "INSERT" if w(1) == "INTO" => Some(2),
        "DELETE" if w(1) == "FROM" => Some(2),
        "UNION" | "INTERSECT" | "EXCEPT" => Some(if w(1) == "ALL" { 2 } else { 1 }),
        "JOIN" => Some(1),
        "INNER" | "CROSS" | "NATURAL" if w(1) == "JOIN" => Some(2),
        "LEFT" | "RIGHT" | "FULL" if w(1) == "JOIN" => Some(2),
        "LEFT" | "RIGHT" | "FULL" if w(1) == "OUTER" && w(2) == "JOIN" => Some(3),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    /// A bracket of a subquery: its content is indented on lines of its own.
    Sub,
    /// A bracket of a call, a list or a condition: stays on the line.
    Inline,
}

/// The statements with a clause per line and the items of long lists on lines of their own, indented
/// by `indent` spaces. Strings, names and comments are kept; line breaks and blanks between words
/// are replaced. A line comment keeps the rest of its line.
pub fn format(sql: &str, indent: usize) -> String {
    let toks: Vec<Tok> = tokenize(sql).into_iter().filter(|t| t.kind != Kind::Space).collect();
    let words: Vec<String> = toks.iter().map(|t| if t.kind == Kind::Word { t.text.to_ascii_uppercase() } else { String::new() }).collect();
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut level = 0usize;
    let mut stack: Vec<Group> = Vec::new();
    let mut clause = "";
    let mut list_mode = false;
    let pad = |l: usize| " ".repeat(l * indent);
    let flush = |cur: &mut String, lines: &mut Vec<String>| {
        if !cur.trim().is_empty() {
            lines.push(std::mem::take(cur).trim_end().to_owned());
        } else {
            cur.clear();
        }
    };
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i];
        let top_level = stack.last() != Some(&Group::Inline);
        if t.kind == Kind::Word {
            if let (Some(n), true) = (clause_len(&words, i), top_level) {
                flush(&mut cur, &mut lines);
                cur = pad(level);
                cur.push_str(&toks[i..i + n].iter().map(|x| x.text).collect::<Vec<_>>().join(" "));
                clause = match words[i].as_str() {
                    "SELECT" | "SET" | "VALUES" => "list",
                    "GROUP" | "ORDER" => "list",
                    "WHERE" | "HAVING" | "ON" => "cond",
                    _ => "",
                };
                // A list is spread over several lines when it holds a comma at this bracket level.
                list_mode = false;
                if clause == "list" {
                    let mut depth = 0i32;
                    for (k, x) in toks.iter().enumerate().skip(i + n) {
                        match x.text {
                            "(" => depth += 1,
                            ")" => {
                                depth -= 1;
                                if depth < 0 {
                                    break;
                                }
                            }
                            "," if depth == 0 => {
                                list_mode = true;
                                break;
                            }
                            ";" if depth == 0 => break,
                            _ if depth == 0 && x.kind == Kind::Word && clause_len(&words, k).is_some() => break,
                            _ => {}
                        }
                    }
                    if list_mode {
                        flush(&mut cur, &mut lines);
                        cur = pad(level + 1);
                    }
                }
                i += n;
                continue;
            }
            if clause == "cond" && top_level && matches!(words[i].as_str(), "AND" | "OR") {
                flush(&mut cur, &mut lines);
                cur = format!("{}{}", pad(level + 1), t.text);
                i += 1;
                continue;
            }
        }
        match t.text {
            "(" if t.kind == Kind::Punct => {
                let sub = toks.get(i + 1).is_some_and(|n| matches!(words[i + 1].as_str(), "SELECT" | "WITH") && n.kind == Kind::Word);
                let glue = cur.is_empty() || cur.ends_with(['(', ' ', '.']) || i > 0 && toks[i - 1].kind == Kind::Word && !is_keyword(toks[i - 1].text) && !sub;
                if !glue {
                    cur.push(' ');
                }
                cur.push('(');
                if sub {
                    stack.push(Group::Sub);
                    flush(&mut cur, &mut lines);
                    level += 1;
                    cur = pad(level);
                } else {
                    stack.push(Group::Inline);
                }
            }
            ")" if t.kind == Kind::Punct => match stack.pop() {
                Some(Group::Sub) => {
                    flush(&mut cur, &mut lines);
                    level = level.saturating_sub(1);
                    cur = format!("{})", pad(level));
                }
                _ => cur.push(')'),
            },
            "," if t.kind == Kind::Punct => {
                cur.push(',');
                if top_level && list_mode {
                    flush(&mut cur, &mut lines);
                    cur = pad(level + 1);
                }
            }
            ";" if t.kind == Kind::Punct => {
                cur.push(';');
                flush(&mut cur, &mut lines);
                level = 0;
                stack.clear();
                clause = "";
                list_mode = false;
                if i + 1 < toks.len() {
                    lines.push(String::new());
                }
            }
            "." if t.kind == Kind::Punct => cur.push('.'),
            _ => {
                let prev_dot = i > 0 && toks[i - 1].text == "." && toks[i - 1].kind == Kind::Punct;
                let no_space = cur.trim().is_empty() || cur.ends_with(['(', '.', ' ']) || prev_dot;
                if !no_space {
                    cur.push(' ');
                }
                cur.push_str(t.text);
                if t.kind == Kind::LineComment {
                    flush(&mut cur, &mut lines);
                    cur = pad(level + usize::from(list_mode));
                }
            }
        }
        i += 1;
    }
    flush(&mut cur, &mut lines);
    lines.join("\n")
}

// ---- script and program string ----

/// Languages whose string literals a script can be written into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    /// `"line" +` with `\\` and `\"`: C#, Java, JavaScript, TypeScript.
    Quoted,
    /// `@"line"` with doubled quotes (C# verbatim string), lines joined by a line break.
    Verbatim,
    /// Python: one parenthesised block of `"line\n"` strings.
    Python,
}

pub const PROGRAMS: [(Program, &str); 3] = [(Program::Quoted, "\"line\" + (C#, Java, JavaScript)"), (Program::Verbatim, "@\"...\" (C# verbatim)"), (Program::Python, "(\"line\\n\" ...) (Python)")];

fn escaped(line: &str) -> String {
    line.replace('\\', "\\\\").replace('"', "\\\"").replace('\t', "\\t")
}

/// The lines of a script as the text of a program string.
pub fn to_program(lines: &[String], p: Program) -> Vec<String> {
    let n = lines.len();
    match p {
        Program::Quoted => lines.iter().enumerate().map(|(i, l)| format!("\"{}{}\"{}", escaped(l), if i + 1 < n { " " } else { "" }, if i + 1 < n { " +" } else { ";" })).collect(),
        Program::Verbatim => lines
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let body = l.replace('"', "\"\"");
                match (i, n) {
                    (_, 1) => format!("@\"{body}\";"),
                    (0, _) => format!("@\"{body}"),
                    (k, _) if k + 1 == n => format!("{body}\";"),
                    _ => body,
                }
            })
            .collect(),
        Program::Python => {
            let mut out = vec!["(".to_owned()];
            out.extend(lines.iter().map(|l| format!("    \"{}\\n\"", escaped(l))));
            out.push(")".to_owned());
            out
        }
    }
}

fn unescape_quoted(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => {}
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

/// The text of the program string back as the lines of a script. Lines without string
/// literals are an error.
pub fn from_program(lines: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    let text = lines.join("\n");
    let t = text.trim();
    if let Some(rest) = t.strip_prefix("@\"").or_else(|| t.strip_prefix("$@\"")) {
        let body = rest.trim_end().trim_end_matches(';').trim_end();
        let body = body.strip_suffix('"').ok_or("The verbatim string does not end with a quote")?;
        return Ok(body.replace("\"\"", "\"").split('\n').map(str::to_owned).collect());
    }
    for line in lines {
        let l = line.trim();
        let Some(start) = l.find('"') else {
            if l.is_empty() || matches!(l, "(" | ")" | "+" | ");" | ";") {
                continue;
            }
            return Err(format!("This line holds no string in quotes: {l}"));
        };
        let end = l.rfind('"').filter(|&e| e > start).ok_or("A string is not closed on one line")?;
        let mut s = unescape_quoted(&l[start + 1..end]);
        if s.ends_with('\n') {
            s.pop();
        }
        // A line that continues with `+` got one blank so the joined text keeps its words apart.
        if l[end + 1..].trim_start().starts_with('+') && s.ends_with(' ') {
            s.pop();
        }
        out.push(s);
    }
    if out.is_empty() { Err("There is no string to read".into()) } else { Ok(out) }
}

/// Words that are only safe as names between quotes.
const RESERVED_NAMES: &[&str] = &["CHECK", "COLUMN", "CURRENT", "DATABASE", "DEFAULT", "FUNCTION", "GROUP", "INDEX", "KEY", "LIMIT", "OFFSET", "ORDER", "PROCEDURE", "ROW", "ROWS", "TABLE", "TOP", "TRIGGER", "USER", "VALUES", "VIEW"];

/// Joins written with a comma in `FROM`, and reserved words used as names after `FROM`, `JOIN`,
/// `INTO`, `UPDATE` or `AS`.
fn name_lint(toks: &[Tok<'_>], out: &mut Vec<(usize, String)>) {
    let mut line = 1;
    let mut depth = 0i32;
    // Bracket depth of each `FROM` list that is still open.
    let mut froms: Vec<i32> = Vec::new();
    let mut prev = String::new();
    for t in toks {
        match t.kind {
            Kind::Word => {
                let w = t.text.to_ascii_uppercase();
                if matches!(prev.as_str(), "FROM" | "JOIN" | "INTO" | "UPDATE" | "AS") && RESERVED_NAMES.binary_search(&w.as_str()).is_ok() {
                    out.push((line, format!("{} is a reserved word; quote it when it is a name", t.text)));
                }
                if w == "FROM" {
                    froms.push(depth);
                } else if matches!(w.as_str(), "WHERE" | "GROUP" | "ORDER" | "HAVING" | "UNION" | "SELECT" | "SET" | "LIMIT") && froms.last() == Some(&depth) {
                    froms.pop();
                }
                prev = w;
            }
            Kind::Punct => {
                match t.text {
                    "(" => depth += 1,
                    ")" => {
                        depth -= 1;
                        while froms.last().is_some_and(|&d| d > depth) {
                            froms.pop();
                        }
                    }
                    ";" => froms.clear(),
                    "," if froms.last() == Some(&depth) => {
                        out.push((line, "tables joined with a comma; write JOIN ... ON so a missing condition shows".into()));
                        froms.pop();
                    }
                    _ => {}
                }
                prev.clear();
            }
            Kind::Space | Kind::LineComment | Kind::BlockComment => {}
            _ => prev.clear(),
        }
        line += t.text.matches('\n').count();
    }
}

/// One statement of a script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    /// Byte range, without blanks and comments before it.
    pub start: usize,
    pub end: usize,
    pub line: usize,
    /// `SELECT`, `UPDATE`, `CREATE TABLE`, ...
    pub kind: String,
    /// The first table or object it names, if any.
    pub object: String,
}

/// The statements, ended by `;` or a `GO` line.
pub fn statements(sql: &str) -> Vec<Statement> {
    let toks = tokenize(sql);
    let mut out = Vec::new();
    let mut part: Vec<(usize, Tok<'_>)> = Vec::new();
    let mut at = 0;
    // Line of a byte position, counted on from the statement before.
    let mut counted = (0, 1);
    let mut finish = |part: &mut Vec<(usize, Tok<'_>)>, out: &mut Vec<Statement>| {
        let code: Vec<&(usize, Tok<'_>)> = part.iter().filter(|(_, t)| !matches!(t.kind, Kind::Space | Kind::LineComment | Kind::BlockComment)).collect();
        if let (Some(first), Some(last)) = (code.first(), code.last()) {
            let upper: Vec<String> = code.iter().map(|(_, t)| t.text.to_ascii_uppercase()).collect();
            let mut kind = upper[0].clone();
            if matches!(kind.as_str(), "CREATE" | "ALTER" | "DROP") {
                if let Some(w) = upper.get(1) {
                    kind = format!("{kind} {w}");
                }
            }
            let after = |w: &str| upper.iter().position(|u| u == w).map(|i| i + 1);
            let name_at = match upper[0].as_str() {
                "UPDATE" => Some(1),
                "INSERT" | "MERGE" => after("INTO").or(Some(1)),
                "DELETE" | "SELECT" => after("FROM"),
                "CREATE" | "ALTER" | "DROP" | "TRUNCATE" => Some(2),
                "EXEC" | "EXECUTE" => Some(1),
                _ => None,
            };
            let mut object = String::new();
            if let Some(mut i) = name_at {
                while upper.get(i).is_some_and(|u| matches!(u.as_str(), "IF" | "NOT" | "EXISTS" | "OR" | "REPLACE")) {
                    i += 1;
                }
                // A name may be qualified: `dbo.[t]`.
                while let Some((_, t)) = code.get(i) {
                    if !matches!(t.kind, Kind::Word | Kind::Quoted) {
                        break;
                    }
                    object.push_str(t.text);
                    match code.get(i + 1) {
                        Some((_, dot)) if dot.text == "." => {
                            object.push('.');
                            i += 2;
                        }
                        _ => break,
                    }
                }
            }
            counted = (first.0, counted.1 + sql[counted.0..first.0].matches('\n').count());
            let line = counted.1;
            out.push(Statement { start: first.0, end: last.0 + last.1.text.len(), line, kind, object });
        }
        part.clear();
    };
    let mut depth = 0i32;
    for t in toks {
        let start = at;
        at += t.text.len();
        match t.text {
            "(" => depth += 1,
            ")" => depth -= 1,
            _ => {}
        }
        let go = t.kind == Kind::Word && t.text.eq_ignore_ascii_case("GO") && sql[..start].rsplit('\n').next().is_some_and(|s| s.trim().is_empty()) && sql[at..].split('\n').next().is_some_and(|s| s.trim().is_empty());
        if go || (t.text == ";" && depth <= 0) {
            finish(&mut part, &mut out);
            depth = 0;
        } else {
            part.push((start, t));
        }
    }
    finish(&mut part, &mut out);
    out
}

/// What a script does: statements by kind and the objects they name.
pub fn overview(sql: &str) -> String {
    let list = statements(sql);
    let mut kinds: std::collections::BTreeMap<&str, usize> = Default::default();
    list.iter().for_each(|s| *kinds.entry(&s.kind).or_default() += 1);
    let mut out = format!("SQL overview: {} statement(s), {} line(s)\n{}\n\n", list.len(), sql.lines().count(), kinds.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", "));
    for s in &list {
        out.push_str(&format!("Line {}: {} {}\n", s.line, s.kind, s.object));
    }
    out
}

/// The statement at byte offset `at` (or the one before it) on one line, without comments.
pub fn one_line(sql: &str, at: usize) -> Option<String> {
    let list = statements(sql);
    let s = list.iter().rev().find(|s| s.start <= at).or_else(|| list.first())?;
    let mut out = String::new();
    for t in tokenize(&sql[s.start..s.end]) {
        match t.kind {
            Kind::Space | Kind::LineComment | Kind::BlockComment => {
                if !out.ends_with(' ') && !out.is_empty() {
                    out.push(' ');
                }
            }
            _ => out.push_str(t.text),
        }
    }
    Some(out.trim_end().to_owned())
}

/// Risks in a script: `UPDATE` or `DELETE` without `WHERE`, `= NULL` and `<> NULL` (always unknown), `SELECT *`,
/// `DROP` and `TRUNCATE`, and a string, bracket or comment that is never closed. (line, what), lines from 1.
pub fn lint(sql: &str) -> Vec<(usize, String)> {
    let toks = tokenize(sql);
    let mut out = Vec::new();
    let mut line = 1;
    let (mut depth, mut stmt_kind, mut stmt_line, mut has_where) = (0i32, String::new(), 1, false);
    let mut prev_punct = String::new();
    let flush = |kind: &str, at: usize, has_where: bool, out: &mut Vec<(usize, String)>| {
        if (kind == "UPDATE" || kind == "DELETE") && !has_where {
            out.push((at, format!("{kind} without WHERE changes every row")));
        }
    };
    for (i, t) in toks.iter().enumerate() {
        match t.kind {
            Kind::Word => {
                let w = t.text.to_ascii_uppercase();
                if stmt_kind.is_empty() && matches!(w.as_str(), "UPDATE" | "DELETE" | "SELECT" | "INSERT" | "DROP" | "TRUNCATE") {
                    stmt_kind = w.clone();
                    stmt_line = line;
                    has_where = false;
                    if w == "DROP" || w == "TRUNCATE" {
                        out.push((line, format!("{w} removes data or objects for good")));
                    }
                }
                if w == "WHERE" {
                    has_where = true;
                }
                if w == "NULL" && matches!(prev_punct.as_str(), "=" | "<>" | "!=") {
                    out.push((line, "comparing with NULL using = or <> is always unknown; use IS NULL or IS NOT NULL".into()));
                }
                if w == "SELECT" {
                    let next = toks[i + 1..].iter().find(|x| x.kind != Kind::Space);
                    if next.is_some_and(|x| x.text == "*") {
                        out.push((line, "SELECT * reads every column; name the columns".into()));
                    }
                }
                prev_punct.clear();
            }
            Kind::Punct => {
                match t.text {
                    "(" => depth += 1,
                    ")" => depth -= 1,
                    ";" => {
                        flush(&stmt_kind, stmt_line, has_where, &mut out);
                        stmt_kind.clear();
                    }
                    _ => {}
                }
                if t.text != ";" {
                    prev_punct = t.text.to_owned();
                }
            }
            Kind::Space => {}
            _ => prev_punct.clear(),
        }
        line += t.text.matches('\n').count();
        if t.kind == Kind::Str && !(t.text.len() >= 2 && t.text.ends_with('\'')) {
            out.push((line - t.text.matches('\n').count(), "a string is never closed".into()));
        }
        if t.kind == Kind::BlockComment && !t.text.ends_with("*/") {
            out.push((line - t.text.matches('\n').count(), "a comment is never closed".into()));
        }
    }
    flush(&stmt_kind, stmt_line, has_where, &mut out);
    name_lint(&toks, &mut out);
    if depth > 0 {
        out.push((line, format!("{depth} bracket(s) are never closed")));
    } else if depth < 0 {
        out.push((line, format!("{} closing bracket(s) without an opening one", -depth)));
    }
    out.sort_by_key(|f| f.0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_change_case_and_the_rest_stays() {
        let sql = "select Name, 'select' from t -- where\nwhere x = [select]";
        assert_eq!(keyword_case(sql, true), "SELECT Name, 'select' FROM t -- where\nWHERE x = [select]");
        assert_eq!(keyword_case("SELECT N'A', e'b' FROM x", false), "select N'A', e'b' from x");
    }

    #[test]
    fn comments_go_but_strings_with_dashes_stay() {
        let sql = "-- head\nselect 1 -- one\n, '--x' /* c */, 2\n/* all\nlines */\nfrom t";
        assert_eq!(strip_comments(sql), "select 1\n, '--x' , 2\nfrom t");
    }

    #[test]
    fn names_are_unquoted_and_quoted_for_the_dialect() {
        let (t, n) = unquote_names("select [a], \"b c\", `d`, [select] from [t]");
        assert_eq!((t.as_str(), n), ("select a, \"b c\", d, [select] from t", 3));
        assert_eq!(quote_names("select [a], \"b\" from t", Dialect::MySql, false), ("select `a`, `b` from t".to_owned(), 2));
        assert_eq!(quote_names("a, b, count(x), select", Dialect::Postgres, true), ("\"a\", \"b\", count(\"x\"), select".to_owned(), 3));
    }

    #[test]
    fn a_statement_gets_a_clause_per_line() {
        let sql = "select a, b.c as d, count(*) from t1 left outer join t2 on t1.id = t2.id and t1.x = 1 where a > 1 and (b < 2 or c = 'x;y') group by a order by a desc;select 1";
        let want = "SELECT\n  a,\n  b.c as d,\n  count(*)\nFROM t1\nLEFT OUTER JOIN t2\nON t1.id = t2.id\n  and t1.x = 1\nWHERE a > 1\n  and (b < 2 or c = 'x;y')\nGROUP BY a\nORDER BY a desc;\n\nSELECT 1";
        let got = format(sql, 2);
        let norm = |s: &str| s.lines().map(|l| l.to_owned()).collect::<Vec<_>>();
        // Keywords keep their case; compare ignoring the case of clause words.
        assert_eq!(norm(&got.to_lowercase()), norm(&want.to_lowercase()), "{got}");
    }

    #[test]
    fn subqueries_go_on_lines_of_their_own() {
        let got = format("select * from (select a from t where a in (1, 2)) x", 4);
        assert_eq!(got, "select *\nfrom (\n    select a\n    from t\n    where a in (1, 2)\n) x");
    }

    #[test]
    fn a_script_becomes_a_program_string_and_back() {
        let lines: Vec<String> = ["select \"a\"", "from\tt \\ x"].iter().map(|s| s.to_string()).collect();
        for p in [Program::Quoted, Program::Verbatim, Program::Python] {
            let code = to_program(&lines, p);
            assert_eq!(from_program(&code).unwrap(), lines, "{p:?}: {code:?}");
        }
        assert_eq!(to_program(&lines, Program::Quoted), ["\"select \\\"a\\\" \" +", "\"from\\tt \\\\ x\";"]);
        assert!(from_program(&["nothing here".to_owned()]).is_err());
    }

    // ----- realistic files -----

    const SAMPLES: &[(&str, &str)] = &[
        ("schema", include_str!("../../tests/fixtures/sql/schema.sql")),
        ("report", include_str!("../../tests/fixtures/sql/report.sql")),
        ("tsql", include_str!("../../tests/fixtures/sql/tsql.sql")),
    ];

    fn skeleton(s: &str) -> String {
        s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase()
    }

    /// The quoted strings of a text, in order.
    fn literals(s: &str) -> Vec<String> {
        let (mut out, mut cur, mut inside) = (Vec::new(), String::new(), false);
        let mut it = s.chars().peekable();
        while let Some(c) = it.next() {
            if c == '\'' {
                if inside && it.peek() == Some(&'\'') {
                    cur.push_str("''");
                    it.next();
                } else if inside {
                    out.push(std::mem::take(&mut cur));
                    inside = false;
                } else {
                    inside = true;
                }
            } else if inside {
                cur.push(c);
            }
        }
        out
    }

    #[test]
    fn samples_keep_their_words_and_strings_through_every_function() {
        for (name, src) in SAMPLES {
            let f = format(src, 2);
            assert_eq!(skeleton(&f), skeleton(src), "{name}: format keeps every character but white space");
            assert_eq!(literals(&f), literals(src), "{name}: format keeps the strings");
            assert_eq!(format(&f, 2), f, "{name}: format twice is the same");
            assert_eq!(skeleton(&format(src, 4)), skeleton(src), "{name}: indent 4");
            for upper in [true, false] {
                let k = keyword_case(src, upper);
                assert_eq!(skeleton(&k), skeleton(src), "{name}: case");
                assert_eq!(k.lines().count(), src.lines().count(), "{name}: case keeps the lines");
                assert_eq!(literals(&k), literals(src), "{name}: case keeps the strings");
            }
            let (un, _) = unquote_names(src);
            assert_eq!(literals(&un), literals(src), "{name}: unquote keeps the strings");
            let (qa, _) = quote_names(src, Dialect::Postgres, true);
            assert_eq!(literals(&qa), literals(src), "{name}: quote keeps the strings");
            let bare = strip_comments(src);
            assert!(literals(&bare).iter().all(|l| literals(src).contains(l)), "{name}: strip comments invents no string");
            for p in [Program::Quoted, Program::Verbatim, Program::Python] {
                let lines: Vec<String> = src.lines().map(str::to_owned).collect();
                let prog = to_program(&lines, p);
                assert_eq!(from_program(&prog).unwrap_or_else(|e| panic!("{name}: {p:?}: {e}")), lines, "{name}: {p:?} and back");
            }
        }
        let schema = strip_comments(SAMPLES[0].1);
        assert!(!schema.contains("Shop schema") && !schema.contains("One row per order") && !schema.contains("full name"), "{schema}");
        assert!(schema.contains("'n/a -- not set; see /* docs */'") && schema.contains("'it''s new'") && schema.contains("'Bob; Meier'"), "{schema}");
        let report = strip_comments(SAMPLES[1].1);
        assert!(!report.contains("the label") && report.contains("'rank: '"), "{report}");
    }

    #[test]
    fn samples_convert_between_dialects() {
        use super::super::sqlconvert::convert;
        let t = SAMPLES[2].1;
        let (pg, todo) = convert(t, Dialect::TSql, Dialect::Postgres).unwrap_or_else(|e| panic!("{e}"));
        assert!(!pg.contains('[') && !pg.contains("TOP 10") || todo > 0, "{pg}");
        assert!(pg.contains("LIMIT 10") || todo > 0, "{pg}");
        let (back, _) = convert(&pg, Dialect::Postgres, Dialect::TSql).unwrap_or_default();
        assert!(back.to_lowercase().contains("customers"), "{back}");
        for (_, src) in &SAMPLES[..2] {
            assert!(convert(src, Dialect::Postgres, Dialect::TSql).is_ok());
        }
    }

    #[test]
    fn a_large_script_is_handled_quickly() {
        let big: String = (0..3000).map(|i| format!("SELECT a.id, b.name FROM t{i} a JOIN u b ON a.id = b.id WHERE a.x = 'v{i}' AND b.y IN (1, 2, 3) -- row {i}\nORDER BY a.id;\n")).collect();
        let start = std::time::Instant::now();
        let f = format(&big, 2);
        assert!(f.lines().count() > 9000);
        assert!(keyword_case(&f, true).len() == f.len());
        assert!(strip_comments(&big).len() < big.len());
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "took {:?}", start.elapsed());
        eprintln!("large SQL ({} lines): {:?}", f.lines().count(), start.elapsed());
    }

    #[test]
    fn lint_finds_the_classic_script_risks() {
        let f = lint("SELECT * FROM t WHERE a = NULL;\nUPDATE t SET x = 1;\nDELETE FROM t WHERE id = 5;\nDROP TABLE old;\nSELECT (1 + 2 FROM x;\nSELECT 'open");
        let has = |l: usize, w: &str| f.iter().any(|(n, m)| *n == l && m.contains(w));
        assert!(has(1, "SELECT *") && has(1, "IS NULL") && has(2, "UPDATE without WHERE") && has(4, "DROP") && has(6, "never closed"), "{f:?}");
        assert!(!f.iter().any(|(n, m)| *n == 3 && m.contains("DELETE")), "a DELETE with WHERE is fine");
        assert!(f.iter().any(|(_, m)| m.contains("bracket")), "{f:?}");
        assert!(lint("SELECT id, name FROM t WHERE a IS NULL;").is_empty());
    }
}

#[cfg(test)]
mod statement_tests {
    use super::*;

    const SCRIPT: &str = "-- jobs\nSELECT a, b\nFROM dbo.[t] x, u\nWHERE a = ';';\nUPDATE order SET n = 1 WHERE id = 2;\nCREATE TABLE IF NOT EXISTS s.log (id int, x int)\nGO\n  delete from v where i in (1;2)\n";

    #[test]
    fn statements_their_overview_and_one_line() {
        let s = statements(SCRIPT);
        assert_eq!(s.iter().map(|s| (s.line, s.kind.as_str(), s.object.as_str())).collect::<Vec<_>>(), [(2, "SELECT", "dbo.[t]"), (5, "UPDATE", "order"), (6, "CREATE TABLE", "s.log"), (8, "DELETE", "v")]);
        assert!(overview(SCRIPT).starts_with("SQL overview: 4 statement(s), 8 line(s)\n1 CREATE TABLE, 1 DELETE, 1 SELECT, 1 UPDATE\n"));
        assert_eq!(one_line(SCRIPT, SCRIPT.find("WHERE").unwrap()).unwrap(), "SELECT a, b FROM dbo.[t] x, u WHERE a = ';'");
        assert_eq!(one_line("select 1 -- x\n  , 2", 0).unwrap(), "select 1 , 2");
        assert_eq!(one_line("", 0), None);
    }

    #[test]
    fn lint_finds_comma_joins_and_reserved_names() {
        let msgs = |q: &str| lint(q).into_iter().map(|f| f.1).collect::<Vec<_>>();
        assert!(msgs("select a from t, u where 1=1").iter().any(|m| m.contains("comma")));
        assert!(!msgs("select a, b from t join u on f(t.a, u.a) = 1 where a in (1, 2) order by a, b").iter().any(|m| m.contains("comma")));
        assert!(!msgs("select max(a), b from (select 1 as a, 2 as b) s group by b").iter().any(|m| m.contains("comma")));
        assert!(msgs("select 1 as user from t").iter().any(|m| m.starts_with("user is a reserved word")));
        assert!(!msgs("select cast(a as date) from [order]").iter().any(|m| m.contains("reserved")));
    }
}
