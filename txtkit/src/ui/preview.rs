//! The rendered Markdown view. It reads the editor's text and never changes it.
//!
//! Only blocks inside the window are drawn; heights of the others are remembered. There is no
//! bold face to rely on, so bold text is painted a second time slightly to the right.
//! Nothing is fetched from the network: web images show their address.

use std::sync::mpsc;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, pos2, vec2, Color32, FontId, Galley, Rect, Sense, Stroke, TextFormat};
use egui::text::LayoutJob;
use egui::text_selection::LabelSelectionState;
use ropey::Rope;

use crate::core::highlight;
use crate::core::mdrender::{self, Align, Block, Inline, Kind};

/// Larger documents are not previewed (parsing would stall typing).
const MAX_BYTES: usize = 2 << 20;
/// Parse again this long after the last change.
const DEBOUNCE: Duration = Duration::from_millis(150);
const MAX_IMAGE_BYTES: u64 = 20 << 20;
/// Larger images are scaled down before they go to the graphics card.
const MAX_IMAGE_SIDE: u32 = 2048;
const INDENT: f32 = 22.0;
const QUOTE_INDENT: f32 = 14.0;
const GAP: f32 = 10.0;

pub struct Style {
    /// Zoom in percent.
    pub zoom: u32,
    /// Colours of code highlighting.
    pub syntax: [Color32; 15],
    pub background: Color32,
}

/// What the user did in the preview.
#[derive(Default)]
pub struct Output {
    /// A link was clicked.
    pub link: Option<String>,
    /// A block was double-clicked: its source line.
    pub caret_line: Option<usize>,
    /// A task box was clicked: the source line of the item.
    pub toggle_task: Option<usize>,
    /// Source line of the block at the top.
    pub top_line: usize,
    pub hovered: bool,
}

enum Picture {
    /// Being read on its own thread.
    Loading(mpsc::Receiver<(Result<egui::ColorImage, String>, Option<SystemTime>)>),
    Ready(egui::TextureHandle, Option<SystemTime>),
    Failed(String, Option<SystemTime>),
}

#[derive(Default)]
pub struct Preview {
    blocks: Vec<Block>,
    rev: Option<u64>,
    seen_rev: u64,
    changed: Option<Instant>,
    too_big: bool,
    base: Option<PathBuf>,
    /// Block heights for one width and zoom.
    heights: Vec<Option<f32>>,
    layout: (u32, u32),
    images: HashMap<PathBuf, Picture>,
    code: HashMap<usize, Vec<Vec<highlight::Span>>>,
    scroll_to: Option<usize>,
    /// Images come from here instead of the disk (the help archive).
    source: Option<ImageSource>,
}

/// Bytes of the image an address in the text points to.
pub type ImageSource = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

impl Preview {
    /// Bring the preview to the block of this source line at the next frame.
    pub fn scroll_to_line(&mut self, line: usize) {
        self.scroll_to = Some(line);
    }

    /// Read images from `source` instead of the disk; the loaded ones are dropped.
    pub fn set_image_source(&mut self, source: Option<ImageSource>) {
        self.source = source;
        self.images.clear();
    }

    /// The text of the blocks as shown (for tests).
    #[cfg(test)]
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// Parse again when the text changed and typing paused.
    pub fn update(&mut self, ctx: &egui::Context, text: &Rope, rev: u64, base: Option<&Path>) {
        if self.base.as_deref() != base {
            self.base = base.map(Path::to_path_buf);
            self.images.clear();
            self.rev = None;
        }
        if self.rev == Some(rev) {
            return;
        }
        if self.seen_rev != rev {
            self.seen_rev = rev;
            self.changed = Some(Instant::now());
        }
        let waited = self.changed.map_or(DEBOUNCE, |t| t.elapsed());
        if self.rev.is_some() && waited < DEBOUNCE {
            ctx.request_repaint_after(DEBOUNCE - waited);
            return;
        }
        self.rev = Some(rev);
        self.too_big = text.len_bytes() > MAX_BYTES;
        let blocks = if self.too_big { Vec::new() } else { mdrender::parse(&text.to_string()) };
        self.heights = kept_heights(&self.blocks, &self.heights, &blocks);
        self.blocks = blocks;
        self.code.clear();
        // Images that changed on disk are read again.
        self.images.retain(|p, pic| match pic {
            Picture::Loading(_) => true,
            Picture::Ready(_, seen) | Picture::Failed(_, seen) => *seen == modified(p),
        });
    }

