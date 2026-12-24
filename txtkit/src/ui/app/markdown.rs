//! Markdown commands: one table drives the Markdown menu, the command palette and the shortcuts
//! (which are active in Markdown documents only, where this layer wins over the general keys).

use super::*;
use crate::core::editor::Prefix;
use crate::core::{mdlint, mdrender, mdtext};
use crate::ui::editor_view::ViewDiag;

/// The system's file dialog for images, starting in the document's folder.
pub(super) fn image_dialog(dir: Option<&Path>) -> Option<PathBuf> {
    let mut d = rfd::FileDialog::new().set_title("Insert Image").add_filter("Images", &["png", "jpg", "jpeg", "gif", "svg", "webp", "bmp"]);
    if let Some(dir) = dir {
        d = d.set_directory(dir);
    }
    d.pick_file()
}

/// Lint result of one tab, valid for the text revision `rev`.
pub(super) struct LintState {
    pub rev: u64,
    pub path: Option<PathBuf>,
    pub diags: Vec<mdlint::Diagnostic>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Md {
    Bold,
    Italic,
    Strike,
    Code,
    Highlight,
    Clear,
    Heading(usize),
    HeadingUp,
    HeadingDown,
    Quote,
    CodeBlock,
    Rule,
    Bullet,
    Ordered,
    Task,
    ToggleCheck,
    Renumber,
    TableInsert,
    TableFormat,
    RowBelow,
    RowDelete,
    ColRight,
    ColDelete,
    ColAlign,
    Link,
    Image,
    RefLink,
    Footnote,
    NextProblem,
    PrevProblem,
    FixProblem,
    ToggleProblems,
    Split,
    Preview,
}

pub struct Cmd {
    pub md: Md,
    pub group: &'static str,
    pub label: &'static str,
    pub key: Option<(Modifiers, Key)>,
}

const C: Modifiers = Modifiers::COMMAND;
const A: Modifiers = Modifiers::ALT;
const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;
const CS: Modifiers = Modifiers { alt: false, ctrl: false, shift: true, mac_cmd: false, command: true };
const CA: Modifiers = Modifiers { alt: true, ctrl: false, shift: false, mac_cmd: false, command: true };
const AS: Modifiers = Modifiers { alt: true, ctrl: false, shift: true, mac_cmd: false, command: false };

const CTRL_ALT: Modifiers = Modifiers { alt: true, ctrl: true, shift: false, mac_cmd: false, command: false };
/// Windows / Linux chord, and the macOS one where the first is taken or types a character there.
const fn per(other: Modifiers, mac: Modifiers) -> Modifiers {
    if cfg!(target_os = "macos") {
        mac
    } else {
        other
    }
}

const fn c(md: Md, group: &'static str, label: &'static str, key: Option<(Modifiers, Key)>) -> Cmd {
    Cmd { md, group, label, key }
}

pub const COMMANDS: &[Cmd] = &[
    c(Md::Bold, "Inline", "Bold", Some((C, Key::B))),
    c(Md::Italic, "Inline", "Italic", Some((C, Key::I))),
    c(Md::Strike, "Inline", "Strikethrough", Some((per(AS, CA), Key::Num5))),
    c(Md::Code, "Inline", "Inline Code", Some((C, Key::E))),
    c(Md::Highlight, "Inline", "Highlight", Some((CS, Key::H))),
    c(Md::Clear, "Inline", "Clear Formatting", Some((C, Key::Backslash))),
    c(Md::Heading(1), "Heading", "Heading 1", Some((C, Key::Num1))),
    c(Md::Heading(2), "Heading", "Heading 2", Some((C, Key::Num2))),
    c(Md::Heading(3), "Heading", "Heading 3", Some((C, Key::Num3))),
    c(Md::Heading(4), "Heading", "Heading 4", Some((C, Key::Num4))),
    c(Md::Heading(5), "Heading", "Heading 5", Some((C, Key::Num5))),
    c(Md::Heading(6), "Heading", "Heading 6", Some((C, Key::Num6))),
    c(Md::HeadingUp, "Heading", "Increase Heading Level", Some((C, Key::Equals))),
    c(Md::HeadingDown, "Heading", "Decrease Heading Level", Some((C, Key::Minus))),
    c(Md::Quote, "Block", "Blockquote", Some((CS, if cfg!(target_os = "macos") { Key::B } else { Key::Q }))),
    c(Md::CodeBlock, "Block", "Fenced Code Block", Some((CS, Key::K))),
    c(Md::Rule, "Block", "Horizontal Rule", Some((CS, Key::R))),
    c(Md::Bullet, "List", "Unordered List", Some((CS, Key::Num8))),
    c(Md::Ordered, "List", "Ordered List", Some((CS, Key::Num7))),
    c(Md::Task, "List", "Task List", Some((CS, Key::T))),
    c(Md::ToggleCheck, "List", "Toggle Task Checkbox", None),
    c(Md::Renumber, "List", "Renumber Ordered List", None),
    c(Md::TableInsert, "Table", "Insert Table (3 × 2)", Some((CA, Key::T))),
    c(Md::TableFormat, "Table", "Format & Align Table", Some((per(AS, CTRL_ALT), Key::F))),
    c(Md::RowBelow, "Table", "Insert Row Below", Some((per(A, CTRL_ALT), Key::ArrowDown))),
    c(Md::RowDelete, "Table", "Delete Row", Some((per(AS, CTRL_ALT), Key::Backspace))),
    c(Md::ColRight, "Table", "Insert Column Right", Some((per(A, CTRL_ALT), Key::ArrowRight))),
    c(Md::ColDelete, "Table", "Delete Column", None),
    c(Md::ColAlign, "Table", "Cycle Column Alignment", None),
    c(Md::Link, "Links", "Insert Link", Some((C, Key::K))),
    c(Md::Image, "Links", "Insert Image", Some((CS, Key::I))),
    c(Md::RefLink, "Links", "Insert Reference Link", Some((CS, Key::L))),
    c(Md::Footnote, "Links", "Insert Footnote", Some((CA, if cfg!(target_os = "macos") { Key::N } else { Key::F }))),
    c(Md::NextProblem, "Problems", "Next Problem", Some((NONE, Key::F8))),
    c(Md::PrevProblem, "Problems", "Previous Problem", Some((SHIFT, Key::F8))),
    c(Md::FixProblem, "Problems", "Quick Fix at Caret", Some((C, Key::Period))),
    c(Md::ToggleProblems, "Problems", "Show or Hide Problems List", None),
    c(Md::Split, "View", "Preview Beside Source", Some((CS, Key::M))),
    c(Md::Preview, "View", "Preview Only", Some((CS, Key::U))),
];

/// Shortcut text such as `Ctrl+Shift+K`; empty without a key.
pub fn keys_label(cmd: &Cmd) -> String {
    let Some((m, k)) = cmd.key else { return String::new() };
    let name = match k {
        Key::Equals => "=".to_owned(),
        Key::Minus => "-".to_owned(),
        Key::Backslash => "\\".to_owned(),
        Key::ArrowDown => "Down".to_owned(),
        Key::ArrowRight => "Right".to_owned(),
        Key::Period => ".".to_owned(),
        other => format!("{other:?}").trim_start_matches("Num").to_owned(),
    };
    let mut s = String::new();
    if m.command {
        s.push_str(if crate::ui::MAC { "Cmd+" } else { "Ctrl+" });
    }
    if m.ctrl {
        s.push_str("Control+");
    }
    if m.alt {
        s.push_str(if crate::ui::MAC { "Option+" } else { "Alt+" });
    }
    if m.shift {
        s.push_str("Shift+");
    }
    crate::ui::keys(&(s + &name)).into_owned()
}

/// `keys_label` of every command, built once (the palette wants `&'static str`).
pub fn keys_static(i: usize) -> &'static str {
    static LABELS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    &LABELS.get_or_init(|| COMMANDS.iter().map(keys_label).collect())[i]
}

