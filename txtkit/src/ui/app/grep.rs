//! Find in Files (Ctrl+Shift+H, FIL-13): a panel at the bottom that searches a folder or the open
//! tabs with the options of the Find panel, lists every match with the replacement it would get,
//! and replaces in the files that stay ticked. A file that is open in a tab is changed in the tab
//! (one undo step, not saved); any other file is rewritten on disk with its own encoding and line
//! endings. The search itself is `core::grep`.

use std::collections::HashSet;

use super::*;
use super::quickopen::path_tail;
use crate::core::grep::{replace_in_file, scan, GrepQuery, GrepSearch, Hit, Stamp};
use crate::core::search::{Mode, SearchSpec};

const ROW_H: f32 = 20.0;
const MATCH_BG: egui::Color32 = egui::Color32::from_rgba_premultiplied(120, 30, 30, 90);
const NEW_BG: egui::Color32 = egui::Color32::from_rgba_premultiplied(25, 95, 45, 90);

/// A match and the tab that holds its file, when one does.
pub struct Found {
    pub hit: Hit,
    pub tab: Option<u64>,
}

impl Found {
    /// Matches of one file or tab share a key.
    pub fn key(&self) -> String {
        self.tab.map_or_else(|| self.hit.path.display().to_string(), |id| format!("tab:{id}"))
    }
}

#[derive(Default)]
pub struct GrepUi {
    pub open: bool,
    pub replace_row: bool,
    pub spec: SearchSpec,
    pub folder: PathBuf,
    pub subfolders: bool,
    /// File name patterns, for example `*.rs, *.md, !*.min.js`.
    pub filter: String,
    /// Search the open tabs instead of a folder.
    pub tabs_only: bool,
    search: Option<GrepSearch>,
    pub found: Vec<Found>,
    /// Files and tabs left out of the replacement (their key).
    pub skipped: HashSet<String>,
    /// "Replace All" was pressed and waits for the second click.
    pub confirm: bool,
    pub status: String,
    focus: bool,
    /// Asked for by the menu (which cannot call `open_grep` itself): open, with the replace row or not.
    pub want: Option<bool>,
}

enum Row {
    File(usize),
    Hit(usize),
}

impl GrepUi {
    /// Matches grouped by file: (key, first index, count), in result order.
    fn groups(&self) -> Vec<(String, usize, usize)> {
        let mut v: Vec<(String, usize, usize)> = Vec::new();
        for (i, f) in self.found.iter().enumerate() {
            let k = f.key();
            match v.last_mut() {
                Some(g) if g.0 == k => g.2 += 1,
                _ => v.push((k, i, 1)),
            }
        }
        v
    }

    /// Matches and files that a replacement would change.
    pub fn planned(&self) -> (usize, usize) {
        let groups: Vec<_> = self.groups().into_iter().filter(|g| !self.skipped.contains(&g.0)).collect();
        (groups.iter().map(|g| g.2).sum(), groups.len())
    }

    pub fn running(&self) -> bool {
        self.search.as_ref().is_some_and(|s| !s.done())
    }
}

impl App {
    /// Ctrl+Shift+H: show the panel, prefilled from a one-line selection; `replace` shows the replace row.
    pub(super) fn open_grep(&mut self, replace: bool) {
        let sel = self.tabs.get(self.active).and_then(|t| {
            let e = &t.view.editor;
            let s = e.selected_text();
            let first: String = s.chars().take_while(|c| !matches!(c, '\r' | '\n')).take(500).collect();
            (!e.sel.is_empty() && !first.is_empty()).then_some(first)
        });
        let folder = self.tabs.get(self.active).and_then(|t| t.path.as_deref()).and_then(|p| std::path::absolute(p).ok()).and_then(|p| p.parent().map(Path::to_path_buf));
        let g = &mut self.grep;
        if !g.open {
            g.subfolders = true;
            g.spec = SearchSpec { find: g.spec.find.clone(), replace: g.spec.replace.clone(), ..self.find.spec.clone() };
        }
        g.open = true;
        g.focus = true;
        g.replace_row |= replace;
        if let Some(s) = sel {
            g.spec.find = s;
        }
        if g.folder.as_os_str().is_empty() || folder.is_some() && !g.running() && g.found.is_empty() {
            g.folder = folder.or_else(|| self.settings.recent_folders.first().map(PathBuf::from)).or_else(|| std::env::current_dir().ok()).unwrap_or_default();
        }
    }

