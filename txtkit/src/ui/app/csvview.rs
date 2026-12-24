//! CSV and TSV tools: one table drives the CSV menu, the action bar and the command palette.
//! Most commands ask in a dialog (delimiter, columns, ...) with a preview of the first lines;
//! the work itself is done by `crate::core::csvtools`, `csvjson` and `xlsx`.

use super::*;
use crate::core::csvjson::{self, Arrays};
use crate::core::csvmore;
use crate::core::settings::CsvPrefs;
use crate::core::csvtools::{self, Format, Order, Quote, Test, DELIMS, QUOTES, TESTS};
use crate::core::sqltools::{Dialect, DIALECTS};
use crate::core::xlsx;
use crate::ui::editor_view::ViewDiag;

/// The language name CSV and TSV files get.
pub const LANGUAGE: &str = "CSV / TSV";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Csv {
    Grid,
    Convert,
    Trim,
    Quotes,
    Columns,
    Sort,
    Filter,
    Align,
    Check,
    Lint,
    Sql,
    ToJson,
    FromJson,
    ExcelOut,
    ExcelIn,
    Overview,
    Duplicates,
    Split,
    Merge,
    Compare,
}

/// Command, menu label, action bar text.
pub const CSV_COMMANDS: &[(Csv, &str, &str)] = &[
    (Csv::Grid, "Grid or Text View", "Grid"),
    (Csv::Convert, "Change Delimiter and Quote\u{2026}", "Delimiter"),
    (Csv::Trim, "Trim Columns\u{2026}", "Trim"),
    (Csv::Quotes, "Quote Columns On or Off\u{2026}", "Quotes"),
    (Csv::Columns, "Move and Remove Columns\u{2026}", "Columns"),
    (Csv::Sort, "Sort Rows by Column\u{2026}", "Sort"),
    (Csv::Filter, "Keep or Remove Rows\u{2026}", "Filter"),
    (Csv::Align, "Align Columns\u{2026}", "Align"),
    (Csv::Check, "Check Fields per Line", "Check"),
    (Csv::Lint, "Lint: Find Risky Values (New Tab)", "Lint"),
    (Csv::Sql, "Create SQL INSERT/UPDATE (New Tab)\u{2026}", "To SQL"),
    (Csv::ToJson, "Create JSON (New Tab)\u{2026}", "To JSON"),
    (Csv::FromJson, "From JSON Array (New Tab)\u{2026}", "From JSON"),
    (Csv::ExcelOut, "Export to Excel File\u{2026}", "To Excel"),
    (Csv::ExcelIn, "Import Spreadsheet (New Tab)\u{2026}", "From Excel"),
    (Csv::Overview, "Overview (New Tab)", "Overview"),
    (Csv::Duplicates, "Find or Remove Duplicate Rows\u{2026}", "Duplicates"),
    (Csv::Split, "Split Column\u{2026}", "Split"),
    (Csv::Merge, "Merge Columns\u{2026}", "Merge"),
    (Csv::Compare, "Compare with Another Tab\u{2026}", "Compare"),
];

/// The menu: direct entries and submenus.
pub const CSV_MENU: &[panel::Group<Csv>] = &[
    ("", &[Csv::Grid, Csv::Check, Csv::Lint, Csv::Convert, Csv::Overview, Csv::Compare]),
    ("Columns", &[Csv::Trim, Csv::Quotes, Csv::Columns, Csv::Align, Csv::Split, Csv::Merge]),
    ("Rows", &[Csv::Sort, Csv::Filter, Csv::Duplicates]),
    ("Convert", &[Csv::Sql, Csv::ToJson, Csv::ExcelOut, Csv::ExcelIn]),
];

/// The bar in text mode: the main commands only.
pub const CSV_BAR: &[&[Csv]] = &[&[Csv::Check, Csv::Convert], &[Csv::Sort, Csv::Filter, Csv::Align]];

/// What a command makes of the text.
#[derive(Debug)]
pub(super) enum Output {
    /// Replaces the selection, else the whole document.
    Replace(String),
    /// Opens in a new tab of the given language.
    New(String, &'static str),
    File(Vec<u8>),
}

/// The state of a dialog; a snapshot of the text it works on is taken when it opens.
pub(super) struct State {
    kind: Csv,
    text: String,
    /// Format of the text, and the format to write.
    from: Format,
    to: Format,
    names: Vec<String>,
    names_for: Option<Format>,
    on: Vec<bool>,
    order: Vec<usize>,
    quotes: Vec<Quote>,
    inside: bool,
    table: String,
    update: bool,
    dialect: Dialect,
    /// Sort, filter and align settings.
    col: usize,
    any_col: bool,
    number: bool,
    desc: bool,
    header: bool,
    test: Test,
    needle: String,
    ignore_case: bool,
    keep: bool,
    right_numbers: bool,
    flatten: bool,
    arrays: u8,
    sep: String,
    unflatten: bool,
    split: bool,
    sheet: String,
    bold: bool,
    /// Duplicate rows: take them out, or only list them.
    remove: bool,
    book: Vec<u8>,
    sheets: Vec<String>,
    sheet_at: usize,
    file_name: String,
    error: Option<String>,
    /// The preview and the settings it was made for.
    preview: (String, Vec<String>),
    /// First frame of the dialog: the focus moves into it.
    fresh: bool,
}

impl State {
    /// Converts to or from another format (help topic "convert").
    pub(super) fn is_conversion(&self) -> bool {
        matches!(self.kind, Csv::Sql | Csv::ToJson | Csv::FromJson | Csv::ExcelOut | Csv::ExcelIn)
    }

