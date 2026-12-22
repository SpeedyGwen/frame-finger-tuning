//! One Euro filtering in normalized finger space. One state per mapped
//! finger keeps the bone chain and its auxiliary transform in sync.
//! Reference: ShigemoriYuuya/roy-controller-finger-smoother (6a57896).
use crate::thumb::Point;

#[derive(Clone, Copy)]
struct Axis {
    input: f32,
    older: f32,
    direction: f32,
    velocity: f32,
    output: f32,
}

#[derive(Clone, Copy, Default)]
pub struct Tracking {
    curls: [Option<Axis>; 5],
    pad: [Option<Axis>; 2],
    joints: [Option<Axis>; 2],
}

fn alpha(dt: f32, hz: f32) -> f32 {
    let a = std::f32::consts::TAU * dt * hz;
    a / (1. + a)
}

fn sample(state: &mut Option<Axis>, x: f32, dt: f32, amount: f32) -> f32 {
    let Some(last) = *state else {
        *state = Some(Axis {
            input: x,
            older: x,
            direction: 0.,
            velocity: 0.,
            output: x,
        });
        return x;
    };
    // Limit only the first excursion outside the last two input samples.
    // The next sample of a real grip is free to follow the full movement.
    let original = x;
    let margin = 3. * dt / amount;
    let x = x.clamp(
        last.input.min(last.older) - margin,
        last.input.max(last.older) + margin,
    );
    let mut direction = last.direction.signum() * (last.direction.abs() - dt).max(0.);
    // A fixed input jump should not switch off smoothing. Smooth signed
    // velocity so rapid back-and-forth noise cancels instead of accumulating.
    let raw = ((x - last.input) / dt).clamp(-8., 8.);
    let velocity = last.velocity + alpha(dt, 3.) * (raw - last.velocity);
    let tau = 0.100 * amount * amount + 0.015 * amount;
    let base = 1. / (std::f32::consts::TAU * tau);
    let hz = base + (1.7 - 1.15 * amount) * velocity.abs();
    // Modify the One Euro time constant, rather than cascading another filter.
    // During a rapid release/grip, damp a small reversal. A sustained change
    // or an intentional large reversal immediately uses the normal cutoff.
    let error = x - last.output;
    let distance = error.abs();
    let mut response = 1. / (std::f32::consts::TAU * hz);
    {
        let limit = 0.12 + amount * 0.18;
        if distance > 0.10 && (direction * error >= 0. || distance >= limit) {
            direction = error.signum() * (0.06 + 0.20 * amount);
        }
        let endpoint = (x == 0. || x == 1.) && x == last.input;
        if !endpoint {
            if direction * error < 0. && distance < limit {
                response += 0.42 * amount * (direction.abs() / 0.05).min(1.);
            } else if distance > 0.10
                && ((last.output < 0.42 && x < 0.10) || (last.output > 0.58 && x > 0.90))
            {
                response = response.max(0.115 * amount);
            }
        }
    }
    let mut output = last.output + dt / (dt + response) * error;
    if (x - output).abs() < 0.00005 {
        output = x;
    }
    *state = Some(Axis {
        input: original,
        older: last.input,
        direction,
        velocity,
        output,
    });
    output
}

