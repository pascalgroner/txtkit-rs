//! Where txtkit keeps its files. Goal: one-folder deployment. Log, settings and hot-exit
//! backups all live next to the executable, so the folder can be copied or moved as a whole
//! (USB stick, another PC, another drive).
//!
//! Order: `TXTKIT_HOME` (explicit override) > the executable's folder if it is writable >
//! the per-user data folder (for installs below `Program Files`, where the exe folder is read-only,
//! and for a macOS app bundle, where files inside would break the signature and go with an update).

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct AppPaths {
    pub dir: PathBuf,
    /// True when `dir` is the executable's own folder (or the explicit override).
    pub portable: bool,
}

impl AppPaths {
    pub fn locate() -> AppPaths {
        if let Some(home) = std::env::var_os("TXTKIT_HOME").map(PathBuf::from) {
            if fs::create_dir_all(&home).is_ok() && is_writable(&home) {
                return AppPaths { dir: home, portable: true };
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = portable_dir(&exe).filter(|d| is_writable(d)) {
                return AppPaths { dir: dir.to_path_buf(), portable: true };
            }
        }
        let fallback = directories::ProjectDirs::from("io.github", "pascalgroner", "txtkit").map(|d| d.data_local_dir().to_path_buf()).unwrap_or_else(std::env::temp_dir);
        let _ = fs::create_dir_all(&fallback);
        AppPaths { dir: fallback, portable: false }
    }

    pub fn with_dir(dir: PathBuf) -> AppPaths {
        AppPaths { dir, portable: true }
    }

    pub fn log_file(&self) -> PathBuf {
        self.dir.join("txtkit.log")
    }

    pub fn config_file(&self) -> PathBuf {
        self.dir.join("txtkit.toml")
    }

    pub fn hot_exit_dir(&self) -> PathBuf {
        self.dir.join("hot_exit")
    }
}

/// The executable's folder, if it may hold the program's files: not inside an app bundle
/// (`*.app/Contents/MacOS`), also when started through a link into one.
fn portable_dir(exe: &Path) -> Option<&Path> {
    let real = fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    let mut up = real.ancestors().skip(1);
    let in_bundle = up.next().is_some_and(|d| d.ends_with("Contents/MacOS"))
        && up.nth(1).and_then(Path::extension).is_some_and(|e| e.eq_ignore_ascii_case("app"));
    if in_bundle {
        None
    } else {
        exe.parent()
    }
}

/// Can files be created in `dir`? (Checked by really creating one: read-only attributes and
/// ACLs make metadata checks unreliable.)
fn is_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".txtkit_write_test_{}", std::process::id()));
    let ok = OpenOptions::new().write(true).create_new(true).open(&probe).is_ok();
    let _ = fs::remove_file(&probe);
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_live_in_one_folder() {
        let p = AppPaths::with_dir(PathBuf::from("X:\\app"));
        for f in [p.log_file(), p.config_file(), p.hot_exit_dir()] {
            assert!(f.starts_with("X:\\app"));
        }
    }

    #[test]
    fn app_bundle_is_never_the_data_folder() {
        for exe in ["/Applications/txtkit.app/Contents/MacOS/txtkit", "/Users/u/build/Tool.APP/Contents/MacOS/txtkit"] {
            assert_eq!(portable_dir(Path::new(exe)), None, "{exe}");
        }
        for exe in ["/opt/tk/txtkit", "/opt/Contents/MacOS/txtkit", "/opt/tk.app/txtkit", "/opt/tk.app/Contents/txtkit"] {
            assert_eq!(portable_dir(Path::new(exe)), Path::new(exe).parent(), "{exe}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn link_into_an_app_bundle_counts_as_the_bundle() {
        let d = std::env::temp_dir().join(format!("txtkit_bundle_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let macos = d.join("Notepad.app/Contents/MacOS");
        fs::create_dir_all(&macos).unwrap();
        fs::write(macos.join("txtkit"), b"").unwrap();
        let link = d.join("txtkit");
        std::os::unix::fs::symlink(macos.join("txtkit"), &link).unwrap();
        assert_eq!(portable_dir(&link), None);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn explicit_override_wins_and_is_created() {
        let d = std::env::temp_dir().join(format!("txtkit_home_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        std::env::set_var("TXTKIT_HOME", &d);
        let p = AppPaths::locate();
        std::env::remove_var("TXTKIT_HOME");
        assert_eq!(p.dir, d);
        assert!(p.portable);
        fs::remove_dir_all(&d).unwrap();
    }
}
