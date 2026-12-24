//! SQL tools and text clean-up: one table each drives the menus, the SQL action bar and the
//! command palette. The SQL menu and bar appear for SQL tabs only; clean-up works everywhere.

use super::*;
use crate::ui::editor_view::ViewDiag;
use crate::core::sqlconvert;
use crate::core::sqlformat::{self, Program};
use crate::core::sqltools::{self, Dialect, Quoting};
use crate::core::textclean::{self, Clean};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sql {
    Quoted,
    Numbers,
    Brackets,
    OneLine,
    Plain,
    Rows,
    Insert,
    Union,
    Convert,
    Format,
    Upper,
    Lower,
    Unquote,
    QuoteDialect,
    QuoteAll,
    StripComments,
    Lint,
    ToProgram(Program),
    FromProgram,
    Overview,
    Outline,
    CopyLine,
}

/// Command, menu label, action bar text.
pub const SQL_COMMANDS: &[(Sql, &str, &str)] = &[
    (Sql::Quoted, "Quoted List ('a', 'b')", "'a',"),
    (Sql::Numbers, "Number List (1, 2)", "1,"),
    (Sql::Brackets, "Values for IN ( … )", "IN ( )"),
    (Sql::OneLine, "List on One Line", "a, b"),
    (Sql::Plain, "Back to Plain Lines", "Plain"),
    (Sql::Rows, "Insert Rows ('a','b')…", "Rows"),
    (Sql::Insert, "INSERT Statement from Header and Rows…", "INSERT"),
    (Sql::Union, "Rows as SELECT … UNION ALL", "UNION"),
    (Sql::Convert, "Convert T-SQL / PostgreSQL (New Tab)", "Convert"),
    (Sql::Lint, "Lint: Find Risky Statements (New Tab)", "Lint"),
    (Sql::Format, "Format (Indent) Statement", "Format"),
    (Sql::Upper, "Keywords to UPPER CASE", "UPPER"),
    (Sql::Lower, "Keywords to lower case", "lower"),
    (Sql::StripComments, "Remove Comments", "Uncomment"),
    (Sql::Unquote, "Remove Quotes Around Names", "Unquote"),
    (Sql::QuoteDialect, "Names in the Quotes of This Dialect", "Names"),
    (Sql::QuoteAll, "Quote Every Name in a List", "Quote all"),
    (Sql::ToProgram(Program::Quoted), "Script to String: \"line\" + (C#, Java, JavaScript)", "To \"\""),
    (Sql::ToProgram(Program::Verbatim), "Script to String: @\"…\" (C# verbatim)", "To @\"\""),
    (Sql::ToProgram(Program::Python), "Script to String: (\"line\\n\" …) (Python)", "To py"),
    (Sql::FromProgram, "String in Program Code to Script", "From \"\""),
    (Sql::Overview, "Overview (New Tab)", "Overview"),
    (Sql::Outline, "Outline Tree", "Tree"),
    (Sql::CopyLine, "Copy Statement on One Line", "Copy line"),
];

/// Commands that start a new group in the menu and the bar.
/// The menu: direct entries and submenus.
pub const SQL_MENU: &[panel::Group<Sql>] = &[
    ("", &[Sql::Lint, Sql::Format, Sql::StripComments]),
    ("Lists", &[Sql::Quoted, Sql::Numbers, Sql::Brackets, Sql::OneLine, Sql::Plain, Sql::QuoteAll]),
    ("Rows and Statements", &[Sql::Rows, Sql::Insert, Sql::Union]),
    ("Names and Keywords", &[Sql::Upper, Sql::Lower, Sql::Unquote, Sql::QuoteDialect]),
    ("Convert", &[Sql::Convert, Sql::ToProgram(Program::Quoted), Sql::ToProgram(Program::Verbatim), Sql::ToProgram(Program::Python), Sql::FromProgram]),
    ("Navigate", &[Sql::Outline, Sql::Overview, Sql::CopyLine]),
];

