//! System integration the user can switch on and off at any time: PATH, right-click entry, "Open with" list and
//! file types on Windows; default application for file types and terminal command on macOS; terminal command and
//! application entry on Linux. Windows writes the same
//! registry entries as the installer (`packaging/windows/installer.iss`), so an update finds and keeps them.
//! The logic works on a small registry trait, so it is tested on every system.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// File types that can open directly in the program (the installer's `DirectTypes`).
pub const DIRECT_TYPES: &[&str] = &[".md", ".markdown", ".log", ".txt", ".text", ".csv", ".sql", ".ini", ".cfg", ".conf", ".json", ".xml", ".yml", ".yaml", ".toml"];
/// Every type listed under "Open with" (the installer's `KnownTypes`).
pub const KNOWN_TYPES: &str = ".txt,.text,.log,.logs,.errlog,.trace,.md,.markdown,.mdown,.rs,.c,.h,.cpp,.cc,.cxx,.hpp,.hh,.hxx,.cs,.java,.js,.mjs,.cjs,.jsx,.ts,.tsx,.py,.pyw,.go,.php,.rb,.sh,.bash,.zsh,.bat,.cmd,.ps1,.psm1,.sql,.ddl,.dml,.tsql,.pgsql,.psql,.pks,.pkb,.pls,.plsql,.mysql,.mariadb,.html,.htm,.xhtml,.xml,.xsd,.xsl,.svg,.csproj,.config,.resx,.css,.json,.jsonc,.jsonl,.ndjson,.yml,.yaml,.toml,.ini,.cfg,.conf,.csv,.tsv,.tab,.psv,.diff,.patch,.mk,.mak,.lua,.pl,.pm,.tex";
/// Listed under Settings > Default apps after `--register-file-types`.
pub const EXTENSIONS: &[&str] = &[".txt", ".md", ".markdown", ".log"];

const NAME: &str = "txtkit";
const PROG_ID: &str = "txtkit.File";
const CLASSES: &str = "Software\\Classes";
const STORE: &str = "Software\\txtkit";
const MENU: &str = "Software\\Classes\\*\\shell\\txtkit";
const APPS: &str = "Software\\Classes\\Applications\\txtkit.exe";
const REGISTERED: &str = "Software\\RegisteredApplications";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// Windows: the program folder is on PATH.
    Path,
    /// Windows: "Open with txtkit" in the right-click menu of every file.
    ContextMenu,
    /// Windows: listed under "Open with" for every known type.
    OpenWith,
    /// Windows, macOS: files of this type open in the program.
    FileType(&'static str),
    /// macOS, Linux: a `txtkit` command in `~/.local/bin`.
    Terminal,
    /// Linux: application menu and "Open With" entry for this user.
    Desktop,
}

impl Item {
    pub fn id(&self) -> String {
        match self {
            Item::Path => "path".into(),
            Item::ContextMenu => "context-menu".into(),
            Item::OpenWith => "open-with".into(),
            Item::FileType(e) => format!("type:{e}"),
            Item::Terminal => "terminal".into(),
            Item::Desktop => "desktop".into(),
        }
    }

    /// `name=on` / `name=off`, as given to `--system-integration`.
    pub fn parse_setting(s: &str) -> Option<(Item, bool)> {
        let (id, v) = s.split_once('=')?;
        let on = match v {
            "on" => true,
            "off" => false,
            _ => return None,
        };
        let fixed = [Item::Path, Item::ContextMenu, Item::OpenWith, Item::Terminal, Item::Desktop];
        let item = fixed.into_iter().chain(DIRECT_TYPES.iter().map(|e| Item::FileType(e))).find(|i| i.id() == id)?;
        Some((item, on))
    }
}

/// The few registry operations needed; keys are relative to the chosen root (all users or this user).
/// An empty value name is the key's default value.
pub trait Registry {
    fn get(&self, key: &str, name: &str) -> Option<String>;
    /// Like `get`, but a value that is there and cannot be read is an error, so it is never overwritten.
    fn get_existing(&self, key: &str, name: &str) -> io::Result<Option<String>> {
        Ok(self.get(key, name))
    }
    fn set(&mut self, key: &str, name: &str, value: &str) -> io::Result<()>;
    fn delete_value(&mut self, key: &str, name: &str) -> io::Result<()>;
    fn delete_tree(&mut self, key: &str) -> io::Result<()>;
}

