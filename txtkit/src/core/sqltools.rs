//! SQL helpers: dialects, literals and turning plain lines into value lists and insert rows.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Dialect {
    #[default]
    TSql,
    Postgres,
    Oracle,
    MySql,
    MariaDb,
    Sqlite,
    Ansi,
}

pub const DIALECTS: [Dialect; 7] = [Dialect::TSql, Dialect::Postgres, Dialect::Oracle, Dialect::MySql, Dialect::MariaDb, Dialect::Sqlite, Dialect::Ansi];

/// Most rows SQL Server accepts in one `VALUES` list.
const TSQL_MAX_ROWS: usize = 1000;

impl Dialect {
    pub fn name(self) -> &'static str {
        match self {
            Dialect::TSql => "T-SQL",
            Dialect::Postgres => "PostgreSQL",
            Dialect::Oracle => "Oracle",
            Dialect::MySql => "MySQL",
            Dialect::MariaDb => "MariaDB",
            Dialect::Sqlite => "SQLite",
            Dialect::Ansi => "ANSI SQL",
        }
    }

    /// The dialect a file ending points to; `.sql` and unknown endings start as T-SQL.
    pub fn from_file_name(name: Option<&str>) -> Dialect {
        let ext = name.and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_ascii_lowercase());
        match ext.as_deref() {
            Some("pgsql" | "psql") => Dialect::Postgres,
            Some("pks" | "pkb" | "pls" | "plsql") => Dialect::Oracle,
            Some("mysql") => Dialect::MySql,
            Some("mariadb") => Dialect::MariaDb,
            _ => Dialect::TSql,
        }
    }

    /// A string literal. Quotes are doubled; MySQL and MariaDB also read `\` as an escape.
    pub fn quote(self, value: &str) -> String {
        let mut v = value.replace('\'', "''");
        if matches!(self, Dialect::MySql | Dialect::MariaDb) {
            v = v.replace('\\', "\\\\");
        }
        format!("'{v}'")
    }
}

/// A number that keeps its meaning without quotes (no leading zero, no exponent, no spaces).
pub fn is_plain_number(s: &str) -> bool {
    let s = s.strip_prefix('-').unwrap_or(s);
    let (int, frac) = s.split_once('.').map_or((s, None), |(i, f)| (i, Some(f)));
    let digits = |d: &str| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit());
    digits(int) && (int.len() == 1 || !int.starts_with('0')) && frac.is_none_or(digits)
}

fn is_null(s: &str) -> bool {
    s.eq_ignore_ascii_case("null")
}

/// How the values of one column are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quoting {
    /// No quotes when every value is a plain number, else quotes.
    Auto,
    Always,
    /// Numbers only; anything else is an error.
    Never,
}

fn literals(values: &[&str], q: Quoting, d: Dialect) -> Result<Vec<String>, String> {
    let numbers = values.iter().all(|v| is_null(v) || is_plain_number(v));
    if q == Quoting::Never && !numbers {
        let bad = values.iter().find(|v| !is_null(v) && !is_plain_number(v)).copied().unwrap_or_default();
        return Err(format!("Not a plain number: {bad}"));
    }
    let bare = q == Quoting::Never || (q == Quoting::Auto && numbers);
    Ok(values.iter().map(|v| if is_null(v) { "NULL".to_owned() } else if bare { (*v).to_owned() } else { d.quote(v) }).collect())
}

/// Non-blank lines without surrounding white space.
fn values(lines: &[String]) -> Result<Vec<&str>, String> {
    let v: Vec<&str> = lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    if v.is_empty() { Err("There is no value to use".into()) } else { Ok(v) }
}

fn with_commas(mut items: Vec<String>) -> Vec<String> {
    let n = items.len();
    items.iter_mut().take(n.saturating_sub(1)).for_each(|s| s.push(','));
    items
}

/// One value per line, a comma after all but the last.
pub fn list(lines: &[String], q: Quoting, d: Dialect) -> Result<Vec<String>, String> {
    Ok(with_commas(literals(&values(lines)?, q, d)?))
}

/// The same list on one line: `'a', 'b'`.
pub fn list_one_line(lines: &[String], d: Dialect) -> Result<Vec<String>, String> {
    Ok(vec![literals(&values(lines)?, Quoting::Auto, d)?.join(", ")])
}

/// Oracle accepts at most this many values in one `IN` list.
pub const ORACLE_IN_MAX: usize = 1000;

/// The list in brackets, ready to follow `IN`. For Oracle a list of more than 1000 values is
/// written as several bracketed lists of at most 1000 (put `col IN` before each and join them with `OR`).
pub fn bracket_list(lines: &[String], d: Dialect) -> Result<Vec<String>, String> {
    let items = literals(&values(lines)?, Quoting::Auto, d)?;
    let size = if d == Dialect::Oracle { ORACLE_IN_MAX } else { items.len() };
    let mut out = Vec::new();
    for chunk in items.chunks(size) {
        out.push("(".to_owned());
        out.extend(with_commas(chunk.to_vec()));
        out.push(")".to_owned());
    }
    Ok(out)
}

