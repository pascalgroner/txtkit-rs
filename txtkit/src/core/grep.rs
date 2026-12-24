//! Find and replace in files (FIL-13): the search engine of Find / Replace (`core::search`) run
//! over a folder, with a file filter, a preview of every replacement and a safe write-back.
//! Headless: the panel in `ui::app::grep` only shows and starts what is here.
//!
//! A file is read once, decoded as the editor would (detected encoding, BOM, line endings) and
//! scanned as a whole, so `^`, `$` and `\n` work as in the Find panel. Binary files, files over
//! 20 MB and files with decoding errors are never changed.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::SystemTime;

use super::document::{Document, SavePolicy};
use super::filesearch::{walk, Progress, MAX_HITS};
use super::search::{Compiled, SearchSpec};

/// Larger files are not searched.
const MAX_BYTES: u64 = 20 << 20;
/// Most matches listed per file.
pub const MAX_PER_FILE: usize = 500;
/// Longest line text kept in a result, in characters.
const SNIPPET: usize = 200;

/// Length and modification time of a file when it was searched; a replacement refuses a file that
/// changed since then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub len: u64,
    pub modified: Option<SystemTime>,
}

impl Stamp {
    pub fn of(path: &Path) -> Option<Stamp> {
        let m = std::fs::metadata(path).ok()?;
        Some(Stamp { len: m.len(), modified: m.modified().ok() })
    }
}

/// One match: where it is, the line it is on and what it would become.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub path: PathBuf,
    pub stamp: Stamp,
    /// 0-based line.
    pub line: usize,
    /// Match start and length in characters, counted in `text` (clipped to it).
    pub col: usize,
    pub len: usize,
    /// The line, without its line break, cut to 200 characters.
    pub text: String,
    /// The match as it would be after the replacement.
    pub replacement: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrepQuery {
    pub folder: PathBuf,
    pub subfolders: bool,
    pub spec: SearchSpec,
    /// File names to search: patterns with `*` and `?` separated by commas or semicolons; a
    /// pattern with a leading `!` excludes. Empty: all files.
    pub filter: String,
}

/// `*` and `?` match, case ignored, the whole name.
pub fn glob_match(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let (mut pi, mut ni, mut star, mut mark) = (0usize, 0usize, None, 0usize);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// Whether the file filter lets `name` through.
pub fn filter_allows(filter: &str, name: &str) -> bool {
    let parts: Vec<&str> = filter.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()).collect();
    let (exclude, include): (Vec<&str>, Vec<&str>) = parts.into_iter().partition(|s| s.starts_with('!'));
    if exclude.iter().any(|e| glob_match(&e[1..], name)) {
        return false;
    }
    include.is_empty() || include.iter().any(|i| glob_match(i, name))
}

/// The text of a file as the editor would load it; `None` for binary and unreadable files.
fn read_text(path: &Path, p: Option<&Progress>) -> Option<(Document, Stamp)> {
    let stamp = Stamp::of(path)?;
    if stamp.len > MAX_BYTES {
        return None;
    }
    let Ok(bytes) = std::fs::read(path) else {
        if let Some(p) = p {
            p.errors.fetch_add(1, Ordering::Relaxed);
        }
        return None;
    };
    let utf16 = bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]);
    if !utf16 && bytes.iter().take(8192).any(|&b| b == 0) {
        return None;
    }
    Some((Document::from_bytes(&bytes), stamp))
}

/// Start of every line of `text` in bytes: after `\n`, `\r\n` or a lone `\r`, as the editor counts.
fn line_starts(text: &str) -> Vec<usize> {
    let b = text.as_bytes();
    let mut v = vec![0];
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\n' => v.push(i + 1),
            b'\r' if b.get(i + 1) != Some(&b'\n') => v.push(i + 1),
            _ => {}
        }
        i += 1;
    }
    v
}

