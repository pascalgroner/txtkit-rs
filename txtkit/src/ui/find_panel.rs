//! Find / Replace panel (docked at the top of the editor) and the search commands that work
//! without it (F3, Shift+F3, Ctrl+F3). The search itself lives in `core::search`.

use std::sync::Arc;

use eframe::egui::{self, text::CCursor, text::CCursorRange, Key};

use super::editor_view::EditorView;
use crate::core::search::{Compiled, Mode, SearchSpec};

const MAX_FIND_CHARS: usize = 500;
const HISTORY: usize = 16;
/// Live match counting is skipped above this many chars (it would run on every keystroke).
const COUNT_MAX_CHARS: usize = 5_000_000;
const COUNT_LIMIT: usize = 10_000;

#[derive(Default)]
pub struct FindPanel {
    pub open: bool,
    show_replace: bool,
    pub spec: SearchSpec,
    find_history: Vec<String>,
    replace_history: Vec<String>,
    status: String,
    focus_find: bool,
    /// Compiled spec, recompiled when the spec changes.
    compiled: Option<(SearchSpec, Result<Compiled, String>)>,
    /// `rope.to_string()` of the active document, keyed by its revision.
    text: Option<(u64, Arc<String>)>,
    count: Option<(u64, SearchSpec, usize)>,
}

fn push_history(h: &mut Vec<String>, s: &str) {
    if s.is_empty() {
        return;
    }
    h.retain(|x| x != s);
    h.insert(0, s.to_owned());
    h.truncate(HISTORY);
}

impl FindPanel {
    /// Compiled search for the current spec, or the error text.
    fn compile(&mut self) -> Result<Compiled, String> {
        if let Some((spec, res)) = &self.compiled {
            if *spec == self.spec {
                return res.clone();
            }
        }
        let res = self.spec.compile();
        self.compiled = Some((self.spec.clone(), res.clone()));
        res
    }

    fn text_of(&mut self, view: &EditorView) -> Arc<String> {
        let rev = view.editor.revision();
        match &self.text {
            Some((r, t)) if *r == rev => t.clone(),
            _ => {
                let t = Arc::new(view.editor.doc.rope.to_string());
                self.text = Some((rev, t.clone()));
                t
            }
        }
    }

    /// The compiled search to highlight in the editor (None when closed or invalid).
    pub fn highlighter(&mut self) -> Option<Compiled> {
        if !self.open || self.spec.find.is_empty() {
            return None;
        }
        self.compile().ok()
    }

    /// Ctrl+F / Ctrl+H: show the panel, prefill from a single-line selection (max 500 chars).
    pub fn open_panel(&mut self, view: &EditorView, replace: bool) {
        self.open = true;
        self.show_replace |= replace;
        self.focus_find = true;
        if let Some(sel) = Self::selection_text(view) {
            self.spec.find = sel;
        }
    }

    pub fn close(&mut self, view: &mut EditorView) {
        self.open = false;
        view.highlighter = None;
        view.want_focus = true;
    }

    /// Selected text up to the first CR, LF or TAB, at most 500 chars.
    fn selection_text(view: &EditorView) -> Option<String> {
        if view.editor.sel.is_empty() {
            return None;
        }
        let t = view.editor.selected_text();
        let first: String = t.chars().take_while(|c| !matches!(c, '\r' | '\n' | '\t')).take(MAX_FIND_CHARS).collect();
        (!first.is_empty()).then_some(first)
    }

    /// F3 / Shift+F3. With no search text yet the panel opens instead.
    pub fn find_again(&mut self, view: &mut EditorView, forward: bool) {
        if self.spec.find.is_empty() {
            self.open_panel(view, false);
            return;
        }
        self.find(view, forward);
    }

    /// Ctrl+F3 / Ctrl+Shift+F3: search for the selected text.
    pub fn find_selection(&mut self, view: &mut EditorView, forward: bool) {
        if let Some(sel) = Self::selection_text(view) {
            self.spec.find = sel;
        }
        self.find_again(view, forward);
    }

    /// Select the next/previous match. Next starts at the selection end, previous at its start.
    pub fn find(&mut self, view: &mut EditorView, forward: bool) -> bool {
        let compiled = match self.compile() {
            Ok(c) => c,
            Err(e) => {
                self.status = e;
                return false;
            }
        };
        let text = self.text_of(view);
        let (a, b) = view.editor.sel.range();
        let rope = &view.editor.doc.rope;
        let hit = if forward { compiled.find_next(rope, &text, b) } else { compiled.find_prev(rope, &text, a) };
        match hit {
            Some((m, wrapped)) => {
                view.editor.select_range(m.start, m.end);
                view.follow_caret = true;
                self.status = if wrapped { "Search wrapped".into() } else { String::new() };
                push_history(&mut self.find_history, &self.spec.find.clone());
                true
            }
            None => {
                self.status = "No match".into();
                false
            }
        }
    }

