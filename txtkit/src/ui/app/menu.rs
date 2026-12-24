//! One description of the menu bar, drawn two ways: inside the window (Linux, and the tests) or
//! recorded as a tree for the system menu bar of macOS and Windows. The menus are written once,
//! against [`Menu`]; an entry answers `true` when it was chosen.
//!
//! The recording pass runs every submenu, so a menu body must not do anything unless an entry
//! answered `true`.

use super::*;

/// An entry of the recorded tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Item { id: String, label: String, shortcut: String, enabled: bool, checked: Option<bool> },
    Sub { title: String, enabled: bool, entries: Vec<Node> },
    Note(String),
    Separator,
}

/// Collects the tree; `chosen` is the entry the system menu reported, if any.
pub struct Recorder {
    ctx: egui::Context,
    chosen: Option<String>,
    levels: Vec<Vec<Node>>,
    path: Vec<String>,
    enabled: bool,
}

impl Recorder {
    /// Linux draws the menus in the window and records them only in tests.
    #[cfg(any(target_os = "macos", windows, test))]
    pub fn new(ctx: &egui::Context, chosen: Option<String>) -> Self {
        Recorder { ctx: ctx.clone(), chosen, levels: vec![Vec::new()], path: Vec::new(), enabled: true }
    }

    #[cfg(any(target_os = "macos", windows, test))]
    pub fn finish(mut self) -> Vec<Node> {
        self.levels.pop().unwrap_or_default()
    }

    fn push(&mut self, node: Node) {
        if let Some(level) = self.levels.last_mut() {
            level.push(node);
        }
    }

    fn entry(&mut self, label: &str, shortcut: &str, enabled: bool, checked: Option<bool>) -> bool {
        let enabled = enabled && self.enabled;
        // Unique also when a level holds two entries of the same text (two folders of one name).
        let n = self.levels.last().map_or(0, Vec::len);
        let id = format!("{}/{n}:{label}", self.path.join("/"));
        let chosen = enabled && self.chosen.as_deref() == Some(id.as_str());
        self.push(Node::Item { id, label: label.to_owned(), shortcut: shortcut.to_owned(), enabled, checked });
        chosen
    }
}

pub enum Menu<'a> {
    Window(&'a mut egui::Ui),
    System(&'a mut Recorder),
}

impl Menu<'_> {
    pub fn ctx(&self) -> egui::Context {
        match self {
            Menu::Window(ui) => ui.ctx().clone(),
            Menu::System(r) => r.ctx.clone(),
        }
    }

    /// Recorded for the macOS menu bar, where About, Settings and Quit live in the application menu.
    pub fn has_app_menu(&self) -> bool {
        matches!(self, Menu::System(_)) && crate::ui::MAC
    }

    pub fn item_if(&mut self, enabled: bool, label: &str, shortcut: &str) -> bool {
        self.entry_hint(enabled, label, shortcut, "")
    }

    pub fn item(&mut self, label: &str, shortcut: &str) -> bool {
        self.item_if(true, label, shortcut)
    }

    /// An entry with a tooltip (the system menu has none).
    pub fn entry_hint(&mut self, enabled: bool, label: &str, shortcut: &str, hint: &str) -> bool {
        match self {
            Menu::Window(ui) => {
                let mut r = ui.add_enabled(enabled, mi(label, shortcut));
                if !hint.is_empty() {
                    let hint = crate::ui::keys(hint);
                    r = r.on_hover_text(hint.as_ref()).on_disabled_hover_text(hint.as_ref());
                }
                let chosen = r.clicked();
                if chosen {
                    ui.close_menu();
                }
                chosen
            }
            Menu::System(r) => r.entry(label, shortcut, enabled, None),
        }
    }

    /// An entry that leaves the window menu open (zoom steps).
    pub fn step(&mut self, label: &str, shortcut: &str) -> bool {
        match self {
            Menu::Window(ui) => ui.add(mi(label, shortcut)).clicked(),
            Menu::System(r) => r.entry(label, shortcut, true, None),
        }
    }

    /// One of several: the current one is marked.
    pub fn choice(&mut self, label: &str, on: bool) -> bool {
        match self {
            Menu::Window(ui) => {
                let chosen = ui.add(egui::Button::new(label).selected(on)).clicked();
                if chosen {
                    ui.close_menu();
                }
                chosen
            }
            Menu::System(r) => r.entry(label, "", true, Some(on)),
        }
    }

    /// An on/off switch; `true` when it was flipped now.
    pub fn toggle(&mut self, on: &mut bool, label: &str, shortcut: &str) -> bool {
        match self {
            Menu::Window(ui) if shortcut.is_empty() => ui.checkbox(on, label).changed(),
            Menu::Window(ui) => check_item(ui, on, label, shortcut).changed(),
            Menu::System(r) => {
                let chosen = r.entry(label, shortcut, true, Some(*on));
                if chosen {
                    *on = !*on;
                }
                chosen
            }
        }
    }

    pub fn separator(&mut self) {
        match self {
            Menu::Window(ui) => {
                ui.separator();
            }
            Menu::System(r) => r.push(Node::Separator),
        }
    }

    /// A line that explains, not to be chosen.
    pub fn note(&mut self, text: &str) {
        match self {
            Menu::Window(ui) => {
                ui.label(egui::RichText::new(text).weak().small());
            }
            Menu::System(r) => r.push(Node::Note(text.to_owned())),
        }
    }

    pub fn width(&mut self, width: f32) {
        if let Menu::Window(ui) = self {
            ui.set_min_width(width);
        }
    }

    /// As wide as the longest of these texts (window menu only).
    pub fn fit(&mut self, texts: &[&str], least: f32) {
        if let Menu::Window(ui) = self {
            let font = egui::TextStyle::Button.resolve(ui.style());
            let color = ui.visuals().text_color();
            let longest = texts.iter().map(|t| ui.fonts(|f| f.layout_no_wrap((*t).to_owned(), font.clone(), color).size().x)).fold(0.0_f32, f32::max);
            ui.set_min_width((longest + 56.0).max(least));
        }
    }

    pub fn enabled_if(&mut self, enabled: bool, content: impl FnOnce(&mut Menu)) {
        match self {
            Menu::Window(ui) => {
                ui.add_enabled_ui(enabled, |ui| content(&mut Menu::Window(ui)));
            }
            Menu::System(r) => {
                let before = r.enabled;
                r.enabled = before && enabled;
                content(&mut Menu::System(r));
                r.enabled = before;
            }
        }
    }

    pub fn sub(&mut self, title: &str, content: impl FnOnce(&mut Menu)) {
        match self {
            Menu::Window(ui) => {
                submenu(ui, title, |ui| content(&mut Menu::Window(ui)));
            }
            Menu::System(r) => r.sub(title, content),
        }
    }

    /// A menu of the menu bar.
    pub fn top(&mut self, title: &str, content: impl FnOnce(&mut Menu)) {
        match self {
            Menu::Window(ui) => top_menu(ui, title, |ui| content(&mut Menu::Window(ui))),
            Menu::System(r) => r.sub(title, content),
        }
    }
}

impl Recorder {
    fn sub(&mut self, title: &str, content: impl FnOnce(&mut Menu)) {
        self.levels.push(Vec::new());
        self.path.push(title.to_owned());
        content(&mut Menu::System(self));
        self.path.pop();
        let entries = self.levels.pop().unwrap_or_default();
        let enabled = self.enabled;
        self.push(Node::Sub { title: title.to_owned(), enabled, entries });
    }
}
