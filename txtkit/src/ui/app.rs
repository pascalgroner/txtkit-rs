//! Application shell: tabs, menus, file dialogs, background loading, follow mode and
//! hot exit. Editing itself lives in `core::editor` and `ui::editor_view`.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Key, Modifiers};
use encoding_rs::Encoding;

mod about;
mod help;
mod system;
mod grep;
mod csvview;
mod gridview;
mod json;
mod scripts;
mod jsonview;
mod linetools;
mod panel;
mod pathdialog;
mod topbar;
use pathdialog::PathMode;
mod xmlview;
mod yamlview;
mod markdown;
mod quickopen;
mod tools;
mod palette;
#[cfg(test)]
mod tests;

use super::editor_view::EditorView;
use super::find_panel::FindPanel;
use crate::core::textops::AlignMode;
use super::zoom;
use crate::core::document::{Document, SavePolicy};
use crate::core::editor::Editor;
use crate::core::encoding::{Bom, EncodingOrigin};
use crate::core::eol::Eol;
use crate::core::fileio;
use crate::core::follow::{Follower, Poll};
use crate::core::session::{self, SessionFile, Store, TabState};
use crate::core::settings::Settings;
use crate::core::tabs;
use crate::core::theme::Theme;
use crate::ui::editor_view::{ViewColors, ViewOptions};
use crate::paths::AppPaths;

/// Default encoding for undecidable files, set from the settings at start.
static DEFAULT_ENCODING: std::sync::OnceLock<&'static Encoding> = std::sync::OnceLock::new();
/// Documents above this size are not hot-exited; exit asks instead.
const BACKUP_SIZE_CAP_CHARS: usize = 128 << 20;

pub struct Options {
    pub paths: AppPaths,
    pub settings: Settings,
    pub targets: Vec<crate::cli::Target>,
    /// Text read from standard input (`-`), opened in a new tab.
    pub stdin_text: Option<String>,
    /// `--wait`: close the window when every tab opened from the command line is closed.
    pub wait: bool,
    /// Listen for files handed over by later starts.
    pub single_instance: bool,
    /// Restore the previous session (hot exit). `--no-restore` / `--new-session` turn it off.
    pub restore: bool,
}

/// State of the open Settings window.
#[derive(Default)]
struct SettingsUi {
    section: usize,
    filter: String,
    system: system::SystemPage,
}

/// Encodings offered in the menus: (label, encoding_rs label, BOM written on save).
const ENCODINGS: &[(&str, &str, Bom)] = &[
    ("UTF-8", "utf-8", Bom::None),
    ("UTF-8 with BOM", "utf-8", Bom::Utf8),
    ("UTF-16 LE (BOM)", "utf-16le", Bom::Utf16Le),
    ("UTF-16 BE (BOM)", "utf-16be", Bom::Utf16Be),
    ("Windows-1252 (Western)", "windows-1252", Bom::None),
    ("ISO-8859-2 (Central European)", "iso-8859-2", Bom::None),
    ("ISO-8859-15 (Latin-9)", "iso-8859-15", Bom::None),
    ("Windows-1250 (Central European)", "windows-1250", Bom::None),
    ("Shift_JIS", "shift_jis", Bom::None),
    ("GBK", "gbk", Bom::None),
    ("Big5", "big5", Bom::None),
    ("EUC-KR", "euc-kr", Bom::None),
    ("KOI8-R", "koi8-r", Bom::None),
];

/// From this size on a file is announced as big, and its first display is announced too.
const BIG_FILE: u64 = 5 << 20;

struct Loaded {
    doc: Document,
    len: u64,
    mtime: Option<SystemTime>,
}

struct Loading {
    rx: mpsc::Receiver<io::Result<Loaded>>,
    progress: Arc<AtomicU64>,
    total: u64,
}

struct Tab {
    id: u64,
    path: Option<PathBuf>,
    untitled: u32,
    view: EditorView,
    preview: crate::ui::preview::Preview,
    /// SQL dialect chosen in the status bar; by the file ending when `None`.
    dialect: Option<crate::core::sqltools::Dialect>,
    /// Source line and preview line last brought together.
    synced_line: usize,
    /// The caret line the preview last followed (split view).
    caret_seen: usize,
    /// The top line of the source the preview last followed (split view).
    top_seen: usize,
    /// When the preview last followed the caret: the source scrolls by itself to keep the caret in view, and that
    /// must not pull the preview away again.
    caret_sync: Option<Instant>,
    preview_top: usize,
    loading: Option<Loading>,
    /// A big file has just arrived: one frame says so before the first layout, which can take long.
    preparing: bool,
    /// Line and column to go to once the file has loaded (command line).
    goto: Option<(usize, usize)>,
    /// File length and mtime when loaded or last saved (follow mode and hot-exit baseline).
    loaded_len: u64,
    base_mtime: Option<SystemTime>,
    /// The "file is gone" notice was shown already (no repeat every second).
    missing_shown: bool,
    follow: bool,
    /// Markdown lint result for the text revision it was computed from.
    lint: Option<markdown::LintState>,
    /// The error marks of a JSON tab.
    json_check: jsonview::Check,
    /// Text revision the CSV line marks were made for.
    csv_rev: Option<u64>,
    /// The first problem of a CSV tab and of an SQL tab, for the info bar (char position, text).
    csv_error: Option<(usize, String)>,
    sql_rev: Option<u64>,
    sql_error: Option<(usize, String)>,
    /// The grid view of a CSV tab, while it is on.
    grid: Option<Box<gridview::GridState>>,
    /// XML tabs: text revision of the check and its first error (char position and message).
    xml_rev: Option<u64>,
    xml_error: Option<(usize, String)>,
    /// YAML tabs: the same for the YAML check.
    yaml_rev: Option<u64>,
    yaml_error: Option<(usize, String)>,
    follower: Option<Follower>,
    banner: Option<Banner>,
    mru: u64,
    /// Selection (anchor, head) to set once the file has loaded: a reopened tab.
    caret: Option<(usize, usize)>,
    /// Pinned tabs stand at the left and are left open by the commands that close many.
    pinned: bool,
    // Autosave bookkeeping.
    seen_rev: u64,
    backed_rev: u64,
    last_change: Instant,
    first_unbacked: Option<Instant>,
    backing: Arc<AtomicBool>,
}

#[derive(Clone)]
enum Banner {
    /// The file changed or vanished on disk since the unsaved edits were made.
    DiskChanged(String),
    /// The file changed on disk and the buffer has no unsaved edits: Reload or Ignore.
    Changed(String),
}

#[derive(Clone, Copy)]
enum Insert {
    DateTime,
    Date,
    FileName,
    FullPath,
    Encoding,
}

enum Dialog {
    CloseTab(u64),
    Exit(String),
    /// "line" or "line:column" typed so far, an error text, and whether the field still needs focus.
    GotoLine { text: String, error: Option<String>, fresh: bool },
    /// Prefix and append text for Modify Lines.
    ModifyLines { prefix: String, append: String, fresh: bool },
    Align { mode: AlignMode },
    /// "Enclose with" (before, after) and "Insert tag" (tag text).
    EncloseWith { before: String, after: String, fresh: bool },
    InsertTag { text: String, fresh: bool },
    Wrap { text: String, error: Option<String>, fresh: bool },
    /// Delimiter (and table name) asked before lines are split into columns.
    SqlRows { delim: char, table: Option<String>, error: Option<String>, fresh: bool },
    /// JSON, YAML and XML: a path to query or go to, or "path = value" to set.
    Path { mode: pathdialog::PathMode, text: String, error: Option<String>, fresh: bool },
    /// Compare the text of the active document with another tab.
    TextCompare { other: u64 },
    /// Reload a changed document from disk?
    Reload(u64),
    /// The tab to compare the active JSON document with.
    /// Second document to compare with, or (`schema`) the schema to check this document against.
    JsonCompare { other: u64, schema: bool },
    /// A CSV command asking for its settings.
    Csv(Box<csvview::State>),
    Line(Box<linetools::State>),
}

/// Asks for an image file, starting in the given folder; `None` when cancelled.
type ImagePicker = Box<dyn FnMut(Option<&Path>) -> Option<PathBuf>>;

pub struct App {
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    next_untitled: u32,
    stamp: u64,
    /// Files of the tabs closed lately (Reopen Closed Tab).
    closed_tabs: tabs::ClosedList,
    /// The tabs did not all fit in the last frame: show the list button.
    tabs_overflow: bool,
    store: Option<Store>,
    /// Held while this window owns the folder of `store`.
    claim: Option<std::fs::File>,
    /// Not the saved session but a folder of its own: nothing restores it at the next start.
    own_folder: bool,
    dialog: Option<Dialog>,
    /// The outline tree of the active JSON document, when switched on.
    json_outline: Option<jsonview::Outline>,
    status_facts: topbar::StatusFacts,
    /// Key column of the last CSV comparison (empty: the first column).
    compare_key: String,
    /// Tab and text revision last scanned for scripts that need a font of their own, and when.
    script_scan: ((u64, u64), Instant),
    /// Scripts already looked at (bits of `scripts::SCRIPTS`).
    scripts_seen: u32,
    message: Option<String>,
    /// The message reports a failure: the status bar shows only an error indicator.
    message_error: bool,
    /// The text of the document problem the user closed in the info bar (shown again when it changes).
    info_closed: Option<String>,
    force_exit: bool,
    /// The window close has already saved the session.
    closed: bool,
    last_session_write: Instant,
    session_dirty: bool,
    /// Text zoom of the window in percent (applies to all tabs).
    zoom: u32,
    /// Width the menus need side by side (measured); narrower windows use the hamburger menu.
    menu_need: f32,
    paths: AppPaths,
    settings: Settings,
    /// The settings as last written to disk (change detection).
    saved_settings: Settings,
    last_settings_check: Instant,
    last_watch: Instant,
    /// User themes from the `themes` folder and the warnings found while loading them.
    user_themes: Vec<Theme>,
    theme_warnings: Vec<String>,
    /// Theme currently applied to egui: (name, dark) so a change of the system theme is noticed.
    applied_theme: Option<(String, bool)>,
    view_colors: ViewColors,
    editor_bg: egui::Color32,
    /// The Settings window: selected section, search text.
    settings_ui: Option<SettingsUi>,
    /// Window size and maximized state seen this frame (saved with the settings).
    window_state: (f32, f32, bool),
    /// The window title last sent; sending it asks for another frame.
    shown_title: String,
    /// Panics caught in the update loop (time of each), to stop a crash loop.
    panics: Vec<Instant>,
    /// `TXTKIT_CRASH_TEST=1` forces a panic in frame 30 to verify logging and recovery.
    crash_test: bool,
    frames: u64,
    find: FindPanel,
    line_numbers: bool,
    /// Recent copies made inside this app (newest first).
    clip_history: Vec<String>,
    /// Image picker (folder to start in, chosen file); tests put their own in.
    pick_image: ImagePicker,
    /// The command palette while it is open.
    palette: Option<palette::Palette>,
    /// Tabs opened by `--wait`; the window closes once all of them are gone.
    wait_ids: Vec<u64>,
    /// Hand-over server (single instance) and `--wait` clients of other command lines.
    instance: Option<crate::instance::Server>,
    waiters: Vec<(Vec<u64>, std::sync::mpsc::Sender<()>)>,
    /// The keyboard shortcut overview: filter text and the entries, while open.
    shortcuts: Option<palette::Shortcuts>,
    about: Option<about::About>,
    /// The help window (F1) while it is open.
    help: Option<help::HelpUi>,
    /// Help file to open instead of the one beside the program (tests).
    help_file: Option<PathBuf>,
    /// The Markdown problems list under the editor is shown.
    problems_open: bool,
    /// Quick Open (Ctrl+P) while it is open.
    quick: Option<quickopen::QuickOpen>,
    /// Find in Files panel (Ctrl+Shift+H).
    grep: grep::GrepUi,
}

