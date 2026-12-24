//! File saving: write to a temporary file next to the target, flush to disk,
//! then replace the target. A crash or full disk never leaves a half-written file.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

/// Read a whole file in 4 MiB chunks, publishing the byte count in `progress`
/// so a UI thread can show a progress bar. Returns the bytes and the modification time.
pub fn read_file(path: &Path, progress: &AtomicU64) -> io::Result<(Vec<u8>, Option<SystemTime>)> {
    let mut f = File::open(path)?;
    let meta = f.metadata()?;
    let mut buf = Vec::with_capacity(meta.len() as usize);
    let mut chunk = vec![0u8; 4 << 20];
    loop {
        let n = f.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        progress.store(buf.len() as u64, Ordering::Relaxed);
    }
    Ok((buf, meta.modified().ok()))
}

/// Replace `path` with `bytes` atomically. Symlinks are followed so the link survives.
/// If a temporary file cannot be created beside the target (read-only folder), the
/// error is returned and the original is untouched.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace(path, bytes, false)
}

/// [`atomic_write`] for the program's own files (backups, session, settings, instance file):
/// on Linux and macOS only the owner can read them.
pub fn atomic_write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace(path, bytes, true)
}

/// Create a folder of the program's own; on Linux and macOS only the owner can enter it.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn replace(path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
    let target = match fs::canonicalize(path) {
        Ok(p) => p,
        Err(e) if e.kind() == io::ErrorKind::NotFound => path.to_path_buf(),
        Err(e) => return Err(e),
    };
    let dir = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let name = target.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let existing = fs::metadata(&target).ok();
    // The copy of a restricted file must not be readable by more people while it is written.
    let (tmp, mut f) = create_temp(dir, &name.to_string_lossy(), private || existing.is_some(), random)?;

    let result = (|| {
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        // Keep the permissions (read-only flag etc.) of an existing target.
        if let Some(meta) = existing.filter(|_| !(private && cfg!(unix))) {
            fs::set_permissions(&tmp, meta.permissions())?;
        }
        fs::rename(&tmp, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// A new temporary file beside the target. Its name cannot be guessed and an existing file or
/// link of that name is never opened, so nobody can redirect the write in a shared folder.
fn create_temp(dir: &Path, name: &str, owner_only: bool, mut random: impl FnMut() -> u64) -> io::Result<(PathBuf, File)> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if owner_only {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = owner_only;
    let short: String = name.chars().take(48).collect(); // long names stay within the limit
    let mut tries = 0;
    loop {
        let tmp = dir.join(format!(".{short}.{:016x}.tmp", random()));
        match options.open(&tmp) {
            Ok(f) => return Ok((tmp, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && tries < 8 => tries += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Unpredictable enough for a file name (each call has its own randomly keyed hasher).
fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("txtkit_test_{}_{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn read_file_reports_progress_and_content() {
        let d = scratch("read");
        let p = d.join("r.txt");
        fs::write(&p, vec![b'a'; 5 << 20]).unwrap();
        let progress = AtomicU64::new(0);
        let (bytes, mtime) = read_file(&p, &progress).unwrap();
        assert_eq!(bytes.len(), 5 << 20);
        assert_eq!(progress.load(Ordering::Relaxed), 5 << 20);
        assert!(mtime.is_some());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn creates_and_replaces_without_leftovers() {
        let d = scratch("atomic");
        let p = d.join("a.txt");
        atomic_write(&p, b"one").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"one");
        atomic_write(&p, b"two two").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two two");
        let names: Vec<_> = fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names.len(), 1, "temp file left behind: {names:?}");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn missing_directory_is_an_error_and_target_untouched() {
        let d = scratch("missing");
        let p = d.join("no_such_dir").join("a.txt");
        assert!(atomic_write(&p, b"x").is_err());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn nfr2_temp_file_never_opens_something_already_there() {
        let d = scratch("planted");
        let planted = d.join(format!(".a.txt.{:016x}.tmp", 7));
        fs::write(&planted, b"keep").unwrap();
        let mut next = 6;
        let (tmp, _f) = create_temp(&d, "a.txt", false, || {
            next += 1;
            next
        })
        .unwrap();
        assert_ne!(tmp, planted);
        assert_eq!(fs::read(&planted).unwrap(), b"keep");
        assert!(create_temp(&d, "a.txt", false, || 7).is_err(), "gives up instead of opening it");
        fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn nfr5_own_files_are_private_and_documents_keep_their_rights() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let d = scratch("rights");
        create_private_dir(&d.join("own")).unwrap();
        assert_eq!(mode(&d.join("own")), 0o700);
        let own = d.join("own/session.json");
        fs::write(&own, b"old").unwrap();
        fs::set_permissions(&own, fs::Permissions::from_mode(0o644)).unwrap();
        atomic_write_private(&own, b"new").unwrap();
        assert_eq!(mode(&own), 0o600);
        let doc = d.join("doc.txt");
        fs::write(&doc, b"old").unwrap();
        fs::set_permissions(&doc, fs::Permissions::from_mode(0o640)).unwrap();
        atomic_write(&doc, b"new").unwrap();
        assert_eq!(mode(&doc), 0o640);
        fs::remove_dir_all(&d).unwrap();
    }
}
