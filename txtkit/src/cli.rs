//! Command-line parsing (no dependencies, testable without a window).
//!
//! ```text
//! txtkit [options] [file[:line[:col]] ...]
//!   -n, --line N      go to line N in the last file given (or the next one when none yet)
//!   -c, --column N    go to column N
//!   +N                same as --line N
//!   -                 read standard input into a new tab
//!   -f, --follow      follow the files as they grow (like `tail -f`)
//!   -w, --wait        do not exit before the tabs opened by this command line are closed
//!       --no-restore  start without the previous session (also --new-session)
//!   -N, --new-instance  separate window (no hand-over to a running instance)
//!   -h, --help   -V, --version
//!       --register-file-types | --unregister-file-types
//!       --system-integration name=on|off
//! ```

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub path: PathBuf,
    pub line: Option<usize>,
    pub col: Option<usize>,
    /// `--follow`: show what is appended to the file, as `tail -f` does.
    #[serde(default)]
    pub follow: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Run,
    Help,
    Version,
    Register,
    Unregister,
    /// `--system-integration name=on|off`: one setting of the System page, no window.
    Integrate(crate::integration::Item, bool),
    /// Message for an unusable command line (exit code 2).
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cli {
    pub action: Action,
    pub targets: Vec<Target>,
    pub stdin: bool,
    pub wait: bool,
    pub restore: bool,
    /// `--new-instance`: own window, no hand-over to a running one, no session restore.
    pub new_instance: bool,
}

pub const USAGE: &str = concat!(
    "usage: txtkit [options] [file[:line[:col]] ...]\n",
    "  -n, --line N       go to line N (in the last file given, or the next one)\n",
    "  -c, --column N     go to column N\n",
    "  +N                 same as --line N\n",
    "  -                  read standard input into a new tab\n",
    "  -f, --follow       follow the files as they grow (like tail -f)\n",
    "  -w, --wait         do not exit until the tabs opened by this command are closed\n",
    "      --no-restore   start without the previous session (also --new-session)\n",
    "  -N, --new-instance open a separate window instead of using the running one\n",
    "  -h, --help         this text        -V, --version\n",
    "      --register-file-types | --unregister-file-types\n",
    "      --system-integration name=on|off   (path, context-menu, open-with, type:.md, terminal, desktop)"
);

/// Split `path:12:5` into path, line, column. Only trailing all-digit segments count, and a
/// bare drive letter is never a path (so `C:\x` and `C:5` stay what they are).
pub fn split_location(arg: &str) -> (&str, Option<usize>, Option<usize>) {
    let num = |s: &str| (!s.is_empty() && s.len() < 10 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<usize>().ok()).flatten();
    let ok_path = |p: &str| p.len() > 1;
    if let Some((rest, last)) = arg.rsplit_once(':') {
        if let Some(b) = num(last) {
            if let Some((rest2, mid)) = rest.rsplit_once(':') {
                if let (Some(a), true) = (num(mid), ok_path(rest2)) {
                    return (rest2, Some(a), Some(b));
                }
            }
            if ok_path(rest) {
                return (rest, Some(b), None);
            }
        }
    }
    (arg, None, None)
}

/// Parse the arguments after the program name. `exists` tells whether a literal path exists
/// (a file really named `a:3` wins over the line suffix).
pub fn parse(args: impl IntoIterator<Item = String>, exists: impl Fn(&str) -> bool) -> Cli {
    let mut cli = Cli { action: Action::Run, targets: Vec::new(), stdin: false, wait: false, restore: true, new_instance: false };
    let (mut pend_line, mut pend_col): (Option<usize>, Option<usize>) = (None, None);
    let mut args = args.into_iter();
    let mut only_files = false;
    let mut follow = false;
    let bad = |cli: &mut Cli, m: String| cli.action = Action::Error(m);
    while let Some(arg) = args.next() {
        if only_files || !(arg.starts_with('-') || arg.starts_with('+')) {
            push_file(&mut cli, &arg, &exists, &mut pend_line, &mut pend_col);
            continue;
        }
        let number = |name: &str, args: &mut dyn Iterator<Item = String>, inline: Option<&str>| -> Result<usize, String> {
            let v = match inline {
                Some(v) => v.to_owned(),
                None => args.next().ok_or_else(|| format!("{name} needs a number"))?,
            };
            v.parse::<usize>().ok().filter(|&n| n > 0).ok_or_else(|| format!("{name}: '{v}' is not a positive number"))
        };
        let (key, inline) = match arg.split_once('=') {
            Some((k, v)) if k.starts_with("--") => (k.to_owned(), Some(v.to_owned())),
            _ => (arg.clone(), None),
        };
        match key.as_str() {
            "--" => only_files = true,
            "-" => cli.stdin = true,
            "-f" | "--follow" => follow = true,
            "-w" | "--wait" => cli.wait = true,
            "--no-restore" | "--new-session" => cli.restore = false,
            "-N" | "--new-instance" => {
                cli.new_instance = true;
                cli.restore = false;
            }
            "-h" | "--help" | "-?" => cli.action = Action::Help,
            "-V" | "--version" => cli.action = Action::Version,
            "--register-file-types" => cli.action = Action::Register,
            "--unregister-file-types" => cli.action = Action::Unregister,
            "--system-integration" => match inline.or_else(|| args.next()).and_then(|v| crate::integration::Item::parse_setting(&v)) {
                Some((item, on)) => cli.action = Action::Integrate(item, on),
                None => bad(&mut cli, format!("{key} needs name=on or name=off")),
            },
            "-n" | "--line" | "-c" | "--column" => {
                let line = key == "-n" || key == "--line";
                match number(&key, &mut args, inline.as_deref()) {
                    Ok(n) => {
                        let slot = if line { (&mut pend_line, cli.targets.last_mut().map(|t| &mut t.line)) } else { (&mut pend_col, cli.targets.last_mut().map(|t| &mut t.col)) };
                        match slot.1 {
                            Some(t) => *t = Some(n),
                            None => *slot.0 = Some(n),
                        }
                    }
                    Err(m) => bad(&mut cli, m),
                }
            }
            k if k.starts_with('+') && k.len() > 1 => {
                let (l, c) = k[1..].split_once(':').map_or((&k[1..], None), |(l, c)| (l, Some(c)));
                match (l.parse::<usize>(), c.map(str::parse::<usize>)) {
                    (Ok(l), None) => set_line(&mut cli, &mut pend_line, l),
                    (Ok(l), Some(Ok(c))) => {
                        set_line(&mut cli, &mut pend_line, l);
                        match cli.targets.last_mut() {
                            Some(t) => t.col = Some(c),
                            None => pend_col = Some(c),
                        }
                    }
                    _ => bad(&mut cli, format!("unknown option {k}")),
                }
            }
            k => bad(&mut cli, format!("unknown option {k}")),
        }
        if matches!(cli.action, Action::Error(_)) {
            break;
        }
    }
    for target in &mut cli.targets {
        target.follow = follow;
    }
    cli
}

