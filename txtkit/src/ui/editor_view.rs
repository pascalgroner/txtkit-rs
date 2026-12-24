//! Editable text view on top of [`Editor`]: virtualized painting, caret, mouse and
//! keyboard input, clipboard and IME events. All editing logic lives in the headless
//! `core::editor`; this file only translates egui events into calls and draws.

use eframe::egui::{self, text::CCursor, Color32, Event, EventFilter, FontId, Key, Pos2, Rect, Sense, Vec2};

use crate::core::{editor::Editor, eol};

const TAB_WIDTH: usize = 4;
/// Editor font size at 100 % zoom, in points.
const BASE_FONT_SIZE: f32 = 14.0;
pub struct EditorView {
    pub editor: Editor,
    /// IME composition text currently shown at the caret (not yet part of the document).
    preedit: String,
    /// Scroll the caret into view after the next input.
    pub follow_caret: bool,
    /// Line at the top of the window, as of the last frame.
    pub top_line: usize,
    /// Bring this line to the top at the next frame.
    pub scroll_line: Option<usize>,
    /// Take keyboard focus on the next frame (tab switch, new tab).
    pub want_focus: bool,
    /// Widest line seen so far, in points (grows as lines scroll into view).
    content_width: f32,
    /// Text zoom in percent (100 = 14 pt editor font); set by the app shell before `show`.
    pub zoom_pct: u32,
    shown_zoom: u32,
    /// Matches of the open Find panel, painted behind the text.
    pub highlighter: Option<crate::core::search::Compiled>,
    /// Show the line-number gutter.
    pub line_numbers: bool,
    /// Text copied or cut in this frame, collected by the app for its clipboard history.
    pub copied: Vec<String>,
    /// Open Complete Word list: the candidates and the highlighted one.
    pub completion: Option<Completion>,
    /// Column edit mode: plain mouse drags make column selections.
    pub column_mode: bool,
    /// The document is Markdown: Enter/Tab continue and nest lists, Tab walks table cells (set by the app).
    pub markdown: bool,
    /// Markdown: typing a marker or pasting a URL over a selection wraps or links it (setting, set by the app).
    pub md_wrap_selection: bool,
    /// Lint findings drawn as squiggles (set by the app, Markdown documents only).
    pub diagnostics: Vec<ViewDiag>,
    /// Tooltip shown over a squiggle (the reason of a JSON error).
    pub diag_note: String,
    /// Syntax highlighting state; the language is set by the app (auto-detect or the Language menu).
    pub syntax: crate::core::highlight::Highlighter,
    /// The user picked the language by hand (no auto-detect).
    pub lang_manual: bool,
    /// Syntax highlighting switched on (setting).
    pub highlight: bool,
    /// Theme colours for syntax and search matches.
    pub colors: ViewColors,
    pub opts: ViewOptions,
    /// The mouse button went down in the bookmark margin and is still held.
    gutter_down: bool,
    /// Word wrap (setting). Off while column mode is on.
    pub wrap: bool,
    wrap_map: WrapMap,
    /// Columns per row while wrapping is active this frame; 0 = not wrapping.
    wrap_cols: usize,
    /// Caret column kept while moving up and down over wrapped rows: (caret position, column).
    wrap_sticky: Option<(usize, usize)>,
    /// Fold ranges of the current text (`fold::compute`), valid for `fold_rev`.
    fold_ends: Vec<u32>,
    fold_rev: u64,
    /// The row map is in use this frame (word wrap and/or collapsed folds).
    map_on: bool,
}

pub struct Completion {
    pub items: Vec<String>,
    pub selected: usize,
}

/// View switches the app pushes into every view each frame (from the settings).
#[derive(Clone, Copy)]
pub struct ViewOptions {
    pub whitespace: bool,
    pub eol: bool,
    pub current_line: bool,
    /// Column of the long-line marker; 0 = off.
    pub long_line: usize,
    pub occurrences: bool,
    pub indent_guides: bool,
    pub match_braces: bool,
    pub folding: bool,
}

impl Default for ViewOptions {
    fn default() -> Self {
        ViewOptions { whitespace: false, eol: false, current_line: false, long_line: 0, occurrences: true, indent_guides: true, match_braces: true, folding: true }
    }
}

/// Colours the app pushes into every view each frame (from the active theme).
#[derive(Clone, Copy)]
pub struct ViewColors {
    /// Syntax colours indexed by `Cat::index()`.
    pub syntax: [Color32; 15],
    /// Search match background.
    pub found: Color32,
    /// Highlight of the caret line, of other occurrences, and of guides (long-line marker, whitespace marks).
    pub current_line: Color32,
    pub occurrence: Color32,
    pub guide: Color32,
    pub accent: Color32,
    pub brace: Color32,
    pub indent_guide: Color32,
}

impl Default for ViewColors {
    fn default() -> Self {
        let t = crate::core::theme::Theme::light();
        ViewColors::from_theme(&t)
    }
}

impl ViewColors {
    pub fn from_theme(t: &crate::core::theme::Theme) -> Self {
        let c = |r: crate::core::theme::Rgb| Color32::from_rgb(r.0, r.1, r.2);
        let a = |r: crate::core::theme::Rgb, alpha: u8| Color32::from_rgba_unmultiplied(r.0, r.1, r.2, alpha);
        ViewColors { syntax: std::array::from_fn(|i| c(t.syntax[i])), found: c(t.found), current_line: a(t.text, 16), occurrence: a(t.accent, 70), guide: a(t.text, 70), accent: c(t.accent), brace: a(t.accent, 110), indent_guide: a(t.text, 45) }
    }
}

/// Build the coloured text of one line: char-column spans are mapped to display columns
/// (tabs expanded) and then to byte ranges of the display text.
fn colored_job(dl: &DisplayLine, spans: &[crate::core::highlight::Span], font: &FontId, color: Color32, palette: &[Color32; 15]) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, LayoutSection, TextFormat};
    let mut byte_of: Vec<usize> = dl.text.char_indices().map(|(b, _)| b).collect();
    byte_of.push(dl.text.len());
    let at = |col: usize| byte_of[dl.map[col.min(dl.map.len() - 1)].min(byte_of.len() - 1)];
    let fmt = |c: Color32| TextFormat { font_id: font.clone(), color: c, ..Default::default() };
    let mut job = LayoutJob { text: dl.text.clone(), ..Default::default() };
    job.wrap.max_width = f32::INFINITY;
    let mut pos = 0usize;
    for s in spans {
        let (a, b) = (at(s.start).max(pos), at(s.end).max(pos));
        if a > pos {
            job.sections.push(LayoutSection { leading_space: 0.0, byte_range: pos..a, format: fmt(color) });
        }
        if b > a {
            job.sections.push(LayoutSection { leading_space: 0.0, byte_range: a..b, format: fmt(if s.cat == crate::core::highlight::Cat::Plain { color } else { palette[s.cat.index()] }) });
        }
        pos = b.max(pos);
    }
    if pos < dl.text.len() {
        job.sections.push(LayoutSection { leading_space: 0.0, byte_range: pos..dl.text.len(), format: fmt(color) });
    }
    job
}

/// A lint finding to underline: line, char columns in the line, severity (0 error, 1 warning, 2 info).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewDiag {
    pub line: usize,
    pub c0: usize,
    pub c1: usize,
    pub sev: u8,
}

/// One displayed row: text with tabs expanded, and a char-index to display-index map.
struct DisplayLine {
    text: String,
    map: Vec<usize>,
}

/// `base_col` is the display column where the text of this row starts. A wrapped continuation row
/// starts at its line's indent: that many spaces are put in front, so every column in `map` is
/// measured from the left edge of the row.
fn display_line_at(raw: &str, base_col: usize) -> DisplayLine {
    let mut text = String::with_capacity(raw.len() + base_col);
    text.extend(std::iter::repeat_n(' ', base_col));
    let mut map = Vec::with_capacity(raw.len() + 1);
    let mut col = base_col;
    for c in raw.chars() {
        map.push(col);
        if c == '\t' {
            let n = TAB_WIDTH - col % TAB_WIDTH;
            text.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            text.push(c);
            col += 1;
        }
    }
    map.push(col);
    DisplayLine { text, map }
}

type Gal = std::sync::Arc<egui::Galley>;

/// One visual row on screen: a whole line, or one piece of a wrapped line.
struct Row {
    line: usize,
    /// Char range of the line shown in this row.
    c0: usize,
    c1: usize,
    /// Last row of its line (the line break belongs to it).
    last: bool,
    /// Index among all visual rows of the document.
    vrow: usize,
    raw: String,
    dl: DisplayLine,
    galley: Gal,
}

/// First visual row of every line (plus the total at the end) for the current width and text.
#[derive(Default)]
struct WrapMap {
    cols: usize,
    rev: u64,
    folds_ver: u64,
    first_row: Vec<usize>,
    /// Lines hidden inside a collapsed fold.
    hidden: Vec<bool>,
}

/// Wrapping is switched off above this many chars (the map costs time per edit).
const WRAP_MAX_CHARS: usize = 32 << 20;

/// Split one line into visual rows of at most `cols` display columns: `(first char, end char,
/// display column where the row text starts)`. Breaks go after the last space or tab that fits,
/// else the line is cut hard. Continuation rows start at the indent of the line (hanging indent),
/// which is 0 for the first row; an indent wider than half the width is ignored.
fn wrap_rows(raw: &str, cols: usize) -> Vec<(usize, usize, usize)> {
    let chars: Vec<char> = raw.chars().collect();
    let n = chars.len();
    if cols == 0 || n == 0 {
        return vec![(0, n, 0)];
    }
    let lead = chars.iter().take_while(|c| matches!(c, ' ' | '\t')).count();
    let mut indent = 0usize;
    for &c in &chars[..lead] {
        indent += if c == '\t' { TAB_WIDTH - indent % TAB_WIDTH } else { 1 };
    }
    if indent * 2 > cols {
        indent = 0;
    }
    let mut rows = Vec::new();
    let (mut start, mut vcol0) = (0usize, 0usize);
    loop {
        let (mut col, mut j, mut brk) = (vcol0, start, None);
        while j < n {
            let w = if chars[j] == '\t' { TAB_WIDTH - col % TAB_WIDTH } else { 1 };
            if col + w > cols {
                break;
            }
            col += w;
            j += 1;
            if matches!(chars[j - 1], ' ' | '\t') && j > lead {
                brk = Some(j);
            }
        }
        if j == n {
            rows.push((start, n, vcol0));
            return rows;
        }
        let b = brk.filter(|&b| b > start).unwrap_or(j.max(start + 1));
        rows.push((start, b, vcol0));
        start = b;
        vcol0 = indent;
    }
}

