//! YAML tools: one table drives the YAML menu, the action bar and the command palette, shown for YAML
//! tabs (see `crate::core::yamltools`). The first error of the document is underlined while typing.
//! Functions that keep comments change the text in place; functions that read the structure
//! (JSON, resolved anchors, secrets, splitting, the lint report) open a new tab.

use super::*;
use crate::core::yamltools;
use crate::ui::editor_view::ViewDiag;

pub const LANGUAGE: &str = "YAML";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Yaml {
    Check,
    Lint,
    Clean,
    Indent2,
    Indent4,
    Quote,
    Sort,
    CopyPath,
    ToJson,
    Resolve,
    Split,
    Decode,
    Encode,
    Compare,
    Overview,
    FromEnv,
    ToEnv,
    Outline,
    Query,
    Schema,
    SetValue,
    Format,
    Uncomment,
    GoTo,
    Images,
}

/// Command, menu label, action bar text.
pub const YAML_COMMANDS: &[(Yaml, &str, &str)] = &[
    (Yaml::Check, "Validate", "Check"),
    (Yaml::Format, "Format (Clean Up, 2-Space Indent)", "Format"),
    (Yaml::Lint, "Lint: Find Risky Values (New Tab)", "Lint"),
    (Yaml::Clean, "Clean Up (Tabs, Trailing Spaces)", "Clean"),
    (Yaml::Indent2, "Re-indent to 2 Spaces", "2 sp"),
    (Yaml::Indent4, "Re-indent to 4 Spaces", "4 sp"),
    (Yaml::Quote, "Quote Risky Values (no, 1.10, 0755, 12:30, dates)", "Quote"),
    (Yaml::Sort, "Sort Keys at Cursor", "Sort"),
    (Yaml::Uncomment, "Remove Comments", "Uncomment"),
    (Yaml::CopyPath, "Copy Path at Cursor", "Path"),
    (Yaml::ToJson, "Create JSON (New Tab)", "To JSON"),
    (Yaml::Resolve, "Resolve Anchors and Merge Keys (New Tab)", "Resolve"),
    (Yaml::Split, "Split Documents into Tabs (New Tab)", "Split"),
    (Yaml::Decode, "Secret: Decode data to stringData (New Tab)", "Decode"),
    (Yaml::Encode, "Secret: Encode stringData to data (New Tab)", "Encode"),
    (Yaml::Overview, "Documents Overview: Kinds and Names (New Tab)", "Kinds"),
    (Yaml::GoTo, "Go to Path\u{2026}", "Go to"),
    (Yaml::Images, "Images and Versions (New Tab)", "Images"),
    (Yaml::Query, "Query by Path\u{2026}", "Query"),
    (Yaml::Schema, "Validate Against Schema in Another Tab\u{2026}", "Schema"),
    (Yaml::SetValue, "Set Value at Path\u{2026}", "Set"),
    (Yaml::Compare, "Compare with Another Tab\u{2026}", "Compare"),
    (Yaml::Outline, "Outline Tree", "Tree"),
    (Yaml::FromEnv, "Environment Lines (KEY=value) to YAML (New Tab)", "From env"),
    (Yaml::ToEnv, "YAML to Environment Lines (New Tab)", "To env"),
];

/// The menu: direct entries and submenus.
pub const YAML_MENU: &[panel::Group<Yaml>] = &[
    ("", &[Yaml::Check, Yaml::Lint, Yaml::Format]),
    ("Edit", &[Yaml::Sort, Yaml::Quote, Yaml::Uncomment, Yaml::Clean, Yaml::Indent2, Yaml::Indent4, Yaml::SetValue]),
    ("Navigate", &[Yaml::CopyPath, Yaml::GoTo, Yaml::Query, Yaml::Outline]),
    ("Compare and Validate", &[Yaml::Compare, Yaml::Schema]),
    ("Convert", &[Yaml::ToJson, Yaml::Resolve, Yaml::FromEnv, Yaml::ToEnv]),
    ("Documents and Kubernetes", &[Yaml::Split, Yaml::Overview, Yaml::Images, Yaml::Decode, Yaml::Encode]),
];

/// The bar: the main commands only.
pub const YAML_BAR: &[&[Yaml]] = &[&[Yaml::Check, Yaml::Format, Yaml::Lint, Yaml::Quote], &[Yaml::Query]];

/// Longest document the live check reads.
const LIMIT: usize = 2_000_000;

