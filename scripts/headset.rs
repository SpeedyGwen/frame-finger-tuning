//! Password authentication for the foreground control panel. No password is
//! passed to a process, embedded in a command, or included in a UI event.
use super::{
    credentials::{self, Secret},
    language::tr,
    *,
};
use russh::{
    client,
    keys::{self, HashAlg, PublicKeyOrCertificate},
    ChannelMsg,
};
use std::{
    sync::{mpsc::Sender, Arc, OnceLock},
    time::Duration,
};
#[cfg(all(not(test), windows))]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO,
};
use zeroize::Zeroizing;
pub const USER: &str = "steamos";
pub const GUIDE: &str = "https://partner.steamgames.com/doc/steamhardware/steamframe/setup";
pub const INVALID: &str = "请填写头显的局域网 IPv4 地址。";
pub(super) const CONNECT: &str = "无法连接头显。请检查 IP、网络和头显 SSH 设置。";
const AUTH: &str = "登录失败。请检查头显用户密码，或重新输入后再试。";
const TRUST: &str = "主机指纹不匹配或未获确认，已停止登录。";
const PC: &str = "未能读取 SteamVR 安装路径或配置，请确认电脑已安装并初始化 SteamVR。";
const REMOTE: &str = "头显操作失败，请检查 SSH 和 SteamVR 状态。";
const TIMEOUT: &str = "等待头显响应超时，请先查询安装状态。";
const PAIR: &str = "配对未完成。请检查两端 SteamVR，重新点击安装。";
const DRIVER: &str = "电脑驱动更新失败。请退出游戏并检查 SteamVR 状态。";
const LOCAL: &str = "电脑自动同步注册失败，请检查 SteamVR 配置及文件权限。";
const VAULT: &str = "无法访问凭据存储。";
const MANAGER: &str = include_str!("manage-head.py");
type Result<T> = std::result::Result<T, &'static str>;
pub enum Event {
    Step(&'static str),
    Version(String, bool),
    Detail(String),
    Owner(String),
    Candidate(String),
    Restart {
        streaming: bool,
        decision: Sender<bool>,
    },
    Done(Result<&'static str>),
}
fn step(tx: &Sender<Event>, stage: &'static str) {
    let _ = tx.send(Event::Step(stage));
}
// Only accept enumerated operations, bounded numbers and reason codes.
// stderr can contain full command lines, private paths and pairing data.
fn diagnostic(line: &[u8]) -> Option<String> {
    let mut parts = std::str::from_utf8(line).ok()?.split_ascii_whitespace();
    if parts.next()? != "FFT1" {
        return None;
    }
    let key = parts.next()?;
    let task = match key {
        "wait-steam" => "Waiting for SteamVR service",
        "wait-remove" => "Waiting for driver removal",
        "wait-panel" => "Waiting for app heartbeat",
        "wait-status" => "Waiting for fresh driver status",
        "wait-link" => "Waiting for skeleton hook",
        "wait-refs" => "Waiting for reference cache",
        "startup-ready" => "App heartbeat and skeleton hook ready",
        "ref-spawn" => "Start reference worker",
        "ref-wait-ack" => "Cache written, waiting for driver",
        "ref-age" => "Last background attempt",
        "ref-asset" => "SteamVR hand_right_poses.glb fallback",
        "smoothing" => "Smoothing + stabilization",
        "auto-left" => "Left",
        "auto-right" => "Right",
        "caps-left" => "Left",
        "caps-right" => "Right",
        "caps-stale" => "No recent headset driver heartbeat",
        "caps-state" => "Input",
        "route-waiting" => "Waiting for complete controller inputs",
        "route-ready" => "Waiting for panel request",
        "route-observing" => "Waiting for scalar samples",
        "route-verified" => "Waiting for activation",
        "route-active" => "Controller input active",
        "route-rejected" => "Controller input route rejected",
        "route-restore" => "Restart headset SteamVR to restore input",
        "route-stopped" => "Controller input stopped",
        "input-native" => "Four-finger input: Valve skeleton",
        "input-caps" => "Four-finger input: capacitive",
        "ref-init" => "VR_InitInternal",
        "ref-api012" => "IVRInput_012",
        "ref-api011" => "IVRInput_011",
        "ref-api010" => "IVRInput_010",
        "ref-manifest" => "SetActionManifestPath",
        "ref-handle-set" => "GetActionSetHandle",
        "ref-handle-left" => "GetActionHandle (left)",
        "ref-handle-right" => "GetActionHandle (right)",
        "ref-update" => "UpdateActionState",
        "ref-left-open" => "Left / OpenHand",
        "ref-left-fist" => "Left / Fist",
        "ref-right-open" => "Right / OpenHand",
        "ref-right-fist" => "Right / Fist",
        "ref-validate" => "Validate reference poses",
        "ref-io" => "Read/write reference poses",
        "ref-polls" => "OpenVR polls",
        "ref-retry" => "Background attempt",
        "ref-worker" => "Reference worker",
        "ref-invalid" => "Reference cache invalid or not reusable",
        "ref-missing" => "Reference cache missing",
        "ref-pending" => tr(PENDING),
        "ref-deferred" => tr("参考姿态暂不可用，继续安装，启动后自动重试。"),
        "ref-ready" => "Reference poses validated",
        "ref-cached" => "Reference cache ready",
        "stream" => "pgrep vrlinkrunthread",
        "active" => "systemctl is-active steamvr",
        "start" => "systemctl start steamvr",
        "restart" => "systemctl restart steamvr",
        "enabled" => "systemctl is-enabled framecurl-auto",
        "service-daemon-reload" => "systemctl daemon-reload",
        "service-enable" => "systemctl enable framecurl-auto",
        "service-disable" => "systemctl disable framecurl-auto",
        "service-restart" => "systemctl restart framecurl-auto",
        "service-is-active" => "systemctl is-active framecurl-auto",
        "cert-check" => "openssl x509 -checkend",
        "cert-generate" => "openssl req",
        "reference" => "python3 reference.py",
        "reuse" => "reference.bin (cached)",
        "install" => "sh install.sh --dashboard --driver",
        "uninstall" => "python3 stage-frame-release.py uninstall",
        "removedriver" => "vrpathreg removedriver frame_finger_correction",
        "adddriver" => "vrpathreg adddriver frame_finger_correction",
        "find-audit" => "vrpathreg finddriver frame_scalar_audit",
        "find-driver" => "vrpathreg finddriver frame_finger_correction",
        "dashboard-register" => "dashboard register",
        "dashboard-unregister" => "dashboard unregister",
        "dashboard-enable" => "dashboard enable",
        "desktop" => "desktop-file-validate",
        "archive" => "SHA-256 + tar",
        "paths" => "check installation paths",
        "backup" => "move previous files to temporary backup",
        "settings" => "prepare calibration",
        "profile-reset" => tr("校准文件损坏，仅重置基础设置。"),
        "quarantine" => tr("未导入的设置已备份到头显 ~/.local/share/frame-finger-recovery-*。"),
        "keep-settings" => tr("已保留本项目校准。"),
        "reset-settings" => tr("使用全新配置，不继承上游设置。"),
        "purge-settings" => tr("已移除旧插件配置。"),
        "close" => "close panel",
        "rollback" => "restore previous installation",
        "restored" => "previous installation restored",
        "cleaned" => "cleanup complete",
        "manager" => "manage-head.py",
        "heartbeat" => "SteamVR startup verification",
        "current" => "current release verified",
        "legacy" => "previous installation detected",
        "fresh" => "no installation found",
        "paired" => "sync service and pairing found",
        "unpaired" => "sync setup required",
        "ssh" => "python3 (SSH)",
        _ => return None,
    };
    let code = parts.next()?.parse::<i32>().ok()?;
    let ms = parts.next()?.parse::<u32>().ok()?;
    let reason = parts.next()?;
    if parts.next().is_some()
        || !(-255..=if matches!(key, "ref-retry" | "ref-age") {
            999999
        } else if key.starts_with("ref-") {
            9999
        } else {
            255
        })
            .contains(&code)
        || ms > 600000
        || !matches!(
            reason,
            "ok" | "failed"
                | "permission"
                | "space"
                | "missing"
                | "readonly"
                | "conflict"
                | "poses"
                | "openvr"
                | "timeout"
                | "busy"
                | "os"
                | "invalid"
                | "incomplete"
                | "registry"
                | "stream"
                | "path"
                | "reference"
                | "archive"
                | "cleanup"
                | "dashboard"
                | "restore"
                | "verify"
                | "restart"
                | "start"
                | "device"
                | "install"
                | "remove"
                | "absent"
        )
    {
        return None;
    }
    if matches!(key, "auto-left" | "auto-right") {
        if !(0..=15).contains(&code) {
            return None;
        }
        let names = ["index", "middle", "ring", "pinky"];
        let fallback = names
            .into_iter()
            .enumerate()
            .filter(|(j, _)| code & (1 << j) != 0)
            .map(|(_, n)| n)
            .collect::<Vec<_>>()
            .join(",");
        return Some(format!("Frame · {task} native fallback=[{fallback}]"));
    }
    if matches!(key, "caps-left" | "caps-right") {
        if code < 0 || ms & !(code as u32) != 0 {
            return None;
        }
        let names = [
            "trigger", "grip", "ring", "pinky", "bumper", "rest", "stick", "steam",
        ];
        let list = |mask: u32| {
            names
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, name)| *name)
                .collect::<Vec<_>>()
                .join(",")
        };
        return Some(format!(
            "Frame · {task} sampled=[{}] waiting=[{}] unregistered=[{}]",
            list(ms),
            list(code as u32 & !ms),
            list(!(code as u32))
        ));
    }
    if key == "caps-state" {
        return (0..=7).contains(&code).then(|| {
            format!(
                "Frame · skeleton_link={} live={} references={}",
                code & 1,
                code >> 1 & 1,
                code >> 2 & 1
            )
        });
    }
    if key == "smoothing" {
        return (0..=100)
            .contains(&code)
            .then(|| format!("Frame · {task} [{code}%]"));
    }
    if key == "ref-age" {
        return Some(format!("Frame · {task}  [{code} s ago]"));
    }
    if matches!(key, "ref-polls" | "ref-retry") {
        return Some(format!("Frame · {task} #{code}  [{reason}  {ms} ms]"));
    }
    let label = if reason == "openvr"
        && matches!(
            key,
            "ref-manifest"
                | "ref-handle-set"
                | "ref-handle-left"
                | "ref-handle-right"
                | "ref-update"
                | "ref-left-open"
                | "ref-left-fist"
                | "ref-right-open"
                | "ref-right-fist"
        ) {
        match code {
            1 => "NameNotFound",
            2 => "WrongType",
            3 => "InvalidHandle",
            4 => "InvalidParam",
            5 => "NoSteam",
            7 => "IPCError",
            8 => "NoActiveActionSet",
            9 => "InvalidDevice",
            10 => "InvalidSkeleton",
            11 => "InvalidBoneCount",
            13 => "NoData",
            14 => "BufferTooSmall",
            15 => "MismatchedActionManifest",
            16 => "MissingSkeletonData",
            17 => "InvalidBoneIndex",
            19 => "PermissionDenied",
            _ => reason,
        }
    } else {
        reason
    };
    Some(format!("Frame · {task}  [{label}  rc={code}  {ms} ms]"))
}