/// Syntax spans of a line cut to the char range `c0..c1` and shifted to start at 0.
fn clip_spans(spans: &[crate::core::highlight::Span], c0: usize, c1: usize) -> Vec<crate::core::highlight::Span> {
    spans.iter().filter(|s| s.end > c0 && s.start < c1).map(|s| crate::core::highlight::Span { start: s.start.max(c0) - c0, end: s.end.min(c1) - c0, cat: s.cat }).collect()
}

impl EditorView {
    pub fn new(editor: Editor) -> Self {
        EditorView { editor, preedit: String::new(), follow_caret: false, top_line: 0, scroll_line: None, want_focus: true, content_width: 0.0, zoom_pct: 100, shown_zoom: 100, highlighter: None, line_numbers: false, copied: Vec::new(), completion: None, column_mode: false, markdown: false, md_wrap_selection: true, diagnostics: Vec::new(), diag_note: String::new(), syntax: crate::core::highlight::Highlighter::new(), lang_manual: false, highlight: true, colors: ViewColors::default(), opts: ViewOptions::default(), gutter_down: false, wrap: false, wrap_map: WrapMap::default(), wrap_cols: 0, wrap_sticky: None, fold_ends: Vec::new(), fold_rev: u64::MAX, map_on: false }
    }

    fn line_text(&self, line: usize) -> String {
        let e = &self.editor;
        let (s, t) = (e.line_start(line), e.line_end(line));
        e.doc.rope.slice(s..t).to_string()
    }

    fn wrap_on(&self) -> bool {
        self.wrap_cols > 0
    }

    /// Visual rows differ from lines (word wrap and/or collapsed folds).
    fn mapped(&self) -> bool {
        self.map_on
    }

    fn folds_in_effect(&self) -> bool {
        self.opts.folding && !self.column_mode && self.editor.column.is_none()
    }

    fn is_hidden(&self, line: usize) -> bool {
        self.map_on && self.wrap_map.hidden.get(line).copied().unwrap_or(false)
    }

    /// Recompute the fold ranges when the text changed and open folds around the caret.
    fn refresh_folds(&mut self) {
        if !self.folds_in_effect() {
            return;
        }
        let rev = self.editor.revision();
        if self.fold_rev != rev {
            let md = self.syntax.language().is_some_and(|i| crate::core::highlight::LANGS[i].name == "Markdown");
            self.fold_ends = crate::core::fold::compute(&self.editor.doc.rope, md);
            self.fold_rev = rev;
            // Collapsed lines that are no longer headers are forgotten.
            let ends = &self.fold_ends;
            let before = self.editor.folds.len();
            self.editor.folds.retain(|&h| ends.get(h).is_some_and(|&e| e > 0));
            if self.editor.folds.len() != before {
                self.editor.folds_ver += 1;
            }
        }
        // The caret may never sit inside a collapsed fold.
        if !self.editor.folds.is_empty() {
            let line = self.editor.line_of(self.editor.sel.head);
            self.reveal_line(line);
        }
    }

    /// Expand every fold that hides `line`.
    fn reveal_line(&mut self, line: usize) {
        let ends = &self.fold_ends;
        let before = self.editor.folds.len();
        self.editor.folds.retain(|&h| !(h < line && ends.get(h).is_some_and(|&e| e as usize >= line)));
        if self.editor.folds.len() != before {
            self.editor.folds_ver += 1;
        }
    }

    /// Put the caret on the visible header when it ended up inside a collapsed fold.
    fn caret_out_of_folds(&mut self) {
        let line = self.editor.line_of(self.editor.sel.head);
        let ends = &self.fold_ends;
        let owner = self.editor.folds.iter().copied().find(|&h| h < line && ends.get(h).is_some_and(|&e| e as usize >= line));
        if let Some(h) = owner {
            let pos = self.editor.line_end(h);
            self.editor.move_to(pos, false);
        }
    }

    /// The header line a fold command at `line` acts on: the nearest header at or above that covers it.
    fn header_for(&self, line: usize) -> Option<usize> {
        (0..=line.min(self.fold_ends.len().saturating_sub(1))).rev().find(|&l| self.fold_ends.get(l).is_some_and(|&e| e > 0 && e as usize >= line))
    }

    /// Fold or unfold the block at the caret.
    pub fn toggle_fold_at_caret(&mut self) {
        self.refresh_folds();
        let line = self.editor.line_of(self.editor.sel.head);
        // An already collapsed block that contains the caret is impossible (it would be open),
        // so a collapsed header is found by looking at the caret line's own header first.
        let Some(h) = self.header_for(line) else { return };
        match self.editor.folds.binary_search(&h) {
            Ok(i) => {
                self.editor.folds.remove(i);
            }
            Err(i) => {
                self.editor.folds.insert(i, h);
                self.caret_out_of_folds();
            }
        }
        self.editor.folds_ver += 1;
        self.follow_caret = true;
    }

    /// Toggle all folds: the first header decides (expanded: fold all, else expand all).
    pub fn toggle_all_folds(&mut self) {
        self.refresh_folds();
        let Some(first) = self.fold_ends.iter().position(|&e| e > 0) else { return };
        if self.editor.folds.contains(&first) {
            self.editor.folds.clear();
        } else {
            self.editor.folds = (0..self.fold_ends.len()).filter(|&l| self.fold_ends[l] > 0).collect();
            self.caret_out_of_folds();
        }
        self.editor.folds_ver += 1;
        self.follow_caret = true;
    }

    pub fn expand_all_folds(&mut self) {
        self.editor.folds.clear();
        self.editor.folds_ver += 1;
    }

    /// Bring the row map up to date with the text, the width and the folds.
    fn ensure_wrap(&mut self) {
        if !self.map_on {
            return;
        }
        let rev = self.editor.revision();
        let wm = &self.wrap_map;
        if wm.cols == self.wrap_cols && wm.rev == rev && wm.folds_ver == self.editor.folds_ver && !wm.first_row.is_empty() {
            return;
        }
        let n = self.editor.line_count();
        let mut hidden = vec![false; n];
        if self.folds_in_effect() {
            let mut covered = 0usize;
            for &h in &self.editor.folds {
                let Some(&e) = self.fold_ends.get(h) else { continue };
                let e = (e as usize).min(n - 1);
                let from = (h + 1).max(covered + 1);
                for flag in hidden.iter_mut().take(e + 1).skip(from) {
                    *flag = true;
                }
                covered = covered.max(e);
            }
        }
        let mut first = Vec::with_capacity(n + 1);
        let mut acc = 0usize;
        for (l, &hid) in hidden.iter().enumerate() {
            first.push(acc);
            if hid {
                continue;
            }
            if self.wrap_cols == 0 {
                acc += 1;
                continue;
            }
            let slice = self.editor.doc.rope.line(l);
            let mut len = slice.len_chars();
            while len > 0 && matches!(slice.char(len - 1), '\n' | '\r') {
                len -= 1;
            }
            acc += if len <= self.wrap_cols && !slice.chars().any(|c| c == '\t') { 1 } else { wrap_rows(&self.line_text(l), self.wrap_cols).len() };
        }
        first.push(acc);
        self.wrap_map = WrapMap { cols: self.wrap_cols, rev, folds_ver: self.editor.folds_ver, first_row: first, hidden };
    }

    fn total_rows(&self) -> usize {
        if self.mapped() { self.wrap_map.first_row.last().copied().unwrap_or(1).max(1) } else { self.editor.line_count() }
    }

    fn vrow_of_line(&self, line: usize) -> usize {
        if self.mapped() { self.wrap_map.first_row[line.min(self.wrap_map.first_row.len() - 2)] } else { line }
    }

    /// (line, first char, end char, display column of the first char, last row of its line) of a visual row.
    fn row_meta(&self, vrow: usize) -> (usize, usize, usize, usize, bool) {
        let n = self.editor.line_count();
        if !self.mapped() {
            let line = vrow.min(n - 1);
            return (line, 0, self.editor.line_end(line) - self.editor.line_start(line), 0, true);
        }
        let fr = &self.wrap_map.first_row;
        let line = fr.partition_point(|&f| f <= vrow).saturating_sub(1).min(n - 1);
        let sub = vrow.saturating_sub(fr[line]);
        let rows = wrap_rows(&self.line_text(line), self.wrap_cols);
        let k = sub.min(rows.len() - 1);
        let (c0, c1, col0) = rows[k];
        (line, c0, c1, col0, k + 1 == rows.len())
    }

    /// The visual row that shows the char position `pos`.
    fn row_of_pos(&self, pos: usize) -> usize {
        let line = self.editor.line_of(pos);
        if !self.mapped() {
            return line;
        }
        let col = pos - self.editor.line_start(line);
        let rows = wrap_rows(&self.line_text(line), self.wrap_cols);
        let sub = rows.iter().rposition(|&(c0, _, _)| c0 <= col).unwrap_or(0);
        self.vrow_of_line(line) + sub
    }

    /// Home/End inside a wrapped line: the start or end of the visual row. The first row keeps the
    /// smart Home (first text, then column 0); End on a row that wraps stops before its break.
    fn move_row_edge(&mut self, home: bool, extend: bool) {
        self.ensure_wrap();
        let head = self.editor.sel.head;
        let (line, c0, c1, _, last) = self.row_meta(self.row_of_pos(head));
        let start = self.editor.line_start(line);
        if home {
            if c0 == 0 {
                self.editor.move_home(extend);
            } else {
                self.editor.move_to(start + c0, extend);
            }
        } else {
            let end = if last { start + c1 } else { start + c1.saturating_sub(1).max(c0) };
            self.editor.move_to(end, extend);
        }
    }

