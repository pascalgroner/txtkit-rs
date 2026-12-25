//! Command palette (Ctrl+Shift+P): every command by name, fuzzy filtered, with its shortcut.

use super::*;
use crate::core::textops::{LineOp, TextOp};

pub type Run = Box<dyn Fn(&mut App, &egui::Context)>;

pub struct Entry {
    pub name: String,
    pub group: &'static str,
    pub keys: std::borrow::Cow<'static, str>,
    pub run: Run,
}

pub struct Palette {
    entries: Vec<Entry>,
    query: String,
    sel: usize,
    /// Scroll to the selection (set when the keyboard moved it).
    scroll: bool,
    /// Hint text of the input line.
    hint: &'static str,
}

pub use crate::core::filesearch::score;

/// Indices of `entries` matching `query`, best first (stable for equal scores).
pub fn filter(entries: &[Entry], query: &str) -> Vec<usize> {
    let mut hits: Vec<(i32, usize)> = entries.iter().enumerate().filter_map(|(i, e)| score(query, &format!("{} {}", e.name, e.group)).map(|s| (s, i))).collect();
    if !query.trim().is_empty() {
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    }
    hits.into_iter().map(|(_, i)| i).collect()
}

fn ed<R>(app: &mut App, f: impl FnOnce(&mut Editor) -> R) {
    if let Some(t) = app.tabs.get_mut(app.active) {
        f(&mut t.view.editor);
    }
}

fn view(app: &mut App, f: impl FnOnce(&mut EditorView)) {
    if let Some(t) = app.tabs.get_mut(app.active) {
        f(&mut t.view);
    }
}

fn add(v: &mut Vec<Entry>, group: &'static str, name: &str, keys: &'static str, run: impl Fn(&mut App, &egui::Context) + 'static) {
    v.push(Entry { name: name.to_owned(), group, keys: crate::ui::keys(keys), run: Box::new(run) });
}

