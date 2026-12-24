//! The help window (F1): contents tree with a search field on the left, the page on the right.
//! F1 opens the start page of the part of the app it is pressed in (see `core::help`).

use super::*;
use crate::core::help::{self, Archive, HelpContext, Target};
use crate::ui::preview::Preview;
use ropey::Rope;

pub struct HelpUi {
    archive: Result<Arc<Archive>, String>,
    page: String,
    back: Vec<String>,
    forward: Vec<String>,
    query: String,
    /// The search field takes the focus at the next frame.
    focus_search: bool,
    text: Rope,
    preview: Preview,
    /// Heading to scroll to once the page is shown.
    anchor: Option<String>,
    /// A link that could not be followed.
    note: Option<String>,
}

impl HelpUi {
    fn load(file: Option<&Path>) -> Result<Arc<Archive>, String> {
        let places = match file {
            Some(f) => vec![f.to_path_buf()],
            None => {
                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                let real = std::fs::canonicalize(&exe).unwrap_or(exe);
                help::candidates(real.parent().unwrap_or(Path::new(".")), "en")
            }
        };
        match places.iter().find(|p| p.is_file()) {
            Some(p) => Archive::load(p).map(Arc::new),
            None => Err(format!("No help file was found. It is looked for in:\n{}", places.iter().map(|p| format!("  {}", p.display())).collect::<Vec<_>>().join("\n"))),
        }
    }

    /// Show page `id`; `remember` puts the current page on the back list.
    fn go(&mut self, id: &str, anchor: Option<String>, remember: bool) {
        let Ok(archive) = self.archive.clone() else { return };
        let Some(md) = archive.page(id) else {
            self.note = Some(format!("The page \"{id}\" is not in the help"));
            return;
        };
        if remember && !self.page.is_empty() && self.page != id {
            self.back.push(std::mem::take(&mut self.page));
            self.forward.clear();
        }
        self.page = id.to_owned();
        self.text = Rope::from_str(&md);
        // A fresh view parses at once, so the jump to the anchor lands on this page's blocks.
        self.preview = Preview::default();
        let from = id.to_owned();
        self.preview.set_image_source(Some(Arc::new(move |url: &str| archive.image(&from, url))));
        self.anchor = anchor;
        self.note = None;
    }

    fn back(&mut self) {
        if let Some(id) = self.back.pop() {
            self.forward.push(std::mem::take(&mut self.page));
            self.go(&id, None, false);
        }
    }

    fn forward(&mut self) {
        if let Some(id) = self.forward.pop() {
            self.back.push(std::mem::take(&mut self.page));
            self.go(&id, None, false);
        }
    }

    #[cfg(test)]
    pub fn page(&self) -> &str {
        &self.page
    }
}

impl App {
    /// The part of the app F1 belongs to: an open dialog first, then the view, then the file type.
    pub(super) fn help_context(&self) -> HelpContext {
        if self.settings_ui.is_some() {
            return HelpContext::Settings;
        }
        if self.shortcuts.is_some() || self.palette.is_some() {
            return HelpContext::Shortcuts;
        }
        match &self.dialog {
            Some(Dialog::Csv(st)) if st.is_conversion() => return HelpContext::Convert,
            Some(Dialog::Csv(_)) => return HelpContext::Csv,
            Some(Dialog::SqlRows { .. }) => return HelpContext::Sql,
            Some(Dialog::Path { .. } | Dialog::JsonCompare { .. }) => {
                return if self.active_is_yaml() {
                    HelpContext::Yaml
                } else if self.active_is_xml() {
                    HelpContext::Xml
                } else if self.active_is_csv() {
                    HelpContext::Csv
                } else {
                    HelpContext::Json
                }
            }
            _ => {}
        }
        if self.find.open || self.grep.open {
            return HelpContext::Find;
        }
        if self.tabs.get(self.active).is_some_and(|t| t.grid.is_some()) {
            return HelpContext::Grid;
        }
        if self.active_is_csv() {
            HelpContext::Csv
        } else if self.active_is_json() || self.active_is_json_lines() {
            HelpContext::Json
        } else if self.active_is_markdown() {
            HelpContext::Markdown
        } else if self.active_is_sql() {
            HelpContext::Sql
        } else if self.active_is_xml() {
            HelpContext::Xml
        } else if self.active_is_yaml() {
            HelpContext::Yaml
        } else {
            HelpContext::Editor
        }
    }

