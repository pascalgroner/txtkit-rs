//! "Check new version": reads a small public JSON file, e.g.
//! `{"version": "0.2.0", "url": "https://github.com/…/releases/latest", "notes": "…"}`.
//! The download uses the system `curl` (shipped with Windows 10+ and macOS), so no HTTP stack is
//! built into the program; nothing about the user or the documents is sent.

use serde::Deserialize;

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct Reply {
    pub version: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub notes: String,
}

/// `1.2.3`, `v1.2`, `0.3.0-beta` -> numbers (a suffix after `-` or `+` is ignored).
pub fn parse_version(s: &str) -> Option<Vec<u32>> {
    let core = s.trim().trim_start_matches(['v', 'V']).split(['-', '+']).next()?;
    let parts: Option<Vec<u32>> = core.split('.').map(|p| p.parse().ok()).collect();
    parts.filter(|p| !p.is_empty())
}

/// True when `remote` is a higher version than `local`.
pub fn is_newer(remote: &str, local: &str) -> bool {
    let (Some(mut r), Some(mut l)) = (parse_version(remote), parse_version(local)) else { return false };
    let n = r.len().max(l.len());
    r.resize(n, 0);
    l.resize(n, 0);
    r > l
}

pub fn parse_reply(json: &str) -> Result<Reply, String> {
    let r: Reply = serde_json::from_str(json).map_err(|e| format!("The version file is not valid: {e}"))?;
    if parse_version(&r.version).is_none() {
        return Err(format!("The version file has no usable version ({:?})", r.version));
    }
    Ok(r)
}

/// Download `url` (https only) with a short timeout.
pub fn fetch(url: &str) -> Result<String, String> {
    if !url.starts_with("https://") {
        return Err("The update address must start with https://".into());
    }
    let mut cmd = std::process::Command::new(crate::platform::system_tool("curl"));
    cmd.args(["-fsSL", "--max-time", "4", "--max-filesize", "65536", url]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    let out = cmd.output().map_err(|e| format!("curl could not be started ({e})"))?;
    if !out.status.success() {
        return Err("The version file could not be downloaded (offline, or it does not exist yet)".into());
    }
    String::from_utf8(out.stdout).map_err(|_| "The version file is not text".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("v1.0", "0.9.9"));
        assert!(is_newer("1.0.1", "1.0"));
        assert!(!is_newer("1.0.0", "1.0"));
        assert!(!is_newer("0.0.1", "0.0.1"));
        assert!(!is_newer("0.0.1", "0.1.0"));
        assert!(!is_newer("garbage", "0.0.1"));
        assert_eq!(parse_version("2.1.0-beta+7"), Some(vec![2, 1, 0]));
        assert_eq!(parse_version(""), None);
    }

    #[test]
    fn replies_are_validated() {
        let r = parse_reply(r#"{"version":"0.2.0","url":"https://x.y/r"}"#).unwrap();
        assert_eq!((r.version.as_str(), r.url.as_str(), r.notes.as_str()), ("0.2.0", "https://x.y/r", ""));
        assert!(parse_reply("not json").is_err());
        assert!(parse_reply(r#"{"version":"soon"}"#).is_err());
        assert!(parse_reply(r#"{"url":"x"}"#).is_err());
    }

    #[test]
    fn only_https_is_fetched() {
        assert!(fetch("http://example.com/v.json").is_err());
        assert!(fetch("file:///etc/passwd").is_err());
    }
}
