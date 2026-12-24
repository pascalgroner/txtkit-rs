//! Hot exit: backups of unsaved documents plus a session file (tab order, active tab).
//!
//! Layout inside the store directory: `<doc_id>.txt` (UTF-8 text, line endings as in the
//! buffer) and `session.json`, written last. All writes are atomic, so a crash leaves the
//! previous consistent state. Undo history is not stored.
//!
//! The directory belongs to one running window at a time ([`Store::claim`]). A window that does
//! not restore the saved session, or finds it taken, writes into a folder of its own below it
//! ([`Store::window`]); what is left there is taken over by the next window that restores.

use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use encoding_rs::Encoding;
use serde::{Deserialize, Serialize};

use super::document::{DocMeta, Document};
use super::encoding::{Bom, EncodingOrigin};
use super::eol::Eol;
use super::fileio::{atomic_write_private, create_private_dir};

pub const SCHEMA: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TabState {
    pub doc_id: u64,
    pub path: Option<String>,
    pub untitled: Option<u32>,
    pub dirty: bool,
    pub encoding: String,
    pub bom: String,
    pub eol: String,
    pub mixed_eol: bool,
    pub anchor: usize,
    pub head: usize,
    /// File length and modification time (ms since epoch) when loaded or last saved.
    pub base_len: Option<u64>,
    pub base_mtime_ms: Option<i64>,
    /// The tab is pinned (R-3).
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SessionFile {
    pub schema: u32,
    pub clean_exit: bool,
    pub active: usize,
    pub next_untitled: u32,
    pub tabs: Vec<TabState>,
}

pub fn bom_name(b: Bom) -> &'static str {
    match b {
        Bom::None => "none",
        Bom::Utf8 => "utf8",
        Bom::Utf16Le => "utf16le",
        Bom::Utf16Be => "utf16be",
    }
}

pub fn bom_from_name(s: &str) -> Bom {
    match s {
        "utf8" => Bom::Utf8,
        "utf16le" => Bom::Utf16Le,
        "utf16be" => Bom::Utf16Be,
        _ => Bom::None,
    }
}

pub fn eol_name(e: Eol) -> &'static str {
    match e {
        Eol::Lf => "lf",
        Eol::CrLf => "crlf",
        Eol::Cr => "cr",
    }
}

pub fn eol_from_name(s: &str) -> Eol {
    match s {
        "crlf" => Eol::CrLf,
        "cr" => Eol::Cr,
        "lf" => Eol::Lf,
        _ => Eol::platform(),
    }
}

impl TabState {
    pub fn meta(&self) -> DocMeta {
        DocMeta {
            encoding: Encoding::for_label(self.encoding.as_bytes()).unwrap_or(encoding_rs::UTF_8),
            bom: bom_from_name(&self.bom),
            origin: EncodingOrigin::Default,
            eol: eol_from_name(&self.eol),
            mixed_eol: self.mixed_eol,
            had_decode_errors: false,
        }
    }