/// All commands. Built when the palette opens so languages, themes and encodings are current.
pub(super) fn commands(app: &App) -> Vec<Entry> {
    let mut v: Vec<Entry> = Vec::new();
    let v = &mut v;
    // File
    add(v, "File", "New", "Ctrl+N", |a, _| a.new_untitled());
    add(v, "File", "Open…", "Ctrl+O", |a, c| a.open_dialog(c));
    add(v, "File", "Search and Open…", "Ctrl+P", |a, ctx| a.open_quick(ctx));
    add(v, "File", "Import Spreadsheet…", "", |a, c| a.csv_action(super::csvview::Csv::ExcelIn, c));
    add(v, "File", "Export Spreadsheet…", "", |a, c| a.csv_action(super::csvview::Csv::ExcelOut, c));
    add(v, "File", "Clear Recent Files and Folders", "", |a, _| {
        a.settings.recent_files.clear();
        a.settings.recent_folders.clear();
    });
    add(v, "File", "Save", "Ctrl+S", |a, _| {
        let i = a.active;
        a.save_tab(i, false, None);
    });
    add(v, "File", "Save As…", "Ctrl+Shift+S", |a, _| {
        let i = a.active;
        a.save_tab(i, true, None);
    });
    add(v, "File", "Close Tab", "Ctrl+W", |a, _| a.request_close(a.active));
    add(v, "File", "Reopen Closed Tab", "Ctrl+Shift+T", |a, c| a.reopen_closed(c));
    add(v, "File", "About txtkit…", "", |a, _| a.open_about());
    add(v, "File", "Settings…", "Ctrl+,", |a, _| a.settings_ui = Some(SettingsUi::default()));
    add(v, "Help", "Help", "F1", |a, _| {
        let topic = a.help_context();
        a.open_help(topic);
    });
    add(v, "Help", "Keyboard Shortcuts", "", |a, _| a.open_shortcuts());
    add(v, "Help", "User Manual Online", "", |_, c| c.open_url(egui::OpenUrl::new_tab(crate::core::help::ONLINE)));
    add(v, "File", "Exit", "", |_, c| c.send_viewport_cmd(egui::ViewportCommand::Close));
    // Edit
    add(v, "Edit", "Undo", "Ctrl+Z", |a, _| ed(a, |e| e.undo()));
    add(v, "Edit", "Redo", "Ctrl+Y", |a, _| ed(a, |e| e.redo()));
    add(v, "Edit", "Find…", "Ctrl+F", |a, _| {
        if let Some(t) = a.tabs.get(a.active) {
            a.find.open_panel(&t.view, false);
        }
    });
    add(v, "Edit", "Replace…", "Ctrl+H", |a, _| {
        if let Some(t) = a.tabs.get(a.active) {
            a.find.open_panel(&t.view, true);
        }
    });
    add(v, "Edit", "Find in Files…", "Ctrl+Shift+H", |a, _| a.open_grep(false));
    add(v, "Edit", "Replace in Files…", "", |a, _| a.open_grep(true));
    add(v, "Edit", "Find Next", "F3", |a, _| {
        if let Some(t) = a.tabs.get_mut(a.active) {
            a.find.find_again(&mut t.view, true);
        }
    });
    add(v, "Edit", "Find Previous", "Shift+F3", |a, _| {
        if let Some(t) = a.tabs.get_mut(a.active) {
            a.find.find_again(&mut t.view, false);
        }
    });
    add(v, "Edit", "Find Selection", "Ctrl+F3", |a, _| {
        if let Some(t) = a.tabs.get_mut(a.active) {
            a.find.find_selection(&mut t.view, true);
        }
    });
    add(v, "Edit", "Go to Line…", "Ctrl+G", |a, _| a.dialog = Some(Dialog::GotoLine { text: String::new(), error: None, fresh: true }));
    add(v, "Edit", "Paste as Plain Text", "Ctrl+Shift+V", |a, _| {
        match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(text) => ed(a, |e| {
                let eol = e.doc.meta.eol;
                e.insert(&crate::core::eol::convert(&text, eol));
            }),
            Err(e) => crate::applog::warn(&format!("paste failed: {e}")),
        }
    });
    add(v, "Edit", "Copy Add", "Ctrl+E", |a, c| a.copy_add(c));
    add(v, "Edit", "Clear Clipboard", "", |a, _| {
        a.clip_history.clear();
        if let Err(e) = arboard::Clipboard::new().and_then(|mut c| c.clear()) {
            crate::applog::warn(&format!("clear clipboard failed: {e}"));
        }
    });
    add(v, "Edit", "Select All", "Ctrl+A", |a, _| ed(a, |e| e.select_all()));
    add(v, "Edit", "Unselect", "Esc", |a, _| ed(a, |e| e.unselect()));
    for (label, key, what) in [
        ("Insert Date and Time", "Ctrl+F5", Insert::DateTime),
        ("Insert Date", "Ctrl+Shift+F5", Insert::Date),
        ("Insert File Name", "Ctrl+F9", Insert::FileName),
        ("Insert Full Path", "Ctrl+Shift+F9", Insert::FullPath),
        ("Insert Encoding Name", "Ctrl+F8", Insert::Encoding),
    ] {
        add(v, "Edit", label, key, move |a, _| a.insert_info(what));
    }
    // Lines
    add(v, "Lines", "Duplicate Line", "Ctrl+D", |a, _| ed(a, |e| e.duplicate_line()));
    add(v, "Lines", "Delete Line", "Ctrl+Shift+D", |a, _| ed(a, |e| e.delete_line()));
    add(v, "Lines", "Move Line Up", "Ctrl+Shift+Up", |a, _| ed(a, |e| e.move_lines(true)));
    add(v, "Lines", "Move Line Down", "Ctrl+Shift+Down", |a, _| ed(a, |e| e.move_lines(false)));
    add(v, "Lines", "Indent", "Tab", |a, _| ed(a, |e| e.indent_lines(false)));
    add(v, "Lines", "Unindent", "Shift+Tab", |a, _| ed(a, |e| e.indent_lines(true)));
    add(v, "Lines", "Join Lines", "Ctrl+J", |a, _| ed(a, |e| e.join_lines()));
    // Bookmarks
    add(v, "Bookmarks", "Toggle Bookmark", "Ctrl+F2", |a, _| a.bookmark_action(0));
    add(v, "Bookmarks", "Next Bookmark", "F2", |a, _| a.bookmark_action(1));
    add(v, "Bookmarks", "Previous Bookmark", "Shift+F2", |a, _| a.bookmark_action(2));
    add(v, "Bookmarks", "Clear All Bookmarks", "Ctrl+Shift+F2", |a, _| a.bookmark_action(3));
    // Manipulation
    add(v, "Manipulation", "Uppercase", "Ctrl+Shift+U", |a, _| ed(a, |e| e.convert_case(true)));
    add(v, "Manipulation", "Lowercase", "Ctrl+U", |a, _| ed(a, |e| e.convert_case(false)));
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
        add(v, "Manipulation", label, "", move |a, _| ed(a, |e| e.text_op(op)));
    }
    for (before, after) in [("\"", "\""), ("'", "'"), ("(", ")"), ("[", "]"), ("{", "}"), ("<", ">"), ("`", "`"), ("<b>", "</b>"), ("<i>", "</i>")] {
        add(v, "Manipulation", &format!("Enclose Selection in {before} … {after}"), "", move |a, _| ed(a, |e| e.enclose_selection(before, after)));
    }
    for (i, x) in super::markdown::COMMANDS.iter().enumerate() {
        let md = x.md;
        add(v, "Markdown", &format!("Markdown: {}", x.label), super::markdown::keys_static(i), move |a, c| a.md_action(md, c));
    }
    add(v, "Markdown", "Go to Heading…", "", |a, _| a.open_heading_palette());
    for (cmd, label) in super::topbar::FILE_COMMANDS {
        let cmd = *cmd;
        add(v, "File", label, "", move |a, c| a.file_action(cmd, c));
    }
    for (cmd, label, _) in super::tools::SQL_COMMANDS {
        let cmd = *cmd;
        add(v, "SQL", &format!("SQL: {label}"), "", move |a, c| a.sql_action(cmd, c));
    }
    for (cmd, label, _) in super::json::JSON_COMMANDS {
        let cmd = *cmd;
        add(v, "JSON", &format!("JSON: {label}"), "", move |a, c| a.json_action(cmd, c));
    }
    for (cmd, label, _) in super::xmlview::XML_COMMANDS {
        let cmd = *cmd;
        add(v, "XML", &format!("XML: {label}"), "", move |a, c| a.xml_action(cmd, c));
    }
    for (cmd, label, _) in super::yamlview::YAML_COMMANDS {
        let cmd = *cmd;
        add(v, "YAML", &format!("YAML: {label}"), "", move |a, c| a.yaml_action(cmd, c));
    }
    for (cmd, label, _) in super::csvview::CSV_COMMANDS.iter().filter(|c| c.0 != super::csvview::Csv::FromJson) {
        let cmd = *cmd;
        add(v, "CSV", &format!("CSV: {label}"), "", move |a, c| a.csv_action(cmd, c));
    }
    for (cmd, label) in super::json::CONVERT_COMMANDS {
        let cmd = *cmd;
        add(v, "Manipulation", label, "", move |a, c| a.json_action(cmd, c));
    }
    for (cmd, label) in super::linetools::LINE_COMMANDS {
        let cmd = *cmd;
        add(v, "Manipulation", label, "", move |a, c| a.line_action(cmd, c));
    }
    for (op, label) in super::tools::CLEAN_COMMANDS {
        let op = *op;
        add(v, "Manipulation", label, "", move |a, c| a.clean_action(op, c));
    }
    add(v, "Manipulation", "Toggle Line Comment", "Ctrl+/", |a, _| a.comment_action(false));
    add(v, "Manipulation", "Toggle Block Comment", "", |a, _| a.comment_action(true));
    add(v, "Manipulation", "Enclose Selection With…", "Alt+Q", |a, _| a.dialog = Some(Dialog::EncloseWith { before: String::new(), after: String::new(), fresh: true }));
    add(v, "Manipulation", "Insert Tag…", "Alt+X", |a, _| a.dialog = Some(Dialog::InsertTag { text: String::new(), fresh: true }));
    add(v, "Manipulation", "Complete Word", "Ctrl+Enter", |a, _| view(a, |t| t.start_completion()));
    // Formatting
    add(v, "Formatting", "Modify Lines…", "Alt+M", |a, _| a.dialog = Some(Dialog::ModifyLines { prefix: String::new(), append: String::new(), fresh: true }));
    add(v, "Formatting", "Align Lines…", "Alt+J", |a, _| a.dialog = Some(Dialog::Align { mode: AlignMode::Left }));
    add(v, "Formatting", "Wrap to Column…", "Ctrl+Shift+W", |a, _| a.dialog = Some(Dialog::Wrap { text: "80".into(), error: None, fresh: true }));
    add(v, "Formatting", "Trim Trailing Whitespace", "", |a, _| ed(a, |e| e.trim_trailing()));
    for (label, op) in [
        ("Compress Whitespace", LineOp::CompressWhitespace),
        ("Remove Blank Lines", LineOp::RemoveBlankLines),
        ("Merge Blank Lines", LineOp::MergeBlankLines),
        ("Strip First Character", LineOp::StripFirstChar),
        ("Strip Last Character", LineOp::StripLastChar),
        ("Pad With Spaces", LineOp::PadWithSpaces),
        ("Tabify Indentation", LineOp::Tabify),
        ("Untabify", LineOp::Untabify),
    ] {
        add(v, "Formatting", label, "", move |a, _| ed(a, |e| e.line_op(op)));
    }
    // Sort (not with a column box)
    let sortable = |a: &App| a.tabs.get(a.active).is_some_and(|t| !t.view.column_mode && t.view.editor.column.is_none());
    add(v, "Sort", "Sort Lines Ascending", "", move |a, _| {
        if sortable(a) {
            ed(a, |e| e.sort_lines(false, true));
        }
    });
    add(v, "Sort", "Sort Lines Descending", "", move |a, _| {
        if sortable(a) {
            ed(a, |e| e.sort_lines(true, true));
        }
    });
    for (label, op) in [("Sort Lines Natural", LineOp::SortNatural), ("Sort Lines Natural Descending", LineOp::SortNaturalDesc), ("Remove Duplicate Lines", LineOp::RemoveDuplicates), ("Filter Single Occurrence Lines", LineOp::SingleOccurrence)] {
        add(v, "Sort", label, "", move |a, _| {
            if sortable(a) {
                ed(a, |e| e.line_op(op));
            }
        });
    }
    // Column
    add(v, "Column", "Toggle Column Mode", "Alt+C", |a, _| {
        let i = a.active;
        if let Some(on) = a.tabs.get(i).map(|t| t.view.column_mode) {
            a.set_column_mode(i, !on);
        }
    });
    // Language
    add(v, "Language", "Language: Auto-detect", "", |a, _| view(a, |t| t.lang_manual = false));
    for (i, l) in crate::core::highlight::LANGS.iter().enumerate() {
        add(v, "Language", &format!("Language: {}", l.name), "", move |a, _| {
            view(a, |t| {
                t.lang_manual = true;
                t.syntax.set_language(if l.name == "Plain Text" { None } else { Some(i) });
            })
        });
    }
    // Encoding
    for (label, name, bom) in ENCODINGS {
        let (name, bom) = (*name, *bom);
        add(v, "Encoding", &format!("Reload as {label}"), "", move |a, c| {
            if let Some(e) = Encoding::for_label(name.as_bytes()) {
                let i = a.active;
                a.reload_as(c, i, e);
            }
        });
        add(v, "Encoding", &format!("Save with encoding {label}"), "", move |a, _| {
            if let Some(e) = Encoding::for_label(name.as_bytes()) {
                let i = a.active;
                a.save_tab(i, false, Some((e, bom)));
            }
        });
    }
    for eol in [Eol::CrLf, Eol::Lf, Eol::Cr] {
        add(v, "Encoding", &format!("Convert line endings to {}", eol.label()), "", move |a, _| ed(a, |e| e.convert_eol(eol)));
    }
    // View
    add(v, "View", "Zoom In", "Ctrl++", |a, _| a.zoom = zoom::zoom_in(a.zoom));
    add(v, "View", "Zoom Out", "Ctrl+-", |a, _| a.zoom = zoom::zoom_out(a.zoom));
    add(v, "View", "Restore Default Zoom", "Ctrl+0", |a, _| a.zoom = zoom::DEFAULT);
    add(v, "View", "Toggle Word Wrap", "Alt+Z", |a, _| a.settings.word_wrap = !a.settings.word_wrap);
    add(v, "View", "Toggle Folding", "", |a, _| a.settings.folding = !a.settings.folding);
    add(v, "View", "Toggle Fold at Caret", "Ctrl+Shift+[", |a, _| view(a, |t| t.toggle_fold_at_caret()));
    add(v, "View", "Toggle All Folds", "Ctrl+Alt+F", |a, _| view(a, |t| t.toggle_all_folds()));
    add(v, "View", "Expand All Folds", "", |a, _| view(a, |t| t.expand_all_folds()));
    add(v, "View", "Toggle Syntax Highlighting", "", |a, _| a.settings.highlight_syntax = !a.settings.highlight_syntax);
    add(v, "View", "Toggle Indent Guides", "", |a, _| a.settings.indent_guides = !a.settings.indent_guides);
    add(v, "View", "Toggle Matching Brackets", "", |a, _| a.settings.match_braces = !a.settings.match_braces);
    add(v, "View", "Toggle Whitespace and Tabs", "", |a, _| a.settings.show_whitespace = !a.settings.show_whitespace);
    add(v, "View", "Toggle Line Breaks", "", |a, _| a.settings.show_eol = !a.settings.show_eol);
    add(v, "View", "Toggle Highlight Current Line", "", |a, _| a.settings.highlight_current_line = !a.settings.highlight_current_line);
    add(v, "View", "Toggle Mark Occurrences", "", |a, _| a.settings.mark_occurrences = !a.settings.mark_occurrences);
    add(v, "View", "Toggle Long Line Marker", "", |a, _| a.settings.long_line_column = if a.settings.long_line_column > 0 { 0 } else { 80 });
    add(v, "View", "Toggle Line Numbers", "", |a, _| a.line_numbers = !a.line_numbers);
    add(v, "View", "Toggle Follow File", "Ctrl+Shift+F", |a, _| a.toggle_follow(a.active));
    add(v, "View", "Next Tab (most recently used)", "Ctrl+Tab", |a, _| a.switch_mru());
    add(v, "View", "Previous Tab", "Ctrl+Shift+Tab", |a, _| a.switch_visual(-1));
    add(v, "View", "Pin or Unpin Tab", "", |a, _| a.toggle_pin(a.active));
    add(v, "View", "Move Tab Left", "Ctrl+Shift+PageUp", |a, _| a.shift_tab(-1));
    add(v, "View", "Move Tab Right", "Ctrl+Shift+PageDown", |a, _| a.shift_tab(1));
    for key in ["system", "light", "dark"].map(str::to_owned).into_iter().chain(app.user_themes.iter().map(|t| t.name.clone())) {
        let label = match key.as_str() {
            "system" => "System".to_owned(),
            "light" => "Light".to_owned(),
            "dark" => "Dark".to_owned(),
            other => other.to_owned(),
        };
        add(v, "View", &format!("Theme: {label}"), "", move |a, _| a.settings.theme = key.clone());
    }
    add(v, "View", "Reload Themes", "", |a, _| a.reload_themes());
    std::mem::take(v)
}

