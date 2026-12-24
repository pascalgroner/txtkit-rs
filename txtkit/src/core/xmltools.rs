//! XML tools: a well-formedness check with the place of the first error, indenting, minifying,
//! removing comments, escaping text and the path of a position. The reader is small and checks
//! structure only (names, quotes, nesting, `&` signs); it does not read DTDs or namespaces.
//! No UI code.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    /// Byte offset of the problem.
    pub at: usize,
    pub what: String,
}

impl Error {
    fn new(at: usize, what: impl Into<String>) -> Error {
        Error { at, what: what.into() }
    }

    /// Line and column (from 1, in characters) of the place.
    pub fn line_col(&self, text: &str) -> (usize, usize) {
        let before = &text[..self.at.min(text.len())];
        (before.matches('\n').count() + 1, before.rsplit('\n').next().unwrap_or("").chars().count() + 1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Open,
    SelfClose,
    Close,
    Text,
    Comment,
    Cdata,
    /// `<?...?>` and `<!DOCTYPE ...>`.
    Other,
}

#[derive(Debug, Clone)]
pub(crate) struct Tok {
    pub(crate) kind: Kind,
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) name: String,
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == ':'
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | ':' | '-' | '.' | '\u{b7}')
}

/// Is the `&` at the start of `s` the start of a character or entity reference?
fn reference_len(s: &str) -> Option<usize> {
    let body = s.strip_prefix('&')?;
    let end = body.find(';')?;
    let name = &body[..end];
    let ok = match name.strip_prefix('#') {
        Some(num) => match num.strip_prefix(['x', 'X']) {
            Some(h) => !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()),
            None => !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()),
        },
        None => name.chars().next().is_some_and(is_name_start) && name.chars().all(is_name_char),
    };
    ok.then_some(end + 2)
}

fn tokenize(src: &str) -> Result<Vec<Tok>, Error> {
    let mut toks = Vec::new();
    let mut i = 0;
    let find = |from: usize, pat: &str, what: &str, at: usize| src[from..].find(pat).map(|p| from + p + pat.len()).ok_or_else(|| Error::new(at, what));
    while i < src.len() {
        let rest = &src[i..];
        if !rest.starts_with('<') {
            let end = rest.find('<').map_or(src.len(), |p| i + p);
            let mut j = i;
            while let Some(p) = src[j..end].find('&') {
                match reference_len(&src[j + p..end]) {
                    Some(n) => j += p + n,
                    None => return Err(Error::new(j + p, "a lone & must be written &amp;")),
                }
            }
            toks.push(Tok { kind: Kind::Text, start: i, end, name: String::new() });
            i = end;
            continue;
        }
        let tok = |kind, end: usize, name: String| Tok { kind, start: i, end, name };
        if rest.starts_with("<!--") {
            let end = find(i + 4, "-->", "the comment is not closed", i)?;
            toks.push(tok(Kind::Comment, end, String::new()));
            i = end;
        } else if rest.starts_with("<![CDATA[") {
            let end = find(i + 9, "]]>", "the CDATA section is not closed", i)?;
            toks.push(tok(Kind::Cdata, end, String::new()));
            i = end;
        } else if rest.starts_with("<?") {
            let end = find(i + 2, "?>", "the instruction is not closed", i)?;
            toks.push(tok(Kind::Other, end, String::new()));
            i = end;
        } else if rest.starts_with("<!") {
            let mut depth = 0;
            let mut end = None;
            for (p, c) in rest.char_indices() {
                match c {
                    '[' => depth += 1,
                    ']' => depth -= 1,
                    '>' if depth <= 0 => {
                        end = Some(i + p + 1);
                        break;
                    }
                    _ => {}
                }
            }
            let end = end.ok_or_else(|| Error::new(i, "the declaration is not closed"))?;
            toks.push(tok(Kind::Other, end, String::new()));
            i = end;
        } else if let Some(after) = rest.strip_prefix("</") {
            let name: String = after.chars().take_while(|&c| is_name_char(c)).collect();
            if !name.chars().next().is_some_and(is_name_start) {
                return Err(Error::new(i + 2, "this is not a tag name"));
            }
            let mut j = i + 2 + name.len();
            j += src[j..].len() - src[j..].trim_start().len();
            if !src[j..].starts_with('>') {
                return Err(Error::new(j, "a closing tag ends with >"));
            }
            toks.push(tok(Kind::Close, j + 1, name));
            i = j + 1;
        } else {
            let name: String = rest[1..].chars().take_while(|&c| is_name_char(c)).collect();
            if !name.chars().next().is_some_and(is_name_start) {
                return Err(Error::new(i, "this < is not the start of a tag (write &lt; for the character)"));
            }
            let mut j = i + 1 + name.len();
            let mut seen: Vec<String> = Vec::new();
            loop {
                let ws = src[j..].len() - src[j..].trim_start().len();
                let sep = ws > 0;
                j += ws;
                let tail = &src[j..];
                if tail.starts_with("/>") {
                    toks.push(tok(Kind::SelfClose, j + 2, name));
                    i = j + 2;
                    break;
                }
                if tail.starts_with('>') {
                    toks.push(tok(Kind::Open, j + 1, name));
                    i = j + 1;
                    break;
                }
                if tail.is_empty() {
                    return Err(Error::new(i, "the tag is not closed"));
                }
                let attr: String = tail.chars().take_while(|&c| is_name_char(c)).collect();
                if !attr.chars().next().is_some_and(is_name_start) {
                    return Err(Error::new(j, "expected an attribute name, > or />"));
                }
                if !sep {
                    return Err(Error::new(j, "attributes are separated by a space"));
                }
                if seen.contains(&attr) {
                    return Err(Error::new(j, format!("the attribute {attr} is given twice")));
                }
                j += attr.len();
                j += src[j..].len() - src[j..].trim_start().len();
                if !src[j..].starts_with('=') {
                    return Err(Error::new(j, "an attribute needs = and a value in quotes"));
                }
                j += 1;
                j += src[j..].len() - src[j..].trim_start().len();
                let Some(q) = src[j..].chars().next().filter(|c| matches!(c, '"' | '\'')) else {
                    return Err(Error::new(j, "the value of an attribute is written in quotes"));
                };
                let close = src[j + 1..].find(q).ok_or_else(|| Error::new(j, "the quote is not closed"))?;
                let value = &src[j + 1..j + 1 + close];
                if let Some(p) = value.find('<') {
                    return Err(Error::new(j + 1 + p, "< is not allowed in a value (write &lt;)"));
                }
                let mut k = 0;
                while let Some(p) = value[k..].find('&') {
                    match reference_len(&value[k + p..]) {
                        Some(n) => k += p + n,
                        None => return Err(Error::new(j + 1 + k + p, "a lone & must be written &amp;")),
                    }
                }
                seen.push(attr);
                j += close + 2;
            }
        }
    }
    Ok(toks)
}

