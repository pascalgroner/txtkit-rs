//! The grid view of a CSV or TSV tab: one cell per field, edited in place. The text stays the
//! document: every change is written back into it, so undo, save and the CSV commands keep working.
//! Only the rows in view are drawn, so very long tables stay fast.

use super::*;
use crate::core::csvgrid::Grid;
use egui::{Align2, Color32, Key, Modifiers, Rect, Sense, Stroke, Vec2};

/// A click or drag on the grid: kind 0 cell, 1 row number, 2 header (column), 3 corner.
struct Pick {
    r: usize,
    c: usize,
    kind: u8,
    double: bool,
    extend: bool,
    drag: bool,
    secondary: bool,
}

/// A choice in the context menu of the grid.
#[derive(Clone, Copy, PartialEq)]
enum Menu {
    RowAbove,
    RowBelow,
    ColLeft,
    ColRight,
    DeleteRows,
    DeleteCols,
    Copy,
    Cut,
    Paste,
    PasteBefore,
    PasteAfter,
}

/// What the grid view of one tab remembers.
pub(super) struct GridState {
    grid: Grid,
    /// Text revision the grid was read from.
    rev: u64,
    sel: (usize, usize),
    /// The other corner of the selected block (the same as `sel` for one cell).
    anchor: (usize, usize),
    /// The cell being edited and its text.
    edit: Option<((usize, usize), String)>,
    focus_edit: bool,
    /// Column sorted last and whether downwards.
    sorted: Option<(usize, bool)>,
    follow: bool,
    problem: Option<String>,
    chars: Vec<usize>,
    /// A row or column command from the bar: 0 row insert, 1 row delete, 2 column insert, 3 column delete.
    pending: Option<i32>,
    /// The last block copied in the grid, for Paste Before and Paste After.
    clip: String,
}

impl GridState {
    /// The selected block: first and last cell.
    fn block(&self) -> ((usize, usize), (usize, usize)) {
        ((self.sel.0.min(self.anchor.0), self.sel.1.min(self.anchor.1)), (self.sel.0.max(self.anchor.0), self.sel.1.max(self.anchor.1)))
    }

    fn read(text: &str, rev: u64, old: Option<&GridState>) -> GridState {
        let (grid, problem) = match Grid::load(text) {
            Ok(g) => (g, None),
            Err(e) => (Grid::default(), Some(format!("Line {}: {}", e.line, e.what))),
        };
        let chars = grid.widths(2000);
        let sel = old.map_or((0, 0), |o| (o.sel.0.min(grid.rows().saturating_sub(1)), o.sel.1.min(grid.cols().saturating_sub(1))));
        GridState { grid, rev, sel, anchor: sel, edit: None, focus_edit: false, sorted: old.and_then(|o| o.sorted), follow: false, problem, chars, pending: None, clip: old.map_or_else(String::new, |o| o.clip.clone()) }
    }
}

