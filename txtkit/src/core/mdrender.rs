//! Markdown as a flat list of blocks for the preview. Each block remembers its source line, so
//! the preview and the source can follow each other. No UI code.

use std::path::{Path, PathBuf};

use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

/// A run of text with one style.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inline {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Heading(u8),
    Paragraph,
    /// A list item: `marker` is empty for task items, which show a box instead.
    Item { marker: String, task: Option<bool> },
    Code { lang: String },
    /// The first row is the header.
    Table { align: Vec<Align>, rows: Vec<Vec<Vec<Inline>>> },
    Rule,
    Image { url: String, alt: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    pub text: Vec<Inline>,
    /// 0-based source line where the block starts.
    pub line: usize,
    /// List nesting (0 outside lists, 1 for a top-level item).
    pub depth: u8,
    /// Block quote nesting.
    pub quote: u8,
}

impl Block {
    pub fn plain(&self) -> String {
        self.text.iter().map(|i| i.text.as_str()).collect()
    }
}

/// Anchor name of a heading, as used by `[..](#name)` links.
pub fn slug(title: &str) -> String {
    title.trim().to_lowercase().chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')).map(|c| if c == ' ' { '-' } else { c }).collect()
}

/// Web and mail addresses: the only links handed to the system.
pub fn is_web(url: &str) -> bool {
    let l = url.to_ascii_lowercase();
    ["http://", "https://", "mailto:"].iter().any(|p| l.starts_with(p))
}

/// The local file a link or image points to; `None` for web addresses, other schemes, anchors
/// and network shares (opening one would contact another computer).
pub fn local_target(url: &str, base: Option<&Path>) -> Option<PathBuf> {
    let url = url.split(['#', '?']).next().unwrap_or("");
    let (url, file_scheme) = match url.get(..7) {
        Some(p) if p.eq_ignore_ascii_case("file://") => (&url[7..], true),
        _ => (url, false),
    };
    if url.is_empty() {
        return None;
    }
    if !file_scheme {
        // "name:" is a scheme; a single letter is a drive.
        if let Some((scheme, _)) = url.split_once(':') {
            if scheme.len() > 1 && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
                return None;
            }
        }
    }
    let mut text = super::mdlint::percent_decode(url);
    let share = |s: &str| s.len() > 1 && s.bytes().take(2).all(|c| c == b'/' || c == b'\\');
    if share(&text) {
        return None;
    }
    if file_scheme {
        // file:///C:/x has a slash before the drive; file://server/share is a network path.
        if text.len() > 2 && text.starts_with('/') && text.as_bytes()[2] == b':' {
            text.remove(0);
        } else if !text.starts_with('/') {
            return None; // file://server/share
        }
    }
    let p = PathBuf::from(text);
    if p.is_absolute() || file_scheme {
        Some(p)
    } else {
        base.map(|b| b.join(p))
    }
}

type Row = Vec<Vec<Inline>>;

/// Table being read: alignment, finished rows, the current row and cell, the first line.
struct Table {
    align: Vec<Align>,
    rows: Vec<Row>,
    row: Row,
    cell: Vec<Inline>,
    line: usize,
}

struct Builder {
    blocks: Vec<Block>,
    cur: Option<Block>,
    /// Next number of every open list (`None`: bullets).
    lists: Vec<Option<u64>>,
    quote: u8,
    bold: u32,
    italic: u32,
    strike: u32,
    link: Vec<String>,
    table: Option<Table>,
    /// Image being read: address, alt text, line.
    image: Option<(String, String, usize)>,
    line: usize,
}

impl Builder {
    fn block(&self, kind: Kind, line: usize) -> Block {
        Block { kind, text: Vec::new(), line, depth: self.lists.len() as u8, quote: self.quote }
    }

    fn flush(&mut self) {
        if let Some(b) = self.cur.take() {
            if !b.text.is_empty() || !matches!(b.kind, Kind::Paragraph) {
                self.blocks.push(b);
            }
        }
    }

    fn open(&mut self, kind: Kind) {
        self.flush();
        self.cur = Some(self.block(kind, self.line));
    }

    fn text(&mut self, text: &str, code: bool) {
        if let Some((_, alt, _)) = &mut self.image {
            alt.push_str(text);
            return;
        }
        let run = Inline { text: text.to_owned(), bold: self.bold > 0, italic: self.italic > 0, strike: self.strike > 0, code, link: self.link.last().cloned() };
        if let Some(t) = &mut self.table {
            t.cell.push(run);
            return;
        }
        if self.cur.is_none() {
            self.cur = Some(self.block(Kind::Paragraph, self.line));
        }
        if let Some(b) = &mut self.cur {
            b.text.push(run);
        }
    }
}

