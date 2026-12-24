//! Markdown editing commands on the editor (child module: it may use the editor's private parts).
//! Every command is one undo step and returns whether it changed anything.

use super::*;
use crate::core::mdtext::{self, Kind as MdKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prefix {
    Quote,
    Bullet,
    Ordered,
    Task,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MdState {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub highlight: bool,
    /// Heading level of the caret line, 0 for none.
    pub heading: usize,
    pub quote: bool,
    pub bullet: bool,
    pub ordered: bool,
    pub task: bool,
    pub table: bool,
}

impl Editor {
    fn line_str(&self, l: usize) -> String {
        self.doc.rope.slice(self.line_start(l)..self.line_end(l)).to_string()
    }

    /// Rewrite whole lines `l1..=l2` with `f(index, text)`; unchanged lines are left alone. An empty
    /// selection keeps the caret on its text, otherwise the changed lines end up selected.
    fn rewrite_lines(&mut self, l1: usize, l2: usize, f: impl Fn(usize, &str) -> String) -> bool {
        let (was_empty, head) = (self.sel.is_empty(), self.sel.head);
        let caret_line = self.line_of(head);
        let mut edits = Vec::new();
        let mut caret_delta = 0isize;
        for l in l1..=l2 {
            let old = self.line_str(l);
            let new = f(l - l1, &old);
            if new != old {
                if l == caret_line {
                    caret_delta = new.chars().count() as isize - old.chars().count() as isize;
                }
                edits.push((self.line_start(l), self.line_end(l), new));
            }
        }
        if edits.is_empty() {
            return false;
        }
        self.replace_many(&edits);
        let sel = if was_empty {
            let ls = self.line_start(caret_line);
            Selection::caret((head as isize + caret_delta).max(ls as isize) as usize)
        } else {
            Selection { anchor: self.line_start(l1), head: self.line_end(l2) }
        };
        let sel = Selection { anchor: sel.anchor.min(self.len()), head: sel.head.min(self.len()) };
        self.set_selection_keep_history(sel);
        true
    }

    // ---- lint support ----

    /// The text as lines without line breaks (input of the Markdown lint).
    pub fn md_lines(&self) -> Vec<String> {
        (0..self.line_count()).map(|l| self.line_str(l)).collect()
    }

    /// Apply a lint quick fix (one undo step); the caret goes to the start of the change.
    pub fn md_apply_fix(&mut self, f: &crate::core::mdlint::Fix) -> bool {
        let n = self.line_count();
        let pos = |ed: &Editor, line: usize, col: usize| {
            let l = line.min(n - 1);
            (ed.line_start(l) + col).min(ed.line_end(l))
        };
        let a = pos(self, f.line, f.c0);
        let b = pos(self, f.end_line, f.c1).max(a);
        let text = f.text.replace('\n', self.doc.meta.eol.as_str());
        self.replace_many(&[(a, b, text)]);
        self.set_selection_keep_history(Selection::caret(a.min(self.len())));
        true
    }

    // ---- inline ----

    /// Toggle an inline marker around the selection (or the word at the caret).
    pub fn md_wrap(&mut self, open: &str, close: &str) -> bool {
        let (mut a, mut b) = self.sel.range();
        if a == b {
            let probe = if self.class_at(a) == CharClass::Word {
                a
            } else if a > 0 && self.class_at(a - 1) == CharClass::Word {
                a - 1
            } else {
                usize::MAX
            };
            if probe == usize::MAX {
                self.insert(&format!("{open}{close}"));
                let p = self.sel.head - close.chars().count();
                self.set_selection_keep_history(Selection::caret(p));
                return true;
            }
            self.select_word_at(probe);
            (a, b) = self.sel.range();
        }
        let text = self.doc.rope.slice(a..b).to_string();
        let (o, c) = (open.chars().count(), close.chars().count());
        let before: String = self.doc.rope.slice(a.saturating_sub(o)..a).to_string();
        let after: String = self.doc.rope.slice(b..(b + c).min(self.len())).to_string();
        // `*` is also the bold marker: italic is present for one or three stars only.
        let star_ok = |run: usize| open != "*" || run % 2 == 1;
        let lead = text.chars().take_while(|&ch| ch == '*').count();
        let inside = text.chars().count() >= o + c && text.starts_with(open) && text.ends_with(close) && star_ok(lead);
        let outside = before == open && after == close && star_ok({
            let mut n = 0;
            while a > n + o && self.doc.rope.char(a - o - n - 1) == '*' {
                n += 1;
            }
            n + o
        });
        if inside {
            let inner: String = text.chars().skip(o).take(text.chars().count() - o - c).collect();
            self.replace_range_select(a, b, &inner);
        } else if outside {
            self.replace_range_select(a - o, b + c, &text);
        } else {
            let (open, close) = if open == "`" && text.contains('`') { ("``", "``") } else { (open, close) };
            self.replace_range_select(a, b, &format!("{open}{text}{close}"));
        }
        true
    }

    fn replace_range_select(&mut self, a: usize, b: usize, text: &str) {
        self.replace_many(&[(a, b, text.to_owned())]);
        self.set_selection_keep_history(Selection { anchor: a, head: a + text.chars().count() });
    }

    pub fn md_clear_format(&mut self) -> bool {
        let (a, b) = self.sel.range();
        if a == b {
            return false;
        }
        let text = self.doc.rope.slice(a..b).to_string();
        let new = mdtext::strip_inline(&text);
        if new == text {
            return false;
        }
        self.replace_range_select(a, b, &new);
        true
    }

    /// What the caret sits in, for the formatting bar (inline formats from the caret line only).
    pub fn md_state(&self) -> MdState {
        let l = self.line_of(self.sel.head);
        let s = self.line_str(l);
        let col = self.sel.range().0 - self.line_start(l);
        let (bold, italic, strike, code, highlight) = mdtext::inline_state(&s, col);
        let item = mdtext::list_item(&s);
        MdState {
            bold,
            italic,
            strike,
            code,
            highlight,
            heading: mdtext::heading(&s).map_or(0, |h| h.0),
            quote: s.starts_with('>'),
            bullet: item.as_ref().is_some_and(|i| matches!(i.kind, MdKind::Bullet(_)) && i.task.is_none()),
            ordered: item.as_ref().is_some_and(|i| matches!(i.kind, MdKind::Ordered(..))),
            task: item.is_some_and(|i| i.task.is_some()),
            table: self.md_table_at(l).is_some(),
        }
    }

    // ---- block ----

    /// Set heading `level` (0 = plain); the same level again removes the heading.
    pub fn md_heading(&mut self, level: usize) -> bool {
        let (l1, l2) = self.selected_lines();
        self.rewrite_lines(l1, l2, |_, s| {
            let cur = mdtext::heading(s);
            let body: String = match cur {
                Some((_, at)) => s.chars().skip(at).collect(),
                None => s.to_owned(),
            };
            if level == 0 || cur.is_some_and(|(h, _)| h == level) || s.trim().is_empty() {
                body
            } else {
                format!("{} {body}", "#".repeat(level))
            }
        })
    }

    /// Heading one level up (`delta` -1: `###` to `##`) or down; a plain line becomes `#` or `######`.
    pub fn md_heading_step(&mut self, delta: i32) -> bool {
        let (l1, l2) = self.selected_lines();
        self.rewrite_lines(l1, l2, |_, s| {
            if s.trim().is_empty() {
                return s.to_owned();
            }
            let (cur, body): (i32, String) = match mdtext::heading(s) {
                Some((h, at)) => (h as i32, s.chars().skip(at).collect()),
                None => (0, s.to_owned()),
            };
            let new = if cur == 0 {
                if delta < 0 { 1 } else { 6 }
            } else {
                (cur + delta).clamp(0, 6)
            };
            if new == 0 { body } else { format!("{} {body}", "#".repeat(new as usize)) }
        })
    }

    /// Toggle quote / bullet / numbered / task markers on the selected lines.
    pub fn md_prefix(&mut self, kind: Prefix) -> bool {
        let (l1, l2) = self.selected_lines();
        let lines: Vec<String> = (l1..=l2).map(|l| self.line_str(l)).collect();
        let has = |s: &str| match kind {
            Prefix::Quote => s.starts_with('>'),
            Prefix::Bullet => mdtext::list_item(s).is_some_and(|i| matches!(i.kind, MdKind::Bullet(_)) && i.task.is_none()),
            Prefix::Ordered => mdtext::list_item(s).is_some_and(|i| matches!(i.kind, MdKind::Ordered(..))),
            Prefix::Task => mdtext::list_item(s).is_some_and(|i| i.task.is_some()),
        };
        let filled = lines.iter().filter(|s| !s.trim().is_empty()).count();
        let remove = filled > 0 && lines.iter().filter(|s| !s.trim().is_empty()).all(|s| has(s));
        let mut n = 0usize;
        let mut numbers = Vec::new();
        for s in &lines {
            if s.trim().is_empty() {
                numbers.push(0);
            } else {
                n += 1;
                numbers.push(n);
            }
        }
        self.rewrite_lines(l1, l2, |i, s| {
            if s.trim().is_empty() {
                return s.to_owned();
            }
            if kind == Prefix::Quote {
                return if remove {
                    let rest = s.strip_prefix('>').unwrap_or(s);
                    rest.strip_prefix(' ').unwrap_or(rest).to_owned()
                } else {
                    format!("> {s}")
                };
            }
            let (indent, body): (String, String) = match mdtext::list_item(s) {
                Some(it) => (it.indent.clone(), s.chars().skip(it.content).collect()),
                None => {
                    let ind: String = s.chars().take_while(|c| matches!(c, ' ' | '\t')).collect();
                    let rest = s.chars().skip(ind.chars().count()).collect();
                    (ind, rest)
                }
            };
            if remove {
                return format!("{indent}{body}");
            }
            let marker = match kind {
                Prefix::Bullet => "- ".to_owned(),
                Prefix::Ordered => format!("{}. ", numbers[i]),
                _ => "- [ ] ".to_owned(),
            };
            format!("{indent}{marker}{body}")
        })
    }

    /// Flip `[ ]` / `[x]` on the selected task lines.
    pub fn md_toggle_checkbox(&mut self) -> bool {
        let (l1, l2) = self.selected_lines();
        let mut edits = Vec::new();
        for l in l1..=l2 {
            if let Some(it) = mdtext::list_item(&self.line_str(l)) {
                if let Some(done) = it.task {
                    let p = self.line_start(l) + it.marker_end + 1;
                    edits.push((p, p + 1, if done { " " } else { "x" }.to_owned()));
                }
            }
        }
        if edits.is_empty() {
            return false;
        }
        let keep = self.sel;
        self.replace_many(&edits);
        self.set_selection_keep_history(keep);
        true
    }

    /// Flip the task box on one source line (a click on the box in the preview); the selection stays.
    pub fn md_toggle_task_at(&mut self, line: usize) -> bool {
        if line >= self.line_count() {
            return false;
        }
        let Some(done) = mdtext::list_item(&self.line_str(line)).and_then(|i| i.task.map(|d| (d, i.marker_end))) else { return false };
        let p = self.line_start(line) + done.1 + 1;
        let keep = self.sel;
        self.replace_many(&[(p, p + 1, if done.0 { " " } else { "x" }.to_owned())]);
        self.set_selection_keep_history(keep);
        true
    }

    /// True when the caret line is a task item (Ctrl+Enter toggles it instead of completing a word).
    pub fn md_on_task_line(&self) -> bool {
        mdtext::list_item(&self.line_str(self.line_of(self.sel.head))).is_some_and(|i| i.task.is_some())
    }

    /// Renumber the ordered list around the caret (one counter per nesting depth).
    pub fn md_renumber(&mut self) -> bool {
        let n = self.line_count();
        let at = self.line_of(self.sel.head);
        if !mdtext::list_item(&self.line_str(at)).is_some_and(|i| matches!(i.kind, MdKind::Ordered(..))) {
            return false;
        }
        let part = |s: &str| mdtext::list_item(s).is_some() || s.starts_with("    ") || s.starts_with('\t');
        let (mut l1, mut l2) = (at, at);
        while l1 > 0 && part(&self.line_str(l1 - 1)) {
            l1 -= 1;
        }
        while l2 + 1 < n && part(&self.line_str(l2 + 1)) {
            l2 += 1;
        }
        let counters = std::cell::RefCell::new(Vec::<(usize, u64)>::new());
        self.rewrite_lines(l1, l2, |_, s| {
            let Some(it) = mdtext::list_item(s) else { return s.to_owned() };
            let depth = it.indent.chars().count();
            let mut c = counters.borrow_mut();
            let MdKind::Ordered(_, d) = it.kind else {
                c.retain(|&(w, _)| w < depth);
                return s.to_owned();
            };
            c.retain(|&(w, _)| w <= depth);
            let next = match c.last_mut() {
                Some((w, k)) if *w == depth => {
                    *k += 1;
                    *k
                }
                _ => {
                    c.push((depth, 1));
                    1
                }
            };
            let rest: String = s.chars().skip(it.marker_end).collect();
            format!("{}{next}{d} {rest}", it.indent)
        })
    }

    pub fn md_hr(&mut self) -> bool {
        let eol = self.doc.meta.eol.as_str().to_owned();
        let l = self.line_of(self.sel.head);
        let blank_here = self.line_str(l).trim().is_empty();
        let end = self.line_end(l);
        let before = if blank_here { String::new() } else { format!("{eol}{eol}") };
        let text = format!("{before}---{eol}{eol}");
        self.replace_many(&[(end, end, text.clone())]);
        self.set_selection_keep_history(Selection::caret(end + text.chars().count()));
        true
    }

    /// Fence the selected lines (or an empty block); the caret lands after the opening fence for the language.
    pub fn md_codeblock(&mut self) -> bool {
        let eol = self.doc.meta.eol.as_str().to_owned();
        let (l1, l2) = self.selected_lines();
        let (a, b) = if self.sel.is_empty() { (self.line_start(l1), self.line_start(l1)) } else { (self.line_start(l1), self.line_end(l2)) };
        let body = self.doc.rope.slice(a..b).to_string();
        let text = if body.is_empty() { format!("```{eol}{eol}```") } else { format!("```{eol}{body}{eol}```") };
        self.replace_many(&[(a, b, text)]);
        self.set_selection_keep_history(Selection::caret(a + 3));
        true
    }

    // ---- lists while typing ----

    /// Enter inside a list item or quote continues it; on an empty one it ends the list or quote.
    pub fn md_enter(&mut self) -> bool {
        if !self.sel.is_empty() || self.column.is_some() {
            return false;
        }
        let l = self.line_of(self.sel.head);
        let s = self.line_str(l);
        let col = self.sel.head - self.line_start(l);
        if s.starts_with('>') {
            let marker: String = s.chars().take_while(|c| matches!(c, '>' | ' ')).collect();
            let n = marker.chars().count();
            if col < n {
                return false;
            }
            if s.chars().count() == n {
                let (a, b) = (self.line_start(l), self.line_end(l));
                self.replace_many(&[(a, b, String::new())]);
                self.set_selection_keep_history(Selection::caret(a));
            } else {
                let eol = self.doc.meta.eol.as_str();
                self.insert(&format!("{eol}{marker}"));
            }
            return true;
        }
        let Some(it) = mdtext::list_item(&s) else { return false };
        if col < it.marker_end {
            return false;
        }
        if it.is_empty() {
            let (a, b) = (self.line_start(l), self.line_end(l));
            self.replace_many(&[(a, b, String::new())]);
            self.set_selection_keep_history(Selection::caret(a));
            return true;
        }
        let eol = self.doc.meta.eol.as_str().to_owned();
        self.insert(&format!("{eol}{}", it.next_marker()));
        true
    }

    /// Tab / Shift+Tab on list items nests or un-nests them.
    pub fn md_list_tab(&mut self, unindent: bool) -> bool {
        let (l1, l2) = self.selected_lines();
        if self.column.is_some() || !(l1..=l2).all(|l| mdtext::list_item(&self.line_str(l)).is_some()) {
            return false;
        }
        self.rewrite_lines(l1, l2, |_, s| {
            let it = mdtext::list_item(s).unwrap();
            if unindent {
                if let Some(rest) = s.strip_prefix('\t') {
                    rest.to_owned()
                } else {
                    let n = s.chars().take_while(|&c| c == ' ').count().min(4);
                    s[n..].to_owned()
                }
            } else {
                match it.kind {
                    MdKind::Ordered(_, d) => {
                        let rest: String = s.chars().skip(it.marker_end).collect();
                        format!("    {}1{d} {rest}", it.indent)
                    }
                    MdKind::Bullet(_) => format!("    {s}"),
                }
            }
        })
    }

    // ---- tables ----

    /// First and last line of the table around `line`.
    fn md_table_at(&self, line: usize) -> Option<(usize, usize)> {
        let has_pipe = |l: usize| {
            let s = self.line_str(l);
            !s.trim().is_empty() && s.contains('|')
        };
        if !has_pipe(line) {
            return None;
        }
        let (mut a, mut b) = (line, line);
        while a > 0 && has_pipe(a - 1) {
            a -= 1;
        }
        while b + 1 < self.line_count() && has_pipe(b + 1) {
            b += 1;
        }
        let d = (a + 1..=b).find(|&l| mdtext::is_delimiter_row(&self.line_str(l)))?;
        (line >= d - 1).then_some((d - 1, b))
    }

    /// (table row: 0 header, 1 delimiter, 2.. body; column) of the caret.
    fn md_cell_at(&self, first: usize) -> (usize, usize) {
        let l = self.line_of(self.sel.head);
        let col = self.sel.head - self.line_start(l);
        let spans = mdtext::cell_spans(&self.line_str(l));
        (l - first, spans.iter().rposition(|s| s.0 <= col).unwrap_or(0))
    }

    /// Re-render the table and put the caret into cell (`row`, `col`).
    fn md_table_commit(&mut self, first: usize, last: usize, t: &mdtext::Table, row: usize, col: usize, select: bool) {
        let lines = mdtext::format_table(t);
        let eol = self.doc.meta.eol.as_str().to_owned();
        let (a, b) = (self.line_start(first), self.line_end(last));
        let new_text = lines.join(&eol);
        if self.doc.rope.slice(a..b) != new_text.as_str() {
            self.replace_many(&[(a, b, new_text)]);
        }
        let row = row.min(lines.len() - 1);
        let ls = self.line_start(first + row);
        let spans = mdtext::cell_spans(&lines[row]);
        let (cs, ce) = spans.get(col.min(spans.len().saturating_sub(1))).copied().unwrap_or((0, 0));
        let sel = if select { Selection { anchor: ls + cs, head: ls + ce } } else { Selection::caret(ls + cs) };
        self.set_selection_keep_history(sel);
    }

    fn md_table_edit(&mut self, f: impl FnOnce(&mut mdtext::Table, usize, usize) -> Option<(usize, usize)>) -> bool {
        let Some((first, last)) = self.md_table_at(self.line_of(self.sel.head)) else { return false };
        let lines: Vec<String> = (first..=last).map(|l| self.line_str(l)).collect();
        let Some(mut t) = mdtext::parse_table(&lines) else { return false };
        let (row, col) = self.md_cell_at(first);
        let col = col.min(t.cols() - 1);
        let Some((nr, nc)) = f(&mut t, row, col) else { return false };
        self.md_table_commit(first, last, &t, nr, nc, false);
        true
    }

    pub fn md_table_format(&mut self) -> bool {
        self.md_table_edit(|_, r, c| Some((r, c)))
    }

    pub fn md_table_row_below(&mut self) -> bool {
        self.md_table_edit(|t, r, c| {
            t.insert_row_after(r.checked_sub(2));
            Some((r.max(1) + 1, c))
        })
    }

    pub fn md_table_row_delete(&mut self) -> bool {
        self.md_table_edit(|t, r, c| (r >= 2 && t.delete_row(r - 2)).then(|| (r.min(t.body.len() + 1).max(1), c)))
    }

    pub fn md_table_col_right(&mut self) -> bool {
        self.md_table_edit(|t, r, c| {
            t.insert_col_after(c);
            Some((r, c + 1))
        })
    }

    pub fn md_table_col_delete(&mut self) -> bool {
        self.md_table_edit(|t, r, c| t.delete_col(c).then(|| (r, c.min(t.cols() - 1))))
    }

    pub fn md_table_align(&mut self) -> bool {
        self.md_table_edit(|t, r, c| {
            t.cycle_align(c);
            Some((r, c))
        })
    }

    /// Tab / Shift+Tab: next or previous cell (the cell text is selected); Tab in the last cell adds a row.
    pub fn md_table_tab(&mut self, back: bool) -> bool {
        let Some((first, last)) = self.md_table_at(self.line_of(self.sel.head)) else { return false };
        let lines: Vec<String> = (first..=last).map(|l| self.line_str(l)).collect();
        let Some(mut t) = mdtext::parse_table(&lines) else { return false };
        let (row, col) = self.md_cell_at(first);
        let col = col.min(t.cols() - 1);
        let (mut nr, mut nc) = (row, col);
        if back {
            if col > 0 {
                nc = col - 1;
            } else if row > 0 {
                nr = if row == 2 { 0 } else { row - 1 };
                nc = t.cols() - 1;
            }
        } else if col + 1 < t.cols() {
            nc = col + 1;
        } else {
            nc = 0;
            nr = if row <= 1 { 2 } else { row + 1 };
            if nr >= 2 + t.body.len() {
                t.insert_row_after(t.body.len().checked_sub(1));
            }
        }
        if nr == 1 {
            nr = if back { 0 } else { 2 };
        }
        let nr = nr.min(1 + t.body.len().max(1));
        self.md_table_commit(first, last, &t, nr, nc, true);
        true
    }

    pub fn md_table_insert(&mut self, cols: usize, rows: usize) -> bool {
        let eol = self.doc.meta.eol.as_str().to_owned();
        let lines = mdtext::format_table(&mdtext::Table::skeleton(cols.max(1), rows));
        let l = self.line_of(self.sel.head);
        let blank = self.line_str(l).trim().is_empty();
        let at = if blank { self.line_start(l) } else { self.line_end(l) };
        let joined = lines.join(&eol);
        let text = if blank { format!("{joined}{eol}") } else { format!("{eol}{eol}{joined}{eol}") };
        let skip = if blank { 0 } else { 2 * eol.chars().count() };
        self.replace_many(&[(at, at, text)]);
        let ls = at + skip;
        let spans = mdtext::cell_spans(&lines[0]);
        self.set_selection_keep_history(Selection { anchor: ls + spans[0].0, head: ls + spans[0].1 });
        true
    }

    // ---- typing and pasting over a selection ----

    /// Typing `* _ ` [ ( ~` with a selection wraps it in the pair and keeps it selected.
    /// Returns false (nothing done) without a selection or for other text.
    pub fn md_type_wrap(&mut self, typed: &str) -> bool {
        let close = match typed {
            "*" => "*",
            "_" => "_",
            "`" => "`",
            "[" => "]",
            "(" => ")",
            "~" => "~",
            _ => return false,
        };
        let (a, b) = self.sel.range();
        if a == b {
            return false;
        }
        let inner = self.doc.rope.slice(a..b).to_string();
        self.replace_many(&[(a, b, format!("{typed}{inner}{close}"))]);
        self.set_selection_keep_history(Selection { anchor: a + 1, head: b + 1 });
        true
    }

    /// Pasting one web or mail address over a selection makes `[selection](url)` (one undo step).
    /// Returns false (nothing done) for other clipboard text or without a selection.
    pub fn md_paste_url(&mut self, clip: &str) -> bool {
        let url = clip.trim();
        let ok = (url.starts_with("http://") || url.starts_with("https://") || url.starts_with("mailto:"))
            && url.len() > 8
            && !url.chars().any(char::is_whitespace);
        if !ok || self.sel.is_empty() {
            return false;
        }
        self.md_link_with(Some(url))
    }

    // ---- links ----

    /// `[selection](url)`; the url comes from the clipboard when it looks like one, else the `url`
    /// placeholder is selected for typing.
    pub fn md_link(&mut self, url: Option<&str>) -> bool {
        self.md_link_with(url)
    }

    /// `![alt](target)` for a chosen image. The selection is the alt text, else `name`; the alt
    /// text ends up selected so it can be rewritten at once. One undo step.
    pub fn md_image(&mut self, target: &str, name: &str) -> bool {
        let (a, b) = self.sel.range();
        let mut alt = self.doc.rope.slice(a..b).to_string();
        if alt.is_empty() {
            alt = name.replace(['[', ']'], "");
        }
        self.replace_many(&[(a, b, format!("![{alt}]({target})"))]);
        self.set_selection_keep_history(Selection { anchor: a + 2, head: a + 2 + alt.chars().count() });
        true
    }

    fn md_link_with(&mut self, url: Option<&str>) -> bool {
        let (a, b) = self.sel.range();
        let label = self.doc.rope.slice(a..b).to_string();
        let target = url.map(str::trim).filter(|u| u.starts_with("http://") || u.starts_with("https://") || u.starts_with("mailto:"));
        let (mid, sel_url) = match target {
            Some(u) => (u.to_owned(), false),
            None => ("url".to_owned(), true),
        };
        self.replace_many(&[(a, b, format!("[{label}]({mid})"))]);
        let lab = label.chars().count();
        let sel = if sel_url {
            let s = a + 1 + lab + 2;
            Selection { anchor: s, head: s + 3 }
        } else if lab == 0 {
            Selection::caret(a + 1)
        } else {
            Selection::caret(a + 1 + lab + 2 + mid.chars().count() + 1)
        };
        self.set_selection_keep_history(sel);
        true
    }

    /// Replace the selection by `marker` and append `def` as a new line at the end of the text;
    /// the caret goes behind the definition. One undo step.
    fn md_with_definition(&mut self, marker: String, def: String) -> bool {
        let eol = self.doc.meta.eol.as_str().to_owned();
        let (a, b) = self.sel.range();
        let len = self.len();
        let ends_in_break = len > 0 && matches!(self.doc.rope.char(len - 1), '\n' | '\r');
        let sep = if len == 0 || ends_in_break { String::new() } else { eol };
        let appended = format!("{sep}{def}");
        self.replace_many(&[(a, b, marker.clone()), (len, len, appended.clone())]);
        let end = len - (b - a) + marker.chars().count() + appended.chars().count();
        self.set_selection_keep_history(Selection::caret(end));
        true
    }

    pub fn md_footnote(&mut self) -> bool {
        let text = self.text();
        let mut n = 1;
        while text.contains(&format!("[^{n}]")) {
            n += 1;
        }
        self.md_with_definition(format!("[^{n}]"), format!("[^{n}]: "))
    }

    pub fn md_ref_link(&mut self) -> bool {
        let text = self.text();
        let mut n = 1;
        while text.contains(&format!("[{n}]")) {
            n += 1;
        }
        let (a, b) = self.sel.range();
        let sel = self.doc.rope.slice(a..b).to_string();
        self.md_with_definition(format!("[{sel}][{n}]"), format!("[{n}]: "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ed(t: &str) -> Editor {
        Editor::with_text(t)
    }

    fn text(e: &Editor) -> String {
        e.text().replace("\r\n", "\n")
    }

    fn picked(e: &Editor) -> String {
        let (a, b) = e.sel.range();
        e.doc.rope.slice(a..b).to_string()
    }

    #[test]
    fn inline_marker_with_the_caret_at_the_end_of_the_text() {
        for text in ["", "word", "word\n", "a - "] {
            let mut e = ed(text);
            e.move_to(e.len(), false);
            e.md_wrap("**", "**");
        }
    }

    #[test]
    fn lint_fixes_apply_as_one_undo_step() {
        let mut e = ed("# A\n\n### C\n\n```\ncode");
        let lines = e.md_lines();
        assert_eq!(lines.len(), 6);
        let diags = crate::core::mdlint::lint(&lines, None);
        let codes: Vec<&str> = diags.iter().map(|d| d.code).collect();
        assert_eq!(codes, ["MD001", "MD002"]);
        // The later fix first, so the earlier positions stay valid (the problems list applies one at a time).
        e.md_apply_fix(diags[1].fix.as_ref().unwrap());
        assert_eq!(text(&e), "# A\n\n### C\n\n```\ncode\n```");
        e.md_apply_fix(diags[0].fix.as_ref().unwrap());
        assert_eq!(text(&e), "# A\n\n## C\n\n```\ncode\n```");
        assert!(crate::core::mdlint::lint(&e.md_lines(), None).is_empty());
        e.undo();
        assert_eq!(text(&e), "# A\n\n### C\n\n```\ncode\n```");
    }

    #[test]
    fn inline_markers_wrap_unwrap_and_handle_words() {
        let mut e = ed("hello world");
        e.select_range(0, 5);
        e.md_wrap("**", "**");
        assert_eq!(text(&e), "**hello** world");
        e.md_wrap("**", "**");
        assert_eq!(text(&e), "hello world");
        e.move_to(8, false);
        e.md_wrap("*", "*");
        assert_eq!(text(&e), "hello *world*");
        e.md_wrap("**", "**");
        assert_eq!(text(&e), "hello ***world***");
        e.md_wrap("*", "*");
        assert_eq!(text(&e), "hello **world**", "italic comes off bold+italic");
        let mut e = ed("**x**");
        e.select_range(2, 3);
        e.md_wrap("*", "*");
        assert_eq!(text(&e), "***x***", "italic on bold adds");
        let mut e = ed("a  b");
        e.move_to(2, false);
        e.md_wrap("`", "`");
        assert_eq!(text(&e), "a `` b");
        assert_eq!(e.sel.head, 3);
        let mut e = ed("a`b");
        e.select_range(0, 3);
        e.md_wrap("`", "`");
        assert_eq!(text(&e), "``a`b``");
        e.undo();
        assert_eq!(text(&e), "a`b", "one undo step");
    }

    #[test]
    fn clear_formatting_strips_markers() {
        let mut e = ed("**a** `b` ~~c~~");
        e.select_all();
        assert!(e.md_clear_format());
        assert_eq!(text(&e), "a b c");
    }

    #[test]
    fn headings_set_toggle_and_step() {
        let mut e = ed("Title\nsecond");
        e.md_heading(2);
        assert_eq!(text(&e), "## Title\nsecond");
        assert_eq!(e.sel.head, 3, "caret stays on its text after the added marker");
        e.md_heading(2);
        assert_eq!(text(&e), "Title\nsecond");
        e.md_heading(3);
        e.md_heading_step(-1);
        assert_eq!(text(&e), "## Title\nsecond");
        e.md_heading_step(1);
        e.md_heading_step(1);
        assert_eq!(text(&e), "#### Title\nsecond");
        e.md_heading(0);
        assert_eq!(text(&e), "Title\nsecond");
        e.select_all();
        e.md_heading(1);
        assert_eq!(text(&e), "# Title\n# second");
    }

    #[test]
    fn prefixes_toggle_over_selected_lines() {
        let mut e = ed("a\n\nb");
        e.select_all();
        e.md_prefix(Prefix::Quote);
        assert_eq!(text(&e), "> a\n\n> b");
        e.md_prefix(Prefix::Quote);
        assert_eq!(text(&e), "a\n\nb");
        e.md_prefix(Prefix::Ordered);
        assert_eq!(text(&e), "1. a\n\n2. b");
        e.md_prefix(Prefix::Bullet);
        assert_eq!(text(&e), "- a\n\n- b", "a bullet replaces the numbers");
        e.md_prefix(Prefix::Task);
        assert_eq!(text(&e), "- [ ] a\n\n- [ ] b");
        e.md_toggle_checkbox();
        assert_eq!(text(&e), "- [x] a\n\n- [x] b");
        e.md_toggle_checkbox();
        assert_eq!(text(&e), "- [ ] a\n\n- [ ] b");
        e.md_prefix(Prefix::Task);
        assert_eq!(text(&e), "a\n\nb");
        assert!(!e.md_toggle_checkbox());
    }

    #[test]
    fn enter_continues_lists_and_ends_them() {
        let mut e = ed("1. one");
        e.move_to(6, false);
        assert!(e.md_enter());
        e.insert("two");
        assert_eq!(text(&e), "1. one\n2. two");
        assert!(e.md_enter());
        assert_eq!(text(&e), "1. one\n2. two\n3. ");
        assert!(e.md_enter(), "an empty item ends the list");
        assert_eq!(text(&e), "1. one\n2. two\n");
        assert!(!e.md_enter(), "not a list line");
        let mut e = ed("  - [x] done");
        e.move_to(12, false);
        e.md_enter();
        assert_eq!(text(&e), "  - [x] done\n  - [ ] ");
        let mut e = ed("- a");
        e.move_to(1, false);
        assert!(!e.md_enter(), "Enter inside the marker is a normal Enter");
    }

    #[test]
    fn enter_continues_quotes_and_ends_them() {
        let mut e = ed("> said");
        e.move_to(6, false);
        assert!(e.md_enter());
        assert_eq!(text(&e), "> said\n> ");
        assert!(e.md_enter(), "an empty quote line ends the quote");
        assert_eq!(text(&e), "> said\n");
        let mut e = ed("> x");
        e.move_to(0, false);
        assert!(!e.md_enter(), "Enter in front of the marker is a normal Enter");
    }

    #[test]
    fn list_tab_nests_and_unnests() {
        let mut e = ed("- a\n- b");
        e.move_to(5, false);
        assert!(e.md_list_tab(false));
        assert_eq!(text(&e), "- a\n    - b");
        assert!(e.md_list_tab(true));
        assert_eq!(text(&e), "- a\n- b");
        let mut e = ed("plain");
        assert!(!e.md_list_tab(false));
    }

    #[test]
    fn renumber_fixes_broken_numbers_per_level() {
        let mut e = ed("1. a\n1. b\n4. c\n    1. x\n    7. y\n9. d");
        e.move_to(1, false);
        assert!(e.md_renumber());
        assert_eq!(text(&e), "1. a\n2. b\n3. c\n    1. x\n    2. y\n4. d");
    }

    #[test]
    fn rule_and_code_block() {
        let mut e = ed("para");
        e.move_to(2, false);
        e.md_hr();
        assert_eq!(text(&e), "para\n\n---\n\n");
        let mut e = ed("let x = 1;");
        e.select_all();
        e.md_codeblock();
        assert_eq!(text(&e), "```\nlet x = 1;\n```");
        assert_eq!(e.sel.head, 3, "caret after the opening fence for the language tag");
    }

    #[test]
    fn tables_format_navigate_and_edit() {
        let src = "intro\n\n|a|b|\n|-|-|\n|1|22|\n\nafter";
        let mut e = ed(src);
        e.move_to(src.find("22").unwrap(), false);
        assert!(e.md_table_format());
        assert_eq!(text(&e), "intro\n\n| a   | b   |\n| --- | --- |\n| 1   | 22  |\n\nafter");
        e.move_to(e.text().find("| a").unwrap() + 2, false);
        assert!(e.md_table_tab(false));
        assert_eq!(picked(&e), "b");
        assert!(e.md_table_tab(false));
        assert_eq!(picked(&e), "1", "next row skips the delimiter");
        e.move_to(e.text().find("22").unwrap(), false);
        e.md_table_tab(false);
        assert!(text(&e).contains("| 22  |\n|     |     |"), "{}", text(&e));
        assert!(e.md_table_col_right());
        assert_eq!(text(&e).lines().nth(2).unwrap().matches('|').count(), 4);
        assert!(e.md_table_col_delete());
        assert!(e.md_table_align());
        assert!(text(&e).contains(":--"), "{}", text(&e));
        assert!(e.md_table_row_delete());
        assert!(text(&e).ends_with("after"));
        let mut e = ed("no table here");
        assert!(!e.md_table_format());
        assert!(!e.md_table_tab(false));
    }

    #[test]
    fn insert_table_and_row_below() {
        let mut e = ed("text");
        e.move_to(4, false);
        assert!(e.md_table_insert(3, 2));
        let t = text(&e);
        assert!(t.starts_with("text\n\n| Column 1 | Column 2 | Column 3 |\n| -------- "), "{t}");
        assert_eq!(picked(&e), "Column 1");
        assert!(e.md_table_row_below());
        assert_eq!(text(&e).lines().filter(|l| l.starts_with('|')).count(), 5);
    }

    #[test]
    fn state_reports_what_the_caret_is_in() {
        let mut e = ed("## Head **bold** x\n- [ ] task\n> q");
        e.move_to(11, false);
        let s = e.md_state();
        assert!(s.bold && !s.italic && s.heading == 2 && !s.task, "{s:?}");
        e.move_to(22, false);
        let s = e.md_state();
        assert!(s.task && !s.bullet && s.heading == 0, "{s:?}");
        e.move_to(e.len(), false);
        assert!(e.md_state().quote);
    }

    #[test]
    fn images_take_the_selection_or_the_file_name_as_alt_text() {
        let mut e = ed("a pic");
        e.select_range(2, 5);
        e.md_image("p.png", "p");
        assert_eq!(text(&e), "a ![pic](p.png)");
        assert_eq!(picked(&e), "pic");
        e.undo();
        assert_eq!(text(&e), "a pic");
        let mut e = ed("");
        e.md_image("img/shot%201.png", "shot [1]");
        assert_eq!(text(&e), "![shot 1](img/shot%201.png)");
        assert_eq!(picked(&e), "shot 1");
    }

    #[test]
    fn links_and_footnotes() {
        let mut e = ed("see docs");
        e.select_range(4, 8);
        e.md_link(Some("https://x.org"));
        assert_eq!(text(&e), "see [docs](https://x.org)");
        let mut e = ed("see docs");
        e.select_range(4, 8);
        e.md_link(Some("not a url"));
        assert_eq!(text(&e), "see [docs](url)");
        assert_eq!(picked(&e), "url");
        let mut e = ed("claim\nmore");
        e.move_to(5, false);
        e.md_footnote();
        assert_eq!(text(&e), "claim[^1]\nmore\n[^1]: ");
        assert_eq!(e.sel.head, e.len());
        e.move_to(0, false);
        e.md_footnote();
        assert!(text(&e).starts_with("[^2]claim") && text(&e).ends_with("[^2]: "), "{}", text(&e));
        let mut e = ed("a link");
        e.select_range(2, 6);
        e.md_ref_link();
        assert_eq!(text(&e), "a [link][1]\n[1]: ");
    }

    #[test]
    fn md10_typing_a_marker_wraps_the_selection() {
        for (t, want) in [("*", "*word*"), ("_", "_word_"), ("`", "`word`"), ("[", "[word]"), ("(", "(word)"), ("~", "~word~")] {
            let mut e = ed("a word b");
            e.set_selection_keep_history(Selection { anchor: 2, head: 6 });
            assert!(e.md_type_wrap(t));
            assert_eq!(text(&e), format!("a {want} b"));
            assert_eq!(picked(&e), "word");
        }
        let mut e = ed("x");
        assert!(!e.md_type_wrap("*"), "no selection");
        e.set_selection_keep_history(Selection { anchor: 0, head: 1 });
        assert!(!e.md_type_wrap("a"), "other text");
    }

    #[test]
    fn md10_pasting_a_url_over_a_selection_makes_a_link() {
        let mut e = ed("see docs here");
        e.set_selection_keep_history(Selection { anchor: 4, head: 8 });
        assert!(e.md_paste_url(" https://example.com/a \n"));
        assert_eq!(text(&e), "see [docs](https://example.com/a) here");
        e.undo();
        assert_eq!(text(&e), "see docs here");
        e.set_selection_keep_history(Selection { anchor: 4, head: 8 });
        assert!(e.md_paste_url("mailto:a@b.ch"));
        for plain in ["example.com", "https://a b", "two https://x.ch", "https://"] {
            let mut e = ed("see docs");
            e.set_selection_keep_history(Selection { anchor: 4, head: 8 });
            assert!(!e.md_paste_url(plain), "{plain}");
        }
        let mut e = ed("see");
        e.move_to(3, false);
        assert!(!e.md_paste_url("https://example.com"), "no selection stays plain");
    }

    // ----- realistic files -----

    const SAMPLES: &[(&str, &str)] = &[
        ("README", include_str!("../../../tests/fixtures/md/README.md")),
        ("tables", include_str!("../../../tests/fixtures/md/tables.md")),
        ("guide", include_str!("../../../tests/fixtures/md/guide.md")),
    ];
    const SLOPPY: &str = include_str!("../../../tests/fixtures/md/sloppy.md");

    /// (first line, line after the last) of every pipe table outside fenced code.
    fn tables_of(src: &str) -> Vec<(usize, usize)> {
        let lines: Vec<&str> = src.lines().collect();
        let (mut out, mut fenced) = (Vec::new(), false);
        let mut i = 0;
        while i < lines.len() {
            let t = lines[i].trim_start();
            if t.starts_with("```") || t.starts_with("~~~") {
                fenced = !fenced;
            }
            if !fenced && i > 0 && mdtext::is_delimiter_row(lines[i]) && lines[i - 1].contains('|') {
                let mut end = i + 1;
                while end < lines.len() && lines[end].contains('|') {
                    end += 1;
                }
                out.push((i - 1, end));
                i = end;
                continue;
            }
            i += 1;
        }
        out
    }

    fn lines_of(src: &str) -> Vec<String> {
        src.lines().map(str::to_owned).collect()
    }

    #[test]
    fn samples_render_and_headings_agree() {
        use crate::core::mdrender::{parse, Kind};
        for (name, src) in SAMPLES {
            let blocks = parse(src);
            assert!(!blocks.is_empty(), "{name}");
            let rendered = blocks.iter().filter(|b| matches!(b.kind, Kind::Heading(_))).count();
            let atx = mdtext::headings(src).len();
            assert!(rendered >= atx && (*name != "guide" || rendered == atx + 2), "{name}: {rendered} rendered headings, {atx} ATX");
            let tables = blocks.iter().filter(|b| matches!(b.kind, Kind::Table { .. })).count();
            assert_eq!(tables, tables_of(src).len(), "{name}: tables");
            assert!(!blocks.iter().any(|b| matches!(&b.kind, Kind::Heading(_)) && b.plain().starts_with("This is code")), "{name}: code is not a heading");
        }
        assert_eq!(mdtext::headings(SAMPLES[0].1).iter().map(|h| h.title.as_str()).collect::<Vec<_>>(), vec!["Shop", "Install", "Features", "Links"]);
    }

    #[test]
    fn samples_tables_format_to_the_same_cells_and_stay_formatted() {
        for (name, src) in SAMPLES {
            let lines = lines_of(src);
            for (a, b) in tables_of(src) {
                let t = mdtext::parse_table(&lines[a..b]).unwrap_or_else(|| panic!("{name}: table at line {}", a + 1));
                let f = mdtext::format_table(&t);
                let again = mdtext::parse_table(&f).unwrap_or_else(|| panic!("{name}: formatted table at line {}", a + 1));
                assert_eq!(again, t, "{name}: formatting keeps header, alignment and cells (line {})", a + 1);
                assert_eq!(mdtext::format_table(&again), f, "{name}: formatting twice is the same (line {})", a + 1);
                assert!(f.iter().all(|l| l.starts_with('|') && l.ends_with('|')), "{name}");
                if f.iter().all(|l| l.is_ascii()) {
                    let w = f[0].chars().count();
                    assert!(f.iter().all(|l| l.chars().count() == w), "{name}: equal widths: {f:?}");
                }
            }
        }
    }

    #[test]
    fn samples_editor_commands_keep_the_rest_of_the_text() {
        for (name, src) in SAMPLES {
            let lines = lines_of(src);
            // Format Table at every table: only the table lines may change, and twice is the same
            for (a, b) in tables_of(src) {
                let mut e = ed(src);
                e.move_to(e.line_start(a + 1), false);
                assert!(e.md_table_format(), "{name}: table at line {}", a + 1);
                let once = text(&e);
                let out: Vec<String> = once.lines().map(str::to_owned).collect();
                assert_eq!(&out[..a], &lines[..a], "{name}: lines before the table stay");
                assert_eq!(out[out.len() - (lines.len() - b)..], lines[b..], "{name}: lines after the table stay");
                e.md_table_format();
                assert_eq!(text(&e), once, "{name}: Format Table twice");
            }
            // heading level up and back down
            for h in mdtext::headings(src) {
                let mut e = ed(src);
                e.move_to(e.line_start(h.line), false);
                let up = if h.level == 6 { 5 } else { h.level + 1 };
                assert!(e.md_heading(up), "{name}: heading at {}", h.line + 1);
                assert_ne!(text(&e), *src);
                e.md_heading(h.level);
                assert_eq!(text(&e), src.replace("\r\n", "\n"), "{name}: heading {} there and back", h.line + 1);
            }
            // task boxes
            for (n, l) in lines.iter().enumerate().filter(|(_, l)| l.trim_start().starts_with("- [") && l.contains("] ")) {
                let mut e = ed(src);
                assert!(e.md_toggle_task_at(n), "{name}: {l}");
                assert_ne!(text(&e), *src);
                e.md_toggle_task_at(n);
                assert_eq!(text(&e), *src, "{name}: checkbox twice");
            }
            // renumbering an ordered list is stable
            for (n, _) in lines.iter().enumerate().filter(|(_, l)| mdtext::list_item(l).is_some_and(|i| matches!(i.kind, mdtext::Kind::Ordered(..)))) {
                let mut e = ed(src);
                e.move_to(e.line_start(n), false);
                e.md_renumber();
                let once = text(&e);
                e.md_renumber();
                assert_eq!(text(&e), once, "{name}: renumber at line {} twice", n + 1);
                assert_eq!(once.lines().count(), lines.len(), "{name}: renumbering keeps the lines");
            }
        }
        // bold on a word and back
        let mut e = ed("Some word here\n");
        e.select_range(5, 9);
        e.md_wrap("**", "**");
        assert_eq!(text(&e), "Some **word** here\n");
        e.md_wrap("**", "**");
        assert_eq!(text(&e), "Some word here\n");
    }

    #[test]
    fn samples_lint_clean_and_the_sloppy_file_is_repaired_by_its_fixes() {
        use crate::core::mdlint::{lint, Severity};
        for (name, src) in SAMPLES {
            let d = lint(&lines_of(src), None);
            // links to files next to the samples (guide.md, logo.png) are reported as missing without a base folder
            assert!(!d.iter().any(|x| x.severity == Severity::Error && x.fix.is_none() && !x.message.contains("not found")), "{name}: {d:?}");
        }
        let words = mdtext::word_count(SLOPPY);
        let mut e = ed(SLOPPY);
        let first = lint(&e.md_lines(), None);
        assert!(first.len() >= 3 && first.iter().any(|d| d.code == "MD001") && first.iter().any(|d| d.code == "MD002") && first.iter().any(|d| d.code == "MD003"), "{first:?}");
        for round in 0..60 {
            let d = lint(&e.md_lines(), None);
            let Some(fix) = d.iter().find_map(|x| x.fix.clone()) else { break };
            assert!(e.md_apply_fix(&fix), "round {round}");
            assert!(round < 59, "fixes never end; last fix {:?}; findings {d:?}\n{}", fix, text(&e));
        }
        let after = lint(&e.md_lines(), None);
        assert!(after.iter().all(|x| x.fix.is_none()), "{after:?}");
        assert!(after.len() < first.len(), "{} before, {} after", first.len(), after.len());
        assert!(mdtext::word_count(&text(&e)) >= words, "fixes do not remove words");
        assert!(text(&e).contains("missing-file.md") && text(&e).contains("Text right after the heading."), "{}", text(&e));
        // Windows line ends give the same findings
        let crlf = SLOPPY.replace('\n', "\r\n");
        assert_eq!(lint(&ed(&crlf).md_lines(), None).len(), first.len());
    }

    #[test]
    fn a_large_document_is_handled_quickly() {
        let big = SAMPLES.iter().map(|s| s.1).collect::<Vec<_>>().join("\n").repeat(400);
        let start = std::time::Instant::now();
        let lines = lines_of(&big);
        assert!(lines.len() > 20_000, "{}", lines.len());
        let t = std::time::Instant::now();
        let d = crate::core::mdlint::lint(&lines, None);
        eprintln!("  lint: {:?} ({} findings)", t.elapsed(), d.len());
        let t = std::time::Instant::now();
        assert!(!crate::core::mdrender::parse(&big).is_empty());
        eprintln!("  render: {:?}", t.elapsed());
        assert!(mdtext::headings(&big).len() > 1000);
        let mut e = ed(&big);
        let t = std::time::Instant::now();
        e.move_to(e.line_start(300), false);
        let _ = e.md_table_format();
        eprintln!("  one table format: {:?}", t.elapsed());
        assert!(start.elapsed() < std::time::Duration::from_secs(30), "took {:?}", start.elapsed());
        eprintln!("large Markdown ({} lines): {:?}", lines.len(), start.elapsed());
    }
}
