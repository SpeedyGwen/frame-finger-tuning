//! PC companion for Steam Link. Operates only as a vrpathreg OpenVR driver.
mod controller;
#[allow(dead_code)]
mod filter;
use filter::{valid, Bone, Hand};
use std::{
    ffi::{c_char, c_void, CStr},
    fs,
    path::PathBuf,
    ptr,
    sync::{
        atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*},
        Mutex, OnceLock,
    },
    time::Instant,
};
type P = *mut c_void;
type S = *const c_char;
type Update = unsafe extern "C" fn(P, u64, i32, *const Bone, u32) -> i32;
#[repr(C)]
struct Input005 {
    boolean: usize,
    update_bool: usize,
    scalar: usize,
    update_scalar: usize,
    haptic: usize,
    create_skeleton: usize,
    update_skeleton: AtomicUsize,
}
#[repr(C)]
struct Context {
    get: unsafe extern "C" fn(P, S, *mut i32) -> P,
}

#[repr(C)]
struct Provider {
    init: unsafe extern "C" fn(P, P) -> i32,
    cleanup: unsafe extern "C" fn(P),
    versions: extern "C" fn(P) -> *const S,
    frame: unsafe extern "C" fn(P),
    block: extern "C" fn(P) -> bool,
    enter: extern "C" fn(P),
    leave: extern "C" fn(P),
}

