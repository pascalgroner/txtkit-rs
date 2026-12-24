//! CSV and TSV tools: reading and writing with a chosen delimiter and quote character, trimming,
//! quoting per column, column order, a check, and SQL `INSERT` and `UPDATE` statements.
//! No UI code; the dialogs live in `ui::app::csvview`.

use super::highlight::{Cat, Span};
use super::sqltools::{is_plain_number, Dialect};

/// Delimiter and quote character of a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub delim: char,
    pub quote: char,
}

impl Default for Format {
    fn default() -> Self {
        Format { delim: ',', quote: '"' }
    }
}

/// Delimiters offered in the dialogs.
pub const DELIMS: [(char, &str); 4] = [(',', "Comma"), (';', "Semicolon"), ('\t', "Tab"), ('|', "Pipe")];

/// Quote characters offered in the dialogs.
pub const QUOTES: [(char, &str); 2] = [('"', "\" double"), ('\'', "' single")];

/// One field: its text and whether it was written between quotes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Field {
    pub text: String,
    pub quoted: bool,
}

impl Field {
    pub fn new(text: impl Into<String>) -> Field {
        Field { text: text.into(), quoted: false }
    }
}

/// The records of a text, with the line each one starts on (from 1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    pub rows: Vec<Vec<Field>>,
    pub lines: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub line: usize,
    pub what: String,
}

/// How the fields of a column are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Quote {
    /// As they were, and quoted where the text needs it.
    #[default]
    Keep,
    Always,
    /// Only where the text needs it (delimiter, quote or line break inside).
    Needed,
}

/// The most likely delimiter and quote character of a text, from its first lines.
pub fn detect(text: &str) -> Format {
    let text = text.trim_start_matches('\u{feff}');
    let head: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).take(8).collect();
    let count = |d: char| head.iter().map(|l| l.matches(d).count()).sum::<usize>();
    let mut delim = ',';
    let mut best = 0;
    for d in ['\t', ';', '|', ','] {
        if count(d) > best {
            (delim, best) = (d, count(d));
        }
    }
    let boundary = |q: char| head.iter().any(|l| l.starts_with(q) || l.contains(&format!("{delim}{q}")));
    let quote = if boundary('\'') && !boundary('"') { '\'' } else { '"' };
    Format { delim, quote }
}

/// Split a text into records and fields. A quote counts only at the start of a field; inside, the
/// quote character doubled stands for itself. Empty lines are skipped.
pub fn parse(text: &str, f: Format) -> Result<Table, Error> {
    let text = text.trim_start_matches('\u{feff}');
    let mut t = Table::default();
    let (mut record, mut field) = (Vec::new(), String::new());
    let (mut quoted, mut inside) = (false, false);
    let (mut line, mut start, mut opened) = (1, 1, 1);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\n' {
            line += 1;
        }
        if inside {
            if c == f.quote {
                if chars.peek() == Some(&f.quote) {
                    field.push(c);
                    chars.next();
                } else {
                    inside = false;
                }
            } else {
                field.push(c);
            }
        } else if c == f.quote && field.is_empty() && !quoted {
            (quoted, inside, opened) = (true, true, line);
        } else if c == f.delim {
            record.push(Field { text: std::mem::take(&mut field), quoted: std::mem::take(&mut quoted) });
        } else if c == '\n' || (c == '\r' && chars.peek() == Some(&'\n')) {
            if c == '\r' {
                chars.next();
                line += 1;
            }
            if !record.is_empty() || !field.is_empty() || quoted {
                record.push(Field { text: std::mem::take(&mut field), quoted: std::mem::take(&mut quoted) });
                t.rows.push(std::mem::take(&mut record));
                t.lines.push(start);
            }
            start = line;
        } else {
            field.push(c);
        }
    }
    if inside {
        return Err(Error { line: opened, what: "the quoted field is not closed".into() });
    }
    if !record.is_empty() || !field.is_empty() || quoted {
        record.push(Field { text: field, quoted });
        t.rows.push(record);
        t.lines.push(start);
    }
    Ok(t)
}

fn needs_quotes(s: &str, f: Format) -> bool {
    s.contains([f.delim, f.quote, '\n', '\r'])
}

fn field_text(field: &Field, f: Format, q: Quote) -> String {
    let quote = match q {
        Quote::Always => true,
        Quote::Keep => field.quoted || needs_quotes(&field.text, f),
        Quote::Needed => needs_quotes(&field.text, f),
    };
    if !quote {
        return field.text.clone();
    }
    let doubled = field.text.replace(f.quote, &format!("{0}{0}", f.quote));
    format!("{0}{doubled}{0}", f.quote)
}

