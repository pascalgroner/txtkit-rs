//! NFR-2: random odd input (quotes, brackets, multi-byte characters, emoji, line breaks, control
//! characters) into every core text function must never panic or take long. Fixed seed, so a
//! failure repeats.
use txtkit::core::*;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 }
    fn below(&mut self, n: usize) -> usize { (self.next() % n as u64) as usize }
}
const PIECES: &[&str] = &["'", "\"", "`", "[", "]", "(", ")", "{", "}", "\\", "/", "|", "#", "*", "_", "-", "--", "/*", "*/", "\n", "\r\n", "\r", "\t", " ", "  ", "ä", "€", "𝔸", "👍🏽", "\u{200B}", "\u{200D}", "\u{00A0}", "\u{2019}", "\u{201C}", "\u{2014}", "\u{FEFF}", "a", "Z", "0", "9", "12", "0x1F", "%", "%2", "%zz", ":", "::", ";", ",", ".", "$", "$$", "@", "!", "<", ">", "->", "->>", "#>>", "&", "=", "~", "^", "N'", "E'", "e'", "SELECT", "TOP", "FROM", "PIVOT", "APPLY", "CROSS", "OUTER", "JOIN", "LATERAL", "FILTER", "WHERE", "FOR", "IN", "AS", "LIMIT", "OFFSET", "GO", "CAST", "CONVERT", "ISNULL", "JSON_VALUE", "IIF", "DATEADD", "#tmp", "[x]", "- [ ] ", "1. ", "> ", "```", "~~~", "![a](", "[a](", "](", "[^1]", "| a | b |", "|---|:-:|", "<br>", "&amp;", "\\u12", "\\x4", "\\", "2026-12-13 10:00:00", "ERROR", "\u{0}", "\u{7F}", "\u{1F}"];

fn text(r: &mut Rng) -> String {
    let n = r.below(40);
    (0..n).map(|_| PIECES[r.below(PIECES.len())]).collect()
}

fn check(name: &str, input: &str, f: impl FnOnce()) -> Option<String> {
    let t = Instant::now();
    let res = catch_unwind(AssertUnwindSafe(f));
    let slow = t.elapsed() > Duration::from_millis(500);
    match (res, slow) {
        (Err(e), _) => Some(format!("PANIC {name}: {:?} :: {}", input, e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())),
        (_, true) if cfg!(not(debug_assertions)) => Some(format!("SLOW {name} {:?}: {:?}", t.elapsed(), input)),
        _ => None,
    }
}

