//! File search for Quick Open: by name (fuzzy) or by content, in one folder or with its
//! subfolders. It runs on its own thread, reports what it is doing, and stops when asked.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};

/// Folders that are never entered (tools' data, not documents).
const SKIP_DIRS: &[&str] = &[".git", ".svn", ".hg", "node_modules", "target", "__pycache__", ".vs", ".idea"];
/// Most files looked at in one search.
pub const MAX_FILES: usize = 50_000;
/// Most results kept.
pub const MAX_HITS: usize = 2_000;
/// Larger files are not searched for text.
const MAX_CONTENT_BYTES: u64 = 20 << 20;

/// Fuzzy score of `query` against `text` (higher is better); `None` when it does not match.
/// Every query character must appear in order; word starts and runs score extra.
pub fn score(query: &str, text: &str) -> Option<i32> {
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let mut at = 0usize;
    let mut total = 0i32;
    let mut prev: Option<usize> = None;
    for q in query.to_lowercase().chars().filter(|c| !c.is_whitespace()) {
        let found = (at..t.len()).find(|&i| t[i] == q)?;
        total += 1;
        if prev.is_some_and(|p| p + 1 == found) {
            total += 8;
        }
        if found == 0 || !t[found - 1].is_alphanumeric() {
            total += 6;
        }
        if prev.is_none() {
            total -= found.min(20) as i32;
        }
        prev = Some(found);
        at = found + 1;
    }
    Some(total)
}

/// A drive or share and the paths on it.
type Drive = (Option<OsString>, Vec<(PathBuf, bool)>);

/// Which of the remembered files (`false`) and folders (`true`) are still there, one answer per
/// path. Each drive or share is asked on a thread of its own, because an unreachable one can take
/// many seconds to answer; `wake` runs after every answer.
pub fn check_paths(paths: Vec<(PathBuf, bool)>, wake: impl Fn() + Send + Clone + 'static) -> mpsc::Receiver<(PathBuf, bool)> {
    let (tx, rx) = mpsc::channel();
    let mut drives: Vec<Drive> = Vec::new();
    for (path, folder) in paths {
        let root = path.components().next().map(|c| c.as_os_str().to_os_string());
        match drives.iter_mut().find(|d| d.0 == root) {
            Some(d) => d.1.push((path, folder)),
            None => drives.push((root, vec![(path, folder)])),
        }
    }
    for (_, list) in drives {
        let (tx, wake) = (tx.clone(), wake.clone());
        let _ = std::thread::Builder::new().name("path-check".into()).spawn(move || {
            for (path, folder) in list {
                let there = if folder { path.is_dir() } else { path.is_file() };
                if tx.send((path, there)).is_err() {
                    break; // the panel was closed
                }
                wake();
            }
        });
    }
    rx
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub folder: PathBuf,
    pub text: String,
    pub subfolders: bool,
    /// Search the text inside the files instead of their names.
    pub contents: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub path: PathBuf,
    /// 0-based line of a content match.
    pub line: Option<usize>,
    /// The matching line (content search).
    pub snippet: String,
    pub score: i32,
}

/// What the search is doing, read by the UI while it runs.
#[derive(Default)]
pub struct Progress {
    pub files: AtomicUsize,
    pub folders: AtomicUsize,
    /// Folders or files that could not be read.
    pub errors: AtomicUsize,
    pub done: AtomicBool,
    /// Stopped at `MAX_FILES` or `MAX_HITS`.
    pub limited: AtomicBool,
    pub current: Mutex<String>,
}

pub struct Search {
    pub query: Query,
    pub progress: Arc<Progress>,
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Hit>,
}

impl Search {
    /// Start searching; `wake` is called when new results or progress are there.
    pub fn start(query: Query, wake: impl Fn() + Send + 'static) -> Search {
        let progress = Arc::new(Progress::default());
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let (q, p, c) = (query.clone(), progress.clone(), cancel.clone());
        std::thread::spawn(move || {
            run(&q, &p, &c, &tx, &wake);
            p.done.store(true, Ordering::Release);
            wake();
        });
        Search { query, progress, cancel, rx }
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

impl Drop for Search {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Visit the files of `folder` (and its subfolders when asked) in name order, one folder at a
/// time. `visit` gets the path and the file name and returns false to end the walk. Counts files,
/// folders and unreadable folders in `p`, honours `cancel` and the `MAX_FILES` limit, never enters
/// `SKIP_DIRS` and never follows linked folders.
pub(crate) fn walk(folder: &Path, subfolders: bool, p: &Progress, cancel: &AtomicBool, wake: &dyn Fn(), visit: &mut dyn FnMut(PathBuf, &str) -> bool) {
    let mut stack = vec![folder.to_path_buf()];
    let mut last_wake = std::time::Instant::now();
    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(mut c) = p.current.lock() {
            *c = dir.display().to_string();
        }
        p.folders.fetch_add(1, Ordering::Relaxed);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            p.errors.fetch_add(1, Ordering::Relaxed);
            continue;
        };
        let mut subdirs = Vec::new();
        for e in entries.flatten() {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            // The entry's own type: a link to a folder is not followed (no loops).
            let Ok(kind) = e.file_type() else { continue };
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                if subfolders && !SKIP_DIRS.contains(&name.as_str()) {
                    subdirs.push(path);
                }
                continue;
            }
            let n = p.files.fetch_add(1, Ordering::Relaxed) + 1;
            if n > MAX_FILES {
                p.limited.store(true, Ordering::Relaxed);
                return;
            }
            if !visit(path, &name) {
                return;
            }
            if last_wake.elapsed().as_millis() > 100 {
                last_wake = std::time::Instant::now();
                wake();
            }
        }
        // Sorted and reversed, so the stack visits subfolders in name order.
        subdirs.sort();
        stack.extend(subdirs.into_iter().rev());
    }
}

