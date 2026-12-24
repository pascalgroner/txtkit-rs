//! Colour themes. Two built-in themes (light, dark) and user themes: TOML files in the
//! `themes` folder next to the settings file. A user theme names a `base` ("light" or
//! "dark") and overrides any colours; missing colours come from the base.
//!
//! ```toml
//! name = "Solar"
//! base = "dark"
//! background = "#002b36"
//! text = "#93a1a1"
//! [syntax]
//! keyword = "#859900"
//! ```

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

use super::highlight::Cat;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// Parse `#rrggbb` or `rrggbb`.
    pub fn parse(s: &str) -> Option<Rgb> {
        let h = s.trim().trim_start_matches('#');
        if h.len() != 6 || !h.is_ascii() {
            return None;
        }
        let v = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
        Some(Rgb(v(0)?, v(2)?, v(4)?))
    }

    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: String,
    pub dark: bool,
    /// Editor background.
    pub background: Rgb,
    pub text: Rgb,
    /// Menu, status bar and panels.
    pub panel: Rgb,
    /// Tab strip behind the tabs.
    pub tab_strip: Rgb,
    pub selection: Rgb,
    /// Search matches.
    pub found: Rgb,
    pub accent: Rgb,
    /// Syntax colours, indexed by `Cat::index()`; `Plain` is unused (text colour).
    pub syntax: [Rgb; 15],
}

impl Theme {
    pub fn light() -> Theme {
        let c = |r, g, b| Rgb(r, g, b);
        Theme {
            name: "Light".into(),
            dark: false,
            background: c(255, 255, 255),
            text: c(28, 28, 28),
            panel: c(249, 249, 249),
            tab_strip: c(238, 238, 238),
            selection: c(173, 214, 255),
            found: c(255, 235, 130),
            accent: c(0, 103, 192),
            syntax: [c(28, 28, 28), c(0, 128, 0), c(163, 21, 21), c(9, 134, 88), c(0, 0, 255), c(38, 127, 153), c(121, 94, 38), c(0, 112, 193), c(90, 90, 90), c(128, 0, 0), c(0, 0, 190), c(175, 0, 219), c(6, 69, 173), c(205, 20, 20), c(176, 96, 0)],
        }
    }

    pub fn dark() -> Theme {
        let c = |r, g, b| Rgb(r, g, b);
        Theme {
            name: "Dark".into(),
            dark: true,
            background: c(30, 30, 30),
            text: c(220, 220, 220),
            panel: c(43, 43, 43),
            tab_strip: c(32, 32, 32),
            selection: c(38, 79, 120),
            found: c(120, 100, 0),
            accent: c(96, 165, 250),
            syntax: [c(220, 220, 220), c(106, 153, 85), c(206, 145, 120), c(181, 206, 168), c(86, 156, 214), c(78, 201, 176), c(220, 220, 170), c(79, 193, 255), c(180, 180, 180), c(86, 156, 214), c(86, 156, 214), c(197, 134, 192), c(96, 165, 250), c(244, 90, 90), c(224, 175, 60)],
        }
    }

    pub fn builtin(dark: bool) -> Theme {
        if dark { Theme::dark() } else { Theme::light() }
    }

    pub fn color(&self, cat: Cat) -> Option<Rgb> {
        if cat == Cat::Plain { None } else { Some(self.syntax[cat.index()]) }
    }

    /// Parse a user theme file. Problems in single colours are returned as warnings and
    /// the base colour is kept; only an unreadable file is an error.
    pub fn from_toml(text: &str, fallback_name: &str) -> Result<(Theme, Vec<String>), String> {
        let f: File = toml::from_str(text).map_err(|e| e.message().to_string())?;
        let mut warns = Vec::new();
        let dark = match f.base.as_deref().map(str::to_lowercase).as_deref() {
            None | Some("light") => false,
            Some("dark") => true,
            Some(other) => {
                warns.push(format!("unknown base \"{other}\" (use light or dark)"));
                false
            }
        };
        let mut t = Theme::builtin(dark);
        t.name = f.name.unwrap_or_else(|| fallback_name.to_owned());
        set(&mut warns, &mut t.background, &f.background, "background");
        set(&mut warns, &mut t.text, &f.text, "text");
        set(&mut warns, &mut t.panel, &f.panel, "panel");
        set(&mut warns, &mut t.tab_strip, &f.tab_strip, "tab_strip");
        set(&mut warns, &mut t.selection, &f.selection, "selection");
        set(&mut warns, &mut t.found, &f.found, "found");
        set(&mut warns, &mut t.accent, &f.accent, "accent");
        for (k, v) in &f.syntax {
            match Cat::ALL.iter().find(|c| c.key() == k && **c != Cat::Plain) {
                Some(cat) => set(&mut warns, &mut t.syntax[cat.index()], &Some(v.clone()), k),
                None => warns.push(format!("syntax.{k}: unknown category")),
            }
        }
        Ok((t, warns))
    }
}