/// The program on Windows: registry, its exe, and where PATH lives under that root.
pub struct Windows<'a, R: Registry> {
    pub reg: &'a mut R,
    pub exe: String,
    pub env_key: &'a str,
}

impl<R: Registry> Windows<'_, R> {
    fn dir(&self) -> String {
        self.exe.rsplit_once('\\').map_or(self.exe.clone(), |(d, _)| d.to_owned())
    }

    fn command(&self) -> String {
        format!("\"{}\" \"%1\"", self.exe)
    }

    pub fn is_on(&self, item: &Item) -> bool {
        match item {
            Item::Path => self.reg.get(self.env_key, "Path").is_some_and(|p| on_path(&p, &self.dir())),
            Item::ContextMenu => self.reg.get(&format!("{MENU}\\command"), "").is_some_and(|c| c.eq_ignore_ascii_case(&self.command())),
            // A type that is never ticked on its own tells whether the whole list is there.
            Item::OpenWith => self.reg.get(&format!("{CLASSES}\\.rs\\OpenWithProgids"), PROG_ID).is_some(),
            Item::FileType(e) => self.reg.get(&format!("{CLASSES}\\{e}"), "").as_deref() == Some(PROG_ID),
            Item::Terminal | Item::Desktop => false,
        }
    }

    pub fn set(&mut self, item: &Item, on: bool) -> io::Result<()> {
        match item {
            Item::Path => {
                let old = self.reg.get_existing(self.env_key, "Path")?.unwrap_or_default();
                if let Some(new) = edit_path(&old, &self.dir(), on) {
                    self.reg.set(self.env_key, "Path", &new)?;
                }
            }
            Item::ContextMenu => {
                if on {
                    self.program_keys()?;
                    self.verb(MENU)?;
                } else {
                    self.reg.delete_tree(MENU)?;
                }
                // The entry for every file covers the per-type ones; both would show it twice.
                for e in DIRECT_TYPES {
                    if self.is_on(&Item::FileType(e)) {
                        if on {
                            self.reg.delete_tree(&type_verb(e))?;
                        } else {
                            self.verb(&type_verb(e))?;
                        }
                    }
                }
            }
            Item::OpenWith => {
                if on {
                    self.program_keys()?;
                }
                for e in KNOWN_TYPES.split(',') {
                    let ids = format!("{CLASSES}\\{e}\\OpenWithProgids");
                    let supported = format!("{APPS}\\SupportedTypes");
                    let direct = DIRECT_TYPES.iter().find(|d| **d == e).is_some_and(|d| self.is_on(&Item::FileType(d)));
                    if on {
                        self.reg.set(&ids, PROG_ID, "")?;
                        self.reg.set(&supported, e, "")?;
                    } else if !direct {
                        self.reg.delete_value(&ids, PROG_ID)?;
                        self.reg.delete_value(&supported, e)?;
                    }
                }
            }
            Item::FileType(e) => self.file_type(e, on)?,
            Item::Terminal | Item::Desktop => return Err(io::Error::other("not a Windows setting")),
        }
        // Tells the installer that the entries show the user's choice.
        self.reg.set(STORE, "Managed", "1")
    }

    fn program_keys(&mut self) -> io::Result<()> {
        let (prog, command, icon) = (format!("{CLASSES}\\{PROG_ID}"), self.command(), format!("{},0", self.exe));
        self.reg.set(&prog, "", &format!("Text document ({NAME})"))?;
        self.reg.set(&format!("{prog}\\DefaultIcon"), "", &icon)?;
        // The name and icon "Open with" lists show.
        self.reg.set(&format!("{prog}\\Application"), "ApplicationName", NAME)?;
        self.reg.set(&format!("{prog}\\Application"), "ApplicationIcon", &icon)?;
        self.reg.set(&format!("{prog}\\shell\\open\\command"), "", &command)?;
        self.reg.set(APPS, "FriendlyAppName", NAME)?;
        self.reg.set(&format!("{APPS}\\shell\\open\\command"), "", &command)
    }

    fn verb(&mut self, key: &str) -> io::Result<()> {
        let (command, exe) = (self.command(), self.exe.clone());
        self.reg.set(key, "", &format!("Open with {NAME}"))?;
        self.reg.set(key, "Icon", &exe)?;
        self.reg.set(&format!("{key}\\command"), "", &command)
    }

    fn capability(&mut self, ext: &str) -> io::Result<()> {
        let caps = format!("{STORE}\\Capabilities");
        self.reg.set(&caps, "ApplicationName", NAME)?;
        self.reg.set(&caps, "ApplicationDescription", "Text and Markdown editor")?;
        self.reg.set(&format!("{caps}\\FileAssociations"), ext, PROG_ID)?;
        self.reg.set(REGISTERED, NAME, &caps)
    }

    fn file_type(&mut self, e: &str, on: bool) -> io::Result<()> {
        let class = format!("{CLASSES}\\{e}");
        let previous = format!("{STORE}\\Previous");
        let current = self.reg.get(&class, "");
        if on {
            self.program_keys()?;
            self.reg.set(&format!("{class}\\OpenWithProgids"), PROG_ID, "")?;
            if let Some(c) = current.filter(|c| !c.is_empty() && c != PROG_ID) {
                self.reg.set(&previous, e, &c)?;
            }
            self.reg.set(&class, "", PROG_ID)?;
            if !self.is_on(&Item::ContextMenu) {
                self.verb(&type_verb(e))?;
            }
            return self.capability(e);
        }
        self.reg.delete_tree(&type_verb(e))?;
        self.reg.delete_value(&format!("{STORE}\\Capabilities\\FileAssociations"), e)?;
        if current.as_deref() == Some(PROG_ID) {
            match self.reg.get(&previous, e) {
                Some(p) => self.reg.set(&class, "", &p)?,
                None => self.reg.delete_value(&class, "")?,
            }
        }
        if !self.is_on(&Item::OpenWith) {
            self.reg.delete_value(&format!("{class}\\OpenWithProgids"), PROG_ID)?;
        }
        Ok(())
    }

    /// `--register-file-types`: "Open with" entries, right-click entry and a place under Default apps.
    pub fn register(&mut self) -> io::Result<()> {
        self.set(&Item::OpenWith, true)?;
        self.set(&Item::ContextMenu, true)?;
        EXTENSIONS.iter().try_for_each(|e| self.capability(e))
    }

    /// `--unregister-file-types`: everything except PATH, also what earlier versions wrote.
    pub fn unregister(&mut self) -> io::Result<()> {
        for e in DIRECT_TYPES {
            self.set(&Item::FileType(e), false)?;
        }
        self.set(&Item::OpenWith, false)?;
        self.set(&Item::ContextMenu, false)?;
        self.reg.delete_tree(&format!("{CLASSES}\\{PROG_ID}"))?;
        self.reg.delete_tree(APPS)?;
        self.reg.delete_value(REGISTERED, NAME)?;
        self.reg.delete_value(REGISTERED, "txtkit")?;
        self.reg.delete_tree("Software\\txtkit")?;
        self.reg.delete_tree(STORE)
    }
}