    /// Open the help at the start page of `ctx`; an open help window moves to that page.
    pub(super) fn open_help(&mut self, ctx: HelpContext) {
        let mut h = match self.help.take() {
            Some(h) if h.archive.is_ok() => h,
            _ => HelpUi {
                archive: HelpUi::load(self.help_file.as_deref()),
                page: String::new(),
                back: Vec::new(),
                forward: Vec::new(),
                query: String::new(),
                focus_search: true,
                text: Rope::new(),
                preview: Preview::default(),
                anchor: None,
                note: None,
            },
        };
        if let Some(id) = h.archive.as_ref().ok().and_then(|a| a.topic_for(ctx)) {
            h.query.clear();
            h.go(&id, None, true);
        }
        self.help = Some(h);
    }

    pub(super) fn help_window(&mut self, ctx: &egui::Context) {
        let Some(mut h) = self.help.take() else { return };
        let mut open = true;
        let esc = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if esc && !h.query.is_empty() {
            h.query.clear();
        } else if esc {
            open = false;
        }
        let title = h.archive.as_ref().ok().and_then(|a| a.title(&h.page)).map_or_else(|| "Help".to_owned(), |t| format!("Help: {t}"));
        let style = crate::ui::preview::Style { zoom: self.zoom, syntax: self.view_colors.syntax, background: self.editor_bg };
        let mut clicked: Option<(String, Option<String>)> = None;
        let mut link: Option<String> = None;
        let mut shortcuts = false;
        // A fixed size from the app window: inside a window that grows with its content the page
        // would be laid out wider and taller than shown, and could not scroll.
        let area = content_area(ctx);
        let size = egui::vec2((area.width() - 48.0).clamp(360.0, 1100.0), (area.height() - 40.0).clamp(240.0, 800.0));
        let mut online = false;
        egui::Window::new(title)
            .id(egui::Id::new("help_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(size)
            .pivot(egui::Align2::CENTER_CENTER)
            .fixed_pos(area.center())
            .frame(egui::Frame::window(&ctx.style()).inner_margin(0.0))
            .show(ctx, |ui| {
                ui.set_min_size(size);
                let archive = match &h.archive {
                    Ok(a) => a.clone(),
                    Err(why) => {
                        egui::Frame::none().inner_margin(16.0).show(ui, |ui| {
                            ui.label(why.as_str());
                            ui.add_space(8.0);
                            if ui.link("Open the user manual online").on_hover_text(help::ONLINE).clicked() {
                                online = true;
                            }
                            if ui.button("Keyboard Shortcuts").clicked() {
                                shortcuts = true;
                            }
                        });
                        return;
                    }
                };
                egui::SidePanel::left("help_tree")
                    .resizable(true)
                    .default_width(250.0)
                    .width_range(180.0..=(size.x * 0.5).max(200.0))
                    .frame(egui::Frame::none().fill(ui.visuals().panel_fill).inner_margin(egui::Margin { left: 10.0, right: 8.0, top: 10.0, bottom: 8.0 }))
                    .show_inside(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if ui.add_enabled(!h.back.is_empty(), egui::Button::new("◀").min_size(egui::vec2(26.0, 24.0))).on_hover_text("Back").clicked() {
                                h.back();
                            }
                            if ui.add_enabled(!h.forward.is_empty(), egui::Button::new("▶").min_size(egui::vec2(26.0, 24.0))).on_hover_text("Forward").clicked() {
                                h.forward();
                            }
                            let r = ui.add(egui::TextEdit::singleline(&mut h.query).hint_text("Search help").desired_width(f32::INFINITY).margin(egui::vec2(6.0, 4.0)));
                            if h.focus_search {
                                r.request_focus();
                                h.focus_search = false;
                            }
                        });
                        ui.add_space(6.0);
                        egui::TopBottomPanel::bottom("help_footer").frame(egui::Frame::none().inner_margin(egui::Margin { left: 0.0, right: 0.0, top: 6.0, bottom: 0.0 })).show_inside(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                if ui.small_button("Keyboard Shortcuts").clicked() {
                                    shortcuts = true;
                                }
                                if ui.small_button("Manual online").on_hover_text(help::ONLINE).clicked() {
                                    online = true;
                                }
                            });
                            let v = &archive.meta.version;
                            if !v.is_empty() && v != super::about::VERSION {
                                ui.label(egui::RichText::new(format!("This help is for version {v}")).small().color(ui.visuals().warn_fg_color));
                            }
                        });
                        egui::ScrollArea::vertical().id_salt("help_tree_scroll").auto_shrink([false, false]).show(ui, |ui| {
                            ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                if h.query.trim().is_empty() {
                                    tree(ui, &archive.toc, &h.page, &mut clicked);
                                    return;
                                }
                                let hits = archive.search(&h.query);
                                ui.label(egui::RichText::new(match hits.len() {
                                    0 => "No page contains these words".to_owned(),
                                    1 => "1 page".to_owned(),
                                    n => format!("{n} pages"),
                                }).small().weak());
                                for hit in hits {
                                    let r = ui.add(egui::SelectableLabel::new(hit.id == h.page, egui::RichText::new(&hit.title).strong()));
                                    if r.clicked() {
                                        clicked = Some((hit.id.clone(), None));
                                    }
                                    ui.add(egui::Label::new(egui::RichText::new(&hit.snippet).small().weak()).wrap());
                                    ui.add_space(6.0);
                                }
                            });
                        });
                    });
                egui::CentralPanel::default().frame(egui::Frame::none().fill(style.background)).show_inside(ui, |ui| {
                    if let Some(note) = &h.note {
                        egui::Frame::none().inner_margin(egui::Margin::symmetric(16.0, 6.0)).show(ui, |ui| {
                            ui.colored_label(ui.visuals().warn_fg_color, note.as_str());
                        });
                    }
                    h.preview.update(ui.ctx(), &h.text, 0, None);
                    if let Some(anchor) = h.anchor.take() {
                        let found = crate::core::mdrender::parse(&h.text.to_string()).into_iter().find(|b| matches!(b.kind, crate::core::mdrender::Kind::Heading(_)) && crate::core::mdrender::slug(&b.plain()) == anchor);
                        if let Some(b) = found {
                            h.preview.scroll_to_line(b.line);
                        }
                    }
                    let out = ui.push_id(("help_page", &h.page), |ui| h.preview.show(ui, &style)).inner;
                    link = out.link;
                });
            });
        if online {
            ctx.open_url(egui::OpenUrl::new_tab(help::ONLINE));
        }
        if let Some((id, anchor)) = clicked {
            h.go(&id, anchor, true);
        }
        if let (Some(url), Ok(archive)) = (link, h.archive.clone()) {
            match archive.resolve(&h.page, &url) {
                Target::Page { id, anchor } if id == h.page => h.go(&id, anchor, false),
                Target::Page { id, anchor } => h.go(&id, anchor, true),
                Target::Web(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
                Target::Missing(what) => h.note = Some(format!("This link leads nowhere in the help: {what}")),
            }
        }
        if shortcuts {
            self.open_shortcuts();
            open = false;
        }
        if open {
            self.help = Some(h);
        }
    }
}

/// The contents tree; pages with children can be folded.
fn tree(ui: &mut egui::Ui, nodes: &[help::Node], current: &str, clicked: &mut Option<(String, Option<String>)>) {
    for n in nodes {
        let label = if n.fallback { format!("{} (English)", n.title) } else { n.title.clone() };
        let text = |strong: bool| if strong { egui::RichText::new(&label).strong() } else { egui::RichText::new(&label) };
        if n.children.is_empty() {
            if ui.add(egui::SelectableLabel::new(n.id == current, text(false))).clicked() {
                *clicked = Some((n.id.clone(), None));
            }
            continue;
        }
        let id = ui.make_persistent_id(("help_node", &n.id));
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, true)
            .show_header(ui, |ui| {
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                    if ui.add(egui::SelectableLabel::new(n.id == current, text(true))).clicked() {
                        *clicked = Some((n.id.clone(), None));
                    }
                });
            })
            .body(|ui| {
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| tree(ui, &n.children, current, clicked));
            });
    }
}
