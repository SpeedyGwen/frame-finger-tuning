//! Extract curl from Valve's incoming parent-space bones before any remapping.
use crate::filter::Hand;

// Ignore the former global Native fingers override, retaining the user's
// group, hybrid and thumb settings in the low four bits.
pub fn effective(mode: u32) -> u32 {
    mode & 15
}

// A quiet electrode can be reporting a valid constant, including zero.
// Use the runtime's joint estimate only where a mapped finger has no
// capacitive sample. Never mix estimates into the calibration source.
pub fn fill_missing(
    target: &mut [Option<f32>; 5],
    mode: u32,
    estimate: impl FnOnce() -> [Option<f32>; 4],
) -> u32 {
    let mode = effective(mode);
    let mut mask = 0;
    for i in 0..4 {
        let enabled = if i < 2 { mode & 3 != 0 } else { mode & 4 != 0 };
        if enabled && target[i + 1].is_none() {
            mask |= 1 << i;
        }
    }
    if mask != 0 {
        let values = estimate();
        for i in 0..4 {
            if mask & (1 << i) != 0 {
                target[i + 1] = values[i];
            }
        }
    }
    mask
}

fn dot(a: [f32; 4], b: [f32; 4]) -> f32 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Invert the normalized quaternion blend by projecting onto the open/fist
/// plane. Treat q and -q identically. Weight joints by their useful excursion
/// so a nearly motionless joint cannot amplify jitter.
pub fn curls(input: &Hand, open: &Hand, fist: &Hand) -> [Option<f32>; 4] {
    std::array::from_fn(|finger| {
        let base = 7 + finger * 5;
        let (mut sum, mut weights) = (0., 0.);
        for i in base..base + 3 {
            let (a, b, q) = (open[i].q, fist[i].q, input[i].q);
            let aa = dot(a, a);
            let bb = dot(b, b);
            let ab = dot(a, b);
            let weight = aa * bb - ab * ab;
            if weight < 0.002 {
                continue;
            }
            let qa = dot(q, a);
            let qb = dot(q, b);
            let x = bb * qa - ab * qb;
            let y = (aa * qb - ab * qa) * ab.signum();
            if (x + y).abs() < weight * 0.25 {
                continue;
            }
            sum += weight * (y / (x + y)).clamp(0., 1.);
            weights += weight;
        }
        if weights > 0. {
            Some(sum / weights)
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{filter::Bone, poses};
    #[test]
    fn auto_is_per_finger_and_never_replaces_a_valid_zero_or_thumb() {
        let mut v = [Some(0.3), Some(0.), None, Some(0.6), None];
        assert_eq!(
            fill_missing(&mut v, 13, || [Some(1.), Some(0.7), Some(1.), Some(0.4)]),
            10
        );
        assert_eq!(v, [Some(0.3), Some(0.), Some(0.7), Some(0.6), Some(0.4)]);
        assert_eq!(fill_missing(&mut v, 13, || panic!()), 0);
        let mut missing = [None; 5];
        assert_eq!(fill_missing(&mut missing, 8, || panic!()), 0);
        assert_eq!(
            fill_missing(&mut missing, 1, || [Some(0.4), None, Some(0.8), Some(0.9)]),
            3
        );
        assert_eq!(missing, [None, Some(0.4), None, None, None]);
        for mode in [0, 1, 2, 4, 5, 6, 8, 9, 10, 12, 13, 14] {
            assert_eq!(effective(mode | 16), mode);
        }
    }
    #[test]
    fn round_trip_sign_flip_and_independent_joints() {
        let open = [Bone {
            pos: [0., 0., 0., 1.],
            q: [1., 0., 0., 0.],
        }; 31];
        let mut fist = open;
        for i in 0..4 {
            for j in 0..3 {
                let (s, c) = (0.35 + 0.23 * j as f32).sin_cos();
                fist[7 + i * 5 + j].q = [c, 0., 0., s];
            }
        }
        for n in 0..=100 {
            let x = n as f32 / 100.;
            let mut raw = open;
            let expected = [x, 1. - x, 0.25, 0.75];
            poses::pose(
                &mut raw,
                &open,
                &fist,
                [None, Some(x), Some(1. - x), Some(0.25), Some(0.75)],
            );
            raw[8].q = raw[8].q.map(|v| -v);
            raw[2].q = [0., 0., 0., 1.];
            for (actual, want) in curls(&raw, &open, &fist).into_iter().zip(expected) {
                assert!((actual.unwrap() - want).abs() < 0.00001);
            }
        }
        assert_eq!(curls(&open, &open, &open), [None; 4]);
    }
}
