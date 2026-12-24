//! The shared look of the menu and the action bar of a file type panel (JSON, YAML, XML, SQL, CSV), see
//! `docs/UI-STANDARD.md`: the menu has a few direct entries and submenus by task, the bar only the main commands.
//! Every command stays in the menu and in the command palette.

use super::*;

/// A submenu title (empty: the entries stand directly in the menu) and its commands.
pub type Group<C> = (&'static str, &'static [C]);

/// The most buttons a bar shows: the 3 to 5 commands that help most.
#[cfg(test)]
pub(super) const BAR_LIMIT: usize = 5;


/// The menu text and the bar text of a command.
pub fn texts<C: PartialEq + Copy>(table: &[(C, &'static str, &'static str)], c: C) -> (&'static str, &'static str) {
    table.iter().find(|t| t.0 == c).map_or(("", ""), |t| (t.1, t.2))
}

fn entry<C: PartialEq + Copy>(ui: &mut egui::Ui, table: &[(C, &'static str, &'static str)], enabled: &dyn Fn(C) -> bool, c: C, chosen: &mut Option<C>) {
    if ui.add_enabled(enabled(c), mi(texts(table, c).0, "")).clicked() {
        *chosen = Some(c);
    }
}

/// Draw the menu: the direct entries, a line, then one submenu per group. The command that was clicked.
pub fn grouped_menu<C: PartialEq + Copy>(ui: &mut egui::Ui, table: &[(C, &'static str, &'static str)], groups: &[Group<C>], enabled: &dyn Fn(C) -> bool) -> Option<C> {
    ui.set_min_width(260.0);
    let mut chosen = None;
    let mut any_direct = false;
    for (title, items) in groups {
        if title.is_empty() {
            for c in *items {
                entry(ui, table, enabled, *c, &mut chosen);
                any_direct = true;
            }
        }
    }
    if any_direct && groups.iter().any(|g| !g.0.is_empty()) {
        ui.separator();
    }
    for (title, items) in groups {
        if !title.is_empty() {
            super::submenu(ui, *title, |ui| {
                // As wide as its longest entry: a submenu that finds no room to the right is moved left over its
                // menu, it must not shrink and wrap its texts.
                let font = egui::TextStyle::Button.resolve(ui.style());
                let color = ui.visuals().text_color();
                let longest = items.iter().map(|c| ui.fonts(|f| f.layout_no_wrap(texts(table, *c).0.to_owned(), font.clone(), color).size().x)).fold(0.0_f32, f32::max);
                ui.set_min_width((longest + 56.0).max(250.0));
                for c in *items {
                    entry(ui, table, enabled, *c, &mut chosen);
                }
            });
        }
    }
    chosen
}

/// Draw the bar buttons, a line between the groups; greyed by the same rule as the menu. The command that was clicked.
pub fn bar_groups<C: PartialEq + Copy>(ui: &mut egui::Ui, table: &[(C, &'static str, &'static str)], groups: &[&[C]], enabled: &dyn Fn(C) -> bool) -> Option<C> {
    let mut chosen = None;
    for (i, group) in groups.iter().enumerate() {
        if i > 0 {
            ui.separator();
        }
        for c in *group {
            let (label, short) = texts(table, *c);
            if ui.add_enabled_ui(enabled(*c), |ui| super::markdown::bar_button(ui, short, label)).inner {
                chosen = Some(*c);
            }
        }
    }
    chosen
}
