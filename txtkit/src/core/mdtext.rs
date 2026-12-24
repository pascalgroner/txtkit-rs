//! Pure Markdown text helpers (no editor state): list items, GFM tables, small utilities.
//! Positions are char indices inside the given line.

/// Link destination for an image file: relative to the document's folder when both share a
/// folder (so the pair can be moved or published together), else the full path. Always with `/`.
pub fn image_target(image: &std::path::Path, doc_dir: Option<&std::path::Path>) -> String {
    use std::path::Component;
    let same = |a: &Component, b: &Component| match cfg!(windows) {
        true => a.as_os_str().eq_ignore_ascii_case(b.as_os_str()),
        false => a == b,
    };
    let image: Vec<Component> = image.components().collect();
    let text = |c: &Component| c.as_os_str().to_string_lossy().into_owned();
    if let Some(dir) = doc_dir {
        let dir: Vec<Component> = dir.components().collect();
        let common = image.iter().zip(&dir).take_while(|(a, b)| same(a, b)).count();
        // A shared drive or root alone does not make the two belong together.
        if image[..common].iter().any(|c| matches!(c, Component::Normal(_))) {
            let up = std::iter::repeat_n("..".to_owned(), dir.len() - common);
            let parts: Vec<String> = up.chain(image[common..].iter().map(text)).collect();
            return escape_target(&parts.join("/"));
        }
    }
    let mut full = String::new();
    for c in &image {
        match c {
            Component::RootDir => full.push('/'),
            _ => {
                if !full.is_empty() && !full.ends_with('/') {
                    full.push('/');
                }
                full.push_str(&text(c).replace('\\', "/"));
            }
        }
    }
    // A drive letter would read as a URL scheme, so Windows paths become file addresses.
    match (full.starts_with("//"), full.get(1..2) == Some(":")) {
        (true, _) => format!("file:{}", escape_target(&full)),
        (_, true) => format!("file:///{}", escape_target(&full)),
        _ => escape_target(&full),
    }
}

/// Percent-encode the characters that would end or change a Markdown link destination.
fn escape_target(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            ' ' | '(' | ')' | '<' | '>' | '#' | '?' | '%' => out.push_str(&format!("%{:02X}", c as u32)),
            _ => out.push(c),
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bullet(char),
    /// Number and delimiter (`.` or `)`).
    Ordered(u64, char),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListItem {
    /// Leading whitespace as written.
    pub indent: String,
    pub kind: Kind,
    /// `Some(checked)` for `[ ]` / `[x]`.
    pub task: Option<bool>,
    /// Char index just after the marker and its space (before a task checkbox).
    pub marker_end: usize,
    /// Char index where the item text starts (after marker and checkbox).
    pub content: usize,
    /// Number of chars of the whole line.
    pub len: usize,
}

impl ListItem {
    pub fn is_empty(&self) -> bool {
        self.content >= self.len
    }

    /// The marker as it would be written for the next item (numbers count up, tasks unchecked).
    pub fn next_marker(&self) -> String {
        let m = match self.kind {
            Kind::Bullet(c) => format!("{c} "),
            Kind::Ordered(n, d) => format!("{}{d} ", n + 1),
        };
        if self.task.is_some() { format!("{}{m}[ ] ", self.indent) } else { format!("{}{m}", self.indent) }
    }

    /// Width of this item's marker including its space (the continuation indent).
    pub fn marker_width(&self) -> usize {
        self.marker_end - self.indent.chars().count()
    }
}

pub fn list_item(line: &str) -> Option<ListItem> {
    let chars: Vec<char> = line.chars().collect();
    let n = chars.len();
    let mut i = 0;
    while i < n && matches!(chars[i], ' ' | '\t') {
        i += 1;
    }
    let indent: String = chars[..i].iter().collect();
    let space_or_end = |at: usize| at >= n || chars[at] == ' ' || chars[at] == '\t';
    let (kind, after) = if i < n && matches!(chars[i], '-' | '*' | '+') && space_or_end(i + 1) {
        (Kind::Bullet(chars[i]), i + 1)
    } else {
        let mut j = i;
        while j < n && chars[j].is_ascii_digit() && j - i < 9 {
            j += 1;
        }
        if j > i && j < n && matches!(chars[j], '.' | ')') && space_or_end(j + 1) {
            let num: u64 = chars[i..j].iter().collect::<String>().parse().ok()?;
            (Kind::Ordered(num, chars[j]), j + 1)
        } else {
            return None;
        }
    };
    let marker_end = if after < n { after + 1 } else { after };
    let mut content = marker_end;
    let mut task = None;
    if marker_end + 2 < n + 1 && chars.get(marker_end) == Some(&'[') && chars.get(marker_end + 2) == Some(&']') && (chars.get(marker_end + 3).is_none() || chars[marker_end + 3] == ' ') {
        match chars.get(marker_end + 1) {
            Some(' ') => task = Some(false),
            Some('x') | Some('X') => task = Some(true),
            _ => {}
        }
        if task.is_some() {
            content = (marker_end + 4).min(n);
        }
    }
    Some(ListItem { indent, kind, task, marker_end, content, len: n })
}

/// ATX heading level of a line (`## Title` -> 2), with the char index of the title text.
pub fn heading(line: &str) -> Option<(usize, usize)> {
    let hashes = line.chars().take_while(|&c| c == '#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    match line.chars().nth(hashes) {
        None => Some((hashes, hashes)),
        Some(' ') | Some('\t') => Some((hashes, hashes + 1)),
        _ => None,
    }
}

// ---- tables ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    None,
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub header: Vec<String>,
    pub aligns: Vec<Align>,
    pub body: Vec<Vec<String>>,
}

