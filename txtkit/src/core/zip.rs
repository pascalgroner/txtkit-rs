//! A small zip reader and writer: stored and deflate entries, no zip64, no encryption.
//! Used for Excel files and the help archive.

use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec_with_limit;

/// Why a zip file could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No zip file, or its directory is broken.
    NotZip,
    /// Entries over 4 GB (zip64) are not supported.
    TooLarge,
    /// An entry could not be unpacked or is larger than the limit.
    Damaged,
    /// An entry uses a compression other than stored or deflate.
    Method,
}

/// One entry of the central directory.
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    method: usize,
    packed: usize,
    local: usize,
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *t = c;
    }
    !data.iter().fold(!0u32, |c, &b| table[((c ^ u32::from(b)) & 0xff) as usize] ^ (c >> 8))
}

/// A zip file with these entries, deflated.
pub fn write(parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in parts {
        let packed = compress_to_vec(data, 6);
        let (crc, offset) = (crc32(data), out.len() as u32);
        let common = |v: &mut Vec<u8>| {
            v.extend(20u16.to_le_bytes()); // version needed
            v.extend(0u16.to_le_bytes()); // flags
            v.extend(8u16.to_le_bytes()); // deflate
            v.extend(0u16.to_le_bytes()); // time
            v.extend(0x21u16.to_le_bytes()); // date: 1980-01-01
            v.extend(crc.to_le_bytes());
            v.extend((packed.len() as u32).to_le_bytes());
            v.extend((data.len() as u32).to_le_bytes());
            v.extend((name.len() as u16).to_le_bytes());
        };
        out.extend(0x0403_4b50u32.to_le_bytes());
        common(&mut out);
        out.extend(0u16.to_le_bytes()); // extra length
        out.extend(name.as_bytes());
        out.extend(&packed);
        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend(20u16.to_le_bytes()); // version made by
        common(&mut central);
        central.extend([0u8; 8]); // extra, comment, disk, internal attributes
        central.extend(0u32.to_le_bytes()); // external attributes
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let (start, size) = (out.len() as u32, central.len() as u32);
    out.extend(central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((parts.len() as u16).to_le_bytes());
    out.extend((parts.len() as u16).to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

fn u16_at(b: &[u8], i: usize) -> Option<usize> {
    Some(usize::from(u16::from_le_bytes(b.get(i..i.checked_add(2)?)?.try_into().ok()?)))
}

fn u32_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i.checked_add(4)?)?.try_into().ok()?) as usize)
}

/// The entries of the central directory, in file order.
pub fn list(zip: &[u8]) -> Result<Vec<Entry>, Error> {
    use Error::NotZip as BAD;
    let end = (0..zip.len().saturating_sub(21)).rev().take(70_000).find(|&i| u32_at(zip, i) == Some(0x0605_4b50)).ok_or(BAD)?;
    let (count, mut at) = (u16_at(zip, end + 10).ok_or(BAD)?, u32_at(zip, end + 16).ok_or(BAD)?);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if u32_at(zip, at) != Some(0x0201_4b50) {
            return Err(BAD);
        }
        let (method, packed, size) = (u16_at(zip, at + 10).ok_or(BAD)?, u32_at(zip, at + 20).ok_or(BAD)?, u32_at(zip, at + 24).ok_or(BAD)?);
        let (n, e, c) = (u16_at(zip, at + 28).ok_or(BAD)?, u16_at(zip, at + 30).ok_or(BAD)?, u16_at(zip, at + 32).ok_or(BAD)?);
        let local = u32_at(zip, at + 42).ok_or(BAD)?;
        let name = zip.get(at + 46..at + 46 + n).ok_or(BAD)?;
        at += 46 + n + e + c;
        if packed == 0xffff_ffff || size == 0xffff_ffff || local == 0xffff_ffff {
            return Err(Error::TooLarge);
        }
        out.push(Entry { name: String::from_utf8_lossy(name).into_owned(), method, packed, local });
    }
    Ok(out)
}

/// The unpacked bytes of one entry, at most `limit` bytes.
pub fn read(zip: &[u8], entry: &Entry, limit: usize) -> Result<Vec<u8>, Error> {
    use Error::NotZip as BAD;
    if u32_at(zip, entry.local) != Some(0x0403_4b50) {
        return Err(BAD);
    }
    let start = entry.local + 30 + u16_at(zip, entry.local + 26).ok_or(BAD)? + u16_at(zip, entry.local + 28).ok_or(BAD)?;
    let data = zip.get(start..start + entry.packed).ok_or(BAD)?;
    match entry.method {
        0 if data.len() <= limit => Ok(data.to_vec()),
        0 => Err(Error::Damaged),
        8 => decompress_to_vec_with_limit(data, limit).map_err(|_| Error::Damaged),
        _ => Err(Error::Method),
    }
}

/// The named entry, unpacked; `None` when the file has no such entry.
pub fn part(zip: &[u8], wanted: &str, limit: usize) -> Result<Option<Vec<u8>>, Error> {
    match list(zip)?.iter().find(|e| e.name == wanted) {
        Some(e) => read(zip, e, limit).map(Some),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn writes_lists_and_reads_back() {
        let big = "abc ".repeat(5000).into_bytes();
        let z = write(&[("a.txt", b"hello".to_vec()), ("dir/b.bin", big.clone())]);
        let names: Vec<_> = list(&z).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["a.txt", "dir/b.bin"]);
        assert_eq!(part(&z, "a.txt", 100).unwrap().unwrap(), b"hello");
        assert_eq!(part(&z, "dir/b.bin", 1 << 20).unwrap().unwrap(), big);
        assert_eq!(part(&z, "missing", 100).unwrap(), None);
        assert_eq!(part(&z, "dir/b.bin", 100), Err(Error::Damaged));
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(list(b"hello").unwrap_err(), Error::NotZip);
        let mut z = write(&[("a", b"x".to_vec())]);
        let n = z.len();
        z.truncate(n - 30);
        assert!(list(&z).is_err());
    }
}
