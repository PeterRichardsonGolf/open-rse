//! Ladders. A MAP lists its ladders among its transition lines (the same list as the stairs): a
//! line named for a ladder lies along the top rung, at the floor above's height or up to about
//! 220 over it (cl01's are at the floor, rm05's 100 over). Looking 50 units to either side of
//! the line's middle (as the original does) tells the two sides apart: the higher floor is the
//! one up top, and the foot of the ladder is on the other side, on the lower floor. This module
//! finds each ladder that way and says where a body stands to mount it, how it climbs and where
//! it steps off.

use crate::collision::CollisionWorld;
use crate::map::Map;

type V3 = [f32; 3];

/// How far to either side of the line's middle the floors are sampled: the original's 50
pub const SAMPLE: f32 = 50.0;

/// A transition line longer than this is not a ladder's top rung (the widest ladder in the
/// game's maps is 125 across; a line named for a ladder in cl01 runs 585 along a wall and has
/// no rungs anywhere near it)
pub const MAX_WIDTH: f32 = 150.0;

/// How far above the floor up top the line may lie (the maps' lines run 0 to 220 over it), and
/// how far below it (none seen)
const LINE_ABOVE_FLOOR: f32 = 250.0;
const LINE_BELOW_FLOOR: f32 = 40.0;

/// The least a ladder must climb to count
const MIN_HEIGHT: f32 = 100.0;

/// How far from the line, off the ladder's face, the feet are when on it. The climbing motions
/// hold the hands 33 to 44 units ahead of the feet's spot (36 on average) and the toes up to 36,
/// so with the line along the rungs this puts the hands on them and no limb through them.
pub const STAND: f32 = 38.0;

/// How far over the lip, away from the line, the feet are put when stepping off the top
pub const LANDING: f32 = 45.0;

/// How far from the foot a body steps off the bottom
pub const FOOT: f32 = 50.0;

/// How fast a body climbs (units a second), up or down: the travel of the original's climb
/// motions `cl_up` and `cl_dn` is 1.5505 a frame, and the original plays 32.55 frames a second
pub const SPEED: f32 = UNITS_PER_FRAME * crate::motion::MOTION_FPS;

/// How far the original's climbing cycle moves the body in one of its frames
pub const UNITS_PER_FRAME: f32 = 1.5505;

/// The frame of the climbing cycle (`cl_up` going up, `cl_dn` going down, `frames` long) that goes
/// with feet at height `y`: the cycle loops, one frame for each `UNITS_PER_FRAME` climbed
pub fn climb_frame(y: f32, going_up: bool, frames: f32) -> f32 {
    let at = y / UNITS_PER_FRAME;
    (if going_up { at } else { -at }).rem_euclid(frames.max(1.0))
}

/// The yaw (as a player's look: 0 faces +z, 90 faces -x) of a body on this ladder: toward its face
pub fn face_yaw(out: [f32; 2]) -> f32 {
    out[0].atan2(-out[1]).to_degrees()
}

/// A yaw `weight` of the way from `from` to `to` by the short way round (degrees)
pub fn blend_yaw(from: f32, to: f32, weight: f32) -> f32 {
    let d = (to - from + 180.0).rem_euclid(360.0) - 180.0;
    from + d * weight.clamp(0.0, 1.0)
}

/// How far into the climb a body is, 0 to 1: it turns to the ladder and takes the climbing pose
/// as it mounts, and leaves both as it steps off. `now` is the game time.
pub fn engaged(phase: Phase, now: f32) -> f32 {
    match phase {
        Phase::Mount { start, .. } => ease((now - start) / MOUNT_SECONDS),
        Phase::On { .. } => 1.0,
        Phase::Off { start, .. } => 1.0 - ease((now - start) / DISMOUNT_SECONDS),
    }
}

/// How long into stepping off the climbing pose goes on: after that the body eases into its
/// ordinary pose (the pose blend takes `motion::CROSSFADE_SECONDS`) as it crosses to the floor
pub const OFF_POSE_SECONDS: f32 = 0.25;