/// Where Windows keeps the application the user chose for a type. It is protected: programs can read it only.
fn user_choice_key(ext: &str) -> String {
    format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts\\{ext}\\UserChoice")
}

/// Has the user chosen another application in Windows? That choice wins over the registered file type.
/// `user` is the current user's registry.
pub fn chosen_elsewhere(user: &impl Registry, ext: &str) -> bool {
    user.get(&user_choice_key(ext), "ProgId").is_some_and(|id| id != PROG_ID)
}

/// macOS: an application, as the system names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub path: PathBuf,
}

/// macOS: which application opens a content type by default.
pub trait Handlers {
    /// The content type of an extension (`.txt`); several extensions may share one.
    fn content_type(&self, ext: &str) -> io::Result<String>;
    fn default_app(&self, content_type: &str) -> Option<App>;
    /// The system may ask the user to confirm; a refusal is an error.
    fn set_default(&mut self, content_type: &str, app: &Path) -> io::Result<()>;
    fn installed(&self, app: &Path) -> bool {
        app.exists()
    }
}

/// Takes a type back when the application that had it before is not known or gone.
pub const TEXT_EDIT: &str = "/System/Applications/TextEdit.app";

pub fn is_default(system: &impl Handlers, own: &App, ext: &str) -> bool {
    system.content_type(ext).ok().and_then(|t| system.default_app(&t)).is_some_and(|a| a.id == own.id)
}

