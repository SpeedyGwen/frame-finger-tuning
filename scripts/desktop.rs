//! Frame Finger Tuning desktop control center. All potentially blocking tasks run off the UI thread.
use super::language::tr;
use super::*;
use eframe::egui::{
    self as e, pos2, vec2, Align2, Color32 as C, FontId, RichText as T, Stroke, Vec2,
};
use std::{
    collections::VecDeque,
    path::Path,
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};
const BG: C = C::from_rgb(14, 21, 29);
const PANEL: C = C::from_rgb(24, 35, 47);
const EDGE: C = C::from_rgb(46, 63, 79);
const TEXT: C = C::from_rgb(235, 243, 249);
const MUTED: C = C::from_rgb(156, 177, 196);
const GREEN: C = C::from_rgb(98, 228, 191);
const AMBER: C = C::from_rgb(255, 201, 119);
const RED: C = C::from_rgb(255, 150, 145);
fn address(v: &str) -> io::Result<Ipv4Addr> {
    host(v.trim()).ok_or_else(|| io::Error::other(headset::INVALID))
}
fn file(p: &Path) -> String {
    fs::read_to_string(p).unwrap_or_default()
}
// Windows can expose a transient sharing violation as a status snapshot
// is replaced. Retry once, never keep reporting an expired snapshot.
fn snapshot(p: &Path) -> String {
    match fs::read_to_string(p) {
        Ok(s) if !s.is_empty() => s,
        _ => file(p),
    }
}
fn fresh(p: &Path, limit: u64) -> bool {
    p.metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|d| d.as_secs() < limit)
}
fn get(s: &str, k: &str) -> String {
    s.split_whitespace()
        .find_map(|v| v.strip_prefix(k))
        .unwrap_or("")
        .into()
}
// Compare consecutive driver snapshots. Older drivers only report counters.
// Even on newer drivers a busy pose slot can briefly hide a successful submission.
#[derive(Default, Clone, PartialEq)]
struct SubmissionCounters {
    pid: u32,
    counts: [u64; 2],
    changed: [Option<Instant>; 2],
}
impl SubmissionCounters {
    fn read(&mut self, drv: &str, connected: bool, now: Instant) -> (u8, u8) {
        if !connected {
            *self = Self::default();
            return (0, 0);
        }
        let reported = submission_state(drv, true);
        let modern = drv.contains("synced=");
        let pair = |k: &str| drv.split_once(k)?.1.split_once(']')?.0.split_once(',');
        let Some((l, r)) = pair("submitted=[") else {
            return reported;
        };
        let (Ok(left), Ok(right), Ok(pid)) = (
            l.trim().parse::<u64>(),
            r.trim().parse::<u64>(),
            get(drv, "pid=").parse::<u32>(),
        ) else {
            return reported;
        };
        let Some((l, r)) = pair("active=[") else {
            return reported;
        };
        let active = [l.trim() == "true", r.trim() == "true"];
        let (mut rx, mut synced) = reported;
        let mask = get(drv, "hands=")
            .parse::<u8>()
            .ok()
            .filter(|m| *m <= 3)
            .unwrap_or(0);
        for (i, n) in [left, right].into_iter().enumerate() {
            if modern {
                // An advancing counter confirms delivery only when the newest
                // packet still contains this hand. Expire after one report.
                if pid != self.pid || n < self.counts[i] || mask & (1 << i) == 0 {
                    self.changed[i] = None;
                } else if n > self.counts[i] {
                    self.changed[i] = Some(now);
                }
                if self.changed[i]
                    .is_some_and(|t| now.duration_since(t) < Duration::from_millis(400))
                {
                    rx |= 1 << i;
                    synced |= 1 << i;
                }
                self.counts[i] = n;
                continue;
            }
            if self.pid != pid || n < self.counts[i] || !active[i] {
                self.changed[i] = None;
            } else if n > self.counts[i] {
                self.changed[i] = Some(now);
            }
            self.counts[i] = n;
            if active[i] {
                rx |= 1 << i;
                if self.changed[i]
                    .is_some_and(|t| now.duration_since(t) < Duration::from_millis(1600))
                {
                    synced |= 1 << i;
                }
            }
        }
        self.pid = pid;
        (rx, synced)
    }
}
#[derive(Default, Clone, PartialEq)]
struct Monitor {
    running: bool,
    installed: bool,
    paired: bool,
    enabled: bool,
    link: bool,
    hands: u8,
    received: u8,
    hz: Option<f32>,
    hand_hz: [Option<f32>; 2],
    direct: Option<bool>,
    missed: u32,
    gaps: [u64; 3],
    mode: u8,
    issue: String,
    driver: bool,
}
fn submission_state(drv: &str, connected: bool) -> (u8, u8) {
    if !connected {
        return (0, 0);
    }
    let bits = |key| {
        get(drv, key)
            .parse::<u8>()
            .ok()
            .filter(|v| *v <= 3)
            .unwrap_or_default()
    };
    let rx = bits("received=");
    (rx, rx & bits("synced="))
}
fn hand_rates(drv: &str, current: bool, received: u8) -> [Option<f32>; 2] {
    std::array::from_fn(|i| {
        if !current || received & (1 << i) == 0 {
            return None;
        }
        get(drv, ["left_hz=", "right_hz="][i])
            .parse::<f32>()
            .ok()
            .filter(|n| n.is_finite() && (0.0..=1000.).contains(n))
    })
}
fn hz_text(v: Option<f32>) -> String {
    v.map_or_else(|| "— Hz".into(), |rate| format!("{rate:.1} Hz"))
}
fn relay_rate(rates: &str, link: bool) -> Option<f32> {
    if !link {
        return None;
    }
    if get(rates, "hands=") == "0" {
        return Some(0.);
    }
    let rate = get(rates, "valid_hz=");
    (if rate.is_empty() {
        get(rates, "output_hz=")
    } else {
        rate
    })
    .parse::<f32>()
    .ok()
    .filter(|v| v.is_finite() && (0.0..=1000.).contains(v))
}
impl Monitor {
    fn read(dir: &Path, counters: &mut SubmissionCounters) -> Self {
        let dp = dir.join("status.txt");
        let rp = dir.join("rates.txt");
        let relay = snapshot(&dir.join("auto-status.txt"));
        let drv = snapshot(&dp);
        let rates = snapshot(&rp);
        let enabled = dir.join("auto.enabled").exists();
        #[cfg(windows)]
        let driver = dir
            .join("framecurl_link/bin/win64/driver_framecurl_link.dll")
            .is_file();
        #[cfg(unix)]
        let driver = dir
            .join("framecurl_link/bin/linux64/driver_framecurl_link.so")
            .is_file();
        let running = fresh(&dp, 5) && drv.contains(" ready devices=");
        let paired = dir.join("peer.bin").is_file();
        let installed = reg().is_ok();
        let issue = if !installed {
            "请先安装并运行一次 SteamVR"
        } else if drv.contains("unsupported-layout") || drv.contains("unsupported-api") {
            "当前驱动接口不可用，已保留原生输入"
        } else if enabled && relay.contains("pairing-") {
            "配对信息失效，请重新配对"
        } else {
            ""
        };
        let direct = match get(&rates, "direct=").as_str() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        };
        let current_rates = if direct.is_some() {
            fresh(&rp, 2) && get(&rates, "pid=") == get(&relay, "pid=")
        } else {
            fresh(&rp, 7)
        };
        let link = running
            && enabled
            && paired
            && driver
            && relay.contains(" connected ")
            && current_rates;
        let (mut received, mut hands) = counters.read(&drv, link && fresh(&dp, 2), Instant::now());
        let hz = relay_rate(&rates, link);
        if link && direct.is_some() {
            // A fresh zero-hand heartbeat takes priority over the older driver
            // snapshot. Never infer successful submission from relay Hz alone.
            let mask = get(&rates, "hands=")
                .parse::<u8>()
                .ok()
                .filter(|m| *m <= 3)
                .unwrap_or(0);
            received &= mask;
            hands &= mask;
        }
        Self {
            installed,
            paired,
            driver,
            enabled,
            running,
            link,
            hands,
            received,
            hz,
            hand_hz: hand_rates(&drv, link && fresh(&dp, 1), received),
            direct,
            gaps: ["held_ticks=", "expirations=", "max_gap_ms="]
                .map(|key| get(&rates, key).parse().unwrap_or(0)),
            missed: get(&rates, "missed=").parse().unwrap_or(0),
            issue: issue.into(),
            mode: get(&relay, "mode=").parse().unwrap_or_default(),
        }
    }
    fn prompt(&self) -> (&str, &str, C) {
        if !self.issue.is_empty() {
            return ("需要检查", &self.issue, RED);
        }
        if !self.paired {
            return (
                "准备连接头显",
                "选择头显 IP，输入密码，点击「一键安装」。",
                MUTED,
            );
        }
        if !self.driver {
            return ("等待安装电脑驱动", "请在下方安装电脑驱动并配对。", AMBER);
        }
        if !self.enabled {
            return (
                "自动同步已暂停",
                "点击「一键启用」。配对信息和校准设置仍然保留。",
                AMBER,
            );
        }
        if !self.running {
            return (
                "等待 SteamVR",
                "启动电脑端 SteamVR 后会自动加载驱动。",
                AMBER,
            );
        }
        if !self.link {
            return (
                "等待串流",
                "在头显中启动 Steam Link 并连接这台电脑。",
                AMBER,
            );
        }
        if self.hands == 3 {
            return (
                "双手同步中",
                "现在可以进入游戏。关闭此窗口不会停止自动同步。",
                GREEN,
            );
        }
        if self.hands > 0 {
            return (
                "单手同步中",
                "请唤醒另一只手柄，检查两端面板是否已收起。",
                AMBER,
            );
        }
        if self.received != 0 {
            return (
                "已收到手骨",
                "等待 SteamVR 提交手骨，请检查手柄连接并收起面板。",
                AMBER,
            );
        }
        if self.hz.is_some_and(|f| f > 0.) {
            return (
                "正在发送手骨",
                "等待电脑驱动确认接收，请检查驱动状态。",
                AMBER,
            );
        }
        if self.mode == 0 {
            return (
                "等待手骨映射",
                "请唤醒双手柄，检查头显调校应用中的手骨模式。",
                AMBER,
            );
        }
        (
            "串流已连接",
            if self.direct == Some(true) {
                "暂无手骨帧，请唤醒手柄并检查头显调校应用。"
            } else {
                "旧版同步可能受仪表板影响，请点击「一键升级」更新两端。"
            },
            AMBER,
        )
    }
}
// Only read the last reported version when copying diagnostics.
fn logged_steamvr_version() -> String {
    if let Ok(vrpaths) = openvr_paths() {
        let meta = file(&vrpaths);
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&meta) {
            if let Some(log) = json["log"][0].as_str() {
                if let Ok(f) = fs::File::open(Path::new(log).join("vrserver.txt")) {
                    let mut buf = [0u8; 4096];
                    let n = (&f).read(&mut buf).unwrap_or(0);
                    let log = String::from_utf8_lossy(&buf[..n]);
                    if let Some((_, s)) = log.split_once("vrserver ") {
                        let v = s.split_whitespace().next().unwrap_or("");
                        if v.split('.').count() == 3
                            && v.split('.').all(|n| {
                                !n.is_empty()
                                    && n.len() <= 3
                                    && n.bytes().all(|b| b.is_ascii_digit())
                            })
                        {
                            return v.to_owned();
                        }
                    }
                }
            }
        }
    }
    "unknown".into()
}
fn style(ctx: &e::Context) {
    let mut f = e::FontDefinitions::default();
    // Windows: the system Fonts directory. Linux: system font dirs
    // (Noto CJK when installed, otherwise fall back to egui defaults).
    #[cfg(windows)]
    let font_paths: Vec<PathBuf> = {
        let fonts = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join("Fonts");
        let names = if language::code() == "ja" {
            vec!["YuGothM.ttc", "msyh.ttc", "msyh.ttf", "simhei.ttf", "simsun.ttc", "msjh.ttc", "meiryo.ttc", "msgothic.ttc"]
        } else {
            vec!["msyh.ttc", "msyh.ttf", "simhei.ttf", "simsun.ttc", "msjh.ttc", "meiryo.ttc", "msgothic.ttc"]
        };
        names.into_iter().map(|n| fonts.join(n)).collect()
    };
    #[cfg(not(windows))]
    let font_paths: Vec<PathBuf> = {
        let dirs = [
            "/usr/share/fonts/truetype/noto",
            "/usr/share/fonts/opentype/noto",
            "/usr/share/fonts",
            "/usr/local/share/fonts",
        ];
        let names = if language::code() == "ja" {
            vec!["NotoSansCJKjp-Regular.otf", "NotoSansCJK-Regular.otf", "NotoSansJP-Regular.otf", "NotoSans-Regular.ttf"]
        } else {
            vec!["NotoSansCJKsc-Regular.otf", "NotoSansCJK-Regular.otf", "NotoSans-Regular.ttf", "DejaVuSans.ttf"]
        };
        dirs.iter()
            .flat_map(|d| names.iter().map(move |n| PathBuf::from(d).join(n)))
            .collect()
    };
    for path in &font_paths {
        if let Ok(bytes) = fs::read(path) {
            f.font_data
                .insert("cn".into(), e::FontData::from_owned(bytes).into());
            f.families
                .get_mut(&e::FontFamily::Proportional)
                .unwrap()
                .insert(0, "cn".into());
            break;
        }
    }
    ctx.set_fonts(f);
    let mut v = e::Visuals::dark();
    v.override_text_color = Some(TEXT);
    v.panel_fill = BG;
    v.faint_bg_color = PANEL;
    v.extreme_bg_color = BG;
    v.selection.bg_fill = C::from_rgb(20, 102, 95);
    v.widgets.active.bg_fill = EDGE;
    v.selection.stroke = Stroke::new(1.5_f32, GREEN);
    for visuals in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        visuals.corner_radius = e::CornerRadius::same(8);
        visuals.expansion = 0.;
    }
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.hovered.bg_stroke = Stroke::new(1_f32, C::from_rgb(105, 147, 163));
    v.widgets.active.bg_stroke = Stroke::new(1_f32, GREEN);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(10., 10.);
        s.text_styles
            .insert(e::TextStyle::Body, FontId::proportional(16.));
    });
}
fn button(ui: &mut e::Ui, t: &str, w: f32, on: bool) -> bool {
    let b = e::Button::new(T::new(tr(t)).size(16.).color(if on { BG } else { TEXT }))
        .fill(if on { GREEN } else { EDGE })
        .corner_radius(8.)
        .min_size(vec2(w, ROW_HEIGHT));
    ui.add(b).clicked()
}
const ROW_HEIGHT: f32 = 42.;
const ACTION_WIDTH: f32 = 136.;
const GAP: f32 = 10.;
const INPUT_MARGIN: i8 = 12;
fn form_width(width: f32) -> f32 {
    (width - 2. * (ACTION_WIDTH + GAP + INPUT_MARGIN as f32)).max(190.)
}

