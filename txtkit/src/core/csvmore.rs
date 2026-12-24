//! More CSV work: duplicate rows, splitting and merging columns, the profile of the columns and the
//! comparison of two tables by a key column. No UI code.

use std::collections::{HashMap, HashSet};

use super::csvtools::{self, Field, Format, Table};

fn key(row: &[Field], cols: &[bool]) -> Vec<String> {
    row.iter().enumerate().filter(|(i, _)| cols.get(*i).copied().unwrap_or(true)).map(|(_, f)| f.text.clone()).collect()
}

/// Rows that repeat an earlier row in the chosen columns: (row index, index of the first one).
pub fn duplicates(t: &Table, cols: &[bool], header: bool) -> Vec<(usize, usize)> {
    let mut seen: HashMap<Vec<String>, usize> = HashMap::new();
    let mut out = Vec::new();
    for (i, row) in t.rows.iter().enumerate().skip(usize::from(header)) {
        match seen.entry(key(row, cols)) {
            std::collections::hash_map::Entry::Occupied(first) => out.push((i, *first.get())),
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(i);
            }
        }
    }
    out
}

/// Take the repeating rows out; the first of each stays. The number removed.
pub fn remove_duplicates(t: &mut Table, cols: &[bool], header: bool) -> usize {
    let gone: HashSet<usize> = duplicates(t, cols, header).into_iter().map(|d| d.0).collect();
    let keep = |i: &usize| !gone.contains(i);
    let mut i = 0;
    t.rows.retain(|_| {
        i += 1;
        keep(&(i - 1))
    });
    let mut i = 0;
    t.lines.retain(|_| {
        i += 1;
        keep(&(i - 1))
    });
    gone.len()
}

/// Split one column at a text into as many columns as the longest row needs.
pub fn split_column(t: &mut Table, col: usize, sep: &str, header: bool) -> Result<usize, String> {
    if sep.is_empty() {
        return Err("Type the text to split at".into());
    }
    let parts = t.rows.iter().skip(usize::from(header)).filter_map(|r| r.get(col)).map(|f| f.text.split(sep).count()).max().unwrap_or(1);
    if parts < 2 {
        return Err("This column does not contain that text".into());
    }
    for (i, row) in t.rows.iter_mut().enumerate() {
        if col >= row.len() {
            continue;
        }
        let old = row.remove(col);
        let mut new: Vec<Field> = if header && i == 0 {
            (1..=parts).map(|n| Field::new(format!("{} {n}", old.text))).collect()
        } else {
            old.text.split(sep).map(Field::new).collect()
        };
        new.resize(parts, Field::new(""));
        row.splice(col..col, new);
    }
    Ok(parts)
}

/// Join the chosen columns, in order, into the first of them.
pub fn merge_columns(t: &mut Table, cols: &[bool], sep: &str, header: bool) -> Result<usize, String> {
    let chosen: Vec<usize> = cols.iter().enumerate().filter(|c| *c.1).map(|c| c.0).collect();
    let Some(&first) = chosen.first().filter(|_| chosen.len() > 1) else { return Err("Choose two or more columns to merge".into()) };
    for (i, row) in t.rows.iter_mut().enumerate() {
        let parts: Vec<String> = chosen.iter().filter_map(|&c| row.get(c)).map(|f| f.text.clone()).collect();
        for &c in chosen.iter().rev().filter(|&&c| c != first) {
            if c < row.len() {
                row.remove(c);
            }
        }
        if let Some(f) = row.get_mut(first) {
            f.text = parts.join(if header && i == 0 { " " } else { sep });
        }
    }
    Ok(chosen.len())
}

fn kind_of(s: &str) -> &'static str {
    let v = s.trim();
    let date = |sep: char| {
        let p: Vec<&str> = v.split([' ', 'T']).next().unwrap_or("").split(sep).collect();
        p.len() == 3 && p.iter().all(|x| !x.is_empty() && x.len() <= 4 && x.bytes().all(|b| b.is_ascii_digit())) && p.iter().any(|x| x.len() == 4 || x.len() == 2)
    };
    if v.is_empty() {
        "empty"
    } else if v.parse::<i64>().is_ok() {
        "integer"
    } else if v.replace(',', ".").parse::<f64>().is_ok_and(f64::is_finite) {
        "decimal"
    } else if date('-') || date('.') || date('/') {
        "date"
    } else if ["true", "false", "yes", "no"].iter().any(|b| v.eq_ignore_ascii_case(b)) {
        "boolean"
    } else {
        "text"
    }
}

