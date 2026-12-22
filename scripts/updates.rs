//! Check public release metadata only, never fetch or launch an executable.
use std::{env, path::PathBuf, process::Command, sync::mpsc, thread};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
const API: &str = "https://api.github.com/repos/WhitefoxQAQ/frame-finger-tuning/releases/latest";
pub const PAGE: &str = "https://github.com/WhitefoxQAQ/frame-finger-tuning/releases/latest";

fn version(v: &str) -> Option<[u32; 3]> {
    let mut parts = v.strip_prefix('v').unwrap_or(v).split('.');
    let mut result = [0; 3];
    for part in &mut result {
        let s = parts.next()?;
        if s.len() > 6 || !s.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *part = s.parse().ok()?;
    }
    parts.next().is_none().then_some(result)
}
fn release(data: &[u8], local: &str) -> Result<Option<String>, ()> {
    let v: serde_json::Value = serde_json::from_slice(data).map_err(|_| ())?;
    if v["draft"] != false || v["prerelease"] != false {
        return Err(());
    }
    let tag = v["tag_name"].as_str().ok_or(())?;
    Ok((version(tag).ok_or(())? > version(local).ok_or(())?)
        .then(|| tag.trim_start_matches('v').to_string()))
}
fn query() -> Result<Option<String>, ()> {
    #[cfg(windows)]
    let mut cmd = {
        let system = PathBuf::from(env::var_os("SystemRoot").ok_or(())?);
        if !system.is_absolute() {
            return Err(());
        }
        let mut c = Command::new(system.join("System32/curl.exe"));
        c.creation_flags(0x08000000);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = Command::new("curl");
    let response = cmd
        .args([
            "--disable",
            "--silent",
            "--fail",
            "--connect-timeout",
            "4",
            "--max-time",
            "9",
            "--max-filesize",
            "524288",
            "--user-agent",
            "FrameFingerTuning",
            "--header",
            "Accept: application/vnd.github+json",
            API,
        ])
        .output()
        .map_err(|_| ())?;
    if !response.status.success() {
        return Err(());
    }
    release(&response.stdout, env!("CARGO_PKG_VERSION"))
}
pub fn check() -> mpsc::Receiver<Result<Option<String>, ()>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(query());
    });
    rx
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        for (tag, expected) in [
            ("v1.0.0", None),
            ("1.0.1", None),
            ("v1.0.10", Some("1.0.10")),
            ("v2.0.0", Some("2.0.0")),
        ] {
            let mut obj = serde_json::json!({"tag_name":tag,"draft":false,"prerelease":false});
            assert_eq!(
                release(obj.to_string().as_bytes(), "1.0.1")
                    .unwrap()
                    .as_deref(),
                expected
            );
            obj["prerelease"] = true.into();
            assert!(release(obj.to_string().as_bytes(), "1.0.1").is_err());
        }
        for s in ["v1.0.2-beta", "v1.2", "v1.2.3.4", "v9.9.9/other", "v9.1.+1"] {
            assert!(version(s).is_none());
        }
        assert!(release(b"{}", "1.0.0").is_err());
    }
    #[test]
    #[ignore = "Requires access to the public GitHub Releases API"]
    fn live_release() {
        assert!(query().is_ok());
    }
}