// The whole tile is clickable, and keyboard focus follows the same outline.
fn choice(ui: &mut e::Ui, size: Vec2, label: &str, selected: bool, toggle: bool) -> e::Response {
    let (rect, response) = ui.allocate_exact_size(size, e::Sense::click());
    let selected = if response.clicked() {
        !toggle || !selected
    } else {
        selected
    };
    response.widget_info(|| {
        e::WidgetInfo::selected(
            if toggle {
                e::WidgetType::Checkbox
            } else {
                e::WidgetType::RadioButton
            },
            ui.is_enabled(),
            selected,
            label,
        )
    });
    let hovered = response.hovered() || response.has_focus();
    let bg = match (selected, hovered) {
        (true, true) => C::from_rgb(31, 83, 77),
        (true, false) => C::from_rgb(22, 65, 63),
        (false, true) => C::from_rgb(56, 80, 99),
        (false, false) => EDGE,
    };
    let accent = if selected { GREEN } else { MUTED };
    let outline = if response.has_focus() {
        Stroke::new(2_f32, TEXT)
    } else if selected || hovered {
        Stroke::new(1_f32, accent)
    } else {
        Stroke::NONE
    };
    let painter = ui.painter_at(rect);
    painter.rect(rect, 8., bg, outline, e::StrokeKind::Inside);
    let cy = rect.center().y;
    let (left, right) = if toggle {
        let track = e::Rect::from_center_size(pos2(rect.right() - 31., cy), vec2(36., 20.));
        painter.rect_filled(
            track,
            10.,
            if selected {
                GREEN
            } else {
                C::from_rgb(96, 118, 135)
            },
        );
        painter.circle_filled(
            track.center() + vec2(if selected { 8. } else { -8. }, 0.),
            7.,
            if selected { BG } else { TEXT },
        );
        (rect.left() + 13., track.left() - 8.)
    } else {
        let c = pos2(rect.left() + 20., cy);
        painter.circle_stroke(c, 8., Stroke::new(1.6_f32, accent));
        if selected {
            painter.circle_filled(c, 4.5, GREEN);
        }
        (rect.left() + 37., rect.right() - 12.)
    };
    let mut font = FontId::proportional(16.);
    let text_color = if selected { GREEN } else { TEXT };
    let width = painter
        .layout_no_wrap(label.to_owned(), font.clone(), text_color)
        .size()
        .x;
    if width > right - left {
        font.size *= ((right - left - 2.) / width).min(1.);
    }
    painter.text(pos2(left, cy), Align2::LEFT_CENTER, label, font, text_color);
    response.on_hover_cursor(e::CursorIcon::PointingHand)
}
fn save_toggle(ui: &mut e::Ui, save: &mut bool, width: f32) -> e::Response {
    let mut response = choice(ui, vec2(width, ROW_HEIGHT), tr("保存凭据"), *save, true);
    if response.clicked() {
        *save = !*save;
        response.mark_changed();
    }
    response
}
fn card(ui: &mut e::Ui, body: impl FnOnce(&mut e::Ui)) {
    e::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, EDGE))
        .corner_radius(14.)
        .inner_margin(16)
        .show(ui, |u| {
            u.set_min_width(u.available_width());
            body(u);
        });
}
fn label(ui: &mut e::Ui, s: &str, sz: f32, c: C) {
    ui.label(T::new(tr(s)).size(sz).color(c));
}
fn logo(ui: &mut e::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(50., 50.), e::Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 12., GREEN);
    for (i, (start, end)) in [(21., 32.), (12., 38.), (8., 37.), (14., 36.), (21., 30.)]
        .into_iter()
        .enumerate()
    {
        let x = r.left() + 11. + i as f32 * 7.;
        p.line_segment(
            [pos2(x, r.top() + start), pos2(x, r.top() + end)],
            Stroke::new(3.5_f32, BG),
        );
    }
}
fn station(ui: &mut e::Ui, monitor: &Monitor) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 78.), e::Sense::hover());
    let p = ui.painter();
    let cy = r.top() + 23.;
    let w = r.width();
    let nodes = [
        (0.10, "SteamVR", monitor.running),
        (0.37, "Steam Link", monitor.link),
        (0.64, "左手", monitor.hands & 1 != 0),
        (0.90, "右手", monitor.hands & 2 != 0),
    ];
    for i in 1..4 {
        let x = r.left() + w * nodes[i - 1].0;
        let end = r.left() + w * nodes[i].0;
        p.line_segment(
            [pos2(x + 24., cy), pos2(end - 24., cy)],
            Stroke::new(
                2.0_f32,
                if nodes[i].2 && nodes[i - 1].2 {
                    GREEN
                } else {
                    EDGE
                },
            ),
        );
    }
    for (i, (f, name, on)) in nodes.iter().enumerate() {
        let x = r.left() + w * f;
        let c = if *on { GREEN } else { MUTED };
        let centre = pos2(x, cy);
        p.circle_filled(
            centre,
            22.,
            if *on { C::from_rgb(24, 73, 69) } else { EDGE },
        );
        if *on {
            p.line_segment(
                [centre + vec2(-8., 0.), centre + vec2(-2., 6.)],
                Stroke::new(2.8_f32, c),
            );
            p.line_segment(
                [centre + vec2(-2., 6.), centre + vec2(9., -6.)],
                Stroke::new(2.8_f32, c),
            );
        } else {
            p.text(
                centre,
                Align2::CENTER_CENTER,
                format!("{:02}", i + 1),
                FontId::proportional(15.),
                c,
            );
        }
        p.text(
            pos2(x, cy + 41.),
            Align2::CENTER_CENTER,
            if i >= 2 {
                format!("{}  {}", tr(name), hz_text(monitor.hand_hz[i - 2]))
            } else {
                tr(name).to_owned()
            },
            FontId::proportional(16.),
            c,
        );
    }
}
// Read only the recorded peer. Discovery can rank other network addresses
// higher, but those are never destinations for an automatic SSH login.
fn paired_address(peer: &serde_json::Value) -> Option<Ipv4Addr> {
    pairing::valid_id(peer["id"].as_str()?).then_some(())?;
    host(peer["host"].as_str()?)
}
fn install_label(driver: bool, state: pc_manage::State, version: Option<&str>) -> &'static str {
    if driver
        && !matches!(state, pc_manage::State::Missing | pc_manage::State::Cleanup)
        && !matches!(version, None | Some("none" | "unknown" | ""))
    {
        "一键升级"
    } else {
        "一键安装"
    }
}

