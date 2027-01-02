//! Aim assist for a player on a pad: each shot fired with a terrorist close to the crosshair
//! goes toward his chest, before the gun's spread is added. The capture is an angle around the
//! crosshair that narrows as the view does when aiming.

type V3 = [f32; 3];

/// The capture's half-angle in degrees for each level of the `aim_assist` setting (off, low,
/// medium, high)
pub const LEVEL_DEGREES: [f32; 4] = [0.0, 1.5, 2.5, 4.0];

/// Where on a terrorist the assist aims, above his feet: the chest, standing or kneeling
pub const CHEST: f32 = 120.0;
pub const CHEST_KNEELING: f32 = 75.0;

/// The capture's half-angle in radians for a level (0-3, rounded and clamped) and the current
/// field of view over the setting's (below 1 while aiming)
pub fn capture(level: f32, fov_ratio: f32) -> f32 {
    let i = level.round().clamp(0.0, 3.0) as usize;
    LEVEL_DEGREES[i].to_radians() * fov_ratio.clamp(0.1, 1.0)
}

/// One step of `Input::assist`, in radians
pub const STEP: f32 = 1.0 / 2048.0;

/// A capture (radians) as `Input::assist` keeps it: the nearest whole step, at most 255 of them (7 degrees)
pub fn quantize(capture: f32) -> u8 {
    (capture / STEP).round().clamp(0.0, 255.0) as u8
}

/// The capture (radians) an `Input::assist` stands for
pub fn dequantize(steps: u8) -> f32 {
    f32::from(steps) * STEP
}

/// The most assist a player can have: the highest level, not aiming
pub fn most() -> u8 {
    quantize(capture(f32::INFINITY, 1.0))
}

/// Where a frame's assist comes from
#[derive(Clone, Copy, Debug)]
pub struct Source {
    /// The game is live and no player fights another in it: alone or a hunt together, not a recording or a scene played again
    /// (they keep the input)
    pub granted: bool,
    /// A pad is what the player is using
    pub pad_active: bool,
    /// The view watches a teammate: the man in view is the AI's, not the player's
    pub observing: bool,
    /// The `aim_assist` setting's level (see `capture`)
    pub level: f32,
    /// The view's field of view now over the setting's, and the setting's (0 when there is none)
    pub fov: f32,
    pub fov_set: f32,
}

/// The `Input::assist` of a frame's input: the man the player plays has the assist when the player uses a pad, live and
/// with no player against him; a man watched has none, and a game played again takes the input as it was kept
pub fn for_frame(source: Source) -> u8 {
    if !source.granted || !source.pad_active || source.observing || source.fov_set <= 0.0 {
        return 0;
    }
    quantize(capture(source.level, source.fov / source.fov_set))
}

/// Among `targets`, the one at the smallest angle from the unit vector `aimed` as seen from
/// `eye`, inside `capture` (radians) and with a `clear` line from the eye
pub fn pick(eye: V3, aimed: V3, targets: &[V3], capture: f32, clear: impl Fn(V3) -> bool) -> Option<V3> {
    if capture <= 0.0 {
        return None;
    }
    targets.iter().copied()
        .filter_map(|t| {
            let d = [t[0] - eye[0], t[1] - eye[1], t[2] - eye[2]];
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if len < 1.0 {
                return None;
            }
            let cos = (d[0] * aimed[0] + d[1] * aimed[1] + d[2] * aimed[2]) / len;
            let angle = cos.clamp(-1.0, 1.0).acos();
            (angle <= capture).then_some((t, angle))
        })
        .filter(|&(t, _)| clear(t))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(t, _)| t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_capture_grows_with_the_level_and_narrows_with_aiming() {
        assert_eq!(capture(0.0, 1.0), 0.0);
        assert!((capture(2.0, 1.0) - 2.5f32.to_radians()).abs() < 1e-6);
        assert!(capture(3.0, 1.0) > capture(2.0, 1.0) && capture(2.0, 1.0) > capture(1.0, 1.0));
        assert!((capture(2.0, 0.8) - 2.0f32.to_radians()).abs() < 1e-6);
        assert_eq!(capture(9.0, 1.0), capture(3.0, 1.0));
    }

    fn source() -> Source {
        Source { granted: true, pad_active: true, observing: false, level: 3.0, fov: 90.0, fov_set: 90.0 }
    }

    #[test]
    fn the_assist_goes_to_the_man_the_player_plays_on_a_pad_alone_and_never_to_one_watched() {
        let full = quantize(capture(3.0, 1.0));
        assert!(full > 100, "4 degrees is about 143 steps: {full}");
        assert_eq!(for_frame(source()), full);
        assert_eq!(for_frame(Source { observing: true, ..source() }), 0, "the watched bot has no assist");
        assert_eq!(for_frame(Source { pad_active: false, ..source() }), 0, "keys and mouse have none");
        assert_eq!(for_frame(Source { granted: false, ..source() }), 0, "a recording brings its own, and players against each other have none");
        assert_eq!(most(), full, "the highest level's is the most a host takes");
        assert_eq!(for_frame(Source { fov_set: 0.0, ..source() }), 0, "no field of view, no assist");
        assert!(for_frame(Source { fov: 45.0, ..source() }) < full, "aiming narrows it");
        let c = capture(2.0, 1.0);
        assert!((dequantize(quantize(c)) - c).abs() <= STEP / 2.0 + 1e-6, "kept to within half a step");
    }

    #[test]
    fn the_nearest_clear_target_inside_the_circle_wins() {
        let eye = [0.0, 0.0, 0.0];
        let ahead = [0.0, 0.0, 1.0];
        let deg = |a: f32| [1000.0 * a.to_radians().sin(), 0.0, 1000.0 * a.to_radians().cos()];
        let (one, two, far_out) = (deg(1.0), deg(2.0), deg(6.0));
        let c = capture(2.0, 1.0);
        assert_eq!(pick(eye, ahead, &[two, one, far_out], c, |_| true), Some(one));
        assert_eq!(pick(eye, ahead, &[far_out], c, |_| true), None, "outside the circle");
        assert_eq!(pick(eye, ahead, &[one, two], c, |t| t != one), Some(two), "behind a wall");
        assert_eq!(pick(eye, ahead, &[one], 0.0, |_| true), None, "assist off");
    }
}
