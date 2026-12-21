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
#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn VirtualProtect(p: P, size: usize, access: u32, previous: *mut u32) -> i32;
    fn VirtualQuery(p: P, info: *mut Page, len: usize) -> usize;
    fn GetModuleHandleW(name: *const u16) -> P;
}
#[cfg(windows)]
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
#[cfg(unix)]
extern "C" {
    fn mprotect(addr: *mut std::ffi::c_void, len: usize, prot: i32) -> i32;
}
#[cfg(unix)]
const PAGE_SIZE: usize = 4096;
#[cfg(unix)]
const PROT_READ: i32 = 1;
#[cfg(unix)]
const PROT_WRITE: i32 = 2;
#[cfg(unix)]
const PROT_EXEC: i32 = 4;
#[cfg(unix)]
#[derive(Debug, Clone, PartialEq)]
struct Mapping {
    start: usize,
    end: usize,
    perms: String,
    path: String,
}
#[cfg(unix)]
fn parse_maps(text: &str) -> Vec<Mapping> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let Some(range) = it.next() else { continue };
        let Some((s, e)) = range.split_once('-') else { continue };
        let (Ok(start), Ok(end)) = (usize::from_str_radix(s, 16), usize::from_str_radix(e, 16))
        else {
            continue;
        };
        let Some(perms) = it.next() else { continue };
        // Skip offset/dev/inode; the pathname (if any) is the remainder.
        for _ in 0..3 {
            let _ = it.next();
        }
        let path = it.collect::<Vec<_>>().join(" ");
        out.push(Mapping { start, end, perms: perms.to_owned(), path });
    }
    out
}
#[cfg(unix)]
fn find_mapping<'a>(maps: &'a [Mapping], addr: usize) -> Option<&'a Mapping> {
    maps.iter().find(|m| addr >= m.start && addr < m.end)
}
#[cfg(unix)]
fn prot_from_perms(perms: &str) -> i32 {
    let mut p = 0;
    if perms.as_bytes().first() == Some(&b'r') {
        p |= PROT_READ;
    }
    if perms.as_bytes().get(1) == Some(&b'w') {
        p |= PROT_WRITE;
    }
    if perms.as_bytes().get(2) == Some(&b'x') {
        p |= PROT_EXEC;
    }
    p
}
#[cfg(unix)]
fn same_file(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}
#[cfg(unix)]
fn main_exe() -> Option<String> {
    std::fs::read_link("/proc/self/exe").ok()?.to_str().map(str::to_owned)
}
fn dir() -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("FrameCurlLink")
    }
    #[cfg(unix)]
    {
        if let Some(v) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            PathBuf::from(v).join("FrameCurlLink")
        } else {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share/FrameCurlLink")
        }
    }
}
fn report(s: &str) {
    let root = dir();
    let tmp = root.join("status.tmp");
    if fs::write(&tmp, format!("pid={} {s}\n", std::process::id())).is_ok() {
        let _ = fs::rename(tmp, root.join("status.txt"));
    }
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
static POSE: [Mutex<Option<Source>>; 2] = [const { Mutex::new(None) }; 2];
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
    let Ok(lock) = POSE[s].try_lock() else {
        return pass();
    };
    let Some(src) = lock.as_ref().filter(|v| v.when.elapsed().as_millis() < 110) else {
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
#[cfg(windows)]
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

// Linux equivalent of the Windows check above: the slot page must be
// writable and belong to the main executable (vrserver, via
// /proc/self/exe), and the target function must be executable code in
// the same file. The slot page is made writable with mprotect for the
// single atomic swap, then restored to its original permissions.
// Failing any check leaves the original function untouched, exactly
// like the Windows path.
// Diagnostic: one line per connect attempt in debug.txt under the
// data dir. Cheap (init/cleanup only); harmless in normal use.
#[cfg(unix)]
fn debug_log(msg: &str) {
    let _ = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir().join("debug.txt"))
        .and_then(|mut f| {
            use std::io::Write as _;
            writeln!(f, "{msg}")
        });
}
#[cfg(unix)]
unsafe fn connect(api: &Input005, attach: bool) -> bool {
    let field = &api.update_skeleton;
    let slot = ptr::from_ref(field) as P;
    let saved = field.load(Acquire);
    let ours = pose as *const () as usize;
    debug_log(&format!("connect attach={attach} slot={:#x} saved={saved:#x} ours={ours:#x}", slot as usize));
    let Some(owner) = main_exe() else {
        debug_log("connect: no /proc/self/exe");
        return false;
    };
    debug_log(&format!("connect: owner={owner}"));
    let Ok(text) = fs::read_to_string("/proc/self/maps") else {
        debug_log("connect: cannot read /proc/self/maps");
        return false;
    };
    let maps = parse_maps(&text);
    let Some(slot_map) = find_mapping(&maps, slot as usize) else {
        debug_log("connect: slot not in any mapping");
        return false;
    };
    debug_log(&format!(
        "connect: slot_map {slot_map:#?} same_file={}",
        same_file(&slot_map.path, &owner)
    ));
    // On Linux the input vtable sits in a RELRO-finalized r--p page
    // (the Windows build found it in a PAGE_READWRITE allocation).
    // Accept any readable mapping owned by the main executable and
    // let mprotect below be the real writability gate: if the page
    // cannot be made writable, connect() fails without touching it.
    if slot_map.perms.as_bytes().first() != Some(&b'r')
        || slot_map.path.is_empty()
        || !same_file(&slot_map.path, &owner)
    {
        debug_log("connect: slot check failed");
        return false;
    }
    let next = if attach {
        let Some(code_map) = find_mapping(&maps, saved) else {
            debug_log("connect: saved not in any mapping");
            return false;
        };
        debug_log(&format!(
            "connect: code_map {code_map:#?} same_file={}",
            same_file(&code_map.path, &owner)
        ));
        if code_map.perms.as_bytes().get(2) != Some(&b'x')
            || code_map.path.is_empty()
            || !same_file(&code_map.path, &owner)
        {
            debug_log("connect: code check failed");
            return false;
        }
        if PREV
            .set(std::mem::transmute::<usize, Update>(saved))
            .is_err()
        {
            debug_log("connect: PREV already set");
            return false;
        }
        ours
    } else {
        if saved != ours {
            debug_log("connect: detach saved != ours");
            return false;
        }
        let Some(&f) = PREV.get() else { return false };
        f as usize
    };
    let page = (slot as usize) & !(PAGE_SIZE - 1);
    if mprotect(page as *mut std::ffi::c_void, PAGE_SIZE, PROT_READ | PROT_WRITE) != 0 {
        debug_log(&format!("connect: mprotect write failed errno={}", std::io::Error::last_os_error()));
        return false;
    }
    let ok = field.compare_exchange(saved, next, AcqRel, Acquire).is_ok();
    if !ok {
        debug_log("connect: compare_exchange failed");
    }
    if mprotect(page as *mut std::ffi::c_void, PAGE_SIZE, prot_from_perms(&slot_map.perms)) != 0 {
        debug_log("connect: mprotect restore failed");
        if ok {
            let _ = mprotect(page as *mut std::ffi::c_void, PAGE_SIZE, PROT_READ | PROT_WRITE);
            let _ = field.compare_exchange(next, saved, AcqRel, Acquire);
            let _ = mprotect(page as *mut std::ffi::c_void, PAGE_SIZE, prot_from_perms(&slot_map.perms));
        }
        return false;
    }
    debug_log(&format!("connect: done ok={ok}"));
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
        report("unsupported-layout");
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
            if let Ok(mut lock) = p.try_lock() {
                *lock = next;
            }
        }
    }
    if s.last.elapsed().as_millis() < 350 {
        return;
    }
    s.last = Instant::now();
    let p = PROPS.load(Acquire) as P;
    if p.is_null() {
        return;
    }
    let ids = controller::ids(p);
    let counts = COUNT.each_ref().map(|v| v.load(Relaxed));
    let mut submitted = 0u8;
    for j in 0..2 {
        let previous_id = IDS[j].swap(ids[j], AcqRel);
        if previous_id != ids[j] {
            if let Ok(mut pose) = POSE[j].try_lock() {
                *pose = None;
            }
        } else if ids[j] < 64 && counts[j] != s.previous[j] {
            submitted |= 1 << j;
        }
    }
    s.previous = counts;
    let active = POSE.each_ref().map(|x| {
        x.try_lock().ok().is_some_and(|p| {
            p.as_ref()
                .is_some_and(|t| t.when.elapsed().as_millis() < 110)
        })
    });
    let received = (active[0] as u8) | ((active[1] as u8) << 1);
    let synced = received & submitted;
    report(&format!("ready devices={ids:?} active={active:?} received={received} synced={synced} packets={} mode={} hands={} seen={} id={} submitted={counts:?}",s.packets,s.mode,s.flags,SEEN.load(Relaxed),LAST_ID.load(Relaxed)));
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    const SAMPLE: &str = "00400000-0040a000 r--p 00000000 08:01 123456 /home/user/SteamVR/bin/linux64/vrserver\n0040a000-0040b000 rw-p 00000000 08:01 123456 /home/user/SteamVR/bin/linux64/vrserver\n0040b000-0040c000 r-xp 00001000 08:01 123456 /home/user/SteamVR/bin/linux64/vrserver\n7f0000000000-7f0000010000 r-xp 00000000 08:01 999 /usr/lib/libfoo.so.1\n7f0000020000-7f0000030000 rw-p 00000000 00:00 0 [heap]\n";
    #[test]
    fn parse_and_find() {
        let maps = parse_maps(SAMPLE);
        assert_eq!(maps.len(), 5);
        assert_eq!(maps[4].path, "[heap]");
        assert_eq!(find_mapping(&maps, 0x0040a123).map(|m| m.perms.as_str()), Some("rw-p"));
        assert_eq!(find_mapping(&maps, 0x0040b123).map(|m| m.perms.as_str()), Some("r-xp"));
        assert_eq!(find_mapping(&maps, 0x7f0000020000).map(|m| m.perms.as_str()), Some("rw-p"));
        assert!(find_mapping(&maps, 0xdeadbeef).is_none());
    }
    #[test]
    fn perms_to_prot() {
        assert_eq!(prot_from_perms("rw-p"), PROT_READ | PROT_WRITE);
        assert_eq!(prot_from_perms("r-xp"), PROT_READ | PROT_EXEC);
        assert_eq!(prot_from_perms("r--p"), PROT_READ);
        assert_eq!(prot_from_perms("---p"), 0);
    }
    #[test]
    fn same_file_self() {
        assert!(same_file("/tmp/a", "/tmp/a"));
        assert!(!same_file("/tmp/a", "/tmp/b"));
    }
}