/// Cells of a table line with their char spans (trimmed content), splitting at unescaped pipes
/// outside backtick code spans.
pub fn cell_spans(line: &str) -> Vec<(usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    let n = chars.len();
    let mut cuts = Vec::new(); // pipe positions
    let (mut in_code, mut i) = (false, 0);
    while i < n {
        match chars[i] {
            '\\' => i += 1,
            '`' => in_code = !in_code,
            '|' if !in_code => cuts.push(i),
            _ => {}
        }
        i += 1;
    }
    let mut bounds = Vec::new();
    let mut start = 0usize;
    let lead = chars.iter().take_while(|c| c.is_whitespace()).count();
    let mut first = true;
    for &c in &cuts {
        if first && c == lead {
            start = c + 1; // leading pipe: no cell before it
            first = false;
            continue;
        }
        first = false;
        bounds.push((start, c));
        start = c + 1;
    }
    let tail_blank = chars[start.min(n)..].iter().all(|c| c.is_whitespace());
    if !tail_blank || cuts.is_empty() {
        bounds.push((start.min(n), n));
    }
    bounds
        .into_iter()
        .map(|(a, b)| {
            let (mut a, mut b) = (a, b);
            while a < b && chars[a].is_whitespace() {
                a += 1;
            }
            while b > a && chars[b - 1].is_whitespace() {
                b -= 1;
            }
            (a, b)
        })
        .collect()
}

pub fn split_cells(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    cell_spans(line).into_iter().map(|(a, b)| chars[a..b].iter().collect()).collect()
}

pub fn is_delimiter_row(line: &str) -> bool {
    if !line.contains('-') || !line.contains('|') && !line.trim().starts_with(':') && line.trim().chars().filter(|c| *c == '-').count() < 3 {
        return false;
    }
    let cells = split_cells(line);
    !cells.is_empty() && cells.iter().all(|c| {
        let t = c.trim_matches(':');
        !t.is_empty() && t.chars().all(|ch| ch == '-') && c.matches(':').count() <= 2
    }) && line.contains('|')
}

fn align_of(cell: &str) -> Align {
    match (cell.starts_with(':'), cell.ends_with(':')) {
        (true, true) => Align::Center,
        (true, false) => Align::Left,
        (false, true) => Align::Right,
        _ => Align::None,
    }
}

/// Parse header, delimiter and body lines (`lines[0]` header, `lines[1]` delimiter).
pub fn parse_table(lines: &[String]) -> Option<Table> {
    if lines.len() < 2 || !is_delimiter_row(&lines[1]) {
        return None;
    }
    let header = split_cells(&lines[0]);
    let aligns: Vec<Align> = split_cells(&lines[1]).iter().map(|c| align_of(c)).collect();
    // The widest row decides: no cell is ever dropped when a table is repaired.
    let cols = lines[2..].iter().map(|l| split_cells(l).len()).chain([header.len(), aligns.len()]).max().unwrap_or(1);
    let fit = |mut v: Vec<String>| {
        v.resize(cols, String::new());
        v
    };
    let mut aligns = aligns;
    aligns.resize(cols, Align::None);
    Some(Table { header: fit(header), aligns, body: lines[2..].iter().map(|l| fit(split_cells(l))).collect() })
}

fn width(s: &str) -> usize {
    s.chars().count()
}