/// The bar: the main commands only.
pub const SQL_BAR: &[&[Sql]] = &[&[Sql::Quoted, Sql::Brackets], &[Sql::Format, Sql::Upper], &[Sql::Convert]];

pub const CLEAN_COMMANDS: &[(Clean, &str)] = &[
    (Clean::Trim, "Trim Lines"),
    (Clean::Spaces, "Normalise Spaces"),
    (Clean::Quotes, "Normalise Apostrophes and Quotes"),
    (Clean::Dashes, "Normalise Dashes and Underscores"),
    (Clean::Invisible, "Remove Invisible Characters"),
    (Clean::Typographic, "Typographic Characters to Plain"),
];

/// Apply a text function to the lines as one text.
fn text_tool(lines: &[String], f: impl Fn(&str) -> String) -> Vec<String> {
    f(&lines.join("\n")).split('\n').map(str::to_owned).collect()
}

/// Delimiters offered when a command splits rows into columns.
const DELIMITERS: [(char, &str); 3] = [(',', "Comma  ,"), (';', "Semicolon  ;"), ('\t', "Tab")];

impl App {
    pub(super) fn active_is_sql(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|t| t.view.syntax.language().is_some_and(|i| crate::core::highlight::LANGS[i].name == "SQL"))
    }

    /// The dialect of a tab: the one chosen in the status bar, else by the file ending.
    pub(super) fn dialect(&self, i: usize) -> Dialect {
        self.tabs.get(i).map_or_else(Dialect::default, |t| t.dialect.unwrap_or_else(|| Dialect::from_file_name(t.path.as_deref().and_then(Path::to_str))))
    }

    /// The selected lines, or all lines without a selection; `None` in column mode.
    pub(super) fn tool_lines(&mut self) -> Option<(usize, usize, Vec<String>)> {
        let t = self.tabs.get(self.active)?;
        if t.view.column_mode || t.view.editor.column.is_some() {
            self.say("These commands do not work in column mode");
            return None;
        }
        let e = &t.view.editor;
        let (l1, mut l2) = if e.sel.is_empty() { (0, e.line_count() - 1) } else { e.selected_lines() };
        // The empty line after a final line break is not part of the text to work on.
        if l2 > l1 && e.line_start(l2) == e.len() {
            l2 -= 1;
        }
        Some((l1, l2, e.block_lines(l1, l2)))
    }

    /// Put the result of a command in place of the lines, as one undo step.
    pub(super) fn put_lines(&mut self, l1: usize, l2: usize, new: Result<Vec<String>, String>) {
        let new = match new {
            Ok(n) => n,
            Err(why) => return self.say(why),
        };
        if let Some(t) = self.tabs.get_mut(self.active) {
            let e = &mut t.view.editor;
            let text = new.join(e.doc.meta.eol.as_str());
            if !e.replace_line_block(l1, l2, &text) {
                return self.say("Nothing to change here");
            }
            t.view.follow_caret = true;
            t.view.want_focus = true;
        }
    }

    pub(super) fn clean_action(&mut self, op: Clean, ctx: &egui::Context) {
        if self.preview_mode(ctx) == "preview" {
            return self.say(crate::ui::keys("Switch to the source to edit (Ctrl+Shift+U)"));
        }
        let sql = self.active_is_sql();
        if let Some((l1, l2, lines)) = self.tool_lines() {
            self.put_lines(l1, l2, Ok(textclean::apply(op, &lines, sql)));
        }
        ctx.request_repaint();
    }

    pub(super) fn sql_action(&mut self, cmd: Sql, ctx: &egui::Context) {
        if cmd == Sql::Lint {
            let text = self.tabs.get(self.active).map(|t| t.view.editor.text()).unwrap_or_default();
            let findings = sqlformat::lint(&text);
            if findings.is_empty() {
                return self.say("No problems or risks found");
            }
            let mut report = format!("SQL lint: {} finding(s)\n\n", findings.len());
            for (line, what) in &findings {
                report.push_str(&format!("Line {line}: {what}\n"));
            }
            return self.open_result(&report, "Plain Text");
        }
        match cmd {
            Sql::Outline => return self.toggle_json_outline(),
            Sql::Overview => {
                let Some(text) = self.selection_or_all() else { return };
                return self.open_result(&sqlformat::overview(&text), "Plain Text");
            }
            Sql::CopyLine => {
                let Some(t) = self.tabs.get(self.active) else { return };
                let text = t.view.editor.text();
                let at = text.char_indices().nth(t.view.editor.sel.head).map_or(text.len(), |(i, _)| i);
                return match sqlformat::one_line(&text, at) {
                    Some(line) => {
                        ctx.copy_text(line);
                        self.say("Statement copied on one line");
                    }
                    None => self.say("There is no statement"),
                };
            }
            _ => {}
        }
        if self.preview_mode(ctx) == "preview" {
            return self.say(crate::ui::keys("Switch to the source to edit (Ctrl+Shift+U)"));
        }
        let d = self.dialect(self.active);
        let Some((l1, l2, lines)) = self.tool_lines() else { return };
        ctx.request_repaint();
        if cmd == Sql::Convert {
            return self.convert_script(d, &lines);
        }
        let new = match cmd {
            Sql::Quoted => sqltools::list(&lines, Quoting::Always, d),
            Sql::Numbers => sqltools::list(&lines, Quoting::Never, d),
            Sql::Brackets => sqltools::bracket_list(&lines, d),
            Sql::OneLine => sqltools::list_one_line(&lines, d),
            Sql::Plain => sqltools::plain_list(&lines),
            Sql::Union => sqltools::union_rows(&lines, sqltools::guess_delimiter(&lines), d),
            Sql::Convert | Sql::Lint | Sql::Overview | Sql::Outline | Sql::CopyLine => return,
            Sql::Format => Ok(text_tool(&lines, |t| sqlformat::format(t, 4))),
            Sql::Upper => Ok(text_tool(&lines, |t| sqlformat::keyword_case(t, true))),
            Sql::Lower => Ok(text_tool(&lines, |t| sqlformat::keyword_case(t, false))),
            Sql::StripComments => Ok(text_tool(&lines, sqlformat::strip_comments)),
            Sql::Unquote => match sqlformat::unquote_names(&lines.join("\n")) {
                (_, 0) => Err("There are no quoted names to change".into()),
                (t, _) => Ok(t.split('\n').map(str::to_owned).collect()),
            },
            Sql::QuoteDialect | Sql::QuoteAll => match sqlformat::quote_names(&lines.join("\n"), d, cmd == Sql::QuoteAll) {
                (_, 0) => Err("There are no names to change".into()),
                (t, _) => Ok(t.split('\n').map(str::to_owned).collect()),
            },
            Sql::ToProgram(p) => Ok(sqlformat::to_program(&lines, p)),
            Sql::FromProgram => sqlformat::from_program(&lines),
            // These split the lines into columns: ask at which character first.
            Sql::Rows | Sql::Insert => {
                let delim = sqltools::guess_delimiter(&lines);
                self.dialog = Some(Dialog::SqlRows { delim, table: (cmd == Sql::Insert).then(String::new), error: None, fresh: true });
                return;
            }
        };
        self.put_lines(l1, l2, new);
    }

    /// Convert to the other dialect of the pair; the result opens in a new tab.
    fn convert_script(&mut self, from: Dialect, lines: &[String]) {
        let to = match from {
            Dialect::TSql => Dialect::Postgres,
            Dialect::Postgres => Dialect::TSql,
            _ => return self.say("Conversion works between T-SQL and PostgreSQL: set the dialect in the status bar"),
        };
        let eol = self.tabs[self.active].view.editor.doc.meta.eol;
        let (script, todo) = match sqlconvert::convert(&lines.join(eol.as_str()), from, to) {
            Ok(r) => r,
            Err(why) => return self.say(why),
        };
        let sql = crate::core::highlight::LANGS.iter().position(|l| l.name == "SQL");
        self.new_untitled();
        let t = &mut self.tabs[self.active];
        t.view.editor.doc.meta.eol = eol;
        t.view.editor.insert(&script);
        t.view.editor.move_to(0, false);
        t.view.lang_manual = true;
        t.view.syntax.set_language(sql);
        t.dialect = Some(to);
        self.say(match todo {
            0 => format!("Converted to {}: check the result", to.name()),
            1 => format!("Converted to {}: 1 place is marked TODO", to.name()),
            n => format!("Converted to {}: {n} places are marked TODO", to.name()),
        });
    }

    /// The question before rows are split: delimiter, and the table name for a full statement.
    pub(super) fn sql_rows_dialog(&mut self, ctx: &egui::Context, mut delim: char, mut table: Option<String>, error: Option<String>, fresh: bool) {
        let d = self.dialect(self.active);
        let Some((l1, l2, lines)) = self.tool_lines() else {
            self.dialog = None;
            return;
        };
        let build = |delim: char, table: &Option<String>, lines: &[String]| match table {
            Some(name) => sqltools::insert_statement(lines, delim, name, d),
            None => sqltools::insert_rows(lines, delim, d),
        };
        // The preview uses the first rows only, so large selections stay quick.
        let sample: Vec<String> = lines.iter().take(4).cloned().collect();
        let (mut ok, mut cancel) = (false, false);
        let title = if table.is_some() { "INSERT Statement" } else { "Insert Rows" };
        egui::Window::new(title).collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
            if let Some(name) = &mut table {
                ui.label("The first line holds the column names.");
                ui.horizontal(|ui| {
                    ui.label("Table name:");
                    let r = ui.add(egui::TextEdit::singleline(name).desired_width(220.0));
                    if fresh {
                        r.request_focus();
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.label("Split columns at:");
                for (c, label) in DELIMITERS {
                    ui.radio_value(&mut delim, c, label);
                }
            });
            ui.separator();
            ui.label(format!("Preview ({}):", d.name()));
            let preview_name = table.as_ref().map(|n| if n.trim().is_empty() { "table".to_owned() } else { n.clone() });
            match build(delim, &preview_name, &sample) {
                Ok(p) => p.iter().take(4).for_each(|l| {
                    ui.monospace(l.chars().take(80).collect::<String>());
                }),
                Err(e) => {
                    ui.weak(e);
                }
            }
            if let Some(e) = &error {
                ui.colored_label(egui::Color32::from_rgb(220, 90, 90), e);
            }
            ui.horizontal(|ui| {
                let action = if table.is_some() { "Create INSERT" } else { "Insert Rows" };
                ok = ui.button(action).clicked() || ui.input(|i| i.key_pressed(Key::Enter));
                cancel = ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
            });
        });
        if cancel {
            self.dialog = None;
        } else if ok {
            match build(delim, &table, &lines) {
                Ok(new) => {
                    self.dialog = None;
                    self.put_lines(l1, l2, Ok(new));
                }
                Err(e) => self.dialog = Some(Dialog::SqlRows { delim, table, error: Some(e), fresh: false }),
            }
        } else {
            self.dialog = Some(Dialog::SqlRows { delim, table, error, fresh: false });
        }
        if self.dialog.is_none() {
            if let Some(t) = self.tabs.get_mut(self.active) {
                t.view.want_focus = true;
            }
        }
    }

    /// Underline the lint findings of the active SQL tab; what is never closed also goes to the info
    /// bar. `false` for other tabs.
    pub(super) fn refresh_sql_check(&mut self, ctx: &egui::Context) -> bool {
        const LIMIT: usize = 1_000_000;
        const MARKS: usize = 300;
        let sql = self.active_is_sql();
        let Some(t) = self.tabs.get_mut(self.active) else { return false };
        if !sql {
            if t.sql_rev.take().is_some() {
                t.sql_error = None;
                t.view.diagnostics.clear();
                t.view.diag_note.clear();
            }
            return false;
        }
        let rev = t.view.editor.revision();
        if t.sql_rev == Some(rev) || t.loading.is_some() {
            return true;
        }
        let pause = Duration::from_millis(250);
        if t.sql_rev.is_some() && t.last_change.elapsed() < pause {
            ctx.request_repaint_after(pause - t.last_change.elapsed());
            return true;
        }
        t.lint = None;
        t.sql_rev = Some(rev);
        t.sql_error = None;
        t.view.diagnostics.clear();
        t.view.diag_note.clear();
        if t.view.editor.len() <= LIMIT {
            let found = sqlformat::lint(&t.view.editor.text());
            let ed = &t.view.editor;
            let row = |line: usize| (line - 1).min(ed.line_count() - 1);
            let broken = |what: &str| what.contains("never closed") || what.contains("without an opening");
            t.sql_error = found.iter().find(|f| broken(&f.1)).map(|(line, what)| (ed.line_start(row(*line)), format!("Line {line}: {what}")));
            t.view.diagnostics = found
                .iter()
                .take(MARKS)
                .map(|(line, what)| {
                    let row = row(*line);
                    ViewDiag { line: row, c0: 0, c1: (ed.line_end(row) - ed.line_start(row)).max(1), sev: u8::from(!broken(what)) }
                })
                .collect();
            t.view.diag_note = found.first().map_or_else(String::new, |f| f.1.clone());
        }
        ctx.request_repaint();
        true
    }

    pub(super) fn sql_enabled(&self, cmd: Sql) -> bool {
        let m = self.menu_state();
        match cmd {
            Sql::Outline => true,
            Sql::Lint | Sql::Overview | Sql::CopyLine => m.doc && !m.column,
            _ => self.tools_ok(),
        }
    }

    pub(super) fn sql_menu(&mut self, ui: &mut egui::Ui) {
        let chosen = panel::grouped_menu(ui, SQL_COMMANDS, SQL_MENU, &|c| self.sql_enabled(c));
        ui.label(egui::RichText::new("Selected lines, or all lines if nothing is selected").weak().small());
        if let Some(cmd) = chosen {
            ui.close_menu();
            let ctx = ui.ctx().clone();
            self.sql_action(cmd, &ctx);
        }
    }

    /// The "Clean Up Text" submenu (all file types).
    pub(super) fn clean_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(260.0);
        let mut chosen = None;
        for (op, label) in CLEAN_COMMANDS {
            if ui.button(*label).clicked() {
                chosen = Some(*op);
            }
        }
        if let Some(op) = chosen {
            ui.close_menu();
            let ctx = ui.ctx().clone();
            self.clean_action(op, &ctx);
        }
    }

    /// The bar under the menu for SQL documents.
    pub(super) fn sql_bar(&mut self, ctx: &egui::Context) {
        if !self.active_is_sql() {
            return;
        }
        let mut sql = None;
        let states: Vec<bool> = SQL_COMMANDS.iter().map(|c| self.sql_enabled(c.0)).collect();
        let on = |c: Sql| SQL_COMMANDS.iter().position(|t| t.0 == c).is_some_and(|i| states[i]);
        egui::TopBottomPanel::top("sql_bar").frame(super::markdown::bar_panel_frame(ctx)).show(ctx, |ui| {
            egui::ScrollArea::horizontal().id_salt("sql_scroll").show(ui, |ui| {
                ui.horizontal(|ui| {
                    super::markdown::bar_style(ui);
                    sql = panel::bar_groups(ui, SQL_COMMANDS, SQL_BAR, &on);
                });
            });
        });
        if let Some(cmd) = sql {
            self.sql_action(cmd, ctx);
        }
    }

    /// The dialect switch in the status bar (SQL tabs only).
    pub(super) fn dialect_switch(&mut self, ui: &mut egui::Ui, a: usize) {
        let current = self.dialect(a);
        let mut chosen = None;
        ui.menu_button(current.name(), |ui| {
            for d in sqltools::DIALECTS {
                if ui.selectable_label(d == current, d.name()).clicked() {
                    chosen = Some(d);
                    ui.close_menu();
                }
            }
        })
        .response
        .on_hover_text("SQL dialect of this tab");
        if let Some(d) = chosen {
            self.tabs[a].dialect = Some(d);
        }
    }
}