fn to_ms(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

fn spawn_load(ctx: &egui::Context, path: PathBuf, forced: Option<&'static Encoding>) -> Loading {
    let total = std::fs::metadata(&path).map_or(0, |m| m.len());
    let progress = Arc::new(AtomicU64::new(0));
    let (tx, rx) = mpsc::channel();
    let (p2, ctx2) = (progress.clone(), ctx.clone());
    std::thread::spawn(move || {
        let r = fileio::read_file(&path, &p2).map(|(bytes, mtime)| {
            let doc = match forced {
                Some(e) => Document::from_bytes_as(&bytes, e),
                None => Document::from_bytes_with_default(&bytes, DEFAULT_ENCODING.get().copied().unwrap_or(encoding_rs::UTF_8)),
            };
            Loaded { doc, len: bytes.len() as u64, mtime }
        });
        let _ = tx.send(r);
        ctx2.request_repaint();
    });
    Loading { rx, progress, total }
}

impl Tab {
    fn new(id: u64, untitled: u32, editor: Editor) -> Tab {
        Tab {
            id,
            path: None,
            untitled,
            view: EditorView::new(editor),
            preview: Default::default(),
            dialect: None,
            synced_line: 0,
            caret_seen: 0,
            top_seen: 0,
            caret_sync: None,
            preview_top: 0,
            loading: None,
            preparing: false,
            goto: None,
            loaded_len: 0,
            base_mtime: None,
            missing_shown: false,
            follow: false,
            lint: None,
            json_check: Default::default(),
            csv_rev: None,
            csv_error: None,
            sql_rev: None,
            sql_error: None,
            grid: None,
            xml_rev: None,
            xml_error: None,
            yaml_rev: None,
            yaml_error: None,
            follower: None,
            banner: None,
            mru: 0,
            caret: None,
            pinned: false,
            seen_rev: 0,
            backed_rev: 0,
            last_change: Instant::now(),
            first_unbacked: None,
            backing: Arc::new(AtomicBool::new(false)),
        }
    }

    fn dirty(&self) -> bool {
        self.view.editor.is_dirty()
    }

    fn needs_backup(&self) -> bool {
        self.loading.is_none() && (self.dirty() || (self.path.is_none() && !self.view.editor.is_empty()))
    }

    fn is_empty_clean_untitled(&self) -> bool {
        !self.pinned && self.path.is_none() && self.loading.is_none() && !self.dirty() && self.view.editor.is_empty()
    }

    fn name(&self) -> String {
        self.path.as_deref().map_or_else(|| format!("Untitled {}", self.untitled), file_name)
    }

    fn state(&self) -> TabState {
        let e = &self.view.editor;
        let m = &e.doc.meta;
        TabState {
            doc_id: self.id,
            path: self.path.as_ref().map(|p| p.display().to_string()),
            untitled: self.path.is_none().then_some(self.untitled),
            dirty: self.needs_backup(),
            encoding: m.encoding.name().to_owned(),
            bom: session::bom_name(m.bom).to_owned(),
            eol: session::eol_name(m.eol).to_owned(),
            mixed_eol: m.mixed_eol,
            anchor: e.sel.anchor,
            head: e.sel.head,
            base_len: self.path.is_some().then_some(self.loaded_len),
            base_mtime_ms: self.base_mtime.map(to_ms),
            pinned: self.pinned,
        }
    }

    fn finish_load(&mut self, l: Loaded) {
        self.view.editor = Editor::new(l.doc);
        self.loaded_len = l.len;
        self.preparing = l.len >= BIG_FILE;
        self.base_mtime = l.mtime;
        self.follower = None;
        self.banner = None;
        self.seen_rev = 0;
        self.backed_rev = 0;
        self.view.want_focus = true;
        if let Some((anchor, head)) = self.caret.take() {
            self.view.editor.move_to(anchor, false);
            self.view.editor.move_to(head, true);
            self.view.follow_caret = true;
        }
        if let Some((line, col)) = self.goto.take() {
            self.view.editor.goto_line(line, col);
            self.view.follow_caret = true;
        }
    }
}

/// Put an unreadable backup out of reach of pruning. Returns the status note and whether the
/// file was moved.
fn keep_damaged(from: &Store, into: &Store, st: &TabState) -> (String, bool) {
    let name = st.path.as_deref().unwrap_or("an untitled document");
    match from.set_aside(st.doc_id, into) {
        Ok(to) => (format!("backup of {name} cannot be read; kept as {}", to.display()), true),
        Err(e) => (format!("backup of {name} cannot be read and could not be moved: {e}"), false),
    }
}

impl App {
    pub fn new(ctx: &egui::Context, opts: Options) -> App {
        let seed = to_ms(SystemTime::now()) as u64;
        let mut app = App {
            tabs: Vec::new(),
            active: 0,
            next_id: seed,
            next_untitled: 1,
            stamp: 0,
            closed_tabs: Default::default(),
            tabs_overflow: false,
            store: Some(Store::new(opts.paths.hot_exit_dir())),
            claim: None,
            own_folder: false,
            dialog: None,
            json_outline: None,
            status_facts: Default::default(),
            compare_key: String::new(),
            script_scan: ((u64::MAX, u64::MAX), Instant::now()),
            scripts_seen: 0,
            message: None,
            message_error: false,
            info_closed: None,
            menu_need: 0.0,
            force_exit: false,
            closed: false,
            last_session_write: Instant::now(),
            session_dirty: true,
            zoom: opts.settings.zoom,
            paths: opts.paths.clone(),
            settings: opts.settings.clone(),
            saved_settings: opts.settings.clone(),
            last_settings_check: Instant::now(),
            last_watch: Instant::now(),
            user_themes: Vec::new(),
            theme_warnings: Vec::new(),
            applied_theme: None,
            view_colors: ViewColors::default(),
            editor_bg: egui::Color32::WHITE,
            settings_ui: None,
            shown_title: String::new(),
            window_state: (opts.settings.window_w, opts.settings.window_h, opts.settings.window_maximized),
            panics: Vec::new(),
            crash_test: std::env::var_os("TXTKIT_CRASH_TEST").is_some(),
            frames: 0,
            find: FindPanel::default(),
            line_numbers: opts.settings.line_numbers,
            clip_history: Vec::new(),
            pick_image: Box::new(markdown::image_dialog),
            palette: None,
            wait_ids: Vec::new(),
            instance: None,
            waiters: Vec::new(),
            shortcuts: None,
            about: None,
            help: None,
            help_file: None,
            problems_open: false,
            quick: None,
            grep: grep::GrepUi::default(),
        };
        let _ = DEFAULT_ENCODING.set(opts.settings.encoding());
        app.reload_themes();
        crate::applog::info(&format!("session start: dir={} portable={} ask_on_close={}", opts.paths.dir.display(), opts.paths.portable, opts.settings.ask_on_close));
        app.open_session(ctx, opts.restore && opts.settings.restore_session);
        let mut ids = app.open_targets(ctx, opts.targets);
        if let Some(text) = opts.stdin_text {
            ids.extend(app.open_stdin(text));
        }
        if opts.wait {
            app.wait_ids.extend(ids);
        }
        if opts.single_instance && opts.settings.single_instance {
            let c = ctx.clone();
            match crate::instance::Server::start(&opts.paths.dir, move || c.request_repaint()) {
                Ok(s) => app.instance = Some(s),
                Err(e) => crate::applog::warn(&format!("single-instance listener failed: {e}")),
            }
        }
        if app.tabs.is_empty() {
            app.new_untitled();
        }
        app.active = app.active.min(app.tabs.len() - 1);
        app.activate(app.active);
        app
    }

    /// Show a message in the status bar and keep it in the log file.
    fn say(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        crate::applog::info(&msg);
        self.message = Some(msg);
        self.message_error = false;
    }

    /// Like `say` for something that went wrong.
    fn fail(&mut self, msg: impl Into<String>) {
        self.say(msg);
        self.message_error = true;
    }

    /// Write the settings file when a value changed (checked about once a second).
    fn save_settings_if_changed(&mut self) {
        self.settings.zoom = self.zoom;
        self.settings.line_numbers = self.line_numbers;
        let (w, h, max) = self.window_state;
        self.settings.window_maximized = max;
        if !max && w >= 320.0 && h >= 200.0 {
            self.settings.window_w = w.round();
            self.settings.window_h = h.round();
        }
        if self.settings != self.saved_settings {
            if let Err(e) = self.settings.save(&self.paths.config_file()) {
                crate::applog::warn(&format!("could not save settings: {e}"));
            }
            self.saved_settings = self.settings.clone(); // on failure too: do not retry every second
        }
    }

    /// (Re)load the user themes; creates the `themes` folder with an example on first use.
    fn reload_themes(&mut self) {
        let dir = self.paths.dir.join("themes");
        crate::core::theme::ensure_example(&dir);
        let (themes, warns) = crate::core::theme::load_user_themes(&dir);
        for w in &warns {
            crate::applog::warn(&format!("theme: {w}"));
        }
        self.user_themes = themes;
        self.theme_warnings = warns;
        self.applied_theme = None;
    }

    /// The theme the settings ask for (the system theme decides for "system").
    fn resolve_theme(&self, ctx: &egui::Context) -> Theme {
        match self.settings.theme.as_str() {
            "light" => Theme::light(),
            "dark" => Theme::dark(),
            "system" => Theme::builtin(ctx.system_theme() != Some(egui::Theme::Light)),
            name => self.user_themes.iter().find(|t| t.name == name).cloned().unwrap_or_else(|| Theme::builtin(ctx.system_theme() != Some(egui::Theme::Light))),
        }
    }

    /// Apply the active theme to egui and the editor views; cheap when nothing changed.
    fn update_theme(&mut self, ctx: &egui::Context) {
        let theme = self.resolve_theme(ctx);
        let key = (theme.name.clone(), theme.dark);
        if self.applied_theme.as_ref() != Some(&key) {
            let pref = match self.settings.theme.as_str() {
                "system" => egui::ThemePreference::System,
                _ if theme.dark => egui::ThemePreference::Dark,
                _ => egui::ThemePreference::Light,
            };
            ctx.set_theme(pref);
            ctx.style_mut_of(if theme.dark { egui::Theme::Dark } else { egui::Theme::Light }, |style| {
                let c = |r: crate::core::theme::Rgb| egui::Color32::from_rgb(r.0, r.1, r.2);
                let v = &mut style.visuals;
                v.panel_fill = c(theme.panel);
                v.window_fill = c(theme.panel);
                v.extreme_bg_color = c(theme.background);
                v.faint_bg_color = c(theme.tab_strip);
                v.override_text_color = Some(c(theme.text));
                v.selection.bg_fill = c(theme.selection);
                v.selection.stroke.color = c(theme.text);
                v.hyperlink_color = c(theme.accent);
                let text = c(theme.text);
                v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, text.gamma_multiply(0.22));
                v.widgets.inactive.weak_bg_fill = text.gamma_multiply(0.05);
            });
            self.view_colors = ViewColors::from_theme(&theme);
            self.editor_bg = egui::Color32::from_rgb(theme.background.0, theme.background.1, theme.background.2);
            self.applied_theme = Some(key);
        }
    }

    /// Window title for the active tab, following the title-format setting.
    fn window_title(&self) -> String {
        let Some(t) = self.tabs.get(self.active) else { return "txtkit".into() };
        let dirty = if t.dirty() { "*" } else { "" };
        let name = t.name();
        let text = match (self.settings.title_format.as_str(), &t.path) {
            ("full_path", Some(p)) => p.display().to_string(),
            ("name_folder", Some(p)) => match p.parent().filter(|d| !d.as_os_str().is_empty()) {
                Some(d) => format!("{name} ({})", d.display()),
                None => name,
            },
            _ => name,
        };
        format!("{dirty}{text} - txtkit")
    }

    // ---- tab management ----

    fn alloc_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn activate(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.active = i;
            self.stamp += 1;
            let st = self.stamp;
            let t = &mut self.tabs[i];
            t.mru = st;
            t.view.want_focus = true;
            self.session_dirty = true;
        }
    }

    fn new_untitled(&mut self) {
        if self.tabs.get(self.active).is_some_and(Tab::is_empty_clean_untitled) {
            let i = self.active;
            self.activate(i);
            return;
        }
        let n = self.next_untitled;
        self.next_untitled += 1;
        let id = self.alloc_id();
        let mut t = Tab::new(id, n, Editor::new(Document::new()));
        t.view.want_focus = true;
        let at = tabs::place(self.pinned_count(), self.tabs.len(), self.active + 1, false);
        self.tabs.insert(at, t);
        self.activate(at);
    }

    /// Open the files from the command line, apply `:line:col`, and remember them for `--wait`.
    fn open_targets(&mut self, ctx: &egui::Context, targets: Vec<crate::cli::Target>) -> Vec<u64> {
        let mut ids = Vec::new();
        for t in targets {
            let abs = std::path::absolute(&t.path).unwrap_or_else(|_| t.path.clone());
            self.open_paths(ctx, vec![t.path.clone()]);
            let Some(i) = self.tabs.iter().position(|x| x.path.as_deref().is_some_and(|q| same_file(q, &abs))) else { continue };
            let tab = &mut self.tabs[i];
            ids.push(tab.id);
            if let Some(line) = t.line {
                if tab.loading.is_some() {
                    tab.goto = Some((line, t.col.unwrap_or(1)));
                } else {
                    tab.view.editor.goto_line(line, t.col.unwrap_or(1));
                    tab.view.follow_caret = true;
                }
            }
        }
        ids
    }

    /// Standard input as a new, unsaved tab.
    fn open_stdin(&mut self, text: String) -> Option<u64> {
        self.new_untitled();
        let t = &mut self.tabs[self.active];
        if !t.view.editor.is_empty() {
            return None;
        }
        let eol = t.view.editor.doc.meta.eol;
        t.view.editor.insert(&crate::core::eol::convert(&text, eol));
        t.view.editor.move_to(0, false);
        Some(t.id)
    }

    /// Files handed over by a later start; focus the window; answer `--wait` clients when done.
    fn poll_instance(&mut self, ctx: &egui::Context) {
        let reqs: Vec<crate::instance::Request> = self.instance.as_ref().map(|s| s.rx.try_iter().collect()).unwrap_or_default();
        for r in reqs {
            let mut ids = self.open_targets(ctx, r.targets);
            if let Some(text) = r.stdin {
                ids.extend(self.open_stdin(text));
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            if r.wait {
                self.waiters.push((ids, r.done));
            }
        }
        let open: Vec<u64> = self.tabs.iter().map(|t| t.id).collect();
        self.waiters.retain(|(ids, done)| {
            let alive = ids.iter().any(|i| open.contains(i));
            if !alive {
                let _ = done.send(());
            }
            alive
        });
    }

    fn open_paths(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        for p in paths {
            let p = std::path::absolute(&p).unwrap_or(p);
            if p.is_dir() {
                self.say(format!("{} is a folder", p.display()));
                continue;
            }
            if let Some(i) = self.tabs.iter().position(|t| t.path.as_deref().is_some_and(|q| same_file(q, &p))) {
                self.activate(i);
                continue;
            }
            if !p.exists() {
                self.fail(format!("{}: file not found", p.display()));
                continue;
            }
            self.note_recent(&p);
            let id = self.alloc_id();
            let mut t = Tab::new(id, 0, Editor::new(Document::new()));
            t.loading = Some(spawn_load(ctx, p.clone(), None));
            t.path = Some(p);
            // The first opened file replaces an empty, unmodified Untitled tab.
            if self.tabs.get(self.active).is_some_and(Tab::is_empty_clean_untitled) {
                let i = self.active;
                self.tabs[i] = t;
                self.activate(i);
            } else {
                let at = tabs::place(self.pinned_count(), self.tabs.len(), self.active + 1, false);
                self.tabs.insert(at, t);
                self.activate(at);
            }
        }
    }

    /// Close without asking. Keeps one (empty) tab alive.
    fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        let t = self.tabs.remove(i);
        if let Some(s) = &self.store {
            s.remove_backup(t.id);
        }
        // Untitled text is not kept, so only files can come back.
        if let Some(path) = t.path {
            let (anchor, head) = t.caret.unwrap_or((t.view.editor.sel.anchor, t.view.editor.sel.head));
            self.closed_tabs.push(tabs::Closed { path, index: i, anchor, head, pinned: t.pinned });
        }
        if self.tabs.is_empty() {
            self.new_untitled();
        } else if self.active > i || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1).min(self.tabs.len() - 1);
        }
        // Prefer the most recently used tab after closing the active one.
        if let Some((j, _)) = self.tabs.iter().enumerate().max_by_key(|(_, t)| t.mru) {
            if i == self.active || self.tabs.len() == 1 {
                self.activate(j);
            }
        }
        self.session_dirty = true;
    }

    fn request_close(&mut self, i: usize) {
        let Some(t) = self.tabs.get(i) else { return };
        if t.dirty() {
            self.dialog = Some(Dialog::CloseTab(t.id));
            self.activate(i);
        } else {
            self.close_tab(i);
        }
    }

    fn index_of(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    /// Bring back the file closed last, where its tab was and with its selection.
    fn reopen_closed(&mut self, ctx: &egui::Context) {
        let Some(c) = self.closed_tabs.pop() else { return self.say("No closed file to reopen") };
        if let Some(i) = self.tabs.iter().position(|t| t.path.as_deref().is_some_and(|q| same_file(q, &c.path))) {
            return self.activate(i);
        }
        if !c.path.exists() {
            return self.fail(format!("{}: file not found", c.path.display()));
        }
        // The empty tab left after closing the last one makes way.
        if self.tabs.get(self.active).is_some_and(Tab::is_empty_clean_untitled) {
            self.tabs.remove(self.active);
        }
        self.note_recent(&c.path);
        let id = self.alloc_id();
        let mut t = Tab::new(id, 0, Editor::new(Document::new()));
        t.loading = Some(spawn_load(ctx, c.path.clone(), None));
        t.path = Some(c.path);
        t.pinned = c.pinned;
        t.caret = Some((c.anchor, c.head));
        let at = tabs::place(self.pinned_count(), self.tabs.len(), c.index, c.pinned);
        self.tabs.insert(at, t);
        self.activate(at);
    }

    /// Move the active tab one place left or right, within its group.
    fn shift_tab(&mut self, delta: isize) {
        let want = self.active.saturating_add_signed(delta);
        let to = tabs::clamp_move(self.pinned_count(), self.tabs.len(), self.active, want);
        self.move_tab(self.active, to);
    }

    fn pinned_count(&self) -> usize {
        self.tabs.iter().take_while(|t| t.pinned).count()
    }

    /// Put tab `from` at index `to`; the active tab stays the same one.
    fn move_tab(&mut self, from: usize, to: usize) {
        let active = self.tabs.get(self.active).map(|t| t.id);
        let t = self.tabs.remove(from);
        self.tabs.insert(to, t);
        self.active = active.and_then(|id| self.index_of(id)).unwrap_or(0);
        self.session_dirty = true;
    }

    /// Pin tab `i` behind the tabs pinned before, or unpin it to the front of the others.
    fn toggle_pin(&mut self, i: usize) {
        let n = self.pinned_count();
        let Some(t) = self.tabs.get_mut(i) else { return };
        t.pinned = !t.pinned;
        let to = if t.pinned { n } else { n - 1 };
        self.move_tab(i, to);
    }

    fn switch_mru(&mut self) {
        let mut order: Vec<usize> = (0..self.tabs.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(self.tabs[i].mru));
        if let Some(&i) = order.get(1) {
            self.activate(i);
        }
    }

    fn switch_visual(&mut self, delta: isize) {
        let n = self.tabs.len() as isize;
        let i = (self.active as isize + delta).rem_euclid(n) as usize;
        self.activate(i);
    }

    // ---- saving ----

    /// Save tab `i`. `as_new` forces a path dialog. `enc` changes encoding/BOM first
    /// (reverted if the text cannot be represented). Returns true when written.
    fn save_tab(&mut self, i: usize, as_new: bool, enc: Option<(&'static Encoding, Bom)>) -> bool {
        let Some(t) = self.tabs.get(i) else { return false };
        let path = match (&t.path, as_new) {
            (Some(p), false) => p.clone(),
            _ => {
                let mut d = rfd::FileDialog::new();
                d = d.set_file_name(if t.path.is_some() { t.name() } else { format!("{}.txt", t.name()) });
                if let Some(dir) = t.path.as_deref().and_then(Path::parent) {
                    d = d.set_directory(dir);
                }
                match d.save_file() {
                    Some(p) => p,
                    None => return false,
                }
            }
        };
        let t = &mut self.tabs[i];
        let same_path = t.path.as_deref() == Some(path.as_path());
        if t.view.editor.doc.meta.had_decode_errors && same_path && enc.is_none() {
            self.fail("Not saved: the file had undecodable bytes; use Save As to write a copy.");
            return false;
        }
        let old_meta = t.view.editor.doc.meta.clone();
        if let Some((e, bom)) = enc {
            t.view.editor.doc.meta.encoding = e;
            t.view.editor.doc.meta.bom = bom;
            t.view.editor.doc.meta.had_decode_errors = false;
        }
        let bytes = match t.view.editor.doc.to_bytes(SavePolicy::KeepSource) {
            Ok(b) => b,
            Err(err) => {
                t.view.editor.doc.meta = old_meta;
                let shown: Vec<String> = err.first.iter().take(3).map(|(pos, c)| format!("'{c}' at char {pos}")).collect();
                self.fail(format!("Not saved: cannot be represented in that encoding: {}", shown.join(", ")));
                return false;
            }
        };
        match fileio::atomic_write(&path, &bytes) {
            Ok(()) => {
                let t = &mut self.tabs[i];
                t.view.editor.mark_saved();
                t.loaded_len = bytes.len() as u64;
                t.base_mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                t.follower = None;
                t.banner = None;
                t.backed_rev = t.view.editor.revision();
                t.path = Some(path.clone());
                let id = t.id;
                self.note_recent(&path);
                if let Some(s) = &self.store {
                    s.remove_backup(id);
                }
                self.say(format!("Saved {}", path.display()));
                self.session_dirty = true;
                true
            }
            Err(err) => {
                self.tabs[i].view.editor.doc.meta = old_meta;
                self.fail(format!("Save failed: {err}"));
                false
            }
        }
    }

    // ---- hot exit ----

    fn hot_exit_blocker(&self) -> Option<String> {
        // Just ask when told to, or when the next start would not bring the text back by itself.
        if self.settings.ask_on_close || self.own_folder || !self.settings.restore_session {
            return Some(String::new()); // no problem to report
        }
        if self.store.is_none() {
            return Some("no data directory for backups".into());
        }
        let big = self.tabs.iter().find(|t| t.needs_backup() && t.view.editor.len() > BACKUP_SIZE_CAP_CHARS)?;
        Some(format!("{} is too large for hot exit", big.name()))
    }

    /// Whether closing the app now would show the Save / Don't save prompt.
    #[cfg(any(test, target_os = "macos"))]
    fn must_ask_before_quit(&self) -> bool {
        self.tabs.iter().any(Tab::dirty) && self.hot_exit_blocker().is_some()
    }

    /// Write the session file and (optionally) the backups of all unsaved tabs.
    /// "Don't save": drop the changes but remember which files were open.
    fn discard_unsaved(&mut self) {
        let active = self.tabs.get(self.active).map(|t| t.id);
        self.tabs.retain(|t| t.path.is_some() || !t.needs_backup());
        for t in &mut self.tabs {
            if t.dirty() {
                t.view.editor.mark_saved(); // stored as a plain file tab, read from disk next time
            }
        }
        if self.tabs.is_empty() {
            self.new_untitled();
        }
        self.active = active.and_then(|id| self.index_of(id)).unwrap_or(0);
        if let Err(e) = self.persist(true, true) {
            crate::applog::warn(&format!("session not written: {e}"));
        }
    }

    fn persist(&self, clean_exit: bool, with_backups: bool) -> io::Result<()> {
        let Some(store) = &self.store else { return Err(io::Error::other("no data directory")) };
        let mut tabs = Vec::new();
        let mut keep = Vec::new();
        for t in &self.tabs {
            if t.loading.is_some() {
                if let Some(p) = &t.path {
                    // Still loading: remember it as a plain file tab.
                    let mut s = t.state();
                    s.path = Some(p.display().to_string());
                    s.dirty = false;
                    tabs.push(s);
                }
                continue;
            }
            if t.needs_backup() {
                if with_backups {
                    store.write_backup(t.id, &t.view.editor.text())?;
                }
                keep.push(t.id);
            }
            tabs.push(t.state());
        }
        let file = SessionFile { schema: session::SCHEMA, clean_exit, active: self.active, next_untitled: self.next_untitled, tabs };
        store.write_session(&file)?;
        store.prune(&keep);
        Ok(())
    }

    /// Decide where this window keeps its backups. The saved session is written only by the
    /// one window that restored it; every other one gets a folder of its own, so nothing it
    /// does can overwrite or prune the backups of another.
    fn open_session(&mut self, ctx: &egui::Context, restore: bool) {
        let Some(main) = &self.store else { return };
        if restore {
            match main.claim() {
                Ok(Some(claim)) => {
                    self.claim = Some(claim);
                    if self.restore_session(ctx) {
                        self.recover_windows(ctx);
                        return;
                    }
                    self.claim = None; // unreadable: left as it is
                }
                Ok(None) => self.say("Another window has the saved session; this one keeps its own backups"),
                Err(e) => {
                    // No locks on this drive: work as the only window.
                    crate::applog::warn(&format!("session folder not locked: {e}"));
                    if self.restore_session(ctx) {
                        return;
                    }
                }
            }
        }
        let Some(main) = &self.store else { return };
        let own = main.window(self.next_id);
        match own.claim() {
            Ok(claim) => self.claim = claim,
            Err(e) => crate::applog::warn(&format!("window folder not locked: {e}")),
        }
        self.own_folder = true;
        self.store = Some(own);
    }

    /// Take over the unsaved text that windows with a folder of their own left behind (crash,
    /// kill, logout). Folders of running windows are claimed and stay untouched.
    fn recover_windows(&mut self, ctx: &egui::Context) {
        let Some(main) = &self.store else { return };
        let main = Store::new(main.dir().to_path_buf());
        let mut recovered = 0usize;
        let mut notes: Vec<String> = Vec::new();
        for folder in main.windows() {
            let Ok(Some(claim)) = folder.claim() else { continue };
            let Ok(Some(left)) = folder.read_session() else { continue };
            let mut complete = true;
            let mut taken = Vec::new();
            for st in left.tabs.iter().filter(|t| t.dirty) {
                match folder.read_backup(st.doc_id) {
                    Ok(text) => {
                        let mut st = st.clone();
                        if st.path.is_none() {
                            st.untitled = Some(self.next_untitled);
                            self.next_untitled += 1;
                        }
                        self.restore_unsaved(&st, &text);
                        taken.push(st.doc_id);
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(_) => {
                        let (note, moved) = keep_damaged(&folder, &main, st);
                        notes.push(note);
                        complete &= moved;
                    }
                }
            }
            // Only remove backups once their text is in the saved session.
            if !taken.is_empty() {
                recovered += taken.len();
                if let Err(e) = self.persist(false, true) {
                    crate::applog::warn(&format!("recovered text not yet stored: {e}"));
                    continue;
                }
            }
            // What was taken over is not taken again.
            taken.iter().for_each(|&id| folder.remove_backup(id));
            drop(claim);
            if complete {
                folder.remove();
            }
        }
        if recovered > 0 {
            ctx.request_repaint();
            notes.insert(0, format!("Recovered {recovered} unsaved document(s) from another window"));
        }
        if !notes.is_empty() {
            if let Some(m) = self.message.take() {
                notes.insert(0, m);
            }
            self.say(notes.join("; "));
        }
    }

    /// One dirty tab of a session file, with its backed-up text.
    fn restore_unsaved(&mut self, st: &TabState, text: &str) {
        let path = st.path.as_ref().map(PathBuf::from);
        let id = self.alloc_id();
        let mut t = Tab::new(id, st.untitled.unwrap_or(0), Editor::new(st.document(text)));
        t.view.editor.mark_dirty();
        let len = t.view.editor.len();
        t.view.editor.sel.anchor = st.anchor.min(len);
        t.view.editor.sel.head = st.head.min(len);
        t.view.follow_caret = true;
        t.loaded_len = st.base_len.unwrap_or(0);
        t.base_mtime = st.base_mtime_ms.map(|ms| UNIX_EPOCH + Duration::from_millis(ms.max(0) as u64));
        if let Some(p) = &path {
            match std::fs::metadata(p) {
                Ok(m) => {
                    let changed = st.base_len != Some(m.len()) || m.modified().ok().map(to_ms) != st.base_mtime_ms;
                    if changed {
                        t.banner = Some(Banner::DiskChanged("The file changed on disk since your unsaved edits.".into()));
                    }
                }
                Err(_) => t.banner = Some(Banner::DiskChanged("The file no longer exists on disk.".into())),
            }
        }
        t.path = path;
        t.pinned = st.pinned;
        // A pinned tab taken over from another window goes in front of the unpinned ones.
        let at = tabs::place(self.pinned_count(), self.tabs.len(), self.tabs.len(), st.pinned);
        if at < self.tabs.len() && at <= self.active {
            self.active += 1;
        }
        self.tabs.insert(at, t);
    }

    /// "Clear hot-exit backups": this window's and those left over; never a running window's.
    fn clear_backups(&mut self) {
        let Some(s) = &self.store else { return };
        s.clear();
        if !self.own_folder {
            for folder in s.windows() {
                if let Ok(Some(claim)) = folder.claim() {
                    drop(claim);
                    folder.remove();
                }
            }
        }
    }

    /// At exit: a window folder without unsaved text has nothing to keep.
    fn drop_own_folder(&mut self) {
        if self.own_folder && !self.tabs.iter().any(Tab::needs_backup) {
            self.claim = None;
            if let Some(s) = self.store.take() {
                s.remove();
            }
        }
    }

    /// `false`: there is a session file that cannot be read, and it must not be written over.
    fn restore_session(&mut self, ctx: &egui::Context) -> bool {
        let Some(store) = &self.store else { return true };
        let session = match store.read_session() {
            Ok(Some(s)) => s,
            Ok(None) => return true,
            Err(e) => {
                self.fail(format!("Session not restored: {e}"));
                return false;
            }
        };
        self.next_untitled = session.next_untitled.max(1);
        let mut restored = 0usize;
        let mut notes: Vec<String> = Vec::new();
        for st in &session.tabs {
            let path = st.path.as_ref().map(PathBuf::from);
            if st.dirty {
                let text = self.store.as_ref().map(|s| s.read_backup(st.doc_id));
                match text {
                    Some(Ok(text)) => {
                        self.restore_unsaved(st, &text);
                        restored += 1;
                    }
                    Some(Err(e)) if e.kind() != io::ErrorKind::NotFound => {
                        if let Some(s) = &self.store {
                            notes.push(keep_damaged(s, s, st).0);
                        }
                    }
                    _ => notes.push(format!("backup of {} is missing", st.path.as_deref().unwrap_or("an untitled document"))),
                }
            } else if let Some(p) = path {
                if p.exists() {
                    let id = self.alloc_id();
                    let mut t = Tab::new(id, 0, Editor::new(Document::new()));
                    t.pinned = st.pinned;
                    t.loading = Some(spawn_load(ctx, p.clone(), None));
                    t.path = Some(p);
                    self.tabs.push(t);
                } else {
                    notes.push(format!("{p:?} no longer exists"));
                }
            } else {
                let id = self.alloc_id();
                let mut t = Tab::new(id, st.untitled.unwrap_or(0), Editor::new(Document::new()));
                t.pinned = st.pinned;
                self.tabs.push(t);
            }
        }
        self.active = session.active;
        let mut msg = String::new();
        if restored > 0 {
            msg = format!("Restored {restored} unsaved document(s){}", if session.clean_exit { "" } else { " (recovered after an unexpected close)" });
        } else if !session.clean_exit && !session.tabs.is_empty() {
            msg = "Recovered after an unexpected close".into();
        }
        if !notes.is_empty() {
            msg = format!("{msg}{}{}", if msg.is_empty() { "" } else { "; " }, notes.join("; "));
        }
        if !msg.is_empty() {
            self.say(msg);
        }
        true
    }

    fn tick_backups(&mut self) {
        let Some(store) = &self.store else { return };
        let now = Instant::now();
        let delay = Duration::from_millis(self.settings.backup_delay_ms);
        let max_interval = Duration::from_secs(self.settings.backup_max_interval_s);
        for t in &mut self.tabs {
            if t.loading.is_some() {
                continue;
            }
            let rev = t.view.editor.revision();
            if rev != t.seen_rev {
                t.seen_rev = rev;
                t.last_change = now;
                t.first_unbacked.get_or_insert(now);
            }
            if t.needs_backup() && rev != t.backed_rev && !t.backing.load(Ordering::Acquire) {
                let due = now.duration_since(t.last_change) >= delay || t.first_unbacked.is_some_and(|f| now.duration_since(f) >= max_interval);
                if due {
                    t.backed_rev = rev;
                    t.first_unbacked = None;
                    t.backing.store(true, Ordering::Release);
                    let (rope, id, flag) = (t.view.editor.doc.rope.clone(), t.id, t.backing.clone());
                    let st = Store::new(store.dir().to_path_buf());
                    std::thread::spawn(move || {
                        let _reset = ResetOnDrop(flag);
                        if let Err(e) = st.write_backup(id, &rope.to_string()) {
                            crate::applog::warn(&format!("backup write failed: {e}"));
                        }
                    });
                    self.session_dirty = true;
                }
            }
        }
        if self.session_dirty && now.duration_since(self.last_session_write) >= Duration::from_secs(1) {
            self.session_dirty = false;
            self.last_session_write = now;
            if let Err(e) = self.persist(false, false) {
                self.fail(format!("Hot exit backup failed: {e}"));
            }
        }
    }

    // ---- loading and follow ----

    fn poll_loads(&mut self, ctx: &egui::Context) {
        let mut failed: Vec<(u64, String)> = Vec::new();
        for t in &mut self.tabs {
            let Some(l) = &t.loading else { continue };
            match l.rx.try_recv() {
                Ok(Ok(loaded)) => {
                    t.loading = None;
                    t.finish_load(loaded);
                }
                Ok(Err(e)) => {
                    t.loading = None;
                    failed.push((t.id, format!("{}: {e}", t.name())));
                }
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(50)),
                Err(mpsc::TryRecvError::Disconnected) => {
                    t.loading = None;
                    failed.push((t.id, format!("{}: loading stopped unexpectedly", t.name())));
                }
            }
        }
        for (id, msg) in failed {
            if let Some(i) = self.index_of(id) {
                // A failed first load leaves an empty path-less tab; drop it.
                if let Some(p) = self.tabs[i].path.take() {
                    // A file that could not be opened does not stay in the recent files.
                    self.settings.recent_files.retain(|f| Path::new(f) != p);
                }
                if self.tabs[i].view.editor.is_empty() {
                    self.close_tab(i);
                }
            }
            self.fail(msg);
        }
    }

    /// File watching (setting `file_watch`): once a second compare size and time of every open
    /// file with what was loaded or saved. Follow tabs are handled by `poll_follow`.
    fn poll_watch(&mut self, ctx: &egui::Context) {
        if self.settings.file_watch == "off" || self.last_watch.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_watch = Instant::now();
        let auto = self.settings.file_watch == "auto";
        let mut notes: Vec<String> = Vec::new();
        for t in &mut self.tabs {
            let Some(path) = t.path.clone() else { continue };
            if t.follow || t.loading.is_some() {
                continue;
            }
            match std::fs::metadata(&path) {
                Ok(m) => {
                    t.missing_shown = false;
                    let mtime = m.modified().ok();
                    if m.len() == t.loaded_len && mtime == t.base_mtime {
                        continue;
                    }
                    if t.dirty() {
                        if !matches!(t.banner, Some(Banner::DiskChanged(_))) {
                            t.banner = Some(Banner::DiskChanged("The file changed on disk since your unsaved edits.".into()));
                        }
                    } else if auto {
                        t.view.editor.mark_saved();
                        t.loading = Some(spawn_load(ctx, path.clone(), None));
                        notes.push(format!("{} was changed on disk and reloaded", t.name()));
                        continue;
                    } else {
                        t.banner = Some(Banner::Changed("The file changed on disk.".into()));
                    }
                    // Remember what we saw so "Ignore" / "Keep my version" is not asked again.
                    t.loaded_len = m.len();
                    t.base_mtime = mtime;
                }
                Err(_) => {
                    if !t.missing_shown {
                        t.missing_shown = true;
                        t.banner = Some(Banner::DiskChanged("The file no longer exists on disk.".into()));
                    }
                }
            }
        }
        for n in notes {
            self.say(n);
        }
    }

    fn poll_follow(&mut self, ctx: &egui::Context) {
        let mut any = false;
        let mut notes: Vec<(String, bool)> = Vec::new(); // (text, is a failure)
        for t in &mut self.tabs {
            if !t.follow || t.loading.is_some() {
                continue;
            }
            any = true;
            let Some(path) = t.path.clone() else { continue };
            if t.dirty() {
                continue;
            }
            let enc = t.view.editor.doc.meta.encoding;
            let len = t.loaded_len;
            let f = t.follower.get_or_insert_with(|| Follower::new(&path, len, enc));
            match f.poll() {
                Ok(Poll::Idle) => {}
                Ok(Poll::Appended(text)) => {
                    let e = &mut t.view.editor;
                    e.append_external(&text);
                    e.move_to(e.len(), false);
                    t.view.follow_caret = true;
                }
                Ok(Poll::Truncated) => {
                    t.follower = None;
                    t.loading = Some(spawn_load(ctx, path, None));
                    notes.push(("File was truncated or rotated: reloading".to_owned(), false));
                }
                Err(err) => {
                    t.follow = false;
                    t.follower = None;
                    notes.push((format!("Follow stopped: {err}"), true));
                }
            }
        }
        for (note, failed) in notes {
            if failed {
                self.fail(note);
            } else {
                self.say(note);
            }
        }
        if any {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    // ---- UI ----

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        self.markdown_shortcuts(ctx);
        let cs = Modifiers::COMMAND | Modifiers::SHIFT;
        let c = Modifiers::COMMAND;
        let mut settings_key = false;
        let mut palette_key = false;
        let mut quick_key = false;
        // Quick Open uses Alt+1..9 for its favourites.
        let quick_open = self.quick.is_some();
        let mut help_key = false;
        let (mut save_as, mut save, mut new, mut open, mut close, mut follow, mut next_mru, mut prev) = (false, false, false, false, false, false, false, false);
        let mut jump: Option<usize> = None;
        let mut wrap = false;
        let (mut reopen, mut shift) = (false, 0);
        // An extra Shift or Alt still matches a shorter shortcut, so the longer one is taken first.
        ctx.input_mut(|i| {
            save_as = i.consume_key(cs, Key::S);
            save = i.consume_key(c, Key::S);
            new = i.consume_key(c, Key::N);
            open = i.consume_key(c, Key::O);
            wrap = i.consume_key(cs, Key::W);
            close = i.consume_key(c, Key::W);
            reopen = i.consume_key(cs, Key::T);
            if i.consume_key(cs, Key::PageUp) {
                shift = -1;
            }
            if i.consume_key(cs, Key::PageDown) {
                shift = 1;
            }
            follow = i.consume_key(cs, Key::F);
            settings_key = i.consume_key(c, Key::Comma);
            palette_key = i.consume_key(cs, Key::P);
            quick_key = i.consume_key(c, Key::P);
            help_key = i.consume_key(Modifiers::NONE, Key::F1);
            // The real Ctrl key on macOS too: the system takes Cmd+Tab.
            let tab = if crate::ui::MAC { Modifiers::CTRL } else { c };
            prev = i.consume_key(tab | Modifiers::SHIFT, Key::Tab);
            next_mru = i.consume_key(tab, Key::Tab);
            let keys = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
            let m = alt_command();
            for (n, k) in keys.iter().enumerate().filter(|_| !quick_open) {
                if i.consume_key(m, *k) {
                    jump = Some(n);
                }
            }
        });
        if help_key {
            let topic = self.help_context();
            self.open_help(topic);
        }
        if palette_key && self.palette.is_none() {
            self.open_palette();
        }
        if quick_key && self.quick.is_none() && self.palette.is_none() {
            self.open_quick(ctx);
        }
        if settings_key {
            self.settings_ui.get_or_insert_with(SettingsUi::default);
        }
        let a = self.active;
        if save_as {
            self.save_tab(a, true, None);
        } else if save {
            self.save_tab(a, false, None);
        }
        if new {
            self.new_untitled();
        }
        if open {
            self.open_dialog(ctx);
        }
        if close {
            self.request_close(a);
        }
        if reopen {
            self.reopen_closed(ctx);
        }
        if shift != 0 {
            self.shift_tab(shift);
        }
        if wrap {
            self.dialog = Some(Dialog::Wrap { text: "80".into(), error: None, fresh: true });
        }
        if follow {
            self.toggle_follow(a);
        }
        if next_mru {
            self.switch_mru();
        }
        if prev {
            self.switch_visual(-1);
        }
        if let Some(n) = jump {
            // Alt+9 is "last tab".
            let idx = if n == 8 { self.tabs.len() - 1 } else { n.min(self.tabs.len() - 1) };
            self.activate(idx);
        }
    }

    /// Insert Date/Time, file name, full path or the encoding name at the caret.
    fn insert_info(&mut self, what: Insert) {
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        let text = match what {
            Insert::DateTime => crate::platform::local_stamp(),
            Insert::Date => crate::platform::local_stamp().chars().take(10).collect(),
            Insert::FileName => t.path.as_deref().map_or_else(|| "Untitled".to_owned(), file_name),
            Insert::FullPath => t.path.as_ref().map_or_else(|| "Untitled".to_owned(), |p| p.display().to_string()),
            Insert::Encoding => t.view.editor.doc.meta.encoding.name().to_lowercase(),
        };
        t.view.editor.insert(&text);
        t.view.follow_caret = true;
    }

    /// Copy Add (Ctrl+E): append the selection to the text already on the clipboard.
    fn copy_add(&mut self, ctx: &egui::Context) {
        let Some(t) = self.tabs.get(self.active) else { return };
        if t.view.editor.sel.is_empty() {
            return;
        }
        let sel = t.view.editor.selected_text();
        let old = arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default();
        let combined = format!("{old}{sel}");
        ctx.copy_text(combined.clone());
        push_clip(&mut self.clip_history, combined);
    }

    /// Ctrl+F, Ctrl+H, F3, Shift+F3, Ctrl+F3, Ctrl+Shift+F3, Ctrl+G.
    /// Bookmark command: 0 toggle at the caret line, 1 next, 2 previous, 3 clear all.
    /// Toggle line comment (`stream` false) or block comment on the selection for the tab's language.
    fn comment_action(&mut self, stream: bool) {
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        let name = t.view.syntax.language().map_or("Plain Text", |i| crate::core::highlight::LANGS[i].name);
        let c = crate::core::highlight::comments(name);
        let done = if stream {
            c.block.is_some_and(|(o, cl)| t.view.editor.toggle_block_comment(o, cl))
        } else {
            c.line.is_some_and(|tok| t.view.editor.toggle_line_comment(tok, c.at_indent))
        };
        if !done {
            let why = if stream && c.block.is_none() || !stream && c.line.is_none() { format!("{name} has no {} comment", if stream { "block" } else { "line" }) } else if stream { "Select the text to comment first".to_owned() } else { "Nothing to comment here".to_owned() };
            self.say(why);
        }
    }

    fn bookmark_action(&mut self, what: u8) {
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        let ed = &mut t.view.editor;
        let line = ed.line_of(ed.sel.head);
        match what {
            0 => ed.toggle_bookmark(line),
            3 => ed.bookmarks.clear(),
            _ => {
                let target = if what == 1 { ed.next_bookmark(line) } else { ed.prev_bookmark(line) };
                match target {
                    Some(l) => {
                        ed.goto_line(l + 1, 1);
                        t.view.follow_caret = true;
                    }
                    None => self.say("No bookmarks"),
                }
            }
        }
    }

    fn handle_search_shortcuts(&mut self, ctx: &egui::Context) {
        let c = Modifiers::COMMAND;
        let (mut find, mut repl, mut next, mut prev, mut sel_next, mut sel_prev, mut goto, mut copy_add, mut modify, mut align) = (false, false, false, false, false, false, false, false, false, false);
        let mut column = false;
        let mut grep_key = false;
        let mut wrap_key = false;
        let (mut fold_key, mut fold_all_key) = (false, false);
        let mut comment_key = false;
        let (mut bm_toggle, mut bm_next, mut bm_prev, mut bm_clear) = (false, false, false, false);
        let (mut enclose, mut tag, mut ins_dt, mut ins_date, mut ins_name, mut ins_path, mut ins_enc) = (false, false, false, false, false, false, false);
        ctx.input_mut(|i| {
            // Longest modifier set first (see handle_shortcuts).
            let ca = c | Modifiers::ALT;
            let mac = crate::ui::MAC;
            grep_key = i.consume_key(c | Modifiers::SHIFT, Key::H);
            fold_all_key = i.consume_key(if mac { ca | Modifiers::SHIFT } else { ca }, Key::F);
            repl = if mac { i.consume_key(ca, Key::F) } else { i.consume_key(c, Key::H) };
            find = i.consume_key(c, Key::F);
            sel_prev = i.consume_key(c | Modifiers::SHIFT, Key::F3);
            sel_next = i.consume_key(c, Key::F3);
            prev = i.consume_key(Modifiers::SHIFT, Key::F3);
            next = i.consume_key(Modifiers::NONE, Key::F3);
            if mac {
                // Cmd+G / Cmd+Shift+G find again, Cmd+L goes to a line.
                prev |= i.consume_key(c | Modifiers::SHIFT, Key::G);
                next |= i.consume_key(c, Key::G);
                goto = i.consume_key(c, Key::L);
            } else {
                goto = i.consume_key(c, Key::G);
            }
            copy_add = i.consume_key(c, Key::E);
            modify = i.consume_key(alt_command(), Key::M);
            align = i.consume_key(alt_command(), Key::J);
            enclose = i.consume_key(alt_command(), Key::Q);
            comment_key = i.consume_key(c, Key::Q) || i.consume_key(c, Key::Slash);
            column = i.consume_key(alt_command(), Key::C);
            wrap_key = i.consume_key(alt_command(), Key::Z);
            fold_key = i.consume_key(c | Modifiers::SHIFT, Key::OpenBracket);
            bm_clear = i.consume_key(c | Modifiers::SHIFT, Key::F2);
            bm_toggle = i.consume_key(c, Key::F2);
            bm_prev = i.consume_key(Modifiers::SHIFT, Key::F2);
            bm_next = i.consume_key(Modifiers::NONE, Key::F2);
            tag = i.consume_key(alt_command(), Key::X);
            ins_date = i.consume_key(c | Modifiers::SHIFT, Key::F5);
            ins_dt = i.consume_key(c, Key::F5);
            ins_path = i.consume_key(c | Modifiers::SHIFT, Key::F9);
            ins_name = i.consume_key(c, Key::F9);
            ins_enc = i.consume_key(c, Key::F8);
        });
        if copy_add {
            self.copy_add(ctx);
        }
        if grep_key {
            self.open_grep(false);
        }
        if modify {
            self.dialog = Some(Dialog::ModifyLines { prefix: String::new(), append: String::new(), fresh: true });
        }
        if align {
            self.dialog = Some(Dialog::Align { mode: AlignMode::Left });
        }
        if column {
            let on = self.tabs.get(self.active).is_some_and(|t| t.view.column_mode);
            self.set_column_mode(self.active, !on);
        }
        if let Some(t) = self.tabs.get_mut(self.active) {
            if fold_key {
                t.view.toggle_fold_at_caret();
            }
            if fold_all_key {
                t.view.toggle_all_folds();
            }
        }
        if comment_key {
            self.comment_action(false);
        }
        if wrap_key {
            self.settings.word_wrap = !self.settings.word_wrap;
        }
        if bm_toggle || bm_next || bm_prev || bm_clear {
            self.bookmark_action(if bm_toggle { 0 } else if bm_next { 1 } else if bm_prev { 2 } else { 3 });
        }
        if enclose {
            self.dialog = Some(Dialog::EncloseWith { before: String::new(), after: String::new(), fresh: true });
        }
        if tag {
            self.dialog = Some(Dialog::InsertTag { text: String::new(), fresh: true });
        }
        for (hit, what) in [(ins_dt, Insert::DateTime), (ins_date, Insert::Date), (ins_name, Insert::FileName), (ins_path, Insert::FullPath), (ins_enc, Insert::Encoding)] {
            if hit {
                self.insert_info(what);
            }
        }
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        if find {
            self.find.open_panel(&t.view, false);
        }
        if repl {
            self.find.open_panel(&t.view, true);
        }
        if next {
            self.find.find_again(&mut t.view, true);
        }
        if prev {
            self.find.find_again(&mut t.view, false);
        }
        if sel_next {
            self.find.find_selection(&mut t.view, true);
        }
        if sel_prev {
            self.find.find_selection(&mut t.view, false);
        }
        if goto {
            self.dialog = Some(Dialog::GotoLine { text: String::new(), error: None, fresh: true });
        }
    }

    /// Ctrl+Plus / Ctrl+= / Ctrl+Minus, Ctrl+0, Ctrl+mouse wheel (and touchpad pinch).
    fn handle_zoom(&mut self, ctx: &egui::Context) {
        let c = Modifiers::COMMAND;
        let (mut inc, mut dec, mut reset, mut factor) = (false, false, false, 1.0f32);
        ctx.input_mut(|i| {
            inc = i.consume_key(c, Key::Plus) || i.consume_key(c, Key::Equals) || i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Equals);
            dec = i.consume_key(c, Key::Minus);
            reset = i.consume_key(c, Key::Num0);
            factor = i.zoom_delta();
        });
        if inc {
            self.zoom = zoom::zoom_in(self.zoom);
        }
        if dec {
            self.zoom = zoom::zoom_out(self.zoom);
        }
        if reset {
            self.zoom = zoom::DEFAULT;
        }
        if (factor - 1.0).abs() > f32::EPSILON {
            self.zoom = zoom::scaled(self.zoom, factor);
        }
    }

    fn toggle_follow(&mut self, i: usize) {
        if let Some(t) = self.tabs.get_mut(i) {
            t.follow = !t.follow;
            t.follower = None;
            if t.follow {
                // Follow and column mode never combine.
                t.view.column_mode = false;
                t.view.editor.column_clear();
            }
        }
    }

    /// Switch column mode for tab `i`; it turns Follow off.
    fn set_column_mode(&mut self, i: usize, on: bool) {
        let follow = self.tabs.get(i).is_some_and(|t| t.follow);
        if on && follow {
            self.toggle_follow(i);
        }
        if let Some(t) = self.tabs.get_mut(i) {
            t.view.column_mode = on;
            if !on {
                t.view.editor.column_clear();
            }
            t.view.want_focus = true;
        }
    }

    fn open_dialog(&mut self, ctx: &egui::Context) {
        if let Some(files) = rfd::FileDialog::new().pick_files() {
            self.open_paths(ctx, files);
        }
    }

    fn reload_as(&mut self, ctx: &egui::Context, i: usize, enc: &'static Encoding) {
        let Some(t) = self.tabs.get_mut(i) else { return };
        let Some(path) = t.path.clone() else {
            self.say("Reload as encoding needs a saved file");
            return;
        };
        if t.dirty() {
            self.say("Save or close your changes before reloading with another encoding");
            return;
        }
        t.loading = Some(spawn_load(ctx, path, Some(enc)));
    }

    /// What the menus need to know to enable only the entries that can run.
    /// File types with an outline tree.
    pub(super) fn has_outline(&self) -> bool {
        self.active_is_json() || self.active_is_yaml() || self.active_is_xml() || self.active_is_sql()
    }

    pub(super) fn menu_state(&self) -> MenuState {
        let Some(t) = self.tabs.get(self.active) else { return MenuState::default() };
        let e = &t.view.editor;
        MenuState { sel: !e.sel.is_empty(), column: t.view.column_mode || e.column.is_some(), undo: e.can_undo(), redo: e.can_redo(), tabs: self.tabs.len(), doc: !e.is_empty() }
    }

    /// The tools that work on the selection or the whole text can run: there is text, no column box.
    pub(super) fn tools_ok(&self) -> bool {
        let m = self.menu_state();
        !m.column && (m.doc || m.sel)
    }

    fn menu_bar(&mut self, ctx: &egui::Context) {
        let bar = egui::TopBottomPanel::top("menu").frame(menu_frame(ctx)).show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                // Roomier menu titles (like the Windows menus); "File" lines up with the first tab's name.
                ui.spacing_mut().button_padding.x = MENU_PAD;
                // Too narrow for all menus side by side: they collapse into one hamburger menu.
                let narrow = ctx.screen_rect().width() < self.menu_need + 24.0;
                if narrow {
                    ui.menu_button("\u{2630}", |ui| {
                        ui.spacing_mut().button_padding.x = MENU_ENTRY_PAD;
                        self.menus(ui, ctx)
                    }).response.on_hover_text("Menu");
                } else {
                    let x0 = ui.cursor().left();
                    self.menus(ui, ctx);
                    self.menu_need = ui.cursor().left() - x0;
                }
            });
        });
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("menu_bottom"), bar.response.rect.bottom()));
    }

    /// The top-level menus (side by side in the bar, or nested inside the hamburger menu).
    fn menus(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let ms = self.menu_state();
        let a = self.active;
                top_menu(ui, "File", |ui| {
                    ui.set_min_width(230.0);
                    if ui.add(mi("New", "Ctrl+N")).clicked() {
                        self.new_untitled();
                        ui.close_menu();
                    }
                    if ui.add(mi("Open…", "Ctrl+O")).clicked() {
                        ui.close_menu();
                        self.open_dialog(ctx);
                    }
                    if ui.add(mi("Search and Open…", "Ctrl+P")).clicked() {
                        ui.close_menu();
                        self.open_quick(ctx);
                    }
                    submenu(ui, "Open Recent", |ui| self.recent_menu(ui, ctx));
                    if ui.add(mi("Reopen Closed Tab", "Ctrl+Shift+T")).clicked() {
                        ui.close_menu();
                        self.reopen_closed(ui.ctx());
                    }
                    submenu(ui, "Reload as", |ui| {
                        for (label, name, _) in ENCODINGS {
                            if ui.button(*label).clicked() {
                                ui.close_menu();
                                if let Some(e) = Encoding::for_label(name.as_bytes()) {
                                    self.reload_as(ctx, a, e);
                                }
                            }
                        }
                    });
                    if ui.add(mi("Import Spreadsheet\u{2026}", "")).clicked() {
                        ui.close_menu();
                        self.csv_action(csvview::Csv::ExcelIn, ctx);
                    }
                    if ui.add_enabled(self.active_is_csv(), mi("Export Spreadsheet\u{2026}", "")).on_disabled_hover_text("Only for CSV and TSV files").clicked() {
                        ui.close_menu();
                        self.csv_action(csvview::Csv::ExcelOut, ctx);
                    }
                    submenu(ui, "Save with encoding", |ui| {
                        for (label, name, bom) in ENCODINGS {
                            if ui.button(*label).clicked() {
                                ui.close_menu();
                                if let Some(e) = Encoding::for_label(name.as_bytes()) {
                                    self.save_tab(a, false, Some((e, *bom)));
                                }
                            }
                        }
                    });
                    if ui.add(mi("Save", "Ctrl+S")).clicked() {
                        ui.close_menu();
                        self.save_tab(a, false, None);
                    }
                    if ui.add(mi("Save As…", "Ctrl+Shift+S")).clicked() {
                        ui.close_menu();
                        self.save_tab(a, true, None);
                    }
                    if ui.add(mi("Close Tab", "Ctrl+W")).clicked() {
                        ui.close_menu();
                        self.request_close(a);
                    }
                    ui.separator();
                    if ui.add(mi("Settings…", "Ctrl+,")).clicked() {
                        ui.close_menu();
                        self.settings_ui = Some(SettingsUi::default());
                    }
                    if ui.button("Clear hot-exit backups").clicked() {
                        ui.close_menu();
                        self.clear_backups();
                        self.session_dirty = true;
                        self.say("Backups cleared (they are written again for unsaved tabs)");
                        for t in &mut self.tabs {
                            t.backed_rev = 0;
                        }
                    }
                    ui.separator();
                    if ui.button("About txtkit…").clicked() {
                        ui.close_menu();
                        self.open_about();
                    }
                    if ui.button("Exit").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                top_menu(ui, "Edit", |ui| {
                    ui.set_min_width(230.0);
                    let a = self.active;
                    let Some(t) = self.tabs.get_mut(a) else { return };
                    let ed = &mut t.view.editor;
                    if ui.add_enabled(ms.undo, mi("Undo", "Ctrl+Z")).clicked() {
                        ed.undo();
                        ui.close_menu();
                    }
                    if ui.add_enabled(ms.redo, mi("Redo", "Ctrl+Y")).clicked() {
                        ed.redo();
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.add(mi("Find…", "Ctrl+F")).clicked() {
                        self.find.open_panel(&t.view, false);
                        ui.close_menu();
                    }
                    if ui.add(mi("Replace…", "Ctrl+H")).clicked() {
                        self.find.open_panel(&t.view, true);
                        ui.close_menu();
                    }
                    if ui.add(mi("Find in Files…", "Ctrl+Shift+H")).clicked() {
                        self.grep.want = Some(false); // the menu holds the tab; the panel opens in this frame
                        ui.close_menu();
                    }
                    if ui.add(mi("Find Next", "F3")).clicked() {
                        self.find.find_again(&mut t.view, true);
                        ui.close_menu();
                    }
                    if ui.add(mi("Find Previous", "Shift+F3")).clicked() {
                        self.find.find_again(&mut t.view, false);
                        ui.close_menu();
                    }
                    if ui.add_enabled(ms.sel && !ms.column, mi("Find Selection", "Ctrl+F3")).clicked() {
                        self.find.find_selection(&mut t.view, true);
                        ui.close_menu();
                    }
                    if ui.add(mi("Go to Line…", "Ctrl+G")).clicked() {
                        self.dialog = Some(Dialog::GotoLine { text: String::new(), error: None, fresh: true });
                        ui.close_menu();
                    }
                    ui.separator();
                    let ed = &mut t.view.editor;
                    if ui.add_enabled(!ms.column, mi("Paste as Plain Text", "Ctrl+Shift+V")).on_hover_text(crate::ui::keys("Ctrl+Shift+V pastes the clipboard as unformatted text")).clicked() {
                        match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                            Ok(text) => ed.insert(&crate::core::eol::convert(&text, ed.doc.meta.eol)),
                            Err(e) => crate::applog::warn(&format!("paste failed: {e}")),
                        }
                        ui.close_menu();
                    }
                    ui.add_enabled_ui(!self.clip_history.is_empty(), |ui| {
                        submenu(ui, "Paste from History", |ui| {
                            ui.set_min_width(260.0);
                            let mut pick = None;
                            for (i, h) in self.clip_history.iter().enumerate() {
                                let one: String = h.chars().map(|c| if c.is_control() { ' ' } else { c }).take(48).collect();
                                if ui.button(one).clicked() {
                                    pick = Some(i);
                                    ui.close_menu();
                                }
                            }
                            if let Some(i) = pick {
                                let text = self.clip_history[i].clone();
                                let ed = &mut self.tabs[a].view.editor;
                                ed.insert(&crate::core::eol::convert(&text, ed.doc.meta.eol));
                            }
                        });
                    });
                    if ui.add_enabled(ms.sel, mi("Copy Add", "Ctrl+E")).on_hover_text("Append the selection to the clipboard").clicked() {
                        self.copy_add(ctx);
                        ui.close_menu();
                    }
                    if ui.add(mi("Clear Clipboard", "")).clicked() {
                        self.clip_history.clear();
                        if let Err(e) = arboard::Clipboard::new().and_then(|mut c| c.clear()) {
                            crate::applog::warn(&format!("clear clipboard failed: {e}"));
                        }
                        ui.close_menu();
                    }
                    ui.separator();
                    submenu(ui, "Insert", |ui| {
                        for (label, key, what) in [
                            ("Date and Time", "Ctrl+F5", Insert::DateTime),
                            ("Date", "Ctrl+Shift+F5", Insert::Date),
                            ("File Name", "Ctrl+F9", Insert::FileName),
                            ("Full Path", "Ctrl+Shift+F9", Insert::FullPath),
                            ("Encoding Name", "Ctrl+F8", Insert::Encoding),
                        ] {
                            if ui.add(mi(label, key)).clicked() {
                                self.insert_info(what);
                                ui.close_menu();
                            }
                        }
                    });
                    let ed = &mut self.tabs[a].view.editor;
                    if ui.add(mi("Select All", "Ctrl+A")).clicked() {
                        ed.select_all();
                        ui.close_menu();
                    }
                    if ui.add_enabled(ms.sel || ms.column, mi("Unselect", "Esc")).clicked() {
                        ed.unselect();
                        ui.close_menu();
                    }
                });
                top_menu(ui, "Lines", |ui| {
                    ui.set_min_width(230.0);
                    let a = self.active;
                    let Some(t) = self.tabs.get_mut(a) else { return };
                    let ed = &mut t.view.editor;
                    if ui.add_enabled(!ms.column, mi("Duplicate Line", "Ctrl+D")).clicked() {
                        ed.duplicate_line();
                        ui.close_menu();
                    }
                    if ui.add_enabled(!ms.column, mi("Delete Line", "Ctrl+Shift+D")).clicked() {
                        ed.delete_line();
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.add_enabled(!ms.column, mi("Move Line Up", "Ctrl+Shift+Up")).clicked() {
                        ed.move_lines(true);
                        ui.close_menu();
                    }
                    if ui.add_enabled(!ms.column, mi("Move Line Down", "Ctrl+Shift+Down")).clicked() {
                        ed.move_lines(false);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.add_enabled(!ms.column, mi("Indent", "Tab")).clicked() {
                        ed.indent_lines(false);
                        ui.close_menu();
                    }
                    if ui.add_enabled(!ms.column, mi("Unindent", "Shift+Tab")).clicked() {
                        ed.indent_lines(true);
                        ui.close_menu();
                    }
                    if ui.add_enabled(!ms.column, mi("Join Lines", "Ctrl+J")).clicked() {
                        ed.join_lines();
                        ui.close_menu();
                    }
                });
                top_menu(ui, "Bookmarks", |ui| {
                    ui.set_min_width(230.0);
                    let n = self.tabs.get(self.active).map_or(0, |t| t.view.editor.bookmarks.len());
                    let mut act = None;
                    if ui.add(mi("Toggle Bookmark", "Ctrl+F2")).clicked() {
                        act = Some(0);
                    }
                    ui.add_enabled_ui(n > 0, |ui| {
                        if ui.add(mi("Next Bookmark", "F2")).clicked() {
                            act = Some(1);
                        }
                        if ui.add(mi("Previous Bookmark", "Shift+F2")).clicked() {
                            act = Some(2);
                        }
                        if ui.add(mi("Clear All Bookmarks", "Ctrl+Shift+F2")).clicked() {
                            act = Some(3);
                        }
                    });
                    if let Some(a) = act {
                        ui.close_menu();
                        self.bookmark_action(a);
                    }
                });
                top_menu(ui, "Manipulation", |ui| {
                    ui.set_min_width(230.0);
                    let a = self.active;
                    if self.tabs.get(a).is_none() {
                        return;
                    }
                    submenu(ui, "This File", |ui| self.file_menu_entries(ui, ctx));
                    submenu(ui, "Convert line endings", |ui| {
                        for eol in [Eol::CrLf, Eol::Lf, Eol::Cr] {
                            if ui.button(eol.label()).clicked() {
                                ui.close_menu();
                                if let Some(t) = self.tabs.get_mut(a) {
                                    t.view.editor.convert_eol(eol);
                                }
                            }
                        }
                    });
                    ui.separator();
                    let ed = &mut self.tabs[a].view.editor;
                    if ui.add_enabled(ms.sel && !ms.column, mi("Uppercase", "Ctrl+Shift+U")).clicked() {
                        ed.convert_case(true);
                        ui.close_menu();
                    }
                    if ui.add_enabled(ms.sel && !ms.column, mi("Lowercase", "Ctrl+U")).clicked() {
                        ed.convert_case(false);
                        ui.close_menu();
                    }
                    submenu(ui, "Convert", |ui| {
                        use crate::core::textops::TextOp;
                        let ed = &mut self.tabs[a].view.editor;
                        for (label, op) in [
                            ("Invert Case", TextOp::InvertCase),
                            ("Title Case", TextOp::TitleCase),
                            ("Sentence Case", TextOp::SentenceCase),
                            ("URL Encode", TextOp::UrlEncode),
                            ("URL Decode", TextOp::UrlDecode),
                            ("Escape C Characters", TextOp::EscapeC),
                            ("Unescape C Characters", TextOp::UnescapeC),
                            ("Characters to Hex", TextOp::CharToHex),
                            ("Hex to Characters", TextOp::HexToChar),
                            ("Increase Number", TextOp::IncreaseNumber),
                            ("Decrease Number", TextOp::DecreaseNumber),
                        ] {
                            if ui.button(label).clicked() {
                                ed.text_op(op);
                                ui.close_menu();
                            }
                        }
                    });
                    submenu(ui, "Clean Up Text", |ui| self.clean_menu(ui));
                    submenu(ui, "Split, Filter and Count Lines", |ui| self.line_menu(ui));
                    submenu(ui, "Encode and Convert", |ui| self.convert_menu(ui));
                    ui.separator();
                    if ui.add_enabled(!ms.column, mi("Toggle Line Comment", "Ctrl+/")).clicked() {
                        ui.close_menu();
                        self.comment_action(false);
                    }
                    if ui.add_enabled(!ms.column, mi("Toggle Block Comment", "")).clicked() {
                        ui.close_menu();
                        self.comment_action(true);
                    }
                    ui.separator();
                    submenu(ui, "Enclose Selection", |ui| {
                        let ed = &mut self.tabs[a].view.editor;
                        for (before, after) in [("\"", "\""), ("'", "'"), ("(", ")"), ("[", "]"), ("{", "}"), ("<", ">"), ("`", "`"), ("<b>", "</b>"), ("<i>", "</i>")] {
                            if ui.button(format!("{before} … {after}")).clicked() {
                                ed.enclose_selection(before, after);
                                ui.close_menu();
                            }
                        }
                    });
                    if ui.add_enabled(ms.sel && !ms.column, mi("Enclose Selection With…", "Alt+Q")).clicked() {
                        self.dialog = Some(Dialog::EncloseWith { before: String::new(), after: String::new(), fresh: true });
                        ui.close_menu();
                    }
                    if ui.add_enabled(!ms.column, mi("Insert Tag…", "Alt+X")).clicked() {
                        self.dialog = Some(Dialog::InsertTag { text: String::new(), fresh: true });
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.add_enabled(!ms.column, mi("Complete Word", "Ctrl+Enter")).clicked() {
                        self.tabs[a].view.start_completion();
                        ui.close_menu();
                    }
                });
                top_menu(ui, "Formatting", |ui| {
                    use crate::core::textops::LineOp;
                    ui.set_min_width(230.0);
                    let a = self.active;
                    if self.tabs.get(a).is_none() {
                        return;
                    }
                    if ui.add_enabled(!ms.column, mi("Modify Lines…", "Alt+M")).clicked() {
                        self.dialog = Some(Dialog::ModifyLines { prefix: String::new(), append: String::new(), fresh: true });
                        ui.close_menu();
                    }
                    if ui.add_enabled(!ms.column, mi("Align Lines…", "Alt+J")).clicked() {
                        self.dialog = Some(Dialog::Align { mode: AlignMode::Left });
                        ui.close_menu();
                    }
                    if ui.add_enabled(!ms.column, mi("Wrap to Column…", "Ctrl+Shift+W")).clicked() {
                        self.dialog = Some(Dialog::Wrap { text: "80".into(), error: None, fresh: true });
                        ui.close_menu();
                    }
                    ui.separator();
                    let ed = &mut self.tabs[a].view.editor;
                    for (label, op) in [
                        ("Trim Trailing Whitespace", None),
                        ("Compress Whitespace", Some(LineOp::CompressWhitespace)),
                        ("Remove Blank Lines", Some(LineOp::RemoveBlankLines)),
                        ("Merge Blank Lines", Some(LineOp::MergeBlankLines)),
                        ("Strip First Character", Some(LineOp::StripFirstChar)),
                        ("Strip Last Character", Some(LineOp::StripLastChar)),
                        ("Pad With Spaces", Some(LineOp::PadWithSpaces)),
                        ("Tabify Indentation", Some(LineOp::Tabify)),
                        ("Untabify", Some(LineOp::Untabify)),
                    ] {
                        if ui.button(label).clicked() {
                            match op {
                                Some(op) => ed.line_op(op),
                                None => ed.trim_trailing(),
                            }
                            ui.close_menu();
                        }
                    }
                });
                top_menu(ui, "Sort", |ui| {
                    use crate::core::textops::LineOp;
                    ui.set_min_width(230.0);
                    let a = self.active;
                    let Some(t) = self.tabs.get_mut(a) else { return };
                    // Whole document when nothing is selected, else the selected lines.
                    // Not available with a column box (column mode).
                    let usable = !t.view.column_mode && t.view.editor.column.is_none();
                    let ed = &mut t.view.editor;
                    ui.add_enabled_ui(usable, |ui| {
                        if ui.add_enabled(!ms.column, mi("Sort Lines Ascending", "")).clicked() {
                            ed.sort_lines(false, true);
                            ui.close_menu();
                        }
                        if ui.add_enabled(!ms.column, mi("Sort Lines Descending", "")).clicked() {
                            ed.sort_lines(true, true);
                            ui.close_menu();
                        }
                        if ui.add_enabled(!ms.column, mi("Sort Lines Natural", "")).clicked() {
                            ed.line_op(LineOp::SortNatural);
                            ui.close_menu();
                        }
                        if ui.add_enabled(!ms.column, mi("Sort Lines Natural Descending", "")).clicked() {
                            ed.line_op(LineOp::SortNaturalDesc);
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.add_enabled(!ms.column, mi("Remove Duplicate Lines", "")).clicked() {
                            ed.line_op(LineOp::RemoveDuplicates);
                            ui.close_menu();
                        }
                    });
                    ui.label(egui::RichText::new("Selected lines, or all lines if nothing is selected").weak().small());
                });
                top_menu(ui, "Column", |ui| {
                    ui.set_min_width(230.0);
                    let a = self.active;
                    if self.tabs.get(a).is_none() {
                        return;
                    }
                    let mut on = self.tabs[a].view.column_mode;
                    if check_item(ui, &mut on, "Column mode", "Alt+C").changed() {
                        self.set_column_mode(a, on);
                    }
                    ui.label(egui::RichText::new(crate::ui::keys("Alt+drag or Alt+Shift+arrows")).weak().small());
                    ui.separator();
                    let has_box = self.tabs[a].view.editor.column.is_some();
                    ui.add_enabled_ui(has_box, |ui| {
                        let ed = &mut self.tabs[a].view.editor;
                        if ui.add(mi("Copy", "Ctrl+C")).clicked() {
                            let t = ed.column_selected_text();
                            ui.ctx().copy_text(t.clone());
                            push_clip(&mut self.clip_history, t);
                            ui.close_menu();
                        }
                        if ui.add(mi("Cut", "Ctrl+X")).clicked() {
                            let t = ed.column_selected_text();
                            ui.ctx().copy_text(t.clone());
                            push_clip(&mut self.clip_history, t);
                            ed.column_delete();
                            ui.close_menu();
                        }
                        if ui.add(mi("Paste Into Every Row", "Ctrl+V")).clicked() {
                            if let Ok(text) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                                let text = crate::core::eol::convert(&text, ed.doc.meta.eol);
                                ed.column_paste(&text);
                            }
                            ui.close_menu();
                        }
                        if ui.add(mi("Delete", "Del")).clicked() {
                            ed.column_delete();
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.add(mi("Number Rows", "")).clicked() {
                            ed.column_number_rows();
                            ui.close_menu();
                        }
                        if ui.add(mi("Uppercase", "Ctrl+Shift+U")).clicked() {
                            ed.column_map(&|t| t.to_uppercase());
                            ui.close_menu();
                        }
                        if ui.add(mi("Lowercase", "Ctrl+U")).clicked() {
                            ed.column_map(&|t| t.to_lowercase());
                            ui.close_menu();
                        }
                        if ui.add(mi("Indent", "Tab")).clicked() {
                            ed.column_insert("\t");
                            ui.close_menu();
                        }
                    });
                });
                // Tool menus follow the language of the tab.
                if self.active_is_markdown() {
                    submenu(ui, "Markdown", |ui| self.markdown_menu(ui));
                }
                if self.active_is_sql() {
                    submenu(ui, "SQL", |ui| self.sql_menu(ui));
                }
                if self.active_is_json() {
                    submenu(ui, "JSON", |ui| self.json_menu(ui));
                }
                if self.active_is_csv() {
                    submenu(ui, "CSV", |ui| self.csv_menu(ui));
                }
                if self.active_is_xml() {
                    submenu(ui, "XML", |ui| self.xml_menu(ui));
                }
                if self.active_is_yaml() {
                    submenu(ui, "YAML", |ui| self.yaml_menu(ui));
                }
                top_menu(ui, "Language", |ui| {
                    use crate::core::highlight::LANGS;
                    ui.set_min_width(200.0);
                    let a = self.active;
                    let Some(t) = self.tabs.get_mut(a) else { return };
                    let cur = t.view.syntax.language();
                    let auto = !t.view.lang_manual;
                    if ui.add(egui::Button::new("Auto-detect").selected(auto)).clicked() {
                        t.view.lang_manual = false;
                        ui.close_menu();
                    }
                    ui.separator();
                    // In this order; the data formats follow Markdown.
                    const COMMON: [&str; 14] = ["Plain Text", "Log File", "Markdown", "CSV / TSV", "SQL", "HTML", "CSS", "JavaScript", "TypeScript", "JSON", "XML", "YAML", "Python", "Shell"];
                    let mut pick = |ui: &mut egui::Ui, i: usize| {
                        let l = &LANGS[i];
                        let on = !auto && cur == Some(i);
                        if ui.add(egui::Button::new(l.name).selected(on)).clicked() {
                            t.view.lang_manual = true;
                            t.view.syntax.set_language(if l.name == "Plain Text" { None } else { Some(i) });
                            ui.close_menu();
                        }
                    };
                    for i in COMMON.iter().filter_map(|n| LANGS.iter().position(|l| l.name == *n)) {
                        pick(ui, i);
                    }
                    ui.separator();
                    submenu(ui, "More languages", |ui| {
                        for i in (0..LANGS.len()).filter(|&i| !COMMON.contains(&LANGS[i].name)) {
                            pick(ui, i);
                        }
                    });
                });
                top_menu(ui, "View", |ui| {
                    ui.set_min_width(230.0);
                    submenu(ui, "Zoom", |ui| {
                        if ui.add(mi("Zoom In", "Ctrl++")).clicked() {
                            self.zoom = zoom::zoom_in(self.zoom);
                        }
                        if ui.add(mi("Zoom Out", "Ctrl+-")).clicked() {
                            self.zoom = zoom::zoom_out(self.zoom);
                        }
                        if ui.add(mi("Restore Default Zoom", "Ctrl+0")).clicked() {
                            self.zoom = zoom::DEFAULT;
                            ui.close_menu();
                        }
                    });
                    ui.separator();
                    submenu(ui, "Theme", |ui| {
                        let mut pick: Option<String> = None;
                        let mut item = |ui: &mut egui::Ui, key: &str, label: &str, cur: &str| {
                            if ui.add(egui::Button::new(label).selected(cur == key)).clicked() {
                                pick = Some(key.to_owned());
                                ui.close_menu();
                            }
                        };
                        let cur = self.settings.theme.clone();
                        item(ui, "system", "System", &cur);
                        item(ui, "light", "Light", &cur);
                        item(ui, "dark", "Dark", &cur);
                        if !self.user_themes.is_empty() {
                            ui.separator();
                        }
                        for t in &self.user_themes {
                            item(ui, &t.name, &t.name, &cur);
                        }
                        if let Some(p) = pick {
                            self.settings.theme = p;
                        }
                    });
                    check_item(ui, &mut self.settings.word_wrap, "Word wrap", "Alt+Z");
                    ui.checkbox(&mut self.settings.folding, "Folding");
                    ui.add_enabled_ui(self.settings.folding, |ui| {
                        let a = self.active;
                        if ui.add(mi("Toggle Fold", "Ctrl+Shift+[")).clicked() {
                            ui.close_menu();
                            if let Some(t) = self.tabs.get_mut(a) {
                                t.view.toggle_fold_at_caret();
                            }
                        }
                        if ui.add(mi("Toggle All Folds", "Ctrl+Alt+F")).clicked() {
                            ui.close_menu();
                            if let Some(t) = self.tabs.get_mut(a) {
                                t.view.toggle_all_folds();
                            }
                        }
                        if ui.add(mi("Expand All Folds", "")).clicked() {
                            ui.close_menu();
                            if let Some(t) = self.tabs.get_mut(a) {
                                t.view.expand_all_folds();
                            }
                        }
                    });
                    ui.checkbox(&mut self.settings.highlight_syntax, "Syntax highlighting");
                    submenu(ui, "Show", |ui| {
                        ui.checkbox(&mut self.settings.indent_guides, "Indent guides");
                        ui.checkbox(&mut self.settings.match_braces, "Matching brackets");
                        ui.checkbox(&mut self.settings.show_whitespace, "Whitespace and tabs");
                        ui.checkbox(&mut self.settings.show_eol, "Line breaks (CR, LF, CRLF)");
                        ui.checkbox(&mut self.settings.highlight_current_line, "Highlight current line");
                        ui.checkbox(&mut self.settings.mark_occurrences, "Mark occurrences");
                        let mut on = self.settings.long_line_column > 0;
                        if ui.checkbox(&mut on, "Long line marker (column 80)").changed() {
                            self.settings.long_line_column = if on { 80 } else { 0 };
                        }
                    });
                    let mut numbers = self.line_numbers;
                    if ui.checkbox(&mut numbers, "Line numbers").changed() {
                        self.line_numbers = numbers;
                    }
                    let mut follow = self.tabs.get(a).is_some_and(|t| t.follow);
                    if check_item(ui, &mut follow, "Follow file", "Ctrl+Shift+F").clicked() {
                        self.toggle_follow(a);
                    }
                    if ui.add(mi("Next tab (most recently used)", "Ctrl+Tab")).clicked() {
                        ui.close_menu();
                        self.switch_mru();
                    }
                    if ui.add(mi("Previous tab", "Ctrl+Shift+Tab")).clicked() {
                        ui.close_menu();
                        self.switch_visual(-1);
                    }
                    if ui.add(mi("Pin or Unpin Tab", "")).clicked() {
                        ui.close_menu();
                        self.toggle_pin(self.active);
                    }
                    if ui.add(mi("Move Tab Left", "Ctrl+Shift+PageUp")).clicked() {
                        ui.close_menu();
                        self.shift_tab(-1);
                    }
                    if ui.add(mi("Move Tab Right", "Ctrl+Shift+PageDown")).clicked() {
                        ui.close_menu();
                        self.shift_tab(1);
                    }
                });
                top_menu(ui, "Help", |ui| {
                    if ui.add(mi("Help", "F1")).clicked() {
                        ui.close_menu();
                        let topic = self.help_context();
                        self.open_help(topic);
                    }
                    if ui.add(mi("Keyboard Shortcuts", "")).clicked() {
                        ui.close_menu();
                        self.open_shortcuts();
                    }
                    if ui.add(mi("User Manual Online", "")).clicked() {
                        ui.close_menu();
                        ui.ctx().open_url(egui::OpenUrl::new_tab(crate::core::help::ONLINE));
                    }
                    if ui.add(mi("Command Palette…", "Ctrl+Shift+P")).clicked() {
                        ui.close_menu();
                        self.open_palette();
                    }
                });
    }

    /// Save, Undo, Redo, Column, Follow, Find buttons; `ui` lays out right to left.
    fn action_buttons(&mut self, ui: &mut egui::Ui) {
        let a = self.active;
            let Some(t) = self.tabs.get(a) else { return };
            let (can_undo, can_redo, follow, dirty) = (t.view.editor.can_undo(), t.view.editor.can_redo(), t.follow, t.view.editor.is_dirty());
            if icon_button(ui, '\u{E756}', "Command palette (Ctrl+Shift+P)", true, false) {
                self.open_palette();
            }
            if icon_button(ui, '\u{E721}', "Find (Ctrl+F)", true, false) {
                let t = &mut self.tabs[a];
                self.find.open_panel(&t.view, false);
            }
            if icon_button(ui, '\u{E81C}', "Follow file (Ctrl+Shift+F)", true, follow) {
                self.toggle_follow(a);
            }
            let column = self.tabs[a].view.column_mode;
            if icon_button(ui, '\u{E8A1}', "Column mode (Alt+C)", true, column) {
                self.set_column_mode(a, !column);
            }
            let outline = self.has_outline();
            if let Some((count, at)) = self.check_state() {
                if check_light(ui, count) {
                    match at {
                        Some(at) => self.go_to_char(at),
                        None => self.say("No problems found"),
                    }
                }
            }
            if icon_button(ui, '\u{E8FD}', "Format document", self.file_enabled(topbar::FileCmd::Format), false) {
                let ctx = ui.ctx().clone();
                self.file_action(topbar::FileCmd::Format, &ctx);
            }
            let (tree, wrap, ws, eol, nums) = (self.json_outline.is_some(), self.settings.word_wrap, self.settings.show_whitespace, self.settings.show_eol, self.line_numbers);
            let state = |on: bool| if on { "on" } else { "off" };
            if view_toggle(ui, 'e', &format!("Show line endings ({})", state(eol)), eol) {
                self.settings.show_eol = !eol;
            }
            if view_toggle(ui, 's', &format!("Show whitespace and tabs ({})", state(ws)), ws) {
                self.settings.show_whitespace = !ws;
            }
            if view_toggle(ui, 'w', &format!("Word wrap ({}, Alt+Z)", state(wrap)), wrap) {
                self.settings.word_wrap = !wrap;
            }
            if view_toggle(ui, 'n', &format!("Line numbers ({})", state(nums)), nums) {
                self.line_numbers = !nums;
            }
            if outline && view_toggle(ui, 't', &format!("Tree view ({})", state(tree)), tree) {
                self.toggle_json_outline();
            }
            if icon_button(ui, '\u{E7A6}', "Redo (Ctrl+Y)", can_redo, false) {
                self.tabs[a].view.editor.redo();
            }
            if icon_button(ui, '\u{E7A7}', "Undo (Ctrl+Z)", can_undo, false) {
                self.tabs[a].view.editor.undo();
            }
            if icon_button(ui, '\u{E74E}', "Save (Ctrl+S)", dirty || self.tabs[a].path.is_none(), false) {
                self.save_tab(a, false, None);
            }
    }

    fn tab_strip(&mut self, ctx: &egui::Context) {
        // Labels, with the folder added when two tabs share a file name.
        let names: Vec<String> = self.tabs.iter().map(Tab::name).collect();
        let labels: Vec<String> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let dup = names.iter().enumerate().any(|(j, n)| j != i && *n == names[i]);
                let mut s = names[i].clone();
                if dup {
                    if let Some(dir) = t.path.as_deref().and_then(Path::parent).and_then(Path::file_name) {
                        s = format!("{s} - {}", dir.to_string_lossy());
                    }
                }
                if t.dirty() {
                    s.push_str(" ●");
                }
                s
            })
            .collect();
        let mut activate = None;
        let mut close: Vec<usize> = Vec::new();
        let mut close_others = None;
        let mut close_right = None;
        let mut new_tab = false;
        let mut pin = None;
        let mut dropped = None;
        let pinned_count = self.pinned_count();
        let overflow = self.tabs_overflow;
        egui::TopBottomPanel::top("tabs").frame(tab_frame(ctx)).show(ctx, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // The action buttons keep their space; the tabs scroll in what is left.
                self.action_buttons(ui);
                let mut list_width = 0.0;
                if overflow {
                    let list = ui.menu_button("⏷", |ui| {
                        egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                            for (i, label) in labels.iter().enumerate() {
                                if ui.selectable_label(i == self.active, label).clicked() {
                                    activate = Some(i);
                                    ui.close_menu();
                                }
                            }
                        });
                    });
                    list_width = list.response.rect.width() + ui.spacing().item_spacing.x;
                    list.response.on_hover_text("All tabs");
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let strip = egui::ScrollArea::horizontal().id_salt("tab_scroll").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let mut rects = Vec::with_capacity(labels.len());
                        let mut dragged = None;
                        for (i, label) in labels.iter().enumerate() {
                            let active = i == self.active;
                            let pinned = self.tabs[i].pinned;
                            let (r, close_clicked) = tab_button(ui, i, label, active, pinned);
                            let r = match &self.tabs[i].path {
                                Some(p) => r.on_hover_text(p.display().to_string()),
                                None => r,
                            };
                            rects.push(r.rect);
                            if r.drag_started_by(egui::PointerButton::Primary) {
                                activate = Some(i);
                            }
                            if r.dragged_by(egui::PointerButton::Primary) || r.drag_stopped_by(egui::PointerButton::Primary) {
                                dragged = Some((i, r.drag_stopped()));
                            }
                            if active && self.session_dirty {
                                r.scroll_to_me(None);
                            }
                            if close_clicked {
                                close.push(i);
                            } else if r.clicked() {
                                activate = Some(i);
                            }
                            if r.middle_clicked() && !pinned {
                                close.push(i);
                            }
                            r.context_menu(|ui| {
                                if ui.button(if pinned { "Unpin Tab" } else { "Pin Tab" }).clicked() {
                                    pin = Some(i);
                                    ui.close_menu();
                                }
                                if ui.button("Close").clicked() {
                                    close.push(i);
                                    ui.close_menu();
                                }
                                if ui.button("Close Others").clicked() {
                                    close_others = Some(i);
                                    ui.close_menu();
                                }
                                if ui.button("Close to the Right").clicked() {
                                    close_right = Some(i);
                                    ui.close_menu();
                                }
                                if let Some(p) = &self.tabs[i].path {
                                    if ui.button("Copy Path").clicked() {
                                        ui.ctx().copy_text(p.display().to_string());
                                        ui.close_menu();
                                    }
                                    if ui.button("Copy File Name").clicked() {
                                        ui.ctx().copy_text(file_name(p));
                                        ui.close_menu();
                                    }
                                }
                            });
                        }
                        if let (Some((from, stopped)), Some(at)) = (dragged, ui.ctx().pointer_latest_pos()) {
                            // The gap under the pointer, kept inside the group of the dragged tab.
                            let gap = rects.iter().filter(|r| r.center().x < at.x).count();
                            let gap = if from < pinned_count { gap.min(pinned_count) } else { gap.max(pinned_count) };
                            if stopped {
                                dropped = Some((from, gap));
                            } else {
                                let x = if gap < rects.len() { rects[gap].left() } else { rects[gap - 1].right() };
                                ui.painter().vline(x, rects[from].y_range(), egui::Stroke::new(2.0_f32, ui.visuals().selection.stroke.color));
                                // Scroll along when dragging past an end.
                                ui.scroll_to_rect(egui::Rect::from_center_size(at, egui::vec2(48.0, 1.0)), None);
                                ui.ctx().request_repaint();
                            }
                        }
                        ui.add_space(6.0);
                        if ui.add(egui::Button::new("+").min_size(egui::vec2(24.0, 24.0))).on_hover_text(crate::ui::keys("New tab (Ctrl+N)")).clicked() {
                            new_tab = true;
                        }
                    });
                });
                // Would the tabs fit without the list button? Decides the next frame.
                let fits = strip.content_size.x <= strip.inner_rect.width() + 0.5;
                if fits == overflow && (!fits || strip.content_size.x <= strip.inner_rect.width() + list_width + 0.5) {
                    self.tabs_overflow = !fits;
                    ui.ctx().request_repaint();
                }
                });
            });
        });
        if let Some(i) = activate {
            self.activate(i);
        }
        if new_tab {
            self.new_untitled();
        }
        // Ids stay valid while tabs are removed one by one.
        let mut ids: Vec<u64> = close.iter().filter_map(|&i| self.tabs.get(i).map(|t| t.id)).collect();
        if let Some(keep) = close_others {
            let keep_id = self.tabs[keep].id;
            ids.extend(self.tabs.iter().filter(|t| !t.pinned).map(|t| t.id).filter(|&id| id != keep_id));
        }
        if let Some(from) = close_right {
            ids.extend(self.tabs.iter().skip(from + 1).filter(|t| !t.pinned).map(|t| t.id));
        }
        ids.dedup();
        for id in ids {
            if let Some(i) = self.index_of(id) {
                self.request_close(i);
                if self.dialog.is_some() {
                    break; // finish the prompt first
                }
            }
        }
        if let Some(i) = pin {
            self.toggle_pin(i);
        }
        if let Some((from, gap)) = dropped {
            let to = tabs::drop_index(pinned_count, self.tabs.len(), from, gap);
            self.move_tab(from, to);
        }
    }

    fn banner_panel(&mut self, ctx: &egui::Context) {
        let a = self.active;
        let Some(banner) = self.tabs.get(a).and_then(|t| t.banner.clone()) else { return };
        let mut dismiss = false;
        let mut reload = false;
        egui::TopBottomPanel::top("banner").frame(bar_frame(ctx).fill(if ctx.style().visuals.dark_mode { egui::Color32::from_rgb(33, 58, 92) } else { egui::Color32::from_rgb(222, 236, 251) })).show(ctx, |ui| {
            ui.horizontal(|ui| match &banner {
                Banner::Changed(m) => {
                    ui.label(m);
                    dismiss = ui.button("Ignore").clicked();
                    reload = ui.button("Reload").clicked();
                }
                Banner::DiskChanged(m) => {
                    ui.label(m);
                    dismiss = ui.button("Keep my version").clicked();
                    reload = ui.button("Reload from disk (discard my edits)").clicked();
                    if ui.button("Save mine as…").clicked() {
                        self.save_tab(a, true, None);
                    }
                }
            });
        });
        if reload {
            let t = &mut self.tabs[a];
            if let Some(p) = t.path.clone() {
                if p.exists() {
                    t.view.editor.mark_saved();
                    t.loading = Some(spawn_load(ctx, p, None));
                } else {
                    self.fail("The file no longer exists");
                }
            }
        }
        if dismiss || reload {
            self.tabs[a].banner = None;
        }
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        let a = self.active;
        let frame = bar_frame(ctx).inner_margin(egui::Margin { left: EDGE, right: 8.0, top: 2.0, bottom: 2.0 });
        egui::TopBottomPanel::bottom("status").frame(frame).show(ctx, |ui| {
            compact_status_style(ui);
            if ctx.screen_rect().width() < 820.0 {
                // Narrow window: the zoom control gets its own row above the info line.
                let w = ui.available_width();
                ui.allocate_ui_with_layout(egui::vec2(w, STATUS_BUTTON), egui::Layout::right_to_left(egui::Align::Center), |ui| self.zoom_controls(ui));
                ui.horizontal_wrapped(|ui| self.status_info(ui, a));
            } else {
                ui.horizontal(|ui| {
                    // Right side first so the info text on the left can use the remaining width:
                    // "−  ──●──  +  100%", like the zoom control in Word.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.zoom_controls(ui);
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| self.status_info(ui, a));
                    });
                });
            }
        });
    }

    /// "−  ──●──  +  100%"; `ui` lays out right to left.
    fn zoom_controls(&mut self, ui: &mut egui::Ui) {
        let r = ui.add(egui::Label::new(format!("{}%", self.zoom)).sense(egui::Sense::click()));
        if r.on_hover_text("Click to reset to 100%").clicked() {
            self.zoom = zoom::DEFAULT;
        }
        let button = |label| egui::Button::new(label).min_size(egui::Vec2::splat(STATUS_BUTTON));
        if ui.add(button("+")).on_hover_text(crate::ui::keys("Zoom in (Ctrl++)")).clicked() {
            self.zoom = zoom::zoom_in(self.zoom);
        }
        ui.spacing_mut().slider_width = 110.0;
        let mut t = zoom::to_slider(self.zoom);
        if ui.add(egui::Slider::new(&mut t, 0.0..=1.0).show_value(false).trailing_fill(false)).changed() {
            self.zoom = zoom::from_slider(t);
        }
        if ui.add(button("−")).on_hover_text(crate::ui::keys("Zoom out (Ctrl+-)")).clicked() {
            self.zoom = zoom::zoom_out(self.zoom);
        }
    }

    fn status_info(&mut self, ui: &mut egui::Ui, a: usize) {
        {
            {
                let Some(t) = self.tabs.get(a) else { return };
                let e = &t.view.editor;
                let head = e.sel.head;
                let m = &e.doc.meta;
                let (sa, sb) = e.sel.range();
                let sel = if let Some(c) = e.column {
                    let ((r1, r2), (lo, hi)) = (c.rows(), c.cols());
                    format!("Box {} rows x {} cols | ", r2 - r1 + 1, hi - lo)
                } else if sa < sb {
                    let (l1, l2) = e.selected_lines();
                    format!("Sel {} ch, {} lines | ", sb - sa, l2 - l1 + 1)
                } else {
                    String::new()
                };
                let sel = if self.active_is_markdown() { format!("{}{}", self.markdown_counts(ui, a), sel) } else { sel };
                ui.label(format!(
                    "{sel}Ln {}, Col {} | {} lines | {}{}{} | {}{}{}",
                    e.line_of(head) + 1,
                    e.column_of(head) + 1,
                    e.line_count(),
                    m.encoding.name(),
                    // Plain UTF-8 stands alone; only a surprising source (guessed, tagged, forced) is named.
                    match m.origin {
                        EncodingOrigin::Guessed | EncodingOrigin::Tag | EncodingOrigin::Override | EncodingOrigin::Utf16Pattern => format!(" ({:?})", m.origin),
                        _ => String::new(),
                    },
                    if m.bom == Bom::None { "" } else { " BOM" },
                    m.eol,
                    if m.mixed_eol { " (mixed)" } else { "" },
                    if e.is_dirty() { " | modified" } else { "" }
                ));
                let lang = self.tabs[a].view.syntax.language().map_or("Plain Text", |i| crate::core::highlight::LANGS[i].name);
                ui.label(lang);
                let facts = self.status_facts();
                if !facts.is_empty() {
                    ui.separator();
                    ui.label(facts);
                }
                if self.active_is_sql() {
                    self.dialect_switch(ui, a);
                }
                let problems = self.tabs[a].lint.as_ref().map_or(0, |l| l.diags.len());
                if problems > 0 {
                    let txt = format!("{problems} problem{}", if problems == 1 { "" } else { "s" });
                    if ui.add(egui::Button::new(txt)).on_hover_text("Markdown problems: click to show or hide the list (F8: next problem)").clicked() {
                        self.problems_open = !self.problems_open;
                    }
                }
                let ovr = self.tabs[a].view.editor.overwrite;
                if self.tabs[a].view.column_mode {
                    ui.label("COL");
                }
                if ui.add(egui::Button::new(if ovr { "OVR" } else { "INS" })).on_hover_text("Insert / Overwrite (Insert key)").clicked() {
                    self.tabs[a].view.editor.overwrite = !ovr;
                }
                self.status_message(ui);
            }
        }
    }

    /// The last message at the end of the status bar. A short note is shown as text; a long one or
    /// a failure shows as an indicator that opens the details.
    /// A short note goes into the status bar; errors and long notes go to the info bar.
    fn is_long_note(&self, msg: &str) -> bool {
        self.message_error || msg.chars().count() > 40 || msg.contains('\n')
    }

    fn status_message(&mut self, ui: &mut egui::Ui) {
        let Some(msg) = &self.message else { return };
        if self.is_long_note(msg) {
            return;
        }
        ui.separator();
        ui.label(msg);
    }

    /// The problem the live check found in the active JSON, XML or YAML tab (char position, text).
    fn doc_problem(&self) -> Option<(usize, String)> {
        let t = self.tabs.get(self.active)?;
        if self.active_is_json() {
            self.json_error()
        } else if self.active_is_xml() {
            t.xml_error.clone()
        } else if self.active_is_yaml() {
            t.yaml_error.clone()
        } else if self.active_is_csv() {
            t.csv_error.clone()
        } else if self.active_is_sql() {
            t.sql_error.clone()
        } else {
            None
        }
    }

    /// The info bar above the status bar: the problem of the document and errors or long notes, each with a close
    /// button. It keeps the action bars clear and their size fixed.
    fn info_bar(&mut self, ctx: &egui::Context) {
        let problem = self.doc_problem().filter(|(_, m)| self.info_closed.as_ref() != Some(m));
        let note = self.message.clone().filter(|m| self.is_long_note(m));
        if problem.is_none() && note.is_none() {
            return;
        }
        let dark = ctx.style().visuals.dark_mode;
        let failing = problem.is_some() || self.message_error;
        let fill = match (failing, dark) {
            (true, true) => egui::Color32::from_rgb(78, 36, 36),
            (true, false) => egui::Color32::from_rgb(253, 232, 230),
            (false, true) => egui::Color32::from_rgb(33, 58, 92),
            (false, false) => egui::Color32::from_rgb(222, 236, 251),
        };
        let (mut go, mut close_problem, mut close_note) = (None, false, false);
        egui::TopBottomPanel::bottom("info_bar").frame(bar_frame(ctx).fill(fill)).show(ctx, |ui| {
            let mut row = |ui: &mut egui::Ui, error: bool, text: &str, at: Option<usize>, close: &mut bool| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        *close = ui.small_button("\u{2715}").on_hover_text("Close").clicked();
                        if let Some(at) = at {
                            if ui.small_button("Go to").on_hover_text("Go to the place").clicked() {
                                go = Some(at);
                            }
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let color = if error { ui.visuals().error_fg_color } else { ui.visuals().hyperlink_color };
                            ui.label(egui::RichText::new("\u{25CF}").color(color));
                            ui.add(egui::Label::new(text).wrap().selectable(true));
                        });
                    });
                });
            };
            if let Some((at, m)) = &problem {
                row(ui, true, m, Some(*at), &mut close_problem);
            }
            if let Some(m) = &note {
                row(ui, self.message_error, m, None, &mut close_note);
            }
        });
        if close_problem {
            self.info_closed = problem.map(|p| p.1);
        }
        if close_note {
            self.message = None;
        }
        if let Some(at) = go {
            self.go_to_char(at);
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let Some(mut ui_state) = self.settings_ui.take() else { return };
        let mut open = true;
        let mut open_file: Option<PathBuf> = None;
        let mut reload = false;
        let mut reset = false;
        egui::Window::new("Settings").open(&mut open).collapsible(false).default_size([640.0, 420.0]).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Search");
                ui.add(egui::TextEdit::singleline(&mut ui_state.filter).desired_width(220.0).hint_text("filter settings"));
            });
            ui.separator();
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(110.0);
                    for (i, name) in ["Files", "View", "Advanced", "System"].iter().enumerate() {
                        if ui.selectable_label(ui_state.section == i, *name).clicked() {
                            ui_state.section = i;
                        }
                    }
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_min_width(440.0);
                    let f = ui_state.filter.to_lowercase();
                    let show = |name: &str| f.is_empty() || name.to_lowercase().contains(&f);
                    let filtering = !f.is_empty();
                    let s = &mut self.settings;
                    if (ui_state.section == 0 || filtering) && ["default encoding", "file watching", "single instance", "hot exit", "restore session", "backup delay", "backup interval"].iter().any(|n| show(n)) {
                        ui.heading("Files");
                        if show("default encoding") {
                            ui.horizontal(|ui| {
                                ui.label("Default encoding");
                                egui::ComboBox::from_id_salt("enc").selected_text(s.default_encoding.clone()).show_ui(ui, |ui| {
                                    for (label, name, _) in ENCODINGS {
                                        if ui.selectable_label(s.default_encoding == *name, *label).clicked() {
                                            s.default_encoding = (*name).to_owned();
                                        }
                                    }
                                });
                                ui.label(egui::RichText::new("for files that cannot be detected; applies after restart").weak().small());
                            });
                        }
                        if show("file watching") {
                            ui.horizontal(|ui| {
                                ui.label("When a file changes on disk");
                                for (k, l) in [("ask", "Ask"), ("auto", "Reload if unmodified"), ("off", "Ignore")] {
                                    ui.radio_value(&mut s.file_watch, k.to_owned(), l);
                                }
                            });
                        }
                        if show("single instance") {
                            ui.checkbox(&mut s.single_instance, "One window: a second start opens its files in the running window");
                            ui.label(egui::RichText::new("applies after restart; --new-instance opens a separate window").weak().small());
                        }
                        if show("hot exit") {
                            ui.checkbox(&mut s.ask_on_close, "Ask to save changes before closing");
                        }
                        if show("restore session") {
                            ui.checkbox(&mut s.restore_session, "Restore tabs at start");
                        }
                        if show("backup delay") {
                            ui.horizontal(|ui| {
                                ui.label("Backup delay after the last edit");
                                ui.add(egui::DragValue::new(&mut s.backup_delay_ms).range(500..=600_000).suffix(" ms"));
                            });
                        }
                        if show("backup interval") {
                            ui.horizontal(|ui| {
                                ui.label("Backup at least every");
                                ui.add(egui::DragValue::new(&mut s.backup_max_interval_s).range(2..=3600).suffix(" s"));
                            });
                        }
                        ui.add_space(8.0);
                    }
                    if (ui_state.section == 1 || filtering) && ["theme", "line numbers", "word wrap", "folding", "indent guides", "brackets", "markdown lint", "syntax highlighting", "whitespace", "line breaks", "current line", "occurrences", "long line", "window title", "zoom"].iter().any(|n| show(n)) {
                        ui.heading("View");
                        if show("theme") {
                            ui.horizontal(|ui| {
                                ui.label("Theme");
                                let shown = match s.theme.as_str() {
                                    "system" => "System".to_owned(),
                                    "light" => "Light".to_owned(),
                                    "dark" => "Dark".to_owned(),
                                    other => other.to_owned(),
                                };
                                egui::ComboBox::from_id_salt("theme").selected_text(shown).show_ui(ui, |ui| {
                                    for (k, l) in [("system", "System"), ("light", "Light"), ("dark", "Dark")] {
                                        if ui.selectable_label(s.theme == k, l).clicked() {
                                            s.theme = k.to_owned();
                                        }
                                    }
                                    for t in &self.user_themes {
                                        if ui.selectable_label(s.theme == t.name, &t.name).clicked() {
                                            s.theme = t.name.clone();
                                        }
                                    }
                                });
                                if ui.button("Reload themes").clicked() {
                                    reload = true;
                                }
                            });
                            for w in &self.theme_warnings {
                                ui.label(egui::RichText::new(w).small().color(ui.visuals().warn_fg_color));
                            }
                        }
                        if show("line numbers") {
                            ui.checkbox(&mut self.line_numbers, "Show line numbers");
                        }
                        if show("word wrap") {
                            ui.checkbox(&mut s.word_wrap, "Word wrap (off while column mode is on)");
                        }
                        if show("syntax highlighting") {
                            ui.checkbox(&mut s.highlight_syntax, "Syntax highlighting");
                        }
                        if show("folding") {
                            ui.checkbox(&mut s.folding, "Folding (fold margin, collapse blocks)");
                        }
                        if show("markdown lint") {
                            ui.checkbox(&mut s.markdown_lint, "Markdown lint (squiggles and problems list)");
                        }
                        if show("markdown wrap selection") {
                            ui.checkbox(&mut s.markdown_wrap_selection, "Markdown: typing * _ ` [ ( ~ wraps the selection, pasting a URL over it makes a link");
                        }
                        if show("indent guides") {
                            ui.checkbox(&mut s.indent_guides, "Indent guides");
                        }
                        if show("brackets") {
                            ui.checkbox(&mut s.match_braces, "Highlight matching brackets");
                        }
                        if show("whitespace") {
                            ui.checkbox(&mut s.show_whitespace, "Show whitespace and tabs");
                        }
                        if show("line breaks") {
                            ui.checkbox(&mut s.show_eol, "Show line breaks (CR, LF, CRLF)");
                        }
                        if show("current line") {
                            ui.checkbox(&mut s.highlight_current_line, "Highlight current line");
                        }
                        if show("occurrences") {
                            ui.checkbox(&mut s.mark_occurrences, "Mark other occurrences of the selection or word");
                        }
                        if show("long line") {
                            ui.horizontal(|ui| {
                                ui.label("Long line marker at column");
                                ui.add(egui::DragValue::new(&mut s.long_line_column).range(0..=4096).custom_formatter(|n, _| if n == 0.0 { "off".into() } else { format!("{n}") }));
                            });
                        }
                        if show("window title") {
                            ui.horizontal(|ui| {
                                ui.label("Window title");
                                for (k, l) in [("name", "File name"), ("name_folder", "File name and folder"), ("full_path", "Full path")] {
                                    ui.radio_value(&mut s.title_format, k.to_owned(), l);
                                }
                            });
                        }
                        if show("zoom") {
                            ui.horizontal(|ui| {
                                ui.label("Text zoom");
                                let mut z = self.zoom;
                                if ui.add(egui::DragValue::new(&mut z).range(10..=500).suffix(" %")).changed() {
                                    self.zoom = z;
                                }
                            });
                        }
                        ui.add_space(8.0);
                    }
                    if (ui_state.section == 3 || filtering) && system::WORDS.iter().any(|n| show(n)) {
                        ui.heading("System");
                        ui_state.system.show(ui);
                        ui.add_space(8.0);
                    }
                    if (ui_state.section == 2 || filtering) && ["settings file", "themes", "reset"].iter().any(|n| show(n)) {
                        ui.heading("Advanced");
                        if show("settings file") && ui.button("Open settings file").clicked() {
                            open_file = Some(self.paths.config_file());
                        }
                        if show("themes") && ui.button("Open theme example").on_hover_text("Copy it to a .toml file in the themes folder, then use Reload themes").clicked() {
                            open_file = Some(self.paths.dir.join("themes").join("example.toml.txt"));
                        }
                        if show("reset") && ui.button("Reset all settings").clicked() {
                            reset = true;
                        }
                        ui.label(egui::RichText::new(self.paths.config_file().display().to_string()).weak().small());
                    }
                });
            });
        });
        if reset {
            let d = Settings::default();
            self.zoom = d.zoom;
            self.line_numbers = d.line_numbers;
            self.settings = Settings { window_w: self.settings.window_w, window_h: self.settings.window_h, window_maximized: self.settings.window_maximized, ..d };
        }
        self.settings = std::mem::take(&mut self.settings).sanitized();
        if reload {
            self.reload_themes();
        }
        if let Some(p) = open_file {
            self.open_paths(ctx, vec![p]);
        }
        if open {
            self.settings_ui = Some(ui_state);
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(Dialog::Csv(st)) = self.dialog.take_if(|d| matches!(d, Dialog::Csv(_))) {
            return self.csv_dialog(ctx, st);
        }
        if let Some(Dialog::Line(st)) = self.dialog.take_if(|d| matches!(d, Dialog::Line(_))) {
            return self.line_dialog(ctx, st);
        }
        let Some(d) = &self.dialog else { return };
        enum Act {
            None,
            Save,
            Discard,
            Cancel,
        }
        let mut act = Act::None;
        match d {
            Dialog::Csv(_) | Dialog::Line(_) => {}
            Dialog::CloseTab(id) => {
                let name = self.index_of(*id).map(|i| self.tabs[i].name()).unwrap_or_default();
                egui::Window::new("Unsaved changes").collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
                    ui.label(format!("Save changes to {name}?"));
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            act = Act::Save;
                        }
                        if ui.button("Don't Save").clicked() {
                            act = Act::Discard;
                        }
                        if ui.button("Cancel").clicked() {
                            act = Act::Cancel;
                        }
                    });
                });
                let id = *id;
                match act {
                    Act::Save => {
                        if let Some(i) = self.index_of(id) {
                            if self.save_tab(i, false, None) {
                                self.close_tab(i);
                            }
                        }
                        self.dialog = None;
                    }
                    Act::Discard => {
                        if let Some(i) = self.index_of(id) {
                            self.close_tab(i);
                        }
                        self.dialog = None;
                    }
                    Act::Cancel => self.dialog = None,
                    Act::None => {}
                }
            }
            Dialog::GotoLine { text, error, fresh } => {
                let (mut text, error, fresh) = (text.clone(), error.clone(), *fresh);
                let lines = self.tabs.get(self.active).map_or(1, |t| t.view.editor.line_count());
                let current = self.tabs.get(self.active).map_or(1, |t| t.view.editor.line_of(t.view.editor.sel.head) + 1);
                egui::Window::new("Go to Line").collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
                    ui.label(format!("Line number, or line:column (1 to {lines}, now {current})"));
                    let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(200.0));
                    if fresh {
                        r.request_focus();
                    }
                    if let Some(e) = &error {
                        ui.colored_label(egui::Color32::from_rgb(220, 90, 90), e);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Go").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                            act = Act::Save;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            act = Act::Cancel;
                        }
                    });
                });
                match act {
                    Act::Save => {
                        let mut parts = text.trim().splitn(2, ':');
                        let line = parts.next().and_then(|s| s.trim().parse::<usize>().ok());
                        let col = match parts.next() {
                            Some(c) => c.trim().parse::<usize>().ok(),
                            None => Some(1),
                        };
                        match (line, col) {
                            (Some(l), Some(c)) if l >= 1 && l <= lines && c >= 1 => {
                                if let Some(t) = self.tabs.get_mut(self.active) {
                                    t.view.editor.goto_line(l, c);
                                    t.view.follow_caret = true;
                                    t.view.want_focus = true;
                                }
                                self.dialog = None;
                            }
                            _ => self.dialog = Some(Dialog::GotoLine { text, error: Some(format!("Enter a line from 1 to {lines}, optionally :column")), fresh: false }),
                        }
                    }
                    Act::Cancel => {
                        if let Some(t) = self.tabs.get_mut(self.active) {
                            t.view.want_focus = true;
                        }
                        self.dialog = None;
                    }
                    _ => self.dialog = Some(Dialog::GotoLine { text, error, fresh: false }),
                }
            }
            Dialog::ModifyLines { prefix, append, fresh } => {
                let (mut prefix, mut append, fresh) = (prefix.clone(), append.clone(), *fresh);
                let preview: Vec<String> = self.tabs.get(self.active).map_or_else(Vec::new, |t| {
                    let e = &t.view.editor;
                    let (l1, l2) = e.selected_lines();
                    let lines: Vec<String> = (l1..=l2.min(l1 + 2)).map(|l| e.doc.rope.slice(e.line_start(l)..e.line_end(l)).to_string()).collect();
                    crate::core::textops::modify_lines(&lines, l1 + 1, &prefix, &append)
                });
                egui::Window::new("Modify Lines").collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
                    ui.label("Text added at the start and end of every selected line.");
                    ui.label("Placeholders: $(I) $(0I) count from 0, $(N) $(0N) count from 1, $(L) $(0L) line number (0 = zero padded). Only the first one in each field is used.");
                    ui.horizontal(|ui| {
                        ui.label("Start:");
                        let r = ui.add(egui::TextEdit::singleline(&mut prefix).desired_width(260.0));
                        if fresh {
                            r.request_focus();
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("End:  ");
                        ui.add(egui::TextEdit::singleline(&mut append).desired_width(260.0));
                    });
                    ui.separator();
                    ui.label("Preview:");
                    for l in &preview {
                        ui.monospace(l);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                            act = Act::Save;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            act = Act::Cancel;
                        }
                    });
                });
                match act {
                    Act::Save => {
                        if let Some(t) = self.tabs.get_mut(self.active) {
                            t.view.editor.modify_lines(&prefix, &append);
                            t.view.want_focus = true;
                        }
                        self.dialog = None;
                    }
                    Act::Cancel => {
                        if let Some(t) = self.tabs.get_mut(self.active) {
                            t.view.want_focus = true;
                        }
                        self.dialog = None;
                    }
                    _ => self.dialog = Some(Dialog::ModifyLines { prefix, append, fresh: false }),
                }
            }
            Dialog::Align { mode } => {
                let mut mode = *mode;
                egui::Window::new("Align Lines").collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
                    for (m, label) in [
                        (AlignMode::Left, "Left"),
                        (AlignMode::Right, "Right"),
                        (AlignMode::Center, "Center"),
                        (AlignMode::Justify, "Justify"),
                        (AlignMode::JustifyParagraph, "Justify paragraphs (last line stays short)"),
                    ] {
                        ui.radio_value(&mut mode, m, label);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                            act = Act::Save;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            act = Act::Cancel;
                        }
                    });
                });
                match act {
                    Act::Save => {
                        if let Some(t) = self.tabs.get_mut(self.active) {
                            t.view.editor.align_lines(mode);
                            t.view.want_focus = true;
                        }
                        self.dialog = None;
                    }
                    Act::Cancel => {
                        if let Some(t) = self.tabs.get_mut(self.active) {
                            t.view.want_focus = true;
                        }
                        self.dialog = None;
                    }
                    _ => self.dialog = Some(Dialog::Align { mode }),
                }
            }
            Dialog::Path { mode, text, error, fresh } => {
                let (mode, text, error, fresh) = (*mode, text.clone(), error.clone(), *fresh);
                self.path_dialog(ctx, mode, text, error, fresh);
            }
            Dialog::TextCompare { other } => {
                let other = *other;
                self.text_compare_dialog(ctx, other);
            }
            Dialog::Reload(id) => {
                let id = *id;
                self.reload_dialog(ctx, id);
            }
            Dialog::JsonCompare { other, schema } => {
                let (other, schema) = (*other, *schema);
                self.json_compare_dialog(ctx, other, schema);
            }
            Dialog::SqlRows { delim, table, error, fresh } => {
                let (delim, table, error, fresh) = (*delim, table.clone(), error.clone(), *fresh);
                self.sql_rows_dialog(ctx, delim, table, error, fresh);
            }
            Dialog::Wrap { text, error, fresh } => {
                let (mut text, error, fresh) = (text.clone(), error.clone(), *fresh);
                egui::Window::new("Wrap to Column").collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
                    ui.label("Hard-wrap the selected lines so none is longer than this many characters:");
                    let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(80.0));
                    if fresh {
                        r.request_focus();
                    }
                    if let Some(e) = &error {
                        ui.colored_label(egui::Color32::from_rgb(220, 90, 90), e);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                            act = Act::Save;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            act = Act::Cancel;
                        }
                    });
                });
                match act {
                    Act::Save => match text.trim().parse::<usize>() {
                        Ok(n) if (2..=10_000).contains(&n) => {
                            if let Some(t) = self.tabs.get_mut(self.active) {
                                t.view.editor.wrap_to_column(n);
                                t.view.want_focus = true;
                            }
                            self.dialog = None;
                        }
                        _ => self.dialog = Some(Dialog::Wrap { text, error: Some("Enter a number from 2 to 10000".into()), fresh: false }),
                    },
                    Act::Cancel => {
                        if let Some(t) = self.tabs.get_mut(self.active) {
                            t.view.want_focus = true;
                        }
                        self.dialog = None;
                    }
                    _ => self.dialog = Some(Dialog::Wrap { text, error, fresh: false }),
                }
            }
            Dialog::EncloseWith { before, after, fresh } => {
                let (mut before, mut after, fresh) = (before.clone(), after.clone(), *fresh);
                egui::Window::new("Enclose Selection").collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Before:");
                        let r = ui.add(egui::TextEdit::singleline(&mut before).desired_width(200.0));
                        if fresh {
                            r.request_focus();
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("After: ");
                        ui.add(egui::TextEdit::singleline(&mut after).desired_width(200.0));
                    });
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                            act = Act::Save;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            act = Act::Cancel;
                        }
                    });
                });
                match act {
                    Act::Save => {
                        if let Some(t) = self.tabs.get_mut(self.active) {
                            t.view.editor.enclose_selection(&before, &after);
                            t.view.want_focus = true;
                        }
                        self.dialog = None;
                    }
                    Act::Cancel => {
                        if let Some(t) = self.tabs.get_mut(self.active) {
                            t.view.want_focus = true;
                        }
                        self.dialog = None;
                    }
                    _ => self.dialog = Some(Dialog::EncloseWith { before, after, fresh: false }),
                }
            }
            Dialog::InsertTag { text, fresh } => {
                let (mut text, fresh) = (text.clone(), *fresh);
                egui::Window::new("Insert Tag").collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
                    ui.label("Tag name and attributes, e.g.  a href=\"x\"  (the closing tag is added):");
                    let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(260.0));
                    if fresh {
                        r.request_focus();
                    }
                    let pair = crate::core::textops::tag_pair(&text);
                    ui.label(pair.as_ref().map_or_else(String::new, |(o, c)| format!("{o} … {c}")));
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                            act = Act::Save;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            act = Act::Cancel;
                        }
                    });
                });
                match act {
                    Act::Save => {
                        if let (Some(t), Some((open, close))) = (self.tabs.get_mut(self.active), crate::core::textops::tag_pair(&text)) {
                            t.view.editor.enclose_selection(&open, &close);
                            t.view.want_focus = true;
                        }
                        self.dialog = None;
                    }
                    Act::Cancel => {
                        if let Some(t) = self.tabs.get_mut(self.active) {
                            t.view.want_focus = true;
                        }
                        self.dialog = None;
                    }
                    _ => self.dialog = Some(Dialog::InsertTag { text, fresh: false }),
                }
            }
            Dialog::Exit(reason) => {
                let reason = reason.clone();
                let dirty: Vec<String> = self.tabs.iter().filter(|t| t.dirty()).map(Tab::name).collect();
                egui::Window::new("Unsaved changes").collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
                    if reason.is_empty() {
                        ui.label("Save changes before closing?");
                    } else {
                        ui.label(format!("Cannot keep unsaved work for the next start ({reason})."));
                    }
                    ui.label(format!("Unsaved: {}", dirty.join(", ")));
                    ui.horizontal(|ui| {
                        if ui.button("Save all").clicked() {
                            act = Act::Save;
                        }
                        if ui.button("Don't save").clicked() {
                            act = Act::Discard;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            act = Act::Cancel;
                        }
                    });
                });
                match act {
                    Act::Save => {
                        let mut ok = true;
                        for i in 0..self.tabs.len() {
                            if self.tabs[i].dirty() && !self.save_tab(i, false, None) {
                                ok = false;
                            }
                        }
                        self.dialog = None;
                        if ok {
                            self.force_exit = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    Act::Discard => {
                        self.dialog = None;
                        self.force_exit = true;
                        self.discard_unsaved();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    Act::Cancel => self.dialog = None,
                    Act::None => {}
                }
            }
        }
    }
}