    /// Start the search with the panel's settings. Stops one that still runs.
    pub(super) fn grep_start(&mut self, ctx: &egui::Context) {
        let g = &mut self.grep;
        g.search = None;
        g.found.clear();
        g.skipped.clear();
        g.confirm = false;
        let compiled = match g.spec.compile() {
            Ok(c) => c,
            Err(e) => {
                g.status = e;
                return;
            }
        };
        if g.tabs_only {
            let mut limited = false;
            for t in &self.tabs {
                let text = t.view.editor.doc.rope.to_string();
                let path = t.path.clone().unwrap_or_else(|| PathBuf::from(t.name()));
                for hit in scan(&path, Stamp { len: 0, modified: None }, &text, &compiled) {
                    if g.found.len() >= crate::core::filesearch::MAX_HITS {
                        limited = true;
                        break;
                    }
                    g.found.push(Found { hit, tab: Some(t.id) });
                }
            }
            g.status = summary(g.found.len(), g.groups().len(), "open tab", limited);
        } else {
            if !g.folder.is_dir() {
                g.status = format!("{}: folder not found", g.folder.display());
                return;
            }
            let c = ctx.clone();
            g.status.clear();
            g.search = Some(GrepSearch::start(GrepQuery { folder: g.folder.clone(), subfolders: g.subfolders, spec: g.spec.clone(), filter: g.filter.clone() }, move || c.request_repaint()));
        }
    }

