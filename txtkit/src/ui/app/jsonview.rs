//! What JSON tabs show beyond commands: error marks while typing, the outline tree, the query by
//! path and the comparison with another tab.

use std::collections::HashSet;

use super::*;
use crate::core::jsontools::{self, Change, Flavor, Node};
use crate::ui::editor_view::ViewDiag;

/// Documents larger than this are not checked or outlined while editing.
const LIMIT: usize = 2_000_000;
const PAUSE: Duration = Duration::from_millis(250);

/// The check of one tab.
#[derive(Default)]
pub(super) struct Check {
    /// Text revision the result belongs to.
    rev: Option<u64>,
    /// Char position of the error and the message naming line, column and reason.
    error: Option<(usize, String)>,
}

pub(super) struct Outline {
    /// Tab and text revision the tree was built from.
    built: Option<(u64, u64)>,
    nodes: Vec<Node>,
    /// Char position of every node.
    at: Vec<usize>,
    closed: HashSet<usize>,
    error: Option<String>,
}

impl App {
    /// Mark the first error of the active JSON tab; `false` for other tabs.
    pub(super) fn refresh_json_check(&mut self, ctx: &egui::Context) -> bool {
        let json = self.active_is_json();
        let Some(t) = self.tabs.get_mut(self.active) else { return false };
        if !json {
            if t.json_check.rev.take().is_some() {
                t.json_check.error = None;
                t.view.diagnostics.clear();
                t.view.diag_note.clear();
            }
            return false;
        }
        let rev = t.view.editor.revision();
        if t.json_check.rev == Some(rev) || t.loading.is_some() {
            return true;
        }
        if t.json_check.rev.is_some() && t.last_change.elapsed() < PAUSE {
            ctx.request_repaint_after(PAUSE - t.last_change.elapsed());
            return true;
        }
        t.lint = None;
        t.view.diagnostics.clear();
        t.view.diag_note.clear();
        t.json_check = Check { rev: Some(rev), error: None };
        if t.view.editor.len() <= LIMIT {
            let text = t.view.editor.text();
            let ending = t.path.as_deref().and_then(Path::extension).map(|e| e.to_string_lossy().to_ascii_lowercase());
            let flavor = match ending.as_deref() {
                Some("jsonc") => Flavor::Jsonc,
                Some("jsonl" | "ndjson") => Flavor::Lines,
                _ => Flavor::Json,
            };
            if let Some(e) = jsontools::check(&text, flavor).filter(|_| !crate::core::jsonedit::is_json_template(&text)) {
                let (line, col) = e.line_col(&text);
                let ed = &t.view.editor;
                let row = (line - 1).min(ed.line_count() - 1);
                t.view.diagnostics.push(ViewDiag { line: row, c0: col - 1, c1: col, sev: 0 });
                t.view.diag_note = e.what.to_owned();
                t.json_check.error = Some(((ed.line_start(row) + col - 1).min(ed.len()), format!("Line {line}, column {col}: {}", e.what)));
            }
        }
        ctx.request_repaint();
        true
    }

    pub(super) fn json_error(&self) -> Option<(usize, String)> {
        self.tabs.get(self.active)?.json_check.error.clone()
    }