/// Whether a body in `phase` at `now` is still in the climbing pose
pub fn climbing_pose(phase: Phase, now: f32) -> bool {
    match phase {
        Phase::Off { start, .. } => now - start < OFF_POSE_SECONDS,
        _ => true,
    }
}

/// How long the body takes to go from where it stands onto the ladder, and from the ladder to
/// the floor beyond (our own; the original plays 1.4 s begin and end motions, which are
/// animation we do not draw)
pub const MOUNT_SECONDS: f32 = 0.5;
pub const DISMOUNT_SECONDS: f32 = 0.6;

/// How far from a ladder's line (across it) and how far to the side of its ends a use press
/// can reach it, and how far above or below the floor at that end the feet may be
pub const REACH: f32 = 110.0;
pub const SIDE_REACH: f32 = 40.0;
pub const FLOOR_SLACK: f32 = 60.0;

/// How far the feet are put below the top when mounting from the top
pub const TOP_ENTRY: f32 = 40.0;

/// Which way up the ladder a use press means to go
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Bottom,
    Top,
}

/// One ladder
#[derive(Clone, Debug)]
pub struct Ladder {
    pub name: String,
    /// The middle of the top rung's line, at the height of the floor above
    pub mid: V3,
    /// The unit step along the line (across the ladder), flat
    pub along: [f32; 2],
    /// The unit step from the line toward the foot, flat: the side a body climbing is on
    pub out: [f32; 2],
    /// How wide it is
    pub width: f32,
    /// The floor at the top and at the foot
    pub top: f32,
    pub bottom: f32,
}

impl Ladder {
    /// Work out a ladder from a transition line (`p1` to `p2`) and a way to find the height of
    /// the highest floor at (x, z) at or below a height. None when the line is not a ladder's.
    pub fn resolve(name: &str, p1: V3, p2: V3, ground: impl Fn(f32, f32, f32) -> Option<f32>) -> Option<Ladder> {
        if !name.to_ascii_lowercase().contains("ladder") {
            return None;
        }
        let (dx, dz) = (p2[0] - p1[0], p2[2] - p1[2]);
        let width = (dx * dx + dz * dz).sqrt();
        if !(1.0..=MAX_WIDTH).contains(&width) || (p1[1] - p2[1]).abs() > 5.0 {
            return None;
        }
        let along = [dx / width, dz / width];
        let side = [-along[1], along[0]];
        let line = (p1[1] + p2[1]) / 2.0;
        let (mx, mz) = ((p1[0] + p2[0]) / 2.0, (p1[2] + p2[2]) / 2.0);
        let sides = [side, [-side[0], -side[1]]];
        // The floor each side has at or below the line (a little over it)
        let floors = sides.map(|s| ground(mx + s[0] * SAMPLE, mz + s[1] * SAMPLE, line + LINE_BELOW_FLOOR));
        // The higher one is up top; with none, or two level, it is no ladder
        let (up, top) = match floors {
            [Some(a), Some(b)] if a >= b => (0, a),
            [Some(_), Some(b)] => (1, b),
            [Some(a), None] => (0, a),
            [None, Some(b)] => (1, b),
            [None, None] => return None,
        };
        if line - top > LINE_ABOVE_FLOOR || top - line > LINE_BELOW_FLOOR {
            return None;
        }
        let out = sides[1 - up];
        let bottom = [SAMPLE, STAND, 2.0 * SAMPLE, 3.0 * SAMPLE]
            .into_iter().find_map(|by| ground(mx + out[0] * by, mz + out[1] * by, top - MIN_HEIGHT))?;
        let mid = [mx, top, mz];
        (top - bottom >= MIN_HEIGHT).then(|| Ladder { name: name.to_string(), mid, along, out, width, top, bottom })
    }

