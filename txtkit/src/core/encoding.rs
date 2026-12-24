//! Layered encoding detection and lossless decode/encode.
//!
//! Order (first decisive layer wins):
//! BOM, user override (handled by the caller), tags in the first and last
//! 512 bytes, strict UTF-8, UTF-16 without BOM (NUL pattern), chardetng, default.
//!
//! Implementation note: a UTF-16 text made of ASCII characters is also valid
//! UTF-8 (every other byte is NUL), so the NUL-pattern test runs *before*
//! the UTF-8 validity layer and only accepts a clear UTF-16 pattern.
//! UTF-32 is not supported yet (TODO, tracked in the feature plan).

use encoding_rs::{Encoding, UTF_16BE, UTF_16LE, UTF_8};

/// Byte order mark found (and to be written again) for a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bom {
    None,
    Utf8,
    Utf16Le,
    Utf16Be,
}

impl Bom {
    pub const fn bytes(self) -> &'static [u8] {
        match self {
            Bom::None => &[],
            Bom::Utf8 => &[0xEF, 0xBB, 0xBF],
            Bom::Utf16Le => &[0xFF, 0xFE],
            Bom::Utf16Be => &[0xFE, 0xFF],
        }
    }
}

/// How the encoding was decided (shown in the status bar).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodingOrigin {
    Bom,
    Override,
    Tag,
    Utf8Valid,
    Ascii,
    Utf16Pattern,
    Guessed,
    Default,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Detection {
    pub encoding: &'static Encoding,
    pub bom: Bom,
    pub origin: EncodingOrigin,
}

/// Detection forced by the user ("Reload as ..."): keeps a BOM only if it matches `enc`.
pub fn detect_as(bytes: &[u8], enc: &'static Encoding) -> Detection {
    let bom = match detect_bom(bytes) {
        Some(d) if d.encoding == enc => d.bom,
        _ => Bom::None,
    };
    Detection { encoding: enc, bom, origin: EncodingOrigin::Override }
}

const TAG_WINDOW: usize = 512;
const SAMPLE: usize = 64 * 1024;

/// Detect the encoding of `bytes`. `default` is the user's default encoding (UTF-8 unless changed).
pub fn detect(bytes: &[u8], default: &'static Encoding) -> Detection {
    // 1. BOM
    if let Some(d) = detect_bom(bytes) {
        return d;
    }
    // 3. Tags (the caller handles layer 2, a user override, before calling us).
    if let Some(enc) = find_tag(bytes) {
        // Ignore a tag whose encoding cannot decode the file without errors:
        // the tag is then a lie (copy/paste, wrong header) and later layers decide.
        if decodes_cleanly(bytes, enc) {
            return Detection { encoding: enc, bom: Bom::None, origin: EncodingOrigin::Tag };
        }
    }
    // 5 (before 4, see module docs). UTF-16 without BOM.
    if let Some(enc) = utf16_pattern(bytes) {
        if decodes_cleanly(bytes, enc) {
            return Detection { encoding: enc, bom: Bom::None, origin: EncodingOrigin::Utf16Pattern };
        }
    }
    // 4. Strict UTF-8.
    if bytes.is_ascii() {
        return Detection { encoding: UTF_8, bom: Bom::None, origin: EncodingOrigin::Ascii };
    }
    if std::str::from_utf8(bytes).is_ok() {
        return Detection { encoding: UTF_8, bom: Bom::None, origin: EncodingOrigin::Utf8Valid };
    }
    // 6. Statistical guess on the first 64 KB.
    let sample = &bytes[..bytes.len().min(SAMPLE)];
    let mut det = chardetng::EncodingDetector::new();
    det.feed(sample, bytes.len() <= SAMPLE);
    let guess = det.guess(None, false); // not UTF-8: we already know it is invalid UTF-8
    if guess != UTF_8 {
        return Detection { encoding: guess, bom: Bom::None, origin: EncodingOrigin::Guessed };
    }
    // 7. Fallback.
    Detection { encoding: default, bom: Bom::None, origin: EncodingOrigin::Default }
}

