//! Trackpad aiming: finger motion on a pad becomes mouse counts, with smoothing and a flick glide.
//!
//! Finger positions are 0..=1 across the pad with y growing downward (SDL's convention).

/// One finger on a pad.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Touch {
    pub down: bool,
    pub x: f32,
    pub y: f32,
}



/// Tuning for relative aiming on a trackpad. Speeds are in pad widths per second.
#[derive(Debug, Clone, Copy)]
pub struct AimCfg {
    /// Mouse counts for a swipe across the whole pad.
    pub counts_per_width: f32,
    /// Per-frame movement (pad widths) below which the finger counts as still.
    pub jitter: f32,
    /// Per-frame movement above which a sample is a jump (a new touch), and is dropped.
    pub jump_guard: f32,
    /// Below `slow` the smoothing time constant is `tau_slow`; above `fast`, `tau_fast`.
    pub slow: f32,
    pub fast: f32,
    pub tau_slow: f32,
    pub tau_fast: f32,
    /// Release speed at or above which lifting the finger glides on.
    pub flick: f32,
    /// A finger still for this long before lifting cancels the glide.
    pub rest: f32,
    /// The glide's length; its speed falls linearly to zero.
    pub glide: f32,
}

impl Default for AimCfg {
    fn default() -> Self {
        Self {
            counts_per_width: 1400.0,
            jitter: 0.0015,
            jump_guard: 0.25,
            slow: 0.25,
            fast: 1.0,
            tau_slow: 0.05,
            tau_fast: 0.012,
            flick: 3.5,
            rest: 0.06,
            glide: 0.15,
        }
    }
}

/// Relative aiming on a trackpad: finger motion becomes mouse counts.
#[derive(Debug, Default)]
pub struct AimPad {
    pub cfg: AimCfg,
    prev: Option<(f32, f32)>,
    vel: (f32, f32),
    rest: f32,
    glide_left: f32,
    glide_vel: (f32, f32),
}

impl AimPad {
    pub fn new(cfg: AimCfg) -> Self {
        Self {
            cfg,
            ..Self::default()
        }
    }

    /// The pad is being used for something else (pressed in): forget the finger and any glide,
    /// so aiming resumes from where the finger is when it is let go.
    pub fn suppress(&mut self) {
        self.prev = None;
        self.vel = (0.0, 0.0);
        self.rest = 0.0;
        self.glide_left = 0.0;
    }

