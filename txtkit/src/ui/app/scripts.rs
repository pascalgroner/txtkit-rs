//! Fonts for writing systems the interface fonts lack (Thai, Hebrew, Arabic, Indic, Chinese, ...).
//! A system font is read only when an open document holds characters of such a script, so the
//! start-up and the memory stay small for the many documents that need none.

use std::sync::Mutex;

use super::*;

/// One group of writing systems: its name, code point ranges and candidate system fonts (the first
/// one that exists is used).
pub(super) struct Script {
    pub name: &'static str,
    pub ranges: &'static [(u32, u32)],
    pub fonts: &'static [&'static str],
}

#[cfg(target_os = "macos")]
const FONTS: [&[&str]; 6] = [
    &["/System/Library/Fonts/ThonburiUI.ttc", "/System/Library/Fonts/Supplemental/Ayuthaya.ttf", "/System/Library/Fonts/Supplemental/Arial Unicode.ttf"],
    &["/System/Library/Fonts/SFHebrew.ttf", "/System/Library/Fonts/Supplemental/Arial Unicode.ttf"],
    &["/System/Library/Fonts/GeezaPro.ttc", "/System/Library/Fonts/SFArabic.ttf", "/System/Library/Fonts/Supplemental/Arial Unicode.ttf"],
    &["/System/Library/Fonts/Kohinoor.ttc", "/System/Library/Fonts/Supplemental/Devanagari Sangam MN.ttc", "/System/Library/Fonts/Supplemental/Arial Unicode.ttf"],
    &["/System/Library/Fonts/Supplemental/Lao Sangam MN.ttf", "/System/Library/Fonts/Supplemental/Khmer Sangam MN.ttf", "/System/Library/Fonts/Supplemental/Myanmar Sangam MN.ttc", "/System/Library/Fonts/Supplemental/Arial Unicode.ttf"],
    &["/System/Library/Fonts/Hiragino Sans GB.ttc", "/System/Library/Fonts/STHeiti Medium.ttc", "/System/Library/Fonts/AppleSDGothicNeo.ttc", "/System/Library/Fonts/Supplemental/Arial Unicode.ttf"],
];
#[cfg(target_os = "windows")]
const FONTS: [&[&str]; 6] = [
    &[r"C:\Windows\Fonts\LeelawUI.ttf", r"C:\Windows\Fonts\tahoma.ttf"],
    &[r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\arial.ttf"],
    &[r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\arial.ttf"],
    &[r"C:\Windows\Fonts\Nirmala.ttf"],
    &[r"C:\Windows\Fonts\LeelawUI.ttf", r"C:\Windows\Fonts\mmrtext.ttf"],
    &[r"C:\Windows\Fonts\msyh.ttc", r"C:\Windows\Fonts\YuGothR.ttc", r"C:\Windows\Fonts\malgun.ttf", r"C:\Windows\Fonts\msjh.ttc", r"C:\Windows\Fonts\simsun.ttc"],
];
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const FONTS: [&[&str]; 6] = [
    &["/usr/share/fonts/truetype/noto/NotoSansThai-Regular.ttf", "/usr/share/fonts/truetype/tlwg/Loma.ttf", "/usr/share/fonts/noto/NotoSansThai-Regular.ttf"],
    &["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/TTF/DejaVuSans.ttf", "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf"],
    &["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/TTF/DejaVuSans.ttf", "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf"],
    &["/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf", "/usr/share/fonts/noto/NotoSansDevanagari-Regular.ttf"],
    &["/usr/share/fonts/truetype/noto/NotoSansLao-Regular.ttf", "/usr/share/fonts/truetype/noto/NotoSansKhmer-Regular.ttf", "/usr/share/fonts/truetype/noto/NotoSansMyanmar-Regular.ttf"],
    &["/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc", "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc"],
];

pub(super) const SCRIPTS: [Script; 6] = [
    Script { name: "Thai", ranges: &[(0x0E00, 0x0E7F)], fonts: FONTS[0] },
    Script { name: "Hebrew", ranges: &[(0x0590, 0x05FF), (0xFB1D, 0xFB4F)], fonts: FONTS[1] },
    Script { name: "Arabic", ranges: &[(0x0600, 0x06FF), (0x0750, 0x077F), (0x08A0, 0x08FF), (0xFB50, 0xFDFF), (0xFE70, 0xFEFF)], fonts: FONTS[2] },
    Script { name: "Indic", ranges: &[(0x0900, 0x0DFF)], fonts: FONTS[3] },
    Script { name: "Lao, Myanmar, Khmer", ranges: &[(0x0E80, 0x0EFF), (0x1000, 0x109F), (0x1780, 0x17FF)], fonts: FONTS[4] },
    Script { name: "Chinese, Japanese, Korean", ranges: &[(0x1100, 0x11FF), (0x2E80, 0x9FFF), (0xAC00, 0xD7AF), (0xF900, 0xFAFF), (0xFF00, 0xFFEF), (0x20000, 0x2FA1F)], fonts: FONTS[5] },
];

/// Smallest code point any script uses; below it nothing needs a look.
const FIRST: u32 = 0x0590;

/// Most text looked at per scan.
const SCAN_LIMIT: usize = 2_000_000;

/// The fonts read so far: they join every font set built afterwards.
static LOADED: Mutex<Vec<(String, Vec<u8>)>> = Mutex::new(Vec::new());

pub(super) fn loaded_fonts() -> Vec<(String, Vec<u8>)> {
    LOADED.lock().map(|l| l.clone()).unwrap_or_default()
}

pub(super) fn script_of(c: char) -> Option<usize> {
    let c = c as u32;
    if c < FIRST {
        return None;
    }
    SCRIPTS.iter().position(|s| s.ranges.iter().any(|&(a, b)| (a..=b).contains(&c)))
}

/// A character of each script in the text that is not in `seen` yet.
pub(super) fn find_scripts<'a>(chunks: impl Iterator<Item = &'a str>, seen: u32) -> Vec<(usize, char)> {
    let (mut found, mut known, mut left) = (Vec::new(), seen, SCAN_LIMIT);
    for chunk in chunks {
        for c in chunk.chars().filter(|&c| c as u32 >= FIRST) {
            if let Some(i) = script_of(c) {
                if known & (1 << i) == 0 {
                    known |= 1 << i;
                    found.push((i, c));
                }
            }
        }
        left = left.saturating_sub(chunk.len());
        if left == 0 || known.count_ones() as usize == SCRIPTS.len() {
            break;
        }
    }
    found
}

impl App {
    /// Load the font for a script of the active document when the fonts in use lack its characters.
    pub(super) fn ensure_script_fonts(&mut self, ctx: &egui::Context) {
        let Some(t) = self.tabs.get(self.active) else { return };
        if t.loading.is_some() {
            return;
        }
        let key = (t.id, t.view.editor.revision());
        if self.script_scan.0 == key {
            return;
        }
        // While typing, look again after a pause only.
        if self.script_scan.0 .0 == key.0 && self.script_scan.1.elapsed() < Duration::from_millis(400) {
            ctx.request_repaint_after(Duration::from_millis(400));
            return;
        }
        self.script_scan = (key, Instant::now());
        let found = find_scripts(t.view.editor.doc.rope.chunks(), self.scripts_seen);
        let mut loaded = false;
        for (i, sample) in found {
            self.scripts_seen |= 1 << i;
            if ctx.fonts(|f| f.has_glyph(&egui::FontId::monospace(14.0), sample)) {
                continue;
            }
            let Some((path, bytes)) = SCRIPTS[i].fonts.iter().find_map(|p| std::fs::read(p).ok().map(|b| (p, b))) else { continue };
            if let Ok(mut l) = LOADED.lock() {
                l.push((format!("script-{}-{}", SCRIPTS[i].name, path.len()), bytes));
                loaded = true;
            }
        }
        if loaded {
            install_system_font(ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_each_missing_script_once() {
        let text = ["9802;\u{e2a}\u{e38}\u{e1a}\u{e38};Czech", "\u{05d0}x\u{4e2d}\u{6587}"];
        let found = find_scripts(text.into_iter(), 0);
        let names: Vec<&str> = found.iter().map(|&(i, _)| SCRIPTS[i].name).collect();
        assert_eq!(names, ["Thai", "Hebrew", "Chinese, Japanese, Korean"]);
        assert!(find_scripts(text.into_iter(), 0b111111).is_empty(), "scripts seen before are skipped");
        assert!(find_scripts(["plain ascii and caf\u{e9}"].into_iter(), 0).is_empty());
        assert_eq!(script_of('\u{e01}'), Some(0));
        assert_eq!(script_of('a'), None);
    }
}