    fn new(kind: Csv, text: String, dialect: Dialect, file_name: String) -> State {
        let from = csvtools::detect(&text);
        State {
            kind,
            text,
            from,
            to: if kind == Csv::Convert { Format { delim: if from.delim == ';' { ',' } else { ';' }, quote: from.quote } } else { Format::default() },
            names: Vec::new(),
            names_for: None,
            on: Vec::new(),
            order: Vec::new(),
            quotes: Vec::new(),
            inside: false,
            table: "table_name".into(),
            update: false,
            dialect,
            col: 0,
            any_col: false,
            number: false,
            desc: false,
            header: true,
            test: Test::Contains,
            needle: String::new(),
            ignore_case: true,
            keep: true,
            right_numbers: true,
            flatten: true,
            arrays: 0,
            sep: "|".into(),
            unflatten: true,
            split: false,
            sheet: "Sheet1".into(),
            remove: false,
            bold: true,
            book: Vec::new(),
            sheets: Vec::new(),
            sheet_at: 0,
            file_name,
            error: None,
            preview: Default::default(),
            fresh: true,
        }
    }

    /// Take over the choices kept from the last use.
    fn load(&mut self, p: &CsvPrefs) {
        let write = Format { delim: p.delim, quote: p.quote };
        if self.kind != Csv::Convert || write != self.from {
            self.to = write;
        }
        (self.header, self.ignore_case, self.right_numbers, self.number, self.desc, self.inside) = (p.header, p.ignore_case, p.right_numbers, p.number_sort, p.descending, p.inside);
        (self.flatten, self.unflatten, self.split, self.arrays, self.sep, self.bold) = (p.flatten, p.unflatten, p.split, p.arrays, p.separator.clone(), p.bold);
    }

    /// The choices to keep: only those of the dialog's own kind change, the rest stay as they were.
    fn keep(&self, mut p: CsvPrefs) -> CsvPrefs {
        match self.kind {
            Csv::Convert | Csv::ExcelIn => (p.delim, p.quote) = (self.to.delim, self.to.quote),
            Csv::FromJson => {
                (p.delim, p.quote) = (self.to.delim, self.to.quote);
                (p.flatten, p.arrays) = (self.flatten, self.arrays);
                if !self.sep.is_empty() {
                    p.separator = self.sep.clone();
                }
            }
            Csv::Trim => p.inside = self.inside,
            Csv::Sort => (p.header, p.number_sort, p.descending) = (self.header, self.number, self.desc),
            Csv::Filter => (p.header, p.ignore_case) = (self.header, self.ignore_case),
            Csv::Align => p.right_numbers = self.right_numbers,
            Csv::ToJson => {
                (p.unflatten, p.split) = (self.unflatten, self.split);
                if !self.sep.is_empty() {
                    p.separator = self.sep.clone();
                }
            }
            Csv::ExcelOut => p.bold = self.bold,
            Csv::Quotes | Csv::Columns | Csv::Sql | Csv::Check | Csv::Lint | Csv::Grid | Csv::Overview | Csv::Duplicates | Csv::Split | Csv::Merge | Csv::Compare => {}
        }
        p
    }

    /// Column names for the current read format; resets the per-column choices when it changes.
    fn refresh_names(&mut self) {
        if self.names_for == Some(self.from) {
            return;
        }
        self.names_for = Some(self.from);
        let head: String = self.text.lines().next().unwrap_or("").to_owned();
        self.names = csvtools::parse(&head, self.from).map(|t| csvtools::names(&t, true)).unwrap_or_default();
        let n = self.names.len();
        self.on = vec![self.kind == Csv::Columns; n];
        if self.kind == Csv::Duplicates {
            self.on = vec![true; n];
        }
        if matches!(self.kind, Csv::Trim) {
            self.on = vec![true; n];
        }
        if self.kind == Csv::Sql {
            self.on = vec![false; n];
            if let Some(first) = self.on.first_mut() {
                *first = true;
            }
        }
        if self.kind == Csv::Columns {
            self.on = vec![true; n];
        }
        self.order = (0..n).collect();
        self.quotes = vec![Quote::Keep; n];
    }

    /// The format of the preview lines, when they are CSV text that can be coloured by column.
    fn preview_format(&self) -> Option<Format> {
        match self.kind {
            Csv::Sql | Csv::ToJson | Csv::ExcelOut | Csv::Check | Csv::Lint | Csv::Grid | Csv::Overview | Csv::Duplicates | Csv::Compare => None,
            Csv::Convert | Csv::FromJson | Csv::ExcelIn => Some(self.to),
            _ => Some(self.from),
        }
    }

    fn reads(&self) -> bool {
        !matches!(self.kind, Csv::FromJson | Csv::ExcelIn)
    }

    /// The first lines of the result, made again only when a setting changed.
    fn preview(&mut self) -> &[String] {
        let key = format!("{:?}{}", ((self.from, self.to, &self.on, &self.order, &self.quotes, self.inside), (&self.table, self.update, self.dialect), (self.flatten, self.arrays, &self.sep, self.unflatten, self.split, self.sheet_at), (self.col, self.any_col, self.number, self.desc, self.header, self.test, &self.needle, self.ignore_case, self.keep, self.right_numbers)), self.remove);
        if self.preview.0 != key {
            let whole = matches!(self.kind, Csv::ToJson | Csv::FromJson | Csv::ExcelIn);
            let result = if whole && self.text.len() > 200_000 && self.kind != Csv::ExcelIn {
                Err("The text is too large for a preview".to_owned())
            } else {
                let sample = if whole { self.text.clone() } else { first_lines(&self.text, 5) };
                self.run(&sample)
            };
            let lines = match result {
                Ok((Output::Replace(t) | Output::New(t, _), _)) => t.lines().take(5).map(|l| l.chars().take(400).collect()).collect(),
                Ok(_) => Vec::new(),
                Err(e) => vec![e],
            };
            self.preview = (key, lines);
        }
        &self.preview.1
    }