/// The table as text, records separated by `\n`.
pub fn write(t: &Table, f: Format) -> String {
    write_with(t, f, &[])
}

/// As `write`, with a quote mode per column (missing entries mean `Keep`).
pub fn write_with(t: &Table, f: Format, modes: &[Quote]) -> String {
    let delim = f.delim.to_string();
    t.rows
        .iter()
        .map(|r| r.iter().enumerate().map(|(i, c)| field_text(c, f, modes.get(i).copied().unwrap_or_default())).collect::<Vec<_>>().join(&delim))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The same data in another delimiter and quote character; fields stay quoted as they were.
pub fn convert(text: &str, from: Format, to: Format) -> Result<String, Error> {
    Ok(write(&parse(text, from)?, to))
}

/// Number of fields in the widest record.
pub fn width(t: &Table) -> usize {
    t.rows.iter().map(Vec::len).max().unwrap_or(0)
}

/// Column names: the first record, or `Column N`; blank names get the same.
pub fn names(t: &Table, header: bool) -> Vec<String> {
    (0..width(t))
        .map(|i| match t.rows.first().and_then(|r| r.get(i)) {
            Some(f) if header && !f.text.trim().is_empty() => f.text.trim().to_owned(),
            _ => format!("Column {}", i + 1),
        })
        .collect()
}

/// The first problem: a record with another number of fields than the first one.
pub fn check(text: &str, f: Format) -> Option<(usize, String)> {
    let t = match parse(text, f) {
        Ok(t) => t,
        Err(e) => return Some((e.line, e.what)),
    };
    let first = t.rows.first()?.len();
    t.rows.iter().zip(&t.lines).find(|(r, _)| r.len() != first).map(|(r, l)| (*l, format!("{} fields, the first line has {first}", r.len())))
}

fn rectangular(t: &Table) -> Result<usize, String> {
    let w = t.rows.first().map_or(0, Vec::len);
    match t.rows.iter().zip(&t.lines).find(|(r, _)| r.len() != w) {
        Some((r, l)) => Err(format!("Line {l} has {} fields, the first line has {w}", r.len())),
        None => Ok(w),
    }
}

/// White space and characters that show nothing: zero-width and direction marks, soft hyphen,
/// word joiner, byte order mark, and other control characters.
pub fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{feff}' | '\u{00ad}' | '\u{180e}' | '\u{034f}') || c.is_control()
}

fn strip_char(c: char) -> bool {
    c.is_whitespace() || is_invisible(c)
}

/// Remove white space and invisible characters at the start and end of the fields of the marked
/// columns (`inside`: everywhere in the field, but keep line breaks and tabs). Returns how many
/// fields changed.
pub fn trim(t: &mut Table, cols: &[bool], inside: bool) -> usize {
    let mut changed = 0;
    for row in &mut t.rows {
        for (i, f) in row.iter_mut().enumerate() {
            if !cols.get(i).copied().unwrap_or(false) {
                continue;
            }
            let mut new = f.text.trim_matches(strip_char).to_owned();
            if inside {
                new.retain(|c| !is_invisible(c) || matches!(c, '\n' | '\r' | '\t'));
            }
            if new != f.text {
                f.text = new;
                changed += 1;
            }
        }
    }
    changed
}

/// The columns in the given order; columns not named are left out.
pub fn arrange(t: &Table, order: &[usize]) -> Result<Table, String> {
    rectangular(t)?;
    let rows = t.rows.iter().map(|r| order.iter().filter_map(|&i| r.get(i).cloned()).collect()).collect();
    Ok(Table { rows, lines: t.lines.clone() })
}

/// How the rows of a column are sorted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Order {
    #[default]
    Text,
    /// By value; fields that are no numbers come last.
    Number,
}

/// Sort the records by one column (a stable sort; the first record stays first when it is a header).
pub fn sort_rows(t: &mut Table, col: usize, order: Order, descending: bool, header: bool) {
    let skip = usize::from(header && !t.rows.is_empty());
    let mut keyed: Vec<(Vec<Field>, usize)> = t.rows.drain(skip..).zip(t.lines.drain(skip..)).collect();
    let cell = |r: &Vec<Field>| r.get(col).map_or(String::new(), |f| f.text.trim().to_owned());
    match order {
        Order::Text => keyed.sort_by(|a, b| {
            let (x, y) = (cell(&a.0).to_lowercase(), cell(&b.0).to_lowercase());
            if descending { y.cmp(&x) } else { x.cmp(&y) }
        }),
        Order::Number => keyed.sort_by(|a, b| {
            let num = |r: &Vec<Field>| cell(r).replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite());
            match (num(&a.0), num(&b.0)) {
                (Some(x), Some(y)) => {
                    let o = x.total_cmp(&y);
                    if descending { o.reverse() } else { o }
                }
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            }
        }),
    }
    for (r, l) in keyed {
        t.rows.push(r);
        t.lines.push(l);
    }
}

