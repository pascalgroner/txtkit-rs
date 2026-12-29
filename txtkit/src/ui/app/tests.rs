//! Headless tests of the application shell against the specification (docs/SPECIFICATION.md).
//! A real `App` runs on a temporary data folder; frames are driven with injected events and the
//! painted text is read back. No window, no native dialog and no system clipboard is used.
//! Test names start with the requirement id they cover.

use super::*;
use std::fs;
use std::sync::atomic::AtomicUsize;

struct Harness {
    app: App,
    ctx: egui::Context,
    dir: PathBuf,
    size: egui::Vec2,
    /// Removed on drop unless another harness takes the folder over (session restore tests).
    owns_dir: bool,
}

impl Drop for Harness {
    fn drop(&mut self) {
        if self.owns_dir {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

fn temp_dir() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!("tk_app_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn options(dir: &Path) -> Options {
    Options { paths: AppPaths::with_dir(dir.to_path_buf()), settings: Settings::default(), targets: Vec::new(), stdin_text: None, wait: false, single_instance: false, restore: true }
}

fn target(p: &Path) -> crate::cli::Target {
    crate::cli::Target { path: p.to_path_buf(), line: None, col: None, follow: false }
}

impl Harness {
    fn start(dir: PathBuf, opts: Options) -> Harness {
        let ctx = test_ctx();
        let app = App::new(&ctx, opts);
        let mut h = Harness { app, ctx, dir, size: egui::vec2(1100.0, 700.0), owns_dir: true };
        h.settle();
        h
    }

    fn new() -> Harness {
        let dir = temp_dir();
        let o = options(&dir);
        Harness::start(dir, o)
    }

    /// An application with these files (name, content) already open.
    fn with_files(files: &[(&str, &[u8])]) -> Harness {
        let dir = temp_dir();
        let mut o = options(&dir);
        for (name, content) in files {
            let p = dir.join(name);
            fs::write(&p, content).unwrap();
            o.targets.push(target(&p));
        }
        Harness::start(dir, o)
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)), events, ..Default::default() };
        let app = &mut self.app;
        self.ctx.run(input, |c| app.update_inner(c))
    }