/// Parse a whole document (CommonMark with tables, task lists, strikethrough and footnotes).
pub fn parse(source: &str) -> Vec<Block> {
    let mut starts = vec![0usize];
    let bytes = source.as_bytes();
    for (i, &c) in bytes.iter().enumerate() {
        if c == b'\n' || (c == b'\r' && bytes.get(i + 1) != Some(&b'\n')) {
            starts.push(i + 1);
        }
    }
    let options = Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_FOOTNOTES | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut b = Builder { blocks: Vec::new(), cur: None, lists: Vec::new(), quote: 0, bold: 0, italic: 0, strike: 0, link: Vec::new(), table: None, image: None, line: 0 };
    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        b.line = starts.partition_point(|&s| s <= range.start).saturating_sub(1);
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => match &b.cur {
                    // The first paragraph of a loose list item or a footnote belongs to its marker.
                    Some(c) if matches!(c.kind, Kind::Item { .. }) && c.text.is_empty() => {}
                    Some(c) if c.text.len() == 1 && c.text[0].text.starts_with("[^") => {}
                    _ => b.open(Kind::Paragraph),
                },
                Tag::Heading { level, .. } => b.open(Kind::Heading(level as u8)),
                Tag::BlockQuote(_) => {
                    b.flush();
                    b.quote += 1;
                }
                Tag::CodeBlock(kind) => {
                    let lang = match kind {
                        CodeBlockKind::Fenced(info) => info.split([' ', ',', '{']).next().unwrap_or("").to_owned(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    b.open(Kind::Code { lang });
                }
                Tag::MetadataBlock(_) => b.open(Kind::Code { lang: "yaml".into() }),
                Tag::HtmlBlock => b.open(Kind::Code { lang: "html".into() }),
                Tag::List(first) => {
                    b.flush();
                    b.lists.push(first);
                }
                Tag::Item => {
                    let marker = match b.lists.last_mut() {
                        Some(Some(n)) => {
                            *n += 1;
                            format!("{}.", *n - 1)
                        }
                        _ => "\u{2022}".to_owned(),
                    };
                    b.open(Kind::Item { marker, task: None });
                }
                Tag::FootnoteDefinition(label) => {
                    b.open(Kind::Paragraph);
                    b.text(&format!("[^{label}] "), false);
                }
                Tag::Table(align) => {
                    b.flush();
                    let align = align.iter().map(|a| match a {
                        Alignment::Center => Align::Center,
                        Alignment::Right => Align::Right,
                        _ => Align::Left,
                    });
                    b.table = Some(Table { align: align.collect(), rows: Vec::new(), row: Vec::new(), cell: Vec::new(), line: b.line });
                }
                Tag::Emphasis => b.italic += 1,
                Tag::Strong => b.bold += 1,
                Tag::Strikethrough => b.strike += 1,
                Tag::Link { dest_url, .. } => b.link.push(dest_url.into_string()),
                // Inside tables and headings an image shows as its alt text.
                Tag::Image { dest_url, .. } if b.table.is_none() && !matches!(b.cur.as_ref().map(|c| &c.kind), Some(Kind::Heading(_))) => {
                    b.image = Some((dest_url.into_string(), String::new(), b.line));
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::FootnoteDefinition => b.flush(),
                TagEnd::CodeBlock | TagEnd::MetadataBlock(_) | TagEnd::HtmlBlock => {
                    if let Some(last) = b.cur.as_mut().and_then(|c| c.text.last_mut()) {
                        while last.text.ends_with(['\n', '\r']) {
                            last.text.pop();
                        }
                    }
                    b.flush();
                }
                TagEnd::BlockQuote(_) => {
                    b.flush();
                    b.quote = b.quote.saturating_sub(1);
                }
                TagEnd::List(_) => {
                    b.flush();
                    b.lists.pop();
                }
                TagEnd::TableCell => {
                    if let Some(t) = &mut b.table {
                        let cell = std::mem::take(&mut t.cell);
                        t.row.push(cell);
                    }
                }
                TagEnd::TableHead | TagEnd::TableRow => {
                    if let Some(t) = &mut b.table {
                        let row = std::mem::take(&mut t.row);
                        t.rows.push(row);
                    }
                }
                TagEnd::Table => {
                    if let Some(Table { align, rows, line, .. }) = b.table.take() {
                        let block = b.block(Kind::Table { align, rows }, line);
                        b.blocks.push(block);
                    }
                }
                TagEnd::Emphasis => b.italic = b.italic.saturating_sub(1),
                TagEnd::Strong => b.bold = b.bold.saturating_sub(1),
                TagEnd::Strikethrough => b.strike = b.strike.saturating_sub(1),
                TagEnd::Link => {
                    b.link.pop();
                }
                TagEnd::Image => {
                    if let Some((url, alt, line)) = b.image.take() {
                        // An image is a block of its own; a list marker stays in front of it.
                        b.flush();
                        let block = b.block(Kind::Image { url, alt }, line);
                        b.blocks.push(block);
                    }
                }
                _ => {}
            },
            Event::Text(t) => b.text(&t, false),
            Event::Code(t) => b.text(&t, true),
            Event::Html(t) => b.text(&t, false),
            Event::InlineHtml(t) => b.text(&t, true),
            Event::SoftBreak => b.text(" ", false),
            Event::HardBreak => b.text("\n", false),
            Event::FootnoteReference(label) => b.text(&format!("[^{label}]"), false),
            Event::Rule => {
                b.flush();
                let block = b.block(Kind::Rule, b.line);
                b.blocks.push(block);
            }
            Event::TaskListMarker(done) => {
                if let Some(Block { kind: Kind::Item { marker, task }, .. }) = &mut b.cur {
                    marker.clear();
                    *task = Some(done);
                }
            }
            _ => {}
        }
    }
    b.flush();
    b.blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(s: &str) -> Vec<(Kind, String, usize)> {
        parse(s).into_iter().map(|b| (b.kind.clone(), b.plain(), b.line)).collect()
    }

    #[test]
    fn blocks_keep_their_source_lines_with_any_line_ending() {
        for eol in ["\n", "\r\n", "\r"] {
            let src = ["# Title", "", "Some *text*", "on two lines", "", "---"].join(eol);
            assert_eq!(kinds(&src), [(Kind::Heading(1), "Title".into(), 0), (Kind::Paragraph, "Some text on two lines".into(), 2), (Kind::Rule, String::new(), 5)], "{eol:?}");
        }
    }

    #[test]
    fn styles_and_links_are_runs() {
        let b = &parse("a **b** _c_ ~~d~~ `e` [f](g.md)")[0];
        let find = |t: &str| b.text.iter().find(|i| i.text == t).unwrap().clone();
        assert!(find("b").bold && find("c").italic && find("d").strike && find("e").code);
        assert_eq!(find("f").link.as_deref(), Some("g.md"));
    }

    #[test]
    fn lists_tasks_quotes_and_nesting() {
        let b = parse("3. x\n4. y\n   - z\n\n> - [x] done\n> - [ ] open");
        let item = |i: usize| match &b[i].kind {
            Kind::Item { marker, task } => (marker.clone(), *task, b[i].plain(), b[i].depth, b[i].quote),
            k => panic!("{k:?}"),
        };
        assert_eq!(item(0), ("3.".into(), None, "x".into(), 1, 0));
        assert_eq!(item(1), ("4.".into(), None, "y".into(), 1, 0));
        assert_eq!(item(2), ("\u{2022}".into(), None, "z".into(), 2, 0));
        assert_eq!(item(3), (String::new(), Some(true), "done".into(), 1, 1));
        assert_eq!(item(4).1, Some(false));
        let loose = parse("- a\n\n- b\n\n  more");
        assert_eq!(loose.iter().map(Block::plain).collect::<Vec<_>>(), ["a", "b", "more"]);
        assert!(matches!(loose[1].kind, Kind::Item { .. }) && loose[2].depth == 1);
    }

    #[test]
    fn code_tables_images_footnotes_and_html() {
        let b = parse("```rust\nfn x() {}\n```\n\n| a | b |\n|:-:|--:|\n| 1 | **2** |\n\ntext ![alt](p.png) after[^n]\n\n[^n]: note\n\n<b>raw</b>");
        assert_eq!((&b[0].kind, b[0].plain()), (&Kind::Code { lang: "rust".into() }, "fn x() {}".into()));
        let Kind::Table { align, rows } = &b[1].kind else { panic!("{:?}", b[1].kind) };
        assert_eq!((align.as_slice(), rows.len()), ([Align::Center, Align::Right].as_slice(), 2));
        assert!(rows[1][1][0].bold);
        assert_eq!(b[2].plain(), "text ");
        assert_eq!(b[3].kind, Kind::Image { url: "p.png".into(), alt: "alt".into() });
        assert_eq!(b[4].plain(), " after[^n]");
        assert_eq!(b[5].plain(), "[^n] note");
        assert_eq!(b[6].plain(), "<b>raw</b>", "HTML is shown, never run");
    }

    #[test]
    fn link_targets() {
        let base = Path::new("/docs");
        assert_eq!(local_target("img/a%20b.png#x", Some(base)), Some(base.join("img/a b.png")));
        for url in ["https://x.y/a.png", "mailto:a@b.c", "data:image/png;base64,AA", "javascript:alert(1)", "#top", "", "//host/s/a.png", "%5C%5Chost%5Cs%5Ca.png", "\\\\host\\s", "file://host/s/a.png", "file:////host/s/a.png"] {
            assert_eq!(local_target(url, Some(base)), None, "{url}");
        }
        assert!(is_web("HTTPS://x.y") && !is_web("file:///x") && !is_web("a.md"));
        assert_eq!(slug("A Title, with: Signs!"), "a-title-with-signs");
        #[cfg(windows)]
        assert_eq!(local_target("file:///C:/p/a.png", None), Some(PathBuf::from("C:/p/a.png")));
        #[cfg(not(windows))]
        assert_eq!(local_target("file:///p/a.png", None), Some(PathBuf::from("/p/a.png")));
    }
}
