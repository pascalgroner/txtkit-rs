//! UI layer: the virtualized text view and the application windows.
//! Only the visible lines are laid out, so a 100 MB file scrolls at constant cost.

pub mod zoom;
#[cfg(feature = "gui")]
pub mod app;
#[cfg(feature = "gui")]
pub mod editor_view;
#[cfg(feature = "gui")]
pub mod find_panel;
#[cfg(all(feature = "gui", target_os = "macos"))]
mod macos_open;
#[cfg(all(feature = "gui", target_os = "macos"))]
mod macos_quit;
#[cfg(any(target_os = "macos", windows))]
mod native_menu;
pub mod preview;
#[cfg(feature = "gui")]
pub mod viewer;

/// True on macOS, where the keymap differs (see SPECIFICATION.md, keymap).
pub const MAC: bool = cfg!(target_os = "macos");

/// [`keys`] with the modifiers written out, as the system menu reads them.
#[cfg(any(target_os = "macos", windows))]
pub fn keys_plain(text: &str) -> String {
    if MAC {
        mac_keys(text)
    } else {
        text.to_owned()
    }
}

/// The signs [`keys`] writes for Control, Option, Shift and Command.
pub const MODIFIER_SIGNS: [char; 4] = ['\u{2303}', '\u{2325}', '\u{21E7}', '\u{2318}'];

/// The leading modifier signs of a shortcut, and the key after them.
pub fn split_chord(shortcut: &str) -> (&str, &str) {
    shortcut.split_at(shortcut.find(|c| !MODIFIER_SIGNS.contains(&c)).unwrap_or(shortcut.len()))
}

/// A key name as menus show it: macOS menus draw the named keys as signs.
pub fn menu_key(key: &str) -> &str {
    if !MAC || !SYMBOLS.load(std::sync::atomic::Ordering::Relaxed) {
        return key;
    }
    match key {
        "Tab" => "\u{21E5}",
        "Enter" => "\u{21A9}",
        "Esc" => "\u{238B}",
        "Del" => "\u{2326}",
        "Backspace" => "\u{232B}",
        "Up" => "\u{2191}",
        "Down" => "\u{2193}",
        _ => key,
    }
}

static SYMBOLS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Show modifier keys as symbols; only once a font with these signs is loaded.
pub fn set_key_symbols(on: bool) {
    SYMBOLS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// A shortcut text as this system shows it (texts are written in the Windows / Linux form).
pub fn keys(text: &str) -> std::borrow::Cow<'_, str> {
    let symbols = SYMBOLS.load(std::sync::atomic::Ordering::Relaxed);
    // Windows and Linux write the key names out, as their menus do.
    match (MAC, symbols) {
        (false, _) => text.into(),
        (true, false) => mac_keys(text).into(),
        (true, true) => symbolize(&mac_keys(text)).into(),
    }
}

/// Every macOS chord such as `Cmd+Shift+S` with its modifiers as signs, in the order of the
/// system: Control, Option, Shift, Command.
fn symbolize(text: &str) -> String {
    let modifiers = [("Control+", 0, '\u{2303}'), ("Option+", 1, '\u{2325}'), ("Shift+", 2, '\u{21E7}'), ("Cmd+", 3, '\u{2318}')];
    let mut out = String::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let mut chord = Vec::new();
        while let Some(&(name, rank, sign)) = modifiers.iter().find(|m| rest.starts_with(m.0)) {
            chord.push((rank, sign));
            rest = &rest[name.len()..];
        }
        if chord.is_empty() {
            out.push(first);
            rest = &rest[first.len_utf8()..];
        } else {
            chord.sort_unstable();
            out.extend(chord.iter().map(|c| c.1));
        }
    }
    out
}

/// The macOS form. `Ctrl` is the Cmd key and `Control` the real Ctrl key; Option types characters,
/// so Alt+letter commands use Control there. Cmd+H, Cmd+Q and Cmd+Tab belong to the system.
fn mac_keys(text: &str) -> String {
    let mut s = text.replace("Ctrl+Shift+Tab", "Control+Shift+Tab").replace("Ctrl+Tab", "Control+Tab").replace("Ctrl+", "Cmd+");
    for (from, to) in [
        ("Cmd+Alt+F", "Cmd+Alt+Shift+F"),
        ("Cmd+H", "Cmd+Alt+F"),
        ("Cmd+Y", "Cmd+Shift+Z"),
        ("Cmd+G", "Cmd+L"),
        ("Cmd+Shift+Up", "Alt+Up"),
        ("Cmd+Shift+Down", "Alt+Down"),
        ("Alt+M", "Control+M"),
        ("Alt+J", "Control+J"),
        ("Alt+Q", "Control+Q"),
        ("Alt+X", "Control+X"),
        ("Alt+C", "Control+C"),
        ("Alt+Z", "Control+Z"),
        ("Alt+Shift+arrows", "Control+Alt+Shift+arrows"),
    ] {
        s = s.replace(from, to);
    }
    for n in '1'..='9' {
        s = s.replace(&format!("Alt+{n}"), &format!("Control+{n}"));
    }
    s.replace("Alt+", "Option+")
}

#[cfg(test)]
mod tests {
    #[test]
    fn modifier_symbols() {
        for (from, to) in [("Save (Cmd+S)", "Save (\u{2318}S)"), ("Cmd+Option+Shift+F", "\u{2325}\u{21E7}\u{2318}F"), ("Control+Tab", "\u{2303}Tab"), ("Cmd++", "\u{2318}+")] {
            assert_eq!(super::symbolize(from), to);
        }
    }

    #[test]
    fn app11_a_menu_shortcut_is_split_into_signs_and_key() {
        assert_eq!(super::split_chord("\u{21E7}\u{2318}Z"), ("\u{21E7}\u{2318}", "Z"));
        assert_eq!(super::split_chord("\u{2303}Tab"), ("\u{2303}", "Tab"));
        assert_eq!(super::split_chord("Ctrl+Shift+S"), ("", "Ctrl+Shift+S"), "Windows and Linux: one text");
    }

    #[test]
    fn mac_shortcut_texts() {
        for (from, to) in [
            ("Save (Ctrl+S)", "Save (Cmd+S)"),
            ("Ctrl+Tab", "Control+Tab"),
            ("Ctrl+H", "Cmd+Option+F"),
            ("Ctrl+Alt+F", "Cmd+Option+Shift+F"),
            ("Ctrl+Y", "Cmd+Shift+Z"),
            ("Ctrl+G", "Cmd+L"),
            ("Ctrl+Shift+G", "Cmd+Shift+G"),
            ("Ctrl+Shift+Up", "Option+Up"),
            ("Alt+M", "Control+M"),
            ("Ctrl++", "Cmd++"),
            ("Alt+2", "Control+2"),
            ("Alt+9", "Control+9"),
            ("Alt+drag or Alt+Shift+arrows", "Option+drag or Control+Option+Shift+arrows"),
        ] {
            assert_eq!(super::mac_keys(from), to);
            assert_eq!(super::mac_keys(to), to, "converting twice changes nothing");
        }
    }
}
