//! Headless editing model: single caret/selection, grapheme-aware movement,
//! edits and grouped undo/redo. All positions are char indices into the rope.
//! The UI only translates input events into calls on this type, so every
//! behaviour is testable without a window (see the test plan, command harness).

use ropey::Rope;
use std::cell::Cell;
use unicode_segmentation::GraphemeCursor;

use super::document::Document;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    /// Fixed end of the selection.
    pub anchor: usize,
    /// Moving end; this is where the caret is drawn.
    pub head: usize,
}

impl Selection {
    pub fn caret(pos: usize) -> Self {
        Selection { anchor: pos, head: pos }
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
    pub fn range(&self) -> (usize, usize) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }
}

#[derive(Clone, Debug)]
struct Edit {
    pos: usize,
    removed: String,
    inserted: String,
}

#[derive(Clone, Debug)]
struct Group {
    edits: Vec<Edit>,
    before: Selection,
    after: Selection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Typing,
    Other,
}

/// Revisions are unique across all editors, so a revision alone identifies one text state
/// (caches keyed by revision stay valid when a tab's editor is replaced).
fn next_rev() -> u64 {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

/// Width of a tab stop (spaces removed per unindent step).
pub const TAB_WIDTH: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CharClass {
    Space,
    Word,
    Punct,
    Break,
}

pub struct Editor {
    pub doc: Document,
    pub sel: Selection,
    undo: Vec<Group>,
    redo: Vec<Group>,
    last_kind: Kind,
    /// Undo depth at the last save; `None` once that state was discarded.
    saved_depth: Option<usize>,
    /// The text as saved, so that changes taken back by hand count as unchanged.
    /// `None` when the buffer differs from disk for another reason (restored backup).
    saved: Option<Rope>,
    /// Last text comparison: (revision, differs).
    compared: Cell<(u64, bool)>,
    /// Column to return to when moving up/down across shorter lines.
    sticky_col: Option<usize>,
    /// Changes (to a process-wide unique value) with every change of the text.
    rev: u64,
    /// Overwrite (OVR) instead of insert (INS) for typed text.
    pub overwrite: bool,
    /// Active column (box) selection; any other change of text or selection clears it.
    pub column: Option<ColumnSel>,
    /// Earliest line changed since a cache last reset this to `usize::MAX`.
    pub dirty_line: usize,
    /// Bookmarked lines (0-based, sorted). They follow the text when lines are added or removed.
    pub bookmarks: Vec<usize>,
    /// Folded header lines (0-based, sorted); like bookmarks they follow the text.
    pub folds: Vec<usize>,
    /// Bumped when `folds` changes (layout caches).
    pub folds_ver: u64,
}

/// A column selection in display columns (tabs expanded) over a range of lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnSel {
    pub anchor_line: usize,
    pub anchor_col: usize,
    pub head_line: usize,
    pub head_col: usize,
}

impl ColumnSel {
    /// First and last line (inclusive).
    pub fn rows(&self) -> (usize, usize) {
        (self.anchor_line.min(self.head_line), self.anchor_line.max(self.head_line))
    }

    /// Left and right display column.
    pub fn cols(&self) -> (usize, usize) {
        (self.anchor_col.min(self.head_col), self.anchor_col.max(self.head_col))
    }
}

/// Display column reached after `text` starts at display column `col` (tabs go to the next stop).
fn advance_col(mut col: usize, text: &str) -> usize {
    for c in text.chars() {
        col += if c == '\t' { TAB_WIDTH - col % TAB_WIDTH } else { 1 };
    }
    col
}

impl Editor {
    pub fn new(doc: Document) -> Self {
        let saved = Some(doc.rope.clone());
        Editor { saved, compared: Cell::new((0, false)), doc, sel: Selection::caret(0), undo: Vec::new(), redo: Vec::new(), last_kind: Kind::Other, saved_depth: Some(0), sticky_col: None, rev: next_rev(), overwrite: false, column: None, dirty_line: 0, bookmarks: Vec::new(), folds: Vec::new(), folds_ver: 0 }
    }

    /// Replace `remove` chars at `pos` by `insert` and keep the bookmarks on their text.
    fn splice(&mut self, pos: usize, remove: usize, insert: &str) {
        let rope = &mut self.doc.rope;
        let pos = pos.min(rope.len_chars());
        let (lines_before, a_line) = (rope.len_lines(), rope.char_to_line(pos));
        let at_start = rope.line_to_char(a_line) == pos;
        let ends_with_break = remove > 0 && rope.char(pos + remove - 1) == '\n';
        if remove > 0 {
            rope.remove(pos..pos + remove);
        }
        if !insert.is_empty() {
            rope.insert(pos, insert);
        }
        let delta = rope.len_lines() as isize - lines_before as isize;
        if delta == 0 || (self.bookmarks.is_empty() && self.folds.is_empty()) {
            return;
        }
        let n = delta.unsigned_abs();
        // Lines below the edit move down; a break inserted at a line start moves that line too.
        // Removed: whole lines (from a line start through a line break) go; otherwise the lines
        // merged into the first one go.
        let first_moved = if at_start && insert.ends_with('\n') && remove == 0 { a_line } else { a_line + 1 };
        let whole = at_start && ends_with_break && insert.is_empty();
        let (gone_from, moved_from) = if whole { (a_line, a_line + n) } else { (a_line + 1, a_line + 1 + n) };
        let fix = |list: &mut Vec<usize>| {
            if delta > 0 {
                for l in list.iter_mut() {
                    if *l >= first_moved {
                        *l += n;
                    }
                }
            } else {
                list.retain(|&l| l < gone_from || l >= moved_from);
                for l in list.iter_mut() {
                    if *l >= moved_from {
                        *l -= n;
                    }
                }
            }
            list.sort_unstable();
            list.dedup();
        };
        fix(&mut self.bookmarks);
        if !self.folds.is_empty() {
            fix(&mut self.folds);
            self.folds_ver += 1;
        }
    }

    /// The bracket at `pos` or just before it and its partner: `(bracket, partner)` char indices.
    /// Only ( ) [ ] { } are matched; the search stops after 50 000 chars.
    pub fn matching_brace(&self, pos: usize) -> Option<(usize, usize)> {
        let rope = &self.doc.rope;
        let len = rope.len_chars();
        const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
        for at in [Some(pos), pos.checked_sub(1)].into_iter().flatten().filter(|&p| p < len) {
            let c = rope.char(at);
            for (open, close) in PAIRS {
                if c == open {
                    let mut depth = 0usize;
                    for (k, ch) in rope.chars_at(at).enumerate().take(50_000) {
                        if ch == open {
                            depth += 1;
                        } else if ch == close {
                            depth -= 1;
                            if depth == 0 {
                                return Some((at, at + k));
                            }
                        }
                    }
                    return None;
                }
                if c == close {
                    let mut depth = 0usize;
                    let mut i = at + 1;
                    let mut steps = 0;
                    while i > 0 && steps < 50_000 {
                        i -= 1;
                        steps += 1;
                        let ch = rope.char(i);
                        if ch == close {
                            depth += 1;
                        } else if ch == open {
                            depth -= 1;
                            if depth == 0 {
                                return Some((at, i));
                            }
                        }
                    }
                    return None;
                }
            }
        }
        None
    }

    pub fn toggle_bookmark(&mut self, line: usize) {
        match self.bookmarks.binary_search(&line) {
            Ok(i) => {
                self.bookmarks.remove(i);
            }
            Err(i) => self.bookmarks.insert(i, line),
        }
    }

    /// The next bookmark after `line` (wraps around); `None` without bookmarks.
    pub fn next_bookmark(&self, line: usize) -> Option<usize> {
        self.bookmarks.iter().copied().find(|&l| l > line).or_else(|| self.bookmarks.first().copied())
    }

    pub fn prev_bookmark(&self, line: usize) -> Option<usize> {
        self.bookmarks.iter().rev().copied().find(|&l| l < line).or_else(|| self.bookmarks.last().copied())
    }

    /// Remember the earliest line touched by an edit (highlight caches restart from here).
    fn touch(&mut self, pos: usize) {
        let l = self.doc.rope.char_to_line(pos.min(self.doc.rope.len_chars()));
        self.dirty_line = self.dirty_line.min(l);
    }

    pub fn with_text(text: &str) -> Self {
        let mut doc = Document::new();
        doc.rope = Rope::from_str(text);
        Editor::new(doc)
    }

    pub fn text(&self) -> String {
        self.doc.rope.to_string()
    }