/// The matches of `compiled` in `text` as hits for `path` (at most `MAX_PER_FILE`).
pub fn scan(path: &Path, stamp: Stamp, text: &str, compiled: &Compiled) -> Vec<Hit> {
    let starts = line_starts(text);
    compiled
        .replacements(text, MAX_PER_FILE)
        .into_iter()
        .map(|(a, b, replacement)| {
            let line = starts.partition_point(|&s| s <= a) - 1;
            let ls = starts[line];
            let le = starts.get(line + 1).copied().unwrap_or(text.len());
            let full = text[ls..le].trim_end_matches(['\r', '\n']);
            let col = text[ls..a].chars().count();
            let len = text[a..b.min(ls + full.len())].chars().count();
            // Long lines: keep the part around the match.
            let skip = col.saturating_sub(SNIPPET / 2);
            let shown: String = full.chars().skip(skip).take(SNIPPET).collect();
            Hit { path: path.to_path_buf(), stamp, line, col: col - skip, len, text: shown, replacement }
        })
        .collect()
}

/// A running search over a folder. Results arrive through [`GrepSearch::take`].
pub struct GrepSearch {
    pub query: GrepQuery,
    pub progress: Arc<Progress>,
    /// Set when the pattern did not compile.
    pub error: Option<String>,
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Hit>,
}