/// Clears the "backup running" flag even if the writer thread panics.
struct ResetOnDrop(Arc<AtomicBool>);

impl Drop for ResetOnDrop {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl eframe::App for App {
    /// The last stop on every way out. macOS can end the process without a window close
    /// (see `macos_quit`): keep the unsaved work then. After a close all is saved already.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if !self.closed && !self.force_exit {
            match self.persist(true, true) {
                Ok(()) => crate::applog::info("session end (quit)"),
                Err(e) => crate::applog::error(&format!("session not written on quit: {e}")),
            }
            self.save_settings_if_changed();
        }
        self.drop_own_folder();
    }

    /// Every frame runs under `catch_unwind`: a bug in one frame is logged, unsaved work is
    /// backed up at once, and the window keeps running. Three panics within ten seconds
    /// mean the state is unusable, so the window closes (the backups make that safe).
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.update_inner(ctx)));
        #[cfg(target_os = "macos")]
        crate::ui::macos_quit::set_must_ask(self.must_ask_before_quit());
        if result.is_err() {
            let now = Instant::now();
            self.panics.retain(|t| now.duration_since(*t) < Duration::from_secs(10));
            self.panics.push(now);
            let saved = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.persist(false, true))).is_ok_and(|r| r.is_ok());
            crate::applog::error(&format!("internal error caught in frame (unsaved work backed up: {saved}); see PANIC entry above"));
            self.message = Some(format!("Internal error. Unsaved work was backed up.\nDetails are in the log file:\n{}", self.paths.log_file().display()));
            self.message_error = true;
            if self.panics.len() >= 3 {
                crate::applog::error("repeated internal errors: closing the window");
                self.force_exit = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

impl App {
    /// One frame, then the open submenus are raised above the menus they belong to: a submenu that finds no room
    /// to the right lies over its menu and must be in front of it, whatever the menu did during the frame.
    fn update_inner(&mut self, ctx: &egui::Context) {
        self.update_frame(ctx);
        let ids: Vec<egui::LayerId> = ctx.data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<Vec<egui::LayerId>>(egui::Id::new("submenu_layers"))));
        for id in ids {
            ctx.move_to_top(id);
        }
    }

    fn update_frame(&mut self, ctx: &egui::Context) {
        self.frames += 1;
        if self.crash_test && self.frames == 30 {
            panic!("crash test requested by TXTKIT_CRASH_TEST");
        }
        // Window close: ask about changed documents (or keep them silently, `ask_on_close` off).
        if ctx.input(|i| i.viewport().close_requested()) && !self.force_exit {
            let any_dirty = self.tabs.iter().any(Tab::dirty);
            let blocker = self.hot_exit_blocker().filter(|_| any_dirty);
            let result = match blocker {
                Some(why) => Err(why),
                None => self.persist(true, true).map_err(|e| format!("backup failed: {e}")),
            };
            match result {
                Err(why) => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    self.dialog = Some(Dialog::Exit(why));
                }
                Ok(()) => {
                    self.save_settings_if_changed();
                    self.closed = true;
                    crate::applog::info("session end (clean exit)");
                }
            }
        }

        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() {
            self.open_paths(ctx, dropped);
        }

        if !self.wait_ids.is_empty() {
            let ids: Vec<u64> = self.tabs.iter().map(|t| t.id).collect();
            self.wait_ids.retain(|w| ids.contains(w));
            if self.wait_ids.is_empty() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        self.poll_instance(ctx);
        self.handle_shortcuts(ctx);
        self.handle_zoom(ctx);
        self.handle_search_shortcuts(ctx);
        self.poll_loads(ctx);
        self.poll_follow(ctx);
        self.poll_watch(ctx);
        self.tick_backups();
        if self.last_settings_check.elapsed() >= Duration::from_secs(1) {
            self.last_settings_check = Instant::now();
            self.save_settings_if_changed();
        }
        ctx.request_repaint_after(Duration::from_secs(1));

        self.update_theme(ctx);
        self.window_state = ctx.input(|i| {
            let v = i.viewport();
            (v.inner_rect.map_or(self.window_state.0, |r| r.width()), v.inner_rect.map_or(self.window_state.1, |r| r.height()), v.maximized.unwrap_or(false))
        });
        self.ensure_script_fonts(ctx);
        self.tab_strip(ctx);
        self.menu_bar(ctx);
        self.format_bar(ctx);
        self.sql_bar(ctx);
        self.json_bar(ctx);
        self.csv_bar(ctx);
        self.xml_bar(ctx);
        self.yaml_bar(ctx);
        self.banner_panel(ctx);
        if let Some(t) = self.tabs.get_mut(self.active) {
            self.find.show(ctx, &mut t.view, bar_frame(ctx));
        }
        self.status_bar(ctx);
        self.info_bar(ctx);
        self.problems_panel(ctx);
        self.grep_panel(ctx);
        self.json_outline_panel(ctx);

        let a = self.active.min(self.tabs.len() - 1);
        let mode = self.preview_mode(ctx);
        if mode == "split" {
            let half = ctx.available_rect().width() * 0.5;
            egui::SidePanel::right("md_preview").resizable(true).default_width(half).width_range(200.0..=(half * 1.6).max(201.0)).frame(egui::Frame::none().fill(self.editor_bg)).show(ctx, |ui| self.show_preview(ui, a, true));
        }
        egui::CentralPanel::default().frame(egui::Frame::none().fill(self.editor_bg)).show(ctx, |ui| {
            let area = ui.max_rect();
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("content_area"), area));
            let grid_on = self.grid_is_on();
            let t = &mut self.tabs[a];
            // A small file that is read again stays visible; a big one says what is going on.
            let busy = match &t.loading {
                Some(l) if t.view.editor.is_empty() || l.total >= BIG_FILE => Some((l.progress.load(Ordering::Relaxed), l.total)),
                _ => None,
            };
            if let Some((done, total)) = busy {
                loading_screen(ui, &t.name(), done, total);
            } else if std::mem::take(&mut t.preparing) {
                loading_screen(ui, &t.name(), t.loaded_len, t.loaded_len);
                ui.ctx().request_repaint();
            } else {
                t.view.zoom_pct = self.zoom;
                t.view.line_numbers = self.line_numbers;
                t.view.highlight = self.settings.highlight_syntax;
                t.view.wrap = self.settings.word_wrap;
                t.view.opts = ViewOptions {
                    whitespace: self.settings.show_whitespace,
                    eol: self.settings.show_eol,
                    current_line: self.settings.highlight_current_line,
                    long_line: self.settings.long_line_column as usize,
                    occurrences: self.settings.mark_occurrences,
                    indent_guides: self.settings.indent_guides,
                    match_braces: self.settings.match_braces,
                    folding: self.settings.folding,
                };
                t.view.colors = self.view_colors;
                if !t.view.lang_manual {
                    let name = t.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
                    let first: String = t.view.editor.doc.rope.line(0).chars().take(200).collect();
                    t.view.syntax.set_language(crate::core::highlight::detect(name.as_deref(), &first));
                }
                if mode == "preview" {
                    self.show_preview(ui, a, false);
                } else if grid_on {
                    self.show_grid(ui, a);
                } else {
                    ui.push_id(t.id, |ui| t.view.show(ui));
                    for c in std::mem::take(&mut t.view.copied) {
                        push_clip(&mut self.clip_history, c);
                    }
                }
            }
        });

        self.dialogs(ctx);
        self.settings_window(ctx);
        self.palette_ui(ctx);
        self.quick_ui(ctx);
        self.shortcuts_window(ctx);
        self.about_window(ctx);
        // Last: a dialog opened over the help takes Escape first.
        self.help_window(ctx);
        self.refresh_lint(ctx);

        let title = self.window_title();
        if title != self.shown_title {
            self.shown_title.clone_from(&title);
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }
}

