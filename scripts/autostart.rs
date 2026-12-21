use super::*;
use std::{
    ffi::{c_char, c_void, CString},
    thread,
    time::Duration,
};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
type S = *const c_char;
type E = i32;
#[repr(C)]
struct Apps {
    add: unsafe extern "system" fn(S, bool) -> E,
    remove: unsafe extern "system" fn(S) -> E,
    installed: unsafe extern "system" fn(S) -> bool,
    _skip: [usize; 6],
    launch: unsafe extern "system" fn(S) -> E,
    _skip2: [usize; 7],
    set: unsafe extern "system" fn(S, bool) -> E,
    get: unsafe extern "system" fn(S) -> bool,
}
const BINARY: &[u8] = include_bytes!(env!("FRAME_AUTO"));
const KEY: &std::ffi::CStr = c"frame.finger.tuning.autosync";
fn fail(s: &str, code: i32) -> io::Error {
    io::Error::other(format!("{s} (SteamVR {code})"))
}
struct Vr(unsafe extern "C" fn());
impl Drop for Vr {
    fn drop(&mut self) {
        unsafe { (self.0)() }
    }
}
pub fn manifest(cmd: &str) -> io::Result<()> {
    manifest_status(cmd).map(|_| ())
}
fn auto_name() -> &'static str {
    #[cfg(windows)]
    { "FrameCurlAuto.exe" }
    #[cfg(not(windows))]
    { "FrameCurlAuto" }
}
fn manifest_binary_field(exe: &std::path::Path) -> serde_json::Value {
    #[cfg(windows)]
    {
        serde_json::json!({"binary_path_windows": exe})
    }
    #[cfg(not(windows))]
    {
        serde_json::json!({"binary_path_linux": exe})
    }
}
// PC-only updates stage the receiver without starting a second instance.
pub fn stage_files(root: &std::path::Path) -> io::Result<()> {
    let exe = root.join(auto_name());
    let path = root.join("framecurl-auto.vrmanifest");
    fs::create_dir_all(&root)?;
    if fs::read(&exe).ok().as_deref() != Some(BINARY) {
        if exe.exists() {
            fs::rename(&exe, root.join("FrameCurlAuto.previous"))?
        }
        if let Err(err) = fs::write(&exe, BINARY) {
            let _ = fs::rename(root.join("FrameCurlAuto.previous"), &exe);
            return Err(err);
        }
    }
    // fs::write creates files 0644; the receiver must be executable.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755))?;
    }
    let _ = fs::remove_file(root.join("FrameCurlAuto.previous"));
    let mut app = serde_json::json!({"app_key":KEY.to_str().unwrap(),"launch_type":"binary","is_dashboard_overlay":true,"strings":{"en_us":{"name":"Frame Finger Auto Sync"},"zh_cn":{"name":"Frame 指尖调校 · 自动同步"}}});
    if let Some(obj) = app.as_object_mut() {
        obj.extend(manifest_binary_field(&exe).as_object().unwrap().clone());
    }
    let m = serde_json::json!({"source":"builtin","applications":[app]});
    fs::write(&path, serde_json::to_vec_pretty(&m)?)?;
    Ok(())
}
pub fn manifest_status(cmd: &str) -> io::Result<bool> {
    let root = pc_dir()?;
    let exe = root.join(auto_name());
    let path = root.join("framecurl-auto.vrmanifest");
    if matches!(cmd, "enable" | "register") {
        stage_files(&root)?;
    }
    // VRApplication_Background requires an existing vrserver. Offline setup
    // registers the exact same application for the next normal startup.
    if !pc_config::running()? {
        return pc_config::offline(if cmd == "register" { "enable" } else { cmd }, &root, &path);
    }
    #[cfg(windows)]
    let libpath = reg()?.with_file_name("openvr_api.dll");
    #[cfg(unix)]
    let libpath = reg()?.with_file_name("libopenvr_api.so");
    let file = CString::new(path.to_string_lossy().as_bytes()).map_err(io::Error::other)?;
    let k = KEY.as_ptr();
    unsafe {
        let lib = libloading::Library::new(libpath).map_err(io::Error::other)?;
        let init = lib
            .get::<unsafe extern "C" fn(*mut i32, i32) -> u32>(b"VR_InitInternal\0")
            .map_err(io::Error::other)?;
        let shutdown = lib
            .get::<unsafe extern "C" fn()>(b"VR_ShutdownInternal\0")
            .map_err(io::Error::other)?;
        let get = lib
            .get::<unsafe extern "C" fn(S, *mut i32) -> *const c_void>(b"VR_GetGenericInterface\0")
            .map_err(io::Error::other)?;
        let mut e = 0;
        init(&mut e, 3);
        if e != 0 {
            if !pc_config::running()? {
                return pc_config::offline(
                    if cmd == "register" { "enable" } else { cmd },
                    &root,
                    &path,
                );
            }
            return Err(fail("电脑 SteamVR 正在启动或退出，请稍后重试", e));
        }
        let _vr = Vr(*shutdown);
        // 007 and 008 have the same first 19 methods, including GetApplicationAutoLaunch.
        let mut t = std::ptr::null::<Apps>();
        for name in [
            c"FnTable:IVRApplications_008",
            c"FnTable:IVRApplications_007",
        ] {
            e = 0;
            let candidate = get(name.as_ptr(), &mut e) as *const Apps;
            if !candidate.is_null() && e == 0 {
                t = candidate;
                break;
            }
        }
        if t.is_null() || e != 0 {
            return Err(fail("无法连接应用管理接口", e));
        }
        let a = &*t;
        if cmd == "disable" {
            let _ = fs::remove_file(root.join("auto.enabled"));
            if (a.installed)(k) {
                let code = (a.set)(k, false);
                if code != 0 {
                    return Err(fail("关闭自动启动失败", code));
                }
                let code = (a.remove)(file.as_ptr());
                if code != 0 {
                    return Err(fail("取消自动启动注册失败", code));
                }
            }
        }
        if matches!(cmd, "enable" | "register") {
            if !(a.installed)(k) {
                let code = (a.add)(file.as_ptr(), false);
                if code != 0 {
                    return Err(fail("注册自动同步失败", code));
                }
            }
            let code = (a.set)(k, true);
            if code != 0 || !(a.get)(k) {
                return Err(fail("启用自动启动失败", code));
            }
            fs::write(root.join("auto.enabled"), "1\n")?;
        }
        println!(
            "SteamVR registered={} auto={}",
            (a.installed)(k),
            (a.get)(k)
        );
        if cmd == "enable" || cmd == "launch" {
            let code = (a.launch)(k);
            if code != 0 {
                #[cfg(windows)]
                let mut cmd = Command::new(&exe).creation_flags(0x08000000);
                #[cfg(not(windows))]
                let mut cmd = Command::new(&exe);
                cmd.stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()?;
            }
            println!("SteamVR launch={code}");
        }
        Ok((a.installed)(k) && (a.get)(k))
    }
}
fn pair_id() -> io::Result<String> {
    if let Ok(v) = pairing::load() {
        if let Some(id) = v["id"].as_str().filter(|x| pairing::valid_id(x)) {
            return Ok(id.into());
        }
    }
    let mut bytes = [0u8; 16];
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        extern "system" {
            fn BCryptGenRandom(h: usize, data: *mut u8, len: u32, flags: u32) -> i32;
        }
        if unsafe { BCryptGenRandom(0, bytes.as_mut_ptr(), bytes.len() as u32, 2) } != 0 {
            return Err(io::Error::other("随机数生成失败"));
        }
    }
    #[cfg(unix)]
    {
        use std::io::Read as _;
        let mut f = std::fs::File::open("/dev/urandom").map_err(|_| io::Error::other("随机数生成失败"))?;
        f.read_exact(&mut bytes).map_err(|_| io::Error::other("随机数生成失败"))?;
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
pub fn setup_script(unpair: bool) -> io::Result<String> {
    let id = pair_id()?;
    let src = include_str!("pair-head.py");
    if unpair {
        return Ok(format!("{src}\nunpair('{id}')\n"));
    }
    let a = serde_json::to_string(include_str!("auto-host.py"))?;
    let b = serde_json::to_string(RELAY)?;
    Ok(format!("{src}\ninstall('{id}',{a},{b})\n"))
}
pub fn accept(ip: Ipv4Addr, data: &[u8]) -> io::Result<()> {
    let mut v: serde_json::Value = serde_json::from_slice(data)
        .map_err(|_| io::Error::other("未收到有效配对响应，请检查头显服务。"))?;
    v["host"] = ip.to_string().into();
    if pc_dir()?.join("auto.enabled").exists() {
        let _ = fs::remove_file(pc_dir()?.join("auto.enabled"));
        // Wait for the previous receiver to release its own single-instance lock.
        // A fixed delay could restart into the old process on slow networks.
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(pc_dir()?.join("auto.lock"));
        if let Ok(lock) = lock {
            let deadline = Instant::now() + Duration::from_secs(12);
            loop {
                if lock.try_lock().is_ok() {
                    break;
                }
                if Instant::now() >= deadline {
                    fs::write(pc_dir()?.join("auto.enabled"), "1\n")?;
                    return Err(io::Error::other("Previous receiver still running"));
                }
                thread::sleep(Duration::from_millis(120));
            }
        }
    }
    pairing::save(&v)?;
    manifest("enable")
}
pub fn pair(ssh: PathBuf, ip: Ipv4Addr, user: &str, unpair: bool) -> io::Result<()> {
    if unpair && !pc_dir()?.join("peer.bin").exists() {
        return manifest("disable");
    }
    let body = setup_script(unpair)?;
    let mut child = Command::new(ssh)
        .args([
            "-T",
            "-o",
            "ForwardAgent=no",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "ConnectTimeout=10",
        ])
        .arg(format!("{user}@{ip}"))
        .arg("python3 -")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    child.stdin.take().unwrap().write_all(body.as_bytes())?;
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(io::Error::other("头显配对操作未完成"));
    }
    if unpair {
        manifest("disable")?;
        fs::remove_file(pc_dir()?.join("peer.bin"))?;
        return Ok(());
    }
    pc_setup(false)?;
    accept(ip, &out.stdout)
}