unsafe fn table<'a, T>(p: P) -> &'a T {
    &**p.cast::<*const T>()
}
use std::net::UdpSocket;
#[link(name = "kernel32")]
extern "system" {
    fn VirtualProtect(p: P, size: usize, access: u32, previous: *mut u32) -> i32;
    fn VirtualQuery(p: P, info: *mut Page, len: usize) -> usize;
    fn GetModuleHandleW(name: *const u16) -> P;
    fn GetModuleFileNameW(module: P, buf: *mut u16, len: u32) -> u32;
}
#[repr(C)]
#[derive(Default)]
struct Page {
    base: usize,
    allocation: usize,
    original: u32,
    part: u32,
    length: usize,
    state: u32,
    access: u32,
    kind: u32,
}
fn dir() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("FrameCurlLink")
}
fn report(s: &str) {
    let root = dir();
    let tmp = root.join("status.tmp");
    if fs::write(&tmp, format!("pid={} {s}\n", std::process::id())).is_ok() {
        let _ = fs::rename(tmp, root.join("status.txt"));
    }
}
// Report only the module name of a foreign skeleton callback in this
// process. A module in the chain may still forward input correctly.
unsafe fn callback_owner(api: &Input005) -> String {
    let current = api.update_skeleton.load(Acquire);
    if current == 0 || current == pose as *const () as usize {
        return String::new();
    }
    let mut page = Page::default();
    if VirtualQuery(current as P, &mut page, std::mem::size_of::<Page>()) == 0
        || page.allocation == 0
        || page.allocation == GetModuleHandleW(ptr::null()) as usize
    {
        return String::new();
    }
    let mut path = [0u16; 1024];
    let n = GetModuleFileNameW(page.allocation as P, path.as_mut_ptr(), path.len() as u32) as usize;
    if n == 0 || n >= path.len() {
        return String::new();
    }
    let full = String::from_utf16_lossy(&path[..n]);
    let name = full.rsplit(['\\', '/']).next().unwrap_or("");
    if name.len() > 64
        || !name.to_ascii_lowercase().ends_with(".dll")
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return String::new();
    }
    format!(" skeleton_owner={name}")
}
static PREV: OnceLock<Update> = OnceLock::new();
static API: AtomicUsize = AtomicUsize::new(0);
static PROPS: AtomicUsize = AtomicUsize::new(0);
static IDS: [AtomicU32; 2] = [const { AtomicU32::new(64) }; 2];
static SEEN: AtomicU64 = AtomicU64::new(0);
static COUNT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static LAST_ID: AtomicU32 = AtomicU32::new(64);
struct Source {
    when: Instant,
    mode: u8,
    bones: Hand,
}
// Single writer (RunFrame), concurrent SteamVR readers. Publish into the
// inactive slot so a reader never falls back just because a packet arrived.
struct PoseBuffer {
    current: AtomicUsize,
    slots: [std::sync::RwLock<Option<Source>>; 2],
}
impl PoseBuffer {
    const fn new() -> Self {
        Self {
            current: AtomicUsize::new(2),
            slots: [const { std::sync::RwLock::new(None) }; 2],
        }
    }
    fn publish(&self, next: Option<Source>) {
        if next.is_none() {
            self.current.store(2, Release);
            return;
        }
        let index = usize::from(self.current.load(Acquire) == 0);
        if let Ok(mut slot) = self.slots[index].try_write() {
            *slot = next;
            drop(slot);
            self.current.store(index, Release);
        }
    }
    fn read(&self) -> Option<std::sync::RwLockReadGuard<'_, Option<Source>>> {
        for _ in 0..2 {
            let index = self.current.load(Acquire);
            let Some(slot) = self.slots.get(index) else {
                return None;
            };
            if let Ok(guard) = slot.try_read() {
                if self.current.load(Acquire) == index
                    && guard
                        .as_ref()
                        .is_some_and(|s| s.when.elapsed().as_millis() < 110)
                {
                    return Some(guard);
                }
            }
        }
        None
    }
}
static POSE: [PoseBuffer; 2] = [const { PoseBuffer::new() }; 2];
#[test]
fn publish_while_reading_and_clear() {
    let p = PoseBuffer::new();
    let make = |mode| Source {
        mode,
        when: Instant::now(),
        bones: [Bone {
            pos: [0.; 4],
            q: [1., 0., 0., 0.],
        }; 31],
    };
    p.publish(Some(make(1)));
    let old = p.read().unwrap();
    p.publish(Some(make(2)));
    assert_eq!(p.read().unwrap().as_ref().unwrap().mode, 2);
    assert_eq!(old.as_ref().unwrap().mode, 1);
    p.publish(None);
    assert!(p.read().is_none());
    drop(old);
    let mut expired = make(1);
    expired.when -= std::time::Duration::from_millis(151);
    p.publish(Some(expired));
    assert!(p.read().is_none());
}
// Measure successful calls into SteamVR, independently of the relay tick.
// Unknown (-1) avoids attributing submissions to a newly assigned device.
fn submitted_hz(previous: u64, count: u64, elapsed: std::time::Duration, same_hand: bool) -> f64 {
    if !same_hand || count < previous || elapsed.is_zero() || elapsed.as_secs_f64() > 2. {
        return -1.;
    }
    (count - previous) as f64 / elapsed.as_secs_f64()
}
#[test]
fn submission_frequency_uses_elapsed_time_and_resets() {
    use std::time::Duration;
    let dt = Duration::from_millis(400);
    assert_eq!(submitted_hz(42, 78, dt, true), 90.);
    assert_eq!(submitted_hz(11, 59, dt, true), 120.);
    assert_eq!(submitted_hz(12, 12, dt, true), 0.);
    assert_eq!(submitted_hz(12, 1, dt, true), -1.);
    assert_eq!(submitted_hz(12, 45, dt, false), -1.);
    assert_eq!(submitted_hz(0, 40, Duration::from_secs(3), true), -1.);
}
struct Stream {
    socket: UdpSocket,
    last: Instant,
    packets: u64,
    mode: u8,
    flags: u8,
    previous: [u64; 2],
}
static STREAM: Mutex<Option<Stream>> = Mutex::new(None);
unsafe extern "C" fn pose(this: P, h: u64, range: i32, bones: *const Bone, n: u32) -> i32 {
    let Some(&original) = PREV.get() else {
        return 1;
    };
    let pass = || original(this, h, range, bones, n);
    if range != 1 || n != 31 || bones.is_null() || !bones.is_aligned() {
        return pass();
    }
    SEEN.fetch_add(1, Relaxed);
    let id = (h >> 32) as u32;
    LAST_ID.store(id, Relaxed);
    if !(1..64).contains(&id) {
        return pass();
    }
    let Some(s) = IDS.iter().position(|x| x.load(Acquire) == id) else {
        return pass();
    };
    let Some(lock) = POSE[s].read() else {
        return pass();
    };
    let Some(src) = lock.as_ref() else {
        drop(lock);
        return pass();
    };
    let mut out = *bones.cast::<Hand>();
    for j in 0..5 {
        let enabled = match j {
            0 => src.mode & 8 != 0,
            1 | 2 => src.mode & 3 != 0,
            _ => src.mode & 4 != 0,
        };
        if enabled {
            let start = if j == 0 { 2 } else { 1 + 5 * j };
            let end = 6 + 5 * j;
            out[start..end].copy_from_slice(&src.bones[start..end]);
            out[26 + j] = src.bones[26 + j];
        }
    }
    drop(lock);
    let rc = original(this, h, range, out.as_ptr(), n);
    if rc == 0 {
        COUNT[s].fetch_add(1, Relaxed);
    }
    rc
}
// The verified SteamVR input table's data slot is the only writable location.
unsafe fn connect(api: &Input005, attach: bool) -> bool {
    let field = &api.update_skeleton;
    let slot = ptr::from_ref(field) as P;
    let saved = field.load(Acquire);
    let ours = pose as *const () as usize;
    let mut page = Page::default();
    let mut code = Page::default();
    let owner = GetModuleHandleW(ptr::null()) as usize;
    if VirtualQuery(slot, &mut page, std::mem::size_of::<Page>()) == 0
        || page.allocation != owner
        || page.access != 2
    {
        return false;
    }
    let next = if attach {
        if VirtualQuery(saved as P, &mut code, std::mem::size_of::<Page>()) == 0
            || code.allocation != owner
            || code.access != 32
        {
            return false;
        }
        if PREV
            .set(std::mem::transmute::<usize, Update>(saved))
            .is_err()
        {
            return false;
        }
        ours
    } else {
        if saved != ours {
            return false;
        }
        let Some(&f) = PREV.get() else { return false };
        f as usize
    };
    let mut old = 0;
    if VirtualProtect(slot, 8, 4, &mut old) == 0 {
        return false;
    }
    let ok = field.compare_exchange(saved, next, AcqRel, Acquire).is_ok();
    let mut unused = 0;
    if VirtualProtect(slot, 8, old, &mut unused) == 0 {
        if ok {
            let _ = field.compare_exchange(next, saved, AcqRel, Acquire);
        }
        VirtualProtect(slot, 8, old, &mut unused);
        return false;
    }
    ok
}
unsafe extern "C" fn init(_: P, ctx: P) -> i32 {
    if ctx.is_null() {
        report("missing-context");
        return 0;
    }
    let get = |name: &CStr| {
        let mut err = 0;
        let p = (table::<Context>(ctx).get)(ctx, name.as_ptr(), &mut err);
        if err == 0 {
            p
        } else {
            ptr::null_mut()
        }
    };
    let props = get(c"IVRProperties_001");
    let input = get(c"IVRDriverInput_005");
    if props.is_null() || input.is_null() {
        report("unsupported-api");
        return 0;
    }
    let Ok(socket) = UdpSocket::bind("127.0.0.1:0") else {
        report("socket-error");
        return 0;
    };
    if socket.set_nonblocking(true).is_err() {
        return 0;
    }
    let Ok(addr) = socket.local_addr() else {
        return 0;
    };
    let api = table::<Input005>(input);
    if !connect(api, true) {
        report(&format!("unsupported-layout{}", callback_owner(api)));
        return 0;
    }
    API.store(ptr::from_ref(api) as usize, Release);
    PROPS.store(props as usize, Release);
    if let Ok(mut stream) = STREAM.lock() {
        *stream = Some(Stream {
            socket,
            last: Instant::now(),
            packets: 0,
            mode: 0,
            flags: 0,
            previous: COUNT.each_ref().map(|v| v.load(Relaxed)),
        });
    }
    let _ = fs::write(dir().join("port.txt"), addr.port().to_string());
    report("ready");
    0
}
unsafe extern "C" fn frame(_: P) {
    let Ok(mut s) = STREAM.try_lock() else { return };
    let Some(s) = s.as_mut() else { return };
    let mut buf = [0u8; 1993];
    let mut newest = None;
    for _ in 0..16 {
        let Ok((n, addr)) = s.socket.recv_from(&mut buf) else {
            break;
        };
        if !addr.ip().is_loopback()
            || n != 1992
            || &buf[..4] != b"FC01"
            || buf[4] > 14
            || buf[4] & 3 == 3
            || buf[5] > 3
        {
            continue;
        }
        s.packets += 1;
        newest = Some(buf);
    }
    // A slow render frame may drain several packets. Only publish the newest
    // one and validate bones before taking the short per-hand lock.
    if let Some(buf) = newest {
        s.flags = buf[5];
        s.mode = buf[4];
        for (i, p) in POSE.iter().enumerate() {
            let bones = buf
                .as_ptr()
                .add(8 + i * 992)
                .cast::<Hand>()
                .read_unaligned();
            let next = if s.mode != 0 && s.flags & (1 << i) != 0 && valid(&bones) {
                Some(Source {
                    when: Instant::now(),
                    mode: s.mode,
                    bones,
                })
            } else {
                None
            };
            p.publish(next);
        }
    }
    if s.last.elapsed().as_millis() < 350 {
        return;
    }
    let now = Instant::now();
    let elapsed = now.saturating_duration_since(s.last);
    s.last = now;
    let p = PROPS.load(Acquire) as P;
    if p.is_null() {
        return;
    }
    let ids = controller::ids(p);
    let counts = COUNT.each_ref().map(|v| v.load(Relaxed));
    let mut submitted = 0u8;
    let mut hz = [-1.; 2];
    for j in 0..2 {
        let previous_id = IDS[j].swap(ids[j], AcqRel);
        hz[j] = submitted_hz(
            s.previous[j],
            counts[j],
            elapsed,
            previous_id == ids[j] && ids[j] < 64,
        );
        if previous_id != ids[j] {
            POSE[j].publish(None);
        } else if ids[j] < 64 && counts[j] != s.previous[j] {
            submitted |= 1 << j;
        }
    }
    s.previous = counts;
    let active = POSE.each_ref().map(|x| x.read().is_some());
    let received = (active[0] as u8) | ((active[1] as u8) << 1);
    let synced = received & submitted;
    let input = API.load(Acquire) as *const Input005;
    let owner = if input.is_null() {
        String::new()
    } else {
        callback_owner(&*input)
    };
    report(&format!("ready devices={ids:?} active={active:?} received={received} synced={synced} packets={} mode={} hands={} seen={} id={} submitted={counts:?} left_hz={:.2} right_hz={:.2}{owner}",s.packets,s.mode,s.flags,SEEN.load(Relaxed),LAST_ID.load(Relaxed),hz[0],hz[1]));
}
unsafe extern "C" fn cleanup(_: P) {
    PROPS.store(0, Release);
    for v in &IDS {
        v.store(64, Release);
    }
    let api = API.swap(0, AcqRel) as *const Input005;
    if !api.is_null() {
        let _ = connect(&*api, false);
    }
    if let Ok(mut s) = STREAM.lock() {
        *s = None;
        for pose in &POSE {
            pose.publish(None);
        }
    }
    let _ = fs::remove_file(dir().join("port.txt"));
    report("stopped");
}
extern "C" fn block(_: P) -> bool {
    false
}
extern "C" fn noop(_: P) {}
const PROVIDER: &CStr = c"IServerTrackedDeviceProvider_004";
static mut VERSIONS: [S; 3] = [
    c"ITrackedDeviceServerDriver_005".as_ptr(),
    PROVIDER.as_ptr(),
    ptr::null(),
];
extern "C" fn versions(_: P) -> *const S {
    ptr::addr_of!(VERSIONS).cast()
}
static VTABLE: Provider = Provider {
    init,
    cleanup,
    versions,
    frame,
    block,
    enter: noop,
    leave: noop,
};
static INSTANCE: &Provider = &VTABLE;
#[no_mangle]
pub unsafe extern "C" fn HmdDriverFactory(name: S, err: *mut i32) -> P {
    let yes = !name.is_null() && CStr::from_ptr(name) == PROVIDER;
    if !err.is_null() {
        *err = if yes { 0 } else { 105 }
    }
    if yes {
        ptr::addr_of!(INSTANCE) as P
    } else {
        ptr::null_mut()
    }
}
