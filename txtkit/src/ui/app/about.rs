//! File > About: name, description, version, developer, documentation, "Open Help" and the
//! "Check new Version" button.

use super::*;

pub const NAME: &str = "txtkit";
pub const DESCRIPTION: &str = "Text and data file editor written in Rust";
pub const AUTHOR: &str = "Pascal Groner";
pub const FEEDBACK: &str = "https://github.com/pascalgroner/txtkit-rs/issues";
pub const SUPPORT: &str = "Claude Code";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct About {
    check: Option<mpsc::Receiver<Result<crate::core::update::Reply, String>>>,
    /// Text and whether it is good news / an error, shown under the button.
    status: Option<(String, bool)>,
    /// Download page of a newer version.
    link: Option<String>,
}

impl App {
    pub(super) fn open_about(&mut self) {
        self.about = Some(About { check: None, status: None, link: None });
    }

    pub(super) fn about_window(&mut self, ctx: &egui::Context) {
        let Some(mut ab) = self.about.take() else { return };
        if let Some(rx) = &ab.check {
            match rx.try_recv() {
                Ok(Ok(r)) => {
                    ab.check = None;
                    if crate::core::update::is_newer(&r.version, VERSION) {
                        let notes = if r.notes.is_empty() { String::new() } else { format!(" - {}", r.notes) };
                        ab.status = Some((format!("Version {} is available{notes}", r.version), true));
                        ab.link = Some(r.url).filter(|u| u.starts_with("https://"));
                    } else {
                        ab.status = Some((format!("You have the latest version ({VERSION})"), true));
                    }
                }
                Ok(Err(e)) => {
                    ab.check = None;
                    ab.status = Some((e, false));
                }
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(200)),
                Err(mpsc::TryRecvError::Disconnected) => ab.check = None,
            }
        }
        let esc = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let mut open = true;
        let mut open_help = false;
        egui::Window::new(format!("About {NAME}")).open(&mut open).collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
            ui.heading(NAME);
            ui.add_space(6.0);
            egui::Grid::new("about_grid").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                ui.label("Description");
                ui.label(DESCRIPTION);
                ui.end_row();
                ui.label("Product Version");
                ui.label(VERSION);
                ui.end_row();
                ui.label("Author");
                ui.label(AUTHOR);
                ui.end_row();
                ui.label("Supported by");
                ui.label(SUPPORT);
                ui.end_row();
                ui.label("Feedback");
                if ui.link("Report a problem on GitHub").on_hover_text(FEEDBACK).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(FEEDBACK));
                }
                ui.end_row();
                ui.label("Documentation");
                if ui.link("User manual on GitHub").on_hover_text(crate::core::help::ONLINE).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(crate::core::help::ONLINE));
                }
                ui.end_row();
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(ab.check.is_none(), egui::Button::new("Check new Version")).clicked() {
                    let url = self.settings.update_url.trim().to_owned();
                    if url.is_empty() {
                        ab.status = Some(("No update address is set yet (setting update_url in txtkit.toml)".into(), false));
                    } else {
                        let (tx, rx) = mpsc::channel();
                        let ctx2 = ctx.clone();
                        std::thread::spawn(move || {
                            let r = crate::core::update::fetch(&url).and_then(|t| crate::core::update::parse_reply(&t));
                            let _ = tx.send(r);
                            ctx2.request_repaint();
                        });
                        ab.check = Some(rx);
                        ab.status = None;
                        ab.link = None;
                    }
                }
                if ui.button("Open Help").clicked() {
                    open_help = true;
                }
                if ab.check.is_some() {
                    ui.spinner();
                    ui.label("Checking…");
                }
            });
            if let Some((text, ok)) = &ab.status {
                let color = if *ok { ui.visuals().text_color() } else { ui.visuals().warn_fg_color };
                ui.colored_label(color, text);
            }
            if let Some(url) = ab.link.clone() {
                if ui.link("Open the download page").on_hover_text(&url).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                }
            }
        });
        if open_help {
            self.open_help(crate::core::help::HelpContext::Editor);
        } else if open && !esc {
            self.about = Some(ab);
        }
    }
}