    pub fn show(&mut self, ui: &mut egui::Ui, style: &Style) -> Output {
        let mut out = Output { hovered: ui.rect_contains_pointer(ui.max_rect()), ..Default::default() };
        if self.too_big {
            ui.centered_and_justified(|ui| ui.label("The document is too large for the preview (over 2 MB)."));
            return out;
        }
        ui.painter().rect_filled(ui.max_rect(), 0.0, style.background);
        let target = self.scroll_to.take().map(|line| self.blocks.iter().rposition(|b| b.line <= line).unwrap_or(0));
        egui::ScrollArea::vertical().id_salt("md_preview_scroll").auto_shrink([false; 2]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            egui::Frame::none().inner_margin(egui::Margin::symmetric(16.0, 10.0)).show(ui, |ui| {
                let width = ui.available_width().max(80.0);
                let layout = (width as u32, style.zoom);
                if self.layout != layout {
                    self.layout = layout;
                    self.heights = vec![None; self.blocks.len()];
                }
                let clip = ui.clip_rect();
                let mut top_found = false;
                for i in 0..self.blocks.len() {
                    let start = ui.cursor().min;
                    if target == Some(i) {
                        ui.scroll_to_rect(Rect::from_min_size(start, vec2(1.0, 1.0)), Some(egui::Align::TOP));
                    }
                    match self.heights[i] {
                        Some(h) if !ui.is_rect_visible(Rect::from_min_size(start, vec2(width, h))) => ui.add_space(h),
                        _ => {
                            self.block(ui, i, width, style, &mut out);
                            self.heights[i] = Some(ui.cursor().top() - start.y);
                        }
                    }
                    if !top_found && ui.cursor().top() > clip.top() + 1.0 {
                        top_found = true;
                        out.top_line = self.blocks[i].line;
                    }
                }
                if self.blocks.is_empty() {
                    ui.weak("Nothing to preview yet.");
                }
                ui.add_space(clip.height() * 0.5);
            });
        });
        out
    }

    fn block(&mut self, ui: &mut egui::Ui, i: usize, width: f32, style: &Style, out: &mut Output) {
        let block = self.blocks[i].clone();
        let size = 14.0 * style.zoom as f32 / 100.0;
        let quote = f32::from(block.quote) * QUOTE_INDENT;
        let depth = f32::from(block.depth) * INDENT;
        let left = quote + depth;
        let width = (width - left).max(60.0);
        let top = ui.cursor().top();
        let origin_x = ui.cursor().left();
        if matches!(block.kind, Kind::Heading(_)) && i > 0 {
            ui.add_space(GAP * 0.8);
        }
        ui.horizontal_top(|ui| {
            ui.add_space(left);
            ui.vertical(|ui| {
                ui.set_width(width);
                self.content(ui, i, &block, width, size, style, out);
            });
        });
        // List items sit close together, everything else gets air.
        let tight = matches!(block.kind, Kind::Item { .. }) && matches!(self.blocks.get(i + 1).map(|b| &b.kind), Some(Kind::Item { .. }));
        ui.add_space(if tight { 3.0 } else { GAP });
        let bottom = ui.cursor().top();
        let bar = ui.visuals().widgets.noninteractive.bg_stroke.color;
        for q in 0..block.quote {
            let x = origin_x + f32::from(q) * QUOTE_INDENT + 2.0;
            ui.painter().rect_filled(Rect::from_min_max(pos2(x, top), pos2(x + 3.0, bottom)), 1.0, bar);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn content(&mut self, ui: &mut egui::Ui, i: usize, block: &Block, width: f32, size: f32, style: &Style, out: &mut Output) {
        let color = ui.visuals().text_color();
        match &block.kind {
            Kind::Paragraph => {
                let color = if block.quote > 0 { ui.visuals().weak_text_color() } else { color };
                rich(ui, &block.text, size, false, color, width, block.line, out);
            }
            Kind::Heading(level) => {
                const SCALE: [f32; 6] = [1.9, 1.55, 1.3, 1.15, 1.0, 0.9];
                let level = usize::from(*level).clamp(1, 6);
                rich(ui, &block.text, size * SCALE[level - 1], true, ui.visuals().strong_text_color(), width, block.line, out);
                if level <= 2 {
                    ui.add_space(3.0);
                    ui.add(egui::Separator::default().spacing(1.0));
                }
            }
            Kind::Item { marker, task } => {
                // The marker hangs to the left of the text.
                let at = ui.cursor().min;
                let row = size * 1.35;
                match task {
                    Some(done) => {
                        let rect = Rect::from_center_size(pos2(at.x - size * 0.75, at.y + row * 0.5), vec2(size * 0.75, size * 0.75));
                        checkbox(ui.painter(), rect, *done, color);
                        let hit = ui.interact(rect.expand(4.0), ui.id().with(("md_task", block.line)), Sense::click());
                        if hit.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if hit.clicked() {
                            out.toggle_task = Some(block.line);
                        }
                    }
                    None => {
                        ui.painter().text(pos2(at.x - 7.0, at.y), egui::Align2::RIGHT_TOP, marker, FontId::proportional(size), color);
                    }
                }
                rich(ui, &block.text, size, false, color, width, block.line, out);
            }
            Kind::Code { lang } => self.code_block(ui, i, lang, &block.plain(), size, style, width),
            Kind::Table { align, rows } => table(ui, align, rows, size, width, block.line, out),
            Kind::Rule => {
                ui.add(egui::Separator::default().spacing(4.0).horizontal());
            }
            Kind::Image { url, alt } => self.image(ui, url, alt, size, width, out),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn code_block(&mut self, ui: &mut egui::Ui, i: usize, lang: &str, text: &str, size: f32, style: &Style, width: f32) {
        let spans = self.code.entry(i).or_insert_with(|| highlight::fence_spans(lang, text));
        let font = FontId::monospace(size * 0.95);
        let plain = ui.visuals().text_color();
        let mut job = LayoutJob::default();
        job.wrap.max_width = f32::INFINITY;
        for (n, line) in text.split_inclusive('\n').enumerate() {
            let chars: Vec<char> = line.chars().collect();
            let mut at = 0;
            let mut push = |from: usize, to: usize, color: Color32| {
                if to > from {
                    let part: String = chars[from..to].iter().collect();
                    job.append(&part.replace('\t', "    "), 0.0, TextFormat { font_id: font.clone(), color, ..Default::default() });
                }
            };
            for s in spans.get(n).map_or(&[][..], Vec::as_slice) {
                let (a, b) = (s.start.clamp(at, chars.len()), s.end.clamp(at, chars.len()));
                push(at, a, plain);
                push(a, b, if s.cat == highlight::Cat::Plain { plain } else { style.syntax[s.cat.index()] });
                at = b.max(at);
            }
            push(at, chars.len(), plain);
        }
        let galley = ui.fonts(|f| f.layout_job(job));
        egui::Frame::none().fill(ui.visuals().faint_bg_color).rounding(4.0).inner_margin(8.0).show(ui, |ui| {
            ui.set_width(width - 16.0);
            egui::ScrollArea::horizontal().id_salt(("md_code", i)).show(ui, |ui| {
                let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click_and_drag());
                LabelSelectionState::label_text_selection(ui, &response, rect.min, galley.clone(), plain, Stroke::NONE);
            });
        });
    }

    fn image(&mut self, ui: &mut egui::Ui, url: &str, alt: &str, size: f32, width: f32, out: &mut Output) {
        let shown = if alt.is_empty() { url } else { alt };
        let target = match &self.source {
            _ if mdrender::is_web(url) => Err("web images are not loaded"),
            Some(source) => Ok((PathBuf::from(format!("memory:{url}")), Some((source.clone(), url.to_owned())))),
            None => mdrender::local_target(url, self.base.as_deref()).map(|p| (p, None)).ok_or("not a local file"),
        };
        let problem = match target {
            Err(why) => Some(why.to_owned()),
            Ok((path, memory)) => {
                let picture = self.images.entry(path.clone()).or_insert_with(|| start_image(ui.ctx(), &path, memory));
                if let Picture::Loading(rx) = picture {
                    match rx.try_recv() {
                        Ok((Ok(image), seen)) => *picture = Picture::Ready(ui.ctx().load_texture(path.display().to_string(), image, egui::TextureOptions::LINEAR), seen),
                        Ok((Err(why), seen)) => *picture = Picture::Failed(why, seen),
                        Err(mpsc::TryRecvError::Empty) => {}
                        Err(mpsc::TryRecvError::Disconnected) => *picture = Picture::Failed("this image could not be read".into(), None),
                    }
                }
                match picture {
                    Picture::Loading(_) => {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                        Some("loading…".to_owned())
                    }
                    Picture::Ready(texture, _) => {
                        let full = texture.size_vec2();
                        let scale = (width / full.x).min(1.0);
                        let response = ui.add(egui::Image::from_texture(&*texture).fit_to_exact_size(full * scale).sense(Sense::click()));
                        response.on_hover_text(shown);
                        None
                    }
                    Picture::Failed(why, _) => Some(why.clone()),
                }
            }
        };
        if let Some(why) = problem {
            let text = format!("Image: {shown}\n{why}");
            let link = mdrender::is_web(url).then(|| url.to_owned());
            egui::Frame::none().stroke(ui.visuals().widgets.noninteractive.bg_stroke).rounding(4.0).inner_margin(8.0).show(ui, |ui| {
                rich(ui, &[Inline { text, link, ..Default::default() }], size * 0.9, false, ui.visuals().weak_text_color(), width - 16.0, 0, out);
            });
        }
    }
}

/// Heights of the blocks before and after the changed part stay, so typing does not lay out
/// the whole document again.
fn kept_heights(old: &[Block], heights: &[Option<f32>], new: &[Block]) -> Vec<Option<f32>> {
    let same = |a: &Block, b: &Block| a.kind == b.kind && a.text == b.text && a.depth == b.depth && a.quote == b.quote;
    let head = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
    let mut out = vec![None; new.len()];
    // The neighbours of a change may get another spacing, so they are measured again.
    for (h, old) in out.iter_mut().zip(heights).take(head.saturating_sub(1)) {
        *h = *old;
    }
    for i in 1..=tail.saturating_sub(1) {
        out[new.len() - i] = heights.get(old.len() - i).copied().flatten();
    }
    out
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Read and scale an image in the background; a large one must not stall the window.
fn start_image(ctx: &egui::Context, path: &Path, memory: Option<(ImageSource, String)>) -> Picture {
    /// One image at a time, so a page full of large ones does not fill the memory.
    static DECODING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let (tx, rx) = mpsc::channel();
    let (ctx, path) = (ctx.clone(), path.to_path_buf());
    // If the thread cannot start, the closed channel reports it.
    let _ = std::thread::Builder::new().name("preview-image".into()).spawn(move || {
        let _one = DECODING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let r = match memory {
            Some((source, url)) => (source(&url).ok_or_else(|| "image not found".to_owned()).and_then(|b| decode_bytes(&b)), None),
            None => (decode_image(&path), modified(&path)),
        };
        let _ = tx.send(r);
        ctx.request_repaint();
    });
    Picture::Loading(rx)
}

fn decode_image(path: &Path) -> Result<egui::ColorImage, String> {
    let meta = std::fs::metadata(path).map_err(|_| "file not found".to_owned())?;
    if !meta.is_file() || meta.len() > MAX_IMAGE_BYTES {
        return Err("not a file of up to 20 MB".into());
    }
    let reader = image::ImageReader::open(path).and_then(|r| r.with_guessed_format()).map_err(|e| e.to_string())?;
    decode(reader)
}

fn decode_bytes(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err("not a file of up to 20 MB".into());
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    decode(reader)
}

fn decode<R: std::io::BufRead + std::io::Seek>(mut reader: image::ImageReader<R>) -> Result<egui::ColorImage, String> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let mut picture = reader.decode().map_err(|_| "this image cannot be shown (PNG, JPEG and GIF up to 8192 px are)".to_owned())?;
    if picture.width().max(picture.height()) > MAX_IMAGE_SIDE {
        picture = picture.thumbnail(MAX_IMAGE_SIDE, MAX_IMAGE_SIDE);
    }
    let rgba = picture.to_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], &rgba))
}