    /// Run the command on `text` (the snapshot, or a sample of it for the preview).
    pub(super) fn run(&self, text: &str) -> Result<(Output, String), String> {
        let table = |text: &str| csvtools::parse(text, self.from).map_err(|e| format!("Line {}: {}", e.line, e.what));
        let lines = |v: Vec<String>| v.join("\n");
        Ok(match self.kind {
            Csv::Convert => (Output::Replace(csvtools::convert(text, self.from, self.to).map_err(|e| format!("Line {}: {}", e.line, e.what))?), "Format changed".into()),
            Csv::Trim => {
                let mut t = table(text)?;
                let n = csvtools::trim(&mut t, &self.on, self.inside);
                (Output::Replace(csvtools::write(&t, self.from)), format!("{n} fields trimmed"))
            }
            Csv::Quotes => (Output::Replace(csvtools::write_with(&table(text)?, self.from, &self.quotes)), "Quotes changed".into()),
            Csv::Columns => {
                let order: Vec<usize> = self.order.iter().copied().filter(|&i| self.on.get(i).copied().unwrap_or(false)).collect();
                if order.is_empty() {
                    return Err("Keep at least one column".into());
                }
                (Output::Replace(csvtools::write(&csvtools::arrange(&table(text)?, &order)?, self.from)), "Columns arranged".into())
            }
            Csv::Sort => {
                let mut t = table(text)?;
                let order = if self.number { Order::Number } else { Order::Text };
                csvtools::sort_rows(&mut t, self.col, order, self.desc, self.header);
                (Output::Replace(csvtools::write(&t, self.from)), "Rows sorted".into())
            }
            Csv::Filter => {
                let mut t = table(text)?;
                let col = (!self.any_col).then_some(self.col);
                let n = csvtools::filter_rows(&mut t, col, self.test, &self.needle, self.ignore_case, self.keep, self.header);
                if t.rows.is_empty() && n > 0 && !self.header {
                    return Err("No row would be left".into());
                }
                (Output::Replace(csvtools::write(&t, self.from)), format!("{n} rows removed"))
            }
            Csv::Align => (Output::Replace(csvtools::align(&table(text)?, self.from, self.right_numbers)), "Columns aligned".into()),
            Csv::Sql => {
                let t = table(text)?;
                let out = if self.update { csvtools::sql_update(&t, &self.table, &self.on, self.dialect)? } else { csvtools::sql_insert(&t, &self.table, self.dialect)? };
                let n = out.len();
                (Output::New(lines(out), "SQL"), format!("{n} lines"))
            }
            Csv::ToJson => {
                let o = csvjson::ToJson { unflatten: self.unflatten, split: self.split.then(|| self.sep.clone()) };
                (Output::New(csvjson::to_json(&table(text)?, &o)?, "JSON"), "JSON made".into())
            }
            Csv::FromJson => {
                let arrays = match self.arrays {
                    1 if !self.sep.is_empty() => Arrays::Join(self.sep.clone()),
                    1 => return Err("Enter the text that separates the values".into()),
                    2 => Arrays::Rows,
                    _ => Arrays::Json,
                };
                let t = csvjson::to_table(text, &csvjson::ToCsv { flatten: self.flatten, arrays }, self.to)?;
                let n = t.rows.len() - 1;
                (Output::New(csvtools::write(&t, self.to), LANGUAGE), format!("{n} records"))
            }
            Csv::ExcelOut => (Output::File(xlsx::write(&table(text)?, &self.sheet, self.bold)?), "Excel file written".into()),
            Csv::ExcelIn => {
                let rows = xlsx::read_sheet(&self.book, self.sheet_at)?;
                let n = rows.len();
                (Output::New(csvtools::write(&xlsx::sheet_to_table(&rows), self.to), LANGUAGE), format!("{n} rows"))
            }
            Csv::Duplicates => {
                let mut t = table(text)?;
                if !self.on.iter().any(|&c| c) {
                    return Err("Choose at least one column".into());
                }
                if self.remove {
                    let n = csvmore::remove_duplicates(&mut t, &self.on, self.header);
                    (Output::Replace(csvtools::write(&t, self.from)), format!("{n} duplicate rows removed"))
                } else {
                    let found = csvmore::duplicates(&t, &self.on, self.header);
                    let n = found.len();
                    let list: Vec<String> = found.iter().map(|&(i, first)| format!("Line {}: repeats line {}", t.lines[i], t.lines[first])).collect();
                    let report = format!("CSV duplicates: {n} row(s) repeat an earlier one\n\n{}", lines(list));
                    (Output::New(report, "Plain Text"), format!("{n} duplicate rows"))
                }
            }
            Csv::Split => {
                let mut t = table(text)?;
                let n = csvmore::split_column(&mut t, self.col, &self.sep, self.header)?;
                (Output::Replace(csvtools::write(&t, self.from)), format!("Split into {n} columns"))
            }
            Csv::Merge => {
                let mut t = table(text)?;
                let n = csvmore::merge_columns(&mut t, &self.on, &self.sep, self.header)?;
                (Output::Replace(csvtools::write(&t, self.from)), format!("{n} columns merged"))
            }
            Csv::Check | Csv::Lint | Csv::Grid | Csv::Overview | Csv::Compare => return Err("Nothing to run".into()),
        })
    }
}

fn first_lines(text: &str, n: usize) -> String {
    text.lines().take(n).collect::<Vec<_>>().join("\n")
}

/// Delimiter and quote character as radio buttons.
fn format_choice(ui: &mut egui::Ui, label: &str, f: &mut Format) {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        for (c, name) in DELIMS {
            ui.radio_value(&mut f.delim, c, name);
        }
        ui.separator();
        for (c, name) in QUOTES {
            ui.radio_value(&mut f.quote, c, name);
        }
    });
}

