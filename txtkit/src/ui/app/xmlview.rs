//! XML tools: one table drives the XML menu, the action bar and the command palette, shown for XML
//! tabs (see `crate::core::xmltools`). The first error of the document is underlined while typing.

use super::*;
use crate::core::xmltools;
use crate::ui::editor_view::ViewDiag;

pub const LANGUAGE: &str = "XML";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Xml {
    Format,
    Minify,
    Validate,
    CopyPath,
    StripComments,
    Escape,
    Unescape,
    Outline,
    Query,
    SetValue,
    GoTo,
    Compare,
    Overview,
}

/// Command, menu label, action bar text.
pub const XML_COMMANDS: &[(Xml, &str, &str)] = &[
    (Xml::Format, "Format (Indent)", "Format"),
    (Xml::Minify, "Minify", "Minify"),
    (Xml::Validate, "Validate", "Check"),
    (Xml::CopyPath, "Copy Path at Cursor", "Path"),
    (Xml::StripComments, "Remove Comments", "Uncomment"),
    (Xml::Escape, "Escape Text (& < > \" ')", "Escape"),
    (Xml::Unescape, "Unescape Text", "Unescape"),
    (Xml::Outline, "Outline Tree", "Tree"),
    (Xml::Query, "Query by Path\u{2026}", "Query"),
    (Xml::SetValue, "Set Value at Path\u{2026}", "Set"),
    (Xml::GoTo, "Go to Path\u{2026}", "Go to"),
    (Xml::Compare, "Compare with Another Tab\u{2026}", "Compare"),
    (Xml::Overview, "Overview (New Tab)", "Overview"),
];

/// The menu: direct entries and submenus.
pub const XML_MENU: &[panel::Group<Xml>] = &[
    ("", &[Xml::Validate, Xml::Format, Xml::Minify, Xml::CopyPath, Xml::Compare]),
    ("Edit", &[Xml::SetValue, Xml::StripComments, Xml::Escape, Xml::Unescape]),
    ("Navigate", &[Xml::GoTo, Xml::Query, Xml::Outline, Xml::Overview]),
];

/// The bar: the main commands only.
pub const XML_BAR: &[&[Xml]] = &[&[Xml::Validate, Xml::Format, Xml::Minify], &[Xml::CopyPath, Xml::Query]];