fn detect_bom(bytes: &[u8]) -> Option<Detection> {
    let mk = |encoding, bom| Detection { encoding, bom, origin: EncodingOrigin::Bom };
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        Some(mk(UTF_8, Bom::Utf8))
    } else if bytes.starts_with(&[0xFF, 0xFE]) {
        // TODO: UTF-32 LE starts with FF FE 00 00; not supported yet.
        Some(mk(UTF_16LE, Bom::Utf16Le))
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        Some(mk(UTF_16BE, Bom::Utf16Be))
    } else {
        None
    }
}

fn decodes_cleanly(bytes: &[u8], enc: &'static Encoding) -> bool {
    enc.decode_without_bom_handling_and_without_replacement(bytes).is_some()
}

/// Look for `coding[:=] name`, `encoding="name"` and `charset=name` in the first
/// and last 512 bytes (Emacs/Python coding lines, XML declaration, HTML meta).
pub fn find_tag(bytes: &[u8]) -> Option<&'static Encoding> {
    let head = &bytes[..bytes.len().min(TAG_WINDOW)];
    if let Some(e) = tag_in(head) {
        return Some(e);
    }
    if bytes.len() > TAG_WINDOW {
        let tail = &bytes[bytes.len() - TAG_WINDOW.min(bytes.len())..];
        return tag_in(tail);
    }
    None
}

fn tag_in(window: &[u8]) -> Option<&'static Encoding> {
    let lower: Vec<u8> = window.iter().map(|b| b.to_ascii_lowercase()).collect();
    for key in [&b"coding"[..], &b"charset"[..]] {
        let mut from = 0;
        while let Some(pos) = find_sub(&lower[from..], key) {
            let mut i = from + pos + key.len();
            from = i;
            while i < lower.len() && lower[i] == b' ' {
                i += 1;
            }
            if i >= lower.len() || (lower[i] != b':' && lower[i] != b'=') {
                continue;
            }
            i += 1;
            while i < lower.len() && (lower[i] == b' ' || lower[i] == b'"' || lower[i] == b'\'') {
                i += 1;
            }
            let start = i;
            while i < lower.len() && (lower[i].is_ascii_alphanumeric() || b"-_.".contains(&lower[i])) {
                i += 1;
            }
            if i > start {
                if let Some(enc) = Encoding::for_label(&lower[start..i]) {
                    return Some(enc);
                }
            }
        }
    }
    None
}

fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// UTF-16 without BOM: ASCII-range text has a NUL in every second byte.
fn utf16_pattern(bytes: &[u8]) -> Option<&'static Encoding> {
    let s = &bytes[..bytes.len().min(SAMPLE) & !1];
    if s.len() < 4 {
        return None;
    }
    let pairs = s.len() / 2;
    let (mut even0, mut odd0) = (0usize, 0usize);
    for p in s.as_chunks::<2>().0 {
        even0 += (p[0] == 0) as usize;
        odd0 += (p[1] == 0) as usize;
    }
    let strong = |n: usize| n * 10 >= pairs * 3; // at least 30% of the pairs
    let weak = |n: usize| n * 100 <= pairs * 5; // at most 5%
    if strong(odd0) && weak(even0) {
        Some(UTF_16LE)
    } else if strong(even0) && weak(odd0) {
        Some(UTF_16BE)
    } else {
        None
    }
}

/// Result of decoding.
#[derive(Debug)]
pub struct Decoded {
    pub text: String,
    /// True if malformed input was replaced by U+FFFD (the UI must warn before saving).
    pub had_errors: bool,
}