impl App {
    pub(super) fn grid_is_on(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|t| t.grid.is_some()) && self.active_is_csv()
    }

    /// Switch the active CSV tab between the text and the grid.
    pub(super) fn toggle_grid(&mut self) {
        if !self.active_is_csv() {
            return self.say("The grid shows CSV and TSV documents");
        }
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        if t.grid.take().is_none() {
            t.grid = Some(Box::new(GridState::read(&t.view.editor.text(), t.view.editor.revision(), None)));
        } else {
            t.view.want_focus = true;
        }
    }

    /// Write the grid back as the text of tab `a`.
    fn grid_write(&mut self, a: usize, gs: &mut GridState) {
        let t = &mut self.tabs[a];
        let eol = t.view.editor.doc.meta.eol.as_str();
        let text = gs.grid.to_text().replace("\r\n", "\n").replace('\n', eol);
        let e = &mut t.view.editor;
        e.select_range(0, e.len());
        e.insert(&text);
        e.select_range(0, 0);
        gs.rev = e.revision();
        gs.chars = gs.grid.widths(2000);
    }

    fn grid_commit(&mut self, a: usize, gs: &mut GridState) {
        if let Some(((r, c), text)) = gs.edit.take() {
            if gs.grid.set(r, c, &text) {
                self.grid_write(a, gs);
            }
        }
    }

    pub(super) fn show_grid(&mut self, ui: &mut egui::Ui, a: usize) {
        let Some(mut gs) = self.tabs[a].grid.take() else { return };
        let rev = self.tabs[a].view.editor.revision();
        if gs.rev != rev {
            gs = Box::new(GridState::read(&self.tabs[a].view.editor.text(), rev, Some(&gs)));
        }
        let ctx = ui.ctx().clone();
        if let Some(act) = gs.pending.take() {
            let (r, c) = gs.sel;
            self.grid_edit_structure(a, &mut gs, Some(act), r, c);
        }
        if let Some(p) = gs.problem.clone() {
            ui.label(format!("The grid cannot show this text: {p}"));
        } else {
            self.grid_table(ui, &ctx, a, &mut gs);
        }
        self.tabs[a].grid = Some(gs);
    }

    /// Do a choice of the context menu on the selected block.
    fn grid_menu(&mut self, a: usize, gs: &mut GridState, m: Menu, ctx: &egui::Context) {
        let ((r0, c0), (r1, c1)) = gs.block();
        let (rows, cols) = (gs.grid.rows(), gs.grid.cols());
        let whole_rows = c0 == 0 && c1 == cols - 1;
        match m {
            Menu::RowAbove | Menu::RowBelow => {
                let at = if m == Menu::RowAbove { r0 } else { r1 + 1 };
                for _ in r0..=r1 {
                    gs.grid.insert_row(at);
                }
                (gs.anchor, gs.sel) = ((at, c0), (at + r1 - r0, c1));
            }
            Menu::ColLeft | Menu::ColRight => {
                let at = if m == Menu::ColLeft { c0 } else { c1 + 1 };
                for _ in c0..=c1 {
                    gs.grid.insert_col(at);
                }
                (gs.anchor, gs.sel) = ((r0, at), (r1, at + c1 - c0));
            }
            Menu::DeleteRows => return self.grid_edit_structure(a, gs, Some(1), 0, 0),
            Menu::DeleteCols => return self.grid_edit_structure(a, gs, Some(3), 0, 0),
            Menu::Copy | Menu::Cut => {
                gs.clip = gs.grid.block_text((r0, c0), (r1, c1));
                ctx.copy_text(gs.clip.clone());
                if m == Menu::Cut {
                    return self.grid_edit_structure(a, gs, Some(if whole_rows { 1 } else { 3 }), 0, 0);
                }
                return;
            }
            Menu::Paste => {
                if !gs.grid.paste((r0, c0), (r1, c1), &gs.clip.clone()) {
                    return;
                }
            }
            Menu::PasteBefore | Menu::PasteAfter => {
                let clip = gs.clip.clone();
                if whole_rows {
                    let at = if m == Menu::PasteBefore { r0 } else { r1 + 1 };
                    let n = gs.grid.insert_rows_text(at, &clip);
                    (gs.anchor, gs.sel) = ((at, 0), (at + n - 1, gs.grid.cols().saturating_sub(1)));
                } else {
                    let at = if m == Menu::PasteBefore { c0 } else { c1 + 1 };
                    let n = gs.grid.insert_cols_text(at, &clip);
                    (gs.anchor, gs.sel) = ((0, at), (rows - 1, at + n.max(1) - 1));
                }
            }
        }
        gs.follow = true;
        self.grid_write(a, gs);
    }

    fn grid_edit_structure(&mut self, a: usize, gs: &mut GridState, act: Option<i32>, r: usize, c: usize) {
        let Some(act) = act else { return };
        let _ = (r, c);
        self.grid_commit(a, gs);
        let ((r0, c0), (r1, c1)) = gs.block();
        match act {
            0 => {
                for _ in r0..=r1 {
                    gs.grid.insert_row(r1 + 1);
                }
                gs.sel.0 = r1 + 1;
            }
            1 => {
                for k in (r0..=r1).rev() {
                    gs.grid.delete_row(k);
                }
                gs.sel.0 = r0.min(gs.grid.rows().saturating_sub(1));
            }
            2 => {
                for _ in c0..=c1 {
                    gs.grid.insert_col(c1 + 1);
                }
                gs.sel.1 = c1 + 1;
            }
            3 => {
                for k in (c0..=c1).rev() {
                    gs.grid.delete_col(k);
                }
                gs.sel.1 = c0.min(gs.grid.cols().saturating_sub(1));
            }
            _ => {
                gs.grid.sort(gs.sel.1, act == 5);
                gs.sorted = Some((gs.sel.1, act == 5));
            }
        }
        gs.anchor = gs.sel;
        gs.follow = true;
        self.grid_write(a, gs);
    }

    fn grid_table(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, a: usize, gs: &mut GridState) {
        let font = egui::FontId::monospace(14.0 * self.zoom as f32 / 100.0);
        let cw = ctx.fonts(|f| f.glyph_width(&font, '0'));
        let (rh, pad) = (font.size + 8.0, 8.0);
        let (rows, cols) = (gs.grid.rows(), gs.grid.cols());
        if rows == 0 || cols == 0 {
            ui.label("The table is empty. Type in the text, or press Row + to start.");
            return;
        }
        let numw = cw * (rows.to_string().len() as f32 + 1.0) + pad;
        let widths: Vec<f32> = (0..cols).map(|c| gs.chars.get(c).copied().unwrap_or(3) as f32 * cw + 2.0 * pad).collect();
        let starts: Vec<f32> = widths.iter().scan(numw, |x, w| { let s = *x; *x += w; Some(s) }).collect();
        let total = Vec2::new(numw + widths.iter().sum::<f32>(), rh * rows as f32);

        // Keys of the cell being edited, taken before the text field sees them.
        let mut leave: Option<(i32, i32)> = None;
        let mut cancel = false;
        if gs.edit.is_some() {
            ctx.input_mut(|i| {
                if i.consume_key(Modifiers::NONE, Key::Enter) {
                    leave = Some((1, 0));
                } else if i.consume_key(Modifiers::SHIFT, Key::Tab) {
                    leave = Some((0, -1));
                } else if i.consume_key(Modifiers::NONE, Key::Tab) {
                    leave = Some((0, 1));
                } else if i.consume_key(Modifiers::NONE, Key::Escape) {
                    cancel = true;
                }
            });
        }
        // Keys of the selected cell.
        let mut step: Option<(i32, i32)> = leave;
        let mut start: Option<String> = None;
        let mut put: Option<String> = None;
        let mut history: Option<bool> = None;
        let mut extend = false;
        if gs.edit.is_none() && !ctx.wants_keyboard_input() && self.dialog.is_none() {
            let (r, c) = gs.sel;
            ctx.input_mut(|i| {
                for (key, d) in [(Key::ArrowDown, (1, 0)), (Key::ArrowUp, (-1, 0)), (Key::ArrowLeft, (0, -1)), (Key::ArrowRight, (0, 1)), (Key::Enter, (1, 0)), (Key::PageDown, (20, 0)), (Key::PageUp, (-20, 0))] {
                    if i.consume_key(Modifiers::NONE, key) {
                        step = Some(d);
                    } else if key != Key::Enter && i.consume_key(Modifiers::SHIFT, key) {
                        step = Some(d);
                        extend = true;
                    }
                }
                if i.consume_key(Modifiers::COMMAND, Key::A) {
                    gs.anchor = (0, 0);
                    gs.sel = (rows - 1, cols - 1);
                }
                if i.consume_key(Modifiers::NONE, Key::Tab) {
                    step = Some((0, 1));
                }
                if i.consume_key(Modifiers::SHIFT, Key::Tab) {
                    step = Some((0, -1));
                }
                if i.consume_key(Modifiers::NONE, Key::Home) {
                    gs.sel.1 = 0;
                    gs.follow = true;
                }
                if i.consume_key(Modifiers::NONE, Key::F2) {
                    start = Some(gs.grid.cell(r, c).to_owned());
                }
                if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) {
                    history = Some(false);
                } else if i.consume_key(Modifiers::COMMAND, Key::Z) {
                    history = Some(true);
                }
                if i.consume_key(Modifiers::NONE, Key::Delete) {
                    put = Some(String::new());
                }
                let mut typed = String::new();
                for e in &i.events {
                    match e {
                        egui::Event::Text(t) if !t.chars().all(char::is_control) => typed.push_str(t),
                        egui::Event::Paste(p) => put = Some(p.clone()),
                        egui::Event::Copy | egui::Event::Cut => {
                            let (f, t) = gs.block();
                            gs.clip = gs.grid.block_text(f, t);
                            ctx.copy_text(gs.clip.clone());
                            if matches!(e, egui::Event::Cut) {
                                put = Some(String::new());
                            }
                        }
                        _ => {}
                    }
                }
                if !typed.is_empty() {
                    start = Some(typed);
                }
            });
            if let Some(undo) = history {
                let e = &mut self.tabs[a].view.editor;
                if if undo { e.undo() } else { e.redo() } {
                    gs.rev = 0;
                }
            }
            // Delete and paste change the cell at once.
            if let Some(text) = put {
                let (f, t) = gs.block();
                if gs.grid.paste(f, t, &text) {
                    self.grid_write(a, gs);
                }
            }
        }
        if cancel {
            gs.edit = None;
        }
        if let Some((dr, dc)) = step {
            self.grid_commit(a, gs);
            gs.sel.0 = (gs.sel.0 as i64 + i64::from(dr)).clamp(0, rows as i64 - 1) as usize;
            gs.sel.1 = (gs.sel.1 as i64 + i64::from(dc)).clamp(0, cols as i64 - 1) as usize;
            if !extend {
                gs.anchor = gs.sel;
            }
            gs.follow = true;
        }
        if let (Some(text), None) = (start, &gs.edit) {
            gs.edit = Some((gs.sel, text));
            gs.focus_edit = true;
        }

        let colors = self.view_colors;
        let text_col = ui.visuals().text_color();
        let line_col = Color32::from_rgba_unmultiplied(text_col.r(), text_col.g(), text_col.b(), 28);
        let sel_now = gs.sel;
        let block = gs.block();
        let prefs = self.settings.csv.clone();
        let tint = |k: f32| Color32::from_rgba_unmultiplied(text_col.r(), text_col.g(), text_col.b(), (f32::from(prefs.grid_shade.min(10)) * k) as u8);
        let mut clicked: Option<Pick> = None;
        let mut edit_text: Option<((usize, usize), String)> = gs.edit.clone();
        let mut edit_lost = false;
        let mut menu: Option<Menu> = None;
        egui::ScrollArea::both().auto_shrink([false; 2]).show_viewport(ui, |ui, vp| {
            let (rect, resp) = ui.allocate_exact_size(total.max(vp.size()), Sense::click_and_drag());
            let clip = ui.clip_rect();
            let cell_rect = |r: usize, c: usize| {
                let y = if r == 0 { rect.top() + vp.min.y } else { rect.top() + r as f32 * rh };
                Rect::from_min_size(egui::pos2(rect.left() + starts[c], y), Vec2::new(widths[c], rh))
            };
            if gs.follow {
                gs.follow = false;
                let mut want = Rect::from_min_size(egui::pos2(rect.left() + starts[sel_now.1], rect.top() + sel_now.0 as f32 * rh), Vec2::new(widths[sel_now.1], rh));
                if sel_now.0 > 0 {
                    want.min.y -= rh;
                }
                ui.scroll_to_rect(want, None);
            }
            let first = ((vp.min.y / rh) as usize).max(1);
            let last = (((vp.max.y / rh) as usize) + 2).min(rows);
            let (c0, c1) = (starts.partition_point(|&s| s + 1.0 < vp.min.x + numw).saturating_sub(1), starts.partition_point(|&s| s < vp.max.x));
            let p = ui.painter().with_clip_rect(clip);
            let draw_row = |r: usize| {
                let y = if r == 0 { rect.top() + vp.min.y } else { rect.top() + r as f32 * rh };
                let band = Rect::from_min_size(egui::pos2(rect.left(), y), Vec2::new(total.x, rh));
                if r == 0 {
                    p.rect_filled(band.intersect(Rect::from_min_max(egui::pos2(rect.left() + vp.min.x, y), egui::pos2(rect.left() + vp.max.x, y + rh))), 0.0, tint(1.5));
                } else if prefs.grid_rows && r.is_multiple_of(2) {
                    p.rect_filled(band, 0.0, tint(1.0));
                }
                let numr = Rect::from_min_size(egui::pos2(rect.left() + vp.min.x, y), Vec2::new(numw, rh));
                p.rect_filled(numr, 0.0, ui.visuals().panel_fill);
                p.text(egui::pos2(numr.right() - pad / 2.0, y + rh / 2.0), Align2::RIGHT_CENTER, r.to_string(), font.clone(), text_col.gamma_multiply(0.5));
                for c in c0..c1.min(cols) {
                    let cr = cell_rect(r, c);
                    let cell = p.with_clip_rect(cr.intersect(clip));
                    if prefs.grid_cols && !c.is_multiple_of(2) && r > 0 {
                        p.rect_filled(cr.intersect(clip), 0.0, tint(1.0));
                    }
                    let shown = gs.grid.cell(r, c).lines().next().unwrap_or("");
                    let col = if r == 0 { text_col } else { colors.syntax[(c % 5) + 2] };
                    if r == 0 {
                        let mark = match gs.sorted { Some((sc, d)) if sc == c => if d { " \u{25BC}" } else { " \u{25B2}" }, _ => "" };
                        cell.text(egui::pos2(cr.left() + pad, cr.center().y), Align2::LEFT_CENTER, format!("{shown}{mark}"), egui::FontId::monospace(font.size), col);
                    } else {
                        cell.text(egui::pos2(cr.left() + pad, cr.center().y), Align2::LEFT_CENTER, shown, font.clone(), col);
                    }
                    p.line_segment([cr.right_top(), cr.right_bottom()], Stroke::new(1.0_f32, line_col));
                }
                p.line_segment([band.left_bottom().max(egui::pos2(rect.left() + vp.min.x, y + rh)), egui::pos2(rect.left() + vp.max.x, y + rh)], Stroke::new(1.0_f32, line_col));
            };
            for r in first..last {
                draw_row(r);
            }
            draw_row(0);
            let ((r0, b0), (r1, b1)) = block;
            if (r0, b0) != (r1, b1) {
                let top = rect.top() + r0.max(1) as f32 * rh;
                if r1 >= 1 {
                    let area = Rect::from_min_max(egui::pos2(rect.left() + starts[b0], top), egui::pos2(rect.left() + starts[b1] + widths[b1], rect.top() + (r1 + 1) as f32 * rh));
                    p.rect_filled(area, 0.0, colors.accent.gamma_multiply(0.12));
                }
                if r0 == 0 {
                    for c in b0..=b1 {
                        p.rect_filled(cell_rect(0, c), 0.0, colors.accent.gamma_multiply(0.12));
                    }
                }
            }
            let cr = cell_rect(sel_now.0, sel_now.1);
            p.rect_filled(cr, 0.0, colors.accent.gamma_multiply(0.15));
            if (r0, b0) != (r1, b1) {
                let y0 = if r0 == 0 { rect.top() + vp.min.y } else { rect.top() + r0 as f32 * rh };
                let y1 = if r1 == 0 { rect.top() + vp.min.y + rh } else { rect.top() + (r1 + 1) as f32 * rh };
                let outer = Rect::from_min_max(egui::pos2(rect.left() + starts[b0], y0), egui::pos2(rect.left() + starts[b1] + widths[b1], y1));
                p.rect_stroke(outer, 0.0, Stroke::new(2.5_f32, colors.accent));
                p.rect_stroke(cr, 0.0, Stroke::new(1.0_f32, colors.accent));
            } else {
                p.rect_stroke(cr, 0.0, Stroke::new(2.0_f32, colors.accent));
            }

            if let Some(((r, c), text)) = edit_text.as_mut() {
                let er = cell_rect(*r, *c).shrink(1.0);
                let te = egui::TextEdit::singleline(text).font(font.clone()).frame(false).margin(egui::Margin::symmetric(pad - 1.0, 4.0));
                let r_edit = ui.put(er, te);
                if gs.focus_edit {
                    r_edit.request_focus();
                    gs.focus_edit = false;
                }
                edit_lost = r_edit.lost_focus() || (!r_edit.has_focus() && !gs.focus_edit && r_edit.clicked_elsewhere());
            }
            resp.context_menu(|ui| {
                let whole_rows = block.0 .1 == 0 && block.1 .1 == cols - 1;
                let whole_cols = !whole_rows && block.0 .0 == 0 && block.1 .0 == rows - 1;
                let (nr, nc) = (block.1 .0 - block.0 .0 + 1, block.1 .1 - block.0 .1 + 1);
                let mut item = |ui: &mut egui::Ui, label: String, on: bool, m: Menu| {
                    if ui.add_enabled(on, egui::Button::new(label)).clicked() {
                        menu = Some(m);
                        ui.close_menu();
                    }
                };
                let many = |n: usize, one: &str| if n == 1 { one.to_owned() } else { format!("{one}s ({n})") };
                item(ui, format!("Insert {} above", many(nr, "row")), true, Menu::RowAbove);
                item(ui, format!("Insert {} below", many(nr, "row")), true, Menu::RowBelow);
                item(ui, format!("Insert {} left", many(nc, "column")), true, Menu::ColLeft);
                item(ui, format!("Insert {} right", many(nc, "column")), true, Menu::ColRight);
                ui.separator();
                item(ui, format!("Delete {}", many(nr, "row")), true, Menu::DeleteRows);
                item(ui, format!("Delete {}", many(nc, "column")), true, Menu::DeleteCols);
                ui.separator();
                item(ui, "Copy".into(), true, Menu::Copy);
                item(ui, "Cut (row or column)".into(), whole_rows || whole_cols, Menu::Cut);
                item(ui, "Paste".into(), !gs.clip.is_empty(), Menu::Paste);
                let side = whole_rows || whole_cols;
                let what = if whole_rows { "rows" } else { "columns" };
                item(ui, format!("Paste {what} before"), side && !gs.clip.is_empty(), Menu::PasteBefore);
                item(ui, format!("Paste {what} after"), side && !gs.clip.is_empty(), Menu::PasteAfter);
            });
            if let Some(pos) = resp.interact_pointer_pos() {
                if resp.clicked() || resp.double_clicked() || resp.dragged() || resp.secondary_clicked() {
                    let rel = pos - rect.min;
                    let head = pos.y - clip.top() < rh && vp.min.y > -1.0;
                    let r = if head { 0 } else { ((rel.y / rh) as usize).min(rows - 1) };
                    let c = starts.partition_point(|&s| s <= rel.x).saturating_sub(1).min(cols - 1);
                    let kind = match (rel.x > numw, head) {
                        (true, false) => 0,
                        (true, true) => 2,
                        (false, false) => 1,
                        (false, true) => 3,
                    };
                    let shift = ui.input(|i| i.modifiers.shift);
                    clicked = Some(Pick { r, c, kind, double: resp.double_clicked(), extend: shift || (resp.dragged() && !resp.drag_started()), drag: resp.dragged(), secondary: resp.secondary_clicked() });
                }
            }
        });
        gs.edit = edit_text;
        if let Some(m) = menu {
            self.grid_commit(a, gs);
            self.grid_menu(a, gs, m, ctx);
        }
        if let Some(Pick { r, c, kind, double, extend, drag, secondary }) = clicked {
            if gs.edit.as_ref().is_some_and(|(at, _)| *at != (r, c)) {
                self.grid_commit(a, gs);
            }
            let ((b0, d0), (b1, d1)) = gs.block();
            let inside = match kind {
                0 => (b0..=b1).contains(&r) && (d0..=d1).contains(&c),
                1 => (b0..=b1).contains(&r) && d0 == 0 && d1 == cols - 1,
                2 => (d0..=d1).contains(&c) && b0 == 0 && b1 == rows - 1,
                _ => false,
            };
            if secondary && inside {
                // The menu works on the block that is already selected.
            } else {
            match kind {
                0 => {
                    gs.sel = (r, c);
                    if !extend {
                        gs.anchor = gs.sel;
                    }
                    if double && !drag {
                        gs.edit = Some(((r, c), gs.grid.cell(r, c).to_owned()));
                        gs.focus_edit = true;
                    }
                }
                1 => (gs.anchor, gs.sel) = if extend { (gs.anchor, (r, cols - 1)) } else { ((r, 0), (r, cols - 1)) },
                2 => (gs.anchor, gs.sel) = if extend { (gs.anchor, (rows - 1, c)) } else { ((0, c), (rows - 1, c)) },
                _ => (gs.anchor, gs.sel) = ((0, 0), (rows - 1, cols - 1)),
            }
            }
        } else if edit_lost && step.is_none() {
            self.grid_commit(a, gs);
        }
    }
}

