//! The table behind the grid view of a CSV or TSV text: cells, rows and columns that can be
//! changed, sorted and written back as text. No UI code.

use super::csvtools::{self, Error, Field, Format, Order, Table};

/// The records of a text as a table that is edited cell by cell.
#[derive(Clone, Debug, Default)]
pub struct Grid {
    pub fmt: Format,
    pub table: Table,
    /// The text ended with a line break; it does again when written.
    pub final_break: bool,
}

impl Grid {
    pub fn load(text: &str) -> Result<Grid, Error> {
        let fmt = csvtools::detect(text);
        let table = csvtools::parse(text, fmt)?;
        Ok(Grid { fmt, table, final_break: text.ends_with('\n') })
    }

    pub fn rows(&self) -> usize {
        self.table.rows.len()
    }

    /// Number of columns: the widest record.
    pub fn cols(&self) -> usize {
        csvtools::width(&self.table)
    }

    pub fn cell(&self, row: usize, col: usize) -> &str {
        self.table.rows.get(row).and_then(|r| r.get(col)).map_or("", |f| f.text.as_str())
    }

    /// Change one cell; shorter records grow to reach it. Returns whether the text changed.
    pub fn set(&mut self, row: usize, col: usize, text: &str) -> bool {
        let Some(r) = self.table.rows.get_mut(row) else { return false };
        if r.len() <= col {
            r.resize(col + 1, Field::default());
        } else if r[col].text == text {
            return false;
        }
        r[col].text = text.to_owned();
        true
    }

    /// The cells of a block as text: tabs between cells, line breaks between rows (as spreadsheets copy).
    pub fn block_text(&self, from: (usize, usize), to: (usize, usize)) -> String {
        (from.0..=to.0).map(|r| (from.1..=to.1).map(|c| self.cell(r, c).replace(['\t', '\r', '\n'], " ")).collect::<Vec<_>>().join("\t")).collect::<Vec<_>>().join("\n")
    }

    /// Put text into the grid. A single value goes into every cell of the block `from..=to`;
    /// several values (tabs or line breaks) are laid out from the block's first cell, adding rows
    /// and columns as needed. Returns whether anything changed.
    pub fn paste(&mut self, from: (usize, usize), to: (usize, usize), text: &str) -> bool {
        let text = text.strip_suffix('\n').unwrap_or(text);
        let mut changed = false;
        if !text.contains(['\t', '\n']) {
            for r in from.0..=to.0.min(self.rows().saturating_sub(1)) {
                for c in from.1..=to.1 {
                    changed |= self.set(r, c, text.trim_end_matches('\r'));
                }
            }
            return changed;
        }
        for (i, line) in text.split('\n').enumerate() {
            while from.0 + i >= self.rows() {
                self.table.rows.push(vec![Field::default(); self.cols().max(1)]);
                changed = true;
            }
            for (j, v) in line.trim_end_matches('\r').split('\t').enumerate() {
                changed |= self.set(from.0 + i, from.1 + j, v);
            }
        }
        self.renumber(0);
        changed
    }

    /// Insert the lines of `text` (cells split at tabs) as new records before `at`; returns how many.
    pub fn insert_rows_text(&mut self, at: usize, text: &str) -> usize {
        let text = text.strip_suffix('\n').unwrap_or(text);
        let w = self.cols().max(1);
        let at = at.min(self.rows());
        let mut n = 0;
        for line in text.split('\n') {
            let mut row: Vec<Field> = line.trim_end_matches('\r').split('\t').map(Field::new).collect();
            row.resize(w.max(row.len()), Field::default());
            self.table.rows.insert(at + n, row);
            n += 1;
        }
        self.renumber(0);
        n
    }

    /// Insert the cells of `text` as new columns before `at`: its line `i` goes into record `i`.
    /// Returns how many columns.
    pub fn insert_cols_text(&mut self, at: usize, text: &str) -> usize {
        let text = text.strip_suffix('\n').unwrap_or(text);
        let lines: Vec<Vec<&str>> = text.split('\n').map(|l| l.trim_end_matches('\r').split('\t').collect()).collect();
        let n = lines.iter().map(Vec::len).max().unwrap_or(0);
        let w = self.cols();
        let at = at.min(w);
        for (i, r) in self.table.rows.iter_mut().enumerate() {
            r.resize(w, Field::default());
            for k in 0..n {
                r.insert(at + k, Field::new(lines.get(i).and_then(|l| l.get(k)).copied().unwrap_or("")));
            }
        }
        n
    }

