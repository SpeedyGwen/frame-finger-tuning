//! Read-only inventory for support logs. Never disable a driver or share paths.
use super::{headset::Event, *};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    io::{Seek, SeekFrom},
    path::Path,
    sync::mpsc::Sender,
};

fn safe(s: &str) -> bool {
    s.len() <= 64
        && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes().any(|b| b.is_ascii_alphabetic())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
fn local_path(s: &str) -> bool {
    #[cfg(windows)]
    {
        s.as_bytes().get(1) == Some(&b':') && Path::new(s).is_absolute()
    }
    #[cfg(not(windows))]
    {
        Path::new(s).is_absolute()
    }
}
// Match user-reported names only as leads. A numeric prefix is a valid
// SteamVR driver name. A directory alone never establishes ownership.
fn hints(text: &str, names: &mut BTreeSet<&'static str>) {
    let compact: String = text
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if compact.contains("gunstockbuddy") {
        names.insert("GunstockBuddy");
    }
    if compact.contains("00vrinput") {
        names.insert("00vrinput");
    }
}
fn current_owner(raw: &str, pid: u32, recent: bool) -> Option<&str> {
    let mut fields = raw.split_whitespace();
    if pid == 0 || fields.next()?.strip_prefix("pid=")?.parse::<u32>().ok()? != pid {
        return None;
    }
    match fields.next()? {
        "unsupported-layout" => (),
        "ready" if recent => (),
        _ => return None,
    }
    fields
        .find_map(|x| x.strip_prefix("skeleton_owner="))
        .filter(|s| safe(s))
}
fn pc_inventory() -> io::Result<Value> {
    let config: Value = serde_json::from_slice(&fs::read(openvr_paths()?)?)?;
    let mut leads = BTreeSet::new();
    if let Some(rt) = config["runtime"][0].as_str().filter(|s| local_path(s)) {
        if let Ok(entries) = fs::read_dir(Path::new(rt).join("drivers")) {
            for entry in entries.flatten().take(256) {
                if entry.file_type().is_ok_and(|k| k.is_dir()) {
                    hints(&entry.file_name().to_string_lossy(), &mut leads);
                }
            }
        }
    }
    let mut registered = BTreeSet::new();
    let mut loaded = BTreeSet::new();
    for p in config["external_drivers"]
        .as_array()
        .into_iter()
        .flatten()
        .take(64)
    {
        let Some(path) = p.as_str().filter(|s| local_path(s)) else {
            continue;
        };
        for part in Path::new(path).iter().rev().take(4) {
            hints(&part.to_string_lossy(), &mut leads);
        }
        let manifest = Path::new(path).join("driver.vrdrivermanifest");
        if !manifest
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 65536)
        {
            continue;
        }
        let Ok(data) = fs::read(manifest) else {
            continue;
        };
        let Ok(cfg) = serde_json::from_slice::<Value>(&data) else {
            continue;
        };
        if let Some(name) = cfg["name"]
            .as_str()
            .filter(|s| safe(s) && *s != "framecurl_link")
        {
            registered.insert(name.to_owned());
        }
    }
    if let Some(log) = config["log"][0].as_str().filter(|s| local_path(s)) {
        if let Ok(mut f) = fs::File::open(Path::new(log).join("vrserver.txt")) {
            let mut data = Vec::new();
            let limit = 1024 * 1024;
            let _ = Read::by_ref(&mut f).take(limit).read_to_end(&mut data);
            if let Ok(meta) = f.metadata() {
                if meta.len() > limit
                    && f.seek(SeekFrom::Start(limit.max(meta.len() - limit)))
                        .is_ok()
                {
                    data.push(b'\n');
                    let _ = f.take(limit).read_to_end(&mut data);
                }
            }
            for line in String::from_utf8_lossy(&data).lines() {
                if let Some((_, msg)) = line.split_once("Loaded server driver ") {
                    hints(msg, &mut leads);
                }
                let Some((name, _)) = line
                    .split_once("Loaded server driver ")
                    .and_then(|(_, s)| s.split_once(" (IServerTrackedDeviceProvider_"))
                else {
                    continue;
                };
                if safe(name)
                    && !matches!(
                        name,
                        "framecurl_link"
                            | "vrlink"
                            | "lighthouse"
                            | "oculus"
                            | "htc"
                            | "gamepad"
                            | "null"
                            | "indexcontroller"
                            | "indexhmd"
                            | "frame_controller"
                            | "frame_hmd"
                            | "prism"
                    )
                {
                    loaded.insert(name.to_owned());
                }
            }
        }
    }
    let status = pc_dir()?.join("status.txt");
    let mut owners = json!({});
    // An init-time refusal is written once and has no periodic heartbeat.
    // Match it to the running vrserver rather than expiring it after 5 s.
    if let Ok(Some(pid)) = pc_config::server_pid() {
        let raw = fs::read_to_string(&status).unwrap_or_default();
        let recent = status
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|t| t.as_secs() < 5);
        if let Some(name) = current_owner(&raw, pid, recent) {
            owners["skeleton"] = name.into();
        }
    }
    Ok(json!({"registered":registered,"loaded":loaded,"owners":owners,"hints":leads}))
}
pub fn pc(tx: &Sender<Event>) {
    if let Ok(info) = pc_inventory() {
        report("PC", &info, tx);
        let _ = tx.send(Event::Detail(format!(
            "PC · external registrations={} logged drivers={} other skeleton callbacks={}",
            info["registered"].as_array().map_or(0, Vec::len),
            info["loaded"].as_array().map_or(0, Vec::len),
            info["owners"].as_object().map_or(0, |x| x.len())
        )));
    } else {
        let _ = tx.send(Event::Step("没有可用的插件记录。"));
    }
}
pub fn report(source: &str, info: &Value, tx: &Sender<Event>) {
    let mut leads = BTreeSet::new();
    for key in ["registered", "loaded", "hints"] {
        for name in info[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|s| safe(s))
            .take(64)
        {
            hints(name, &mut leads);
        }
    }
    for key in ["button", "scalar", "skeleton"] {
        if let Some(name) = info["owners"][key].as_str().filter(|s| safe(s)) {
            hints(name, &mut leads);
        }
    }
    for name in leads {
        let label = if name == "GunstockBuddy" {
            "Gunstock Buddy"
        } else {
            "00vrinput…"
        };
        let matches = |names: &str| {
            info[names]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|s| {
                    let mut tags = BTreeSet::new();
                    hints(s, &mut tags);
                    tags.contains(name)
                })
        };
        let evidence = if matches("loaded") {
            "有加载记录"
        } else if matches("registered") {
            "已注册"
        } else {
            "名称匹配"
        };
        let _ = tx.send(Event::Candidate(format!(
            "{source} · {label} ({})",
            language::tr(evidence)
        )));
    }
    for (k, title) in [
        ("registered", "registered"),
        ("loaded", "load recorded in SteamVR log"),
    ] {
        let names = info[k]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|s| safe(s))
            .take(24)
            .collect::<Vec<_>>();
        if !names.is_empty() {
            let _ = tx.send(Event::Detail(format!(
                "{source} · {title} (not evidence of conflict): {}",
                names.join(", ")
            )));
        }
    }
    for k in ["button", "scalar", "skeleton"] {
        if let Some(name) = info["owners"][k].as_str().filter(|s| safe(s)) {
            let _ = tx.send(Event::Owner(format!("{source} · {k} → {name}")));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_current_driver_owner_is_reported() {
        let refused = "pid=17 unsupported-layout skeleton_owner=driver_00vrinput.DLL";
        assert_eq!(
            current_owner(refused, 17, false),
            Some("driver_00vrinput.DLL")
        );
        assert_eq!(current_owner(refused, 18, true), None);
        let ok = "pid=17 ready skeleton_owner=driver_smoother.dll";
        assert!(current_owner(ok, 17, true).is_some());
        assert!(current_owner(ok, 17, false).is_none());
        assert!(
            current_owner("pid=17 ready skeleton_owner=C:/private/test.dll", 17, true).is_none()
        );
    }
    #[test]
    fn numeric_input_driver_is_only_a_lead() {
        assert!(safe("00vrinput_test"));
        assert!(!safe("192.168.1.1"));
        let mut leads = BTreeSet::new();
        hints("Gunstock Buddy/00VRInput_test", &mut leads);
        assert_eq!(leads.len(), 2);
        let (tx, rx) = std::sync::mpsc::channel();
        report(
            "PC",
            &json!({"registered":["00vrinput_test"],"hints":["00vrinput"]}),
            &tx,
        );
        assert!(matches!(rx.try_recv(),Ok(Event::Candidate(s)) if s.contains("00vrinput")));
        assert!(matches!(rx.try_recv(), Ok(Event::Detail(_))));
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn only_explicit_callback_evidence_warns() {
        let (tx, rx) = std::sync::mpsc::channel();
        report(
            "Frame",
            &json!({"registered":["third","C:/person/app"],"loaded":["test"],"owners":{"scalar":"driver_abc.so","button":"bad\nname"}}),
            &tx,
        );
        let mut warnings = 0;
        for e in rx.try_iter() {
            match e {
                Event::Owner(s) => {
                    warnings += 1;
                    assert!(s.ends_with("driver_abc.so"));
                }
                Event::Detail(s) => assert!(!s.contains("person")),
                _ => panic!(),
            }
        }
        assert_eq!(warnings, 1);
    }
}