/// The tokens, after checking that tags open and close in order.
pub(crate) fn parse(src: &str) -> Result<Vec<Tok>, Error> {
    let toks = tokenize(src.trim_start_matches('\u{feff}'))?;
    let mut stack: Vec<&Tok> = Vec::new();
    for t in &toks {
        match t.kind {
            Kind::Open => stack.push(t),
            Kind::Close => match stack.pop() {
                Some(open) if open.name == t.name => {}
                Some(open) => return Err(Error::new(t.start, format!("expected </{}> (opened at the position of <{}>), found </{}>", open.name, open.name, t.name))),
                None => return Err(Error::new(t.start, format!("</{}> closes nothing", t.name))),
            },
            _ => {}
        }
    }
    if let Some(open) = stack.last() {
        return Err(Error::new(open.start, format!("<{}> is never closed", open.name)));
    }
    Ok(toks)
}

/// The first error of the text, if any. A text without a tag is an error too.
pub fn check(src: &str) -> Option<Error> {
    if src.trim().is_empty() {
        return None;
    }
    let bom = src.len() - src.trim_start_matches('\u{feff}').len();
    match parse(src) {
        Err(e) => Some(Error { at: e.at + bom, ..e }),
        Ok(t) if !t.iter().any(|t| matches!(t.kind, Kind::Open | Kind::SelfClose)) => Some(Error::new(0, "there is no element")),
        Ok(_) => None,
    }
}

