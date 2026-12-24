//! The built program: options that answer on the console and exit without opening a window.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    let home = std::env::temp_dir().join(format!("tk_cli_{}", std::process::id()));
    Command::new(env!("CARGO_BIN_EXE_txtkit")).args(args).env("TXTKIT_HOME", home).output().expect("the program starts")
}

#[test]
fn cli_version_and_help() {
    let v = run(&["--version"]);
    assert_eq!(v.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&v.stdout).contains(env!("CARGO_PKG_VERSION")));
    let h = run(&["-h"]);
    assert_eq!(h.status.code(), Some(0));
    let help = String::from_utf8_lossy(&h.stdout);
    for option in ["--line", "--column", "--wait", "--no-restore", "--new-instance", "--version", "--help"] {
        assert!(help.contains(option), "{option} is missing from the help");
    }
}

#[test]
fn cli_an_unusable_command_line_exits_with_2() {
    let o = run(&["--bogus"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(!o.stderr.is_empty());
    assert_eq!(run(&["--line"]).status.code(), Some(2));
}
