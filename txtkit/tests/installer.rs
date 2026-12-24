//! The Windows installer script stays in step with the program.

use txtkit::core::highlight::LANGS;

fn defined<'a>(script: &'a str, name: &str) -> Vec<&'a str> {
    let start = format!("#define {name} \"");
    let line = script.lines().find_map(|l| l.strip_prefix(start.as_str())).expect(name);
    line.trim_end().trim_end_matches('"').split(',').collect()
}

#[test]
fn the_installer_offers_every_file_type_the_editor_knows() {
    let script = include_str!("../../packaging/windows/installer.iss");
    assert!(script.contains("\nDefaultDirName={autopf}\\txtkit\n") || script.contains("\nDefaultDirName={autopf}\\txtkit\r\n"), "install folder without a space");
    let known = defined(script, "KnownTypes");
    for ext in LANGS.iter().flat_map(|l| l.exts) {
        assert!(known.contains(&format!(".{ext}").as_str()), ".{ext} is missing from KnownTypes");
    }
    assert_eq!(defined(script, "DirectDefault"), [".md", ".log", ".txt"]);
    let direct = defined(script, "DirectTypes");
    assert!(direct.iter().all(|e| known.contains(e)));
    assert!(defined(script, "DirectDefault").iter().all(|e| direct.contains(e)));
}