/// What the document area shows while a file is not there yet: a spinner, the step and, for a
/// big file, how far reading is.
fn loading_screen(ui: &mut egui::Ui, name: &str, done: u64, total: u64) {
    let big = total >= BIG_FILE;
    let text = if big && done >= total {
        format!("Preparing big file {name} …")
    } else if big {
        format!("Loading big file {name} …")
    } else {
        format!("Loading {name} …")
    };
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.4);
        ui.add(egui::Spinner::new().size(32.0));
        ui.add_space(8.0);
        ui.label(text);
        if big {
            ui.add(egui::ProgressBar::new(done as f32 / total as f32).desired_width(320.0).text(format!("{} / {} MB", done >> 20, total >> 20)));
        }
    });
}

/// Panel frame for menu, tab strip and status bar: flat and tight like classic Win32 bars.
/// One flat tab with a thin line after it: the name and a close cross, both centred. The cross
/// shows on the active tab and under the pointer; it lies on top of the tab and takes its own
/// clicks. Returns the tab and whether closing was asked for.
fn tab_button(ui: &mut egui::Ui, i: usize, label: &str, active: bool, pinned: bool) -> (egui::Response, bool) {
    use egui::{pos2, vec2, Rect, Sense, Stroke};
    const LEFT: f32 = EDGE;
    const GAP: f32 = 8.0;
    const CROSS: f32 = 20.0;
    const RIGHT: f32 = 8.0;
    const HEIGHT: f32 = 34.0;
    let color = if active { ui.visuals().strong_text_color() } else { ui.visuals().weak_text_color() };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), egui::TextStyle::Button.resolve(ui.style()), color);
    let size = vec2(LEFT + galley.size().x + GAP + CROSS + RIGHT, HEIGHT.max(galley.size().y + 12.0));
    let (rect, tab) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let cross = Rect::from_center_size(pos2(rect.right() - RIGHT - CROSS / 2.0, rect.center().y), vec2(CROSS, CROSS));
    if active {
        ui.painter().rect_filled(rect, 0.0, ui.visuals().panel_fill);
    }
    ui.painter().vline(rect.right() - 0.5, rect.y_range(), ui.visuals().widgets.noninteractive.bg_stroke);
    ui.painter().galley(pos2(rect.left() + LEFT, rect.center().y - galley.size().y / 2.0), galley, color);
    if pinned {
        // A pin mark where the cross would be; there is nothing to click.
        let c = cross.center();
        ui.painter().circle_filled(c + vec2(0.0, -3.0), 3.5, color);
        ui.painter().line_segment([c + vec2(-4.5, 1.0), c + vec2(4.5, 1.0)], Stroke::new(1.3_f32, color));
        ui.painter().line_segment([c + vec2(0.0, 1.0), c + vec2(0.0, 7.0)], Stroke::new(1.3_f32, color));
        return (tab, false);
    }
    let x = ui.interact(cross, ui.id().with(("tab_close", i)), Sense::click());
    if active || tab.hovered() || x.hovered() {
        if x.hovered() {
            ui.painter().rect_filled(cross, 4.0, ui.visuals().text_color().gamma_multiply(0.18));
        }
        let stroke = Stroke::new(1.3_f32, ui.visuals().strong_text_color());
        let (c, h) = (cross.center(), 4.5);
        ui.painter().line_segment([c + vec2(-h, -h), c + vec2(h, h)], stroke);
        ui.painter().line_segment([c + vec2(-h, h), c + vec2(h, -h)], stroke);
    }
    let close = x.clicked() || x.middle_clicked();
    x.on_hover_text("Close tab");
    (tab, close)
}

