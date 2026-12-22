#![cfg_attr(windows, windows_subsystem = "windows")]
mod interpolate;
mod pairing;
// SteamVR starts this receiver without opening the control panel.
use pairing::{dir, load};
use std::{
    fs,
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket},
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
fn bad() -> io::Error {
    io::Error::other("invalid pairing")
}
// Diagnostic log under the data dir; one line per relay attempt.
fn debug_log(root: &Path, msg: &str) {
    let _ = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("relay-debug.txt"))
        .and_then(|mut f| {
            use std::io::Write as _;
            writeln!(f, "{msg}")
        });
}
fn status(root: &Path, msg: &str) {
    let file = root.join("auto-status.txt");
    let line = format!("pid={} {msg}\n", std::process::id());
    if fs::read_to_string(&file).unwrap_or_default() != line {
        let tmp = root.join("auto-status.tmp");
        if fs::write(&tmp, line).is_ok() {
            let _ = fs::rename(tmp, file);
        }
    }
}
fn active(root: &Path) -> Option<u16> {
    if !root.join("auto.enabled").exists() {
        return None;
    }
    let s = root.join("status.txt");
    if fs::metadata(&s)
        .ok()?
        .modified()
        .ok()?
        .elapsed()
        .ok()?
        .as_secs()
        > 4
        || !fs::read_to_string(s).ok()?.contains(" ready")
    {
        return None;
    }
    fs::read_to_string(root.join("port.txt"))
        .ok()?
        .trim()
        .parse()
        .ok()
}
// FC01 arrives over a byte stream. Partial reads and 50 ms timeouts
// do not submit poses, change hand masks or refresh the pose hold timer.
const POLL: Duration = Duration::from_millis(50);
const FRAME_LIMIT: Duration = Duration::from_secs(3);
struct FrameReader {
    data: interpolate::Packet,
    used: usize,
    since: Instant,
}
impl FrameReader {
    fn new(now: Instant) -> Self {
        Self {
            data: [0; 1992],
            used: 0,
            since: now,
        }
    }
    fn step(
        &mut self,
        reader: &mut impl Read,
        now: Instant,
    ) -> io::Result<Option<interpolate::Packet>> {
        if now.saturating_duration_since(self.since) >= FRAME_LIMIT {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match reader.read(&mut self.data[self.used..]) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => self.used += n,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::Interrupted
                ) =>
            {
                return Ok(None)
            }
            Err(e) => return Err(e),
        }
        if self.used >= 6
            && (&self.data[..4] != b"FC01"
                || self.data[4] > 14
                || self.data[4] & 3 == 3
                || self.data[5] > 3
                || self.data[4] == 0 && self.data[5] != 0)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid skeleton frame",
            ));
        }
        if self.used != self.data.len() {
            return Ok(None);
        }
        self.used = 0;
        self.since = now;
        Ok(Some(self.data))
    }
}
fn link(
    root: &Path,
    port: u16,
    addr: SocketAddr,
    cfg: Arc<rustls::ClientConfig>,
    hello: &[u8],
) -> io::Result<()> {
    let sock = match TcpStream::connect_timeout(&addr, Duration::from_millis(5000)) {
        Ok(s) => s,
        Err(e) => {
            debug_log(root, &format!("link: tcp connect {addr} failed: {e}"));
            return Err(e);
        }
    };
    sock.set_nodelay(true)?;
    sock.set_read_timeout(Some(Duration::from_secs(3)))?;
    sock.set_write_timeout(Some(Duration::from_secs(2)))?;
    let peer = match rustls::ClientConnection::new(cfg, "framecurl.local".try_into().map_err(|_| bad())?) {
        Ok(p) => p,
        Err(e) => {
            debug_log(root, &format!("link: rustls new failed: {e}"));
            return Err(io::Error::other(e));
        }
    };
    let mut tls = rustls::StreamOwned::new(peer, sock);
    if let Err(e) = tls.write_all(hello).and_then(|_| tls.flush()) {
        debug_log(root, &format!("link: hello write failed: {e}"));
        return Err(e);
    }
    let mut magic = [0; 12];
    if let Err(e) = tls.read_exact(&mut magic) {
        debug_log(root, &format!("link: magic read failed: {e}"));
        return Err(e);
    }
    if &magic != b"FrameCurl-1\n" {
        debug_log(root, &format!("link: bad magic {magic:?}"));
        return Err(bad());
    }
    debug_log(root, &format!("link: handshake ok {addr}"));
    tls.sock.set_read_timeout(Some(POLL))?;
    let dst = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    dst.connect((Ipv4Addr::LOCALHOST, port))?;
    thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::sync_channel(32);
        let sender = scope.spawn(move || interpolate::pump(rx, dst, root));
        let mut last = Instant::now();
        let mut state = 255;
        let mut reader = FrameReader::new(last);
        let mut frames = 0u32;
        loop {
            if last.elapsed() >= Duration::from_millis(300) {
                if active(root) != Some(port) {
                    break;
                }
                last = Instant::now();
            }
            let buf = match reader.step(&mut tls, Instant::now()) {
                Ok(Some(buf)) => {
                    frames += 1;
                    buf
                }
                Ok(None) => continue,
                Err(_) => break,
            };
            // Preserve the newest complete frame (including explicit clears)
            // on a burst. The pump drains queued frames every 10 ms.
            if tx.send((Instant::now(), buf)).is_err() {
                break;
            }
            let now = (buf[4] << 2) | buf[5];
            if now != state {
                status(
                    root,
                    &format!("connected peer={addr} mode={} hands={}", buf[4], buf[5]),
                );
                state = now;
            }
        }
        debug_log(root, &format!("link: stream ended after {frames} frames"));
        status(root, "waiting-for-steam-link");
        drop(tx);
        sender.join().map_err(|_| bad())?
    })
}
fn endpoints(v: &serde_json::Value, resolve: bool) -> io::Result<Vec<SocketAddr>> {
    let port: u16 = serde_json::from_value(v["port"].clone())?;
    let ip: Ipv4Addr = v["host"]
        .as_str()
        .ok_or_else(bad)?
        .parse()
        .map_err(|_| bad())?;
    if !ip.is_private() || port < 1024 {
        return Err(bad());
    }
    let mut nodes = vec![SocketAddr::from((ip, port))];
    if resolve {
        let name = v["hostname"].as_str().unwrap_or("");
        if name.ends_with(".local")
            && name.len() < 80
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        {
            if let Ok(list) = (name, port).to_socket_addrs() {
                for addr in list.take(8) {
                    if matches!(addr.ip(),std::net::IpAddr::V4(a) if a.is_private())
                        && !nodes.contains(&addr)
                    {
                        nodes.push(addr)
                    }
                }
            }
        }
    }
    Ok(nodes)
}
// One authenticated source at a time. After a broken stream, try a
// different address for the paired headset before retrying the last one.
fn next_routes(nodes: &mut [SocketAddr], previous: Option<SocketAddr>) {
    if let Some(last) = previous {
        nodes.sort_by_key(|v| *v == last);
    }
}
fn run(root: &Path) -> io::Result<()> {
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(root.join("auto.lock"))?;
    if lock.try_lock().is_err() {
        debug_log(root, "run: auto.lock held by another instance; exiting");
        return Ok(());
    }
    debug_log(root, "run: lock acquired");
    let v = match load() {
        Ok(v) => {
            debug_log(root, &format!("run: pairing loaded host={:?} port={:?}", v["host"], v["port"]));
            v
        }
        Err(e) => {
            debug_log(root, &format!("run: pairing load failed: {e}"));
            return Err(e);
        }
    };
    let cert: Vec<u8> = serde_json::from_value(v["cert"].clone())?;
    let mut trust = rustls::RootCertStore::empty();
    trust.add(cert.into()).map_err(io::Error::other)?;
    let cfg = Arc::new(
        rustls::ClientConfig::builder()
            .with_root_certificates(trust)
            .with_no_client_auth(),
    );
    let id = v["id"].as_str().ok_or_else(bad)?;
    if !pairing::valid_id(id) {
        return Err(bad());
    }
    let key: [u8; 32] = serde_json::from_value(v["key"].clone())?;
    let mut hello = b"FCA1".to_vec();
    for j in (0..32).step_by(2) {
        hello.push(u8::from_str_radix(&id[j..j + 2], 16).map_err(|_| bad())?)
    }
    hello.extend(key);
    let mut tries = 0usize;
    let mut missing = Instant::now();
    let mut had_driver = false;
    let mut disconnected = None;
    while root.join("auto.enabled").exists() {
        let Some(port) = active(root) else {
            debug_log(root, "run: active() -> None");
            status(root, "waiting-for-driver");
            if missing.elapsed().as_secs() > if had_driver { 6 } else { 48 } {
                break;
            }
            thread::sleep(Duration::from_millis(600));
            continue;
        };
        had_driver = true;
        let mut candidates = match endpoints(&v, disconnected.is_some() || tries % 5 == 4) {
            Ok(c) => {
                debug_log(
                    root,
                    &format!(
                        "run: candidates={candidates:?}",
                        candidates = c.iter().map(|a| a.to_string()).collect::<Vec<_>>()
                    ),
                );
                c
            }
            Err(e) => {
                debug_log(root, &format!("run: endpoints failed: {e}"));
                return Err(e);
            }
        };
        next_routes(&mut candidates, disconnected.take());
        status(root, "waiting-for-steam-link");
        for addr in candidates {
            debug_log(root, &format!("run: trying {addr} port={port}"));
            let result = link(root, port, addr, cfg.clone(), &hello);
            debug_log(root, &format!("run: link {addr} -> {result:?}"));
            if result.is_ok() {
                disconnected = Some(addr);
                tries = 0;
                break;
            }
            if result
                .as_ref()
                .err()
                .is_some_and(|e| e.kind() == io::ErrorKind::InvalidData)
            {
                status(root, "pairing-or-certificate-error");
            }
        }
        missing = Instant::now();
        tries += 1;
        thread::sleep(Duration::from_millis(if disconnected.is_some() {
            150
        } else {
            900
        }));
    }
    status(root, "stopped");
    Ok(())
}
fn main() {
    if let Ok(root) = dir() {
        if run(&root).is_err() {
            status(&root, "pairing-error");
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fragmented_frames_keep_boundaries_and_pause_without_refresh() {
        let start = Instant::now();
        let mut q = FrameReader::new(start);
        let mut data = [0u8; 1992];
        data[..6].copy_from_slice(b"FC01\x0d\x03");
        data[1991] = 123;
        let mut stream = io::Cursor::new([&data[14..], &data[..]].concat());
        assert_eq!(q.step(&mut &data[..1], start).unwrap(), None);
        assert_eq!(q.step(&mut &data[1..14], start).unwrap(), None);
        struct Gap(io::ErrorKind);
        impl Read for Gap {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(self.0.into())
            }
        }
        for kind in [
            io::ErrorKind::WouldBlock,
            io::ErrorKind::TimedOut,
            io::ErrorKind::Interrupted,
        ] {
            assert!(q.step(&mut Gap(kind), start + POLL).unwrap().is_none());
        }
        assert_eq!(q.step(&mut stream, start + POLL * 2).unwrap(), Some(data));
        assert_eq!(q.step(&mut stream, start + POLL * 2).unwrap(), Some(data));
        assert_eq!(
            q.step(&mut stream, start + POLL * 2).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }
    #[test]
    fn timeout_and_invalid_frames_are_never_submitted() {
        let start = Instant::now();
        let mut r = FrameReader::new(start);
        assert!(r.step(&mut &b"FC01"[..], start).unwrap().is_none());
        assert_eq!(
            r.step(&mut &b"ab"[..], start + FRAME_LIMIT)
                .unwrap_err()
                .kind(),
            io::ErrorKind::TimedOut
        );
        for invalid in [
            *b"junkAA",
            *b"FC01\x03\x01",
            *b"FC01\x00\x01",
            *b"FC01\x0d\x04",
        ] {
            assert_eq!(
                FrameReader::new(start)
                    .step(&mut &invalid[..], start)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
        }
    }
    #[test]
    fn switch_path_after_disconnect() {
        let a = SocketAddr::from(([10, 1, 1, 2], 44001));
        let b = SocketAddr::from(([192, 168, 1, 2], 44001));
        let mut both = [a, b];
        next_routes(&mut both, Some(a));
        assert_eq!(both, [b, a]);
        next_routes(&mut both, Some(b));
        assert_eq!(both, [a, b]);
        next_routes(&mut both[..1], Some(a));
        assert_eq!(both[0], a);
    }
    #[test]
    fn addresses() {
        for (s, p, ok) in [
            ("10.1.2.3", 43521, true),
            ("172.22.0.3", 35015, true),
            ("192.168.0.200", 29317, true),
            ("127.0.0.1", 8888, false),
            ("1.1.1.1", 8888, false),
            ("10.0.0.7", 22, false),
        ] {
            let v = serde_json::json!({"host":s,"port":p});
            assert_eq!(endpoints(&v, false).is_ok(), ok);
        }
    }
}