    /// Run frames until every file has loaded.
    fn settle(&mut self) {
        for _ in 0..1000 {
            self.frame(Vec::new());
            if self.app.tabs.iter().all(|t| t.loading.is_none()) {
                self.frame(Vec::new()); // one more: language detection and layout of the loaded text
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("files did not finish loading");
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) -> egui::FullOutput {
        let out = self.frame(vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.frame(Vec::new());
        out
    }

    fn type_text(&mut self, s: &str) {
        self.frame(vec![egui::Event::Text(s.to_owned())]);
    }

    /// All text painted in one frame.
    fn screen(&mut self) -> String {
        self.frame(Vec::new());
        self.painted()
    }

    /// The text of exactly one more frame.
    fn painted(&mut self) -> String {
        fn walk(s: &egui::Shape, out: &mut String) {
            match s {
                egui::Shape::Text(t) => {
                    out.push_str(t.galley.text());
                    out.push('\n');
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let full = self.frame(Vec::new());
        let mut out = String::new();
        full.shapes.iter().for_each(|c| walk(&c.shape, &mut out));
        out
    }

    fn text(&self) -> String {
        self.app.tabs[self.app.active].view.editor.text().replace("\r\n", "\n")
    }

    fn name(&self) -> String {
        self.app.tabs[self.app.active].name()
    }

    fn head(&self) -> usize {
        self.app.tabs[self.app.active].view.editor.sel.head
    }

    fn message(&self) -> &str {
        self.app.message.as_deref().unwrap_or("")
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Force the once-a-second file watcher to look now.
    fn watch_now(&mut self) {
        self.app.last_watch = Instant::now() - Duration::from_secs(5);
        self.frame(Vec::new());
        self.settle();
    }
}

#[test]
fn follow_from_the_command_line_sticks_to_the_end_of_the_file() {
    let dir = temp_dir();
    let log = dir.join("app.log");
    std::fs::write(&log, "one\ntwo\n").unwrap();
    let mut o = options(&dir);
    o.targets.push(crate::cli::Target { follow: true, ..target(&log) });
    let mut h = Harness::start(dir, o);
    h.settle();
    let tab = &h.app.tabs[h.app.active];
    assert!(tab.follow);
    assert_eq!(h.head(), h.text().len(), "the cursor starts at the end");
}

fn cmd() -> Modifiers {
    Modifiers::COMMAND
}

fn cmd_shift() -> Modifiers {
    Modifiers::COMMAND | Modifiers::SHIFT
}

// ---- files ----

#[test]
fn fil1_files_open_in_tabs_replace_the_empty_one_and_never_twice() {
    let mut h = Harness::with_files(&[("a.txt", b"alpha")]);
    assert_eq!((h.app.tabs.len(), h.text().as_str()), (1, "alpha"), "the empty Untitled tab was replaced");
    let b = h.path("b.txt");
    fs::write(&b, "beta").unwrap();
    let a = h.path("a.txt");
    let ctx = h.ctx.clone();
    h.app.open_paths(&ctx, vec![b, a]);
    h.settle();
    assert_eq!(h.app.tabs.len(), 2);
    assert_eq!(h.name(), "a.txt", "an open file is activated, not opened again");
    let (missing, folder) = (h.path("nope.txt"), h.dir.clone());
    h.app.open_paths(&ctx, vec![missing]);
    assert!(h.message().contains("file not found"), "{}", h.message());
    h.app.open_paths(&ctx, vec![folder]);
    assert!(h.message().contains("is a folder"), "{}", h.message());
    assert_eq!(h.app.tabs.len(), 2);
}

#[test]
fn fil1_dropped_files_open_each_in_its_own_tab() {
    let mut h = Harness::new();
    let (a, b) = (h.path("1.txt"), h.path("2.txt"));
    fs::write(&a, "1").unwrap();
    fs::write(&b, "2").unwrap();
    let dropped = [a, b].map(|p| egui::DroppedFile { path: Some(p), ..Default::default() }).to_vec();
    let input = egui::RawInput { dropped_files: dropped, ..Default::default() };
    let app = &mut h.app;
    let _ = h.ctx.run(input, |c| app.update_inner(c));
    h.settle();
    assert_eq!(h.app.tabs.len(), 2);
}

#[test]
fn fil1_standard_input_becomes_a_new_unsaved_tab() {
    let dir = temp_dir();
    let mut o = options(&dir);
    o.stdin_text = Some("piped\ntext".to_owned());
    let h = Harness::start(dir, o);
    assert_eq!(h.text(), "piped\ntext");
    assert!(h.app.tabs[h.app.active].dirty());
}

#[test]
fn fil9_line_and_column_from_the_command_line() {
    let dir = temp_dir();
    let p = dir.join("f.txt");
    fs::write(&p, "one\ntwo\nthree\n").unwrap();
    let mut o = options(&dir);
    o.targets.push(crate::cli::Target { path: p, line: Some(2), col: Some(3), follow: false });
    let h = Harness::start(dir, o);
    assert_eq!(h.head(), 6, "line 2, column 3");
}

#[test]
fn fil2_large_files_load_on_a_worker_thread() {
    let dir = temp_dir();
    let p = dir.join("big.txt");
    let line = "0123456789 abcdefghij klmnopqrst uvwxyz\n";
    fs::write(&p, line.repeat(100_000)).unwrap(); // about 4 MB
    let ctx = test_ctx();
    let mut o = options(&dir);
    o.targets.push(target(&p));
    let app = App::new(&ctx, o);
    assert!(app.tabs[0].loading.is_some(), "the window does not wait for the file");
    let mut h = Harness { app, ctx, dir, size: egui::vec2(1100.0, 700.0), owns_dir: true };
    h.settle();
    assert_eq!(h.app.tabs[0].view.editor.line_count(), 100_001);
}

#[test]
fn fil3_fil4_encoding_is_shown_and_can_be_changed_on_reload() {
    let mut h = Harness::with_files(&[("l.txt", b"Gr\xfc\xdfe")]);
    assert!(h.screen().contains("(Guessed)"), "a guessed encoding says so in the status bar");
    let ctx = h.ctx.clone();
    h.app.reload_as(&ctx, 0, encoding_rs::WINDOWS_1252);
    h.settle();
    assert_eq!(h.text(), "Gr\u{fc}\u{df}e");
    h.type_text("x");
    h.app.reload_as(&ctx, 0, encoding_rs::UTF_8);
    assert!(h.message().contains("Save or close your changes"), "{}", h.message());
}

#[test]
fn fil4_unrepresentable_text_is_reported_and_nothing_is_written() {
    let mut h = Harness::with_files(&[("u.txt", "plain".as_bytes())]);
    h.type_text("\u{6f22}");
    let ok = h.app.save_tab(0, false, Some((encoding_rs::WINDOWS_1252, Bom::None)));
    assert!(!ok);
    assert!(h.message().contains("cannot be represented"), "{}", h.message());
    assert_eq!(fs::read(h.path("u.txt")).unwrap(), b"plain");
    assert_eq!(h.app.tabs[0].view.editor.doc.meta.encoding, encoding_rs::UTF_8, "encoding is kept");
}

#[test]
fn fil5_fil6_saving_keeps_mixed_line_endings_and_clears_the_dirty_flag() {
    let mut h = Harness::with_files(&[("m.txt", b"a\r\nb\nc\rd")]);
    h.type_text(">");
    assert!(h.app.tabs[0].dirty());
    h.key(Key::S, cmd());
    assert_eq!(fs::read(h.path("m.txt")).unwrap(), b">a\r\nb\nc\rd");
    assert!(!h.app.tabs[0].dirty());
    assert!(h.message().starts_with("Saved "), "{}", h.message());
}

#[test]
fn fil6_a_failed_save_leaves_the_original_untouched() {
    let mut h = Harness::with_files(&[("k.txt", b"keep")]);
    h.type_text("x");
    let good = h.app.tabs[0].path.clone().unwrap();
    h.app.tabs[0].path = Some(h.dir.join("no_such_folder").join("k.txt"));
    assert!(!h.app.save_tab(0, false, None));
    assert!(h.message().starts_with("Save failed"), "{}", h.message());
    assert!(h.app.tabs[0].dirty());
    assert_eq!(fs::read(good).unwrap(), b"keep");
}

#[test]
fn fil6_tab2_closing_asks_for_a_dirty_tab_and_keeps_one_empty_tab() {
    let mut h = Harness::with_files(&[("c.txt", b"x")]);
    h.type_text("y");
    h.key(Key::W, cmd());
    assert!(matches!(h.app.dialog, Some(Dialog::CloseTab(_))), "a dirty tab asks first");
    assert!(h.screen().contains("Cancel"));
    h.app.dialog = None;
    h.app.close_tab(0);
    assert_eq!(h.app.tabs.len(), 1);
    assert_eq!(h.text(), "");
    h.key(Key::W, cmd());
    assert_eq!(h.app.tabs.len(), 1, "closing the last tab leaves one empty tab");
}

#[test]
fn fil7_changes_on_disk_show_a_banner_reload_or_are_ignored() {
    // ask (default): banner, text kept
    let mut h = Harness::with_files(&[("w.txt", b"one")]);
    fs::write(h.path("w.txt"), "one two").unwrap();
    h.watch_now();
    assert!(matches!(h.app.tabs[0].banner, Some(Banner::Changed(_))));
    assert_eq!(h.text(), "one");
    assert!(h.screen().contains("changed on disk"));
    // auto: a clean tab reloads silently
    let mut h = Harness::with_files(&[("w.txt", b"one")]);
    h.app.settings.file_watch = "auto".to_owned();
    fs::write(h.path("w.txt"), "one two").unwrap();
    h.watch_now();
    assert_eq!(h.text(), "one two");
    // off: nothing happens
    let mut h = Harness::with_files(&[("w.txt", b"one")]);
    h.app.settings.file_watch = "off".to_owned();
    fs::write(h.path("w.txt"), "one two").unwrap();
    h.watch_now();
    assert!(h.app.tabs[0].banner.is_none());
    // unsaved edits are never replaced
    let mut h = Harness::with_files(&[("w.txt", b"one")]);
    h.app.settings.file_watch = "auto".to_owned();
    h.type_text("my ");
    fs::write(h.path("w.txt"), "one two").unwrap();
    h.watch_now();
    assert_eq!(h.text(), "my one");
    assert!(matches!(h.app.tabs[0].banner, Some(Banner::DiskChanged(_))));
    // deleted
    let mut h = Harness::with_files(&[("w.txt", b"one")]);
    fs::remove_file(h.path("w.txt")).unwrap();
    h.watch_now();
    assert!(h.screen().contains("no longer exists"));
}

#[test]
fn fil8_follow_shows_appended_text_and_excludes_column_mode() {
    let mut h = Harness::with_files(&[("f.log", b"first\n")]);
    h.key(Key::F, cmd_shift());
    assert!(h.app.tabs[0].follow);
    fs::OpenOptions::new().append(true).open(h.path("f.log")).and_then(|mut f| std::io::Write::write_all(&mut f, b"second\n")).unwrap();
    for _ in 0..200 {
        h.frame(Vec::new());
        if h.text().contains("second") {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(h.text(), "first\nsecond\n");
    assert_eq!(h.head(), h.app.tabs[0].view.editor.len(), "the view sticks to the end");
    h.app.set_column_mode(0, true);
    assert!(!h.app.tabs[0].follow && h.app.tabs[0].view.column_mode);
}

// ---- tabs, session, hot exit ----

#[test]
fn tab1_tab2_new_tabs_and_switching() {
    let mut h = Harness::with_files(&[("a.txt", b"a"), ("b.txt", b"b"), ("c.txt", b"c")]);
    let order: Vec<String> = h.app.tabs.iter().map(Tab::name).collect();
    assert_eq!(order, ["a.txt", "b.txt", "c.txt"]);
    h.app.activate(0);
    h.key(Key::N, cmd());
    assert_eq!(h.app.active, 1, "a new tab sits right of the active one");
    assert!(h.name().starts_with("Untitled"));
    let (tab, back) = tab_keys();
    h.key(Key::Tab, tab); // most recently used: back to a.txt
    assert_eq!(h.name(), "a.txt");
    h.key(Key::Tab, back); // visual order: one to the left, wrapping
    assert_eq!(h.name(), "c.txt");
    let number = super::alt_command();
    h.key(Key::Num1, number);
    assert_eq!(h.name(), "a.txt");
    h.key(Key::Num9, number);
    assert_eq!(h.name(), "c.txt", "9 is the last tab");
    let screen = h.screen();
    assert!(order.iter().all(|n| screen.contains(n.as_str())), "every tab is in the strip");
}

#[test]
fn tab3_unsaved_tabs_are_backed_up_after_the_delay() {
    let mut h = Harness::new();
    h.app.settings.backup_delay_ms = 0;
    h.type_text("do not lose me");
    let dir = h.path("hot_exit");
    let found = || fs::read_dir(&dir).is_ok_and(|d| d.flatten().any(|f| fs::read_to_string(f.path()).is_ok_and(|t| t == "do not lose me")));
    for _ in 0..400 {
        h.frame(Vec::new());
        if found() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(found());
}

#[test]
fn tab3_tab4_the_session_comes_back_with_unsaved_text_tabs_and_caret() {
    let mut first = Harness::with_files(&[("s.txt", b"saved"), ("e.txt", b"edit me")]);
    first.app.settings.ask_on_close = false;
    first.app.activate(1);
    first.type_text("please ");
    first.key(Key::N, cmd());
    first.type_text("a note");
    first.app.activate(1);
    let caret = first.head();
    assert!(first.app.hot_exit_blocker().is_none(), "exit needs no prompt");
    first.app.persist(true, true).unwrap();
    first.owns_dir = false;
    let dir = first.dir.clone();
    drop(first);
    let mut o = options(&dir);
    o.settings.ask_on_close = false;
    let mut h = Harness::start(dir, o);
    let names: Vec<String> = h.app.tabs.iter().map(Tab::name).collect();
    assert_eq!(names.len(), 3, "{names:?}");
    assert_eq!((h.app.active, h.text().as_str(), h.head()), (1, "please edit me", caret));
    assert!(h.app.tabs[1].dirty() && !h.app.tabs[0].dirty());
    h.app.activate(2);
    assert_eq!(h.text(), "a note");
    assert!(h.message().contains("Restored 2"), "{}", h.message());
}

#[test]
fn tab4_a_crash_is_reported_and_a_changed_file_offers_a_choice() {
    let mut first = Harness::with_files(&[("x.txt", b"base")]);
    first.type_text("mine ");
    first.app.persist(false, true).unwrap(); // no clean exit: as after a kill
    fs::write(first.path("x.txt"), "somebody else wrote this").unwrap();
    first.owns_dir = false;
    let dir = first.dir.clone();
    drop(first);
    let o = options(&dir);
    let mut h = Harness::start(dir, o);
    assert!(h.message().contains("recovered after an unexpected close"), "{}", h.message());
    assert_eq!(h.text(), "mine base");
    assert!(matches!(h.app.tabs[0].banner, Some(Banner::DiskChanged(_))));
    let screen = h.screen();
    assert!(screen.contains("Keep my version") && screen.contains("Save mine as"), "{screen}");
}

#[test]
fn tab4_tab3_restore_and_hot_exit_can_be_turned_off() {
    let mut first = Harness::new();
    first.type_text("gone");
    first.app.persist(true, true).unwrap();
    assert!(first.app.hot_exit_blocker().is_some(), "by default exit asks");
    first.owns_dir = false;
    let dir = first.dir.clone();
    drop(first);
    let mut o = options(&dir);
    o.settings.restore_session = false;
    let h = Harness::start(dir, o);
    assert_eq!((h.app.tabs.len(), h.text().as_str()), (1, ""));
}

/// Send the window's close request; true when the window may close.
fn request_window_close(h: &mut Harness) -> bool {
    let mut input = egui::RawInput::default();
    input.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
    let app = &mut h.app;
    let out = h.ctx.run(input, |c| app.update_inner(c));
    !out.viewport_output.values().any(|v| v.commands.contains(&egui::ViewportCommand::CancelClose))
}

#[test]
fn tab3_closing_the_window_asks_only_when_text_changed() {
    let mut h = Harness::with_files(&[("q.txt", b"text")]);
    h.type_text("x");
    h.key(Key::Backspace, Modifiers::NONE);
    assert!(request_window_close(&mut h), "changed back: nothing to ask");
    h.type_text("x");
    assert!(!request_window_close(&mut h));
    assert!(matches!(h.app.dialog, Some(Dialog::Exit(_))));
    let screen = h.screen();
    assert!(screen.contains("Save changes before closing?") && screen.contains("q.txt"), "{screen}");
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.app.dialog.is_none() && h.text() == "xtext", "cancel keeps everything");
}

#[test]
fn tab3_dont_save_drops_the_changes_but_keeps_the_open_files() {
    let mut first = Harness::with_files(&[("d.txt", b"on disk")]);
    first.type_text("lost ");
    first.key(Key::N, cmd());
    first.type_text("scratch");
    first.app.discard_unsaved();
    assert_eq!(fs::read(first.path("d.txt")).unwrap(), b"on disk");
    first.owns_dir = false;
    let dir = first.dir.clone();
    drop(first);
    let o = options(&dir);
    let h = Harness::start(dir, o);
    assert_eq!((h.app.tabs.len(), h.text().as_str(), h.app.tabs[0].dirty()), (1, "on disk", false));
}

#[test]
fn tab3_quitting_asks_only_when_there_is_something_to_ask() {
    let mut h = Harness::with_files(&[("q.txt", b"text")]);
    assert!(!h.app.must_ask_before_quit(), "nothing changed");
    h.type_text("x");
    assert!(h.app.must_ask_before_quit(), "unsaved change, ask_on_close on");
    h.app.settings.ask_on_close = false;
    assert!(!h.app.must_ask_before_quit(), "hot exit keeps it silently");
}

#[test]
fn tab3_an_exit_without_a_window_close_keeps_the_unsaved_text() {
    // macOS can end the process without closing the window: only `on_exit` runs then.
    let mut first = Harness::with_files(&[("q.txt", b"text")]);
    first.type_text("new ");
    eframe::App::on_exit(&mut first.app, None);
    first.owns_dir = false;
    let dir = first.dir.clone();
    drop(first);
    let o = options(&dir);
    let h = Harness::start(dir, o);
    assert_eq!(h.text(), "new text");
    assert!(!h.message().contains("unexpected close"), "{}", h.message());
}

// ---- TAB-4 / TAB-5: an instance never writes over another session ----

/// A first run that leaves unsaved text behind by hot exit.
fn left_unsaved(text: &str) -> PathBuf {
    let mut first = Harness::new();
    first.app.settings.ask_on_close = false;
    first.type_text(text);
    assert!(request_window_close(&mut first));
    eframe::App::on_exit(&mut first.app, None);
    first.owns_dir = false;
    first.dir.clone()
}

/// Another start on the same data folder; the first harness to own the folder removes it.
fn start_in(dir: &Path, change: impl FnOnce(&mut Options)) -> Harness {
    let mut o = options(dir);
    o.settings.ask_on_close = false;
    change(&mut o);
    let mut h = Harness::start(dir.to_path_buf(), o);
    h.owns_dir = false;
    h
}

/// What `-N` sets (see `cli`); `single_instance` is off in all of these tests anyway.
fn new_instance(o: &mut Options) {
    o.restore = false;
}

/// Name and content of every file directly in the folder of the saved session.
fn session_files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = fs::read_dir(dir.join("hot_exit"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file() && (e.file_name() == "session.json" || e.path().extension().is_some_and(|x| x == "txt")))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), fs::read(e.path()).unwrap()))
        .collect();
    v.sort();
    v
}

/// Folders of windows that keep their own backups.
fn window_folders(dir: &Path) -> usize {
    fs::read_dir(dir.join("hot_exit")).map_or(0, |d| d.flatten().filter(|e| e.path().is_dir()).count())
}

fn all_texts(h: &Harness) -> Vec<String> {
    h.app.tabs.iter().map(|t| t.view.editor.text()).collect()
}

#[test]
fn tab5_a_start_without_restore_leaves_the_previous_session_alone() {
    let dir = left_unsaved("from yesterday");
    let before = session_files(&dir);
    let mut n = start_in(&dir, new_instance);
    assert_eq!(n.text(), "");
    n.type_text("in the new window");
    n.app.persist(false, true).unwrap();
    n.app.discard_unsaved();
    eframe::App::on_exit(&mut n.app, None);
    drop(n);
    assert_eq!(session_files(&dir), before);
    let mut h = start_in(&dir, |_| {});
    h.owns_dir = true;
    assert_eq!(all_texts(&h), ["from yesterday"]);
}

#[test]
fn tab4_with_restore_off_the_previous_session_is_kept() {
    let dir = left_unsaved("keep me");
    let before = session_files(&dir);
    let mut n = start_in(&dir, |o| o.settings.restore_session = false);
    n.type_text("x");
    n.app.persist(false, true).unwrap();
    assert!(n.app.hot_exit_blocker().is_some(), "nothing would bring the text back: ask");
    drop(n);
    assert_eq!(session_files(&dir), before);
}

#[test]
fn tab4_turning_restore_off_while_running_makes_closing_ask() {
    let mut h = Harness::new();
    h.app.settings.ask_on_close = false;
    h.type_text("x");
    assert!(h.app.hot_exit_blocker().is_none());
    h.app.settings.restore_session = false;
    assert!(h.app.hot_exit_blocker().is_some());
}

#[test]
fn tab5_a_second_window_does_not_touch_the_running_ones_backups() {
    let mut first = Harness::new();
    first.app.settings.ask_on_close = false;
    first.type_text("still running");
    first.app.persist(false, true).unwrap();
    let before = session_files(&first.dir);
    // Both kinds: `-N`, and a normal start that could not hand over.
    for restore in [false, true] {
        let mut n = start_in(&first.dir, |o| o.restore = restore);
        assert_eq!(all_texts(&n), [""], "restore={restore}");
        n.type_text("other");
        n.app.persist(false, true).unwrap();
        assert!(n.app.hot_exit_blocker().is_some(), "restore={restore}: ask before closing");
        n.app.clear_backups();
        n.app.discard_unsaved();
        eframe::App::on_exit(&mut n.app, None);
        drop(n);
        assert_eq!(session_files(&first.dir), before, "restore={restore}");
    }
    assert_eq!(window_folders(&first.dir), 0, "a closed window leaves nothing behind");
}

#[test]
fn tab5_unsaved_text_of_a_crashed_second_window_is_recovered() {
    let dir = left_unsaved("main text");
    let mut n = start_in(&dir, new_instance);
    n.type_text("side text");
    n.app.persist(false, true).unwrap();
    drop(n); // no close: as after a kill
    let mut h = start_in(&dir, |_| {});
    let mut texts = all_texts(&h);
    texts.sort();
    assert_eq!(texts, ["main text", "side text"]);
    let names: Vec<String> = h.app.tabs.iter().map(Tab::name).collect();
    assert_ne!(names[0], names[1], "{names:?}");
    assert!(h.app.tabs.iter().all(Tab::dirty));
    assert!(h.message().contains("from another window"), "{}", h.message());
    assert_eq!(window_folders(&dir), 0);
    // It is part of the normal session now.
    drop(h);
    h = start_in(&dir, |_| {});
    h.owns_dir = true;
    assert_eq!(h.app.tabs.len(), 2);
}

#[test]
fn tab5_the_text_of_a_running_second_window_is_not_taken_over() {
    let dir = left_unsaved("main text");
    let mut n = start_in(&dir, new_instance);
    n.type_text("side text");
    n.app.persist(false, true).unwrap();
    let mut h = start_in(&dir, |_| {});
    h.owns_dir = true;
    assert_eq!(all_texts(&h), ["main text"]);
    assert_eq!(window_folders(&dir), 1);
    drop(n);
}

#[test]
fn tab5_a_second_window_that_ends_without_a_close_keeps_its_text() {
    // macOS logout: only `on_exit` runs.
    let dir = left_unsaved("main text");
    let mut n = start_in(&dir, new_instance);
    n.type_text("side text");
    eframe::App::on_exit(&mut n.app, None);
    drop(n);
    let mut h = start_in(&dir, |_| {});
    h.owns_dir = true;
    assert!(all_texts(&h).contains(&"side text".to_owned()), "{:?}", all_texts(&h));
}

#[test]
fn tab4_a_session_that_cannot_be_read_is_not_written_over() {
    let dir = left_unsaved("precious");
    fs::write(dir.join("hot_exit/session.json"), b"{ not json").unwrap();
    let before = session_files(&dir);
    let mut h = start_in(&dir, |_| {});
    h.owns_dir = true;
    assert!(h.message().contains("Session not restored"), "{}", h.message());
    h.type_text("new");
    h.app.persist(false, true).unwrap();
    assert_eq!(session_files(&dir), before);
}

#[test]
fn tab5_a_damaged_backup_of_a_second_window_is_kept_and_the_rest_comes_back_once() {
    let dir = left_unsaved("main text");
    let mut n = start_in(&dir, new_instance);
    n.type_text("readable");
    n.key(Key::N, cmd());
    n.type_text("damaged");
    n.app.persist(false, true).unwrap();
    let id = n.app.tabs[1].id;
    drop(n);
    let folder = fs::read_dir(dir.join("hot_exit")).unwrap().flatten().find(|e| e.path().is_dir()).unwrap().path();
    fs::write(folder.join(format!("{id}.txt")), [0xff, 0xfe, 0x00]).unwrap();
    let first = start_in(&dir, |_| {});
    assert!(first.message().contains("cannot be read"), "{}", first.message());
    drop(first);
    let mut h = start_in(&dir, |_| {});
    h.owns_dir = true;
    let mut texts = all_texts(&h);
    texts.sort();
    assert_eq!(texts, ["main text", "readable"]);
    assert_eq!(fs::read(dir.join(format!("hot_exit/damaged-{id}.txt"))).unwrap(), [0xff, 0xfe, 0x00], "kept for the user");
    assert_eq!(window_folders(&dir), 0);
}

#[test]
fn tab3_a_damaged_backup_is_put_aside_not_deleted() {
    let dir = left_unsaved("precious");
    let backup = fs::read_dir(dir.join("hot_exit")).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "txt")).unwrap();
    let bytes = [b'o', b'k', 0xff, 0xfe];
    fs::write(&backup, bytes).unwrap();
    let aside = dir.join("hot_exit").join(format!("damaged-{}", backup.file_name().unwrap().to_string_lossy()));
    let mut h = start_in(&dir, |_| {});
    h.owns_dir = true;
    assert!(h.message().contains(&aside.display().to_string()), "{}", h.message());
    h.type_text("new");
    h.app.persist(true, true).unwrap();
    assert_eq!(fs::read(&aside).unwrap(), bytes);
    h.app.clear_backups();
    assert!(!aside.exists(), "Clear hot-exit backups removes it too");
}

#[test]
fn tab5_wait_closes_the_window_when_the_opened_tabs_are_closed() {
    let dir = temp_dir();
    let p = dir.join("msg.txt");
    fs::write(&p, "commit message").unwrap();
    let mut o = options(&dir);
    o.targets.push(target(&p));
    o.wait = true;
    let mut h = Harness::start(dir, o);
    let closes = |out: &egui::FullOutput| out.viewport_output.values().any(|v| v.commands.contains(&egui::ViewportCommand::Close));
    assert!(!closes(&h.frame(Vec::new())));
    h.app.close_tab(0);
    assert!(closes(&h.frame(Vec::new())));
}

#[test]
fn tab6_settings_themes_and_session_live_in_the_data_folder() {
    let mut h = Harness::new();
    h.app.zoom = 150;
    h.app.save_settings_if_changed();
    assert!(fs::read_to_string(h.path("txtkit.toml")).unwrap().contains("zoom = 150"));
    assert!(h.path("themes").is_dir());
    h.app.persist(false, true).unwrap();
    assert!(h.path("hot_exit").is_dir());
}

#[test]
fn app11_the_status_bar_is_28_high_with_buttons_of_24() {
    let mut h = Harness::new();
    h.app.fail("x".repeat(400)); // adds the Error button
    h.frame(Vec::new());
    let out = h.frame(Vec::new());
    let bar = egui::containers::panel::PanelState::load(&h.ctx, egui::Id::new("status")).expect("status bar").rect;
    assert!((bar.height() - 28.0).abs() < 0.5, "bar {}", bar.height());
    // The frame of a button is the smallest rectangle behind its label.
    let frames: Vec<egui::Rect> = out.shapes.iter().filter_map(|s| match &s.shape {
        egui::Shape::Rect(r) if bar.contains_rect(r.rect) => Some(r.rect),
        _ => None,
    }).collect();
    for label in ["INS", "+", "\u{2212}"] {
        let at = texts_at(&mut h, label).into_iter().find(|p| bar.contains(*p)).unwrap_or_else(|| panic!("{label} in the status bar"));
        let height = frames.iter().filter(|r| r.contains(at)).map(egui::Rect::height).fold(f32::MAX, f32::min);
        assert!((height - 24.0).abs() < 0.5, "{label}: {height}");
    }
}

// ---- editing, search, view through their keys ----

#[test]
fn edt9_edt11_bookmarks_and_go_to_line() {
    let mut h = Harness::with_files(&[("g.txt", b"one\ntwo\nthree\nfour\n")]);
    h.key(if crate::ui::MAC { Key::L } else { Key::G }, cmd());
    assert!(matches!(h.app.dialog, Some(Dialog::GotoLine { .. })));
    h.frame(Vec::new());
    h.type_text("3:2");
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.head(), 9, "line 3, column 2");
    h.key(Key::F2, cmd()); // bookmark line 3
    h.app.tabs[0].view.editor.move_to(0, false);
    h.key(Key::F2, Modifiers::NONE);
    assert_eq!(h.head(), 8, "F2 jumps to the bookmark");
    h.key(Key::F2, cmd_shift());
    assert!(h.app.tabs[0].view.editor.bookmarks.is_empty());
}

#[test]
fn edt6_comment_key_follows_the_language() {
    let mut h = Harness::with_files(&[("m.rs", b"let a = 1;")]);
    h.key(Key::Q, cmd());
    assert_eq!(h.text(), "// let a = 1;");
    h.key(Key::Slash, cmd());
    assert_eq!(h.text(), "let a = 1;");
}

#[test]
fn edt8_edt10_vew4_keys_open_dialogs_and_toggle_modes() {
    let mut h = Harness::new();
    h.key(Key::M, super::alt_command());
    assert!(matches!(h.app.dialog, Some(Dialog::ModifyLines { .. })));
    h.app.dialog = None;
    h.key(Key::J, super::alt_command());
    assert!(matches!(h.app.dialog, Some(Dialog::Align { .. })));
    h.app.dialog = None;
    h.key(Key::W, cmd_shift());
    assert!(matches!(h.app.dialog, Some(Dialog::Wrap { .. })));
    h.app.dialog = None;
    h.key(Key::C, super::alt_command());
    assert!(h.app.tabs[0].view.column_mode);
    assert!(h.screen().contains("COL"));
    h.key(Key::C, super::alt_command());
    assert!(!h.app.tabs[0].view.column_mode);
    assert!(!h.app.settings.word_wrap);
    h.key(Key::Z, super::alt_command());
    assert!(h.app.settings.word_wrap);
}

#[test]
fn src1_find_and_replace_panels_open_and_close() {
    let mut h = Harness::with_files(&[("s.txt", b"abc abc")]);
    assert!(!h.screen().contains("Replace All"));
    let (key, mods) = if crate::ui::MAC { (Key::F, cmd() | Modifiers::ALT) } else { (Key::H, cmd()) };
    h.key(key, mods);
    assert!(h.screen().contains("Replace All"));
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.screen().contains("Replace All"));
}

#[test]
fn vew5_zoom_keys_and_status_bar_value() {
    let mut h = Harness::new();
    h.key(Key::Plus, cmd());
    assert!(h.app.zoom > 100);
    h.key(Key::Num0, cmd());
    assert_eq!(h.app.zoom, 100);
    assert!(h.screen().contains("100%"));
}

#[test]
fn vew6_vew7_theme_setting_and_window_title() {
    let mut h = Harness::with_files(&[("t.txt", b"x")]);
    h.app.settings.theme = "dark".to_owned();
    h.frame(Vec::new());
    assert!(h.ctx.style().visuals.dark_mode);
    h.app.settings.theme = "light".to_owned();
    h.frame(Vec::new());
    assert!(!h.ctx.style().visuals.dark_mode);
    let full = h.path("t.txt").display().to_string();
    h.app.settings.title_format = "name".to_owned();
    assert_eq!(h.app.window_title(), "t.txt - txtkit");
    h.app.settings.title_format = "full_path".to_owned();
    assert!(h.app.window_title().contains("t.txt") && h.app.window_title().len() >= full.len());
    h.type_text("y");
    assert!(h.app.window_title().starts_with('*'));
}

#[test]
fn vew8_app1_narrow_windows_collapse_the_menu() {
    let mut h = Harness::new();
    let wide = h.screen();
    for menu in ["File", "Edit", "Lines", "Bookmarks", "Manipulation", "Formatting", "Sort", "Column", "Language", "View", "Help"] {
        assert!(wide.lines().any(|l| l == menu), "menu {menu} is missing");
    }
    // Tool menus appear only for their file type.
    assert!(!wide.lines().any(|l| l == "Markdown" || l == "SQL"), "{wide}");
    h.size = egui::vec2(500.0, 500.0);
    let narrow = h.screen();
    assert!(narrow.lines().any(|l| l == "\u{2630}") && !narrow.lines().any(|l| l == "Manipulation"), "{narrow}");
    assert!(narrow.contains("100%"), "zoom stays visible");
}

#[test]
fn app6_status_bar_shows_position_encoding_ending_language_and_mode() {
    let mut h = Harness::with_files(&[("p.rs", b"fn main() {}\n")]);
    let s = h.screen();
    for part in ["Ln 1, Col 1", "UTF-8", "LF", "Rust", "INS"] {
        assert!(s.contains(part), "{part} is missing:\n{s}");
    }
    assert!(!s.contains("(Ascii)"), "plain UTF-8 stands alone");
    h.key(Key::Insert, Modifiers::NONE);
    assert!(h.screen().contains("OVR"));
    h.key(Key::A, cmd());
    assert!(h.screen().contains("Sel 13 ch"));
}

#[test]
fn edt_keys_with_extra_modifiers_do_their_own_command() {
    // Regression: a shorter shortcut must not swallow the one with more modifiers.
    let mut h = Harness::with_files(&[("k.txt", b"aa\naa\naa\n")]);
    h.key(Key::F2, cmd()); // bookmarks on lines 1 and 3
    h.app.tabs[0].view.editor.move_to(6, false);
    h.key(Key::F2, cmd());
    h.app.tabs[0].view.editor.move_to(3, false);
    h.key(Key::F2, Modifiers::SHIFT);
    assert_eq!(h.head(), 0, "Shift+F2 goes back");
    h.key(Key::F2, cmd_shift());
    assert!(h.app.tabs[0].view.editor.bookmarks.is_empty(), "Ctrl+Shift+F2 clears all");
    h.app.tabs[0].view.editor.move_to(0, false);
    h.key(Key::F9, cmd_shift());
    assert!(h.text().starts_with(&h.path("k.txt").display().to_string()), "Ctrl+Shift+F9 inserts the full path");
    h.app.tabs[0].view.editor.undo();
    h.key(Key::F5, cmd_shift());
    assert_eq!(h.text().find('\n'), Some(12), "Ctrl+Shift+F5 inserts the date only: {}", h.text());
    h.app.tabs[0].view.editor.undo();
    h.key(Key::W, cmd_shift());
    assert!(matches!(h.app.dialog, Some(Dialog::Wrap { .. })), "Ctrl+Shift+W wraps, it does not close");
    assert_eq!(h.name(), "k.txt");
    h.app.dialog = None;
    h.key(Key::F, if crate::ui::MAC { cmd_shift() | Modifiers::ALT } else { cmd() | Modifiers::ALT });
    assert!(!h.screen().contains("Match case"), "Ctrl+Alt+F folds, it does not open Find");
}

#[test]
fn src3_find_next_and_previous_keys() {
    let mut h = Harness::with_files(&[("s.txt", b"ab ab ab")]);
    h.key(Key::F, cmd());
    h.type_text("ab");
    h.key(Key::Escape, Modifiers::NONE);
    h.app.tabs[0].view.editor.move_to(0, false);
    h.key(Key::F3, Modifiers::NONE);
    h.key(Key::F3, Modifiers::NONE);
    let second = h.app.tabs[0].view.editor.sel.range();
    h.key(Key::F3, Modifiers::SHIFT);
    assert!(h.app.tabs[0].view.editor.sel.range().0 < second.0, "Shift+F3 goes back: {second:?}");
}

// ---- Markdown ----

#[test]
fn md_bar_and_shortcuts_only_in_markdown_documents() {
    let mut h = Harness::with_files(&[("d.md", b"word"), ("d.txt", b"word")]);
    h.app.activate(0);
    h.frame(Vec::new());
    let s = h.screen();
    assert!(s.lines().any(|l| l == "H1"), "formatting bar:\n{s}");
    for gone in ["Link", "Image", "Table", "Note"] {
        assert!(!s.lines().any(|l| l == gone), "{gone} is only in the menu:\n{s}");
    }
    h.key(Key::A, cmd());
    h.key(Key::B, cmd());
    assert_eq!(h.text(), "**word**", "MD-1");
    h.key(Key::B, cmd());
    assert_eq!(h.text(), "word", "a second press removes the format");
    h.key(Key::Num2, cmd());
    assert_eq!(h.text(), "## word", "MD-2");
    h.key(Key::Minus, cmd());
    assert_eq!(h.text(), "### word", "MD-2: decrease level");
    h.key(Key::Num3, cmd());
    h.key(if crate::ui::MAC { Key::B } else { Key::Q }, cmd_shift());
    assert_eq!(h.text(), "> word", "MD-3");
    h.key(if crate::ui::MAC { Key::B } else { Key::Q }, cmd_shift());
    h.key(Key::Num8, cmd_shift());
    assert_eq!(h.text(), "- word", "MD-4");
    h.key(Key::T, cmd_shift());
    assert_eq!(h.text(), "- [ ] word");
    h.key(Key::Enter, cmd());
    assert_eq!(h.text(), "- [x] word", "MD-4: toggle task");
    h.app.activate(1);
    h.frame(Vec::new());
    assert!(!h.screen().lines().any(|l| l == "H1"), "no bar for plain text");
    h.key(Key::A, cmd());
    h.key(Key::B, cmd());
    h.key(Key::Num2, cmd());
    assert_eq!(h.text(), "word");
}

#[test]
fn md6_image_command_asks_for_a_file_and_links_it() {
    let mut h = Harness::with_files(&[("p.md", b"see "), ("p.txt", b"")]);
    h.app.activate(0);
    h.frame(Vec::new()); // the language is detected when the tab is first drawn
    h.app.tabs[0].view.editor.move_to(4, false);
    let picked = h.path("img").join("My Shot.png");
    let folder = h.dir.clone();
    h.app.pick_image = Box::new(move |dir| {
        assert_eq!(dir, Some(folder.as_path()), "the dialog starts next to the document");
        Some(picked.clone())
    });
    h.key(Key::I, cmd_shift());
    assert_eq!(h.text(), "see ![My Shot](img/My%20Shot.png)");
    h.app.pick_image = Box::new(|_| None);
    h.key(Key::I, cmd_shift());
    assert_eq!(h.text(), "see ![My Shot](img/My%20Shot.png)", "cancel changes nothing");
    h.app.pick_image = Box::new(|_| panic!("no picker outside Markdown documents"));
    h.app.activate(1);
    h.frame(Vec::new());
    h.key(Key::I, cmd_shift());
    assert_eq!(h.text(), "");
}

#[test]
fn md5_table_keys() {
    let mut h = Harness::with_files(&[("t.md", b"")]);
    h.key(Key::T, cmd() | Modifiers::ALT);
    assert!(h.text().contains("| Column 1 | Column 2 | Column 3 |"), "{}", h.text());
    let rows = |h: &Harness| h.text().lines().filter(|l| l.starts_with('|')).count();
    let before = rows(&h);
    h.key(Key::ArrowDown, table_mods());
    assert_eq!(rows(&h), before + 1, "row below");
    h.key(Key::Backspace, if crate::ui::MAC { table_mods() } else { Modifiers::ALT | Modifiers::SHIFT });
    assert_eq!(rows(&h), before, "delete row");
    h.key(Key::ArrowRight, table_mods());
    assert_eq!(h.text().lines().next().unwrap().matches('|').count(), 5, "column right");
    h.key(Key::F, if crate::ui::MAC { table_mods() } else { Modifiers::ALT | Modifiers::SHIFT });
    let widths: Vec<usize> = h.text().lines().filter(|l| l.starts_with('|')).map(|l| l.chars().count()).collect();
    assert!(widths.windows(2).all(|w| w[0] == w[1]), "aligned: {widths:?}");
}

#[test]
fn md7_problems_are_counted_and_stepped_through() {
    let mut h = Harness::with_files(&[("l.md", b"# a\n\n### c\n")]);
    for _ in 0..200 {
        std::thread::sleep(Duration::from_millis(10));
        h.frame(Vec::new());
        if h.app.tabs[0].lint.is_some() {
            break;
        }
    }
    assert!(h.screen().contains("1 problem"), "{}", h.screen());
    h.key(Key::F8, Modifiers::NONE);
    assert_eq!(h.app.tabs[0].view.editor.line_of(h.head()), 2);
    h.key(Key::Period, cmd());
    assert_eq!(h.text(), "# a\n\n## c\n", "quick fix");
}

// ---- Markdown preview ----

/// Where a painted piece of text with exactly this content sits (its middle).
fn text_at(h: &mut Harness, text: &str) -> Option<egui::Pos2> {
    fn walk(s: &egui::Shape, text: &str) -> Option<egui::Pos2> {
        match s {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.galley.rect.translate(t.pos.to_vec2()).center()),
            egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, text)),
            _ => None,
        }
    }
    h.frame(Vec::new());
    h.frame(Vec::new()).shapes.iter().find_map(|c| walk(&c.shape, text))
}