/// What a field is compared with when rows are filtered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Test {
    #[default]
    Contains,
    Equals,
    Starts,
    Ends,
    Empty,
}

pub const TESTS: [(Test, &str); 5] = [(Test::Contains, "contains"), (Test::Equals, "is"), (Test::Starts, "starts with"), (Test::Ends, "ends with"), (Test::Empty, "is empty")];

/// Keep (or, with `keep` false, remove) the records whose column passes the test; `col` of `None`
/// tests every column (one is enough). The first record stays when it is a header. Returns how
/// many records were removed.
pub fn filter_rows(t: &mut Table, col: Option<usize>, test: Test, needle: &str, ignore_case: bool, keep: bool, header: bool) -> usize {
    let fold = |s: &str| if ignore_case { s.to_lowercase() } else { s.to_owned() };
    let needle = fold(needle);
    let passes = |f: &str| {
        let f = fold(f);
        match test {
            Test::Contains => f.contains(&needle),
            Test::Equals => f.trim() == needle.trim(),
            Test::Starts => f.starts_with(&needle),
            Test::Ends => f.ends_with(&needle),
            Test::Empty => f.trim().is_empty(),
        }
    };
    let before = t.rows.len();
    let (mut rows, mut lines) = (Vec::new(), Vec::new());
    for (i, (r, l)) in t.rows.drain(..).zip(t.lines.drain(..)).enumerate() {
        let hit = match col {
            Some(c) => passes(r.get(c).map_or("", |f| f.text.as_str())),
            None => r.iter().any(|f| passes(&f.text)),
        };
        if (header && i == 0) || hit == keep {
            rows.push(r);
            lines.push(l);
        }
    }
    (t.rows, t.lines) = (rows, lines);
    before - t.rows.len()
}

