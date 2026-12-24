//! Line tools for any text: split lines at a delimiter, join lines, keep or delete lines that
//! contain a text, count how often each line occurs, and report unusual characters.
//! No UI code.

use regex::RegexBuilder;
use std::collections::HashMap;

/// Every line cut at `delim` into several lines; empty pieces are dropped on request.
pub fn split(lines: &[String], delim: &str, drop_empty: bool) -> Result<Vec<String>, String> {
    if delim.is_empty() {
        return Err("Enter the text to split at".into());
    }
    let mut out = Vec::new();
    for line in lines {
        for piece in line.split(delim) {
            if !(drop_empty && piece.trim().is_empty()) {
                out.push(piece.to_owned());
            }
        }
    }
    Ok(out)
}

/// All lines in one, separated by `delim`; empty lines are skipped on request.
pub fn join(lines: &[String], delim: &str, skip_empty: bool) -> Vec<String> {
    vec![lines.iter().filter(|l| !(skip_empty && l.trim().is_empty())).map(String::as_str).collect::<Vec<_>>().join(delim)]
}

/// The lines that contain `needle` (`keep`), or all the others. `regex` reads it as a regular expression.
pub fn filter(lines: &[String], needle: &str, ignore_case: bool, regex: bool, keep: bool) -> Result<Vec<String>, String> {
    if needle.is_empty() {
        return Err("Enter the text to look for".into());
    }
    let re = RegexBuilder::new(&if regex { needle.to_owned() } else { regex::escape(needle) }).case_insensitive(ignore_case).build().map_err(|e| format!("Not a valid expression: {}", e.to_string().lines().last().unwrap_or("")))?;
    Ok(lines.iter().filter(|l| re.is_match(l) == keep).cloned().collect())
}

/// `count<TAB>line`, the most frequent first, equal counts in order of first appearance. Empty
/// lines are counted too. The second value is the number of different lines.
pub fn count(lines: &[String]) -> (Vec<String>, usize) {
    let mut order: Vec<&str> = Vec::new();
    let mut n: HashMap<&str, usize> = HashMap::new();
    for l in lines {
        let c = n.entry(l.as_str()).or_insert(0);
        if *c == 0 {
            order.push(l.as_str());
        }
        *c += 1;
    }
    order.sort_by_key(|l| std::cmp::Reverse(n[l]));
    let out = order.iter().map(|l| format!("{}\t{l}", n[l])).collect();
    (out, n.len())
}

fn kind(c: char) -> &'static str {
    if super::csvtools::is_invisible(c) {
        "invisible or control"
    } else if c.is_whitespace() {
        "space"
    } else if matches!(c, '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{fe58}' | '\u{fe63}' | '\u{ff0d}') {
        "dash"
    } else if matches!(c, '\u{2018}'..='\u{201f}' | '\u{00ab}' | '\u{00bb}' | '\u{2039}' | '\u{203a}' | '\u{02bc}' | '\u{00b4}' | '\u{0060}') {
        "quote"
    } else if c.is_alphabetic() {
        "letter"
    } else if c.is_numeric() {
        "digit"
    } else {
        "symbol"
    }
}

/// A report of the characters that are not printable ASCII (and tabs): code point, kind, count and
/// the first place as line and column. `None` when the text holds only ASCII.
pub fn unusual(lines: &[String]) -> Option<Vec<String>> {
    let mut seen: Vec<(char, usize, usize, usize)> = Vec::new();
    let mut at: HashMap<char, usize> = HashMap::new();
    for (row, line) in lines.iter().enumerate() {
        for (col, c) in line.chars().enumerate() {
            if (' '..='~').contains(&c) || c == '\t' {
                continue;
            }
            match at.get(&c) {
                Some(&i) => seen[i].1 += 1,
                None => {
                    at.insert(c, seen.len());
                    seen.push((c, 1, row + 1, col + 1));
                }
            }
        }
    }
    if seen.is_empty() {
        return None;
    }
    seen.sort_by_key(|s| s.0);
    let total: usize = seen.iter().map(|s| s.1).sum();
    let mut out = vec![format!("{total} unusual characters, {} different", seen.len()), String::new(), "code\tcount\tfirst at\tkind\tcharacter".to_owned()];
    for (c, n, line, col) in seen {
        let shown = if kind(c).starts_with("invisible") || c.is_whitespace() { "(not visible)".to_owned() } else { c.to_string() };
        out.push(format!("U+{:04X}\t{n}\t{line}:{col}\t{}\t{shown}", c as u32, kind(c)));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Vec<String> {
        s.lines().map(str::to_owned).collect()
    }

    #[test]
    fn lines_split_and_join() {
        assert_eq!(split(&v("a,b,,c\nd"), ",", false).unwrap(), ["a", "b", "", "c", "d"]);
        assert_eq!(split(&v("a,b,,c\nd"), ",", true).unwrap(), ["a", "b", "c", "d"]);
        assert!(split(&v("a"), "", false).is_err());
        assert_eq!(join(&v("a\n\nb"), ", ", true), ["a, b"]);
        assert_eq!(join(&v("a\n\nb"), "", false), ["ab"]);
    }

    #[test]
    fn lines_are_kept_or_deleted_by_a_text() {
        let l = v("Apple\nbanana\nApricot");
        assert_eq!(filter(&l, "ap", true, false, true).unwrap(), ["Apple", "Apricot"]);
        assert_eq!(filter(&l, "ap", false, false, true).unwrap(), Vec::<String>::new());
        assert_eq!(filter(&l, "^a", true, true, false).unwrap(), ["banana"]);
        assert_eq!(filter(&l, "a.c", false, false, true).unwrap(), Vec::<String>::new(), "no regular expression unless asked");
        assert!(filter(&l, "(", false, true, true).is_err());
    }

    #[test]
    fn lines_are_counted_most_frequent_first() {
        let (out, different) = count(&v("b\na\nb\nc\na\nb"));
        assert_eq!(out, ["3\tb", "2\ta", "1\tc"]);
        assert_eq!(different, 3);
    }

    #[test]
    fn unusual_characters_are_listed_once_with_their_first_place() {
        assert_eq!(unusual(&v("plain\ttext")), None);
        let r = unusual(&v("a\u{200b}b\nna\u{ef}ve \u{2013} \u{2013}")).unwrap();
        assert_eq!(r[0], "4 unusual characters, 3 different");
        assert!(r.iter().any(|l| l.starts_with("U+200B\t1\t1:2\tinvisible")));
        assert!(r.iter().any(|l| l.starts_with("U+00EF\t1\t2:3\tletter\t\u{ef}")));
        assert!(r.iter().any(|l| l.starts_with("U+2013\t2\t2:7\tdash")));
    }
}
