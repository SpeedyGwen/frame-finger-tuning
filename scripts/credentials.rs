//! Only credentials explicitly saved by this app under the current login.
//!
//! Windows: Credential Manager (`CredWriteW`/`CredReadW`).
//! Linux: per-entry JSON files under
//! `$XDG_DATA_HOME/FrameCurlLink/credentials/` (falling back to
//! `~/.local/share`), directories 0700 and files 0600. There is no
//! libsecret dependency in this build, so the file-permission
//! restriction is the only protection on Linux.
use std::{io, net::Ipv4Addr};
use zeroize::{Zeroize, Zeroizing};
pub type Secret = Zeroizing<String>;

pub fn target(user: &str, ip: Ipv4Addr) -> String {
    format!("FrameFingerTuning/SSH/{user}@{ip}:22")
}

#[cfg(windows)]
fn unavailable() -> io::Error {
    io::Error::other("无法访问 Windows 凭据管理器。")
}
#[cfg(unix)]
fn unavailable() -> io::Error {
    io::Error::other("无法访问凭据存储。")
}

pub struct Entry {
    pub fingerprint: String,
    pub password: Secret,
}

// The fingerprint is pinned with this credential. An address change or a host
// key mismatch never sends the saved password to another endpoint.

#[cfg(windows)]
mod win {
    use super::*;
    use std::ptr;
    use windows_sys::Win32::Security::Credentials::*;
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }
    pub fn save(name: &str, user: &str, fingerprint: &str, pw: &str) -> io::Result<()> {
        let mut target = wide(name);
        let mut user = wide(user);
        let mut data = Zeroizing::new(Vec::new());
        data.extend_from_slice(fingerprint.as_bytes());
        data.push(0);
        data.extend_from_slice(pw.as_bytes());
        if data.len() > 2560 || pw.is_empty() || pw.contains('\0') {
            return Err(unavailable());
        }
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            UserName: user.as_mut_ptr(),
            CredentialBlobSize: data.len() as u32,
            CredentialBlob: data.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        if unsafe { CredWriteW(&cred, 0) } == 0 {
            return Err(unavailable());
        }
        Ok(())
    }
    fn read<T>(name: &str, parse: impl FnOnce(&[u8]) -> io::Result<T>) -> io::Result<Option<T>> {
        let mut c = ptr::null_mut();
        if unsafe { CredReadW(wide(name).as_ptr(), CRED_TYPE_GENERIC, 0, &mut c) } == 0 {
            if io::Error::last_os_error().raw_os_error() == Some(1168) {
                return Ok(None);
            }
            return Err(unavailable());
        }
        if c.is_null() {
            return Err(unavailable());
        }
        unsafe {
            let result = if (*c).CredentialBlob.is_null() || (*c).CredentialBlobSize > 2560 {
                Err(unavailable())
            } else {
                let bytes = std::slice::from_raw_parts_mut(
                    (*c).CredentialBlob,
                    (*c).CredentialBlobSize as usize,
                );
                let v = parse(bytes);
                bytes.zeroize();
                v
            };
            CredFree(c.cast());
            result.map(Some)
        }
    }
    pub fn exists(name: &str) -> bool {
        read(name, |_| Ok(())).ok().flatten().is_some()
    }
    pub fn load(name: &str) -> io::Result<Option<Entry>> {
        read(name, |bytes| {
            let (fp, password) = std::str::from_utf8(bytes)
                .ok()
                .and_then(|s| s.split_once('\0'))
                .ok_or_else(unavailable)?;
            if !fp.starts_with("SHA256:") || password.is_empty() {
                return Err(unavailable());
            }
            Ok(Entry {
                fingerprint: fp.into(),
                password: Zeroizing::new(password.to_owned()),
            })
        })
    }
    pub fn forget(name: &str) -> io::Result<()> {
        if unsafe { CredDeleteW(wide(name).as_ptr(), CRED_TYPE_GENERIC, 0) } == 0
            && io::Error::last_os_error().raw_os_error() != Some(1168)
        {
            return Err(unavailable());
        }
        Ok(())
    }
}