    /// Incremental search while typing: first match at or after the selection start.
    fn find_incremental(&mut self, view: &mut EditorView) {
        let Ok(compiled) = self.compile() else {
            self.status.clear();
            return;
        };
        let text = self.text_of(view);
        let from = view.editor.sel.range().0;
        match compiled.find_next(&view.editor.doc.rope, &text, from) {
            Some((m, wrapped)) => {
                view.editor.select_range(m.start, m.end);
                view.follow_caret = true;
                self.status = if wrapped { "Search wrapped".into() } else { String::new() };
            }
            None => self.status = "No match".into(),
        }
    }

    /// Replace Next: replaces when the selection is exactly a match, otherwise just selects the next one.
    pub fn replace_next(&mut self, view: &mut EditorView) {
        let compiled = match self.compile() {
            Ok(c) => c,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let text = self.text_of(view);
        let sel = view.editor.sel.range();
        if let Some(edit) = compiled.replacement_for_selection(&view.editor.doc.rope, &text, sel) {
            view.editor.replace_many(&[edit]);
            push_history(&mut self.replace_history, &self.spec.replace.clone());
            self.find(view, true);
        } else {
            self.find(view, true);
        }
    }

    pub fn replace_all(&mut self, view: &mut EditorView, in_selection: bool) {
        let compiled = match self.compile() {
            Ok(c) => c,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let range = view.editor.sel.range();
        if in_selection && range.0 == range.1 {
            self.status = "Select the text to replace in first".into();
            return;
        }
        let text = self.text_of(view);
        let edits = compiled.replace_edits(&view.editor.doc.rope, &text, in_selection.then_some(range));
        if edits.is_empty() {
            self.status = "No match".into();
            return;
        }
        let delta: isize = edits.iter().map(|(a, b, r)| r.chars().count() as isize - (b - a) as isize).sum();
        let n = view.editor.replace_many(&edits);
        if in_selection {
            // Keep the (grown or shrunk) selection around the replaced text.
            let end = (range.1 as isize + delta).max(range.0 as isize) as usize;
            view.editor.select_range(range.0, end);
        }
        push_history(&mut self.find_history, &self.spec.find.clone());
        push_history(&mut self.replace_history, &self.spec.replace.clone());
        view.follow_caret = true;
        self.status = format!("Replaced {n} occurrence{}", if n == 1 { "" } else { "s" });
    }

    fn match_count(&mut self, view: &EditorView) -> Option<usize> {
        if self.spec.find.is_empty() || view.editor.len() > COUNT_MAX_CHARS {
            return None;
        }
        let rev = view.editor.revision();
        if let Some((r, s, n)) = &self.count {
            if *r == rev && *s == self.spec {
                return Some(*n);
            }
        }
        let c = self.compile().ok()?;
        let text = self.text_of(view);
        let n = c.count(&text, COUNT_LIMIT);
        self.count = Some((rev, self.spec.clone(), n));
        Some(n)
    }

    /// Draw the panel. `frame` is the shared flat bar frame.
    pub fn show(&mut self, ctx: &egui::Context, view: &mut EditorView, frame: egui::Frame) {
        if !self.open {
            view.highlighter = None;
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.close(view);
            return;
        }
        let find_id = egui::Id::new("find_field");
        let mut action: Option<Action> = None;
        egui::TopBottomPanel::top("find_panel").frame(frame).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Find:");
                let mut out = egui::TextEdit::singleline(&mut self.spec.find).id(find_id).desired_width(260.0).show(ui);
                if self.focus_find {
                    out.response.request_focus();
                    let n = self.spec.find.chars().count();
                    out.state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(n))));
                    out.state.store(ui.ctx(), find_id);
                    self.focus_find = false;
                }
                if self.spec.find.chars().count() > MAX_FIND_CHARS {
                    self.spec.find = self.spec.find.chars().take(MAX_FIND_CHARS).collect();
                }
                if out.response.changed() {
                    action = Some(Action::Incremental);
                }
                let enter = out.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if enter {
                    action = Some(Action::Find(!ui.input(|i| i.modifiers.shift)));
                    out.response.request_focus();
                }
                history_menu(ui, "find_history", &self.find_history.clone(), &mut self.spec.find);
                if ui.button("Previous").clicked() {
                    action = Some(Action::Find(false));
                }
                if ui.button("Next").clicked() {
                    action = Some(Action::Find(true));
                }
                ui.toggle_value(&mut self.spec.match_case, "Aa").on_hover_text("Match case");
                ui.toggle_value(&mut self.spec.whole_word, "W").on_hover_text("Whole word");
                egui::ComboBox::from_id_salt("find_mode")
                    .width(120.0)
                    .selected_text(match self.spec.mode {
                        Mode::Plain => "Plain text",
                        Mode::Backslash => "Backslash escapes",
                        Mode::Regex => "Regular expression",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.spec.mode, Mode::Plain, "Plain text");
                        ui.selectable_value(&mut self.spec.mode, Mode::Backslash, "Backslash escapes (\\n \\t \\xNN)");
                        ui.selectable_value(&mut self.spec.mode, Mode::Regex, "Regular expression");
                    });
                ui.toggle_value(&mut self.spec.no_wrap, "No wrap");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("×").on_hover_text("Close (Esc)").clicked() {
                        action = Some(Action::Close);
                    }
                    if ui.small_button(if self.show_replace { "Hide replace" } else { "Replace…" }).clicked() {
                        self.show_replace = !self.show_replace;
                    }
                });
            });
            if self.show_replace {
                ui.horizontal(|ui| {
                    ui.label("Replace:");
                    let r = egui::TextEdit::singleline(&mut self.spec.replace).desired_width(260.0).show(ui).response;
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        action = Some(Action::ReplaceNext);
                        r.request_focus();
                    }
                    history_menu(ui, "replace_history", &self.replace_history.clone(), &mut self.spec.replace);
                    let enabled = !self.spec.find.is_empty();
                    if ui.add_enabled(enabled, egui::Button::new("Replace")).clicked() {
                        action = Some(Action::ReplaceNext);
                    }
                    if ui.add_enabled(enabled, egui::Button::new("Replace All")).clicked() {
                        action = Some(Action::ReplaceAll);
                    }
                    if ui.add_enabled(enabled, egui::Button::new("In Selection")).clicked() {
                        action = Some(Action::ReplaceInSelection);
                    }
                });
            }
            // Result line: error, status or match count.
            let error = if self.spec.find.is_empty() { None } else { self.compile().err() };
            if let Some(e) = error {
                ui.colored_label(egui::Color32::from_rgb(220, 90, 90), e);
            } else if !self.status.is_empty() {
                ui.label(&self.status);
            } else if let Some(n) = self.match_count(view) {
                ui.label(if n >= COUNT_LIMIT { format!("{COUNT_LIMIT}+ matches") } else { format!("{n} match{}", if n == 1 { "" } else { "es" }) });
            }
        });
        match action {
            Some(Action::Find(fwd)) => {
                self.find(view, fwd);
            }
            Some(Action::Incremental) => {
                self.status.clear();
                self.find_incremental(view);
            }
            Some(Action::ReplaceNext) => self.replace_next(view),
            Some(Action::ReplaceAll) => self.replace_all(view, false),
            Some(Action::ReplaceInSelection) => self.replace_all(view, true),
            Some(Action::Close) => self.close(view),
            None => {}
        }
        view.highlighter = if self.open { self.highlighter() } else { None };
    }
}