/// Render with every column padded to the same width (minimum 3 for the delimiter dashes).
pub fn format_table(t: &Table) -> Vec<String> {
    let cols = t.header.len();
    let mut w: Vec<usize> = (0..cols).map(|c| width(&t.header[c]).max(3)).collect();
    for row in &t.body {
        for (c, cell) in row.iter().enumerate().take(cols) {
            w[c] = w[c].max(width(cell));
        }
    }
    let line = |cells: &[String]| {
        let mut s = String::from("|");
        for c in 0..cols {
            let cell = cells.get(c).map_or("", String::as_str);
            let pad = w[c] - width(cell);
            let (l, r) = match t.aligns[c] {
                Align::Right => (pad, 0),
                Align::Center => (pad / 2, pad - pad / 2),
                _ => (0, pad),
            };
            s.push(' ');
            s.push_str(&" ".repeat(l));
            s.push_str(cell);
            s.push_str(&" ".repeat(r));
            s.push_str(" |");
        }
        s
    };
    let delim: Vec<String> = (0..cols)
        .map(|c| match t.aligns[c] {
            Align::None => "-".repeat(w[c]),
            Align::Left => format!(":{}", "-".repeat(w[c] - 1)),
            Align::Right => format!("{}:", "-".repeat(w[c] - 1)),
            Align::Center => format!(":{}:", "-".repeat(w[c] - 2)),
        })
        .collect();
    let mut out = vec![line(&t.header), line(&delim)];
    out.extend(t.body.iter().map(|r| line(r)));
    out
}

impl Table {
    pub fn cols(&self) -> usize {
        self.header.len()
    }

    pub fn insert_col_after(&mut self, c: usize) {
        let at = (c + 1).min(self.cols());
        self.header.insert(at, String::new());
        self.aligns.insert(at, Align::None);
        for r in &mut self.body {
            r.insert(at.min(r.len()), String::new());
        }
    }

    pub fn delete_col(&mut self, c: usize) -> bool {
        if self.cols() <= 1 || c >= self.cols() {
            return false;
        }
        self.header.remove(c);
        self.aligns.remove(c);
        for r in &mut self.body {
            if c < r.len() {
                r.remove(c);
            }
        }
        true
    }

    pub fn cycle_align(&mut self, c: usize) {
        if let Some(a) = self.aligns.get_mut(c) {
            *a = match *a {
                Align::None | Align::Right => Align::Left,
                Align::Left => Align::Center,
                Align::Center => Align::Right,
            };
        }
    }

    /// New empty body row after body row `r` (None: before the first body row).
    pub fn insert_row_after(&mut self, r: Option<usize>) {
        let at = r.map_or(0, |r| r + 1).min(self.body.len());
        self.body.insert(at, vec![String::new(); self.cols()]);
    }

    pub fn delete_row(&mut self, r: usize) -> bool {
        if r < self.body.len() {
            self.body.remove(r);
            true
        } else {
            false
        }
    }

    pub fn skeleton(cols: usize, rows: usize) -> Table {
        Table { header: (1..=cols).map(|i| format!("Column {i}")).collect(), aligns: vec![Align::None; cols], body: vec![vec![String::new(); cols]; rows] }
    }
}

/// Remove inline markers (`**`, `__`, `~~`, `==`, `*`, backticks) but keep the text.
pub fn strip_inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if (matches!(c, '_' | '~' | '=') && next == Some(c)) || c == '*' || c == '`' {
            i += if c == '*' || c == '`' { 1 } else { 2 };
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Inline formats active at char column `col` of a line: (bold, italic, strike, code, highlight).
/// Only markers earlier on the same line count; text in code spans is not scanned.
pub fn inline_state(line: &str, col: usize) -> (bool, bool, bool, bool, bool) {
    let chars: Vec<char> = line.chars().collect();
    let end = col.min(chars.len());
    let (mut bold, mut italic, mut strike, mut code, mut hl) = (false, false, false, false, false);
    let mut i = 0;
    while i < end {
        let c = chars[i];
        let run = chars[i..].iter().take_while(|&&x| x == c).count();
        if c == '`' {
            code = !code;
            i += run;
        } else if code {
            i += 1;
        } else if c == '*' {
            if run >= 3 {
                bold = !bold;
                italic = !italic;
            } else if run == 2 {
                bold = !bold;
            } else {
                italic = !italic;
            }
            i += run;
        } else if c == '~' && run >= 2 {
            strike = !strike;
            i += 2;
        } else if c == '=' && run >= 2 {
            hl = !hl;
            i += 2;
        } else {
            i += 1;
        }
    }
    (bold, italic, strike, code, hl)
}

// ---- headings and counts ----

/// An ATX heading of a document: 0-based line, level 1..=6 and the title without markers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub line: usize,
    pub level: usize,
    pub title: String,
}