fn set(warns: &mut Vec<String>, slot: &mut Rgb, v: &Option<String>, key: &str) {
    if let Some(v) = v {
        match Rgb::parse(v) {
            Some(c) => *slot = c,
            None => warns.push(format!("{key}: \"{v}\" is not a #rrggbb colour")),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct File {
    name: Option<String>,
    base: Option<String>,
    background: Option<String>,
    text: Option<String>,
    panel: Option<String>,
    tab_strip: Option<String>,
    selection: Option<String>,
    found: Option<String>,
    accent: Option<String>,
    syntax: BTreeMap<String, String>,
}

/// User themes found in `dir` (`*.toml`), sorted by name, plus warnings about bad files.
pub fn load_user_themes(dir: &Path) -> (Vec<Theme>, Vec<String>) {
    let mut out = Vec::new();
    let mut warns = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return (out, warns) };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| !x.eq_ignore_ascii_case("toml")) {
            continue;
        }
        let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| Theme::from_toml(&t, &stem)) {
            Ok((t, w)) => {
                warns.extend(w.into_iter().map(|w| format!("{stem}.toml: {w}")));
                out.push(t);
            }
            Err(e) => warns.push(format!("{stem}.toml: {e}")),
        }
    }
    out.sort_by_key(|t| t.name.to_lowercase());
    (out, warns)
}

/// Create the themes folder with an example the user can copy, if it does not exist yet.
pub fn ensure_example(dir: &Path) {
    if dir.exists() {
        return;
    }
    if std::fs::create_dir_all(dir).is_ok() {
        let example = "# Copy this file, rename it and edit. Colours are #rrggbb.\n# name = \"My theme\"\nbase = \"dark\"   # light or dark: colours you leave out come from it\n# background = \"#1e1e1e\"\n# text = \"#dcdcdc\"\n# panel = \"#2b2b2b\"\n# tab_strip = \"#202020\"\n# selection = \"#264f78\"\n# found = \"#786400\"\n# accent = \"#60a5fa\"\n#\n# [syntax]\n# comment = \"#6a9955\"\n# string = \"#ce9178\"\n# number = \"#b5cea8\"\n# keyword = \"#569cd6\"\n# type = \"#4ec9b0\"\n# function = \"#dcdcaa\"\n# constant = \"#4fc1ff\"\n# operator = \"#b4b4b4\"\n# tag = \"#569cd6\"\n# heading = \"#569cd6\"\n# emphasis = \"#c586c0\"\n# link = \"#60a5fa\"\n# error = \"#f45a5a\"\n# warn = \"#e0af3c\"\n";
        let _ = std::fs::write(dir.join("example.toml.txt"), example);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_parse_and_hex_round_trip() {
        assert_eq!(Rgb::parse("#1E90ff"), Some(Rgb(30, 144, 255)));
        assert_eq!(Rgb::parse("1e90ff").unwrap().hex(), "#1e90ff");
        assert_eq!(Rgb::parse("#12345"), None);
        assert_eq!(Rgb::parse("#gggggg"), None);
        assert_eq!(Rgb::parse("#ééé"), None);
    }

    #[test]
    fn user_theme_overrides_and_keeps_base() {
        let (t, w) = Theme::from_toml("name = \"Solar\"\nbase = \"dark\"\nbackground = \"#002b36\"\n[syntax]\nkeyword = \"#859900\"\n", "x").unwrap();
        assert!(w.is_empty());
        assert!(t.dark);
        assert_eq!(t.name, "Solar");
        assert_eq!(t.background, Rgb(0, 43, 54));
        assert_eq!(t.text, Theme::dark().text);
        assert_eq!(t.color(Cat::Keyword), Some(Rgb(0x85, 0x99, 0x00)));
        assert_eq!(t.color(Cat::Comment), Theme::dark().color(Cat::Comment));
        assert_eq!(t.color(Cat::Plain), None);
    }

    #[test]
    fn bad_colours_warn_and_keep_defaults() {
        let (t, w) = Theme::from_toml("text = \"red\"\nbase = \"blue\"\n[syntax]\nfoo = \"#000000\"\n", "file").unwrap();
        assert_eq!(w.len(), 3);
        assert_eq!(t.text, Theme::light().text);
        assert_eq!(t.name, "file");
    }

    #[test]
    fn broken_toml_is_an_error_and_folder_loading_skips_it() {
        assert!(Theme::from_toml("= nonsense [", "x").is_err());
        let d = std::env::temp_dir().join(format!("txtkit_themes_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("b.toml"), "name = \"Beta\"\n").unwrap();
        std::fs::write(d.join("a.toml"), "name = \"alpha\"\nbase = \"dark\"\n").unwrap();
        std::fs::write(d.join("bad.toml"), "[[[").unwrap();
        std::fs::write(d.join("note.txt"), "ignored").unwrap();
        let (themes, warns) = load_user_themes(&d);
        assert_eq!(themes.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["alpha", "Beta"]);
        assert_eq!(warns.len(), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
