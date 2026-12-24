//! JSON changes at a path: set a value (keeps comments and layout), find the place of a path, sort the
//! names of one object, flatten to `path=value` lines and back, and placeholder detection. No UI code.

use super::jsontools::{self, child_path, parse_as, steps, unquoted, Step, Tree, Value};

const BAD_PATH: &str = "This path cannot be read (examples: $.items[0].name, name, items[1])";

fn line_col_of(text: &str, at: usize) -> String {
    let e = jsontools::Error { at, what: "" };
    let (l, c) = e.line_col(text);
    format!("line {l}, column {c}")
}

fn root_of(text: &str) -> Result<Value, String> {
    parse_as(text, true).map_err(|e| format!("The document: {}: {}", line_col_of(text, e.at), e.what))
}

fn single_steps(path: &str) -> Result<Vec<Step>, String> {
    let s = steps(path).ok_or(BAD_PATH)?;
    if s.iter().any(|s| matches!(s, Step::All | Step::Deep(_))) {
        return Err("This needs a path to one place (no * and no ..)".into());
    }
    Ok(s)
}

fn child<'a>(v: &'a Value, step: &Step, text: &str) -> Option<&'a Value> {
    match (step, v) {
        (Step::Name(n), Value::Object(_, _, items)) => items.iter().rev().find(|((a, b), _)| unquoted(&text[*a..*b]) == *n).map(|(_, v)| v),
        (Step::Index(i), Value::Array(_, _, items)) => {
            let i = if *i < 0 { items.len() as i64 + i } else { *i };
            usize::try_from(i).ok().and_then(|i| items.get(i))
        }
        _ => None,
    }
}

/// Byte offset of the value a path leads to.
pub fn locate(text: &str, path: &str) -> Result<usize, String> {
    let root = root_of(text)?;
    let mut v = &root;
    for step in &single_steps(path)? {
        v = child(v, step, text).ok_or("Nothing matches this path")?;
    }
    Ok(v.span().0)
}

/// The value as it is written into the document: JSON as typed, anything else as a string.
fn literal(value: &str) -> String {
    let v = value.trim();
    if parse_as(v, false).is_ok() { v.to_owned() } else { jsontools::escape(v) }
}

fn indent_of(text: &str, at: usize) -> String {
    let start = text[..at].rfind('\n').map_or(0, |p| p + 1);
    text[start..].chars().take_while(|&c| c == ' ' || c == '\t').collect()
}

/// Put `entry` after the last item of an object or array (`open`..`close` bytes).
fn append(text: &str, open: usize, close_end: usize, last: Option<(usize, usize)>, entry: &str) -> String {
    let close = close_end - 1;
    let mut out = text.to_owned();
    let Some((first_byte, end)) = last else {
        // Empty: `{}` becomes `{entry}`; a comment inside stays.
        out.insert_str(open + 1, entry);
        return out;
    };
    let rest_of_line = &text[end..text[end..].find('\n').map_or(text.len(), |p| end + p)];
    let after = rest_of_line.trim_start();
    let has_comma = after.starts_with(',');
    let tail = after.strip_prefix(',').unwrap_or(after).trim_start();
    let own_line = text[end..close].contains('\n') && (tail.is_empty() || tail.starts_with("//") || tail.starts_with("/*"));
    if own_line {
        let line_end = end + rest_of_line.trim_end().len();
        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let indent = indent_of(text, first_byte);
        out.insert_str(line_end, &format!("{eol}{indent}{entry}{}", if has_comma { "," } else { "" }));
        if !has_comma {
            out.insert(end, ',');
        }
    } else if has_comma {
        let comma = end + rest_of_line.find(',').unwrap_or(0);
        out.insert_str(comma + 1, &format!(" {entry}"));
    } else {
        out.insert_str(end, &format!(", {entry}"));
    }
    out
}

