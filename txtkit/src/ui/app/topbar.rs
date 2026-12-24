//! Commands every file type shares, shown in the top bar, the File menu and the command palette:
//! format the document, the state of the live check, the file commands (reload, copy path, open the
//! folder, compare) and the extra facts in the status bar.

use super::*;
use crate::core::{jsontools, textdiff, xmltools, yamltools};

/// Command and menu label of the file commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileCmd {
    Format,
    CompareSaved,
    CompareTab,
    Reload,
    CopyPath,
    OpenFolder,
}

pub const FILE_COMMANDS: &[(FileCmd, &str)] = &[
    (FileCmd::Format, "Format Document"),
    (FileCmd::CompareSaved, "Compare with Saved File (New Tab)"),
    (FileCmd::CompareTab, "Compare Text with Another Tab\u{2026}"),
    (FileCmd::Reload, "Reload from Disk\u{2026}"),
    (FileCmd::CopyPath, "Copy File Path"),
    (FileCmd::OpenFolder, "Open Containing Folder"),
];

/// Facts about the caret and the selection for the status bar, made again only when they change.
#[derive(Default)]
pub(super) struct StatusFacts {
    key: (u64, u64, usize, usize),
    text: String,
}

/// Larger documents get no path and no counts in the status bar.
const LIMIT: usize = 2_000_000;

impl App {
    fn can_format(&self) -> bool {
        self.active_is_json() || self.active_is_xml() || self.active_is_yaml() || self.active_is_sql() || self.active_is_markdown()
    }

    pub(super) fn file_enabled(&self, cmd: FileCmd) -> bool {
        let m = self.menu_state();
        let saved = self.tabs.get(self.active).is_some_and(|t| t.path.is_some() && t.loading.is_none());
        match cmd {
            FileCmd::Format => self.can_format() && m.doc && !m.column,
            FileCmd::CompareSaved | FileCmd::Reload | FileCmd::CopyPath | FileCmd::OpenFolder => saved,
            FileCmd::CompareTab => m.tabs > 1,
        }
    }