    /// Up/Down/PageUp/PageDown by visual rows (plain line moves without wrapping).
    fn move_rows(&mut self, delta: isize, extend: bool) {
        if !self.mapped() {
            self.editor.move_vertical(delta, extend);
            return;
        }
        self.ensure_wrap();
        let head = self.editor.sel.head;
        let vrow = self.row_of_pos(head);
        let (line, c0, _, col0, _) = self.row_meta(vrow);
        let here = {
            let rowtext: String = self.line_text(line).chars().skip(c0).collect();
            let dl = display_line_at(&rowtext, col0);
            dl.map[(head - self.editor.line_start(line) - c0).min(dl.map.len() - 1)]
        };
        let want = match self.wrap_sticky {
            Some((h, c)) if h == head => c,
            _ => here,
        };
        let total = self.total_rows();
        let target = (vrow as isize + delta).clamp(0, total as isize - 1) as usize;
        let idx = if target == vrow {
            if delta < 0 { 0 } else { self.editor.len() }
        } else {
            let (tl, t0, t1, tcol, tlast) = self.row_meta(target);
            let rowtext: String = self.line_text(tl).chars().skip(t0).take(t1 - t0).collect();
            let dl = display_line_at(&rowtext, tcol);
            let len = t1 - t0;
            let max_ch = if tlast { len } else { len.saturating_sub(1) };
            let ch = dl.map.partition_point(|&m| m <= want).saturating_sub(1).min(max_ch);
            self.editor.line_start(tl) + t0 + ch
        };
        self.editor.move_to(idx, extend);
        self.wrap_sticky = Some((self.editor.sel.head, want));
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        let font = FontId::monospace(BASE_FONT_SIZE * self.zoom_pct as f32 / 100.0);
        if self.zoom_pct != self.shown_zoom {
            // Keep the horizontal extent proportional so the scrollbar does not jump.
            self.content_width *= self.zoom_pct as f32 / self.shown_zoom.max(1) as f32;
            self.shown_zoom = self.zoom_pct;
        }
        let row_h = ui.fonts(|f| f.row_height(&font));
        let total_lines = self.editor.line_count();
        let visual = ui.visuals().clone();
        let text_color = visual.text_color();
        let sel_color = visual.selection.bg_fill;
        let id = ui.id().with("editor_view");

        let mut scroll = egui::ScrollArea::both().auto_shrink([false; 2]);
        if self.follow_caret {
            scroll = scroll.animated(false);
        }
        scroll.show_viewport(ui, |ui, viewport| {
            self.refresh_folds();
            let has_folds = self.folds_in_effect() && self.fold_ends.iter().any(|&e| e > 0);
            let fold_w = if has_folds { 14.0 } else { 0.0 };
            let numbers_w = if self.line_numbers {
                let digits = total_lines.to_string().len().max(3) as f32;
                digits * ui.fonts(|f| f.glyph_width(&font, '0')) + 20.0
            } else {
                0.0
            };
            // Bookmarks get a narrow margin of their own; it appears with the first bookmark.
            let mark_w = if self.editor.bookmarks.is_empty() { 0.0 } else { 16.0 };
            let gutter = numbers_w + mark_w + fold_w;
            // Room between the window edge (or the numbers and fold marks) and the text.
            let pad = if gutter > 0.0 { 8.0 } else { 16.0 };
            let char_w = ui.fonts(|f| f.glyph_width(&font, '0')).max(1.0);
            self.wrap_cols = if self.wrap && !self.column_mode && self.editor.column.is_none() && self.editor.len() <= WRAP_MAX_CHARS {
                (((viewport.width() - gutter - pad - 16.0) / char_w).floor().max(0.0) as usize).max(8)
            } else {
                0
            };
            self.map_on = self.wrap_cols > 0 || (self.folds_in_effect() && !self.editor.folds.is_empty());
            self.ensure_wrap();
            let total_rows = self.total_rows();
            let width = if self.wrap_on() { viewport.width() } else { (self.content_width + gutter + pad).max(viewport.width()) };
            let size = Vec2::new(width, row_h * total_rows as f32 + viewport.height() * 0.5);
            let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
            let origin = Pos2::new(rect.min.x + gutter + pad, rect.min.y);
            let first = ((viewport.min.y / row_h).floor().max(0.0)) as usize;
            self.top_line = self.row_meta(first.min(total_rows - 1)).0;
            if let Some(line) = self.scroll_line.take() {
                let y = origin.y + self.vrow_of_line(line.min(total_lines - 1)) as f32 * row_h;
                let top = Rect::from_min_size(Pos2::new(rect.min.x + viewport.min.x, y), Vec2::new(1.0, row_h));
                ui.scroll_to_rect(top, Some(egui::Align::TOP));
            }
            let last = (((viewport.max.y / row_h).ceil()) as usize + 1).min(total_rows);

            // Focus handling: keep Tab/arrows inside the editor.
            if response.clicked() || response.drag_started() || self.want_focus {
                self.want_focus = false;
                response.request_focus();
            }
            let focused = response.has_focus();
            if focused {
                ui.memory_mut(|m| {
                    m.set_focus_lock_filter(id_of(&response), EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true })
                });
            }

            // Lay out visible lines once; used for hit testing, selection and drawing.
            let mut galleys = self.layout_rows(ui, first, last, &font, text_color);

            // Mouse. In column mode (or with Alt held) a drag marks a column selection.
            let column_drag = self.column_mode || (ui.input(|i| i.modifiers.alt) && !self.mapped());
            let gutter_right = rect.min.x + viewport.min.x + gutter;
            if ui.input(|i| i.pointer.primary_released()) {
                self.gutter_down = false;
            }
            // The press frame is handled on its own: egui reports "button down on this widget"
            // only from the next frame on, so relying on it would extend the OLD selection to the click.
            let press_pos = if ui.input(|i| i.pointer.primary_pressed()) && response.hovered() { ui.input(|i| i.pointer.interact_pos()) } else { None };
            let row_at = |p: Pos2| (((p.y - origin.y) / row_h).floor().max(0.0) as usize).min(total_rows - 1);
            if let Some(p) = press_pos {
                let vrow = row_at(p);
                if gutter > 0.0 && p.x < gutter_right {
                    // A click in the margin toggles a bookmark (or the fold marker) instead of placing the caret.
                    let line = self.row_meta(vrow).0;
                    if fold_w > 0.0 && p.x >= gutter_right - fold_w {
                        if self.fold_ends.get(line).is_some_and(|&e| e > 0) {
                            match self.editor.folds.binary_search(&line) {
                                Ok(i) => {
                                    self.editor.folds.remove(i);
                                }
                                Err(i) => {
                                    self.editor.folds.insert(i, line);
                                    self.caret_out_of_folds();
                                }
                            }
                            self.editor.folds_ver += 1;
                        }
                    } else {
                        self.editor.toggle_bookmark(line);
                    }
                    self.gutter_down = true;
                } else if column_drag {
                    // A click in column mode already marks a (zero width) column: the vertical
                    // caret line on that row, where typing and Backspace/Del work at once.
                    let l = vrow.min(total_lines - 1);
                    self.editor.column_set((l, ((p.x - origin.x) / char_w).round().max(0.0) as usize), (l, ((p.x - origin.x) / char_w).round().max(0.0) as usize));
                    self.follow_caret = true;
                } else {
                    self.editor.column_clear();
                    let idx = self.hit_row(vrow, p.x - origin.x, &galleys, &font, ui, text_color);
                    let shift = ui.input(|i| i.modifiers.shift);
                    self.editor.move_to(idx, shift);
                    self.follow_caret = true;
                }
            }
            if response.is_pointer_button_down_on() && !self.gutter_down {
                if let Some(p) = response.interact_pointer_pos() {
                    let vrow = row_at(p);
                    let line = vrow.min(total_lines - 1);
                    if column_drag {
                        let at = |q: Pos2| {
                            let l = (((q.y - origin.y) / row_h).floor().max(0.0) as usize).min(total_lines - 1);
                            (l, ((q.x - origin.x) / char_w).round().max(0.0) as usize)
                        };
                        let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
                        self.editor.column_set(at(start), (line, at(p).1));
                        self.follow_caret = true;
                    } else if press_pos.is_none() {
                        // Dragging: extend from the anchor the press set.
                        self.editor.column_clear();
                        let idx = self.hit_row(vrow, p.x - origin.x, &galleys, &font, ui, text_color);
                        self.editor.move_to(idx, true);
                        self.follow_caret = true;
                    }
                }
            }

            if response.triple_clicked() || response.double_clicked() {
                if let Some(p) = response.interact_pointer_pos() {
                    let vrow = (((p.y - origin.y) / row_h).floor().max(0.0) as usize).min(total_rows - 1);
                    let idx = self.hit_row(vrow, p.x - origin.x, &galleys, &font, ui, text_color);
                    if response.triple_clicked() {
                        self.editor.select_line_at(idx);
                    } else {
                        self.editor.select_word_at(idx);
                    }
                    self.follow_caret = true;
                }
            }

            if focused {
                let rev = self.editor.revision();
                self.handle_events(ui, (viewport.height() / row_h).max(1.0) as isize - 1);
                if self.editor.revision() != rev {
                    // The text changed (typing, undo, ...): the layouts above describe the OLD text.
                    // Drawing the selection with them would index past the end of a stale line map.
                    self.refresh_folds();
                    self.map_on = self.wrap_cols > 0 || (self.folds_in_effect() && !self.editor.folds.is_empty());
                    self.ensure_wrap();
                    galleys = self.layout_rows(ui, first, last, &font, text_color);
                }
            }

            // Caret line, long-line marker, other occurrences of the selection or word.
            if self.opts.current_line && self.editor.column.is_none() {
                let cl = self.row_of_pos(self.editor.sel.head);
                let y = origin.y + cl as f32 * row_h;
                ui.painter().rect_filled(Rect::from_min_size(Pos2::new(rect.min.x + viewport.min.x, y), Vec2::new(viewport.width().max(width), row_h)), 0.0, self.colors.current_line);
            }
            if self.opts.long_line > 0 && !self.wrap_on() {
                let x = origin.x + self.opts.long_line as f32 * char_w;
                ui.painter().line_segment([Pos2::new(x, rect.min.y + first as f32 * row_h), Pos2::new(x, rect.min.y + last as f32 * row_h)], (1.0, self.colors.guide));
            }
            if self.opts.occurrences && self.editor.column.is_none() {
                if let Some((needle, whole)) = self.occurrence_target() {
                    if let (Some(fl), Some(ll)) = (galleys.first().map(|g| g.line), galleys.last().map(|g| g.line)) {
                        let (vs, ve) = (self.editor.line_start(fl), self.editor.line_end(ll));
                        let visible = self.editor.doc.rope.slice(vs..ve).to_string();
                        let (sa, sb) = self.editor.sel.range();
                        let head = self.editor.sel.head;
                        let mut chars_before = 0usize;
                        let mut last_byte = 0usize;
                        for (b, _) in visible.match_indices(needle.as_str()).take(500) {
                            chars_before += visible[last_byte..b].chars().count();
                            last_byte = b;
                            let (a, e) = (vs + chars_before, vs + chars_before + needle.chars().count());
                            let is_word = |c: char| c.is_alphanumeric() || c == '_';
                            if whole {
                                let before = visible[..b].chars().next_back();
                                let after = visible[b + needle.len()..].chars().next();
                                if before.is_some_and(is_word) || after.is_some_and(is_word) {
                                    continue;
                                }
                            }
                            let own = if sa < sb { a == sa && e == sb } else { a <= head && head <= e };
                            if !own {
                                self.paint_range(ui, &galleys, origin, row_h, total_lines, a, e, self.colors.occurrence);
                            }
                        }
                    }
                }
            }

            // Search matches, then the selection on top.
            if let Some(h) = &self.highlighter {
                if let (Some(first_line), Some(last_line)) = (galleys.first().map(|g| g.line), galleys.last().map(|g| g.line)) {
                    let (vs, ve) = (self.editor.line_start(first_line), self.editor.line_end(last_line));
                    let visible = self.editor.doc.rope.slice(vs..ve).to_string();
                    for (a, b) in h.matches_in(&visible, 2000) {
                        self.paint_range(ui, &galleys, origin, row_h, total_lines, vs + a, vs + b, self.colors.found);
                    }
                }
            }
            let (sa, sb) = self.editor.sel.range();
            if sa < sb && self.editor.column.is_none() {
                self.paint_range(ui, &galleys, origin, row_h, total_lines, sa, sb, sel_color);
            }
            if let Some(c) = self.editor.column {
                let ((r1, r2), (lo, hi)) = (c.rows(), c.cols());
                let caret_color = visual.text_cursor.stroke.color;
                for line in r1.max(first)..=r2.min(last.saturating_sub(1)) {
                    let y = origin.y + line as f32 * row_h;
                    if hi > lo {
                        let band = Rect::from_min_max(Pos2::new(origin.x + lo as f32 * char_w, y), Pos2::new(origin.x + hi as f32 * char_w, y + row_h));
                        ui.painter().rect_filled(band, 0.0, sel_color);
                    }
                    let x = origin.x + c.head_col as f32 * char_w;
                    ui.painter().rect_filled(Rect::from_min_size(Pos2::new(x, y), Vec2::new(1.5, row_h)), 0.0, caret_color);
                }
            }

            // Indent guides inside the leading whitespace of every row.
            if self.opts.indent_guides {
                for r in galleys.iter().filter(|r| r.c0 == 0) {
                    let lead = r.raw.chars().take_while(|c| *c == ' ' || *c == '\t').count();
                    let w = r.dl.map[lead.min(r.dl.map.len() - 1)];
                    let y = origin.y + r.vrow as f32 * row_h;
                    let mut col = 0;
                    while col < w {
                        let x = origin.x + col as f32 * char_w + 1.0;
                        ui.painter().line_segment([Pos2::new(x, y), Pos2::new(x, y + row_h)], (1.0, self.colors.indent_guide));
                        col += TAB_WIDTH;
                    }
                }
            }
            // The bracket at the caret and its partner.
            if self.opts.match_braces && self.editor.column.is_none() {
                if let Some((a, b)) = self.editor.matching_brace(self.editor.sel.head) {
                    for p in [a, b] {
                        self.paint_range(ui, &galleys, origin, row_h, total_lines, p, p + 1, self.colors.brace);
                    }
                }
            }

            // Text.
            for r in &galleys {
                ui.painter().galley(Pos2::new(origin.x, origin.y + r.vrow as f32 * row_h), r.galley.clone(), text_color);
            }
            // Lint squiggles under the text.
            for d in &self.diagnostics {
                let color = match d.sev {
                    0 => Color32::from_rgb(224, 62, 62),
                    1 => Color32::from_rgb(214, 150, 20),
                    _ => Color32::from_rgb(70, 130, 220),
                };
                for r in galleys.iter().filter(|r| r.line == d.line) {
                    let (a, b) = (d.c0.max(r.c0), d.c1.max(d.c0 + 1).min(r.c1 + usize::from(r.last)));
                    if a >= b {
                        continue;
                    }
                    let at = |c: usize| r.dl.map[c.saturating_sub(r.c0).min(r.dl.map.len() - 1)];
                    let x0 = origin.x + r.galley.pos_from_ccursor(CCursor::new(at(a))).min.x;
                    let x1 = (origin.x + r.galley.pos_from_ccursor(CCursor::new(at(b))).min.x).max(x0 + 4.0);
                    let y = origin.y + r.vrow as f32 * row_h + row_h - 3.0;
                    let area = egui::Rect::from_min_max(Pos2::new(x0, y - row_h + 3.0), Pos2::new(x1.max(x0 + 12.0), y + 3.0));
                    if !self.diag_note.is_empty() && response.hovered() && ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| area.contains(p)) {
                        egui::show_tooltip_at_pointer(ui.ctx(), ui.layer_id(), ui.id().with("diag_note"), |ui| ui.label(&self.diag_note));
                    }
                    let mut pts = Vec::new();
                    let mut x = x0;
                    let mut up = false;
                    while x < x1 {
                        pts.push(Pos2::new(x, if up { y - 1.5 } else { y }));
                        x += 2.0;
                        up = !up;
                    }
                    pts.push(Pos2::new(x1, if up { y - 1.5 } else { y }));
                    ui.painter().add(egui::Shape::line(pts, egui::Stroke::new(1.3_f32, color)));
                }
            }

            // Whitespace and line-break marks, over the text.
            if self.opts.whitespace || self.opts.eol {
                let g = self.colors.guide;
                let small = FontId::monospace(font.size * 0.62);
                for r in &galleys {
                    let (line, dl) = (&r.line, &r.dl);
                    let y = origin.y + r.vrow as f32 * row_h;
                    if self.opts.whitespace {
                        for (i, ch) in r.raw.chars().enumerate() {
                            let x = origin.x + dl.map[i] as f32 * char_w;
                            match ch {
                                ' ' => {
                                    ui.painter().circle_filled(Pos2::new(x + char_w * 0.5, y + row_h * 0.5), 1.1, g);
                                }
                                '\t' => {
                                    let x1 = origin.x + dl.map[i + 1] as f32 * char_w;
                                    let ym = y + row_h * 0.5;
                                    ui.painter().line_segment([Pos2::new(x + 2.0, ym), Pos2::new(x1 - 2.0, ym)], (1.0, g));
                                    ui.painter().line_segment([Pos2::new(x1 - 5.0, ym - 3.0), Pos2::new(x1 - 2.0, ym)], (1.0, g));
                                    ui.painter().line_segment([Pos2::new(x1 - 5.0, ym + 3.0), Pos2::new(x1 - 2.0, ym)], (1.0, g));
                                }
                                _ => {}
                            }
                        }
                    }
                    if self.opts.eol && r.last && *line + 1 < total_lines {
                        let e = self.editor.line_end(*line);
                        let label = match (self.editor.doc.rope.get_char(e), self.editor.doc.rope.get_char(e + 1)) {
                            (Some('\r'), Some('\n')) => "CRLF",
                            (Some('\r'), _) => "CR",
                            (Some('\n'), _) => "LF",
                            _ => "",
                        };
                        let x = origin.x + dl.map[dl.map.len() - 1] as f32 * char_w + 3.0;
                        ui.painter().text(Pos2::new(x, y + row_h * 0.5), egui::Align2::LEFT_CENTER, label, small.clone(), g);
                    }
                }
            }

            // Line-number gutter, pinned to the left edge while scrolling sideways.
            if gutter > 0.0 {
                let x0 = rect.min.x + viewport.min.x;
                let bg = Rect::from_min_max(Pos2::new(x0, rect.min.y + first as f32 * row_h), Pos2::new(x0 + gutter, rect.min.y + last as f32 * row_h));
                ui.painter().rect_filled(bg, 0.0, visual.panel_fill);
                let cur = self.editor.line_of(self.editor.sel.head);
                for &bl in &self.editor.bookmarks {
                    let v = self.vrow_of_line(bl);
                    if v >= first && v < last && !self.is_hidden(bl) {
                        let c = Pos2::new(x0 + 8.0, origin.y + v as f32 * row_h + row_h * 0.5);
                        ui.painter().circle_filled(c, row_h * 0.26, self.colors.accent);
                    }
                }
                if numbers_w > 0.0 {
                    for r in galleys.iter().filter(|r| r.c0 == 0) {
                        let color = if r.line == cur { text_color } else { visual.weak_text_color() };
                        ui.painter().text(Pos2::new(x0 + gutter - fold_w - 10.0, origin.y + r.vrow as f32 * row_h), egui::Align2::RIGHT_TOP, r.line + 1, font.clone(), color);
                    }
                }
            }

            // Fold markers in the margin and a note after collapsed headers.
            if fold_w > 0.0 {
                let x0 = rect.min.x + viewport.min.x;
                let cx = x0 + gutter - fold_w * 0.5;
                for r in galleys.iter().filter(|r| r.c0 == 0 && self.fold_ends.get(r.line).is_some_and(|&e| e > 0)) {
                    let cy = origin.y + r.vrow as f32 * row_h + row_h * 0.5;
                    let collapsed = self.editor.folds.binary_search(&r.line).is_ok();
                    let k = 3.5;
                    let pts = if collapsed { vec![Pos2::new(cx - 2.0, cy - k), Pos2::new(cx - 2.0, cy + k), Pos2::new(cx + 3.0, cy)] } else { vec![Pos2::new(cx - k, cy - 2.0), Pos2::new(cx + k, cy - 2.0), Pos2::new(cx, cy + 3.0)] };
                    ui.painter().add(egui::Shape::convex_polygon(pts, visual.weak_text_color(), egui::Stroke::NONE));
                    if collapsed && r.last {
                        let hidden = self.fold_ends[r.line] as usize - r.line;
                        let x = origin.x + r.dl.map[r.dl.map.len() - 1] as f32 * char_w + 8.0;
                        ui.painter().text(Pos2::new(x, cy), egui::Align2::LEFT_CENTER, format!("… {hidden} lines"), FontId::monospace(font.size * 0.8), self.colors.guide);
                    }
                }
            }

            // Caret, preedit and IME placement.
            let head = self.editor.sel.head;
            let cvrow = self.row_of_pos(head);
            let caret_rect = {
                let (cline, c0, c1, col0, _) = self.row_meta(cvrow);
                let rowtext: String = self.line_text(cline).chars().skip(c0).take(c1 - c0).collect();
                let dl = display_line_at(&rowtext, col0);
                let galley = ui.painter().layout_no_wrap(dl.text.clone(), font.clone(), text_color);
                let col = head.saturating_sub(self.editor.line_start(cline) + c0);
                let x = galley.pos_from_ccursor(CCursor::new(dl.map[col.min(dl.map.len() - 1)])).min.x;
                let pos = Pos2::new(origin.x + x, origin.y + cvrow as f32 * row_h);
                if !self.preedit.is_empty() {
                    let pg = ui.painter().layout_no_wrap(self.preedit.clone(), font.clone(), text_color);
                    let w = pg.size().x;
                    ui.painter().galley(pos, pg, text_color);
                    ui.painter().line_segment([Pos2::new(pos.x, pos.y + row_h - 1.0), Pos2::new(pos.x + w, pos.y + row_h - 1.0)], (1.0, text_color));
                    Rect::from_min_size(Pos2::new(pos.x + w, pos.y), Vec2::new(1.5, row_h))
                } else {
                    Rect::from_min_size(pos, Vec2::new(1.5, row_h))
                }
            };
            if focused {
                if self.editor.column.is_none() {
                    ui.painter().rect_filled(caret_rect, 0.0, visual.text_cursor.stroke.color);
                }
                ui.ctx().output_mut(|o| {
                    o.ime = Some(egui::output::IMEOutput { rect, cursor_rect: caret_rect });
                });
            }
            let mut picked = None;
            if let Some(c) = &self.completion {
                egui::Area::new(ui.id().with("completion")).order(egui::Order::Foreground).fixed_pos(caret_rect.left_bottom()).show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_min_width(140.0);
                        for (i, w) in c.items.iter().enumerate() {
                            if ui.selectable_label(i == c.selected, w).clicked() {
                                picked = Some(i);
                            }
                        }
                    });
                });
            }
            if let Some(i) = picked {
                let word = self.completion.take().map(|c| c.items[i].clone()).unwrap_or_default();
                self.editor.complete_with(&word);
                self.want_focus = true;
            }
            if self.follow_caret {
                ui.scroll_to_rect(caret_rect.expand2(Vec2::new(24.0, 0.0)), None);
                self.follow_caret = false;
            }
        });
        let _ = id;
    }

    /// What "mark occurrences" looks for: the selection (one short line) or the word at the caret.
    /// The flag says the match must be a whole word.
    fn occurrence_target(&self) -> Option<(String, bool)> {
        let e = &self.editor;
        let (a, b) = e.sel.range();
        if a < b {
            if b - a > 100 || e.line_of(a) != e.line_of(b) {
                return None;
            }
            let t = e.selected_text();
            if t.trim().is_empty() || t.contains(['\n', '\r']) {
                return None;
            }
            let word = t.chars().all(|c| c.is_alphanumeric() || c == '_');
            return Some((t, word));
        }
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let p = a;
        let rope = &e.doc.rope;
        let (mut s, mut t) = (p, p);
        while s > 0 && is_word(rope.char(s - 1)) {
            s -= 1;
        }
        while t < e.len() && is_word(rope.char(t)) {
            t += 1;
        }
        if t - s < 2 || t - s > 100 {
            return None;
        }
        Some((rope.slice(s..t).to_string(), true))
    }

    /// Fill the background of the char range `a..b` on every laid-out row it touches.
    #[allow(clippy::too_many_arguments)]
    fn paint_range(&self, ui: &egui::Ui, rows: &[Row], origin: Pos2, row_h: f32, total_lines: usize, sa: usize, sb: usize, color: Color32) {
        for r in rows {
            let ls = self.editor.line_start(r.line) + r.c0;
            let le = self.editor.line_start(r.line) + r.c1;
            let (a, b) = if r.last { (sa.max(ls), sb.min(le + 1)) } else { (sa.max(ls), sb.min(le)) };
            if a < b || (r.last && sa <= le && sb > le) {
                let at = |c: usize| r.dl.map[c.min(le).saturating_sub(ls).min(r.dl.map.len() - 1)];
                let x0 = r.galley.pos_from_ccursor(CCursor::new(at(a))).min.x;
                let mut x1 = r.galley.pos_from_ccursor(CCursor::new(at(b))).min.x;
                if r.last && sb > le && r.line + 1 < total_lines {
                    x1 += row_h * 0.4; // line break is part of the range
                }
                let y = origin.y + r.vrow as f32 * row_h;
                ui.painter().rect_filled(Rect::from_min_max(Pos2::new(origin.x + x0, y), Pos2::new(origin.x + x1, y + row_h)), 0.0, color);
            }
        }
    }

    /// Lay out the visual rows `first..last` (clamped to the document) once per frame.
    fn layout_rows(&mut self, ui: &egui::Ui, first: usize, last: usize, font: &FontId, color: Color32) -> Vec<Row> {
        self.ensure_wrap();
        let last = last.min(self.total_rows());
        let first = first.min(last);
        if first >= last {
            return Vec::new();
        }
        let (l0, l1) = (self.row_meta(first).0, self.row_meta(last - 1).0);
        let spans = if self.highlight && self.syntax.language().is_some() {
            let s = self.syntax.lines(&self.editor.doc.rope, self.editor.revision(), self.editor.dirty_line, l0, l1);
            self.editor.dirty_line = usize::MAX;
            s
        } else {
            Vec::new()
        };
        let palette = self.colors.syntax;
        let mut out = Vec::with_capacity(last - first);
        for line in l0..=l1 {
            if self.is_hidden(line) {
                continue;
            }
            let raw = self.line_text(line);
            let pieces = if self.wrap_on() { wrap_rows(&raw, self.wrap_cols) } else { vec![(0, raw.chars().count(), 0)] };
            let base = self.vrow_of_line(line);
            for (k, &(c0, c1, col0)) in pieces.iter().enumerate() {
                let vrow = base + k;
                if vrow < first || vrow >= last {
                    continue;
                }
                let row_raw: String = if pieces.len() == 1 { raw.clone() } else { raw.chars().skip(c0).take(c1 - c0).collect() };
                let dl = display_line_at(&row_raw, col0);
                let sp = spans.get(line - l0).map(|s| clip_spans(s, c0, c1)).unwrap_or_default();
                let galley = if sp.is_empty() { ui.painter().layout_no_wrap(dl.text.clone(), font.clone(), color) } else { ui.painter().layout_job(colored_job(&dl, &sp, font, color, &palette)) };
                if !self.wrap_on() {
                    self.content_width = self.content_width.max(galley.size().x + 40.0);
                }
                out.push(Row { line, c0, c1, last: k + 1 == pieces.len(), vrow, raw: row_raw, dl, galley });
            }
        }
        out
    }

    /// The char position under x (relative to the text origin) in visual row `vrow`.
    fn hit_row(&self, vrow: usize, x: f32, rows: &[Row], font: &FontId, ui: &egui::Ui, color: Color32) -> usize {
        let (line, c0, c1, col0, last) = self.row_meta(vrow);
        let len = c1 - c0;
        let owned;
        let (map, galley) = match rows.iter().find(|r| r.vrow == vrow) {
            Some(r) => (&r.dl.map, r.galley.clone()),
            None => {
                let raw: String = self.line_text(line).chars().skip(c0).take(len).collect();
                owned = display_line_at(&raw, col0);
                (&owned.map, ui.painter().layout_no_wrap(owned.text.clone(), font.clone(), color))
            }
        };
        let disp = galley.cursor_from_pos(Vec2::new(x.max(0.0), 0.0)).ccursor.index;
        // A wrapped row ends before its break: the caret cannot sit "after" it (that is the next row).
        let max_ch = if last { len } else { len.saturating_sub(1) };
        // Largest char index whose display index is <= disp, snapped to the nearer neighbour.
        let mut ch = map.partition_point(|&m| m <= disp).saturating_sub(1).min(max_ch);
        if ch < max_ch && map[ch + 1] - disp < disp - map[ch] {
            ch += 1;
        }
        self.editor.line_start(line) + c0 + ch
    }

    /// Complete Word (Ctrl+Enter): one candidate is inserted at once, several open a list.
    pub fn start_completion(&mut self) {
        let items = self.editor.completion_candidates(40);
        match items.len() {
            0 => {}
            1 => self.editor.complete_with(&items[0]),
            _ => self.completion = Some(Completion { items, selected: 0 }),
        }
    }

    fn handle_events(&mut self, ui: &egui::Ui, page_rows: isize) {
        let events = ui.input(|i| i.events.clone());
        for ev in events {
            match ev {
                Event::Text(t) => {
                    self.completion = None;
                    if self.editor.column.is_some() {
                        self.editor.column_insert(&t);
                    } else if !(self.markdown && self.md_wrap_selection && self.editor.md_type_wrap(&t)) {
                        self.editor.type_text(&t);
                    }
                    self.follow_caret = true;
                }
                Event::Ime(ime) => match ime {
                    egui::ImeEvent::Preedit(s) => self.preedit = s,
                    egui::ImeEvent::Commit(s) => {
                        self.preedit.clear();
                        if self.editor.column.is_some() {
                            self.editor.column_insert(&s);
                        } else {
                            self.editor.type_text(&s);
                        }
                        self.follow_caret = true;
                    }
                    egui::ImeEvent::Enabled | egui::ImeEvent::Disabled => self.preedit.clear(),
                },
                Event::Paste(s) => {
                    let text = eol::convert(&s, self.editor.doc.meta.eol);
                    if self.editor.column.is_some() {
                        self.editor.column_paste(&text);
                    } else if !(self.markdown && self.md_wrap_selection && self.editor.md_paste_url(&s)) {
                        self.editor.insert(&text);
                    }
                    self.follow_caret = true;
                }
                // Ctrl+Shift+C / Ctrl+Shift+X arrive as Copy/Cut events too (egui-winit): they work on whole lines.
                Event::Copy if self.editor.column_has_width() => {
                    let t = self.editor.column_selected_text();
                    self.copied.push(t.clone());
                    ui.ctx().copy_text(t);
                }
                Event::Cut if self.editor.column_has_width() => {
                    let t = self.editor.column_selected_text();
                    self.copied.push(t.clone());
                    ui.ctx().copy_text(t);
                    self.editor.column_delete();
                    self.follow_caret = true;
                }
                Event::Copy => {
                    if ui.input(|i| i.modifiers.command && i.modifiers.shift) {
                        let t = self.editor.selected_lines_text();
                        self.copied.push(t.clone());
                        ui.ctx().copy_text(t);
                    } else if !self.editor.sel.is_empty() {
                        let t = self.editor.selected_text();
                        self.copied.push(t.clone());
                        ui.ctx().copy_text(t);
                    }
                }
                Event::Cut => {
                    if ui.input(|i| i.modifiers.command && i.modifiers.shift) {
                        let lines = self.editor.cut_lines();
                        self.copied.push(lines.clone());
                        ui.ctx().copy_text(lines);
                    } else if !self.editor.sel.is_empty() {
                        let t = self.editor.selected_text();
                        self.copied.push(t.clone());
                        ui.ctx().copy_text(t);
                        self.editor.delete_selection();
                    }
                    self.follow_caret = true;
                }
                Event::Key { key, pressed: true, modifiers, .. } if self.preedit.is_empty() => {
                    let shift = modifiers.shift;
                    let cmd = modifiers.command;
                    self.follow_caret = true;
                    if let Some(c) = &mut self.completion {
                        match key {
                            Key::ArrowDown => c.selected = (c.selected + 1) % c.items.len(),
                            Key::ArrowUp => c.selected = (c.selected + c.items.len() - 1) % c.items.len(),
                            Key::Enter | Key::Tab if !cmd => {
                                let word = c.items[c.selected].clone();
                                self.completion = None;
                                self.editor.complete_with(&word);
                            }
                            _ => self.completion = None,
                        }
                        continue;
                    }
                    let mac = crate::ui::MAC;
                    // Column selection: Alt+Shift+arrows; on macOS those select words, so add Control.
                    if shift && modifiers.alt && !cmd && (!mac || modifiers.ctrl) {
                        let (dl, dc) = match key {
                            Key::ArrowLeft => (0, -1),
                            Key::ArrowRight => (0, 1),
                            Key::ArrowUp => (-1, 0),
                            Key::ArrowDown => (1, 0),
                            _ => (0, 0),
                        };
                        if dl != 0 || dc != 0 {
                            self.editor.column_move(dl, dc);
                            continue;
                        }
                    }
                    if self.editor.column.is_some() {
                        let mut handled = true;
                        match key {
                            Key::Escape => self.editor.column_clear(),
                            Key::Backspace if !cmd => self.editor.column_backspace(),
                            Key::Delete if !cmd && !shift => self.editor.column_delete_forward(),
                            Key::Tab if !cmd && !shift => self.editor.column_insert("\t"),
                            Key::U if cmd => {
                                let upper = shift;
                                self.editor.column_map(&move |t| if upper { t.to_uppercase() } else { t.to_lowercase() });
                            }
                            _ => handled = false,
                        }
                        if handled {
                            continue;
                        }
                        // Keys that type text keep the box: the Text event follows right after the key.
                        let typing = !cmd && !modifiers.alt && !matches!(key, Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown | Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::Enter | Key::Insert);
                        if typing {
                            continue;
                        }
                        // Undo/redo, arrows and everything else leave the box first.
                        self.editor.column_clear();
                    }
                    if key == Key::Enter && cmd && self.markdown && self.editor.md_on_task_line() {
                        self.editor.md_toggle_checkbox();
                        continue;
                    }
                    if key == Key::Enter && cmd {
                        self.start_completion();
                        continue;
                    }
                    match key {
                        Key::Escape if !cmd && !shift => self.editor.unselect(),
                        Key::Insert if !cmd && !shift => self.editor.overwrite = !self.editor.overwrite,
                        // macOS text keys: Option moves by word and moves lines, Cmd goes to the ends.
                        Key::ArrowUp if mac && modifiers.alt && !shift => {
                            self.editor.move_lines(true);
                        }
                        Key::ArrowDown if mac && modifiers.alt && !shift => {
                            self.editor.move_lines(false);
                        }
                        Key::ArrowLeft if mac && modifiers.alt => self.editor.move_word_left(shift),
                        Key::ArrowRight if mac && modifiers.alt => self.editor.move_word_right(shift),
                        Key::Backspace if mac && modifiers.alt => self.editor.delete_word_left(),
                        Key::Delete if mac && modifiers.alt => self.editor.delete_word_right(),
                        Key::ArrowLeft if mac && cmd && self.wrap_on() => self.move_row_edge(true, shift),
                        Key::ArrowRight if mac && cmd && self.wrap_on() => self.move_row_edge(false, shift),
                        Key::ArrowLeft if mac && cmd => self.editor.move_home(shift),
                        Key::ArrowRight if mac && cmd => self.editor.move_end(shift),
                        Key::ArrowUp if mac && cmd => self.editor.move_to(0, shift),
                        Key::ArrowDown if mac && cmd => self.editor.move_to(self.editor.len(), shift),
                        Key::Backspace if mac && cmd => self.editor.delete_to_line_start(),
                        Key::Delete if mac && cmd => self.editor.delete_to_line_end(),
                        Key::Backspace if cmd && shift => self.editor.delete_to_line_start(),
                        Key::Delete if cmd && shift => self.editor.delete_to_line_end(),
                        Key::ArrowUp if cmd && shift => {
                            self.editor.move_lines(true);
                        }
                        Key::ArrowDown if cmd && shift => {
                            self.editor.move_lines(false);
                        }
                        Key::U if cmd && shift => self.editor.convert_case(true),
                        Key::U if cmd => self.editor.convert_case(false),
                        Key::J if cmd => self.editor.join_lines(),
                        Key::D if cmd && shift => self.editor.delete_line(),
                        Key::D if cmd => self.editor.duplicate_line(),
                        Key::ArrowLeft if cmd => self.editor.move_word_left(shift),
                        Key::ArrowRight if cmd => self.editor.move_word_right(shift),
                        Key::Backspace if cmd => self.editor.delete_word_left(),
                        Key::Delete if cmd => self.editor.delete_word_right(),
                        Key::ArrowLeft => self.editor.move_left(shift),
                        Key::ArrowRight => self.editor.move_right(shift),
                        Key::ArrowUp => self.move_rows(-1, shift),
                        Key::ArrowDown => self.move_rows(1, shift),
                        Key::PageUp => self.move_rows(-page_rows, shift),
                        Key::PageDown => self.move_rows(page_rows, shift),
                        Key::Home if cmd => self.editor.move_to(0, shift),
                        Key::End if cmd => self.editor.move_to(self.editor.len(), shift),
                        Key::Home if self.wrap_on() => self.move_row_edge(true, shift),
                        Key::End if self.wrap_on() => self.move_row_edge(false, shift),
                        Key::Home => self.editor.move_home(shift),
                        Key::End => self.editor.move_end(shift),
                        Key::Backspace => self.editor.backspace(),
                        Key::Delete => self.editor.delete_forward(),
                        Key::Enter if self.markdown && !cmd && !shift && self.editor.md_enter() => {}
                        Key::Enter => self.editor.newline(),
                        Key::Tab if self.markdown && !cmd && (self.editor.md_table_tab(shift) || self.editor.md_list_tab(shift)) => {}
                        Key::Tab if shift && !cmd => self.editor.indent_lines(true),
                        Key::Tab if !cmd => {
                            let (l1, l2) = self.editor.selected_lines();
                            if !self.editor.sel.is_empty() && l1 != l2 {
                                self.editor.indent_lines(false);
                            } else {
                                self.editor.insert("\t");
                            }
                        }
                        Key::A if cmd => self.editor.select_all(),
                        Key::Z if cmd && shift => {
                            self.editor.redo();
                        }
                        Key::Z if cmd => {
                            self.editor.undo();
                        }
                        Key::Y if cmd => {
                            self.editor.redo();
                        }
                        _ => self.follow_caret = false,
                    }
                }
                _ => {}
            }
        }
    }
}