    pub fn len(&self) -> usize {
        self.doc.rope.len_chars()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn is_dirty(&self) -> bool {
        if self.saved_depth == Some(self.undo.len()) {
            return false;
        }
        let Some(saved) = &self.saved else { return true };
        // Asked every frame, so the text is compared once per revision.
        let (rev, differs) = self.compared.get();
        if rev == self.rev {
            return differs;
        }
        let differs = saved.len_bytes() != self.doc.rope.len_bytes() || *saved != self.doc.rope;
        self.compared.set((self.rev, differs));
        differs
    }

    /// Counter that changes whenever the text changes (used by autosave/hot exit).
    pub fn revision(&self) -> u64 {
        self.rev
    }

    /// Mark the buffer as differing from disk without an undo step (restored backups).
    pub fn mark_dirty(&mut self) {
        self.saved_depth = None;
        self.saved = None;
    }

    pub fn mark_saved(&mut self) {
        self.saved_depth = Some(self.undo.len());
        self.saved = Some(self.doc.rope.clone());
        self.compared.set((0, false));
        self.last_kind = Kind::Other;
    }

    pub fn selected_text(&self) -> String {
        let (a, b) = self.sel.range();
        self.doc.rope.slice(a..b).to_string()
    }

    // ---- edits ----

    /// Insert text at the caret, replacing the selection (typing or paste).
    /// Consecutive single-character insertions coalesce into one undo step.
    pub fn insert(&mut self, text: &str) {
        let typing = !text.is_empty() && text.chars().count() == 1 && text != "\n" && text != "\r" && self.sel.is_empty();
        let kind = if typing { Kind::Typing } else { Kind::Other };
        let coalesce = typing && self.last_kind == Kind::Typing && !self.undo.is_empty() && !self.redo_pending_save_boundary();
        let (a, b) = self.sel.range();
        self.apply(a, b, text, kind, coalesce);
    }

    /// Typed text: in overwrite mode it replaces the character after the caret (not a line break).
    /// Enter: a new line that keeps the indent of the line it was split from (only the indent in
    /// front of the caret, so Enter inside the indent does not add to it).
    pub fn newline(&mut self) {
        let a = self.sel.range().0;
        let start = self.line_start(self.line_of(a));
        let indent: String = self.doc.rope.slice(start..a).chars().take_while(|c| matches!(c, ' ' | '\t')).collect();
        let eol = self.doc.meta.eol.as_str();
        self.insert(&format!("{eol}{indent}"));
    }

    pub fn type_text(&mut self, text: &str) {
        if self.overwrite && self.sel.is_empty() {
            let head = self.sel.head;
            if head < self.line_end(self.line_of(head)) {
                let end = self.next_boundary(head);
                self.sel = Selection { anchor: head, head: end };
            }
        }
        self.insert(text);
    }

    pub fn backspace(&mut self) {
        if !self.sel.is_empty() {
            return self.delete_selection();
        }
        let pos = self.sel.head;
        let from = self.prev_boundary(pos);
        if from < pos {
            self.apply(from, pos, "", Kind::Other, false);
        }
    }

    pub fn delete_forward(&mut self) {
        if !self.sel.is_empty() {
            return self.delete_selection();
        }
        let pos = self.sel.head;
        let to = self.next_boundary(pos);
        if to > pos {
            self.apply(pos, to, "", Kind::Other, false);
        }
    }

    pub fn delete_selection(&mut self) {
        let (a, b) = self.sel.range();
        if a < b {
            self.apply(a, b, "", Kind::Other, false);
        }
    }

    fn redo_pending_save_boundary(&self) -> bool {
        // Do not merge typing into the group that was saved (keeps the dirty flag exact).
        self.saved_depth == Some(self.undo.len())
    }

    fn apply(&mut self, a: usize, b: usize, text: &str, kind: Kind, coalesce: bool) {
        self.rev = next_rev();
        self.column = None;
        self.touch(a);
        let before = self.sel;
        let removed = self.doc.rope.slice(a..b).to_string();
        self.splice(a, b - a, text);
        let caret = a + text.chars().count();
        self.sel = Selection::caret(caret);
        let edit = Edit { pos: a, removed, inserted: text.to_owned() };
        if coalesce {
            let g = self.undo.last_mut().unwrap();
            g.edits.push(edit);
            g.after = self.sel;
        } else {
            if self.saved_depth.is_some_and(|d| d > self.undo.len()) {
                self.saved_depth = None; // the saved state lived in the redo branch
            }
            self.undo.push(Group { edits: vec![edit], before, after: self.sel });
        }
        self.redo.clear();
        self.last_kind = kind;
    }

    // ---- undo / redo ----

    pub fn undo(&mut self) -> bool {
        let Some(g) = self.undo.pop() else { return false };
        self.rev = next_rev();
        self.column = None;
        for e in g.edits.iter().rev() {
            self.touch(e.pos);
            self.splice(e.pos, e.inserted.chars().count(), &e.removed);
        }
        self.sel = g.before;
        self.redo.push(g);
        self.last_kind = Kind::Other;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(g) = self.redo.pop() else { return false };
        self.rev = next_rev();
        self.column = None;
        for e in &g.edits {
            self.touch(e.pos);
            self.splice(e.pos, e.removed.chars().count(), &e.inserted);
        }
        self.sel = g.after;
        self.undo.push(g);
        self.last_kind = Kind::Other;
        true
    }

    // ---- movement ----

    pub fn move_left(&mut self, extend: bool) {
        let (a, b) = self.sel.range();
        let target = if !extend && a < b { a } else { self.prev_boundary(self.sel.head) };
        self.set_head(target, extend);
    }

    pub fn move_right(&mut self, extend: bool) {
        let (a, b) = self.sel.range();
        let target = if !extend && a < b { b } else { self.next_boundary(self.sel.head) };
        self.set_head(target, extend);
    }

    pub fn move_to(&mut self, pos: usize, extend: bool) {
        self.set_head(pos.min(self.len()), extend);
    }

    // ---- lines ----

    pub fn line_count(&self) -> usize {
        self.doc.rope.len_lines()
    }

    pub fn line_of(&self, pos: usize) -> usize {
        self.doc.rope.char_to_line(pos.min(self.len()))
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.doc.rope.line_to_char(line.min(self.line_count() - 1))
    }

    /// Char index just before the line break of `line` (or the end of the text).
    pub fn line_end(&self, line: usize) -> usize {
        let line = line.min(self.line_count() - 1);
        let start = self.doc.rope.line_to_char(line);
        let slice = self.doc.rope.line(line);
        let mut n = slice.len_chars();
        while n > 0 && matches!(slice.char(n - 1), '\n' | '\r') {
            n -= 1;
        }
        start + n
    }

    pub fn column_of(&self, pos: usize) -> usize {
        pos - self.line_start(self.line_of(pos))
    }

    pub fn move_home(&mut self, extend: bool) {
        let line = self.line_of(self.sel.head);
        let start = self.line_start(line);
        // Smart home: first press goes to the first non-blank, second to column 0.
        let first_text = (start..self.line_end(line)).find(|&i| !matches!(self.doc.rope.char(i), ' ' | '\t')).unwrap_or(start);
        let target = if self.sel.head == first_text && first_text != start { start } else { first_text };
        self.set_head(target, extend);
    }

    pub fn move_end(&mut self, extend: bool) {
        let line = self.line_of(self.sel.head);
        self.set_head(self.line_end(line), extend);
    }

    /// Move the caret `delta` lines up (negative) or down, keeping the column.
    pub fn move_vertical(&mut self, delta: isize, extend: bool) {
        let head = self.sel.head;
        let line = self.line_of(head);
        let col = self.sticky_col.unwrap_or_else(|| self.column_of(head));
        let target_line = line as isize + delta;
        let target = if target_line < 0 {
            0
        } else if target_line as usize >= self.line_count() {
            self.len()
        } else {
            let l = target_line as usize;
            (self.line_start(l) + col).min(self.line_end(l))
        };
        self.set_head(target, extend);
        self.sticky_col = Some(col);
    }

    /// Drop the selection (and any column box); the caret stays where it is.
    pub fn unselect(&mut self) {
        self.column = None;
        self.sel = Selection::caret(self.sel.head);
        self.last_kind = Kind::Other;
    }

    pub fn select_all(&mut self) {
        self.sel = Selection { anchor: 0, head: self.len() };
        self.last_kind = Kind::Other;
    }

    // ---- search support and line commands ----

    pub fn select_range(&mut self, a: usize, b: usize) {
        let len = self.len();
        self.sel = Selection { anchor: a.min(len), head: b.min(len) };
        self.sticky_col = None;
        self.last_kind = Kind::Other;
    }

    /// Apply replacements (ascending, non-overlapping char ranges) as ONE undo step.
    /// The caret ends after the first replacement. Returns how many were applied.
    pub fn replace_many(&mut self, edits: &[(usize, usize, String)]) -> usize {
        for (i, (a, b, t)) in edits.iter().enumerate().rev() {
            // The highest edit opens the undo group, all lower ones join it.
            self.apply(*a, *b, t, Kind::Other, i + 1 != edits.len());
        }
        edits.len()
    }

    /// Go to a 1-based line and column (column defaults to 1). False when the line does not exist.
    pub fn goto_line(&mut self, line: usize, col: usize) -> bool {
        if line == 0 || line > self.line_count() {
            return false;
        }
        let l = line - 1;
        let pos = (self.line_start(l) + col.max(1) - 1).min(self.line_end(l));
        self.move_to(pos, false);
        true
    }

    /// Lines touched by the selection; a selection that ends exactly at a line start does not
    /// include that last line.
    pub fn selected_lines(&self) -> (usize, usize) {
        let (a, b) = self.sel.range();
        let l1 = self.line_of(a);
        let mut l2 = self.line_of(b);
        if b > a && l2 > l1 && b == self.line_start(l2) {
            l2 -= 1;
        }
        (l1, l2)
    }

    /// End of `line` including its line break.
    fn line_full_end(&self, line: usize) -> usize {
        if line + 1 < self.line_count() {
            self.line_start(line + 1)
        } else {
            self.len()
        }
    }

    /// Text of the selected lines including their line breaks (copy/cut line).
    pub fn selected_lines_text(&self) -> String {
        let (l1, l2) = self.selected_lines();
        self.doc.rope.slice(self.line_start(l1)..self.line_full_end(l2)).to_string()
    }

    pub fn cut_lines(&mut self) -> String {
        let (l1, l2) = self.selected_lines();
        let (a, b) = (self.line_start(l1), self.line_full_end(l2));
        let text = self.doc.rope.slice(a..b).to_string();
        if a < b {
            self.apply(a, b, "", Kind::Other, false);
        }
        text
    }

    /// Delete the caret line with its break; on the last line only its text.
    pub fn delete_line(&mut self) {
        let l = self.line_of(self.sel.head);
        let a = self.line_start(l);
        let b = if l + 1 < self.line_count() { self.line_start(l + 1) } else { self.line_end(l) };
        if a < b {
            self.apply(a, b, "", Kind::Other, false);
        }
    }

    pub fn delete_to_line_start(&mut self) {
        let head = self.sel.head;
        let a = self.line_start(self.line_of(head));
        if a < head {
            self.apply(a, head, "", Kind::Other, false);
        }
    }

    pub fn delete_to_line_end(&mut self) {
        let head = self.sel.head;
        let b = self.line_end(self.line_of(head));
        if head < b {
            self.apply(head, b, "", Kind::Other, false);
        }
    }

    /// Copy the caret line below itself; the caret stays where it was.
    pub fn duplicate_line(&mut self) {
        let l = self.line_of(self.sel.head);
        let (s, e) = (self.line_start(l), self.line_end(l));
        let text = self.doc.rope.slice(s..e).to_string();
        let keep = self.sel;
        let ins = format!("{}{text}", self.doc.meta.eol.as_str());
        self.apply(e, e, &ins, Kind::Other, false);
        self.set_selection_keep_history(keep);
    }

    /// Restore a selection after an edit and make redo land on it too.
    fn set_selection_keep_history(&mut self, sel: Selection) {
        self.sel = sel;
        if let Some(g) = self.undo.last_mut() {
            g.after = sel;
        }
    }

    /// Move the selected lines up or down by one line, keeping the final-newline state.
    /// Returns false when nothing can move.
    pub fn move_lines(&mut self, up: bool) -> bool {
        let (l1, l2) = self.selected_lines();
        let n = self.line_count();
        let eol = self.doc.meta.eol.as_str();
        let text = |s: &Self, a: usize, b: usize| s.doc.rope.slice(a..b).to_string();
        let has_eol = |t: &str| t.ends_with('\n') || t.ends_with('\r');
        let strip = |t: &str| t.strip_suffix("\r\n").or_else(|| t.strip_suffix('\n')).or_else(|| t.strip_suffix('\r')).unwrap_or(t).to_owned();
        let (from, to, new_text, delta): (usize, usize, String, isize);
        if up {
            if l1 == 0 {
                return false;
            }
            let (a_s, b_s, b_e) = (self.line_start(l1 - 1), self.line_start(l1), self.line_full_end(l2));
            let (a, b) = (text(self, a_s, b_s), text(self, b_s, b_e));
            let last_no_eol = l2 + 1 == n && !has_eol(&b);
            new_text = if last_no_eol { format!("{b}{eol}{}", strip(&a)) } else { format!("{b}{a}") };
            (from, to, delta) = (a_s, b_e, -(a.chars().count() as isize));
        } else {
            if l2 + 1 >= n {
                return false;
            }
            let (b_s, c_s, c_e) = (self.line_start(l1), self.line_start(l2 + 1), self.line_full_end(l2 + 1));
            let (b, c) = (text(self, b_s, c_s), text(self, c_s, c_e));
            if l2 + 2 == n && c.is_empty() {
                return false; // the empty last line stays last
            }
            let last_no_eol = l2 + 2 == n && !has_eol(&c);
            new_text = if last_no_eol { format!("{c}{eol}{}", strip(&b)) } else { format!("{c}{b}") };
            (from, to, delta) = (b_s, c_e, (c.chars().count() + if last_no_eol { eol.chars().count() } else { 0 }) as isize);
        }
        let sel = self.sel;
        self.apply(from, to, &new_text, Kind::Other, false);
        let new_end = from + new_text.chars().count();
        let shift = |p: usize| ((p as isize + delta).max(0) as usize).min(new_end);
        self.set_selection_keep_history(Selection { anchor: shift(sel.anchor), head: shift(sel.head) });
        true
    }

    /// Lines to work on: the selected ones, or the whole document when the selection is
    /// within one line (used by sort and trim).
    fn target_lines(&self) -> (usize, usize) {
        let (l1, l2) = self.selected_lines();
        if l1 == l2 { (0, self.line_count() - 1) } else { (l1, l2) }
    }

    /// Replace the text of lines `l1..=l2` (without the final line break) as one edit.
    /// False when the text is already the same.
    pub fn replace_line_block(&mut self, l1: usize, l2: usize, new_text: &str) -> bool {
        let (a, b) = (self.line_start(l1), self.line_end(l2));
        let changes = self.doc.rope.slice(a..b) != new_text;
        if changes {
            self.apply(a, b, new_text, Kind::Other, false);
            self.select_range(a, a + new_text.chars().count());
            if let Some(g) = self.undo.last_mut() {
                g.after = self.sel;
            }
        }
        changes
    }

    /// The text of lines `l1..=l2`, one string per line without its break.
    pub fn block_lines(&self, l1: usize, l2: usize) -> Vec<String> {
        (l1..=l2).map(|l| self.doc.rope.slice(self.line_start(l)..self.line_end(l)).to_string()).collect()
    }

    /// Apply a line command to the selected lines (or the whole document).
    pub fn line_op(&mut self, op: crate::core::textops::LineOp) {
        let (l1, mut l2) = self.target_lines();
        // The empty "line" after the final line break is not a line to count: it would pair with a blank line.
        if op == crate::core::textops::LineOp::SingleOccurrence && l2 > l1 && self.line_start(l2) == self.len() {
            l2 -= 1;
        }
        let lines = crate::core::textops::apply_lines(op, self.block_lines(l1, l2));
        let eol = self.doc.meta.eol.as_str();
        self.replace_line_block(l1, l2, &lines.join(eol));
    }

    /// "Modify Lines": add a prefix and an append text (with numbering placeholders)
    /// to every selected line, then select those whole lines.
    pub fn modify_lines(&mut self, prefix: &str, append: &str) {
        let (l1, l2) = self.selected_lines();
        let lines = crate::core::textops::modify_lines(&self.block_lines(l1, l2), l1 + 1, prefix, append);
        let eol = self.doc.meta.eol.as_str();
        self.replace_line_block(l1, l2, &lines.join(eol));
    }

    pub fn align_lines(&mut self, mode: crate::core::textops::AlignMode) {
        let (l1, l2) = self.selected_lines();
        let lines = crate::core::textops::align_lines(&self.block_lines(l1, l2), mode);
        let eol = self.doc.meta.eol.as_str();
        self.replace_line_block(l1, l2, &lines.join(eol));
    }

    /// Hard-wrap the selection (starting at the beginning of its first line) at `n` columns.
    pub fn wrap_to_column(&mut self, n: usize) {
        let (a, b) = self.sel.range();
        if a == b {
            return;
        }
        let start = self.line_start(self.line_of(a));
        let text = self.doc.rope.slice(start..b).to_string();
        let new = crate::core::textops::wrap_to_column(&text, n, self.doc.meta.eol.as_str());
        if new != text {
            self.apply(start, b, &new, Kind::Other, false);
            let end = start + new.chars().count();
            self.set_selection_keep_history(Selection { anchor: start, head: end });
        }
    }

    /// Apply a text command to the selection (nothing happens without one).
    pub fn text_op(&mut self, op: crate::core::textops::TextOp) {
        let (a, b) = self.sel.range();
        if a == b {
            return;
        }
        let t = self.doc.rope.slice(a..b).to_string();
        self.replace_selection_text(&crate::core::textops::apply_text(op, &t));
    }

    /// Surround the selection with `before` and `after`. The selection stays over the original
    /// text; without a selection the pair is inserted and the caret lands between the two parts.
    pub fn enclose_selection(&mut self, before: &str, after: &str) {
        let sel = self.sel;
        let (a, b) = sel.range();
        let t = self.doc.rope.slice(a..b).to_string();
        let new = crate::core::textops::enclose(&t, before, after);
        self.apply(a, b, &new, Kind::Other, false);
        let shift = before.chars().count();
        let (na, nb) = (a + shift, b + shift);
        self.set_selection_keep_history(if sel.anchor <= sel.head { Selection { anchor: na, head: nb } } else { Selection { anchor: nb, head: na } });
    }

    /// The word characters directly before the caret and where they start.
    pub fn word_prefix(&self) -> (String, usize) {
        let head = self.sel.head;
        let mut start = head;
        while start > 0 {
            let c = self.doc.rope.char(start - 1);
            if c.is_alphanumeric() || c == '_' {
                start -= 1;
            } else {
                break;
            }
        }
        (self.doc.rope.slice(start..head).to_string(), start)
    }

    /// Words in the document that continue the word before the caret.
    pub fn completion_candidates(&self, limit: usize) -> Vec<String> {
        let (prefix, start) = self.word_prefix();
        if prefix.is_empty() {
            return Vec::new();
        }
        // Scan a window around the caret for big documents.
        const WINDOW: usize = 2_000_000;
        let (from, to) = (start.saturating_sub(WINDOW / 2), (start + WINDOW / 2).min(self.len()));
        let text = self.doc.rope.slice(from..to).to_string();
        crate::core::textops::word_candidates(&text, &prefix, limit)
    }

    /// Replace the word before the caret with `word`.
    pub fn complete_with(&mut self, word: &str) {
        let (_, start) = self.word_prefix();
        let head = self.sel.head;
        self.apply(start, head, word, Kind::Other, false);
    }

    fn replace_selection_text(&mut self, n: &str) {
        let (a, b) = self.sel.range();
        if self.doc.rope.slice(a..b) == n {
            return;
        }
        let keep = self.sel;
        self.apply(a, b, n, Kind::Other, false);
        let end = a + n.chars().count();
        self.set_selection_keep_history(if keep.anchor <= keep.head { Selection { anchor: a, head: end } } else { Selection { anchor: end, head: a } });
    }

    /// Upper or lower case for the selection.
    pub fn convert_case(&mut self, upper: bool) {
        let (a, b) = self.sel.range();
        if a == b {
            return;
        }
        let t = self.doc.rope.slice(a..b).to_string();
        let n = if upper { t.to_uppercase() } else { t.to_lowercase() };
        if n != t {
            let keep = self.sel;
            self.apply(a, b, &n, Kind::Other, false);
            let end = a + n.chars().count();
            self.set_selection_keep_history(if keep.anchor <= keep.head { Selection { anchor: a, head: end } } else { Selection { anchor: end, head: a } });
        }
    }

    /// Join the selected lines (or the caret line with the next) with single spaces.
    pub fn join_lines(&mut self) {
        let (mut l1, mut l2) = self.selected_lines();
        if l1 == l2 {
            if l2 + 1 >= self.line_count() {
                return;
            }
            l2 += 1;
        }
        l1 = l1.min(l2);
        let lines = self.block_lines(l1, l2);
        let mut out = lines[0].trim_end().to_owned();
        for l in &lines[1..] {
            let t = l.trim();
            if t.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(t);
        }
        self.replace_line_block(l1, l2, &out);
    }

    /// Sort lines (selected lines, or the whole document).
    pub fn sort_lines(&mut self, descending: bool, ignore_case: bool) {
        let (l1, l2) = self.target_lines();
        let mut lines = self.block_lines(l1, l2);
        let key = |s: &String| if ignore_case { s.to_lowercase() } else { s.clone() };
        lines.sort_by_key(key);
        if descending {
            lines.reverse();
        }
        let eol = self.doc.meta.eol.as_str();
        self.replace_line_block(l1, l2, &lines.join(eol));
    }

    /// Remove trailing spaces and tabs (selected lines, or the whole document).
    pub fn trim_trailing(&mut self) {
        let (l1, l2) = self.target_lines();
        let lines: Vec<String> = self.block_lines(l1, l2).into_iter().map(|l| l.trim_end_matches([' ', '\t']).to_owned()).collect();
        let eol = self.doc.meta.eol.as_str();
        self.replace_line_block(l1, l2, &lines.join(eol));
    }

    /// Indent (insert a tab) or unindent (remove a tab or up to 4 spaces) the selected lines.
    /// Empty lines are not indented. The selection then covers the changed lines.
    pub fn indent_lines(&mut self, unindent: bool) {
        let (l1, l2) = self.selected_lines();
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        for l in l1..=l2 {
            let s = self.line_start(l);
            let e = self.line_end(l);
            if unindent {
                let mut n = 0;
                if s < e && self.doc.rope.char(s) == '\t' {
                    n = 1;
                } else {
                    while n < TAB_WIDTH && s + n < e && self.doc.rope.char(s + n) == ' ' {
                        n += 1;
                    }
                }
                if n > 0 {
                    edits.push((s, s + n, String::new()));
                }
            } else if s < e {
                edits.push((s, s, "\t".to_owned()));
            }
        }
        if edits.is_empty() {
            return;
        }
        self.replace_many(&edits);
        let (a, b) = (self.line_start(l1), self.line_end(l2));
        self.select_range(a, b);
        if let Some(g) = self.undo.last_mut() {
            g.after = self.sel;
        }
    }

    /// Toggle line comments on the selected lines: blank lines are skipped, the
    /// first non-blank line decides between commenting and uncommenting, markers go to column 0 or
    /// to the smallest indent. A space follows the marker (removed again when uncommenting).
    /// False when nothing was done (column box, no token, only blank lines).
    pub fn toggle_line_comment(&mut self, token: &str, at_indent: bool) -> bool {
        if self.column.is_some() || token.is_empty() {
            return false;
        }
        let (l1, l2) = self.selected_lines();
        let rope = &self.doc.rope;
        // (line, first non-blank char index)
        let lines: Vec<(usize, usize)> = (l1..=l2)
            .filter_map(|l| {
                let (s, e) = (self.line_start(l), self.line_end(l));
                (s..e).find(|&i| !matches!(rope.char(i), ' ' | '\t')).map(|i| (l, i))
            })
            .collect();
        let Some(&(_, first_at)) = lines.first() else { return false };
        let tok: Vec<char> = token.to_lowercase().chars().collect();
        let starts = |at: usize, end: usize| -> bool { at + tok.len() <= end && (0..tok.len()).all(|k| rope.char(at + k).to_lowercase().eq(tok[k].to_lowercase())) };
        let first_end = self.line_end(lines[0].0);
        let uncomment = starts(first_at, first_end);
        let bare = token.trim_end();
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        if uncomment {
            for &(l, at) in &lines {
                let end = self.line_end(l);
                if starts(at, end) {
                    let mut to = at + tok.len();
                    if !token.ends_with(' ') && to < end && rope.char(to) == ' ' {
                        to += 1;
                    }
                    edits.push((at, to, String::new()));
                }
            }
        } else {
            let col0 = if at_indent {
                lines.iter().map(|&(l, at)| at - self.line_start(l)).min().unwrap_or(0)
            } else {
                0
            };
            let ins = if token.ends_with(' ') { token.to_owned() } else { format!("{bare} ") };
            for &(l, _) in &lines {
                edits.push((self.line_start(l) + col0, self.line_start(l) + col0, ins.clone()));
            }
        }
        if edits.is_empty() {
            return false;
        }
        let had_selection = !self.sel.is_empty();
        self.replace_many(&edits);
        if had_selection {
            let (a, b) = (self.line_start(l1), self.line_end(l2));
            self.select_range(a, b);
            if let Some(g) = self.undo.last_mut() {
                g.after = self.sel;
            }
        }
        true
    }

    /// Wrap the selection in a block comment, or unwrap it when it already is one.
    pub fn toggle_block_comment(&mut self, open: &str, close: &str) -> bool {
        if self.column.is_some() || self.sel.is_empty() {
            return false;
        }
        let (a, b) = self.sel.range();
        let t = self.doc.rope.slice(a..b).to_string();
        if t.len() >= open.len() + close.len() && t.starts_with(open) && t.ends_with(close) {
            let inner = t[open.len()..t.len() - close.len()].to_owned();
            self.apply(a, b, &inner, Kind::Other, false);
            let n = inner.chars().count();
            self.set_selection_keep_history(Selection { anchor: a, head: a + n });
        } else {
            self.enclose_selection(open, close);
        }
        true
    }

    // ---- column (box) selection ----

    /// Char index in `line` for display column `col`, and how many spaces are missing when the
    /// line ends before that column.
    pub fn col_to_index(&self, line: usize, col: usize) -> (usize, usize) {
        let (s, e) = (self.line_start(line), self.line_end(line));
        let (mut acc, mut i) = (0usize, s);
        while i < e {
            let w = if self.doc.rope.char(i) == '\t' { TAB_WIDTH - acc % TAB_WIDTH } else { 1 };
            if acc >= col || acc + w > col {
                break;
            }
            acc += w;
            i += 1;
        }
        if i == e && acc < col { (e, col - acc) } else { (i, 0) }
    }

    /// Display column of char index `pos` inside its line.
    pub fn display_col(&self, pos: usize) -> usize {
        let line = self.line_of(pos);
        let s = self.line_start(line);
        advance_col(0, &self.doc.rope.slice(s..pos.max(s)).to_string())
    }

    fn column_sync_selection(&mut self) {
        if let Some(c) = self.column {
            let anchor = self.col_to_index(c.anchor_line.min(self.line_count() - 1), c.anchor_col).0;
            let head = self.col_to_index(c.head_line.min(self.line_count() - 1), c.head_col).0;
            self.sel = Selection { anchor, head };
        }
    }

    /// Start a column selection (zero width) at a line and display column.
    pub fn column_begin(&mut self, line: usize, col: usize) {
        let line = line.min(self.line_count() - 1);
        self.column = Some(ColumnSel { anchor_line: line, anchor_col: col, head_line: line, head_col: col });
        self.column_sync_selection();
        self.sticky_col = None;
        self.last_kind = Kind::Other;
    }

    /// Set the whole box at once (mouse drag: press point and current point).
    pub fn column_set(&mut self, anchor: (usize, usize), head: (usize, usize)) {
        let last = self.line_count() - 1;
        self.column = Some(ColumnSel { anchor_line: anchor.0.min(last), anchor_col: anchor.1, head_line: head.0.min(last), head_col: head.1 });
        self.column_sync_selection();
        self.sticky_col = None;
        self.last_kind = Kind::Other;
    }

    pub fn column_extend_to(&mut self, line: usize, col: usize) {
        let line = line.min(self.line_count() - 1);
        if let Some(c) = &mut self.column {
            c.head_line = line;
            c.head_col = col;
            self.column_sync_selection();
        } else {
            self.column_begin(line, col);
        }
    }

    /// Shift+Alt+arrows: extend the box (a new one starts at the caret).
    pub fn column_move(&mut self, d_line: isize, d_col: isize) {
        if self.column.is_none() {
            let (l, c) = (self.line_of(self.sel.head), self.display_col(self.sel.head));
            self.column_begin(l, c);
        }
        if let Some(c) = self.column {
            let line = (c.head_line as isize + d_line).clamp(0, self.line_count() as isize - 1) as usize;
            let col = (c.head_col as isize + d_col).max(0) as usize;
            self.column_extend_to(line, col);
        }
    }

    /// Leave the box; the caret stays where it was.
    pub fn column_clear(&mut self) {
        if self.column.take().is_some() {
            let h = self.sel.head;
            self.sel = Selection::caret(h);
        }
    }

    /// Turn a box with width into the vertical caret line at its head column (nothing is deleted).
    /// Typing, Backspace and Del act at that line on every row; Cut/Delete-menu remove the box.
    pub fn column_collapse(&mut self) {
        if let Some(c) = self.column {
            self.column = Some(ColumnSel { anchor_col: c.head_col, head_col: c.head_col, ..c });
            self.column_sync_selection();
        }
    }

    /// True for a box with width (something to copy or delete).
    pub fn column_has_width(&self) -> bool {
        self.column.is_some_and(|c| {
            let (lo, hi) = c.cols();
            hi > lo
        })
    }

    fn column_slices(&self) -> Vec<(usize, usize)> {
        let Some(c) = self.column else { return Vec::new() };
        let ((r1, r2), (lo, hi)) = (c.rows(), c.cols());
        (r1..=r2.min(self.line_count() - 1)).map(|l| (self.col_to_index(l, lo).0, self.col_to_index(l, hi).0)).collect()
    }

    /// The text of the box: one slice per row, joined with the document line break.
    pub fn column_selected_text(&self) -> String {
        let eol = self.doc.meta.eol.as_str();
        self.column_slices().iter().map(|&(a, b)| self.doc.rope.slice(a..b).to_string()).collect::<Vec<_>>().join(eol)
    }

    /// Replace the box on every row with `texts(row)`; short rows are padded with spaces up to
    /// the box. One undo step. The box becomes a zero-width caret line after the new text.
    fn column_edit(&mut self, texts: &dyn Fn(usize) -> String) {
        let Some(c) = self.column else { return };
        let ((r1, r2), (lo, hi)) = (c.rows(), c.cols());
        let r2 = r2.min(self.line_count() - 1);
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        let mut new_col = lo;
        let mut multiline = false;
        for (k, line) in (r1..=r2).enumerate() {
            let (a, pad) = self.col_to_index(line, lo);
            let b = if hi > lo { self.col_to_index(line, hi).0 } else { a };
            let ins = texts(k);
            multiline |= ins.contains('\n') || ins.contains('\r');
            new_col = new_col.max(advance_col(lo, &ins));
            let text = if ins.is_empty() { String::new() } else { format!("{}{ins}", " ".repeat(pad)) };
            if a != b || !text.is_empty() {
                edits.push((a, b, text));
            }
        }
        if edits.is_empty() {
            self.column = Some(ColumnSel { anchor_col: lo, head_col: lo, ..c });
            self.column_sync_selection();
            return;
        }
        let before = self.sel;
        self.replace_many(&edits);
        if let Some(g) = self.undo.last_mut() {
            g.before = before;
        }
        if multiline {
            return; // line count changed: the box is gone, the caret stays after the first insert
        }
        self.column = Some(ColumnSel { anchor_col: new_col, head_col: new_col, ..c });
        self.column_sync_selection();
        if let Some(g) = self.undo.last_mut() {
            g.after = self.sel;
        }
    }

    /// Typed text goes to every row.
    pub fn column_insert(&mut self, text: &str) {
        self.column_collapse();
        let t = text.to_owned();
        self.column_edit(&move |_| t.clone());
    }

    /// Paste: one clipboard line per row when the counts match, otherwise the whole text on every row.
    pub fn column_paste(&mut self, text: &str) {
        let Some(c) = self.column else { return };
        let (r1, r2) = c.rows();
        let rows = r2 - r1 + 1;
        let lines: Vec<String> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_owned()).collect();
        let lines = if lines.len() > 1 && lines.last().is_some_and(String::is_empty) { lines[..lines.len() - 1].to_vec() } else { lines };
        if rows > 1 && lines.len() == rows {
            self.column_edit(&move |k| lines[k].clone());
        } else {
            let t = text.to_owned();
            self.column_edit(&move |_| t.clone());
        }
    }

