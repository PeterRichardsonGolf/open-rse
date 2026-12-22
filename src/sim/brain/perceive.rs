//! What an elite operative sees and hears. His view is the team's own reach and field of view,
//! scaled by how visible a target is (as the terrorists scale it: low and still is harder to see)
//! and by how he himself stands and moves (the original's operatives' own factors), with the
//! terrorists' all-round close range (`terrorist::sees`); and which noises count as a threat.
//! Plain numbers in, answers out: the squad's glue reads the game and asks the line tests.

use crate::sim::terrorist::{self, GLIMPSE};

type V3 = [f32; 3];

/// ours: the most targets one look round tests a line to, nearest first, so the rays a scan
/// casts are bounded however many terrorists a level holds
pub const SCAN_CANDIDATES: usize = 12;

/// ours: a noise a terrorist made "where it stands" is one whose place is within this many units
/// (across the floor) of its maker's feet. A shot leaves the gun a little in front of the feet, and
/// a door a terrorist opens has its middle about an arm's reach off; an impact, a pane the bullet
/// broke or a cry from the one it hit is further than that from whoever fired.
pub const MAKER_NEAR: f32 = 150.0;

/// How wide and far an operative looks: the cone's half-angle in radians and the range
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewRule {
    pub half: f32,
    pub range: f32,
}

/// An elite operative's view: out to `reach` units and `field` degrees to each side of where he
/// looks, the team's own rule. He always looks as an alert one would (ours: an elite operative is
/// always ready; the original's operatives see less while their team is calm).
pub fn operative_view(reach: f32, field: f32) -> ViewRule {
    ViewRule { half: field.to_radians(), range: reach }
}

/// How much further an operative sees by how he stands and moves, as the original's operatives
/// do: 1.2 times as far crouched, 0.7 times while running or walking fast, and 0.8 times while
/// stunned; each that holds multiplies. It multiplies his view's range, before the target's own
/// visibility does.
pub fn viewer_factor(crouched: bool, running: bool, stunned: bool) -> f32 {
    (if crouched { 1.2 } else { 1.0 }) * (if running { 0.7 } else { 1.0 }) * if stunned { 0.8 } else { 1.0 }
}

/// Whether eyes at `eye` facing `yaw` degrees see `to`, a target as `visible` as it is, leaving
/// out what is in the way: all round within `CLOSE`, else in the cone, out to the range times
/// `visible`
pub fn in_view(r: &ViewRule, eye: V3, yaw: f32, to: V3, visible: f32) -> bool {
    terrorist::sees(r.half, r.range, eye, yaw, to, visible)
}

/// Whether `to` is glimpsed: seen as far as `GLIMPSE` times the range. A glimpse only turns the
/// member to look and is never kept as a contact.
pub fn glimpsed(r: &ViewRule, eye: V3, yaw: f32, to: V3, visible: f32) -> bool {
    terrorist::sees(r.half, r.range, eye, yaw, to, visible * GLIMPSE)
}

/// Which of `targets` (terrorist, aim point, visibility) are in range and cone from `eye` facing
/// `yaw` (or in range, whichever way, when `all_round`), nearest first (ties by the terrorist's
/// number), at most `SCAN_CANDIDATES`
pub fn candidates(r: &ViewRule, eye: V3, yaw: f32, all_round: bool, targets: &[(usize, V3, f32)]) -> Vec<usize> {
    let dist = |p: V3| ((p[0] - eye[0]).powi(2) + (p[1] - eye[1]).powi(2) + (p[2] - eye[2]).powi(2)).sqrt();
    let mut found: Vec<(f32, usize)> = targets
        .iter()
        .filter(|(_, at, visible)| if all_round { dist(*at) <= r.range * visible } else { in_view(r, eye, yaw, *at, *visible) })
        .map(|(i, at, _)| (dist(*at), *i))
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    found.truncate(SCAN_CANDIDATES);
    found.into_iter().map(|(_, i)| i).collect()
}

/// Who made a noise
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    Terrorist,
    Hostage,
    Operative,
    Nobody,
}

/// A noise heard: where it was, who made it and, for a character, where that one stood
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeardNoise {
    pub at: V3,
    pub maker: Maker,
    pub maker_feet: Option<V3>,
}

/// Whether a noise tells of a terrorist: one a terrorist made where it stands (its feet within
/// `MAKER_NEAR` of the noise across the floor). Its shots, doors and voices count. A bullet's
/// impact, a pane it broke, a hostage, an operative and nobody never do.
pub fn threat_noise(n: &HeardNoise) -> bool {
    n.maker == Maker::Terrorist && n.maker_feet.is_some_and(|f| ((f[0] - n.at[0]).powi(2) + (f[2] - n.at[2]).powi(2)).sqrt() <= MAKER_NEAR)
}

