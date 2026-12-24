//! Line ending handling (preserve, never normalize on load).
//!
//! Only `\n`, `\r\n` and `\r` are line breaks.
//! A `\r` directly followed by `\n` is ONE break.

use std::fmt;

/// A line ending style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Eol {
    Lf,
    CrLf,
    Cr,
}

impl Eol {
    pub const fn as_str(self) -> &'static str {
        match self {
            Eol::Lf => "\n",
            Eol::CrLf => "\r\n",
            Eol::Cr => "\r",
        }
    }

    /// The platform default (setting `platform`).
    pub const fn platform() -> Eol {
        if cfg!(windows) {
            Eol::CrLf
        } else {
            Eol::Lf
        }
    }

    /// Short label used in the status bar.
    pub const fn label(self) -> &'static str {
        match self {
            Eol::Lf => "LF",
            Eol::CrLf => "CRLF",
            Eol::Cr => "CR",
        }
    }
}

impl fmt::Display for Eol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Counts of each line ending style found in a buffer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EolStats {
    pub lf: usize,
    pub crlf: usize,
    pub cr: usize,
}

impl EolStats {
    pub fn total(&self) -> usize {
        self.lf + self.crlf + self.cr
    }

    /// More than one style present.
    pub fn is_mixed(&self) -> bool {
        [self.lf, self.crlf, self.cr].iter().filter(|&&n| n > 0).count() > 1
    }

    /// The dominant style; ties are resolved in favour of the style that
    /// appears first in the file (`first`), then LF, CRLF, CR.
    pub fn dominant(&self, first: Option<Eol>) -> Option<Eol> {
        if self.total() == 0 {
            return None;
        }
        let max = self.lf.max(self.crlf).max(self.cr);
        let tied = |e: Eol| match e {
            Eol::Lf => self.lf == max,
            Eol::CrLf => self.crlf == max,
            Eol::Cr => self.cr == max,
        };
        if let Some(f) = first {
            if tied(f) {
                return Some(f);
            }
        }
        [Eol::Lf, Eol::CrLf, Eol::Cr].into_iter().find(|&e| tied(e))
    }
}

/// Result of scanning a buffer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EolScan {
    pub stats: EolStats,
    /// The first line break in the file, if any.
    pub first: Option<Eol>,
}

impl EolScan {
    pub fn dominant(&self) -> Option<Eol> {
        self.stats.dominant(self.first)
    }
}

/// Scan bytes for line endings. Works for any ASCII-compatible encoding.
/// For UTF-16/32 decode first and scan the text with [`scan_str`].
pub fn scan_bytes(bytes: &[u8]) -> EolScan {
    let mut scan = EolScan::default();
    let mut i = 0;
    while let Some(off) = memchr::memchr2(b'\n', b'\r', &bytes[i..]) {
        i += off;
        if bytes[i] == b'\n' {
            scan.stats.lf += 1;
            scan.first.get_or_insert(Eol::Lf);
        } else if bytes.get(i + 1) == Some(&b'\n') {
            scan.stats.crlf += 1;
            scan.first.get_or_insert(Eol::CrLf);
            i += 1;
        } else {
            scan.stats.cr += 1;
            scan.first.get_or_insert(Eol::Cr);
        }
        i += 1;
    }
    scan
}

pub fn scan_str(text: &str) -> EolScan {
    scan_bytes(text.as_bytes())
}

/// Convert every line break in `text` to `target`. A CR LF pair counts as one
/// break (never becomes two). Returns the input unchanged (borrowed copy
/// avoided by the caller if `target` already matches and the text is uniform).
pub fn convert(text: &str, target: Eol) -> String {
    let t = target.as_str();
    let mut out = String::with_capacity(text.len() + text.len() / 16);
    let b = text.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\n' => {
                out.push_str(&text[start..i]);
                out.push_str(t);
                i += 1;
                start = i;
            }
            b'\r' => {
                out.push_str(&text[start..i]);
                out.push_str(t);
                i += if b.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
                start = i;
            }
            _ => i += 1,
        }
    }
    out.push_str(&text[start..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_counts_each_style() {
        let s = scan_str("a\r\nb\nc\rd");
        assert_eq!(s.stats, EolStats { lf: 1, crlf: 1, cr: 1 });
        assert!(s.stats.is_mixed());
        assert_eq!(s.first, Some(Eol::CrLf));
    }

    #[test]
    fn crlf_is_one_break() {
        let s = scan_str("a\r\nb\r\n");
        assert_eq!(s.stats, EolStats { lf: 0, crlf: 2, cr: 0 });
        assert!(!s.stats.is_mixed());
    }

    #[test]
    fn lone_cr_and_trailing_cr() {
        let s = scan_str("a\rb\r");
        assert_eq!(s.stats.cr, 2);
        assert_eq!(s.dominant(), Some(Eol::Cr));
    }

    #[test]
    fn no_breaks_has_no_dominant() {
        let s = scan_str("abc");
        assert_eq!(s.dominant(), None);
        assert_eq!(s.first, None);
    }

    #[test]
    fn tie_prefers_first_in_file() {
        let s = scan_str("a\nb\r\nc");
        assert_eq!(s.stats.lf, 1);
        assert_eq!(s.stats.crlf, 1);
        assert_eq!(s.dominant(), Some(Eol::Lf));
        let s = scan_str("a\r\nb\nc");
        assert_eq!(s.dominant(), Some(Eol::CrLf));
    }

    #[test]
    fn dominant_by_count() {
        let s = scan_str("a\nb\nc\r\nd");
        assert_eq!(s.dominant(), Some(Eol::Lf));
    }

    #[test]
    fn convert_never_doubles_crlf() {
        assert_eq!(convert("a\r\nb", Eol::Lf), "a\nb");
        assert_eq!(convert("a\r\nb", Eol::Cr), "a\rb");
        assert_eq!(convert("a\nb\rc\r\nd", Eol::CrLf), "a\r\nb\r\nc\r\nd");
    }

    #[test]
    fn convert_keeps_text_and_trailing_break() {
        assert_eq!(convert("ä\n€\n", Eol::CrLf), "ä\r\n€\r\n");
        assert_eq!(convert("no break", Eol::CrLf), "no break");
        assert_eq!(convert("", Eol::Lf), "");
    }

    #[test]
    fn platform_matches_cfg() {
        assert_eq!(Eol::platform() == Eol::CrLf, cfg!(windows));
    }
}