/// One preview line, every column in its own colour (as in the editor).
fn coloured(ui: &egui::Ui, line: &str, f: Format, palette: &[egui::Color32; 15]) -> egui::text::LayoutJob {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let plain = ui.visuals().text_color();
    let mut at: Vec<usize> = line.char_indices().map(|(b, _)| b).collect();
    at.push(line.len());
    let mut job = egui::text::LayoutJob { text: line.to_owned(), ..Default::default() };
    let mut pos = 0;
    let mut section = |a: usize, b: usize, colour: egui::Color32| {
        if b > a {
            job.sections.push(egui::text::LayoutSection { leading_space: 0.0, byte_range: a..b, format: egui::TextFormat { font_id: font.clone(), color: colour, ..Default::default() } });
        }
    };
    for sp in csvtools::color_spans(line, f) {
        let (a, b) = (at[sp.start.min(at.len() - 1)].max(pos), at[sp.end.min(at.len() - 1)].max(pos));
        section(pos, a, plain);
        section(a, b, if sp.cat == crate::core::highlight::Cat::Plain { plain } else { palette[sp.cat.index()] });
        pos = b;
    }
    section(pos, line.len(), plain);
    job.wrap.max_width = f32::INFINITY;
    job
}

/// A drop-down with the column names.
fn column_choice(ui: &mut egui::Ui, label: &str, names: &[String], col: &mut usize) {
    ui.horizontal(|ui| {
        if !label.is_empty() {
            ui.label(label);
        }
        *col = (*col).min(names.len().saturating_sub(1));
        egui::ComboBox::from_id_salt(("csvcol", label)).selected_text(names.get(*col).cloned().unwrap_or_default()).show_ui(ui, |ui| {
            for (i, n) in names.iter().enumerate() {
                ui.selectable_value(col, i, n);
            }
        });
    });
}

fn all_none(ui: &mut egui::Ui, on: &mut [bool]) {
    ui.horizontal(|ui| {
        if ui.small_button("All").clicked() {
            on.fill(true);
        }
        if ui.small_button("None").clicked() {
            on.fill(false);
        }
    });
}

fn quote_label(q: Quote) -> &'static str {
    match q {
        Quote::Keep => "As it is",
        Quote::Always => "Quoted",
        Quote::Needed => "Not quoted",
    }
}

fn dialog_title(k: Csv) -> &'static str {
    match k {
        Csv::Convert => "Change Delimiter and Quote Character",
        Csv::Trim => "Trim Columns",
        Csv::Quotes => "Quote Columns On or Off",
        Csv::Columns => "Move and Remove Columns",
        Csv::Sort => "Sort Rows",
        Csv::Filter => "Keep or Remove Rows",
        Csv::Align => "Align Columns",
        Csv::Sql => "CSV to SQL",
        Csv::ToJson => "CSV to JSON",
        Csv::FromJson => "JSON to CSV",
        Csv::ExcelOut => "Export to Excel",
        Csv::ExcelIn => "Import Spreadsheet",
        Csv::Check => "Check",
        Csv::Lint => "Lint",
        Csv::Grid => "Grid",
        Csv::Overview => "Overview",
        Csv::Duplicates => "Duplicate Rows",
        Csv::Split => "Split Column",
        Csv::Merge => "Merge Columns",
        Csv::Compare => "Compare",
    }
}

