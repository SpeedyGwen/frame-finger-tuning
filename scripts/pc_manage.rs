//! Local driver maintenance. Never opens a headset connection or modifies pairing.
use super::{headset::Event, *};
use std::{path::Path, sync::mpsc::Sender, time::SystemTime};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum State {
    #[default]
    Missing,
    Update,
    Current,
    Restart,
    Cleanup,
}
impl State {
    pub fn label(self) -> &'static str {
        match self {
            State::Missing => "未安装",
            State::Update => "可更新",
            State::Current => "已是最新版",
            State::Restart => "待重启",
            State::Cleanup => "待清理",
        }
    }
}
#[cfg(windows)]
fn paths(root: &Path) -> [PathBuf; 4] {
    [
        root.join("framecurl_link/bin/win64/driver_framecurl_link.dll"),
        root.join("FrameCurlAuto.exe"),
        root.join("framecurl_link/driver.vrdrivermanifest"),
        root.join("framecurl-auto.vrmanifest"),
    ]
}
#[cfg(unix)]
fn paths(root: &Path) -> [PathBuf; 4] {
    [
        root.join("framecurl_link/bin/linux64/driver_framecurl_link.so"),
        root.join("FrameCurlAuto"),
        root.join("framecurl_link/driver.vrdrivermanifest"),
        root.join("framecurl-auto.vrmanifest"),
    ]
}
#[cfg(windows)]
fn binary_path(app: &serde_json::Value) -> Option<&str> {
    app["binary_path_windows"].as_str()
}
#[cfg(not(windows))]
fn binary_path(app: &serde_json::Value) -> Option<&str> {
    app["binary_path_linux"].as_str()
}
type Stamp = Option<(u64, SystemTime)>;
fn stamp(p: &Path) -> Stamp {
    let m = p.metadata().ok()?;
    Some((m.len(), m.modified().ok()?))
}
#[derive(Default)]
pub struct Cache {
    stamps: Option<[Stamp; 5]>,
    state: State,
}
fn files_match(root: &Path) -> bool {
    let [driver, relay, manifest, auto] = paths(root);
    let app = fs::read(auto)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .unwrap_or_default();
    let app = &app["applications"][0];
    fs::read_to_string(manifest).is_ok_and(|m| m.trim() == MANIFEST)
        && fs::read(driver).ok().as_deref() == Some(DRIVER)
        && fs::read(&relay).ok().as_deref() == Some(include_bytes!(env!("FRAME_AUTO")))
        && app["app_key"] == "frame.finger.tuning.autosync"
        && binary_path(app).is_some_and(|s| Path::new(s) == relay)
}
impl Cache {
    pub fn read(&mut self, root: &Path, driver_running: bool) -> State {
        let [dll, relay, manifest, auto] = paths(root);
        let vrpaths = openvr_paths().unwrap_or_else(|_| root.to_path_buf());
        let current = [&dll, &relay, &manifest, &auto, &vrpaths].map(|p| stamp(p));
        if self.stamps != Some(current) {
            self.state = if !dll.exists() && !relay.exists() {
                State::Missing
            } else if files_match(root)
                && registered_driver(&root.join("framecurl_link")).unwrap_or(false)
            {
                State::Current
            } else {
                State::Update
            };
            self.stamps = Some(current);
        }
        if root.join("pc-cleanup").exists() && self.state != State::Current {
            return State::Cleanup;
        }
        if self.state == State::Current && driver_running {
            let status = fs::read_to_string(root.join("status.txt")).unwrap_or_default();
            if !status.contains("synced=") || restart_pending(root, &status) {
                return State::Restart;
            }
        }
        self.state
    }
}
fn restart_pending(root: &Path, status: &str) -> bool {
    fs::read_to_string(root.join("pc-restart"))
        .ok()
        .is_some_and(|v| !v.trim().is_empty() && status.split_whitespace().next() == Some(v.trim()))
}
fn mark_running(root: &Path) {
    let status = fs::read_to_string(root.join("status.txt")).unwrap_or_default();
    if let Some(id) = status
        .split_whitespace()
        .next()
        .filter(|s| s.starts_with("pid="))
    {
        let _ = fs::write(root.join("pc-restart"), id);
    }
}
pub const LOCKED: &str = "已注销驱动，仍有文件占用。退出电脑 SteamVR 后再次卸载即可清理。";
pub const REMOVED_LIVE: &str = "电脑驱动已注销。请重启电脑 SteamVR，配对已保留。";
const ERROR: &str = "电脑驱动更新失败。请退出游戏并检查 SteamVR 状态。";
const SYNC: &str = "电脑自动同步注册失败，请检查 SteamVR 配置及文件权限。";
const NO_PC: &str = "未能读取 SteamVR 安装路径或配置，请确认电脑已安装并初始化 SteamVR。";
pub fn run(remove: bool, tx: &Sender<Event>) -> Result<&'static str, &'static str> {
    if !remove {
        driver_info::pc(tx);
    }
    let root = pc_dir().map_err(|_| NO_PC)?;
    reg().map_err(|_| NO_PC)?;
    let live = pc_config::running().map_err(|_| NO_PC)?;
    let paired = root.join("peer.bin").is_file();
    let enabled = root.join("auto.enabled").exists();
    let resume = root.join("pc-resume");
    let cleanup = root.join("pc-cleanup");
    let _ = tx.send(Event::Detail(format!(
        "PC · SteamVR running={live}  paired={paired}  auto={enabled}"
    )));
    if remove {
        if paired && enabled {
            fs::write(&resume, b"1").map_err(|_| SYNC)?;
        }
        if headset::remove_local(tx, true)? {
            let _ = fs::write(&cleanup, b"1");
            return Ok(LOCKED);
        }
        let _ = fs::remove_file(cleanup);
        let _ = fs::remove_file(root.join("pc-restart"));
        return Ok(if live {
            REMOVED_LIVE
        } else {
            "电脑驱动已卸载，配对已保留。"
        });
    }
    let sync = paired && (enabled || resume.exists());
    let state = Cache::default().read(&root, live);
    if matches!(state, State::Current | State::Restart)
        && !resume.exists()
        && (!sync || autostart::manifest_status("check").map_err(|_| SYNC)?)
    {
        return Ok(if state == State::Restart {
            headset::RESTART
        } else {
            "电脑驱动已是当前版本，已跳过安装。"
        });
    }
    if live {
        let _ = tx.send(Event::Step("电脑 SteamVR 正在运行，安装完成后请重启。"));
    }
    headset::pc_driver(false, tx)?;
    if !registered_driver(&root.join("framecurl_link")).map_err(|_| ERROR)? {
        return Err(ERROR);
    }
    if live {
        mark_running(&root);
    }
    let _ = tx.send(Event::Step("正在更新电脑同步程序…"));
    if sync {
        // Registration only. Leave the live receiver alone until SteamVR restarts.
        autostart::manifest("register").map_err(|_| SYNC)?;
    } else {
        autostart::stage_files(&root).map_err(|_| SYNC)?;
    }
    let _ = fs::remove_file(cleanup);
    let _ = fs::remove_file(resume);
    if live || pc_config::running().unwrap_or(true) {
        return Ok(headset::RESTART);
    }
    Ok(if !paired {
        "电脑驱动已安装。首次使用请点击一键安装完成配对。"
    } else if !sync {
        "电脑驱动已更新，自动同步仍暂停。"
    } else {
        "电脑驱动已更新，下次启动 SteamVR 生效。"
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pending_restart_expires_with_driver_pid() {
        let root = std::env::temp_dir().join(format!("fft-restart-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("status.txt"), "pid=20 ready devices=[1, 2]").unwrap();
        mark_running(&root);
        assert!(restart_pending(&root, "pid=20 ready devices=[1, 2]"));
        assert!(!restart_pending(&root, "pid=21 ready devices=[1, 2]"));
        fs::remove_dir_all(root).unwrap();
    }
}