/// Rows as `SELECT 'a', 1 UNION ALL`; Oracle needs `FROM dual` in every select.
pub fn union_rows(lines: &[String], delim: char, d: Dialect) -> Result<Vec<String>, String> {
    let rows = table(lines, delim, d)?;
    let n = rows.len();
    Ok(rows
        .iter()
        .enumerate()
        .map(|(i, r)| format!("SELECT {}{}{}", r.join(", "), if d == Dialect::Oracle { " FROM dual" } else { "" }, if i + 1 < n { " UNION ALL" } else { "" }))
        .collect())
}

/// Back to plain values: brackets, separating commas and quotes are removed.
pub fn plain_list(lines: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for line in lines {
        let mut rest = line.trim().trim_start_matches('(').trim_start();
        while !rest.is_empty() {
            if let Some(body) = rest.strip_prefix('\'').or_else(|| rest.strip_prefix("N'")) {
                let mut value = String::new();
                let mut it = body.char_indices().peekable();
                let mut end = body.len();
                while let Some((i, c)) = it.next() {
                    if c == '\'' {
                        if it.peek().is_some_and(|&(_, n)| n == '\'') {
                            it.next();
                        } else {
                            end = i + 1;
                            break;
                        }
                    }
                    value.push(c);
                }
                out.push(value);
                rest = &body[end..];
            } else {
                let end = rest.find(',').unwrap_or(rest.len());
                let v = rest[..end].trim().trim_end_matches([')', ';']).trim_end();
                if !v.is_empty() {
                    out.push(v.to_owned());
                }
                rest = &rest[end..];
            }
            rest = rest.trim_start_matches([',', ')', ';', ' ', '\t']);
        }
    }
    if out.is_empty() { Err("There is no value to use".into()) } else { Ok(out) }
}

/// The most likely column delimiter of the lines: tab, else semicolon, else comma.
pub fn guess_delimiter(lines: &[String]) -> char {
    ['\t', ';'].into_iter().find(|&d| lines.iter().any(|l| l.trim().contains(d))).unwrap_or(',')
}

/// Rows split at `delim`, each column written by its own values. All rows need the same count.
fn table(lines: &[String], delim: char, d: Dialect) -> Result<Vec<Vec<String>>, String> {
    let rows: Vec<Vec<&str>> = lines.iter().filter(|l| !l.trim().is_empty()).map(|l| l.split(delim).map(str::trim).collect()).collect();
    let width = rows.first().map(Vec::len).ok_or("There is no row to use")?;
    if let Some((i, r)) = rows.iter().enumerate().find(|(_, r)| r.len() != width) {
        return Err(format!("Row {} has {} values, the first row has {width}", i + 1, r.len()));
    }
    let columns: Vec<Vec<String>> = (0..width).map(|c| literals(&rows.iter().map(|r| r[c]).collect::<Vec<_>>(), Quoting::Auto, d)).collect::<Result<_, _>>()?;
    Ok((0..rows.len()).map(|r| columns.iter().map(|c| c[r].clone()).collect()).collect())
}

fn tuples(rows: &[Vec<String>]) -> Vec<String> {
    with_commas(rows.iter().map(|r| format!("({})", r.join(","))).collect())
}

/// `('a','b'),` per row, no comma after the last one.
pub fn insert_rows(lines: &[String], delim: char, d: Dialect) -> Result<Vec<String>, String> {
    Ok(tuples(&table(lines, delim, d)?))
}