/// Makes `own` the default for the type of `ext`, or gives it back. `previous` keeps, per content type, the
/// application that had it before.
pub fn set_default_type(system: &mut impl Handlers, previous: &mut BTreeMap<String, PathBuf>, own: &App, ext: &str, on: bool) -> io::Result<()> {
    let content_type = system.content_type(ext)?;
    let current = system.default_app(&content_type);
    let ours = current.as_ref().is_some_and(|a| a.id == own.id);
    if on {
        system.set_default(&content_type, &own.path)?;
        if let Some(app) = current.filter(|_| !ours) {
            previous.insert(content_type, app.path);
        }
    } else if ours {
        let back = previous.get(&content_type).filter(|p| system.installed(p)).cloned().unwrap_or_else(|| TEXT_EDIT.into());
        system.set_default(&content_type, &back)?;
        previous.remove(&content_type);
    }
    Ok(())
}

fn type_verb(ext: &str) -> String {
    format!("{CLASSES}\\SystemFileAssociations\\{ext}\\shell\\txtkit")
}

fn same_dir(a: &str, b: &str) -> bool {
    a.trim_end_matches('\\').eq_ignore_ascii_case(b.trim_end_matches('\\'))
}

pub fn on_path(path: &str, dir: &str) -> bool {
    path.split(';').any(|p| same_dir(p, dir))
}

/// PATH with `dir` added or removed, every other entry as it was; `None` when nothing changes.
pub fn edit_path(old: &str, dir: &str, add: bool) -> Option<String> {
    if add == on_path(old, dir) {
        return None;
    }
    if add {
        let sep = if old.is_empty() || old.ends_with(';') { "" } else { ";" };
        return Some(format!("{old}{sep}{dir}"));
    }
    Some(old.split(';').filter(|p| !same_dir(p, dir)).collect::<Vec<_>>().join(";"))
}

/// The Linux application entry, pointing at this copy of the program.
pub fn desktop_entry(exe: &Path) -> String {
    let quoted = exe.display().to_string().replace('\\', "\\\\").replace('"', "\\\"").replace('`', "\\`").replace('$', "\\$").replace('%', "%%");
    include_str!("../../packaging/linux/txtkit.desktop").replace("Exec=txtkit %F", &format!("Exec=\"{quoted}\" %F"))
}

/// macOS and Linux settings below `home`.
#[cfg(unix)]
pub mod unix {
    use super::*;
    use std::path::PathBuf;

    fn link(home: &Path) -> PathBuf {
        home.join(".local/bin/txtkit")
    }

    fn entry(home: &Path) -> PathBuf {
        home.join(".local/share/applications/txtkit.desktop")
    }

    pub fn is_on(item: &Item, home: &Path, exe: &Path) -> bool {
        match item {
            Item::Terminal => std::fs::read_link(link(home)).is_ok_and(|t| t == exe),
            Item::Desktop => std::fs::read_to_string(entry(home)).is_ok_and(|t| t == desktop_entry(exe)),
            _ => false,
        }
    }

    pub fn set(item: &Item, on: bool, home: &Path, exe: &Path) -> io::Result<()> {
        let file = match item {
            Item::Terminal => link(home),
            Item::Desktop => entry(home),
            _ => return Err(io::Error::other("a Windows setting")),
        };
        if let Ok(meta) = std::fs::symlink_metadata(&file) {
            // Never remove a program somebody else put there.
            let ours = match item {
                Item::Terminal => meta.is_symlink() && std::fs::read_link(&file)?.file_name() == exe.file_name(),
                _ => true,
            };
            if !ours {
                return Err(io::Error::other(format!("{} is something else and was left alone", file.display())));
            }
            std::fs::remove_file(&file)?;
        }
        if on {
            std::fs::create_dir_all(file.parent().unwrap_or(home))?;
            match item {
                Item::Terminal => std::os::unix::fs::symlink(exe, &file)?,
                _ => std::fs::write(&file, desktop_entry(exe))?,
            }
        }
        Ok(())
    }
}

#[cfg(all(target_os = "macos", feature = "gui"))]
mod macos;

#[cfg(windows)]
mod windows_registry {
    use super::Registry;
    use std::io;
    use winreg::enums::*;
    use winreg::{RegKey, RegValue};

    pub struct Root(pub RegKey);

