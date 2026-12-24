//! Text clean-up for any file type: trim lines and turn look-alike characters (spaces, quotes,
//! dashes, underscores, typographic forms) into their plain ASCII versions.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clean {
    /// Remove white space and invisible characters at both ends of every line.
    Trim,
    Spaces,
    Quotes,
    Dashes,
    /// Remove invisible and control characters (tabs stay).
    Invisible,
    /// Ellipsis, ligatures and full-width forms.
    Typographic,
}

/// Characters that take no room on screen. The two joiners are handled by `removable`.
fn zero_width(c: char) -> bool {
    matches!(c, '\u{00AD}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

/// Zero-width joiners are part of emoji and of some scripts: they go only between plain characters.
fn removable(c: char, before: Option<char>, after: Option<char>) -> bool {
    let plain = |x: Option<char>| x.is_none_or(|x| x.is_ascii());
    match c {
        '\u{200C}' | '\u{200D}' => plain(before) && plain(after),
        _ => zero_width(c),
    }
}

fn odd_space(c: char) -> bool {
    matches!(c, '\u{00A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}')
}

fn trim(line: &str) -> String {
    line.trim_matches(|c: char| c.is_whitespace() || c.is_control() || zero_width(c)).to_owned()
}

fn map_without(line: &str, f: impl Fn(char) -> char) -> String {
    let chars: Vec<char> = line.chars().collect();
    chars.iter().enumerate().filter(|&(i, &c)| !removable(c, i.checked_sub(1).map(|p| chars[p]), chars.get(i + 1).copied())).map(|(_, &c)| f(c)).collect()
}

fn single_quote(c: char, sql: bool) -> bool {
    // The backtick quotes names in some SQL dialects, so it stays in SQL.
    matches!(c, '\u{00B4}' | '\u{02B9}' | '\u{02BC}' | '\u{2018}'..='\u{201B}' | '\u{2032}' | '\u{2035}' | '\u{2039}' | '\u{203A}' | '\u{FF07}') || (c == '`' && !sql)
}

fn double_quote(c: char) -> bool {
    matches!(c, '\u{00AB}' | '\u{00BB}' | '\u{201C}'..='\u{201F}' | '\u{2033}' | '\u{2036}' | '\u{FF02}')
}

fn quotes(line: &str) -> String {
    line.chars().map(|c| if single_quote(c, false) { '\'' } else if double_quote(c) { '"' } else { c }).collect()
}

/// Quote clean-up in SQL: a converted apostrophe inside a string literal is doubled, so the
/// statement stays valid. String and comment state carries over from line to line.
fn sql_quotes(lines: &[String]) -> Vec<String> {
    #[derive(PartialEq, Clone, Copy)]
    enum In {
        Code,
        Text,
        Name,
        Block,
    }
    let mut state = In::Code;
    lines
        .iter()
        .map(|line| {
            let mut out = String::with_capacity(line.len());
            let mut it = line.chars().peekable();
            let mut comment = false;
            while let Some(c) = it.next() {
                let new = if single_quote(c, true) { '\'' } else if double_quote(c) { '"' } else { c };
                if !comment {
                    match (state, c) {
                        (In::Code, '\'') => state = In::Text,
                        (In::Code, '"') => state = In::Name,
                        (In::Code, '-') if it.peek() == Some(&'-') => comment = true,
                        (In::Code, '/') if it.peek() == Some(&'*') => state = In::Block,
                        (In::Text, '\'') if it.peek() == Some(&'\'') => {
                            out.push(c);
                            out.extend(it.next());
                            continue;
                        }
                        (In::Text, '\'') => state = In::Code,
                        (In::Name, '"') => state = In::Code,
                        (In::Block, '*') if it.peek() == Some(&'/') => {
                            out.push(c);
                            out.extend(it.next());
                            state = In::Code;
                            continue;
                        }
                        (In::Text, _) if new == '\'' => out.push('\''),
                        _ => {}
                    }
                }
                out.push(new);
            }
            out
        })
        .collect()
}

fn dash(c: char) -> char {
    match c {
        '\u{2010}'..='\u{2015}' | '\u{2043}' | '\u{2212}' | '\u{2E3A}' | '\u{2E3B}' | '\u{FE58}' | '\u{FE63}' | '\u{FF0D}' => '-',
        '\u{2017}' | '\u{203F}' | '\u{2040}' | '\u{FE33}' | '\u{FE34}' | '\u{FE4D}'..='\u{FE4F}' | '\u{FF3F}' => '_',
        _ => c,
    }
}

fn typographic(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for c in line.chars() {
        match c {
            '\u{2026}' => out.push_str("..."),
            '\u{FB00}' => out.push_str("ff"),
            '\u{FB01}' => out.push_str("fi"),
            '\u{FB02}' => out.push_str("fl"),
            '\u{FB03}' => out.push_str("ffi"),
            '\u{FB04}' => out.push_str("ffl"),
            '\u{FF01}'..='\u{FF5E}' => out.push(char::from_u32(c as u32 - 0xFEE0).unwrap_or(c)),
            _ => out.push(c),
        }
    }
    out
}

/// Run one clean-up over whole lines (without line breaks). `sql` protects SQL quoting.
pub fn apply(op: Clean, lines: &[String], sql: bool) -> Vec<String> {
    let each = |f: &dyn Fn(&str) -> String| lines.iter().map(|l| f(l)).collect();
    match op {
        Clean::Trim => each(&trim),
        Clean::Spaces => each(&|l| map_without(l, |c| if odd_space(c) { ' ' } else { c })),
        Clean::Quotes if sql => sql_quotes(lines),
        Clean::Quotes => each(&quotes),
        Clean::Dashes => each(&|l| l.chars().map(dash).collect()),
        Clean::Invisible => each(&|l| {
            let kept = map_without(l, |c| c);
            kept.chars().filter(|&c| c == '\t' || !c.is_control()).collect()
        }),
        Clean::Typographic => each(&typographic),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(op: Clean, s: &str, sql: bool) -> String {
        apply(op, &[s.to_owned()], sql).join("\n")
    }

    #[test]
    fn trim_removes_visible_and_invisible_ends_only() {
        assert_eq!(one(Clean::Trim, "\u{FEFF} \t\u{00A0}a  b\u{200B}\u{3000} \t", false), "a  b");
        assert_eq!(one(Clean::Trim, "\u{200B} ", false), "");
    }

    #[test]
    fn spaces_become_plain_and_zero_width_goes() {
        assert_eq!(one(Clean::Spaces, "a\u{00A0}b\u{2003}c\u{200B}d\te", false), "a b cd\te");
        // The joiner inside an emoji stays.
        let family = "\u{1F468}\u{200D}\u{1F469}";
        assert_eq!(one(Clean::Spaces, family, false), family);
        assert_eq!(one(Clean::Spaces, "a\u{200D}b", false), "ab");
    }

    #[test]
    fn quotes_in_text_and_in_sql() {
        assert_eq!(one(Clean::Quotes, "\u{2018}a\u{2019} \u{201E}b\u{201C} \u{00AB}c\u{00BB} d\u{00B4}s `e`", false), "'a' \"b\" \"c\" d's 'e'");
        // In SQL the backtick stays and an apostrophe inside a string is doubled.
        assert_eq!(one(Clean::Quotes, "SELECT `a`, 'O\u{2019}Brien', \u{2018}x\u{2019} -- it\u{2019}s", true), "SELECT `a`, 'O''Brien', 'x' -- it's");
        assert_eq!(one(Clean::Quotes, "'a''b' /* \u{2019} */ \"n\u{2019}\"", true), "'a''b' /* ' */ \"n'\"");
        // A string that spans lines keeps doubling.
        assert_eq!(apply(Clean::Quotes, &["'a".to_owned(), "b\u{2019}c'".to_owned()], true), ["'a", "b''c'"]);
    }

    #[test]
    fn dashes_stay_dashes_and_underscores_stay_underscores() {
        assert_eq!(one(Clean::Dashes, "a\u{2013}b\u{2014}c\u{2212}d-e \u{FF3F}f_", false), "a-b-c-d-e _f_");
    }

    #[test]
    fn invisible_and_typographic() {
        assert_eq!(one(Clean::Invisible, "a\u{200E}\u{0007}\tb\u{00A0}", false), "a\tb\u{00A0}");
        assert_eq!(one(Clean::Typographic, "\u{FB01}le\u{2026} \u{FF21}\u{FF11}", false), "file... A1");
    }
}