impl App {
    pub(super) fn active_is_csv(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|t| t.view.syntax.language().is_some_and(|i| crate::core::highlight::LANGS[i].name == LANGUAGE))
    }

    /// Mark the lines of the active CSV tab whose number of fields differs from the first line;
    /// `false` for other tabs.
    pub(super) fn refresh_csv_check(&mut self, ctx: &egui::Context) -> bool {
        const LIMIT: usize = 2_000_000;
        const MARKS: usize = 300;
        let csv = self.active_is_csv();
        let Some(t) = self.tabs.get_mut(self.active) else { return false };
        if !csv {
            if t.csv_rev.take().is_some() {
                t.view.diagnostics.clear();
                t.view.diag_note.clear();
                t.csv_error = None;
            }
            return false;
        }
        let rev = t.view.editor.revision();
        if t.csv_rev == Some(rev) || t.loading.is_some() {
            return true;
        }
        let pause = Duration::from_millis(250);
        if t.csv_rev.is_some() && t.last_change.elapsed() < pause {
            ctx.request_repaint_after(pause - t.last_change.elapsed());
            return true;
        }
        t.lint = None;
        t.csv_rev = Some(rev);
        t.view.diagnostics.clear();
        t.view.diag_note.clear();
        t.csv_error = None;
        let ed = &t.view.editor;
        if ed.len() <= LIMIT {
            let text = ed.text();
            let f = csvtools::detect(&text);
            let mark = |line: usize, sev: u8| {
                let row = (line - 1).min(ed.line_count() - 1);
                ViewDiag { line: row, c0: 0, c1: (ed.line_end(row) - ed.line_start(row)).max(1), sev }
            };
            let (marks, note): (Vec<ViewDiag>, String) = match csvtools::odd_lines(&text, f) {
                Ok((first, odd)) => (odd.iter().take(MARKS).map(|&(l, _)| mark(l, 1)).collect(), format!("Not {first} fields like the first line")),
                Err(e) => (vec![mark(e.line, 0)], format!("Line {}: {}", e.line, e.what)),
            };
            t.csv_error = marks.first().map(|m| (ed.line_start(m.line), format!("Line {}: {note}", m.line + 1)));
            t.view.diagnostics = marks;
            t.view.diag_note = note;
        }
        ctx.request_repaint();
        true
    }

    /// Run a CSV command: the selection, else the whole document, is what it works on.
    pub(super) fn csv_action(&mut self, cmd: Csv, ctx: &egui::Context) {
        ctx.request_repaint();
        if cmd == Csv::ExcelOut && !self.active_is_csv() {
            return self.say("Export Spreadsheet works on CSV and TSV files");
        }
        if cmd == Csv::Grid {
            return self.toggle_grid();
        }
        if cmd == Csv::Compare {
            return self.start_json_compare(false);
        }
        if matches!(cmd, Csv::Convert | Csv::Trim | Csv::Quotes | Csv::Columns | Csv::Sort | Csv::Filter | Csv::Align | Csv::Duplicates | Csv::Split | Csv::Merge) && self.preview_mode(ctx) == "preview" {
            return self.say(crate::ui::keys("Switch to the source to edit (Ctrl+Shift+U)"));
        }
        // Importing a spreadsheet needs no text; every other command works on the selection or all.
        let text = match (cmd, self.selection_or_all_if(cmd != Csv::ExcelIn)) {
            (Csv::ExcelIn, _) => String::new(),
            (_, Some(t)) => t,
            _ => return,
        };
        let selected = self.tabs.get(self.active).is_some_and(|t| !t.view.editor.sel.is_empty());
        if cmd == Csv::Check {
            let f = csvtools::detect(&text);
            return match csvtools::check(&text, f) {
                None => self.say("Every line has the same number of fields"),
                Some((line, what)) => {
                    let at = self.tabs.get(self.active).map_or(0, |t| {
                        let e = &t.view.editor;
                        let base = if selected { e.selected_lines().0 } else { 0 };
                        e.line_start((base + line - 1).min(e.line_count() - 1))
                    });
                    self.go_to_char(at);
                    self.fail(format!("Line {line}: {what}"));
                }
            };
        }
        if cmd == Csv::Lint {
            let findings = csvtools::lint(&text, csvtools::detect(&text));
            if findings.is_empty() {
                return self.say("No problems or risks found");
            }
            let mut report = format!("CSV lint: {} finding(s)\n\n", findings.len());
            for (line, what) in &findings {
                report.push_str(&format!("Line {line}: {what}\n"));
            }
            return self.open_result(&report, "Plain Text");
        }
        if cmd == Csv::Overview {
            return match csvmore::profile(&text, csvtools::detect(&text)) {
                Ok(r) => self.open_result(&r, "Plain Text"),
                Err(why) => self.fail(why),
            };
        }
        if text.trim().is_empty() && cmd != Csv::ExcelIn {
            return self.say("There is no text to work on");
        }
        let file_name = self.tabs.get(self.active).map(Tab::name).unwrap_or_default();
        let mut st = State::new(cmd, text, self.dialect(self.active), file_name);
        st.load(&self.settings.csv);
        if cmd == Csv::ExcelIn {
            let mut d = rfd::FileDialog::new().set_title("Import Excel File").add_filter("Excel", &["xlsx", "xlsm"]);
            if let Some(dir) = self.tabs.get(self.active).and_then(|t| t.path.as_deref()).and_then(Path::parent) {
                d = d.set_directory(dir);
            }
            let Some(path) = d.pick_file() else { return };
            if let Err(why) = self.load_book(&mut st, &path) {
                return self.fail(why);
            }
        }
        self.dialog = Some(Dialog::Csv(Box::new(st)));
    }

    /// An array of objects as SQL: the rows become a table first, then the SQL dialog asks the rest.
    pub(super) fn json_to_sql(&mut self) {
        let Some(json) = self.selection_or_all() else { return };
        let f = Format::default();
        let csv = match csvjson::to_table(&json, &csvjson::ToCsv { flatten: true, arrays: Arrays::Json }, f) {
            Ok(t) => csvtools::write(&t, f),
            Err(why) => return self.say(why),
        };
        let name = self.tabs.get(self.active).map(Tab::name).unwrap_or_default();
        let mut st = State::new(Csv::Sql, csv, self.dialect(self.active), name);
        st.load(&self.settings.csv);
        self.dialog = Some(Dialog::Csv(Box::new(st)));
    }

    fn selection_or_all_if(&mut self, wanted: bool) -> Option<String> {
        if wanted { self.selection_or_all() } else { None }
    }

    /// Read a workbook into the dialog state.
    fn load_book(&mut self, st: &mut State, path: &Path) -> Result<(), String> {
        st.book = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        st.sheets = xlsx::sheets(&st.book)?;
        Ok(())
    }

    /// Apply the result of a command.
    fn csv_apply(&mut self, st: &State) -> Result<(), String> {
        let (out, note) = st.run(&st.text)?;
        match out {
            Output::Replace(new) => {
                let tail = if st.text.ends_with('\n') { "\n" } else { "" };
                let eol = self.tabs.get(self.active).map_or("\n", |t| t.view.editor.doc.meta.eol.as_str());
                let new = format!("{new}{tail}").replace('\n', eol);
                if new == st.text.replace("\r\n", "\n").replace('\n', eol) {
                    return Err("Nothing to change here".into());
                }
                if let Some(t) = self.tabs.get_mut(self.active) {
                    let e = &mut t.view.editor;
                    if e.sel.is_empty() {
                        e.select_range(0, e.len());
                    }
                    e.insert(&new);
                    t.view.follow_caret = true;
                    t.view.want_focus = true;
                }
            }
            Output::New(text, language) => self.open_result(&text, language),
            Output::File(bytes) => {
                let stem = st.file_name.rsplit_once('.').map_or(st.file_name.as_str(), |(s, _)| s);
                let mut d = rfd::FileDialog::new().set_title("Export to Excel").add_filter("Excel", &["xlsx"]).set_file_name(format!("{stem}.xlsx"));
                if let Some(dir) = self.tabs.get(self.active).and_then(|t| t.path.as_deref()).and_then(Path::parent) {
                    d = d.set_directory(dir);
                }
                let Some(path) = d.save_file() else { return Err(String::new()) };
                std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
                self.say(format!("Saved {}", path.display()));
                return Ok(());
            }
        }
        self.say(note);
        Ok(())
    }

    pub(super) fn csv_dialog(&mut self, ctx: &egui::Context, mut st: Box<State>) {
        st.refresh_names();
        let palette = self.view_colors.syntax;
        let (mut ok, mut cancel) = (false, false);
        let red = egui::Color32::from_rgb(220, 90, 90);
        egui::Window::new(dialog_title(st.kind)).collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
            ui.set_max_width(560.0);
            if st.reads() {
                ui.weak("Delimiter and quote character were detected from the first lines.");
                format_choice(ui, "Detected Format:", &mut st.from);
            }
            let n = st.names.len();
            match st.kind {
                Csv::Convert => {
                    format_choice(ui, "Convert to:", &mut st.to);
                }
                Csv::Trim => {
                    ui.label("Remove spaces, tabs and invisible characters at the start and end of the fields of:");
                    let st = &mut *st;
                    all_none(ui, &mut st.on);
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for (i, name) in st.names.iter().enumerate() {
                            ui.checkbox(&mut st.on[i], name);
                        }
                    });
                    ui.checkbox(&mut st.inside, "Also remove invisible characters inside the fields");
                }
                Csv::Quotes => {
                    ui.label("Surrounding quote characters of each column:");
                    let st = &mut *st;
                    ui.horizontal(|ui| {
                        if ui.small_button("All quoted").clicked() {
                            st.quotes.fill(Quote::Always);
                        }
                        if ui.small_button("Quotes off").clicked() {
                            st.quotes.fill(Quote::Needed);
                        }
                        if ui.small_button("As it is").clicked() {
                            st.quotes.fill(Quote::Keep);
                        }
                    });
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for (i, name) in st.names.iter().enumerate() {
                            ui.horizontal(|ui| {
                                egui::ComboBox::from_id_salt(("csvq", i)).width(110.0).selected_text(quote_label(st.quotes[i])).show_ui(ui, |ui| {
                                    for q in [Quote::Keep, Quote::Always, Quote::Needed] {
                                        ui.selectable_value(&mut st.quotes[i], q, quote_label(q));
                                    }
                                });
                                ui.label(name);
                            });
                        }
                    });
                    ui.weak("Not quoted: only where the text holds the delimiter, a quote or a line break.");
                }
                Csv::Columns => {
                    ui.label("Order of the columns; untick to remove a column:");
                    let st = &mut *st;
                    let mut swap = None;
                    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        for pos in 0..st.order.len() {
                            let col = st.order[pos];
                            ui.horizontal(|ui| {
                                ui.add_enabled_ui(pos > 0, |ui| {
                                    if ui.small_button("\u{25b2}").on_hover_text("Move up").clicked() {
                                        swap = Some((pos - 1, pos));
                                    }
                                });
                                ui.add_enabled_ui(pos + 1 < n, |ui| {
                                    if ui.small_button("\u{25bc}").on_hover_text("Move down").clicked() {
                                        swap = Some((pos, pos + 1));
                                    }
                                });
                                ui.checkbox(&mut st.on[col], &st.names[col]);
                            });
                        }
                    });
                    if let Some((a, b)) = swap {
                        st.order.swap(a, b);
                    }
                }
                Csv::Sort => {
                    let st = &mut *st;
                    column_choice(ui, "Column:", &st.names, &mut st.col);
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut st.number, false, "Text (A to Z, case ignored)");
                        ui.radio_value(&mut st.number, true, "Number");
                    });
                    ui.checkbox(&mut st.desc, "Descending");
                    ui.checkbox(&mut st.header, "First line is the header and stays on top");
                }
                Csv::Filter => {
                    let st = &mut *st;
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut st.keep, true, "Keep rows");
                        ui.radio_value(&mut st.keep, false, "Remove rows");
                    });
                    ui.horizontal(|ui| {
                        ui.label("where");
                        ui.add_enabled_ui(!st.any_col, |ui| {
                            let names = st.names.clone();
                            column_choice(ui, "", &names, &mut st.col);
                        });
                        ui.checkbox(&mut st.any_col, "any column");
                    });
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("csvtest").selected_text(TESTS.iter().find(|t| t.0 == st.test).map_or("", |t| t.1)).show_ui(ui, |ui| {
                            for (t, name) in TESTS {
                                ui.selectable_value(&mut st.test, t, name);
                            }
                        });
                        let r = ui.add_enabled(st.test != Test::Empty, egui::TextEdit::singleline(&mut st.needle).desired_width(220.0));
                        if st.fresh {
                            r.request_focus();
                        }
                    });
                    ui.checkbox(&mut st.ignore_case, "Ignore case");
                    ui.checkbox(&mut st.header, "First line is the header and always stays");
                }
                Csv::Align => {
                    ui.checkbox(&mut st.right_numbers, "Numbers line up on the right");
                    ui.weak("Pads the fields with spaces. Trim Columns takes the spaces away again.");
                }
                Csv::Sql => {
                    let st = &mut *st;
                    ui.label("The first line names the columns.");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut st.update, false, "INSERT");
                        ui.radio_value(&mut st.update, true, "UPDATE");
                        ui.separator();
                        egui::ComboBox::from_id_salt("csvdialect").selected_text(st.dialect.name()).show_ui(ui, |ui| {
                            for d in DIALECTS {
                                ui.selectable_value(&mut st.dialect, d, d.name());
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Table name:");
                        let r = ui.add(egui::TextEdit::singleline(&mut st.table).desired_width(240.0));
                        if st.fresh {
                            r.request_focus();
                        }
                    });
                    if st.update {
                        ui.label("Key columns (WHERE); all others are set:");
                        egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                            for (i, name) in st.names.iter().enumerate() {
                                ui.checkbox(&mut st.on[i], name);
                            }
                        });
                    }
                    ui.weak("Empty fields and NULL become NULL; a column of plain numbers is written without quotes.");
                }
                Csv::ToJson => {
                    ui.checkbox(&mut st.unflatten, "Columns named a.b become nested objects");
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut st.split, "Fields that hold");
                        ui.add_enabled(st.split, egui::TextEdit::singleline(&mut st.sep).desired_width(50.0));
                        ui.label("become arrays (the whole column)");
                    });
                }
                Csv::FromJson => {
                    ui.checkbox(&mut st.flatten, "Nested objects become columns named outer.inner");
                    ui.label("Arrays inside an object:");
                    ui.radio_value(&mut st.arrays, 0, "JSON text in one field");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut st.arrays, 1, "All values in one field, separated by");
                        ui.add_enabled(st.arrays == 1, egui::TextEdit::singleline(&mut st.sep).desired_width(50.0));
                    });
                    ui.radio_value(&mut st.arrays, 2, "One line per element (the other fields repeat)");
                    format_choice(ui, "Write as:", &mut st.to);
                }
                Csv::ExcelOut => {
                    ui.horizontal(|ui| {
                        ui.label("Sheet name:");
                        let r = ui.add(egui::TextEdit::singleline(&mut st.sheet).desired_width(200.0));
                        if st.fresh {
                            r.request_focus();
                        }
                    });
                    ui.checkbox(&mut st.bold, "First line is the header (bold)");
                    ui.weak("Bare numbers become numbers; quoted fields and leading zeros stay text.");
                }
                Csv::ExcelIn => {
                    let st = &mut *st;
                    ui.horizontal(|ui| {
                        ui.label("Sheet:");
                        egui::ComboBox::from_id_salt("csvsheet").selected_text(st.sheets.get(st.sheet_at).cloned().unwrap_or_default()).show_ui(ui, |ui| {
                            for (i, name) in st.sheets.iter().enumerate() {
                                ui.selectable_value(&mut st.sheet_at, i, name);
                            }
                        });
                    });
                    format_choice(ui, "Write as:", &mut st.to);
                    ui.weak("Dates come as the serial numbers Excel stores; formulas as their last result.");
                }
                Csv::Duplicates => {
                    ui.label("Rows are the same when these columns are the same:");
                    let st = &mut *st;
                    all_none(ui, &mut st.on);
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for (i, name) in st.names.iter().enumerate() {
                            ui.checkbox(&mut st.on[i], name);
                        }
                    });
                    ui.radio_value(&mut st.remove, false, "List them in a new tab");
                    ui.radio_value(&mut st.remove, true, "Remove them (the first of each stays)");
                    ui.checkbox(&mut st.header, "First line is the header");
                }
                Csv::Split => {
                    let st = &mut *st;
                    column_choice(ui, "Column:", &st.names, &mut st.col);
                    ui.horizontal(|ui| {
                        ui.label("Split at the text:");
                        let r = ui.add(egui::TextEdit::singleline(&mut st.sep).desired_width(80.0));
                        if st.fresh {
                            r.request_focus();
                        }
                    });
                    ui.checkbox(&mut st.header, "First line is the header");
                }
                Csv::Merge => {
                    ui.label("Join these columns into the first of them:");
                    let st = &mut *st;
                    all_none(ui, &mut st.on);
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for (i, name) in st.names.iter().enumerate() {
                            ui.checkbox(&mut st.on[i], name);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Put between the values:");
                        ui.add(egui::TextEdit::singleline(&mut st.sep).desired_width(80.0));
                    });
                    ui.checkbox(&mut st.header, "First line is the header");
                }
                Csv::Check | Csv::Lint | Csv::Grid | Csv::Overview | Csv::Compare => {}
            }
            if st.kind != Csv::ExcelOut {
                ui.add_space(4.0);
                ui.label("Preview:");
                let colours = st.preview_format();
                let full = ui.available_width() - 14.0;
                egui::Frame::none().fill(ui.visuals().extreme_bg_color).stroke(ui.visuals().widgets.noninteractive.bg_stroke).rounding(4.0).inner_margin(egui::Margin::same(6.0)).show(ui, |ui| {
                    ui.set_min_width(full);
                    ui.style_mut().spacing.scroll = egui::style::ScrollStyle::solid();
                    egui::ScrollArea::horizontal().id_salt("csv_preview").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible).show(ui, |ui| {
                        for l in st.preview() {
                            match colours {
                                Some(f) => ui.add(egui::Label::new(coloured(ui, l, f, &palette)).wrap_mode(egui::TextWrapMode::Extend)),
                                None => ui.add(egui::Label::new(egui::RichText::new(l.as_str()).monospace()).wrap_mode(egui::TextWrapMode::Extend)),
                            };
                        }
                    });
                });
                ui.add_space(8.0);
            }
            if let Some(e) = &st.error {
                ui.colored_label(red, e);
            }
            ui.horizontal(|ui| {
                let button = ui.button("OK");
                // Focus leaves the editor, so Enter confirms here and does not type a line break.
                if st.fresh && !matches!(st.kind, Csv::Sql | Csv::ExcelOut) {
                    button.request_focus();
                }
                ok = button.clicked() || ui.input(|i| i.key_pressed(Key::Enter));
                cancel = ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
            });
        });
        st.fresh = false;
        if cancel {
            if let Some(t) = self.tabs.get_mut(self.active) {
                t.view.want_focus = true;
            }
            return;
        }
        if ok {
            match self.csv_apply(&st) {
                Ok(()) => {
                    self.settings.csv = st.keep(self.settings.csv.clone());
                    if let Some(t) = self.tabs.get_mut(self.active) {
                        t.view.want_focus = true;
                    }
                    return;
                }
                Err(why) if why.is_empty() => {}
                Err(why) => st.error = Some(why),
            }
        }
        self.dialog = Some(Dialog::Csv(st));
    }

    pub(super) fn csv_enabled(&self, cmd: Csv) -> bool {
        let m = self.menu_state();
        match cmd {
            Csv::Grid | Csv::ExcelIn => true,
            Csv::Compare => m.tabs > 1 && m.doc && !m.column,
            _ => self.tools_ok(),
        }
    }

    pub(super) fn csv_menu(&mut self, ui: &mut egui::Ui) {
        let chosen = panel::grouped_menu(ui, CSV_COMMANDS, CSV_MENU, &|c| self.csv_enabled(c));
        ui.label(egui::RichText::new("Selection, or everything if nothing is selected").weak().small());
        if let Some(cmd) = chosen {
            ui.close_menu();
            let ctx = ui.ctx().clone();
            self.csv_action(cmd, &ctx);
        }
    }

    /// The bar under the menu for CSV and TSV documents.
    pub(super) fn csv_bar(&mut self, ctx: &egui::Context) {
        if !self.active_is_csv() {
            return;
        }
        let mut chosen = None;
        let states: Vec<bool> = CSV_COMMANDS.iter().map(|c| self.csv_enabled(c.0)).collect();
        let on = |c: Csv| CSV_COMMANDS.iter().position(|t| t.0 == c).is_some_and(|i| states[i]);
        egui::TopBottomPanel::top("csv_bar").frame(super::markdown::bar_panel_frame(ctx)).show(ctx, |ui| {
            egui::ScrollArea::horizontal().id_salt("csv_scroll").show(ui, |ui| {
                ui.horizontal(|ui| {
                    super::markdown::bar_style(ui);
                    self.grid_switch(ui);
                    if self.grid_is_on() {
                        self.grid_commands(ui);
                        return;
                    }
                    chosen = panel::bar_groups(ui, CSV_COMMANDS, CSV_BAR, &on);
                });
            });
        });
        if let Some(cmd) = chosen {
            self.csv_action(cmd, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(kind: Csv, text: &str) -> State {
        let mut st = State::new(kind, text.to_owned(), Dialect::TSql, "a.csv".into());
        st.refresh_names();
        st
    }

    fn replaced(st: &State, text: &str) -> String {
        match st.run(text).unwrap().0 {
            Output::Replace(t) | Output::New(t, _) => t,
            Output::File(_) => panic!("a file"),
        }
    }

    #[test]
    fn columns_move_and_go() {
        let mut st = state(Csv::Columns, "a,b,c\n1,2,3");
        st.order = vec![2, 0, 1];
        st.on[1] = false;
        assert_eq!(replaced(&st, &st.text), "c,a\n3,1");
        st.on.fill(false);
        assert!(st.run("a").is_err());
    }

    #[test]
    fn sort_filter_and_align_work_on_the_chosen_column() {
        let mut st = state(Csv::Sort, "n,v\nb,2\na,10");
        st.col = 1;
        st.number = true;
        st.desc = true;
        assert_eq!(replaced(&st, &st.text), "n,v\na,10\nb,2");
        let mut st = state(Csv::Filter, "n,v\nb,2\na,10");
        st.col = 0;
        st.needle = "A".into();
        assert_eq!(replaced(&st, &st.text), "n,v\na,10");
        st.keep = false;
        assert_eq!(replaced(&st, &st.text), "n,v\nb,2");
        let st = state(Csv::Align, "n,v\nbb,2\na,10");
        assert_eq!(replaced(&st, &st.text), "n ,v\nbb, 2\na ,10");
    }

    #[test]
    fn quotes_on_and_off_per_column() {
        let mut st = state(Csv::Quotes, "a,b\n\"1\",x");
        st.quotes = vec![Quote::Needed, Quote::Always];
        assert_eq!(replaced(&st, &st.text), "a,\"b\"\n1,\"x\"");
    }

    #[test]
    fn trim_respects_the_chosen_columns() {
        let mut st = state(Csv::Trim, " a , b \n x , y ");
        st.on = vec![true, false];
        assert_eq!(replaced(&st, &st.text), "a, b \nx, y ");
    }

    #[test]
    fn sql_update_uses_the_key_columns() {
        let mut st = state(Csv::Sql, "id,name\n1,Ann");
        st.update = true;
        st.table = "people".into();
        assert_eq!(replaced(&st, &st.text), "UPDATE people SET name = 'Ann' WHERE id = 1;");
        st.on = vec![false, false];
        assert!(st.run(&st.text).unwrap_err().contains("key"));
    }

    #[test]
    fn json_with_arrays_as_rows_and_back() {
        let mut st = state(Csv::FromJson, "");
        st.arrays = 2;
        let csv = replaced(&st, r#"[{"id":1,"t":["a","b"]}]"#);
        assert_eq!(csv, "id,t\n1,a\n1,b");
        st.arrays = 1;
        st.sep = ";".into();
        assert_eq!(replaced(&st, r#"[{"id":1,"t":["a","b"]}]"#), "id,t\n1,a;b");
        let mut st = state(Csv::ToJson, "id,t\n1,a;b");
        st.split = true;
        st.sep = ";".into();
        assert_eq!(crate::core::jsontools::minify(&replaced(&st, &st.text)).unwrap(), r#"[{"id":1,"t":["a","b"]}]"#);
    }

    #[test]
    fn excel_export_and_import_keep_the_format() {
        let st = state(Csv::ExcelOut, "id;name\n1;\"007\"");
        let Output::File(bytes) = st.run(&st.text).unwrap().0 else { panic!("no file") };
        let mut back = state(Csv::ExcelIn, "");
        back.book = bytes;
        back.sheets = xlsx::sheets(&back.book).unwrap();
        back.to = Format { delim: '\t', quote: '\'' };
        assert_eq!(replaced(&back, ""), "id\tname\n1\t'007'");
    }
}