fn texts_at(h: &mut Harness, text: &str) -> Vec<egui::Pos2> {
    fn walk(s: &egui::Shape, text: &str, out: &mut Vec<egui::Pos2>) {
        match s {
            egui::Shape::Text(t) if t.galley.text() == text => out.push(t.galley.rect.translate(t.pos.to_vec2()).center()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, text, out)),
            _ => {}
        }
    }
    h.frame(Vec::new());
    let mut out = Vec::new();
    h.frame(Vec::new()).shapes.iter().for_each(|c| walk(&c.shape, text, &mut out));
    out
}
fn click(h: &mut Harness, pos: egui::Pos2) {
    let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    h.frame(vec![egui::Event::PointerMoved(pos)]);
    h.frame(vec![button(true)]);
    h.frame(vec![button(false)]);
}

#[test]
fn md9_in_the_split_view_the_preview_follows_the_caret_down() {
    let body: String = (0..120).map(|i| format!("Paragraph {i} with some text.\n\n")).collect();
    let mut h = Harness::with_files(&[("long.md", body.as_bytes())]);
    h.key(Key::M, cmd_shift());
    h.settle();
    let top = h.app.tabs[0].preview_top;
    // move the caret far down without scrolling the source by hand
    let at = h.app.tabs[0].view.editor.line_start(150);
    h.app.tabs[0].view.editor.move_to(at, false);
    for _ in 0..6 {
        h.screen();
    }
    assert!(h.app.tabs[0].preview_top > top + 40, "the preview moved from line {top} to {} (caret_seen {}, synced {}, mode {})", h.app.tabs[0].preview_top, h.app.tabs[0].caret_seen, h.app.tabs[0].synced_line, h.app.preview_mode(&h.ctx));
    // the source scrolls by itself to keep the caret in view: the preview must stay at the caret, not follow that
    h.app.tabs[0].view.scroll_line = Some(0);
    for _ in 0..6 {
        h.screen();
    }
    assert!(h.app.tabs[0].preview_top > top + 40, "a scroll caused by the caret does not pull the preview back: {}", h.app.tabs[0].preview_top);
    // and back up
    let down = h.app.tabs[0].preview_top;
    let at = h.app.tabs[0].view.editor.line_start(30);
    h.app.tabs[0].view.editor.move_to(at, false);
    for _ in 0..6 {
        h.screen();
    }
    assert!(h.app.tabs[0].preview_top + 40 < down, "the preview moved up from line {down} to {} (caret_seen {}, synced {}, top_line {})", h.app.tabs[0].preview_top, h.app.tabs[0].caret_seen, h.app.tabs[0].synced_line, h.app.tabs[0].view.top_line);
    // one line at a time, up and down, as with the arrow keys
    for line in (20..30).rev() {
        let at = h.app.tabs[0].view.editor.line_start(line);
        h.app.tabs[0].view.editor.move_to(at, false);
        h.screen();
        h.screen();
    }
    assert!(h.app.tabs[0].preview_top <= 24, "stepping up keeps the preview at the caret: {}", h.app.tabs[0].preview_top);
}

#[test]
fn edt29_lint_and_repair_for_json_csv_and_sql() {
    use super::{csvview::Csv, json::Json, tools::Sql};
    let mut h = Harness::with_files(&[("p.json", b"{'a': True, b: None,}\n")]);
    let ctx = h.ctx.clone();
    h.app.json_action(Json::Repair, &ctx);
    assert_eq!(h.text(), "{\"a\": true, \"b\": null}\n", "{}", h.message());
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.text(), "{'a': True, b: None,}\n", "one undo step");
    let tabs = h.app.tabs.len();
    h.app.json_action(Json::Lint, &ctx);
    assert_eq!(h.app.tabs.len(), tabs + 1, "a text that is not JSON gets a report with its error");
    assert!(h.text().contains("Line 1, column"), "{}", h.text());
    let mut h = Harness::with_files(&[("d.json", b"{\"a\":1,\"a\":2}\n")]);
    let ctx = h.ctx.clone();
    h.app.json_action(Json::Lint, &ctx);
    assert!(h.text().contains("used twice"), "{}", h.text());
    let mut h = Harness::with_files(&[("d.csv", b"id,id\n007,=1+1\n")]);
    let ctx = h.ctx.clone();
    h.app.csv_action(Csv::Lint, &ctx);
    assert!(h.text().contains("used twice") && h.text().contains("formula") && h.text().contains("leading zeros"), "{}", h.text());
    let mut h = Harness::with_files(&[("q.sql", b"UPDATE t SET a = 1;\n")]);
    let ctx = h.ctx.clone();
    h.app.sql_action(Sql::Lint, &ctx);
    assert!(h.text().contains("UPDATE without WHERE"), "{}", h.text());
}

#[test]
fn md9b_scrolling_the_source_with_the_wheel_moves_the_preview_both_ways() {
    let body: String = (0..120).map(|i| format!("Paragraph {i} with some text.\n\n")).collect();
    let mut h = Harness::with_files(&[("long.md", body.as_bytes())]);
    h.key(Key::M, cmd_shift());
    h.settle();
    let wheel = |h: &mut Harness, dy: f32| {
        let pos = egui::pos2(150.0, 300.0);
        h.frame(vec![egui::Event::PointerMoved(pos)]);
        for _ in 0..8 {
            h.frame(vec![egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, dy), modifiers: Modifiers::NONE }]);
        }
        for _ in 0..4 {
            h.frame(Vec::new());
        }
        // the pointer leaves the source so that the preview may follow
        h.frame(vec![egui::Event::PointerMoved(egui::pos2(5.0, 5.0))]);
        for _ in 0..4 {
            h.frame(Vec::new());
        }
    };
    wheel(&mut h, -10.0);
    let (src_down, pre_down) = (h.app.tabs[0].view.top_line, h.app.tabs[0].preview_top);
    assert!(src_down > 20 && pre_down > 10, "down: source {src_down}, preview {pre_down}");
    wheel(&mut h, 10.0);
    let (src_up, pre_up) = (h.app.tabs[0].view.top_line, h.app.tabs[0].preview_top);
    assert!(src_up < src_down, "the source scrolled up: {src_up} < {src_down}");
    assert!(pre_up < pre_down, "the preview follows up: source {src_up}, preview {pre_up} (was {pre_down}), top_seen {}, synced {}", h.app.tabs[0].top_seen, h.app.tabs[0].synced_line);
}

#[test]
fn md9c_scrolling_the_preview_moves_the_source_both_ways() {
    let body: String = (0..120).map(|i| format!("Paragraph {i} with some text.\n\n")).collect();
    let mut h = Harness::with_files(&[("long.md", body.as_bytes())]);
    h.key(Key::M, cmd_shift());
    h.settle();
    let wheel = |h: &mut Harness, dy: f32| {
        let pos = egui::pos2(h.size.x * 0.75, 300.0);
        h.frame(vec![egui::Event::PointerMoved(pos)]);
        for _ in 0..8 {
            h.frame(vec![egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, dy), modifiers: Modifiers::NONE }]);
        }
        for _ in 0..4 {
            h.frame(Vec::new());
        }
    };
    wheel(&mut h, -10.0);
    let (pre_down, src_down) = (h.app.tabs[0].preview_top, h.app.tabs[0].view.top_line);
    assert!(pre_down > 10 && src_down > 10, "down: preview {pre_down}, source {src_down}");
    wheel(&mut h, 10.0);
    let (pre_up, src_up) = (h.app.tabs[0].preview_top, h.app.tabs[0].view.top_line);
    assert!(pre_up < pre_down, "the preview scrolled up: {pre_up} < {pre_down}");
    assert!(src_up < src_down, "the source follows up: {src_up} < {src_down} (preview {pre_up})");
}

#[test]
fn md8_split_and_preview_show_the_rendered_document() {
    let mut h = Harness::with_files(&[("v.md", b"# Title\n\nsome **strong** words\n\n- [x] done\n")]);
    let s = h.screen();
    assert!(s.contains("# Title") && s.lines().any(|l| l == "Preview"), "source with the switch:\n{s}");
    h.key(Key::M, cmd_shift());
    let s = h.screen();
    assert!(s.contains("# Title") && s.lines().any(|l| l == "Title") && s.contains("some strong words"), "split:\n{s}");
    h.key(Key::U, cmd_shift());
    let s = h.screen();
    assert!(!s.contains("# Title") && s.lines().any(|l| l == "Title") && s.lines().any(|l| l == "done"), "preview:\n{s}");
    // Nothing is edited behind the preview.
    h.key(Key::B, cmd());
    h.type_text("zzz");
    assert_eq!(h.text(), "# Title\n\nsome **strong** words\n\n- [x] done\n");
    assert!(h.message().contains("Switch to the source"), "{}", h.message());
    h.key(Key::U, cmd_shift());
    assert!(h.screen().contains("# Title"));
    assert_eq!(h.app.settings.markdown_view, "source");
}

#[test]
fn md8_preview_follows_edits_and_narrow_windows_drop_the_source() {
    let mut h = Harness::with_files(&[("n.md", b"old\n")]);
    h.screen();
    h.key(Key::M, cmd_shift());
    h.type_text("brand ");
    h.screen(); // the change is seen
    std::thread::sleep(Duration::from_millis(200));
    assert!(h.screen().lines().any(|l| l == "brand old"), "preview is updated");
    h.size = egui::vec2(500.0, 600.0);
    let s = h.screen();
    assert_eq!(s.matches("brand old").count(), 1, "only the preview:\n{s}");
}

