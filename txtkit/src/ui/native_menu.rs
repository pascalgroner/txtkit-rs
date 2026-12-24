//! The system menu bar of macOS and Windows, built from the tree the menus record (see `app/menu.rs`).
//! Its lists are drawn by the system, so they may reach beyond the window.
//!
//! Shortcuts: on macOS the menu gets a key press before the window does. A press is therefore handed
//! on to the window as the key it was, so that a text field or a dialog treats it as always; only a
//! click runs the entry. On Windows the shortcut is only text in the menu, the window gets the key.

use std::collections::HashMap;
use std::sync::Mutex;

use eframe::egui;
use muda::{CheckMenuItem, IsMenuItem, Menu as Bar, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

use super::app::Node;

/// What the system menu reported.
enum Click {
    Entry(String),
    #[cfg_attr(windows, allow(dead_code))]
    Chord(egui::Key, egui::Modifiers),
}

static CLICKS: Mutex<Vec<Click>> = Mutex::new(Vec::new());
/// Entry id to shortcut text, for the key presses the menu catches.
static SHORTCUTS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// A lock that survives a panic elsewhere: the data is plain.
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

enum Handle {
    Item(MenuItem),
    Check(CheckMenuItem),
    Sub(Submenu),
    Fixed,
}

pub struct SystemMenu {
    bar: Bar,
    tree: Vec<Node>,
    handles: Vec<Handle>,
    /// A click flips a check mark by itself: set them all again.
    stale: bool,
    attached: bool,
    #[cfg(windows)]
    window: isize,
    #[cfg(windows)]
    dark: Option<bool>,
}

impl SystemMenu {
    /// `None`: no system menu; the menus are then drawn in the window.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        #[cfg(windows)]
        let window = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
                _ => {
                    crate::applog::warn("no window handle: the menus stay in the window");
                    return None;
                }
            }
        };
        let ctx = cc.egui_ctx.clone();
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            let id = e.id.0;
            let shortcut = lock(&SHORTCUTS).as_ref().and_then(|m| m.get(&id).cloned());
            let click = shortcut.filter(|_| pressed_as_key()).and_then(|s| chord(&s)).map_or(Click::Entry(id), |(k, m)| Click::Chord(k, m));
            lock(&CLICKS).push(click);
            ctx.request_repaint();
        }));
        Some(SystemMenu {
            bar: Bar::new(),
            tree: Vec::new(),
            handles: Vec::new(),
            stale: false,
            attached: false,
            #[cfg(windows)]
            window,
            #[cfg(windows)]
            dark: None,
        })
    }

    /// Key presses the menu caught, as input for the window.
    pub fn take_keys(&mut self, events: &mut Vec<egui::Event>) {
        lock(&CLICKS).retain(|c| match c {
            Click::Chord(key, modifiers) => {
                for pressed in [true, false] {
                    events.push(egui::Event::Key { key: *key, physical_key: None, pressed, repeat: false, modifiers: *modifiers });
                }
                false
            }
            Click::Entry(_) => true,
        });
    }

    /// The oldest clicked entry.
    pub fn take_click(&mut self) -> Option<String> {
        let mut clicks = lock(&CLICKS);
        let at = clicks.iter().position(|c| matches!(c, Click::Entry(_)))?;
        match clicks.remove(at) {
            Click::Entry(id) => {
                self.stale = true;
                Some(id)
            }
            Click::Chord(..) => None,
        }
    }

    /// Bring the system menu up to date. Only what changed is touched.
    pub fn show(&mut self, tree: Vec<Node>) {
        if same_shape(&self.tree, &tree) {
            if self.tree != tree || self.stale {
                let mut at = 0;
                self.update(&tree, &mut at);
                self.tree = tree;
            }
        } else {
            self.rebuild(&tree);
            self.tree = tree;
        }
        self.stale = false;
    }

    fn rebuild(&mut self, tree: &[Node]) {
        while self.bar.remove_at(0).is_some() {}
        self.handles.clear();
        let mut shortcuts = HashMap::new();
        for (i, node) in tree.iter().enumerate() {
            let Node::Sub { title, enabled, entries } = node else { continue };
            let sub = Submenu::new(plain(title), *enabled);
            self.handles.push(Handle::Sub(sub.clone()));
            fill(&sub, entries, &mut self.handles, &mut shortcuts);
            if cfg!(target_os = "macos") && i == 0 {
                application_entries(&sub);
            }
            report(self.bar.append(&sub));
            #[cfg(target_os = "macos")]
            if title == "Help" {
                sub.set_as_help_menu_for_nsapp();
            }
        }
        *lock(&SHORTCUTS) = Some(shortcuts);
        let titles: Vec<&str> = tree.iter().filter_map(|n| if let Node::Sub { title, .. } = n { Some(title.as_str()) } else { None }).collect();
        crate::applog::info(&format!("system menu: {} ({} entries)", titles.join(", "), self.handles.len()));
        if !self.attached {
            self.attach();
        }
        #[cfg(windows)]
        // SAFETY: the handle is the one of the app's window, which lives as long as the app.
        unsafe {
            use windows_redraw::DrawMenuBar;
            DrawMenuBar(self.window);
        }
    }

    fn attach(&mut self) {
        self.attached = true;
        #[cfg(target_os = "macos")]
        self.bar.init_for_nsapp();
        #[cfg(windows)]
        // SAFETY: the handle is the one of the app's window, which lives as long as the app.
        unsafe {
            report(self.bar.init_for_hwnd(self.window));
        }
    }

    /// Light or dark menu bar, following the app (Windows; macOS follows the system).
    #[cfg_attr(not(windows), allow(unused_variables))]
    pub fn set_dark(&mut self, dark: bool) {
        #[cfg(windows)]
        if self.attached && self.dark != Some(dark) {
            self.dark = Some(dark);
            let theme = if dark { muda::MenuTheme::Dark } else { muda::MenuTheme::Light };
            // SAFETY: as above.
            unsafe {
                report(self.bar.set_theme_for_hwnd(self.window, theme));
            }
        }
    }

    /// Same entries as before: set only what is enabled and checked.
    fn update(&mut self, tree: &[Node], at: &mut usize) {
        for node in tree {
            let handle = &self.handles[*at];
            *at += 1;
            match (node, handle) {
                (Node::Item { enabled, shortcut, .. }, Handle::Item(item)) => {
                    item.set_enabled(*enabled);
                    set_key(shortcut, *enabled, |a| report(item.set_accelerator(a)));
                }
                (Node::Item { enabled, shortcut, checked, .. }, Handle::Check(item)) => {
                    item.set_enabled(*enabled);
                    item.set_checked(*checked == Some(true));
                    set_key(shortcut, *enabled, |a| report(item.set_accelerator(a)));
                }
                (Node::Sub { enabled, entries, .. }, Handle::Sub(sub)) => {
                    sub.set_enabled(*enabled);
                    self.update(entries, at);
                }
                _ => {}
            }
        }
    }
}