    /// Where the feet are on the ladder at height `y`, a little off the line toward the foot,
    /// at `lateral` along the line (clamped to the ladder's width)
    pub fn stand(&self, y: f32, lateral: f32) -> V3 {
        let half = (self.width / 2.0 - 12.0).max(0.0);
        let l = lateral.clamp(-half, half);
        [self.mid[0] + self.along[0] * l + self.out[0] * STAND, y.clamp(self.bottom, self.top), self.mid[2] + self.along[1] * l + self.out[1] * STAND]
    }

    /// The rooms a body at `feet` on this ladder is in, for deciding whether it shows: the rooms
    /// holding its feet, middle and head, and the ones at the ladder's foot and top. A ladder up
    /// the outside of a building passes through rooms that overlap, and the camera draws only one
    /// of them, so a body in any room along the ladder is shown when that room is.
    pub fn climber_rooms(&self, vis: &crate::visibility::Visibility, map: &Map, feet: V3) -> Vec<u32> {
        let (foot, top) = (self.stand(self.bottom, 0.0), self.stand(self.top, 0.0));
        let mut rooms = Vec::new();
        for (p, up) in [(feet, 10.0), (feet, 100.0), (feet, 170.0), (foot, 10.0), (top, 10.0)] {
            for r in vis.rooms_holding(map, [p[0], p[1] + up, p[2]], None) {
                if !rooms.contains(&r) {
                    rooms.push(r);
                }
            }
        }
        rooms
    }

    /// How far along the line a point is from the middle, and how far it is off it toward the
    /// foot (negative the other way)
    pub fn offsets(&self, at: V3) -> (f32, f32) {
        let (rx, rz) = (at[0] - self.mid[0], at[2] - self.mid[2]);
        (rx * self.along[0] + rz * self.along[1], rx * self.out[0] + rz * self.out[1])
    }

    /// The floor point a body steps off to at the top, and at the foot: `ground` finds a floor
    pub fn exit(&self, end: End, lateral: f32) -> V3 {
        let half = (self.width / 2.0 - 12.0).max(0.0);
        let l = lateral.clamp(-half, half);
        match end {
            End::Top => [self.mid[0] + self.along[0] * l - self.out[0] * LANDING, self.top, self.mid[2] + self.along[1] * l - self.out[1] * LANDING],
            End::Bottom => [self.mid[0] + self.along[0] * l + self.out[0] * FOOT, self.bottom, self.mid[2] + self.along[1] * l + self.out[1] * FOOT],
        }
    }

    /// Whether a body standing at `feet` (on the ground) and looking toward `look` (a flat
    /// unit step) can mount the ladder with a use press, and from which end, with how far it
    /// is from the line
    pub fn reachable(&self, feet: V3, look: [f32; 2]) -> Option<(End, f32)> {
        let (lateral, off) = self.offsets(feet);
        if lateral.abs() > self.width / 2.0 + SIDE_REACH {
            return None;
        }
        // Facing the line: a flat dot of the look against the way to it
        let toward = |sign: f32| (-self.out[0] * sign) * look[0] + (-self.out[1] * sign) * look[1];
        if off > 0.0 && off <= REACH && (feet[1] - self.bottom).abs() <= FLOOR_SLACK && toward(1.0) > 0.5 {
            Some((End::Bottom, off))
        } else if off < 0.0 && -off <= REACH && (feet[1] - self.top).abs() <= FLOOR_SLACK && toward(-1.0) > 0.5 {
            Some((End::Top, -off))
        } else {
            None
        }
    }
}

/// Every ladder of a level: the transition lines named for one, found as `Ladder::resolve` does
pub fn from_map(map: &Map, world: &CollisionWorld) -> Vec<Ladder> {
    map.transitions.transitions.iter().filter_map(|t| {
        let (a, b) = (&t.coords.p1, &t.coords.p2);
        Ladder::resolve(&t.name, [a.x, a.y, a.z], [b.x, b.y, b.z], |x, z, max_y| world.ground_at(x, z, max_y))
    }).collect()
}