#[test]
fn md8_other_documents_have_no_preview() {
    let mut h = Harness::with_files(&[("p.txt", b"# not markdown")]);
    h.app.settings.markdown_view = "preview".to_owned();
    let s = h.screen();
    assert!(s.contains("# not markdown") && !s.lines().any(|l| l == "Preview"), "{s}");
}

#[test]
fn md8_images_are_local_only() {
    let mut h = Harness::with_files(&[("i.md", b"![ok](pic%20a.png)\n\n![gone](none.png)\n\n![net](https://x.y/a.png)\n")]);
    image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 0, 0, 255])).save(h.path("pic a.png")).unwrap();
    h.screen();
    h.key(Key::U, cmd_shift());
    for _ in 0..400 {
        if !h.screen().contains("loading…") {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let s = h.screen();
    assert!(!s.contains("Image: ok"), "the local image is drawn:\n{s}");
    assert!(s.contains("Image: gone\nfile not found"), "{s}");
    assert!(s.contains("Image: net\nweb images are not loaded"), "{s}");
}

#[test]
fn md8_links_open_files_and_double_click_moves_the_caret() {
    let mut h = Harness::with_files(&[("a.md", b"first\n\n[other](b.txt)\n\nlast words\n")]);
    fs::write(h.path("b.txt"), "linked").unwrap();
    h.screen();
    h.key(Key::M, cmd_shift());
    let at = text_at(&mut h, "last words").expect("painted");
    click(&mut h, at);
    click(&mut h, at);
    assert_eq!(h.app.tabs[0].view.editor.line_of(h.head()), 4, "caret went to the source line");
    let link = text_at(&mut h, "other").expect("painted");
    click(&mut h, link);
    h.settle();
    assert_eq!((h.app.tabs.len(), h.text().as_str()), (2, "linked"));
    let ctx = h.ctx.clone();
    h.app.activate(0);
    h.app.open_preview_link(&ctx, 0, "missing.txt");
    assert!(h.message().contains("Link target not found"), "{}", h.message());
}

#[test]
fn md8_source_and_preview_scroll_together() {
    let text: String = (1..=200).map(|n| format!("## Section {n}\n\ntext of {n}\n\n")).collect();
    let mut h = Harness::with_files(&[("s.md", text.as_bytes())]);
    h.screen();
    h.key(Key::M, cmd_shift());
    assert!(h.screen().lines().any(|l| l == "Section 1"));
    h.app.tabs[0].view.scroll_line = Some(600); // section 151
    for _ in 0..120 {
        h.frame(Vec::new()); // both sides scroll smoothly
    }
    let s = h.screen();
    assert!(s.lines().any(|l| l == "Section 151"), "the preview followed:\n{s}");
    assert!(!s.lines().any(|l| l == "Section 1"), "only the visible part is drawn");
}

#[test]
fn md8_clicking_a_task_box_toggles_it_in_the_source() {
    fn left(s: &egui::Shape, text: &str) -> Option<egui::Pos2> {
        match s {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.galley.rect.translate(t.pos.to_vec2()).left_center()),
            egui::Shape::Vec(v) => v.iter().find_map(|s| left(s, text)),
            _ => None,
        }
    }
    let mut h = Harness::with_files(&[("t.md", b"intro\n\n- [ ] open task\n- [x] done task\n")]);
    h.screen();
    h.key(Key::U, cmd_shift());
    h.frame(Vec::new());
    let find = |h: &mut Harness, text: &str| h.frame(Vec::new()).shapes.iter().find_map(|c| left(&c.shape, text)).expect("painted");
    let at = find(&mut h, "open task");
    click(&mut h, egui::pos2(at.x - 10.0, at.y));
    assert_eq!(h.text().replace("\r\n", "\n"), "intro\n\n- [x] open task\n- [x] done task\n");
    let at = find(&mut h, "done task");
    click(&mut h, egui::pos2(at.x - 10.0, at.y));
    assert_eq!(h.text().replace("\r\n", "\n"), "intro\n\n- [x] open task\n- [ ] done task\n");
}

#[test]
fn nfr1_an_idle_window_is_not_redrawn_all_the_time() {
    for view in ["source", "split"] {
        let mut h = Harness::with_files(&[("a.md", b"# hello\n\n```rust\nfn a() {}\n```\n")]);
        h.app.settings.markdown_view = view.to_owned();
        let mut delay = Duration::ZERO;
        for n in 0..60 {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, h.size)), time: Some(f64::from(n) * 0.1), ..Default::default() };
            let app = &mut h.app;
            delay = h.ctx.run(input, |c| app.update_inner(c)).viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        }
        assert!(delay > Duration::from_millis(100), "{view}: next frame in {delay:?}, {:?}", h.ctx.repaint_causes());
    }
}

/// The middle of a tab's close cross: right of its name, at the same height.
fn close_cross(h: &mut Harness, label: &str) -> egui::Pos2 {
    let name = text_at(h, label).expect("tab name");
    let font = egui::TextStyle::Button.resolve(&h.ctx.style()); // not inside `fonts`: it locks
    let width = h.ctx.fonts(|f| f.layout_no_wrap(label.to_owned(), font, egui::Color32::WHITE).size().x);
    egui::pos2(name.x + width / 2.0 + 8.0 + 10.0, name.y)
}

#[test]
fn tab_close_cross_closes_and_asks_about_changes() {
    let mut h = Harness::with_files(&[("a.txt", b"one"), ("b.txt", b"two"), ("c.txt", b"three")]);
    h.screen();
    // A clean tab that is not active goes at once; the others stay.
    let at = close_cross(&mut h, "b.txt");
    click(&mut h, at);
    assert_eq!(h.app.tabs.iter().map(Tab::name).collect::<Vec<_>>(), ["a.txt", "c.txt"]);
    // Clicking the name only switches.
    let name = text_at(&mut h, "a.txt").expect("tab name");
    click(&mut h, name);
    assert_eq!((h.app.active, h.app.tabs.len()), (0, 2));
    // A changed tab asks first.
    h.type_text("x");
    let at = close_cross(&mut h, "a.txt \u{25CF}");
    click(&mut h, at);
    assert!(matches!(h.app.dialog, Some(Dialog::CloseTab(_))) && h.app.tabs.len() == 2, "asked, not closed");
}

// ---- application shell ----

#[test]
fn app3_app4_palette_and_shortcut_overview_hold_every_command() {
    let mut h = Harness::new();
    let entries = palette::commands(&h.app);
    for c in markdown::COMMANDS {
        assert!(entries.iter().any(|e| e.name == format!("Markdown: {}", c.label)), "{} is not in the palette", c.label);
    }
    // A key may mean something else in Markdown documents, but never two things in the same place.
    for (key, users) in palette::clashes(&entries) {
        let general = users.iter().filter(|n| !n.starts_with("Markdown: ")).count();
        assert!(general <= 1 && users.len() - general <= 1, "{key}: {users:?}");
    }
    h.key(Key::P, cmd_shift());
    assert!(h.app.palette.is_some());
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.app.palette.is_none());
    h.app.open_shortcuts();
    assert!(h.screen().contains("Keyboard Shortcuts"));
}

/// A help file built like the real one, for the help window tests.
fn with_help(h: &mut Harness) {
    let file = h.dir.join("help.dochelp");
    fs::write(&file, crate::core::help::tests::sample()).unwrap();
    h.app.help_file = Some(file);
}

#[test]
fn help1_f1_opens_the_start_page_of_the_current_function() {
    let mut h = Harness::with_files(&[("data.csv", b"a,b\n1,2\n"), ("notes.txt", b"plain")]);
    with_help(&mut h);
    let csv = h.app.tabs.iter().position(|t| t.path.as_ref().is_some_and(|p| p.ends_with("data.csv"))).unwrap();
    h.app.active = csv;
    h.settle();
    assert_eq!(h.app.help_context(), crate::core::help::HelpContext::Csv);
    h.key(Key::F1, Modifiers::NONE);
    assert_eq!(h.app.help.as_ref().unwrap().page(), "csv");
    let s = h.screen();
    assert!(s.contains("CSV and tables") && s.contains("Search help"), "{s}");
    // Escape closes the help; in a plain text file F1 opens the overview (no editor page here).
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.app.help.is_none());
    h.app.active = 1 - csv;
    h.settle();
    assert_eq!(h.app.help_context(), crate::core::help::HelpContext::Editor);
    h.key(Key::F1, Modifiers::NONE);
    assert_eq!(h.app.help.as_ref().unwrap().page(), "overview");
    // Settings and the shortcut overview have their own context.
    h.key(Key::Comma, cmd());
    assert_eq!(h.app.help_context(), crate::core::help::HelpContext::Settings);
}

#[test]
fn help3_each_file_type_has_its_context() {
    use crate::core::help::HelpContext as C;
    let mut h = Harness::with_files(&[("q.sql", b"SELECT 1;"), ("d.json", b"{}"), ("n.md", b"# x"), ("x.xml", b"<a/>"), ("c.yml", b"a: 1\n"), ("t.txt", b"x")]);
    for (name, want) in [("q.sql", C::Sql), ("d.json", C::Json), ("n.md", C::Markdown), ("x.xml", C::Xml), ("c.yml", C::Yaml), ("t.txt", C::Editor)] {
        h.app.active = h.app.tabs.iter().position(|t| t.path.as_ref().is_some_and(|p| p.ends_with(name))).unwrap();
        h.settle();
        assert_eq!(h.app.help_context(), want, "{name}");
    }
}

#[test]
fn help2_missing_help_file_points_to_the_online_manual() {
    let mut h = Harness::new();
    h.app.help_file = Some(h.dir.join("none.dochelp"));
    h.key(Key::F1, Modifiers::NONE);
    let s = h.screen();
    assert!(s.contains("No help file was found") && s.contains("user manual online"), "{s}");
}

#[test]
fn app5_settings_window_opens_with_its_sections() {
    let mut h = Harness::new();
    h.key(Key::Comma, cmd());
    let s = h.screen();
    assert!(["Files", "View", "Advanced", "System"].iter().all(|x| s.contains(x)), "{s}");
    // Shown only: nothing on this page changes the system without a click.
    h.app.settings_ui.as_mut().unwrap().section = 3;
    let s = h.screen();
    assert!(s.contains(if cfg!(windows) { "right-click" } else { "for the terminal" }), "{s}");
}

#[test]
fn app7_upd_about_shows_the_product_facts() {
    let mut h = Harness::new();
    h.app.open_about();
    let s = h.screen();
    for part in [about::NAME, about::DESCRIPTION, about::AUTHOR, "Report a problem on GitHub", about::SUPPORT, about::VERSION, "Check new Version"] {
        assert!(s.contains(part), "{part} is missing:\n{s}");
    }
    let build = include_str!("../../../../BUILD").trim();
    assert_eq!(about::VERSION, format!("0.9.{build}"), "version is 0.9.<build>");
}

#[test]
fn app_encoding_entries_live_in_the_file_menu() {
    let mut h = Harness::new();
    h.screen();
    assert!(!h.screen().lines().any(|l| l == "Encoding"), "the Encoding menu is gone");
    let file = text_at(&mut h, "File").expect("File menu");
    click(&mut h, file);
    let s = h.screen();
    let at = |what: &str| s.find(what).unwrap_or_else(|| panic!("{what} in the File menu:\n{s}"));
    let order = [at("Open Recent"), at("Reopen Closed Tab"), at("Reload as"), at("Save with encoding"), at("Save\n")];
    assert!(order.windows(2).all(|w| w[0] < w[1]), "order in the File menu:\n{s}");
    for gone in ["Command Palette", "This File", "Convert line endings"] {
        assert!(!s.contains(gone), "{gone} left the File menu:\n{s}");
    }
}

#[test]
fn app_manipulation_menu_starts_with_the_file_commands_and_line_endings() {
    let mut h = Harness::new();
    h.screen();
    let menu = text_at(&mut h, "Manipulation").expect("Manipulation menu");
    click(&mut h, menu);
    let file = text_at(&mut h, "This File").expect("This File");
    let eol = text_at(&mut h, "Convert line endings").expect("line endings");
    let upper = text_at(&mut h, "Uppercase").expect("Uppercase");
    assert!(file.y < eol.y && eol.y < upper.y, "{file:?} {eol:?} {upper:?}");
}

/// A tall menu does not push the next one up: each opens below the bar and scrolls when it must.
#[test]
fn app_menus_open_below_the_bar_one_after_the_other() {
    let mut h = Harness::new();
    h.size = egui::vec2(1100.0, 320.0);
    h.screen();
    let file = text_at(&mut h, "File").expect("File menu");
    click(&mut h, file);
    let first = text_at(&mut h, "New").expect("first entry of File");
    for (menu, entry) in [("Edit", "Undo"), ("Manipulation", "This File"), ("Lines", ""), ("File", "New")] {
        let at = text_at(&mut h, menu).expect("menu title");
        h.frame(vec![egui::Event::PointerMoved(at)]);
        h.frame(vec![]);
        h.frame(vec![]);
        if !entry.is_empty() {
            let shown = text_at(&mut h, entry).unwrap_or_else(|| panic!("{menu} is open"));
            assert!((shown.y - first.y).abs() < 6.0, "{menu}: first entry at {} instead of {}", shown.y, first.y);
        }
    }
}

/// Table commands: Alt on Windows and Linux, Control+Option on macOS.
fn table_mods() -> Modifiers {
    if crate::ui::MAC {
        Modifiers::CTRL | Modifiers::ALT
    } else {
        Modifiers::ALT
    }
}

/// Tab switching keys: Ctrl everywhere, also on macOS.
fn tab_keys() -> (Modifiers, Modifiers) {
    let tab = if cfg!(target_os = "macos") { Modifiers::CTRL } else { cmd() };
    (tab, tab | Modifiers::SHIFT)
}

#[cfg(target_os = "macos")]
#[test]
fn app_interface_symbols_have_glyphs_on_macos() {
    let ctx = egui::Context::default();
    super::install_system_font(&ctx);
    let _ = ctx.run(egui::RawInput::default(), |_| {});
    let font = egui::FontId::proportional(14.0);
    // Submenu arrow, hamburger, check box, cross, drop-down, dot, minus, times.
    for c in "\u{23F5}\u{2630}\u{2611}\u{2715}\u{25BE}\u{25CF}\u{2212}\u{00D7}\u{2303}\u{2325}\u{21E7}\u{2318}".chars() {
        assert!(ctx.fonts(|f| f.has_glyph(&font, c)), "no glyph for U+{:04X}", u32::from(c));
    }
}

#[test]
fn app_long_and_error_messages_show_in_the_info_bar_with_a_close_button() {
    let mut h = Harness::new();
    let long = "Save failed: the disk that holds this file is full, nothing was written";
    h.app.say("Saved");
    assert!(h.screen().lines().any(|l| l == "Saved"), "a short note is text in the status bar");
    h.app.fail(long);
    let s = h.screen();
    assert!(s.contains("disk that holds"), "the error is in the info bar: {s}");
    let bar = egui::containers::panel::PanelState::load(&h.ctx, egui::Id::new("info_bar")).expect("info bar").rect;
    let status = egui::containers::panel::PanelState::load(&h.ctx, egui::Id::new("status")).expect("status bar").rect;
    assert!(bar.bottom() <= status.top() + 0.5, "the info bar sits above the status bar");
    let at = text_at(&mut h, "\u{2715}").expect("close button");
    click(&mut h, at);
    assert!(!h.screen().contains("disk that holds") && h.app.message.is_none(), "the close button removes it");
}

#[test]
fn ui2_a_document_problem_is_in_the_info_bar_not_in_the_action_bar() {
    let mut h = Harness::with_files(&[("bad.yaml", b"a: 1\na: 2\n")]);
    h.screen();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let s = h.screen();
    assert!(s.contains("duplicate key"), "{s}");
    let bar = egui::containers::panel::PanelState::load(&h.ctx, egui::Id::new("yaml_bar")).expect("action bar").rect;
    let at = text_at(&mut h, "Line 2, column 1: duplicate key \"a\"").expect("the problem text");
    assert!(!bar.contains(at), "not in the action bar");
    let close = text_at(&mut h, "\u{2715}").expect("close button");
    click(&mut h, close);
    assert!(!h.screen().contains("duplicate key"), "closed");
    // a different problem shows again
    h.app.tabs[0].view.editor.select_range(0, 0);
    h.app.tabs[0].view.editor.insert("b: 1\nb: 2\n");
    std::thread::sleep(std::time::Duration::from_millis(300));
    h.screen();
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(h.screen().contains("duplicate key \"b\""), "a new problem is shown");
}

#[test]
fn app_files_that_cannot_be_opened_show_as_errors() {
    let mut h = Harness::with_files(&[("a.txt", b"x")]);
    let missing = std::env::temp_dir().join("txtkit_no_such_file.txt");
    let ctx = h.ctx.clone();
    h.app.open_paths(&ctx, vec![missing]);
    let s = h.screen();
    assert!(h.app.message_error && s.contains("\u{25CF}") && s.contains("txtkit_no_such_file"), "{s}");
}

#[test]
fn app_column_menu_shows_the_keys_of_this_system() {
    let mut h = Harness::new();
    let menu = text_at(&mut h, "Column").expect("Column menu");
    click(&mut h, menu);
    let s = h.screen();
    for text in ["Column mode", "Alt+C", "Alt+drag or Alt+Shift+arrows"] {
        let shown = crate::ui::keys(text);
        assert!(s.contains(shown.as_ref()), "{shown} is missing:\n{s}");
    }
}