#[cfg(windows)]
mod windows_redraw {
    #[link(name = "user32")]
    extern "system" {
        pub fn DrawMenuBar(window: isize) -> i32;
    }
}

fn report<E: std::fmt::Display>(result: Result<(), E>) {
    if let Err(e) = result {
        crate::applog::warn(&format!("system menu: {e}"));
    }
}

/// The same entries in the same order; enabled and checked may differ.
fn same_shape(a: &[Node], b: &[Node]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|pair| match pair {
            (Node::Item { id, label, shortcut, checked, .. }, Node::Item { id: i, label: l, shortcut: s, checked: c, .. }) => id == i && label == l && shortcut == s && checked.is_some() == c.is_some(),
            (Node::Sub { title, entries, .. }, Node::Sub { title: t, entries: e, .. }) => title == t && same_shape(entries, e),
            (x, y) => x == y,
        })
}

/// An entry text for the system: a single `&` would mark a letter; a result in a new tab gets a sign.
fn plain(label: &str) -> String {
    let new_tab = label.contains(super::app::NEW_TAB);
    let mut text = label.replacen(super::app::NEW_TAB, "", 1).replace("  ", " ").replace(" \u{2026}", "\u{2026}").replace('&', "&&");
    if new_tab {
        text.push_str(" \u{2197}");
    }
    text
}

fn fill(menu: &Submenu, entries: &[Node], handles: &mut Vec<Handle>, shortcuts: &mut HashMap<String, String>) {
    for node in entries {
        let added: Box<dyn IsMenuItem> = match node {
            Node::Item { id, label, shortcut, enabled, checked } => {
                let mut text = plain(label);
                if cfg!(windows) && !shortcut.is_empty() {
                    text = format!("{text}\t{}", crate::ui::keys(shortcut));
                }
                shortcuts.insert(id.clone(), shortcut.clone());
                if let Some(on) = checked {
                    let item = CheckMenuItem::with_id(id.as_str(), text, *enabled, *on, None);
                    set_key(shortcut, *enabled, |a| report(item.set_accelerator(a)));
                    handles.push(Handle::Check(item.clone()));
                    Box::new(item)
                } else {
                    let item = MenuItem::with_id(id.as_str(), text, *enabled, None);
                    set_key(shortcut, *enabled, |a| report(item.set_accelerator(a)));
                    handles.push(Handle::Item(item.clone()));
                    Box::new(item)
                }
            }
            Node::Sub { title, enabled, entries } => {
                let sub = Submenu::new(plain(title), *enabled);
                handles.push(Handle::Sub(sub.clone()));
                fill(&sub, entries, handles, shortcuts);
                Box::new(sub)
            }
            Node::Note(text) => {
                handles.push(Handle::Fixed);
                Box::new(MenuItem::new(plain(text), false, None))
            }
            Node::Separator => {
                handles.push(Handle::Fixed);
                Box::new(PredefinedMenuItem::separator())
            }
        };
        report(menu.append(added.as_ref()));
    }
}