impl App {
    pub(super) fn open_palette(&mut self) {
        self.palette = Some(Palette { entries: commands(self), query: String::new(), sel: 0, scroll: true, hint: "Type a command…" });
    }

    /// Go to Heading: the palette with the headings of the active Markdown document.
    pub(super) fn open_heading_palette(&mut self) {
        if !self.active_is_markdown() {
            self.message = Some("Go to Heading works in Markdown documents".into());
            return;
        }
        let Some(t) = self.tabs.get(self.active) else { return };
        let entries = heading_entries(&t.view.editor.text());
        if entries.is_empty() {
            self.message = Some("No headings in this document".into());
            return;
        }
        self.palette = Some(Palette { entries, query: String::new(), sel: 0, scroll: true, hint: "Type a heading…" });
    }

    /// Draw the palette and run the picked command.
    pub(super) fn palette_ui(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.palette.take() else { return };
        let hits = filter(&p.entries, &p.query);
        let (mut down, mut up, mut enter, mut esc) = (false, false, false, false);
        ctx.input_mut(|i| {
            down = i.consume_key(Modifiers::NONE, Key::ArrowDown);
            up = i.consume_key(Modifiers::NONE, Key::ArrowUp);
            enter = i.consume_key(Modifiers::NONE, Key::Enter);
            esc = i.consume_key(Modifiers::NONE, Key::Escape);
        });
        if down && !hits.is_empty() {
            p.sel = (p.sel + 1) % hits.len();
            p.scroll = true;
        }
        if up && !hits.is_empty() {
            p.sel = (p.sel + hits.len() - 1) % hits.len();
            p.scroll = true;
        }
        let mut pick: Option<usize> = if enter { hits.get(p.sel).copied() } else { None };
        let before = p.query.clone();
        egui::Area::new(egui::Id::new("palette")).anchor(egui::Align2::CENTER_TOP, [0.0, 56.0]).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(560.0);
                let edit = egui::TextEdit::singleline(&mut p.query).hint_text(p.hint).desired_width(f32::INFINITY);
                let r = ui.add(edit);
                r.request_focus();
                ui.add_space(4.0);
                egui::ScrollArea::vertical().max_height(340.0).auto_shrink([false, true]).show(ui, |ui| {
                    if hits.is_empty() {
                        ui.weak("No matching command");
                    }
                    for (row, &i) in hits.iter().enumerate() {
                        let e = &p.entries[i];
                        let on = row == p.sel;
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
                        if on {
                            ui.painter().rect_filled(rect, 4.0, ui.visuals().selection.bg_fill);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(rect, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
                        }
                        let fg = if on { ui.visuals().selection.stroke.color } else { ui.visuals().text_color() };
                        let font = egui::FontId::proportional(14.0);
                        ui.painter().text(rect.left_center() + egui::vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, &e.name, font.clone(), fg);
                        let right = if e.keys.is_empty() { e.group.to_owned() } else { format!("{}   {}", e.group, e.keys) };
                        ui.painter().text(rect.right_center() - egui::vec2(8.0, 0.0), egui::Align2::RIGHT_CENTER, right, egui::FontId::proportional(12.0), ui.visuals().weak_text_color());
                        if on && p.scroll {
                            resp.scroll_to_me(None);
                        }
                        if resp.clicked() {
                            pick = Some(i);
                        }
                    }
                });
            });
        });
        p.scroll = false;
        if p.query != before {
            p.sel = 0;
            p.scroll = true;
        }
        p.sel = p.sel.min(hits.len().saturating_sub(1));
        // Clicking outside the palette closes it; its button in the bar closes it itself.
        let button: Option<egui::Rect> = ctx.data(|d| d.get_temp(egui::Id::new("palette_button")));
        let outside = ctx.input(|i| i.pointer.primary_pressed()) && ctx.pointer_interact_pos().is_some_and(|pos| !button.is_some_and(|b| b.contains(pos)) && !ctx.layer_id_at(pos).is_some_and(|l| l.id == egui::Id::new("palette")));
        if esc || outside {
            self.finish_palette(None);
            return;
        }
        match pick {
            Some(i) => {
                let entry = p.entries.swap_remove(i);
                self.finish_palette(Some((entry.run, ctx)));
            }
            None => self.palette = Some(p),
        }
    }

    pub(super) fn finish_palette(&mut self, run: Option<(Run, &egui::Context)>) {
        self.palette = None;
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.view.want_focus = true;
        }
        if let Some((f, ctx)) = run {
            f(self, ctx);
        }
    }
}

