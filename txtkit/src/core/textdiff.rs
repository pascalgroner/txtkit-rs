//! Line comparison of two texts (Myers), printed as a report with two lines of context. No UI code.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Same,
    Removed,
    Added,
}

/// More changed lines than this are not searched for: the rest counts as replaced.
const MAX_EDITS: usize = 4000;
const CONTEXT: usize = 2;

fn script(a: &[&str], b: &[&str]) -> Vec<Op> {
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (x, y) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut out = vec![Op::Same; head];
    out.extend(middle(x, y));
    out.extend(vec![Op::Same; tail]);
    out
}

fn middle(a: &[&str], b: &[&str]) -> Vec<Op> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let replaced = || [vec![Op::Removed; n as usize], vec![Op::Added; m as usize]].concat();
    if n == 0 || m == 0 {
        return replaced();
    }
    let max = ((n + m) as usize).min(MAX_EDITS) as isize;
    let mut v = vec![0isize; (2 * max + 2) as usize];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let idx = |k: isize| (k + max) as usize;
    for d in 0..=max {
        // Only the part of this round is kept, so memory grows with the number of changes, not with the file.
        trace.push(v[idx(-d)..=idx(d)].to_vec());
        for k in (-d..=d).step_by(2) {
            let down = k == -d || (k != d && v[idx(k - 1)] < v[idx(k + 1)]);
            let mut x = if down { v[idx(k + 1)] } else { v[idx(k - 1)] + 1 };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                (x, y) = (x + 1, y + 1);
            }
            v[idx(k)] = x;
            if x >= n && y >= m {
                return back(&trace, n, m);
            }
        }
    }
    replaced()
}

fn back(trace: &[Vec<isize>], n: isize, m: isize) -> Vec<Op> {
    let (mut x, mut y) = (n, m);
    let mut ops = Vec::new();
    for d in (1..trace.len() as isize).rev() {
        // `trace[d]` holds the positions after round d-1, at offset d.
        let v = &trace[d as usize];
        let at = |k: isize| v[(k + d) as usize];
        let k = x - y;
        let down = k == -d || (k != d && at(k - 1) < at(k + 1));
        let prev_k = if down { k + 1 } else { k - 1 };
        let (px, py) = (at(prev_k), at(prev_k) - prev_k);
        let (sx, sy) = if down { (px, py + 1) } else { (px + 1, py) };
        while x > sx && y > sy {
            ops.push(Op::Same);
            (x, y) = (x - 1, y - 1);
        }
        ops.push(if down { Op::Added } else { Op::Removed });
        (x, y) = (px, py);
    }
    ops.extend(std::iter::repeat_n(Op::Same, x.max(0) as usize));
    ops.reverse();
    ops
}

/// The differences of the lines, `None` when there are none. Line ends and a final line break do not count.
pub fn report(old: &str, new: &str, old_name: &str, new_name: &str) -> Option<String> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let ops = script(&a, &b);
    if ops.iter().all(|&o| o == Op::Same) {
        return None;
    }
    // Line numbers (old, new) at every step.
    let mut at = Vec::with_capacity(ops.len());
    let (mut i, mut j) = (0, 0);
    for &o in &ops {
        at.push((i, j));
        i += usize::from(o != Op::Added);
        j += usize::from(o != Op::Removed);
    }
    let removed = ops.iter().filter(|&&o| o == Op::Removed).count();
    let added = ops.iter().filter(|&&o| o == Op::Added).count();
    let mut out = format!("--- {old_name}\n+++ {new_name}\n{removed} line(s) removed, {added} line(s) added\n");
    let mut k = 0;
    while k < ops.len() {
        if ops[k] == Op::Same {
            k += 1;
            continue;
        }
        let from = k.saturating_sub(CONTEXT);
        let mut to = k;
        // Take the next change too when only a little unchanged text lies between.
        while let Some(next) = (to + 1..(to + 2 * CONTEXT + 2).min(ops.len())).find(|&n| ops[n] != Op::Same) {
            to = next;
        }
        let to = (to + CONTEXT + 1).min(ops.len());
        out.push_str(&format!("\n@@ line {} -> {} @@\n", at[from].0 + 1, at[from].1 + 1));
        for n in from..to {
            let (i, j) = at[n];
            match ops[n] {
                Op::Same => out.push_str(&format!("  {}\n", a[i])),
                Op::Removed => out.push_str(&format!("- {}\n", a[i])),
                Op::Added => out.push_str(&format!("+ {}\n", b[j])),
            }
        }
        k = to;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(a: &[&str], b: &[&str]) {
        let (mut i, mut j) = (0, 0);
        for op in script(a, b) {
            match op {
                Op::Same => {
                    assert_eq!(a[i], b[j]);
                    (i, j) = (i + 1, j + 1);
                }
                Op::Removed => i += 1,
                Op::Added => j += 1,
            }
        }
        assert_eq!((i, j), (a.len(), b.len()));
    }

    #[test]
    fn the_script_turns_one_text_into_the_other() {
        // All pairs of short texts over three lines: every branch of the search.
        let mut texts: Vec<Vec<&str>> = vec![vec![]];
        for len in 1..=4 {
            for n in 0..3usize.pow(len) {
                texts.push((0..len).map(|p| ["a", "b", "c"][n / 3usize.pow(p) % 3]).collect());
            }
        }
        for a in &texts {
            for b in &texts {
                apply(a, b);
            }
        }
    }

    #[test]
    fn the_report_shows_changes_with_context() {
        assert_eq!(report("a\r\nb\r\n", "a\nb", "x", "y"), None);
        let old = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12";
        let new = "1\n2\nthree\n4\n5\n6\n7\n8\n9\n10\n11\n12\n13";
        let r = report(old, new, "old", "new").unwrap();
        assert!(r.starts_with("--- old\n+++ new\n1 line(s) removed, 2 line(s) added\n\n@@ line 1 -> 1 @@\n  1\n  2\n- 3\n+ three\n  4\n  5\n"), "{r}");
        assert!(r.ends_with("@@ line 11 -> 11 @@\n  11\n  12\n+ 13\n"), "{r}");
    }
}