    fn absent_is_fine(r: io::Result<()>) -> io::Result<()> {
        match r {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }

    impl Registry for Root {
        fn get(&self, key: &str, name: &str) -> Option<String> {
            // PATH is stored unexpanded (%SystemRoot%...); read it as it is.
            self.0.open_subkey(key).ok()?.get_value::<String, _>(name).ok()
        }

        fn get_existing(&self, key: &str, name: &str) -> io::Result<Option<String>> {
            match self.0.open_subkey(key).and_then(|k| k.get_value::<String, _>(name)) {
                Ok(v) => Ok(Some(v)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e),
            }
        }

        fn set(&mut self, key: &str, name: &str, value: &str) -> io::Result<()> {
            let (k, _) = self.0.create_subkey(key)?;
            if name == "Path" {
                let bytes: Vec<u8> = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
                return k.set_raw_value(name, &RegValue { bytes, vtype: REG_EXPAND_SZ });
            }
            k.set_value(name, &value)
        }

        fn delete_value(&mut self, key: &str, name: &str) -> io::Result<()> {
            match self.0.open_subkey_with_flags(key, KEY_SET_VALUE) {
                Ok(k) => absent_is_fine(k.delete_value(name)),
                Err(e) => absent_is_fine(Err(e)),
            }
        }

        fn delete_tree(&mut self, key: &str) -> io::Result<()> {
            absent_is_fine(self.0.delete_subkey_all(key))
        }
    }
}

#[cfg(windows)]
mod platform_impl {
    use super::*;
    use winreg::enums::*;
    use winreg::RegKey;

    const UNINSTALL: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{6DEE3557-8BA9-4220-A75E-8515B3F1559D}_is1";

    /// Installed by setup for all users, and this is that copy.
    pub fn all_users() -> bool {
        let Ok(exe) = std::env::current_exe() else { return false };
        let dir = exe.parent().map(|d| d.display().to_string()).unwrap_or_default();
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        [KEY_WOW64_64KEY, KEY_WOW64_32KEY].iter().any(|view| {
            hklm.open_subkey_with_flags(UNINSTALL, KEY_READ | view)
                .and_then(|k| k.get_value::<String, _>("InstallLocation"))
                .is_ok_and(|l| same_dir(&l, &dir))
        })
    }

    fn with_windows<T>(f: impl FnOnce(&mut Windows<windows_registry::Root>) -> T) -> io::Result<T> {
        let exe = std::env::current_exe()?.display().to_string();
        let (hive, env_key) = if all_users() {
            (HKEY_LOCAL_MACHINE, "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment")
        } else {
            (HKEY_CURRENT_USER, "Environment")
        };
        let mut reg = windows_registry::Root(RegKey::predef(hive));
        Ok(f(&mut Windows { reg: &mut reg, exe, env_key }))
    }

    /// Lets Explorer and newly started programs see the change.
    fn announce() {
        #[link(name = "shell32")]
        extern "system" {
            fn SHChangeNotify(event: i32, flags: u32, a: *const u8, b: *const u8);
        }
        #[link(name = "user32")]
        extern "system" {
            fn SendMessageTimeoutW(window: isize, message: u32, w: usize, l: *const u16, flags: u32, timeout: u32, result: *mut usize) -> isize;
        }
        let environment: Vec<u16> = "Environment\0".encode_utf16().collect();
        // SAFETY: SHCNE_ASSOCCHANGED takes no pointers; the message text is NUL-terminated and outlives the call.
        unsafe {
            SHChangeNotify(0x0800_0000, 0, std::ptr::null(), std::ptr::null());
            SendMessageTimeoutW(0xffff, 0x001A, 0, environment.as_ptr(), 0x0002, 1000, std::ptr::null_mut());
        }
    }

    pub fn is_on(item: &Item) -> bool {
        with_windows(|w| w.is_on(item)).unwrap_or(false)
    }

    /// Why a type that is switched on does not open in the program.
    pub fn note(item: &Item) -> Option<String> {
        let Item::FileType(ext) = item else { return None };
        let user = windows_registry::Root(RegKey::predef(HKEY_CURRENT_USER));
        chosen_elsewhere(&user, ext).then(|| "another app chosen in Windows".to_owned())
    }

    pub fn unavailable() -> Option<String> {
        None
    }