#[derive(Default)]
struct TraceReader {
    line: Vec<u8>,
    accepted: usize,
}
impl TraceReader {
    fn feed(&mut self, data: &[u8], tx: &Sender<Event>) {
        for &b in data {
            if self.accepted >= 256 {
                break;
            }
            if b == b'\n' {
                if self.line.len() <= 128 {
                    if let Some(msg) = diagnostic(&self.line) {
                        let _ = tx.send(Event::Detail(msg));
                        self.accepted += 1;
                    }
                }
                self.line.clear();
            } else if self.line.len() <= 128 {
                self.line.push(b);
            }
        }
    }
}
fn confirm(text: &str) -> bool {
    #[cfg(test)]
    {
        let _ = text;
        false
    }
    #[cfg(all(not(test), windows))]
    {
        let w = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                w(text).as_ptr(),
                w(tr("Frame 指尖调校")).as_ptr(),
                MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
            ) == IDYES
        }
    }
    // Linux has no MessageBox in this dependency set; ask on the
    // terminal that started the operation. A non-interactive caller
    // (stdin not a tty / EOF) safely declines.
    #[cfg(all(not(test), not(windows)))]
    {
        use std::io::Write as _;
        eprintln!("{text}\n[y/N] ");
        let _ = std::io::stderr().flush();
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).is_err() {
            return false;
        }
        matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
    }
}
struct Host {
    ip: Ipv4Addr,
    pin: Option<String>,
    fingerprint: Arc<OnceLock<String>>,
    rejected: Arc<OnceLock<bool>>,
}
impl client::Handler for Host {
    type Error = russh::Error;
    async fn check_server_key(
        &mut self,
        server: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = server else {
            return Ok(false);
        };
        let fp = key.fingerprint(HashAlg::Sha256).to_string();
        #[cfg(test)]
        eprintln!("Checking server identity");
        let known = keys::check_known_hosts(&self.ip.to_string(), 22, key);
        let trusted = match (&self.pin, known) {
            (_, Err(_)) => false,
            (Some(pin), _) => pin == &fp,
            (None, Ok(true)) => true,
            (None, Ok(false)) => confirm(&format!(
                "{}\n\n{}@{}\n{}\n\n{}",
                tr("首次连接，请核对头显的 SSH 指纹。"),
                USER,
                self.ip,
                fp,
                tr("仅在确认是自己的头显后继续。")
            )),
        };
        if trusted {
            let _ = self.fingerprint.set(fp);
        } else {
            let _ = self.rejected.set(true);
        }
        Ok(trusted)
    }
}
struct Connection {
    session: client::Handle<Host>,
    tx: Sender<Event>,
    fingerprint: String,
}
impl Connection {
    async fn login(
        ip: Ipv4Addr,
        pin: Option<String>,
        password: &str,
        tx: &Sender<Event>,
    ) -> Result<Self> {
        if password.is_empty() || password.contains('\0') {
            return Err("请输入头显 SSH 密码。");
        }
        let fingerprint = Arc::new(OnceLock::new());
        let rejected = Arc::new(OnceLock::new());
        let handler = Host {
            ip,
            pin,
            fingerprint: fingerprint.clone(),
            rejected: rejected.clone(),
        };
        let socket = tokio::time::timeout(
            Duration::from_secs(8),
            tokio::net::TcpStream::connect((ip, 22)),
        )
        .await
        .map_err(|_| CONNECT)?
        .map_err(|_| CONNECT)?;
        let _ = socket.set_nodelay(true);
        #[cfg(test)]
        eprintln!("Connected to selected headset, negotiating SSH");
        let config = client::Config {
            inactivity_timeout: Some(Duration::from_secs(480)),
            ..Default::default()
        };
        let mut session = tokio::time::timeout(
            Duration::from_secs(30),
            client::connect_stream(Arc::new(config), socket, handler),
        )
        .await
        .map_err(|_| TIMEOUT)?
        .map_err(|_err| {
            #[cfg(test)]
            eprintln!(
                "SSH protocol error category {:?}",
                std::mem::discriminant(&_err)
            );
            if rejected.get().is_some() {
                TRUST
            } else {
                CONNECT
            }
        })?;
        let fp = fingerprint.get().ok_or(TRUST)?.clone();
        let auth = tokio::time::timeout(
            Duration::from_secs(14),
            session.authenticate_password(USER, password),
        )
        .await
        .map_err(|_| TIMEOUT)?
        .map_err(|_| AUTH)?;
        if !auth.success() {
            return Err(AUTH);
        }
        Ok(Self {
            session,
            tx: tx.clone(),
            fingerprint: fp,
        })
    }
    async fn request(&self, command: String, input: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        tokio::time::timeout(Duration::from_secs(450), async {
            let mut channel = self
                .session
                .channel_open_session()
                .await
                .map_err(|_| REMOTE)?;
            channel.exec(true, command).await.map_err(|_| REMOTE)?;
            if !input.is_empty() {
                channel.data(input).await.map_err(|_| REMOTE)?;
            }
            channel.eof().await.map_err(|_| REMOTE)?;
            let mut out = Zeroizing::new(Vec::new());
            let mut success = false;
            let mut logs = TraceReader::default();
            let started = Instant::now();
            while let Some(msg) = channel.wait().await {
                match msg {
                    ChannelMsg::Data { data } => {
                        if out.len() + data.len() > 32768 {
                            return Err(REMOTE);
                        }
                        out.extend_from_slice(&data);
                    }
                    ChannelMsg::ExtendedData { data, ext: 1 } => logs.feed(&data, &self.tx),
                    ChannelMsg::ExitStatus { exit_status } => {
                        success = exit_status == 0;
                        let reason = if success { "ok" } else { "failed" };
                        if let Some(line) = diagnostic(
                            format!(
                                "FFT1 ssh {exit_status} {} {reason}",
                                started.elapsed().as_millis()
                            )
                            .as_bytes(),
                        ) {
                            let _ = self.tx.send(Event::Detail(line));
                        }
                    }
                    ChannelMsg::Failure => return Err(REMOTE),
                    ChannelMsg::Close => break,
                    _ => (),
                }
            }
            if !success {
                return Err(REMOTE);
            }
            Ok(out)
        })
        .await
        .map_err(|_| TIMEOUT)?
    }
    async fn manage(&self, op: &str, approved: bool) -> Result<serde_json::Value> {
        if !matches!(
            op,
            "inspect" | "query" | "install" | "disable" | "enable" | "uninstall"
        ) {
            return Err(REMOTE);
        }
        let cmd = format!(
            "python3 -c '{}' {} {} {}",
            MANAGER.replace('\'', "'\\''"),
            op,
            if approved { "confirmed" } else { "normal" },
            env!("FRAME_SHA")
        );
        let meta;
        let body = if op == "inspect" {
            use sha2::{Digest, Sha256};
            let peer = pairing::load().unwrap_or_default();
            meta = serde_json::to_vec(&serde_json::json!({
                "release":env!("FRAME_RELEASE"),
                "id":peer["id"].as_str().filter(|s| pairing::valid_id(s)).unwrap_or(""),
                "port":peer["port"].as_u64(),
                "sender":format!("{:x}",Sha256::digest(RELAY.as_bytes())),
                "host":format!("{:x}",Sha256::digest(include_bytes!("auto-host.py"))),
            }))
            .map_err(|_| LOCAL)?;
            meta.as_slice()
        } else if matches!(op, "query" | "disable") {
            &[][..]
        } else {
            PAYLOAD
        };
        let data = self.request(cmd, body).await?;
        let info: serde_json::Value = serde_json::from_slice(&data).map_err(|_| REMOTE)?;
        if let Some(drivers) = info.get("drivers") {
            driver_info::report("Frame", drivers, &self.tx);
        }
        if let Some(code) = info["error"].as_str() {
            return Err(problem(code));
        }
        if op == "inspect" {
            if ["present", "stream", "current", "paired"]
                .iter()
                .any(|&k| !info[k].is_boolean())
            {
                return Err(REMOTE);
            }
        } else if valid_version(&info).is_none() {
            return Err(REMOTE);
        }
        Ok(info)
    }
}
fn valid_version(v: &serde_json::Value) -> Option<&str> {
    let n = v["version"].as_str()?;
    (matches!(n, "unknown" | "none")
        || (n.split('.').count() == 3
            && n.split('.')
                .all(|x| !x.is_empty() && x.len() <= 3 && x.bytes().all(|b| b.is_ascii_digit()))))
    .then_some(n)
}
fn report(tx: &Sender<Event>, v: &serde_json::Value) {
    if let Some(n) = valid_version(v) {
        let _ = tx.send(Event::Version(n.into(), v["disabled"] == true));
    }
}
fn problem(code: &str) -> &'static str {
    match code {
        "stream" => "检测到新的串流连接，已停止操作，请重试。",
        "device" => "请确认所选设备是 Steam Frame。",
        "busy" => "头显调校面板仍在运行，请退出后重试。",
        "start" => "无法启动头显 SteamVR，请在头显上启动后重试。",
        "restart" | "verify" | "dashboard" => "头显启动验证失败，请查看执行日志中的恢复结果。",
        "path" => "插件路径含链接或其他应用文件，已停止清理。",
        "registry" => "无法读取或更新头显驱动注册，请检查 OpenVR 配置。",
        "cleanup" => "旧面板注销失败，请重启头显 SteamVR 后再试。",
        "restore" => "自动恢复未完成，已保留迁移备份。请复制执行日志。",
        "install" => "头显驱动安装失败，请检查磁盘空间和 SteamVR 状态。",
        "invalid" | "incomplete" => "无法读取头显插件状态，请尝试重新安装。",
        "absent" => "未安装头显驱动，请先点击一键安装。",
        "timeout" => TIMEOUT,
        "remove" => "头显卸载未完成，请检查面板是否已退出。",
        "archive" => "内嵌安装包校验失败。",
        _ => REMOTE,
    }
}
fn manifest_binary_value<'a>(app: &'a serde_json::Value, _root: &std::path::Path) -> Option<&'a str> {
    #[cfg(windows)]
    {
        app["binary_path_windows"].as_str()
    }
    #[cfg(not(windows))]
    {
        app["binary_path_linux"].as_str()
    }
}
fn pc_files_current(root: &std::path::Path, paths: &serde_json::Value) -> bool {
    let dir = root.join("framecurl_link");
    let manifest = fs::read(root.join("framecurl-auto.vrmanifest"))
        .ok()
        .and_then(|v| serde_json::from_slice::<serde_json::Value>(&v).ok())
        .unwrap_or_default();
    let app = &manifest["applications"][0];
    let eq_path = |s: &str, p: &std::path::Path| {
        let norm = |v: &str| v.replace('\\', "/").trim_end_matches('/').to_owned();
        #[cfg(windows)]
        {
            norm(s).eq_ignore_ascii_case(&norm(&p.to_string_lossy()))
        }
        #[cfg(not(windows))]
        {
            norm(s) == norm(&p.to_string_lossy())
        }
    };
    paths["external_drivers"].as_array().is_some_and(|a| {
        a.iter()
            .filter_map(|v| v.as_str())
            .filter(|s| eq_path(s, &dir))
            .count()
            == 1
    }) && root.join("auto.enabled").is_file()
        && app["app_key"] == "frame.finger.tuning.autosync"
        && manifest_binary_value(app, &root).is_some_and(|s| eq_path(s, &root.join(auto_name())))
        && fs::read_to_string(dir.join("driver.vrdrivermanifest"))
            .is_ok_and(|m| m.trim() == MANIFEST)
        && fs::read(driver_file(&dir)).ok().as_deref() == Some(super::DRIVER)
        && fs::read(root.join(auto_name()))
            .ok()
            .as_deref()
            == Some(include_bytes!(env!("FRAME_AUTO")))
}
fn pc_current(ip: Ipv4Addr) -> io::Result<bool> {
    let paths: serde_json::Value = serde_json::from_slice(&fs::read(openvr_paths()?)?)?;
    let peer = pairing::load()?;
    Ok(peer["host"] == ip.to_string()
        && peer["key"].as_array().is_some_and(|k| k.len() == 32)
        && peer["cert"].as_array().is_some_and(|c| c.len() > 128)
        && pc_files_current(&pc_dir()?, &paths))
}
fn driver_file(dir: &std::path::Path) -> std::path::PathBuf {
    #[cfg(windows)]
    {
        dir.join("bin/win64/driver_framecurl_link.dll")
    }
    #[cfg(unix)]
    {
        dir.join("bin/linux64/driver_framecurl_link.so")
    }
}
fn auto_name() -> &'static str {
    #[cfg(windows)]
    { "FrameCurlAuto.exe" }
    #[cfg(not(windows))]
    { "FrameCurlAuto" }
}
pub(super) fn pc_driver(remove: bool, tx: &Sender<Event>) -> Result<()> {
    pc_setup_logged(remove, |s| {
        let _ = tx.send(Event::Detail(s));
    })
    .map_err(|e| {
        let _ = tx.send(Event::Detail(format!(
            "PC · framecurl_link [{:?}, OS={}]",
            e.kind(),
            e.raw_os_error().unwrap_or(0)
        )));
        DRIVER
    })
}
pub(super) fn remove_local(tx: &Sender<Event>, keep_pair: bool) -> Result<bool> {
    let dir = pc_dir().map_err(|_| LOCAL)?;
    autostart::manifest("disable").map_err(|_| LOCAL)?;
    pc_driver(true, tx)?;
    let rx = dir.join(auto_name());
    let mf = dir.join("framecurl-auto.vrmanifest");
    let owned = fs::read(&mf)
        .ok()
        .and_then(|data| serde_json::from_slice::<serde_json::Value>(&data).ok())
        .is_some_and(|manifest| {
            let app = &manifest["applications"][0];
            app["app_key"] == "frame.finger.tuning.autosync"
                && manifest_binary_value(app, &dir)
                    .is_some_and(|path| std::path::Path::new(path) == rx.as_path())
        });
    for n in [
        "peer.bin",
        "auto.enabled",
        "pc-resume",
        "pc-restart",
        "pc-cleanup",
    ] {
        if keep_pair && n != "auto.enabled" {
            continue;
        }
        let file = dir.join(n);
        if file.exists() {
            fs::remove_file(file).map_err(|_| LOCAL)?;
        }
    }
    if !rx.is_symlink()
        && rx.is_file()
        && (owned || fs::read(&rx).ok().as_deref() == Some(include_bytes!(env!("FRAME_AUTO"))))
    {
        for _ in 0..20 {
            if fs::remove_file(&rx).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }
    if owned && !rx.exists() {
        fs::remove_file(&mf).map_err(|_| LOCAL)?;
    }
    let previous = dir.join(format!("{}.previous", auto_name()));
    let _ = fs::remove_file(&previous);
    let dll = driver_file(&dir.join("framecurl_link"));
    Ok(rx.exists() || previous.exists() || dll.exists() || dll.with_extension("previous").exists())
}
pub struct Login {
    pub ip: Ipv4Addr,
    pub pw: Secret,
    pub save: bool,
    pub use_saved: bool,
}
pub fn run(action: &str, login: Login, tx: &Sender<Event>) -> Result<&'static str> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| CONNECT)?;
    runtime.block_on(work(action, login, tx))
}
const CANCELLED: &str = "已取消，设备设置未变更。";
fn confirm_install(
    installing: bool,
    current: bool,
    streaming: bool,
    tx: &Sender<Event>,
) -> Result<bool> {
    if !installing || current {
        return Ok(false);
    }
    let (decision, answer) = std::sync::mpsc::channel();
    tx.send(Event::Restart {
        streaming,
        decision,
    })
    .map_err(|_| CANCELLED)?;
    if answer.recv() != Ok(true) {
        return Err(CANCELLED);
    }
    // A new stream starting after an offline confirmation is not covered.
    Ok(streaming)
}
async fn work(action: &str, mut login: Login, tx: &Sender<Event>) -> Result<&'static str> {
    if matches!(action, "query" | "install") {
        driver_info::pc(tx);
    }
    let ip = login.ip;
    let name = credentials::target(USER, ip);
    let saved = credentials::load(&name).map_err(|_| VAULT)?;
    let pin = saved.as_ref().map(|v| v.fingerprint.clone());
    let typed = !login.pw.is_empty();
    if !typed && login.use_saved {
        login.pw = saved.ok_or("请输入头显 SSH 密码。")?.password;
    }
    step(tx, "正在连接头显并校验指纹…");
    let connection = Connection::login(ip, pin, &login.pw, tx).await?;
    let installing = matches!(action, "install" | "frame_install");
    step(tx, "正在检查头显安装和串流状态…");
    let before = connection
        .manage(if installing { "inspect" } else { "query" }, false)
        .await?;
    #[cfg(test)]
    if action == "query" && typed {
        let reply=connection.request("python3 -c 'import hashlib,sys; print(hashlib.sha256(sys.stdin.buffer.read()).hexdigest())'".into(),PAYLOAD).await?;
        assert_eq!(
            std::str::from_utf8(&reply).unwrap().trim(),
            env!("FRAME_SHA")
        );
        println!("Verified embedded payload transport without writing files");
    }
    report(tx, &before);
    let mut waiting = before["refs_pending"] == true;
    let pending_message = if before["running"] == false {
        "已安装。打开头显调校应用后将自动获取参考姿态。"
    } else {
        PENDING
    };
    let skip_head = installing && before["current"] == true;
    let mut approved = confirm_install(installing, skip_head, before["stream"] == true, tx)?;
    if typed && login.save && action != "uninstall" {
        credentials::save(&name, USER, &connection.fingerprint, &login.pw).map_err(|_| VAULT)?;
        step(tx, "凭据已保存到当前账户。")
    }
    drop(login);
    if action == "query" {
        return Ok(if before["repair"] == true {
            "发现旧版或残留文件，请点击安装按钮以清理并重装。"
        } else if before["version"] == "none" {
            "头显未安装，可直接点击一键安装。"
        } else if before["disabled"] == true {
            "头显驱动已禁用。"
        } else if waiting && before["running"] != true {
            "已安装。打开头显调校应用后将自动获取参考姿态。"
        } else if waiting {
            PENDING
        } else if before["running"] == true {
            "头显驱动与面板运行正常。"
        } else {
            "已安装，头显面板未运行。"
        });
    }
    let both = matches!(action, "install" | "disable" | "enable" | "uninstall");
    if skip_head && !both {
        return Ok(if waiting {
            pending_message
        } else {
            "头显已是当前版本，已跳过安装。"
        });
    }
    let mut pc_live = false;
    let mut skip_pc = false;
    if both {
        step(tx, "正在检查电脑 SteamVR…");
        pc_live = pc_config::running().map_err(|_| PC)?;
        let registered = autostart::manifest_status("check").map_err(|_| PC)?;
        let _ = tx.send(Event::Detail(format!(
            "PC · SteamVR running={pc_live}  auto={registered}"
        )));
        skip_pc =
            installing && registered && before["paired"] == true && pc_current(ip).unwrap_or(false);
        if installing {
            let _ = tx.send(Event::Detail(format!(
                "PC · driver + sync + pairing current={skip_pc}"
            )));
        }
        if skip_head && skip_pc {
            return Ok(if waiting {
                pending_message
            } else {
                "电脑和头显均为当前版本，已跳过安装，无需重启。"
            });
        }
        if !skip_pc && matches!(action, "install" | "enable") {
            step(
                tx,
                if pc_live {
                    "电脑 SteamVR 正在运行，安装完成后请重启。"
                } else {
                    "电脑 SteamVR 已关闭，将直接安装并登记自动启动。"
                },
            );
        }
    }
    let op = match action {
        "frame_install" => "install",
        "frame_remove" => "uninstall",
        a => a,
    };
    if !approved && before["stream"] == true && !matches!(action, "uninstall" | "frame_remove") {
        approved = confirm(tr(
            "当前正在串流。继续可能中断手骨同步或重启头显 SteamVR，是否继续？",
        ));
        if !approved {
            return Err("已取消，设备设置未变更。");
        }
    }
    if matches!(action, "uninstall" | "frame_remove") {
        approved = true;
    }
    let mut retained = false;
    if skip_head {
        step(tx, "头显已是当前版本，已跳过安装。");
    } else {
        step(
            tx,
            match op {
                "disable" => "正在禁用头显调校…",
                "uninstall" => "正在卸载头显驱动并重启头显 SteamVR…",
                "install" if before["present"] == true => {
                    "发现已有插件，正在清理旧驱动和面板并重新安装…"
                }
                "install" => "正在安装头显驱动，完成后将自动重启头显 SteamVR…",
                _ => "正在启用头显驱动…",
            },
        );
        let result = connection.manage(op, approved).await?;
        waiting = result["refs_pending"] == true;
        retained = result["kept"] == true;
        report(tx, &result);
        if result["unchanged"] == true {
            step(tx, "头显驱动已启用。")
        }
        if result["restarted"] == true {
            step(tx, "头显 SteamVR 已重启并通过验证。")
        }
    }
    if waiting {
        step(tx, PENDING);
        if skip_pc || !both {
            return Ok(PENDING);
        }
    }
    if skip_pc {
        return Ok("头显已更新，电脑驱动与配对无需更改。");
    }
    if !both {
        return Ok(if op == "uninstall" {
            if retained {
                "已卸载头显驱动，保留校准。"
            } else {
                "头显清理完成。"
            }
        } else {
            "头显安装完成。"
        });
    }
    match action {
        "disable" => {
            autostart::manifest("disable").map_err(|_| LOCAL)?;
            Ok("双端已禁用，校准与配对已保留。")
        }
        "uninstall" => {
            step(tx, "正在解除本机配对并移除电脑驱动…");
            if pc_dir().map_err(|_| LOCAL)?.join("peer.bin").exists() {
                let script = autostart::setup_script(true).map_err(|_| PAIR)?;
                connection
                    .request("python3 -".into(), script.as_bytes())
                    .await
                    .map_err(|_| PAIR)?;
            }
            let pending = remove_local(tx, false)?;
            credentials::forget(&name).map_err(|_| VAULT)?;
            Ok(if pending {
                "已注销驱动，仍有文件占用。退出电脑 SteamVR 后再次卸载即可清理。"
            } else if !retained && pc_live {
                "双端清理完成。重启电脑 SteamVR 生效。"
            } else if !retained {
                "双端清理完成。"
            } else if pc_live {
                "双端驱动和本机配对已移除，校准已保留。重启电脑 SteamVR 生效。"
            } else {
                "双端驱动和本机配对已移除，校准已保留。"
            })
        }
        "install" | "enable" => {
            step(tx, "正在安装电脑驱动并配对…");
            pc_live |= pc_config::running().map_err(|_| PC)?;
            pc_driver(false, tx)?;
            let script = autostart::setup_script(false).map_err(|_| PAIR)?;
            let reply = connection
                .request("python3 -".into(), script.as_bytes())
                .await
                .map_err(|_| PAIR)?;
            step(tx, "正在注册后台自动同步…");
            autostart::accept(ip, &reply).map_err(|e| {
                let _ = tx.send(Event::Detail(format!(
                    "PC · autosync [{:?}, OS={}]",
                    e.kind(),
                    e.raw_os_error().unwrap_or(0)
                )));
                PAIR
            })?;
            let _ = tx.send(Event::Detail("PC · autosync registered [ok]".into()));
            if let Ok(root) = pc_dir() {
                let _ = fs::remove_file(root.join("pc-cleanup"));
                let _ = fs::remove_file(root.join("pc-resume"));
            }
            let restart = pc_live || pc_config::running().unwrap_or(true);
            Ok(if waiting {
                if restart {
                    PENDING_RESTART
                } else {
                    PENDING
                }
            } else {
                installed_message(restart)
            })
        }
        _ => Err(REMOTE),
    }
}
pub const PENDING: &str = "已安装，暂用原生手骨。头显调校应用运行时会自动重试，无需重装。";
pub const PENDING_RESTART: &str =
    "安装完成，请重启电脑 SteamVR。头显暂用原生手骨，参考姿态将自动重试。";