/// Full statements; the first row names the columns. Oracle gets one statement per row,
/// SQL Server at most 1000 rows per statement.
pub fn insert_statement(lines: &[String], delim: char, table_name: &str, d: Dialect) -> Result<Vec<String>, String> {
    let name = table_name.trim();
    if name.is_empty() {
        return Err("Enter a table name".into());
    }
    let mut filled = lines.iter().filter(|l| !l.trim().is_empty());
    let header = filled.next().ok_or("There is no row to use")?;
    let columns: Vec<&str> = header.split(delim).map(str::trim).collect();
    let data: Vec<String> = filled.cloned().collect();
    let rows = table(&data, delim, d)?;
    if rows[0].len() != columns.len() {
        return Err(format!("The header names {} columns, the rows have {}", columns.len(), rows[0].len()));
    }
    let head = format!("INSERT INTO {name} ({})", columns.join(", "));
    if d == Dialect::Oracle {
        return Ok(rows.iter().map(|r| format!("{head} VALUES ({});", r.join(","))).collect());
    }
    let size = if d == Dialect::TSql { TSQL_MAX_ROWS } else { rows.len() };
    let mut out = Vec::new();
    for chunk in rows.chunks(size) {
        out.push(format!("{head} VALUES"));
        let mut t = tuples(chunk);
        if let Some(last) = t.last_mut() {
            last.push(';');
        }
        out.append(&mut t);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &str) -> Vec<String> {
        s.split('\n').map(str::to_owned).collect()
    }

    const T: Dialect = Dialect::TSql;

    #[test]
    fn lists_as_requested() {
        assert_eq!(list(&lines("Abc\nEfg\nXyz"), Quoting::Always, T).unwrap(), ["'Abc',", "'Efg',", "'Xyz'"]);
        assert_eq!(list(&lines("1\n2\n3"), Quoting::Never, T).unwrap(), ["1,", "2,", "3"]);
        // A comma is not escaped; an apostrophe is.
        assert_eq!(list(&lines("Abc,cde\nO'Brien"), Quoting::Always, T).unwrap(), ["'Abc,cde',", "'O''Brien'"]);
        assert_eq!(bracket_list(&lines(" a \n\nb"), T).unwrap(), ["(", "'a',", "'b'", ")"]);
        assert_eq!(list_one_line(&lines("a\nb"), T).unwrap(), ["'a', 'b'"]);
    }

    #[test]
    fn numbers_null_and_errors() {
        assert_eq!(list(&lines("1\n-2.5\nnull"), Quoting::Auto, T).unwrap(), ["1,", "-2.5,", "NULL"]);
        assert_eq!(list(&lines("007\n8"), Quoting::Auto, T).unwrap(), ["'007',", "'8'"]);
        assert!(list(&lines("1\nx"), Quoting::Never, T).unwrap_err().contains('x'));
        assert!(list(&lines("\n "), Quoting::Auto, T).is_err());
        assert!(!is_plain_number("1.") && !is_plain_number(".5") && !is_plain_number("1e3") && is_plain_number("0.5"));
    }

    #[test]
    fn backslash_is_escaped_only_where_it_escapes() {
        assert_eq!(Dialect::MySql.quote(r"a\b'"), r"'a\\b'''");
        assert_eq!(Dialect::Postgres.quote(r"a\b"), r"'a\b'");
    }

    #[test]
    fn insert_rows_split_at_the_delimiter() {
        assert_eq!(insert_rows(&lines("Abc,cde\nXyz,g4d"), ',', T).unwrap(), ["('Abc','cde'),", "('Xyz','g4d')"]);
        assert_eq!(insert_rows(&lines("1;a,b\n2;c"), ';', T).unwrap(), ["(1,'a,b'),", "(2,'c')"]);
        assert!(insert_rows(&lines("a,b\nc"), ',', T).unwrap_err().contains("Row 2"));
        assert_eq!(guess_delimiter(&lines("a\tb;c")), '\t');
        assert_eq!(guess_delimiter(&lines("a;b,c")), ';');
        assert_eq!(guess_delimiter(&lines("a")), ',');
    }

    #[test]
    fn statements_follow_the_dialect() {
        let src = lines("id;name\n1;a\n2;b");
        assert_eq!(insert_statement(&src, ';', "t", T).unwrap(), ["INSERT INTO t (id, name) VALUES", "(1,'a'),", "(2,'b');"]);
        assert_eq!(insert_statement(&src, ';', "t", Dialect::Oracle).unwrap(), ["INSERT INTO t (id, name) VALUES (1,'a');", "INSERT INTO t (id, name) VALUES (2,'b');"]);
        let mut many = vec!["id".to_owned()];
        many.extend((0..1001).map(|i| i.to_string()));
        assert_eq!(insert_statement(&many, ',', "t", T).unwrap().iter().filter(|l| l.starts_with("INSERT")).count(), 2);
        assert!(insert_statement(&src, ';', " ", T).is_err());
    }

    #[test]
    fn plain_list_undoes_a_list() {
        assert_eq!(plain_list(&lines("(\n'a,b',\n'O''Brien'\n)")).unwrap(), ["a,b", "O'Brien"]);
        assert_eq!(plain_list(&lines("1, 2, N'x');")).unwrap(), ["1", "2", "x"]);
        assert_eq!(plain_list(&lines("('a','b'),")).unwrap(), ["a", "b"]);
    }

    #[test]
    fn dialect_by_file_ending() {
        for (name, d) in [("a.sql", Dialect::TSql), ("a.PGSQL", Dialect::Postgres), ("a.pkb", Dialect::Oracle), ("a.mysql", Dialect::MySql), ("a.mariadb", Dialect::MariaDb), ("noext", Dialect::TSql)] {
            assert_eq!(Dialect::from_file_name(Some(name)), d, "{name}");
        }
    }

    #[test]
    fn oracle_in_lists_are_split_at_1000_and_rows_become_a_union() {
        let lines: Vec<String> = (1..=2001).map(|n| n.to_string()).collect();
        let out = bracket_list(&lines, Dialect::Oracle).unwrap();
        assert_eq!(out.iter().filter(|l| *l == "(").count(), 3);
        assert_eq!(out.len(), 2001 + 6);
        assert_eq!(bracket_list(&lines, Dialect::TSql).unwrap().len(), 2003);
        let rows = vec!["a;1".to_owned(), "b;2".to_owned()];
        assert_eq!(union_rows(&rows, ';', Dialect::TSql).unwrap(), ["SELECT 'a', 1 UNION ALL", "SELECT 'b', 2"]);
        assert_eq!(union_rows(&rows, ';', Dialect::Oracle).unwrap(), ["SELECT 'a', 1 FROM dual UNION ALL", "SELECT 'b', 2 FROM dual"]);
    }
}