fn id_of(r: &egui::Response) -> egui::Id {
    r.id
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Modifiers;

    fn frame(ctx: &egui::Context, view: &mut EditorView, events: Vec<Event>) {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), events, ..Default::default() };
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| view.show(ui));
        });
    }

    fn key(k: Key, modifiers: Modifiers) -> Event {
        Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    #[test]
    fn undo_that_restores_a_selection_is_drawn_without_stale_layout() {
        // Regression: the selection was painted with line layouts of the text from BEFORE the
        // key events of the frame; Ctrl+Z restoring a selection over changed lines indexed past
        // the end of the old layout and panicked.
        let ctx = crate::ui::app::test_ctx();
        let mut view = EditorView::new(Editor::with_text("abc\ndef\nghi"));
        frame(&ctx, &mut view, vec![]);
        frame(&ctx, &mut view, vec![key(Key::A, Modifiers::COMMAND)]);
        frame(&ctx, &mut view, vec![key(Key::Backspace, Modifiers::NONE)]);
        assert_eq!(view.editor.text(), "");
        frame(&ctx, &mut view, vec![key(Key::Z, Modifiers::COMMAND)]);
        assert_eq!(view.editor.text(), "abc\ndef\nghi");
        assert_eq!(view.editor.selected_text(), "abc\ndef\nghi");
    }

    #[test]
    fn gutter_and_overwrite_render_and_type_without_panicking() {
        let ctx = crate::ui::app::test_ctx();
        let mut view = EditorView::new(Editor::with_text("one\ntwo\nthree"));
        view.line_numbers = true;
        view.editor.overwrite = true;
        frame(&ctx, &mut view, vec![]);
        frame(&ctx, &mut view, vec![Event::Text("X".into()), key(Key::Insert, Modifiers::NONE), Event::Text("Y".into())]);
        assert!(!view.editor.overwrite);
        assert_eq!(view.editor.text(), "XYne\ntwo\nthree");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_text_keys_move_by_word_line_and_document() {
        let ctx = crate::ui::app::test_ctx();
        let mut view = EditorView::new(Editor::with_text("one two\nthree"));
        frame(&ctx, &mut view, vec![]);
        frame(&ctx, &mut view, vec![key(Key::ArrowRight, Modifiers::COMMAND)]);
        assert_eq!(view.editor.sel.head, 7, "Cmd+Right: end of line");
        frame(&ctx, &mut view, vec![key(Key::ArrowLeft, Modifiers::ALT)]);
        assert_eq!(view.editor.sel.head, 4, "Option+Left: word");
        frame(&ctx, &mut view, vec![key(Key::ArrowDown, Modifiers::COMMAND)]);
        assert_eq!(view.editor.sel.head, 13, "Cmd+Down: end of document");
        frame(&ctx, &mut view, vec![key(Key::Backspace, Modifiers::COMMAND)]);
        assert_eq!(view.editor.text(), "one two\n", "Cmd+Backspace: to line start");
        let mut view = EditorView::new(Editor::with_text("a\nb\nc"));
        frame(&ctx, &mut view, vec![]);
        frame(&ctx, &mut view, vec![key(Key::ArrowDown, Modifiers::ALT)]);
        assert_eq!(view.editor.text(), "b\na\nc", "Option+Down moves the line");
    }

    #[test]
    fn complete_word_lists_candidates_and_accepts_with_enter() {
        let ctx = crate::ui::app::test_ctx();
        let mut view = EditorView::new(Editor::with_text("foobar football fo"));
        view.editor.move_to(18, false);
        frame(&ctx, &mut view, vec![]);
        frame(&ctx, &mut view, vec![key(Key::Enter, Modifiers::COMMAND)]);
        assert_eq!(view.completion.as_ref().map(|c| c.items.clone()), Some(vec!["foobar".to_string(), "football".to_string()]));
        frame(&ctx, &mut view, vec![key(Key::ArrowDown, Modifiers::NONE), key(Key::Enter, Modifiers::NONE)]);
        assert!(view.completion.is_none());
        assert_eq!(view.editor.text(), "foobar football football");
        // A single candidate is inserted directly; Escape-like keys close the list.
        let mut v2 = EditorView::new(Editor::with_text("alpha al"));
        v2.editor.move_to(8, false);
        frame(&ctx, &mut v2, vec![]);
        frame(&ctx, &mut v2, vec![key(Key::Enter, Modifiers::COMMAND)]);
        assert_eq!(v2.editor.text(), "alpha alpha");
    }

    fn pointer(pos: Pos2) -> Event {
        Event::PointerMoved(pos)
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
    }

    #[test]
    fn column_mode_drag_marks_rows_and_typing_edits_every_row() {
        let ctx = crate::ui::app::test_ctx();
        let mut view = EditorView::new(Editor::with_text("abcd\nabcd\nabcd\nabcd"));
        view.column_mode = true;
        frame(&ctx, &mut view, vec![]);
        frame(&ctx, &mut view, vec![]);
        let (a, b) = (Pos2::new(40.0, 12.0), Pos2::new(70.0, 45.0));
        frame(&ctx, &mut view, vec![pointer(a), button(a, true)]);
        frame(&ctx, &mut view, vec![pointer(b)]);
        frame(&ctx, &mut view, vec![pointer(b)]);
        frame(&ctx, &mut view, vec![button(b, false)]);
        let c = view.editor.column.expect("a column selection exists after the drag");
        assert!(c.rows().1 > c.rows().0, "several rows marked: {c:?}");
        let rows = c.rows();
        frame(&ctx, &mut view, vec![Event::Text("Z".into())]);
        let text = view.editor.text();
        let with_z = text.lines().filter(|l| l.contains('Z')).count();
        assert_eq!(with_z, rows.1 - rows.0 + 1, "{text:?}");
        frame(&ctx, &mut view, vec![key(Key::Backspace, Modifiers::NONE)]);
        assert!(!view.editor.text().contains('Z'));
        let alt_shift = Modifiers { alt: true, shift: true, ctrl: crate::ui::MAC, ..Default::default() };
        frame(&ctx, &mut view, vec![key(Key::ArrowDown, alt_shift), key(Key::ArrowRight, alt_shift)]);
        frame(&ctx, &mut view, vec![Event::Paste("1\n2".into()), key(Key::Escape, Modifiers::NONE)]);
        assert!(view.editor.column.is_none());
        frame(&ctx, &mut view, vec![key(Key::Z, Modifiers::COMMAND)]);
    }

    #[test]
    fn a_click_in_column_mode_makes_a_vertical_caret_and_a_drag_extends_it() {
        let ctx = crate::ui::app::test_ctx();
        let mut view = EditorView::new(Editor::with_text("abcd\nabcd\nabcd\nabcd"));
        view.column_mode = true;
        frame(&ctx, &mut view, vec![]);
        frame(&ctx, &mut view, vec![]);
        // A quick click (press and release in separate single frames, no movement).
        let a = Pos2::new(40.0, 12.0);
        frame(&ctx, &mut view, vec![pointer(a), button(a, true)]);
        frame(&ctx, &mut view, vec![button(a, false)]);
        let c = view.editor.column.expect("the click marks a column");
        assert_eq!(c.rows().0, c.rows().1, "one row");
        assert!(!view.editor.column_has_width());
        frame(&ctx, &mut view, vec![Event::Text("X".into())]);
        assert_eq!(view.editor.text().matches('X').count(), 1);
        // Drag down over more rows: the same column on every row, typing inserts on all.
        let b = Pos2::new(a.x, 45.0);
        frame(&ctx, &mut view, vec![pointer(a), button(a, true)]);
        frame(&ctx, &mut view, vec![pointer(b)]);
        frame(&ctx, &mut view, vec![pointer(b)]);
        frame(&ctx, &mut view, vec![button(b, false)]);
        let rows = view.editor.column.expect("box").rows();
        assert!(rows.1 > rows.0);
        frame(&ctx, &mut view, vec![Event::Text("Y".into())]);
        let n = view.editor.text().matches('Y').count();
        assert_eq!(n, rows.1 - rows.0 + 1);
        frame(&ctx, &mut view, vec![key(Key::Delete, Modifiers::NONE)]);
        frame(&ctx, &mut view, vec![key(Key::Backspace, Modifiers::NONE)]);
        assert_eq!(view.editor.text().matches('Y').count(), 0, "Backspace removed the Y on every row");
    }

    #[test]
    fn typing_keys_keep_the_column_and_text_goes_to_every_row() {
        let ctx = crate::ui::app::test_ctx();
        let mut view = EditorView::new(Editor::with_text("abcd\nabcd\nabcd"));
        frame(&ctx, &mut view, vec![]);
        let alt_shift = Modifiers { alt: true, shift: true, ctrl: crate::ui::MAC, ..Default::default() };
        view.editor.move_to(1, false);
        frame(&ctx, &mut view, vec![key(Key::ArrowDown, alt_shift), key(Key::ArrowDown, alt_shift)]);
        assert!(view.editor.column.is_some());
        // What a real keyboard sends: the key press, then the text.
        frame(&ctx, &mut view, vec![key(Key::X, Modifiers::NONE), Event::Text("x".into())]);
        frame(&ctx, &mut view, vec![key(Key::Y, Modifiers::SHIFT), Event::Text("Y".into())]);
        assert!(view.editor.column.is_some(), "the box survives typing");
        assert_eq!(view.editor.text(), "axYbcd\naxYbcd\naxYbcd");
        frame(&ctx, &mut view, vec![key(Key::ArrowLeft, Modifiers::NONE)]);
        assert!(view.editor.column.is_none(), "arrows leave the box");
    }

    #[test]
    fn plain_click_drops_the_old_selection_and_escape_unselects() {
        let ctx = crate::ui::app::test_ctx();
        let mut view = EditorView::new(Editor::with_text("abcd efgh\nsecond line"));
        frame(&ctx, &mut view, vec![]);
        frame(&ctx, &mut view, vec![]);
        frame(&ctx, &mut view, vec![key(Key::A, Modifiers::COMMAND)]);
        assert!(!view.editor.sel.is_empty());
        let p = Pos2::new(40.0, 12.0);
        frame(&ctx, &mut view, vec![pointer(p), button(p, true)]);
        frame(&ctx, &mut view, vec![button(p, false)]);
        assert!(view.editor.sel.is_empty(), "a click must not extend the old selection: {:?}", view.editor.sel);
        frame(&ctx, &mut view, vec![key(Key::A, Modifiers::COMMAND)]);
        frame(&ctx, &mut view, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(view.editor.sel.is_empty());
    }

    #[test]
    fn view_marks_and_bookmark_margin_render_and_margin_click_toggles() {
        let ctx = crate::ui::app::test_ctx();
        let mut view = EditorView::new(Editor::with_text("foo bar foo\r\n\tfoo\nlast foo"));
        view.opts = ViewOptions { whitespace: true, eol: true, current_line: true, long_line: 5, occurrences: true, ..ViewOptions::default() };
        view.highlight = true;
        frame(&ctx, &mut view, vec![]);
        frame(&ctx, &mut view, vec![key(Key::ArrowRight, Modifiers::NONE)]);
        view.editor.toggle_bookmark(1);
        frame(&ctx, &mut view, vec![]);
        // Click into the margin (left 16 px) of line 3: toggles its bookmark, caret stays.
        let before = view.editor.sel;
        let p = Pos2::new(6.0, 5.0);
        frame(&ctx, &mut view, vec![pointer(p), button(p, true)]);
        frame(&ctx, &mut view, vec![button(p, false)]);
        assert_eq!(view.editor.bookmarks, [0, 1]);
        assert_eq!(view.editor.sel, before);
    }

    #[test]
    fn wrap_rows_break_after_spaces_cut_long_words_and_honour_tabs() {
        assert_eq!(wrap_rows("short", 10), [(0, 5, 0)]);
        assert_eq!(wrap_rows("aaa bbb ccc", 8), [(0, 8, 0), (8, 11, 0)]);
        assert_eq!(wrap_rows("abcdefghij", 4), [(0, 4, 0), (4, 8, 0), (8, 10, 0)]);
        // Hanging indent: continuation rows start at the indent of the line.
        assert_eq!(wrap_rows("  ab cd ef gh", 8), [(0, 8, 0), (8, 13, 2)]);
        assert_eq!(wrap_rows("\tab cd ef", 8)[1].2, 4, "a tab indent of 4");
        assert_eq!(wrap_rows("        x yyyyyy", 10)[1].2, 0, "an indent wider than half the width is dropped");
        assert_eq!(wrap_rows("", 4), [(0, 0, 0)]);
        // A tab is as wide as to the next stop and moves following text to the next row if it does not fit.
        let rows = wrap_rows("ab\tcd ef", 5);
        assert!(rows.len() >= 2 && rows.iter().all(|&(a, b, _)| a < b), "{rows:?}");
        assert_eq!(rows.last().unwrap().1, 8);
        // Every char belongs to exactly one row, in order.
        let rows = wrap_rows("héllo wörld € and more words here", 7);
        let mut at = 0;
        for &(a, b, _) in &rows {
            assert_eq!(a, at);
            at = b;
        }
        assert_eq!(at, 33);
    }

    #[test]
    fn markdown_keys_continue_lists_walk_table_cells_and_toggle_tasks() {
        let ctx = crate::ui::app::test_ctx();
        let mut view = EditorView::new(Editor::with_text("- [ ] one"));
        view.markdown = true;
        frame(&ctx, &mut view, vec![]);
        view.editor.move_to(9, false);
        frame(&ctx, &mut view, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(view.editor.text().replace("\r\n", "\n"), "- [ ] one\n- [ ] ");
        frame(&ctx, &mut view, vec![key(Key::Tab, Modifiers::NONE)]);
        assert!(view.editor.text().contains("    - [ ] "), "Tab nests the item: {:?}", view.editor.text());
        view.editor.move_to(0, false);
        frame(&ctx, &mut view, vec![key(Key::Enter, Modifiers::COMMAND)]);
        assert!(view.editor.text().starts_with("- [x] one"), "Ctrl+Enter ticks the task");
        // Plain documents keep the normal Enter and Tab.
        let mut plain = EditorView::new(Editor::with_text("- a"));
        plain.editor.move_to(3, false);
        frame(&ctx, &mut plain, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(plain.editor.text().replace("\r\n", "\n"), "- a\n");
        // Table: Tab walks to the next cell.
        let mut t = EditorView::new(Editor::with_text("| a | b |\n| - | - |\n| 1 | 2 |"));
        t.markdown = true;
        frame(&ctx, &mut t, vec![]);
        t.editor.move_to(2, false);
        frame(&ctx, &mut t, vec![key(Key::Tab, Modifiers::NONE)]);
        let (a, b) = t.editor.sel.range();
        assert_eq!(t.editor.text().chars().skip(a).take(b - a).collect::<String>(), "b");
    }

    #[test]
    fn wrapped_rows_hang_at_the_indent_and_home_end_work_by_row() {
        let ctx = crate::ui::app::test_ctx();
        let text = format!("    {}", "word ".repeat(80));
        let mut view = EditorView::new(Editor::with_text(&text));
        view.wrap = true;
        frame(&ctx, &mut view, vec![]);
        frame(&ctx, &mut view, vec![]);
        assert!(view.total_rows() > 2);
        let (_, c0, c1, col0, last) = view.row_meta(1);
        assert!(c0 > 0 && c1 > c0 && !last);
        assert_eq!(col0, 4, "continuation rows start at the indent");
        // Caret in the middle of row 1: Home goes to the row start, End to just before its break.
        view.editor.move_to(c0 + 5, false);
        frame(&ctx, &mut view, vec![key(Key::Home, Modifiers::NONE)]);
        assert_eq!(view.editor.sel.head, c0);
        frame(&ctx, &mut view, vec![key(Key::End, Modifiers::NONE)]);
        assert_eq!(view.editor.sel.head, c1 - 1);
        // First row: smart Home to the first text, End to the row end.
        view.editor.move_to(8, false);
        frame(&ctx, &mut view, vec![key(Key::Home, Modifiers::NONE)]);
        assert_eq!(view.editor.sel.head, 4);
        frame(&ctx, &mut view, vec![key(Key::End, Modifiers::SHIFT)]);
        assert!(view.editor.sel.head > 4 && !view.editor.sel.is_empty());
    }

    #[test]
    fn word_wrap_view_moves_by_rows_hits_rows_and_survives_edits() {
        let ctx = crate::ui::app::test_ctx();
        let long = "word ".repeat(60); // 300 chars: many rows at 800 px width? make it longer
        let text = format!("{long}{long}{long}\nsecond line\n{long}");
        let mut view = EditorView::new(Editor::with_text(&text));
        view.wrap = true;
        view.line_numbers = true;
        view.opts = ViewOptions { whitespace: true, eol: true, current_line: true, long_line: 5, occurrences: true, ..ViewOptions::default() };
        frame(&ctx, &mut view, vec![]);
        frame(&ctx, &mut view, vec![]);
        assert!(view.wrap_on());
        let rows_before = view.total_rows();
        assert!(rows_before > 3 + 1 + 1, "long lines wrap into several rows: {rows_before}");
        // Down moves one visual row, staying inside the first line.
        frame(&ctx, &mut view, vec![key(Key::ArrowDown, Modifiers::NONE)]);
        let p = view.editor.sel.head;
        assert!(p > 0 && view.editor.line_of(p) == 0, "caret {p}");
        frame(&ctx, &mut view, vec![key(Key::ArrowUp, Modifiers::NONE)]);
        assert_eq!(view.editor.sel.head, 0);
        // Page down and back, selection extension and typing never panic.
        frame(&ctx, &mut view, vec![key(Key::PageDown, Modifiers::NONE), key(Key::ArrowDown, Modifiers::SHIFT)]);
        frame(&ctx, &mut view, vec![Event::Text("X".into())]);
        frame(&ctx, &mut view, vec![key(Key::Z, Modifiers::COMMAND)]);
        // A click on the second visual row places the caret inside line 0.
        let c = Pos2::new(120.0, 12.0 + 14.0 * 1.4);
        frame(&ctx, &mut view, vec![pointer(c), button(c, true)]);
        frame(&ctx, &mut view, vec![button(c, false)]);
        assert_eq!(view.editor.line_of(view.editor.sel.head), 0);
        assert!(view.editor.sel.head > 20, "caret on a continuation row: {}", view.editor.sel.head);
        // Turning wrap off restores one row per line.
        view.wrap = false;
        frame(&ctx, &mut view, vec![]);
        assert_eq!(view.total_rows(), view.editor.line_count());
    }

    #[test]
    fn folding_hides_rows_skips_them_when_moving_and_reopens_at_the_caret() {
        let ctx = crate::ui::app::test_ctx();
        let text = "fn a() {\n    one;\n    two;\n}\nfn b() {\n    three;\n}\n";
        let mut view = EditorView::new(Editor::with_text(text));
        view.line_numbers = true;
        view.opts = ViewOptions { indent_guides: true, match_braces: true, folding: true, whitespace: true, eol: true, ..ViewOptions::default() };
        frame(&ctx, &mut view, vec![]);
        frame(&ctx, &mut view, vec![]);
        assert_eq!(view.total_rows(), 8);
        view.toggle_fold_at_caret(); // caret on line 0: fold fn a
        frame(&ctx, &mut view, vec![]);
        assert_eq!(view.editor.folds, [0]);
        assert_eq!(view.total_rows(), 6, "two body lines are hidden");
        // Down from the header lands on the closing brace line (3), not the hidden body.
        frame(&ctx, &mut view, vec![key(Key::ArrowDown, Modifiers::NONE)]);
        assert_eq!(view.editor.line_of(view.editor.sel.head), 3);
        // A caret placed inside the folded block (e.g. by search) opens it.
        view.editor.goto_line(2, 1);
        frame(&ctx, &mut view, vec![]);
        assert!(view.editor.folds.is_empty());
        assert_eq!(view.total_rows(), 8);
        // Fold all / expand all, and folds follow inserted lines.
        view.toggle_all_folds();
        assert_eq!(view.editor.folds.len(), 2);
        frame(&ctx, &mut view, vec![]);
        assert!(view.editor.folds.iter().all(|&h| view.editor.line_of(view.editor.sel.head) != h + 1));
        view.toggle_all_folds();
        assert!(view.editor.folds.is_empty());
        // Wrap and folds together never panic.
        view.wrap = true;
        view.toggle_fold_at_caret();
        frame(&ctx, &mut view, vec![key(Key::ArrowDown, Modifiers::NONE), key(Key::ArrowUp, Modifiers::NONE), key(Key::PageDown, Modifiers::NONE)]);
        frame(&ctx, &mut view, vec![Event::Text("x".into()), key(Key::Z, Modifiers::COMMAND)]);
    }

    #[test]
    fn clicking_the_fold_marker_folds_and_unfolds() {
        let ctx = crate::ui::app::test_ctx();
        let mut view = EditorView::new(Editor::with_text("fn a() {\n    one;\n    two;\n}\nlast\n"));
        view.line_numbers = true;
        frame(&ctx, &mut view, vec![]);
        frame(&ctx, &mut view, vec![]);
        let p = Pos2::new(61.0, 14.0);
        frame(&ctx, &mut view, vec![pointer(p), button(p, true)]);
        frame(&ctx, &mut view, vec![button(p, false)]);
        assert_eq!(view.editor.folds, [0], "marker click folds the header");
        frame(&ctx, &mut view, vec![pointer(p), button(p, true)]);
        frame(&ctx, &mut view, vec![button(p, false)]);
        assert!(view.editor.folds.is_empty());
    }

    #[test]
    fn random_key_storm_never_panics() {
        let ctx = crate::ui::app::test_ctx();
        let mut view = EditorView::new(Editor::with_text("héllo wörld\r\n\tline two €\n\nlast"));
        frame(&ctx, &mut view, vec![]);
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let keys = [Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown, Key::Home, Key::End, Key::Backspace, Key::Delete, Key::Enter, Key::Tab, Key::A, Key::Z, Key::Y, Key::PageUp, Key::PageDown];
        for _ in 0..600 {
            let mut events = Vec::new();
            for _ in 0..(next() % 4) {
                let r = next();
                let mods = Modifiers { shift: r & 1 == 1, command: r & 2 == 2, ctrl: r & 2 == 2, ..Modifiers::NONE };
                match r % 7 {
                    0 => events.push(Event::Text(["a", "é", "😀", " ", "x y"][(r >> 8) as usize % 5].to_owned())),
                    1 => events.push(Event::Paste("p\r\nq\rr".to_owned())),
                    _ => events.push(key(keys[(r >> 4) as usize % keys.len()], mods)),
                }
            }
            frame(&ctx, &mut view, events);
        }
    }
}
