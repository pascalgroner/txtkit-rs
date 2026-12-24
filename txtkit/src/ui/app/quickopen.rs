//! Quick Open (Ctrl+P): recent files, favourite and recent folders, and a search by file name or
//! by text in the files, in one folder or with its subfolders. The search runs in the background,
//! shows what it is doing and can be stopped. The system's Open dialog stays on Ctrl+O.

use super::*;
use crate::core::filesearch::{check_paths, Hit, Query, Search, MAX_FILES};
use crate::core::settings::{push_recent, MAX_FAVORITES, MAX_RECENT};

/// Results shown at most (the search keeps more).
const SHOWN: usize = 300;
/// Pause after typing before a search starts.
const DEBOUNCE: Duration = Duration::from_millis(150);
#[cfg(test)]
pub(super) const DEBOUNCE_FOR_TESTS: Duration = DEBOUNCE;

/// A moment long enough ago to search at once. (The clock may be younger than the pause right
/// after the computer started; then the search simply waits for it.)
fn past() -> Instant {
    let now = Instant::now();
    now.checked_sub(DEBOUNCE).unwrap_or(now)
}

pub struct QuickOpen {
    pub(super) query: String,
    folder: PathBuf,
    pub(super) subfolders: bool,
    pub(super) contents: bool,
    pub(super) search: Option<Search>,
    pub(super) hits: Vec<Hit>,
    sel: usize,
    scroll: bool,
    pub(super) changed: Instant,
    /// Recent files (all of them, listed at once).
    recent: Vec<PathBuf>,
    /// Recent files and favourites that turned out to be gone; asked in the background.
    pub(super) missing: Vec<PathBuf>,
    checks: std::sync::mpsc::Receiver<(PathBuf, bool)>,
    /// The last typed path looked up on disk (once per change, not once per frame).
    looked_up: String,
    /// The user stopped the search (Esc or Stop).
    stopped: bool,
}

/// One row of the list.
#[derive(Clone)]
enum Row {
    Recent(PathBuf),
    Hit(usize),
}

/// `name:12` -> (`name`, Some(12)); a drive letter (`C:\x`) is not a line.
fn split_line(q: &str) -> (&str, Option<usize>) {
    match q.rsplit_once(':') {
        Some((name, n)) if !name.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => (name, n.parse().ok().filter(|&n| n > 0)),
        _ => (q, None),
    }
}

/// `~/x` -> the home folder's `x`.
fn in_home(typed: &str) -> Option<PathBuf> {
    let rest = typed.strip_prefix("~/").or_else(|| typed.strip_prefix("~\\"))?;
    Some(directories::BaseDirs::new()?.home_dir().join(rest))
}