    /// Rebuild a document from backed-up text and the stored metadata.
    pub fn document(&self, text: &str) -> Document {
        Document { rope: ropey::Rope::from_str(text), meta: self.meta() }
    }
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Store { dir }
    }

    /// Default location: `<OS data dir>/txtkit/hot_exit`.
    pub fn default_dir() -> Option<PathBuf> {
        directories::ProjectDirs::from("io.github", "pascalgroner", "txtkit").map(|d| d.data_dir().join("hot_exit"))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn backup_path(&self, id: u64) -> PathBuf {
        self.dir.join(format!("{id}.txt"))
    }

    fn session_path(&self) -> PathBuf {
        self.dir.join("session.json")
    }

    pub fn write_backup(&self, id: u64, text: &str) -> io::Result<()> {
        create_private_dir(&self.dir)?;
        atomic_write_private(&self.backup_path(id), text.as_bytes())
    }

    pub fn read_backup(&self, id: u64) -> io::Result<String> {
        String::from_utf8(std::fs::read(self.backup_path(id))?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    pub fn remove_backup(&self, id: u64) {
        let _ = std::fs::remove_file(self.backup_path(id));
    }

    /// Move a backup that cannot be read into `into` under a name [`Store::prune`] leaves
    /// alone, so the text is not lost. Returns the new path.
    pub fn set_aside(&self, id: u64, into: &Store) -> io::Result<PathBuf> {
        let to = into.dir.join(format!("damaged-{id}.txt"));
        std::fs::rename(self.backup_path(id), &to)?;
        Ok(to)
    }

    /// Write the session file (call after the backups it refers to).
    pub fn write_session(&self, s: &SessionFile) -> io::Result<()> {
        create_private_dir(&self.dir)?;
        let json = serde_json::to_vec_pretty(s).map_err(io::Error::other)?;
        atomic_write_private(&self.session_path(), &json)
    }

    /// `Ok(None)`: nothing stored. A corrupt or newer-schema file is an error and is left untouched.
    pub fn read_session(&self) -> io::Result<Option<SessionFile>> {
        let bytes = match std::fs::read(self.session_path()) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let s: SessionFile = serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if s.schema > SCHEMA {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("session schema {} is newer than supported {SCHEMA}", s.schema)));
        }
        Ok(Some(s))
    }

    /// Claim the folder for this window; the system releases it when the returned file is
    /// dropped or the process ends. `Ok(None)`: another running window holds it.
    pub fn claim(&self) -> io::Result<Option<File>> {
        create_private_dir(&self.dir)?;
        let f = File::options().write(true).create(true).truncate(false).open(self.dir.join("session.lock"))?;
        match f.try_lock() {
            Ok(()) => Ok(Some(f)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e),
        }
    }

    /// The folder of one window that must not write into the saved session.
    pub fn window(&self, id: u64) -> Store {
        Store::new(self.dir.join(format!("window-{id}-{}", std::process::id())))
    }

    /// The window folders below this one, running or left over.
    pub fn windows(&self) -> Vec<Store> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut dirs: Vec<PathBuf> = rd.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("window-")).map(|e| e.path()).collect();
        dirs.sort();
        dirs.into_iter().map(Store::new).collect()
    }

    /// Delete backups that the session no longer refers to (after discards).
    pub fn prune(&self, keep: &[u64]) {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(id) = name.strip_suffix(".txt").and_then(|n| n.parse::<u64>().ok()) {
                if !keep.contains(&id) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }

    /// "Clear all backups": the session file and the backups, damaged ones too; the claim and
    /// the window folders stay.
    pub fn clear(&self) {
        let _ = std::fs::remove_file(self.session_path());
        self.prune(&[]);
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return };
        for e in rd.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("damaged-")) {
            let _ = std::fs::remove_file(e.path());
        }
    }

    /// Delete the whole folder.
    pub fn remove(&self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> Store {
        let d = std::env::temp_dir().join(format!("txtkit_session_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        Store::new(d)
    }

    fn tab(id: u64) -> TabState {
        TabState {
            doc_id: id,
            path: Some("C:\\x\\a.txt".into()),
            untitled: None,
            dirty: true,
            encoding: "windows-1252".into(),
            bom: "none".into(),
            eol: "crlf".into(),
            mixed_eol: true,
            anchor: 3,
            head: 5,
            base_len: Some(10),
            base_mtime_ms: Some(1234),
            pinned: true,
        }
    }

    #[test]
    fn session_and_backup_round_trip_keeps_text_bytes_and_meta() {
        let s = store("rt");
        let text = "a\r\nb\nc\rd é€";
        s.write_backup(7, text).unwrap();
        let f = SessionFile { schema: SCHEMA, clean_exit: true, active: 0, next_untitled: 2, tabs: vec![tab(7)] };
        s.write_session(&f).unwrap();
        let g = s.read_session().unwrap().unwrap();
        assert_eq!(f, g);
        let doc = g.tabs[0].document(&s.read_backup(7).unwrap());
        assert_eq!(doc.text(), text);
        assert_eq!(doc.meta.encoding, encoding_rs::WINDOWS_1252);
        assert_eq!(doc.meta.eol, Eol::CrLf);
        assert!(doc.meta.mixed_eol);
        s.remove();
    }

    #[test]
    fn missing_is_none_corrupt_and_newer_are_errors() {
        let s = store("bad");
        assert!(s.read_session().unwrap().is_none());
        std::fs::create_dir_all(s.dir()).unwrap();
        std::fs::write(s.dir().join("session.json"), b"{ not json").unwrap();
        assert!(s.read_session().is_err());
        let f = SessionFile { schema: SCHEMA + 1, clean_exit: true, active: 0, next_untitled: 1, tabs: vec![] };
        std::fs::write(s.dir().join("session.json"), serde_json::to_vec(&f).unwrap()).unwrap();
        assert!(s.read_session().is_err());
        s.remove();
    }

    #[test]
    fn a_folder_is_claimed_by_one_holder_and_clear_keeps_the_claim() {
        let s = store("claim");
        let held = s.claim().unwrap().expect("free");
        assert!(s.claim().unwrap().is_none(), "taken");
        s.write_backup(1, "one").unwrap();
        s.window(5).write_backup(2, "two").unwrap();
        s.clear();
        assert!(s.read_backup(1).is_err());
        assert!(s.claim().unwrap().is_none(), "still taken after clear");
        assert_eq!(s.windows().len(), 1);
        drop(held);
        assert!(s.claim().unwrap().is_some());
        s.remove();
    }

    #[test]
    fn prune_removes_only_unreferenced_backups() {
        let s = store("prune");
        s.write_backup(1, "one").unwrap();
        s.write_backup(2, "two").unwrap();
        s.prune(&[2]);
        assert!(s.read_backup(1).is_err());
        assert_eq!(s.read_backup(2).unwrap(), "two");
        s.clear();
    }

    #[test]
    fn r3_a_session_written_before_pinning_still_loads() {
        let old = r#"{"doc_id":1,"path":null,"untitled":1,"dirty":false,"encoding":"UTF-8","bom":"none","eol":"lf","mixed_eol":false,"anchor":0,"head":0,"base_len":null,"base_mtime_ms":null}"#;
        let t: TabState = serde_json::from_str(old).unwrap();
        assert!(!t.pinned);
    }
}
