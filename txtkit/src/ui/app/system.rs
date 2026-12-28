//! Settings > System: switch the operating system integration on and off and choose the file types that open in
//! the program (see `crate::integration`).

use crate::integration::{self, Item};
use eframe::egui;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// Search words that show the page.
pub const WORDS: &[&str] = &["system integration", "path", "right-click context menu", "open with", "file types association", "terminal command", "application menu", "default application", "extensions", "known file types"];

/// The page's cached state: read once when shown and again after each change.
#[derive(Default)]
pub struct SystemPage {
    states: Vec<State>,
    running: Option<Receiver<std::io::Result<()>>>,
    /// Why the file type switches are greyed.
    unavailable: Option<String>,
}

struct State {
    item: Item,
    on: bool,
    /// What the system says about a file type (see `integration::note`).
    note: Option<String>,
}

fn items() -> Vec<Item> {
    let types = integration::DIRECT_TYPES.iter().map(|e| Item::FileType(e));
    if cfg!(windows) {
        [Item::Path, Item::ContextMenu, Item::OpenWith].into_iter().chain(types).collect()
    } else if cfg!(target_os = "macos") {
        [Item::Terminal].into_iter().chain(types).collect()
    } else {
        vec![Item::Terminal, Item::Desktop]
    }
}

fn label(item: &Item) -> String {
    match item {
        Item::Path => "Add to PATH (start \"txtkit\" from a terminal)".into(),
        Item::ContextMenu => "\"Open with txtkit\" in the right-click menu of every file".into(),
        Item::OpenWith => "List txtkit under \"Open with\" for known text and source files".into(),
        Item::FileType(e) => (*e).into(),
        Item::Terminal => "\"txtkit\" command for the terminal (~/.local/bin)".into(),
        Item::Desktop => "Application menu and \"Open With\" entry".into(),
    }
}

impl SystemPage {
    fn refresh(&mut self) {
        self.unavailable = integration::unavailable();
        self.states = items().into_iter().map(|item| State { on: integration::is_on(&item), note: integration::note(&item), item }).collect();
    }

    /// The change runs in the background: Windows may ask for administrator rights first.
    fn start(&mut self, ctx: &egui::Context, item: Item, on: bool) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(integration::change(&item, on));
            ctx.request_repaint();
        });
        self.running = Some(rx);
    }

    /// Returns why a change failed; the caller shows it in the info bar, where it cannot scroll out of sight.
    pub fn show(&mut self, ui: &mut egui::Ui) -> Option<String> {
        let mut failed = None;
        if let Some(rx) = &self.running {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                result => {
                    failed = result.ok().and_then(Result::err).map(|e| e.to_string());
                    if let Some(e) = &failed {
                        crate::applog::warn(&format!("system integration: {e}"));
                    }
                    self.running = None;
                    self.states.clear();
                }
            }
        }
        if self.states.is_empty() {
            self.refresh();
        }
        if integration::all_users() {
            ui.label(egui::RichText::new("Installed for all users: a change asks for administrator rights and applies to everyone.").weak().small());
        }
        let mut wanted = None;
        let is_type = |s: &&State| matches!(s.item, Item::FileType(_));
        ui.add_enabled_ui(self.running.is_none(), |ui| {
            let mut switch = |ui: &mut egui::Ui, state: &State| {
                let mut v = state.on;
                if ui.checkbox(&mut v, label(&state.item)).changed() {
                    wanted = Some((state.item.clone(), v));
                }
            };
            for state in self.states.iter().filter(|s| !is_type(s)) {
                switch(ui, state);
            }
            if self.states.iter().any(|s| is_type(&s)) {
                ui.add_space(4.0);
                ui.label("Open these files with txtkit (double-click):");
                if let Some(why) = &self.unavailable {
                    ui.label(egui::RichText::new(why).color(ui.visuals().warn_fg_color));
                    ui.disable();
                }
                egui::Grid::new("file types").num_columns(2).show(ui, |ui| {
                    for state in self.states.iter().filter(is_type) {
                        switch(ui, state);
                        ui.label(egui::RichText::new(state.note.as_deref().unwrap_or_default()).weak().small());
                        ui.end_row();
                    }
                });
            }
        });
        if cfg!(windows) && ui.button("Open Default Apps").on_hover_text("Windows settings for the file types that open in txtkit").clicked() {
            failed = integration::open_default_apps().err().map(|e| e.to_string());
        }
        let note = if cfg!(windows) {
            "On Windows 11 the right-click entry is under \"Show more options\". An app you chose in Windows stays: change it under Default Apps."
        } else if cfg!(target_os = "macos") {
            "No administrator rights are needed; macOS asks you to confirm a change. Extensions of one type (.yml, .yaml) change together."
        } else {
            "Choose txtkit as the default application in your file manager."
        };
        ui.add_space(4.0);
        ui.label(egui::RichText::new(note).weak().small());
        if cfg!(any(windows, target_os = "macos")) {
            ui.collapsing("Known file types", |ui| {
                ui.label(if cfg!(windows) { "Listed under \"Open with\" (switch above):" } else { "Finder lists txtkit under \"Open With\" for these:" });
                ui.label(egui::RichText::new(integration::KNOWN_TYPES.replace(',', " ")).weak().small());
            });
        }
        if let Some((item, on)) = wanted {
            self.start(ui.ctx(), item, on);
        }
        failed
    }
}
