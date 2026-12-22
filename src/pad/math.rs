//! Stick arithmetic: dead zones, response curves, fractional count accumulation.

/// Radial dead zone with rescale: inside `dz` the output is zero, outside the magnitude is
/// remapped so it rises smoothly from 0 at `dz` to 1 at the rim. Direction is kept.
pub fn radial_dead_zone(x: f32, y: f32, dz: f32) -> (f32, f32) {
    let mag = x.hypot(y);
    if mag <= dz || mag <= f32::EPSILON {
        return (0.0, 0.0);
    }
    let scaled = ((mag - dz) / (1.0 - dz)).min(1.0);
    (x / mag * scaled, y / mag * scaled)
}

/// Power response curve on a magnitude in 0..=1 (exponent 1 is linear, above 1 gives fine
/// control near the centre).
pub fn response(m: f32, exponent: f32) -> f32 {
    m.clamp(0.0, 1.0).powf(exponent)
}

/// Dead zone then curve: a stick position to a vector with magnitude in 0..=1.
pub fn shape_stick(x: f32, y: f32, dz: f32, exponent: f32) -> (f32, f32) {
    let (x, y) = radial_dead_zone(x, y, dz);
    let m = x.hypot(y);
    if m <= f32::EPSILON {
        return (0.0, 0.0);
    }
    let k = response(m, exponent) / m;
    (x * k, y * k)
}

/// How far the left stick is pushed, as the whole steps the sim takes (1 up to
/// `STICK_STEPS`, the most), so that the game sees the same number whoever plays it: the stick's
/// magnitude `m` (0..=1, past its dead zone) through the response curve and rounded up. A stick
/// at rest is 0.
pub fn push_steps(m: f32, exponent: f32) -> u8 {
    use crate::sim::movement::STICK_STEPS;
    if m <= f32::EPSILON {
        return 0;
    }
    ((response(m, exponent) * STICK_STEPS as f32).ceil() as u8).clamp(1, STICK_STEPS)
}

/// A key held by an analog value, with hysteresis so jitter at the threshold cannot chatter.
#[derive(Debug, Default, Clone, Copy)]
pub struct Hysteresis {
    pub down: bool,
}

impl Hysteresis {
    /// Presses above `on`, releases below `off` (`off < on`). Returns the new state.
    pub fn update(&mut self, v: f32, on: f32, off: f32) -> bool {
        if self.down {
            if v < off {
                self.down = false;
            }
        } else if v > on {
            self.down = true;
        }
        self.down
    }
}

/// Collects fractional mouse counts and hands out whole ones, keeping the remainder so slow
/// motion is not lost to rounding.
#[derive(Debug, Default, Clone, Copy)]
pub struct CountAccum {
    rx: f32,
    ry: f32,
}

impl CountAccum {
    pub fn add(&mut self, dx: f32, dy: f32) -> (i32, i32) {
        self.rx += dx;
        self.ry += dy;
        let (ix, iy) = (self.rx.trunc(), self.ry.trunc());
        self.rx -= ix;
        self.ry -= iy;
        (ix as i32, iy as i32)
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dead_zone_zeroes_small_input_and_reaches_one_at_the_rim() {
        assert_eq!(radial_dead_zone(0.1, 0.05, 0.2), (0.0, 0.0));
        let (x, y) = radial_dead_zone(1.0, 0.0, 0.2);
        assert!((x - 1.0).abs() < 1e-6 && y == 0.0);
        // The corner of the square gate is clamped to the unit circle.
        let (x, y) = radial_dead_zone(1.0, 1.0, 0.2);
        assert!((x.hypot(y) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn dead_zone_is_continuous_at_its_edge() {
        let (x, _) = radial_dead_zone(0.2001, 0.0, 0.2);
        assert!(x < 0.01);
    }

    #[test]
    fn dead_zone_keeps_direction() {
        let (x, y) = radial_dead_zone(0.6, -0.6, 0.15);
        assert!((x + y).abs() < 1e-6 && x > 0.0);
    }

    #[test]
    fn curve_is_flat_near_centre_and_exact_at_ends() {
        assert_eq!(response(0.0, 2.0), 0.0);
        assert_eq!(response(1.0, 2.0), 1.0);
        assert!((response(0.5, 2.0) - 0.25).abs() < 1e-6);
        assert_eq!(response(1.7, 2.0), 1.0);
    }

    #[test]
    fn shape_stick_combines_both() {
        let (x, y) = shape_stick(0.0, -1.0, 0.1, 2.0);
        assert_eq!(x, 0.0);
        assert!((y + 1.0).abs() < 1e-6);
        assert_eq!(shape_stick(0.05, 0.05, 0.1, 2.0), (0.0, 0.0));
    }

    #[test]
    fn the_push_is_whole_steps_from_one_to_the_most() {
        use crate::sim::movement::STICK_STEPS;
        assert_eq!(push_steps(0.0, 1.0), 0);
        assert_eq!(push_steps(0.001, 1.0), 1);
        assert_eq!(push_steps(1.0, 1.0), STICK_STEPS);
        assert_eq!(push_steps(1.5, 1.0), STICK_STEPS);
        // The same push gives the same step, and a harder push never a lower one
        let mut last = 0;
        for k in 0..=100 {
            let m = k as f32 / 100.0;
            let s = push_steps(m, 1.5);
            assert_eq!(s, push_steps(m, 1.5));
            assert!(s >= last, "{m}");
            last = s;
        }
        // The curve is gentle near the centre: half a push is less than half the steps
        assert!(push_steps(0.5, 1.5) < push_steps(0.5, 1.0));
    }

    #[test]
    fn hysteresis_does_not_chatter() {
        let mut h = Hysteresis::default();
        assert!(!h.update(0.35, 0.4, 0.3));
        assert!(h.update(0.45, 0.4, 0.3));
        assert!(h.update(0.35, 0.4, 0.3), "stays down inside the band");
        assert!(!h.update(0.25, 0.4, 0.3));
        assert!(!h.update(0.35, 0.4, 0.3), "stays up inside the band");
    }

    #[test]
    fn accumulator_keeps_the_remainder() {
        let mut a = CountAccum::default();
        assert_eq!(a.add(0.4, -0.4), (0, 0));
        assert_eq!(a.add(0.4, -0.4), (0, 0));
        assert_eq!(a.add(0.4, -0.4), (1, -1));
        let mut total = 0;
        let mut b = CountAccum::default();
        for _ in 0..1000 {
            total += b.add(0.37, 0.0).0;
        }
        assert_eq!(total, 370);
    }
}
