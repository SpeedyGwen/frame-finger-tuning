//! Registration while SteamVR is closed. Only edit the two SteamVR settings
//! for this application. Preserve other entries and reject unexpected files.
use super::*;
use serde_json::{json, Value};
use std::path::Path;
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_NO_MORE_FILES, INVALID_HANDLE_VALUE},
    System::Diagnostics::ToolHelp::*,
};

#[cfg(windows)]
pub fn running() -> io::Result<bool> {
    server_pid().map(|pid|pid.is_some())
}
#[cfg(windows)]
pub fn server_pid() -> io::Result<Option<u32>> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snapshot, &mut entry);
        let result = loop {
            if ok == 0 {
                let err = io::Error::last_os_error();
                break if err.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                    Ok(None)
                } else {
                    Err(err)
                };
            }
            let end = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..end])
                .eq_ignore_ascii_case("vrserver.exe")
            {
                break Ok(Some(entry.th32ProcessID));
            }
            ok = Process32NextW(snapshot, &mut entry);
        };
        CloseHandle(snapshot);
        result
    }
}

#[cfg(unix)]
pub fn running() -> io::Result<bool> {
    server_pid().map(|pid| pid.is_some())
}
#[cfg(unix)]
pub fn server_pid() -> io::Result<Option<u32>> {
    use std::os::unix::ffi::OsStrExt;
    // SteamVR's server process is named `vrserver` (no extension) on
    // Linux. Scan /proc, mirroring the Windows ToolHelp enumeration.
    let entries = fs::read_dir("/proc")?;
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        let Ok(comm) = fs::read_to_string(entry.path().join("comm")) else {
            continue;
        };
        if comm.trim() == "vrserver" {
            return Ok(Some(pid));
        }
        // vrserver may be renamed/symlinked; fall back to argv[0] basename.
        if let Ok(argv) = fs::read(entry.path().join("cmdline")) {
            let first = argv.split(|&b| b == 0).next().unwrap_or(&[]);
            if Path::new(std::ffi::OsStr::from_bytes(first))
                .file_name()
                .is_some_and(|n| n == "vrserver")
            {
                return Ok(Some(pid));
            }
        }
    }
    Ok(None)
}
fn invalid() -> io::Error {
    io::Error::other("SteamVR 配置异常，原文件已保留。")
}
fn directory() -> io::Result<PathBuf> {
    let paths: Value = serde_json::from_slice(&fs::read(openvr_paths()?)?)?;
    let path = PathBuf::from(paths["config"][0].as_str().ok_or_else(invalid)?);
    if !path.is_absolute() || !path.is_dir() {
        return Err(invalid());
    }
    Ok(path)
}
fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= 8 * 1024 * 1024 => fs::read(path).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        _ => Err(invalid()),
    }
}
fn parse(data: Option<&[u8]>, default: Value) -> io::Result<Value> {
    let v: Value = match data {
        Some(b) => serde_json::from_slice(b.strip_prefix(&[239, 187, 191]).unwrap_or(b))?,
        None => default,
    };
    if !v.is_object() {
        return Err(invalid());
    }
    Ok(v)
}
fn replace(
    path: &Path,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
    guard: &impl Fn() -> io::Result<bool>,
) -> io::Result<()> {
    if before == after {
        return Ok(());
    }
    let check = || -> io::Result<()> {
        if guard()? || read(path)?.as_deref() != before {
            return Err(io::Error::other("SteamVR 状态已变化，请重试。"));
        }
        Ok(())
    };
    check()?;
    let Some(bytes) = after else {
        return fs::remove_file(path);
    };
    let tmp = path.with_extension(format!("fft-{}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp)?;
    let res = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        check()?;
        fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = fs::remove_file(tmp);
    }
    res
}
fn same_path(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.replace('\\', "/");
    let (a, b) = (norm(a), norm(b));
    #[cfg(windows)]
    {
        a.eq_ignore_ascii_case(&b)
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}
fn edit(
    cfg: &Path,
    manifest: &Path,
    cmd: &str,
    guard: impl Fn() -> io::Result<bool>,
) -> io::Result<(bool, bool)> {
    let file = cfg.join("appconfig.json");
    let auto_dir = cfg.join("vrappconfig");
    if auto_dir.is_symlink() {
        return Err(invalid());
    }
    let auto = auto_dir.join("frame.finger.tuning.autosync.vrappconfig");
    let name = manifest.to_str().ok_or_else(invalid)?;
    let list_bytes = read(&file)?;
    let auto_bytes = read(&auto)?;
    let mut apps = parse(list_bytes.as_deref(), json!({"manifest_paths":[]}))?;
    let paths = apps
        .get_mut("manifest_paths")
        .and_then(Value::as_array_mut)
        .ok_or_else(invalid)?;
    if paths.iter().any(|v| !v.is_string()) {
        return Err(invalid());
    }
    let ours = |v: &Value| same_path(v.as_str().unwrap_or(""), name);
    let mut options = parse(auto_bytes.as_deref(), json!({"last_launch_time":"0"}))?;
    let enabled = options["autolaunch"].as_bool() == Some(true);
    let count = paths.iter().filter(|v| ours(v)).count();
    let on = match cmd {
        "check" => return Ok((count > 0, enabled)),
        "enable" => true,
        "disable" => false,
        _ => return Err(invalid()),
    };
    let change_list = if on { count != 1 } else { count != 0 };
    if change_list {
        let mut found = false;
        paths.retain(|v| {
            if !ours(v) {
                return true;
            }
            let keep = on && !found;
            found = true;
            keep
        });
        if on && !found {
            paths.push(Value::String(name.into()));
        }
    }
    let new_list = if change_list {
        Some(serde_json::to_vec_pretty(&apps)?)
    } else {
        list_bytes.clone()
    };
    let new_auto = if on {
        fs::create_dir_all(&auto_dir)?;
        if enabled {
            auto_bytes.clone()
        } else {
            options["autolaunch"] = json!(true);
            Some(serde_json::to_vec_pretty(&options)?)
        }
    } else {
        None
    };
    replace(&auto, auto_bytes.as_deref(), new_auto.as_deref(), &guard)?;
    if let Err(e) = replace(&file, list_bytes.as_deref(), new_list.as_deref(), &guard) {
        let _ = replace(&auto, new_auto.as_deref(), auto_bytes.as_deref(), &guard);
        return Err(e);
    }
    Ok((on, on))
}
pub fn offline(cmd: &str, root: &Path, path: &Path) -> io::Result<bool> {
    reg()?;
    let cfg = directory()?;
    let (registered, auto) = edit(&cfg, path, cmd, running)?;
    match cmd {
        "enable" => {
            fs::write(root.join("auto.enabled"), "1\n")?;
        }
        "disable" => {
            if root.join("auto.enabled").try_exists()? {
                fs::remove_file(root.join("auto.enabled"))?;
            }
        }
        _ => {}
    }
    println!("SteamVR registered={registered} auto={auto} offline=true");
    Ok(registered && auto)
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn temp(case: &str) -> Temp {
        let p = std::env::temp_dir().join(format!(
            "fft-offline-{}-{case}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&p).unwrap();
        Temp(p)
    }
    #[test]
    fn first_install_repeat_and_remove() {
        let tmp = temp("fresh");
        let p = &tmp.0;
        let mf = p.join("应用 with spaces.vrmanifest");
        assert_eq!(edit(p, &mf, "check", || Ok(false)).unwrap(), (false, false));
        assert!(!p.join("appconfig.json").exists());
        for _ in 0..2 {
            assert_eq!(edit(p, &mf, "enable", || Ok(false)).unwrap(), (true, true));
        }
        let read_list = || {
            serde_json::from_slice::<Value>(&fs::read(p.join("appconfig.json")).unwrap()).unwrap()
        };
        assert_eq!(read_list()["manifest_paths"].as_array().unwrap().len(), 1);
        assert_eq!(edit(p, &mf, "check", || Ok(false)).unwrap(), (true, true));
        for _ in 0..2 {
            edit(p, &mf, "disable", || Ok(false)).unwrap();
        }
        assert_eq!(read_list()["manifest_paths"], json!([]));
        assert_eq!(edit(p, &mf, "check", || Ok(false)).unwrap(), (false, false));
    }
    #[test]
    fn preserve_other_apps_and_options() {
        let tmp = temp("retain");
        let p = &tmp.0;
        let mf = p.join("ours.vrmanifest");
        let file = p.join("appconfig.json");
        let auto = p.join("vrappconfig/frame.finger.tuning.autosync.vrappconfig");
        fs::create_dir(p.join("vrappconfig")).unwrap();
        fs::write(&auto, br#"{"autolaunch":false,"custom":9}"#).unwrap();
        fs::write(
            &file,
            serde_json::to_vec(&json!({"extra":[1,2],"manifest_paths":["other",mf,mf]})).unwrap(),
        )
        .unwrap();
        edit(p, &mf, "enable", || Ok(false)).unwrap();
        assert_eq!(
            parse(read(&auto).unwrap().as_deref(), json!({})).unwrap()["custom"],
            9
        );
        edit(p, &mf, "disable", || Ok(false)).unwrap();
        assert_eq!(
            parse(read(&file).unwrap().as_deref(), json!({})).unwrap(),
            json!({"extra":[1,2],"manifest_paths":["other"]})
        );
    }
    #[test]
    fn malformed_or_live_config_not_overwritten() {
        let tmp = temp("invalid");
        let p = &tmp.0;
        let mf = p.join("ours.vrmanifest");
        let file = p.join("appconfig.json");
        for bad in ["not json", "{}", "{\"manifest_paths\":[false]}"] {
            fs::write(&file, bad).unwrap();
            assert!(edit(p, &mf, "enable", || Ok(false)).is_err());
            assert_eq!(fs::read_to_string(&file).unwrap(), bad);
        }
        fs::remove_file(&file).unwrap();
        assert!(edit(p, &mf, "enable", || Ok(true)).is_err());
        assert!(!file.exists());
    }
}