/// A body on a ladder
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnLadder {
    pub index: usize,
    pub phase: Phase,
    /// How far along the line the body is, from the middle
    pub lateral: f32,
    /// Whether the body last climbed up (or came on at the foot), for a follower that
    /// wants to know where it is going
    pub going_up: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// Going from `from` onto the ladder at `to`, from time `start`
    Mount { from: V3, to: V3, start: f32 },
    /// Climbing, with the feet at height `y`
    On { y: f32 },
    /// Going from the ladder (`from`) to the floor at `to`
    Off { from: V3, to: V3, start: f32, end: End },
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The point `elapsed` seconds into a trip from `from` to `to` that takes `seconds`
pub fn glide(from: V3, to: V3, elapsed: f32, seconds: f32) -> V3 {
    let t = ease(elapsed / seconds);
    [0, 1, 2].map(|k| from[k] + (to[k] - from[k]) * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_on_a_ladder_faces_the_ladder() {
        // The foot on the +z side: the body looks along -z (yaw 180), as a player at the foot faces
        assert!((face_yaw([0.0, 1.0]).abs() - 180.0).abs() < 1e-3);
        // The foot on the -z side: along +z
        assert!(face_yaw([0.0, -1.0]).abs() < 1e-3);
        // The foot on the +x side: along -x (yaw 90)
        assert!((face_yaw([1.0, 0.0]) - 90.0).abs() < 1e-3);
        // A resolved ladder gives the same
        let l = ladder();
        let yaw = face_yaw(l.out).to_radians();
        let look = [-yaw.sin(), yaw.cos()];
        assert!(look[0].abs() < 1e-3 && look[1] < -0.999, "{look:?}");
    }

    #[test]
    fn the_drawn_yaw_of_a_climber_points_the_model_at_the_rungs_whatever_its_look_or_phase() {
        // The model draws with glRotatef(yaw, 0, 1, 0): its forward (+z) goes to (sin yaw, cos yaw).
        // A body on the ladder (weight 1) is drawn at -face_yaw, whatever it was looking at, for each
        // teammate alike.
        for out in [[0.0, 1.0], [0.0, -1.0], [1.0, 0.0], [-1.0, 0.0], [0.6, 0.8], [-0.28, 0.96]] {
            for look in [0.0f32, 90.0, 180.0, -135.0, 33.0] {
                let drawn = blend_yaw(-look, -face_yaw(out), engaged(Phase::On { y: 0.0 }, 5.0));
                let forward = [drawn.to_radians().sin(), drawn.to_radians().cos()];
                assert!(forward[0] * -out[0] + forward[1] * -out[1] > 0.9999, "out {out:?} look {look}: {forward:?}");
            }
        }
    }

    #[test]
    fn the_turn_to_the_ladder_goes_the_short_way_and_comes_in_with_the_mount() {
        assert!((blend_yaw(350.0, 10.0, 0.5) - 360.0).abs() < 1e-3);
        assert!((blend_yaw(10.0, 350.0, 0.5) - 0.0).abs() < 1e-3);
        assert_eq!(blend_yaw(30.0, 100.0, 0.0), 30.0);
        assert!((blend_yaw(30.0, 100.0, 1.0) - 100.0).abs() < 1e-3);
        let (a, b) = ([0.0; 3], [0.0, 0.0, 40.0]);
        let mount = Phase::Mount { from: a, to: b, start: 10.0 };
        assert_eq!(engaged(mount, 10.0), 0.0);
        assert!(engaged(mount, 10.0 + MOUNT_SECONDS / 2.0) > 0.4 && engaged(mount, 10.0 + MOUNT_SECONDS / 2.0) < 0.6);
        assert_eq!(engaged(mount, 10.0 + MOUNT_SECONDS), 1.0);
        assert_eq!(engaged(Phase::On { y: 5.0 }, 99.0), 1.0);
        let off = Phase::Off { from: b, to: a, start: 20.0, end: End::Top };
        assert_eq!(engaged(off, 20.0), 1.0);
        assert_eq!(engaged(off, 20.0 + DISMOUNT_SECONDS), 0.0);
        // The climbing pose is held to the end of the climb and a little into stepping off
        assert!(climbing_pose(mount, 10.2) && climbing_pose(Phase::On { y: 0.0 }, 5.0));
        assert!(climbing_pose(off, 20.1) && !climbing_pose(off, 20.0 + OFF_POSE_SECONDS + 0.01));
    }

    /// The hands and feet of the climbing motions, in the body's own space (+z ahead), as the
    /// game draws a body (the root's sideways drift is not applied)
    #[test]
    fn the_hands_meet_the_rungs_and_no_limb_goes_through_them() {
        use crate::sim::characters::Characters;
        let Some(chars) = Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let Some(rig) = chars.rig.as_ref() else { return };
        for name in ["cl_up", "cl_dn"] {
            let Some(m) = chars.motions.get(name) else { panic!("no {name}") };
            let (mut hands, mut count, mut deepest) = (0.0f32, 0.0f32, f32::MIN);
            for f in 0..m.frames {
                let (root, rots) = m.sample(f as f32);
                let pose = rig.skeleton.pose([0.0, root[1], 0.0], &rots);
                let at = |n: &str| pose[rig.skeleton.bones.iter().position(|b| b.name == n).unwrap()].pos[2];
                for hand in ["LeftHand", "RightHand"] {
                    hands += at(hand);
                    count += 1.0;
                    deepest = deepest.max(at(hand));
                }
                for foot in ["LeftFoot", "RightFoot"] {
                    deepest = deepest.max(at(foot));
                }
            }
            // The rungs are on the line, and the body stands STAND from it: the hands grip them
            // on average, and nothing reaches more than a hand's depth past them
            assert!((hands / count - STAND).abs() < 4.0, "{name}: hands at {} for a stand of {STAND}", hands / count);
            assert!(deepest <= STAND + 8.0, "{name}: a limb reaches {deepest} for a stand of {STAND}");
        }
    }

    // cl01's first ladder runs up the outside of the main building, through room 1 at its foot and
    // top and room 107 (which overlaps it) over the middle of the climb. The camera draws room 1
    // only. Testing the room at the feet alone hid a climber for the 6 seconds it was in 107.
    #[test]
    fn a_climber_shows_all_the_way_up_a_ladder_through_overlapping_rooms() {
        let path = std::path::Path::new("data/map/cl01/cl01.map");
        if !path.exists() {
            return;
        }
        let level = crate::map::read(path).expect("cl01 loads");
        let world = CollisionWorld::from_map(&level, crate::collision::Params::default());
        let vis = crate::visibility::Visibility::new(&level);
        let ladders = from_map(&level, &world);
        let l = ladders.iter().find(|l| l.name.ends_with("_2.5ladder")).expect("the first ladder");
        let drawn = [1u32];
        let (mut y, mut hidden_by_feet, mut hidden) = (l.bottom, 0, 0);
        while y < l.top {
            let feet = l.stand(y, 0.0);
            if !vis.rooms_holding(&level, [feet[0], feet[1] + 10.0, feet[2]], None).iter().any(|r| drawn.contains(r)) {
                hidden_by_feet += 1;
            }
            if !l.climber_rooms(&vis, &level, feet).iter().any(|r| drawn.contains(r)) {
                hidden += 1;
            }
            y += 5.0;
        }
        assert!(hidden_by_feet > 20, "the old test hid the climber for {hidden_by_feet} of its heights");
        assert_eq!(hidden, 0, "a climber hidden at {hidden} heights");
    }

    #[test]
    fn the_climbing_cycle_follows_the_height_and_loops() {
        assert_eq!(climb_frame(0.0, true, 20.0), 0.0);
        assert!((climb_frame(UNITS_PER_FRAME * 5.0, true, 20.0) - 5.0).abs() < 1e-3);
        // Down, it runs forward as the feet go lower
        assert!((climb_frame(-UNITS_PER_FRAME * 5.0, false, 20.0) - 5.0).abs() < 1e-3);
        assert!(climb_frame(UNITS_PER_FRAME * 25.0, true, 20.0) < 20.0);
    }

    /// A wall along x at z = 0: a roof at 300 behind it (z < 0), the ground at 0 in front
    fn ground(x: f32, z: f32, max_y: f32) -> Option<f32> {
        let _ = x;
        [if z < 0.0 { Some(300.0) } else { None }, Some(0.0)].into_iter().flatten().filter(|y| *y <= max_y).max_by(f32::total_cmp)
    }

    fn ladder() -> Ladder {
        Ladder::resolve("shermantransition01_2.5ladder", [60.0, 301.0, 0.0], [0.0, 301.0, 0.0], ground).expect("a ladder")
    }

    #[test]
    fn a_ladder_is_found_by_its_name_and_the_floors_to_either_side_of_its_line() {
        let l = ladder();
        assert_eq!((l.top, l.bottom), (300.0, 0.0));
        // The foot is on the side that has no floor up top
        assert!(l.out[1] > 0.99 && l.out[0].abs() < 0.01, "{:?}", l.out);
        // The same line given the other way round is the same ladder
        let flipped = Ladder::resolve("shermantransition01_2.5ladder", [0.0, 301.0, 0.0], [60.0, 301.0, 0.0], ground).unwrap();
        assert!(flipped.out[1] > 0.99, "{:?}", flipped.out);
        assert!((l.mid[0] - 30.0).abs() < 1e-3 && (l.width - 60.0).abs() < 1e-3);
    }

    #[test]
    fn a_line_lying_up_to_220_over_the_floor_up_top_is_the_same_ladder_with_the_floor_as_its_top() {
        // rm05's and cl03's lines lie 100 and 220 over the floor they climb to
        for over in [100.0, 220.0] {
            let l = Ladder::resolve("shermantransition304_2.5ladder", [60.0, 300.0 + over, 0.0], [0.0, 300.0 + over, 0.0], ground).expect("a ladder");
            assert_eq!((l.top, l.bottom, l.mid[1]), (300.0, 0.0, 300.0), "{over} over");
        }
        // Too far over, or under, the floor is not the same thing
        assert!(Ladder::resolve("x_ladder", [60.0, 600.0, 0.0], [0.0, 600.0, 0.0], ground).is_none());
        assert!(Ladder::resolve("x_ladder", [60.0, 200.0, 0.0], [0.0, 200.0, 0.0], ground).is_none());
    }

    #[test]
    fn a_stair_a_wide_line_or_a_line_with_floor_on_both_sides_is_not_a_ladder() {
        let line = |name: &str, a: V3, b: V3, g: &dyn Fn(f32, f32, f32) -> Option<f32>| Ladder::resolve(name, a, b, g);
        assert!(line("shermantransition109_1.49", [60.0, 301.0, 0.0], [0.0, 301.0, 0.0], &ground).is_none());
        assert!(line("x_ladder", [585.0, 301.0, 0.0], [0.0, 301.0, 0.0], &ground).is_none());
        // Floor on both sides at the line's height
        assert!(line("x_ladder", [60.0, 301.0, 0.0], [0.0, 301.0, 0.0], &|_, _, max_y| Some(300.0f32).filter(|y| *y <= max_y)).is_none());
        // Floor on neither
        assert!(line("x_ladder", [60.0, 301.0, 0.0], [0.0, 301.0, 0.0], &|_, _, _| None).is_none());
        // A drop too short for a ladder
        assert!(line("x_ladder", [60.0, 50.0, 0.0], [0.0, 50.0, 0.0], &|_, z, max_y| [if z < 0.0 { Some(50.0) } else { None }, Some(0.0)].into_iter().flatten().filter(|y| *y <= max_y).max_by(f32::total_cmp)).is_none());
    }

    #[test]
    fn a_use_press_reaches_the_foot_or_the_top_when_facing_the_ladder() {
        let l = ladder();
        // Facing -z (toward the wall) at the foot, 80 out
        assert_eq!(l.reachable([30.0, 0.0, 80.0], [0.0, -1.0]).map(|r| r.0), Some(End::Bottom));
        // Facing away from it, too far, or on the wrong floor: no
        assert!(l.reachable([30.0, 0.0, 80.0], [0.0, 1.0]).is_none());
        assert!(l.reachable([30.0, 0.0, 200.0], [0.0, -1.0]).is_none());
        assert!(l.reachable([30.0, 150.0, 80.0], [0.0, -1.0]).is_none());
        // Beside it
        assert!(l.reachable([200.0, 0.0, 80.0], [0.0, -1.0]).is_none());
        // On the roof, 60 back from the lip, facing the drop
        assert_eq!(l.reachable([30.0, 300.0, -60.0], [0.0, 1.0]).map(|r| r.0), Some(End::Top));
        assert!(l.reachable([30.0, 300.0, -60.0], [0.0, -1.0]).is_none());
    }

    /// cl01's ladders, or None without the game data
    fn cl01() -> Option<Vec<Ladder>> {
        let path = std::path::Path::new("data/map/cl01/cl01.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return None;
        }
        let level = crate::map::read(path).expect("cl01 loads");
        let world = CollisionWorld::from_map(&level, crate::collision::Params::default());
        Some(from_map(&level, &world))
    }

    // cl01's transition list has three lines named for ladders. Two run along the top rung of
    // the ladders up the west side of the main building (rungs: material ladderrungs, x 24376 to
    // 24438, z 33792 to 33795 and 33055 to 33058, from y 32669 to 33369 and 33338 to 33709), the
    // first from the ground to the roof of the second floor (the third planning level, 33336.8),
    // the second on up to the fourth planning level's roof (33677.0). The third, "1.6ladder", is
    // 585 long and has no rungs near it.
    #[test]
    fn cl01_has_its_two_ladders_up_the_west_side_of_the_main_building() {
        let Some(ladders) = cl01() else { return };
        assert_eq!(ladders.len(), 2, "{:?}", ladders.iter().map(|l| &l.name).collect::<Vec<_>>());
        let low = ladders.iter().find(|l| l.name.ends_with("_2.5ladder")).expect("the ground to the second roof");
        let high = ladders.iter().find(|l| l.name.ends_with("_3.5ladder")).expect("the second roof to the third");
        assert!((low.mid[0] - 24407.0).abs() < 2.0 && (low.mid[2] - 33795.4).abs() < 2.0 && (low.width - 62.0).abs() < 1.0, "{low:?}");
        assert!((low.top - 33337.0).abs() < 4.0 && (low.bottom - 32668.0).abs() < 4.0, "{low:?}");
        assert!(low.out[1] > 0.99, "the foot is on the +z side: {:?}", low.out);
        assert!((high.mid[2] - 33054.6).abs() < 2.0 && (high.top - 33677.0).abs() < 2.0 && (high.bottom - 33337.0).abs() < 4.0, "{high:?}");
        assert!(high.out[1] < -0.99, "the foot is on the -z side: {:?}", high.out);
    }

    #[test]
    fn the_climb_runs_at_the_speed_of_the_originals_climb_motion() {
        assert!((SPEED - 50.47).abs() < 0.1, "{SPEED}");
    }

    #[test]
    fn the_body_stands_a_little_off_the_line_and_steps_off_onto_each_floor() {
        let l = ladder();
        let s = l.stand(120.0, 0.0);
        assert!((s[2] - STAND).abs() < 1e-3 && s[1] == 120.0);
        assert!(l.stand(999.0, 0.0)[1] == l.top && l.stand(-9.0, 0.0)[1] == l.bottom);
        // The way off the top is back from the lip, onto the roof, and the way off the foot is out in front
        assert!(l.exit(End::Top, 0.0)[2] < 0.0 && l.exit(End::Bottom, 0.0)[2] > STAND);
        // Away from the sides, a clamped place along the line
        assert!((l.stand(0.0, 500.0)[0] - (l.mid[0] + l.along[0] * (l.width / 2.0 - 12.0))).abs() < 1e-3);
    }
}