    pub fn column_delete(&mut self) {
        self.column_edit(&|_| String::new());
    }

    /// Backspace: one character left of the caret column on every row (a box first becomes the caret line).
    pub fn column_backspace(&mut self) {
        self.column_collapse();
        let Some(c) = self.column else { return };
        let ((r1, r2), lo) = (c.rows(), c.cols().0);
        if lo == 0 {
            return;
        }
        let mut edits = Vec::new();
        for line in r1..=r2.min(self.line_count() - 1) {
            let (a, pad) = self.col_to_index(line, lo);
            if pad == 0 && a > self.line_start(line) {
                edits.push((a - 1, a, String::new()));
            }
        }
        if !edits.is_empty() {
            let before = self.sel;
            self.replace_many(&edits);
            if let Some(g) = self.undo.last_mut() {
                g.before = before;
            }
        }
        self.column = Some(ColumnSel { anchor_col: lo - 1, head_col: lo - 1, ..c });
        self.column_sync_selection();
        if let Some(g) = self.undo.last_mut() {
            g.after = self.sel;
        }
    }

    pub fn column_delete_forward(&mut self) {
        self.column_collapse();
        let Some(c) = self.column else { return };
        let ((r1, r2), lo) = (c.rows(), c.cols().0);
        let mut edits = Vec::new();
        for line in r1..=r2.min(self.line_count() - 1) {
            let (a, pad) = self.col_to_index(line, lo);
            if pad == 0 && a < self.line_end(line) {
                edits.push((a, a + 1, String::new()));
            }
        }
        if !edits.is_empty() {
            self.replace_many(&edits);
            self.column = Some(ColumnSel { anchor_col: lo, head_col: lo, ..c });
            self.column_sync_selection();
            if let Some(g) = self.undo.last_mut() {
                g.after = self.sel;
            }
        }
    }

