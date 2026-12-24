//! XML as a tree of elements: the outline, query and set by a small path language
//! (`/a/b[2]/@id`, `//name`, `*`, `[@id='x']`), and a comparison of two documents that ignores
//! layout, comments and the order of attributes. No UI code.

use super::jsontools::{Node, OUTLINE_LIMIT};
use super::xmltools::{self, Kind};

#[derive(Debug, Clone)]
pub struct Elem {
    pub name: String,
    /// Byte range of the whole element and of the text between its tags (empty for `<a/>`).
    pub start: usize,
    pub end: usize,
    inner: (usize, usize),
    self_closing: bool,
    open_end: usize,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// Name, value as written, byte range of the value without quotes.
    pub attrs: Vec<(String, String, (usize, usize))>,
    /// Decoded text directly inside, trimmed pieces joined by a blank.
    pub text: String,
    /// `name`, or `name[n]` when siblings share the name.
    pub label: String,
}

/// Elements in document order; the first one is the root.
pub struct Doc {
    pub elems: Vec<Elem>,
}

fn attributes(tag: &str, at: usize) -> Vec<(String, String, (usize, usize))> {
    let mut out = Vec::new();
    let name_end = tag[1..].find(|c: char| c.is_whitespace() || c == '/' || c == '>').map_or(tag.len(), |p| p + 1);
    let mut i = name_end;
    while i < tag.len() {
        let Some(eq) = tag[i..].find('=').map(|p| i + p) else { break };
        let name = tag[i..eq].trim().to_owned();
        let after = &tag[eq + 1..];
        let lead = after.len() - after.trim_start().len();
        let Some(q) = after[lead..].chars().next() else { break };
        let from = eq + 1 + lead + 1;
        let Some(len) = tag[from..].find(q) else { break };
        out.push((name, tag[from..from + len].to_owned(), (at + from, at + from + len)));
        i = from + len + 1;
    }
    out
}

pub fn read(src: &str) -> Result<Doc, xmltools::Error> {
    let bom = src.len() - src.trim_start_matches('\u{feff}').len();
    let toks = xmltools::parse(src).map_err(|e| xmltools::Error { at: e.at + bom, ..e })?;
    let mut elems: Vec<Elem> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for t in &toks {
        let (start, end) = (t.start + bom, t.end + bom);
        match t.kind {
            Kind::Open | Kind::SelfClose => {
                let id = elems.len();
                let parent = stack.last().copied();
                if let Some(p) = parent {
                    elems[p].children.push(id);
                }
                elems.push(Elem { name: t.name.clone(), start, end, inner: (end, end), self_closing: t.kind == Kind::SelfClose, open_end: end, parent, children: Vec::new(), attrs: attributes(&src[start..end], start), text: String::new(), label: t.name.clone() });
                if t.kind == Kind::Open {
                    stack.push(id);
                }
            }
            Kind::Close => {
                if let Some(id) = stack.pop() {
                    elems[id].inner = (elems[id].open_end, start);
                    elems[id].end = end;
                }
            }
            Kind::Text | Kind::Cdata => {
                if let Some(&p) = stack.last() {
                    let raw = &src[start..end];
                    let piece = if t.kind == Kind::Cdata { raw[9..raw.len() - 3].to_owned() } else { xmltools::unescape(raw) };
                    let piece = piece.trim();
                    if !piece.is_empty() {
                        let text = &mut elems[p].text;
                        if !text.is_empty() {
                            text.push(' ');
                        }
                        text.push_str(piece);
                    }
                }
            }
            Kind::Comment | Kind::Other => {}
        }
    }
    // Number the siblings that share a name, once for all elements.
    for p in 0..elems.len() {
        let mut total: std::collections::HashMap<&str, usize> = Default::default();
        elems[p].children.iter().for_each(|&c| *total.entry(elems[c].name.as_str()).or_default() += 1);
        let mut seen: std::collections::HashMap<&str, usize> = Default::default();
        let numbered: Vec<(usize, String)> = elems[p]
            .children
            .iter()
            .filter(|&&c| total[elems[c].name.as_str()] > 1)
            .map(|&c| {
                let n = seen.entry(elems[c].name.as_str()).or_default();
                *n += 1;
                (c, format!("{}[{n}]", elems[c].name))
            })
            .collect();
        numbered.into_iter().for_each(|(c, label)| elems[c].label = label);
    }
    Ok(Doc { elems })
}

