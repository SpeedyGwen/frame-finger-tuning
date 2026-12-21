//! Discover Frame candidates without connecting to an SSH service. The only
//! network operation is resolving device-local names with the OS resolver.
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    net::{Ipv4Addr, SocketAddr, ToSocketAddrs},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Source {
    History,
    Paired,
    Name,
    Broadcast,
}
impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Self::History => "Steam 历史地址",
            Self::Paired => "上次配对地址",
            Self::Name => "局域网名称解析",
            Self::Broadcast => "刚收到 Steam 广播",
        }
    }
    pub fn current(self) -> bool {
        self >= Self::Name
    }
}
pub type Hits = Vec<(Ipv4Addr, Source)>;
fn frame_name(s: &str) -> bool {
    let n = s.to_ascii_lowercase();
    matches!(
        n.as_str(),
        "frame" | "steam frame" | "steamframe" | "steam-frame"
    ) || ["frame-", "steamframe-", "steam-frame-", "steam frame "]
        .iter()
        .any(|prefix| {
            n.strip_prefix(prefix).is_some_and(|tail| {
                !tail.is_empty()
                    && tail.len() <= 32
                    && tail.bytes().all(|x| x.is_ascii_alphanumeric() || x == b'-')
            })
        })
}
// Steam writes these lines locally when Remote Play receives a LAN advertisement.
fn broadcast(line: &str) -> Option<Ipv4Addr> {
    let (_, body) = line.split_once("] Received broadcast message from client ")?;
    let (client, addr) = body.rsplit_once("): ")?;
    let (_, name) = client.split_once(" (")?;
    if !frame_name(name) {
        return None;
    }
    match addr.parse::<SocketAddr>().ok()? {
        SocketAddr::V4(a) if a.port() > 0 && a.ip().is_private() => Some(*a.ip()),
        _ => None,
    }
}
fn name_ok(name: &str) -> bool {
    name.strip_suffix(".local").is_some_and(|n| {
        !n.is_empty()
            && n.len() <= 63
            && !n.starts_with('-')
            && !n.ends_with('-')
            && n.bytes().all(|v| v.is_ascii_alphanumeric() || v == b'-')
    })
}
fn logs() -> Option<File> {
    let cfg = super::openvr_paths().ok()?;
    let json: serde_json::Value = serde_json::from_reader(File::open(cfg).ok()?).ok()?;
    let path = std::path::Path::new(json["log"][0].as_str()?);
    if !path.is_absolute() || path.to_string_lossy().starts_with(r"\\") {
        return None;
    }
    File::open(path.join("remote_connections.txt")).ok()
}
fn read_tail(f: &mut File, history: bool) -> Vec<Ipv4Addr> {
    let mut bytes = Vec::new();
    let Ok(len) = f.metadata().map(|m| m.len()) else {
        return Vec::new();
    };
    let start = if history {
        len.saturating_sub(256 * 1024)
    } else {
        f.stream_position().unwrap_or(len).min(len)
    };
    if f.seek(SeekFrom::Start(start)).is_err()
        || f.take(256 * 1024).read_to_end(&mut bytes).is_err()
    {
        return Vec::new();
    }
    String::from_utf8_lossy(&bytes)
        .lines()
        .rev()
        .filter_map(broadcast)
        .collect()
}
fn merge(hits: &mut BTreeMap<Ipv4Addr, Source>, ip: Ipv4Addr, source: Source) {
    if ip.is_private() {
        hits.entry(ip)
            .and_modify(|old| *old = (*old).max(source))
            .or_insert(source);
    }
}
fn ranked(hits: BTreeMap<Ipv4Addr, Source>) -> Hits {
    let mut rows = hits.into_iter().collect::<Hits>();
    rows.sort_by_key(|(_, s)| std::cmp::Reverse(*s));
    rows.truncate(8);
    rows
}
pub fn scan() -> Hits {
    let mut hits = BTreeMap::new();
    let mut names = vec![
        "frame.local".to_string(),
        "steamframe.local".to_string(),
        "steam-frame.local".to_string(),
    ];
    if let Ok(peer) = super::pairing::load() {
        if let Some(ip) = peer["host"].as_str().and_then(super::host) {
            merge(&mut hits, ip, Source::Paired);
        }
        if let Some(name) = peer["hostname"].as_str().filter(|v| name_ok(v)) {
            names.push(name.to_ascii_lowercase());
        }
    }
    let mut file = logs();
    if let Some(f) = file.as_mut() {
        if let Some(&ip) = read_tail(f, true).first() {
            merge(&mut hits, ip, Source::History);
        }
    }
    names.sort();
    names.dedup();
    let (tx, rx) = mpsc::channel();
    for name in names {
        let send = tx.clone();
        thread::spawn(move || {
            if let Ok(addrs) = (name.as_str(), 0).to_socket_addrs() {
                for a in addrs.take(12) {
                    if let SocketAddr::V4(ip) = a {
                        let _ = send.send(*ip.ip());
                    }
                }
            }
        });
    }
    drop(tx);
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        let wait = deadline.saturating_duration_since(Instant::now());
        let done = match rx.recv_timeout(wait.min(Duration::from_millis(300))) {
            Ok(ip) => {
                merge(&mut hits, ip, Source::Name);
                false
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => true,
            Err(_) => false,
        };
        if let Some(f) = file.as_mut() {
            for ip in read_tail(f, false) {
                merge(&mut hits, ip, Source::Broadcast);
            }
        }
        if Instant::now() >= deadline || (done && hits.values().any(|s| s.current())) {
            break;
        }
        if done {
            thread::sleep(Duration::from_millis(200));
        }
    }
    ranked(hits)
}
pub fn single(rows: &[(Ipv4Addr, Source)]) -> Option<Ipv4Addr> {
    let mut live = rows.iter().filter(|(_, s)| s.current());
    let first = live.next()?.0;
    live.next().is_none().then_some(first)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn steam_announcement() {
        let sample="[2026-01-02 03:04:05] Received broadcast message from client 123 (frame): 10.1.2.3:27036";
        assert_eq!(broadcast(sample), Some(Ipv4Addr::new(10, 1, 2, 3)));
        for name in ["PC", "Steam Deck", "framebuffer", "frame-", "Phone"] {
            assert!(broadcast(&sample.replace("frame", name)).is_none());
        }
        assert!(broadcast(&sample.replace("frame", "Steam Frame")).is_some());
        for ip in ["127.0.0.1", "8.8.8.8", "192.0.2.3", "224.0.0.1"] {
            assert!(broadcast(&sample.replace("10.1.2.3", ip)).is_none());
        }
    }
    #[test]
    fn candidates() {
        let mut map = BTreeMap::new();
        let a = Ipv4Addr::new(10, 1, 2, 3);
        let b = Ipv4Addr::new(10, 1, 2, 4);
        merge(&mut map, b, Source::History);
        merge(&mut map, b, Source::Paired);
        assert_eq!(single(&ranked(map.clone())), None);
        merge(&mut map, a, Source::Name);
        merge(&mut map, a, Source::Broadcast);
        merge(&mut map, a, Source::History);
        let rows = ranked(map.clone());
        assert_eq!(rows, [(a, Source::Broadcast), (b, Source::Paired)]);
        assert_eq!(single(&rows), Some(a));
        merge(&mut map, b, Source::Name);
        assert_eq!(single(&ranked(map)), None);
        for s in ["host.example", "other.domain.local", ".local", "-bad.local"] {
            assert!(!name_ok(s))
        }
        assert!(name_ok("my-device.local"));
    }
}

#[cfg(test)]
#[test]
#[ignore = "Requires an awake Steam Frame on the local network"]
fn real_discovery() {
    let expected: Vec<Ipv4Addr> = std::env::var("FRAME_TEST_ADDRESS")
        .unwrap()
        .split(',')
        .map(|s| s.parse().unwrap())
        .collect();
    let hits = scan();
    println!(
        "Found {} candidates, {} current",
        hits.len(),
        hits.iter().filter(|(_, s)| s.current()).count()
    );
    assert!(hits
        .iter()
        .any(|&(ip, s)| expected.contains(&ip) && s.current()));
}