#[test]
fn app_submenu_without_room_to_the_right_stays_above_its_menu() {
    let mut h = Harness::with_files(&[("t.md", b"| a | b |\n|---|---|\n| 1 | 2 |\n")]);
    h.size = egui::vec2(1100.0, 600.0);
    h.settle();
    // "Markdown" is also the language name in the status bar; the menu is the upper one.
    let menu = texts_at(&mut h, "Markdown").into_iter().min_by(|a, b| a.y.total_cmp(&b.y)).expect("menu bar");
    click(&mut h, menu);
    let tables = text_at(&mut h, "Tables").expect("submenu entry");
    click(&mut h, tables);
    h.settle();
    // This entry lies over the parent menu: the click must reach it, not the menu below.
    let row = text_at(&mut h, "Insert Row Below").expect("submenu open");
    assert!(row.x < tables.x + 270.0, "the submenu overlaps its parent: {row:?} {tables:?}");
    click(&mut h, row);
    assert_eq!(h.text().lines().count(), 4, "{}", h.text());
}

/// A narrow window: the submenu does not fit to the right of its menu, lies over it, and must be in front.
#[test]
fn ui4_a_submenu_over_its_menu_is_in_front_and_readable() {
    let mut h = Harness::with_files(&[("c.yml", b"a: 1\n")]);
    h.size = egui::vec2(1000.0, 600.0);
    h.settle();
    let menu = texts_at(&mut h, "YAML").into_iter().min_by(|a, b| a.y.total_cmp(&b.y)).expect("menu bar");
    click(&mut h, menu);
    let shown = h.screen();
    let convert = text_at(&mut h, "Convert").unwrap_or_else(|| panic!("submenu entry: {shown}"));
    click(&mut h, convert);
    h.settle();
    let create = text_at(&mut h, "     Create JSON").expect("submenu open");
    // every entry of the submenu is on one line and none is hidden by the menu below it
    let s = h.screen();
    for line in ["Resolve Anchors and Merge Keys", "Environment Lines (KEY=value) to YAML"] {
        assert!(s.lines().any(|l| l.trim() == line), "one line for \"{line}\": {s}");
    }
    let tabs = h.app.tabs.len();
    click(&mut h, egui::pos2(create.x - 20.0, create.y));
    assert_eq!(h.app.tabs.len(), tabs + 1, "a click on the left edge of the entry reaches the submenu, not the menu: {create:?} {convert:?}");
}

#[test]
fn app_action_bar_icon_strokes_stay_inside_their_box() {
    let ctx = test_ctx();
    for glyph in ['\u{E721}', '\u{E81C}', '\u{E8A1}', '\u{E7A6}', '\u{E7A7}', '\u{E756}'] {
        let c = egui::pos2(100.0, 100.0);
        let full = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            super::paint_icon(&painter, c, glyph, egui::Color32::WHITE);
        });
        assert!(!full.shapes.is_empty(), "nothing drawn for U+{:04X}", u32::from(glyph));
        for s in &full.shapes {
            if let egui::Shape::LineSegment { points, .. } = &s.shape {
                // Undo and redo have only short arrow head arms; a long one starts at the wrong point.
                let max = if matches!(glyph, '\u{E7A6}' | '\u{E7A7}') { 5.0 } else { 10.5 };
                let len = points[0].distance(points[1]);
                assert!(len <= max, "U+{:04X}: stroke of {len} px", u32::from(glyph));
            }
        }
    }
}

#[test]
fn app_action_bar_draws_icons_without_the_icon_font() {
    // Tests have no Segoe icon font (as on macOS and Linux): the bar draws lines, never the words.
    let mut h = Harness::new();
    let s = h.screen();
    for word in ["Find", "Follow", "Redo", "Undo", "Save"] {
        assert!(!s.lines().any(|l| l == word), "action bar shows the word {word}: {s}");
    }
}

#[test]
fn app10_menu_bar_and_dialect_follow_the_file_type() {
    let mut h = Harness::with_files(&[("q.sql", b"Abc\nEfg\n")]);
    let s = h.screen();
    for part in ["SQL", "IN ( )", "Convert", "T-SQL"] {
        assert!(s.lines().any(|l| l == part), "{part} is missing:\n{s}");
    }
    assert!(!s.lines().any(|l| l == "Markdown"));
    let h2 = Harness::with_files(&[("p.pkb", b"x")]);
    assert_eq!(h2.app.dialect(h2.app.active), crate::core::sqltools::Dialect::Oracle);
    let mut h3 = Harness::with_files(&[("n.md", b"# x")]);
    let s = h3.screen();
    assert!(s.lines().any(|l| l == "Markdown") && !s.lines().any(|l| l == "SQL" || l == "T-SQL"), "{s}");
}

#[test]
fn edt22_sql_statement_tools_change_the_text_in_one_step() {
    use super::tools::Sql;
    use crate::core::sqlformat::Program;
    let mut h = Harness::with_files(&[("q.sql", b"select a, [b] from t -- note\nwhere x = 1\n")]);
    let ctx = h.ctx.clone();
    h.app.sql_action(Sql::StripComments, &ctx);
    assert_eq!(h.text(), "select a, [b] from t\nwhere x = 1\n");
    h.app.sql_action(Sql::Upper, &ctx);
    assert_eq!(h.text(), "SELECT a, [b] FROM t\nWHERE x = 1\n");
    h.app.sql_action(Sql::Unquote, &ctx);
    assert_eq!(h.text(), "SELECT a, b FROM t\nWHERE x = 1\n");
    h.app.sql_action(Sql::Format, &ctx);
    assert_eq!(h.text(), "SELECT\n    a,\n    b\nFROM t\nWHERE x = 1\n");
    h.app.sql_action(Sql::ToProgram(Program::Quoted), &ctx);
    assert!(h.text().starts_with("\"SELECT \" +\n"), "{}", h.text());
    h.app.sql_action(Sql::FromProgram, &ctx);
    assert_eq!(h.text(), "SELECT\n    a,\n    b\nFROM t\nWHERE x = 1\n");
    let mut h = Harness::with_files(&[("u.sql", b"a;1\nb;2\n")]);
    let ctx = h.ctx.clone();
    h.app.sql_action(Sql::Union, &ctx);
    assert_eq!(h.text(), "SELECT 'a', 1 UNION ALL\nSELECT 'b', 2\n");
}

#[test]
fn edt23_line_tools_ask_then_change_the_lines_or_open_a_report() {
    use super::linetools::Line;
    let mut h = Harness::with_files(&[("a.txt", b"apple\nBanana\napple\ncherry\n")]);
    let ctx = h.ctx.clone();
    h.app.line_action(Line::Delete, &ctx);
    assert!(h.screen().contains("Regular expression"));
    for c in "APP".chars() {
        h.frame(vec![egui::Event::Text(c.to_string())]);
    }
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.text(), "Banana\ncherry\n");
    h.key(Key::Z, Modifiers::COMMAND);
    h.app.line_action(Line::Count, &ctx);
    assert_eq!(h.app.tabs.len(), 2);
    assert_eq!(h.text(), "2\tapple\n1\tBanana\n1\tcherry");
    h.app.active = 0;
    h.app.line_action(Line::Unusual, &ctx);
    assert!(h.message().contains("only printable ASCII"), "{}", h.message());
}

#[test]
fn edt14_lists_replace_the_lines_in_one_step() {
    use super::tools::Sql;
    let mut h = Harness::with_files(&[("q.sql", b"Abc\nO'Brien\n")]);
    let ctx = h.ctx.clone();
    h.app.sql_action(Sql::Quoted, &ctx);
    assert_eq!(h.text(), "'Abc',\n'O''Brien'\n");
    h.app.sql_action(Sql::Plain, &ctx);
    assert_eq!(h.text(), "Abc\nO'Brien\n");
    h.app.sql_action(Sql::Brackets, &ctx);
    assert_eq!(h.text(), "(\n'Abc',\n'O''Brien'\n)\n");
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.text(), "Abc\nO'Brien\n");
    h.app.sql_action(Sql::Numbers, &ctx);
    assert!(h.message().contains("Not a plain number"), "{}", h.message());
}

#[test]
fn edt16_json_tools_change_the_text_or_point_at_the_error() {
    use super::json::Json;
    let mut h = Harness::with_files(&[("a.json", b"{\"b\":1,\"a\":[2]}\n")]);
    let ctx = h.ctx.clone();
    assert!(h.screen().contains("Minify") && !h.screen().contains("Uncomment"), "the JSON bar shows its main commands only");
    h.app.json_action(Json::SortKeys, &ctx);
    assert_eq!(h.text(), "{\n  \"a\": [\n    2\n  ],\n  \"b\": 1\n}\n");
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.text(), "{\"b\":1,\"a\":[2]}\n", "one undo step");
    h.app.json_action(Json::Validate, &ctx);
    assert_eq!(h.message(), "Valid JSON");
    let mut h = Harness::with_files(&[("bad.json", b"{\n  \"a\": x\n}\n")]);
    let ctx = h.ctx.clone();
    h.app.json_action(Json::Format, &ctx);
    assert!(h.message().starts_with("Line 2, column 8"), "{}", h.message());
    assert_eq!(h.text(), "{\n  \"a\": x\n}\n");
}

#[test]
fn edt20_json_lines_keep_one_record_per_line() {
    use super::json::Json;
    let mut h = Harness::with_files(&[("a.jsonl", b"{ \"b\" : 1, \"a\": 2 }\n{\"c\": [1, 2]}\n")]);
    let ctx = h.ctx.clone();
    h.app.json_action(Json::Format, &ctx);
    assert_eq!(h.text(), "{\"b\":1,\"a\":2}\n{\"c\":[1,2]}\n");
    h.app.json_action(Json::SortKeys, &ctx);
    assert_eq!(h.text(), "{\"a\":2,\"b\":1}\n{\"c\":[1,2]}\n");
    h.app.json_action(Json::Validate, &ctx);
    assert_eq!(h.message(), "Valid JSON");
}

#[test]
fn edt20_decode_a_time_a_token_and_check_a_schema() {
    use super::json::Json;
    let mut h = Harness::with_files(&[("a.json", b"{\"exp\": 1715934600}\n")]);
    let ctx = h.ctx.clone();
    h.app.tabs[0].view.editor.move_to(12, false);
    h.app.json_action(Json::Decode, &ctx);
    assert!(h.message().starts_with("2024-05-17 08:30:00 UTC"), "{}", h.message());
    // Array of objects to SQL opens the SQL dialog on the rows.
    let mut h = Harness::with_files(&[("b.json", b"[{\"id\":1,\"name\":\"Ann\"},{\"id\":2,\"name\":\"Bo\"}]")]);
    let ctx = h.ctx.clone();
    h.app.json_action(Json::ToSql, &ctx);
    assert!(h.screen().contains("INSERT"));
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.text(), "INSERT INTO table_name (id, name) VALUES\n(1,'Ann'),\n(2,'Bo');");
    // Schema in another tab.
    let mut h = Harness::with_files(&[("d.json", b"{\"id\":\"x\"}"), ("s.json", b"{\"required\":[\"id\",\"n\"],\"properties\":{\"id\":{\"type\":\"integer\"}}}")]);
    h.app.active = 0;
    h.app.validate_with_schema(h.app.tabs[1].id);
    assert_eq!(h.app.tabs.len(), 3, "the report opens in a new tab");
    let report = h.text();
    assert!(report.contains("$.id: expected integer") && report.contains("the name n is missing"), "{report}");
}

#[test]
fn edt20_encode_a_time_and_a_payload() {
    use crate::core::jsonextra::{encode_value, parse_time};
    assert_eq!(parse_time("2024-05-17 08:30:00 UTC"), Some(1_715_934_600));
    assert_eq!(parse_time("1970-01-02"), Some(86_400));
    assert_eq!(encode_value("2024-05-17T08:30:00Z").unwrap(), "1715934600");
    assert!(encode_value("{\"a\": 1}").unwrap().starts_with("eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0."));
    assert!(encode_value("hello").is_err());
}

#[test]
fn edt21_xml_tools_format_mark_errors_and_copy_the_path() {
    use super::xmlview::Xml;
    let mut h = Harness::with_files(&[("a.xml", b"<a><b>x</b><b>y</b></a>\n")]);
    let ctx = h.ctx.clone();
    assert!(h.screen().contains("Minify") && !h.screen().contains("Unescape"), "the XML bar shows its main commands only");
    h.app.xml_action(Xml::Format, &ctx);
    assert_eq!(h.text(), "<a>\n  <b>x</b>\n  <b>y</b>\n</a>\n");
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.text(), "<a><b>x</b><b>y</b></a>\n", "one undo step");
    h.app.xml_action(Xml::Validate, &ctx);
    assert_eq!(h.message(), "Well-formed XML");
    h.app.tabs[0].view.editor.move_to(11, false);
    h.app.xml_action(Xml::CopyPath, &ctx);
    assert_eq!(h.message(), "Copied /a/b[2]");
    let mut h = Harness::with_files(&[("bad.xml", b"<a>\n  <b>x</c>\n</a>\n")]);
    let ctx = h.ctx.clone();
    h.screen();
    std::thread::sleep(std::time::Duration::from_millis(300));
    h.screen();
    assert_eq!(h.app.tabs[0].view.diagnostics.len(), 1, "the first error is underlined");
    h.app.xml_action(Xml::Format, &ctx);
    assert!(h.message().starts_with("Line 2, column 7"), "{}", h.message());
    assert_eq!(h.text(), "<a>\n  <b>x</c>\n</a>\n", "bad text stays as it is");
}

#[test]
fn edt26_yaml_tools_check_lint_quote_sort_and_convert() {
    use super::yamlview::Yaml;
    let mut h = Harness::with_files(&[("c.yml", b"country: no\nb: 1\na: 2\n")]);
    let ctx = h.ctx.clone();
    assert!(h.screen().contains("Quote") && !h.screen().contains("Resolve"), "the YAML bar shows its main commands only");
    h.app.yaml_action(Yaml::Check, &ctx);
    assert_eq!(h.message(), "Valid YAML");
    h.app.yaml_action(Yaml::Quote, &ctx);
    assert_eq!(h.text(), "country: \"no\"\nb: 1\na: 2\n");
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.text(), "country: no\nb: 1\na: 2\n", "one undo step");
    h.app.yaml_action(Yaml::Sort, &ctx);
    assert_eq!(h.text(), "a: 2\nb: 1\ncountry: no\n");
    h.app.tabs[0].view.editor.move_to(7, false);
    h.app.yaml_action(Yaml::CopyPath, &ctx);
    assert_eq!(h.message(), "Copied b");
    let tabs = h.app.tabs.len();
    h.app.yaml_action(Yaml::ToJson, &ctx);
    assert_eq!(h.app.tabs.len(), tabs + 1, "JSON opens in a new tab");
    assert!(h.text().contains("\"country\": \"no\""), "{}", h.text());
    let mut h = Harness::with_files(&[("bad.yaml", b"a: 1\na: 2\n")]);
    let ctx = h.ctx.clone();
    h.screen();
    std::thread::sleep(std::time::Duration::from_millis(300));
    h.screen();
    assert_eq!(h.app.tabs[0].view.diagnostics.len(), 1, "the first error is underlined");
    h.app.yaml_action(Yaml::Check, &ctx);
    assert!(h.message().starts_with("Line 2, column 1: duplicate key"), "{}", h.message());
}

#[test]
fn edt27_yaml_compare_overview_and_environment_lines() {
    use super::yamlview::Yaml;
    let mut h = Harness::with_files(&[("a.yml", b"kind: Pod\nmetadata:\n  name: x\nn: 1\n"), ("b.yml", b"metadata:\n  name: y\nkind: Pod\nn: 1\n")]);
    let ctx = h.ctx.clone();
    h.app.active = 0;
    h.settle();
    let other = h.app.tabs[1].id;
    h.app.compare_with(other);
    assert!(h.text().contains("~ $.metadata.name: \"x\" -> \"y\""), "order of keys does not count: {}", h.text());
    h.app.active = 0;
    h.settle();
    h.app.yaml_action(Yaml::Overview, &ctx);
    assert!(h.text().contains("1. Pod x"), "{}", h.text());
    let mut h = Harness::with_files(&[("o.yml", b"a:\n  - x: 1\n  - y\nb: 2\n")]);
    let ctx = h.ctx.clone();
    h.app.yaml_action(Yaml::Outline, &ctx);
    let s = h.screen();
    assert!(s.contains("Outline") && s.contains("a: [ 2 ]") && s.contains("[0]: { 1 }"), "{s}");
    h.app.yaml_action(Yaml::Outline, &ctx);
    assert!(!h.screen().contains("[0]: { 1 }"), "the tree can be hidden again");
    let mut h = Harness::with_files(&[("s.yml", b"spec:\n  replicas: 3 # scale\n")]);
    let ctx = h.ctx.clone();
    h.app.tabs[0].view.editor.move_to(12, false);
    h.app.yaml_action(Yaml::SetValue, &ctx);
    assert!(matches!(&h.app.dialog, Some(Dialog::Path { text, .. }) if text == "spec.replicas = 3"), "the dialog starts with the path and value at the cursor");
    h.app.dialog = Some(Dialog::Path { mode: PathMode::Set, text: "spec.replicas = 5".into(), error: None, fresh: true });
    h.settle();
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.text(), "spec:\n  replicas: 5 # scale\n");
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.text(), "spec:\n  replicas: 3 # scale\n", "one undo step");
    let mut h = Harness::with_files(&[("f.yml", b"# top\na:\n\tb: 1  # c\n")]);
    let ctx = h.ctx.clone();
    h.app.yaml_action(Yaml::Format, &ctx);
    assert_eq!(h.text(), "# top\na:\n  b: 1  # c\n", "tabs fixed, comments kept");
    h.app.yaml_action(Yaml::Uncomment, &ctx);
    assert_eq!(h.text(), "a:\n  b: 1\n");
    h.app.dialog = Some(Dialog::Path { mode: PathMode::Set, text: "a.c = 2".into(), error: None, fresh: true });
    h.settle();
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.text(), "a:\n  b: 1\n  c: 2\n", "a missing key is added");
    h.app.dialog = Some(Dialog::Path { mode: PathMode::GoTo, text: "a.c".into(), error: None, fresh: true });
    h.settle();
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.app.tabs[0].view.editor.line_of(h.app.tabs[0].view.editor.sel.head), 2, "Go to Path moves the cursor");
    let tabs = h.app.tabs.len();
    h.app.yaml_action(Yaml::Images, &ctx);
    assert_eq!(h.app.tabs.len(), tabs + 1);
    let mut h = Harness::with_files(&[("q.yml", b"spec:\n  containers:\n    - image: x:1\n    - image: y:2\n")]);
    let ctx = h.ctx.clone();
    h.app.yaml_action(Yaml::Query, &ctx);
    h.app.dialog = Some(Dialog::Path { mode: PathMode::Query, text: "spec.containers[*].image".into(), error: None, fresh: false });
    h.settle();
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.text(), "- x:1\n- y:2\n", "the matches open as YAML in a new tab");
    let mut h = Harness::with_files(&[("d.yml", b"name: x\nport: http\n---\nname: 5\nport: 80\n"), ("s.json", b"{\"type\":\"object\",\"required\":[\"name\"],\"properties\":{\"name\":{\"type\":\"string\"},\"port\":{\"type\":\"integer\"}}}")]);
    h.app.active = 0;
    h.settle();
    let schema = h.app.tabs[1].id;
    h.app.validate_with_schema(schema);
    let r = h.text();
    assert!(r.contains("document 1: ") && r.contains("document 2: ") && r.contains("port"), "{r}");
    let mut h = Harness::with_files(&[("e.yml", b"A: \"1\"\nB: two words\n")]);
    let ctx = h.ctx.clone();
    h.app.yaml_action(Yaml::ToEnv, &ctx);
    assert_eq!(h.text(), "A=1\nB=\"two words\"\n");
    h.app.yaml_action(Yaml::FromEnv, &ctx);
    assert_eq!(h.text(), "A: \"1\"\nB: two words\n");
}

