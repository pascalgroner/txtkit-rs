use std::time::Instant;

use eframe::egui;

use crate::core::document::Document;

/// Scroll benchmark (`TXTKIT_BENCH=1`): scrolls through the whole file over a
/// fixed number of frames, prints update() CPU-time statistics and exits.
struct Bench {
    frames: usize,
    total: usize,
    last: Instant,
    times_ms: Vec<f64>,
}

pub struct Viewer {
    doc: Document,
    title: String,
    bench: Option<Bench>,
}

impl Viewer {
    pub fn new(title: String, doc: Document) -> Self {
        let bench = std::env::var_os("TXTKIT_BENCH").map(|_| Bench {
            frames: 0,
            total: 600,
            last: Instant::now(),
            times_ms: Vec::new(),
        });
        Viewer { doc, title, bench }
    }
}

fn report(times: &mut [f64], lines: usize) {
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = times.len();
    let avg = times.iter().sum::<f64>() / n as f64;
    let p = |q: f64| times[((n as f64 * q) as usize).min(n - 1)];
    println!(
        "bench: {lines} lines, {n} frames, avg {avg:.2} ms, p50 {:.2}, p95 {:.2}, p99 {:.2}, max {:.2} ms",
        p(0.5),
        p(0.95),
        p(0.99),
        times[n - 1]
    );
}

impl eframe::App for Viewer {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let lines = self.doc.line_count();
        let mut scroll_to: Option<f32> = None;
        if let Some(b) = &mut self.bench {
            let now = Instant::now();
            b.last = now;
            b.frames += 1;
            if b.frames > b.total {
                report(&mut b.times_ms, lines);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            // Jump to a different position every frame (worst case for a virtualized list).
            let frac = (b.frames as f32 * 0.6180339) % 1.0;
            scroll_to = Some(frac);
            ctx.request_repaint();
        }

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            let m = &self.doc.meta;
            ui.label(format!(
                "{} lines | {} ({:?}) | {}{}",
                lines,
                m.encoding.name(),
                m.origin,
                m.eol,
                if m.mixed_eol { " (mixed)" } else { "" }
            ));
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            let font = egui::TextStyle::Monospace.resolve(ui.style());
            let row_h = ui.fonts(|f| f.row_height(&font));
            let mut area = egui::ScrollArea::both().auto_shrink([false; 2]);
            if let Some(frac) = scroll_to {
                area = area.vertical_scroll_offset(frac * row_h * lines as f32);
            }
            area.show_rows(ui, row_h, lines, |ui, range| {
                for i in range {
                    let line = self.doc.rope.line(i);
                    let text: String = line.chars().filter(|c| *c != '\n' && *c != '\r').collect();
                    ui.add(egui::Label::new(egui::RichText::new(text).font(font.clone())).wrap_mode(egui::TextWrapMode::Extend));
                }
            });
        });
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{} - txtkit", self.title)));
        if let Some(b) = &mut self.bench {
            // CPU time spent in update() (layout + text prep), independent of vsync.
            b.times_ms.push(b.last.elapsed().as_secs_f64() * 1e3);
        }
    }
}

pub fn run(title: String, doc: Document) -> eframe::Result<()> {
    eframe::run_native(
        "txtkit",
        eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_icon(super::app::window_icon()), ..Default::default() },
        Box::new(|cc| {
            super::app::install_system_font(&cc.egui_ctx);
            Ok(Box::new(Viewer::new(title, doc)))
        }),
    )
}
