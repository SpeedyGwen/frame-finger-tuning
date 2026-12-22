//! Output one parent-space skeleton every 10ms. Interpolate only a valid continuous tracking segment.
use std::{
    collections::VecDeque,
    io,
    net::UdpSocket,
    path::Path,
    sync::mpsc::{Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};
pub type Packet = [u8; 1992];
pub const PERIOD: Duration = Duration::from_millis(10);
const DELAY: Duration = Duration::from_millis(18);
// Never blend across a discontinuity. A short network stall can outlast
// the interpolation window without requiring a switch to native poses.
const SEGMENT: Duration = Duration::from_millis(75);
const HOLD: Duration = Duration::from_millis(150);
#[cfg(windows)]
#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(ms: u32) -> u32;
    fn timeEndPeriod(ms: u32) -> u32;
}
// Windows: winmm high-resolution timer granularity. Linux: no
// equivalent API is needed; the 10 ms sleep loop is sufficient.
struct Timer(bool);
impl Drop for Timer {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.0 {
            unsafe {
                timeEndPeriod(1);
            }
        }
        let _ = self.0;
    }
}
fn f(p: &Packet, k: usize) -> f32 {
    f32::from_le_bytes(p[k..k + 4].try_into().unwrap())
}
fn put(p: &mut Packet, k: usize, v: f32) {
    p[k..k + 4].copy_from_slice(&v.to_le_bytes())
}
fn blend(a: &Packet, b: &Packet, t: f32) -> Packet {
    let mut out = *b;
    if a[..6] != b[..6] || b[5] == 0 || b[4] == 0 {
        return out;
    }
    let t = t.clamp(0., 1.);
    for hand in 0..2 {
        if b[5] & (1 << hand) == 0 {
            continue;
        }
        for bone in 0..31 {
            let pos = 8 + 992 * hand + bone * 32;
            for k in (pos..pos + 16).step_by(4) {
                put(&mut out, k, f(a, k) * (1. - t) + f(b, k) * t);
            }
            let start = pos + 16;
            let dot = (0..4)
                .map(|i| f(a, start + i * 4) * f(b, start + i * 4))
                .sum::<f32>();
            let sign = if dot < 0. { -1. } else { 1. };
            let mut q = [0f32; 4];
            for (i, v) in q.iter_mut().enumerate() {
                let k = start + i * 4;
                *v = f(a, k) * (1. - t) + sign * f(b, k) * t;
            }
            let norm = q.iter().map(|n| n * n).sum::<f32>().sqrt();
            if !norm.is_finite() || norm < 0.001 {
                return *b;
            }
            for (i, v) in q.iter().enumerate() {
                put(&mut out, start + i * 4, *v / norm);
            }
        }
    }
    out
}
#[derive(Default)]
struct Queue {
    frames: VecDeque<(Instant, Packet)>,
    arrival: Option<Instant>,
}
impl Queue {
    fn push(&mut self, when: Instant, p: Packet) {
        // The headset clock wraps at 65535 ms. Map differences onto our
        // monotonic timeline, so coalesced TCP reads don't collapse into a step.
        // Old senders use zero in these bytes and keep arrival-time sampling.
        let mut play = when;
        if let (Some((previous, last)), Some(arrival)) = (self.frames.back(), self.arrival) {
            let stamp = |v: &Packet| u16::from_le_bytes([v[6], v[7]]) as u32;
            let (a, b) = (stamp(last), stamp(&p));
            // A repeated capture is not evidence of a fresh hand, even after
            // a stall. Mask changes and explicit stop packets take priority.
            if a != 0 && a == b && last[..6] == p[..6] && p[5] != 0 {
                return;
            }
            if last[..6] != p[..6]
                || when.saturating_duration_since(arrival) > SEGMENT
                || (a == 0) != (b == 0)
            {
                self.frames.clear();
            } else if a != 0 && p[5] != 0 {
                let delta = (b + 65535 - a) % 65535;
                if u128::from(delta) > SEGMENT.as_millis() {
                    self.frames.clear();
                } else {
                    let proposed = *previous + Duration::from_millis(delta.into());
                    // Fast correction towards earlier arrivals, slow drift
                    // correction towards late ones. Never extrapolate movement.
                    play = if proposed > when {
                        when.max(*previous)
                    } else {
                        proposed
                            + when
                                .duration_since(proposed)
                                .min(Duration::from_micros(100))
                    };
                }
            }
        }
        self.arrival = Some(when);
        self.frames.push_back((play, p));
        if self.frames.len() > 12 {
            self.frames.pop_front();
        }
    }
    fn sample(&mut self, now: Instant) -> Option<(Packet, bool)> {
        let (last, b) = self.frames.back()?;
        if now.saturating_duration_since(self.arrival?) > HOLD {
            return None;
        }
        let when = now.checked_sub(DELAY)?;
        if b[5] == 0 || b[4] == 0 || when >= *last {
            return Some((*b, false));
        }
        while self.frames.len() > 2 && self.frames[1].0 <= when {
            self.frames.pop_front();
        }
        let (a, p) = self.frames.front()?;
        if self.frames.len() < 2 || *a >= when {
            return Some((*p, false));
        }
        let (b, q) = &self.frames[1];
        let span = b.saturating_duration_since(*a).as_secs_f32();
        if span < 0.00001 {
            return Some((*q, false));
        }
        Some((
            blend(
                p,
                q,
                when.saturating_duration_since(*a).as_secs_f32() / span,
            ),
            true,
        ))
    }
}
pub fn pump(rx: Receiver<(Instant, Packet)>, dst: UdpSocket, root: &Path) -> io::Result<()> {
    // Keep filesystem writes off the 100 Hz output thread.
    thread::scope(|scope| {
        let (tx, updates) = std::sync::mpsc::sync_channel::<String>(1);
        scope.spawn(move || {
            let tmp = root.join("rates.tmp");
            for line in updates {
                if std::fs::write(&tmp, line).is_ok() {
                    let _ = std::fs::rename(&tmp, root.join("rates.txt"));
                }
            }
        });
        run(rx, dst, tx)
    })
}
fn run(
    rx: Receiver<(Instant, Packet)>,
    dst: UdpSocket,
    updates: std::sync::mpsc::SyncSender<String>,
) -> io::Result<()> {
    let mut q = Queue::default();
    let mut timer = Timer(false);
    let mut next = Instant::now();
    let mut mark = next;
    let (mut reads, mut mixed, mut skipped, mut valid) = (0u32, 0u32, 0u32, 0u32);
    let mut intervals = VecDeque::with_capacity(4);
    let mut direct = false;
    let mut last_flags = 0;
    let mut held_ticks = 0u64;
    let mut expirations = 0u64;
    let mut gap_ms = 0u128;
    loop {
        let now = Instant::now();
        if now < next {
            thread::sleep(next - now);
        }
        let mut done = false;
        loop {
            match rx.try_recv() {
                Ok((ts, packet)) => {
                    direct = packet[6] != 0 || packet[7] != 0;
                    if let Some(last) = q.arrival.filter(|_| last_flags != 0) {
                        gap_ms = gap_ms.max(ts.saturating_duration_since(last).as_millis());
                    }
                    q.push(ts, packet);
                    reads += 1;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    done = true;
                    break;
                }
            }
        }
        let now = Instant::now();
        let output = if done {
            None
        } else {
            q.sample(if now.saturating_duration_since(next) >= PERIOD {
                now
            } else {
                next.min(now)
            })
        };
        let flags = output.as_ref().map_or(0, |(p, _)| p[5]);
        if last_flags != 0 && output.is_none() && !done {
            expirations += 1;
        }
        if flags != 0
            && q.arrival
                .is_some_and(|t| now.saturating_duration_since(t) > SEGMENT)
        {
            held_ticks += 1;
        }
        if flags != 0 && !timer.0 {
            #[cfg(windows)]
            {
                timer = Timer(unsafe { timeBeginPeriod(1) == 0 })
            }
            #[cfg(not(windows))]
            {
                timer = Timer(true)
            }
        }
        if flags == 0 && timer.0 {
            timer = Timer(false)
        }
        if let Some((packet, lerped)) =
            output.filter(|(p, _)| p[5] != 0 || reads > 0 && last_flags != 0)
        {
            dst.send(&packet)?;
            mixed += lerped as u32;
            valid += (packet[5] != 0) as u32;
        } else if last_flags != 0 {
            let mut empty = [0u8; 1992];
            empty[..4].copy_from_slice(b"FC01");
            let _ = dst.send(&empty);
        }
        let changed = last_flags != flags;
        let was_empty = last_flags == 0;
        last_flags = flags;
        if done {
            break;
        }
        next += PERIOD;
        if next <= now {
            let missed = now.duration_since(next).as_nanos() / PERIOD.as_nanos() + 1;
            skipped += missed.min(u32::MAX as u128) as u32;
            next = now + PERIOD;
        }
        if changed && (flags == 0 || was_empty) {
            intervals.clear();
            mark = now;
            reads = 0;
            valid = 0;
            mixed = 0;
            skipped = 0;
        }
        if now.duration_since(mark) >= Duration::from_millis(250) || (changed && flags == 0) {
            let secs = now.duration_since(mark).as_secs_f32();
            if intervals.len() == 4 {
                intervals.pop_front();
            }
            intervals.push_back((secs, reads, valid, mixed, skipped));
            let (period, input, count, blended, misses) = intervals
                .iter()
                .fold((0f32, 0u32, 0u32, 0u32, 0u32), |a, b| {
                    (a.0 + b.0, a.1 + b.1, a.2 + b.2, a.3 + b.3, a.4 + b.4)
                });
            let rate = count as f32 / period.max(0.001);
            let status=format!("target_hz=100 input_hz={:.2} output_hz={rate:.2} valid_hz={rate:.2} interpolated={blended} held_ticks={held_ticks} expirations={expirations} max_gap_ms={gap_ms} missed={misses} hands={flags} buffer_ms={} direct={} pid={}\n",input as f32/period.max(0.001),DELAY.as_millis(),direct as u8,std::process::id());
            let _ = updates.try_send(status);
            mark = now;
            reads = 0;
            valid = 0;
            mixed = 0;
            skipped = 0;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn hand(v: f32) -> Packet {
        let mut p = [0u8; 1992];
        p[..6].copy_from_slice(b"FC01\x09\x03");
        for i in 0..62 {
            let k = 8 + 32 * i;
            put(&mut p, k, v);
            put(&mut p, k + 16, 1.);
        }
        p
    }
    #[test]
    fn coalesced_frames_preserve_capture_spacing_across_wrap() {
        let mut q = Queue::default();
        let start = Instant::now();
        for (at, stamp, value) in [(0, 65530u16, 0.), (20, 5, 0.5), (20, 15, 1.)] {
            let mut p = hand(value);
            p[6..8].copy_from_slice(&stamp.to_le_bytes());
            q.push(start + Duration::from_millis(at), p);
        }
        let y = q
            .sample(start + DELAY + Duration::from_millis(10))
            .unwrap()
            .0;
        assert!((f(&y, 8) - 0.5).abs() < 0.01);
        assert_eq!(
            f(&q.sample(start + Duration::from_millis(96)).unwrap().0, 8),
            1.
        );
        assert!(q.sample(start + Duration::from_millis(171)).is_none());
    }
    #[test]
    fn step_and_single_hand_are_not_blended_with_old_data() {
        let mut q = Queue::default();
        let t = Instant::now();
        q.push(t, hand(1.));
        let mut new = hand(0.2);
        new[5] = 1;
        q.push(t + PERIOD, new);
        assert_eq!(q.sample(t + PERIOD).unwrap(), (new, false));
    }
    #[test]
    fn jittered_linear_motion() {
        let t = Instant::now();
        let mut q = Queue::default();
        let mut next = 0;
        let mut worst = 0f32;
        let mut repeated = 0;
        let mut last = -1.;
        for ms in (0..1000).step_by(10) {
            while next + [0, 14, 3, 6, 0, 11, 1][next as usize / 10 % 7] <= ms {
                let at = next + [0, 14, 3, 6, 0, 11, 1][next as usize / 10 % 7];
                let mut frame = hand(next as f32 / 1000.);
                frame[6..8].copy_from_slice(&((next + 1) as u16).to_le_bytes());
                q.push(t + Duration::from_millis(at), frame);
                next += 10;
            }
            let sample = q.sample(t + Duration::from_millis(ms)).unwrap().0;
            let actual = f(&sample, 8);
            if ms >= 40 {
                assert!(actual >= last);
                if actual == last {
                    repeated += 1;
                }
                worst = worst.max((actual - (ms as f32 - 18.) / 1000.).abs());
            }
            last = actual;
        }
        assert!(
            worst < 0.009 && repeated == 0,
            "worst={worst}, repeated={repeated}"
        );
    }
    #[test]
    fn opposite_signs() {
        let a = hand(0.);
        let mut b = hand(1.);
        put(&mut b, 24, -1.);
        let c = blend(&a, &b, 0.5);
        assert_eq!(f(&c, 8), 0.5);
        assert_eq!(f(&c, 24), 1.);
    }
    #[test]
    fn rotation() {
        let a = hand(0.);
        let mut b = hand(1.);
        put(&mut b, 24, 0.);
        put(&mut b, 28, 1.);
        let c = blend(&a, &b, 0.5);
        assert!((f(&c, 24) - 0.70710677).abs() < 0.0001);
        assert_eq!(f(&c, 24), f(&c, 28));
    }
    #[test]
    fn gap_and_disconnect() {
        let mut q = Queue::default();
        let s = Instant::now();
        let t = |ms| s + Duration::from_millis(ms);
        q.push(s, hand(0.));
        q.push(t(20), hand(1.));
        let (v, m) = q.sample(t(28)).unwrap();
        assert!(m);
        assert!((f(&v, 8) - 0.5).abs() < 0.00001);
        assert_eq!(q.sample(t(97)).unwrap(), (hand(1.), false));
        q.push(t(100), hand(1.));
        let mut stop = hand(0.);
        stop[5] = 0;
        q.push(t(101), stop);
        assert_eq!(q.sample(t(102)).unwrap().0[5], 0);
    }
    #[test]
    fn brief_gaps_hold_without_blending_or_extending_duplicates() {
        let mut q = Queue::default();
        let start = Instant::now();
        let t = |ms| start + Duration::from_millis(ms);
        let mut first = hand(0.8);
        first[6] = 7;
        q.push(start, first);
        for ms in [76, 90, 120, 150] {
            q.push(t(ms), first);
            assert_eq!(q.sample(t(ms)).unwrap(), (first, false));
        }
        assert!(q.sample(t(151)).is_none());
        let mut new = hand(0.2);
        new[6] = 8;
        q.push(t(155), new);
        assert_eq!(q.sample(t(155)).unwrap(), (new, false));
        new[5] = 0;
        q.push(t(156), new);
        assert_eq!(q.sample(t(156)).unwrap().0[5], 0);
    }
    #[test]
    fn resample_60_to_100() {
        let mut q = Queue::default();
        let t = Instant::now();
        let mut next = 0;
        let mut samples = 0;
        let mut mixed = 0;
        for ms in (0..1000).step_by(10) {
            while next * 1000 <= ms * 60 {
                q.push(
                    t + Duration::from_micros(next * 1_000_000 / 60),
                    hand(next as f32 / 60.),
                );
                next += 1
            }
            if let Some((_, m)) = q.sample(t + Duration::from_millis(ms)) {
                samples += 1;
                mixed += usize::from(m)
            }
        }
        assert_eq!(samples, 100);
        assert!(mixed > 50);
    }
}