/// The entries every macOS application menu ends with.
fn application_entries(menu: &Submenu) {
    for item in [
        PredefinedMenuItem::separator(),
        PredefinedMenuItem::services(None),
        PredefinedMenuItem::separator(),
        PredefinedMenuItem::hide(None),
        PredefinedMenuItem::hide_others(None),
        PredefinedMenuItem::show_all(None),
        PredefinedMenuItem::separator(),
        PredefinedMenuItem::quit(None),
    ] {
        report(menu.append(&item));
    }
}

/// The shortcut a macOS entry catches. Only enabled entries have one, so that the key of a greyed entry
/// still reaches a text field. Windows entries have none: there the text in the label is enough.
fn set_key(shortcut: &str, enabled: bool, set: impl FnOnce(Option<muda::accelerator::Accelerator>)) {
    if cfg!(target_os = "macos") {
        set(accelerator(shortcut).filter(|_| enabled));
    }
}

/// Only chords with a command or control key and the function keys: a plain key (Esc, Tab, Delete)
/// must go to whatever has the focus. Cut, copy and paste stay with the window toolkit.
fn accelerator(shortcut: &str) -> Option<muda::accelerator::Accelerator> {
    chord(shortcut)?;
    let text = crate::ui::keys_plain(shortcut).replace("++", "+=");
    text.parse().ok()
}

/// The key and modifiers of a shortcut such as `Ctrl+Shift+S`, as this Mac names them.
fn chord(shortcut: &str) -> Option<(egui::Key, egui::Modifiers)> {
    let text = crate::ui::keys_plain(shortcut);
    let (mods, key) = match text.strip_suffix("++") {
        Some(mods) => (mods, "+"),
        None => text.rsplit_once('+').unwrap_or(("", &text)),
    };
    let key = egui::Key::from_name(key)?;
    let mut m = egui::Modifiers::NONE;
    for part in mods.split('+').filter(|p| !p.is_empty()) {
        match part {
            "Cmd" => {
                m.mac_cmd = true;
                m.command = true;
            }
            "Control" => m.ctrl = true,
            "Option" | "Alt" => m.alt = true,
            "Shift" => m.shift = true,
            _ => return None,
        }
    }
    let function_key = shortcut.rsplit('+').next().is_some_and(|k| k.len() > 1 && k.starts_with('F'));
    if !(m.command || m.ctrl || m.alt || function_key) {
        return None;
    }
    if m.command && matches!(key, egui::Key::C | egui::Key::V | egui::Key::X) {
        return None;
    }
    Some((key, m))
}

/// Was the entry chosen by its shortcut (and not by a click)?
#[cfg(target_os = "macos")]
fn pressed_as_key() -> bool {
    use objc2_app_kit::{NSApplication, NSEventModifierFlags as Flags, NSEventType};
    let Some(mtm) = objc2_foundation::MainThreadMarker::new() else { return false };
    let Some(event) = NSApplication::sharedApplication(mtm).currentEvent() else { return false };
    // SAFETY: plain getters of an event AppKit just gave us.
    unsafe {
        event.r#type() == NSEventType::KeyDown
            && event.modifierFlags().intersects(Flags::NSEventModifierFlagCommand | Flags::NSEventModifierFlagControl | Flags::NSEventModifierFlagOption | Flags::NSEventModifierFlagFunction)
    }
}

#[cfg(windows)]
fn pressed_as_key() -> bool {
    false
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn app1_the_system_menu_catches_chords_but_no_plain_or_clipboard_keys() {
        for s in ["Ctrl+N", "Ctrl+Shift+S", "Ctrl+,", "Ctrl++", "Ctrl+-", "Ctrl+0", "Ctrl+/", "Ctrl+Enter", "Ctrl+Shift+[", "Ctrl+Shift+PageUp", "Ctrl+Tab", "F1", "Shift+F3", "Alt+M", "Alt+X"] {
            assert!(accelerator(s).is_some(), "{s}");
        }
        for s in ["", "Esc", "Tab", "Shift+Tab", "Del", "Ctrl+C", "Ctrl+X", "Ctrl+V", "Ctrl+Shift+V"] {
            assert!(accelerator(s).is_none(), "{s}");
        }
    }
}