fn push_clip(h: &mut Vec<String>, text: String) {
    if text.is_empty() {
        return;
    }
    h.retain(|x| *x != text);
    h.insert(0, text);
    h.truncate(20);
}

/// Where the text of the tabs, menu, toolbar, status bar, editor and preview starts.
pub(crate) const EDGE: f32 = 16.0;

/// Facts about the active tab that decide which menu entries can run.
#[derive(Clone, Copy, Default)]
pub(super) struct MenuState {
    pub sel: bool,
    pub column: bool,
    pub undo: bool,
    pub redo: bool,
    pub tabs: usize,
    pub doc: bool,
}

fn bar_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::none().fill(ctx.style().visuals.panel_fill).inner_margin(egui::Margin { left: EDGE, right: 8.0, top: 3.0, bottom: 3.0 })
}

/// Height of every button and the slider in the status bar; with the margins the bar is 28.
const STATUS_BUTTON: f32 = 24.0;

/// The status bar is slimmer than the other bars: smaller text and lower buttons.
fn compact_status_style(ui: &mut egui::Ui) {
    let style = ui.style_mut();
    for text in [egui::TextStyle::Body, egui::TextStyle::Button] {
        style.text_styles.insert(text, egui::FontId::proportional(12.0));
    }
    style.spacing.button_padding = egui::vec2(7.0, 2.0);
    style.spacing.interact_size.y = STATUS_BUTTON;
}