    /// Run a text command (case change, ...) over the slice of every row; the box keeps its place.
    pub fn column_map(&mut self, f: &dyn Fn(&str) -> String) {
        let Some(c) = self.column else { return };
        let slices = self.column_slices();
        let edits: Vec<(usize, usize, String)> = slices
            .iter()
            .filter_map(|&(a, b)| {
                let old = self.doc.rope.slice(a..b).to_string();
                let new = f(&old);
                (new != old).then_some((a, b, new))
            })
            .collect();
        if edits.is_empty() {
            return;
        }
        let before = self.sel;
        self.replace_many(&edits);
        if let Some(g) = self.undo.last_mut() {
            g.before = before;
        }
        self.column = Some(c);
        self.column_sync_selection();
        if let Some(g) = self.undo.last_mut() {
            g.after = self.sel;
        }
    }

    /// Number the rows 1, 2, 3 ... at the box (right-aligned to a common width).
    pub fn column_number_rows(&mut self) {
        let Some(c) = self.column else { return };
        let (r1, r2) = c.rows();
        let w = (r2 - r1 + 1).to_string().len();
        self.column_edit(&move |k| format!("{:>w$}", k + 1));
    }

    /// Append text written by another process (follow mode). Not an undo step and
    /// not a modification: only positions after the end move, so history stays valid.
    pub fn append_external(&mut self, text: &str) {
        let end = self.len();
        self.rev = next_rev();
        self.column = None;
        self.touch(end);
        self.doc.rope.insert(end, text);
        if let Some(saved) = &mut self.saved {
            saved.insert(saved.len_chars(), text); // it is on disk already
        }
    }