/// Fence marker of a line (three or more backticks or tildes, up to 3 spaces indent): the fence
/// character and its length.
fn fence_marker(line: &str) -> Option<(char, usize)> {
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 {
        return None;
    }
    let c = t.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = t.chars().take_while(|&x| x == c).count();
    (n >= 3).then_some((c, n))
}

/// All headings of a document in order; lines inside fenced code do not count.
pub fn headings(text: &str) -> Vec<Heading> {
    let mut out = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    for (line, raw) in text.lines().enumerate() {
        if let Some((c, n)) = fence_marker(raw) {
            match fence {
                None => fence = Some((c, n)),
                Some((fc, fnn)) if fc == c && n >= fnn && raw.trim().chars().all(|x| x == c) => fence = None,
                _ => {}
            }
            continue;
        }
        if fence.is_some() {
            continue;
        }
        if let Some((level, start)) = heading(raw) {
            let title: String = raw.chars().skip(start).collect();
            let title = title.trim().trim_end_matches('#').trim_end().to_owned();
            if !title.is_empty() {
                out.push(Heading { line, level, title });
            }
        }
    }
    out
}

/// Words of a text: runs of non-white characters that contain a letter or digit.
pub fn word_count(text: &str) -> usize {
    text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count()
}

/// Reading time in whole minutes at 200 words per minute, rounded up; 0 for no words.
pub fn reading_minutes(words: usize) -> usize {
    words.div_ceil(200)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_targets_are_relative_next_to_the_document() {
        use std::path::Path;
        let t = |image: &str, dir: &str| image_target(Path::new(image), Some(Path::new(dir)));
        assert_eq!(t("/home/u/notes/a.png", "/home/u/notes"), "a.png");
        assert_eq!(t("/home/u/notes/img/My Pic (1).png", "/home/u/notes"), "img/My%20Pic%20%281%29.png");
        assert_eq!(t("/home/u/pics/100%#.png", "/home/u/notes"), "../pics/100%25%23.png");
        assert_eq!(t("/srv/a.png", "/home/u/notes"), "/srv/a.png", "nothing shared but the root");
        assert_eq!(image_target(Path::new("/srv/a b.png"), None), "/srv/a%20b.png", "unsaved document");
    }

    #[cfg(windows)]
    #[test]
    fn image_targets_on_windows_drives_and_shares() {
        use std::path::Path;
        let t = |image: &str, dir: &str| image_target(Path::new(image), Some(Path::new(dir)));
        assert_eq!(t("C:\\Docs\\img\\a.png", "c:\\docs"), "img/a.png");
        assert_eq!(t("D:\\pics\\a.png", "C:\\docs"), "file:///D:/pics/a.png");
        assert_eq!(t("\\\\srv\\share\\a.png", "C:\\docs"), "file://srv/share/a.png");
    }

    #[test]
    fn list_items_are_recognised() {
        let i = list_item("  - [x] done").unwrap();
        assert_eq!((i.indent.as_str(), i.kind, i.task, i.marker_end, i.content), ("  ", Kind::Bullet('-'), Some(true), 4, 8));
        assert_eq!(i.next_marker(), "  - [ ] ");
        let i = list_item("12. text").unwrap();
        assert_eq!(i.kind, Kind::Ordered(12, '.'));
        assert_eq!(i.next_marker(), "13. ");
        assert!(list_item("-").unwrap().is_empty());
        assert!(list_item("- ").unwrap().is_empty());
        assert!(list_item("**bold** text").is_none());
        assert!(list_item("---").is_none());
        assert!(list_item("1.5 apples").is_none());
        assert!(list_item("plain").is_none());
        assert_eq!(list_item("* a").unwrap().marker_width(), 2);
    }

    #[test]
    fn headings() {
        assert_eq!(heading("### T"), Some((3, 4)));
        assert_eq!(heading("#T"), None);
        assert_eq!(heading("####### x"), None);
        assert_eq!(heading("#"), Some((1, 1)));
    }

    #[test]
    fn cells_and_spans() {
        assert_eq!(split_cells("| a | b c |"), ["a", "b c"]);
        assert_eq!(split_cells("a | b"), ["a", "b"]);
        assert_eq!(split_cells("| a | `x|y` | c \\| d |"), ["a", "`x|y`", "c \\| d"]);
        assert_eq!(split_cells("|a||"), ["a", ""]);
        assert_eq!(cell_spans("| ab | c |"), [(2, 4), (7, 8)]);
        assert!(is_delimiter_row("|---|:-:|--:|"));
        assert!(is_delimiter_row("--- | ---"));
        assert!(!is_delimiter_row("| a | b |"));
        assert!(!is_delimiter_row("---"));
    }

    #[test]
    fn format_aligns_pads_and_repairs() {
        let lines: Vec<String> = ["a|bb", "-|:-:|--:", "1|2", "longer cell|x|y|z"].iter().map(|s| s.to_string()).collect();
        let t = parse_table(&lines).unwrap();
        let out = format_table(&t);
        assert_eq!(out[0], "| a           | bb  |     |     |", "{out:?}");
        assert_eq!(out[3], "| longer cell |  x  |   y | z   |", "no cell is dropped: {out:?}");
        // All lines have the same length and the pipes line up.
        let w = out[0].chars().count();
        assert!(out.iter().all(|l| l.chars().count() == w), "{out:?}");
        assert!(out[1].contains(":-:") || out[1].contains(":-"), "{out:?}");
        assert!(parse_table(&["x".to_owned(), "y".to_owned()]).is_none());
    }

    #[test]
    fn table_edits() {
        let mut t = parse_table(&["| a | b |".into(), "|---|---|".into(), "| 1 | 2 |".into()]).unwrap();
        t.insert_col_after(0);
        assert_eq!(t.header, ["a", "", "b"]);
        assert_eq!(t.body[0], ["1", "", "2"]);
        assert!(t.delete_col(1));
        t.cycle_align(0);
        t.cycle_align(0);
        assert_eq!(t.aligns[0], Align::Center);
        t.insert_row_after(None);
        assert_eq!(t.body.len(), 2);
        assert_eq!(t.body[1], ["1", "2"]);
        assert!(t.delete_row(0));
        assert!(!t.delete_row(5));
        let single = parse_table(&["|a|".into(), "|-|".into()]).unwrap();
        let mut single = single;
        assert!(!single.delete_col(0), "the last column stays");
        assert_eq!(Table::skeleton(2, 1).body.len(), 1);
    }

    #[test]
    fn inline_state_follows_the_markers_before_the_caret() {
        let l = "a **b *c* d** `x*y` ~~s~~ ==h==";
        assert_eq!(inline_state(l, 0), (false, false, false, false, false));
        assert_eq!(inline_state(l, 5), (true, false, false, false, false));
        assert_eq!(inline_state(l, 8), (true, true, false, false, false));
        assert_eq!(inline_state(l, 9), (true, false, false, false, false), "after the closing star");
        assert_eq!(inline_state(l, 18), (false, false, false, true, false), "stars in code do not count");
        assert_eq!(inline_state(l, 22), (false, false, true, false, false));
        assert_eq!(inline_state(l, 29), (false, false, false, false, true));
        assert_eq!(inline_state("***x***", 4), (true, true, false, false, false));
    }

    #[test]
    fn strip_inline_keeps_the_text() {
        assert_eq!(strip_inline("**bold** and `code` ~~gone~~ ==hi== *it*"), "bold and code gone hi it");
        assert_eq!(strip_inline("snake_case"), "snake_case");
    }

    #[test]
    fn md9_headings_skip_fenced_code_and_trim_markers() {
        let t = "# One\n```\n# not\n```\ntext\n~~~sh\n## nor\n~~~\n## Two ##\n####### seven\n#nospace\n";
        let h = super::headings(t);
        assert_eq!(h, vec![Heading { line: 0, level: 1, title: "One".into() }, Heading { line: 8, level: 2, title: "Two".into() }]);
    }

    #[test]
    fn md9_longer_fence_is_not_closed_by_a_shorter_one() {
        let t = "````\n```\n# in\n````\n# out\n";
        assert_eq!(super::headings(t), vec![Heading { line: 4, level: 1, title: "out".into() }]);
    }

    #[test]
    fn md9_word_count_and_reading_time() {
        assert_eq!(word_count("Hello, world -- and  x\n- y"), 5);
        assert_eq!(word_count(""), 0);
        assert_eq!((reading_minutes(0), reading_minutes(1), reading_minutes(200), reading_minutes(201)), (0, 1, 1, 2));
    }
}
