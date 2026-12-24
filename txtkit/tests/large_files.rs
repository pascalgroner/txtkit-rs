//! A guard against slow checks: a 25 000 line file of every type stays quick to check, outline and
//! format. The limit is generous (tests run unoptimised); a step that grows with the square of the
//! size takes minutes and fails it.

use std::time::{Duration, Instant};

use txtkit::core::{csvtools, jsontools, mdlint, sqlformat, xmledit, xmltools, yamltools};

const LINES: usize = 25_000;

fn timed(what: &str, f: impl FnOnce()) {
    let start = Instant::now();
    f();
    let took = start.elapsed();
    eprintln!("{what}: {took:?}");
    assert!(took < Duration::from_secs(10), "{what} took {took:?}");
}

fn lines(f: impl Fn(usize) -> String) -> String {
    (0..LINES).map(f).collect::<Vec<_>>().join("\n")
}

#[test]
fn large_files_of_every_type_stay_quick() {
    let json = format!("[\n{}\n]", lines(|i| format!("  {{\"id\": {i}, \"name\": \"item {i}\"}}{}", if i + 1 < LINES { "," } else { "" })));
    timed("JSON check", || assert!(jsontools::check(&json, jsontools::Flavor::Json).is_none()));
    timed("JSON outline", || assert!(jsontools::outline(&json).is_ok()));
    timed("JSON format", || assert!(jsontools::format(&json).is_ok()));
    timed("JSON path", || assert!(jsontools::path_at(&json, json.len() / 2).is_ok()));

    let xml = format!("<r>\n{}\n</r>", lines(|i| format!("  <item id=\"{i}\">value {i}</item>")));
    timed("XML check", || assert!(xmltools::check(&xml).is_none()));
    timed("XML outline", || assert!(xmledit::outline(&xml).is_ok()));
    timed("XML format", || assert!(xmltools::format(&xml, 2).is_ok()));

    let yaml = lines(|i| format!("key{i}: value {i}"));
    timed("YAML check", || assert!(yamltools::check(&yaml).is_none()));
    timed("YAML outline", || assert!(yamltools::outline(&yaml).is_ok()));
    timed("YAML format", || assert!(yamltools::format(&yaml).is_ok()));

    let csv = lines(|i| format!("{i},name {i},2026-01-01"));
    timed("CSV check", || assert!(csvtools::check(&csv, csvtools::detect(&csv)).is_none()));

    let sql = lines(|i| format!("UPDATE t SET name = 'n{i}' WHERE id = {i};"));
    timed("SQL lint", || assert!(sqlformat::lint(&sql).is_empty()));
    timed("SQL outline", || assert_eq!(sqlformat::statements(&sql).len(), LINES));
    timed("SQL format", || assert!(!sqlformat::format(&sql, 4).is_empty()));

    let md: Vec<String> = (0..LINES).map(|i| if i % 5 == 0 { format!("## Part {i}") } else { format!("Text {i} with a [link](#part-{i}) ") }).collect();
    timed("Markdown lint", || drop(mdlint::lint(&md, None)));
}