/// The text with every element on its own line, indented by `indent` spaces per level. An
/// element that holds only text stays on one line, and so does an element with mixed content
/// (text between child elements), exactly as written. White space between other tags is replaced.
pub fn format(src: &str, indent: usize) -> Result<String, Error> {
    let src = src.trim_start_matches('\u{feff}');
    let toks = parse(src)?;
    let mut out: Vec<String> = Vec::new();
    let (mut depth, mut i) = (0usize, 0);
    let pad = |d: usize| " ".repeat(d * indent);
    let blank = |t: &Tok| t.kind == Kind::Text && src[t.start..t.end].trim().is_empty();
    while i < toks.len() {
        let t = &toks[i];
        let raw = &src[t.start..t.end];
        match t.kind {
            Kind::Open => {
                let next = toks.get(i + 1);
                let inline = match (next, toks.get(i + 2)) {
                    (Some(x), Some(c)) if x.kind == Kind::Text && !blank(x) && c.kind == Kind::Close => Some((i + 2, src[x.start..x.end].trim())),
                    (Some(c), _) if c.kind == Kind::Close => Some((i + 1, "")),
                    _ => None,
                };
                // Mixed content (text between child elements, as in XHTML or DocBook) stays as written: a line
                // break there would add a space to the text.
                let mixed = if inline.is_none() {
                    let (mut level, mut has_elem, mut has_text, mut end) = (0usize, false, false, None);
                    for (j, x) in toks.iter().enumerate().skip(i + 1) {
                        match x.kind {
                            Kind::Open => {
                                has_elem |= level == 0;
                                level += 1;
                            }
                            Kind::SelfClose => has_elem |= level == 0,
                            Kind::Close if level == 0 => {
                                end = Some(j);
                                break;
                            }
                            Kind::Close => level -= 1,
                            Kind::Text if level == 0 && !blank(x) => has_text = true,
                            Kind::Cdata if level == 0 => has_text = true,
                            _ => {}
                        }
                    }
                    end.filter(|_| has_elem && has_text)
                } else {
                    None
                };
                if let Some(close) = mixed {
                    out.push(format!("{}{}", pad(depth), &src[t.start..toks[close].end]));
                    i = close;
                } else if let Some((close, text)) = inline {
                    let c = &toks[close];
                    out.push(format!("{}{raw}{text}{}", pad(depth), &src[c.start..c.end]));
                    i = close;
                } else {
                    out.push(format!("{}{raw}", pad(depth)));
                    depth += 1;
                }
            }
            Kind::Close => {
                depth = depth.saturating_sub(1);
                out.push(format!("{}{raw}", pad(depth)));
            }
            Kind::Text => {
                for line in raw.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    out.push(format!("{}{line}", pad(depth)));
                }
            }
            _ => out.push(format!("{}{raw}", pad(depth))),
        }
        i += 1;
    }
    Ok(out.join("\n"))
}

/// The text without the white space between tags.
pub fn minify(src: &str) -> Result<String, Error> {
    let src = src.trim_start_matches('\u{feff}');
    let toks = parse(src)?;
    Ok(toks.iter().filter(|t| !(t.kind == Kind::Text && src[t.start..t.end].trim().is_empty())).map(|t| &src[t.start..t.end]).collect())
}

/// The text without comments; a line that held only a comment goes with it.
pub fn strip_comments(src: &str) -> Result<String, Error> {
    let toks = parse(src.trim_start_matches('\u{feff}'))?;
    let bom = src.len() - src.trim_start_matches('\u{feff}').len();
    let mut out = src.to_owned();
    for t in toks.iter().rev().filter(|t| t.kind == Kind::Comment) {
        let (a, b) = (t.start + bom, t.end + bom);
        let line_start = out[..a].rfind('\n').map_or(0, |p| p + 1);
        let line_end = out[b..].find('\n').map_or(out.len(), |p| b + p);
        if out[line_start..a].trim().is_empty() && out[b..line_end].trim().is_empty() {
            out.replace_range(line_start..(line_end + 1).min(out.len()), "");
        } else {
            out.replace_range(a..b, "");
        }
    }
    Ok(out)
}

