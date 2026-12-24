//! Excel workbooks (`.xlsx`): write one sheet from a table, read the sheets of a workbook.
//! A workbook is a zip file of XML parts; only what is needed for plain cell data is handled
//! (text, numbers, booleans). Formulas are read as their last calculated value, dates as the
//! serial numbers Excel stores.

use super::csvtools::{Field, Table};
use super::sqltools::is_plain_number;
use super::zip;

/// Largest part read from a workbook, against zip bombs.
const PART_LIMIT: usize = 256 * 1024 * 1024;
const MAX_ROWS: usize = 1_048_576;
const MAX_COLS: usize = 16_384;

/// One cell read from a sheet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    /// Stored as text (not as a number or boolean).
    pub is_text: bool,
}

// ---- zip ----

/// The named part of a zip file, unpacked.
fn part(zip: &[u8], wanted: &str) -> Result<Option<Vec<u8>>, String> {
    zip::part(zip, wanted, PART_LIMIT).map_err(|e| match e {
        zip::Error::NotZip => "This is not a valid Excel file",
        zip::Error::TooLarge => "Excel files over 4 GB are not supported",
        zip::Error::Damaged => "The Excel file is damaged or too large",
        zip::Error::Method => "This Excel file uses a compression that is not supported",
    }.to_owned())
}

// ---- XML ----

fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => o.push(c),
        }
    }
    o
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut o = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        o.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(j) = rest.find(';').filter(|&j| j <= 10) else {
            o.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..j];
        let c = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => ent.strip_prefix('#').and_then(|n| n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())).and_then(char::from_u32),
        };
        match c {
            Some(c) => {
                o.push(c);
                rest = &rest[j + 1..];
            }
            None => {
                o.push('&');
                rest = &rest[1..];
            }
        }
    }
    o.push_str(rest);
    o
}

enum Ev<'a> {
    Open(&'a str, &'a str, bool),
    Close(&'a str),
    Text(&'a str),
}

/// The tags and texts of an XML part; declarations and comments are skipped.
fn events(xml: &str) -> Vec<Ev<'_>> {
    let mut out = Vec::new();
    let mut rest = xml;
    while !rest.is_empty() {
        let Some(i) = rest.find('<') else {
            out.push(Ev::Text(rest));
            break;
        };
        if i > 0 {
            out.push(Ev::Text(&rest[..i]));
        }
        rest = &rest[i..];
        let end = if rest.starts_with("<!--") { rest.find("-->").map(|e| e + 2) } else { rest.find('>') };
        let Some(end) = end else { break };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        if tag.starts_with(['?', '!']) || tag.starts_with("!--") {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            out.push(Ev::Close(name.trim()));
        } else {
            let self_closing = tag.ends_with('/');
            let tag = tag.trim_end_matches('/');
            let (name, attrs) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
            out.push(Ev::Open(name, attrs, self_closing));
        }
    }
    out
}

fn attr(attrs: &str, name: &str) -> Option<String> {
    let mut rest = attrs;
    while let Some(i) = rest.find('=') {
        let key = rest[..i].trim();
        let after = rest[i + 1..].trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let body = &after[1..];
        let j = body.find(quote)?;
        if key == name {
            return Some(unescape(&body[..j]));
        }
        rest = &body[j + 1..];
    }
    None
}

fn text_of(zip: &[u8], path: &str) -> Result<Option<String>, String> {
    Ok(part(zip, path)?.map(|b| String::from_utf8_lossy(&b).into_owned()))
}

/// The strings of `sharedStrings.xml`.
fn shared_strings(zip: &[u8]) -> Result<Vec<String>, String> {
    let Some(xml) = text_of(zip, "xl/sharedStrings.xml")? else { return Ok(Vec::new()) };
    let (mut out, mut cur) = (Vec::new(), String::new());
    let (mut in_t, mut in_phonetic) = (false, false);
    for ev in events(&xml) {
        match ev {
            Ev::Open("si", _, false) => cur.clear(),
            Ev::Open("si", _, true) => out.push(String::new()),
            Ev::Open("rPh", _, false) => in_phonetic = true,
            Ev::Open("t", _, false) => in_t = true,
            Ev::Close("t") => in_t = false,
            Ev::Close("rPh") => in_phonetic = false,
            Ev::Close("si") => out.push(std::mem::take(&mut cur)),
            Ev::Text(t) if in_t && !in_phonetic => cur.push_str(&unescape(t)),
            _ => {}
        }
    }
    Ok(out)
}

