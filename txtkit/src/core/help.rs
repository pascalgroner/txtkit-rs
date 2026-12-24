//! Context help: the page F1 opens for each part of the app, and the reader of the help archive
//! (`help/txtkit-<lang>.dochelp`, format 1, see `manual/BUILD-HELP.md`).
//!
//! The archive is a zip file with `meta.json`, `toc.json`, `contexts.json`, the pages under
//! `pages/`, their plain text under `text/` and the images under `images/`. Unknown entries and
//! fields are ignored, so newer archives still open.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::zip;

// doc-kit:topics:start
/// Help context → page id. The help build fails when a page is missing; the archive's
/// `contexts.json` may point a context elsewhere without a new program version.
pub const TOPICS: &[(&str, &str)] = &[
    ("editor", "editor"),
    ("markdown", "markdown"),
    ("csv", "csv"),
    ("grid", "csv"),
    ("json", "json"),
    ("xml", "xml"),
    ("yaml", "yaml"),
    ("sql", "sql"),
    ("convert", "convert"),
    ("find", "search"),
    ("settings", "settings"),
    ("shortcuts", "shortcuts"),
];
// doc-kit:topics:end

/// The start page, and the page shown when a topic is missing.
pub const OVERVIEW: &str = "overview";
/// Newest archive format this reader understands.
pub const FORMAT: u32 = 1;
/// Largest entry read from an archive.
const ENTRY_LIMIT: usize = 32 << 20;
/// Where the manual is online (shown when no help file is installed).
pub const ONLINE: &str = "https://github.com/pascalgroner/txtkit-rs/tree/main/manual";

/// The part of the app F1 is pressed in. Not the value under the caret: the start page of the
/// function (its description and highlights) opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpContext {
    Editor,
    Markdown,
    Csv,
    Grid,
    Json,
    Xml,
    Yaml,
    Sql,
    Convert,
    Find,
    Settings,
    Shortcuts,
}

impl HelpContext {
    pub const ALL: [Self; 12] = [Self::Editor, Self::Markdown, Self::Csv, Self::Grid, Self::Json, Self::Xml, Self::Yaml, Self::Sql, Self::Convert, Self::Find, Self::Settings, Self::Shortcuts];

    pub fn key(self) -> &'static str {
        match self {
            Self::Editor => "editor",
            Self::Markdown => "markdown",
            Self::Csv => "csv",
            Self::Grid => "grid",
            Self::Json => "json",
            Self::Xml => "xml",
            Self::Yaml => "yaml",
            Self::Sql => "sql",
            Self::Convert => "convert",
            Self::Find => "find",
            Self::Settings => "settings",
            Self::Shortcuts => "shortcuts",
        }
    }

    /// The page id from [`TOPICS`].
    pub fn topic(self) -> &'static str {
        TOPICS.iter().find(|(k, _)| *k == self.key()).map_or(OVERVIEW, |(_, t)| t)
    }
}

/// Name of the help file for a language.
pub fn file_name(lang: &str) -> String {
    format!("txtkit-{lang}.dochelp")
}

/// Where the help file is looked for, in this order: `help/` beside the program, the macOS
/// bundle's `Contents/Resources/help/`, and in development builds the `help/` folder of the
/// repository the program was built in.
pub fn candidates(exe_dir: &Path, lang: &str) -> Vec<PathBuf> {
    let name = file_name(lang);
    let mut out = vec![exe_dir.join("help").join(&name)];
    if let Some(contents) = exe_dir.parent() {
        out.push(contents.join("Resources").join("help").join(&name));
    }
    if cfg!(debug_assertions) {
        out.extend(exe_dir.ancestors().skip(1).take(4).map(|d| d.join("help").join(&name)));
    }
    out
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct Meta {
    pub format: u32,
    pub product: String,
    pub lang: String,
    pub version: String,
    pub build: String,
    pub date: String,
}

/// One entry of the contents tree.
#[derive(Deserialize, Clone, Debug)]
pub struct Node {
    pub id: String,
    pub title: String,
    /// Page path inside `pages/`.
    pub path: String,
    /// Taken from the primary language because the translation is missing.
    #[serde(default)]
    pub fallback: bool,
    #[serde(default)]
    pub children: Vec<Node>,
}

/// Where a link in a help page leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Page { id: String, anchor: Option<String> },
    /// A web or mail address, handed to the system.
    Web(String),
    /// Not in the archive.
    Missing(String),
}

