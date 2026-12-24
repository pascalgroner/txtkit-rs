//! Settings > System: switch the operating system integration on and off (see `crate::integration`).

use crate::integration::{self, Item};
use eframe::egui;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// Search words that show the page.
pub const WORDS: &[&str] = &["system integration", "path", "right-click context menu", "open with", "file types association", "terminal command", "application menu"];

/// The page's cached state: read once when shown and again after each change.
#[derive(Default)]
pub struct SystemPage {
    states: Vec<(Item, bool)>,
    running: Option<Receiver<std::io::Result<()>>>,
    error: Option<String>,
}

fn items() -> Vec<Item> {
    if cfg!(windows) {
        let fixed = [Item::Path, Item::ContextMenu, Item::OpenWith];
        fixed.into_iter().chain(integration::DIRECT_TYPES.iter().map(|e| Item::FileType(e))).collect()
    } else if cfg!(target_os = "macos") {
        vec![Item::Terminal]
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
        self.states = items().into_iter().map(|i| (i.clone(), integration::is_on(&i))).collect();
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
        self.error = None;
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        if let Some(rx) = &self.running {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                result => {
                    self.error = result.ok().and_then(Result::err).map(|e| e.to_string());
                    if let Some(e) = &self.error {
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
        ui.add_enabled_ui(self.running.is_none(), |ui| {
            for (item, on) in self.states.iter().filter(|(i, _)| !matches!(i, Item::FileType(_))) {
                let mut v = *on;
                if ui.checkbox(&mut v, label(item)).changed() {
                    wanted = Some((item.clone(), v));
                }
            }
            if cfg!(windows) {
                ui.add_space(4.0);
                ui.label("Open these files with txtkit (double-click):");
                ui.horizontal_wrapped(|ui| {
                    for (item, on) in self.states.iter().filter(|(i, _)| matches!(i, Item::FileType(_))) {
                        let mut v = *on;
                        if ui.checkbox(&mut v, label(item)).changed() {
                            wanted = Some((item.clone(), v));
                        }
                    }
                });
            }
        });
        let note = if cfg!(windows) {
            "On Windows 11 the right-click entry is under \"Show more options\". A default app you chose in Windows stays."
        } else if cfg!(target_os = "macos") {
            "Finder already lists txtkit under \"Open With\". To make it the default: Get Info on a file, \"Open with\", \"Change All\"."
        } else {
            "Choose txtkit as the default application in your file manager."
        };
        ui.add_space(4.0);
        ui.label(egui::RichText::new(note).weak().small());
        if let Some(e) = &self.error {
            ui.label(egui::RichText::new(e).small().color(ui.visuals().error_fg_color));
        }
        if let Some((item, on)) = wanted {
            self.start(ui.ctx(), item, on);
        }
    }
}