enum Action {
    Find(bool),
    Incremental,
    ReplaceNext,
    ReplaceAll,
    ReplaceInSelection,
    Close,
}

/// A small drop-down with the recent entries.
fn history_menu(ui: &mut egui::Ui, id: &str, items: &[String], target: &mut String) {
    if items.is_empty() {
        return;
    }
    ui.menu_button("▾", |ui| {
        ui.push_id(id, |ui| {
            for h in items {
                let label: String = h.chars().take(60).collect();
                if ui.button(label).clicked() {
                    *target = h.clone();
                    ui.close_menu();
                }
            }
        });
    })
    .response
    .on_hover_text("Recent entries");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::editor::Editor;

    fn view(text: &str) -> EditorView {
        EditorView::new(Editor::with_text(text))
    }

    fn panel(find: &str, replace: &str, mode: Mode) -> FindPanel {
        FindPanel { spec: SearchSpec { find: find.into(), replace: replace.into(), mode, ..Default::default() }, ..Default::default() }
    }

    #[test]
    fn find_walks_through_matches_and_wraps() {
        let mut v = view("a1 a2 a3");
        let mut p = panel("a", "", Mode::Plain);
        let mut starts = vec![];
        for _ in 0..4 {
            assert!(p.find(&mut v, true));
            starts.push(v.editor.sel.range().0);
        }
        assert_eq!(starts, vec![0, 3, 6, 0]);
        assert_eq!(p.status, "Search wrapped");
        assert!(p.find(&mut v, false));
        assert_eq!(v.editor.sel.range().0, 6);
    }

    #[test]
    fn replace_next_selects_first_then_replaces() {
        let mut v = view("foo bar foo");
        let mut p = panel("foo", "X", Mode::Plain);
        p.replace_next(&mut v); // nothing selected: only selects
        assert_eq!(v.editor.text(), "foo bar foo");
        assert_eq!(v.editor.selected_text(), "foo");
        p.replace_next(&mut v); // replaces and selects the next
        assert_eq!(v.editor.text(), "X bar foo");
        assert_eq!(v.editor.selected_text(), "foo");
        p.replace_next(&mut v);
        assert_eq!(v.editor.text(), "X bar X");
    }

    #[test]
    fn replace_all_is_one_undo_step_and_reports_the_count() {
        let mut v = view("a-b-c");
        let mut p = panel("-", "+", Mode::Plain);
        p.replace_all(&mut v, false);
        assert_eq!(v.editor.text(), "a+b+c");
        assert_eq!(p.status, "Replaced 2 occurrences");
        v.editor.undo();
        assert_eq!(v.editor.text(), "a-b-c");
    }

    #[test]
    fn replace_in_selection_keeps_the_selection_around_the_new_text() {
        let mut v = view("aa aa aa");
        v.editor.select_range(3, 5); // the middle "aa"
        let mut p = panel("aa", "bbb", Mode::Plain);
        p.replace_all(&mut v, true);
        assert_eq!(v.editor.text(), "aa bbb aa");
        assert_eq!(v.editor.selected_text(), "bbb");
    }

    #[test]
    fn invalid_regex_sets_a_status_and_changes_nothing() {
        let mut v = view("text");
        let mut p = panel("(", "x", Mode::Regex);
        assert!(!p.find(&mut v, true));
        p.replace_all(&mut v, false);
        assert_eq!(v.editor.text(), "text");
        assert!(!p.status.is_empty());
    }

    #[test]
    fn selection_prefills_up_to_the_first_line_break() {
        let mut v = view("first line\nsecond");
        v.editor.select_range(0, 14);
        let mut p = FindPanel::default();
        p.open_panel(&v, false);
        assert!(p.open && p.focus_find);
        assert_eq!(p.spec.find, "first line");
    }

    #[test]
    fn find_again_without_text_opens_the_panel() {
        let mut v = view("x");
        let mut p = FindPanel::default();
        p.find_again(&mut v, true);
        assert!(p.open);
    }

    #[test]
    fn text_cache_follows_the_document_revision() {
        let mut v = view("abc");
        let mut p = panel("z", "", Mode::Plain);
        assert!(!p.find(&mut v, true)); // caches the text of "abc"
        v.editor.move_to(3, false);
        v.editor.insert("z");
        v.editor.move_to(0, false);
        assert!(p.find(&mut v, true)); // must see the new text
        assert_eq!(v.editor.sel.range(), (3, 4));
    }

    #[test]
    fn history_keeps_the_latest_sixteen_without_duplicates() {
        let mut h = vec![];
        for i in 0..20 {
            push_history(&mut h, &format!("q{i}"));
        }
        push_history(&mut h, "q19");
        assert_eq!(h.len(), 16);
        assert_eq!(h[0], "q19");
        assert_eq!(h[1], "q18");
    }
}