fn checkbox(painter: &egui::Painter, rect: Rect, done: bool, color: Color32) {
    let stroke = Stroke::new(1.2_f32, color);
    painter.rect_stroke(rect, 2.0, stroke);
    if done {
        let p = |x: f32, y: f32| rect.min + vec2(rect.width() * x, rect.height() * y);
        painter.line_segment([p(0.2, 0.55), p(0.42, 0.78)], stroke);
        painter.line_segment([p(0.42, 0.78), p(0.82, 0.25)], stroke);
    }
}

/// The laid out text of a run list, and a second copy that shows only the bold runs.
fn lay_out(ui: &egui::Ui, runs: &[Inline], size: f32, bold_all: bool, color: Color32, wrap: f32, halign: egui::Align) -> (Arc<Galley>, Option<Arc<Galley>>) {
    let link_color = ui.visuals().hyperlink_color;
    let code_bg = ui.visuals().code_bg_color;
    let job = |only_bold: bool| {
        let mut job = LayoutJob { halign, ..Default::default() };
        job.wrap.max_width = wrap;
        for r in runs {
            let visible = !only_bold || r.bold || bold_all;
            let c = if !visible { Color32::TRANSPARENT } else if r.link.is_some() { link_color } else { color };
            let line = if visible { Stroke::new(1.0_f32, c) } else { Stroke::NONE };
            let format = TextFormat {
                font_id: if r.code { FontId::monospace(size * 0.93) } else { FontId::proportional(size) },
                color: c,
                italics: r.italic,
                underline: if r.link.is_some() { line } else { Stroke::NONE },
                strikethrough: if r.strike { line } else { Stroke::NONE },
                background: if r.code && !only_bold { code_bg } else { Color32::TRANSPARENT },
                line_height: Some(size * 1.35),
                ..Default::default()
            };
            job.append(&r.text, 0.0, format);
        }
        job
    };
    let plain = ui.fonts(|f| f.layout_job(job(false)));
    let bold = (bold_all || runs.iter().any(|r| r.bold)).then(|| ui.fonts(|f| f.layout_job(job(true))));
    (plain, bold)
}