/// Type, empty and distinct values, smallest and largest of every column, and the lines of the values
/// that do not fit the type most of a column has.
pub fn profile(text: &str, f: Format) -> Result<String, String> {
    let t = csvtools::parse(text, f).map_err(|e| format!("Line {}: {}", e.line, e.what))?;
    if t.rows.is_empty() {
        return Err("There is no text to work on".into());
    }
    let header = t.rows.len() > 1 && t.rows[0].iter().all(|c| matches!(kind_of(&c.text), "text"));
    let names = csvtools::names(&t, header);
    let data = &t.rows[usize::from(header)..];
    let mut out = format!("CSV overview: {} row(s), {} column(s){}\n", data.len(), names.len(), if header { ", first line read as names" } else { "" });
    for (i, name) in names.iter().enumerate() {
        let values: Vec<(&str, usize)> = data.iter().zip(&t.lines[usize::from(header)..]).map(|(r, l)| (r.get(i).map_or("", |c| c.text.as_str()), *l)).collect();
        let empty = values.iter().filter(|v| v.0.trim().is_empty()).count();
        let distinct: HashSet<&str> = values.iter().map(|v| v.0).filter(|v| !v.trim().is_empty()).collect();
        let mut kinds: HashMap<&str, usize> = HashMap::new();
        values.iter().map(|v| kind_of(v.0)).filter(|&k| k != "empty").for_each(|k| *kinds.entry(k).or_default() += 1);
        // Whole numbers among decimals are decimals.
        if kinds.contains_key("decimal") {
            *kinds.entry("decimal").or_default() += kinds.remove("integer").unwrap_or(0);
        }
        let mut order: Vec<(&str, usize)> = kinds.into_iter().collect();
        order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let kind = order.first().map_or("empty", |k| k.0);
        out.push_str(&format!("\n{}. {name}\n   type {kind}, {empty} empty, {} distinct\n", i + 1, distinct.len()));
        let numeric = matches!(kind, "integer" | "decimal");
        let number = |v: &str| v.trim().replace(',', ".").parse::<f64>().ok();
        let mut sorted: Vec<&str> = distinct.iter().copied().filter(|v| !numeric || number(v).is_some()).collect();
        if numeric {
            sorted.sort_by(|a, b| number(a).partial_cmp(&number(b)).unwrap_or(std::cmp::Ordering::Equal));
        } else {
            sorted.sort_unstable();
        }
        if let (Some(min), Some(max)) = (sorted.first(), sorted.last()) {
            out.push_str(&format!("   from {min} to {max}\n"));
        }
        let odd: Vec<&(&str, usize)> = values.iter().filter(|v| {
            let k = kind_of(v.0);
            k != "empty" && k != kind && !(kind == "decimal" && k == "integer") && kind != "text"
        }).collect();
        for (v, line) in odd.iter().take(10) {
            out.push_str(&format!("   line {line}: {v:?} is not {kind}\n"));
        }
        if odd.len() > 10 {
            out.push_str(&format!("   and {} more values that are not {kind}\n", odd.len() - 10));
        }
    }
    Ok(out)
}