/// One palette entry per heading, indented by level; running it moves the caret to the heading.
pub fn heading_entries(text: &str) -> Vec<Entry> {
    crate::core::mdtext::headings(text)
        .into_iter()
        .map(|h| {
            let line = h.line + 1;
            let group = ["H1", "H2", "H3", "H4", "H5", "H6"][h.level - 1];
            let run: Run = Box::new(move |a, _| {
                if let Some(t) = a.tabs.get_mut(a.active) {
                    t.view.editor.goto_line(line, 1);
                    t.view.follow_caret = true;
                }
            });
            Entry { name: format!("{}{}", "   ".repeat(h.level - 1), h.title), group, keys: "".into(), run }
        })
        .collect()
}

pub struct Shortcuts {
    entries: Vec<Entry>,
    filter: String,
    only_keys: bool,
    fresh: bool,
}

/// Commands whose shortcut text is the same (a clash in the table), as `(keys, names)`.
pub fn clashes(entries: &[Entry]) -> Vec<(&str, Vec<&str>)> {
    let mut map: Vec<(&str, Vec<&str>)> = Vec::new();
    for e in entries.iter().filter(|e| !e.keys.is_empty()) {
        match map.iter_mut().find(|(k, _)| *k == e.keys) {
            Some((_, v)) => v.push(&e.name),
            None => map.push((e.keys.as_ref(), vec![&e.name])),
        }
    }
    map.retain(|(_, v)| v.len() > 1);
    map
}