    /// The Windows settings page of this program's default file types.
    pub fn open_default_apps() -> io::Result<()> {
        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(window: isize, verb: *const u16, file: *const u16, args: *const u16, dir: *const u16, show: i32) -> isize;
        }
        let scope = if all_users() { "Machine" } else { "User" };
        let uri: Vec<u16> = format!("ms-settings:defaultapps?registeredApp{scope}={NAME}\0").encode_utf16().collect();
        // SAFETY: `uri` is NUL-terminated and outlives the call; the other pointers may be null.
        let code = unsafe { ShellExecuteW(0, std::ptr::null(), uri.as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
        if code > 32 { Ok(()) } else { Err(io::Error::other("the Windows settings could not be opened")) }
    }

    pub fn apply(item: &Item, on: bool) -> io::Result<()> {
        with_windows(|w| w.set(item, on))??;
        announce();
        Ok(())
    }

    /// Starts this program again with administrator rights for one change, and waits for it.
    fn elevated(item: &Item, on: bool) -> io::Result<()> {
        let exe = std::env::current_exe()?.display().to_string().replace('\'', "''");
        let script = format!(
            "$p = Start-Process -FilePath '{exe}' -ArgumentList '--system-integration','{}={}' -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
            item.id(),
            if on { "on" } else { "off" }
        );
        let shell = crate::platform::system_tool("WindowsPowerShell\\v1.0\\powershell");
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new(shell).args(["-NoProfile", "-NonInteractive", "-Command", &script]).creation_flags(CREATE_NO_WINDOW).output()?;
        if out.status.success() { Ok(()) } else { Err(io::Error::other("the change needs administrator rights and was not made")) }
    }

    pub fn change(item: &Item, on: bool) -> io::Result<()> {
        match apply(item, on) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && all_users() => elevated(item, on),
            r => r,
        }
    }