/// Set the value at a path. A missing name is added to its object and the index after the last one to
/// its array; comments and the rest of the text stay as they are.
pub fn set_at(text: &str, path: &str, value: &str) -> Result<String, String> {
    let root = root_of(text)?;
    let s = single_steps(path)?;
    if value.trim().is_empty() {
        return Err("Type a value after = (\"\" is an empty text)".into());
    }
    let new = literal(value);
    let Some((last, parents)) = s.split_last() else {
        let (a, b) = root.span();
        return Ok(format!("{}{new}{}", &text[..a], &text[b..]));
    };
    let mut v = &root;
    for step in parents {
        v = child(v, step, text).ok_or("The parent of this path does not exist")?;
    }
    if let Some(found) = child(v, last, text) {
        let (a, b) = found.span();
        return Ok(format!("{}{new}{}", &text[..a], &text[b..]));
    }
    match (last, v) {
        (Step::Name(n), Value::Object(a, b, items)) => {
            let prev = items.last().map(|((k, _), v)| (*k, v.span().1));
            Ok(append(text, *a, *b, prev, &format!("{}: {new}", jsontools::escape(n))))
        }
        (Step::Index(i), Value::Array(a, b, items)) if *i == items.len() as i64 => {
            let prev = items.last().map(|v| v.span());
            Ok(append(text, *a, *b, prev, &new))
        }
        _ => Err("This path does not fit the document (a name needs an object, a new index must be the next one)".into()),
    }
}

fn innermost_object(v: &Value, at: usize) -> Option<&Value> {
    let (a, b) = v.span();
    if at < a || at > b {
        return None;
    }
    let inner = match v {
        Value::Array(_, _, items) => items.iter().find_map(|i| innermost_object(i, at)),
        Value::Object(_, _, items) => items.iter().find_map(|(_, i)| innermost_object(i, at)),
        Value::Scalar(..) => None,
    };
    inner.or_else(|| matches!(v, Value::Object(..)).then_some(v))
}

/// Sort the names of the innermost object around byte offset `at`; everything else stays as written.
/// The entries are moved as they are, so their own layout and order stay.
pub fn sort_keys_at(text: &str, at: usize) -> Result<String, String> {
    let root = root_of(text)?;
    let Some(Value::Object(a, b, items)) = innermost_object(&root, at) else { return Err("The cursor is not inside an object".into()) };
    if items.len() < 2 {
        return Err("This object has nothing to sort".into());
    }
    // Comments between entries would not know where to go.
    let mut gaps = vec![&text[a + 1..items[0].0 .0]];
    gaps.extend(items.windows(2).map(|w| &text[w[0].1.span().1..w[1].0 .0]));
    gaps.push(&text[items[items.len() - 1].1.span().1..b - 1]);
    if gaps.iter().any(|g| g.contains("//") || g.contains("/*")) {
        return Err("This object has comments between its entries; sorting would misplace them".into());
    }
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_cached_key(|&i| unquoted(&text[items[i].0 .0..items[i].0 .1]));
    if order.iter().enumerate().all(|(i, &j)| i == j) {
        return Err("The names are already in order".into());
    }
    let mut out = text[..items[0].0 .0].to_owned();
    for (slot, &i) in order.iter().enumerate() {
        out.push_str(&text[items[i].0 .0..items[i].1.span().1]);
        if slot + 1 < order.len() {
            out.push_str(gaps[slot + 1]);
        }
    }
    out.push_str(&text[items[items.len() - 1].1.span().1..]);
    Ok(out)
}

fn flat(t: &Tree, path: &str, out: &mut Vec<String>) {
    match t {
        Tree::Object(o) if !o.is_empty() => o.iter().for_each(|(k, v)| flat(v, &child_path(path, k), out)),
        Tree::Array(a) if !a.is_empty() => a.iter().enumerate().for_each(|(i, v)| flat(v, &format!("{path}[{i}]"), out)),
        v => out.push(format!("{}={}", path.strip_prefix("$.").unwrap_or(path), v.to_json())),
    }
}

