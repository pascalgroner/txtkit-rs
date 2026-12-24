//! Windows only: put the app icon (Explorer, taskbar pinning, Alt+Tab) and the name and version
//! ("Open with" lists, file properties) into the exe by compiling `assets/app.rc` and a version block with the Windows SDK's `rc.exe`. No crate needed; when `rc.exe` is not found the
//! build still succeeds and the exe just has no file icon and no version block (the window icon is set at run time).

use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    if Command::new("rc").arg("/?").output().is_ok() {
        return Some(PathBuf::from("rc"));
    }
    let root = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(root).ok()?.flatten().map(|e| e.path()).filter(|p| p.join("x64").join("rc.exe").exists()).collect();
    versions.sort();
    versions.pop().map(|p| p.join("x64").join("rc.exe"))
}

/// The resource script: `assets/app.rc` with the icon path made absolute, then the version block.
fn resources(icon: &str, version: &str) -> String {
    let icons = include_str!("assets/app.rc").replace("icon/txtkit.ico", icon);
    let numbers = version.replace('.', ",");
    format!(
        r#"{icons}
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Pascal Groner"
      VALUE "FileDescription", "txtkit"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "txtkit"
      VALUE "OriginalFilename", "txtkit.exe"
      VALUE "ProductName", "txtkit"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/icon/txtkit.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe not found: the exe gets no file icon");
        return;
    };
    let dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let script = dir.join("app.rc");
    let icon = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets/icon/txtkit.ico");
    let icon = icon.display().to_string().replace('\\', "/");
    std::fs::write(&script, resources(&icon, &std::env::var("CARGO_PKG_VERSION").unwrap())).unwrap();
    let out = dir.join("app.res");
    let status = Command::new(rc).arg("/nologo").arg("/fo").arg(&out).arg(&script).status();
    match status {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg-bins={}", out.display()),
        _ => println!("cargo:warning=rc.exe failed: the exe gets no file icon"),
    }
}