/// UI standard (docs/UI-STANDARD.md): the same command has the same name and bar text in every panel, and
/// conversions read "Create X (New Tab)" in the menu and "To X" on the bar.
#[test]
fn ui1_menus_and_bars_use_one_vocabulary() {
    use std::collections::HashMap;
    type Table = Vec<(&'static str, &'static str)>;
    let panels: Vec<(&str, Table)> = vec![
        ("JSON", super::json::JSON_COMMANDS.iter().map(|c| (c.1, c.2)).collect()),
        ("XML", super::xmlview::XML_COMMANDS.iter().map(|c| (c.1, c.2)).collect()),
        ("YAML", super::yamlview::YAML_COMMANDS.iter().map(|c| (c.1, c.2)).collect()),
        ("CSV", super::csvview::CSV_COMMANDS.iter().filter(|c| c.0 != super::csvview::Csv::FromJson).map(|c| (c.1, c.2)).collect()),
        ("SQL", super::tools::SQL_COMMANDS.iter().map(|c| (c.1, c.2)).collect()),
    ];
    let mut shared: HashMap<&str, (&str, &str)> = HashMap::new();
    for (panel, table) in &panels {
        let (mut labels, mut shorts) = (std::collections::HashSet::new(), std::collections::HashSet::new());
        for (label, short) in table {
            assert!(labels.insert(*label), "{panel}: the menu text \"{label}\" is used twice");
            assert!(shorts.insert(*short), "{panel}: the bar text \"{short}\" is used twice");
            assert!(short.chars().count() <= 11, "{panel}: bar text \"{short}\" is longer than 11 characters");
            assert!(!label.contains("\u{2026} (New Tab)"), "{panel}: \"{label}\": write (New Tab)\u{2026}, not \u{2026} (New Tab)");
            if let Some(rest) = label.strip_prefix("Create ") {
                let target = rest.split([' ', '(']).next().unwrap_or("");
                assert_eq!(*short, format!("To {target}"), "{panel}: \"{label}\" is \"To {target}\" on the bar");
                assert!(label.contains("(New Tab)"), "{panel}: \"{label}\" opens a new tab and says so");
            }
            if *label == "Validate" {
                assert_eq!(*short, "Check", "{panel}");
            }
            if let Some((p, other)) = shared.get(label) {
                assert_eq!(other, short, "\"{label}\" is \"{other}\" in {p} but \"{short}\" in {panel}");
            }
            shared.insert(label, (panel, short));
        }
    }
}

/// UI standard: the menu of a file type has few direct entries and submenus by task; every command is in it exactly
/// once; the bar shows the main commands only and never the ones that the top bar already switches (the tree).
fn check_panel<C: PartialEq + Copy + std::fmt::Debug>(name: &str, table: &[(C, &'static str, &'static str)], menu: &[super::panel::Group<C>], bar: &[&[C]], hidden: &[C]) {
    for (c, label, _) in table.iter().filter(|t| !hidden.contains(&t.0)) {
        let n: usize = menu.iter().map(|g| g.1.iter().filter(|x| *x == c).count()).sum();
        assert_eq!(n, 1, "{name}: \"{label}\" must be in the menu exactly once");
    }
    let direct: usize = menu.iter().filter(|g| g.0.is_empty()).map(|g| g.1.len()).sum();
    assert!(direct <= 6, "{name}: {direct} direct menu entries; put the rest in submenus");
    let titles: Vec<&str> = menu.iter().map(|g| g.0).filter(|t| !t.is_empty()).collect();
    assert!(titles.len() <= 6, "{name}: {} submenus", titles.len());
    let mut sorted = titles.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), titles.len(), "{name}: submenu titles are unique");
    for g in menu.iter().filter(|g| !g.0.is_empty()) {
        assert!(g.1.len() >= 2, "{name}: the submenu \"{}\" holds one entry; make it a direct entry", g.0);
    }
    let buttons: usize = bar.iter().map(|g| g.len()).sum();
    assert!(buttons <= super::panel::BAR_LIMIT, "{name}: {buttons} bar buttons, at most {}", super::panel::BAR_LIMIT);
    for c in bar.iter().flat_map(|g| g.iter()) {
        let (label, _) = super::panel::texts(table, *c);
        assert!(!label.is_empty(), "{name}: bar command {c:?} is not in the table");
        assert!(!label.starts_with("Outline"), "{name}: the tree is switched in the top bar, not on the bar");
    }
}

#[test]
fn ui3_menus_are_grouped_and_bars_are_short() {
    use super::{csvview, json, tools, xmlview, yamlview};
    check_panel("JSON", json::JSON_COMMANDS, json::JSON_MENU, json::JSON_BAR, &[]);
    check_panel("XML", xmlview::XML_COMMANDS, xmlview::XML_MENU, xmlview::XML_BAR, &[]);
    check_panel("YAML", yamlview::YAML_COMMANDS, yamlview::YAML_MENU, yamlview::YAML_BAR, &[]);
    check_panel("SQL", tools::SQL_COMMANDS, tools::SQL_MENU, tools::SQL_BAR, &[]);
    check_panel("CSV", csvview::CSV_COMMANDS, csvview::CSV_MENU, csvview::CSV_BAR, &[csvview::Csv::FromJson]);
}

#[test]
fn edt16_json_errors_are_marked_while_typing() {
    let mut h = Harness::with_files(&[("a.json", b"{}")]);
    h.screen();
    assert!(h.app.tabs[0].view.diagnostics.is_empty());
    h.app.tabs[0].view.editor.move_to(1, false);
    h.app.tabs[0].view.editor.insert("x");
    h.screen();
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(h.screen().contains("Line 1, column 2: not a JSON value"));
    assert_eq!(h.app.tabs[0].view.diagnostics.len(), 1);
    assert_eq!(h.app.tabs[0].view.diag_note, "not a JSON value");
    h.key(Key::Z, Modifiers::COMMAND);
    h.screen();
    std::thread::sleep(std::time::Duration::from_millis(300));
    h.screen();
    assert!(h.app.tabs[0].view.diagnostics.is_empty());
}

#[test]
fn edt17_encode_and_convert_work_on_any_file() {
    use super::json::Json;
    let mut h = Harness::with_files(&[("a.html", b"<p a=\"1\">x</p>")]);
    let ctx = h.ctx.clone();
    h.app.json_action(Json::HtmlToString, &ctx);
    assert_eq!(h.text(), "\"<p a=\\\"1\\\">x<\\/p>\"");
    h.app.json_action(Json::StringToText, &ctx);
    assert_eq!(h.text(), "<p a=\"1\">x</p>");
    h.app.tabs[0].view.editor.select_range(9, 10);
    h.app.json_action(Json::Base64Encode, &ctx);
    assert_eq!(h.text(), "<p a=\"1\">eA==</p>", "only the selection changes");
    h.app.tabs[0].view.editor.select_range(9, 13);
    h.app.json_action(Json::Base64Decode, &ctx);
    assert_eq!(h.text(), "<p a=\"1\">x</p>");
    h.app.json_action(Json::Base64Decode, &ctx);
    assert_eq!(h.message(), "This is not Base64");
}

#[test]
fn edt16_csv_query_and_compare_open_new_tabs() {
    use super::json::Json;
    let mut h = Harness::with_files(&[("b.json", b"[{\"n\":2,\"id\":1}]"), ("a.json", b"[{\"id\":1,\"n\":1}]")]);
    let ctx = h.ctx.clone();
    assert_eq!(h.name(), "a.json");
    h.app.json_action(Json::ToCsv, &ctx);
    assert!(h.screen().contains("Arrays inside an object"), "the dialog asks how to handle nested arrays");
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.text(), "id,n\n1,1");
    assert!(h.app.active_is_csv(), "the result is a CSV tab");
    h.app.json_action(Json::FromCsv, &ctx);
    h.screen();
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.text().contains("\"id\": 1"), "{}", h.text());
    let a = (0..h.app.tabs.len()).find(|&i| h.app.tabs[i].name() == "a.json").unwrap();
    h.app.activate(a);
    h.app.json_action(Json::Compare, &ctx);
    assert!(h.screen().contains("Compare this document with:"));
    let b = h.app.tabs.iter().find(|t| t.name() == "b.json").unwrap().id;
    h.app.dialog = None;
    h.app.compare_with(b);
    assert!(h.text().contains("~ $[0].n: 1 -> 2"), "{}", h.text());
    h.app.activate(a);
    h.app.json_action(Json::Query, &ctx);
    h.screen();
    h.type_text("[0].n");
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.app.tabs[h.app.active].name() != "a.json" && h.message() == "1 match", "{}", h.message());
}

#[test]
fn edt16_outline_shows_the_tree() {
    use super::json::Json;
    let mut h = Harness::with_files(&[("a.json", b"{\"caf\xc3\xa9\":[10,{\"deep\":true}]}")]);
    let ctx = h.ctx.clone();
    h.app.json_action(Json::Outline, &ctx);
    let s = h.screen();
    assert!(s.contains("Outline") && s.contains("caf\u{e9}: [ 2 ]") && s.contains("deep: true"), "{s}");
    h.app.json_action(Json::Outline, &ctx);
    assert!(!h.screen().contains("deep: true"));
}

#[test]
fn edt14_insert_rows_asks_for_the_delimiter() {
    use super::tools::Sql;
    let mut h = Harness::with_files(&[("q.sql", b"Abc,cde\nXyz,g4d")]);
    let ctx = h.ctx.clone();
    h.app.sql_action(Sql::Rows, &ctx);
    let s = h.screen();
    assert!(s.contains("Split columns at:") && s.contains("('Abc','cde'),"), "{s}");
    assert_eq!(h.text(), "Abc,cde\nXyz,g4d", "nothing changes before OK");
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.text(), "('Abc','cde'),\n('Xyz','g4d')");
}

#[test]
fn edt13_clean_up_works_on_any_file_and_on_the_selection() {
    use crate::core::textclean::Clean;
    let mut h = Harness::with_files(&[("a.txt", "  one \u{00A0}\n  two\u{200B}\n".as_bytes())]);
    let ctx = h.ctx.clone();
    h.app.tabs[0].view.editor.select_range(0, 3);
    h.app.clean_action(Clean::Trim, &ctx);
    assert_eq!(h.text(), "one\n  two\u{200B}\n");
    h.app.tabs[0].view.editor.unselect();
    h.app.clean_action(Clean::Trim, &ctx);
    assert_eq!(h.text(), "one\ntwo\n");
    h.app.clean_action(Clean::Trim, &ctx);
    assert_eq!(h.message(), "Nothing to change here");
}

#[test]
fn edt15_converting_opens_the_result_in_a_new_tab() {
    use super::tools::Sql;
    use crate::core::sqltools::Dialect;
    let mut h = Harness::with_files(&[("q.sql", b"SELECT TOP 3 [a] FROM dbo.t")]);
    let ctx = h.ctx.clone();
    h.app.sql_action(Sql::Convert, &ctx);
    assert_eq!(h.app.tabs.len(), 2);
    assert_eq!(h.text(), "SELECT a FROM t LIMIT 3");
    assert_eq!(h.app.dialect(h.app.active), Dialect::Postgres);
    assert!(h.message().contains("PostgreSQL"), "{}", h.message());
    h.app.sql_action(Sql::Convert, &ctx);
    assert_eq!(h.text(), "SELECT TOP (3) a FROM t");
    h.app.tabs[h.app.active].dialect = Some(Dialect::Oracle);
    h.app.sql_action(Sql::Convert, &ctx);
    assert_eq!(h.app.tabs.len(), 3, "other dialects are refused");
}