#[cfg(test)]
mod frame_tests {
    use super::*;
    use crate::core::editor::Editor;
    use eframe::egui::{Event, Modifiers, Pos2, RawInput, Rect, Vec2};

    #[test]
    fn panel_and_highlight_render_and_react_to_keys_without_panicking() {
        let ctx = crate::ui::app::test_ctx();
        let mut view = EditorView::new(Editor::with_text("alpha beta alpha\r\ngamma alpha"));
        let mut panel = FindPanel::default();
        panel.open_panel(&view, true);
        panel.spec.find = "alpha".into();
        let screen = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 500.0)));
        for (i, events) in [vec![], vec![], vec![Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }], vec![]].into_iter().enumerate() {
            let raw = RawInput { screen_rect: screen, events, ..Default::default() };
            let _ = ctx.run(raw, |ctx| {
                panel.show(ctx, &mut view, egui::Frame::none());
                egui::CentralPanel::default().show(ctx, |ui| view.show(ui));
            });
            assert!(view.highlighter.is_some(), "frame {i}: highlight should be active while the panel is open");
        }
        // Escape closes the panel and removes the highlight.
        let raw = RawInput { screen_rect: screen, events: vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }], ..Default::default() };
        let _ = ctx.run(raw, |ctx| {
            panel.show(ctx, &mut view, egui::Frame::none());
            egui::CentralPanel::default().show(ctx, |ui| view.show(ui));
        });
        assert!(!panel.open);
        assert!(view.highlighter.is_none());
    }
}