    /// Convert every line break to `target` as ONE undo step and make it the document EOL.
    pub fn convert_eol(&mut self, target: crate::core::eol::Eol) {
        let old = self.text();
        let new = crate::core::eol::convert(&old, target);
        if new != old {
            let caret = self.sel.head.min(self.len());
            let line = self.line_of(caret);
            let col = self.column_of(caret);
            self.apply(0, self.len(), &new, Kind::Other, false);
            let pos = (self.line_start(line) + col).min(self.line_end(line));
            self.sel = Selection::caret(pos);
        }
        self.doc.meta.eol = target;
        self.doc.meta.mixed_eol = false;
    }

    /// Replace the whole buffer with a freshly loaded document (file was truncated/rotated).
    pub fn reload(&mut self, doc: Document) {
        *self = Editor::new(doc);
    }

    // ---- words ----

    fn class_at(&self, i: usize) -> CharClass {
        // The end of the text (a caret can be there) counts as a line break.
        if i >= self.len() {
            return CharClass::Break;
        }
        match self.doc.rope.char(i) {
            '\n' | '\r' => CharClass::Break,
            c if c.is_whitespace() => CharClass::Space,
            c if c.is_alphanumeric() || c == '_' => CharClass::Word,
            _ => CharClass::Punct,
        }
    }

    /// Start of the word run before `pos`: skips blanks, then one run of equal class.
    /// A line break is a stop of its own (CRLF counts once).
    pub fn prev_word(&self, pos: usize) -> usize {
        let mut i = pos.min(self.len());
        if i == 0 {
            return 0;
        }
        if self.class_at(i - 1) == CharClass::Break {
            return self.prev_boundary(i);
        }
        while i > 0 && self.class_at(i - 1) == CharClass::Space {
            i -= 1;
        }
        if i == 0 {
            return 0;
        }
        let class = self.class_at(i - 1);
        if class == CharClass::Break {
            return i;
        }
        while i > 0 && self.class_at(i - 1) == class {
            i -= 1;
        }
        i
    }

    /// End of the word run after `pos`: one run of equal class, then trailing blanks.
    pub fn next_word(&self, pos: usize) -> usize {
        let len = self.len();
        let mut i = pos.min(len);
        if i >= len {
            return len;
        }
        let class = self.class_at(i);
        if class == CharClass::Break {
            return self.next_boundary(i);
        }
        if class != CharClass::Space {
            while i < len && self.class_at(i) == class {
                i += 1;
            }
        }
        while i < len && self.class_at(i) == CharClass::Space {
            i += 1;
        }
        i
    }

    pub fn move_word_left(&mut self, extend: bool) {
        let t = self.prev_word(self.sel.head);
        self.set_head(t, extend);
    }

    pub fn move_word_right(&mut self, extend: bool) {
        let t = self.next_word(self.sel.head);
        self.set_head(t, extend);
    }

    /// Ctrl+Backspace. With a selection it deletes the selection.
    pub fn delete_word_left(&mut self) {
        if !self.sel.is_empty() {
            return self.delete_selection();
        }
        let pos = self.sel.head;
        let from = self.prev_word(pos);
        if from < pos {
            self.apply(from, pos, "", Kind::Other, false);
        }
    }

    /// Ctrl+Delete. With a selection it deletes the selection.
    pub fn delete_word_right(&mut self) {
        if !self.sel.is_empty() {
            return self.delete_selection();
        }
        let pos = self.sel.head;
        let to = self.next_word(pos);
        if to > pos {
            self.apply(pos, to, "", Kind::Other, false);
        }
    }

    /// Double click: select the run of equal class around `pos` (no trailing blanks).
    pub fn select_word_at(&mut self, pos: usize) {
        let len = self.len();
        if len == 0 {
            return;
        }
        let p = pos.min(len);
        // At the very end, or on a line break, use the character before.
        let at = if p == len || self.class_at(p) == CharClass::Break { p.saturating_sub(1) } else { p };
        let class = self.class_at(at);
        if class == CharClass::Break {
            return self.move_to(p, false);
        }
        let (mut a, mut b) = (at, at + 1);
        while a > 0 && self.class_at(a - 1) == class {
            a -= 1;
        }
        while b < len && self.class_at(b) == class {
            b += 1;
        }
        self.sel = Selection { anchor: a, head: b };
        self.sticky_col = None;
        self.last_kind = Kind::Other;
    }

    /// Triple click: select the whole line including its break.
    pub fn select_line_at(&mut self, pos: usize) {
        let line = self.line_of(pos);
        let start = self.line_start(line);
        let end = if line + 1 < self.line_count() { self.line_start(line + 1) } else { self.len() };
        self.sel = Selection { anchor: start, head: end };
        self.sticky_col = None;
        self.last_kind = Kind::Other;
    }

    fn set_head(&mut self, pos: usize, extend: bool) {
        self.sticky_col = None;
        self.sel.head = pos;
        if !extend {
            self.sel.anchor = pos;
        }
        self.last_kind = Kind::Other;
    }

    /// Previous grapheme boundary before `pos` (CRLF counts as one grapheme).
    pub fn prev_boundary(&self, pos: usize) -> usize {
        if pos == 0 {
            return 0;
        }
        self.boundary(pos, false)
    }

    pub fn next_boundary(&self, pos: usize) -> usize {
        if pos >= self.len() {
            return self.len();
        }
        self.boundary(pos, true)
    }

    fn boundary(&self, pos: usize, forward: bool) -> usize {
        // Work on a bounded window around `pos` so this is O(window), not O(file).
        const WINDOW: usize = 64;
        let start = pos.saturating_sub(WINDOW);
        let end = (pos + WINDOW).min(self.len());
        let text = self.doc.rope.slice(start..end).to_string();
        let byte_pos = text.char_indices().nth(pos - start).map_or(text.len(), |(i, _)| i);
        let mut cur = GraphemeCursor::new(byte_pos, text.len(), true);
        let result = if forward { cur.next_boundary(&text, 0) } else { cur.prev_boundary(&text, 0) };
        match result {
            Ok(Some(b)) => start + text[..b].chars().count(),
            // Window edge reached (e.g. a very long run of combining marks): step one char.
            _ => {
                if forward {
                    pos + 1
                } else {
                    pos - 1
                }
            }
        }
    }
}

mod md;
pub use md::{MdState, Prefix};

#[cfg(test)]
mod tests {
    use super::*;