impl App {
    /// True when the active tab is a Markdown document.
    /// Status bar text for a Markdown document: "N words | M min | " (cached per text revision),
    /// plus the words of a selection ("Sel words").
    pub(super) fn markdown_counts(&self, ui: &egui::Ui, a: usize) -> String {
        let Some(t) = self.tabs.get(a) else { return String::new() };
        let e = &t.view.editor;
        let key = egui::Id::new("md_counts");
        let rev = (t.id, e.revision());
        let words = match ui.data(|d| d.get_temp::<((u64, u64), usize)>(key)) {
            Some((r, w)) if r == rev => w,
            _ => {
                let w = crate::core::mdtext::word_count(&e.text());
                ui.data_mut(|d| d.insert_temp(key, (rev, w)));
                w
            }
        };
        let mut s = format!("{words} words | {} min | ", crate::core::mdtext::reading_minutes(words));
        let (sa, sb) = e.sel.range();
        if sa < sb && e.column.is_none() && sb - sa <= 1_000_000 {
            s.push_str(&format!("{} words selected | ", crate::core::mdtext::word_count(&e.selected_text())));
        }
        s
    }

    pub(super) fn active_is_markdown(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|t| t.view.syntax.language().is_some_and(|i| crate::core::highlight::LANGS[i].name == "Markdown"))
    }

    /// Markdown shortcuts; most specific modifier sets first so Ctrl+Shift+K does not fire Ctrl+K.
    pub(super) fn markdown_shortcuts(&mut self, ctx: &egui::Context) {
        let markdown = self.active_is_markdown();
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.view.markdown = markdown;
            t.view.md_wrap_selection = self.settings.markdown_wrap_selection;
        }
        if !markdown || self.palette.is_some() || self.quick.is_some() || self.dialog.is_some() {
            return;
        }
        let mut order: Vec<&Cmd> = COMMANDS.iter().filter(|x| x.key.is_some()).collect();
        order.sort_by_key(|x| {
            let m = x.key.unwrap().0;
            std::cmp::Reverse(m.alt as u8 + m.shift as u8 + m.command as u8 + m.ctrl as u8)
        });
        let mut fired = None;
        ctx.input_mut(|i| {
            // Control+Option+Shift+arrows is the column selection, not a table command.
            let column = i.modifiers.ctrl && i.modifiers.alt && i.modifiers.shift;
            for x in order {
                let (m, k) = x.key.unwrap();
                if column && matches!(k, Key::ArrowDown | Key::ArrowRight) {
                    continue;
                }
                if i.consume_key(m, k) {
                    fired = Some(x.md);
                    break;
                }
            }
        });
        if let Some(md) = fired {
            self.md_action(md, ctx);
        }
    }

    pub(super) fn md_action(&mut self, md: Md, ctx: &egui::Context) {
        if matches!(md, Md::NextProblem | Md::PrevProblem | Md::FixProblem | Md::ToggleProblems) {
            return self.problem_action(md, ctx);
        }
        if matches!(md, Md::Split | Md::Preview) {
            return self.toggle_preview(md, ctx);
        }
        if self.settings.markdown_view == "preview" {
            return self.say(crate::ui::keys("Switch to the source to edit (Ctrl+Shift+U)"));
        }
        let clip = || arboard::Clipboard::new().and_then(|mut c| c.get_text()).ok();
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        if t.view.column_mode || t.view.editor.column.is_some() {
            return self.say("Markdown commands do not work in column mode");
        }
        // Ask for the image file first; cancelling changes nothing.
        let image = if md == Md::Image {
            let dir = t.path.as_deref().and_then(|p| std::path::absolute(p).ok()).and_then(|p| p.parent().map(Path::to_path_buf));
            let Some(file) = (self.pick_image)(dir.as_deref()) else { return };
            let name = file.file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            Some((mdtext::image_target(&file, dir.as_deref()), name))
        } else {
            None
        };
        let e = &mut t.view.editor;
        let done = match md {
            Md::Bold => e.md_wrap("**", "**"),
            Md::Italic => e.md_wrap("*", "*"),
            Md::Strike => e.md_wrap("~~", "~~"),
            Md::Code => e.md_wrap("`", "`"),
            Md::Highlight => e.md_wrap("==", "=="),
            Md::Clear => e.md_clear_format(),
            Md::Heading(n) => e.md_heading(n),
            Md::HeadingUp => e.md_heading_step(-1),
            Md::HeadingDown => e.md_heading_step(1),
            Md::Quote => e.md_prefix(Prefix::Quote),
            Md::CodeBlock => e.md_codeblock(),
            Md::Rule => e.md_hr(),
            Md::Bullet => e.md_prefix(Prefix::Bullet),
            Md::Ordered => e.md_prefix(Prefix::Ordered),
            Md::Task => e.md_prefix(Prefix::Task),
            Md::ToggleCheck => e.md_toggle_checkbox(),
            Md::Renumber => e.md_renumber(),
            Md::TableInsert => e.md_table_insert(3, 2),
            Md::TableFormat => e.md_table_format(),
            Md::RowBelow => e.md_table_row_below(),
            Md::RowDelete => e.md_table_row_delete(),
            Md::ColRight => e.md_table_col_right(),
            Md::ColDelete => e.md_table_col_delete(),
            Md::ColAlign => e.md_table_align(),
            Md::Link => e.md_link(clip().as_deref()),
            Md::Image => image.is_some_and(|(target, name)| e.md_image(&target, &name)),
            Md::RefLink => e.md_ref_link(),
            Md::Footnote => e.md_footnote(),
            Md::NextProblem | Md::PrevProblem | Md::FixProblem | Md::ToggleProblems | Md::Split | Md::Preview => false,
        };
        t.view.follow_caret = true;
        ctx.request_repaint();
        if !done {
            let why = match md {
                Md::TableFormat | Md::RowBelow | Md::RowDelete | Md::ColRight | Md::ColDelete | Md::ColAlign => "The caret is not in a table",
                Md::ToggleCheck => "No task item (- [ ]) on the selected lines",
                Md::Renumber => "The caret is not in a numbered list",
                Md::Clear => "Select the text to clear first",
                _ => "Nothing to change here",
            };
            self.say(why);
        }
    }

    /// Navigation, quick fix and the list for the lint findings of the active tab.
    fn problem_action(&mut self, md: Md, ctx: &egui::Context) {
        if md == Md::ToggleProblems {
            self.problems_open = !self.problems_open;
            return;
        }
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        let Some(diags) = t.lint.as_ref().map(|l| l.diags.clone()).filter(|d| !d.is_empty()) else {
            return self.say("No Markdown problems");
        };
        let ed = &mut t.view.editor;
        let head = ed.sel.head;
        let (line, col) = (ed.line_of(head), head - ed.line_start(ed.line_of(head)));
        match md {
            Md::NextProblem | Md::PrevProblem => {
                let key = |d: &mdlint::Diagnostic| (d.line, d.c0);
                let pick = if md == Md::NextProblem {
                    diags.iter().find(|d| key(d) > (line, col)).or(diags.first())
                } else {
                    diags.iter().rev().find(|d| key(d) < (line, col)).or(diags.last())
                };
                if let Some(d) = pick {
                    let p = ed.line_start(d.line) + d.c0;
                    ed.move_to(p, false);
                    t.view.follow_caret = true;
                    let msg = format!("{}: {}", d.code, d.message);
                    self.say(msg);
                }
            }
            _ => {
                let here = diags.iter().filter(|d| d.line == line && d.fix.is_some());
                let best = here.clone().find(|d| d.c0 <= col && col <= d.c1).or(here.clone().next());
                match best.and_then(|d| d.fix.clone().map(|f| (d.code, f))) {
                    Some((code, f)) => {
                        ed.md_apply_fix(&f);
                        t.view.follow_caret = true;
                        self.say(format!("{code}: {}", f.label));
                    }
                    None => self.say("No quick fix on this line"),
                }
            }
        }
        ctx.request_repaint();
    }

    /// Run the lint for the active Markdown tab when its text changed (after a short pause).
    pub(super) fn refresh_lint(&mut self, ctx: &egui::Context) {
        // JSON and CSV tabs use the same squiggles for their errors.
        if self.refresh_csv_check(ctx) || self.refresh_xml_check(ctx) || self.refresh_yaml_check(ctx) || self.refresh_json_check(ctx) || self.refresh_sql_check(ctx) {
            return;
        }
        let enabled = self.settings.markdown_lint && self.active_is_markdown();
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        if !enabled {
            if t.lint.is_some() || !t.view.diagnostics.is_empty() {
                t.lint = None;
                t.view.diagnostics.clear();
            }
            return;
        }
        let rev = t.view.editor.revision();
        if t.lint.as_ref().is_some_and(|l| l.rev == rev && l.path == t.path) {
            return;
        }
        let pause = Duration::from_millis(250);
        if t.lint.is_some() && t.last_change.elapsed() < pause {
            ctx.request_repaint_after(pause - t.last_change.elapsed());
            return;
        }
        let diags = if t.view.editor.len() > 2_000_000 { Vec::new() } else { mdlint::lint(&t.view.editor.md_lines(), t.path.as_deref().and_then(Path::parent)) };
        t.view.diagnostics = diags
            .iter()
            .map(|d| ViewDiag { line: d.line, c0: d.c0, c1: d.c1, sev: match d.severity { mdlint::Severity::Error => 0, mdlint::Severity::Warning => 1, mdlint::Severity::Info => 2 } })
            .collect();
        t.lint = Some(LintState { rev, path: t.path.clone(), diags });
        ctx.request_repaint();
    }

    /// The list of findings under the editor (click to jump, Fix to apply the quick fix).
    pub(super) fn problems_panel(&mut self, ctx: &egui::Context) {
        if !self.problems_open || !self.active_is_markdown() {
            return;
        }
        let diags: Vec<mdlint::Diagnostic> = self.tabs[self.active].lint.as_ref().map(|l| l.diags.clone()).unwrap_or_default();
        let (mut jump, mut fix, mut close) = (None, None, false);
        egui::TopBottomPanel::bottom("problems").resizable(true).default_height(130.0).frame(bar_frame(ctx)).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.strong(format!("Markdown problems ({})", diags.len()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("\u{2715}").on_hover_text("Hide the list").clicked() {
                        close = true;
                    }
                });
            });
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                if diags.is_empty() {
                    ui.label("No problems found.");
                }
                for (i, d) in diags.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let (mark, color) = match d.severity {
                            mdlint::Severity::Error => ("Error", egui::Color32::from_rgb(224, 62, 62)),
                            mdlint::Severity::Warning => ("Warning", egui::Color32::from_rgb(214, 150, 20)),
                            mdlint::Severity::Info => ("Info", egui::Color32::from_rgb(70, 130, 220)),
                        };
                        ui.colored_label(color, mark);
                        if ui.add(egui::Button::new(format!("Ln {}: {}  [{}]", d.line + 1, d.message, d.code)).frame(false)).clicked() {
                            jump = Some(i);
                        }
                        if let Some(f) = &d.fix {
                            if ui.small_button("Fix").on_hover_text(&f.label).clicked() {
                                fix = Some(i);
                            }
                        }
                    });
                }
            });
        });
        let t = &mut self.tabs[self.active];
        if let Some(i) = fix {
            if let Some(f) = &diags[i].fix {
                t.view.editor.md_apply_fix(f);
                t.view.follow_caret = true;
            }
        } else if let Some(i) = jump {
            let p = t.view.editor.line_start(diags[i].line) + diags[i].c0;
            t.view.editor.move_to(p, false);
            t.view.follow_caret = true;
            t.view.want_focus = true;
        }
        if close {
            self.problems_open = false;
        }
    }

    pub(super) fn markdown_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(260.0);
        if self.tabs.get(self.active).is_none() {
            return;
        }
        let mut chosen = None;
        let mut item = |ui: &mut egui::Ui, x: &Cmd| {
            if ui.add(mi(x.label, &keys_label(x))).clicked() {
                chosen = Some(x.md);
            }
        };
        // The everyday commands sit directly in the menu, the rest in submenus.
        for md in DIRECT {
            item(ui, cmd_of(*md));
        }
        ui.separator();
        for (group, title) in SUBMENUS {
            super::submenu(ui, *title, |ui| {
                ui.set_min_width(240.0);
                for x in COMMANDS.iter().filter(|x| x.group == *group && !DIRECT.contains(&x.md)) {
                    item(ui, x);
                }
            });
        }
        if let Some(md) = chosen {
            ui.close_menu();
            let ctx = ui.ctx().clone();
            self.md_action(md, &ctx);
        }
    }

    /// Split or preview on; the same command again goes back to the source alone.
    fn toggle_preview(&mut self, md: Md, ctx: &egui::Context) {
        let wanted = if md == Md::Split { "split" } else { "preview" };
        let next = if self.settings.markdown_view == wanted { "source" } else { wanted };
        self.settings.markdown_view = next.to_owned();
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.view.want_focus = next != "preview";
            t.preview.scroll_to_line(t.view.top_line);
        }
        ctx.request_repaint();
    }

    /// `source`, `split` or `preview` for the active tab; narrow windows have no room for two.
    pub(super) fn preview_mode(&self, ctx: &egui::Context) -> &'static str {
        match self.settings.markdown_view.as_str() {
            _ if !self.active_is_markdown() => "source",
            "preview" => "preview",
            "split" if ctx.screen_rect().width() >= 640.0 => "split",
            "split" => "preview",
            _ => "source",
        }
    }

    /// Draw the preview of tab `a` and keep it and the editor at the same place.
    pub(super) fn show_preview(&mut self, ui: &mut egui::Ui, a: usize, split: bool) {
        let style = crate::ui::preview::Style { zoom: self.zoom, syntax: self.view_colors.syntax, background: self.editor_bg };
        let base = self.tabs[a].path.as_deref().and_then(|p| std::path::absolute(p).ok()).and_then(|p| p.parent().map(Path::to_path_buf));
        let t = &mut self.tabs[a];
        t.preview.update(ui.ctx(), &t.view.editor.doc.rope, t.view.editor.revision(), base.as_deref());
        // Whoever the pointer is over leads; otherwise the source does (typing, jumps).
        let caret = t.view.editor.line_of(t.view.editor.sel.head);
        // In the split view the preview follows the caret when it moves (typing, arrow keys, clicks) and the
        // top of the source when that is scrolled; whoever the pointer is over is left alone.
        let hovered = ui.rect_contains_pointer(ui.max_rect());
        // (line, forced): a caret that moved is followed whatever the pointer does, as the pointer has nothing to do
        // with keys; a scroll of the source is followed only while the pointer is not over the preview, which
        // would then lead and be moved back.
        let lead = if split {
            let (caret_moved, top_moved) = (caret != t.caret_seen, t.view.top_line != t.top_seen);
            t.caret_seen = caret;
            t.top_seen = t.view.top_line;
            if caret_moved {
                t.caret_sync = Some(Instant::now());
                Some((caret, true))
            } else if top_moved && !t.caret_sync.is_some_and(|at| at.elapsed() < Duration::from_millis(600)) {
                Some((t.view.top_line, false))
            } else {
                None
            }
        } else {
            (caret != t.synced_line).then_some((caret, false))
        };
        if let Some((lead, forced)) = lead {
            if forced || !hovered {
                t.preview.scroll_to_line(lead);
            }
            t.synced_line = lead;
        }
        let out = t.preview.show(ui, &style);
        if split && out.hovered && out.top_line != t.preview_top {
            t.view.scroll_line = Some(out.top_line);
        }
        t.preview_top = out.top_line;
        if let Some(line) = out.caret_line {
            let line = line.min(t.view.editor.line_count() - 1);
            let pos = t.view.editor.line_start(line);
            t.view.editor.move_to(pos, false);
            t.view.follow_caret = true;
            t.synced_line = line;
        }
        if let Some(line) = out.toggle_task {
            t.view.editor.md_toggle_task_at(line);
        }
        if let Some(url) = out.link {
            self.open_preview_link(ui.ctx(), a, &url);
        }
    }

    /// Web and mail links go to the system, files open in a tab, `#name` jumps to the heading.
    pub(super) fn open_preview_link(&mut self, ctx: &egui::Context, a: usize, url: &str) {
        if mdrender::is_web(url) {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        } else if let Some(anchor) = url.strip_prefix('#') {
            let text = self.tabs[a].view.editor.text();
            let found = mdrender::parse(&text).into_iter().find(|b| matches!(b.kind, mdrender::Kind::Heading(_)) && mdrender::slug(&b.plain()) == anchor);
            if let Some(b) = found {
                self.tabs[a].preview.scroll_to_line(b.line);
            }
        } else {
            let base = self.tabs[a].path.as_deref().and_then(Path::parent).map(Path::to_path_buf);
            match mdrender::local_target(url, base.as_deref()) {
                Some(p) if p.is_file() => {
                    self.open_paths(ctx, vec![p]);
                }
                _ => self.fail(format!("Link target not found: {url}")),
            }
        }
    }

    /// The formatting bar under the menu for Markdown documents; buttons show what the caret is in.
    pub(super) fn format_bar(&mut self, ctx: &egui::Context) {
        if !self.active_is_markdown() {
            return;
        }
        let st = self.tabs[self.active].view.editor.md_state();
        let mode = self.settings.markdown_view.clone();
        let mut chosen = None;
        egui::TopBottomPanel::top("format_bar").frame(egui::Frame::none().fill(ctx.style().visuals.panel_fill).inner_margin(egui::Margin { left: super::EDGE - FORMAT_PAD, right: 6.0, top: 3.0, bottom: 3.0 })).show(ctx, |ui| {
            egui::ScrollArea::horizontal().id_salt("format_scroll").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().button_padding = egui::vec2(FORMAT_PAD, 3.0);
                    ui.spacing_mut().item_spacing.x = 4.0;
                    use egui::RichText as R;
                    let mut b = |ui: &mut egui::Ui, text: R, md: Md, on: bool| {
                        let x = cmd_of(md);
                        let k = keys_label(x);
                        let tip = if k.is_empty() { x.label.to_owned() } else { format!("{} ({k})", x.label) };
                        let btn = egui::Button::new(text).selected(on).min_size(egui::vec2(28.0, 24.0));
                        if ui.add(btn).on_hover_text(tip).clicked() {
                            chosen = Some(md);
                        }
                    };
                    b(ui, R::new("Split"), Md::Split, mode == "split");
                    b(ui, R::new("Preview"), Md::Preview, mode == "preview");
                    ui.separator();
                    b(ui, R::new("B").strong(), Md::Bold, st.bold);
                    b(ui, R::new("I").italics(), Md::Italic, st.italic);
                    b(ui, R::new("S").strikethrough(), Md::Strike, st.strike);
                    b(ui, R::new("</>").monospace(), Md::Code, st.code);
                    b(ui, R::new("Hl"), Md::Highlight, st.highlight);
                    ui.separator();
                    for n in 1..=3 {
                        b(ui, R::new(format!("H{n}")).strong(), Md::Heading(n), st.heading == n);
                    }
                    b(ui, R::new("H+"), Md::HeadingUp, false);
                    b(ui, R::new("H\u{2212}"), Md::HeadingDown, false);
                    ui.separator();
                    b(ui, R::new("\u{201C}"), Md::Quote, st.quote);
                    b(ui, R::new("\u{2022}"), Md::Bullet, st.bullet);
                    b(ui, R::new("1."), Md::Ordered, st.ordered);
                    b(ui, R::new("\u{2611}"), Md::Task, st.task);
                    b(ui, R::new("\u{2014}"), Md::Rule, false);
                    b(ui, R::new("{ }").monospace(), Md::CodeBlock, false);
                    ui.separator();
                    if st.table {
                        ui.separator();
                        b(ui, R::new("Align"), Md::TableFormat, false);
                        b(ui, R::new("+Row"), Md::RowBelow, false);
                        b(ui, R::new("+Col"), Md::ColRight, false);
                    }
                });
            });
        });
        if let Some(md) = chosen {
            self.md_action(md, ctx);
        }
    }
}