#[cfg(unix)]
mod unix_impl {
    use super::*;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::path::PathBuf;
    fn vault_dir() -> io::Result<PathBuf> {
        let base = if let Some(v) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            PathBuf::from(v)
        } else {
            PathBuf::from(std::env::var_os("HOME").ok_or_else(unavailable)?).join(".local/share")
        };
        Ok(base.join("FrameCurlLink/credentials"))
    }
    fn file_for(name: &str) -> io::Result<PathBuf> {
        // Map any target string to one safe, unique filename by
        // percent-encoding bytes outside a conservative set. This can
        // never produce a path separator or escape the vault directory.
        if name.is_empty() || name.len() > 200 {
            return Err(unavailable());
        }
        let mut file = String::new();
        for &b in name.as_bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
                file.push(b as char);
            } else {
                file.push_str(&format!("%{b:02X}"));
            }
        }
        Ok(vault_dir()?.join(format!("{file}.json")))
    }
    pub fn save(name: &str, user: &str, fingerprint: &str, pw: &str) -> io::Result<()> {
        if pw.is_empty() || pw.contains('\0') || !fingerprint.starts_with("SHA256:") {
            return Err(unavailable());
        }
        let path = file_for(name)?;
        let dir = path.parent().unwrap();
        fs_dir_create(dir)?;
        let v = serde_json::json!({"target": name, "user": user, "fingerprint": fingerprint, "password": pw});
        let mut data = serde_json::to_vec(&v).map_err(|_| unavailable())?;
        if data.len() > 2560 {
            return Err(unavailable());
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)
            .map_err(|_| unavailable())?;
        use std::io::Write;
        file.write_all(&data).map_err(|_| unavailable())?;
        file.sync_all().map_err(|_| unavailable())?;
        drop(file);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .map_err(|_| unavailable())?;
        data.zeroize();
        Ok(())
    }
    fn fs_dir_create(dir: &std::path::Path) -> io::Result<()> {
        std::fs::create_dir_all(dir).map_err(|_| unavailable())?;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        Ok(())
    }
    fn read_file(name: &str) -> io::Result<Option<Entry>> {
        let path = file_for(name)?;
        let bytes = match std::fs::read(&path) {
            Ok(b) if b.len() <= 2560 => b,
            Ok(_) => return Err(unavailable()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(unavailable()),
        };
        let v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| unavailable())?;
        let fp = v["fingerprint"].as_str().ok_or_else(unavailable)?;
        let pw = v["password"].as_str().ok_or_else(unavailable)?;
        if !fp.starts_with("SHA256:") || pw.is_empty() {
            return Err(unavailable());
        }
        if v["target"].as_str() != Some(name) {
            return Err(unavailable());
        }
        Ok(Some(Entry {
            fingerprint: fp.into(),
            password: Zeroizing::new(pw.to_owned()),
        }))
    }
    pub fn exists(name: &str) -> bool {
        read_file(name).ok().flatten().is_some()
    }
    pub fn load(name: &str) -> io::Result<Option<Entry>> {
        read_file(name)
    }
    pub fn forget(name: &str) -> io::Result<()> {
        let path = file_for(name)?;
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(unavailable()),
        }
    }
}

#[cfg(windows)]
pub fn save(name: &str, user: &str, fingerprint: &str, pw: &str) -> io::Result<()> {
    win::save(name, user, fingerprint, pw)
}
#[cfg(windows)]
pub fn exists(name: &str) -> bool {
    win::exists(name)
}
#[cfg(windows)]
pub fn load(name: &str) -> io::Result<Option<Entry>> {
    win::load(name)
}
#[cfg(windows)]
pub fn forget(name: &str) -> io::Result<()> {
    win::forget(name)
}
#[cfg(unix)]
pub fn save(name: &str, user: &str, fingerprint: &str, pw: &str) -> io::Result<()> {
    unix_impl::save(name, user, fingerprint, pw)
}
#[cfg(unix)]
pub fn exists(name: &str) -> bool {
    unix_impl::exists(name)
}
#[cfg(unix)]
pub fn load(name: &str) -> io::Result<Option<Entry>> {
    unix_impl::load(name)
}
#[cfg(unix)]
pub fn forget(name: &str) -> io::Result<()> {
    unix_impl::forget(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn store_and_forget() {
        let name = format!(
            "FrameFingerTuning/DisposableTest/{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        assert!(!exists(&name));
        save(&name, "test", "SHA256:sample", "example-only-測試").unwrap();
        let entry = load(&name).unwrap().unwrap();
        forget(&name).unwrap();
        assert_eq!(entry.fingerprint, "SHA256:sample");
        assert!(entry.password.as_str() == "example-only-測試");
        assert!(!exists(&name));
    }
    #[test]
    fn identity() {
        let ip = Ipv4Addr::new(10, 0, 0, 2);
        assert_ne!(target("user", ip), target("other", ip));
        assert_ne!(
            target("user", ip),
            target("user", Ipv4Addr::new(10, 0, 0, 3))
        );
    }
}
