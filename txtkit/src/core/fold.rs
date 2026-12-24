//! Fold ranges. A header line folds the lines after it (the header stays visible).
//! Indentation based for all languages (formatted code puts the closing brace back at the
//! header's indent, so it stays visible), heading based for Markdown.

use ropey::Rope;

use super::editor::TAB_WIDTH;

/// Above this many lines no folds are computed (the cost is per edit).
pub const MAX_LINES: usize = 400_000;

/// `ends[line]` = last line hidden when `line` is folded, or 0 if `line` is not a header.
pub fn compute(rope: &Rope, markdown: bool) -> Vec<u32> {
    let n = rope.len_lines();
    if n > MAX_LINES {
        return vec![0; n];
    }
    if markdown { markdown_folds(rope, n) } else { indent_folds(rope, n) }
}

/// Indent width of a line's leading whitespace; `None` for blank lines.
fn indent_of(rope: &Rope, line: usize) -> Option<u32> {
    let mut w = 0u32;
    for c in rope.line(line).chars() {
        match c {
            ' ' => w += 1,
            '\t' => w += TAB_WIDTH as u32 - w % TAB_WIDTH as u32,
            '\n' | '\r' => return None,
            _ => return Some(w),
        }
    }
    None
}

fn indent_folds(rope: &Rope, n: usize) -> Vec<u32> {
    let mut ends = vec![0u32; n];
    let mut stack: Vec<(u32, usize)> = Vec::new();
    let mut last_nb: Option<usize> = None;
    for k in 0..n {
        let Some(j) = indent_of(rope, k) else { continue };
        while let Some(&(i, h)) = stack.last() {
            if i < j {
                break;
            }
            stack.pop();
            if let Some(e) = last_nb.filter(|&e| e > h) {
                ends[h] = e as u32;
            }
        }
        stack.push((j, k));
        last_nb = Some(k);
    }
    while let Some((_, h)) = stack.pop() {
        if let Some(e) = last_nb.filter(|&e| e > h) {
            ends[h] = e as u32;
        }
    }
    ends
}

fn heading_level(rope: &Rope, line: usize) -> Option<usize> {
    let mut hashes = 0;
    let mut chars = rope.line(line).chars();
    for c in chars.by_ref() {
        if c == '#' {
            hashes += 1;
        } else {
            return (1..=6).contains(&hashes).then_some(()).filter(|_| c == ' ' || c == '\t').map(|_| hashes);
        }
    }
    None
}

fn markdown_folds(rope: &Rope, n: usize) -> Vec<u32> {
    let mut ends = vec![0u32; n];
    let mut stack: Vec<(usize, usize)> = Vec::new(); // (level, header line)
    let mut in_fence = false;
    let mut last_nb: Option<usize> = None;
    let close = |stack: &mut Vec<(usize, usize)>, ends: &mut Vec<u32>, upto: Option<usize>, level: usize| {
        while let Some(&(l, h)) = stack.last() {
            if l < level {
                break;
            }
            stack.pop();
            if let Some(e) = upto.filter(|&e| e > h) {
                ends[h] = e as u32;
            }
        }
    };
    for k in 0..n {
        let text = rope.line(k);
        let trimmed_start = text.chars().take_while(|c| *c == ' ').count();
        let is_fence = text.slice(trimmed_start.min(text.len_chars())..).to_string().starts_with("```");
        if is_fence {
            in_fence = !in_fence;
        }
        if !in_fence && !is_fence {
            if let Some(level) = heading_level(rope, k) {
                close(&mut stack, &mut ends, last_nb, level);
                stack.push((level, k));
            }
        }
        if indent_of(rope, k).is_some() {
            last_nb = Some(k);
        }
    }
    close(&mut stack, &mut ends, last_nb, 0);
    ends
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folds(text: &str, md: bool) -> Vec<u32> {
        compute(&Rope::from_str(text), md)
    }

    #[test]
    fn indentation_folds_keep_the_closing_line_visible() {
        let t = "fn a() {\n    x;\n    if y {\n        z;\n    }\n}\nfn b() {\n}\n";
        let e = folds(t, false);
        assert_eq!(e[0], 4, "{e:?}"); // lines 1..=4 hidden, '}' (line 5) visible
        assert_eq!(e[2], 3);
        assert_eq!(e[6], 0, "an empty body is not a fold");
        assert_eq!(e[1], 0);
    }

    #[test]
    fn blank_lines_do_not_end_or_extend_a_fold() {
        let t = "a\n  b\n\n  c\n\nd\n";
        let e = folds(t, false);
        assert_eq!(e[0], 3, "{e:?}");
        let t = "a\n  b\n  c\n\n\n";
        assert_eq!(folds(t, false)[0], 2, "trailing blank lines stay visible");
    }

    #[test]
    fn tabs_count_as_indent_and_last_header_reaches_the_end() {
        let e = folds("a\n\tb\n\t\tc\n", false);
        assert_eq!((e[0], e[1]), (2, 2));
    }

    #[test]
    fn markdown_headings_fold_until_the_next_heading_of_the_same_or_higher_level() {
        let t = "# One\ntext\n## Sub\nmore\n# Two\nend\n";
        let e = folds(t, true);
        assert_eq!(e[0], 3, "{e:?}");
        assert_eq!(e[2], 3);
        assert_eq!(e[4], 5);
        // '#' inside a fenced block is not a heading; no space after # is not a heading.
        let t = "# H\n```\n# not\n```\n#nope\n";
        let e = folds(t, true);
        assert_eq!(e[0], 4, "{e:?}");
        assert_eq!(e[2], 0);
    }

    #[test]
    fn huge_documents_get_no_folds() {
        let t = "a\n".repeat(MAX_LINES + 5);
        assert!(folds(&t, false).iter().all(|&e| e == 0));
    }
}