/// Tab row: tabs sit directly on the bar, in the Windows 11 manner.
fn tab_frame(ctx: &egui::Context) -> egui::Frame {
    // Darker than the menu below, so the active tab (in the menu's colour) stands out.
    let v = &ctx.style().visuals;
    let shade = if v.dark_mode { 0.35 } else { 0.07 };
    egui::Frame::none().fill(v.panel_fill.lerp_to_gamma(egui::Color32::BLACK, shade)).inner_margin(egui::Margin { left: 0.0, right: 6.0, top: 0.0, bottom: 0.0 })
}

/// Side padding of a menu title.
const MENU_PAD: f32 = 10.0;
/// Left and right space inside a menu entry; the highlight is inset from the menu edge by `menu_margin`.
const MENU_ENTRY_PAD: f32 = 14.0;

fn menu_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::none().fill(ctx.style().visuals.panel_fill).inner_margin(egui::Margin { left: EDGE - MENU_PAD, right: 6.0, top: 2.0, bottom: 2.0 })
}

/// The area under the menu and the bars, where dialogs are centred; the whole window before the
/// first frame has laid it out.
fn content_area(ctx: &egui::Context) -> egui::Rect {
    ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("content_area"))).filter(|r| r.width() > 50.0 && r.height() > 50.0).unwrap_or_else(|| ctx.screen_rect())
}