/// Every value on its own line as `a.b[0].c=value`.
pub fn flatten(text: &str) -> Result<String, String> {
    let t = jsontools::tree(&jsontools::strip_comments(text).map_err(|e| format!("{}: {}", line_col_of(text, e.at), e.what))?).map_err(|e| format!("{}: {}", line_col_of(text, e.at), e.what))?;
    let mut out = Vec::new();
    flat(&t, "$", &mut out);
    Ok(out.join("\n"))
}

/// The byte position of the `=` that ends the path (not one inside `["a=b"]`).
fn split_at_equals(line: &str) -> Option<usize> {
    let (mut quote, mut escaped) = (None, false);
    for (i, c) in line.char_indices() {
        match quote {
            Some(q) => {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
            }
            None if c == '"' => quote = Some(c),
            None if c == '=' => return Some(i),
            None => {}
        }
    }
    None
}

/// Largest index a line may name, so a typing error cannot fill the memory.
const MAX_INDEX: i64 = 100_000;

fn put(node: &mut Tree, s: &[Step], value: Tree) -> Result<(), String> {
    let Some((first, rest)) = s.split_first() else {
        *node = value;
        return Ok(());
    };
    match first {
        Step::Name(n) => {
            if *node == Tree::Null {
                *node = Tree::Object(Vec::new());
            }
            let Tree::Object(o) = node else { return Err(format!("{n}: a name below a value that is no object")) };
            let i = o.iter().position(|(k, _)| k == n).unwrap_or_else(|| {
                o.push((n.clone(), Tree::Null));
                o.len() - 1
            });
            put(&mut o[i].1, rest, value)
        }
        Step::Index(i) => {
            if *node == Tree::Null {
                *node = Tree::Array(Vec::new());
            }
            let Tree::Array(a) = node else { return Err(format!("[{i}]: an index below a value that is no array")) };
            let i = usize::try_from(*i).ok().filter(|_| *i <= MAX_INDEX).ok_or(format!("[{i}] is not a usable index"))?;
            if i >= a.len() {
                a.resize(i + 1, Tree::Null);
            }
            put(&mut a[i], rest, value)
        }
        _ => Err("* and .. cannot be used here".into()),
    }
}

/// The reverse of `flatten`.
pub fn unflatten(text: &str) -> Result<String, String> {
    let mut root = Tree::Null;
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let eq = split_at_equals(line).ok_or(format!("Line {}: no = found", n + 1))?;
        let s = steps(line[..eq].trim()).ok_or(format!("Line {}: {BAD_PATH}", n + 1))?;
        let v = line[eq + 1..].trim();
        let value = jsontools::tree(v).unwrap_or_else(|_| Tree::Str(v.to_owned()));
        put(&mut root, &s, value).map_err(|e| format!("Line {}: {e}", n + 1))?;
    }
    jsontools::format(&root.to_json()).map_err(|e| e.what.to_owned())
}

/// The text with `${...}`, `{{...}}` and `:name` markers replaced by `0`.
fn without_placeholders(text: &str, filler: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let (mut rest, mut found) = (text, false);
    let mut before = ' ';
    while let Some(c) = rest.chars().next() {
        let len = if rest.starts_with("${") {
            rest.find('}').map(|p| p + 1)
        } else if rest.starts_with("{{") {
            rest.find("}}").map(|p| p + 2)
        } else if c == ':' && matches!(before, ':' | ',' | '[') && rest[1..].starts_with(|c: char| c.is_alphabetic() || c == '_') {
            Some(1 + rest[1..].find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len() - 1))
        } else {
            None
        };
        if let Some(len) = len {
            out.push_str(filler);
            rest = &rest[len..];
            found = true;
            before = '0';
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
            if !c.is_whitespace() {
                before = c;
            }
        }
    }
    found.then_some(out)
}

/// Is the text a template: not valid as it is, but valid once its placeholders are filled in?
pub fn is_json_template(text: &str) -> bool {
    parse_as(text, true).is_err() && without_placeholders(text, "0").is_some_and(|t| parse_as(&t, true).is_ok())
}