// Keep read-only startup work separate from the foreground installer.
// Dropping the receiver discards late events when the user switches devices.
struct Reconnect {
    ip: Ipv4Addr,
    rx: Option<Receiver<headset::Event>>,
    next: Instant,
    attempts: usize,
}
impl Reconnect {
    fn new(ip: Ipv4Addr) -> Self {
        Self {
            ip,
            rx: None,
            next: Instant::now(),
            attempts: 0,
        }
    }
    fn begin(&mut self) {
        let ip = self.ip;
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.attempts += 1;
        thread::spawn(move || {
            let login = headset::Login {
                ip,
                pw: credentials::Secret::default(),
                save: false,
                use_saved: true,
            };
            let result = headset::run("query", login, &tx);
            let _ = tx.send(headset::Event::Done(result));
        });
    }
    fn retry(&mut self, error: &str) -> bool {
        if error != headset::CONNECT || self.attempts >= 3 {
            return false;
        }
        self.rx = None;
        self.next = Instant::now() + Duration::from_secs(if self.attempts == 1 { 10 } else { 30 });
        true
    }
}
struct Desk {
    update_check: Option<Receiver<Result<Option<String>, ()>>>,
    available: Option<String>,
    owners: Vec<String>,
    candidates: Vec<String>,
    reconnect: Option<Reconnect>,
    page: usize,
    address: String,
    scan: Option<Receiver<discovery::Hits>>,
    results: Option<discovery::Hits>,
    monitor: Monitor,
    counters: SubmissionCounters,
    pc_cache: pc_manage::Cache,
    pc_state: pc_manage::State,
    local_busy: bool,
    next: Instant,
    notice: Option<(String, C, Instant)>,
    busy: Option<Receiver<headset::Event>>,
    password: credentials::Secret,
    identity: Option<Ipv4Addr>,
    save: bool,
    stored: bool,
    headset_version: Option<String>,
    disabled: bool,
    log: VecDeque<String>,
    opened: Instant,
    restart: Option<(bool, mpsc::Sender<bool>)>,
    confirm: Option<&'static str>,
    preview: Option<PathBuf>,
    frames: usize,
}
fn operation(a: &str) -> &'static str {
    match a {
        "install" => "一键安装",
        "enable" => "一键启用",
        "disable" => "一键禁用",
        "uninstall" => "一键卸载",
        "frame_install" => "安装或更新头显驱动",
        "frame_remove" => "卸载头显驱动",
        "pc_install" => "安装或更新电脑驱动",
        "pc_remove" => "卸载电脑驱动",
        "forget" => "忘记凭据",
        _ => "查询版本",
    }
}
impl Desk {
    fn action_label(&self, action: &str) -> &'static str {
        if action == "install" {
            install_label(
                self.monitor.driver,
                self.pc_state,
                self.headset_version.as_deref(),
            )
        } else {
            operation(action)
        }
    }
    fn restore_pair(&mut self) {
        if self.preview.is_some() || !self.monitor.paired {
            return;
        }
        let Some(ip) = pairing::load().ok().and_then(|p| paired_address(&p)) else {
            return;
        };
        self.address = ip.to_string();
        self.identity_changed();
        if self.stored {
            self.reconnect = Some(Reconnect::new(ip));
        } else {
            self.record("已填入上次配对地址。保存凭据后，下次打开会自动查询版本。");
        }
    }
    fn reconnect_tick(&mut self) {
        use headset::Event;
        let Some(mut job) = self.reconnect.take() else {
            return;
        };
        if self.identity != Some(job.ip)
            || !self.monitor.paired
            || !self.save
            || !self.stored
            || !self.password.is_empty()
            || self.busy.is_some()
            || self.confirm.is_some()
        {
            return;
        }
        if job.rx.is_none() && Instant::now() >= job.next {
            self.record("正在自动连接上次配对的头显…");
            job.begin();
        }
        while let Some(rx) = &job.rx {
            match rx.try_recv() {
                Ok(Event::Step(s)) => self.record(s),
                Ok(Event::Restart { decision, .. }) => {
                    let _ = decision.send(false);
                    return;
                }
                Ok(Event::Detail(s)) => self.record(&s),
                Ok(Event::Owner(s)) => self.owner_notice(s),
                Ok(Event::Candidate(s)) => self.candidate_notice(s),
                Ok(Event::Version(v, disabled)) => self.set_version(v, disabled),
                Ok(Event::Done(Ok(s))) => {
                    self.record(s);
                    return;
                }
                Ok(Event::Done(Err(e))) => {
                    self.record(e);
                    if !job.retry(e) {
                        self.note(e, AMBER);
                        return;
                    }
                    self.record("头显暂未连接，稍后自动重试。");
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.record("操作已停止，请重试。");
                    return;
                }
            }
        }
        self.reconnect = Some(job);
    }
    fn candidate_notice(&mut self, s: String) {
        if !self.candidates.contains(&s) {
            self.record(&format!("{}  {s}", tr("可能相关的驱动，尚未确认冲突。")));
            self.candidates.push(s);
        }
    }
    fn owner_notice(&mut self, s: String) {
        if !self.owners.contains(&s) {
            self.record(&s);
            self.owners.push(s);
        }
    }
    fn set_version(&mut self, v: String, disabled: bool) {
        self.disabled = disabled;
        self.record(&format!("Frame   {}", v));
        self.headset_version = Some(v);
    }
    fn discover(&mut self) {
        if self.scan.is_some() || self.preview.is_some() || self.busy.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.scan = Some(rx);
        self.results = None;
        thread::spawn(move || {
            let _ = tx.send(discovery::scan());
        });
    }
    fn scan_tick(&mut self) {
        let Some(rx) = self.scan.as_ref() else { return };
        let hits = match rx.try_recv() {
            Ok(h) => h,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Vec::new(),
        };
        if self.address.trim().is_empty()
            && self.busy.is_none()
            && self.page == 0
            && hits.len() == 1
        {
            if let Some(ip) = discovery::single(&hits) {
                self.address = ip.to_string();
            }
        }
        if self.address.is_empty() && self.busy.is_none() && self.page == 0 && self.monitor.paired {
            if let Some((ip, _)) = hits.iter().find(|(_, s)| *s == discovery::Source::Paired) {
                self.address = ip.to_string();
            }
        }
        self.record(if hits.is_empty() {
            "未发现头显，可手动输入 IP。"
        } else {
            "已找到候选地址，请核对头显。"
        });
        self.results = Some(hits);
        self.scan = None;
    }

    fn note(&mut self, s: impl Into<String>, c: C) {
        self.notice = Some((s.into(), c, Instant::now() + Duration::from_secs(7)));
    }
    fn record(&mut self, text: &str) {
        let seconds = self.opened.elapsed().as_secs();
        if self.log.len() >= 500 {
            self.log.pop_front();
        }
        self.log.push_back(format!(
            "+{:02}:{:02}   {}",
            seconds / 60,
            seconds % 60,
            tr(text)
        ));
    }
    fn identity_changed(&mut self) {
        let ip = address(&self.address).ok();
        if ip == self.identity {
            return;
        }
        self.reconnect = None;
        self.identity = ip;
        self.owners.clear();
        self.candidates.clear();
        self.password = credentials::Secret::default();
        self.headset_version = None;
        self.disabled = false;
        self.stored = self.preview.is_none()
            && ip.is_some_and(|v| credentials::exists(&credentials::target(headset::USER, v)));
        self.save = self.stored;
    }
    fn start(&mut self, action: &'static str) {
        if self.busy.is_some() || self.preview.is_some() {
            return;
        }
        if matches!(action, "query" | "install" | "frame_install" | "pc_install") {
            self.owners.clear();
            self.candidates.clear();
        }
        if matches!(action, "pc_install" | "pc_remove") {
            if action == "pc_remove" && self.confirm != Some(action) {
                self.confirm = Some(action);
                return;
            }
            self.confirm = None;
            let (tx, rx) = mpsc::channel();
            self.busy = Some(rx);
            self.local_busy = true;
            self.record(operation(action));
            self.note(operation(action), AMBER);
            thread::spawn(move || {
                let result = pc_manage::run(action == "pc_remove", &tx);
                let _ = tx.send(headset::Event::Done(result));
            });
            return;
        }
        self.reconnect = None;
        self.identity_changed();
        let Some(ip) = self.identity else {
            self.record(headset::INVALID);
            self.note(headset::INVALID, AMBER);
            return;
        };
        if action != "forget" && self.password.is_empty() && !(self.stored && self.save) {
            self.record("请输入头显 SSH 密码。");
            self.note("请输入头显 SSH 密码。", AMBER);
            return;
        }
        if matches!(action, "uninstall" | "frame_remove" | "forget") && self.confirm != Some(action)
        {
            self.confirm = Some(action);
            return;
        }
        self.confirm = None;
        if action == "forget" {
            if credentials::forget(&credentials::target(headset::USER, ip)).is_ok() {
                self.save = false;
                self.stored = false;
                self.password = credentials::Secret::default();
                self.record("已忘记此地址的凭据。");
                self.note("已忘记此地址的凭据。", GREEN);
            } else {
                self.record("无法访问凭据存储。");
                self.note("无法访问凭据存储。", RED);
            }
            return;
        }
        let login = headset::Login {
            ip,
            pw: std::mem::take(&mut self.password),
            save: self.save,
            use_saved: self.save && self.stored,
        };
        let (tx, rx) = mpsc::channel();
        self.busy = Some(rx);
        let label = self.action_label(action);
        self.record(label);
        self.note(label, AMBER);
        thread::spawn(move || {
            let result = headset::run(action, login, &tx);
            let _ = tx.send(headset::Event::Done(result));
        });
    }
    fn tick(&mut self) {
        if let Some(rx) = &self.update_check {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {}
                result => {
                    self.update_check = None;
                    match result {
                        Ok(Ok(v)) => {
                            self.available = v;
                            self.record(if self.available.is_some() {
                                "GitHub 有新版本可下载。"
                            } else {
                                "已检查 GitHub，暂无更新。"
                            });
                        }
                        _ => self.record("暂时无法检查 GitHub 更新。"),
                    }
                }
            }
        }
        if self.page == 0
            && self.results.is_none()
            && self.scan.is_none()
            && self.address.is_empty()
        {
            self.discover();
        }
        self.scan_tick();
        self.identity_changed();
        self.reconnect_tick();
        while let Some(rx) = self.busy.as_ref() {
            use headset::Event;
            let event = match rx.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => Event::Done(Err("操作已停止，请重试。")),
            };
            match event {
                Event::Restart {
                    streaming,
                    decision,
                } => {
                    self.record("等待确认重启头显 SteamVR。");
                    self.restart = Some((streaming, decision));
                }
                Event::Detail(s) => self.record(&s),
                Event::Owner(s) => self.owner_notice(s),
                Event::Candidate(s) => self.candidate_notice(s),
                Event::Step(t) => {
                    self.record(t);
                    self.note(t, AMBER);
                }
                Event::Version(v, disabled) => self.set_version(v, disabled),
                Event::Done(result) => {
                    self.busy = None;
                    self.next = Instant::now();
                    self.pc_cache = pc_manage::Cache::default();
                    if !self.local_busy {
                        self.stored = self.identity.is_some_and(|ip| {
                            credentials::exists(&credentials::target(headset::USER, ip))
                        });
                        if !self.stored && self.headset_version.as_deref() == Some("none") {
                            self.save = false;
                        }
                    }
                    self.local_busy = false;
                    let ok = result.is_ok();
                    let t = match result {
                        Ok(t) | Err(t) => t,
                    };
                    self.record(t);
                    if ok
                        && matches!(
                            t,
                            headset::RESTART
                                | headset::PENDING
                                | headset::PENDING_RESTART
                                | pc_manage::LOCKED
                                | pc_manage::REMOVED_LIVE
                        )
                    {
                        self.notice =
                            Some((t.into(), AMBER, Instant::now() + Duration::from_secs(60)));
                    } else {
                        self.note(t, if ok { GREEN } else { RED });
                    }
                }
            }
        }
        if self.preview.is_none() && Instant::now() >= self.next {
            self.next = Instant::now() + Duration::from_millis(200);
            if let Ok(root) = pc_dir() {
                let m = Monitor::read(&root, &mut self.counters);
                self.pc_state = self.pc_cache.read(&root, m.running);
                if self.busy.is_none() && m.hands != self.monitor.hands && m.hands == 3 {
                    self.note("左右手已就绪，正在同步手骨。", GREEN)
                }
                self.monitor = m;
            }
        }
    }
    fn home(&mut self, ui: &mut e::Ui) {
        let m = self.monitor.clone();
        let (title, hint, accent) = m.prompt();
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width() - 152.);
                    label(ui, title, 27., accent);
                    label(ui, hint, 15., MUTED);
                });
                ui.vertical(|ui| {
                    label(
                        ui,
                        &m.hz
                            .map(|f| format!("{f:.1} Hz"))
                            .unwrap_or_else(|| "— Hz".to_owned()),
                        25.,
                        TEXT,
                    );
                    label(ui, "同步发送频率", 14., MUTED);
                });
            });
            ui.add_space(3.);
            station(ui, &m);
            label(
                ui,
                "左右手频率为 SteamVR 每秒成功提交的手骨次数，可能与发送频率不同。",
                13.,
                MUTED,
            );
        });
        self.connection(ui);
        self.maintenance(ui);
    }
    fn connection(&mut self, ui: &mut e::Ui) {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                label(ui, "驱动安装与配对", 19., TEXT);
                if let Some(v) = &self.headset_version {
                    label(
                        ui,
                        &format!(
                            "Frame  {}",
                            match v.as_str() {
                                "none" => tr("未安装"),
                                "unknown" => tr("旧版"),
                                v => v,
                            }
                        ),
                        14.,
                        GREEN,
                    );
                } else if let Some(job) = &self.reconnect {
                    if job.rx.is_some() {
                        ui.spinner();
                        label(ui, "正在自动连接…", 14., GREEN);
                    } else {
                        label(ui, "等待头显上线", 14., AMBER);
                    }
                } else if self.monitor.paired {
                    label(ui, "本机已配对", 14., GREEN);
                }
                ui.with_layout(e::Layout::right_to_left(e::Align::Center), |ui| {
                    if ui
                        .link(T::new(tr("打开头显 SSH 教程 ↗")).color(GREEN).size(16.))
                        .clicked()
                    {
                        ui.ctx().open_url(e::OpenUrl::new_tab(headset::GUIDE));
                    }
                });
            });
            label(
                ui,
                "首次使用请在头显开启开发者模式和 SSH，设置用户密码。",
                14.,
                MUTED,
            );
            ui.horizontal(|ui| {
                ui.add(
                    e::TextEdit::singleline(&mut self.address)
                        .desired_width(form_width(ui.available_width()))
                        .hint_text(tr("头显 IP 地址"))
                        .font(FontId::proportional(17.))
                        .margin(e::Margin::symmetric(INPUT_MARGIN, 10))
                        .char_limit(15),
                );
                self.identity_changed();
                if button(ui, "查询版本", ACTION_WIDTH, false) {
                    self.start("query");
                }
                if self.scan.is_some() {
                    ui.spinner();
                    label(ui, "正在查找头显…", 14., GREEN);
                } else if button(ui, "自动发现", ACTION_WIDTH, false) {
                    self.discover();
                }
            });
            if let Some(hits) = &self.results {
                if hits.is_empty() {
                    label(ui, "未发现头显，可手动输入 IP。", 14., AMBER);
                } else if hits.len() > 1 || self.identity.is_none() || !hits[0].1.current() {
                    let mut chosen = None;
                    let width = (ui.available_width() - GAP) / 2.;
                    for row in hits.chunks(2) {
                        ui.horizontal(|ui| {
                            for &(ip, source) in row {
                                let name = format!("{}  ·  {}", ip, tr(source.label()));
                                if choice(
                                    ui,
                                    vec2(width, ROW_HEIGHT),
                                    &name,
                                    Some(ip) == self.identity,
                                    false,
                                )
                                .clicked()
                                {
                                    chosen = Some(ip);
                                }
                            }
                        });
                    }
                    if let Some(ip) = chosen {
                        self.address = ip.to_string();
                        self.identity_changed();
                    }
                }
            }
            ui.horizontal(|ui| {
                let placeholder = if self.stored && self.save {
                    "已保存 · 输入新密码可替换"
                } else {
                    "头显 SSH 密码"
                };
                let mut input = e::TextEdit::singleline(&mut *self.password)
                    .password(true)
                    .id_salt("headset-password")
                    .char_limit(512)
                    .desired_width(form_width(ui.available_width()))
                    .font(FontId::proportional(17.))
                    .margin(e::Margin::symmetric(INPUT_MARGIN, 10))
                    .hint_text(tr(placeholder))
                    .show(ui);
                input.state.clear_undoer();
                input.state.store(ui.ctx(), input.response.id);
                let width = if self.stored {
                    ACTION_WIDTH
                } else {
                    2. * ACTION_WIDTH + GAP
                };
                save_toggle(ui, &mut self.save, width)
                    .on_hover_text(tr("登录成功后仅保存在当前账户。"));
                if self.stored && button(ui, "忘记凭据", ACTION_WIDTH, false) {
                    self.start("forget");
                }
            });
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 20.) / 3.;
                let toggle = if self.disabled || (self.monitor.paired && !self.monitor.enabled) {
                    "enable"
                } else {
                    "disable"
                };
                for action in ["install", toggle, "uninstall"] {
                    if button(ui, self.action_label(action), w, action == "install") {
                        self.start(action);
                    }
                }
            });
            label(
                ui,
                "电脑 SteamVR 可保持关闭。若正在运行，安装后请重启。头显 SteamVR 会在确认后重启。",
                14.,
                MUTED,
            );
        });
    }
    fn maintenance(&mut self, ui: &mut e::Ui) {
        use pc_manage::State;
        let state = self.pc_state;
        let mut action = None;
        ui.columns(2, |cols| {
            for (i, ui) in cols.iter_mut().enumerate() {
                let pc = i == 1;
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        label(
                            ui,
                            if pc {
                                "仅管理电脑"
                            } else {
                                "仅管理头显"
                            },
                            18.,
                            TEXT,
                        );
                        ui.with_layout(e::Layout::right_to_left(e::Align::Center), |ui| {
                            if pc {
                                label(
                                    ui,
                                    state.label(),
                                    14.,
                                    match state {
                                        State::Current => GREEN,
                                        State::Missing => MUTED,
                                        _ => AMBER,
                                    },
                                );
                            } else if let Some(v) = &self.headset_version {
                                label(
                                    ui,
                                    match v.as_str() {
                                        "none" => "未安装",
                                        "unknown" => "旧版",
                                        s => s,
                                    },
                                    14.,
                                    MUTED,
                                );
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        let width = ui.available_width() - GAP;
                        if button(
                            ui,
                            "安装 / 更新",
                            width * 0.60,
                            pc && state == State::Update,
                        ) {
                            action = Some(if pc { "pc_install" } else { "frame_install" });
                        }
                        if button(ui, "卸载驱动", width * 0.40, false) {
                            action = Some(if pc { "pc_remove" } else { "frame_remove" });
                        }
                    });
                    let hint = if !pc {
                        "仅玩一体机时使用。卸载保留本项目校准。"
                    } else {
                        match state {
                            State::Restart => "请重启电脑 SteamVR 以加载更新。",
                            State::Cleanup => "退出电脑 SteamVR 后再次卸载。",
                            _ => "无需连接头显，保留配对和校准。",
                        }
                    };
                    label(
                        ui,
                        hint,
                        14.,
                        if matches!(state, State::Restart | State::Cleanup) && pc {
                            AMBER
                        } else {
                            MUTED
                        },
                    );
                });
            }
        });
        if let Some(a) = action {
            self.start(a);
        }
    }
    fn check_drivers(&mut self) {
        if self.preview.is_some() || self.busy.is_some() {
            return;
        }
        self.reconnect = None;
        if self.identity.is_some() && (self.save && self.stored || !self.password.is_empty()) {
            self.start("query");
            return;
        }
        self.owners.retain(|s| !s.starts_with("PC ·"));
        self.candidates.retain(|s| !s.starts_with("PC ·"));
        let (tx, rx) = mpsc::channel();
        self.local_busy = true;
        self.busy = Some(rx);
        self.record("重新检查插件");
        thread::spawn(move || {
            driver_info::pc(&tx);
            let _ = tx.send(headset::Event::Done(Ok(
                "仅检查了电脑。查询头显版本可同时检查头显插件。",
            )));
        });
    }
    fn log_view(&mut self, ui: &mut e::Ui) {
        card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                label(ui, "执行日志", 20., TEXT);
                if button(ui, "复制日志", 126., true) {
                    let mut lines = vec![
                        format!("Frame Finger Tuning {}", env!("CARGO_PKG_VERSION")),
                        format!(
                            "SteamVR {} | driver={} paired={} sync={} received={} submitted={} relay_hz={}",
                            logged_steamvr_version(),
                            self.monitor.driver,
                            self.monitor.paired,
                            self.monitor.enabled,
                            self.monitor.received,
                            self.monitor.hands,
                            self.monitor.hz.unwrap_or(0.)
                        ),
                    ];
                    lines.push(format!("Relay direct={:?} missed={} mode={}",self.monitor.direct,self.monitor.missed,self.monitor.mode));
                    lines.push(format!("SteamVR submissions L={} R={}",hz_text(self.monitor.hand_hz[0]),hz_text(self.monitor.hand_hz[1])));
                    let [held, expired, gap] = self.monitor.gaps;
                    lines.push(format!("Relay held_ticks={held} expirations={expired} max_gap_ms={gap}"));
                    lines.extend(self.log.iter().cloned());
                    ui.ctx().copy_text(lines.join("\r\n"));
                    self.note("日志已复制。", GREEN);
                }
                if ui.add_enabled_ui(self.busy.is_none(),|ui|button(ui,"重新检查插件",168.,false)).inner{
                    self.check_drivers();
                }
                if button(ui, "清空", 96., false) {
                    self.log.clear();
                }
            });
            label(
                ui,
                "仅记录本次操作，不包含 IP、密码或配对密钥。",
                14.,
                MUTED,
            );
            for line in self.log.iter().rev() {
                let color = if line.contains("rc=") && !line.contains("[ok ") {
                    AMBER
                } else if line.contains("Frame ·") {
                    MUTED
                } else {
                    TEXT
                };
                label(ui, line, 15., color);
            }
        });
    }
    fn help(&mut self, ui: &mut e::Ui) {
        for (title, items) in [
            (
                "第一次使用",
                [
                    "1.  电脑 SteamVR 可保持关闭。选择头显 IP，填写密码并点击「一键安装」。",
                    "安装无需唤醒手柄或收起面板。参考姿态未就绪时会自动重试。",
                    "2.  在头显打开调校面板，开启补偿，先张手归零，再握紧校准。",
                    "3.  收起面板并连接 Steam Link。状态显示双手同步即可进游戏。",
                ].as_slice(),
            ),
            (
                "后台运行与多链路",
                [
                    "配对成功后，SteamVR 自动启动后台同步。只有手动打开本程序才显示首页。",
                    "保存凭据后，打开本程序会自动连接上次配对的头显。两端已安装时显示「一键升级」。",
                    "同一台头显可能显示多个地址。选可用的地址即可，不必为每条链路配对。",
                    "禁用保留设置。卸载会删除本机配对，仅保留本项目校准。",
                ].as_slice(),
            ),
            (
                "手指不动或读数为空",
                [
                    "若提示等待参考姿态，请保持头显调校应用运行。点「查询版本」，再复制「执行日志」。",
                    "请唤醒两只手柄。仪表板打开后停止同步时，请点击「一键升级」。",
                    "若自动同步已暂停，回到首页恢复。更换网络后可重新配对。",
                    "— 表示暂无统计，0 Hz 表示暂无有效手骨帧。目标为 100 Hz。",
                ].as_slice(),
            ),
            (
                "校准不舒服",
                [
                    "无名指与小指一起动？在头显点「分指校准」，无名指稍靠上，小指稍靠下。",
                    "拇指末节跟随三分区弯曲，Steam 键加深弯曲，View／菜单键让末节伸直。",
                    "要恢复原生效果，请在头显同时关闭补偿和手骨映射。",
                ].as_slice(),
            ),
        ] {
            card(ui, |ui| {
                label(ui, title, 18., GREEN);
                for line in items {
                    label(ui, line, 15., TEXT);
                }
            });
        }
    }
}
impl eframe::App for Desk {
    fn update(&mut self, ctx: &e::Context, _: &mut eframe::Frame) {
        self.tick();
        if self.busy.is_some() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(e::ViewportCommand::CancelClose);
            self.note("请等待当前操作结束。", AMBER);
        }
        ctx.request_repaint_after(Duration::from_millis(
            if self.busy.is_some() || self.scan.is_some() {
                140
            } else if self.page == 0 {
                210
            } else {
                900
            },
        ));
        e::CentralPanel::default()
            .frame(e::Frame::new().fill(BG).inner_margin(26))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    logo(ui);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        label(ui, "Frame 指尖调校", 24., TEXT);
                        label(ui, "STEAM FRAME     /     PCVR", 12., MUTED);
                    });
                    ui.with_layout(e::Layout::right_to_left(e::Align::Center), |ui| {
                        label(ui, concat!("v", env!("CARGO_PKG_VERSION")), 14., MUTED);
                        if button(ui, "中文 / EN / 日本語", 162., false) && self.preview.is_none()
                        {
                            if language::cycle().is_ok() {
                                style(ctx);
                                self.notice = None;
                                ctx.send_viewport_cmd(e::ViewportCommand::Title(
                                    tr("Frame 指尖调校").to_owned(),
                                ));
                                ctx.request_repaint();
                            } else {
                                self.note("无法保存显示语言。", AMBER);
                            }
                        }
                    });
                });
                ui.add_space(12.);
                ui.horizontal(|ui| {
                    for (i, name) in ["首页", "快速帮助", "执行日志"].iter().enumerate() {
                        if button(
                            ui,
                            name,
                            (ui.available_width() - 10. * (2 - i) as f32) / (3 - i) as f32,
                            self.page == i,
                        ) {
                            self.page = i;
                            self.confirm = None
                        }
                    }
                });
                ui.add_space(6.);
                if let Some(v) = &self.available {
                    ui.horizontal_wrapped(|ui| {
                        label(ui, &format!("{}  v{v}", tr("发现新版本")), 17., GREEN);
                        ui.hyperlink_to(tr("前往 GitHub 下载 ↗"), updates::PAGE);
                    });
                }
                if !self.candidates.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        label(ui, "可能相关的驱动，尚未确认冲突。", 15., AMBER);
                        label(ui, &self.candidates.join("  /  "), 15., TEXT);
                    });
                    label(
                        ui,
                        "若输入异常，可在 SteamVR 管理加载项中逐个停用并重启对照。",
                        14.,
                        MUTED,
                    );
                }
                if !self.owners.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        label(
                            ui,
                            "其他模块正在处理输入，未必存在冲突。若追踪异常，请在执行日志核对模块名。",
                            15.,
                            AMBER,
                        );
                        label(ui, &self.owners.join("  /  "), 14., TEXT);
                    });
                }
                if let Some((t, c, end)) = &self.notice {
                    if self.busy.is_some() || Instant::now() < *end {
                        e::Frame::new()
                            .inner_margin(10)
                            .fill(EDGE)
                            .corner_radius(8.)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    if self.busy.is_some() {
                                        ui.spinner();
                                    }
                                    label(ui, t, 15., *c);
                                });
                            });
                    }
                }
                e::ScrollArea::vertical()
                    .id_salt(self.page)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_enabled_ui(
                            (self.busy.is_none() || self.page == 2) && self.confirm.is_none(),
                            |ui| match self.page {
                                0 => self.home(ui),
                                1 => self.help(ui),
                                _ => self.log_view(ui),
                            },
                        );
                    });
            });
        if let Some((streaming, _)) = &self.restart {
            let mut answer =
                if ctx.input(|i| i.key_pressed(e::Key::Escape) || i.viewport().close_requested()) {
                    Some(false)
                } else {
                    None
                };
            let id = e::Id::new("restart-headset");
            e::Modal::new(id)
                .area(e::Modal::default_area(id).fade_in(false))
                .backdrop_color(C::from_black_alpha(165))
                .frame(
                    e::Frame::new()
                        .fill(PANEL)
                        .stroke(Stroke::new(1.0_f32, EDGE))
                        .inner_margin(22)
                        .corner_radius(14.),
                )
                .show(ctx, |ui| {
                    ui.set_width(490.);
                    label(ui, "确认重启头显 SteamVR", 23., TEXT);
                    ui.add_space(5.);
                    label(
                        ui,
                        "安装或升级会重启头显上的 SteamVR。请先保存游戏进度。",
                        17.,
                        TEXT,
                    );
                    if *streaming {
                        label(ui, "串流正在进行，继续会断开本次连接。", 16., AMBER);
                    }
                    ui.add_space(8.);
                    ui.horizontal(|ui| {
                        if button(ui, "取消", 145., false) {
                            answer = Some(false);
                        }
                        if button(ui, "确认安装并重启", 310., true) {
                            answer = Some(true);
                        }
                    });
                });
            if let Some(value) = answer {
                if let Some((_, reply)) = self.restart.take() {
                    let _ = reply.send(value);
                }
            }
        }
        if let Some(act) = self.confirm {
            e::Window::new(tr("确认操作"))
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .collapsible(false)
                .default_width(480.)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.set_max_width(480.);
                    label(
                        ui,
                        &tr("确定要{}吗？").replace("{}", tr(operation(act))),
                        18.,
                        TEXT,
                    );
                    label(
                        ui,
                        match act {
                            "forget"=>"仅删除当前地址保存的 SSH 凭据。",
                            "pc_remove"=>"仅卸载电脑驱动与同步程序。同步会停止，保留本机配对、登录凭据和头显校准。",
                            "frame_remove"=>"将移除头显驱动并重启头显 SteamVR，串流会中断。仅保留本项目校准，清除上游旧配置。",
                            _=>"将移除双端驱动、本机配对及所选地址的凭据。头显 SteamVR 将重启并中断串流。仅保留本项目校准，清除上游旧配置。",
                        },
                        15.,
                        AMBER,
                    );
                    ui.horizontal(|ui| {
                        if button(ui, "取消", 120., false) {
                            self.confirm = None
                        }
                        if button(ui, "确认", 120., true) {
                            self.start(act)
                        }
                    });
                });
        }
        if let Some(path) = &self.preview {
            self.frames += 1;
            if self.frames == 5 {
                ctx.send_viewport_cmd(e::ViewportCommand::Screenshot(e::UserData::default()));
            }
            let mut captured = false;
            ctx.input(|i| {
                for event in &i.events {
                    if let e::Event::Screenshot { image, .. } = event {
                        let mut b =
                            format!("P6\n{} {}\n255\n", image.width(), image.height()).into_bytes();
                        for p in &image.pixels {
                            b.extend_from_slice(&p.to_array()[..3]);
                        }
                        let _ = fs::write(path, b);
                        captured = true;
                    }
                }
            });
            if captured || self.frames > 55 {
                ctx.send_viewport_cmd(e::ViewportCommand::Close);
            }
            ctx.request_repaint();
        }
    }
}
pub fn open(args: &[String]) -> io::Result<()> {
    let preview = args.get(2).map(PathBuf::from);
    let demo_restart = preview.is_some() && args.get(5).is_some_and(|s| s == "restart");
    let demo_saved = preview.is_some() && args.get(5).is_some_and(|x| x == "saved");
    let demo_hits = demo_saved
        || (preview.is_some()
            && args
                .get(5)
                .is_some_and(|x| matches!(x.as_str(), "results" | "update")));
    if preview.is_some() {
        language::init(args.get(4).map(|v| v.as_str()).unwrap_or("zh"));
    } else {
        language::read();
    }
    let page = args
        .get(3)
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0)
        .min(2);
    let mut counters = SubmissionCounters::default();
    let (mut m, addr) = if preview.is_some() {
        (
            Monitor {
                installed: true,
                running: true,
                link: true,
                enabled: true,
                driver: true,
                paired: true,
                hands: 3,
                received: 3,
                hz: Some(99.9),
                hand_hz: [Some(89.8), Some(90.1)],
                direct: Some(true),
                missed: 0,
                gaps: [0; 3],
                mode: 13,
                issue: String::new(),
            },
            if demo_hits {
                "192.168.1.20".into()
            } else {
                String::new()
            },
        )
    } else {
        (Monitor::read(&pc_dir()?, &mut counters), String::new())
    };
    if preview.is_some() && args.get(5).is_some_and(|x| x == "first") {
        m = Monitor {
            installed: true,
            ..Default::default()
        };
    }
    let demo_log = preview.is_some() && page == 2;
    let mut pc_cache = pc_manage::Cache::default();
    let pc_state = if preview.is_none() {
        pc_cache.read(&pc_dir()?, m.running)
    } else if !m.driver {
        pc_manage::State::Missing
    } else if args.get(5).is_some_and(|x| x == "update") {
        pc_manage::State::Update
    } else {
        pc_manage::State::Current
    };
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/app-icon.png"))
        .map_err(io::Error::other)?;
    let mut viewport = e::ViewportBuilder::default()
        .with_icon(icon)
        .with_inner_size([848., if language::code() == "ja" { 935. } else { 889. }])
        .with_min_inner_size([760., 610.]);
    if preview.is_some() {
        viewport = viewport.with_position([-2400., -1500.]).with_active(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: preview.is_none(),
        ..Default::default()
    };
    eframe::run_native(
        tr("Frame 指尖调校"),
        options,
        Box::new(move |cc| {
            style(&cc.egui_ctx);
            let mut desk = Desk {
                page,
                address: addr,
                reconnect: None,
                update_check: preview.is_none().then(updates::check),
                available: None,
                owners: Vec::new(),
                candidates: Vec::new(),
                password: credentials::Secret::default(),
                identity: if demo_saved {
                    Some(Ipv4Addr::new(192, 168, 1, 20))
                } else {
                    None
                },
                save: demo_saved,
                stored: demo_saved,
                headset_version: demo_saved.then(|| env!("CARGO_PKG_VERSION").to_owned()),
                disabled: false,
                opened: Instant::now(),
                log: VecDeque::from([format!(
                    "Frame Finger Tuning   {}",
                    env!("CARGO_PKG_VERSION")
                )]),
                scan: None,
                results: if demo_hits {
                    Some(vec![
                        (Ipv4Addr::new(192, 168, 1, 20), discovery::Source::Name),
                        (Ipv4Addr::new(192, 168, 1, 24), discovery::Source::Paired),
                    ])
                } else {
                    None
                },
                monitor: m,
                counters,
                pc_cache,
                pc_state,
                local_busy: false,
                next: Instant::now(),
                notice: None,
                busy: None,
                restart: if demo_restart {
                    Some((true, mpsc::channel().0))
                } else {
                    None
                },
                confirm: None,
                preview,
                frames: 0,
            };
            desk.restore_pair();
            if demo_log {
                for line in [
                    "已找到候选地址，请核对头显。",
                    "查询版本",
                    "正在连接头显并校验指纹…",
                    "正在检查头显安装和串流状态…",
                    "Frame · pgrep vrlinkrunthread  [ok  rc=1  7 ms]",
                    "Frame · systemctl is-active steamvr  [ok  rc=0  12 ms]",
                    "Frame · python3 (SSH)  [ok  rc=0  80 ms]",
                    "头显驱动与面板运行正常。",
                ] {
                    desk.record(line);
                }
            }
            Ok(Box::new(desk))
        }),
    )
    .map_err(|err| io::Error::other(err.to_string()))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn install_or_upgrade() {
        use pc_manage::State::*;
        for state in [Current, Update, Restart] {
            for version in ["0.5.8", env!("CARGO_PKG_VERSION")] {
                assert_eq!(install_label(true, state, Some(version)), "一键升级");
                assert_eq!(install_label(false, state, Some(version)), "一键安装");
            }
            for version in [None, Some("none"), Some("unknown")] {
                assert_eq!(install_label(true, state, version), "一键安装");
            }
        }
        for state in [Missing, Cleanup] {
            assert_eq!(install_label(true, state, Some("1.0.0")), "一键安装");
        }
    }
    #[test]
    fn restore_only_recorded_private_address() {
        let mut peer = serde_json::json!({"id":"a".repeat(32),"host":"10.0.0.20"});
        assert_eq!(paired_address(&peer), Some(Ipv4Addr::new(10, 0, 0, 20)));
        for invalid in ["127.0.0.1", "example.invalid", "8.8.8.8", ""] {
            peer["host"] = invalid.into();
            assert_eq!(paired_address(&peer), None);
        }
        assert_eq!(
            paired_address(&serde_json::json!({"host":"10.0.0.20"})),
            None
        );
    }
    #[test]
    fn retry_only_unreachable_and_bounded() {
        let mut job = Reconnect::new(Ipv4Addr::new(10, 0, 0, 20));
        job.attempts = 1;
        assert!(!job.retry("login failed"));
        assert!(!job.retry("fingerprint mismatch"));
        assert!(job.retry(headset::CONNECT));
        assert!(job.next > Instant::now());
        job.attempts = 2;
        assert!(job.retry(headset::CONNECT));
        job.attempts = 3;
        assert!(!job.retry(headset::CONNECT));
    }
    #[test]
    #[ignore = "Read-only version query on the last paired headset with its saved login"]
    fn reconnect_saved_pair() {
        let ip = paired_address(&pairing::load().unwrap()).unwrap();
        assert!(
            credentials::exists(&credentials::target(headset::USER, ip)),
            "No saved login"
        );
        let mut job = Reconnect::new(ip);
        job.begin();
        let mut version = None;
        loop {
            match job
                .rx
                .as_ref()
                .unwrap()
                .recv_timeout(Duration::from_secs(30))
                .unwrap()
            {
                headset::Event::Version(v, _) => version = Some(v),
                headset::Event::Done(result) => {
                    result.unwrap();
                    break;
                }
                _ => {}
            }
        }
        println!("Detected headset version {}", version.as_deref().unwrap());
        let mut cache = pc_manage::Cache::default();
        let root = pc_dir().unwrap();
        let monitor = Monitor::read(&root, &mut SubmissionCounters::default());
        println!(
            "Action {}",
            install_label(
                monitor.driver,
                cache.read(&root, monitor.running),
                version.as_deref()
            )
        );
    }
    #[test]
    fn state() {
        let mut m = Monitor {
            installed: true,
            ..Monitor::default()
        };
        assert_eq!(m.prompt().0, "准备连接头显");
        m.paired = true;
        m.driver = true;
        assert_eq!(m.prompt().0, "自动同步已暂停");
        m.enabled = true;
        assert_eq!(m.prompt().0, "等待 SteamVR");
        m.running = true;
        assert_eq!(m.prompt().0, "等待串流");
        m.hands = 3;
        assert_ne!(m.prompt().0, "双手同步中");
        m.link = true;
        assert_eq!(m.prompt().0, "双手同步中");
        m.enabled = false;
        assert_eq!(m.prompt().0, "自动同步已暂停");
        m.enabled = true;
        m.hands = 0;
        m.received = 3;
        assert_eq!(m.prompt().0, "已收到手骨");
    }
    #[test]
    fn legacy_requires_increasing_counters_and_active_hands() {
        let t = Instant::now();
        let mut sample = SubmissionCounters::default();
        let a = "pid=12 ready devices=[1, 2] active=[true, true] submitted=[30, 70]";
        let b = "pid=12 ready devices=[1, 2] active=[true, true] submitted=[35, 78]";
        assert_eq!(sample.read(a, true, t), (3, 0));
        assert_eq!(sample.read(b, true, t + Duration::from_millis(800)), (3, 3));
        assert_eq!(sample.read(b, true, t + Duration::from_secs(3)), (3, 0));
        assert_eq!(
            sample.read(
                &b.replace("35, 78", "39, 78"),
                true,
                t + Duration::from_secs(4)
            ),
            (3, 1)
        );
        assert_eq!(
            sample.read(&b.replace("12", "18"), true, t + Duration::from_secs(5)),
            (3, 0)
        );
        assert_eq!(sample.read(a, false, t + Duration::from_secs(6)), (0, 0));
    }
    #[test]
    fn busy_snapshot_needs_advancing_counts_and_live_packet() {
        let now = Instant::now();
        let mut state = SubmissionCounters::default();
        let a="pid=22 ready devices=[1, 2] active=[true, true] received=3 synced=3 hands=3 submitted=[836, 834]";
        let b="pid=22 ready devices=[1, 2] active=[false, true] received=2 synced=2 hands=3 submitted=[869, 867]";
        assert_eq!(state.read(a, true, now), (3, 3));
        assert_eq!(
            state.read(b, true, now + Duration::from_millis(350)),
            (3, 3)
        );
        assert_eq!(
            state.read(b, true, now + Duration::from_millis(560)),
            (3, 3)
        );
        assert_eq!(
            state.read(b, true, now + Duration::from_millis(800)),
            (2, 2)
        );
        assert_eq!(
            state.read(
                &b.replace("hands=3", "hands=2").replace("869", "890"),
                true,
                now + Duration::from_millis(850)
            ),
            (2, 2)
        );
        assert_eq!(
            state.read(b, false, now + Duration::from_millis(900)),
            (0, 0)
        );
    }
    #[test]
    fn hand_rates_never_assume_a_relay_rate() {
        let sample = "pid=1 left_hz=90.25 right_hz=118.75 output_hz=100";
        assert_eq!(hand_rates(sample, true, 3), [Some(90.25), Some(118.75)]);
        assert_eq!(hand_rates(sample, true, 2), [None, Some(118.75)]);
        assert_eq!(hand_rates(sample, false, 3), [None, None]);
        assert_eq!(
            hand_rates("left_hz=0 right_hz=-1", true, 3),
            [Some(0.), None]
        );
        assert_eq!(
            hand_rates("left_hz=NaN output_hz=100", true, 3),
            [None, None]
        );
    }
    #[test]
    fn rate_is_independent_of_driver_submission() {
        let line = "valid_hz=98.75 output_hz=99.00 hands=3";
        assert_eq!(relay_rate(line, true), Some(98.75));
        assert_eq!(relay_rate(line, false), None);
        assert_eq!(relay_rate("hands=0 valid_hz=71.00", true), Some(0.));
        assert_eq!(relay_rate("output_hz=99.1", true), Some(99.1));
        assert_eq!(relay_rate("output_hz=NaN", true), None);
        let m = Monitor {
            installed: true,
            driver: true,
            paired: true,
            running: true,
            link: true,
            enabled: true,
            hz: Some(99.),
            ..Default::default()
        };
        assert_eq!(m.prompt().0, "正在发送手骨");
    }
    #[test]
    fn submission_requires_fresh_driver_success() {
        assert_eq!(
            submission_state("active=[true, true] submitted=[0, 0]", true),
            (0, 0)
        );
        assert_eq!(submission_state("received=3 synced=0", true), (3, 0));
        assert_eq!(submission_state("received=1 synced=3", true), (1, 1));
        assert_eq!(submission_state("received=3 synced=3", false), (0, 0));
        assert_eq!(submission_state("received=3 synced=3", true), (3, 3));
    }
    #[test]
    fn address_tiles_select_exactly_one() {
        let ctx = e::Context::default();
        let mut selected = 0;
        let mut rects = [e::Rect::NOTHING; 2];
        let mut frame = |events: Vec<e::Event>| {
            let _ = ctx.run(
                e::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    e::CentralPanel::default().show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            for (index, rect) in rects.iter_mut().enumerate() {
                                let r = choice(
                                    ui,
                                    vec2(320., ROW_HEIGHT),
                                    "Example",
                                    index == selected,
                                    false,
                                );
                                *rect = r.rect;
                                if r.clicked() {
                                    selected = index;
                                }
                            }
                        });
                    });
                },
            );
            (selected, rects)
        };
        let (_, areas) = frame(vec![]);
        assert!(!areas[0].intersects(areas[1]));
        for index in [1, 1, 0] {
            let pos = areas[index].center();
            let click = |pressed| {
                vec![
                    e::Event::PointerMoved(pos),
                    e::Event::PointerButton {
                        pos,
                        button: e::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ]
            };
            frame(click(true));
            assert_eq!(frame(click(false)).0, index);
        }
    }
    #[test]
    fn credential_tile_is_one_hit_target() {
        let ctx = e::Context::default();
        let mut state = false;
        let mut rect = e::Rect::NOTHING;
        let mut frame = |events: Vec<e::Event>, enabled: bool| {
            let _ = ctx.run(
                e::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    e::CentralPanel::default().show(ctx, |ui| {
                        ui.add_enabled_ui(enabled, |ui| {
                            rect = save_toggle(ui, &mut state, 282.).rect;
                        });
                    });
                },
            );
            (state, rect)
        };
        let (_, area) = frame(vec![], true);
        assert_eq!(area.height(), ROW_HEIGHT);
        for (x, enabled, want) in [(15., true, true), (251., true, false), (15., false, false)] {
            let pos = pos2(area.left() + x, area.center().y);
            let click = |pressed| {
                vec![
                    e::Event::PointerMoved(pos),
                    e::Event::PointerButton {
                        pos,
                        button: e::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ]
            };
            frame(click(true), enabled);
            assert_eq!(frame(click(false), enabled).0, want);
        }
    }
    #[test]
    fn validate() {
        assert!(address("steamos@10.1.1.2").is_err());
        assert!(address("10.1.1.2").is_ok());
        assert!(address("--bad@10.1.1.2").is_err());
        assert!(address("8.8.8.8").is_err());
    }
}
