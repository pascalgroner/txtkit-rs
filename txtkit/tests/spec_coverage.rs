//! Every requirement of the specification must appear in the traceability table of
//! docs/TESTING.md (with its tests, or marked as manual), so new requirements cannot be forgotten.

#[test]
fn every_requirement_id_is_traced() {
    let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("docs");
    let spec = std::fs::read_to_string(docs.join("SPECIFICATION.md")).unwrap();
    let testing = std::fs::read_to_string(docs.join("TESTING.md")).unwrap();
    let spec = spec.split_once("\n## 1.").expect("numbered sections").1; // the introduction only gives examples
    let rows: Vec<&str> = testing.lines().filter_map(|l| l.strip_prefix("| ")?.split(" |").next()).collect();
    let prefixes = ["FIL-", "TAB-", "EDT-", "SRC-", "VEW-", "MD-", "APP-", "NFR-", "MD00"];
    let mut ids: Vec<String> = Vec::new();
    for word in spec.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')) {
        let is_id = prefixes.iter().any(|p| word.strip_prefix(p).is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())));
        if is_id && !ids.iter().any(|i| i == word) {
            ids.push(word.to_owned());
        }
    }
    assert!(ids.len() > 50, "the ids were not found: {ids:?}");
    ids.extend(["UPD".to_owned(), "CLI".to_owned()]);
    let missing: Vec<&String> = ids.iter().filter(|id| !rows.contains(&id.as_str())).collect();
    assert!(missing.is_empty(), "not in the table of docs/TESTING.md: {missing:?}");
}
