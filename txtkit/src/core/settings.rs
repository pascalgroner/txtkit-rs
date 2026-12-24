//! Settings file `txtkit.toml`, stored next to the program (see `paths`).
//! Unknown keys are ignored and missing keys take defaults, so old and new versions can
//! share a file. A file that cannot be parsed is copied to `txtkit.toml.bad` and
//! defaults are used; it is never silently overwritten with a broken state.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::fileio::atomic_write_private;

/// Public version file read by File > About > Check new Version (updated by the release workflow).
pub const DEFAULT_UPDATE_URL: &str = "https://raw.githubusercontent.com/pascalgroner/txtkit-rs/main/version.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Text zoom in percent (10..500).
    pub zoom: u32,
    /// Keep unsaved documents across exit and crashes without asking.
    /// Ask to save changed documents when the app closes. Off: they are kept and come back
    /// at the next start without a question (hot exit).
    pub ask_on_close: bool,
    /// How Markdown documents are shown: `source`, `split` (preview beside) or `preview`.
    pub markdown_view: String,
    /// Restore the previous session's tabs at start.
    pub restore_session: bool,
    /// Write a backup this long after the last edit.
    pub backup_delay_ms: u64,
    /// While typing continues, write a backup at least this often.
    pub backup_max_interval_s: u64,
    /// Encoding for files that detection cannot decide (label such as "utf-8" or "windows-1252").
    pub default_encoding: String,
    /// "system", "light", "dark" or the name of a theme file in the `themes` folder.
    pub theme: String,
    /// Window title: "name" (file name), "name_folder" (file name and folder), "full_path".
    pub title_format: String,
    pub line_numbers: bool,
    pub highlight_syntax: bool,
    /// Files changed by other programs: "ask" (banner), "auto" (reload clean files silently) or "off".
    pub file_watch: String,
    pub word_wrap: bool,
    /// A second start hands its files to the running window.
    pub single_instance: bool,
    /// Address (https) of the public version file for File > About > Check new Version; empty = no check.
    pub update_url: String,
    pub indent_guides: bool,
    pub match_braces: bool,
    pub folding: bool,
    /// Markdown lint (squiggles and the problems list) in Markdown documents.
    pub markdown_lint: bool,
    /// Markdown: typing `* _ ` [ ( ~` with a selection wraps it; pasting a URL over a selection makes a link.
    pub markdown_wrap_selection: bool,
    pub show_whitespace: bool,
    pub show_eol: bool,
    pub highlight_current_line: bool,
    pub mark_occurrences: bool,
    /// Column of the long-line marker; 0 = off.
    pub long_line_column: u32,
    /// Last window size in points (0 = let the system choose) and maximized state.
    pub window_w: f32,
    pub window_h: f32,
    pub window_maximized: bool,
    /// Quick Open: favourite folders, recent files and folders (newest first), options.
    pub favorite_folders: Vec<String>,
    pub recent_files: Vec<String>,
    pub recent_folders: Vec<String>,
    pub quick_open_subfolders: bool,
    pub quick_open_contents: bool,
    /// What the CSV dialogs offered last time.
    pub csv: CsvPrefs,
}

/// The choices of the CSV and TSV dialogs, kept for the next use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CsvPrefs {
    /// Delimiter and quote character to write.
    pub delim: char,
    pub quote: char,
    pub header: bool,
    pub ignore_case: bool,
    pub right_numbers: bool,
    pub number_sort: bool,
    pub descending: bool,
    pub inside: bool,
    pub flatten: bool,
    pub unflatten: bool,
    pub split: bool,
    /// 0 JSON text, 1 one field, 2 one line per element.
    pub arrays: u8,
    pub separator: String,
    pub bold: bool,
    /// Grid view: shade every second row, every second column, and how strongly (0 to 10).
    pub grid_rows: bool,
    pub grid_cols: bool,
    pub grid_shade: u8,
}

impl Default for CsvPrefs {
    fn default() -> Self {
        CsvPrefs { delim: ',', quote: '"', header: true, ignore_case: true, right_numbers: true, number_sort: false, descending: false, inside: false, flatten: true, unflatten: true, split: false, arrays: 0, separator: "|".into(), bold: true, grid_rows: true, grid_cols: false, grid_shade: 3 }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings { zoom: 100, ask_on_close: true, markdown_view: "source".into(), restore_session: true, backup_delay_ms: 3000, backup_max_interval_s: 30, default_encoding: "utf-8".into(), theme: "system".into(), title_format: "name_folder".into(), line_numbers: false, highlight_syntax: true, file_watch: "ask".into(), word_wrap: false, single_instance: true, update_url: DEFAULT_UPDATE_URL.into(), indent_guides: true, match_braces: true, folding: true, markdown_lint: true, markdown_wrap_selection: true, show_whitespace: false, show_eol: false, highlight_current_line: false, mark_occurrences: true, long_line_column: 0, window_w: 0.0, window_h: 0.0, window_maximized: false, favorite_folders: Vec::new(), recent_files: Vec::new(), recent_folders: Vec::new(), quick_open_subfolders: false, quick_open_contents: false, csv: CsvPrefs::default() }
    }
}

/// Lengths of the Quick Open lists.
pub const MAX_FAVORITES: usize = 30;
pub const MAX_RECENT: usize = 20;