pub const RESTART: &str = "安装完成，请重启电脑端 SteamVR 以加载新驱动。";
pub fn installed_message(live: bool) -> &'static str {
    if live {
        RESTART
    } else {
        "安装完成。下次启动电脑 SteamVR 时会自动加载并同步。"
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restart_is_opt_in_only_for_a_real_headset_install() {
        let (tx, rx) = std::sync::mpsc::channel();
        assert_eq!(confirm_install(false, false, true, &tx), Ok(false));
        assert_eq!(confirm_install(true, true, true, &tx), Ok(false));
        assert!(rx.try_recv().is_err());
        for active in [false, true] {
            for reply in [None, Some(false), Some(true)] {
                let worker = tx.clone();
                let join =
                    std::thread::spawn(move || confirm_install(true, false, active, &worker));
                let Event::Restart {
                    streaming,
                    decision,
                } = rx.recv().unwrap()
                else {
                    panic!()
                };
                assert_eq!(active, streaming);
                if let Some(v) = reply {
                    decision.send(v).unwrap();
                }
                drop(decision);
                assert_eq!(
                    join.join().unwrap(),
                    if reply == Some(true) {
                        Ok(active)
                    } else {
                        Err(CANCELLED)
                    }
                );
            }
        }
    }
    #[test]
    fn logs_ignore_untrusted_output_and_handle_split_lines() {
        let mut log = TraceReader::default();
        let (tx, rx) = std::sync::mpsc::channel();
        log.feed(b"password=hidden\nFFT1 added 0 9 ok\nFFT1 adddriver ", &tx);
        log.feed(
            b"2 14 permission\nFFT1 ssh 0 2 secret\nFFT1 ssh 0 3 ok 10.0.0.1\n",
            &tx,
        );
        let lines: Vec<_> = rx
            .try_iter()
            .filter_map(|e| {
                if let Event::Detail(v) = e {
                    Some(v)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("vrpathreg adddriver") && lines[0].contains("rc=2"));
    }
    #[test]
    fn matching_pc_requires_registration_and_exact_files() {
        let root = std::env::temp_dir().join(format!("frame-pc-check-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let driver = root.join("framecurl_link");
        let dll = driver_file(&driver);
        fs::create_dir_all(dll.parent().unwrap()).unwrap();
        fs::write(&dll, super::super::DRIVER).unwrap();
        fs::write(driver.join("driver.vrdrivermanifest"), MANIFEST).unwrap();
        fs::write(root.join("auto.enabled"), "1").unwrap();
        let exe = root.join(auto_name());
        fs::write(&exe, include_bytes!(env!("FRAME_AUTO"))).unwrap();
        let mut app = serde_json::json!({"app_key":"frame.finger.tuning.autosync"});
        if let Some(o) = app.as_object_mut() {
            #[cfg(windows)]
            o.insert("binary_path_windows".into(), exe.to_string_lossy().into_owned().into());
            #[cfg(not(windows))]
            o.insert("binary_path_linux".into(), exe.to_string_lossy().into_owned().into());
        }
        fs::write(root.join("framecurl-auto.vrmanifest"),serde_json::json!({"applications":[app]}).to_string()).unwrap();
        let reg = serde_json::json!({"external_drivers":[driver]});
        assert!(pc_files_current(&root, &reg));
        assert!(!pc_files_current(&root, &serde_json::json!({})));
        fs::write(&dll, b"old").unwrap();
        assert!(!pc_files_current(&root, &reg));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn restart_notice_only_for_active_session() {
        assert_eq!(installed_message(true), RESTART);
        assert!(!installed_message(false).contains("重启"));
    }
    #[test]
    fn only_whitelisted_log_fields() {
        for s in ["10.0.0.1", "1.0.2\nsecret", "file/name", "1.2.3 credential"] {
            assert_eq!(valid_version(&serde_json::json!({"version":s})), None);
            assert_eq!(problem(s), REMOTE);
        }
    }
    #[test]
    fn reference_debug_preserves_only_expected_fields() {
        assert!(diagnostic(b"FFT1 caps-left 7 5 ok")
            .unwrap()
            .contains("sampled=[trigger,ring] waiting=[grip]"));
        assert!(diagnostic(b"FFT1 caps-left 0 3 ok").is_none());
        assert!(diagnostic(b"FFT1 ref-age 12412 0 ok")
            .unwrap()
            .contains("12412 s ago"));
        assert!(diagnostic(b"FFT1 wait-link 124 40010 timeout")
            .unwrap()
            .contains("skeleton hook"));
        let v = diagnostic(b"FFT1 ref-left-fist 16 932 openvr").unwrap();
        assert!(
            v.contains("Left / Fist") && v.contains("MissingSkeletonData") && v.contains("rc=16")
        );
        assert!(diagnostic(b"FFT1 ref-retry 1234 1100 poses")
            .unwrap()
            .contains("#1234"));
        assert!(diagnostic(b"FFT1 ref-private 1 17 openvr").is_none());
        assert!(diagnostic(b"FFT1 ref-right-open 13 12 openvr private").is_none());
    }
    #[test]
    fn version_and_links() {
        assert!(MANAGER.contains(&format!("VERSION = '{}'", env!("CARGO_PKG_VERSION"))));
        assert_eq!(
            GUIDE,
            "https://partner.steamgames.com/doc/steamhardware/steamframe/setup"
        );
        assert_eq!(USER, "steamos");
    }
    #[test]
    fn valid_versions() {
        for s in [env!("CARGO_PKG_VERSION"), "0.5.3", "unknown", "none"] {
            assert_eq!(valid_version(&serde_json::json!({"version":s})), Some(s));
        }
    }
    #[test]
    #[ignore = "Read-only query on an explicitly selected trusted Frame"]
    fn query_frame() {
        let mut pw = Zeroizing::new(String::new());
        std::io::stdin().read_line(&mut pw).unwrap();
        let ip = std::env::var("FRAME_TEST_ADDRESS")
            .unwrap()
            .parse()
            .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let result = run(
            "query",
            Login {
                ip,
                pw: Zeroizing::new(pw.trim_end_matches(['\r', '\n']).into()),
                save: false,
                use_saved: false,
            },
            &tx,
        );
        for event in rx.try_iter() {
            if let Event::Version(v, _) = event {
                println!("Detected version {v}")
            }
        }
        assert!(result.is_ok(), "{:?}", result.err());
    }
}