impl App {
    pub(super) fn open_shortcuts(&mut self) {
        self.shortcuts = Some(Shortcuts { entries: commands(self), filter: String::new(), only_keys: true, fresh: true });
    }

    /// The keyboard shortcut overview: every command with its key, grouped, searchable.
    pub(super) fn shortcuts_window(&mut self, ctx: &egui::Context) {
        let Some(mut s) = self.shortcuts.take() else { return };
        let mut open = true;
        let esc = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        egui::Window::new("Keyboard Shortcuts").open(&mut open).collapsible(false).default_width(520.0).default_height(520.0).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut s.filter).hint_text("Filter…").desired_width(260.0));
                if s.fresh {
                    r.request_focus();
                    s.fresh = false;
                }
                ui.checkbox(&mut s.only_keys, "Only commands with a shortcut");
            });
            let clash = clashes(&s.entries);
            if !clash.is_empty() {
                ui.colored_label(ui.visuals().warn_fg_color, format!("{} shortcut(s) are used by more than one command", clash.len()));
            }
            ui.separator();
            let hits = filter(&s.entries, &s.filter);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let mut group = "";
                egui::Grid::new("shortcut_grid").num_columns(2).spacing([24.0, 3.0]).striped(true).show(ui, |ui| {
                    for &i in &hits {
                        let e = &s.entries[i];
                        if s.only_keys && e.keys.is_empty() {
                            continue;
                        }
                        if e.group != group {
                            group = e.group;
                            ui.label(egui::RichText::new(group).strong());
                            ui.label("");
                            ui.end_row();
                        }
                        let dup = clash.iter().any(|(k, _)| *k == e.keys);
                        ui.label(format!("    {}", e.name));
                        let mut t = egui::RichText::new(e.keys.as_ref()).monospace();
                        if dup {
                            t = t.color(ui.visuals().warn_fg_color);
                        }
                        ui.label(t);
                        ui.end_row();
                    }
                });
            });
        });
        if open && !esc {
            self.shortcuts = Some(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, group: &'static str) -> Entry {
        Entry { name: name.into(), group, keys: "".into(), run: Box::new(|_, _| {}) }
    }

    #[test]
    fn fuzzy_matching_needs_all_characters_in_order() {
        assert!(score("sort", "Sort Lines Ascending").is_some());
        assert!(score("sla", "Sort Lines Ascending").is_some(), "initials");
        assert!(score("xyz", "Sort Lines").is_none());
        assert!(score("tros", "Sort").is_none(), "order matters");
        assert!(score("", "anything").is_some());
        assert!(score("S L", "Sort Lines").is_some(), "spaces in the query are ignored");
    }

    #[test]
    fn clashes_lists_commands_sharing_a_key() {
        let mut a = entry("One", "G");
        a.keys = "Ctrl+X".into();
        let mut b = entry("Two", "G");
        b.keys = "Ctrl+X".into();
        let mut c = entry("Three", "G");
        c.keys = "Ctrl+Y".into();
        let e = vec![a, b, c, entry("None", "G")];
        let k = clashes(&e);
        assert_eq!(k.len(), 1);
        assert_eq!(k[0].1, ["One", "Two"]);
    }

    #[test]
    fn better_matches_rank_first_and_empty_query_keeps_order() {
        let e = vec![entry("Toggle Word Wrap", "View"), entry("Wrap to Column…", "Formatting"), entry("Unwrap", "X")];
        assert_eq!(filter(&e, ""), [0, 1, 2]);
        let hits = filter(&e, "wrap");
        assert_eq!(hits[0], 1, "word start at the very beginning wins: {hits:?}");
        assert_eq!(hits.len(), 3);
        assert!(filter(&e, "zzz").is_empty());
        // The group name is searchable too.
        assert_eq!(filter(&e, "formatting"), [1]);
    }
}