/// A search hit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub id: String,
    pub title: String,
    pub snippet: String,
}

struct Page {
    id: String,
    title: String,
    path: String,
    /// Lower-case plain text for the search, and the text as written for snippets.
    lower: String,
    text: String,
}

pub struct Archive {
    pub meta: Meta,
    pub toc: Vec<Node>,
    contexts: HashMap<String, String>,
    bytes: Vec<u8>,
    entries: HashMap<String, zip::Entry>,
    /// In contents order.
    pages: Vec<Page>,
}

impl Archive {
    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("The help file {} cannot be read: {e}", path.display()))?;
        Self::open(bytes)
    }

    pub fn open(bytes: Vec<u8>) -> Result<Self, String> {
        const BAD: &str = "The help file is damaged";
        let entries: HashMap<String, zip::Entry> = zip::list(&bytes).map_err(|_| BAD)?.into_iter().map(|e| (e.name.clone(), e)).collect();
        let json = |name: &str| -> Result<Option<Vec<u8>>, String> {
            entries.get(name).map(|e| zip::read(&bytes, e, ENTRY_LIMIT).map_err(|_| BAD.to_owned())).transpose()
        };
        let meta: Meta = serde_json::from_slice(&json("meta.json")?.ok_or(BAD)?).map_err(|_| BAD)?;
        if meta.format > FORMAT {
            return Err(format!("The help file has format {}; this version reads up to format {FORMAT}", meta.format));
        }
        let toc: Vec<Node> = serde_json::from_slice(&json("toc.json")?.ok_or(BAD)?).map_err(|_| BAD)?;
        let contexts = match json("contexts.json")? {
            Some(b) => serde_json::from_slice(&b).map_err(|_| BAD)?,
            None => HashMap::new(),
        };
        let mut archive = Self { meta, toc, contexts, bytes, entries, pages: Vec::new() };
        let mut flat = Vec::new();
        flatten(&archive.toc, &mut flat);
        for (id, title, path) in flat {
            let text = archive.entry(&format!("text/{id}.txt")).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
            archive.pages.push(Page { lower: text.to_lowercase(), text, id, title, path });
        }
        Ok(archive)
    }

    fn entry(&self, name: &str) -> Option<Vec<u8>> {
        zip::read(&self.bytes, self.entries.get(name)?, ENTRY_LIMIT).ok()
    }

    fn page_by_id(&self, id: &str) -> Option<&Page> {
        self.pages.iter().find(|p| p.id == id)
    }

    pub fn has(&self, id: &str) -> bool {
        self.page_by_id(id).is_some()
    }

    pub fn title(&self, id: &str) -> Option<&str> {
        self.page_by_id(id).map(|p| p.title.as_str())
    }

    /// The page to open for a context: `contexts.json`, then [`TOPICS`], then the overview,
    /// then the first page.
    pub fn topic_for(&self, ctx: HelpContext) -> Option<String> {
        let wanted = self.contexts.get(ctx.key()).map_or(ctx.topic(), String::as_str);
        [wanted, ctx.topic(), OVERVIEW].into_iter().find(|id| self.has(id)).map(str::to_owned).or_else(|| self.pages.first().map(|p| p.id.clone()))
    }

    /// The Markdown of a page, without its header line.
    pub fn page(&self, id: &str) -> Option<String> {
        let p = self.page_by_id(id)?;
        let text = String::from_utf8_lossy(&self.entry(&format!("pages/{}", p.path))?).into_owned();
        Some(strip_header(&text).to_owned())
    }

    /// Where a link on page `from` leads: `help:<id>#<anchor>`, `#<anchor>`, a relative path
    /// to another page, or a web address.
    pub fn resolve(&self, from: &str, link: &str) -> Target {
        let link = link.trim();
        if super::mdrender::is_web(link) {
            return Target::Web(link.to_owned());
        }
        let (target, anchor) = match link.split_once('#') {
            Some((t, a)) => (t, Some(a.to_owned()).filter(|a| !a.is_empty())),
            None => (link, None),
        };
        if let Some(id) = target.strip_prefix("help:") {
            let id = if id.is_empty() { from } else { id };
            return if self.has(id) { Target::Page { id: id.to_owned(), anchor } } else { Target::Missing(link.to_owned()) };
        }
        if target.is_empty() {
            return Target::Page { id: from.to_owned(), anchor };
        }
        let dir = self.page_by_id(from).map_or("", |p| parent(&p.path));
        match join(dir, target).and_then(|path| self.pages.iter().find(|p| p.path == path)) {
            Some(p) => Target::Page { id: p.id.clone(), anchor },
            None => Target::Missing(link.to_owned()),
        }
    }

    /// The bytes of an image a page refers to.
    pub fn image(&self, from: &str, url: &str) -> Option<Vec<u8>> {
        if super::mdrender::is_web(url) {
            return None;
        }
        let dir = self.page_by_id(from).map_or("", |p| parent(&p.path));
        let path = join(dir, url.split(['#', '?']).next()?)?;
        self.entry(&format!("images/{path}"))
    }

    /// Pages that contain every word of the query (title hits first), with a snippet.
    pub fn search(&self, query: &str) -> Vec<Hit> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<(usize, usize, Hit)> = Vec::new();
        for (order, p) in self.pages.iter().enumerate() {
            let title = p.title.to_lowercase();
            if !words.iter().all(|w| title.contains(w.as_str()) || p.lower.contains(w.as_str())) {
                continue;
            }
            let in_title = words.iter().filter(|w| title.contains(w.as_str())).count();
            hits.push((in_title, order, Hit { id: p.id.clone(), title: p.title.clone(), snippet: snippet(&p.text, &p.lower, &words[0]) }));
        }
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        hits.into_iter().map(|(_, _, h)| h).collect()
    }
}