impl Tracking {
    // Filter the two inferred DOFs separately, once, at the same timestamp
    // and strength as the existing curl channels.
    pub fn joints(&mut self, v: &mut [Option<f32>; 2], dt: f32, percent: u32) {
        if percent == 0 || !(0.0..0.09).contains(&dt) {
            self.joints = [None; 2];
        }
        if percent == 0 {
            return;
        }
        for (state, value) in self.joints.iter_mut().zip(v) {
            if let Some(x) = value {
                *x = sample(state, *x, dt.max(0.0001), percent.min(100) as f32 * 0.01);
            } else {
                *state = None;
            }
        }
    }
    pub fn apply(
        &mut self,
        values: &mut [Option<f32>; 5],
        point: &mut Option<Point>,
        dt: f32,
        percent: u32,
    ) {
        if percent == 0 || !dt.is_finite() || !(0.0..0.09).contains(&dt) {
            *self = Self::default();
        }
        // Zero bypasses every temporal filter, including lateral thumb motion.
        if percent == 0 {
            return;
        }
        let amount = percent.min(100) as f32 * 0.01;
        let dt = dt.max(0.0001);
        for (state, v) in self.curls.iter_mut().zip(values.iter_mut()) {
            if let Some(x) = v {
                *x = sample(state, *x, dt, amount);
            } else {
                *state = None;
            }
        }
        if let Some(p) = point {
            // Use the same 0..1 domain as curl. Do not treat the pad centre
            // as an endpoint. On lift hold the last submitted lateral position.
            if p.contact > 0. || self.pad[0].is_none() {
                p.lateral =
                    sample(&mut self.pad[0], (p.lateral + 25.) / 50., dt, amount) * 50. - 25.;
            } else if let Some(last) = self.pad[0] {
                p.lateral = last.output * 50. - 25.;
                self.pad[0] = Some(Axis {
                    input: last.output,
                    older: last.output,
                    velocity: 0.,
                    direction: 0.,
                    ..last
                });
            }
            p.forward = sample(&mut self.pad[1], (p.forward + 8.) / 16., dt, amount) * 16. - 8.;
        } else {
            self.pad = [None; 2];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn update(track: &mut Tracking, percent: u32, dt: f32, x: f32) -> f32 {
        let mut values = [Some(x); 5];
        track.apply(&mut values, &mut None, dt, percent);
        let v = values[0].unwrap();
        assert!(values.iter().all(|f| *f == Some(v)) && (0.0..=1.).contains(&v));
        v
    }
    #[test]
    fn release_rebound_and_regrip_all_fingers() {
        let mut state = Tracking::default();
        for _ in 0..10 {
            update(&mut state, 40, 0.01, 0.85);
        }
        let mut low = 1f32;
        let mut rebound = 0f32;
        for value in [
            0.67, 0.53, 0.48, 0.41, 0.39, 0.35, 0.30, 0.15, 0.01, 0., 0.11, 0.19, 0.22, 0.24, 0.26,
            0.26, 0.25, 0.21, 0.16, 0.1, 0.04, 0.,
        ] {
            let y = update(&mut state, 40, 0.01, value);
            low = low.min(y);
            rebound = rebound.max(y - low);
        }
        assert!(rebound < 0.06, "{rebound}");
        for _ in 0..20 {
            update(&mut state, 40, 0.01, 0.);
        }
        for _ in 0..6 {
            update(&mut state, 40, 0.01, 1.);
        }
        assert!(update(&mut state, 40, 0.01, 1.) > 0.9);
    }
    #[test]
    fn joint_filters_reset_and_bypass() {
        let mut state = Tracking::default();
        let mut x = [Some(0.); 2];
        state.joints(&mut x, 0.01, 50);
        x = [Some(1.); 2];
        state.joints(&mut x, 0.01, 50);
        assert!(x[0].unwrap() < 0.5);
        x = [Some(1.), None];
        state.joints(&mut x, 0.01, 0);
        assert_eq!(x, [Some(1.), None]);
        x = [Some(0.2), Some(0.8)];
        state.joints(&mut x, 0.01, 50);
        assert_eq!(x, [Some(0.2), Some(0.8)]);
    }
    #[test]
    fn automatic_input_change_keeps_thumb_and_smooths_return_to_caps() {
        let mut tr = Tracking::default();
        let mut v = [Some(0.4), None, Some(0.), None, None];
        crate::native::fill_missing(&mut v, 1, || [Some(1.); 4]);
        tr.apply(&mut v, &mut None, 0.01, 70);
        assert_eq!(v[1], Some(1.));
        v[1] = Some(0.);
        crate::native::fill_missing(&mut v, 1, || panic!());
        tr.apply(&mut v, &mut None, 0.01, 70);
        assert!(v[1].unwrap() > 0. && v[1].unwrap() < 1.);
        assert_eq!(v[0], Some(0.4));
        assert_eq!(v[2], Some(0.));
    }
    #[test]
    fn zero_is_an_exact_bypass_even_after_full_smoothing() {
        let mut track = Tracking::default();
        update(&mut track, 100, 0.01, 0.);
        assert!(update(&mut track, 100, 0.01, 1.) < 0.5);
        let raw = [Some(0.03), Some(0.12), Some(1.), None, Some(0.)];
        let mut v = raw;
        let mut p = Some(Point {
            lateral: -13.3,
            forward: 1.1,
            contact: 0.03,
        });
        track.apply(&mut v, &mut p, 0.01, 0);
        assert_eq!(v, raw);
        let p = p.unwrap();
        assert_eq!([p.lateral, p.forward, p.contact], [-13.3, 1.1, 0.03]);
        assert_eq!(update(&mut track, 100, 0.01, 0.8), 0.8);
    }
    #[test]
    fn gaps_and_missing_channels_reset_independently() {
        let mut t = Tracking::default();
        update(&mut t, 100, 0.01, 0.);
        let mut a = [Some(1.), None, Some(0.), None, None];
        t.apply(&mut a, &mut None, 0.01, 100);
        assert!(a[0].unwrap() < 0.5 && a[2] == Some(0.));
        let mut b = [Some(1.), Some(1.), None, None, None];
        t.apply(&mut b, &mut None, 0.01, 100);
        assert_eq!(b[1], Some(1.));
        assert_eq!(update(&mut t, 100, 0.25, 0.95), 0.95);
        assert_eq!(update(&mut t, 100, f32::NAN, 0.27), 0.27);
    }
    #[test]
    fn smoothing_tradeoff() {
        for hz in [60, 90, 100, 120, 144] {
            let dt = 1. / hz as f32;
            let mut prev = (0., f32::MAX);
            for strength in [0, 20, 40, 60, 80, 100] {
                let mut t = Tracking::default();
                update(&mut t, strength, dt, 0.);
                let mut delay = 0.;
                for i in 1..=hz * 2 {
                    let v = update(&mut t, strength, dt, 1.);
                    if v >= 0.9 && delay == 0. {
                        delay = i as f32 * dt * 1000.;
                    }
                }
                assert_eq!(update(&mut t, strength, dt, 1.), 1.);
                let mut jitter = 0.;
                for i in 0..hz * 3 {
                    let x = if i % 2 == 0 { 0.48 } else { 0.52 };
                    let y = update(&mut t, strength, dt, x);
                    if i >= hz * 2 {
                        jitter += (y - 0.5).powi(2);
                    }
                }
                let rms = (jitter / hz as f32).sqrt() * 100.;
                if hz == 100 {
                    println!("smooth={strength}% step90={delay:.0}ms jitter_rms={rms:.3}%");
                }
                assert!(delay >= prev.0 && rms < prev.1);
                prev = (delay, rms);
            }
        }
    }
    #[test]
    fn spatial_thumb_rejects_spikes_and_holds_filtered_x_on_lift() {
        let mut t = Tracking::default();
        let mut step = |x, y, c| {
            let mut p = Some(Point {
                lateral: x,
                forward: y,
                contact: c,
            });
            let mut v = [Some(c); 5];
            t.apply(&mut v, &mut p, 0.01, 40);
            p.unwrap()
        };
        step(-15., -6., 1.);
        let spike = step(25., 6., 1.);
        assert!(spike.lateral < -12. && spike.forward < -5.);
        for _ in 0..50 {
            let hover = step(25., 0., 0.);
            assert_eq!(hover.lateral, spike.lateral);
        }
        for _ in 0..100 {
            step(25., 6., 1.);
        }
        let settled = step(25., 6., 1.);
        assert_eq!((settled.lateral, settled.forward), (25., 6.));
    }
    #[test]
    fn held_thumb_and_auxiliary_bones_settle() {
        let mut track = Tracking::default();
        let mut values = [Some(0.); 5];
        let mut p = Some(Point::default());
        track.apply(&mut values, &mut p, 0.01, 100);
        for i in 0..200 {
            values = [Some(1.); 5];
            p = Some(Point {
                lateral: 25.,
                forward: -8.,
                contact: 1.,
            });
            track.apply(&mut values, &mut p, 0.01, 100);
            if i == 0 {
                assert!(p.unwrap().lateral > 0. && p.unwrap().lateral < 25.);
            }
        }
        assert_eq!([p.unwrap().lateral, p.unwrap().forward], [25., -8.]);
        use crate::filter::Bone;
        let open = [Bone {
            pos: [0.; 4],
            q: [1., 0., 0., 0.],
        }; 31];
        let closed = [Bone {
            pos: [0.1; 4],
            q: [0., 1., 0., 0.],
        }; 31];
        let mut out = open;
        crate::poses::pose(&mut out, &open, &closed, values);
        assert_eq!(&out[0..2], &open[0..2]);
        assert_eq!(&out[2..], &closed[2..]);
    }
}