impl Doc {
    pub fn path(&self, id: usize) -> String {
        match self.elems[id].parent {
            Some(p) => format!("{}/{}", self.path(p), self.elems[id].label),
            None => format!("/{}", self.elems[id].label),
        }
    }
}

fn short(s: &str) -> String {
    let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 60 { format!("{}…", one.chars().take(60).collect::<String>()) } else { one }
}

/// The elements as a flat tree, attributes and text in the preview.
pub fn outline(src: &str) -> Result<Vec<Node>, xmltools::Error> {
    let doc = read(src)?;
    let mut depth = vec![0; doc.elems.len()];
    for (id, e) in doc.elems.iter().enumerate() {
        depth[id] = e.parent.map_or(0, |p| depth[p] + 1);
    }
    Ok(doc
        .elems
        .iter()
        .enumerate()
        .take(OUTLINE_LIMIT)
        .map(|(id, e)| {
            let attrs = e.attrs.iter().map(|(k, v, _)| format!("{k}=\"{v}\"")).collect::<Vec<_>>().join(" ");
            let preview = [attrs.as_str(), e.text.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("  ");
            Node { depth: depth[id], label: e.label.clone(), preview: short(&preview), at: e.start, has_children: !e.children.is_empty() }
        })
        .collect())
}

#[derive(Debug, PartialEq)]
enum Filter {
    Nth(usize),
    Attr(String, Option<String>),
}

#[derive(Debug)]
struct Step {
    deep: bool,
    name: String,
    filters: Vec<Filter>,
}

#[derive(Debug)]
struct Path {
    steps: Vec<Step>,
    attr: Option<String>,
}

const BAD_PATH: &str = "This path cannot be read (examples: /catalog/book[2]/title, //price, //book[@id='b1']/@lang)";

fn parse_path(path: &str) -> Option<Path> {
    let mut rest = path.trim();
    let mut steps = Vec::new();
    let mut attr = None;
    if !rest.starts_with('/') {
        return None;
    }
    while !rest.is_empty() {
        let deep = rest.starts_with("//");
        rest = rest.strip_prefix(if deep { "//" } else { "/" })?;
        if let Some(a) = rest.strip_prefix('@') {
            if deep || a.is_empty() || a.contains(['/', '[']) || steps.is_empty() {
                return None;
            }
            attr = Some(a.to_owned());
            break;
        }
        let end = rest.find(['/', '[']).unwrap_or(rest.len());
        let name = rest[..end].trim().to_owned();
        if name.is_empty() {
            return None;
        }
        rest = &rest[end..];
        let mut filters = Vec::new();
        while let Some(r) = rest.strip_prefix('[') {
            let close = r.find(']')?;
            let body = r[..close].trim();
            filters.push(match body.strip_prefix('@') {
                Some(a) => match a.split_once('=') {
                    Some((k, v)) => {
                        let v = v.trim();
                        let q = v.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
                        Filter::Attr(k.trim().to_owned(), Some(v.strip_prefix(q)?.strip_suffix(q)?.to_owned()))
                    }
                    None => Filter::Attr(a.trim().to_owned(), None),
                },
                None => Filter::Nth(body.parse().ok().filter(|&n| n > 0)?),
            });
            rest = &r[close + 1..];
        }
        steps.push(Step { deep, name, filters });
    }
    Some(Path { steps, attr })
}

fn descendants(doc: &Doc, id: usize, out: &mut Vec<usize>) {
    for &c in &doc.elems[id].children {
        out.push(c);
        descendants(doc, c, out);
    }
}

fn select(doc: &Doc, path: &Path) -> Vec<usize> {
    // `None` is the document above the root.
    let mut found: Vec<Option<usize>> = vec![None];
    for step in &path.steps {
        let mut next: Vec<usize> = Vec::new();
        for f in &found {
            let mut pool = match f {
                None if step.deep => (0..doc.elems.len()).collect(),
                None => vec![0],
                Some(id) if step.deep => {
                    let mut all = Vec::new();
                    descendants(doc, *id, &mut all);
                    all
                }
                Some(id) => doc.elems[*id].children.clone(),
            };
            pool.retain(|&c| step.name == "*" || doc.elems[c].name == step.name);
            for filter in &step.filters {
                match filter {
                    Filter::Nth(n) => pool = pool.get(n - 1).copied().into_iter().collect(),
                    Filter::Attr(k, v) => pool.retain(|&c| doc.elems[c].attrs.iter().any(|(a, val, _)| a == k && v.as_ref().is_none_or(|v| xmltools::unescape(val) == *v))),
                }
            }
            next.extend(pool);
        }
        next.sort_unstable();
        next.dedup();
        found = next.into_iter().map(Some).collect();
    }
    found.into_iter().flatten().collect()
}

/// What a path selects: the elements as written, or the values of an attribute; and their number.
pub fn query(src: &str, path: &str) -> Result<(String, usize), String> {
    let p = parse_path(path).ok_or(BAD_PATH)?;
    let doc = read(src).map_err(|e| err_text(src, &e))?;
    let found = select(&doc, &p);
    let out: Vec<String> = match &p.attr {
        Some(a) => found.iter().filter_map(|&id| doc.elems[id].attrs.iter().find(|x| x.0 == *a).map(|x| xmltools::unescape(&x.1))).collect(),
        None => found.iter().map(|&id| src[doc.elems[id].start..doc.elems[id].end].to_owned()).collect(),
    };
    Ok((out.join("\n"), out.len()))
}

fn err_text(src: &str, e: &xmltools::Error) -> String {
    let (line, col) = e.line_col(src);
    format!("The document: line {line}, column {col}: {}", e.what)
}

fn one(doc: &Doc, p: &Path) -> Result<usize, String> {
    match select(doc, p).as_slice() {
        [] => Err("Nothing matches this path".into()),
        [id] => Ok(*id),
        many => Err(format!("{} elements match; add [n] to pick one", many.len())),
    }
}

/// Byte offset of the element (or attribute value) a path leads to.
pub fn locate(src: &str, path: &str) -> Result<usize, String> {
    let p = parse_path(path).ok_or(BAD_PATH)?;
    let doc = read(src).map_err(|e| err_text(src, &e))?;
    let e = &doc.elems[one(&doc, &p)?];
    match &p.attr {
        Some(a) => e.attrs.iter().find(|x| x.0 == *a).map(|x| x.2 .0).ok_or_else(|| "There is no such attribute".into()),
        None => Ok(e.start),
    }
}

/// Set the text of an element or an attribute; comments and layout stay. A missing attribute or a
/// missing last element is added.
pub fn set_at(src: &str, path: &str, value: &str) -> Result<String, String> {
    let p = parse_path(path).ok_or(BAD_PATH)?;
    let doc = read(src).map_err(|e| err_text(src, &e))?;
    let new = xmltools::escape(value);
    let replace = |a: usize, b: usize, with: &str| format!("{}{with}{}", &src[..a], &src[b..]);
    if select(&doc, &p).is_empty() && p.attr.is_none() && p.steps.len() > 1 {
        let parent = Path { steps: Vec::from_iter(p.steps.iter().take(p.steps.len() - 1).map(|s| Step { deep: s.deep, name: s.name.clone(), filters: s.filters.iter().map(|f| match f { Filter::Nth(n) => Filter::Nth(*n), Filter::Attr(k, v) => Filter::Attr(k.clone(), v.clone()) }).collect() })), attr: None };
        let last = &p.steps[p.steps.len() - 1];
        if last.deep || last.name == "*" || !last.filters.is_empty() {
            return Err("Nothing matches this path".into());
        }
        let e = &doc.elems[one(&doc, &parent)?];
        let element = format!("<{0}>{new}</{0}>", last.name);
        if e.self_closing {
            let open = src[e.start..e.end].trim_end_matches("/>").trim_end();
            return Ok(replace(e.start, e.end, &format!("{open}>{element}</{}>", e.name)));
        }
        let at = src[..e.inner.1].trim_end().len();
        let eol = if src.contains("\r\n") { "\r\n" } else { "\n" };
        let text = match e.children.last().map(|&c| doc.elems[c].start) {
            Some(first) if src[at..e.inner.1].contains('\n') => {
                let line = src[..first].rfind('\n').map_or(0, |p| p + 1);
                format!("{eol}{}{element}", &src[line..first])
            }
            _ => element,
        };
        return Ok(replace(at, at, &text));
    }
    let e = &doc.elems[one(&doc, &p)?];
    if let Some(a) = &p.attr {
        return Ok(match e.attrs.iter().find(|x| x.0 == *a) {
            Some((_, _, (from, to))) => replace(*from, *to, &new),
            None => {
                let tag = &src[e.start..e.open_end];
                let at = e.start + tag.trim_end_matches('>').trim_end_matches('/').trim_end().len();
                replace(at, at, &format!(" {a}=\"{new}\""))
            }
        });
    }
    if !e.children.is_empty() {
        return Err("This element holds other elements; set the text of one of them".into());
    }
    if e.self_closing {
        let open = src[e.start..e.end].trim_end_matches("/>").trim_end();
        return Ok(replace(e.start, e.end, &format!("{open}>{new}</{}>", e.name)));
    }
    Ok(replace(e.inner.0, e.inner.1, &new))
}

fn compare_elem(a: &Doc, i: usize, b: &Doc, j: usize, out: &mut Vec<String>) {
    let (x, y) = (&a.elems[i], &b.elems[j]);
    let path = a.path(i);
    for (k, v, _) in &x.attrs {
        match y.attrs.iter().find(|t| t.0 == *k) {
            None => out.push(format!("- {path}/@{k} = {v}")),
            Some((_, w, _)) if xmltools::unescape(v) != xmltools::unescape(w) => out.push(format!("~ {path}/@{k}: {v} -> {w}")),
            _ => {}
        }
    }
    for (k, v, _) in y.attrs.iter().filter(|t| !x.attrs.iter().any(|u| u.0 == t.0)) {
        out.push(format!("+ {path}/@{k} = {v}"));
    }
    if x.text != y.text {
        out.push(format!("~ {path}: {} -> {}", short(&x.text), short(&y.text)));
    }
    // Children pair up by name and position among their name.
    let key = |d: &Doc, c: usize, seen: &mut std::collections::HashMap<String, usize>| {
        let n = seen.entry(d.elems[c].name.clone()).or_insert(0);
        *n += 1;
        (d.elems[c].name.clone(), *n, c)
    };
    let mut seen = Default::default();
    let left: Vec<_> = x.children.iter().map(|&c| key(a, c, &mut seen)).collect();
    let mut seen = Default::default();
    let right: Vec<_> = y.children.iter().map(|&c| key(b, c, &mut seen)).collect();
    let index: std::collections::HashMap<(&str, usize), usize> = right.iter().map(|(n, k, c)| ((n.as_str(), *k), *c)).collect();
    let mut used = std::collections::HashSet::new();
    for (name, n, c) in &left {
        match index.get(&(name.as_str(), *n)) {
            Some(&d) => {
                used.insert(d);
                compare_elem(a, *c, b, d, out);
            }
            None => out.push(format!("- {}", a.path(*c))),
        }
    }
    for (_, _, d) in right.iter().filter(|r| !used.contains(&r.2)) {
        out.push(format!("+ {}", b.path(*d)));
    }
}

/// The differences between two documents (`-` only in the first, `+` only in the second, `~` changed).
/// The error names which document (`true`: the second) is not well-formed.
pub fn compare(a: &str, b: &str) -> Result<Vec<String>, (bool, xmltools::Error)> {
    let x = read(a).map_err(|e| (false, e))?;
    let y = read(b).map_err(|e| (true, e))?;
    let mut out = Vec::new();
    match (x.elems.first(), y.elems.first()) {
        (Some(p), Some(q)) if p.name == q.name => compare_elem(&x, 0, &y, 0, &mut out),
        (p, q) => {
            out.extend(p.map(|p| format!("- /{}", p.name)));
            out.extend(q.map(|q| format!("+ /{}", q.name)));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "<?xml version=\"1.0\"?>\n<shop>\n  <!-- books -->\n  <book id=\"b1\"><title>One &amp; two</title><price>3</price></book>\n  <book id=\"b2\" lang='de'><title>Zwei</title></book>\n  <empty/>\n</shop>";

    #[test]
    fn outline_query_and_locate() {
        let o = outline(DOC).unwrap();
        assert_eq!(o.iter().map(|n| n.label.as_str()).collect::<Vec<_>>(), ["shop", "book[1]", "title", "price", "book[2]", "title", "empty"]);
        assert_eq!(o[1].preview, "id=\"b1\"");
        assert_eq!(o[2].preview, "One & two");
        assert_eq!(query(DOC, "//title").unwrap().1, 2);
        assert_eq!(query(DOC, "/shop/book[@id='b2']/title").unwrap(), ("<title>Zwei</title>".to_owned(), 1));
        assert_eq!(query(DOC, "//book/@id").unwrap(), ("b1\nb2".to_owned(), 2));
        assert_eq!(query(DOC, "/shop/*").unwrap().1, 3);
        assert_eq!(query(DOC, "/shop/nothing").unwrap().1, 0);
        assert!(query(DOC, "book").is_err());
        assert!(DOC[locate(DOC, "/shop/book[2]").unwrap()..].starts_with("<book id=\"b2\""));
        assert!(locate(DOC, "//title").is_err());
    }

    #[test]
    fn set_keeps_the_rest() {
        assert_eq!(set_at(DOC, "/shop/book[1]/price", "4").unwrap(), DOC.replace("<price>3", "<price>4"));
        assert_eq!(set_at(DOC, "//book[@id='b2']/@lang", "fr").unwrap(), DOC.replace("'de'", "'fr'"));
        assert_eq!(set_at(DOC, "/shop/book[1]/@lang", "a<b").unwrap(), DOC.replace("\"b1\">", "\"b1\" lang=\"a&lt;b\">"));
        assert_eq!(set_at(DOC, "/shop/empty", "x").unwrap(), DOC.replace("<empty/>", "<empty>x</empty>"));
        assert_eq!(set_at(DOC, "/shop/book[2]/price", "9").unwrap(), DOC.replace("Zwei</title>", "Zwei</title><price>9</price>"));
        let added = set_at(DOC, "/shop/note", "n").unwrap();
        assert!(added.ends_with("<empty/>\n  <note>n</note>\n</shop>"), "{added}");
        assert!(set_at(DOC, "/shop", "x").is_err());
        assert!(set_at(DOC, "//title", "x").is_err());
    }

    #[test]
    fn compare_ignores_layout_and_attribute_order() {
        assert!(compare(DOC, &xmltools::format(DOC, 4).unwrap()).unwrap().is_empty());
        let other = DOC.replace("id=\"b2\" lang='de'", "lang='de' id=\"b2\"").replace("<price>3</price>", "<price>4</price>").replace("<empty/>", "<extra/>");
        assert_eq!(compare(DOC, &other).unwrap(), ["~ /shop/book[1]/price: 3 -> 4", "- /shop/empty", "+ /shop/extra"]);
        assert!(compare(DOC, "<a>").is_err_and(|e| e.0));
    }
}