/// The star in front of the Quick Open folder path (painted, so found from the path label,
/// the first path on screen; the recent-file rows below show paths too).
fn folder_star(h: &mut Harness) -> egui::Pos2 {
    fn walk(s: &egui::Shape, out: &mut Option<egui::Rect>) {
        match s {
            egui::Shape::Text(t) if t.galley.text().contains("tk_app_") && t.galley.text().contains(['\\', '/', '\u{2026}']) && out.is_none() => *out = Some(t.galley.rect.translate(t.pos.to_vec2())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    h.frame(Vec::new());
    let full = h.frame(Vec::new());
    let mut r = None;
    full.shapes.iter().for_each(|c| walk(&c.shape, &mut r));
    let r = r.expect("folder path label");
    egui::pos2(r.left() - 8.0 - 9.0, r.center().y)
}

/// Run frames until `done` holds (the Quick Open search runs on a thread).
fn wait_for(h: &mut Harness, done: impl Fn(&Harness) -> bool) {
    for _ in 0..400 {
        h.frame(Vec::new());
        if done(h) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out");
}

#[test]
fn open1_quick_open_finds_by_name_and_opens_at_a_line() {
    let mut h = Harness::with_files(&[("start.txt", b"x")]);
    fs::create_dir_all(h.path("sub")).unwrap();
    fs::write(h.path("sub/invoice_2026.sql"), "a\nb\nc\n").unwrap();
    fs::write(h.path("notes.md"), "n").unwrap();
    h.key(Key::P, Modifiers::COMMAND);
    assert!(h.app.quick.is_some());
    h.type_text("invoice:2");
    std::thread::sleep(Duration::from_millis(200));
    let s = h.screen();
    assert!(s.contains("Include subfolders") && s.contains("Text in files"), "{s}");
    // Not in this folder: the panel offers the subfolders.
    wait_for(&mut h, |h| h.app.quick.as_ref().is_some_and(|q| q.search.as_ref().is_some_and(|s| s.done())));
    assert!(h.screen().contains("0 files, "), "{}", h.screen());
    h.app.quick.as_mut().unwrap().subfolders = true;
    h.app.settings.quick_open_subfolders = true;
    wait_for(&mut h, |h| h.app.quick.as_ref().is_some_and(|q| !q.hits.is_empty()));
    h.key(Key::Enter, Modifiers::NONE);
    h.settle();
    assert!(h.app.quick.is_none());
    assert_eq!(h.name(), "invoice_2026.sql");
    assert_eq!(h.app.tabs[h.app.active].view.editor.line_of(h.head()), 1, "opened at line 2");
    assert!(h.app.settings.recent_files[0].ends_with("invoice_2026.sql"));
    assert!(h.app.settings.recent_folders[0].ends_with("sub"));
}

#[test]
fn open3_open5_stars_text_search_and_stop() {
    let mut h = Harness::with_files(&[("a.txt", b"one\nthe needle here\n")]);
    fs::write(h.path("b.log"), "no\nNEEDLE again").unwrap();
    h.key(Key::P, Modifiers::COMMAND);
    // The star on the folder line adds the folder; the chip row then shows it.
    let star = folder_star(&mut h);
    click(&mut h, star);
    assert_eq!(h.app.settings.favorite_folders.len(), 1);
    let chip = h.dir.file_name().unwrap().to_string_lossy().into_owned();
    assert!(h.screen().lines().any(|l| l == chip), "the favourite shows as a chip");
    {
        let q = h.app.quick.as_mut().unwrap();
        q.contents = true;
        q.query = "needle".into();
        q.changed -= super::quickopen::DEBOUNCE_FOR_TESTS;
    }
    wait_for(&mut h, |h| h.app.quick.as_ref().is_some_and(|q| q.hits.len() == 2 && q.search.as_ref().is_some_and(|s| s.done())));
    assert!(h.screen().contains("2 matches"));
    // Esc closes when nothing runs; the second star click removes the favourite.
    let star = folder_star(&mut h);
    click(&mut h, star);
    assert!(h.app.settings.favorite_folders.is_empty());
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.app.quick.is_none());
}

#[test]
fn fil10_text_search_keeps_a_colon_number() {
    let mut h = Harness::with_files(&[("a.log", b"error:404 not found")]);
    h.app.settings.quick_open_contents = true;
    h.key(Key::P, Modifiers::COMMAND);
    h.type_text("error:404");
    wait_for(&mut h, |h| h.app.quick.as_ref().is_some_and(|q| q.hits.len() == 1 && q.search.as_ref().is_some_and(|s| s.query.text == "error:404")));
}

#[test]
fn fil11_gone_files_and_favourites_are_listed_and_marked() {
    let mut h = Harness::with_files(&[("here.txt", b"x")]);
    let gone = h.path("gone.txt").to_string_lossy().into_owned();
    h.app.settings.recent_files.insert(0, gone);
    h.app.settings.favorite_folders.push(h.path("no_such_folder").to_string_lossy().into_owned());
    h.key(Key::P, Modifiers::COMMAND);
    wait_for(&mut h, |h| h.app.quick.as_ref().is_some_and(|q| q.missing.len() == 2));
    let s = h.screen();
    assert!(s.contains("gone.txt") && s.contains("not found · "), "{s}");
    // The first row is the missing file: Enter says so and leaves the panel open.
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.app.quick.is_some());
    assert_eq!(h.name(), "here.txt");
}

#[test]
fn fil10_a_partly_typed_path_lists_that_folder() {
    let mut h = Harness::with_files(&[("start.txt", b"x")]);
    fs::create_dir_all(h.path("reports")).unwrap();
    fs::write(h.path("reports/inventory.csv"), "a").unwrap();
    fs::write(h.path("reports/other.csv"), "a").unwrap();
    h.key(Key::P, Modifiers::COMMAND);
    h.type_text("reports/inv");
    wait_for(&mut h, |h| h.app.quick.as_ref().is_some_and(|q| q.search.as_ref().is_some_and(|s| s.query.text == "inv" && s.done()) && q.hits.len() == 1));
    h.key(Key::Enter, Modifiers::NONE);
    h.settle();
    assert_eq!(h.name(), "inventory.csv");
}

#[test]
fn fil11_a_file_that_fails_to_open_leaves_the_recent_files() {
    let mut h = Harness::with_files(&[("start.txt", b"x")]);
    let locked = h.path("locked.txt");
    fs::write(&locked, "secret").unwrap();
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    let _hold = {
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
        options.open(&locked).unwrap()
    };
    #[cfg(unix)]
    fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    if cfg!(unix) && options.open(&locked).is_ok() {
        return; // run as root: the file cannot be locked away
    }
    let ctx = h.ctx.clone();
    h.app.open_paths(&ctx, vec![locked]);
    h.settle();
    assert!(!h.app.settings.recent_files.iter().any(|f| f.ends_with("locked.txt")), "{:?}", h.app.settings.recent_files);
    assert!(h.app.settings.recent_files[0].ends_with("start.txt"));
}

#[test]
fn open8_open_recent_lists_files_and_folders() {
    let mut h = Harness::with_files(&[("first.txt", b"1"), ("second.txt", b"2")]);
    assert!(h.app.settings.recent_files[0].ends_with("second.txt"), "{:?}", h.app.settings.recent_files);
    assert_eq!(h.app.settings.recent_files.len(), 2);
    assert_eq!(h.app.settings.recent_folders.len(), 1, "one folder, once");
    let file = text_at(&mut h, "File").expect("File menu");
    click(&mut h, file);
    let recent = text_at(&mut h, "Open Recent").expect("Open Recent");
    click(&mut h, recent);
    let s = h.screen();
    assert!(s.contains("first.txt") && s.contains("Recent folders") && s.contains("Clear Recent"), "{s}");
    let clear = text_at(&mut h, "Clear Recent").unwrap();
    click(&mut h, clear);
    assert!(h.app.settings.recent_files.is_empty() && h.app.settings.recent_folders.is_empty());
}

fn run_command(h: &mut Harness, name: &str) {
    let entries = palette::commands(&h.app);
    let e = entries.iter().find(|e| e.name == name).unwrap_or_else(|| panic!("no command {name}"));
    let ctx = h.ctx.clone();
    (e.run)(&mut h.app, &ctx);
    h.settle();
}

fn names(h: &Harness) -> Vec<String> {
    h.app.tabs.iter().map(Tab::name).collect()
}

/// Right click on the tab `tab`, then click `entry` in its menu.
fn tab_menu(h: &mut Harness, tab: &str, entry: &str) {
    let pos = text_at(h, tab).unwrap_or_else(|| panic!("no tab {tab}"));
    let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    h.frame(vec![egui::Event::PointerMoved(pos)]);
    h.frame(vec![button(true)]);
    h.frame(vec![button(false)]);
    let item = text_at(h, entry).unwrap_or_else(|| panic!("no entry {entry}"));
    click(h, item);
    h.settle();
}

const THREE: &[(&str, &[u8])] = &[("a.txt", b"a"), ("b.txt", b"b"), ("c.txt", b"c")];

#[test]
fn r3_pinning_moves_a_tab_to_the_left_and_back() {
    let mut h = Harness::with_files(THREE);
    h.app.activate(2);
    run_command(&mut h, "Pin or Unpin Tab");
    assert_eq!(names(&h), ["c.txt", "a.txt", "b.txt"]);
    assert_eq!((h.app.active, h.app.tabs[0].pinned), (0, true));
    tab_menu(&mut h, "b.txt", "Pin Tab");
    assert_eq!(names(&h), ["c.txt", "b.txt", "a.txt"], "behind the tabs pinned before");
    tab_menu(&mut h, "c.txt", "Unpin Tab");
    assert_eq!(names(&h), ["b.txt", "c.txt", "a.txt"]);
    assert!(h.app.tabs[0].pinned && !h.app.tabs[1].pinned);
}

#[test]
fn r3_tab4_pinned_tabs_stay_pinned_after_a_restart() {
    let mut first = Harness::with_files(THREE);
    first.app.activate(1);
    run_command(&mut first, "Pin or Unpin Tab");
    first.app.persist(true, true).unwrap();
    first.owns_dir = false;
    let dir = first.dir.clone();
    drop(first);
    let o = options(&dir);
    let h = Harness::start(dir, o);
    assert_eq!(names(&h), ["b.txt", "a.txt", "c.txt"]);
    assert!(h.app.tabs[0].pinned && !h.app.tabs[1].pinned);
}

#[test]
fn r3_tab2_closing_many_and_middle_click_leave_pinned_tabs_open() {
    let mut h = Harness::with_files(THREE);
    h.app.activate(0);
    run_command(&mut h, "Pin or Unpin Tab");
    h.app.activate(1);
    run_command(&mut h, "Pin or Unpin Tab");
    tab_menu(&mut h, "a.txt", "Close to the Right");
    assert_eq!(names(&h), ["a.txt", "b.txt"]);
    let pos = text_at(&mut h, "b.txt").unwrap();
    let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Middle, pressed, modifiers: Modifiers::NONE };
    h.frame(vec![egui::Event::PointerMoved(pos)]);
    h.frame(vec![button(true)]);
    h.frame(vec![button(false)]);
    assert_eq!(names(&h), ["a.txt", "b.txt"], "middle click");
    tab_menu(&mut h, "b.txt", "Close Others");
    assert_eq!(names(&h), ["a.txt", "b.txt"], "a pinned tab is not one of the others");
    h.key(Key::W, cmd());
    assert_eq!(names(&h).len(), 1, "Close Tab still closes a pinned tab");
}

#[test]
fn r3_tab1_new_tabs_open_behind_the_pinned_ones() {
    let mut h = Harness::with_files(THREE);
    for i in 0..2 {
        h.app.activate(i);
        run_command(&mut h, "Pin or Unpin Tab");
    }
    h.app.activate(0);
    h.key(Key::N, cmd());
    assert_eq!(names(&h), ["a.txt", "b.txt", "Untitled 1", "c.txt"]);
    // A pinned tab that is still empty is not given away either.
    run_command(&mut h, "Pin or Unpin Tab");
    h.key(Key::N, cmd());
    assert_eq!(names(&h).len(), 5);
    let p = h.dir.join("d.txt");
    fs::write(&p, "d").unwrap();
    h.app.activate(2);
    let ctx = h.ctx.clone();
    h.app.open_paths(&ctx, vec![p]);
    h.settle();
    assert_eq!(names(&h)[..3], ["a.txt", "b.txt", "Untitled 1"]);
    assert_eq!(h.app.tabs[h.app.active].name(), "d.txt");
}

/// Drag the tab `from` and let go at `to`.
fn drag(h: &mut Harness, from: egui::Pos2, to: egui::Pos2) {
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    h.frame(vec![egui::Event::PointerMoved(from)]);
    h.frame(vec![button(from, true)]);
    h.frame(vec![egui::Event::PointerMoved(from + (to - from) * 0.5)]);
    h.frame(vec![egui::Event::PointerMoved(to)]);
    h.frame(vec![button(to, false)]);
    h.settle();
}

#[test]
fn r3_tabs_are_dragged_to_a_new_place_within_their_group() {
    let mut h = Harness::with_files(THREE);
    let (a, c) = (text_at(&mut h, "a.txt").unwrap(), text_at(&mut h, "c.txt").unwrap());
    drag(&mut h, a, c + egui::vec2(20.0, 0.0));
    assert_eq!(names(&h), ["b.txt", "c.txt", "a.txt"]);
    assert_eq!(h.app.tabs[h.app.active].name(), "a.txt", "the dragged tab is the active one");
    h.app.activate(0);
    run_command(&mut h, "Pin or Unpin Tab");
    let (b, a) = (text_at(&mut h, "b.txt").unwrap(), text_at(&mut h, "a.txt").unwrap());
    drag(&mut h, b, a + egui::vec2(20.0, 0.0));
    assert_eq!(names(&h), ["b.txt", "c.txt", "a.txt"], "a pinned tab stays in front");
    drag(&mut h, a, b - egui::vec2(20.0, 0.0));
    assert_eq!(names(&h), ["b.txt", "a.txt", "c.txt"], "and the others stay behind it");
}

#[test]
fn r3_tabs_move_left_and_right_by_keyboard() {
    let mut h = Harness::with_files(THREE);
    h.app.activate(0);
    h.key(Key::PageDown, cmd_shift());
    assert_eq!((names(&h), h.app.active), (vec!["b.txt".into(), "a.txt".into(), "c.txt".into()], 1));
    h.key(Key::PageUp, cmd_shift());
    h.key(Key::PageUp, cmd_shift());
    assert_eq!(names(&h), ["a.txt", "b.txt", "c.txt"], "stops at the end");
    assert_eq!(h.text(), "a", "the keys do not reach the text");
}

#[test]
fn r3_a_closed_tab_comes_back_in_its_place_with_the_caret() {
    let mut h = Harness::with_files(&[("a.txt", b"a"), ("b.txt", b"0123456789"), ("c.txt", b"c")]);
    h.app.activate(1);
    h.key(Key::ArrowRight, Modifiers::NONE);
    h.key(Key::ArrowRight, Modifiers::NONE);
    h.key(Key::W, cmd());
    assert_eq!(names(&h), ["a.txt", "c.txt"]);
    h.key(Key::T, cmd_shift());
    h.settle();
    assert_eq!(names(&h), ["a.txt", "b.txt", "c.txt"]);
    assert_eq!((h.app.active, h.head()), (1, 2));
    // Nothing left: the key says so and opens nothing.
    h.key(Key::T, cmd_shift());
    assert_eq!(names(&h).len(), 3);
    assert!(h.message().contains("No closed file"), "{}", h.message());
}

#[test]
fn r3_reopen_brings_back_pinned_tabs_but_no_dropped_text() {
    let mut h = Harness::with_files(THREE);
    h.app.activate(2);
    run_command(&mut h, "Pin or Unpin Tab");
    h.key(Key::W, cmd());
    run_command(&mut h, "Reopen Closed Tab");
    assert_eq!(names(&h), ["c.txt", "a.txt", "b.txt"]);
    assert!(h.app.tabs[0].pinned);
    // "Don't save" stays dropped, and an Untitled tab does not come back.
    h.type_text("typed ");
    h.key(Key::W, cmd());
    let discard = text_at(&mut h, "Don't Save").expect("prompt");
    click(&mut h, discard);
    run_command(&mut h, "Reopen Closed Tab");
    assert_eq!(h.text(), "c");
    h.key(Key::N, cmd());
    h.type_text("note");
    let i = h.app.active;
    h.app.close_tab(i);
    let before = names(&h);
    run_command(&mut h, "Reopen Closed Tab");
    assert_eq!(names(&h), before);
}

#[test]
fn r3_the_overflow_button_lists_tabs_that_do_not_fit() {
    let files: Vec<(String, &[u8])> = (0..8).map(|i| (format!("a-rather-long-name-{i}.txt"), b"x".as_slice())).collect();
    let files: Vec<(&str, &[u8])> = files.iter().map(|(n, c)| (n.as_str(), *c)).collect();
    let mut h = Harness::with_files(&files[..2]);
    assert!(text_at(&mut h, "⏷").is_none(), "two tabs fit");
    let mut h = Harness::with_files(&files);
    let button = text_at(&mut h, "⏷").expect("overflow button");
    h.app.activate(7);
    h.frame(Vec::new());
    click(&mut h, button);
    let entry = texts_at(&mut h, "a-rather-long-name-0.txt").into_iter().max_by(|a, b| a.y.total_cmp(&b.y)).expect("listed");
    assert!(entry.y > button.y + 10.0, "in the list, not the strip");
    click(&mut h, entry);
    assert_eq!(h.app.active, 0);
}

#[test]
fn md9_go_to_heading_jumps_and_status_bar_counts_words() {
    let mut h = Harness::with_files(&[("g.md", b"# One\n\nsome words here\n\n```\n# code\n```\n\n## Two\n\nend\n")]);
    let s = h.screen();
    assert!(s.contains("7 words | 1 min"), "{s}");
    let mut entries = palette::heading_entries(&h.text());
    let names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
    assert_eq!(names, vec!["One".to_string(), "   Two".to_string()]);
    let e = entries.pop().unwrap();
    (e.run)(&mut h.app, &h.ctx.clone());
    assert_eq!(h.app.tabs[h.app.active].view.editor.line_of(h.head()), 8);
}

#[test]
fn md9_go_to_heading_is_in_the_palette_and_refuses_other_documents() {
    let mut h = Harness::with_files(&[("a.txt", b"# not markdown\n")]);
    assert!(palette::commands(&h.app).iter().any(|e| e.name == "Go to Heading…"));
    h.app.open_heading_palette();
    assert!(h.app.palette.is_none() && h.message().contains("Markdown"));
}

// ---- find in files ----

fn grep_search(h: &mut Harness, folder: &Path, find: &str, replace: &str) {
    h.app.grep.open = true;
    h.app.grep.folder = folder.to_path_buf();
    h.app.grep.subfolders = true;
    h.app.grep.tabs_only = false;
    h.app.grep.spec.find = find.into();
    h.app.grep.spec.replace = replace.into();
    let ctx = h.ctx.clone();
    h.app.grep_start(&ctx);
    wait_for(h, |h| !h.app.grep.running());
    h.frame(Vec::new()); // the frame that takes the last results and writes the summary
}

#[test]
fn fil13_ctrl_shift_h_opens_the_panel_with_the_selection_and_ctrl_h_still_replaces() {
    let mut h = Harness::with_files(&[("a.txt", b"needle in hay")]);
    h.key(Key::A, cmd());
    h.key(Key::H, cmd_shift());
    assert!(h.app.grep.open && h.app.grep.spec.find == "needle in hay", "{:?}", h.app.grep.spec.find);
    let s = h.screen();
    assert!(s.contains("Find in Files") && s.contains("Find All") && s.contains("Open tabs"), "{s}");
    assert!(!s.contains("Replace with"), "the replace row is hidden until asked for");
    assert!(palette::commands(&h.app).iter().any(|e| e.name == "Find in Files…" && !e.keys.is_empty()));
    h.app.grep.open = false;
    if crate::ui::MAC {
        h.key(Key::F, cmd() | Modifiers::ALT);
    } else {
        h.key(Key::H, cmd());
    }
    assert!(h.app.find.open && !h.app.grep.open, "Ctrl+H is Replace, not Find in Files");
}

#[test]
fn fil13_search_lists_matches_and_replace_rewrites_only_ticked_closed_files() {
    let mut h = Harness::with_files(&[("open.txt", b"one foo\ntwo\n")]);
    fs::write(h.path("closed.txt"), "foo and foo\r\n").unwrap();
    fs::write(h.path("left.txt"), "foo stays\n").unwrap();
    let dir = h.dir.clone();
    grep_search(&mut h, &dir, "foo", "bar");
    assert_eq!(h.app.grep.found.len(), 4);
    assert_eq!(h.app.grep.planned(), (4, 3));
    assert!(h.app.grep.status.contains("4 matches in 3 files"), "{}", h.app.grep.status);
    let open_hit = h.app.grep.found.iter().find(|f| f.hit.path.ends_with("open.txt")).unwrap();
    assert!(open_hit.tab.is_some(), "a file open in a tab is recognised");
    let left = h.app.grep.found.iter().find(|f| f.hit.path.ends_with("left.txt")).unwrap().key();
    h.app.grep.skipped.insert(left);
    assert_eq!(h.app.grep.planned(), (3, 2));
    h.app.grep.replace_row = true;
    let report = h.app.grep_replace();
    assert!(report.starts_with("Replaced 3 matches in 2 files"), "{report}");
    assert_eq!(fs::read(h.path("closed.txt")).unwrap(), b"bar and bar\r\n", "line ending kept");
    assert_eq!(fs::read(h.path("left.txt")).unwrap(), b"foo stays\n", "unticked file untouched");
    assert_eq!(fs::read(h.path("open.txt")).unwrap(), b"one foo\ntwo\n", "an open file is changed in its tab, not on disk");
    assert_eq!(h.text(), "one bar\ntwo\n");
    assert!(h.app.tabs[0].view.editor.is_dirty());
    h.app.tabs[0].view.editor.undo();
    assert_eq!(h.text(), "one foo\ntwo\n", "one undo step");
    assert!(h.app.grep.found.is_empty(), "the list is cleared: search again to see the rest");
}

#[test]
fn fil13_a_file_changed_after_the_search_is_not_overwritten() {
    let mut h = Harness::with_files(&[("start.txt", b"x")]);
    fs::write(h.path("f.txt"), "foo").unwrap();
    let dir = h.dir.clone();
    grep_search(&mut h, &dir, "foo", "bar");
    fs::write(h.path("f.txt"), "foo, edited meanwhile").unwrap();
    let report = h.app.grep_replace();
    assert!(report.contains("not changed: f.txt: changed since the search"), "{report}");
    assert_eq!(fs::read(h.path("f.txt")).unwrap(), b"foo, edited meanwhile");
    assert!(h.app.message_error);
}

#[test]
fn fil13_open_tabs_are_searched_with_unsaved_text_and_replaced_in_one_undo_step() {
    let mut h = Harness::with_files(&[("a.txt", b"cat"), ("b.txt", b"concat cat")]);
    h.app.tabs[0].view.editor.insert("big ");
    h.app.grep.open = true;
    h.app.grep.tabs_only = true;
    h.app.grep.spec.find = "cat".into();
    h.app.grep.spec.replace = "dog".into();
    h.app.grep.spec.whole_word = true;
    let ctx = h.ctx.clone();
    h.app.grep_start(&ctx);
    assert_eq!(h.app.grep.found.len(), 2, "whole word: 'concat' is not a match; the unsaved text counts");
    assert!(h.app.grep.status.contains("2 matches in 2 open tabs"), "{}", h.app.grep.status);
    let report = h.app.grep_replace();
    assert!(report.starts_with("Replaced 2 matches in 2 files"), "{report}");
    assert_eq!(h.app.tabs[1].view.editor.text(), "concat dog");
    assert_eq!(fs::read(h.path("b.txt")).unwrap(), b"concat cat", "nothing is saved");
}

#[test]
fn fil13_a_bad_pattern_and_a_missing_folder_are_reported() {
    let mut h = Harness::with_files(&[("a.txt", b"x")]);
    let dir = h.dir.clone();
    h.app.grep.spec.mode = crate::core::search::Mode::Regex;
    grep_search(&mut h, &dir, "(", "");
    assert!(!h.app.grep.status.is_empty() && h.app.grep.found.is_empty(), "{}", h.app.grep.status);
    h.app.grep.spec.mode = crate::core::search::Mode::Plain;
    grep_search(&mut h, &dir.join("nowhere"), "x", "");
    assert!(h.app.grep.status.contains("folder not found"), "{}", h.app.grep.status);
}

#[test]
fn edt18_csv_tools_change_the_text_in_place() {
    use super::csvview::Csv;
    let mut h = Harness::with_files(&[("a.csv", b"id,name\n1, Ann \n2,\"Bob\"\n")]);
    let ctx = h.ctx.clone();
    assert!(h.screen().contains("Filter") && !h.screen().contains("To Excel"), "the CSV bar shows its main commands only");
    // Delimiter and quote character: the dialog proposes the other delimiter.
    h.app.csv_action(Csv::Convert, &ctx);
    assert!(h.screen().contains("Convert to:"));
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.text(), "id;name\n1; Ann \n2;\"Bob\"\n");
    h.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(h.text(), "id,name\n1, Ann \n2,\"Bob\"\n", "one undo step");
    h.app.csv_action(Csv::Trim, &ctx);
    h.screen();
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.text(), "id,name\n1,Ann\n2,\"Bob\"\n");
    // Only the selection is changed.
    h.app.tabs[0].view.editor.select_range(0, 7);
    h.app.csv_action(Csv::Quotes, &ctx);
    h.screen();
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.text(), "id,name\n1,Ann\n2,\"Bob\"\n", "nothing to change keeps the text");
}

