//! A summary of a JSON or XML document: how deep it is, what it holds and how large its lists are.
//! (CSV has `csvmore::profile`, SQL `sqlformat::overview`.) No UI code.

use std::collections::BTreeMap;

use super::jsontools::{self, Tree};
use super::xmledit;

/// Paths shown at most.
const LIMIT: usize = 200;

#[derive(Default)]
struct Seen {
    count: usize,
    kinds: BTreeMap<&'static str, usize>,
    /// Smallest and largest size of the arrays at this path.
    size: Option<(usize, usize)>,
}

fn walk(t: &Tree, path: &str, depth: usize, deepest: &mut usize, map: &mut Vec<(String, Seen)>, index: &mut std::collections::HashMap<String, usize>) {
    *deepest = (*deepest).max(depth);
    let kind = match t {
        Tree::Null => "null",
        Tree::Bool(_) => "boolean",
        Tree::Number(_) => "number",
        Tree::Str(_) => "string",
        Tree::Array(_) => "array",
        Tree::Object(_) => "object",
    };
    let at = *index.entry(path.to_owned()).or_insert_with(|| {
        map.push((path.to_owned(), Seen::default()));
        map.len() - 1
    });
    let seen = &mut map[at].1;
    seen.count += 1;
    *seen.kinds.entry(kind).or_default() += 1;
    match t {
        Tree::Array(a) => {
            let n = a.len();
            seen.size = Some(seen.size.map_or((n, n), |(lo, hi)| (lo.min(n), hi.max(n))));
            let inner = format!("{path}[*]");
            a.iter().for_each(|v| walk(v, &inner, depth + 1, deepest, map, index));
        }
        Tree::Object(o) => o.iter().for_each(|(k, v)| walk(v, &jsontools::child_path(path, k), depth + 1, deepest, map, index)),
        _ => {}
    }
}

pub fn json(text: &str) -> Result<String, String> {
    let line_col = |e: jsontools::Error| {
        let (l, c) = e.line_col(text);
        format!("Line {l}, column {c}: {}", e.what)
    };
    let tree = jsontools::tree(&jsontools::strip_comments(text).map_err(line_col)?).map_err(line_col)?;
    let (mut deepest, mut map, mut index) = (0, Vec::new(), Default::default());
    walk(&tree, "$", 0, &mut deepest, &mut map, &mut index);
    let values: usize = map.iter().map(|(_, s)| s.count).sum();
    let mut out = format!("JSON overview: {values} value(s), {} path(s), depth {deepest}\n\n", map.len());
    for (path, s) in map.iter().take(LIMIT) {
        let kinds = s.kinds.iter().map(|(k, n)| if s.kinds.len() > 1 { format!("{k} ({n})") } else { (*k).to_owned() }).collect::<Vec<_>>().join(", ");
        out.push_str(&format!("{path}: {kinds}"));
        if s.count > 1 {
            out.push_str(&format!(" x{}", s.count));
        }
        if let Some((lo, hi)) = s.size {
            out.push_str(&if lo == hi { format!(", {lo} item(s)") } else { format!(", {lo} to {hi} items") });
        }
        out.push('\n');
    }
    if map.len() > LIMIT {
        out.push_str(&format!("... and {} more paths\n", map.len() - LIMIT));
    }
    Ok(out)
}

pub fn xml(text: &str) -> Result<String, String> {
    let doc = xmledit::read(text).map_err(|e| {
        let (l, c) = e.line_col(text);
        format!("Line {l}, column {c}: {}", e.what)
    })?;
    let mut order: Vec<String> = Vec::new();
    let mut counts: std::collections::HashMap<String, (usize, BTreeMap<String, usize>)> = Default::default();
    let mut paths: Vec<String> = Vec::with_capacity(doc.elems.len());
    let mut deepest = 0;
    for e in &doc.elems {
        let path = format!("{}/{}", e.parent.map_or("", |p| paths[p].as_str()), e.name);
        deepest = deepest.max(path.matches('/').count());
        let entry = counts.entry(path.clone()).or_insert_with(|| {
            order.push(path.clone());
            Default::default()
        });
        entry.0 += 1;
        e.attrs.iter().for_each(|a| *entry.1.entry(a.0.clone()).or_default() += 1);
        paths.push(path);
    }
    let mut out = format!("XML overview: {} element(s), {} path(s), depth {deepest}\n\n", doc.elems.len(), order.len());
    for path in order.iter().take(LIMIT) {
        let (n, attrs) = &counts[path];
        out.push_str(&format!("{path} x{n}"));
        for (a, k) in attrs {
            out.push_str(&if k == n { format!(" @{a}") } else { format!(" @{a} ({k})") });
        }
        out.push('\n');
    }
    if order.len() > LIMIT {
        out.push_str(&format!("... and {} more paths\n", order.len() - LIMIT));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shape() {
        let r = json("{\"a\": [{\"b\": 1}, {\"b\": \"x\"}], \"c\": []}").unwrap();
        assert!(r.starts_with("JSON overview: 7 value(s), 5 path(s), depth 3"), "{r}");
        assert!(r.contains("$.a: array, 2 item(s)") && r.contains("$.a[*]: object x2") && r.contains("$.a[*].b: number (1), string (1) x2") && r.contains("$.c: array, 0 item(s)"), "{r}");
        assert!(json("{").is_err());
    }

    #[test]
    fn xml_shape() {
        let r = xml("<a><b id='1'/><b/><c><d/></c></a>").unwrap();
        assert!(r.starts_with("XML overview: 5 element(s), 4 path(s), depth 3"), "{r}");
        assert!(r.contains("/a/b x2 @id (1)") && r.contains("/a/c/d x1"), "{r}");
    }
}
