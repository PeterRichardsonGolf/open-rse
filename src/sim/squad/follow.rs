//! A follower's spot and its close test: the rules of the team's follow step (the man in front, the
//! spot beside him, when a follower counts as there)

use crate::plan::{RoeMode, RoeSpeed};

type V3 = [f32; 3];

/// How near across a follower counts as with the man he follows while that man stands, and the
/// most height between them then
pub const CLOSE: f32 = 120.0;
pub const CLOSE_UP: f32 = 180.0;
/// How near across he stays counted as there while the man he follows is driven by his keys
pub const CLOSE_HELD: f32 = 225.0;
/// How far aside of the man in front a spot lies at the team's first level for the member right
/// behind the leader, or a hostage, or one following a hostage; and for the others
const ASIDE_NEAR: f32 = 120.0;
const ASIDE_FAR: f32 = 240.0;
/// At the team's second level, each member's spot lies this much aside per place in the file
const ASIDE_PER_PLACE: f32 = 120.0;
/// A body's radius: the test point lies this much further out than the spot
pub const RADIUS: f32 = 36.25;

/// The team's follow level by its mode and speed: 0 on Recon (no spot aside), 1 at Blitz or on
/// Escort, 2 otherwise
pub fn team_level(mode: RoeMode, speed: RoeSpeed) -> u8 {
    match (mode, speed) {
        (RoeMode::Recon, _) => 0,
        (RoeMode::Escort, _) | (_, RoeSpeed::Blitz) => 1,
        _ => 2,
    }
}

/// The side a member takes behind the man in front, from the side that man took (`front`: 0
/// behind the leader, 1 none, 2 or 3): 1 is none, 2 and 3 the two sides. The sides alternate down
/// the file; a followed hostage keeps his follower on his own side; a hostage behind the leader
/// takes none
pub fn side(level: u8, front: u8, me_hostage: bool, followed_hostage: bool) -> u8 {
    if level == 0 || front == 1 {
        return 1;
    }
    match front {
        0 => if me_hostage { 1 } else { 3 },
        3 => if followed_hostage { 3 } else { 2 },
        2 => if followed_hostage { 2 } else { 3 },
        _ => 1,
    }
}

/// How far aside of the man in front a member's spot lies, by the team's level and the member's
/// place in the file (1 right behind the leader); none at level 0
pub fn offset(level: u8, place: usize, me_hostage: bool, followed_hostage: bool) -> Option<f32> {
    match level {
        1 => Some(if place == 1 || me_hostage || followed_hostage { ASIDE_NEAR } else { ASIDE_FAR }),
        2 => Some(place as f32 * ASIDE_PER_PLACE),
        _ => None,
    }
}

/// A follower's spot beside `at`, the man in front, who goes the way `dir` (unit, x and z): on
/// side 2 along (dir z, -dir x), on side 3 along (-dir z, dir x), `off` aside at his height, when `fits`
/// passes the point a body's radius further out; else, or with no side, on the man himself. Gives
/// the spot and the side kept
pub fn spot(at: V3, dir: [f32; 2], side: u8, off: f32, mut fits: impl FnMut(V3) -> bool) -> (V3, u8) {
    let perp = match side {
        2 => [dir[1], -dir[0]],
        3 => [-dir[1], dir[0]],
        _ => return (at, 1),
    };
    let test = [at[0] + (RADIUS + off) * perp[0], at[1], at[2] + (RADIUS + off) * perp[1]];
    if !fits(test) {
        return (at, 1);
    }
    ([at[0] + off * perp[0], at[1], at[2] + off * perp[1]], side)
}