impl App {
    pub(super) fn active_is_yaml(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|t| t.view.syntax.language().is_some_and(|i| crate::core::highlight::LANGS[i].name == LANGUAGE))
    }

    /// Mark the first error of the active YAML tab (after a short pause); `false` for other tabs.
    pub(super) fn refresh_yaml_check(&mut self, ctx: &egui::Context) -> bool {
        let yaml = self.active_is_yaml();
        let Some(t) = self.tabs.get_mut(self.active) else { return false };
        if !yaml {
            if t.yaml_rev.take().is_some() {
                t.yaml_error = None;
                t.view.diagnostics.clear();
                t.view.diag_note.clear();
            }
            return false;
        }
        let rev = t.view.editor.revision();
        if t.yaml_rev == Some(rev) || t.loading.is_some() {
            return true;
        }
        let pause = Duration::from_millis(250);
        if t.yaml_rev.is_some() && t.last_change.elapsed() < pause {
            ctx.request_repaint_after(pause - t.last_change.elapsed());
            return true;
        }
        t.lint = None;
        t.yaml_rev = Some(rev);
        t.yaml_error = None;
        t.view.diagnostics.clear();
        t.view.diag_note.clear();
        if t.view.editor.len() <= LIMIT {
            let text = t.view.editor.text();
            if let Some(e) = yamltools::check(&text) {
                let ed = &t.view.editor;
                let row = (e.line - 1).min(ed.line_count() - 1);
                t.view.diagnostics.push(ViewDiag { line: row, c0: e.col - 1, c1: e.col, sev: 0 });
                t.view.diag_note = e.what.clone();
                t.yaml_error = Some(((ed.line_start(row) + e.col - 1).min(ed.len()), format!("Line {}, column {}: {}", e.line, e.col, e.what)));
            }
        }
        ctx.request_repaint();
        true
    }

    /// Replace the whole document as one undo step.
    pub(super) fn replace_all(&mut self, new: String) {
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        let eol = t.view.editor.doc.meta.eol.as_str();
        let new = new.replace("\r\n", "\n").replace('\n', eol);
        let e = &mut t.view.editor;
        if e.text() == new {
            return self.say("Nothing to change here");
        }
        e.select_range(0, e.len());
        e.insert(&new);
        t.view.follow_caret = true;
        t.view.want_focus = true;
    }

    fn yaml_error_say(&mut self, e: &yamltools::Error) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            let ed = &mut t.view.editor;
            let row = (e.line - 1).min(ed.line_count() - 1);
            ed.move_to((ed.line_start(row) + e.col - 1).min(ed.len()), false);
            t.view.follow_caret = true;
            t.view.want_focus = true;
        }
        self.fail(format!("Line {}, column {}: {}", e.line, e.col, e.what));
    }

    pub(super) fn yaml_action(&mut self, cmd: Yaml, ctx: &egui::Context) {
        ctx.request_repaint();
        let Some(t) = self.tabs.get(self.active) else { return };
        let whole = t.view.editor.text();
        let row = t.view.editor.line_of(t.view.editor.sel.head);
        if cmd != Yaml::Check && cmd != Yaml::Lint && cmd != Yaml::CopyPath && self.preview_mode(ctx) == "preview" {
            return self.say(crate::ui::keys("Switch to the source to edit (Ctrl+Shift+U)"));
        }
        match cmd {
            Yaml::Check => match yamltools::check(&whole) {
                Some(e) => self.yaml_error_say(&e),
                None if yamltools::is_template(&whole) && yamltools::parse(&whole).is_err() => self.say("Template markers ({{ }}) found: the file is not read as YAML until it is rendered"),
                None => self.say("Valid YAML"),
            },
            Yaml::Lint => {
                let findings = yamltools::lint(&whole);
                if findings.is_empty() {
                    return self.say("No problems or risks found");
                }
                let errors = findings.iter().filter(|f| f.error).count();
                let mut report = format!("YAML lint: {} error(s), {} warning(s)\n\n", errors, findings.len() - errors);
                for f in &findings {
                    report.push_str(&format!("Line {}, column {}: {}: {}\n", f.line, f.col, if f.error { "error" } else { "warning" }, f.what));
                }
                self.open_result(&report, "Plain Text");
            }
            Yaml::Format => match yamltools::format(&whole) {
                Ok(new) => self.replace_all(new),
                Err(e) => self.yaml_error_say(&e),
            },
            Yaml::Uncomment => {
                let Some(text) = self.selection_or_all() else { return };
                let sel = self.tabs.get(self.active).is_some_and(|t| !t.view.editor.sel.is_empty());
                let new = if sel { text.split('\n').filter(|l| !l.trim_start().starts_with('#')).collect::<Vec<_>>().join("\n") } else { yamltools::strip_comments(&text) };
                self.replace_text(&text, new);
            }
            Yaml::GoTo => self.path_dialog_open(PathMode::GoTo),
            Yaml::Images => match yamltools::images(&whole) {
                Ok(report) => self.open_result(&report, "Plain Text"),
                Err(e) => self.yaml_error_say(&e),
            },
            Yaml::Clean => {
                let Some(text) = self.selection_or_all() else { return };
                let sel = self.tabs.get(self.active).is_some_and(|t| !t.view.editor.sel.is_empty());
                if sel {
                    let new = text.split('\n').map(|l| l.trim_end().replace('\t', "  ")).collect::<Vec<_>>().join("\n");
                    self.replace_text(&text, new);
                } else {
                    self.replace_all(yamltools::clean(&text));
                }
            }
            Yaml::Indent2 | Yaml::Indent4 => match yamltools::reindent(&whole, if cmd == Yaml::Indent2 { 2 } else { 4 }) {
                Ok(new) => self.replace_all(new),
                Err(e) => self.yaml_error_say(&e),
            },
            Yaml::Quote => {
                let Some(text) = self.selection_or_all() else { return };
                let (new, n) = yamltools::quote_risky(&text);
                if n == 0 {
                    return self.say("No risky values to quote");
                }
                self.replace_text(&text, new);
                self.say(format!("Quoted {n} value(s)"));
            }
            Yaml::Sort => match yamltools::sort_keys_at(&whole, row) {
                Ok(new) => self.replace_all(new),
                Err(why) => self.say(why),
            },
            Yaml::CopyPath => {
                let path = yamltools::path_at(&whole, row);
                if path.is_empty() {
                    return self.say("The cursor is not in a key or list item");
                }
                ctx.copy_text(path.clone());
                self.say(format!("Copied {path}"));
            }
            Yaml::ToJson | Yaml::Resolve => {
                let Some(text) = self.selection_or_all() else { return };
                let result = if cmd == Yaml::ToJson { yamltools::to_json(&text) } else { yamltools::resolve(&text) };
                match result {
                    Ok(out) => self.open_result(&out, if cmd == Yaml::ToJson { "JSON" } else { "YAML" }),
                    Err(e) => self.yaml_error_say(&e),
                }
            }
            Yaml::Split => {
                let docs = yamltools::split_documents(&whole);
                match docs.len() {
                    0 | 1 => self.say("The file has one document only"),
                    n if n > 30 => self.say(format!("{n} documents: too many to open as tabs")),
                    n => {
                        for d in &docs {
                            self.open_result(d, "YAML");
                        }
                        self.say(format!("{n} documents opened in new tabs"));
                    }
                }
            }
            Yaml::Overview => match yamltools::overview(&whole) {
                Ok(report) => self.open_result(&report, "Plain Text"),
                Err(e) => self.yaml_error_say(&e),
            },
            Yaml::Compare => self.start_json_compare(false),
            Yaml::Outline => self.toggle_json_outline(),
            Yaml::Schema => self.start_json_compare(true),
            Yaml::SetValue => self.path_dialog_open(PathMode::Set),
            Yaml::Query => self.path_dialog_open(PathMode::Query),
            Yaml::FromEnv | Yaml::ToEnv => {
                let Some(text) = self.selection_or_all() else { return };
                let r = if cmd == Yaml::FromEnv { yamltools::env_to_yaml(&text).map(|t| (t, "YAML")) } else { yamltools::yaml_to_env(&text).map(|t| (t, "Plain Text")) };
                match r {
                    Ok((out, lang)) => self.open_result(&out, lang),
                    Err(why) => self.say(why),
                }
            }
            Yaml::Decode | Yaml::Encode => {
                let r = if cmd == Yaml::Decode { yamltools::decode_secrets(&whole) } else { yamltools::encode_secrets(&whole) };
                match r {
                    Ok((out, failed)) => {
                        self.open_result(&out, "YAML");
                        let note = if cmd == Yaml::Decode { "Decoded values are shown in clear text" } else { "Encoded" };
                        self.say(if failed > 0 { format!("{note}; {failed} value(s) could not be converted") } else { note.to_owned() });
                    }
                    Err(why) => self.say(why),
                }
            }
        }
    }

    pub(super) fn yaml_enabled(&self, cmd: Yaml) -> bool {
        let m = self.menu_state();
        match cmd {
            Yaml::Outline => true,
            Yaml::Compare | Yaml::Schema => m.tabs > 1 && m.doc && !m.column,
            Yaml::Clean | Yaml::Uncomment | Yaml::Quote => self.tools_ok(),
            _ => m.doc && !m.column,
        }
    }

    pub(super) fn yaml_menu(&mut self, ui: &mut egui::Ui) {
        let chosen = panel::grouped_menu(ui, YAML_COMMANDS, YAML_MENU, &|c| self.yaml_enabled(c));
        ui.label(egui::RichText::new("Selection, or everything if nothing is selected").weak().small());
        if let Some(cmd) = chosen {
            ui.close_menu();
            let ctx = ui.ctx().clone();
            self.yaml_action(cmd, &ctx);
        }
    }

    /// The bar under the menu for YAML documents.
    pub(super) fn yaml_bar(&mut self, ctx: &egui::Context) {
        if !self.active_is_yaml() {
            return;
        }
        let mut chosen = None;
        let states: Vec<bool> = YAML_COMMANDS.iter().map(|c| self.yaml_enabled(c.0)).collect();
        let on = |c: Yaml| YAML_COMMANDS.iter().position(|t| t.0 == c).is_some_and(|i| states[i]);
        egui::TopBottomPanel::top("yaml_bar").frame(super::markdown::bar_panel_frame(ctx)).show(ctx, |ui| {
            egui::ScrollArea::horizontal().id_salt("yaml_scroll").show(ui, |ui| {
                ui.horizontal(|ui| {
                    super::markdown::bar_style(ui);
                    chosen = panel::bar_groups(ui, YAML_COMMANDS, YAML_BAR, &on);
                });
            });
        });
        if let Some(cmd) = chosen {
            self.yaml_action(cmd, ctx);
        }
    }
}
