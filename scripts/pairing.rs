//! Pairing secret storage.
//!
//! Windows: DPAPI (`CryptProtectData`, current-user scope).
//! Linux: the pairing file is written with mode 0600 under
//! `$XDG_DATA_HOME/FrameCurlLink` (falling back to `~/.local/share`).
//! There is no DPAPI equivalent; the file-permission restriction is the
//! only protection on Linux. Treat the data directory as private and do
//! not share it, as the Windows build already requires.
use std::{fs, io, path::PathBuf};

#[cfg(windows)]
mod win {
    use super::*;
    use std::{ffi::c_void, ptr};
    #[repr(C)]
    struct Blob {
        n: u32,
        p: *mut u8,
    }
    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            src: *const Blob,
            label: *const u16,
            salt: *const Blob,
            r: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            out: *mut Blob,
        ) -> i32;
        fn CryptUnprotectData(
            src: *const Blob,
            label: *mut *mut u16,
            salt: *const Blob,
            r: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            out: *mut Blob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(b: *mut c_void) -> *mut c_void;
    }
    pub fn transform(data: &[u8], protect: bool) -> io::Result<Vec<u8>> {
        if data.len() > 20000 {
            return Err(io::Error::other("pairing too large"));
        }
        let src = Blob {
            n: data.len() as u32,
            p: data.as_ptr() as *mut u8,
        };
        let mut out = Blob {
            n: 0,
            p: ptr::null_mut(),
        };
        unsafe {
            let ok = if protect {
                CryptProtectData(
                    &src,
                    ptr::null(),
                    ptr::null(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    1,
                    &mut out,
                )
            } else {
                CryptUnprotectData(
                    &src,
                    ptr::null_mut(),
                    ptr::null(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    1,
                    &mut out,
                )
            };
            if ok == 0 || out.p.is_null() {
                return Err(io::Error::last_os_error());
            }
            let v = std::slice::from_raw_parts(out.p, out.n as usize).to_vec();
            LocalFree(out.p.cast());
            Ok(v)
        }
    }
}

#[cfg(unix)]
mod unix_impl {
    use super::*;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    pub fn transform(data: &[u8], _protect: bool) -> io::Result<Vec<u8>> {
        if data.len() > 20000 {
            return Err(io::Error::other("pairing too large"));
        }
        Ok(data.to_vec())
    }
    pub fn write_private(path: &PathBuf, data: &[u8]) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        use std::io::Write;
        file.write_all(data)?;
        file.sync_all()?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        Ok(())
    }
}

#[cfg(windows)]
fn transform(data: &[u8], protect: bool) -> io::Result<Vec<u8>> {
    win::transform(data, protect)
}
#[cfg(unix)]
fn transform(data: &[u8], protect: bool) -> io::Result<Vec<u8>> {
    unix_impl::transform(data, protect)
}

pub fn dir() -> io::Result<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(|v| PathBuf::from(v).join("FrameCurlLink"))
            .ok_or_else(|| io::Error::other("LOCALAPPDATA"))
    }
    #[cfg(unix)]
    {
        if let Some(v) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(v).join("FrameCurlLink"));
        }
        let home = std::env::var_os("HOME").ok_or_else(|| io::Error::other("HOME"))?;
        Ok(PathBuf::from(home).join(".local/share/FrameCurlLink"))
    }
}

pub fn load() -> io::Result<serde_json::Value> {
    Ok(serde_json::from_slice(&transform(&fs::read(dir()?.join("peer.bin"))?, false)?)?)
}

pub fn valid_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn save(v: &serde_json::Value) -> io::Result<()> {
    let p = dir()?;
    if !valid_id(v["id"].as_str().unwrap_or(""))
        || !v["key"].as_array().is_some_and(|k| k.len() == 32)
        || !v["cert"].as_array().is_some_and(|a| a.len() > 128)
    {
        return Err(io::Error::other("配对数据不完整"));
    }
    let data = transform(&serde_json::to_vec(v)?, true)?;
    #[cfg(windows)]
    {
        fs::create_dir_all(&p)?;
        fs::write(p.join("peer.new"), data)?;
        fs::rename(p.join("peer.new"), p.join("peer.bin"))
    }
    #[cfg(unix)]
    {
        let tmp = p.join("peer.new");
        unix_impl::write_private(&tmp, &data)?;
        fs::rename(tmp, p.join("peer.bin"))
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn local_round_trip() {
        let plain = b"disposable test value";
        let c = super::transform(plain, true).unwrap();
        assert_ne!(c, plain);
        assert_eq!(super::transform(&c, false).unwrap(), plain);
    }
    #[cfg(unix)]
    #[test]
    fn unix_round_trip_is_identity_and_private() {
        let plain = b"disposable test value";
        assert_eq!(super::transform(plain, true).unwrap(), plain);
        assert_eq!(super::transform(plain, false).unwrap(), plain);
        let dir = std::env::temp_dir().join(format!("fft-pair-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        super::unix_impl::write_private(&dir.join("peer.bin"), plain).unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(dir.join("peer.bin")).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