/// Sheet names with the part each one is stored in.
fn sheet_parts(zip: &[u8]) -> Result<Vec<(String, String)>, String> {
    let book = text_of(zip, "xl/workbook.xml")?.ok_or("This is not an Excel workbook")?;
    let rels = text_of(zip, "xl/_rels/workbook.xml.rels")?.unwrap_or_default();
    let targets: Vec<(String, String)> = events(&rels).into_iter().filter_map(|e| if let Ev::Open("Relationship", a, _) = e { Some((attr(a, "Id")?, attr(a, "Target")?)) } else { None }).collect();
    let mut out = Vec::new();
    for ev in events(&book) {
        if let Ev::Open("sheet", a, _) = ev {
            let (Some(name), Some(id)) = (attr(a, "name"), attr(a, "r:id")) else { continue };
            let Some((_, target)) = targets.iter().find(|(i, _)| *i == id) else { continue };
            let path = target.strip_prefix('/').map_or_else(|| format!("xl/{target}"), str::to_owned);
            out.push((name, path));
        }
    }
    if out.is_empty() { Err("The workbook has no sheet".into()) } else { Ok(out) }
}

/// The names of the sheets, in order.
pub fn sheets(bytes: &[u8]) -> Result<Vec<String>, String> {
    Ok(sheet_parts(bytes)?.into_iter().map(|(n, _)| n).collect())
}

fn column_index(letters: &str) -> Option<usize> {
    if letters.is_empty() {
        return None;
    }
    letters.bytes().try_fold(0usize, |n, b| b.is_ascii_alphabetic().then(|| n * 26 + usize::from(b.to_ascii_uppercase() - b'A' + 1))).map(|n| n - 1)
}