/// Draw laid out text at `rect` (selectable), and handle its links and double-click.
#[allow(clippy::too_many_arguments)]
fn paint(ui: &mut egui::Ui, rect: Rect, response: egui::Response, runs: &[Inline], galley: Arc<Galley>, bold: Option<Arc<Galley>>, color: Color32, line: usize, out: &mut Output) {
    let anchor = match galley.job.halign {
        egui::Align::Min => rect.left_top(),
        egui::Align::Center => rect.center_top(),
        egui::Align::Max => rect.right_top(),
    };
    LabelSelectionState::label_text_selection(ui, &response, anchor, galley.clone(), color, Stroke::NONE);
    if let Some(bold) = bold {
        ui.painter().galley(anchor + vec2((rect.height().min(40.0) * 0.025).max(0.5), 0.0), bold, color);
    }
    if let Some(p) = response.hover_pos() {
        let cursor = galley.cursor_from_pos(p - anchor);
        let on_text = galley.pos_from_cursor(&cursor).translate(anchor.to_vec2()).expand2(vec2(rect.height().min(24.0), 0.0)).contains(p);
        let mut at = cursor.ccursor.index;
        let run = runs.iter().find(|r| {
            let n = r.text.chars().count();
            let here = at < n;
            at = at.saturating_sub(n);
            here
        });
        if let Some(url) = run.and_then(|r| r.link.as_ref()).filter(|_| on_text) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            response.clone().on_hover_text_at_pointer(url.as_str());
            if response.clicked() {
                out.link = Some(url.clone());
            }
        }
    }
    if response.double_clicked() {
        out.caret_line = Some(line);
    }
}

