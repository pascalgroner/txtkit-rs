//! Small operating system helpers: system tools, random numbers, local time.

/// A program that ships with the system, by its full path, so a file of the same name beside
/// this program or early in `PATH` is never started instead.
#[cfg(windows)]
pub fn system_tool(name: &str) -> std::path::PathBuf {
    let root = std::env::var_os("SystemRoot").map_or_else(|| std::path::PathBuf::from(r"C:\Windows"), std::path::PathBuf::from);
    root.join("System32").join(format!("{name}.exe"))
}

#[cfg(not(windows))]
pub fn system_tool(name: &str) -> std::path::PathBuf {
    let dirs = ["/usr/bin", "/bin", "/usr/local/bin"];
    let found = dirs.iter().map(|d| std::path::Path::new(d).join(name)).find(|p| p.is_file());
    found.unwrap_or_else(|| std::path::Path::new(dirs[0]).join(name))
}

/// Random bytes from the operating system, fit for a secret.
#[cfg(windows)]
pub fn random_bytes(buf: &mut [u8]) -> std::io::Result<()> {
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptGenRandom(algorithm: *mut std::ffi::c_void, buffer: *mut u8, len: u32, flags: u32) -> i32;
    }
    const USE_SYSTEM_PREFERRED_RNG: u32 = 2;
    // SAFETY: pointer and length describe `buf`; with this flag no algorithm handle is passed.
    let status = unsafe { BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32, USE_SYSTEM_PREFERRED_RNG) };
    if status == 0 { Ok(()) } else { Err(std::io::Error::other("the system gave no random numbers")) }
}

#[cfg(not(windows))]
pub fn random_bytes(buf: &mut [u8]) -> std::io::Result<()> {
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, buf)
}

/// Local date and time as "2026-12-10 08:15" for the Insert Date/Time command.
#[cfg(windows)]
pub fn local_stamp() -> String {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        millis: u16,
    }
    extern "system" {
        fn GetLocalTime(t: *mut SystemTime);
    }
    let mut t = SystemTime::default();
    // SAFETY: GetLocalTime only writes the struct we pass, which has the SYSTEMTIME layout.
    unsafe { GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute)
}

#[cfg(not(windows))]
pub fn local_stamp() -> String {
    crate::applog::timestamp().chars().take(16).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nfr5_system_tools_by_full_path_and_random_bytes() {
        assert!(system_tool("curl").is_absolute() && system_tool("curl").is_file());
        let (mut a, mut b) = ([0u8; 16], [0u8; 16]);
        random_bytes(&mut a).unwrap();
        random_bytes(&mut b).unwrap();
        assert!(a != b && a != [0u8; 16]);
    }
}