fn column_letters(mut n: usize) -> String {
    let mut s = Vec::new();
    n += 1;
    while n > 0 {
        s.push(b'A' + ((n - 1) % 26) as u8);
        n = (n - 1) / 26;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

/// Rows of the sheet with the given number; gaps are empty cells and empty rows.
pub fn read_sheet(bytes: &[u8], index: usize) -> Result<Vec<Vec<Cell>>, String> {
    let parts = sheet_parts(bytes)?;
    let (_, path) = parts.get(index).ok_or("There is no such sheet")?;
    let xml = text_of(bytes, path)?.ok_or("The sheet is missing in the file")?;
    let strings = shared_strings(bytes)?;
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    let (mut row, mut col) = (0usize, 0usize);
    // The open cell: its type, the collected value, and which element the text belongs to.
    let (mut kind, mut value, mut open) = (String::new(), String::new(), false);
    let (mut in_v, mut in_t) = (false, false);
    for ev in events(&xml) {
        match ev {
            Ev::Open("row", a, _) => {
                if let Some(r) = attr(a, "r").and_then(|r| r.parse::<usize>().ok()).filter(|&r| r >= 1) {
                    row = r - 1;
                }
                if row >= MAX_ROWS {
                    return Err("The sheet has too many rows".into());
                }
                if rows.len() <= row {
                    rows.resize_with(row + 1, Vec::new);
                }
            }
            Ev::Open("c", a, self_closing) => {
                if let Some(r) = attr(a, "r") {
                    let letters: String = r.chars().take_while(char::is_ascii_alphabetic).collect();
                    col = column_index(&letters).unwrap_or(col);
                }
                if col >= MAX_COLS {
                    return Err("The sheet has too many columns".into());
                }
                (kind, value, open) = (attr(a, "t").unwrap_or_default(), String::new(), !self_closing);
                if self_closing {
                    col += 1;
                }
            }
            Ev::Open("v", _, false) => in_v = true,
            Ev::Open("t", _, false) => in_t = true,
            Ev::Close("v") => in_v = false,
            Ev::Close("t") => in_t = false,
            Ev::Text(t) if open && (in_v || in_t) => value.push_str(&unescape(t)),
            Ev::Close("c") if open => {
                open = false;
                let cell = match kind.as_str() {
                    "s" => Cell { text: value.trim().parse::<usize>().ok().and_then(|i| strings.get(i).cloned()).unwrap_or_default(), is_text: true },
                    "inlineStr" | "str" | "e" => Cell { text: value.clone(), is_text: true },
                    "b" => Cell { text: if value.trim() == "1" { "TRUE" } else { "FALSE" }.into(), is_text: false },
                    _ => Cell { text: value.trim().to_owned(), is_text: false },
                };
                let Some(r) = rows.get_mut(row) else { continue };
                if r.len() <= col {
                    r.resize_with(col + 1, Cell::default);
                }
                r[col] = cell;
                col += 1;
            }
            Ev::Close("row") => {
                row += 1;
                col = 0;
            }
            _ => {}
        }
    }
    Ok(rows)
}

/// A sheet as a table: text stored as text stays quoted where it could be mistaken for a number.
pub fn sheet_to_table(rows: &[Vec<Cell>]) -> Table {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut t = Table::default();
    for (i, r) in rows.iter().enumerate() {
        t.rows.push(
            (0..width)
                .map(|c| match r.get(c) {
                    Some(cell) => Field { quoted: cell.is_text && !cell.text.is_empty() && (cell.text.parse::<f64>().is_ok() || matches!(cell.text.to_ascii_lowercase().as_str(), "true" | "false" | "null")), text: cell.text.clone() },
                    None => Field::default(),
                })
                .collect(),
        );
        t.lines.push(i + 1);
    }
    t
}

// ---- writing ----

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#;

const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;

const BOOK_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;

/// Two cell formats: normal and bold (for the header line).
const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#;

/// A valid sheet name: at most 31 characters, none of `[]:*?/\`.
pub fn sheet_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !"[]:*?/\\".contains(*c)).take(31).collect();
    let n = n.trim_matches('\'').trim().to_owned();
    if n.is_empty() { "Sheet1".into() } else { n }
}