    /// A new empty record before `at` (or at the end).
    pub fn insert_row(&mut self, at: usize) {
        let at = at.min(self.rows());
        let w = self.cols().max(1);
        self.table.rows.insert(at, vec![Field::default(); w]);
        self.renumber(at);
    }

    pub fn delete_row(&mut self, at: usize) {
        if at < self.rows() {
            self.table.rows.remove(at);
            self.renumber(at);
        }
    }

    pub fn insert_col(&mut self, at: usize) {
        let w = self.cols();
        for r in &mut self.table.rows {
            r.resize(w, Field::default());
            r.insert(at.min(w), Field::default());
        }
    }

    pub fn delete_col(&mut self, at: usize) {
        for r in &mut self.table.rows {
            if at < r.len() {
                r.remove(at);
            }
        }
    }

    /// Sort the records below the first one (the header) by a column.
    pub fn sort(&mut self, col: usize, descending: bool) {
        let numbers = self.table.rows.iter().skip(1).filter(|r| !r.get(col).map_or("", |f| f.text.trim()).is_empty()).all(|r| r[col].text.trim().replace(',', ".").parse::<f64>().is_ok());
        let order = if numbers { Order::Number } else { Order::Text };
        csvtools::sort_rows(&mut self.table, col, order, descending, true);
    }

    /// Line numbers are not kept by edits; records are numbered by position.
    fn renumber(&mut self, _from: usize) {
        self.table.lines = (1..=self.table.rows.len()).collect();
    }

    /// Display width in characters of each column, from the first `limit` records.
    pub fn widths(&self, limit: usize) -> Vec<usize> {
        let mut w = vec![3; self.cols()];
        for r in self.table.rows.iter().take(limit) {
            for (i, f) in r.iter().enumerate() {
                let n = f.text.lines().next().map_or(0, |l| l.chars().count());
                w[i] = w[i].max(n.min(40));
            }
        }
        w
    }

    pub fn to_text(&self) -> String {
        let mut s = csvtools::write(&self.table, self.fmt);
        if self.final_break {
            s.push('\n');
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_rows_and_columns_change_and_write_back() {
        let mut g = Grid::load("n,v\na,1\nb,2\n").unwrap();
        assert_eq!((g.rows(), g.cols(), g.cell(1, 0)), (3, 2, "a"));
        assert!(g.set(1, 1, "x,y"));
        assert!(!g.set(1, 1, "x,y"));
        assert_eq!(g.to_text(), "n,v\na,\"x,y\"\nb,2\n");
        g.insert_row(2);
        g.insert_col(1);
        g.delete_col(0);
        g.delete_row(3);
        assert_eq!(g.to_text(), ",v\n,\"x,y\"\n,\n");
    }

    #[test]
    fn blocks_are_copied_and_pasted_as_tabbed_text() {
        let mut g = Grid::load("a,b,c\n1,2,3\n4,5,6\n").unwrap();
        assert_eq!(g.block_text((1, 0), (2, 1)), "1\t2\n4\t5");
        assert!(g.paste((2, 1), (2, 1), "x\ty\nz\tw"));
        assert_eq!(g.to_text(), "a,b,c\n1,2,3\n4,x,y\n,z,w\n");
        assert!(g.paste((0, 0), (1, 1), "-"));
        assert_eq!(g.to_text(), "-,-,c\n-,-,3\n4,x,y\n,z,w\n");
    }

    #[test]
    fn copied_rows_and_columns_are_inserted_before_a_place() {
        let mut g = Grid::load("a,b\n1,2\n").unwrap();
        assert_eq!(g.insert_rows_text(1, "x\ty\n"), 1);
        assert_eq!(g.insert_cols_text(1, "P\nQ\nR"), 1);
        assert_eq!(g.to_text(), "a,P,b\nx,Q,y\n1,R,2\n");
    }

    #[test]
    fn sorting_keeps_the_header_and_reads_numbers_as_numbers() {
        let mut g = Grid::load("n,v\na,10\nb,9\nc,100").unwrap();
        g.sort(1, false);
        assert_eq!(g.to_text(), "n,v\nb,9\na,10\nc,100");
        g.sort(1, true);
        assert_eq!(g.cell(1, 0), "c");
        g.sort(0, true);
        assert_eq!(g.cell(1, 0), "c");
    }

    #[test]
    fn short_records_grow_when_a_cell_past_their_end_is_set() {
        let mut g = Grid::load("a;b;c\n1\n").unwrap();
        assert!(g.set(1, 2, "z"));
        assert_eq!(g.to_text(), "a;b;c\n1;;z\n");
        assert_eq!(g.widths(10), vec![3, 3, 3]);
    }
}