/// Text as it is written inside an element or a value.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// The reverse of `escape`, with numeric references; unknown references stay as they are.
pub fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let decoded = reference_len(rest).and_then(|n| {
            let name = &rest[1..n - 1];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => name.strip_prefix('#').and_then(|d| match d.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => d.parse().ok(),
                }).and_then(char::from_u32),
            };
            c.map(|c| (c, n))
        });
        match decoded {
            Some((c, n)) => {
                out.push(c);
                rest = &rest[n..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The path of the element at byte offset `at`, like `/catalog/book[2]/title`; the number counts
/// elements of the same name under one parent and is left out when there is only one.
pub fn path_at(src: &str, at: usize) -> Result<String, Error> {
    let toks = parse(src.trim_start_matches('\u{feff}'))?;
    let at = at.saturating_sub(src.len() - src.trim_start_matches('\u{feff}').len());
    // Every element: name, number among its siblings, parent (0 is the document).
    let mut nodes: Vec<(String, usize, usize)> = Vec::new();
    let mut counts: Vec<HashMap<String, usize>> = vec![HashMap::new()];
    let mut stack = vec![0usize];
    let mut chain: Option<Vec<usize>> = None;
    for t in &toks {
        if chain.is_none() && (t.start > at || (t.kind == Kind::Close && at < t.end)) {
            chain = Some(stack.clone());
        }
        match t.kind {
            Kind::Open | Kind::SelfClose => {
                let parent = *stack.last().unwrap_or(&0);
                let n = counts[parent].entry(t.name.clone()).or_insert(0);
                *n += 1;
                nodes.push((t.name.clone(), *n, parent));
                counts.push(HashMap::new());
                let id = nodes.len();
                if t.kind == Kind::SelfClose && chain.is_none() && at < t.end {
                    let mut c = stack.clone();
                    c.push(id);
                    chain = Some(c);
                }
                if t.kind == Kind::Open {
                    stack.push(id);
                }
            }
            Kind::Close => {
                stack.pop();
            }
            _ => {}
        }
    }
    let chain = chain.unwrap_or(stack);
    if chain.len() < 2 {
        return Ok("/".into());
    }
    Ok(chain[1..]
        .iter()
        .map(|&id| {
            let (name, n, parent) = &nodes[id - 1];
            if counts[*parent].get(name).copied().unwrap_or(1) > 1 { format!("/{name}[{n}]") } else { format!("/{name}") }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn well_formed_text_passes_and_errors_name_the_place() {
        assert!(check("<?xml version=\"1.0\"?>\n<a x='1'><b/><!-- c --><![CDATA[<>]]></a>").is_none());
        assert!(check("").is_none());
        let e = check("<a>\n  <b>x</c>\n</a>").unwrap();
        assert_eq!(e.line_col("<a>\n  <b>x</c>\n</a>"), (2, 7));
        assert!(e.what.contains("expected </b>"), "{}", e.what);
        assert!(check("<a><b></a>").unwrap().what.contains("expected </b>"));
        assert!(check("<a>").unwrap().what.contains("never closed"));
        assert!(check("</a>").unwrap().what.contains("closes nothing"));
        assert!(check("<a x=1/>").unwrap().what.contains("quotes"));
        assert!(check("<a x='1' x='2'/>").unwrap().what.contains("twice"));
        assert!(check("<a>fish & chips</a>").unwrap().what.contains("&amp;"));
        assert!(check("<a>fish &amp; chips &#169; &#x41;</a>").is_none());
        assert!(check("<a>1 < 2</a>").is_some());
        assert!(check("<a><!-- open</a>").unwrap().what.contains("comment"));
        assert!(check("just text").unwrap().what.contains("no element"));
    }

    #[test]
    fn indenting_keeps_text_elements_on_one_line() {
        let src = "<?xml version=\"1.0\"?><a><b>x</b><c/><d><e>1</e>\n\n<!-- n --></d><f></f></a>";
        assert_eq!(format(src, 2).unwrap(), "<?xml version=\"1.0\"?>\n<a>\n  <b>x</b>\n  <c/>\n  <d>\n    <e>1</e>\n    <!-- n -->\n  </d>\n  <f></f>\n</a>");
        assert_eq!(format("<a>\n  <b> x </b>\n</a>", 4).unwrap(), "<a>\n    <b>x</b>\n</a>");
        assert!(format("<a>", 2).is_err());
    }

    #[test]
    fn minifying_drops_the_space_between_tags_only() {
        assert_eq!(minify("<a>\n  <b> x </b>\n  <c/>\n</a>").unwrap(), "<a><b> x </b><c/></a>");
    }

    #[test]
    fn comments_go_with_their_line() {
        assert_eq!(strip_comments("<a>\n  <!-- one -->\n  <b/> <!-- two -->\n</a>").unwrap(), "<a>\n  <b/> \n</a>");
    }

    #[test]
    fn escaping_and_back() {
        assert_eq!(escape("a < b & \"c\" 'd'"), "a &lt; b &amp; &quot;c&quot; &apos;d&apos;");
        assert_eq!(unescape("a &lt; b &amp; &#65;&#x42; &unknown; &"), "a < b & AB &unknown; &");
    }

    #[test]
    fn the_path_counts_same_named_siblings() {
        let src = "<c><b><t>one</t></b><b><t>two</t><u/></b></c>";
        assert_eq!(path_at(src, src.find("two").unwrap()).unwrap(), "/c/b[2]/t");
        assert_eq!(path_at(src, src.find("one").unwrap()).unwrap(), "/c/b[1]/t");
        assert_eq!(path_at(src, src.find("<u/>").unwrap() + 1).unwrap(), "/c/b[2]/u");
        assert_eq!(path_at(src, 0).unwrap(), "/c");
        assert_eq!(path_at(src, src.find("</b><b><t>two").unwrap() + 1).unwrap(), "/c/b[1]");
    }

    // ----- realistic files -----

    const SAMPLES: &[(&str, &str)] = &[
        ("pom", include_str!("../../tests/fixtures/xml/pom.xml")),
        ("feed", include_str!("../../tests/fixtures/xml/feed.xml")),
        ("svg", include_str!("../../tests/fixtures/xml/icon.svg")),
        ("mixed", include_str!("../../tests/fixtures/xml/mixed.xml")),
    ];

    /// The text of the file with all white space between tags removed and runs of white space in text reduced.
    fn shape(s: &str) -> String {
        minify(s).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn samples_survive_every_text_function() {
        for (name, src) in SAMPLES {
            assert_eq!(check(src), None, "{name}");
            let f = format(src, 2).unwrap_or_else(|e| panic!("{name}: format {e:?}"));
            assert_eq!(check(&f), None, "{name}: formatted text is well-formed");
            assert_eq!(format(&f, 2).unwrap_or_default(), f, "{name}: format twice is the same");
            assert_eq!(format(&minify(src).unwrap_or_default(), 2).unwrap_or_default(), f, "{name}: format of the minified text is the same");
            assert_eq!(shape(&f), shape(src), "{name}: format keeps the content");
            let four = format(src, 4).unwrap_or_default();
            assert_eq!(shape(&four), shape(src), "{name}: indent 4");
            let m = minify(src).unwrap_or_else(|e| panic!("{name}: minify {e:?}"));
            assert_eq!(check(&m), None, "{name}: minified text is well-formed");
            assert!(!m.contains(">\n") && !m.contains("> <"), "{name}: no white space between tags: {m}");
            let bare = strip_comments(src).unwrap_or_else(|e| panic!("{name}: comments {e:?}"));
            assert_eq!(check(&bare), None, "{name}: without comments");
            assert!(!bare.contains("<!--"), "{name}");
            assert_eq!(unescape(&escape(src)), *src, "{name}: escape and unescape");
            let crlf = src.replace('\n', "\r\n");
            assert_eq!(check(&crlf), None, "{name}: CRLF");
            assert_eq!(shape(&format(&crlf, 2).unwrap_or_default()), shape(src), "{name}: CRLF format");
        }
    }

    #[test]
    fn mixed_content_keeps_its_text_exactly() {
        let f = format(SAMPLES[3].1, 2).unwrap_or_default();
        assert!(f.contains("  <p>Some <b>bold</b> and <i>italic</i> text, with a <a href=\"x?a=1&amp;b=2\">link</a>.</p>\n"), "{f}");
        assert_eq!(format("<a><b>x</b>tail</a>", 2).unwrap_or_default(), "<a><b>x</b>tail</a>");
        assert_eq!(format("<a><b>x</b><c>y</c></a>", 2).unwrap_or_default(), "<a>\n  <b>x</b>\n  <c>y</c>\n</a>");
    }

    #[test]
    fn paths_end_in_the_name_of_the_element() {
        for (name, src) in SAMPLES {
            for (at, _) in src.match_indices('<') {
                let rest = &src[at + 1..];
                if rest.starts_with(['/', '!', '?']) || src[..at].rfind("<![CDATA[").is_some_and(|c| !src[c..at].contains("]]>")) {
                    continue;
                }
                let tag: String = rest.chars().take_while(|c| !c.is_whitespace() && *c != '>' && *c != '/').collect();
                let path = path_at(src, at + 1).unwrap_or_else(|e| panic!("{name}: path at {at}: {e:?}"));
                let last = path.rsplit('/').next().unwrap_or("");
                let last = last.split('[').next().unwrap_or("");
                assert_eq!(last, tag, "{name}: path {path} at byte {at}");
            }
        }
        let p = SAMPLES[0].1;
        let at = p.find("<version>4.13").unwrap_or(0) + 3;
        assert_eq!(path_at(p, at).unwrap_or_default(), "/project/dependencies/dependency[2]/version");
    }

    #[test]
    fn a_large_document_is_handled_quickly() {
        let items: String = (0..6000).map(|i| format!("<item id=\"{i}\"><name>item {i}</name><tags><t>a</t><t>b</t></tags></item>")).collect();
        let big = format!("<root>{items}</root>");
        let start = std::time::Instant::now();
        assert_eq!(check(&big), None);
        let f = format(&big, 2).unwrap_or_default();
        assert!(f.lines().count() > 30_000);
        assert_eq!(check(&f), None);
        assert!(minify(&f).is_ok());
        assert!(path_at(&f, f.len() / 2).is_ok());
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "took {:?}", start.elapsed());
        eprintln!("large XML ({} lines): {:?}", f.lines().count(), start.elapsed());
    }
}