    pub fn register(register: bool) -> io::Result<()> {
        with_windows(|w| if register { w.register() } else { w.unregister() })??;
        announce();
        Ok(())
    }
}

#[cfg(windows)]
pub use platform_impl::{all_users, apply, change, is_on, note, open_default_apps, register, unavailable};

#[cfg(unix)]
fn home_and_exe() -> io::Result<(std::path::PathBuf, std::path::PathBuf)> {
    let home = std::env::var_os("HOME").ok_or_else(|| io::Error::other("HOME is not set"))?;
    Ok((home.into(), std::env::current_exe()?))
}

#[cfg(unix)]
pub fn is_on(item: &Item) -> bool {
    #[cfg(all(target_os = "macos", feature = "gui"))]
    if let Item::FileType(ext) = item {
        return macos::is_on(ext);
    }
    home_and_exe().is_ok_and(|(h, e)| unix::is_on(item, &h, &e))
}

/// The application that opens this type now, where the system tells.
#[cfg(unix)]
pub fn note(item: &Item) -> Option<String> {
    #[cfg(all(target_os = "macos", feature = "gui"))]
    if let Item::FileType(ext) = item {
        return Some(macos::opened_by(ext).map_or_else(|| "no app yet".to_owned(), |name| format!("opens with {name}")));
    }
    let _ = item;
    None
}

/// Why the file type switches cannot work in this copy of the program; `None` when they can.
#[cfg(unix)]
pub fn unavailable() -> Option<String> {
    #[cfg(all(target_os = "macos", feature = "gui"))]
    return macos::unavailable();
    #[allow(unreachable_code)]
    None
}

#[cfg(unix)]
pub fn open_default_apps() -> io::Result<()> {
    Err(io::Error::other("a Windows setting"))
}

#[cfg(unix)]
pub fn change(item: &Item, on: bool) -> io::Result<()> {
    #[cfg(all(target_os = "macos", feature = "gui"))]
    if let Item::FileType(ext) = item {
        return macos::set(ext, on);
    }
    let (home, exe) = home_and_exe()?;
    unix::set(item, on, &home, &exe)
}

#[cfg(unix)]
pub fn apply(item: &Item, on: bool) -> io::Result<()> {
    change(item, on)
}

#[cfg(unix)]
pub fn all_users() -> bool {
    false
}

#[cfg(unix)]
pub fn register(_register: bool) -> io::Result<()> {
    Err(io::Error::other("file associations are set by the app bundle or in Settings on this system"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake(BTreeMap<(String, String), String>);

    impl Registry for Fake {
        fn get(&self, key: &str, name: &str) -> Option<String> {
            self.0.get(&(key.to_owned(), name.to_owned())).cloned()
        }
        fn set(&mut self, key: &str, name: &str, value: &str) -> io::Result<()> {
            self.0.insert((key.to_owned(), name.to_owned()), value.to_owned());
            Ok(())
        }
        fn delete_value(&mut self, key: &str, name: &str) -> io::Result<()> {
            self.0.remove(&(key.to_owned(), name.to_owned()));
            Ok(())
        }
        fn delete_tree(&mut self, key: &str) -> io::Result<()> {
            let below = format!("{key}\\");
            self.0.retain(|(k, _), _| k != key && !k.starts_with(&below));
            Ok(())
        }
    }

    const EXE: &str = "C:\\Program Files\\txtkit\\txtkit.exe";

    fn win(reg: &mut Fake) -> Windows<'_, Fake> {
        Windows { reg, exe: EXE.to_owned(), env_key: "Environment" }
    }

    #[test]
    fn app12_every_setting_switches_on_and_off_again() {
        let mut reg = Fake::default();
        let mut w = win(&mut reg);
        for item in [Item::Path, Item::ContextMenu, Item::OpenWith, Item::FileType(".md")] {
            assert!(!w.is_on(&item), "{item:?}");
            w.set(&item, true).unwrap();
            assert!(w.is_on(&item), "{item:?}");
            w.set(&item, false).unwrap();
            assert!(!w.is_on(&item), "{item:?}");
        }
        assert_eq!(reg.get(STORE, "Managed").as_deref(), Some("1"));
        assert!(reg.0.keys().all(|(k, _)| !k.contains("shell\\txtkit") && !k.contains("OpenWithProgids")));
    }

    #[test]
    fn a_file_type_gives_the_previous_default_back() {
        let mut reg = Fake::default();
        reg.set("Software\\Classes\\.txt", "", "txtfile").unwrap();
        let mut w = win(&mut reg);
        w.set(&Item::FileType(".txt"), true).unwrap();
        w.set(&Item::FileType(".txt"), true).unwrap();
        w.set(&Item::FileType(".txt"), false).unwrap();
        assert_eq!(reg.get("Software\\Classes\\.txt", "").as_deref(), Some("txtfile"));
    }

    #[test]
    fn the_right_click_entry_never_shows_twice() {
        let mut reg = Fake::default();
        let verb = format!("{}\\command", type_verb(".md"));
        let mut w = win(&mut reg);
        w.set(&Item::FileType(".md"), true).unwrap();
        assert!(w.reg.get(&verb, "").is_some());
        w.set(&Item::ContextMenu, true).unwrap();
        assert!(w.reg.get(&verb, "").is_none());
        w.set(&Item::ContextMenu, false).unwrap();
        assert!(w.reg.get(&verb, "").is_some());
    }

    #[test]
    fn unregister_leaves_only_what_was_there_before() {
        let mut reg = Fake::default();
        reg.set("Software\\Classes\\.md", "", "other").unwrap();
        let mut w = win(&mut reg);
        w.register().unwrap();
        w.set(&Item::FileType(".md"), true).unwrap();
        w.unregister().unwrap();
        assert_eq!(reg.0.len(), 1, "{:?}", reg.0);
    }

    #[test]
    fn path_edits_keep_the_other_entries() {
        let dir = "C:\\pn";
        assert_eq!(edit_path("", dir, true).as_deref(), Some(dir));
        assert_eq!(edit_path("%SystemRoot%;C:\\x;", dir, true).as_deref(), Some("%SystemRoot%;C:\\x;C:\\pn"));
        assert_eq!(edit_path("a;c:\\PN\\;b;", dir, false).as_deref(), Some("a;b;"));
        assert_eq!(edit_path("a", dir, false), None);
        assert_eq!(edit_path("C:\\pn", dir, true), None);
    }

    #[test]
    fn settings_from_the_command_line() {
        assert_eq!(Item::parse_setting("context-menu=off"), Some((Item::ContextMenu, false)));
        assert_eq!(Item::parse_setting("type:.md=on"), Some((Item::FileType(".md"), true)));
        assert_eq!(Item::parse_setting("type:.exe=on"), None);
        assert_eq!(Item::parse_setting("path=maybe"), None);
    }

    #[test]
    fn the_mac_bundle_offers_the_same_types() {
        let plist = include_str!("../../packaging/macos/Info.plist");
        let missing: Vec<_> = KNOWN_TYPES.split(',').filter(|e| !plist.contains(&format!("<string>{}</string>", &e[1..]))).collect();
        assert!(missing.is_empty(), "missing in Info.plist: {missing:?}");
        // macOS ignores the extensions of an entry that also names content types.
        for entry in plist.split("<dict>") {
            assert!(!(entry.contains("LSItemContentTypes") && entry.contains("CFBundleTypeExtensions")), "{entry}");
        }
    }

    #[test]
    fn the_installer_uses_the_same_types() {
        let script = include_str!("../../packaging/windows/installer.iss");
        assert!(script.contains(&format!("#define KnownTypes \"{KNOWN_TYPES}\"")));
        assert!(script.contains(&format!("#define DirectTypes \"{}\"", DIRECT_TYPES.join(","))));
    }

    /// `.yml` and `.yaml` are one content type, as on macOS.
    #[derive(Default)]
    struct FakeMac(BTreeMap<String, App>);

    fn app(name: &str) -> App {
        App { id: format!("id.{name}"), path: format!("/Applications/{name}.app").into() }
    }

    impl Handlers for FakeMac {
        fn content_type(&self, ext: &str) -> io::Result<String> {
            Ok(if ext == ".yaml" { ".yml".into() } else { ext.to_owned() })
        }
        fn default_app(&self, content_type: &str) -> Option<App> {
            self.0.get(content_type).cloned()
        }
        fn set_default(&mut self, content_type: &str, path: &Path) -> io::Result<()> {
            let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or_default();
            self.0.insert(content_type.to_owned(), App { id: format!("id.{name}"), path: path.to_owned() });
            Ok(())
        }
        fn installed(&self, app: &Path) -> bool {
            !app.ends_with("Gone.app")
        }
    }

    #[test]
    fn app14_the_mac_default_app_is_taken_and_given_back() {
        let own = app("txtkit");
        let mut mac = FakeMac::default();
        mac.set_default(".txt", &app("Other").path).unwrap();
        let mut previous = BTreeMap::new();
        assert!(!is_default(&mac, &own, ".txt"));
        set_default_type(&mut mac, &mut previous, &own, ".txt", true).unwrap();
        set_default_type(&mut mac, &mut previous, &own, ".txt", true).unwrap();
        assert!(is_default(&mac, &own, ".txt"));
        set_default_type(&mut mac, &mut previous, &own, ".txt", false).unwrap();
        assert_eq!(mac.default_app(".txt"), Some(app("Other")));
        assert!(previous.is_empty());
    }

    #[test]
    fn app14_without_a_known_previous_app_textedit_takes_over() {
        let own = app("txtkit");
        let mut mac = FakeMac::default();
        let mut previous = BTreeMap::new();
        set_default_type(&mut mac, &mut previous, &own, ".yml", true).unwrap();
        assert!(is_default(&mac, &own, ".yaml"), "one content type");
        set_default_type(&mut mac, &mut previous, &own, ".yaml", false).unwrap();
        assert_eq!(mac.default_app(".yml").map(|a| a.path), Some(TEXT_EDIT.into()));
        previous.insert(".yml".into(), app("Gone").path);
        set_default_type(&mut mac, &mut previous, &own, ".yml", true).unwrap();
        previous.insert(".yml".into(), app("Gone").path);
        set_default_type(&mut mac, &mut previous, &own, ".yml", false).unwrap();
        assert_eq!(mac.default_app(".yml").map(|a| a.path), Some(TEXT_EDIT.into()), "a removed app cannot take it back");
        // Switching off what another app has leaves it alone.
        set_default_type(&mut mac, &mut previous, &own, ".yml", false).unwrap();
        assert_eq!(mac.default_app(".yml").map(|a| a.path), Some(TEXT_EDIT.into()));
    }

    #[test]
    fn app14_a_choice_made_in_windows_is_noticed() {
        let mut reg = Fake::default();
        assert!(!chosen_elsewhere(&reg, ".txt"));
        let key = user_choice_key(".txt");
        reg.set(&key, "ProgId", PROG_ID).unwrap();
        assert!(!chosen_elsewhere(&reg, ".txt"));
        reg.set(&key, "ProgId", "txtfile").unwrap();
        assert!(chosen_elsewhere(&reg, ".txt"));
    }

    #[cfg(all(target_os = "macos", feature = "gui"))]
    #[test]
    fn app14_a_bare_program_says_why_it_cannot_be_a_default() {
        assert!(unavailable().is_some_and(|why| why.contains("txtkit.app")));
    }

    #[cfg(unix)]
    #[test]
    fn terminal_command_and_application_entry() {
        let home = std::env::temp_dir().join(format!("txtkit-integration-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let exe = home.join("app/txtkit");
        for item in [Item::Terminal, Item::Desktop] {
            unix::set(&item, true, &home, &exe).unwrap();
            assert!(unix::is_on(&item, &home, &exe));
            unix::set(&item, false, &home, &exe).unwrap();
            assert!(!unix::is_on(&item, &home, &exe));
        }
        std::fs::write(home.join(".local/bin/txtkit"), "mine").unwrap();
        assert!(unix::set(&Item::Terminal, true, &home, &exe).is_err());
        std::fs::remove_dir_all(&home).unwrap();
    }
}