/// How far a segment from `a` to `b` passes from the upright line of a body standing at `feet`,
/// `height` tall: the closest approach over the whole segment, not its end
pub fn pass_distance(a: V3, b: V3, feet: V3, height: f32) -> f32 {
    // Walked in short steps: a shot is at most a few thousand units and a body a thin line
    let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
    let steps = ((len / 10.0).ceil() as usize).clamp(1, 600);
    (0..=steps)
        .map(|k| {
            let t = k as f32 / steps as f32;
            let p = [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t);
            let y = p[1].clamp(feet[1], feet[1] + height);
            ((p[0] - feet[0]).powi(2) + (p[1] - y).powi(2) + (p[2] - feet[2]).powi(2)).sqrt()
        })
        .fold(f32::MAX, f32::min)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::Alertness;

    /// The view of an alert terrorist where the mission's sight is `sight`
    fn alert(sight: f32) -> ViewRule {
        let (half, range) = terrorist::view_of(Alertness::Alert, sight);
        ViewRule { half, range }
    }

    #[test]
    fn operative_view_is_the_reach_and_field_given() {
        let r = operative_view(3500.0, 140.0);
        assert_eq!(r.range, 3500.0);
        assert!((r.half - 140f32.to_radians()).abs() < 1e-6);
        // 140 degrees to a side: a target off to the side is in view, one right behind is not
        let eye = [0.0; 3];
        assert!(in_view(&r, eye, 0.0, [1000.0, 0.0, 0.0], 1.0));
        assert!(in_view(&r, eye, 0.0, [700.0, 0.0, -700.0], 1.0));
        assert!(!in_view(&r, eye, 0.0, [0.0, 0.0, -1000.0], 1.0));
    }

    #[test]
    fn a_crouched_viewer_sees_a_fifth_further_and_a_running_one_less() {
        assert_eq!(viewer_factor(false, false, false), 1.0);
        assert!((viewer_factor(true, false, false) - 1.2).abs() < 1e-6);
        assert!((viewer_factor(false, true, false) - 0.7).abs() < 1e-6);
        assert!((viewer_factor(false, false, true) - 0.8).abs() < 1e-6);
        assert!((viewer_factor(true, true, true) - 1.2 * 0.7 * 0.8).abs() < 1e-6);
        // Standing still he sees a standing man to the reach; crouched, a fifth further; running, less
        let r = operative_view(3500.0, 140.0);
        let scaled = |k: f32| ViewRule { range: r.range * k, ..r };
        let eye = [0.0; 3];
        let at = |d: f32| [0.0, 0.0, d];
        assert!(in_view(&r, eye, 0.0, at(3450.0), 1.0) && !in_view(&r, eye, 0.0, at(3550.0), 1.0));
        assert!(in_view(&scaled(viewer_factor(true, false, false)), eye, 0.0, at(4150.0), 1.0));
        assert!(!in_view(&scaled(viewer_factor(true, false, false)), eye, 0.0, at(4250.0), 1.0));
        assert!(!in_view(&scaled(viewer_factor(false, true, false)), eye, 0.0, at(2500.0), 1.0));
        assert!(in_view(&scaled(viewer_factor(false, true, false)), eye, 0.0, at(2400.0), 1.0));
    }

    #[test]
    fn a_crouched_terrorist_is_seen_to_0_7_of_the_reach() {
        let r = operative_view(3500.0, 140.0);
        let eye = [0.0; 3];
        let low = terrorist::visibility(true, false);
        assert!(in_view(&r, eye, 0.0, [0.0, 0.0, 0.69 * 3500.0], low));
        assert!(!in_view(&r, eye, 0.0, [0.0, 0.0, 0.71 * 3500.0], low));
        // Moving, a fifth more; and a crouched viewer sees him a fifth further again
        assert!(in_view(&r, eye, 0.0, [0.0, 0.0, 0.83 * 3500.0], terrorist::visibility(true, true)));
        let low_viewer = ViewRule { range: r.range * viewer_factor(true, false, false), ..r };
        assert!(in_view(&low_viewer, eye, 0.0, [0.0, 0.0, 0.83 * 3500.0], low));
        assert!(!in_view(&low_viewer, eye, 0.0, [0.0, 0.0, 0.85 * 3500.0], low));
    }

    #[test]
    fn in_view_matches_could_see_everywhere() {
        let m = terrorist::Mind::new(Alertness::Alert, 0.25, 0.3, 7000.0, crate::sim::aim::MP5K, 30, 5);
        assert_eq!(m.view(), (alert(7000.0).half, alert(7000.0).range));
        let r = alert(7000.0);
        let eye = [100.0, 165.0, -200.0];
        let (mut n, mut seen) = (0, 0);
        for yaw in [0.0, 37.0, 90.0, 181.0, 270.0] {
            for visible in [0.7, 0.84, 1.0, 1.2] {
                for a in 0..24 {
                    for d in [50.0, 240.0, 260.0, 900.0, 4000.0, 5900.0, 6990.0, 7010.0, 8500.0] {
                        for up in [-40.0, 0.0, 90.0] {
                            let ang = (a as f32 * 15.0).to_radians();
                            let to = [eye[0] + ang.sin() * d, eye[1] + up, eye[2] + ang.cos() * d];
                            let want = m.could_see(eye, yaw, to, visible);
                            assert_eq!(in_view(&r, eye, yaw, to, visible), want, "{yaw} {visible} {to:?}");
                            assert_eq!(glimpsed(&r, eye, yaw, to, visible), m.could_see(eye, yaw, to, visible * GLIMPSE));
                            n += 1;
                            seen += usize::from(want);
                        }
                    }
                }
            }
        }
        assert!(seen > 100 && seen < n - 100, "{seen} of {n}");
    }

    #[test]
    fn candidates_are_capped_nearest_first() {
        let r = alert(7000.0);
        let eye = [0.0; 3];
        // Thirty targets ahead at growing distances, listed farthest first, and some behind
        let mut targets: Vec<(usize, V3, f32)> = (0..30).map(|i| (i, [0.0, 0.0, 400.0 + 100.0 * (29 - i) as f32], 1.0)).collect();
        targets.push((40, [0.0, 0.0, -2000.0], 1.0));
        targets.push((41, [0.0, 0.0, -100.0], 1.0));
        targets.push((42, [0.0, 0.0, 9000.0], 1.0));
        let got = candidates(&r, eye, 0.0, false, &targets);
        assert_eq!(got.len(), SCAN_CANDIDATES);
        assert_eq!(got[0], 41, "the close one behind is in");
        assert_eq!(&got[1..4], &[29, 28, 27]);
        assert!(!got.contains(&40) && !got.contains(&42));
        let round = candidates(&r, eye, 0.0, true, &targets);
        assert_eq!(&round[..2], &[41, 29]);
        assert_eq!(round.len(), SCAN_CANDIDATES);
        assert!(!round.contains(&42));
        assert_eq!(candidates(&r, eye, 0.0, true, &[(0, [0.0, 0.0, -3000.0], 1.0)]), vec![0]);
    }

    fn noise(maker: Maker, feet: Option<V3>) -> HeardNoise {
        HeardNoise { at: [1000.0, 0.0, 1000.0], maker, maker_feet: feet }
    }

    #[test]
    fn only_a_terrorists_own_noise_is_a_threat() {
        let here = Some([1000.0, 0.0, 1100.0]);
        assert!(threat_noise(&noise(Maker::Terrorist, here)));
        assert!(!threat_noise(&noise(Maker::Hostage, here)));
        assert!(!threat_noise(&noise(Maker::Operative, None)));
        assert!(!threat_noise(&noise(Maker::Nobody, None)));
        assert!(!threat_noise(&noise(Maker::Terrorist, None)));
    }

    #[test]
    fn a_shot_impact_or_a_pane_is_no_threat() {
        // A terrorist fired it, but it struck or broke something far from where he stands
        let far = Some([1000.0, 0.0, 1000.0 + MAKER_NEAR + 1.0]);
        assert!(!threat_noise(&noise(Maker::Terrorist, far)));
        assert!(threat_noise(&noise(Maker::Terrorist, Some([1000.0, 0.0, 1000.0 + MAKER_NEAR - 1.0]))));
        // Across the floor: a floor above does not make it far
        assert!(threat_noise(&noise(Maker::Terrorist, Some([1000.0, -300.0, 1000.0]))));
    }

    #[test]
    fn a_shot_is_near_a_body_by_its_closest_approach_not_its_end() {
        let feet = [0.0, 0.0, 0.0];
        // Passes the body at 20 and goes on a long way
        assert!((pass_distance([-500.0, 90.0, 20.0], [500.0, 90.0, 20.0], feet, 180.0) - 20.0).abs() < 1.0);
        // Ends short of it
        assert!(pass_distance([-500.0, 90.0, 20.0], [-300.0, 90.0, 20.0], feet, 180.0) > 250.0);
        // Over the head
        assert!((pass_distance([-500.0, 260.0, 0.0], [500.0, 260.0, 0.0], feet, 180.0) - 80.0).abs() < 1.0);
    }
}
