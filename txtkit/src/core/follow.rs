//! Follow mode (tail -f): detect text appended to a file by another process.
//!
//! Polling instead of OS notifications: it works on network drives and for
//! writers that keep the file open, and costs one `metadata` call per tick.
//! A streaming decoder carries partial multi-byte sequences (and UTF-16 units)
//! across reads, so a write that stops mid-character never produces garbage.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use encoding_rs::{Decoder, Encoding};

/// Most bytes read in one poll; a log that grew far more is caught up over the next polls.
const MAX_CHUNK: u64 = 4 << 20;

#[derive(Debug, PartialEq, Eq)]
pub enum Poll {
    /// Nothing new.
    Idle,
    /// New text decoded from the appended bytes.
    Appended(String),
    /// The file became shorter (rotation, truncate): the caller should reload it.
    Truncated,
}

pub struct Follower {
    path: PathBuf,
    offset: u64,
    decoder: Decoder,
}

impl Follower {
    /// `offset` is the byte length of the file as it was loaded into the document.
    pub fn new(path: &Path, offset: u64, encoding: &'static Encoding) -> Self {
        Follower { path: path.to_path_buf(), offset, decoder: encoding.new_decoder_without_bom_handling() }
    }

    pub fn offset(&self) -> u64 {
        self.offset
    }

    pub fn poll(&mut self) -> io::Result<Poll> {
        let len = std::fs::metadata(&self.path)?.len();
        if len < self.offset {
            return Ok(Poll::Truncated);
        }
        if len == self.offset {
            return Ok(Poll::Idle);
        }
        let mut f = File::open(&self.path)?;
        f.seek(SeekFrom::Start(self.offset))?;
        let take = (len - self.offset).min(MAX_CHUNK);
        let mut buf = Vec::with_capacity(take as usize);
        f.take(take).read_to_end(&mut buf)?;
        self.offset += buf.len() as u64;
        let mut out = String::with_capacity(buf.len() + 4);
        let mut input = &buf[..];
        loop {
            let (res, read, _) = self.decoder.decode_to_string(input, &mut out, false);
            input = &input[read..];
            match res {
                encoding_rs::CoderResult::InputEmpty => break,
                encoding_rs::CoderResult::OutputFull => out.reserve(input.len() + 16),
            }
        }
        Ok(if out.is_empty() { Poll::Idle } else { Poll::Appended(out) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("txtkit_follow_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("log.txt")
    }

    #[test]
    fn reports_appended_text_and_truncation() {
        let p = scratch("basic");
        std::fs::write(&p, "one\n").unwrap();
        let mut f = Follower::new(&p, 4, encoding_rs::UTF_8);
        assert_eq!(f.poll().unwrap(), Poll::Idle);
        let mut w = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        w.write_all(b"two\nthree\n").unwrap();
        assert_eq!(f.poll().unwrap(), Poll::Appended("two\nthree\n".into()));
        assert_eq!(f.poll().unwrap(), Poll::Idle);
        std::fs::write(&p, "x").unwrap();
        assert_eq!(f.poll().unwrap(), Poll::Truncated);
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }

    #[test]
    fn split_multibyte_character_is_carried_over() {
        let p = scratch("split");
        std::fs::write(&p, "").unwrap();
        let mut f = Follower::new(&p, 0, encoding_rs::UTF_8);
        let euro = "€".as_bytes(); // 3 bytes
        let mut w = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        w.write_all(&euro[..2]).unwrap();
        assert_eq!(f.poll().unwrap(), Poll::Idle);
        w.write_all(&euro[2..]).unwrap();
        assert_eq!(f.poll().unwrap(), Poll::Appended("€".into()));
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }

    #[test]
    fn utf16_odd_byte_split() {
        let p = scratch("u16");
        std::fs::write(&p, "").unwrap();
        let mut f = Follower::new(&p, 0, encoding_rs::UTF_16LE);
        let mut w = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        w.write_all(b"h").unwrap();
        assert_eq!(f.poll().unwrap(), Poll::Idle);
        w.write_all(&[0, b'i', 0]).unwrap();
        assert_eq!(f.poll().unwrap(), Poll::Appended("hi".into()));
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }

    #[test]
    fn nfr1_much_new_text_is_read_in_chunks() {
        let p = scratch("chunks");
        std::fs::write(&p, vec![b'a'; MAX_CHUNK as usize + 10]).unwrap();
        let mut f = Follower::new(&p, 0, encoding_rs::UTF_8);
        let len = |poll: Poll| if let Poll::Appended(t) = poll { t.len() as u64 } else { 0 };
        assert_eq!(len(f.poll().unwrap()), MAX_CHUNK);
        assert_eq!(len(f.poll().unwrap()), 10);
        assert_eq!(f.poll().unwrap(), Poll::Idle);
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }
}
