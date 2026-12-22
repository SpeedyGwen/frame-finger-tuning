//! Three-zone capacitive thumb estimator. Both wrists use +Y towards the thumb and +Z towards the fingertips.
// Reflecting a skeleton across wrist X leaves a rotation about that axis unchanged.
use super::filter::Hand;
use std::sync::atomic::{
    AtomicU32,
    Ordering::{AcqRel, Acquire, Release},
};
// Last valid X per hand. Never hold flexion, pitch or a whole packet.
static LAST_X: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
pub fn clear(side: usize) {
    LAST_X[side].store(0, Release);
}
static CENTRES: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
pub fn parse(s: &str) -> Option<[[i32; 4]; 2]> {
    let mut parts = s.split_whitespace();
    let legacy = match parts.next()? {
        "FRAME_THUMB_SPACE_1" => true,
        "FRAME_THUMB_SPACE_2" => false,
        _ => return None,
    };
    let mut cfg = [[0; 4]; 2];
    for row in &mut cfg {
        for v in row.iter_mut() {
            *v = parts.next()?.parse().ok()?;
        }
        if legacy && row[2] == -10 {
            row[2] = -2;
        }
        if !(0..=1).contains(&row[0]) || row[1..].iter().any(|x| !(-25..=25).contains(x)) {
            return None;
        }
    }
    if parts.next().is_some() {
        None
    } else {
        Some(cfg)
    }
}
pub fn update(settings: Option<&str>) {
    let rows = settings.and_then(parse).unwrap_or([[1, -16, -2, 25]; 2]);
    for (i, r) in rows.iter().enumerate() {
        let v = u32::from_le_bytes([r[0] as u8, r[1] as u8, r[2] as u8, r[3] as u8]);
        if CENTRES[i].swap(v, AcqRel) != v {
            clear(i);
        }
    }
}
pub fn zones(a: &[Option<f32>]) -> [f32; 3] {
    [
        a[4].unwrap_or(0.),
        a[5].unwrap_or(0.),
        a[6..=10].iter().flatten().copied().fold(0., f32::max),
    ]
}

fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// The near (Steam) pad folds the distal phalanx. The far (View/Menu)
// pad opens it. Below the noise floor use the original three-zone curl.
pub fn distal(base: Option<f32>, keys: [Option<f32>; 2]) -> Option<f32> {
    let [near, far] = keys.map(|x| x.unwrap_or(0.));
    let strength = smoothstep(0.16, 0.88, near.max(far));
    if strength == 0. {
        return base;
    }
    let n = (near - 0.10).max(0.).powi(2);
    let f = (far - 0.10).max(0.).powi(2);
    let base = base.unwrap_or(0.);
    Some((base + strength * (n / (n + f) - base)).clamp(0., 1.))
}

// Independent sensor ratio in [0,1]. In signed spread units this is
// (bumper - trigger) / (bumper + trigger). Both released is neutral.
// An unavailable bumper channel means that the device cannot drive spread.
pub fn index_spread(trigger: Option<f32>, bumper: Option<f32>) -> Option<f32> {
    let b = bumper?;
    let t = trigger.unwrap_or(0.);
    let total = b + t;
    Some(if total == 0. { 0.5 } else { b / total })
}