fn run(q: &Query, p: &Progress, cancel: &AtomicBool, tx: &mpsc::Sender<Hit>, wake: &dyn Fn()) {
    let needle = q.text.trim().to_lowercase();
    let mut hits = 0usize;
    walk(&q.folder, q.subfolders, p, cancel, wake, &mut |path, name| {
        let found: Vec<Hit> = if q.contents {
            if needle.is_empty() { Vec::new() } else { content_hits(&path, &needle, p) }
        } else {
            let rel = path.strip_prefix(&q.folder).map_or_else(|_| name.to_owned(), |r| r.to_string_lossy().into_owned());
            // The name counts most; the folder path can still match.
            let s = score(&needle, name).map(|s| s + 20).or_else(|| score(&needle, &rel));
            s.map(|score| Hit { path, line: None, snippet: String::new(), score }).into_iter().collect()
        };
        for h in found {
            hits += 1;
            if tx.send(h).is_err() {
                return false;
            }
            if hits >= MAX_HITS {
                p.limited.store(true, Ordering::Relaxed);
                return false;
            }
        }
        true
    });
}

/// Lines of a text file that contain `needle` (lower case); binary and huge files are skipped.
fn content_hits(path: &Path, needle: &str, p: &Progress) -> Vec<Hit> {
    if std::fs::metadata(path).map_or(true, |m| m.len() > MAX_CONTENT_BYTES) {
        return Vec::new();
    }
    let Ok(bytes) = std::fs::read(path) else {
        p.errors.fetch_add(1, Ordering::Relaxed);
        return Vec::new();
    };
    let text = match bytes.as_slice() {
        [0xFF, 0xFE, rest @ ..] => encoding_rs::UTF_16LE.decode_without_bom_handling(rest).0.into_owned(),
        [0xFE, 0xFF, rest @ ..] => encoding_rs::UTF_16BE.decode_without_bom_handling(rest).0.into_owned(),
        b if b.iter().take(8192).any(|&x| x == 0) => return Vec::new(),
        b => String::from_utf8_lossy(b).into_owned(),
    };
    text.lines()
        .enumerate()
        .filter(|(_, l)| l.to_lowercase().contains(needle))
        .take(100)
        .map(|(i, l)| Hit { path: path.to_path_buf(), line: Some(i), snippet: l.trim().chars().take(160).collect(), score: 0 })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tree() -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("tk_search_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("sub/deeper")).unwrap();
        fs::create_dir_all(d.join("node_modules")).unwrap();
        fs::write(d.join("invoice_2026.sql"), "SELECT 1;\nselect Total from invoices;\n").unwrap();
        fs::write(d.join("notes.txt"), "nothing here").unwrap();
        fs::write(d.join("sub/inventory.csv"), "a;b").unwrap();
        fs::write(d.join("sub/deeper/invoice_old.sql"), "total").unwrap();
        fs::write(d.join("node_modules/invoice.js"), "total").unwrap();
        fs::write(d.join("bin.dat"), b"total\0\0").unwrap();
        d
    }

    fn all(q: Query) -> (Vec<Hit>, Arc<Progress>) {
        let s = Search::start(q, || {});
        while !s.done() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut h = s.take();
        h.sort_by(|a, b| a.path.cmp(&b.path));
        (h, s.progress.clone())
    }

    fn names(h: &[Hit], root: &Path) -> Vec<String> {
        h.iter().map(|h| h.path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/")).collect()
    }

    #[test]
    fn names_with_and_without_subfolders() {
        let d = tree();
        let q = |text: &str, subfolders| Query { folder: d.clone(), text: text.into(), subfolders, contents: false };
        assert_eq!(names(&all(q("inv", false)).0, &d), ["invoice_2026.sql"]);
        let (h, p) = all(q("inv", true));
        assert_eq!(names(&h, &d), ["invoice_2026.sql", "sub/deeper/invoice_old.sql", "sub/inventory.csv"], "node_modules is skipped");
        assert_eq!(p.folders.load(Ordering::Relaxed), 3);
        assert_eq!(all(q("", false)).0.len(), 3, "an empty name lists the folder");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn contents_skip_binary_and_report_lines() {
        let d = tree();
        let (h, _) = all(Query { folder: d.clone(), text: "TOTAL".into(), subfolders: true, contents: true });
        assert_eq!(names(&h, &d), ["invoice_2026.sql", "sub/deeper/invoice_old.sql"]);
        assert_eq!((h[0].line, h[0].snippet.as_str()), (Some(1), "select Total from invoices;"));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_cancelled_search_ends_and_a_missing_folder_is_an_error() {
        let d = tree();
        let s = Search::start(Query { folder: d.clone(), text: String::new(), subfolders: true, contents: false }, || {});
        s.cancel();
        while !s.done() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(s.cancelled());
        let (h, p) = all(Query { folder: d.join("gone"), text: String::new(), subfolders: false, contents: false });
        assert!(h.is_empty() && p.errors.load(Ordering::Relaxed) == 1);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn scores_prefer_word_starts_and_runs() {
        assert!(score("inv", "invoice.sql") > score("inv", "my_invoice.sql").map(|s| s - 10));
        assert!(score("xyz", "invoice").is_none());
        assert!(score("", "x").is_some());
    }
}