/// Side padding of a toolbar button.
const FORMAT_PAD: f32 = 6.0;

/// The frame of an action bar under the menu; the same for Markdown, SQL, JSON and CSV.
pub(super) fn bar_panel_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::none().fill(ctx.style().visuals.panel_fill).inner_margin(egui::Margin { left: super::EDGE - FORMAT_PAD, right: 6.0, top: 3.0, bottom: 3.0 })
}

/// Spacing of the buttons in an action bar.
pub(super) fn bar_style(ui: &mut egui::Ui) {
    ui.spacing_mut().button_padding = egui::vec2(FORMAT_PAD, 3.0);
    ui.spacing_mut().item_spacing.x = 4.0;
}

/// A function button of an action bar: drawn with its frame, so it reads as a button.
pub(super) fn bar_button(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>, tip: &str) -> bool {
    ui.add(egui::Button::new(text).min_size(egui::vec2(28.0, 24.0))).on_hover_text(tip).clicked()
}

fn cmd_of(md: Md) -> &'static Cmd {
    COMMANDS.iter().find(|x| x.md == md).expect("every Markdown command is in the table")
}

/// Commands shown directly in the Markdown menu.
const DIRECT: &[Md] = &[Md::Bold, Md::Italic, Md::Code, Md::Link, Md::Image, Md::TableInsert];

/// Submenus: command group and menu title.
const SUBMENUS: &[(&str, &str)] = &[("Heading", "Headings"), ("Inline", "More Inline Formats"), ("Block", "Blocks"), ("List", "Lists"), ("Table", "Tables"), ("Links", "References & Notes"), ("Problems", "Problems"), ("View", "Preview")];