/// The same for XML, where placeholders may stand for names or attributes.
pub fn is_xml_template(text: &str) -> bool {
    // A marker may stand for a name or for whole attributes.
    let fits = |filler| without_placeholders(text, filler).is_some_and(|t| super::xmltools::check(&t).is_none());
    super::xmltools::check(text).is_some() && (fits("x") || fits(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "{\n  // service\n  \"name\": \"a\",\n  \"ports\": [80, 443], // web\n  \"tls\": {\n    \"on\": true\n  }\n}";

    #[test]
    fn set_keeps_comments_and_adds_what_is_missing() {
        assert_eq!(set_at(DOC, "name", "b").unwrap(), DOC.replace("\"a\"", "\"b\""));
        assert_eq!(set_at(DOC, "$.ports[1]", "8443").unwrap(), DOC.replace("443", "8443"));
        assert_eq!(set_at(DOC, "ports[2]", "8080").unwrap(), DOC.replace("443]", "443, 8080]"));
        assert_eq!(set_at(DOC, "tls.min", "1.2").unwrap(), DOC.replace("\"on\": true", "\"on\": true,\n    \"min\": 1.2"));
        let added = set_at(DOC, "debug", "false").unwrap();
        assert!(added.contains("  },\n  \"debug\": false\n}"), "{added}");
        assert!(added.contains("// web"));
        assert_eq!(set_at("{\"a\":1}", "b", "x y").unwrap(), "{\"a\":1, \"b\": \"x y\"}");
        assert_eq!(set_at("{}", "b", "[]").unwrap(), "{\"b\": []}");
        assert_eq!(set_at("{\n  \"a\": 1 // c\n}", "b", "2").unwrap(), "{\n  \"a\": 1, // c\n  \"b\": 2\n}");
        assert_eq!(set_at("{\n  \"a\": 1,\n}", "b", "2").unwrap(), "{\n  \"a\": 1,\n  \"b\": 2,\n}");
        assert!(set_at(DOC, "nope.x", "1").is_err());
        assert!(set_at(DOC, "ports[5]", "1").is_err());
        assert!(set_at(DOC, "ports[*]", "1").is_err());
    }

    #[test]
    fn locating_and_sorting_one_object() {
        assert_eq!(&DOC[locate(DOC, "tls.on").unwrap()..][..4], "true");
        assert!(locate(DOC, "x").is_err());
        let src = "{\"b\": {\"z\": 1, \"a\": 2}, \"a\": 0}";
        let at = src.find("\"z\"").unwrap();
        assert_eq!(sort_keys_at(src, at).unwrap(), "{\"b\": {\"a\": 2, \"z\": 1}, \"a\": 0}");
        assert_eq!(sort_keys_at(src, 0).unwrap(), "{\"a\": 0, \"b\": {\"z\": 1, \"a\": 2}}");
        assert_eq!(sort_keys_at("{\n  \"b\": 1,\n  \"a\": 2\n}", 0).unwrap(), "{\n  \"a\": 2,\n  \"b\": 1\n}");
        assert!(sort_keys_at("{\n  // x\n  \"b\": 1,\n  \"a\": 2\n}", 0).is_err());
    }

    #[test]
    fn flatten_and_back() {
        let src = "{\"a\": {\"b\": [1, \"x=y\", {}]}, \"odd.name\": null}";
        let lines = flatten(src).unwrap();
        assert_eq!(lines, "a.b[0]=1\na.b[1]=\"x=y\"\na.b[2]={}\n$[\"odd.name\"]=null");
        assert_eq!(jsontools::minify(&unflatten(&lines).unwrap()).unwrap(), jsontools::minify(src).unwrap());
        assert!(unflatten("a=1\na.b=2").is_err());
        assert!(unflatten("a[999999999]=1").is_err());
    }

    #[test]
    fn templates_are_recognised() {
        assert!(is_json_template("{\"a\": ${A}, \"b\": {{ b }}, \"c\": :c}"));
        assert!(!is_json_template("{\"a\": }"));
        assert!(!is_json_template("{\"a\": \"${A}\"}"));
        assert!(is_xml_template("<a {{ attrs }}></a>"));
        assert!(!is_xml_template("<a></b>"));
    }
}