/// Draw a small icon on the left of a bar button: a table of cells, or lines of text.
fn paint_icon(ui: &egui::Ui, r: Rect, grid: bool) {
    let c = ui.visuals().text_color();
    let st = Stroke::new(1.2_f32, c);
    let b = Rect::from_min_size(egui::pos2(r.left() + 7.0, r.center().y - 6.0), Vec2::new(12.0, 12.0));
    let p = ui.painter();
    if grid {
        p.rect_stroke(b, 1.0, st);
        for k in [1.0_f32 / 3.0, 2.0 / 3.0] {
            p.line_segment([egui::pos2(b.left() + b.width() * k, b.top()), egui::pos2(b.left() + b.width() * k, b.bottom())], st);
            p.line_segment([egui::pos2(b.left(), b.top() + b.height() * k), egui::pos2(b.right(), b.top() + b.height() * k)], st);
        }
    } else {
        for (i, w) in [12.0_f32, 8.0, 12.0, 6.0].into_iter().enumerate() {
            let y = b.top() + 1.5 + i as f32 * 3.0;
            p.line_segment([egui::pos2(b.left(), y), egui::pos2(b.left() + w, y)], st);
        }
    }
}

impl App {
    /// The bar of a CSV tab: the Text and Grid switch, then the commands of the chosen view.
    pub(super) fn grid_switch(&mut self, ui: &mut egui::Ui) {
        let on = self.grid_is_on();
        for (grid, label, tip) in [(false, "Text", "Edit the text"), (true, "Grid", "Edit as a table")] {
            let r = ui.add(egui::Button::new(format!("      {label}")).selected(on == grid).min_size(egui::vec2(28.0, 24.0))).on_hover_text(tip);
            paint_icon(ui, r.rect, grid);
            if r.clicked() && on != grid {
                self.toggle_grid();
            }
        }
        ui.separator();
    }