    pub(super) fn go_to_char(&mut self, at: usize) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.view.editor.move_to(at, false);
            t.view.follow_caret = true;
            t.view.want_focus = true;
        }
    }

    pub(super) fn toggle_json_outline(&mut self) {
        self.json_outline = match self.json_outline {
            Some(_) => None,
            None => Some(Outline { built: None, nodes: Vec::new(), at: Vec::new(), closed: HashSet::new(), error: None }),
        };
    }

    /// Build the tree again after the text or the tab changed.
    fn refresh_outline(&mut self, ctx: &egui::Context) {
        let (Some(outline), Some(t)) = (self.json_outline.as_mut(), self.tabs.get(self.active)) else { return };
        let now = (t.id, t.view.editor.revision());
        if outline.built == Some(now) || t.loading.is_some() {
            return;
        }
        let same_tab = outline.built.is_some_and(|(id, _)| id == t.id);
        if same_tab && t.last_change.elapsed() < PAUSE {
            ctx.request_repaint_after(PAUSE - t.last_change.elapsed());
            return;
        }
        outline.built = Some(now);
        outline.error = None;
        if !same_tab {
            outline.closed.clear();
        }
        let text = if t.view.editor.len() > LIMIT { String::new() } else { t.view.editor.text() };
        let language = t.view.syntax.language().map_or("", |i| crate::core::highlight::LANGS[i].name);
        let nodes = if t.view.editor.len() > LIMIT {
            Err("The document is too large for the outline".to_owned())
        } else if language == "YAML" {
            crate::core::yamltools::outline(&text).map_err(|e| format!("Line {}, column {}: {}", e.line, e.col, e.what))
        } else if language == "XML" {
            crate::core::xmledit::outline(&text).map_err(|e| {
                let (line, col) = e.line_col(&text);
                format!("Line {line}, column {col}: {}", e.what)
            })
        } else if language == "SQL" {
            Ok(crate::core::sqlformat::statements(&text)
                .into_iter()
                .take(jsontools::OUTLINE_LIMIT)
                .map(|s| Node { depth: 0, label: format!("{}", s.line), preview: format!("{} {}", s.kind, s.object), at: s.start, has_children: false })
                .collect())
        } else {
            jsontools::outline(&text).map_err(|e| {
            let (line, col) = e.line_col(&text);
            format!("Line {line}, column {col}: {}", e.what)
        })
        };
        match nodes {
            Ok(nodes) => {
                // Node offsets are bytes in ascending order; the editor counts characters.
                let (mut byte, mut chars) = (0, 0);
                outline.at = nodes
                    .iter()
                    .map(|n| {
                        chars += text[byte..n.at].chars().count();
                        byte = n.at;
                        chars
                    })
                    .collect();
                if !same_tab && nodes.len() > 500 {
                    outline.closed = nodes.iter().enumerate().filter(|(_, n)| n.depth > 0 && n.has_children).map(|(i, _)| i).collect();
                }
                outline.nodes = nodes;
            }
            // Keep the last tree while the text is being typed; only say why it is stale.
            Err(why) => {
                if !same_tab {
                    outline.nodes.clear();
                }
                outline.error = Some(why);
            }
        }
    }

    pub(super) fn json_outline_panel(&mut self, ctx: &egui::Context) {
        if self.json_outline.is_none() || !self.has_outline() {
            return;
        }
        self.refresh_outline(ctx);
        let Some(outline) = &mut self.json_outline else { return };
        let (mut jump, mut close) = (None, false);
        egui::SidePanel::left("json_outline").resizable(true).default_width(260.0).width_range(160.0..=600.0).frame(bar_frame(ctx)).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Outline");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| close = ui.small_button("\u{2715}").on_hover_text("Hide the outline").clicked());
            });
            if let Some(why) = &outline.error {
                ui.colored_label(egui::Color32::from_rgb(224, 62, 62), why);
            }
            let mut visible = Vec::new();
            let mut hidden_below = usize::MAX;
            for (i, n) in outline.nodes.iter().enumerate() {
                if n.depth > hidden_below {
                    continue;
                }
                hidden_below = if outline.closed.contains(&i) { n.depth } else { usize::MAX };
                visible.push(i);
            }
            let row = ui.spacing().interact_size.y;
            egui::ScrollArea::both().auto_shrink([false, false]).show_rows(ui, row, visible.len(), |ui, range| {
                for &i in &visible[range] {
                    let n = &outline.nodes[i];
                    ui.horizontal(|ui| {
                        ui.add_space(n.depth.min(40) as f32 * 12.0);
                        let shut = outline.closed.contains(&i);
                        if n.has_children {
                            if ui.add(egui::Button::new(if shut { "\u{23F5}" } else { "\u{23F7}" }).frame(false).min_size(egui::vec2(16.0, row))).clicked() && !outline.closed.remove(&i) {
                                outline.closed.insert(i);
                            }
                        } else {
                            ui.add_space(16.0 + ui.spacing().item_spacing.x);
                        }
                        let text = format!("{}: {}", n.label, n.preview);
                        if ui.add(egui::Button::new(text).frame(false).wrap_mode(egui::TextWrapMode::Extend)).clicked() {
                            jump = Some(outline.at[i]);
                        }
                    });
                }
            });
        });
        if close {
            self.json_outline = None;
        }
        if let Some(at) = jump {
            self.go_to_char(at);
        }
    }

    pub(super) fn start_json_compare(&mut self, schema: bool) {
        // Offer the next tab that is JSON, else simply the next one.
        let n = self.tabs.len();
        let others = (1..n).map(|step| (self.active + step) % n);
        let same = self.tabs[self.active].view.syntax.language();
        let is_json = |i: &usize| self.tabs[*i].view.syntax.language().is_some_and(|l| crate::core::highlight::LANGS[l].name == "JSON" || Some(l) == same);
        match others.clone().find(is_json).or_else(|| others.clone().next()) {
            Some(i) => self.dialog = Some(Dialog::JsonCompare { other: self.tabs[i].id, schema }),
            None => self.say(if schema { "Open the schema in another tab first" } else { "Open the second document in another tab first" }),
        }
    }

    pub(super) fn json_compare_dialog(&mut self, ctx: &egui::Context, mut other: u64, schema: bool) {
        let (mut ok, mut cancel) = (false, false);
        egui::Window::new(if schema { "Validate Against Schema" } else { "Compare Documents" }).collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
            ui.label(if schema { "The JSON Schema is the document in tab:" } else { "Compare this document with:" });
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for (i, t) in self.tabs.iter().enumerate() {
                    if i != self.active {
                        ui.radio_value(&mut other, t.id, format!("{}  {}", i + 1, t.name()));
                    }
                }
            });
            let csv = !schema && self.active_is_csv();
            if csv {
                ui.horizontal(|ui| {
                    ui.label("Key column (empty: the first):");
                    ui.add(egui::TextEdit::singleline(&mut self.compare_key).desired_width(160.0));
                });
            }
            let note = if schema {
                "Checks types, names, limits, patterns, enum, items, alternatives and # references."
            } else if csv {
                "Rows pair up by the key column, columns by their names."
            } else if self.active_is_xml() {
                "Layout, comments and the order of attributes do not count; the order of elements does."
            } else {
                "Layout and the order of names do not count; the order in arrays does."
            };
            ui.label(egui::RichText::new(note).weak().small());
            ui.horizontal(|ui| {
                ok = ui.button("OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter));
                cancel = ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
            });
        });
        if ok {
            self.dialog = None;
            if schema {
                self.validate_with_schema(other);
            } else {
                self.compare_with(other);
            }
        } else if cancel {
            self.dialog = None;
        } else {
            self.dialog = Some(Dialog::JsonCompare { other, schema });
        }
    }

    /// Check the active document against the JSON Schema in the tab `other`; the problems open in a new tab.
    pub(super) fn validate_with_schema(&mut self, other: u64) {
        let Some(second) = self.index_of(other) else { return };
        if self.tabs[second].loading.is_some() {
            return self.say("The schema is still loading");
        }
        let (doc, schema) = (self.tabs[self.active].view.editor.text(), self.tabs[second].view.editor.text());
        let (name, schema_name) = (self.tabs[self.active].name(), self.tabs[second].name());
        let is_yaml = |t: &Tab| t.view.syntax.language().is_some_and(|l| crate::core::highlight::LANGS[l].name == "YAML");
        // JSON or YAML: a YAML file may hold several documents, each is checked on its own
        let load = |yaml: bool, text: &str, what: &str| -> Result<Vec<jsontools::Tree>, String> {
            if yaml {
                crate::core::yamltools::parse(text).map_err(|e| format!("{what}: line {}, column {}: {}", e.line, e.col, e.what))
            } else {
                jsontools::tree(text).map(|t| vec![t]).map_err(|e| {
                    let (line, col) = e.line_col(text);
                    format!("{what}: line {line}, column {col}: {}", e.what)
                })
            }
        };
        let (schemas, docs) = match (load(is_yaml(&self.tabs[second]), &schema, &schema_name), load(is_yaml(&self.tabs[self.active]), &doc, &name)) {
            (Ok(s), Ok(d)) => (s, d),
            (Err(e), _) | (_, Err(e)) => return self.say(e),
        };
        let [schema] = schemas.as_slice() else { return self.say(format!("{schema_name} must hold one document: the schema")) };
        let many = docs.len() > 1;
        let problems: Vec<String> = docs
            .iter()
            .enumerate()
            .flat_map(|(i, d)| {
                crate::core::jsonextra::schema_problems(schema, d).into_iter().map(move |p| if many { format!("document {}: {p}", i + 1) } else { p })
            })
            .collect();
        if problems.is_empty() {
            return self.say(format!("{name} fits the schema in {schema_name}"));
        }
        let n = problems.len();
        let report = format!("{name} against {schema_name}\n\n{}\n", problems.join("\n"));
        self.open_result(&report, "Plain Text");
        self.say(if n == 1 { "1 problem".into() } else { format!("{n} problems") });
    }

    fn compare_report(&mut self, name_a: &str, name_b: &str, lines: Vec<String>) {
        if lines.is_empty() {
            return self.say(format!("{name_a} and {name_b} hold the same data"));
        }
        let report = format!("--- {name_a}\n+++ {name_b}\n- only in the first, + only in the second, ~ different\n\n{}\n", lines.join("\n"));
        self.open_result(&report, "Diff");
        self.say(if lines.len() == 1 { "1 difference".into() } else { format!("{} differences", lines.len()) });
    }

    /// Compare the active tab with the tab `other`; differences open as a report in a new tab.
    pub(super) fn compare_with(&mut self, other: u64) {
        let Some(second) = self.index_of(other) else { return };
        let first = self.active;
        if self.tabs[second].loading.is_some() {
            return self.say("The other document is still loading");
        }
        let (a, b) = (self.tabs[first].view.editor.text(), self.tabs[second].view.editor.text());
        let (name_a, name_b) = (self.tabs[first].name(), self.tabs[second].name());
        if self.active_is_xml() {
            return match crate::core::xmledit::compare(&a, &b) {
                Ok(lines) => self.compare_report(&name_a, &name_b, lines),
                Err((in_second, e)) => {
                    let (text, name) = if in_second { (&b, name_b) } else { (&a, name_a) };
                    let (line, col) = e.line_col(text);
                    self.fail(format!("{name}, line {line}, column {col}: {}", e.what));
                }
            };
        }
        if self.active_is_csv() {
            use crate::core::{csvmore, csvtools};
            return match csvmore::compare(&a, &b, &self.compare_key, csvtools::detect(&a), csvtools::detect(&b)) {
                Ok(report) => {
                    let report = format!("--- {name_a}\n+++ {name_b}\n{report}");
                    self.open_result(&report, "Diff");
                }
                Err(why) => self.fail(why),
            };
        }
        // YAML documents are compared as the data they hold
        let is_yaml = |t: &Tab| t.view.syntax.language().is_some_and(|l| crate::core::highlight::LANGS[l].name == "YAML");
        let mut texts = [a, b];
        for (n, i) in [first, second].into_iter().enumerate() {
            if is_yaml(&self.tabs[i]) {
                match crate::core::yamltools::to_json(&texts[n]) {
                    Ok(j) => texts[n] = j,
                    Err(e) => return self.say(format!("{}, line {}, column {}: {}", self.tabs[i].name(), e.line, e.col, e.what)),
                }
            }
        }
        let [a, b] = texts;
        match jsontools::compare(&a, &b) {
            Ok(changes) => {
                let lines: Vec<String> = changes
                    .iter()
                    .map(|c| match c {
                        Change::Removed(p, v) => format!("- {p}: {v}"),
                        Change::Added(p, v) => format!("+ {p}: {v}"),
                        Change::Changed(p, v, w) => format!("~ {p}: {v} -> {w}"),
                    })
                    .collect();
                self.compare_report(&name_a, &name_b, lines);
            }
            Err((in_second, e)) => {
                let (text, name) = if in_second { (&b, name_b) } else { (&a, name_a) };
                let (line, col) = e.line_col(text);
                self.say(format!("{name}, line {line}, column {col}: {}", e.what));
            }
        }
    }
}