/// The table with every column padded to the width of its widest field, so the columns line up
/// in a monospace font; plain numbers are padded on the left when `right_numbers`. The last
/// column gets no trailing blanks.
pub fn align(t: &Table, f: Format, right_numbers: bool) -> String {
    let cells: Vec<Vec<(String, bool)>> = t.rows.iter().map(|r| r.iter().map(|c| (field_text(c, f, Quote::Keep), !c.quoted && is_plain_number(c.text.trim()))).collect()).collect();
    let mut widths = vec![0usize; width(t)];
    for r in &cells {
        for (i, (s, _)) in r.iter().enumerate() {
            widths[i] = widths[i].max(s.chars().count());
        }
    }
    let delim = f.delim.to_string();
    cells
        .iter()
        .enumerate()
        .map(|(n, r)| {
            let first = n == 0;
            r.iter()
                .enumerate()
                .map(|(i, (s, num))| {
                    let pad = widths[i] - s.chars().count();
                    if right_numbers && *num && !first {
                        format!("{}{s}", " ".repeat(pad))
                    } else if i + 1 == r.len() {
                        s.clone()
                    } else {
                        format!("{s}{}", " ".repeat(pad))
                    }
                })
                .collect::<Vec<_>>()
                .join(&delim)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Records with another number of fields than the first one: the first record's count and the
/// line and count of each odd one. An unclosed quote is an error.
pub fn odd_lines(text: &str, f: Format) -> Result<(usize, Vec<(usize, usize)>), Error> {
    let t = parse(text, f)?;
    let first = t.rows.first().map_or(0, Vec::len);
    Ok((first, t.rows.iter().zip(&t.lines).filter(|(r, _)| r.len() != first).map(|(r, l)| (*l, r.len())).collect()))
}

// ---- colours ----

/// Colour of each column, in turn (colours come from the theme's table, so themes decide them).
pub const RAINBOW: [Cat; 8] = [Cat::Keyword, Cat::String, Cat::Type, Cat::Number, Cat::Function, Cat::Constant, Cat::Tag, Cat::Link];

/// Colour spans of one line, a colour per column; the delimiters stay plain. A quote opens a
/// quoted field at the start of a field, so a delimiter inside quotes does not start a column.
pub fn color_spans(line: &str, f: Format) -> Vec<Span> {
    let ch: Vec<char> = line.trim_end_matches(['\r', '\n']).chars().collect();
    let mut spans = Vec::new();
    let (mut i, mut start, mut field, mut inside) = (0, 0, 0, false);
    let mut push = |start: usize, end: usize, field: usize| {
        if end > start {
            spans.push(Span { start, end, cat: RAINBOW[field % RAINBOW.len()] });
        }
    };
    while i < ch.len() {
        let c = ch[i];
        if inside {
            if c == f.quote {
                if ch.get(i + 1) == Some(&f.quote) {
                    i += 1;
                } else {
                    inside = false;
                }
            }
        } else if c == f.quote && i == start {
            inside = true;
        } else if c == f.delim {
            push(start, i, field);
            (start, field) = (i + 1, field + 1);
        }
        i += 1;
    }
    push(start, ch.len(), field);
    spans
}

// ---- SQL ----

fn is_word(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') && s.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// A column name as the dialect writes it: plain words stay, anything else is quoted.
pub fn identifier(name: &str, d: Dialect) -> String {
    if is_word(name) {
        return name.to_owned();
    }
    match d {
        Dialect::TSql => format!("[{}]", name.replace(']', "]]")),
        Dialect::MySql | Dialect::MariaDb => format!("`{}`", name.replace('`', "``")),
        _ => format!("\"{}\"", name.replace('"', "\"\"")),
    }
}

/// The values of one column as SQL literals. An empty bare field and `NULL` are `NULL`; a column of
/// plain numbers is written bare, anything else as text.
fn literals(t: &Table, col: usize, d: Dialect) -> Vec<Option<String>> {
    let cell = |r: &Vec<Field>| -> Option<String> {
        let f = r.get(col)?;
        if !f.quoted && (f.text.is_empty() || f.text.eq_ignore_ascii_case("null")) { None } else { Some(f.text.clone()) }
    };
    let values: Vec<Option<String>> = t.rows.iter().skip(1).map(cell).collect();
    let numbers = values.iter().flatten().all(|v| is_plain_number(v));
    values.into_iter().map(|v| v.map(|v| if numbers { v } else { d.quote(&v) })).collect()
}

fn sql_table(t: &Table, table: &str) -> Result<(String, usize), String> {
    let name = table.trim();
    if name.is_empty() {
        return Err("Enter a table name".into());
    }
    if t.rows.len() < 2 {
        return Err("The first line names the columns; a second line is needed for the values".into());
    }
    Ok((name.to_owned(), rectangular(t)?))
}

/// `INSERT` statements; the first record names the columns. Oracle gets one statement per row,
/// SQL Server at most 1000 rows per statement.
pub fn sql_insert(t: &Table, table: &str, d: Dialect) -> Result<Vec<String>, String> {
    let (name, width) = sql_table(t, table)?;
    let columns: Vec<Vec<Option<String>>> = (0..width).map(|c| literals(t, c, d)).collect();
    let rows: Vec<String> = (0..t.rows.len() - 1).map(|r| columns.iter().map(|c| c[r].clone().unwrap_or_else(|| "NULL".into())).collect::<Vec<_>>().join(",")).collect();
    let head = format!("INSERT INTO {name} ({})", t.rows[0].iter().map(|f| identifier(f.text.trim(), d)).collect::<Vec<_>>().join(", "));
    if d == Dialect::Oracle {
        return Ok(rows.iter().map(|r| format!("{head} VALUES ({r});")).collect());
    }
    let size = if d == Dialect::TSql { 1000 } else { rows.len() };
    let mut out = Vec::new();
    for chunk in rows.chunks(size) {
        out.push(format!("{head} VALUES"));
        let n = chunk.len();
        out.extend(chunk.iter().enumerate().map(|(i, r)| format!("({r}){}", if i + 1 == n { ";" } else { "," })));
    }
    Ok(out)
}

/// One `UPDATE` per row: the key columns select the row, all others are set.
pub fn sql_update(t: &Table, table: &str, keys: &[bool], d: Dialect) -> Result<Vec<String>, String> {
    let (name, width) = sql_table(t, table)?;
    let key = |c: usize| keys.get(c).copied().unwrap_or(false);
    if !(0..width).any(key) {
        return Err("Choose at least one key column for the WHERE part".into());
    }
    if (0..width).all(key) {
        return Err("Leave at least one column that is not a key; it is the one to set".into());
    }
    let columns: Vec<Vec<Option<String>>> = (0..width).map(|c| literals(t, c, d)).collect();
    let idents: Vec<String> = t.rows[0].iter().map(|f| identifier(f.text.trim(), d)).collect();
    Ok((0..t.rows.len() - 1)
        .map(|r| {
            let value = |c: usize| columns[c][r].clone().unwrap_or_else(|| "NULL".into());
            let set: Vec<String> = (0..width).filter(|&c| !key(c)).map(|c| format!("{} = {}", idents[c], value(c))).collect();
            let wher: Vec<String> = (0..width).filter(|&c| key(c)).map(|c| if columns[c][r].is_none() { format!("{} IS NULL", idents[c]) } else { format!("{} = {}", idents[c], value(c)) }).collect();
            format!("UPDATE {name} SET {} WHERE {};", set.join(", "), wher.join(" AND "))
        })
        .collect())
}

/// Risks in a table: an empty or repeated column name, a record with another number of fields, a field that a
/// spreadsheet would run as a formula (`=`, `+`, `-` or `@` first, not a number), an identifier with leading zeros
/// a spreadsheet turns into a number, spaces around a field, and a row that appears twice. (line, what)
pub fn lint(text: &str, f: Format) -> Vec<(usize, String)> {
    let t = match parse(text, f) {
        Ok(t) => t,
        Err(e) => return vec![(e.line, e.what)],
    };
    let mut out = Vec::new();
    let Some(head) = t.rows.first() else { return out };
    let line0 = t.lines.first().copied().unwrap_or(1);
    for (i, h) in head.iter().enumerate() {
        if h.text.trim().is_empty() {
            out.push((line0, format!("column {} has no name", i + 1)));
        } else if head[..i].iter().any(|o| o.text.trim().eq_ignore_ascii_case(h.text.trim())) {
            out.push((line0, format!("the column name \"{}\" is used twice", h.text.trim())));
        }
    }
    let mut seen: std::collections::HashMap<Vec<&str>, usize> = std::collections::HashMap::new();
    let mut spaces = 0;
    for (r, line) in t.rows.iter().zip(&t.lines).skip(1) {
        if r.len() != head.len() {
            out.push((*line, format!("{} fields, the first line has {}", r.len(), head.len())));
        }
        for c in r {
            let x = c.text.as_str();
            if x.starts_with(['=', '+', '@']) || (x.starts_with('-') && !is_plain_number(x)) {
                out.push((*line, format!("the field \"{}\" starts with {}: a spreadsheet runs it as a formula", x.chars().take(20).collect::<String>(), x.chars().next().unwrap_or(' '))));
            } else if x.len() > 1 && x.starts_with('0') && x.bytes().all(|b| b.is_ascii_digit()) {
                out.push((*line, format!("\"{x}\" has leading zeros: a spreadsheet drops them (keep it as text)")));
            }
            if x != x.trim() && !x.trim().is_empty() {
                spaces += 1;
            }
        }
        let key: Vec<&str> = r.iter().map(|c| c.text.as_str()).collect();
        if let Some(first) = seen.insert(key, *line) {
            out.push((*line, format!("the same row as line {first}")));
        }
    }
    if spaces > 0 {
        out.push((line0, format!("{spaces} field(s) have spaces at the start or the end (Trim Columns removes them)")));
    }
    out.sort_by_key(|f| f.0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: Format = Format { delim: ',', quote: '"' };

    fn texts(t: &Table) -> Vec<Vec<&str>> {
        t.rows.iter().map(|r| r.iter().map(|f| f.text.as_str()).collect()).collect()
    }

    #[test]
    fn rows_sort_by_text_or_number_and_keep_the_header() {
        let mut t = parse("n,v\nb,10\nA,9\nc,x\nd,2", C).unwrap();
        sort_rows(&mut t, 0, Order::Text, false, true);
        assert_eq!(write(&t, C), "n,v\nA,9\nb,10\nc,x\nd,2");
        sort_rows(&mut t, 1, Order::Number, false, true);
        assert_eq!(write(&t, C), "n,v\nd,2\nA,9\nb,10\nc,x");
        sort_rows(&mut t, 1, Order::Number, true, true);
        assert_eq!(write(&t, C), "n,v\nb,10\nA,9\nd,2\nc,x");
        assert_eq!(t.lines[1], 2, "line numbers travel with their records");
    }

    #[test]
    fn rows_are_filtered_by_column_or_anywhere() {
        let src = "n,v\nAnn,x\nBob,\nAnna,y";
        let mut t = parse(src, C).unwrap();
        assert_eq!(filter_rows(&mut t, Some(0), Test::Starts, "an", true, true, true), 1);
        assert_eq!(write(&t, C), "n,v\nAnn,x\nAnna,y");
        let mut t = parse(src, C).unwrap();
        assert_eq!(filter_rows(&mut t, Some(1), Test::Empty, "", false, false, true), 1);
        assert_eq!(write(&t, C), "n,v\nAnn,x\nAnna,y");
        let mut t = parse(src, C).unwrap();
        filter_rows(&mut t, None, Test::Equals, "y", false, true, false);
        assert_eq!(write(&t, C), "Anna,y");
    }

    #[test]
    fn columns_line_up_and_numbers_go_right() {
        let t = parse("id,name\n1,\"Ann, B\"\n200,Bo", C).unwrap();
        assert_eq!(align(&t, C, false), "id ,name\n1  ,\"Ann, B\"\n200,Bo");
        assert_eq!(align(&t, C, true), "id ,name\n  1,\"Ann, B\"\n200,Bo");
        assert_eq!(parse(&align(&t, C, true), C).unwrap().rows[1][0].text.trim(), "1");
    }

    #[test]
    fn odd_lines_name_the_records_with_other_counts() {
        assert_eq!(odd_lines("a,b\n1\n\"x\ny\",z\n1,2,3", C).unwrap(), (2, vec![(2, 1), (5, 3)]));
        assert!(odd_lines("a,\"b", C).is_err());
    }

    #[test]
    fn reads_quotes_line_breaks_and_empty_lines() {
        let t = parse("a,\"b,\"\"c\"\"\",d\r\n\r\n\"x\ny\",,z\n", C).unwrap();
        assert_eq!(texts(&t), [vec!["a", "b,\"c\"", "d"], vec!["x\ny", "", "z"]]);
        assert_eq!(t.lines, [1, 3]);
        assert!(t.rows[0][1].quoted && !t.rows[0][0].quoted);
        assert_eq!(parse("a\n\"x", C).unwrap_err(), Error { line: 2, what: "the quoted field is not closed".into() });
        // A quote inside a bare field is just a character.
        assert_eq!(texts(&parse("a\"b,c", C).unwrap()), [vec!["a\"b", "c"]]);
    }

    #[test]
    fn detects_delimiter_and_quote() {
        assert_eq!(detect("a;b;c\n1;2;3"), Format { delim: ';', quote: '"' });
        assert_eq!(detect("a\tb\n1,5\t2"), Format { delim: '\t', quote: '"' });
        assert_eq!(detect("'a','b'\n'1','2'"), Format { delim: ',', quote: '\'' });
        assert_eq!(detect("one"), C);
    }

    #[test]
    fn converts_delimiter_and_quote() {
        let to = Format { delim: ';', quote: '\'' };
        assert_eq!(convert("a,\"b;c\",\"it's\"\n1,2,3", C, to).unwrap(), "a;'b;c';'it''s'\n1;2;3");
        assert_eq!(convert("a;'b,c'", Format { delim: ';', quote: '\'' }, C).unwrap(), "a,\"b,c\"");
        // Text with the new delimiter gets quoted.
        assert_eq!(convert("a,b\n1,x;y", C, Format { delim: ';', quote: '"' }).unwrap(), "a;b\n1;\"x;y\"");
    }

    #[test]
    fn quotes_per_column() {
        let t = parse("a,b\n\"1\",x y", C).unwrap();
        assert_eq!(write_with(&t, C, &[Quote::Needed, Quote::Always]), "a,\"b\"\n1,\"x y\"");
        assert_eq!(write(&t, C), "a,b\n\"1\",x y");
    }

    #[test]
    fn trims_spaces_and_invisible_characters() {
        let mut t = parse(" a ,\u{feff}\u{200b}b\u{a0},c\u{200b}d\n x,\t y\t,z", C).unwrap();
        assert_eq!(trim(&mut t, &[true, true, false], false), 4);
        assert_eq!(texts(&t), [vec!["a", "b", "c\u{200b}d"], vec!["x", "y", "z"]]);
        assert_eq!(trim(&mut t, &[false, false, true], true), 1);
        assert_eq!(texts(&t)[0][2], "cd");
        // Inside a field, line breaks stay.
        let mut t = parse("\"a\n\u{200b}b\"", C).unwrap();
        trim(&mut t, &[true], true);
        assert_eq!(t.rows[0][0].text, "a\nb");
    }

    #[test]
    fn moves_and_removes_columns() {
        let t = parse("a,b,c\n1,2,3", C).unwrap();
        assert_eq!(write(&arrange(&t, &[2, 0]).unwrap(), C), "c,a\n3,1");
        assert!(arrange(&parse("a,b\n1", C).unwrap(), &[0]).unwrap_err().contains("Line 2"));
    }

    #[test]
    fn every_column_gets_the_next_colour() {
        let spans = color_spans("a;\"b;c\";\u{e2a}\u{e38};", Format { delim: ';', quote: '"' });
        let cats: Vec<Cat> = spans.iter().map(|s| s.cat).collect();
        assert_eq!(cats, [RAINBOW[0], RAINBOW[1], RAINBOW[2]], "the empty last field has no span, a quoted delimiter stays inside");
        assert_eq!((spans[1].start, spans[1].end), (2, 7));
        assert!(color_spans("", C).is_empty());
        let nine: Vec<Span> = color_spans("1,2,3,4,5,6,7,8,9", C);
        assert_eq!(nine[8].cat, RAINBOW[0], "the colours repeat");
    }

    #[test]
    fn checks_the_number_of_fields() {
        assert_eq!(check("a,b\n1,2", C), None);
        assert_eq!(check("a,b\n1,2\n3", C), Some((3, "1 fields, the first line has 2".into())));
        assert_eq!(check("a\n\"x", C).unwrap().0, 2);
    }

    #[test]
    fn insert_statements() {
        let t = parse("id,Full Name,note\n1,Ann,\n2,O'Brien,null\n", C).unwrap();
        assert_eq!(sql_insert(&t, "t", Dialect::TSql).unwrap(), ["INSERT INTO t (id, [Full Name], note) VALUES", "(1,'Ann',NULL),", "(2,'O''Brien',NULL);"]);
        assert_eq!(sql_insert(&t, "t", Dialect::Oracle).unwrap()[1], "INSERT INTO t (id, \"Full Name\", note) VALUES (2,'O''Brien',NULL);");
        assert!(sql_insert(&t, " ", Dialect::TSql).is_err());
        assert!(sql_insert(&parse("a", C).unwrap(), "t", Dialect::TSql).is_err());
    }

    #[test]
    fn update_statements() {
        let t = parse("id,name,qty\n1,Ann,5\n2,\"007\",", C).unwrap();
        let out = sql_update(&t, "t", &[true, false, false], Dialect::Postgres).unwrap();
        assert_eq!(out, ["UPDATE t SET name = 'Ann', qty = 5 WHERE id = 1;", "UPDATE t SET name = '007', qty = NULL WHERE id = 2;"]);
        // A null key is matched with IS NULL; numbers are bare only when the whole column is.
        let t = parse("k,v\n,x\n2,y", C).unwrap();
        assert_eq!(sql_update(&t, "t", &[true, false], Dialect::Ansi).unwrap()[0], "UPDATE t SET v = 'x' WHERE k IS NULL;");
        assert!(sql_update(&t, "t", &[false, false], Dialect::Ansi).unwrap_err().contains("key"));
        assert!(sql_update(&t, "t", &[true, true], Dialect::Ansi).is_err());
    }

    // ----- realistic files -----

    const SAMPLES: &[(&str, &str, Format)] = &[
        ("orders", include_str!("../../tests/fixtures/csv/orders.csv"), Format { delim: ',', quote: '"' }),
        ("europe", include_str!("../../tests/fixtures/csv/europe.csv"), Format { delim: ';', quote: '"' }),
        ("tsv", include_str!("../../tests/fixtures/csv/data.tsv"), Format { delim: '\t', quote: '"' }),
    ];

    fn cells(t: &Table) -> Vec<Vec<String>> {
        t.rows.iter().map(|r| r.iter().map(|c| c.text.clone()).collect()).collect()
    }

    #[test]
    fn samples_are_detected_and_survive_every_function() {
        for (name, src, want) in SAMPLES {
            let f = detect(src);
            assert_eq!(f, *want, "{name}: detected format");
            assert_eq!(check(src, f), None, "{name}");
            let t = parse(src, f).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert!(t.rows.len() >= 4, "{name}");
            // write and read again
            let again = parse(&write(&t, f), f).unwrap_or_default();
            assert_eq!(cells(&again), cells(&t), "{name}: write and read");
            // every delimiter and quote character and back
            for (d, _) in DELIMS {
                for (q, _) in QUOTES {
                    let other = Format { delim: d, quote: q };
                    let there = convert(src, f, other).unwrap_or_else(|e| panic!("{name}: to {other:?}: {e:?}"));
                    assert_eq!(cells(&parse(&there, other).unwrap_or_default()), cells(&t), "{name}: {other:?} keeps the data");
                    let back = convert(&there, other, f).unwrap_or_default();
                    assert_eq!(cells(&parse(&back, f).unwrap_or_default()), cells(&t), "{name}: and back");
                }
            }
            // align: the data is the same after trimming
            let aligned = align(&t, f, true);
            let at = parse(&aligned, f).unwrap_or_else(|e| panic!("{name}: aligned {e:?}"));
            let trimmed: Vec<Vec<String>> = cells(&at).iter().map(|r| r.iter().map(|c| c.trim().to_owned()).collect()).collect();
            let plain: Vec<Vec<String>> = cells(&t).iter().map(|r| r.iter().map(|c| c.trim().to_owned()).collect()).collect();
            assert_eq!(trimmed, plain, "{name}: align keeps the data");
            // sorting keeps the rows and the header
            for col in 0..width(&t) {
                for (order, desc) in [(Order::Text, false), (Order::Number, true)] {
                    let mut s = t.clone();
                    sort_rows(&mut s, col, order, desc, true);
                    assert_eq!(cells(&s)[0], cells(&t)[0], "{name}: header stays");
                    let (mut a, mut b) = (cells(&s), cells(&t));
                    a.sort();
                    b.sort();
                    assert_eq!(a, b, "{name}: sort keeps every row");
                }
            }
            // keep and remove split the rows
            let mut kept = t.clone();
            let mut removed = t.clone();
            let n = filter_rows(&mut kept, Some(0), Test::Contains, "1", true, true, true);
            let m = filter_rows(&mut removed, Some(0), Test::Contains, "1", true, false, true);
            assert_eq!(kept.rows.len() + removed.rows.len(), t.rows.len() + 1, "{name}: header in both; {n} kept, {m} removed");
            // columns: the same order changes nothing, a move keeps the cells
            let order: Vec<usize> = (0..width(&t)).collect();
            assert_eq!(cells(&arrange(&t, &order).unwrap_or_default()), cells(&t), "{name}");
            let rev: Vec<usize> = order.iter().rev().copied().collect();
            let moved = arrange(&t, &rev).unwrap_or_default();
            assert_eq!(cells(&arrange(&moved, &rev).unwrap_or_default()), cells(&t), "{name}: twice reversed");
            // SQL: one statement for every data row (Oracle writes one per row)
            let sql = sql_insert(&t, "t", Dialect::TSql).unwrap_or_else(|e| panic!("{name}: sql {e}"));
            assert!(!sql.is_empty() && sql.join("\n").matches("INSERT").count() >= 1, "{name}");
            // CRLF and a missing final newline
            let crlf = src.replace('\n', "\r\n");
            let unix = |c: Vec<Vec<String>>| -> Vec<Vec<String>> { c.into_iter().map(|r| r.into_iter().map(|x| x.replace("\r\n", "\n")).collect()).collect() };
            assert_eq!(unix(cells(&parse(&crlf, f).unwrap_or_default())), cells(&t), "{name}: CRLF (a line break inside a quoted field stays as it was)");
            assert_eq!(cells(&parse(src.trim_end(), f).unwrap_or_default()), cells(&t), "{name}: no final newline");
        }
    }

    #[test]
    fn ragged_and_crlf_files_are_reported_not_broken() {
        let src = include_str!("../../tests/fixtures/csv/ragged-crlf.csv");
        let f = detect(src);
        assert_eq!(f, Format::default());
        let t = parse(src, f).unwrap_or_default();
        assert_eq!(cells(&t)[2], vec!["4", "5,5", "6"], "a quoted comma stays in its field");
        let (n, odd) = odd_lines(src, f).unwrap_or_default();
        assert_eq!(n, 3, "the header has 3 fields");
        assert_eq!(odd, vec![(4, 2)], "line 4 has 2 fields");
        assert!(sql_insert(&t, "t", Dialect::TSql).is_err() || width(&t) == 3);
    }

    #[test]
    fn a_large_file_is_handled_quickly() {
        let big: String = std::iter::once("id,name,city,note,qty,price\n".to_owned()).chain((0..60_000).map(|i| format!("{i},\"Name, {i}\",Bern,\"said \"\"x\"\"\",{},{}.5\n", i % 7, i))).collect();
        let f = Format::default();
        let start = std::time::Instant::now();
        assert_eq!(detect(&big), f);
        assert_eq!(check(&big, f), None);
        let t = parse(&big, f).unwrap_or_default();
        assert_eq!(t.rows.len(), 60_001);
        let mut s = t.clone();
        sort_rows(&mut s, 0, Order::Number, true, true);
        assert!(!convert(&big, f, Format { delim: ';', quote: '"' }).unwrap_or_default().is_empty());
        assert!(align(&t, f, true).len() > big.len());
        assert!(odd_lines(&big, f).is_ok());
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "took {:?}", start.elapsed());
        eprintln!("large CSV (60001 lines): {:?}", start.elapsed());
    }

    #[test]
    fn lint_finds_formula_leading_zero_duplicate_and_odd_rows() {
        let src = "id,name,name\n007,=SUM(A1),x\n2,ok,y\n2,ok,y\n3,-5,only two\n4,-evil,z, \n";
        let f = lint(src, Format::default());
        let has = |w: &str| f.iter().any(|(_, m)| m.contains(w));
        assert!(has("used twice") && has("leading zeros") && has("formula") && has("the same row as line 3") && has("4 fields"), "{f:?}");
        assert!(!f.iter().any(|(_, m)| m.contains("\"-5\"")), "a negative number is not a formula");
        assert!(lint("a,b\n1,2\n", Format::default()).is_empty());
    }
}
