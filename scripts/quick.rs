//! GUI and command-line launcher. The GUI and the legacy OpenSSH CLI share the same payload.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
mod autostart;
mod credentials;
mod desktop;
mod discovery;
mod driver_info;
mod updates;
mod headset;
mod language;
mod pairing;
mod pc_config;
mod pc_manage;
use std::{
    io::{self, Write},
    net::Ipv4Addr,
    path::PathBuf,
    process::{Command, Stdio},
};
static PAYLOAD: &[u8] = include_bytes!(env!("FRAME_BUNDLE"));
fn ask(s: &str) -> io::Result<String> {
    print!("{s}");
    io::stdout().flush()?;
    let mut x = String::new();
    io::stdin().read_line(&mut x)?;
    Ok(x.trim().to_owned())
}
fn host(s: &str) -> Option<Ipv4Addr> {
    s.parse::<Ipv4Addr>().ok().filter(|x| x.is_private())
}
fn command(action: &str, when: &str) -> String {
    format!(
        r#"set -eu; umask 077; d=$(mktemp -d); trap 'rm -rf -- "$d"' EXIT; cd "$d"; cat > app.tgz; echo '{}  app.tgz' | sha256sum -c -; tar xzf app.tgz; sh quick.sh {} {}"#,
        env!("FRAME_SHA"),
        action,
        when
    )
}
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    net::UdpSocket,
    time::Instant,
};
const RELAY: &str = include_str!("send-hand.py");
const DRIVER: &[u8] = include_bytes!(env!("FRAME_PC_DRIVER"));
const MANIFEST: &str = r#"{"name":"framecurl_link","directory":"","alwaysActivate":true,"resourceOnly":false,"hmd_presence":[],"loadPriority":-10}"#;
#[cfg(windows)]
fn local() -> io::Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("找不到 LocalAppData"))
}
#[cfg(unix)]
fn local() -> io::Result<PathBuf> {
    if let Some(v) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(v));
    }
    let home = std::env::var_os("HOME").ok_or_else(|| io::Error::other("找不到 HOME"))?;
    Ok(PathBuf::from(home).join(".local/share"))
}
fn pc_dir() -> io::Result<PathBuf> {
    Ok(local()?.join("FrameCurlLink"))
}
// OpenVR's registry file: %LOCALAPPDATA%\openvr\openvrpaths.vrpath on
// Windows, $XDG_CONFIG_HOME/openvr/openvrpaths.vrpath (default
// ~/.config/openvr/) on Linux.
#[cfg(windows)]
fn openvr_paths() -> io::Result<PathBuf> {
    Ok(local()?.join("openvr/openvrpaths.vrpath"))
}
#[cfg(unix)]
fn openvr_paths() -> io::Result<PathBuf> {
    if let Some(v) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(v).join("openvr/openvrpaths.vrpath"));
    }
    let home = std::env::var_os("HOME").ok_or_else(|| io::Error::other("找不到 HOME"))?;
    Ok(PathBuf::from(home).join(".config/openvr/openvrpaths.vrpath"))
}
fn reg() -> io::Result<PathBuf> {
    let raw = fs::read_to_string(openvr_paths()?)?;
    let config: serde_json::Value = serde_json::from_str(&raw)?;
    let path = config["runtime"][0]
        .as_str()
        .ok_or_else(|| io::Error::other("未找到 SteamVR 运行路径"))?;
    #[cfg(windows)]
    let reg = PathBuf::from(path).join("bin/win64/vrpathreg.exe");
    #[cfg(unix)]
    let reg = PathBuf::from(path).join("bin/linux64/vrpathreg");
    if reg.is_absolute() && reg.is_file() {
        Ok(reg)
    } else {
        Err(io::Error::other("请先运行一次 SteamVR"))
    }
}
fn registered_driver(dir: &std::path::Path) -> io::Result<bool> {
    let meta: serde_json::Value =
        serde_json::from_slice(&fs::read(openvr_paths()?)?)?;
    Ok(meta["external_drivers"].as_array().is_some_and(|rows| {
        rows.iter().filter_map(|row| row.as_str()).any(|s| {
            let norm = |v: &str| v.replace('\\', "/").trim_end_matches('/').to_owned();
            #[cfg(windows)]
            {
                norm(s).eq_ignore_ascii_case(&norm(&dir.to_string_lossy()))
            }
            #[cfg(not(windows))]
            {
                norm(s) == norm(&dir.to_string_lossy())
            }
        })
    }))
}
fn pc_setup(remove: bool) -> io::Result<()> {
    pc_setup_logged(remove, |_| {})
}
fn pc_setup_logged(remove: bool, log: impl Fn(String)) -> io::Result<()> {
    let tool = reg()?;
    let root = pc_dir()?.join("framecurl_link");
    #[cfg(windows)]
    let dll = root.join("bin/win64/driver_framecurl_link.dll");
    #[cfg(unix)]
    let dll = root.join("bin/linux64/driver_framecurl_link.so");
    let manifest = root.join("driver.vrdrivermanifest");
    let invoke = |action: &str| -> io::Result<std::process::Output> {
        #[cfg(windows)]
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new(&tool);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        cmd.arg(action);
        if action != "show" {
            cmd.arg(&root);
        }
        let start = Instant::now();
        let result = cmd.output();
        let status = match &result {
            Ok(out) => format!(
                "{}  rc={}",
                if out.status.success() { "ok" } else { "failed" },
                out.status.code().unwrap_or(-1)
            ),
            Err(e) => format!("OS error {}", e.raw_os_error().unwrap_or(-1)),
        };
        log(format!(
            "PC · vrpathreg {action}  [{status}  {} ms]",
            start.elapsed().as_millis()
        ));
        result
    };
    if root.exists() && (!manifest.is_file() || fs::read_to_string(&manifest)?.trim() != MANIFEST) {
        return Err(io::Error::other("目录中有不同版本的驱动，已保留原文件。"));
    }
    if remove {
        if pc_dir()?.join("auto.enabled").is_file() {
            autostart::manifest("disable")?;
        }
        let listed = invoke("show")?;
        if !listed.status.success() {
            return Err(io::Error::other("无法查询驱动注册"));
        }
        if registered_driver(&root)? && !invoke("removedriver")?.status.success() {
            return Err(io::Error::other("取消注册失败"));
        }
        if registered_driver(&root)? {
            return Err(io::Error::other("取消注册失败"));
        }
        if !root.exists() {
            return Ok(());
        }
        println!("已取消注册。正在运行的 SteamVR 需要重启。");
        let _ = fs::remove_file(dll.with_extension("previous"));
        // The exact owned driver manifest was checked above. An older installed
        // DLL may differ from the one in this installer.
        if !dll.try_exists()? || (!dll.is_symlink() && fs::remove_file(&dll).is_ok()) {
            fs::remove_file(&manifest)?;
            #[cfg(windows)]
        let dirs = ["bin/win64", "bin", ""];
        #[cfg(unix)]
        let dirs = ["bin/linux64", "bin", ""];
        for d in dirs {
                let _ = fs::remove_dir(root.join(d));
            }
        }
        return Ok(());
    }
    #[cfg(windows)]
    fs::create_dir_all(root.join("bin/win64"))?;
    #[cfg(unix)]
    fs::create_dir_all(root.join("bin/linux64"))?;
    if !manifest.exists() {
        fs::write(&manifest, MANIFEST)?;
    }
    if fs::read(&dll).ok().as_deref() != Some(DRIVER) {
        let tmp = dll.with_extension("new");
        fs::write(&tmp, DRIVER)?;
        let backup = dll.with_extension("previous");
        if dll.exists() {
            fs::rename(&dll, &backup)?
        }
        if let Err(e) = fs::rename(&tmp, &dll) {
            if backup.exists() {
                let _ = fs::rename(&backup, &dll);
            }
            return Err(e);
        }
    }
    let _ = fs::remove_file(dll.with_extension("previous"));
    log("PC · framecurl_link DLL + manifest [ok]".into());
    let shown = invoke("show")?;
    if !shown.status.success() {
        return Err(io::Error::other("无法查询驱动注册"));
    }
    if !registered_driver(&root)? && !invoke("adddriver")?.status.success() {
        return Err(io::Error::other("注册失败。"));
    }
    println!(
        "{}",
        if pc_config::running()? {
            "已安装电脑驱动，请重启电脑 SteamVR。"
        } else {
            "已安装电脑驱动，下次启动 SteamVR 生效。"
        }
    );
    Ok(())
}
fn relay<R: Read>(r: R) -> io::Result<()> {
    let mut reader = BufReader::new(r);
    let mut magic = String::new();
    reader.read_line(&mut magic)?;
    if magic.trim() != "FrameCurl-1" {
        return Err(io::Error::other(
            "头显未返回手骨流。请确认运行头显 SteamVR 并检查 SSH 提示。",
        ));
    }
    let p = pc_dir()?.join("port.txt");
    let port = fs::read_to_string(&p)?
        .trim()
        .parse::<u16>()
        .map_err(|_| io::Error::other("驱动端口无效"))?;
    let socket = UdpSocket::bind("127.0.0.1:0")?;
    socket.connect(("127.0.0.1", port))?;
    let mut frame = [0u8; 1992];
    let mut check = Instant::now();
    let mut status = 255;
    println!("已连接。请保持窗口开启。关闭窗口或按 Ctrl+C 恢复电脑原生输入。");
    loop {
        if let Err(e) = reader.read_exact(&mut frame) {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                break;
            } else {
                return Err(e);
            }
        }
        if &frame[..4] != b"FC01" || frame[4] > 14 || frame[5] > 3 {
            return Err(io::Error::other("数据格式不符"));
        }
        if status != frame[5] {
            status = frame[5];
            println!(
                "{}",
                match status {
                    3 => "正在同步双手",
                    1 => "正在同步左手",
                    2 => "正在同步右手",
                    _ => "等待手柄或收起 SteamVR 面板",
                }
            );
        }
        socket.send(&frame)?;
        if check.elapsed().as_secs() >= 1 {
            check = Instant::now();
            if fs::read_to_string(&p).unwrap_or_default().trim() != port.to_string() {
                break;
            }
        }
    }
    println!("同步已停止。");
    Ok(())
}
fn connect_hands(ssh: PathBuf, ip: Ipv4Addr, user: &str) -> io::Result<()> {
    if !pc_dir()?.join("port.txt").is_file() {
        return Err(io::Error::other("请先选 5 安装电脑驱动并重启 SteamVR。"));
    }
    let mut child = Command::new(ssh)
        .args([
            "-T",
            "-o",
            "ConnectTimeout=10",
            "-o",
            "ServerAliveInterval=5",
            "-o",
            "ServerAliveCountMax=2",
            "-o",
            "ForwardAgent=no",
            "-o",
            "ClearAllForwardings=yes",
        ])
        .arg(format!("{user}@{ip}"))
        .arg("python3 -u -")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let outcome = child
        .stdin
        .take()
        .unwrap()
        .write_all(RELAY.as_bytes())
        .and_then(|_| relay(child.stdout.take().unwrap()));
    let _ = child.kill();
    let _ = child.wait();
    outcome
}
fn run() -> io::Result<()> {
    let args = std::env::args().collect::<Vec<_>>();
    match args.get(1).map(String::as_str) {
        Some("--licenses") => {
            print!("{}", include_str!("THIRD-PARTY-NOTICES.txt"));
            return Ok(());
        }
        Some("--pair-script") => {
            print!("{}", autostart::setup_script(false)?);
            return Ok(());
        }
        Some("--auto-state") => return autostart::manifest("check"),
        Some("--auto-enable") => return autostart::manifest("enable"),
        Some("--auto-disable") => return autostart::manifest("disable"),
        Some("--pc-install") => return pc_setup(false),
        Some("--pair-in") => {
            let ip = args
                .get(2)
                .and_then(|s| host(s))
                .ok_or_else(|| io::Error::other("Invalid address"))?;
            let mut data = vec![];
            io::stdin().take(20000).read_to_end(&mut data)?;
            return autostart::accept(ip, &data);
        }
        _ => (),
    }
    if std::env::args().nth(1).as_deref() == Some("--relay-stdin") {
        return relay(io::stdin().lock());
    }
    if std::env::args().nth(1).as_deref() == Some("--pc-status") {
        println!(
            "{}\n{}",
            reg()?.display(),
            fs::read_to_string(pc_dir()?.join("status.txt"))?
        );
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some("--check") {
        println!("{} bytes   SHA256 {}", PAYLOAD.len(), env!("FRAME_SHA"));
        return Ok(());
    }
    if args[1] != "--cli" {
        return Err(io::Error::other("未知参数"));
    }
    println!("Frame 指尖调校   |   连续手骨 Release   1.1.0 · 100 Hz\n\n1  头显端安装或升级，保留现有校准\n2  查询驱动状态\n3  恢复原生手骨，保留调校面板\n4  头显端回退版本，首次安装则卸载\n\n5  安装电脑端 SteamVR 配套驱动\n6  临时手动同步（仅排障）\n7  取消注册电脑端驱动\n8  查询电脑端状态\n9  配对并启用自动同步（推荐，仅首次需要）\n10  关闭自动同步并解除配对\n11  仅暂停电脑端自动同步\n12  恢复自动同步\n0  退出\n");
    let action = match ask("请选择 [0] > ")?.as_str() {
        "1" => "install",
        "2" => "status",
        "3" => "off",
        "4" => "rollback",
        "5" => return pc_setup(false),
        "6" => "connect",
        "7" => return pc_setup(true),
        "9" => "pair",
        "10" => "unpair",
        "11" => return autostart::manifest("disable"),
        "12" => {
            pairing::load()?;
            return autostart::manifest("enable");
        }
        "8" => {
            println!(
                "{}",
                fs::read_to_string(pc_dir()?.join("rates.txt")).unwrap_or_default()
            );
            println!(
                "{}",
                fs::read_to_string(pc_dir()?.join("auto-status.txt")).unwrap_or_default()
            );
            println!(
                "{}",
                fs::read_to_string(pc_dir()?.join("status.txt"))
                    .unwrap_or_else(|_| "尚未读取到驱动状态。".into())
            );
            return Ok(());
        }
        _ => return Ok(()),
    };
    if action == "install" {
        println!("安装无需唤醒手柄或收起面板。若参考姿态暂不可用，启动后将自动重试。");
    }
    if action == "rollback" {
        println!("若本工具为首次安装，请先在头显中退出调校应用。");
    }
    let address = ask("头显的局域网 IPv4 地址（可填 用户名@地址） > ")?;
    let (user, address) = address.split_once('@').unwrap_or(("steamos", &address));
    if user.is_empty()
        || user.starts_with('-')
        || !user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(io::Error::other("无效用户名"));
    }
    let Some(ip) = host(address) else {
        println!("地址无效，请填写内网 IPv4 地址。");
        return Ok(());
    };
    let when = if action=="install" {
        if !ask("安装或升级将重启头显 SteamVR，串流会中断。确认继续？ [y/N] > ")?.eq_ignore_ascii_case("y") {
            println!("已取消，设备设置未变更。");
            return Ok(());
        }
        "restart"
    } else if action=="rollback"
        && ask("完成后立即重启头显 SteamVR？串流会中断 [y/N] > ")?.eq_ignore_ascii_case("y")
    {
        "restart"
    } else {
        "later"
    };
    #[cfg(windows)]
    let ssh = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
        .join(r"System32\OpenSSH\ssh.exe");
    #[cfg(unix)]
    let ssh = PathBuf::from("ssh");
    #[cfg(windows)]
    if !ssh.is_file() {
        println!("需要 Windows 可选功能中的 OpenSSH 客户端。");
        return Ok(());
    }
    println!("请在 OpenSSH 提示时核对头显指纹并输入密码。密码不会回显，本工具不保存密码。");
    if action == "pair" || action == "unpair" {
        return autostart::pair(ssh, ip, user, action == "unpair");
    }
    if action == "connect" {
        if pc_dir()?.join("auto.enabled").exists() {
            println!("自动同步已启用。如需临时手动连接，请先选 11。");
            return Ok(());
        }
        return connect_hands(ssh, ip, user);
    }
    let mut child = Command::new(ssh)
        .args([
            "-T",
            "-o",
            "ConnectTimeout=10",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "ForwardAgent=no",
        ])
        .arg(format!("{user}@{ip}"))
        .arg(command(action, when))
        .stdin(Stdio::piped())
        .spawn()?;
    let write = child.stdin.take().unwrap().write_all(PAYLOAD);
    let status = child.wait()?;
    if !status.success() || write.is_err() {
        return Err(io::Error::other(
            "操作未完成。请检查上方提示，或使用头显本机安装包。",
        ));
    } else {
        println!("操作完成。");
    }
    Ok(())
}
#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn AttachConsole(pid: u32) -> i32;
    fn AllocConsole() -> i32;
    fn SetConsoleOutputCP(page: u32) -> i32;
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 1 || args[1] == "--preview" {
        if let Err(e) = desktop::open(&args) {
            eprintln!("{e}");
            std::process::exit(1)
        }
        return;
    }
    #[cfg(windows)]
    unsafe {
        if AttachConsole(u32::MAX) == 0 && args[1] == "--cli" {
            AllocConsole();
        }
        if args[1] == "--cli" {
            SetConsoleOutputCP(65001);
        }
    }
    let error = if let Err(e) = run() {
        eprintln!(
            "{}  {}",
            language::tr("操作失败"),
            language::tr(&e.to_string())
        );
        true
    } else {
        false
    };
    if std::env::args().len() == 1 {
        let _ = ask("按回车退出 ");
    }
    if error {
        std::process::exit(1)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses() {
        assert!(host("192.168.1.2").is_some());
        for t in ["1.1.1.1", "-x", "10.0.0.1;id", "localhost", ""] {
            assert!(host(t).is_none())
        }
    }
    #[test]
    fn bundle() {
        assert_eq!(&PAYLOAD[..2], &[31, 139]);
        assert_eq!(env!("FRAME_SHA").len(), 64)
    }
}