/// An absolute path with `.` and `..` resolved by text (no access to the disk).
fn normalize(base: &Path, typed: &str) -> PathBuf {
    let joined = in_home(typed).unwrap_or_else(|| base.join(typed));
    let mut out = PathBuf::new();
    for c in std::path::absolute(&joined).unwrap_or(joined).components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

fn looks_like_path(q: &str) -> bool {
    q.contains(['/', '\\']) || q == ".."
}

fn folder_label(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// The end of a long path, so the part that tells folders apart stays visible.
pub(super) fn path_tail(p: &str, max: usize) -> String {
    let n = p.chars().count();
    if n <= max { p.to_owned() } else { format!("…{}", p.chars().skip(n - max + 1).collect::<String>()) }
}

/// A five-pointed star (the bundled font has no star character).
fn paint_star(p: &egui::Painter, c: egui::Pos2, r: f32, filled: bool, color: egui::Color32) {
    let pt = |k: usize, rad: f32| {
        let a = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
        c + rad * egui::vec2(a.cos(), a.sin())
    };
    let outline: Vec<egui::Pos2> = (0..10).map(|k| pt(k, if k % 2 == 0 { r } else { r * 0.45 })).collect();
    if filled {
        // Convex pieces: the inner pentagon and the five tips.
        p.add(egui::Shape::convex_polygon((0..5).map(|k| outline[k * 2 + 1]).collect(), color, egui::Stroke::NONE));
        for k in 0..5 {
            p.add(egui::Shape::convex_polygon(vec![outline[(k * 2 + 9) % 10], outline[k * 2], outline[k * 2 + 1]], color, egui::Stroke::NONE));
        }
    } else {
        p.add(egui::Shape::closed_line(outline, egui::Stroke::new(1.2_f32, color)));
    }
}

const STAR_ON: egui::Color32 = egui::Color32::from_rgb(232, 166, 40);

/// A star that can be clicked; returns its response.
fn star_button(ui: &mut egui::Ui, on: bool, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
    let color = if on { STAR_ON } else if r.hovered() { ui.visuals().strong_text_color() } else { ui.visuals().weak_text_color() };
    paint_star(ui.painter(), rect.center(), 7.0, on, color);
    r.on_hover_text(tip)
}

fn same_path(a: &str, b: &Path) -> bool {
    let b = b.to_string_lossy();
    if cfg!(windows) { a.eq_ignore_ascii_case(&b) } else { a == b }
}

impl App {
    pub(super) fn open_quick(&mut self, ctx: &egui::Context) {
        let active = self.tabs.get(self.active).and_then(|t| t.path.as_deref()).and_then(|p| std::path::absolute(p).ok()).and_then(|p| p.parent().map(Path::to_path_buf));
        let folder = active.or_else(|| self.settings.recent_folders.first().map(PathBuf::from)).or_else(|| std::env::current_dir().ok()).unwrap_or_default();
        let recent: Vec<PathBuf> = self.settings.recent_files.iter().map(PathBuf::from).collect();
        let to_check = recent.iter().map(|p| (p.clone(), false)).chain(self.settings.favorite_folders.iter().map(|f| (PathBuf::from(f), true))).collect();
        let c = ctx.clone();
        let checks = check_paths(to_check, move || c.request_repaint());
        let q = QuickOpen {
            query: String::new(),
            folder,
            subfolders: self.settings.quick_open_subfolders,
            contents: self.settings.quick_open_contents,
            search: None,
            hits: Vec::new(),
            sel: 0,
            scroll: true,
            changed: past(), // the first listing starts at once
            recent,
            missing: Vec::new(),
            checks,
            looked_up: String::new(),
            stopped: false,
        };
        self.quick = Some(q);
    }

    /// Note an opened or saved file for Quick Open.
    pub(super) fn note_recent(&mut self, path: &Path) {
        let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        push_recent(&mut self.settings.recent_files, &abs.to_string_lossy(), MAX_RECENT);
        if let Some(dir) = abs.parent() {
            push_recent(&mut self.settings.recent_folders, &dir.to_string_lossy(), MAX_RECENT);
        }
    }

    /// File > Open Recent: recent files, then favourite and recent folders (they open the
    /// system dialog in that folder).
    pub(super) fn recent_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.set_min_width(240.0);
        let files: Vec<String> = self.settings.recent_files.iter().take(10).cloned().collect();
        let favorites = self.settings.favorite_folders.clone();
        let folders: Vec<String> = self.settings.recent_folders.iter().filter(|f| !favorites.contains(f)).take(8).cloned().collect();
        if files.is_empty() && favorites.is_empty() && folders.is_empty() {
            ui.weak("Nothing opened yet");
            return;
        }
        let mut open_file = None;
        let mut open_in = None;
        if !files.is_empty() {
            ui.weak(egui::RichText::new("Recent files").small());
        }
        for f in &files {
            let p = Path::new(f);
            if ui.button(folder_label(p)).on_hover_text(f).clicked() {
                open_file = Some(p.to_path_buf());
            }
        }
        for (title, list) in [("Favourite folders", &favorites), ("Recent folders", &folders)] {
            if list.is_empty() {
                continue;
            }
            ui.separator();
            ui.weak(egui::RichText::new(title).small());
            for f in list {
                if ui.button(folder_label(Path::new(f))).on_hover_text(format!("{f}\nOpen a file from this folder")).clicked() {
                    open_in = Some(PathBuf::from(f));
                }
            }
        }
        ui.separator();
        if ui.button("Clear Recent").on_hover_text("Forget recent files and folders (favourites stay)").clicked() {
            self.settings.recent_files.clear();
            self.settings.recent_folders.clear();
            ui.close_menu();
        }
        if let Some(p) = open_file {
            ui.close_menu();
            if p.is_file() {
                self.open_paths(ctx, vec![p]);
            } else {
                self.settings.recent_files.retain(|f| Path::new(f) != p);
                self.fail(format!("{}: file not found, removed from the recent files", p.display()));
            }
        }
        if let Some(dir) = open_in {
            ui.close_menu();
            if let Some(files) = rfd::FileDialog::new().set_directory(&dir).pick_files() {
                self.open_paths(ctx, files);
            }
        }
    }

    /// Open a file (at a 1-based line) and leave the editor there.
    pub(super) fn open_at(&mut self, ctx: &egui::Context, path: &Path, line: Option<usize>) {
        self.open_paths(ctx, vec![path.to_path_buf()]);
        let Some(line) = line else { return };
        if let Some(t) = self.tabs.iter_mut().find(|t| t.path.as_deref().is_some_and(|p| same_file(p, path))) {
            if t.loading.is_some() {
                t.goto = Some((line, 1));
            } else {
                t.view.editor.goto_line(line, 1);
                t.view.follow_caret = true;
            }
        }
    }

    fn toggle_favorite(&mut self, folder: &Path) {
        let list = &mut self.settings.favorite_folders;
        match list.iter().position(|f| same_path(f, folder)) {
            Some(i) => {
                list.remove(i);
            }
            None if list.len() >= MAX_FAVORITES => self.say(format!("At most {MAX_FAVORITES} favourite folders")),
            None => list.push(folder.to_string_lossy().into_owned()),
        }
    }

    pub(super) fn quick_ui(&mut self, ctx: &egui::Context) {
        let Some(mut q) = self.quick.take() else { return };
        let favorites = self.settings.favorite_folders.clone();
        let recent_folders = self.settings.recent_folders.clone();
        let is_favorite = |p: &Path| favorites.iter().any(|f| same_path(f, p));

        for (path, there) in q.checks.try_iter() {
            if !there {
                q.missing.push(path);
            }
        }

        // Typed folders: "D:\work\" or "..\" switch the folder.
        // In a text search everything typed is text to look for.
        if !q.contents && q.query != q.looked_up && (looks_like_path(&q.query) && q.query.ends_with(['/', '\\']) || q.query == "..") {
            q.looked_up.clone_from(&q.query);
            let target = normalize(&q.folder, &q.query);
            if target.is_dir() {
                q.folder = target;
                q.query.clear();
                q.looked_up.clear();
                q.changed = past();
            }
        }
        // A `:12` suffix means a line only when searching names; in a text search it is text.
        let (name_part, line) = if q.contents { (q.query.trim(), None) } else { split_line(q.query.trim()) };
        let name_part = name_part.to_owned();

        // (Re)start the search when the question changed and typing paused.
        // A partly typed path (`reports/inv`) lists the matches in its folder.
        let is_path = !q.contents && looks_like_path(&name_part);
        let partial = if is_path { name_part.rfind(['/', '\\']).map(|i| name_part.split_at(i + 1)) } else { None };
        let (folder, text) = match partial {
            Some((dir, name)) => (normalize(&q.folder, dir), name.to_owned()),
            None => (q.folder.clone(), name_part.clone()),
        };
        let wanted = Query { folder, text, subfolders: q.subfolders, contents: q.contents };
        let current = q.search.as_ref().map(|s| &s.query);
        let blank_contents = q.contents && wanted.text.trim().is_empty();
        let nothing = blank_contents || is_path && partial.is_none();
        if current != Some(&wanted) && !nothing {
            if q.changed.elapsed() >= DEBOUNCE {
                let c = ctx.clone();
                q.search = Some(Search::start(wanted, move || c.request_repaint()));
                q.hits.clear();
                q.sel = 0;
                q.stopped = false;
            } else {
                ctx.request_repaint_after(DEBOUNCE - q.changed.elapsed());
            }
        }
        if nothing {
            q.search = None;
            q.hits.clear();
        }
        if let Some(s) = &q.search {
            let new = s.take();
            if !new.is_empty() {
                q.hits.extend(new);
                if !q.contents {
                    q.hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.path.cmp(&b.path)));
                }
            }
            if !s.done() {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }

        // Rows: recent files first (matching the name), then the results.
        let mut rows: Vec<Row> = Vec::new();
        if !q.contents {
            let text = name_part.trim();
            let mut recent: Vec<(i32, &PathBuf)> = q.recent.iter().filter_map(|p| crate::core::filesearch::score(text, &p.file_name()?.to_string_lossy()).map(|s| (s, p))).collect();
            if !text.is_empty() {
                recent.sort_by_key(|r| std::cmp::Reverse(r.0));
            }
            rows.extend(recent.into_iter().take(if text.is_empty() { 8 } else { 3 }).map(|(_, p)| Row::Recent(p.clone())));
        }
        let shown_recent: Vec<PathBuf> = rows.iter().filter_map(|r| if let Row::Recent(p) = r { Some(p.clone()) } else { None }).collect();
        rows.extend((0..q.hits.len()).filter(|&i| q.contents || !shown_recent.contains(&q.hits[i].path)).take(SHOWN).map(Row::Hit));
        q.sel = q.sel.min(rows.len().saturating_sub(1));

        // Keys before the text field sees them.
        let searching = q.search.as_ref().is_some_and(|s| !s.done() && !s.cancelled());
        let (mut down, mut up, mut enter, mut stay, mut esc, mut tab) = (false, false, false, false, false, false);
        let mut fav_key = None;
        ctx.input_mut(|i| {
            down = i.consume_key(Modifiers::NONE, Key::ArrowDown);
            up = i.consume_key(Modifiers::NONE, Key::ArrowUp);
            stay = i.consume_key(Modifiers::COMMAND, Key::Enter);
            enter = i.consume_key(Modifiers::NONE, Key::Enter);
            esc = i.consume_key(Modifiers::NONE, Key::Escape);
            tab = i.consume_key(Modifiers::NONE, Key::Tab);
            for (n, k) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9].iter().enumerate() {
                if i.consume_key(super::alt_command(), *k) {
                    fav_key = Some(n);
                }
            }
        });
        if down && !rows.is_empty() {
            q.sel = (q.sel + 1) % rows.len();
            q.scroll = true;
        }
        if up && !rows.is_empty() {
            q.sel = (q.sel + rows.len() - 1) % rows.len();
            q.scroll = true;
        }
        let mut switch_to: Option<PathBuf> = fav_key.and_then(|n| favorites.get(n)).map(PathBuf::from);
        let mut open: Option<(PathBuf, Option<usize>, bool)> = None;
        let mut close = false;
        let mut star: Option<PathBuf> = None;
        if esc {
            if searching {
                if let Some(s) = &q.search {
                    s.cancel();
                }
                q.stopped = true;
            } else {
                close = true;
            }
        }
        if tab {
            if !q.contents && looks_like_path(&q.query) {
                q.query = complete_path(&q.folder, &q.query);
            } else if let Some(Row::Recent(p)) = rows.get(q.sel) {
                q.query = p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            } else if let Some(Row::Hit(i)) = rows.get(q.sel) {
                q.query = q.hits[*i].path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            }
            q.changed = Instant::now();
        }
        if enter || stay {
            // A typed file path opens directly; else the selected row.
            let typed = is_path.then(|| normalize(&q.folder, &name_part)).filter(|p| p.is_file());
            open = match (typed, rows.get(q.sel)) {
                (Some(p), _) => Some((p, line, stay)),
                (None, Some(Row::Recent(p))) if q.missing.contains(p) => {
                    self.fail(format!("{}: file not found", p.display()));
                    None
                }
                (None, Some(Row::Recent(p))) => Some((p.clone(), line, stay)),
                (None, Some(Row::Hit(i))) => Some((q.hits[*i].path.clone(), q.hits[*i].line.map(|l| l + 1).or(line), stay)),
                (None, None) => None,
            };
        }

        let width = (ctx.screen_rect().width() - 16.0).clamp(280.0, 680.0);
        let mut text_changed = false;
        let mut pick_folder = false;
        let mut options_changed = false;
        let area = egui::Area::new(egui::Id::new("quick_open")).anchor(egui::Align2::CENTER_TOP, [0.0, 56.0]).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(width);
                // Search field with its two options right beside it.
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        options_changed |= ui.checkbox(&mut q.contents, "Text in files").on_hover_text("Search the text inside the files instead of their names").changed();
                        options_changed |= ui.checkbox(&mut q.subfolders, "Include subfolders").on_hover_text("Search the folders inside this folder too").changed();
                        let hint = if q.contents { "Text to find in the files…" } else { "File name, path, or name:line…" };
                        let r = ui.add(egui::TextEdit::singleline(&mut q.query).hint_text(hint).desired_width(ui.available_width()));
                        r.request_focus();
                        text_changed = r.changed();
                    });
                });

                // Folder line: star, where it searches, then parent, change and recent folders.
                ui.horizontal(|ui| {
                    let fav = is_favorite(&q.folder);
                    if star_button(ui, fav, if fav { "Remove this folder from the favourites" } else { "Add this folder to the favourites" }).clicked() {
                        star = Some(q.folder.clone());
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.menu_button("Recent", |ui| {
                            ui.set_min_width(260.0);
                            if recent_folders.is_empty() {
                                ui.weak("No recent folders yet");
                            }
                            for f in &recent_folders {
                                if ui.button(path_tail(f, 60)).on_hover_text(f).clicked() {
                                    switch_to = Some(PathBuf::from(f));
                                    ui.close_menu();
                                }
                            }
                        })
                        .response
                        .on_hover_text("Folders of recently opened files");
                        if ui.small_button("Change…").on_hover_text("Choose the folder to search").clicked() {
                            pick_folder = true;
                        }
                        if ui.small_button("Up").on_hover_text("Parent folder").clicked() {
                            switch_to = q.folder.parent().map(Path::to_path_buf);
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let full = q.folder.display().to_string();
                            let fit = ((ui.available_width() - 6.0) / 8.4).max(12.0) as usize;
                            ui.label(path_tail(&full, fit)).on_hover_text(&full);
                        });
                    });
                });

                // Favourites as one row of chips.
                if !favorites.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                        paint_star(ui.painter(), rect.center(), 6.0, true, STAR_ON);
                        for (n, f) in favorites.iter().enumerate() {
                            let ok = !q.missing.iter().any(|m| same_path(f, m));
                            let here = same_path(f, &q.folder);
                            let label = folder_label(Path::new(f));
                            let key = if n < 9 { format!("  ({})", crate::ui::keys(&format!("Alt+{}", n + 1))) } else { String::new() };
                            let tip = if ok { format!("{f}{key}") } else { format!("{f}\nFolder not found") };
                            let r = ui.add_enabled(ok, egui::Button::new(label).selected(here).small()).on_hover_text(tip);
                            if r.clicked() {
                                switch_to = Some(PathBuf::from(f));
                            }
                            r.context_menu(|ui| {
                                if ui.button("Remove from favourites").clicked() {
                                    star = Some(PathBuf::from(f));
                                    ui.close_menu();
                                }
                            });
                        }
                    });
                }
                ui.separator();

                // Results.
                egui::ScrollArea::vertical().max_height(340.0).auto_shrink([false, true]).show(ui, |ui| {
                    if q.contents && name_part.trim().is_empty() {
                        ui.weak("Type the text to find. Large and binary files are skipped.");
                    }
                    let mut section = "";
                    for (row, item) in rows.iter().enumerate() {
                        let (path, detail, is_recent) = match item {
                            Row::Recent(p) => (p.clone(), p.parent().map_or_else(String::new, |d| d.display().to_string()), true),
                            Row::Hit(i) => {
                                let h = &q.hits[*i];
                                // Relative to the folder shown; the whole path for a typed one elsewhere.
                                let rel = h.path.parent().map_or_else(String::new, |d| d.strip_prefix(&q.folder).unwrap_or(d).display().to_string());
                                let detail = match h.line {
                                    Some(l) => format!("{}:{}  {}", rel, l + 1, h.snippet),
                                    None => rel,
                                };
                                (h.path.clone(), detail, false)
                            }
                        };
                        let title = if is_recent { "Recent files" } else if q.contents { "Matches" } else { "In this folder" };
                        if title != section {
                            ui.add_space(2.0);
                            ui.weak(egui::RichText::new(title).small());
                            section = title;
                        }
                        let on = row == q.sel;
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.0), egui::Sense::click());
                        if on {
                            ui.painter().rect_filled(rect, 3.0, ui.visuals().selection.bg_fill);
                            if q.scroll {
                                ui.scroll_to_rect(rect, None);
                            }
                        } else if resp.hovered() {
                            ui.painter().rect_filled(rect, 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
                        }
                        let gone = is_recent && q.missing.contains(&path);
                        let detail = if gone { format!("not found · {detail}") } else { detail };
                        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                        let font = egui::TextStyle::Body.resolve(ui.style());
                        let small = egui::TextStyle::Small.resolve(ui.style());
                        let weak = ui.visuals().weak_text_color();
                        let color = if gone { weak } else { ui.visuals().text_color() };
                        let g = ui.painter().layout_no_wrap(name, font, color);
                        let name_w = g.size().x;
                        ui.painter().galley(rect.left_center() + egui::vec2(6.0, -g.size().y / 2.0), g, color);
                        // The star marks the folder that contains the file.
                        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
                        let star_rect = egui::Rect::from_min_size(egui::pos2(rect.right() - 24.0, rect.top()), egui::vec2(22.0, rect.height()));
                        let detail_w = (star_rect.left() - rect.left() - name_w - 24.0).max(0.0);
                        let d = ui.painter().layout(detail, small, weak, f32::INFINITY);
                        let clip = egui::Rect::from_min_max(egui::pos2(rect.left() + name_w + 18.0, rect.top()), egui::pos2(rect.left() + name_w + 18.0 + detail_w, rect.bottom()));
                        ui.painter().with_clip_rect(clip).galley(clip.left_center() - egui::vec2(0.0, d.size().y / 2.0), d, weak);
                        let fav = is_favorite(&dir);
                        let s = ui.interact(star_rect, ui.id().with(("qo_star", row)), egui::Sense::click());
                        if fav || resp.hovered() || s.hovered() || on {
                            let c = if fav { STAR_ON } else if s.hovered() { ui.visuals().strong_text_color() } else { weak };
                            paint_star(ui.painter(), star_rect.center(), 6.5, fav, c);
                        }
                        let tip = if fav { "Remove the containing folder from the favourites" } else { "Add the containing folder to the favourites" };
                        if s.on_hover_text(tip).clicked() {
                            star = Some(dir);
                        } else if resp.clicked() && gone {
                            self.fail(format!("{}: file not found", path.display()));
                        } else if resp.clicked() {
                            let found = if let Row::Hit(i) = item { q.hits[*i].line.map(|l| l + 1) } else { None };
                            open = Some((path.clone(), found.or(line), false));
                        }
                    }
                });
                q.scroll = false;

                // What the search is doing, and what to try when nothing was found.
                ui.separator();
                ui.horizontal(|ui| {
                    let s = q.search.as_ref();
                    let files = s.map_or(0, |s| s.progress.files.load(Ordering::Relaxed));
                    let folders = s.map_or(0, |s| s.progress.folders.load(Ordering::Relaxed));
                    let errors = s.map_or(0, |s| s.progress.errors.load(Ordering::Relaxed));
                    if searching && !q.stopped {
                        ui.spinner();
                        let current = s.and_then(|s| s.progress.current.lock().ok().map(|c| c.clone())).unwrap_or_default();
                        ui.label(format!("Searching… {files} files in {folders} folders")).on_hover_text(&current);
                        ui.weak(path_tail(&current, 40));
                        if ui.small_button("Stop").on_hover_text("Stop the search (Esc)").clicked() {
                            if let Some(s) = &q.search {
                                s.cancel();
                            }
                            q.stopped = true;
                        }
                    } else if s.is_some() {
                        let found = q.hits.len();
                        let what = if q.contents { "matches" } else { "files" };
                        let mut text = format!("{found} {what}, {files} files searched");
                        if q.stopped {
                            text.push_str(" (stopped)");
                        }
                        if s.is_some_and(|s| s.progress.limited.load(Ordering::Relaxed)) {
                            text.push_str(&format!(" (limit reached: {MAX_FILES} files or too many results)"));
                        }
                        if errors > 0 {
                            text.push_str(&format!(", {errors} not readable"));
                        }
                        ui.weak(text);
                        if found == 0 && !q.subfolders && ui.small_button("Include subfolders").clicked() {
                            q.subfolders = true;
                            options_changed = true;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Cancel").on_hover_text("Close without opening (Esc)").clicked() {
                            close = true;
                        }
                        if ui.small_button("Browse…").on_hover_text(crate::ui::keys("System Open dialog (Ctrl+O)")).clicked() {
                            close = true;
                            pick_folder = false;
                            open = None;
                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("qo_browse"), true));
                        }
                    });
                });
                ui.weak(egui::RichText::new(crate::ui::keys("Enter open · Ctrl+Enter open and stay · Tab complete · Alt+1…9 favourites · Esc stop, close")).small());
            });
        });
        // A click outside closes the panel.
        if ctx.input(|i| i.pointer.any_pressed()) && !area.response.contains_pointer() && !ctx.is_pointer_over_area() {
            close = true;
        }
        if text_changed || tab {
            q.changed = Instant::now();
            q.sel = 0;
            q.scroll = true;
        }
        if options_changed {
            self.settings.quick_open_subfolders = q.subfolders;
            self.settings.quick_open_contents = q.contents;
            q.changed = past();
        }
        if pick_folder {
            if let Some(dir) = rfd::FileDialog::new().set_directory(&q.folder).pick_folder() {
                switch_to = Some(dir);
            }
        }
        if let Some(dir) = switch_to {
            q.folder = dir;
            q.changed = past();
            q.sel = 0;
            q.scroll = true;
        }
        let browse = ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("qo_browse"))).unwrap_or(false);
        self.quick = Some(q);
        if let Some(dir) = star {
            self.toggle_favorite(&dir);
        }
        if let Some((path, line, stay)) = open {
            self.open_at(ctx, &path, line);
            if let Some(dir) = path.parent() {
                push_recent(&mut self.settings.recent_folders, &dir.to_string_lossy(), MAX_RECENT);
            }
            close |= !stay;
        }
        if close {
            self.quick = None;
            if let Some(t) = self.tabs.get_mut(self.active) {
                t.view.want_focus = true;
            }
        }
        if browse {
            self.open_dialog(ctx);
        }
    }
}