fn flatten(nodes: &[Node], out: &mut Vec<(String, String, String)>) {
    for n in nodes {
        out.push((n.id.clone(), n.title.clone(), n.path.clone()));
        flatten(&n.children, out);
    }
}

/// The page without its first line `<!-- doc: ... -->`.
fn strip_header(text: &str) -> &str {
    let t = text.trim_start_matches('\u{feff}');
    match t.strip_prefix("<!-- doc:") {
        Some(rest) => rest.split_once("-->").map_or(t, |(_, after)| after.trim_start_matches(['\r', '\n'])),
        None => t,
    }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

/// `rel` seen from folder `dir`, inside the archive; `None` when it leaves the archive.
fn join(dir: &str, rel: &str) -> Option<String> {
    let rel = super::mdlint::percent_decode(rel).replace('\\', "/");
    let mut parts: Vec<&str> = if rel.starts_with('/') { Vec::new() } else { dir.split('/').filter(|s| !s.is_empty()).collect() };
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/")).filter(|p| !p.is_empty())
}

/// About 100 characters of `text` around the first place of `word`.
fn snippet(text: &str, lower: &str, word: &str) -> String {
    let flat = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    // Lower-casing can change byte lengths; fall back to the start of the text then.
    let at = lower.find(word).filter(|_| lower.len() == text.len()).unwrap_or(0);
    let mut start = at.saturating_sub(40);
    while !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (at + 60).min(text.len());
    while !text.is_char_boundary(end) {
        end += 1;
    }
    let mut s = flat(&text[start..end]);
    if start > 0 {
        s.insert(0, '…');
    }
    if end < text.len() {
        s.push('…');
    }
    s
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A small archive as the help build writes it.
    pub(crate) fn sample() -> Vec<u8> {
        let meta = r#"{"format":1,"kit":"1.0.0","product":"txtkit","lang":"en","version":"0.9.1","build":"1","date":"2026-12-19","fallback_lang":"en","future":true}"#;
        let toc = r#"[{"id":"overview","title":"txtkit","path":"shared/overview.md","children":[
            {"id":"csv","title":"CSV and tables","path":"shared/csv.md","fallback":false,"children":[]},
            {"id":"install-macos","title":"Install on macOS","path":"macos/install.md"}]}]"#;
        let contexts = r#"{"csv":"csv","grid":"csv","json":"json"}"#;
        let csv = "<!-- doc: id=csv; type=feature; title=CSV and tables; order=20; parent=overview -->\n# CSV and tables\n\nSee [the start](overview.md#highlights) and ![grid](../images/grid.png).\n";
        zip::write(&[
            ("meta.json", meta.into()),
            ("toc.json", toc.into()),
            ("contexts.json", contexts.into()),
            ("pages/shared/overview.md", b"# txtkit\n\n## Highlights\n".to_vec()),
            ("pages/shared/csv.md", csv.into()),
            ("pages/macos/install.md", b"# Install\n".to_vec()),
            ("text/overview.txt", b"txtkit Highlights: CSV, JSON, Markdown".to_vec()),
            ("text/csv.txt", b"CSV and tables. Sort rows, change the delimiter, grid view.".to_vec()),
            ("text/install-macos.txt", b"Install the app from the disk image.".to_vec()),
            ("images/images/grid.png", vec![1, 2, 3]),
            ("unknown/entry", b"ignored".to_vec()),
        ])
    }

    #[test]
    fn every_context_has_a_topic() {
        for c in HelpContext::ALL {
            assert!(TOPICS.iter().any(|(k, _)| *k == c.key()), "{c:?}");
        }
        assert_eq!(HelpContext::Csv.topic(), "csv");
        assert_eq!(HelpContext::Grid.topic(), "csv");
        assert_eq!(HelpContext::Find.topic(), "search");
        assert_eq!(TOPICS.len(), HelpContext::ALL.len());
    }

    #[test]
    fn opens_pages_and_contexts() {
        let a = Archive::open(sample()).unwrap();
        assert_eq!(a.meta.version, "0.9.1");
        assert_eq!(a.toc[0].children.len(), 2);
        assert!(a.page("csv").unwrap().starts_with("# CSV and tables"));
        assert_eq!(a.topic_for(HelpContext::Csv).as_deref(), Some("csv"));
        // json is mapped but has no page; editor has no page: both fall back to the overview.
        assert_eq!(a.topic_for(HelpContext::Json).as_deref(), Some("overview"));
        assert_eq!(a.topic_for(HelpContext::Editor).as_deref(), Some("overview"));
        assert_eq!(a.title("install-macos"), Some("Install on macOS"));
    }

    #[test]
    fn resolves_links_and_images() {
        let a = Archive::open(sample()).unwrap();
        let page = |id: &str, anchor: Option<&str>| Target::Page { id: id.into(), anchor: anchor.map(Into::into) };
        assert_eq!(a.resolve("csv", "overview.md#highlights"), page("overview", Some("highlights")));
        assert_eq!(a.resolve("csv", "../macos/install.md"), page("install-macos", None));
        assert_eq!(a.resolve("csv", "#sort"), page("csv", Some("sort")));
        assert_eq!(a.resolve("overview", "help:csv#grid"), page("csv", Some("grid")));
        assert_eq!(a.resolve("csv", "https://example.org"), Target::Web("https://example.org".into()));
        assert!(matches!(a.resolve("csv", "nothing.md"), Target::Missing(_)));
        assert!(matches!(a.resolve("csv", "../../../etc/passwd"), Target::Missing(_)));
        assert_eq!(a.image("csv", "../images/grid.png"), Some(vec![1, 2, 3]));
        assert_eq!(a.image("csv", "https://example.org/x.png"), None);
    }

    #[test]
    fn searches_titles_and_text() {
        let a = Archive::open(sample()).unwrap();
        let ids = |q: &str| a.search(q).into_iter().map(|h| h.id).collect::<Vec<_>>();
        assert_eq!(ids("csv"), ["csv", "overview"]);
        assert_eq!(ids("GRID view"), ["csv"]);
        assert!(ids("nowhere").is_empty());
        assert!(ids("  ").is_empty());
        assert!(a.search("delimiter")[0].snippet.contains("delimiter"));
    }

    #[test]
    fn rejects_newer_formats_and_garbage() {
        assert!(Archive::open(b"no zip".to_vec()).is_err());
        let newer = zip::write(&[("meta.json", br#"{"format":2}"#.to_vec()), ("toc.json", b"[]".to_vec())]);
        assert!(Archive::open(newer).err().unwrap().contains("format 2"));
    }

    #[test]
    fn help_file_places() {
        let c = candidates(Path::new("/A/txtkit.app/Contents/MacOS"), "en");
        assert_eq!(c[0], Path::new("/A/txtkit.app/Contents/MacOS/help/txtkit-en.dochelp"));
        assert_eq!(c[1], Path::new("/A/txtkit.app/Contents/Resources/help/txtkit-en.dochelp"));
    }

    #[test]
    fn snippets_stay_on_char_boundaries() {
        let text = "äöü ".repeat(40) + "needle " + &"é".repeat(80);
        let s = snippet(&text, &text.to_lowercase(), "needle");
        assert!(s.contains("needle") && s.starts_with('…') && s.ends_with('…'));
    }
}