/// Put `item` first in a most-recent-first list without duplicates (case ignored on Windows).
pub fn push_recent(list: &mut Vec<String>, item: &str, max: usize) {
    let same = |a: &str| if cfg!(windows) { a.eq_ignore_ascii_case(item) } else { a == item };
    list.retain(|x| !same(x));
    list.insert(0, item.to_owned());
    list.truncate(max);
}

const HEADER: &str = "# txtkit settings. This file lives next to txtkit.exe; copy the folder to move the app.\n# Edit while the program is closed (it rewrites the file when settings change; comments are not kept).\n\n";

impl Settings {
    /// Bring values into their valid ranges.
    pub fn sanitized(mut self) -> Settings {
        self.zoom = self.zoom.clamp(10, 500);
        self.backup_delay_ms = self.backup_delay_ms.clamp(500, 600_000);
        self.backup_max_interval_s = self.backup_max_interval_s.clamp(2, 3600);
        if !["name", "name_folder", "full_path"].contains(&self.title_format.as_str()) {
            self.title_format = "name_folder".into();
        }
        self.long_line_column = self.long_line_column.min(4096);
        if !["ask", "auto", "off"].contains(&self.file_watch.as_str()) {
            self.file_watch = "ask".into();
        }
        if self.theme.trim().is_empty() {
            self.theme = "system".into();
        }
        if self.window_w < 320.0 || self.window_h < 200.0 || !self.window_w.is_finite() || !self.window_h.is_finite() {
            self.window_w = 0.0;
            self.window_h = 0.0;
        }
        self.window_w = self.window_w.min(10_000.0);
        self.window_h = self.window_h.min(10_000.0);
        if encoding_rs::Encoding::for_label(self.default_encoding.as_bytes()).is_none() {
            self.default_encoding = "utf-8".into();
        }
        let c = &mut self.csv;
        if ![',', ';', '\t', '|'].contains(&c.delim) {
            c.delim = ',';
        }
        if !['"', '\''].contains(&c.quote) {
            c.quote = '"';
        }
        c.arrays = c.arrays.min(2);
        if c.separator.is_empty() || c.separator.chars().count() > 8 {
            c.separator = "|".into();
        }
        self.favorite_folders.truncate(MAX_FAVORITES);
        self.recent_files.truncate(MAX_RECENT);
        self.recent_folders.truncate(MAX_RECENT);
        self
    }

    pub fn encoding(&self) -> &'static encoding_rs::Encoding {
        encoding_rs::Encoding::for_label(self.default_encoding.as_bytes()).unwrap_or(encoding_rs::UTF_8)
    }

    /// Load from `path`. Returns the settings and, when something went wrong, a warning text.
    /// A missing file is created with the defaults so users can find and edit it.
    pub fn load(path: &Path) -> (Settings, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => match toml::from_str::<Settings>(&text) {
                Ok(s) => (s.sanitized(), None),
                Err(e) => {
                    let bad = path.with_extension("toml.bad");
                    let _ = std::fs::copy(path, &bad);
                    (Settings::default(), Some(format!("Settings file is invalid ({}); defaults used, original kept as {}", e.message(), bad.display())))
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let s = Settings::default();
                let warn = s.save(path).err().map(|e| format!("Could not create settings file: {e}"));
                (s, warn)
            }
            Err(e) => (Settings::default(), Some(format!("Could not read settings file: {e}"))),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let body = toml::to_string_pretty(self).map_err(io::Error::other)?;
        atomic_write_private(path, format!("{HEADER}{body}").as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("txtkit_settings_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("txtkit.toml")
    }

    #[test]
    fn missing_file_is_created_with_defaults_and_round_trips() {
        let p = tmp("create");
        let (s, warn) = Settings::load(&p);
        assert!(warn.is_none());
        assert_eq!(s, Settings::default());
        assert!(p.exists());
        let mut s2 = s.clone();
        s2.zoom = 150;
        s2.save(&p).unwrap();
        assert_eq!(Settings::load(&p).0.zoom, 150);
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }

    #[test]
    fn partial_unknown_and_out_of_range_values() {
        let p = tmp("partial");
        std::fs::write(&p, "zoom = 9999\nfuture_key = 1\nbackup_delay_ms = 1\ndefault_encoding = \"nonsense\"\n").unwrap();
        let (s, warn) = Settings::load(&p);
        assert!(warn.is_none());
        assert_eq!(s.zoom, 500);
        assert_eq!(s.backup_delay_ms, 500);
        assert_eq!(s.default_encoding, "utf-8");
        assert!(s.ask_on_close);
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }

    #[test]
    fn new_view_settings_are_validated() {
        let p = tmp("view");
        std::fs::write(&p, "title_format = \"nonsense\"\ntheme = \"\"\nwindow_w = 50.0\nwindow_h = 900.0\nline_numbers = true\n").unwrap();
        let (s, warn) = Settings::load(&p);
        assert!(warn.is_none());
        assert_eq!(s.title_format, "name_folder");
        assert_eq!(s.theme, "system");
        assert_eq!((s.window_w, s.window_h), (0.0, 0.0));
        assert!(s.line_numbers && s.highlight_syntax);
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }

    #[test]
    fn broken_file_is_kept_as_bad_and_defaults_are_used() {
        let p = tmp("bad");
        std::fs::write(&p, "zoom = [oops").unwrap();
        let (s, warn) = Settings::load(&p);
        assert_eq!(s, Settings::default());
        assert!(warn.unwrap().contains(".toml.bad"));
        assert_eq!(std::fs::read_to_string(p.with_extension("toml.bad")).unwrap(), "zoom = [oops");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "zoom = [oops"); // original untouched
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }
}