#[allow(clippy::too_many_arguments)]
fn rich(ui: &mut egui::Ui, runs: &[Inline], size: f32, bold_all: bool, color: Color32, width: f32, line: usize, out: &mut Output) {
    let (galley, bold) = lay_out(ui, runs, size, bold_all, color, width, egui::Align::Min);
    let (rect, response) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::click_and_drag());
    paint(ui, rect, response, runs, galley, bold, color, line, out);
}

fn table(ui: &mut egui::Ui, align: &[Align], rows: &[Vec<Vec<Inline>>], size: f32, width: f32, line: usize, out: &mut Output) {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    if columns == 0 {
        return;
    }
    const PAD: f32 = 8.0;
    let color = ui.visuals().text_color();
    // Natural widths, shrunk in proportion when the table does not fit.
    let mut widths = vec![24.0f32; columns];
    for row in rows {
        for (c, cell) in row.iter().enumerate() {
            let w = lay_out(ui, cell, size, false, color, f32::INFINITY, egui::Align::Min).0.size().x;
            widths[c] = widths[c].max(w + 2.0);
        }
    }
    let room = (width - columns as f32 * PAD * 2.0).max(columns as f32 * 24.0);
    let total: f32 = widths.iter().sum();
    if total > room {
        widths.iter_mut().for_each(|w| *w = (*w * room / total).max(24.0));
    }
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    let full: f32 = widths.iter().map(|w| w + PAD * 2.0).sum();
    egui::ScrollArea::horizontal().id_salt(("md_table", line)).show(ui, |ui| {
        for (n, row) in rows.iter().enumerate() {
            let cells: Vec<_> = (0..columns)
                .map(|c| {
                    let runs = row.get(c).map_or(&[][..], Vec::as_slice);
                    let halign = match align.get(c) {
                        Some(Align::Center) => egui::Align::Center,
                        Some(Align::Right) => egui::Align::Max,
                        _ => egui::Align::Min,
                    };
                    (runs, lay_out(ui, runs, size, n == 0, color, widths[c], halign))
                })
                .collect();
            let height = cells.iter().map(|(_, g)| g.0.size().y).fold(size * 1.35, f32::max) + 8.0;
            let (rect, _) = ui.allocate_exact_size(vec2(full, height), Sense::hover());
            if n == 0 {
                ui.painter().rect_filled(rect, 0.0, ui.visuals().faint_bg_color);
            }
            let mut x = rect.left();
            for (c, (runs, (galley, bold))) in cells.into_iter().enumerate() {
                let cell = Rect::from_min_size(pos2(x, rect.top()), vec2(widths[c] + PAD * 2.0, height));
                ui.painter().rect_stroke(cell, 0.0, stroke);
                let inner = cell.shrink2(vec2(PAD, 4.0));
                let response = ui.interact(inner, ui.id().with((n, c)), Sense::click_and_drag());
                paint(ui, inner, response, runs, galley, bold, color, line, out);
                x = cell.right();
            }
        }
    });
}
