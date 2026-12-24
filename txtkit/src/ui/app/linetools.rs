//! Line tools for any file: split, join, keep or delete lines by a text, count lines, and a report
//! of unusual characters (see `crate::core::linetools`). They work on the selected lines, else on
//! all lines; the reports open in a new tab.

use super::*;
use crate::core::linetools;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Split,
    Join,
    Keep,
    Delete,
    Count,
    Unusual,
}

pub const LINE_COMMANDS: &[(Line, &str)] = &[
    (Line::Split, "Split Lines at a Text\u{2026}"),
    (Line::Join, "Join Lines with a Text\u{2026}"),
    (Line::Keep, "Keep Lines That Contain\u{2026}"),
    (Line::Delete, "Delete Lines That Contain\u{2026}"),
    (Line::Count, "Count How Often Each Line Occurs (New Tab)"),
    (Line::Unusual, "Report Unusual Characters (New Tab)"),
];

/// The question of a command that needs a text.
pub(super) struct State {
    cmd: Line,
    text: String,
    /// Split, join: leave out empty pieces or lines. Keep, delete: ignore case.
    flag: bool,
    /// Keep, delete: the text is a regular expression.
    regex: bool,
    error: Option<String>,
    fresh: bool,
}

impl State {
    fn run(&self, lines: &[String]) -> Result<Vec<String>, String> {
        match self.cmd {
            Line::Split => linetools::split(lines, &self.text, self.flag),
            Line::Join => Ok(linetools::join(lines, &self.text, self.flag)),
            Line::Keep | Line::Delete => linetools::filter(lines, &self.text, self.flag, self.regex, self.cmd == Line::Keep),
            Line::Count | Line::Unusual => Err("Nothing to ask".into()),
        }
    }
}

impl App {
    pub(super) fn line_action(&mut self, cmd: Line, ctx: &egui::Context) {
        ctx.request_repaint();
        if matches!(cmd, Line::Count | Line::Unusual) {
            let Some((_, _, lines)) = self.tool_lines() else { return };
            match cmd {
                Line::Count => {
                    let (out, different) = linetools::count(&lines);
                    self.open_result(&out.join("\n"), "Plain Text");
                    self.say(format!("{different} different lines in {}", lines.len()));
                }
                _ => match linetools::unusual(&lines) {
                    Some(report) => {
                        self.open_result(&report.join("\n"), "Plain Text");
                        self.say(report[0].clone());
                    }
                    None => self.say("The text holds only printable ASCII characters and tabs"),
                },
            }
            return;
        }
        if self.preview_mode(ctx) == "preview" {
            return self.say(crate::ui::keys("Switch to the source to edit (Ctrl+Shift+U)"));
        }
        let text = if cmd == Line::Join { ", ".to_owned() } else { String::new() };
        let flag = matches!(cmd, Line::Keep | Line::Delete);
        self.dialog = Some(Dialog::Line(Box::new(State { cmd, text, flag, regex: false, error: None, fresh: true })));
    }

    pub(super) fn line_dialog(&mut self, ctx: &egui::Context, mut st: Box<State>) {
        let (mut ok, mut cancel) = (false, false);
        let title = LINE_COMMANDS.iter().find(|c| c.0 == st.cmd).map_or("", |c| c.1).trim_end_matches('\u{2026}');
        egui::Window::new(title).collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(content_center(ctx)).constrain_to(content_area(ctx)).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(match st.cmd {
                    Line::Split => "Split at:",
                    Line::Join => "Separator:",
                    _ => "Text:",
                });
                let r = ui.add(egui::TextEdit::singleline(&mut st.text).desired_width(280.0));
                if st.fresh {
                    r.request_focus();
                }
            });
            match st.cmd {
                Line::Split => ui.checkbox(&mut st.flag, "Leave out empty pieces"),
                Line::Join => ui.checkbox(&mut st.flag, "Skip empty lines"),
                _ => {
                    ui.checkbox(&mut st.regex, "Regular expression");
                    ui.checkbox(&mut st.flag, "Ignore case")
                }
            };
            if let Some(e) = &st.error {
                ui.colored_label(egui::Color32::from_rgb(220, 90, 90), e);
            }
            ui.horizontal(|ui| {
                ok = ui.button("OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter));
                cancel = ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
            });
        });
        st.fresh = false;
        if ok {
            let Some((l1, l2, lines)) = self.tool_lines() else { return };
            match st.run(&lines) {
                Ok(new) => {
                    self.put_lines(l1, l2, Ok(new));
                    if let Some(t) = self.tabs.get_mut(self.active) {
                        t.view.want_focus = true;
                    }
                    return;
                }
                Err(why) => st.error = Some(why),
            }
        }
        if cancel {
            if let Some(t) = self.tabs.get_mut(self.active) {
                t.view.want_focus = true;
            }
            return;
        }
        self.dialog = Some(Dialog::Line(st));
    }

    /// The "Split, Filter and Count Lines" submenu.
    pub(super) fn line_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(260.0);
        let mut chosen = None;
        for (cmd, label) in LINE_COMMANDS {
            if ui.add_enabled(self.tools_ok(), mi(label, "")).clicked() {
                chosen = Some(*cmd);
            }
        }
        if let Some(cmd) = chosen {
            ui.close_menu();
            let ctx = ui.ctx().clone();
            self.line_action(cmd, &ctx);
        }
    }
}