impl GrepSearch {
    /// Start searching; `wake` is called when results or progress are there.
    pub fn start(query: GrepQuery, wake: impl Fn() + Send + 'static) -> GrepSearch {
        let progress = Arc::new(Progress::default());
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let compiled = query.spec.compile();
        let error = compiled.as_ref().err().cloned();
        let (q, p, c) = (query.clone(), progress.clone(), cancel.clone());
        if let Ok(compiled) = compiled {
            std::thread::spawn(move || {
                run(&q, &compiled, &p, &c, &tx, &wake);
                p.done.store(true, Ordering::Release);
                wake();
            });
        } else {
            progress.done.store(true, Ordering::Release);
        }
        GrepSearch { query, progress, error, cancel, rx }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn done(&self) -> bool {
        self.progress.done.load(Ordering::Acquire)
    }

    /// Results found since the last call.
    pub fn take(&self) -> Vec<Hit> {
        self.rx.try_iter().collect()
    }
}

impl Drop for GrepSearch {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn run(q: &GrepQuery, compiled: &Compiled, p: &Progress, cancel: &AtomicBool, tx: &mpsc::Sender<Hit>, wake: &dyn Fn()) {
    let mut total = 0usize;
    walk(&q.folder, q.subfolders, p, cancel, wake, &mut |path, name| {
        if !filter_allows(&q.filter, name) {
            return true;
        }
        let Some((doc, stamp)) = read_text(&path, Some(p)) else { return true };
        for h in scan(&path, stamp, &doc.text(), compiled) {
            total += 1;
            if tx.send(h).is_err() {
                return false;
            }
            if total >= MAX_HITS {
                p.limited.store(true, Ordering::Relaxed);
                return false;
            }
        }
        true
    });
}

/// `text` with every `(start, end, new text)` edit applied; the edits are ascending byte ranges.
pub fn apply(text: &str, edits: &[(usize, usize, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (a, b, r) in edits {
        out.push_str(&text[at..*a]);
        out.push_str(r);
        at = *b;
    }
    out.push_str(&text[at..]);
    out
}

/// Replace every match in one file and write it back atomically with its own encoding, byte order
/// mark and line endings. Returns the number of replacements. Refuses a file that is binary, too
/// large, changed since `stamp`, not decodable without loss or not representable afterwards;
/// nothing is written then.
pub fn replace_in_file(path: &Path, compiled: &Compiled, stamp: Stamp) -> Result<usize, String> {
    if Stamp::of(path) != Some(stamp) {
        return Err("changed since the search; search again".into());
    }
    let (doc, now) = read_text(path, None).ok_or("not a text file that can be read")?;
    if now != stamp {
        return Err("changed since the search; search again".into());
    }
    if doc.meta.had_decode_errors {
        return Err("has bytes that are not valid in its encoding".into());
    }
    let text = doc.text();
    let edits = compiled.replacements(&text, usize::MAX);
    if edits.is_empty() {
        return Ok(0);
    }
    let mut changed = Document::new();
    changed.meta = doc.meta.clone();
    changed.rope = ropey::Rope::from_str(&apply(&text, &edits));
    let bytes = changed.to_bytes(SavePolicy::KeepSource).map_err(|u| format!("cannot hold the new text in its encoding ({} character(s))", u.first.len()))?;
    super::fileio::atomic_write(path, &bytes).map_err(|e| e.to_string())?;
    Ok(edits.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::search::Mode;
    use std::fs;
    use std::sync::atomic::AtomicUsize;

    fn tree() -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("tk_grep_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("sub")).unwrap();
        fs::create_dir_all(d.join("target")).unwrap();
        fs::write(d.join("a.txt"), "one foo\r\ntwo\r\nfoo foo\r\n").unwrap();
        fs::write(d.join("b.md"), "# Foo\nnothing\n").unwrap();
        fs::write(d.join("sub/c.txt"), "x foo y").unwrap();
        fs::write(d.join("target/d.txt"), "foo").unwrap();
        fs::write(d.join("bin.dat"), b"foo\0\0").unwrap();
        d
    }

    fn spec(find: &str, replace: &str) -> SearchSpec {
        SearchSpec { find: find.into(), replace: replace.into(), ..Default::default() }
    }

    fn all(q: GrepQuery) -> Vec<Hit> {
        let s = GrepSearch::start(q, || {});
        while !s.done() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut h = s.take();
        h.sort_by(|a, b| (&a.path, a.line, a.col).cmp(&(&b.path, b.line, b.col)));
        h
    }

    fn query(d: &Path, sp: SearchSpec, filter: &str) -> GrepQuery {
        GrepQuery { folder: d.to_path_buf(), subfolders: true, spec: sp, filter: filter.into() }
    }

    #[test]
    fn fil13_hits_carry_line_column_and_replacement() {
        let d = tree();
        let h = all(query(&d, SearchSpec { match_case: true, ..spec("foo", "bar") }, ""));
        let at: Vec<(String, usize, usize)> = h.iter().map(|h| (h.path.file_name().unwrap().to_string_lossy().into_owned(), h.line, h.col)).collect();
        assert_eq!(at, [("a.txt".into(), 0, 4), ("a.txt".into(), 2, 0), ("a.txt".into(), 2, 4), ("c.txt".into(), 0, 2)], "binary, target/ and the capital Foo are not found");
        assert_eq!((h[0].text.as_str(), h[0].len, h[0].replacement.as_str()), ("one foo", 3, "bar"), "the line break is not part of the text");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn fil13_filter_whole_word_regex_and_folder_depth() {
        let d = tree();
        assert_eq!(all(query(&d, spec("foo", ""), "*.md")).len(), 1, "case ignored by default");
        assert_eq!(all(query(&d, spec("foo", ""), "*.txt, !c.*")).len(), 3);
        assert_eq!(all(GrepQuery { subfolders: false, ..query(&d, spec("foo", ""), "") }).len(), 4, "a.txt three times, b.md once");
        let word = SearchSpec { whole_word: true, ..spec("fo", "") };
        assert!(all(query(&d, word, "")).is_empty());
        let re = SearchSpec { mode: Mode::Regex, ..spec(r"(\w+) foo", "$1_foo") };
        let h = all(query(&d, re, "a.txt"));
        assert_eq!((h.len(), h[0].replacement.as_str()), (2, "one_foo"), "capture groups expand: {h:?}");
        let bad = GrepSearch::start(query(&d, SearchSpec { mode: Mode::Regex, ..spec("(", "") }, ""), || {});
        assert!(bad.done() && bad.error.is_some(), "a bad pattern is reported, not searched");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn fil13_glob() {
        assert!(glob_match("*.rs", "Main.RS") && glob_match("a?c", "abc") && glob_match("*", "") && glob_match("a*b*c", "aXbYc"));
        assert!(!glob_match("*.rs", "main.rst") && !glob_match("a?c", "ac"));
        assert!(filter_allows("", "x") && filter_allows("!*.log", "x.txt") && !filter_allows("!*.log", "x.log") && !filter_allows("*.md;*.txt", "x.rs"));
    }

    #[test]
    fn fil13_a_long_line_is_cut_around_the_match() {
        let line = format!("{}needle{}", "a".repeat(500), "b".repeat(500));
        let c = spec("needle", "x").compile().unwrap();
        let h = scan(Path::new("f"), Stamp { len: 0, modified: None }, &line, &c);
        assert_eq!(h[0].text.chars().count(), SNIPPET);
        let t: Vec<char> = h[0].text.chars().collect();
        assert_eq!(t[h[0].col..h[0].col + h[0].len].iter().collect::<String>(), "needle");
    }

    #[test]
    fn fil13_lines_are_counted_like_the_editor() {
        let c = spec("x", "").compile().unwrap();
        let h = scan(Path::new("f"), Stamp { len: 0, modified: None }, "x\rx\r\nx\nx", &c);
        assert_eq!(h.iter().map(|h| h.line).collect::<Vec<_>>(), [0, 1, 2, 3]);
    }

    #[test]
    fn fil13_replace_keeps_line_endings_and_bom() {
        let d = tree();
        let p = d.join("a.txt");
        let c = SearchSpec { match_case: true, ..spec("foo", "bar") }.compile().unwrap();
        let n = replace_in_file(&p, &c, Stamp::of(&p).unwrap()).unwrap();
        assert_eq!(n, 3);
        assert_eq!(fs::read(&p).unwrap(), b"one bar\r\ntwo\r\nbar bar\r\n");
        let u = d.join("u.txt");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("grüezi foo\n".as_bytes());
        fs::write(&u, &bytes).unwrap();
        replace_in_file(&u, &c, Stamp::of(&u).unwrap()).unwrap();
        assert_eq!(fs::read(&u).unwrap(), [&[0xEF, 0xBB, 0xBF][..], "grüezi bar\n".as_bytes()].concat());
        let w = d.join("w.txt");
        fs::write(&w, b"caf\xE9 foo\r\n").unwrap();
        replace_in_file(&w, &c, Stamp::of(&w).unwrap()).unwrap();
        assert_eq!(fs::read(&w).unwrap(), b"caf\xE9 bar\r\n", "a legacy encoding stays");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn fil13_replace_refuses_what_it_cannot_do_safely() {
        let d = tree();
        let p = d.join("a.txt");
        let c = spec("foo", "bar").compile().unwrap();
        let stamp = Stamp::of(&p).unwrap();
        fs::write(&p, "changed foo meanwhile and longer").unwrap();
        assert!(replace_in_file(&p, &c, stamp).unwrap_err().contains("changed"));
        assert_eq!(fs::read(&p).unwrap(), b"changed foo meanwhile and longer", "untouched");
        let b = d.join("bin.dat");
        assert!(replace_in_file(&b, &c, Stamp::of(&b).unwrap()).is_err());
        let l = d.join("latin.txt");
        fs::write(&l, b"caf\xE9 foo").unwrap();
        let euro = spec("foo", "\u{4E2D}").compile().unwrap();
        assert!(replace_in_file(&l, &euro, Stamp::of(&l).unwrap()).unwrap_err().contains("encoding"), "a character the file's encoding cannot hold");
        assert_eq!(fs::read(&l).unwrap(), b"caf\xE9 foo");
        let none = spec("zzz", "y").compile().unwrap();
        assert_eq!(replace_in_file(&l, &none, Stamp::of(&l).unwrap()), Ok(0));
        fs::remove_dir_all(&d).unwrap();
    }
}