/// The rows of two tables matched by the column `name` (empty: the first column): added, removed and
/// changed rows. Columns pair up by name.
pub fn compare(a: &str, b: &str, name: &str, fa: Format, fb: Format) -> Result<String, String> {
    let read = |text: &str, f: Format, which: &str| -> Result<Table, String> {
        let t = csvtools::parse(text, f).map_err(|e| format!("{which}: line {}: {}", e.line, e.what))?;
        if t.rows.is_empty() { Err(format!("{which} is empty")) } else { Ok(t) }
    };
    let (x, y) = (read(a, fa, "The first file")?, read(b, fb, "The second file")?);
    let (nx, ny) = (csvtools::names(&x, true), csvtools::names(&y, true));
    let find = |names: &[String], which: &str| -> Result<usize, String> {
        if name.is_empty() {
            return Ok(0);
        }
        names.iter().position(|n| n.eq_ignore_ascii_case(name.trim())).ok_or_else(|| format!("{which} has no column {name}"))
    };
    let (kx, ky) = (find(&nx, "The first file")?, find(&ny, "The second file")?);
    let index = |t: &Table, k: usize, which: &str| -> Result<HashMap<String, usize>, String> {
        let mut map = HashMap::new();
        for (i, row) in t.rows.iter().enumerate().skip(1) {
            let v = row.get(k).map_or_else(String::new, |f| f.text.clone());
            if map.insert(v.clone(), i).is_some() {
                return Err(format!("{which}: the key {v:?} appears twice (line {})", t.lines[i]));
            }
        }
        Ok(map)
    };
    let (mx, my) = (index(&x, kx, "The first file")?, index(&y, ky, "The second file")?);
    let pairs: Vec<(usize, usize, &str)> = nx.iter().enumerate().filter_map(|(i, n)| ny.iter().position(|m| m == n).map(|j| (i, j, n.as_str()))).collect();
    let line = |r: &[Field]| r.iter().map(|f| f.text.as_str()).collect::<Vec<_>>().join(" | ");
    let mut body = String::new();
    let (mut removed, mut added, mut changed) = (0, 0, 0);
    for (name, n) in nx.iter().filter(|n| !ny.contains(n)).map(|n| (n, '-')).chain(ny.iter().filter(|n| !nx.contains(n)).map(|n| (n, '+'))) {
        body.push_str(&format!("{n} column {name}\n"));
    }
    for (i, row) in x.rows.iter().enumerate().skip(1) {
        let k = row.get(kx).map_or("", |f| f.text.as_str());
        match my.get(k) {
            None => {
                removed += 1;
                body.push_str(&format!("- {k}: {}\n", line(row)));
            }
            Some(&j) => {
                let diff: Vec<String> = pairs
                    .iter()
                    .filter_map(|&(c, d, n)| {
                        let (p, q) = (x.rows[i].get(c).map_or("", |f| f.text.as_str()), y.rows[j].get(d).map_or("", |f| f.text.as_str()));
                        (p != q).then(|| format!("{n}: {p} -> {q}"))
                    })
                    .collect();
                if !diff.is_empty() {
                    changed += 1;
                    body.push_str(&format!("~ {k}: {}\n", diff.join(", ")));
                }
            }
        }
    }
    for row in y.rows.iter().skip(1) {
        let k = row.get(ky).map_or("", |f| f.text.as_str());
        if !mx.contains_key(k) {
            added += 1;
            body.push_str(&format!("+ {k}: {}\n", line(row)));
        }
    }
    let same = if body.is_empty() { "No differences\n" } else { "" };
    Ok(format!("CSV compare by {}: {added} added, {removed} removed, {changed} changed\n\n{same}{body}", nx[kx]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: Format = Format { delim: ',', quote: '"' };

    fn table(s: &str) -> Table {
        csvtools::parse(s, F).unwrap()
    }

    #[test]
    fn duplicates_by_chosen_columns() {
        let mut t = table("id,name\n1,a\n2,a\n1,a");
        assert_eq!(duplicates(&t, &[true, true], true), [(3, 1)]);
        assert_eq!(duplicates(&t, &[false, true], true), [(2, 1), (3, 1)]);
        assert_eq!(remove_duplicates(&mut t, &[false, true], true), 2);
        assert_eq!(csvtools::write(&t, F), "id,name\n1,a");
        assert_eq!(t.lines.len(), t.rows.len());
    }

    #[test]
    fn split_and_merge() {
        let mut t = table("who,n\nAnn Lee,1\nBo,2");
        assert_eq!(split_column(&mut t, 0, " ", true), Ok(2));
        assert_eq!(csvtools::write(&t, F), "who 1,who 2,n\nAnn,Lee,1\nBo,,2");
        assert_eq!(merge_columns(&mut t, &[true, true, false], "_", true), Ok(2));
        assert_eq!(csvtools::write(&t, F), "who 1 who 2,n\nAnn_Lee,1\nBo_,2");
        assert!(split_column(&mut t, 1, "x", true).is_err());
        assert!(merge_columns(&mut t, &[true, false], "", true).is_err());
    }

    #[test]
    fn the_profile_names_odd_values() {
        let r = profile("id,price,day,note\n1,2.5,2026-01-02,\n2,3,02.03.2026,x\nx,4,2026-01-01,y", F).unwrap();
        assert!(r.contains("3 row(s), 4 column(s), first line read as names"), "{r}");
        assert!(r.contains("type integer, 0 empty, 3 distinct") && r.contains("line 4: \"x\" is not integer"), "{r}");
        assert!(r.contains("type decimal") && r.contains("from 2.5 to 4"), "{r}");
        assert!(r.contains("type date"), "{r}");
        assert!(r.contains("type text, 1 empty, 2 distinct"), "{r}");
    }

    #[test]
    fn compare_by_key() {
        let a = "id,name,city\n1,a,Bern\n2,b,Lyss\n3,c,Biel";
        let b = "id;city;name\n2;Lyss;B\n3;Biel;c\n4;Thun;d";
        let r = compare(a, b, "id", F, Format { delim: ';', quote: '"' }).unwrap();
        assert!(r.starts_with("CSV compare by id: 1 added, 1 removed, 1 changed"), "{r}");
        assert!(r.contains("- 1: 1 | a | Bern") && r.contains("~ 2: name: b -> B") && r.contains("+ 4: 4 | Thun | d"), "{r}");
        assert!(compare(a, a, "", F, F).unwrap().contains("No differences"));
        assert!(compare(a, a, "zip", F, F).is_err());
        assert!(compare("id\n1\n1", a, "id", F, F).is_err());
    }
}