    /// The commands of the grid view.
    pub(super) fn grid_commands(&mut self, ui: &mut egui::Ui) {
        let a = self.active;
        let Some(t) = self.tabs.get_mut(a) else { return };
        let Some(gs) = t.grid.as_mut() else { return };
        let ok = gs.problem.is_none();
        for (label, tip, what) in [("Row +", "Insert rows below the selection", 0), ("Row \u{2212}", "Delete the selected rows", 1), ("Column +", "Insert columns right of the selection", 2), ("Column \u{2212}", "Delete the selected columns", 3)] {
            if ui.add_enabled(ok, egui::Button::new(label).min_size(egui::vec2(28.0, 24.0))).on_hover_text(tip).clicked() {
                gs.pending = Some(what);
            }
        }
        for (label, tip, what) in [("Sort A-Z", "Sort the rows by the selected column", 4), ("Sort Z-A", "Sort the rows by the selected column, downwards", 5)] {
            if ui.add_enabled(ok, egui::Button::new(label).min_size(egui::vec2(28.0, 24.0))).on_hover_text(tip).clicked() {
                gs.pending = Some(what);
            }
        }
        ui.separator();
        let p = &mut self.settings.csv;
        ui.menu_button("Shading", |ui| {
            ui.checkbox(&mut p.grid_rows, "Every second row");
            ui.checkbox(&mut p.grid_cols, "Every second column");
            ui.add(egui::Slider::new(&mut p.grid_shade, 0..=10).text("Strength"));
            p.grid_shade = p.grid_shade.min(10);
        });
        ui.label(egui::RichText::new(format!("Row {}, column {} of {} x {}", gs.sel.0 + 1, gs.sel.1 + 1, gs.grid.rows(), gs.grid.cols())).weak());
    }
}