    fn ed(s: &str) -> Editor {
        Editor::with_text(s)
    }

    mod fuzz {
        use super::*;
        use proptest::prelude::*;

        #[derive(Clone, Debug)]
        enum Op {
            Insert(String),
            Backspace,
            Delete,
            Left(bool),
            Right(bool),
            Up(bool),
            Down(bool),
            Home(bool),
            End(bool),
            WordLeft(bool),
            WordRight(bool),
            DelWordLeft,
            DelWordRight,
            SelectWord(usize),
            SelectLine(usize),
            MoveTo(usize, bool),
            SelectAll,
            Undo,
            Redo,
            ConvertEol(u8),
            Append(String),
            Save,
            DupLine,
            DelLine,
            CutLines,
            MoveLines(bool),
            Indent(bool),
            DelToStart,
            DelToEnd,
            Goto(usize, usize),
        }

        fn text() -> impl Strategy<Value = String> {
            prop::collection::vec(prop::sample::select(vec!["a", "b", " ", "\t", "\n", "\r", "\r\n", "é", "€", "😀", "e\u{301}", "ж", "_", ".", "\u{2028}"]), 0..6).prop_map(|v| v.concat())
        }

        fn op() -> impl Strategy<Value = Op> {
            prop_oneof![
                text().prop_map(Op::Insert),
                Just(Op::Backspace),
                Just(Op::Delete),
                any::<bool>().prop_map(Op::Left),
                any::<bool>().prop_map(Op::Right),
                any::<bool>().prop_map(Op::Up),
                any::<bool>().prop_map(Op::Down),
                any::<bool>().prop_map(Op::Home),
                any::<bool>().prop_map(Op::End),
                any::<bool>().prop_map(Op::WordLeft),
                any::<bool>().prop_map(Op::WordRight),
                Just(Op::DelWordLeft),
                Just(Op::DelWordRight),
                (0usize..200).prop_map(Op::SelectWord),
                (0usize..200).prop_map(Op::SelectLine),
                (0usize..200, any::<bool>()).prop_map(|(p, e)| Op::MoveTo(p, e)),
                Just(Op::SelectAll),
                Just(Op::Undo),
                Just(Op::Redo),
                (0u8..3).prop_map(Op::ConvertEol),
                text().prop_map(Op::Append),
                Just(Op::Save),
                Just(Op::DupLine),
                Just(Op::DelLine),
                Just(Op::CutLines),
                any::<bool>().prop_map(Op::MoveLines),
                any::<bool>().prop_map(Op::Indent),
                Just(Op::DelToStart),
                Just(Op::DelToEnd),
                (0usize..12, 0usize..12).prop_map(|(l, c)| Op::Goto(l, c)),
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(400))]
            #[test]
            fn random_operations_never_panic_and_keep_selection_in_range(start in text(), ops in prop::collection::vec(op(), 1..60)) {
                let mut e = Editor::with_text(&start);
                for o in ops {
                    match o {
                        Op::Insert(t) => e.insert(&t),
                        Op::Backspace => e.backspace(),
                        Op::Delete => e.delete_forward(),
                        Op::Left(x) => e.move_left(x),
                        Op::Right(x) => e.move_right(x),
                        Op::Up(x) => e.move_vertical(-1, x),
                        Op::Down(x) => e.move_vertical(1, x),
                        Op::Home(x) => e.move_home(x),
                        Op::End(x) => e.move_end(x),
                        Op::WordLeft(x) => e.move_word_left(x),
                        Op::WordRight(x) => e.move_word_right(x),
                        Op::DelWordLeft => e.delete_word_left(),
                        Op::DelWordRight => e.delete_word_right(),
                        Op::SelectWord(p) => e.select_word_at(p),
                        Op::SelectLine(p) => e.select_line_at(p),
                        Op::MoveTo(p, x) => e.move_to(p, x),
                        Op::SelectAll => e.select_all(),
                        Op::Undo => { e.undo(); }
                        Op::Redo => { e.redo(); }
                        Op::ConvertEol(k) => e.convert_eol([crate::core::eol::Eol::Lf, crate::core::eol::Eol::CrLf, crate::core::eol::Eol::Cr][k as usize]),
                        Op::Append(t) => e.append_external(&t),
                        Op::Save => e.mark_saved(),
                        Op::DupLine => e.duplicate_line(),
                        Op::DelLine => e.delete_line(),
                        Op::CutLines => { e.cut_lines(); }
                        Op::MoveLines(up) => { e.move_lines(up); }
                        Op::Indent(un) => e.indent_lines(un),
                        Op::DelToStart => e.delete_to_line_start(),
                        Op::DelToEnd => e.delete_to_line_end(),
                        Op::Goto(l, c) => { e.goto_line(l, c); }
                    }
                    let len = e.len();
                    prop_assert!(e.sel.anchor <= len && e.sel.head <= len, "selection {:?} outside 0..={}", e.sel, len);
                    // Queries the UI performs every frame.
                    let lines = e.line_count();
                    for l in 0..lines {
                        let (s, t) = (e.line_start(l), e.line_end(l));
                        prop_assert!(s <= t && t <= len);
                    }
                    let _ = (e.line_of(e.sel.head), e.column_of(e.sel.head), e.selected_text());
                }
            }
        }
    }

    #[test]
    fn overwrite_replaces_the_next_char_but_not_a_line_break() {
        let mut e = ed("abc\ndef");
        e.overwrite = true;
        e.type_text("X");
        assert_eq!(e.text(), "Xbc\ndef");
        e.move_to(3, false);
        e.type_text("Y"); // at the line end: inserts
        assert_eq!(e.text(), "XbcY\ndef");
        e.overwrite = false;
        e.move_to(0, false);
        e.type_text("Z");
        assert_eq!(e.text(), "ZXbcY\ndef");
    }

    #[test]
    fn case_join_sort_and_trim() {
        let mut e = ed("b  \nA\n  c\nB");
        e.doc.meta.eol = crate::core::eol::Eol::Lf;
        e.trim_trailing();
        assert_eq!(e.text(), "b\nA\n  c\nB");
        e.move_to(0, false);
        e.sort_lines(false, true); // whole document, case-insensitive
        assert_eq!(e.text(), "  c\nA\nb\nB");
        e.sort_lines(true, false);
        assert_eq!(e.text(), "b\nB\nA\n  c");
        assert!(e.undo() && e.undo());
        assert_eq!(e.text(), "b\nA\n  c\nB");
        e.move_to(0, false);
        e.join_lines();
        assert_eq!(e.text(), "b A\n  c\nB");
        e.select_range(0, 3);
        e.convert_case(true);
        assert_eq!(e.text(), "B A\n  c\nB");
        e.convert_case(false);
        assert_eq!(e.text(), "b a\n  c\nB");
    }

    #[test]
    fn m3_commands_work_on_selection_and_lines_as_one_undo_step() {
        use crate::core::textops::{LineOp, TextOp};
        let mut e = ed("b\n\n\na10\na2\nb");
        e.doc.meta.eol = crate::core::eol::Eol::Lf;
        e.select_all();
        e.line_op(LineOp::MergeBlankLines);
        assert_eq!(e.text(), "b\n\na10\na2\nb");
        e.select_all();
        e.line_op(LineOp::RemoveBlankLines);
        e.select_all();
        e.line_op(LineOp::SortNatural);
        assert_eq!(e.text(), "a2\na10\nb\nb");
        e.select_all();
        e.line_op(LineOp::RemoveDuplicates);
        assert_eq!(e.text(), "a2\na10\nb");
        let mut once = self::ed("1\n\n2\n2\n\n3\n");
        once.doc.meta.eol = crate::core::eol::Eol::Lf;
        once.line_op(LineOp::SingleOccurrence);
        assert_eq!(once.text(), "1\n3\n", "repeated blank lines go, the final line break stays");
        e.select_range(0, 2);
        e.text_op(TextOp::IncreaseNumber);
        assert_eq!(e.text(), "a3\na10\nb");
        e.enclose_selection("[", "]");
        assert_eq!(e.text(), "[a3]\na10\nb");
        assert!(e.undo() && e.undo());
        assert_eq!(e.text(), "a2\na10\nb");
    }

    #[test]
    fn line_comment_toggles_by_the_first_line_and_skips_blank_lines() {
        let mut e = ed("    a\n\n  b\n");
        e.doc.meta.eol = crate::core::eol::Eol::Lf;
        e.select_all();
        assert!(e.toggle_line_comment("//", true));
        assert_eq!(e.text(), "  //   a\n\n  // b\n", "markers line up at the smallest indent");
        assert!(e.toggle_line_comment("//", true));
        assert_eq!(e.text(), "    a\n\n  b\n", "uncommenting removes marker and its space only");
        assert!(e.undo() && e.undo());
        assert_eq!(e.text(), "    a\n\n  b\n");
        // Mixed: the first non-blank line decides for all.
        let mut e = ed("x\n# y\n");
        e.doc.meta.eol = crate::core::eol::Eol::Lf;
        e.select_all();
        assert!(e.toggle_line_comment("#", false));
        assert_eq!(e.text(), "# x\n# # y\n");
        // Caret only: the current line; case-insensitive token; token with trailing space.
        let mut e = ed("REM go\nrest");
        e.doc.meta.eol = crate::core::eol::Eol::Lf;
        assert!(e.toggle_line_comment("rem ", false));
        assert_eq!(e.text(), "go\nrest");
        assert!(!ed("\n  \n").toggle_line_comment("#", false), "only blank lines");
        let mut e = ed("a\nb");
        e.column_begin(0, 0);
        assert!(!e.toggle_line_comment("#", false), "not in column mode");
    }

    #[test]
    fn block_comment_wraps_and_unwraps_the_selection() {
        let mut e = ed("a b c");
        e.select_range(2, 3);
        assert!(e.toggle_block_comment("/*", "*/"));
        assert_eq!(e.text(), "a /*b*/ c");
        assert!(e.toggle_block_comment("/*", "*/"), "selection is the inner text, so this wraps again");
        let mut e = ed("a /*b*/ c");
        e.select_range(2, 7);
        assert!(e.toggle_block_comment("/*", "*/"));
        assert_eq!(e.text(), "a b c");
        assert!(!ed("abc").toggle_block_comment("/*", "*/"), "needs a selection");
    }

    #[test]
    fn modify_align_and_wrap_on_selected_lines() {
        use crate::core::textops::AlignMode;
        let mut e = ed("a\nb\nc");
        e.doc.meta.eol = crate::core::eol::Eol::Lf;
        e.select_all();
        e.modify_lines("$(N)) ", ";");
        assert_eq!(e.text(), "1) a;\n2) b;\n3) c;");
        e.select_all();
        e.align_lines(AlignMode::Right);
        assert_eq!(e.text(), "1) a;\n2) b;\n3) c;"); // equal widths: nothing changes
        e.select_all();
        e.wrap_to_column(6);
        assert_eq!(e.text(), "1) a;\n2) b;\n3) c;");
        let mut e = ed("one two three four");
        e.select_all();
        e.wrap_to_column(9);
        assert_eq!(e.text(), "one two\nthree\nfour".replace('\n', e.doc.meta.eol.as_str()));
    }

    #[test]
    fn enclose_keeps_the_selection_or_puts_the_caret_between() {
        let mut e = ed("abc");
        e.select_range(1, 2);
        e.enclose_selection("<", ">");
        assert_eq!(e.text(), "a<b>c");
        assert_eq!(e.selected_text(), "b");
        let mut e = ed("");
        e.enclose_selection("(", ")");
        assert_eq!((e.text(), e.sel.head), ("()".to_string(), 1));
        assert!(e.undo());
        assert_eq!(e.text(), "");
    }

    #[test]
    fn column_insert_pads_short_rows_and_is_one_undo_step() {
        let mut e = ed("abcd\n\nabcd");
        e.doc.meta.eol = crate::core::eol::Eol::Lf;
        e.column_begin(0, 2);
        e.column_extend_to(2, 2);
        e.column_insert("X");
        assert_eq!(e.text(), "abXcd\n  X\nabXcd");
        e.column_insert("Y");
        assert_eq!(e.text(), "abXYcd\n  XY\nabXYcd");
        assert_eq!(e.column.map(|c| c.cols()), Some((4, 4)));
        assert!(e.undo());
        assert!(e.undo());
        assert_eq!(e.text(), "abcd\n\nabcd");
    }

    #[test]
    fn column_copy_delete_and_backspace() {
        let mut e = ed("abcd\nab\nabcd");
        e.doc.meta.eol = crate::core::eol::Eol::Lf;
        e.column_begin(0, 1);
        e.column_extend_to(2, 3);
        assert_eq!(e.column_selected_text(), "bc\nb\nbc");
        e.column_delete();
        assert_eq!(e.text(), "ad\na\nad");
        assert_eq!(e.column.map(|c| c.cols()), Some((1, 1)));
        e.column_backspace();
        assert_eq!(e.text(), "d\n\nd");
        e.column_begin(0, 0);
        e.column_extend_to(2, 0);
        e.column_delete_forward();
        assert_eq!(e.text(), "\n\n");
    }

    #[test]
    fn a_marked_column_acts_as_a_vertical_caret_for_typing_backspace_and_del() {
        let mut e = ed("abcd\nabcd\nabcd");
        e.doc.meta.eol = crate::core::eol::Eol::Lf;
        e.column_begin(0, 1);
        e.column_extend_to(2, 3); // box over "bc" on three rows, head column 3
        e.column_insert("X"); // inserted at the line, nothing replaced
        assert_eq!(e.text(), "abcXd\nabcXd\nabcXd");
        e.column_backspace();
        assert_eq!(e.text(), "abcd\nabcd\nabcd");
        e.column_begin(0, 1);
        e.column_extend_to(2, 3);
        e.column_backspace(); // one char left of the head column on every row
        assert_eq!(e.text(), "abd\nabd\nabd");
        e.column_begin(0, 1);
        e.column_extend_to(2, 2);
        e.column_delete_forward(); // one char right of the head column on every row
        assert_eq!(e.text(), "ab\nab\nab");
    }

    #[test]
    fn column_paste_per_row_or_whole_text() {
        let mut e = ed("a\nb\nc");
        e.doc.meta.eol = crate::core::eol::Eol::Lf;
        e.column_begin(0, 1);
        e.column_extend_to(2, 1);
        e.column_paste("1\n2\n3");
        assert_eq!(e.text(), "a1\nb2\nc3");
        let mut e = ed("a\nb");
        e.doc.meta.eol = crate::core::eol::Eol::Lf;
        e.column_begin(0, 0);
        e.column_extend_to(1, 0);
        e.column_paste("--");
        assert_eq!(e.text(), "--a\n--b");
        e.column_number_rows();
        assert_eq!(e.text(), "--1a\n--2b");
    }

    #[test]
    fn column_positions_expand_tabs_and_map_applies_per_row() {
        let mut e = ed("\txy\nabcdefgh");
        assert_eq!(e.col_to_index(0, 4), (1, 0));
        assert_eq!(e.col_to_index(0, 5), (2, 0));
        assert_eq!(e.col_to_index(0, 8), (3, 2));
        assert_eq!(e.display_col(2), 5);
        e.column_begin(0, 4);
        e.column_extend_to(1, 6);
        assert_eq!(e.column_selected_text().replace("\r\n", "\n"), "xy\nef");
        e.column_map(&|s| s.to_uppercase());
        assert_eq!(e.text().replace("\r\n", "\n"), "\tXY\nabcdEFgh");
    }

    #[test]
    fn column_is_cleared_by_other_edits_and_undo() {
        let mut e = ed("ab\ncd");
        e.column_begin(0, 1);
        e.column_extend_to(1, 1);
        e.insert("z");
        assert!(e.column.is_none());
        e.column_begin(0, 0);
        e.column_insert("q");
        assert!(e.undo());
        assert!(e.column.is_none());
    }

    #[test]
    fn replace_many_is_one_undo_step() {
        let mut e = ed("aa bb aa");
        let n = e.replace_many(&[(0, 2, "X".into()), (6, 8, "YYY".into())]);
        assert_eq!(n, 2);
        assert_eq!(e.text(), "X bb YYY");
        assert!(e.undo());
        assert_eq!(e.text(), "aa bb aa");
        assert!(e.redo());
        assert_eq!(e.text(), "X bb YYY");
    }

    #[test]
    fn goto_line_and_column() {
        let mut e = ed("abc\ndef\nghi");
        assert!(e.goto_line(2, 3));
        assert_eq!(e.sel.head, 6);
        assert!(e.goto_line(3, 99)); // column clamps to the line end
        assert_eq!(e.sel.head, 11);
        assert!(!e.goto_line(4, 1));
        assert!(!e.goto_line(0, 1));
    }

    #[test]
    fn duplicate_delete_and_cut_lines() {
        let mut e = ed("one\r\ntwo\r\nthree");
        e.doc.meta.eol = crate::core::eol::Eol::CrLf; // as a loaded CRLF file; new documents differ per platform
        e.move_to(5, false);
        e.duplicate_line();
        assert_eq!(e.text(), "one\r\ntwo\r\ntwo\r\nthree");
        assert_eq!(e.sel.head, 5);
        e.delete_line();
        assert_eq!(e.text(), "one\r\ntwo\r\nthree");
        e.move_to(e.len(), false);
        e.delete_line(); // last line: only its text goes, the previous break stays
        assert_eq!(e.text(), "one\r\ntwo\r\n");
        e.select_all();
        assert_eq!(e.cut_lines(), "one\r\ntwo\r\n");
        assert_eq!(e.text(), "");
    }

    #[test]
    fn delete_to_line_start_and_end() {
        let mut e = ed("hello world\nx");
        e.move_to(5, false);
        e.delete_to_line_end();
        assert_eq!(e.text(), "hello\nx");
        e.delete_to_line_start();
        assert_eq!(e.text(), "\nx");
    }

    #[test]
    fn move_lines_up_and_down_keep_the_final_newline_state() {
        let mut e = ed("a\nb\nc");
        e.doc.meta.eol = crate::core::eol::Eol::Lf; // the document EOL is what gets inserted
        e.move_to(2, false); // on "b"
        assert!(e.move_lines(true));
        assert_eq!(e.text(), "b\na\nc");
        assert_eq!(e.sel.head, 0);
        assert!(!e.move_lines(true)); // already first
        e.move_to(2, false); // on "a"
        assert!(e.move_lines(false));
        assert_eq!(e.text(), "b\nc\na"); // last line has no break, still none
        assert_eq!(e.sel.head, 4);
        assert!(!e.move_lines(false));
        assert!(e.undo());
        assert_eq!(e.text(), "b\na\nc");
        // With a trailing newline the empty last line stays put.
        let mut e = ed("a\nb\n");
        e.move_to(2, false);
        assert!(!e.move_lines(false));
        e.move_to(0, false);
        assert!(e.move_lines(false));
        assert_eq!(e.text(), "b\na\n");
    }

    #[test]
    fn move_multiple_selected_lines_as_a_block() {
        let mut e = ed("1\n2\n3\n4");
        e.select_range(2, 5); // "2\n3"
        assert!(e.move_lines(true));
        assert_eq!(e.text(), "2\n3\n1\n4");
        assert_eq!(e.selected_text(), "2\n3");
        // A selection ending at a line start does not include that line.
        let mut e = ed("1\n2\n3\n4");
        e.select_range(0, 4); // "1\n2\n"
        assert!(e.move_lines(false));
        assert_eq!(e.text(), "3\n1\n2\n4");
    }

    #[test]
    fn indent_and_unindent_selected_lines() {
        let mut e = ed("a\n\n  b\n    c\nd");
        e.select_range(0, e.len());
        e.indent_lines(false);
        assert_eq!(e.text(), "\ta\n\n\t  b\n\t    c\n\td");
        e.indent_lines(true);
        assert_eq!(e.text(), "a\n\n  b\n    c\nd");
        e.indent_lines(true);
        assert_eq!(e.text(), "a\n\nb\nc\nd");
    }

    #[test]
    fn matching_brace_finds_partner_in_both_directions() {
        let e = ed("a(b[c]{d})e");
        assert_eq!(e.matching_brace(1), Some((1, 9)));
        assert_eq!(e.matching_brace(10), Some((9, 1)), "caret right after the closing bracket");
        assert_eq!(e.matching_brace(3), Some((3, 5)));
        assert_eq!(e.matching_brace(0), None);
        assert_eq!(ed("(((").matching_brace(0), None, "unbalanced");
        assert_eq!(ed(")").matching_brace(1), None);
    }

    #[test]
    fn folds_follow_inserted_lines_like_bookmarks() {
        let mut e = ed("a\nb\nc\nd");
        e.folds = vec![2];
        e.move_to(0, false);
        e.insert("x\n");
        assert_eq!(e.folds, [3]);
        e.undo();
        assert_eq!(e.folds, [2]);
    }

    #[test]
    fn bookmarks_follow_inserted_and_removed_lines() {
        let mut e = ed("a\nb\nc\nd\ne");
        e.toggle_bookmark(1);
        e.toggle_bookmark(3);
        assert_eq!(e.bookmarks, [1, 3]);
        e.move_to(0, false);
        e.insert("new\n"); // a line above everything
        assert_eq!(e.bookmarks, [2, 4]);
        e.undo();
        assert_eq!(e.bookmarks, [1, 3]);
        // remove line "b" (line 1) with its break: its bookmark goes, later ones move up
        e.select_range(2, 4);
        e.delete_selection();
        assert_eq!(e.bookmarks, [2], "{:?} in {:?}", e.bookmarks, e.text());
        assert_eq!(e.next_bookmark(0), Some(2));
        assert_eq!(e.next_bookmark(2), Some(2));
        assert_eq!(e.prev_bookmark(2), Some(2));
        e.toggle_bookmark(2);
        assert_eq!(e.next_bookmark(0), None);
    }

    #[test]
    fn convert_eol_is_one_undo_step_and_updates_meta() {
        let mut e = ed("a\r\nb\nc\rd");
        e.move_to(3, false); // start of "b"
        e.convert_eol(crate::core::eol::Eol::Lf);
        assert_eq!(e.text(), "a\nb\nc\nd");
        assert_eq!(e.doc.meta.eol, crate::core::eol::Eol::Lf);
        assert!(!e.doc.meta.mixed_eol);
        assert_eq!(e.sel.head, 2); // still at the start of "b"
        assert!(e.is_dirty());
        assert!(e.undo());
        assert_eq!(e.text(), "a\r\nb\nc\rd");
    }

    #[test]
    fn revision_changes_with_text_and_restored_buffer_is_dirty() {
        let mut e = ed("x");
        let r0 = e.revision();
        e.insert("y");
        let r1 = e.revision();
        assert_ne!(r0, r1);
        e.undo();
        assert_ne!(e.revision(), r1);
        let mut e = ed("restored");
        assert!(!e.is_dirty());
        e.mark_dirty();
        assert!(e.is_dirty());
        e.mark_saved();
        assert!(!e.is_dirty());
    }

    #[test]
    fn word_movement_right_and_left() {
        let mut e = ed("foo  bar.baz\nqux");
        e.move_to(0, false);
        e.move_word_right(false);
        assert_eq!(e.sel.head, 5); // after "foo  "
        e.move_word_right(false);
        assert_eq!(e.sel.head, 8); // "bar"
        e.move_word_right(false);
        assert_eq!(e.sel.head, 9); // "."
        e.move_word_right(false);
        e.move_word_right(false);
        assert_eq!(e.sel.head, 13); // the line break is its own stop
        e.move_word_left(false);
        assert_eq!(e.sel.head, 12);
        e.move_word_left(false);
        assert_eq!(e.sel.head, 9);
    }

    #[test]
    fn ctrl_backspace_deletes_word_or_selection() {
        let mut e = ed("alpha beta");
        e.move_to(10, false);
        e.delete_word_left();
        assert_eq!(e.text(), "alpha ");
        e.select_all();
        e.delete_word_left();
        assert_eq!(e.text(), ""); // the selection is deleted
        let mut e = ed("alpha beta");
        e.move_to(0, false);
        e.delete_word_right();
        assert_eq!(e.text(), "beta");
        assert!(e.undo());
        assert_eq!(e.text(), "alpha beta");
    }

    #[test]
    fn word_and_line_selection() {
        let mut e = ed("foo bar\r\nbaz");
        e.select_word_at(5);
        assert_eq!(e.selected_text(), "bar");
        e.select_word_at(3);
        assert_eq!(e.selected_text(), " ");
        e.select_line_at(2);
        assert_eq!(e.selected_text(), "foo bar\r\n");
        e.select_line_at(10);
        assert_eq!(e.selected_text(), "baz");
        e.select_word_at(12);
        assert_eq!(e.selected_text(), "baz");
    }

    #[test]
    fn typing_inserts_and_coalesces_into_one_undo_step() {
        let mut e = ed("");
        for c in "hello".chars() {
            e.insert(&c.to_string());
        }
        assert_eq!(e.text(), "hello");
        assert!(e.undo());
        assert_eq!(e.text(), "");
        assert!(!e.undo());
        assert!(e.redo());
        assert_eq!(e.text(), "hello");
        assert_eq!(e.sel, Selection::caret(5));
    }

    #[test]
    fn movement_breaks_typing_coalescing() {
        let mut e = ed("");
        e.insert("a");
        e.insert("b");
        e.move_left(false);
        e.move_right(false);
        e.insert("c");
        e.undo();
        assert_eq!(e.text(), "ab");
        e.undo();
        assert_eq!(e.text(), "");
    }

    #[test]
    fn insert_replaces_selection_and_undo_restores_selection() {
        let mut e = ed("hello world");
        e.sel = Selection { anchor: 0, head: 5 };
        e.insert("bye");
        assert_eq!(e.text(), "bye world");
        e.undo();
        assert_eq!(e.text(), "hello world");
        assert_eq!(e.sel, Selection { anchor: 0, head: 5 });
    }

    #[test]
    fn backspace_and_delete_are_grapheme_aware() {
        // "e" + combining acute, a family emoji (ZWJ sequence), and CRLF
        let mut e = ed("e\u{301}x");
        e.move_to(2, false);
        e.backspace();
        assert_eq!(e.text(), "x");
        let mut e = ed("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}!");
        e.delete_forward();
        assert_eq!(e.text(), "!");
        let mut e = ed("a\r\nb");
        e.move_to(3, false);
        e.backspace();
        assert_eq!(e.text(), "ab", "CRLF is deleted as one unit");
    }

    #[test]
    fn move_with_selection_collapses_to_edges() {
        let mut e = ed("abcdef");
        e.sel = Selection { anchor: 1, head: 4 };
        e.move_left(false);
        assert_eq!(e.sel, Selection::caret(1));
        e.sel = Selection { anchor: 1, head: 4 };
        e.move_right(false);
        assert_eq!(e.sel, Selection::caret(4));
    }

    #[test]
    fn shift_move_extends() {
        let mut e = ed("abc");
        e.move_right(true);
        e.move_right(true);
        assert_eq!(e.sel, Selection { anchor: 0, head: 2 });
        assert_eq!(e.selected_text(), "ab");
    }

    #[test]
    fn boundaries_at_document_edges() {
        let mut e = ed("ab");
        e.backspace();
        e.delete_forward();
        assert_eq!(e.text(), "b");
        e.move_to(10, false);
        assert_eq!(e.sel.head, 1);
        e.move_right(false);
        assert_eq!(e.sel.head, 1);
    }

    #[test]
    fn dirty_flag_follows_save_point() {
        let mut e = ed("x");
        assert!(!e.is_dirty());
        e.move_to(1, false);
        e.insert("a");
        assert!(e.is_dirty());
        e.mark_saved();
        assert!(!e.is_dirty());
        e.insert("b"); // must not merge into the saved group
        assert!(e.is_dirty());
        e.undo();
        assert!(!e.is_dirty());
        assert_eq!(e.text(), "xa");
        e.undo();
        assert!(e.is_dirty());
    }

    #[test]
    fn text_taken_back_by_hand_counts_as_unchanged() {
        let mut e = ed("abc");
        e.move_to(3, false);
        e.insert("d");
        e.backspace();
        assert!(!e.is_dirty(), "typed and deleted");
        e.select_all();
        e.insert("abd");
        assert!(e.is_dirty());
        e.select_all();
        e.insert("abc");
        assert!(!e.is_dirty(), "retyped");
        e.mark_dirty();
        assert!(e.is_dirty(), "a restored backup stays unsaved");
        let mut e = ed("");
        e.insert("x");
        e.backspace();
        assert!(!e.is_dirty(), "an emptied new document");
    }

    #[test]
    fn edit_after_undo_past_save_point_stays_dirty() {
        let mut e = ed("");
        e.insert("a");
        e.mark_saved();
        e.undo();
        e.insert("b");
        e.undo();
        assert!(e.is_dirty(), "saved state is gone for good");
    }

    #[test]
    fn long_combining_run_does_not_hang() {
        let s: String = std::iter::once('a').chain(std::iter::repeat_n('\u{301}', 500)).collect();
        let mut e = ed(&s);
        e.move_to(e.len(), false);
        e.backspace();
        assert!(e.len() < 501);
    }

    #[test]
    fn newline_keeps_the_indent_in_front_of_the_caret() {
        let mut e = Editor::with_text("\t  code");
        e.move_to(e.len(), false);
        e.newline();
        e.insert("x");
        assert_eq!(e.text().replace("\r\n", "\n"), "\t  code\n\t  x");
        e.undo();
        e.undo();
        assert_eq!(e.text(), "\t  code", "one undo step each");
        e.move_to(1, false);
        e.newline();
        assert_eq!(e.text().replace("\r\n", "\n"), "\t\n\t  code");
    }

    #[test]
    fn home_end_and_smart_home() {
        let mut e = ed("  abc\r\nxy");
        e.move_to(5, false);
        e.move_home(false);
        assert_eq!(e.sel.head, 2, "first press: first non-blank");
        e.move_home(false);
        assert_eq!(e.sel.head, 0, "second press: column 0");
        e.move_end(false);
        assert_eq!(e.sel.head, 5, "before the CRLF");
    }

    #[test]
    fn vertical_move_keeps_sticky_column() {
        let mut e = ed("abcdef\nab\nabcdef");
        e.move_to(5, false);
        e.move_vertical(1, false);
        assert_eq!(e.sel.head, 9, "clamped to end of short line");
        e.move_vertical(1, false);
        assert_eq!(e.column_of(e.sel.head), 5, "sticky column restored");
        e.move_vertical(1, false);
        assert_eq!(e.sel.head, e.len(), "past the last line goes to the end");
        e.move_vertical(-9, false);
        assert_eq!(e.sel.head, 0);
    }

    #[test]
    fn vertical_move_with_shift_extends() {
        let mut e = ed("ab\ncd");
        e.move_vertical(1, true);
        assert_eq!(e.sel, Selection { anchor: 0, head: 3 });
    }
}