impl App {
    pub(super) fn active_is_xml(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|t| t.view.syntax.language().is_some_and(|i| crate::core::highlight::LANGS[i].name == LANGUAGE))
    }

    /// Mark the first error of the active XML tab (after a short pause, up to 2 MB); `false` for other tabs.
    pub(super) fn refresh_xml_check(&mut self, ctx: &egui::Context) -> bool {
        const LIMIT: usize = 2_000_000;
        let xml = self.active_is_xml();
        let Some(t) = self.tabs.get_mut(self.active) else { return false };
        if !xml {
            if t.xml_rev.take().is_some() {
                t.xml_error = None;
                t.view.diagnostics.clear();
                t.view.diag_note.clear();
            }
            return false;
        }
        let rev = t.view.editor.revision();
        if t.xml_rev == Some(rev) || t.loading.is_some() {
            return true;
        }
        let pause = Duration::from_millis(250);
        if t.xml_rev.is_some() && t.last_change.elapsed() < pause {
            ctx.request_repaint_after(pause - t.last_change.elapsed());
            return true;
        }
        t.lint = None;
        t.xml_rev = Some(rev);
        t.xml_error = None;
        t.view.diagnostics.clear();
        t.view.diag_note.clear();
        if t.view.editor.len() <= LIMIT {
            let text = t.view.editor.text();
            if let Some(e) = xmltools::check(&text).filter(|_| !crate::core::jsonedit::is_xml_template(&text)) {
                let (line, col) = e.line_col(&text);
                let ed = &t.view.editor;
                let row = (line - 1).min(ed.line_count() - 1);
                t.view.diagnostics.push(ViewDiag { line: row, c0: col - 1, c1: col, sev: 0 });
                t.view.diag_note = e.what.clone();
                t.xml_error = Some(((ed.line_start(row) + col - 1).min(ed.len()), format!("Line {line}, column {col}: {}", e.what)));
            }
        }
        ctx.request_repaint();
        true
    }

    /// Replace the selection, else the whole document, as one undo step.
    pub(super) fn replace_text(&mut self, old: &str, new: String) {
        let tail = if old.ends_with('\n') && !new.ends_with('\n') { "\n" } else { "" };
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        let eol = t.view.editor.doc.meta.eol.as_str();
        let new = format!("{new}{tail}").replace("\r\n", "\n").replace('\n', eol);
        if new == old.replace("\r\n", "\n").replace('\n', eol) {
            return self.say("Nothing to change here");
        }
        let e = &mut t.view.editor;
        if e.sel.is_empty() {
            e.select_range(0, e.len());
        }
        e.insert(&new);
        t.view.follow_caret = true;
        t.view.want_focus = true;
    }

    pub(super) fn xml_action(&mut self, cmd: Xml, ctx: &egui::Context) {
        ctx.request_repaint();
        if cmd == Xml::CopyPath {
            let Some(t) = self.tabs.get(self.active) else { return };
            let text = t.view.editor.text();
            let at = text.char_indices().nth(t.view.editor.sel.head).map_or(text.len(), |(i, _)| i);
            return match xmltools::path_at(&text, at) {
                Ok(path) => {
                    ctx.copy_text(path.clone());
                    self.say(format!("Copied {path}"));
                }
                Err(e) => self.fail(format!("Line {}, column {}: {}", e.line_col(&text).0, e.line_col(&text).1, e.what)),
            };
        }
        match cmd {
            Xml::Outline => return self.toggle_json_outline(),
            Xml::Query => return self.path_dialog_open(PathMode::Query),
            Xml::GoTo => return self.path_dialog_open(PathMode::GoTo),
            Xml::Compare => return self.start_json_compare(false),
            Xml::Overview => {
                let Some(text) = self.selection_or_all() else { return };
                return match crate::core::overview::xml(&text) {
                    Ok(r) => self.open_result(&r, "Plain Text"),
                    Err(why) => self.fail(why),
                };
            }
            _ => {}
        }
        if cmd != Xml::Validate && self.preview_mode(ctx) == "preview" {
            return self.say(crate::ui::keys("Switch to the source to edit (Ctrl+Shift+U)"));
        }
        if cmd == Xml::SetValue {
            return self.path_dialog_open(PathMode::Set);
        }
        let Some(text) = self.selection_or_all() else { return };
        if matches!(cmd, Xml::Validate | Xml::Format | Xml::Minify) && crate::core::jsonedit::is_xml_template(&text) {
            return self.say(super::json::TEMPLATE_NOTE);
        }
        let result = match cmd {
            Xml::Format => xmltools::format(&text, 2),
            Xml::Minify => xmltools::minify(&text),
            Xml::StripComments => xmltools::strip_comments(&text),
            Xml::Validate => match xmltools::check(&text) {
                Some(e) => Err(e),
                None => return self.say("Well-formed XML"),
            },
            Xml::Escape => Ok(xmltools::escape(&text)),
            Xml::Unescape => Ok(xmltools::unescape(&text)),
            _ => return,
        };
        match result {
            Ok(new) => self.replace_text(&text, new),
            Err(e) => {
                let (line, col) = e.line_col(&text);
                if let Some(t) = self.tabs.get_mut(self.active) {
                    let ed = &mut t.view.editor;
                    let base = if ed.sel.is_empty() { 0 } else { ed.selected_lines().0 };
                    let row = (base + line - 1).min(ed.line_count() - 1);
                    ed.move_to((ed.line_start(row) + col - 1).min(ed.len()), false);
                    t.view.follow_caret = true;
                    t.view.want_focus = true;
                }
                self.fail(format!("Line {line}, column {col}: {}", e.what));
            }
        }
    }

    pub(super) fn xml_enabled(&self, cmd: Xml) -> bool {
        let m = self.menu_state();
        match cmd {
            Xml::Outline => true,
            Xml::Compare => m.tabs > 1 && m.doc && !m.column,
            Xml::CopyPath | Xml::Query | Xml::GoTo | Xml::SetValue | Xml::Overview => m.doc && !m.column,
            _ => self.tools_ok(),
        }
    }

    pub(super) fn xml_menu(&mut self, ui: &mut egui::Ui) {
        let chosen = panel::grouped_menu(ui, XML_COMMANDS, XML_MENU, &|c| self.xml_enabled(c));
        ui.label(egui::RichText::new("Selection, or everything if nothing is selected").weak().small());
        if let Some(cmd) = chosen {
            ui.close_menu();
            let ctx = ui.ctx().clone();
            self.xml_action(cmd, &ctx);
        }
    }

    /// The bar under the menu for XML documents.
    pub(super) fn xml_bar(&mut self, ctx: &egui::Context) {
        if !self.active_is_xml() {
            return;
        }
        let mut chosen = None;
        let states: Vec<bool> = XML_COMMANDS.iter().map(|c| self.xml_enabled(c.0)).collect();
        let on = |c: Xml| XML_COMMANDS.iter().position(|t| t.0 == c).is_some_and(|i| states[i]);
        egui::TopBottomPanel::top("xml_bar").frame(super::markdown::bar_panel_frame(ctx)).show(ctx, |ui| {
            egui::ScrollArea::horizontal().id_salt("xml_scroll").show(ui, |ui| {
                ui.horizontal(|ui| {
                    super::markdown::bar_style(ui);
                    chosen = panel::bar_groups(ui, XML_COMMANDS, XML_BAR, &on);
                });
            });
        });
        if let Some(cmd) = chosen {
            self.xml_action(cmd, ctx);
        }
    }
}