/// Decode `bytes` with a detection result (the BOM named in `det` is skipped).
pub fn decode(bytes: &[u8], det: &Detection) -> Decoded {
    let body = bytes.strip_prefix(det.bom.bytes()).unwrap_or(bytes);
    if det.encoding == UTF_8 {
        // Fast path: one validation pass; fall back to lossy replacement on error.
        return match std::str::from_utf8(body) {
            Ok(s) => Decoded { text: s.to_owned(), had_errors: false },
            Err(_) => Decoded { text: String::from_utf8_lossy(body).into_owned(), had_errors: true },
        };
    }
    let (text, had_errors) = det.encoding.decode_without_bom_handling(body);
    Decoded { text: text.into_owned(), had_errors }
}

/// Characters the target encoding cannot represent (first few, for the save prompt).
#[derive(Debug, PartialEq, Eq)]
pub struct Unrepresentable {
    pub first: Vec<(usize, char)>,
}

/// Encode `text` for saving. UTF-16 is written by hand because `encoding_rs`
/// has no UTF-16 encoder. Unmappable characters are an error, never silent loss.
pub fn encode(text: &str, enc: &'static Encoding, bom: Bom) -> Result<Vec<u8>, Unrepresentable> {
    let mut out = Vec::with_capacity(text.len() + 3);
    out.extend_from_slice(bom.bytes());
    if enc == UTF_8 {
        out.extend_from_slice(text.as_bytes());
    } else if enc == UTF_16LE {
        for u in text.encode_utf16() {
            out.extend_from_slice(&u.to_le_bytes());
        }
    } else if enc == UTF_16BE {
        for u in text.encode_utf16() {
            out.extend_from_slice(&u.to_be_bytes());
        }
    } else {
        let (bytes, _, had_unmappable) = enc.encode(text);
        if had_unmappable {
            return Err(find_unrepresentable(text, enc));
        }
        out.extend_from_slice(&bytes);
    }
    Ok(out)
}

fn find_unrepresentable(text: &str, enc: &'static Encoding) -> Unrepresentable {
    let mut first = Vec::new();
    let mut buf = [0u8; 4];
    for (i, c) in text.chars().enumerate() {
        if c.is_ascii() {
            continue;
        }
        let (_, _, bad) = enc.encode(c.encode_utf8(&mut buf));
        if bad {
            first.push((i, c));
            if first.len() == 10 {
                break;
            }
        }
    }
    Unrepresentable { first }
}

#[cfg(test)]
mod tests {
    use super::*;
    use encoding_rs::{SHIFT_JIS, WINDOWS_1252};

    fn d(bytes: &[u8]) -> Detection {
        detect(bytes, UTF_8)
    }

    #[test]
    fn bom_beats_everything() {
        let r = d(b"\xEF\xBB\xBFcoding: latin1\nabc");
        assert_eq!((r.encoding, r.bom, r.origin), (UTF_8, Bom::Utf8, EncodingOrigin::Bom));
        let r = d(&[0xFF, 0xFE, b'a', 0]);
        assert_eq!((r.encoding, r.bom), (UTF_16LE, Bom::Utf16Le));
        let r = d(&[0xFE, 0xFF, 0, b'a']);
        assert_eq!((r.encoding, r.bom), (UTF_16BE, Bom::Utf16Be));
    }

    #[test]
    fn ascii_is_utf8_with_ascii_origin() {
        let r = d(b"hello\nworld");
        assert_eq!((r.encoding, r.origin), (UTF_8, EncodingOrigin::Ascii));
        let r = d(b"");
        assert_eq!((r.encoding, r.origin), (UTF_8, EncodingOrigin::Ascii));
    }

    #[test]
    fn valid_utf8_with_multibyte() {
        let r = d("Grüezi €".as_bytes());
        assert_eq!((r.encoding, r.origin), (UTF_8, EncodingOrigin::Utf8Valid));
    }