#[test]
fn nfr2_odd_input_never_panics_or_hangs() {
    std::panic::set_hook(Box::new(|_| {}));
    let mut r = Rng(0x9E3779B97F4A7C15);
    let mut found: std::collections::BTreeMap<String, String> = Default::default();
    let mut note = |o: Option<String>| if let Some(s) = o { let key: String = s.split(':').next().unwrap_or("").chars().take(60).collect(); let k2 = s.split(" :: ").nth(1).unwrap_or("").chars().take(90).collect::<String>(); found.entry(format!("{key} | {k2}")).or_insert(s); };
    use sqltools::Dialect;
    // More rounds in release builds (`cargo test --release`), where it is fast.
    let rounds = if cfg!(debug_assertions) { 600 } else { 6000 };
    for _ in 0..rounds {
        let s = text(&mut r);
        let lines: Vec<String> = s.split('\n').map(|l| l.trim_end_matches('\r').to_owned()).collect();
        for (a, b) in [(Dialect::TSql, Dialect::Postgres), (Dialect::Postgres, Dialect::TSql)] {
            note(check(&format!("sqlconvert {a:?}"), &s, || { let _ = sqlconvert::convert(&s, a, b); }));
        }
        for op in [textclean::Clean::Trim, textclean::Clean::Spaces, textclean::Clean::Quotes, textclean::Clean::Dashes, textclean::Clean::Invisible, textclean::Clean::Typographic] {
            for sql in [false, true] { note(check(&format!("textclean {op:?} {sql}"), &s, || { textclean::apply(op, &lines, sql); })); }
        }
        for d in sqltools::DIALECTS.iter().copied() {
            note(check("sqltools list", &s, || { let _ = sqltools::list(&lines, sqltools::Quoting::Auto, d); let _ = sqltools::list_one_line(&lines, d); let _ = sqltools::bracket_list(&lines, d); let _ = sqltools::plain_list(&lines); }));
            for delim in [',', ';', '\t'] {
                note(check("sqltools insert", &s, || { let _ = sqltools::insert_rows(&lines, delim, d); let _ = sqltools::insert_statement(&lines, delim, "t", d); }));
            }
        }
        note(check("mdlint", &s, || { mdlint::lint(&lines, None); }));
        note(check("mdrender parse", &s, || { mdrender::parse(&s); }));
        note(check("mdrender local_target", &s, || { mdrender::local_target(&s, Some(std::path::Path::new("."))); }));
        note(check("mdtext", &s, || { for l in &lines { mdtext::list_item(l); mdtext::heading(l); mdtext::cell_spans(l); mdtext::strip_inline(l); for c in 0..l.chars().count() + 2 { mdtext::inline_state(l, c); } } if let Some(t) = mdtext::parse_table(&lines) { mdtext::format_table(&t); } }));
        for op in [textops::LineOp::CompressWhitespace, textops::LineOp::RemoveBlankLines, textops::LineOp::MergeBlankLines, textops::LineOp::StripFirstChar, textops::LineOp::StripLastChar, textops::LineOp::PadWithSpaces, textops::LineOp::Tabify, textops::LineOp::Untabify, textops::LineOp::RemoveDuplicates, textops::LineOp::SortNatural, textops::LineOp::SortNaturalDesc] {
            note(check(&format!("textops {op:?}"), &s, || { textops::apply_lines(op, lines.clone()); }));
        }
        for op in [textops::TextOp::InvertCase, textops::TextOp::TitleCase, textops::TextOp::SentenceCase, textops::TextOp::UrlEncode, textops::TextOp::UrlDecode, textops::TextOp::EscapeC, textops::TextOp::UnescapeC, textops::TextOp::CharToHex, textops::TextOp::HexToChar, textops::TextOp::IncreaseNumber, textops::TextOp::DecreaseNumber] {
            note(check(&format!("textops {op:?}"), &s, || { textops::apply_text(op, &s); }));
        }
        note(check("textops misc", &s, || {
            textops::wrap_to_column(&s, 1 + r.0 as usize % 20, "\n");
            textops::word_candidates(&s, "a", 10);
            textops::tag_pair(&s);
            textops::modify_lines(&lines, 1, "#", ";");
            for m in [textops::AlignMode::Left, textops::AlignMode::Right, textops::AlignMode::Center, textops::AlignMode::Justify, textops::AlignMode::JustifyParagraph] { textops::align_lines(&lines, m); }
        }));
        note(check("encoding", &s, || {
            let b = s.as_bytes();
            let det = encoding::detect(b, encoding_rs::UTF_8);
            encoding::decode(b, &det);
            encoding::find_tag(b);
            let mut odd: Vec<u8> = b.to_vec(); odd.insert(0, 0xFF); odd.push(0xFE); odd.push(0);
            let det = encoding::detect(&odd, encoding_rs::WINDOWS_1252);
            encoding::decode(&odd, &det);
        }));
        note(check("logfmt", &s, || { for l in &lines { logfmt::spans(l); logfmt::looks_like_log(l); } }));
        note(check("eol", &s, || { eol::scan_str(&s); eol::convert(&s, eol::Eol::CrLf); eol::scan_bytes(s.as_bytes()); }));
        note(check("search unescape", &s, || { search::unescape(&s); }));
        note(check("fold", &s, || { let rope = ropey::Rope::from_str(&s); fold::compute(&rope, true); fold::compute(&rope, false); }));
        note(check("search find/replace", &s, || {
            let rope = ropey::Rope::from_str(&s);
            let find: String = s.chars().take(3).collect();
            for mode in [search::Mode::Plain, search::Mode::Backslash, search::Mode::Regex] {
                for ww in [false, true] {
                    let spec = search::SearchSpec { find: find.clone(), replace: "$1\\n".into(), mode, match_case: false, whole_word: ww, no_wrap: false };
                    if let Ok(c) = spec.compile() {
                        let n = rope.len_chars();
                        for from in [0, n / 2, n] { c.find_next(&rope, &s, from); c.find_prev(&rope, &s, from); }
                        c.count(&s, 100); c.replace_edits(&rope, &s, None);
                    }
                }
            }
        }));
    }
    let list: Vec<&String> = found.values().collect();
    assert!(list.is_empty(), "{} problems:\n{list:#?}", list.len());
}