/// A workbook with one sheet. Bare fields that are plain numbers become numbers (up to 15 digits),
/// everything else text, so quoted numbers and leading zeros survive. The header line is bold.
pub fn write(t: &Table, name: &str, bold_header: bool) -> Result<Vec<u8>, String> {
    if t.rows.len() > MAX_ROWS {
        return Err("Excel sheets have at most 1,048,576 rows".into());
    }
    if t.rows.iter().any(|r| r.len() > MAX_COLS) {
        return Err("Excel sheets have at most 16,384 columns".into());
    }
    let mut sheet = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#);
    for (r, row) in t.rows.iter().enumerate() {
        sheet.push_str(&format!(r#"<row r="{}">"#, r + 1));
        let style = if bold_header && r == 0 { r#" s="1""# } else { "" };
        for (c, f) in row.iter().enumerate() {
            if f.text.is_empty() && !f.quoted {
                continue;
            }
            let at = format!("{}{}", column_letters(c), r + 1);
            let digits = f.text.chars().filter(char::is_ascii_digit).count();
            if !f.quoted && is_plain_number(&f.text) && digits <= 15 {
                sheet.push_str(&format!(r#"<c r="{at}"{style}><v>{}</v></c>"#, f.text));
            } else {
                sheet.push_str(&format!(r#"<c r="{at}"{style} t="inlineStr"><is><t xml:space="preserve">{}</t></is></c>"#, escape(&f.text)));
            }
        }
        sheet.push_str("</row>");
    }
    sheet.push_str("</sheetData></worksheet>");
    let book = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="{}" sheetId="1" r:id="rId1"/></sheets></workbook>"#, escape(&sheet_name(name)));
    Ok(zip::write(&[
        ("[Content_Types].xml", CONTENT_TYPES.as_bytes().to_vec()),
        ("_rels/.rels", ROOT_RELS.as_bytes().to_vec()),
        ("xl/workbook.xml", book.into_bytes()),
        ("xl/_rels/workbook.xml.rels", BOOK_RELS.as_bytes().to_vec()),
        ("xl/styles.xml", STYLES.as_bytes().to_vec()),
        ("xl/worksheets/sheet1.xml", sheet.into_bytes()),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::csvtools::{parse, write as csv_write, Format};

    const C: Format = Format { delim: ',', quote: '"' };

    #[test]
    fn crc_and_columns() {
        assert_eq!((column_letters(0), column_letters(25), column_letters(26), column_letters(701), column_letters(702)), ("A".into(), "Z".into(), "AA".into(), "ZZ".into(), "AAA".into()));
        assert_eq!((column_index("A"), column_index("AA"), column_index("ZZ"), column_index("1")), (Some(0), Some(26), Some(701), None));
    }

    #[test]
    fn entities() {
        assert_eq!(unescape("a &amp; b &lt;&#65;&#x42;&gt; &quot;&apos; &unknown; &"), "a & b <AB> \"' &unknown; &");
        assert_eq!(escape("a<b>&\"\u{1}"), "a&lt;b&gt;&amp;&quot;");
    }

    #[test]
    fn writes_and_reads_back_the_same_table() {
        let csv = "id,name,code,note\n1,Ann,\"007\",\"line\nbreak\"\n2.5,<&>,,x";
        let t = parse(csv, C).unwrap();
        let bytes = write(&t, "Data: [1]", true).unwrap();
        assert_eq!(sheets(&bytes).unwrap(), ["Data 1"]);
        let rows = read_sheet(&bytes, 0).unwrap();
        assert_eq!(rows[1][0], Cell { text: "1".into(), is_text: false });
        assert_eq!(rows[1][2], Cell { text: "007".into(), is_text: true });
        assert_eq!(rows[2][1].text, "<&>");
        assert_eq!(csv_write(&sheet_to_table(&rows), C), csv);
    }

    #[test]
    fn rejects_things_that_are_no_workbook() {
        assert!(sheets(b"hello").is_err());
        assert!(sheets(&zip::write(&[("a.txt", b"x".to_vec())])).is_err());
        assert!(read_sheet(&write(&parse("a", C).unwrap(), "s", false).unwrap(), 3).is_err());
    }

    /// A workbook as other programs write it: shared strings, gaps, booleans, rich text.
    #[test]
    fn reads_shared_strings_gaps_and_types() {
        let book = r#"<workbook xmlns="x" xmlns:r="y"><sheets><sheet name="One" sheetId="1" r:id="rId3"/></sheets></workbook>"#;
        let rels = r#"<Relationships><Relationship Id="rId3" Type="t" Target="worksheets/data.xml"/></Relationships>"#;
        let strings = r#"<sst><si><t>Name</t></si><si><r><t>Rich </t></r><r><t>text</t></r><rPh><t>skip</t></rPh></si><si><t xml:space="preserve"> padded </t></si></sst>"#;
        let sheet = r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c></row><row r="3"><c r="B3" t="b"><v>1</v></c><c r="C3"><f>1+1</f><v>2</v></c><c r="D3" t="s"><v>2</v></c></row></sheetData></worksheet>"#;
        let bytes = zip::write(&[("xl/workbook.xml", book.as_bytes().to_vec()), ("xl/_rels/workbook.xml.rels", rels.as_bytes().to_vec()), ("xl/sharedStrings.xml", strings.as_bytes().to_vec()), ("xl/worksheets/data.xml", sheet.as_bytes().to_vec())]);
        let rows = read_sheet(&bytes, 0).unwrap();
        let text = |r: usize| rows[r].iter().map(|c| c.text.as_str()).collect::<Vec<_>>();
        assert_eq!(text(0), ["Name", "", "Rich text"]);
        assert!(rows[1].is_empty());
        assert_eq!(text(2), ["", "TRUE", "2", " padded "]);
    }
}