    #[test]
    fn tag_python_and_xml_and_html() {
        let r = d(b"# -*- coding: windows-1252 -*-\nx = 'caf\xE9'\n");
        assert_eq!((r.encoding, r.origin), (WINDOWS_1252, EncodingOrigin::Tag));
        let r = d(b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><a>\xE9</a>");
        assert_eq!(r.origin, EncodingOrigin::Tag);
        assert_eq!(r.encoding.name(), "windows-1252"); // WHATWG maps iso-8859-1 to windows-1252
        let r = d(b"<meta charset=utf-8>\n<p>ok</p>");
        assert_eq!((r.encoding, r.origin), (UTF_8, EncodingOrigin::Tag));
    }

    #[test]
    fn tag_in_last_512_bytes() {
        let mut v = vec![b'x'; 2000];
        v.extend_from_slice(b"\n# vim: set fileencoding=windows-1252 :\n");
        // "fileencoding=" contains "coding="
        assert_eq!(d(&v).origin, EncodingOrigin::Tag);
    }

    #[test]
    fn lying_tag_is_ignored() {
        // Tag says UTF-8 but the bytes are invalid UTF-8 -> later layers decide.
        let r = d(b"# coding: utf-8\ncaf\xE9 cr\xE8me br\xFBl\xE9e\n");
        assert_ne!(r.origin, EncodingOrigin::Tag);
    }

    #[test]
    fn utf16_without_bom() {
        let le: Vec<u8> = "Hello world, this is UTF-16".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let r = d(&le);
        assert_eq!((r.encoding, r.origin), (UTF_16LE, EncodingOrigin::Utf16Pattern));
        let be: Vec<u8> = "Hello world, this is UTF-16".encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
        let r = d(&be);
        assert_eq!((r.encoding, r.origin), (UTF_16BE, EncodingOrigin::Utf16Pattern));
    }

    #[test]
    fn legacy_bytes_are_guessed_not_utf8() {
        let r = d(b"Caf\xE9 cr\xE8me br\xFBl\xE9e et cr\xEApes \xE0 la fran\xE7aise");
        assert_eq!(r.origin, EncodingOrigin::Guessed);
        assert_ne!(r.encoding, UTF_8);
    }

    #[test]
    fn decode_strips_bom_and_roundtrips() {
        for (bytes, label) in [
            (b"\xEF\xBB\xBFcaf\xC3\xA9\r\nx".to_vec(), "utf8 bom"),
            (b"caf\xC3\xA9\nx".to_vec(), "utf8"),
            (vec![0xFF, 0xFE, b'a', 0, 0xE9, 0, b'\r', 0, b'\n', 0], "utf16le bom"),
            (vec![0xFE, 0xFF, 0, b'a', 0, 0xE9, 0, b'\n'], "utf16be bom"),
        ] {
            let det = d(&bytes);
            let dec = decode(&bytes, &det);
            assert!(!dec.had_errors, "{label}");
            let back = encode(&dec.text, det.encoding, det.bom).unwrap();
            assert_eq!(back, bytes, "round trip {label}");
        }
    }

    #[test]
    fn windows_1252_round_trip_all_bytes() {
        // Every byte value must survive decode+encode in windows-1252 (WHATWG maps all 256).
        let bytes: Vec<u8> = (0u8..=255).collect();
        let det = Detection { encoding: WINDOWS_1252, bom: Bom::None, origin: EncodingOrigin::Override };
        let dec = decode(&bytes, &det);
        assert!(!dec.had_errors);
        assert_eq!(encode(&dec.text, WINDOWS_1252, Bom::None).unwrap(), bytes);
    }

    #[test]
    fn unrepresentable_is_an_error_with_offenders() {
        let err = encode("ok \u{20AC} \u{4E2D}", WINDOWS_1252, Bom::None);
        // the euro sign exists in windows-1252, the CJK character does not
        let e = err.unwrap_err();
        assert_eq!(e.first, vec![(5, '\u{4E2D}')]);
        assert!(encode("abc \u{3042}", SHIFT_JIS, Bom::None).is_ok());
    }

    #[test]
    fn invalid_bytes_report_errors() {
        let det = Detection { encoding: UTF_8, bom: Bom::None, origin: EncodingOrigin::Override };
        let dec = decode(b"a\xFFb", &det);
        assert!(dec.had_errors);
        assert!(dec.text.contains('\u{FFFD}'));
    }
}