fn content_center(ctx: &egui::Context) -> egui::Pos2 {
    content_area(ctx).center()
}

/// A menu of the menu bar. It is never taller than the room below the bar (it scrolls instead): the toolkit
/// otherwise moves the next menu up by the height of the one before, over the bar.
fn top_menu<R>(ui: &mut egui::Ui, title: &str, content: impl FnOnce(&mut egui::Ui) -> R) {
    submenu(ui, title, |ui| {
        let below_bar = ui.ctx().data(|d| d.get_temp::<f32>(egui::Id::new("menu_bottom"))).unwrap_or(32.0);
        let room = ui.ctx().screen_rect().bottom() - below_bar - 24.0;
        // A scroll bar that is always drawn: the last entries must not look as if they were missing.
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        egui::ScrollArea::vertical().id_salt(title).max_height(room).show(ui, content);
    });
}

/// A menu with its entries. A submenu without room to the right opens over its parent, so it is
/// kept on top: a click on the parent's entry would otherwise raise the parent above it.
fn submenu<R>(ui: &mut egui::Ui, title: impl Into<egui::WidgetText>, content: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<Option<R>> {
    ui.menu_button(title, |ui| {
        let layer = ui.layer_id();
        ui.ctx().move_to_top(layer);
        ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<Vec<egui::LayerId>>(egui::Id::new("submenu_layers")).push(layer));
        // Space between the entry text and the edge of its highlight (the bar's tighter padding is for titles).
        ui.spacing_mut().button_padding.x = MENU_ENTRY_PAD;
        content(ui)
    })
}