/// Whether a follower at `me` counts as at `point`, and what is kept for the next tick. While the
/// man he follows is driven by his keys (`driven`) only the distance across counts: within
/// `CLOSE`, or `CLOSE_HELD` when he was there the tick before and is not moving himself
/// (`moving`); that answer is kept. Otherwise within `CLOSE` across and `CLOSE_UP` up, and what was
/// kept stays
pub fn close(me: V3, point: V3, driven: bool, was: bool, moving: bool) -> (bool, bool) {
    let d2 = (point[0] - me[0]).powi(2) + (point[2] - me[2]).powi(2);
    if driven {
        let r = if moving || !was { CLOSE } else { CLOSE_HELD };
        let near = d2 <= r * r;
        return (near, near);
    }
    (d2 < CLOSE * CLOSE && (point[1] - me[1]).abs() < CLOSE_UP, was)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{RoeMode, RoeSpeed};

    #[test]
    fn the_teams_level_is_0_on_recon_1_at_blitz_or_escort_else_2() {
        assert_eq!(team_level(RoeMode::Recon, RoeSpeed::Normal), 0);
        assert_eq!(team_level(RoeMode::Recon, RoeSpeed::Blitz), 0);
        assert_eq!(team_level(RoeMode::Engage, RoeSpeed::Blitz), 1);
        assert_eq!(team_level(RoeMode::Escort, RoeSpeed::Cautious), 1);
        assert_eq!(team_level(RoeMode::Engage, RoeSpeed::Normal), 2);
        assert_eq!(team_level(RoeMode::SilentEngage, RoeSpeed::Cautious), 2);
    }

    #[test]
    fn the_members_take_alternate_sides_down_the_file() {
        // Behind the leader (side 0 asked): side 3, or none for a hostage
        assert_eq!(side(2, 0, false, false), 3);
        assert_eq!(side(2, 0, true, false), 1);
        // Behind a member on side 3: side 2; on side 2: side 3; a followed hostage keeps the side
        assert_eq!(side(2, 3, false, false), 2);
        assert_eq!(side(2, 2, false, false), 3);
        assert_eq!(side(2, 3, false, true), 3);
        assert_eq!(side(2, 2, false, true), 2);
        // No side at level 0, or behind one with none
        assert_eq!(side(0, 3, false, false), 1);
        assert_eq!(side(1, 1, false, false), 1);
    }

    #[test]
    fn the_spot_is_120_or_240_aside_at_level_1_and_index_times_120_at_level_2() {
        assert_eq!(offset(1, 1, false, false), Some(120.0));
        assert_eq!(offset(1, 2, false, false), Some(240.0));
        assert_eq!(offset(1, 3, true, false), Some(120.0));
        assert_eq!(offset(1, 3, false, true), Some(120.0));
        assert_eq!(offset(2, 3, false, false), Some(360.0));
        assert_eq!(offset(0, 3, false, false), None);
    }

    #[test]
    fn the_spot_lies_aside_of_the_way_the_man_in_front_goes_when_the_test_point_passes() {
        let p = [100.0, 50.0, 200.0];
        // Going +z: side 3 is (-dz, dx) = (-1, 0); side 2 is (dz, -dx) = (1, 0)
        let ok = |_: [f32; 3]| true;
        assert_eq!(spot(p, [0.0, 1.0], 3, 120.0, ok), ([-20.0, 50.0, 200.0], 3));
        assert_eq!(spot(p, [0.0, 1.0], 2, 240.0, ok), ([340.0, 50.0, 200.0], 2));
        // The test point is the radius further out
        let mut asked = None;
        let _ = spot(p, [0.0, 1.0], 2, 120.0, |t| { asked = Some(t); true });
        assert_eq!(asked, Some([100.0 + 120.0 + 36.25, 50.0, 200.0]));
        // Refused, or no side: on the man himself, with no side
        assert_eq!(spot(p, [0.0, 1.0], 2, 120.0, |_| false), (p, 1));
        assert_eq!(spot(p, [0.0, 1.0], 1, 120.0, ok), (p, 1));
    }

    #[test]
    fn close_is_120_across_and_180_up_while_he_stands_and_120_then_225_while_he_is_driven() {
        let me = [0.0, 0.0, 0.0];
        // He stands: under 120 across and 180 up
        assert!(close(me, [119.0, 0.0, 0.0], false, false, false).0);
        assert!(!close(me, [120.0, 0.0, 0.0], false, false, false).0);
        assert!(!close(me, [10.0, 180.0, 0.0], false, false, false).0);
        // He is driven: 120 until close, then 225; no height test; my own moving flags keep 120
        assert!(close(me, [120.0, 500.0, 0.0], true, false, false).0);
        assert!(!close(me, [200.0, 0.0, 0.0], true, false, false).0);
        assert!(close(me, [225.0, 0.0, 0.0], true, true, false).0);
        assert!(!close(me, [226.0, 0.0, 0.0], true, true, false).0);
        assert!(!close(me, [200.0, 0.0, 0.0], true, true, true).0);
        // The result is what is kept for the next tick while he is driven
        assert_eq!(close(me, [200.0, 0.0, 0.0], true, true, false), (true, true));
        assert_eq!(close(me, [300.0, 0.0, 0.0], true, true, false), (false, false));
    }
}