    pub(super) fn file_action(&mut self, cmd: FileCmd, ctx: &egui::Context) {
        ctx.request_repaint();
        let path = self.tabs.get(self.active).and_then(|t| t.path.clone());
        match cmd {
            FileCmd::Format => self.format_document(ctx),
            FileCmd::CompareSaved => {
                let Some(path) = path else { return self.say("The document has no file yet") };
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        let t = &self.tabs[self.active];
                        let saved = Document::from_bytes_as(&bytes, t.view.editor.doc.meta.encoding).rope.to_string();
                        let (now, name) = (t.view.editor.text(), t.name());
                        self.open_diff(&saved, &now, &format!("{name} (saved file)"), &format!("{name} (in the editor)"));
                    }
                    Err(e) => self.fail(format!("{}: {e}", path.display())),
                }
            }
            FileCmd::CompareTab => {
                let n = self.tabs.len();
                if n < 2 {
                    return self.say("Open the second document in another tab first");
                }
                let other = self.tabs[(self.active + 1) % n].id;
                self.dialog = Some(Dialog::TextCompare { other });
            }
            FileCmd::Reload => {
                let Some(t) = self.tabs.get(self.active) else { return };
                if t.path.is_none() {
                    return self.say("The document has no file yet");
                }
                if t.dirty() {
                    self.dialog = Some(Dialog::Reload(t.id));
                } else {
                    let id = t.id;
                    self.reload_tab(ctx, id);
                }
            }
            FileCmd::CopyPath => match path {
                Some(p) => {
                    ctx.copy_text(p.display().to_string());
                    self.say("File path copied");
                }
                None => self.say("The document has no file yet"),
            },
            FileCmd::OpenFolder => match path {
                Some(p) => {
                    if let Err(e) = show_in_folder(&p) {
                        self.fail(format!("The folder cannot be opened: {e}"));
                    }
                }
                None => self.say("The document has no file yet"),
            },
        }
    }

    pub(super) fn reload_tab(&mut self, ctx: &egui::Context, id: u64) {
        let Some(i) = self.index_of(id) else { return };
        let t = &mut self.tabs[i];
        let Some(p) = t.path.clone() else { return };
        if !p.exists() {
            return self.fail("The file no longer exists");
        }
        t.view.editor.mark_saved();
        t.banner = None;
        t.loading = Some(spawn_load(ctx, p, None));
    }

    fn open_diff(&mut self, old: &str, new: &str, old_name: &str, new_name: &str) {
        match textdiff::report(old, new, old_name, new_name) {
            Some(r) => self.open_result(&r, "Diff"),
            None => self.say("No differences"),
        }
    }

    pub(super) fn text_compare_dialog(&mut self, ctx: &egui::Context, mut other: u64) {
        let (mut ok, mut cancel) = (false, false);
        egui::Window::new("Compare Text").collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
            ui.label("Compare this document with:");
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for (i, t) in self.tabs.iter().enumerate() {
                    if i != self.active {
                        ui.radio_value(&mut other, t.id, format!("{}  {}", i + 1, t.name()));
                    }
                }
            });
            ui.label(egui::RichText::new("Line by line. For JSON, YAML, XML and CSV the type menu compares the data.").weak().small());
            ui.horizontal(|ui| {
                ok = ui.button("OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter));
                cancel = ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
            });
        });
        if ok {
            self.dialog = None;
            self.compare_text_with(other);
        } else if cancel {
            self.dialog = None;
        } else {
            self.dialog = Some(Dialog::TextCompare { other });
        }
    }

    pub(super) fn compare_text_with(&mut self, other: u64) {
        let Some(second) = self.index_of(other) else { return };
        if self.tabs[second].loading.is_some() {
            return self.say("The other document is still loading");
        }
        let (a, b) = (&self.tabs[self.active], &self.tabs[second]);
        let (x, y, na, nb) = (a.view.editor.text(), b.view.editor.text(), a.name(), b.name());
        self.open_diff(&x, &y, &na, &nb);
    }

    pub(super) fn reload_dialog(&mut self, ctx: &egui::Context, id: u64) {
        let Some(name) = self.index_of(id).map(|i| self.tabs[i].name()) else {
            self.dialog = None;
            return;
        };
        let (mut ok, mut cancel) = (false, false);
        egui::Window::new("Reload from Disk").collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
            ui.label(format!("{name} has changes that are not saved. Reloading discards them."));
            ui.horizontal(|ui| {
                ok = ui.button("OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter));
                cancel = ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
            });
        });
        if ok {
            self.dialog = None;
            self.reload_tab(ctx, id);
        } else if cancel {
            self.dialog = None;
        } else {
            self.dialog = Some(Dialog::Reload(id));
        }
    }

    /// Run the format command of the file type on the selection or the whole document.
    fn format_document(&mut self, ctx: &egui::Context) {
        if self.active_is_json() {
            self.json_action(super::json::Json::Format, ctx);
        } else if self.active_is_xml() {
            self.xml_action(super::xmlview::Xml::Format, ctx);
        } else if self.active_is_yaml() {
            self.yaml_action(super::yamlview::Yaml::Format, ctx);
        } else if self.active_is_sql() {
            self.sql_action(super::tools::Sql::Format, ctx);
        } else if self.active_is_markdown() {
            self.format_tables(ctx);
        } else {
            self.say("There is no formatter for this file type");
        }
    }

    /// Markdown: format and align every table outside code fences.
    fn format_tables(&mut self, ctx: &egui::Context) {
        if self.preview_mode(ctx) == "preview" {
            return self.say(crate::ui::keys("Switch to the source to edit (Ctrl+Shift+U)"));
        }
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        let (mut fence, mut table, mut starts) = (false, false, Vec::new());
        for (row, line) in t.view.editor.text().lines().enumerate() {
            let line = line.trim_start();
            if line.starts_with("```") || line.starts_with("~~~") {
                fence = !fence;
            }
            let now = !fence && line.starts_with('|');
            if now && !table {
                starts.push(row);
            }
            table = now;
        }
        let ed = &mut t.view.editor;
        let back = ed.line_of(ed.sel.head);
        let mut changed = 0;
        // From the end, so that the rows before keep their numbers.
        for &row in starts.iter().rev() {
            ed.move_to(ed.line_start(row), false);
            changed += usize::from(ed.md_table_format());
        }
        ed.move_to(ed.line_start(back.min(ed.line_count() - 1)), false);
        t.view.want_focus = true;
        if changed == 0 {
            self.say("No table to format");
        }
    }

    /// The problems the live check found in the active tab: how many and where the first one is;
    /// `None` when the file type has no live check.
    pub(super) fn check_state(&self) -> Option<(usize, Option<usize>)> {
        let t = self.tabs.get(self.active)?;
        if !(self.active_is_json() || self.active_is_xml() || self.active_is_yaml() || self.active_is_csv() || self.active_is_sql() || (self.active_is_markdown() && self.settings.markdown_lint)) {
            return None;
        }
        let d = &t.view.diagnostics;
        let e = &t.view.editor;
        let first = d.iter().map(|d| d.line).min().map(|l| e.line_start(l.min(e.line_count() - 1)));
        Some((d.len(), self.doc_problem().map(|p| p.0).or(first)))
    }

    /// Words of the selection, path at the caret and number of documents.
    pub(super) fn status_facts(&mut self) -> String {
        let Some(t) = self.tabs.get(self.active) else { return String::new() };
        let e = &t.view.editor;
        let (a, b) = e.sel.range();
        let key = (t.id, e.revision(), e.sel.head, b - a);
        if self.status_facts.key == key {
            return self.status_facts.text.clone();
        }
        let mut parts = Vec::new();
        if e.len() <= LIMIT && t.loading.is_none() {
            if b > a && !self.active_is_markdown() {
                let s = e.selected_text();
                parts.push(format!("{} words, {} chars", s.split_whitespace().count(), s.chars().count()));
            }
            if self.active_is_yaml() {
                let text = e.text();
                let path = yamltools::path_at(&text, e.line_of(e.sel.head));
                if !path.is_empty() {
                    parts.push(path);
                }
                let docs = yamltools::split_documents(&text).len();
                if docs > 1 {
                    parts.push(format!("{docs} documents"));
                }
            } else if self.active_is_json() || self.active_is_xml() {
                let text = e.text();
                let at = text.char_indices().nth(e.sel.head).map_or(text.len(), |(i, _)| i);
                let path = if self.active_is_json() { jsontools::path_at(&text, at).ok() } else { xmltools::path_at(&text, at).ok() };
                parts.extend(path);
            }
        }
        let text = parts.iter().map(|p| if p.chars().count() > 60 { format!("\u{2026}{}", p.chars().skip(p.chars().count() - 60).collect::<String>()) } else { p.clone() }).collect::<Vec<_>>().join(" | ");
        self.status_facts = StatusFacts { key, text: text.clone() };
        text
    }

    /// The "This File" submenu of the File menu.
    pub(super) fn file_menu_entries(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.set_min_width(280.0);
        let mut chosen = None;
        for (cmd, label) in FILE_COMMANDS {
            if ui.add_enabled(self.file_enabled(*cmd), mi(label, "")).clicked() {
                chosen = Some(*cmd);
            }
        }
        if let Some(cmd) = chosen {
            ui.close_menu();
            self.file_action(cmd, ctx);
        }
    }
}

/// Show the file in the system's file manager.
fn show_in_folder(path: &Path) -> std::io::Result<()> {
    let mut command;
    if cfg!(target_os = "macos") {
        command = std::process::Command::new("open");
        command.arg("-R").arg(path);
    } else if cfg!(windows) {
        command = std::process::Command::new("explorer");
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(path);
        command.arg(arg);
    } else {
        command = std::process::Command::new("xdg-open");
        command.arg(path.parent().unwrap_or(path));
    }
    command.spawn().map(drop)
}
