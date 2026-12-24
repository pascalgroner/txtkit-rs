//! Document buffer: a rope plus the metadata needed for a lossless round trip.
//!
//! The buffer keeps the file's own line endings (no normalization on load).
//! `to_bytes` with `SavePolicy::KeepSource` therefore reproduces the original
//! bytes for an unmodified document, including mixed line endings and BOM.

use encoding_rs::{Encoding, UTF_8};
use ropey::Rope;

use super::encoding::{self, Bom, EncodingOrigin, Unrepresentable};
use super::eol::{self, Eol};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavePolicy {
    KeepSource,
    Convert(Eol),
}

#[derive(Clone, Debug)]
pub struct DocMeta {
    pub encoding: &'static Encoding,
    pub bom: Bom,
    pub origin: EncodingOrigin,
    /// Dominant line ending (used for new lines typed by the user).
    pub eol: Eol,
    pub mixed_eol: bool,
    /// Malformed bytes were replaced on load; saving would lose data.
    pub had_decode_errors: bool,
}

impl Default for DocMeta {
    fn default() -> Self {
        DocMeta {
            encoding: UTF_8,
            bom: Bom::None,
            origin: EncodingOrigin::Default,
            eol: Eol::platform(),
            mixed_eol: false,
            had_decode_errors: false,
        }
    }
}

pub struct Document {
    pub rope: Rope,
    pub meta: DocMeta,
}

impl Document {
    pub fn new() -> Self {
        Document { rope: Rope::new(), meta: DocMeta::default() }
    }

    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self::from_bytes_with_default(bytes, UTF_8)
    }

    pub fn from_bytes_with_default(bytes: &[u8], default: &'static Encoding) -> Self {
        Self::from_detection(bytes, encoding::detect(bytes, default))
    }

    /// Decode with an encoding chosen by the user instead of detection.
    pub fn from_bytes_as(bytes: &[u8], enc: &'static Encoding) -> Self {
        Self::from_detection(bytes, encoding::detect_as(bytes, enc))
    }

    fn from_detection(bytes: &[u8], det: encoding::Detection) -> Self {
        let dec = encoding::decode(bytes, &det);
        let scan = eol::scan_str(&dec.text);
        let meta = DocMeta {
            encoding: det.encoding,
            bom: det.bom,
            origin: det.origin,
            eol: scan.dominant().unwrap_or_else(Eol::platform),
            mixed_eol: scan.stats.is_mixed(),
            had_decode_errors: dec.had_errors,
        };
        Document { rope: Rope::from_str(&dec.text), meta }
    }

    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn to_bytes(&self, policy: SavePolicy) -> Result<Vec<u8>, Unrepresentable> {
        let text = self.text();
        let text = match policy {
            SavePolicy::KeepSource => text,
            SavePolicy::Convert(target) => eol::convert(&text, target),
        };
        encoding::encode(&text, self.meta.encoding, self.meta.bom)
    }
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn round_trip(bytes: &[u8]) {
        let doc = Document::from_bytes(bytes);
        assert_eq!(doc.to_bytes(SavePolicy::KeepSource).unwrap(), bytes);
    }

    #[test]
    fn keep_source_round_trip_basic_cases() {
        for b in [
            &b""[..],
            b"abc",
            b"a\nb\n",
            b"a\r\nb\r\n",
            b"a\rb\r",
            b"a\nb\r\nc\rd", // mixed
            b"\xEF\xBB\xBFcaf\xC3\xA9\r\n",
            "Grüezi €\n".as_bytes(),
        ] {
            round_trip(b);
        }
    }

    #[test]
    fn utf16_round_trip() {
        let mut le = vec![0xFF, 0xFE];
        le.extend("a\r\nb\n€".encode_utf16().flat_map(|u| u.to_le_bytes()));
        round_trip(&le);
        let mut be = vec![0xFE, 0xFF];
        be.extend("a\r\nb".encode_utf16().flat_map(|u| u.to_be_bytes()));
        round_trip(&be);
    }

    #[test]
    fn legacy_encoding_round_trip() {
        round_trip(b"# coding: windows-1252\ncaf\xE9 cr\xE8me\r\n");
    }

    #[test]
    fn mixed_stays_mixed_after_append() {
        let mut doc = Document::from_bytes(b"a\nb\r\nc");
        assert!(doc.meta.mixed_eol);
        let end = doc.rope.len_chars();
        doc.rope.insert(end, "!\n");
        assert_eq!(doc.to_bytes(SavePolicy::KeepSource).unwrap(), b"a\nb\r\nc!\n");
    }

    #[test]
    fn convert_policy_changes_all_breaks() {
        let doc = Document::from_bytes(b"a\nb\r\nc\rd");
        assert_eq!(doc.to_bytes(SavePolicy::Convert(Eol::Lf)).unwrap(), b"a\nb\nc\nd");
        assert_eq!(doc.to_bytes(SavePolicy::Convert(Eol::CrLf)).unwrap(), b"a\r\nb\r\nc\r\nd");
    }

    #[test]
    fn u2028_does_not_split_lines() {
        let doc = Document::from_bytes("a\u{2028}b\u{85}c\u{0B}d\u{0C}e\nf".as_bytes());
        assert_eq!(doc.line_count(), 2, "only \\n, \\r\\n and \\r are line breaks");
    }

    #[test]
    fn lone_cr_is_a_break_and_crlf_is_one() {
        assert_eq!(Document::from_bytes(b"a\rb").line_count(), 2);
        assert_eq!(Document::from_bytes(b"a\r\nb").line_count(), 2);
    }

    proptest! {
        #[test]
        fn utf8_text_round_trips(s in "[a-zA-Z0-9 \u{e9}\u{20ac}\u{4e2d}\r\n]{0,200}") {
            round_trip(s.as_bytes());
        }

        #[test]
        fn convert_never_changes_line_count(s in "[a-z\r\n]{0,100}") {
            let before = Document::from_bytes(s.as_bytes()).line_count();
            for t in [Eol::Lf, Eol::CrLf, Eol::Cr] {
                let c = eol::convert(&s, t);
                prop_assert_eq!(Document::from_bytes(c.as_bytes()).line_count(), before);
            }
        }
    }
}