    /// Feeds one frame of `dt` seconds; returns mouse counts (fractional) for the frame.
    pub fn update(&mut self, t: &Touch, dt: f32) -> (f32, f32) {
        let c = self.cfg;
        let dt = dt.max(1e-4);
        if t.down {
            self.glide_left = 0.0;
            let cur = (t.x, t.y);
            let Some(prev) = self.prev.replace(cur) else {
                self.vel = (0.0, 0.0);
                self.rest = 0.0;
                return (0.0, 0.0);
            };
            let (mut dx, mut dy) = (cur.0 - prev.0, cur.1 - prev.1);
            if dx.abs() > c.jump_guard || dy.abs() > c.jump_guard {
                // The finger lifted and landed elsewhere between samples.
                self.vel = (0.0, 0.0);
                self.rest = 0.0;
                return (0.0, 0.0);
            }
            if dx.hypot(dy) < c.jitter {
                (dx, dy) = (0.0, 0.0);
                self.rest += dt;
            } else {
                self.rest = 0.0;
            }
            let raw = (dx / dt, dy / dt);
            let speed = raw.0.hypot(raw.1);
            let k = ((speed - c.slow) / (c.fast - c.slow)).clamp(0.0, 1.0);
            let tau = c.tau_slow + (c.tau_fast - c.tau_slow) * k;
            let alpha = 1.0 - (-dt / tau).exp();
            self.vel.0 += (raw.0 - self.vel.0) * alpha;
            self.vel.1 += (raw.1 - self.vel.1) * alpha;
            return (
                self.vel.0 * dt * c.counts_per_width,
                self.vel.1 * dt * c.counts_per_width,
            );
        }
        if self.prev.take().is_some() {
            if self.vel.0.hypot(self.vel.1) >= c.flick && self.rest < c.rest {
                self.glide_left = c.glide;
                self.glide_vel = self.vel;
            }
            self.vel = (0.0, 0.0);
        }
        if self.glide_left > 0.0 {
            let step = dt.min(self.glide_left);
            let fade = self.glide_left / c.glide;
            self.glide_left -= step;
            return (
                self.glide_vel.0 * fade * step * c.counts_per_width,
                self.glide_vel.1 * fade * step * c.counts_per_width,
            );
        }
        (0.0, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32) -> Touch {
        Touch { down: true, x, y }
    }
    const UP: Touch = Touch {
        down: false,
        x: 0.0,
        y: 0.0,
    };


    #[test]
    fn aim_first_sample_moves_nothing() {
        let mut a = AimPad::default();
        assert_eq!(a.update(&at(0.2, 0.2), 0.016), (0.0, 0.0));
    }

    #[test]
    fn aim_follows_finger_direction() {
        let mut a = AimPad::default();
        a.update(&at(0.2, 0.5), 0.016);
        let mut total = (0.0, 0.0);
        for i in 1..=20 {
            let (dx, dy) = a.update(&at(0.2 + 0.01 * i as f32, 0.5 + 0.005 * i as f32), 0.016);
            total.0 += dx;
            total.1 += dy;
        }
        assert!(total.0 > 0.0 && total.1 > 0.0, "{total:?}");
        // 0.2 of the pad width at 1400 counts per width is 280 counts, minus smoothing lag.
        assert!((150.0..=300.0).contains(&total.0), "{total:?}");
    }

    #[test]
    fn aim_ignores_jitter() {
        let mut a = AimPad::default();
        a.update(&at(0.5, 0.5), 0.016);
        for i in 0..50 {
            let w = if i % 2 == 0 { 0.0005 } else { -0.0005 };
            let (dx, dy) = a.update(&at(0.5 + w, 0.5), 0.016);
            assert_eq!((dx, dy), (0.0, 0.0));
        }
    }

    #[test]
    fn aim_drops_jumps() {
        let mut a = AimPad::default();
        a.update(&at(0.1, 0.1), 0.016);
        assert_eq!(a.update(&at(0.9, 0.9), 0.016), (0.0, 0.0));
        // Motion resumes from the new spot.
        let (dx, _) = a.update(&at(0.91, 0.9), 0.016);
        assert!(dx > 0.0);
    }

    #[test]
    fn aim_smoothing_is_lighter_when_fast() {
        // The same step is followed more closely at high speed (short time constant).
        let run = |step: f32| {
            let mut a = AimPad::default();
            a.update(&at(0.1, 0.5), 0.016);
            let (dx, _) = a.update(&at(0.1 + step, 0.5), 0.016);
            dx / (step * a.cfg.counts_per_width)
        };
        assert!(run(0.02) > run(0.002));
    }

    #[test]
    fn flick_glides_then_stops() {
        let mut a = AimPad::default();
        a.update(&at(0.1, 0.5), 0.016);
        for i in 1..=10 {
            a.update(&at(0.1 + 0.08 * i as f32 / 1.0, 0.5), 0.016);
        }
        let mut glide = 0.0;
        let mut frames = 0;
        loop {
            let (dx, _) = a.update(&UP, 0.016);
            if dx == 0.0 {
                break;
            }
            glide += dx;
            frames += 1;
            assert!(frames < 20, "glide must end");
        }
        assert!(glide > 0.0);
        // The glide lasts about 0.15 s: ten frames of 16 ms, give or take one.
        assert!((8..=11).contains(&frames), "{frames}");
    }

    #[test]
    fn resting_finger_does_not_glide() {
        let mut a = AimPad::default();
        a.update(&at(0.1, 0.5), 0.016);
        for i in 1..=10 {
            a.update(&at(0.1 + 0.08 * i as f32, 0.5), 0.016);
        }
        for _ in 0..6 {
            a.update(&at(0.9, 0.5), 0.016);
        }
        assert_eq!(a.update(&UP, 0.016), (0.0, 0.0));
    }

    #[test]
    fn slow_drag_does_not_glide() {
        let mut a = AimPad::default();
        a.update(&at(0.1, 0.5), 0.016);
        for i in 1..=10 {
            a.update(&at(0.1 + 0.005 * i as f32, 0.5), 0.016);
        }
        assert_eq!(a.update(&UP, 0.016), (0.0, 0.0));
    }
}