    /// Take what the search found so far and update the status line.
    fn grep_poll(&mut self, ctx: &egui::Context) {
        let Some(s) = &self.grep.search else { return };
        // `done` first: everything is sent before it is set, so nothing is left behind after it.
        let done = s.done();
        let new = s.take();
        let (files, limited, errors, cancelled) = (s.progress.files.load(Ordering::Relaxed), s.progress.limited.load(Ordering::Relaxed), s.progress.errors.load(Ordering::Relaxed), s.cancelled());
        let current = s.progress.current.lock().map(|c| c.clone()).unwrap_or_default();
        let error = s.error.clone();
        let mut last: Option<(PathBuf, Option<u64>)> = None;
        for hit in new {
            let tab = match &last {
                Some((p, t)) if *p == hit.path => *t,
                _ => self.tabs.iter().find(|t| t.path.as_deref().is_some_and(|p| same_file(p, &hit.path))).map(|t| t.id),
            };
            last = Some((hit.path.clone(), tab));
            self.grep.found.push(Found { hit, tab });
        }
        let g = &mut self.grep;
        if let Some(e) = error {
            g.status = e;
        } else if done {
            let mut text = summary(g.found.len(), g.groups().len(), "file", limited);
            text.push_str(&format!(" · {files} files searched"));
            if cancelled {
                text.push_str(" (stopped)");
            }
            if errors > 0 {
                text.push_str(&format!(" · {errors} not readable"));
            }
            g.status = text;
        } else {
            g.status = format!("Searching… {files} files, {} matches · {}", g.found.len(), path_tail(&current, 50));
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    /// Replace in every ticked file and tab. Returns a one-line report.
    pub(super) fn grep_replace(&mut self) -> String {
        let compiled = match self.grep.spec.compile() {
            Ok(c) => c,
            Err(e) => return e,
        };
        let groups: Vec<(String, usize, usize)> = self.grep.groups().into_iter().filter(|g| !self.grep.skipped.contains(&g.0)).collect();
        let (mut done, mut files, mut failed) = (0usize, 0usize, Vec::new());
        for (_, first, _) in groups {
            let (tab, path, stamp) = {
                let f = &self.grep.found[first];
                (f.tab, f.hit.path.clone(), f.hit.stamp)
            };
            let name = file_name(&path);
            if let Some(id) = tab {
                let Some(i) = self.index_of(id) else {
                    failed.push(format!("{name}: tab was closed"));
                    continue;
                };
                let e = &mut self.tabs[i].view.editor;
                let text = e.doc.rope.to_string();
                let edits = compiled.replace_edits(&e.doc.rope, &text, None);
                if !edits.is_empty() {
                    done += e.replace_many(&edits);
                    files += 1;
                }
            } else {
                match replace_in_file(&path, &compiled, stamp) {
                    Ok(0) => {}
                    Ok(n) => {
                        done += n;
                        files += 1;
                    }
                    Err(e) => failed.push(format!("{name}: {e}")),
                }
            }
        }
        let mut report = format!("Replaced {done} match{} in {files} file{}", if done == 1 { "" } else { "es" }, if files == 1 { "" } else { "s" });
        if !failed.is_empty() {
            report.push_str(&format!("; not changed: {}", failed.join("; ")));
        }
        self.grep.found.clear();
        self.grep.skipped.clear();
        self.grep.confirm = false;
        self.grep.search = None;
        self.grep.status.clone_from(&report);
        if failed.is_empty() {
            self.say(report.clone());
        } else {
            self.fail(report.clone());
        }
        report
    }

    /// Open the file or tab of a match and put the caret at it.
    fn grep_goto(&mut self, ctx: &egui::Context, i: usize) {
        let Some(f) = self.grep.found.get(i) else { return };
        let (tab, path, line, col) = (f.tab, f.hit.path.clone(), f.hit.line, f.hit.col);
        // The column is counted in the shown text, which is cut only on very long lines.
        match tab.and_then(|id| self.index_of(id)) {
            Some(n) => {
                self.activate(n);
                let t = &mut self.tabs[n];
                t.view.editor.goto_line(line + 1, col + 1);
                t.view.follow_caret = true;
            }
            None => self.open_at(ctx, &path, Some(line + 1)),
        }
    }

    pub(super) fn grep_panel(&mut self, ctx: &egui::Context) {
        if let Some(replace) = self.grep.want.take() {
            self.open_grep(replace);
        }
        if !self.grep.open {
            return;
        }
        self.grep_poll(ctx);
        let (mut start, mut stop, mut close, mut pick, mut replace_now, mut goto) = (false, false, false, false, false, None);
        let (mut toggle_skip, mut open_file) = (None, None);
        let running = self.grep.running();
        let (planned_matches, planned_files) = self.grep.planned();
        let groups = self.grep.groups();
        let mut rows: Vec<Row> = Vec::with_capacity(self.grep.found.len() + groups.len());
        for (gi, (_, first, count)) in groups.iter().enumerate() {
            rows.push(Row::File(gi));
            rows.extend((*first..first + count).map(Row::Hit));
        }
        let frame = bar_frame(ctx);
        egui::TopBottomPanel::bottom("find_in_files").resizable(true).default_height(260.0).frame(frame).show(ctx, |ui| {
            let g = &mut self.grep;
            ui.horizontal(|ui| {
                ui.strong("Find in Files");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("\u{2715}").on_hover_text("Close (Esc)").clicked() {
                        close = true;
                    }
                    ui.toggle_value(&mut g.replace_row, "Replace").on_hover_text("Show the replacement field");
                });
            });
            ui.horizontal(|ui| {
                let hint = "Find…";
                let r = ui.add(egui::TextEdit::singleline(&mut g.spec.find).hint_text(hint).desired_width((ui.available_width() - 330.0).max(120.0)));
                if g.focus {
                    r.request_focus();
                    g.focus = false;
                }
                if r.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                    close = true;
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    start = true;
                    r.request_focus();
                }
                ui.toggle_value(&mut g.spec.match_case, "Aa").on_hover_text("Match case");
                ui.toggle_value(&mut g.spec.whole_word, "W").on_hover_text("Whole word");
                let label = match g.spec.mode {
                    Mode::Plain => "Plain text",
                    Mode::Backslash => "Backslash escapes",
                    Mode::Regex => "Regular expression",
                };
                egui::ComboBox::from_id_salt("grep_mode").selected_text(label).show_ui(ui, |ui| {
                    ui.selectable_value(&mut g.spec.mode, Mode::Plain, "Plain text");
                    ui.selectable_value(&mut g.spec.mode, Mode::Backslash, "Backslash escapes (\\n \\t \\xNN)");
                    ui.selectable_value(&mut g.spec.mode, Mode::Regex, "Regular expression");
                });
                if running {
                    if ui.button("Stop").on_hover_text("Stop the search").clicked() {
                        stop = true;
                    }
                } else if ui.button("Find All").on_hover_text("Search (Enter)").clicked() {
                    start = true;
                }
            });
            if g.replace_row {
                ui.horizontal(|ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut g.spec.replace).hint_text("Replace with…").desired_width((ui.available_width() - 330.0).max(120.0)));
                    if r.changed() {
                        g.confirm = false;
                    }
                    if g.confirm {
                        ui.colored_label(ui.visuals().warn_fg_color, format!("Replace {planned_matches} in {planned_files} file(s)? This changes files on disk."));
                        if ui.button("Replace").clicked() {
                            replace_now = true;
                        }
                        if ui.button("Cancel").clicked() {
                            g.confirm = false;
                        }
                    } else if ui.add_enabled(planned_matches > 0 && !running, egui::Button::new(format!("Replace All ({planned_matches})"))).on_hover_text("Replaces in the ticked files below; asks once more").clicked() {
                        g.confirm = true;
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.radio_value(&mut g.tabs_only, false, "Folder");
                ui.radio_value(&mut g.tabs_only, true, "Open tabs");
                if !g.tabs_only {
                    ui.checkbox(&mut g.subfolders, "Subfolders");
                    if ui.small_button("Change…").on_hover_text("Choose the folder to search").clicked() {
                        pick = true;
                    }
                    let full = g.folder.display().to_string();
                    ui.label(path_tail(&full, 40)).on_hover_text(&full);
                    ui.label("Files:");
                    ui.add(egui::TextEdit::singleline(&mut g.filter).hint_text("*.rs, *.md, !*.min.js").desired_width(150.0)).on_hover_text("Name patterns with * and ?, separated by commas; ! excludes");
                }
            });
            ui.weak(&g.status);
            ui.separator();
            let weak = ui.visuals().weak_text_color();
            let text_color = ui.visuals().text_color();
            let mono = egui::TextStyle::Monospace.resolve(ui.style());
            let show_new = g.replace_row && !g.spec.replace.is_empty() || g.replace_row && g.spec.mode == Mode::Regex;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, ROW_H, rows.len(), |ui, range| {
                for r in &rows[range] {
                    match r {
                        Row::File(gi) => {
                            let (key, first, count) = &groups[*gi];
                            let f = &g.found[*first];
                            ui.horizontal(|ui| {
                                if g.replace_row {
                                    let mut on = !g.skipped.contains(key);
                                    if ui.checkbox(&mut on, "").on_hover_text("Include this file in the replacement").changed() {
                                        toggle_skip = Some(key.clone());
                                    }
                                }
                                let name = if f.tab.is_some() && f.hit.path.parent().is_none_or(|p| p.as_os_str().is_empty()) { file_name(&f.hit.path) } else { f.hit.path.strip_prefix(&g.folder).unwrap_or(&f.hit.path).display().to_string() };
                                let open_note = if f.tab.is_some() && !g.tabs_only { "  (open: changed in the tab, not saved)" } else { "" };
                                if ui.add(egui::Button::new(egui::RichText::new(name).strong()).frame(false)).clicked() {
                                    open_file = Some(*first);
                                }
                                ui.weak(format!("{count}{open_note}"));
                            });
                        }
                        Row::Hit(i) => {
                            let h = &g.found[*i].hit;
                            let skipped = g.skipped.contains(&g.found[*i].key());
                            let chars: Vec<char> = h.text.chars().collect();
                            let lead = chars.iter().take(h.col).take_while(|c| c.is_whitespace()).count();
                            let (a, b) = (h.col.min(chars.len()), (h.col + h.len).min(chars.len()));
                            let part = |x: usize, y: usize| chars[x.min(y)..y].iter().collect::<String>();
                            let mut job = egui::text::LayoutJob::default();
                            let fmt = |color, bg| egui::TextFormat { font_id: mono.clone(), color, background: bg, ..Default::default() };
                            let dim = if skipped { weak } else { text_color };
                            job.append(&format!("{:>5}  ", h.line + 1), 0.0, fmt(weak, egui::Color32::TRANSPARENT));
                            job.append(&part(lead, a), 0.0, fmt(dim, egui::Color32::TRANSPARENT));
                            job.append(&part(a, b), 0.0, fmt(dim, MATCH_BG));
                            if show_new && !skipped {
                                job.append(&h.replacement, 0.0, fmt(dim, NEW_BG));
                            }
                            job.append(&part(b, chars.len()), 0.0, fmt(dim, egui::Color32::TRANSPARENT));
                            let resp = ui.add(egui::Label::new(job).truncate().sense(egui::Sense::click()));
                            if resp.clicked() {
                                goto = Some(*i);
                            }
                        }
                    }
                }
            });
        });
        if let Some(k) = toggle_skip {
            if !self.grep.skipped.remove(&k) {
                self.grep.skipped.insert(k);
            }
            self.grep.confirm = false;
        }
        if pick {
            if let Some(dir) = rfd::FileDialog::new().set_directory(&self.grep.folder).pick_folder() {
                self.grep.folder = dir;
            }
        }
        if stop {
            if let Some(s) = &self.grep.search {
                s.cancel();
            }
        }
        if let Some(i) = open_file.or(goto) {
            self.grep_goto(ctx, i);
        }
        if replace_now {
            self.grep_replace();
        }
        if start {
            self.grep_start(ctx);
        }
        if close && self.grep.confirm {
            self.grep.confirm = false; // Esc first withdraws the question
        } else if close {
            self.grep.open = false;
            self.grep.search = None;
            if let Some(t) = self.tabs.get_mut(self.active) {
                t.view.want_focus = true;
            }
        }
    }
}

fn summary(matches: usize, files: usize, unit: &str, limited: bool) -> String {
    let more = if limited { " (limit reached)" } else { "" };
    if matches == 0 {
        return "No match".to_owned();
    }
    format!("{matches} match{} in {files} {unit}{}{more}", if matches == 1 { "" } else { "es" }, if files == 1 { "" } else { "s" })
}