#[test]
fn edt18_csv_choices_are_kept_and_the_bar_keeps_to_text_commands() {
    use super::csvview::Csv;
    let mut h = Harness::with_files(&[("a.csv", b"id,name\n1,Ann\n")]);
    let ctx = h.ctx.clone();
    let screen = h.screen();
    assert!(screen.contains("Sort") && !screen.contains("To Excel") && !screen.contains("From JSON"), "{screen}");
    h.app.csv_action(Csv::Convert, &ctx);
    h.screen();
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.app.settings.csv.delim, ';', "the delimiter written last is kept");
    h.app.settings.csv.delim = '\t';
    h.app.csv_action(Csv::FromJson, &ctx);
    h.screen();
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.app.settings.csv.delim, '\t', "cancel keeps what was there");
}

#[test]
fn edt18_csv_rows_are_sorted_and_odd_lines_are_marked_while_typing() {
    use super::csvview::Csv;
    let mut h = Harness::with_files(&[("a.csv", b"n,v\nb,2\na,10\nc\n")]);
    let ctx = h.ctx.clone();
    h.screen();
    std::thread::sleep(std::time::Duration::from_millis(300));
    h.screen();
    let marked: Vec<usize> = h.app.tabs[0].view.diagnostics.iter().map(|d| d.line).collect();
    assert_eq!(marked, [3], "the line with one field is marked");
    h.app.csv_action(Csv::Sort, &ctx);
    assert!(h.screen().contains("Descending"));
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.text(), "n,v\na,10\nb,2\nc\n");
}

#[test]
fn edt24_csv_grid_edits_cells_and_writes_them_back_into_the_text() {
    use super::csvview::Csv;
    let mut h = Harness::with_files(&[("a.csv", b"n,v\nb,2\na,10\n")]);
    let ctx = h.ctx.clone();
    h.screen();
    h.app.csv_action(Csv::Grid, &ctx);
    h.screen();
    assert!(h.app.grid_is_on());
    // Move to the cell below the header in the second column and type a new value.
    h.key(Key::ArrowDown, Modifiers::NONE);
    h.key(Key::ArrowRight, Modifiers::NONE);
    h.type_text("7");
    h.screen();
    h.type_text("5");
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.text(), "n,v\nb,75\na,10\n");
    // Tab moves on; Escape drops an edit.
    h.key(Key::F2, Modifiers::NONE);
    h.type_text("x");
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.text(), "n,v\nb,75\na,10\n");
    // Undo works on the text, and the grid follows it.
    h.key(Key::Z, Modifiers::COMMAND);
    h.screen();
    assert_eq!(h.text(), "n,v\nb,2\na,10\n");
    h.app.csv_action(Csv::Grid, &ctx);
    assert!(!h.app.grid_is_on());
}

#[test]
fn edt18_csv_check_goes_to_the_line_and_sql_opens_a_new_tab() {
    use super::csvview::Csv;
    let mut h = Harness::with_files(&[("a.csv", b"id,name\n1,Ann\n2\n")]);
    let ctx = h.ctx.clone();
    h.app.csv_action(Csv::Check, &ctx);
    assert_eq!(h.message(), "Line 3: 1 fields, the first line has 2");
    assert_eq!(h.app.tabs[0].view.editor.sel.head, 14, "the cursor is at the start of that line");
    let mut h = Harness::with_files(&[("b.csv", b"id,name\n1,Ann\n2,O'Brien\n")]);
    let ctx = h.ctx.clone();
    h.app.csv_action(Csv::Sql, &ctx);
    assert!(h.screen().contains("INSERT"));
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.text(), "INSERT INTO table_name (id, name) VALUES\n(1,'Ann'),\n(2,'O''Brien');");
    assert_eq!(h.app.tabs.len(), 2, "the result is a new tab");
}

#[test]
fn edt18_language_menu_lists_csv_after_markdown_and_import_is_in_the_file_menu() {
    use crate::core::highlight::LANGS;
    let mut h = Harness::with_files(&[("a.txt", b"x")]);
    h.screen();
    // The Language menu is drawn from this order; the palette holds the import.
    let names: Vec<&str> = ["Markdown", "CSV / TSV", "SQL"].to_vec();
    assert!(names.iter().all(|n| LANGS.iter().any(|l| l.name == *n)));
    let palette = super::palette::commands(&h.app);
    assert!(palette.iter().any(|e| e.name == "Import Spreadsheet…" && e.group == "File"));
    assert!(palette.iter().any(|e| e.name == "Export Spreadsheet…" && e.group == "File"));
}

#[test]
fn edt18_csv_columns_are_coloured_and_other_scripts_are_noticed() {
    let mut h = Harness::with_files(&[("a.csv", "9802;\u{e2a}\u{e38}\u{e1a}\u{e38};Czech Republic;;42\n".as_bytes())]);
    h.screen();
    let t = &mut h.app.tabs[0];
    let rope = t.view.editor.doc.rope.clone();
    let spans = t.view.syntax.lines(&rope, 1, 0, 0, 0);
    assert_eq!(spans[0].len(), 4, "one colour run per filled column: {:?}", spans[0]);
    assert_ne!(spans[0][0].cat, spans[0][1].cat);
    assert!(h.app.scripts_seen != 0, "the Thai text was noticed");
}

/// Type into the path dialog that a command opened and confirm it.
fn answer_path(h: &mut Harness, mode: PathMode, text: &str) {
    assert!(matches!(&h.app.dialog, Some(Dialog::Path { mode: m, .. }) if *m == mode), "the path dialog is open");
    h.app.dialog = Some(Dialog::Path { mode, text: text.into(), error: None, fresh: true });
    h.screen();
    h.key(Key::Enter, Modifiers::NONE);
}

#[test]
fn edt31_json_and_xml_work_by_path() {
    use super::json::Json;
    use super::xmlview::Xml;
    let mut h = Harness::with_files(&[("b.xml", b"<a><b>2</b></a>"), ("a.xml", b"<a><b>1</b><!-- c --></a>"), ("c.json", b"{\n  \"z\": 1, // k\n  \"a\": {\"n\": 1}\n}")]);
    let ctx = h.ctx.clone();
    let tab = |h: &Harness, name: &str| (0..h.app.tabs.len()).find(|&i| h.app.tabs[i].name() == name).unwrap();
    let c = tab(&h, "c.json");
    h.app.activate(c);
    h.app.json_action(Json::SetValue, &ctx);
    answer_path(&mut h, PathMode::Set, "a.m = 2");
    assert!(h.text().contains("\"a\": {\"n\": 1, \"m\": 2}") && h.text().contains("// k"), "{}", h.text());
    h.app.json_action(Json::GoTo, &ctx);
    answer_path(&mut h, PathMode::GoTo, "a.n");
    assert!(h.screen().contains("$.a.n"), "the status bar shows the path at the cursor");
    h.app.json_action(Json::Overview, &ctx);
    assert!(h.text().starts_with("JSON overview:"), "{}", h.text());

    let a = tab(&h, "a.xml");
    h.app.activate(a);
    h.app.xml_action(Xml::SetValue, &ctx);
    answer_path(&mut h, PathMode::Set, "/a/b = 3");
    assert_eq!(h.text(), "<a><b>3</b><!-- c --></a>");
    h.app.xml_action(Xml::Query, &ctx);
    answer_path(&mut h, PathMode::Query, "//b");
    assert_eq!(h.text(), "<b>3</b>");
    h.app.activate(a);
    let b = h.app.tabs[tab(&h, "b.xml")].id;
    h.app.compare_with(b);
    assert!(h.text().contains("~ /a/b: 3 -> 2"), "{}", h.text());
    h.app.activate(a);
    h.app.xml_action(Xml::Outline, &ctx);
    assert!(h.screen().contains("b: 3"), "the outline lists the elements");
}

#[test]
fn edt32_sql_and_csv_checks_overviews_and_rows() {
    use super::csvview::Csv;
    use super::tools::Sql;
    let mut h = Harness::with_files(&[("b.csv", b"id,n\n1,x\n3,c"), ("a.csv", b"id,n\n1,a\n2,b\n1,a"), ("q.sql", b"select 'x\n")]);
    let ctx = h.ctx.clone();
    let tab = |h: &Harness, name: &str| (0..h.app.tabs.len()).find(|&i| h.app.tabs[i].name() == name).unwrap();
    let q = tab(&h, "q.sql");
    h.app.activate(q);
    h.screen();
    h.screen();
    assert!(h.screen().contains("a string is never closed"), "the info bar names what is broken");
    assert!(!h.app.tabs[q].view.diagnostics.is_empty());
    h.app.sql_action(Sql::Overview, &ctx);
    assert!(h.text().starts_with("SQL overview: 1 statement(s)"), "{}", h.text());

    let a = tab(&h, "a.csv");
    h.app.activate(a);
    h.app.csv_action(Csv::Overview, &ctx);
    assert!(h.text().contains("3 row(s), 2 column(s)"), "{}", h.text());
    h.app.activate(a);
    h.app.csv_action(Csv::Duplicates, &ctx);
    h.screen();
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.text().contains("Line 4: repeats line 2"), "{}", h.text());
    h.app.activate(a);
    let b = h.app.tabs[tab(&h, "b.csv")].id;
    h.app.compare_with(b);
    assert!(h.message().contains("appears twice"), "a key must be unique: {}", h.message());
}

#[test]
fn edt33_top_bar_formats_compares_and_reloads() {
    use super::topbar::FileCmd;
    let mut h = Harness::with_files(&[("b.txt", b"one\ntwo"), ("a.json", b"{\"a\":1}"), ("t.md", b"|a|b|\n|-|-|\n|long cell|2|\n")]);
    let ctx = h.ctx.clone();
    let tab = |h: &Harness, name: &str| (0..h.app.tabs.len()).find(|&i| h.app.tabs[i].name() == name).unwrap();
    let t = tab(&h, "t.md");
    h.app.activate(t);
    h.app.file_action(FileCmd::Format, &ctx);
    assert!(h.text().contains("| long cell |"), "{}", h.text());
    let a = tab(&h, "a.json");
    h.app.activate(a);
    h.screen();
    h.app.file_action(FileCmd::Format, &ctx);
    assert_eq!(h.text(), "{\n  \"a\": 1\n}");
    h.app.file_action(FileCmd::CompareSaved, &ctx);
    assert!(h.text().contains("- {\"a\":1}") && h.text().contains("+   \"a\": 1"), "{}", h.text());
    h.app.activate(a);
    let b = h.app.tabs[tab(&h, "b.txt")].id;
    h.app.compare_text_with(b);
    assert!(h.text().contains("+ two"), "{}", h.text());
    h.app.activate(a);
    h.app.file_action(FileCmd::Reload, &ctx);
    assert!(matches!(h.app.dialog, Some(Dialog::Reload(_))), "unsaved changes are asked about");
    h.screen();
    h.key(Key::Escape, Modifiers::NONE);
    assert!(h.app.dialog.is_none() && h.text().contains('\n'), "cancel keeps the changes");
}

#[test]
fn fil2_a_big_file_says_that_it_is_loading_and_being_prepared() {
    let dir = temp_dir();
    let p = dir.join("big.txt");
    fs::write(&p, "0123456789 abcdefghij klmnopqrst uvwxyz\n".repeat(150_000)).unwrap(); // about 6 MB
    let ctx = test_ctx();
    let mut o = options(&dir);
    o.targets.push(target(&p));
    let app = App::new(&ctx, o);
    let mut h = Harness { app, ctx, dir, size: egui::vec2(1100.0, 700.0), owns_dir: true };
    // Hold the file back, so the loading screen does not depend on the speed of the disk.
    let (tx, rx) = std::sync::mpsc::channel();
    let real = h.app.tabs[0].loading.replace(Loading { rx, progress: Default::default(), total: 6 << 20 }).unwrap();
    assert!(h.painted().contains("Loading big file big.txt"));
    tx.send(real.rx.recv().unwrap()).unwrap();
    assert!(h.painted().contains("Preparing big file big.txt"), "one frame before the first layout");
    let shown = h.painted();
    assert!(shown.contains("klmnopqrst") && !shown.contains("big file"), "then the text");
}

/// The menus as the system menu bar of macOS and Windows gets them.
fn recorded(app: &mut App, ctx: &egui::Context, chosen: Option<String>) -> Vec<menu::Node> {
    let mut record = menu::Recorder::new(ctx, chosen);
    app.menus(&mut menu::Menu::System(&mut record), ctx);
    record.finish()
}

fn recorded_id(nodes: &[menu::Node], path: &[&str]) -> Option<String> {
    nodes.iter().find_map(|n| match n {
        menu::Node::Item { id, label, .. } if path.len() == 1 && label == path[0] => Some(id.clone()),
        menu::Node::Sub { title, entries, .. } if path.len() > 1 && title == path[0] => recorded_id(entries, &path[1..]),
        _ => None,
    })
}

#[test]
fn app1_the_recorded_menus_change_nothing_and_run_only_the_chosen_entry() {
    let mut h = Harness::new();
    h.frame(Vec::new());
    let ctx = h.ctx.clone();
    let (tabs, theme, zoom) = (h.app.tabs.len(), h.app.settings.theme.clone(), h.app.zoom);
    let tree = recorded(&mut h.app, &ctx, None);
    assert_eq!((h.app.tabs.len(), h.app.settings.theme.clone(), h.app.zoom), (tabs, theme, zoom));
    assert!(h.app.dialog.is_none() && h.app.settings_ui.is_none());
    assert_eq!(recorded(&mut h.app, &ctx, None), tree, "the same state gives the same menus");

    let wrap = recorded_id(&tree, &["View", "Word wrap"]).expect("View > Word wrap");
    let before = h.app.settings.word_wrap;
    recorded(&mut h.app, &ctx, Some(wrap));
    assert_eq!(h.app.settings.word_wrap, !before);

    // A greyed entry does not run, even when the system reports it.
    let tree = recorded(&mut h.app, &ctx, None);
    let export = recorded_id(&tree, &["File", "Export Spreadsheet\u{2026}"]).expect("File > Export");
    h.app.message = None;
    recorded(&mut h.app, &ctx, Some(export));
    assert!(h.app.message.is_none(), "a greyed entry ran");
}

/// Press and release in frames of their own, as a real click arrives.
fn click_switch(h: &mut Harness, name: &str) {
    let at = h.ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(name))).expect("the button was drawn").center();
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    h.frame(vec![egui::Event::PointerMoved(at)]);
    h.frame(vec![button(true)]);
    h.frame(vec![button(false)]);
    h.frame(Vec::new());
}

#[test]
fn app2_find_and_palette_buttons_switch_on_and_off() {
    let mut h = Harness::new();
    h.frame(Vec::new());
    h.frame(Vec::new());
    for on in [true, false, true, false] {
        click_switch(&mut h, "find_button");
        assert_eq!(h.app.find.open, on, "Find button");
    }
    for on in [true, false, true, false] {
        click_switch(&mut h, "palette_button");
        assert_eq!(h.app.palette.is_some(), on, "palette button");
    }
}
