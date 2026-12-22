//! How exposed a position is to the terrorists the team knows of.

type V3 = [f32; 3];

/// A terrorist the team knows of, as its eye position
#[derive(Clone, Copy, Debug)]
pub struct Threat {
    pub eye: V3,
    /// Whether a member sees it now, as against a radio report
    pub firsthand: bool,
}

/// How many threats see a position: at a standing eye, at a crouched eye, and from how many
/// directions (45-degree bins) the standing eye is seen
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Exposure {
    pub standing: u8,
    pub crouched: u8,
    pub sectors: u8,
}

/// The exposure of `feet`: `eyes` are the crouched and standing eye heights over the feet, and
/// `sees(from, to)` says whether a threat's eye at `from` has a clear line to `to`. Asks at
/// most two lines a threat.
pub fn exposure(feet: V3, eyes: [f32; 2], threats: &[Threat], mut sees: impl FnMut(V3, V3) -> bool) -> Exposure {
    let low = [feet[0], feet[1] + eyes[0], feet[2]];
    let high = [feet[0], feet[1] + eyes[1], feet[2]];
    let mut out = Exposure::default();
    let mut bins = 0u8;
    for t in threats {
        if sees(t.eye, low) {
            out.crouched = out.crouched.saturating_add(1);
        }
        if sees(t.eye, high) {
            out.standing = out.standing.saturating_add(1);
            // the floor is x and z, up is y
            let a = (t.eye[2] - feet[2]).atan2(t.eye[0] - feet[0]);
            // bins are centred on the axes, so a threat dead along one is never on an edge
            let shifted = a + std::f32::consts::PI + std::f32::consts::FRAC_PI_8;
            let bin = (shifted / std::f32::consts::FRAC_PI_4) as usize % 8;
            bins |= 1 << bin;
        }
    }
    out.sectors = bins.count_ones() as u8;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn threat(x: f32, z: f32) -> Threat {
        Threat { eye: [x, 170.0, z], firsthand: true }
    }

    #[test]
    fn exposure_counts_lines_at_each_height() {
        let ts = [threat(1000.0, 0.0), threat(0.0, 1000.0)];
        // the first threat sees the standing eye only
        let e = exposure([0.0; 3], [100.0, 170.0], &ts, |from, to| from[0] == 1000.0 && to[1] == 170.0);
        assert_eq!((e.standing, e.crouched, e.sectors), (1, 0, 1));
    }

    #[test]
    fn two_threats_in_one_bearing_are_one_sector() {
        let d = 1000.0f32;
        let a = 10f32.to_radians();
        let ts = [threat(d, 0.0), threat(d * a.cos(), d * a.sin()), threat(0.0, d)];
        let e = exposure([0.0; 3], [100.0, 170.0], &ts, |_, _| true);
        assert_eq!((e.standing, e.crouched, e.sectors), (3, 3, 2));
    }

    #[test]
    fn exposure_asks_at_most_two_lines_a_threat() {
        let ts = [threat(1.0, 0.0), threat(2.0, 0.0), threat(0.0, 3.0)];
        let mut n = 0;
        exposure([0.0; 3], [100.0, 170.0], &ts, |_, _| {
            n += 1;
            true
        });
        assert!(n <= 2 * ts.len());
    }

    #[test]
    fn threats_just_either_side_of_an_axis_share_a_sector() {
        let ts = [threat(1000.0, 1.0), threat(1000.0, -1.0)];
        let e = exposure([0.0; 3], [100.0, 170.0], &ts, |_, _| true);
        assert_eq!(e.sectors, 1);
    }
}