/// Complete the last part of a typed path to the longest name shared by the folder's entries.
fn complete_path(base: &Path, typed: &str) -> String {
    let cut = typed.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let (dir_part, start) = typed.split_at(cut);
    let dir = normalize(base, if dir_part.is_empty() { "." } else { dir_part });
    let Ok(entries) = std::fs::read_dir(&dir) else { return typed.to_owned() };
    let lower = start.to_lowercase();
    let names: Vec<(String, bool)> = entries.flatten().filter_map(|e| {
        let n = e.file_name().to_string_lossy().into_owned();
        n.to_lowercase().starts_with(&lower).then(|| (n, e.file_type().is_ok_and(|t| t.is_dir())))
    }).collect();
    let Some((first, _)) = names.first() else { return typed.to_owned() };
    let mut common: String = first.clone();
    for (n, _) in &names[1..] {
        let len = common.chars().zip(n.chars()).take_while(|(a, b)| a.eq_ignore_ascii_case(b)).count();
        common = common.chars().take(len).collect();
    }
    let sep = if typed.contains('\\') { '\\' } else { '/' };
    let only_dir = names.len() == 1 && names[0].1;
    format!("{dir_part}{common}{}", if only_dir { sep.to_string() } else { String::new() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_suffix_and_paths() {
        assert_eq!(split_line("a.sql:12"), ("a.sql", Some(12)));
        assert_eq!(split_line(r"C:\x\a.sql"), (r"C:\x\a.sql", None));
        assert_eq!(split_line("a.sql:"), ("a.sql:", None));
        assert!(looks_like_path(r"..\x") && looks_like_path("src/") && !looks_like_path("main.rs"));
        let base = std::env::temp_dir().join("a").join("b");
        assert_eq!(normalize(&base, ".."), normalize(&std::env::temp_dir(), "a"));
        assert_eq!(path_tail("abcdef", 4), "…def");
    }

    #[test]
    fn typed_paths_complete_to_the_shared_start() {
        let d = std::env::temp_dir().join(format!("tk_qo_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("reports")).unwrap();
        std::fs::write(d.join("report_a.txt"), "").unwrap();
        std::fs::write(d.join("report_b.txt"), "").unwrap();
        assert_eq!(complete_path(&d, "./rep"), "./report");
        assert_eq!(complete_path(&d, "./reports"), "./reports/");
        assert_eq!(complete_path(&d, "./zz"), "./zz");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