type V = [f32; 3];
type Q = [f32; 4];
fn add(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn mul(q: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [w, x, y, z] = q;
    let [a, i, j, k] = b;
    [
        w * a - x * i - y * j - z * k,
        w * i + x * a + y * k - z * j,
        w * j + y * a + z * i - x * k,
        w * k + z * a + x * j - y * i,
    ]
}
fn inv(q: [f32; 4]) -> [f32; 4] {
    [q[0], -q[1], -q[2], -q[3]]
}
fn rotate(q: [f32; 4], p: [f32; 3]) -> [f32; 3] {
    let v = mul(mul(q, [0., p[0], p[1], p[2]]), inv(q));
    [v[1], v[2], v[3]]
}

// x/y are fingertip offsets in millimetres in a local virtual contact patch;
// contact is the calibrated proximity used directly for curl. No absolute distance is observed.
#[derive(Clone, Copy, Default, Debug)]
pub struct Point {
    pub lateral: f32,
    pub forward: f32,
    pub contact: f32,
}
fn estimate(signal: V, contact: f32, centres: [i8; 3]) -> Point {
    // Subtract weak neighbour coupling relative to the strongest pad. The 18%
    // margin only affects spatial weights. It is never a deadzone for flexion.
    let noise = 0.018 + 0.18 * signal.into_iter().fold(0f32, f32::max);
    let mut w = signal.map(|v| {
        let x = (v - noise).max(0.);
        x * x
    });
    let sum = w.iter().sum::<f32>();
    if sum < 1e-6 || contact < 0.001 {
        return Point::default();
    }
    for x in &mut w {
        *x /= sum;
    }

    // Three non-collinear pad centres. The stick is raised and the rest nearer the wrist.
    Point {
        lateral: dot(w, centres.map(|n| n as f32)),
        forward: dot(w, [-8., 6., 1.]) * (contact / 0.30).min(1.),
        contact,
    }
}
pub fn location(side: usize, signal: V, contact: f32, record: bool) -> Option<Point> {
    let a = CENTRES[side].load(Acquire).to_le_bytes();
    if a[0] != 1 {
        return None;
    }
    let mut p = estimate(signal, contact, [a[1] as i8, a[2] as i8, a[3] as i8]);
    if p.contact > 0. {
        if record {
            LAST_X[side].store(p.lateral.to_bits(), Release);
        }
    } else {
        p.lateral = f32::from_bits(LAST_X[side].load(Acquire));
    }
    Some(p)
}
fn pos(h: &Hand, i: usize) -> V {
    std::array::from_fn(|j| h[i].pos[j])
}
fn relative(h: &Hand) -> (V, V, Q) {
    let q = h[2].q;
    let q3 = mul(q, h[3].q);
    let q4 = mul(q3, h[4].q);
    let joint = add(rotate(q, pos(h, 3)), rotate(q3, pos(h, 4)));
    (add(joint, rotate(q4, pos(h, 5))), joint, q4)
}
#[cfg(test)]
pub fn tip(h: &Hand) -> V {
    add(pos(h, 2), relative(h).0)
}
// Sideways displacement must rotate about the thumb metacarpal's LOCAL Y.
// The left and right reference frames already mirror the bone translations.
// A world-space displacement along wrist Y mostly produces local Z (curl).
fn pad_delta(point: Point) -> Q {
    // Virtual pad travel in mm. Reference lever arms give about 18 and 25
    // degrees of spread at the default outer centres. Forward travel is smaller.
    let spread = (-point.lateral).atan2(48.).clamp(-0.43633232, 0.43633232);
    let pitch = (point.forward).atan2(95.).clamp(-0.10, 0.10);
    let (sy, cy) = (spread * 0.5).sin_cos();
    let (sz, cz) = (pitch * 0.5).sin_cos();
    mul([cy, 0., sy, 0.], [cz, 0., 0., sz])
}
pub fn apply(h: &mut Hand, point: Point) {
    if !point.lateral.is_finite() || !point.forward.is_finite() {
        return;
    }
    let (_, old_joint, old_q) = relative(h);
    // Preserve calibrated flexion at both downstream thumb joints.
    h[2].q = mul(h[2].q, pad_delta(point));
    let (_, joint, q) = relative(h);
    let delta = mul(mul(h[1].q, mul(q, inv(old_q))), inv(h[1].q));
    let shift = rotate(h[1].q, sub(joint, old_joint));
    for i in 0..3 {
        h[26].pos[i] += shift[i]
    }
    h[26].q = mul(delta, h[26].q);
}
// Auxiliary bones use root space. Apply exactly the same rotation about
// the affected joint to keep auxiliary poses consistent on both hands.
fn joint(h: &mut Hand, chain: std::ops::RangeInclusive<usize>, aux: usize, rotation: Q) {
    let end = *chain.end();
    let mut pivot = pos(h, 1);
    let mut q = h[1].q;
    for i in chain {
        pivot = add(pivot, rotate(q, pos(h, i)));
        if i != end {
            q = mul(q, h[i].q);
        }
    }
    let old = mul(q, h[end].q);
    let mut delta = mul(mul(q, rotation), inv(old));
    let length = delta.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !length.is_finite() || length < 0.9 {
        return;
    }
    delta = delta.map(|v| v / length);
    h[end].q = rotation;
    let p = add(pivot, rotate(delta, sub(pos(h, aux), pivot)));
    h[aux].pos[..3].copy_from_slice(&p);
    h[aux].q = mul(delta, h[aux].q);
}
// The shoulder/trigger ratio sets direction independently. Scale the
// displacement from neutral once, after filtering. Keep a light grip
// nearly unconstrained and leave a small range at a tight fist.
pub fn grip_gain(fingers: &[Option<f32>; 5]) -> f32 {
    let g = (fingers[1..].iter().flatten().sum::<f32>() * 0.25).clamp(0., 1.);
    1. - 0.87 * g * g * g * (0.65 + 0.35 * g)
}
pub fn scaled_spread(ratio: f32, strength: u32, fingers: &[Option<f32>; 5]) -> f32 {
    0.5 + (ratio - 0.5) * grip_gain(fingers) * (strength.min(100) as f32 / 100.)
}
// Positive MCP Y moves toward the thumb on both hands.
const FAN: [f32; 5] = [-16., 22., 4., -10., -24.];
fn fan(h: &mut Hand, enabled: [bool; 5], amount: f32) {
    if amount.abs() < 0.0001 {
        return;
    }
    let amount = if amount < 0. { amount * 0.52 } else { amount };
    for (digit, angle) in FAN.iter().enumerate() {
        if !enabled[digit] {
            continue;
        }
        // The common grip envelope has already been applied.
        let (sn, cs) = (angle.to_radians() * amount * 0.5).sin_cos();
        if digit == 0 {
            let q = mul([cs, sn, 0., 0.], h[2].q);
            joint(h, 2..=2, 26, q);
        } else {
            let i = 2 + 5 * digit;
            // Use the flexed local axis: pre-rotation can reverse the
            // lateral direction when the fingertip curls back to the palm.
            let q = mul(h[i].q, [cs, 0., sn, 0.]);
            joint(h, i - 1..=i, 26 + digit, q);
        }
    }
}
// Keep PR #9's persisted 0/1 meanings. Four excludes the thumb root
// while still allowing the independently controlled thumb tip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpreadMode {
    All,
    Index,
    Four,
}
impl SpreadMode {
    pub fn decode(n: u32) -> Self {
        match n {
            1 => Self::Index,
            2 => Self::Four,
            _ => Self::All,
        }
    }
}
pub fn articulate(
    h: &mut Hand,
    open: &Hand,
    fist: &Hand,
    curl: [Option<f32>; 5],
    extra: [Option<f32>; 2],
    spread_mode: SpreadMode,
) {
    if let Some(ip) = extra[0] {
        if curl[0] != Some(ip) {
            let q = crate::filter::blend(open[4], fist[4], ip).q;
            joint(h, 2..=4, 26, q);
        }
    }
    if let Some(x) = extra[1] {
        let mut enabled = curl.map(|v| v.is_some());
        match spread_mode {
            SpreadMode::All => (),
            SpreadMode::Four => enabled[0] = false,
            SpreadMode::Index => enabled = [false, enabled[1], false, false, false],
        }
        fan(h, enabled, (2. * x - 1.).clamp(-1., 1.));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn joint_endpoints_and_neutral() {
        assert_eq!(distal(Some(0.42), [None, None]), Some(0.42));
        assert_eq!(distal(Some(0.42), [Some(0.1), Some(0.05)]), Some(0.42));
        assert_eq!(distal(Some(0.42), [Some(1.), None]), Some(1.));
        assert_eq!(distal(Some(0.42), [None, Some(1.)]), Some(0.));
        assert_eq!(distal(Some(0.42), [Some(1.), Some(1.)]), Some(0.5));
        assert_eq!(index_spread(Some(1.), None), None);
        assert_eq!(index_spread(Some(0.), Some(0.)), Some(0.5));
        assert_eq!(index_spread(Some(1.), Some(0.)), Some(0.));
        assert_eq!(index_spread(Some(1.), Some(1.)), Some(0.5));
        let mut last = 0.;
        for n in 0..=1000 {
            let x = n as f32 / 1000.;
            let v = index_spread(Some(1. - x), Some(x)).unwrap();
            assert!(v >= last - 1e-6 && v - last < 0.006);
            last = v;
        }
        assert_eq!(last, 1.);
    }
    #[test]
    fn spread_depends_only_on_ratio() {
        for i in 0..=100 {
            let ratio = i as f32 / 100.;
            for total in [0.001, 0.02, 0.12, 0.6, 1.] {
                let y = index_spread(Some((1. - ratio) * total), Some(ratio * total)).unwrap();
                assert!((y - ratio).abs() < 1e-6);
            }
        }
    }
    #[test]
    fn grip_response_is_monotonic_and_symmetric() {
        let mut last = 1.;
        for n in 0..=1000 {
            let g = n as f32 / 1000.;
            let mut v = [Some(g); 5];
            let gain = grip_gain(&v);
            assert!(gain <= last + 1e-6 && last - gain < 0.0031);
            last = gain;
            v[0] = Some(1. - g);
            assert_eq!(grip_gain(&v), gain);
            assert_eq!(scaled_spread(1., 0, &v), 0.5);
            assert_eq!(scaled_spread(0.5, 100, &v), 0.5);
            assert!((scaled_spread(1., 80, &v) + scaled_spread(0., 80, &v) - 1.).abs() < 1e-6);
        }
        assert!((last - 0.13).abs() < 1e-6);
        assert!((grip_gain(&[Some(0.5); 5]) - 0.91).abs() < 0.002);
        assert!(grip_gain(&[None, Some(1.), Some(0.), Some(0.), Some(0.)]) > 0.98);
    }
    #[test]
    fn bent_roots_preserve_same_relative_range() {
        use crate::filter::{angle, Bone};
        let mut hand = [Bone {
            pos: [0., 0., 0., 1.],
            q: [1., 0., 0., 0.],
        }; 31];
        for x in 0..=10 {
            let (s, c) = (x as f32 * 0.075).sin_cos();
            for i in [2, 7, 12, 17, 22] {
                hand[i].q = [c, 0., 0., s];
            }
            for (v, gain) in [(0., -0.52f32), (0.25, -0.26), (0.75, 0.5), (1., 1.)] {
                let mut h = hand;
                articulate(
                    &mut h,
                    &hand,
                    &hand,
                    [Some(x as f32 / 10.); 5],
                    [None, Some(v)],
                    SpreadMode::All,
                );
                for j in 0..5 {
                    let i = 2 + j * 5;
                    assert!((angle(h[i], hand[i]) - (gain * FAN[j]).abs()).abs() < 0.005);
                }
            }
        }
    }
    #[test]
    fn index_spread_isolated_from_thumb_ip() {
        use crate::filter::Bone;
        for side in [-1., 1.] {
            let open = [Bone {
                pos: [0.02 * side, 0., 0., 1.],
                q: [1., 0., 0., 0.],
            }; 31];
            let mut fist = open;
            fist[4].q = [0.8, 0., 0., 0.6 * side];
            for index in [None, Some(0.5)] {
                let mut curl = [Some(0.); 5];
                curl[1] = index;
                for ip in [0., 0.3, 1.] {
                    let mut baseline = open;
                    articulate(
                        &mut baseline,
                        &open,
                        &fist,
                        curl,
                        [Some(ip), None],
                        SpreadMode::Index,
                    );
                    assert_eq!(baseline[26] != open[26], ip != 0.);
                    for strength in [0., 50., 100.] {
                        for raw in [0., 0.5, 1.] {
                            let spread = 0.5 + (raw - 0.5) * strength / 100.;
                            let mut hand = open;
                            articulate(
                                &mut hand,
                                &open,
                                &fist,
                                curl,
                                [Some(ip), Some(spread)],
                                SpreadMode::Index,
                            );
                            let bits = |b: Bone| (b.pos.map(f32::to_bits), b.q.map(f32::to_bits));
                            let moves = index.is_some() && spread != 0.5;
                            for i in 0..31 {
                                assert_eq!(
                                    bits(hand[i]) != bits(baseline[i]),
                                    moves && matches!(i, 7 | 27),
                                    "bone {i}"
                                );
                            }
                            assert_eq!(hand[7].pos, baseline[7].pos);
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn fan_only_rotates_roots_ip_and_aux() {
        use crate::filter::{angle, valid, Bone};
        let open = [Bone {
            pos: [0.02, 0., 0., 1.],
            q: [1., 0., 0., 0.],
        }; 31];
        let mut fist = open;
        fist[4].q = [0.70710677, 0., 0., 0.70710677];
        let mut h = open;
        articulate(
            &mut h,
            &open,
            &fist,
            [Some(0.); 5],
            [Some(1.), Some(1.)],
            SpreadMode::All,
        );
        assert!(valid(&h));
        assert_eq!(h[4].q, fist[4].q);
        assert!((angle(h[7], open[7]) - FAN[1]).abs() < 0.005);
        for i in 0..31 {
            if ![2, 4, 7, 12, 17, 22, 26, 27, 28, 29, 30].contains(&i) {
                assert_eq!(h[i], open[i]);
            }
        }
        assert_eq!(h[7].pos, open[7].pos);
        assert_ne!(h[26].q, open[26].q);
        assert_ne!(h[27].q, open[27].q);
        for (digit, angle_deg) in FAN.iter().enumerate() {
            let index = 2 + digit * 5;
            assert!((angle(h[index], open[index]) - angle_deg.abs()).abs() < 0.01);
            assert_eq!(open[index].pos, h[index].pos);
        }
        let mut four = open;
        articulate(
            &mut four,
            &open,
            &fist,
            [Some(0.); 5],
            [Some(1.), Some(1.)],
            SpreadMode::Four,
        );
        assert_eq!(four[2], open[2]);
        assert_eq!(four[4], fist[4]);
        for i in [7, 12, 17, 22, 27, 28, 29, 30] {
            assert_eq!(four[i], h[i]);
        }
        assert_eq!(SpreadMode::decode(0), SpreadMode::All);
        assert_eq!(SpreadMode::decode(1), SpreadMode::Index);
        assert_eq!(SpreadMode::decode(2), SpreadMode::Four);
        assert_eq!(SpreadMode::decode(3), SpreadMode::All);
        let mut disabled = open;
        fan(&mut disabled, [true; 5], 0.);
        assert_eq!(disabled, open);
        fan(&mut disabled, [false, true, false, false, false], 0.5);
        for i in 0..31 {
            if i != 7 && i != 27 {
                assert_eq!(disabled[i], open[i])
            }
        }
        let mut together = open;
        fan(&mut together, [true; 5], -1.);
        assert!(together[7].q[2] < 0. && together[22].q[2] > 0.);
        assert!(h[7].q[2] > 0. && h[22].q[2] < 0.);
        let mut closed = open;
        articulate(
            &mut closed,
            &open,
            &fist,
            [Some(1.); 5],
            [None, Some(1.)],
            SpreadMode::All,
        );
        for digit in 0..5 {
            let i = 2 + digit * 5;
            assert_eq!(closed[i].q, h[i].q);
        }
        for i in 0..=100 {
            let mut test = open;
            fan(&mut test, [true; 5], i as f32 / 100.);
            assert!(valid(&test));
            assert!((angle(test[7], open[7]) - FAN[1] * i as f32 / 100.).abs() < 0.03)
        }
    }
    #[test]
    fn light_touch_retains_spatial_response() {
        for j in 0..3 {
            for n in [50, 100, 149, 150, 151, 300, 1000] {
                let x = n as f32 / 1000.;
                let mut signal = [0.; 3];
                signal[j] = x;
                let p = estimate(signal, x, [-16, -2, 25]);
                assert_eq!(p.lateral, [-16., -2., 25.][j]);
                assert_eq!(p.contact, x);
                assert!((p.forward - [-8., 6., 1.][j] * (x / 0.30).min(1.)).abs() < 1e-6);
            }
        }
    }
    #[test]
    fn lift_holds_only_x_until_next_pad_or_reset() {
        update(None);
        assert_eq!(location(0, [0.; 3], 0., true).unwrap().lateral, 0.);
        for (side, s, x) in [(0, [0., 0., 1.], 25.), (1, [1., 0., 0.], -16.)] {
            for n in (0..=100).rev() {
                let c = n as f32 / 100.;
                let p = location(side, s.map(|v| v * c), c, true).unwrap();
                assert_eq!(p.lateral, x);
            }
        }
        for _ in 0..400 {
            let p = location(0, [0.; 3], 0., true).unwrap();
            assert_eq!([p.lateral, p.forward, p.contact], [25., 0., 0.]);
        }
        assert_eq!(
            location(0, [0., 0.08, 0.], 0.08, true).unwrap().lateral,
            -2.
        );
        assert_eq!(location(1, [0.; 3], 0., false).unwrap().lateral, -16.);
        clear(1);
        assert_eq!(location(1, [0.; 3], 0., true).unwrap().lateral, 0.);
        update(Some("FRAME_THUMB_SPACE_1 0 -16 -10 25 1 -16 -10 25"));
        assert!(location(0, [0.; 3], 0., true).is_none());
        update(None);
        assert_eq!(location(0, [0.; 3], 0., true).unwrap().lateral, 0.);
    }
    #[test]
    fn triangle() {
        let d = [-16, -2, 25];
        let a = estimate([1., 0., 0.], 1., d);
        let b = estimate([0., 1., 0.], 1., d);
        let c = estimate([0., 0., 1.], 1., d);
        assert!(a.lateral < -15.99 && (b.lateral + 2.).abs() < 1e-4 && c.lateral > 24.99);
        assert!(a.forward < c.forward && c.forward < b.forward);
        let mid = estimate([0.8, 0.8, 0.], 0.7, d);
        assert!((mid.lateral + 9.).abs() < 0.01);
        let mut prev = -16.;
        for i in 0..=100 {
            let t = i as f32 / 100.;
            let p = estimate([1. - t, t, 0.], 1., d);
            assert!(p.lateral >= prev - 0.001 && (p.lateral - prev).abs() < 1.);
            prev = p.lateral;
        }
        assert_eq!(estimate([0., 0., 0.], 0., d).lateral, 0.);
    }
    #[test]
    fn neighbour_and_gap() {
        let d = [-16, -2, 25];
        let p = estimate([0.172, 1., 0.], 1., d);
        assert!((p.lateral + 2.).abs() < 0.01);
    }
    #[test]
    fn settings() {
        assert_eq!(
            parse("FRAME_THUMB_SPACE_1 1 -16 -10 25 0 -12 4 17"),
            Some([[1, -16, -2, 25], [0, -12, 4, 17]])
        );
        assert_eq!(
            parse("FRAME_THUMB_SPACE_2 1 -16 -10 25 1 -16 -2 25").unwrap()[0][2],
            -10
        );
        assert!(parse("FRAME_THUMB_SPACE_1 1 -15 0 15 0 12 23 -5").is_some());
        assert!(parse("FRAME_THUMB_SPACE_1 1 26 0 5 1 0 0 25").is_none());
    }
    #[test]
    fn sideways_local_y_preserves_curl() {
        use super::super::filter::{valid, Bone};
        let mut hands = [[Bone {
            pos: [0., 0., 0., 1.],
            q: [1., 0., 0., 0.],
        }; 31]; 2];
        // Synthetic mirrored parent frames. Right thumb's local X points backward.
        hands[1][2].q = [0., -1., 0., 0.];
        for (side, h) in hands.iter_mut().enumerate() {
            for b in &mut h[3..6] {
                b.pos[0] = if side == 0 { 0.03 } else { -0.03 };
            }
            h[3].q = [0.9659258, 0., 0., 0.25881904];
        }
        for x in [-16., -2., 25.] {
            let mut tips = [[0.; 3]; 2];
            for (side, base) in hands.iter().enumerate() {
                let mut h = *base;
                apply(
                    &mut h,
                    Point {
                        contact: 0.8,
                        lateral: x,
                        forward: 0.,
                    },
                );
                assert!(valid(&h));
                let delta = mul(inv(base[2].q), h[2].q);
                assert!(delta[1].abs() < 1e-6 && delta[3].abs() < 1e-6);
                assert!(
                    (2. * delta[2].atan2(delta[0])
                        - (-x)
                            .atan2(48.)
                            .clamp(-25f32.to_radians(), 25f32.to_radians()))
                    .abs()
                        < 1e-5
                );
                for j in 0..31 {
                    if j != 2 && j != 26 {
                        assert_eq!(h[j], base[j])
                    }
                }
                tips[side] = tip(&h);
            }
            assert!((tips[0][0] + tips[1][0]).abs() < 1e-6);
            assert!(
                (tips[0][1] - tips[1][1]).abs() < 1e-6 && (tips[0][2] - tips[1][2]).abs() < 1e-6
            );
        }
    }
    #[test]
    fn resting_to_button_spans_both_sides() {
        let a = pad_delta(estimate([1., 0., 0.], 1., [-16, -2, 25]));
        let b = pad_delta(estimate([0., 0., 1.], 1., [-16, -2, 25]));
        let d = mul(inv(a), b);
        assert!(d[2].abs() > 0.30 && d[3].abs() < 0.06);
    }
}