fn set_line(cli: &mut Cli, pend: &mut Option<usize>, n: usize) {
    match cli.targets.last_mut() {
        Some(t) => t.line = Some(n),
        None => *pend = Some(n),
    }
}

fn push_file(cli: &mut Cli, arg: &str, exists: &impl Fn(&str) -> bool, pl: &mut Option<usize>, pc: &mut Option<usize>) {
    let (path, line, col) = if exists(arg) { (arg, None, None) } else { split_location(arg) };
    cli.targets.push(Target { path: PathBuf::from(path), line: line.or(pl.take()), col: col.or(pc.take()), follow: false });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Cli {
        parse(args.iter().map(|s| s.to_string()), |_| false)
    }

    #[test]
    fn location_suffixes() {
        assert_eq!(split_location("a.txt"), ("a.txt", None, None));
        assert_eq!(split_location("a.txt:12"), ("a.txt", Some(12), None));
        assert_eq!(split_location("a.txt:12:5"), ("a.txt", Some(12), Some(5)));
        assert_eq!(split_location(r"C:\dir\a.txt:7"), (r"C:\dir\a.txt", Some(7), None));
        assert_eq!(split_location(r"C:\dir\a.txt"), (r"C:\dir\a.txt", None, None));
        assert_eq!(split_location("C:5"), ("C:5", None, None), "a drive letter is not a file name");
        assert_eq!(split_location("a:b"), ("a:b", None, None));
    }

    #[test]
    fn files_options_and_pending_numbers() {
        let c = p(&["a.txt:3:4", "b.txt", "--line", "9", "-w"]);
        assert_eq!(c.targets[0], Target { path: "a.txt".into(), line: Some(3), col: Some(4), follow: false });
        assert_eq!(c.targets[1], Target { path: "b.txt".into(), line: Some(9), col: None, follow: false });
        assert!(c.wait && c.restore && c.action == Action::Run);
        // Before any file: applies to the next one.
        let c = p(&["+20:2", "a.txt", "b.txt"]);
        assert_eq!((c.targets[0].line, c.targets[0].col, c.targets[1].line), (Some(20), Some(2), None));
        let c = p(&["-n=5", "x"]);
        assert_eq!(c.action, Action::Error("unknown option -n=5".into()), "short options take a separate value");
        let c = p(&["--column=7", "x"]);
        assert_eq!(c.targets[0].col, Some(7));
    }

    #[test]
    fn stdin_flags_double_dash_and_errors() {
        let c = p(&["-", "--no-restore"]);
        assert!(c.stdin && !c.restore && c.targets.is_empty());
        let c = p(&["--", "-weird.txt"]);
        assert_eq!(c.targets[0].path, PathBuf::from("-weird.txt"));
        assert_eq!(p(&["--help"]).action, Action::Help);
        assert_eq!(p(&["-V"]).action, Action::Version);
        assert_eq!(p(&["--register-file-types"]).action, Action::Register);
        assert_eq!(p(&["--system-integration", "path=on"]).action, Action::Integrate(crate::integration::Item::Path, true));
        assert!(matches!(p(&["--system-integration"]).action, Action::Error(_)));
        assert!(matches!(p(&["--bogus"]).action, Action::Error(_)));
        assert!(matches!(p(&["--line"]).action, Action::Error(_)));
        assert!(matches!(p(&["--line", "0", "a"]).action, Action::Error(_)));
        assert!(matches!(p(&["--line", "x", "a"]).action, Action::Error(_)));
    }

    #[test]
    fn follow_applies_to_every_file_of_the_command_line() {
        let c = p(&["a.log", "--follow", "b.log"]);
        assert!(c.targets.iter().all(|t| t.follow));
        assert!(p(&["-f", "a.log"]).targets[0].follow);
        assert!(!p(&["a.log"]).targets[0].follow);
    }

    #[test]
    fn a_literal_file_name_wins_over_the_suffix() {
        let c = parse(["a.txt:3".to_string()], |s| s == "a.txt:3");
        assert_eq!(c.targets[0], Target { path: "a.txt:3".into(), line: None, col: None, follow: false });
    }
}