/// Menu entry with its shortcut, dimmed, at the right edge.
fn mi<'a>(label: &'a str, shortcut: &'a str) -> impl egui::Widget + 'a {
    move |ui: &mut egui::Ui| {
        let parts = ShortcutParts::new(ui, shortcut);
        // Room for the shortcut; it is painted afterwards.
        let mut room = egui::text::LayoutJob::default();
        room.append(" ", parts.width(), egui::TextFormat { font_id: egui::TextStyle::Button.resolve(ui.style()), color: egui::Color32::TRANSPARENT, ..Default::default() });
        // Entries that open a new tab say so with an icon in front of the name, not in words.
        let new_tab = label.contains(NEW_TAB);
        let text = if new_tab { format!("     {}", label.replacen(NEW_TAB, "", 1).replace("  ", " ").replace(" \u{2026}", "\u{2026}")) } else { label.to_owned() };
        let response = ui.add(egui::Button::new(text).shortcut_text(room));
        parts.paint(ui, response.rect);
        if new_tab {
            paint_new_tab_icon(ui, egui::Rect::from_min_size(egui::pos2(response.rect.left() + 6.0, response.rect.center().y - 6.0), egui::vec2(10.0, 12.0)), response.enabled());
        }
        response
    }
}

/// How the command tables mark an entry that opens a new tab.
const NEW_TAB: &str = " (New Tab)";

/// A small page with a plus: the result opens in a new tab.
fn paint_new_tab_icon(ui: &egui::Ui, r: egui::Rect, enabled: bool) {
    let c = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
    let st = egui::Stroke::new(1.1_f32, c);
    let p = ui.painter();
    p.rect_stroke(r, 1.5, st);
    let m = r.center();
    p.line_segment([egui::pos2(m.x - 2.5, m.y), egui::pos2(m.x + 2.5, m.y)], st);
    p.line_segment([egui::pos2(m.x, m.y - 2.5), egui::pos2(m.x, m.y + 2.5)], st);
}

/// Width of one modifier sign and of the key column of macOS menus.
const SIGN_CELL: f32 = 13.0;
const KEY_CELL: f32 = 14.0;

/// A shortcut as menus show it. macOS: modifier signs in cells of their own, then the key, so
/// the keys of all entries stand in one column. Elsewhere: one text such as `Ctrl+Shift+S`.
struct ShortcutParts {
    signs: Vec<std::sync::Arc<egui::Galley>>,
    key: Option<std::sync::Arc<egui::Galley>>,
}

impl ShortcutParts {
    fn new(ui: &egui::Ui, shortcut: &str) -> Self {
        let text = crate::ui::keys(shortcut);
        let (signs, key) = crate::ui::split_chord(&text);
        let font = egui::TextStyle::Button.resolve(ui.style());
        let galley = |s: String| ui.fonts(|f| f.layout_no_wrap(s, font.clone(), egui::Color32::PLACEHOLDER));
        ShortcutParts { signs: signs.chars().map(|c| galley(c.to_string())).collect(), key: (!key.is_empty()).then(|| galley(crate::ui::menu_key(key).to_owned())) }
    }

    fn key_width(&self) -> f32 {
        let w = self.key.as_ref().map_or(0.0, |k| k.size().x);
        if crate::ui::MAC && self.key.is_some() {
            w.max(KEY_CELL)
        } else {
            w
        }
    }

    fn width(&self) -> f32 {
        self.signs.len() as f32 * SIGN_CELL + self.key_width()
    }

    /// Paint at the right edge of a menu entry.
    fn paint(&self, ui: &egui::Ui, entry: egui::Rect) {
        let color = ui.visuals().weak_text_color();
        let right = entry.right() - ui.spacing().button_padding.x;
        let at = |g: &std::sync::Arc<egui::Galley>, center: f32| {
            let pos = egui::pos2(center - g.size().x / 2.0, entry.center().y - g.size().y / 2.0);
            ui.painter().galley(pos, g.clone(), color);
        };
        let mut x = right - self.key_width();
        if let Some(k) = &self.key {
            at(k, x + self.key_width() / 2.0);
        }
        for sign in self.signs.iter().rev() {
            x -= SIGN_CELL;
            at(sign, x + SIGN_CELL / 2.0);
        }
    }
}

/// Check box menu entry with a shortcut in the same column as the other entries.
fn check_item(ui: &mut egui::Ui, on: &mut bool, label: &str, shortcut: &str) -> egui::Response {
    let parts = ShortcutParts::new(ui, shortcut);
    // Trailing space keeps the menu wide enough for label and shortcut.
    let gap = (parts.width() / ui.fonts(|f| f.glyph_width(&egui::TextStyle::Button.resolve(ui.style()), ' '))).ceil() as usize;
    let response = ui.checkbox(on, format!("{label}{}", " ".repeat(gap + 2)));
    let row = egui::Rect::from_x_y_ranges(response.rect.left()..=ui.max_rect().right(), response.rect.y_range());
    parts.paint(ui, row);
    response
}

/// Modifier of the Alt+letter and Alt+digit commands. On macOS Option types characters, so Control.
pub(crate) fn alt_command() -> Modifiers {
    if crate::ui::MAC {
        Modifiers::CTRL
    } else {
        Modifiers::ALT
    }
}

const ICON_FAMILY: &str = "icons";

/// A toggle for a view option; its icon is always drawn with lines (`t` tree, `n` line numbers,
/// `w` word wrap, `s` whitespace, `e` line endings). The button looks pressed while the option is on.
fn view_toggle(ui: &mut egui::Ui, kind: char, tip: &str, on: bool) -> bool {
    let response = ui.add(egui::Button::new("").selected(on).min_size(egui::vec2(34.0, 28.0))).on_hover_text(crate::ui::keys(tip));
    let c = response.rect.center();
    let col = ui.style().interact_selectable(&response, on).fg_stroke.color;
    let p = ui.painter();
    let st = egui::Stroke::new(1.5_f32, col);
    let at = |dx: f32, dy: f32| c + egui::vec2(dx, dy);
    let bar = |x0: f32, x1: f32, y: f32| p.line_segment([at(x0, y), at(x1, y)], st);
    match kind {
        't' => {
            p.rect_stroke(egui::Rect::from_min_max(at(-2.5, -6.0), at(2.5, -2.0)), 1.0, st);
            p.line_segment([at(0.0, -2.0), at(0.0, 1.0)], st);
            p.line_segment([at(-4.5, 1.0), at(4.5, 1.0)], st);
            p.line_segment([at(-4.5, 1.0), at(-4.5, 3.0)], st);
            p.line_segment([at(4.5, 1.0), at(4.5, 3.0)], st);
            p.rect_stroke(egui::Rect::from_min_max(at(-7.0, 3.0), at(-2.0, 7.0)), 1.0, st);
            p.rect_stroke(egui::Rect::from_min_max(at(2.0, 3.0), at(7.0, 7.0)), 1.0, st);
        }
        'n' => {
            for (i, y) in [-4.5_f32, 0.0, 4.5].into_iter().enumerate() {
                p.line_segment([at(-6.5, y - 1.5), at(-6.5, y + 1.5)], st);
                bar(-3.0, if i == 1 { 4.0 } else { 6.5 }, y);
            }
        }
        'w' => {
            bar(-6.5, 6.5, -4.5);
            p.line_segment([at(-6.5, 0.0), at(4.0, 0.0)], st);
            p.line_segment([at(4.0, 0.0), at(6.5, 1.5)], st);
            p.line_segment([at(6.5, 1.5), at(4.0, 3.5)], st);
            p.line_segment([at(4.0, 3.5), at(-1.0, 3.5)], st);
            p.line_segment([at(-1.0, 3.5), at(0.5, 2.0)], st);
            p.line_segment([at(-1.0, 3.5), at(0.5, 5.0)], st);
        }
        's' => {
            for x in [-5.0_f32, -1.5, 2.0] {
                p.circle_filled(at(x, 0.0), 1.1, col);
            }
            p.line_segment([at(5.0, -3.0), at(5.0, 3.0)], st);
            p.line_segment([at(5.0, 3.0), at(3.0, 1.0)], st);
            p.line_segment([at(5.0, 3.0), at(7.0, 1.0)], st);
        }
        _ => {
            p.line_segment([at(5.5, -5.0), at(5.5, 2.0)], st);
            p.line_segment([at(5.5, 2.0), at(-5.5, 2.0)], st);
            p.line_segment([at(-5.5, 2.0), at(-2.5, -1.0)], st);
            p.line_segment([at(-5.5, 2.0), at(-2.5, 5.0)], st);
        }
    }
    response.clicked()
}

/// Flat icon button from Segoe Fluent Icons. Without that font (macOS, Linux) the same glyph code
/// is drawn with lines, so the bar always shows icons.
/// A dot that says whether the live check found problems: green, or red with their number.
fn check_light(ui: &mut egui::Ui, count: usize) -> bool {
    let color = if count == 0 { egui::Color32::from_rgb(46, 160, 67) } else { egui::Color32::from_rgb(224, 62, 62) };
    let text = if count == 0 { "\u{25CF}".to_owned() } else { format!("\u{25CF} {}", count.min(999)) };
    let tip = match count {
        0 => "Check: no problems".to_owned(),
        1 => "Check: 1 problem, click to go there".to_owned(),
        n => format!("Check: {n} problems, click to go to the first"),
    };
    ui.add(egui::Button::new(egui::RichText::new(text).color(color)).frame(false).min_size(egui::vec2(28.0, 28.0))).on_hover_text(tip).clicked()
}

fn icon_button(ui: &mut egui::Ui, glyph: char, tip: &str, enabled: bool, selected: bool) -> bool {
    let has_icons = ui.fonts(|f| f.families().contains(&egui::FontFamily::Name(ICON_FAMILY.into())));
    let text = if has_icons {
        egui::RichText::new(glyph.to_string()).family(egui::FontFamily::Name(ICON_FAMILY.into())).size(16.0)
    } else {
        egui::RichText::new("")
    };
    let b = egui::Button::new(text).selected(selected).min_size(egui::vec2(34.0, 28.0));
    let response = ui.add_enabled(enabled, b).on_hover_text(crate::ui::keys(tip)).on_disabled_hover_text(crate::ui::keys(tip));
    if !has_icons {
        let color = if enabled { ui.style().interact(&response).fg_stroke.color } else { ui.visuals().weak_text_color() };
        paint_icon(ui.painter(), response.rect.center(), glyph, color);
    }
    response.clicked()
}

/// Line drawing of the action bar glyphs (Segoe Fluent codes), 16 px box around `c`.
fn paint_icon(painter: &egui::Painter, c: egui::Pos2, glyph: char, color: egui::Color32) {
    use std::f32::consts::PI;
    let s = egui::Stroke::new(1.5_f32, color);
    let at = |dx: f32, dy: f32| c + egui::vec2(dx, dy);
    // Arc of the undo/redo arrow: centre (0, 1.5), radius 4.5, from angle `from` to `to`.
    let arc = |from: f32, to: f32| -> Vec<egui::Pos2> {
        (0..=12).map(|i| {
            let t = from + (to - from) * i as f32 / 12.0;
            at(4.5 * t.cos(), 1.5 - 4.5 * t.sin())
        }).collect()
    };
    match glyph {
        '\u{E756}' => {
            // Command palette: a prompt and a cursor.
            painter.line_segment([at(-6.0, -4.0), at(-2.0, 0.0)], s);
            painter.line_segment([at(-2.0, 0.0), at(-6.0, 4.0)], s);
            painter.line_segment([at(0.0, 4.5), at(6.0, 4.5)], s);
        }
        '\u{E721}' => {
            // Find: magnifier.
            painter.circle_stroke(at(-1.5, -1.5), 4.5, s);
            painter.line_segment([at(1.8, 1.8), at(5.5, 5.5)], s);
        }
        '\u{E8FD}' => {
            // Format: lines at two indents.
            for (dx, y) in [(-6.0, -5.0), (-2.0, -1.5), (-2.0, 2.0), (-6.0, 5.5)] {
                painter.line_segment([at(dx, y), at(6.0, y)], s);
            }
        }
        '\u{E81C}' => {
            // Follow: arrow down into a base line.
            painter.line_segment([at(0.0, -6.0), at(0.0, 4.0)], s);
            painter.line_segment([at(-3.5, 0.5), at(0.0, 4.0)], s);
            painter.line_segment([at(3.5, 0.5), at(0.0, 4.0)], s);
            painter.line_segment([at(-5.0, 6.5), at(5.0, 6.5)], s);
        }
        '\u{E8A1}' => {
            // Column mode: a box with a vertical column split.
            painter.rect_stroke(egui::Rect::from_min_max(at(-5.5, -5.0), at(5.5, 5.0)), 1.0, s);
            painter.line_segment([at(-1.8, -5.0), at(-1.8, 5.0)], s);
            painter.line_segment([at(1.8, -5.0), at(1.8, 5.0)], s);
        }
        '\u{E7A7}' | '\u{E7A6}' => {
            // Undo (arc ends on the left) and redo (arc ends on the right), each with an arrow head.
            let undo = glyph == '\u{E7A7}';
            let (pts, end) = if undo { (arc(0.0, PI), at(-4.5, 1.5)) } else { (arc(PI, 0.0), at(4.5, 1.5)) };
            painter.add(egui::Shape::line(pts, s));
            painter.line_segment([end, end + egui::vec2(-3.0, -3.0)], s);
            painter.line_segment([end, end + egui::vec2(3.0, -3.0)], s);
        }
        '\u{E74E}' => {
            // Save: floppy disk.
            painter.rect_stroke(egui::Rect::from_min_max(at(-5.5, -5.5), at(5.5, 5.5)), 1.0, s);
            painter.rect_stroke(egui::Rect::from_min_max(at(-3.0, -5.5), at(3.0, -2.0)), 0.0, s);
            painter.rect_stroke(egui::Rect::from_min_max(at(-3.5, 1.0), at(3.5, 5.5)), 0.0, s);
        }
        _ => {}
    }
}

/// Only the embedded font: tests (and the fallback) need nothing from the system.
pub(crate) fn embedded_fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::empty();
    fonts.font_data.insert("hack".into(), egui::FontData::from_static(include_bytes!("../../assets/fonts/Hack-Regular.ttf")));
    fonts.families.insert(egui::FontFamily::Proportional, vec!["hack".into()]);
    fonts.families.insert(egui::FontFamily::Monospace, vec!["hack".into()]);
    fonts
}

/// A context with fonts, ready for headless frames in tests.
#[cfg(test)]
pub(crate) fn test_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.set_fonts(embedded_fonts());
    let _ = ctx.run(egui::RawInput::default(), |_| {});
    ctx
}

/// Interface font: Segoe UI on Windows, the system font (San Francisco, with the key signs of the
/// system menus) on macOS; the first that is there. Without one the interface would fall back to
/// the wide Hack, and menu entries would wrap onto two lines.
#[cfg(target_os = "macos")]
const UI_FONTS: &[&str] = &["/System/Library/Fonts/SFNS.ttf", "/System/Library/Fonts/Supplemental/Arial.ttf"];
#[cfg(not(target_os = "macos"))]
const UI_FONTS: &[&str] = &[r"C:\Windows\Fonts\segoeui.ttf"];

/// System fonts for symbols the interface and documents need and the interface font lacks. On macOS:
/// submenu arrows (only STIX has them), the menu and check box signs, and the close cross.
#[cfg(target_os = "macos")]
const FALLBACK_FONTS: &[(&str, &str)] = &[
    ("symbols", "/System/Library/Fonts/Apple Symbols.ttf"),
    ("menlo", "/System/Library/Fonts/Menlo.ttc"),
    ("math", "/System/Library/Fonts/Supplemental/STIXTwoMath.otf"),
];
#[cfg(target_os = "windows")]
const FALLBACK_FONTS: &[(&str, &str)] = &[("emoji", r"C:\Windows\Fonts\seguiemj.ttf"), ("symbols", r"C:\Windows\Fonts\seguisym.ttf")];
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const FALLBACK_FONTS: &[(&str, &str)] = &[("symbols", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"), ("symbols2", "/usr/share/fonts/TTF/DejaVuSans.ttf"), ("symbols3", "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf")];

/// Fonts: Segoe UI for interface text (what Windows apps use) when present, the small embedded
/// Hack for code and as the fallback, and the system emoji/symbol fonts for missing glyphs.
/// (egui's bundled emoji and Ubuntu fonts are not built in: they cost 1.1 MB.)
pub(crate) fn install_system_font(ctx: &egui::Context) {
    use egui::FontFamily::{Monospace, Proportional};
    let mut fonts = embedded_fonts();
    let mut prop: Vec<String> = Vec::new();
    for file in ["SegoeIcons.ttf", "segmdl2.ttf"] {
        if let Ok(b) = std::fs::read(format!(r"C:\Windows\Fonts\{file}")) {
            fonts.font_data.insert("icons".into(), egui::FontData::from_owned(b));
            fonts.families.insert(egui::FontFamily::Name(ICON_FAMILY.into()), vec!["icons".into()]);
            break;
        }
    }
    if let Some(bytes) = UI_FONTS.iter().find_map(|p| std::fs::read(p).ok()) {
        fonts.font_data.insert("segoe".into(), egui::FontData::from_owned(bytes));
        prop.push("segoe".into());
    }
    let mut fallback: Vec<String> = Vec::new();
    for &(key, path) in FALLBACK_FONTS {
        if let Ok(b) = std::fs::read(path) {
            fonts.font_data.insert(key.into(), egui::FontData::from_owned(b));
            fallback.push(key.into());
        }
    }
    for (key, bytes) in scripts::loaded_fonts() {
        fonts.font_data.insert(key.clone(), egui::FontData::from_owned(bytes));
        fallback.push(key);
    }
    prop.push("hack".into());
    prop.extend(fallback.iter().cloned());
    let mut mono = vec!["hack".to_owned()];
    mono.extend(fallback);
    fonts.families.insert(Proportional, prop);
    fonts.families.insert(Monospace, mono);
    ctx.set_fonts(fonts);
}

/// Windows 11 look: 14 px Segoe UI, 32 px bar rows, 4 px control corners.
/// The editor font is separate and zoomable.
fn apply_style(ctx: &egui::Context) {
    use egui::{FontFamily, FontId, Margin, Rounding, TextStyle};
    install_system_font(ctx);
    crate::ui::set_key_symbols(FALLBACK_FONTS.iter().any(|&(key, path)| key.starts_with("symbols") && Path::new(path).exists()));
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Heading, FontId::new(18.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(14.0, FontFamily::Monospace)),
        ]
        .into();
        let sp = &mut style.spacing;
        sp.item_spacing = egui::vec2(8.0, 4.0);
        sp.button_padding = egui::vec2(12.0, 7.0);
        sp.menu_width = 230.0;
        sp.interact_size = egui::vec2(24.0, 28.0);
        sp.menu_margin = Margin::symmetric(6.0, 4.0);
        sp.window_margin = Margin::same(12.0);
        let v = &mut style.visuals;
        v.window_rounding = Rounding::same(8.0);
        v.menu_rounding = Rounding::same(8.0);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.rounding = Rounding::same(4.0);
        }
    });
}

/// The app icon for the window and taskbar (128 x 128 RGBA, drawn from `assets/icon/txtkit.svg`).
pub(crate) fn window_icon() -> egui::IconData {
    egui::IconData { rgba: include_bytes!("../../assets/icon/txtkit-128.rgba").to_vec(), width: 128, height: 128 }
}

pub fn run(opts: Options) -> eframe::Result<()> {
    let (w, h) = if opts.settings.window_w >= 320.0 { (opts.settings.window_w, opts.settings.window_h) } else { (900.0, 600.0) };
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_icon(window_icon()).with_inner_size([w, h]).with_min_inner_size([320.0, 200.0]).with_maximized(opts.settings.window_maximized),
        ..Default::default()
    };
    eframe::run_native(
        "txtkit",
        native,
        Box::new(move |cc| {
            cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
            apply_style(&cc.egui_ctx);
            #[cfg(target_os = "macos")]
            crate::ui::macos_quit::install();
            Ok(Box::new(App::new(&cc.egui_ctx, opts)))
        }),
    )
}
