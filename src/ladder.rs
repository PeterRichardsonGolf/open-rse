//! Ladders. Two ways of finding them, one for each version of the rule.
//!
//! As the game's files have it (`Ladder::from_wall`, `from_walls`): a ladder is a wall strip that
//! the level's `.sht` flags as one (`sht::Wall`), of any length. A body mounts it where it
//! stands along it (kept a body's radius from each end), stands a little off its face, climbs
//! until the strip's top is under 127 above its feet or the strip ends, and goes down until its
//! feet are under 40 above the floor. A use press is never refused for another body being on the
//! strip; a team's follower waits behind the one ahead until he has stepped off.
//! The transition lines named for a ladder are only ways for the walking graph to cross.
//!
//! As recordings before version 26 have it (`Ladder::resolve`, `from_map`): a MAP lists its
//! ladders among its transition lines (the same list as the stairs): a line named for a ladder
//! lies along the top rung, at the floor above's height or up to about 220 over it (cl01's are at
//! the floor, rm05's 100 over). Looking 50 units to either side of the line's middle (as the
//! original does) tells the two sides apart: the higher floor is the one up top, and the foot of
//! the ladder is on the other side, on the lower floor. Lines wider than `MAX_WIDTH` are left
//! out, and a body stands at `STAND` from the line, one ladder to a body at a time. This module
//! finds each ladder that way and says where a body stands to mount it, how it climbs and where
//! it steps off.

use crate::collision::CollisionWorld;
use crate::level::Level;
use crate::map::Map;

type V3 = [f32; 3];

/// How far to either side of the line's middle the floors are sampled: the original's 50
pub const SAMPLE: f32 = 50.0;

/// A transition line longer than this is not taken for a ladder's top rung by the rule of the
/// recordings before version 26 (the ladders that file's rule finds are at most 125 across; a
/// wider ladder, such as cl01's trellis, is a wall strip: see `Ladder::from_wall`)
pub const MAX_WIDTH: f32 = 150.0;

/// The body radius the wall strip rule goes by: how near an end of the strip a body mounts, and
/// the reach of a use press is one and a half of it. It is the original's body radius, a value of
/// its body object (our own body's radius, `collision::Params::radius`, is 30): not yet read from
/// a file, an open item.
pub const WALL_RADIUS: f32 = 36.25;
pub const WALL_REACH: f32 = 1.5 * WALL_RADIUS;
/// How far out from the strip's face a body stands on it, mounting from the foot
pub const WALL_STAND: f32 = 22.5;
/// How far behind the strip, over its top, a body is put when it mounts from the top
pub const WALL_TOP_BEHIND: f32 = 35.0;
/// A climb up ends when the strip's top is under this above the feet
pub const WALL_CLIMB_END: f32 = 127.0;
/// A climb down ends when the feet are under this above the floor
pub const WALL_FOOT_END: f32 = 40.0;
/// How far above the feet the floor under a climber is looked for, each tick (the probe the original
/// makes for a climb down)
pub const WALL_FLOOR_PROBE: f32 = 175.0;
/// How far the motion that steps off the top (`ed_cl_up`) carries the body ahead, toward the strip,
/// from where it hangs. The value is the motion file's (see `StripMotions`); this one is used only
/// when no character files are loaded, and is the file's own number (44 frames of 1.38), to be
/// dropped when a fallback is no longer wanted.
const WALL_STEP_OFF_AHEAD_FALLBACK: f32 = 1.38 * 44.0;
/// How far off a wall strip a body goes to press use there, so that stopping a little short of the
/// spot still leaves the strip within a use press's reach (ours)
pub const WALL_APPROACH: f32 = 20.0;
/// A strip whose top is no more than this under the feet is still reached
const WALL_TOP_SLACK: f32 = 5.0;
/// A strip's foot floor is looked for this far over its lowest point (ours)
const WALL_FOOT_SLACK: f32 = 60.0;
/// The floor over the lip is looked for this far over the strip's top (ours)
const WALL_LIP_SLACK: f32 = 20.0;
/// A strip shorter than this has no length to speak of: it is mounted at its one place (ours)
const WALL_LEAST: f32 = 1.0;
/// A transition line named for a ladder joins the walk grid to a strip when its middle is within
/// this far of the strip along the floor, and at a height the strip spans (ours: the original
/// has the AI cross a ladder where its link meets it, with no distance of its own)
pub const LINK_REACH: f32 = 60.0;
/// How far over a strip's top a ladder line may lie and still meet it (ours: cl13's line lies 300
/// over its strip's top, the lines of the other levels 0 to 220 over the floor they climb to)
const LINK_ABOVE: f32 = 400.0;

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
pub const SPEED: f32 = UNITS_PER_FRAME * crate::motion::OLD_MOTION_FPS;

/// What the climbing motion's frame period is multiplied by while the run key is held: the
/// original shortens each frame to six tenths, so the motion, and the body with it, goes
/// 1 / 0.6 times as fast
pub const RUN_PERIOD: f32 = 0.6;

/// How fast a body climbs (units a second) with the run key held or not
pub fn speed(running: bool) -> f32 {
    if running { SPEED / RUN_PERIOD } else { SPEED }
}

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
        Phase::On { .. } | Phase::Stow { .. } | Phase::Begin { .. } | Phase::Moving { .. } | Phase::End { .. } | Phase::StepOff { .. } => 1.0,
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
        // He puts away what he holds standing, before the begin motion takes his body
        Phase::Stow { .. } => false,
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
    /// The floor at the top and at the foot. For a ladder of a wall strip `top` is the height of
    /// the feet at which a climb up ends (the strip's top less 127), and the floor over the
    /// lip is `top_floor`
    pub top: f32,
    pub bottom: f32,
    /// The floor a body steps off onto at the top
    pub top_floor: f32,
    /// The wall strip this ladder is, when it is one; none for a ladder of a transition line
    pub strip: Option<Strip>,
    /// Whether the walk grid crosses it: a line's ladder always; a wall strip only where a
    /// transition line named for a ladder meets it (`LINK_REACH`). The others are for a use press.
    pub linked: bool,
}

/// What a ladder of a wall strip keeps of it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    /// The lowest and the highest point of the strip
    pub low: f32,
    pub high: f32,
    /// The height of the body that presses use
    pub body_height: f32,
    /// How far behind the strip a body lands on its top, from the step-off motion's travel
    pub landing: f32,
    /// How far down the mount from the top takes the body, from that motion's travel
    pub mount_drop: f32,
}

/// What the climbing motions of the character files give a wall ladder: the travel of the motion
/// that steps off the top, and of the one that mounts from the top
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StripMotions {
    /// How far ahead (toward the strip) `ed_cl_up` carries the body
    pub step_off_ahead: f32,
    /// How far down `bg_cl_dn` takes it
    pub mount_drop: f32,
}

impl StripMotions {
    /// With no character files: the step off as its motion has it, and a mount from the top that
    /// takes the body no lower than it was
    pub fn fallback() -> StripMotions {
        StripMotions { step_off_ahead: WALL_STEP_OFF_AHEAD_FALLBACK, mount_drop: 0.0 }
    }

    /// The travel of `ed_cl_up` and `bg_cl_dn`, read from the game's motion files: each frame's
    /// root travel over all its frames. A file that is missing gives its fallback.
    pub fn from_files() -> StripMotions {
        let travel = |name: &str, axis: usize| crate::sim::characters::load_motion(name).map(|m| (m.velocity[axis] * m.frames as f32).abs());
        let fallback = StripMotions::fallback();
        StripMotions { step_off_ahead: travel("ed_cl_up", 2).unwrap_or(fallback.step_off_ahead), mount_drop: travel("bg_cl_dn", 1).unwrap_or(fallback.mount_drop) }
    }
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
        (top - bottom >= MIN_HEIGHT).then(|| Ladder { name: name.to_string(), mid, along, out, width, top, bottom, top_floor: top, strip: None, linked: true })
    }

    /// A ladder from a wall strip the level's file flags as a ladder (`sht::Wall`), of any length:
    /// the line's middle, the foot side the file gives, the floor at the foot and the floor over
    /// the lip (`ground` finds the highest floor at (x, z) at or below a height). `body_height` is
    /// the climber's height; `motions` the travel of the climbing motions. A strip with no length is
    /// mounted at its one place; one with no foot side given has the side to the right of its
    /// direction (ours). None only for one with neither a length nor a foot side.
    pub fn from_wall(name: &str, wall: &crate::sht::Wall, body_height: f32, motions: StripMotions, linked: bool, ground: impl Fn(f32, f32, f32) -> Option<f32>) -> Option<Ladder> {
        let (dx, dz) = (wall.to[0] - wall.from[0], wall.to[1] - wall.from[1]);
        let length = (dx * dx + dz * dz).sqrt();
        let normal = (wall.normal[0].powi(2) + wall.normal[1].powi(2)).sqrt();
        let (along, out, width) = match (length >= WALL_LEAST, normal >= 0.5) {
            (true, true) => ([dx / length, dz / length], [wall.normal[0] / normal, wall.normal[1] / normal], length),
            (true, false) => ([dx / length, dz / length], [dz / length, -dx / length], length),
            (false, true) => {
                let out = [wall.normal[0] / normal, wall.normal[1] / normal];
                ([-out[1], out[0]], out, 0.0)
            }
            (false, false) => return None,
        };
        let (mx, mz) = ((wall.from[0] + wall.to[0]) / 2.0, (wall.from[1] + wall.to[1]) / 2.0);
        let landing = motions.step_off_ahead - WALL_STAND;
        let bottom = ground(mx + out[0] * WALL_STAND, mz + out[1] * WALL_STAND, wall.bottom + WALL_FOOT_SLACK).unwrap_or(wall.bottom);
        let top = (wall.top - WALL_CLIMB_END).max(bottom);
        let top_floor = ground(mx - out[0] * landing, mz - out[1] * landing, wall.top + WALL_LIP_SLACK).filter(|f| *f >= bottom).unwrap_or(wall.top);
        Some(Ladder {
            name: name.to_string(), mid: [mx, top, mz], along, out, width, top, bottom, top_floor,
            strip: Some(Strip { low: wall.bottom, high: wall.top, body_height, landing, mount_drop: motions.mount_drop }),
            linked,
        })
    }

    /// How far out from the ladder's line the feet are on it
    pub fn stand_off(&self) -> f32 {
        if self.strip.is_some() { WALL_STAND } else { STAND }
    }

    /// How near an end of the ladder's line a body is kept on it
    fn end_margin(&self) -> f32 {
        if self.strip.is_some() { WALL_RADIUS } else { 12.0 }
    }

    /// The highest the feet may be on the ladder
    pub fn ceiling(&self) -> f32 {
        self.strip.map_or(self.top, |s| s.high.max(self.top))
    }

    /// How far along the line from its middle a body at `feet` mounts: a wall strip is mounted
    /// where the body is, but not nearer an end than a body's radius (a strip shorter than two
    /// radii in the middle); a line's ladder at the body's own place along it
    pub fn mount_lateral(&self, feet: V3) -> f32 {
        let (along, _) = self.offsets(feet);
        if self.strip.is_none() {
            return along;
        }
        let half = (self.width / 2.0 - WALL_RADIUS).max(0.0);
        along.clamp(-half, half)
    }

    /// Where the feet are on the ladder at height `y`, a little off the line toward the foot,
    /// at `lateral` along the line (clamped to the ladder's width)
    pub fn stand(&self, y: f32, lateral: f32) -> V3 {
        let half = (self.width / 2.0 - self.end_margin()).max(0.0);
        let l = lateral.clamp(-half, half);
        let out = self.stand_off();
        [self.mid[0] + self.along[0] * l + self.out[0] * out, y.clamp(self.bottom, self.ceiling()), self.mid[2] + self.along[1] * l + self.out[1] * out]
    }

    /// The rooms a body at `feet` on this ladder is in, for deciding whether it shows: the rooms
    /// holding its feet, middle and head, and the ones at the ladder's foot and top. A ladder up
    /// the outside of a building passes through rooms that overlap, and the camera draws only one
    /// of them, so a body in any room along the ladder is shown when that room is.
    pub fn climber_rooms(&self, vis: &crate::visibility::Visibility, map: &dyn crate::level::Level, feet: V3) -> Vec<u32> {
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
        let half = (self.width / 2.0 - self.end_margin()).max(0.0);
        let l = lateral.clamp(-half, half);
        let behind = self.strip.map_or(LANDING, |s| s.landing);
        match end {
            End::Top => [self.mid[0] + self.along[0] * l - self.out[0] * behind, self.top_floor, self.mid[2] + self.along[1] * l - self.out[1] * behind],
            End::Bottom => [self.mid[0] + self.along[0] * l + self.out[0] * FOOT, self.bottom, self.mid[2] + self.along[1] * l + self.out[1] * FOOT],
        }
    }

    /// Where a body walking to mount the ladder from `end` goes to press use: the way off at that
    /// end for a line's ladder; for a wall strip, close enough to it that a stop short of the spot
    /// is still within a press's reach
    pub fn mount_spot(&self, end: End) -> V3 {
        if self.strip.is_none() {
            return self.exit(end, 0.0);
        }
        match end {
            End::Bottom => [self.mid[0] + self.out[0] * WALL_APPROACH, self.bottom, self.mid[2] + self.out[1] * WALL_APPROACH],
            End::Top => [self.mid[0] - self.out[0] * WALL_APPROACH, self.top_floor, self.mid[2] - self.out[1] * WALL_APPROACH],
        }
    }

    /// Whether a body standing at `feet` (on the ground) and looking toward `look` (a flat
    /// unit step) can mount the ladder with a use press, and from which end, with how far it
    /// is from the line
    pub fn reachable(&self, feet: V3, look: [f32; 2]) -> Option<(End, f32)> {
        if let Some(strip) = self.strip {
            return self.reachable_strip(strip, feet);
        }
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

impl Ladder {
    /// A wall strip is mounted by a use press with the strip within `WALL_REACH` of the feet,
    /// whichever way the body looks, if the strip is at the feet's height (its lowest point under
    /// the head and its highest not under the feet). A strip that reaches over the head is mounted
    /// from the foot, and only by a body on the foot side; one that does not, from the top.
    /// Returns the end and how far the strip is.
    fn reachable_strip(&self, strip: Strip, feet: V3) -> Option<(End, f32)> {
        let y = feet[1] - 10.0;
        if !(strip.low < y + strip.body_height && strip.high + WALL_TOP_SLACK >= y) {
            return None;
        }
        let (along, off) = self.offsets(feet);
        let past_end = (along.abs() - self.width / 2.0).max(0.0);
        let near = (past_end * past_end + off * off).sqrt();
        if near > WALL_REACH {
            return None;
        }
        if strip.high >= y + strip.body_height {
            (off >= 0.0).then_some((End::Bottom, near))
        } else {
            Some((End::Top, near))
        }
    }
}

/// The ladders a level's wall strips make, and how many strips made none
#[derive(Clone, Debug, Default)]
pub struct Walls {
    pub ladders: Vec<Ladder>,
    /// Strips listed again (the same line and height in another room's records) that were joined to
    /// the one before
    pub merged: usize,
    /// Strips with no length and no foot side, which have no place to stand
    pub dropped: usize,
}

/// The middles of a map's transition lines named for a ladder, at their mean height
pub fn ladder_lines(map: &dyn Level) -> Vec<V3> {
    map.transitions().iter().filter(|t| t.name.to_ascii_lowercase().contains("ladder"))
        .map(|t| [(t.coords.p1.x + t.coords.p2.x) / 2.0, (t.coords.p1.y + t.coords.p2.y) / 2.0, (t.coords.p1.z + t.coords.p2.z) / 2.0]).collect()
}

/// Whether a ladder line whose middle is `at` meets `wall` (see `LINK_REACH`)
fn meets(wall: &crate::sht::Wall, at: V3) -> bool {
    let (dx, dz) = (wall.to[0] - wall.from[0], wall.to[1] - wall.from[1]);
    let len2 = dx * dx + dz * dz;
    let t = if len2 > 0.0 { (((at[0] - wall.from[0]) * dx + (at[2] - wall.from[1]) * dz) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (px, pz) = (wall.from[0] + dx * t, wall.from[1] + dz * t);
    let across = ((at[0] - px).powi(2) + (at[2] - pz).powi(2)).sqrt();
    across <= LINK_REACH && at[1] >= wall.bottom - WALL_FOOT_SLACK && at[1] <= wall.top + LINK_ABOVE
}

/// Every ladder of a level from its `.sht`'s ladder wall strips (`from_wall`): `ground` finds the
/// highest floor at (x, z) at or below a height; `lines` are the middles of the map's ladder lines
/// (`ladder_lines`), which decide which strips the walk grid crosses. Named for the room and the
/// place of the strip. A strip listed in two rooms is one ladder.
pub fn from_walls(sht: &crate::sht::Sht, body_height: f32, motions: StripMotions, lines: &[V3], ground: impl Fn(f32, f32, f32) -> Option<f32>) -> Walls {
    let mut out = Walls::default();
    let mut seen: Vec<(i64, i64, i64, i64, i64, i64)> = Vec::new();
    for (room, wall) in sht.ladder_walls() {
        let q = |v: f32| (v * 2.0).round() as i64;
        let ends = [(q(wall.from[0]), q(wall.from[1])), (q(wall.to[0]), q(wall.to[1]))];
        let (a, b) = if ends[0] <= ends[1] { (ends[0], ends[1]) } else { (ends[1], ends[0]) };
        let key = (a.0, a.1, b.0, b.1, q(wall.bottom), q(wall.top));
        if seen.contains(&key) {
            out.merged += 1;
            continue;
        }
        seen.push(key);
        let name = format!("wall{}_{}ladder_{:.0}_{:.0}", sht.rooms[room].name, room, (wall.from[0] + wall.to[0]) / 2.0, (wall.from[1] + wall.to[1]) / 2.0);
        let linked = lines.iter().any(|&at| meets(wall, at));
        match Ladder::from_wall(&name, wall, body_height, motions, linked, &ground) {
            Some(l) => out.ladders.push(l),
            None => out.dropped += 1,
        }
    }
    out
}

/// Every ladder of a level: the transition lines named for one, found as `Ladder::resolve` does
pub fn from_map(map: &dyn Level, world: &CollisionWorld) -> Vec<Ladder> {
    map.ladders(&|x, z, max_y| world.ground_at(x, z, max_y))
}

/// The ladders of a `.map`'s transition lines
pub(crate) fn read_ladders(map: &Map, ground: &dyn Fn(f32, f32, f32) -> Option<f32>) -> Vec<Ladder> {
    map.transitions.transitions.iter().filter_map(|t| {
        let (a, b) = (&t.coords.p1, &t.coords.p2);
        Ladder::resolve(&t.name, [a.x, a.y, a.z], [b.x, b.y, b.z], ground)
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
    /// Under `Sim::ladder_motions`: at his place on the wall, putting away what he holds until `until`
    Stow { end: End, at: V3, until: f32 },
    /// The begin motion from `end`, started at `start` with the feet at `base`
    Begin { end: End, base: V3, start: f32 },
    /// The climbing cycle at feet height `y`, a frame lasting `period` seconds: longer and longer once neither way is held
    Moving { y: f32, period: f32 },
    /// The end motion at `end`
    End { end: End, base: V3, start: f32 },
    /// Let go: the motion that steps off the ladder, before the fall
    StepOff { base: V3, start: f32 },
}

impl Phase {
    /// The height of the feet while he climbs or hangs
    pub fn height(self) -> Option<f32> {
        match self {
            Phase::On { y } | Phase::Moving { y, .. } => Some(y),
            _ => None,
        }
    }
}

/// The seconds a frame of the climbing cycle lasts as the original starts it
pub const CYCLE_PERIOD: f32 = 1.0 / 30.0;
/// With neither way held the frame's time is multiplied by this at each of the original's ticks
pub const SLOW_STEP: f32 = 1.1;
/// The ticks a second that slowing is counted at: the original's usual rate
pub const SLOW_RATE: f32 = 30.0;
/// A frame lasting this long ends the climb in a hang
pub const HUNG_PERIOD: f32 = 1.0;
/// A begin motion ends this many frames before its last
pub const BEGIN_SHORT: f32 = 5.0;
/// The ladder is over this many frames before an end motion's last
pub const END_SHORT: f32 = 3.0;

/// A motion's length and how far its root goes each frame, as its file has them
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Travel {
    pub frames: f32,
    /// x, y up, z ahead, a frame
    pub velocity: [f32; 3],
    /// The frames a second it plays at (`crate::motion::rate`)
    pub fps: f32,
}

impl Travel {
    /// The seconds it plays, ended `short` frames before its last
    pub fn seconds(&self, short: f32) -> f32 {
        (self.frames - short).max(0.0) / self.fps
    }

    /// Where the feet are `elapsed` seconds into it, from `base`, facing the ladder whose foot side is `out`: up and down
    /// by its root, and level (along the facing) only where `level`
    pub fn at(&self, base: V3, out: [f32; 2], elapsed: f32, short: f32, level: bool) -> V3 {
        let f = (elapsed.min(self.seconds(short)) * self.fps).max(0.0);
        let ahead = if level { self.velocity[2] * f } else { 0.0 };
        [base[0] - out[0] * ahead, base[1] + self.velocity[1] * f, base[2] - out[1] * ahead]
    }
}

/// The original's motions that get a body on and off a ladder
#[derive(Clone, Copy, Debug)]
pub struct LadderMotions {
    pub begin_up: Travel,
    pub begin_down: Travel,
    pub end_up: Travel,
    pub end_down: Travel,
    pub step_off: Travel,
}

impl LadderMotions {
    /// Read once from the game's motion files, at the frames a second of `clock` (`crate::motion::rate`); none where one
    /// is missing
    pub fn get(clock: bool) -> Option<&'static LadderMotions> {
        static MOTIONS: [std::sync::OnceLock<Option<LadderMotions>>; 2] = [std::sync::OnceLock::new(), std::sync::OnceLock::new()];
        MOTIONS[usize::from(clock)].get_or_init(|| {
            let fps = crate::motion::rate(clock);
            let travel = |name: &str| crate::sim::characters::load_motion(name).map(|m| Travel { frames: m.frames as f32, velocity: m.velocity, fps });
            Some(LadderMotions { begin_up: travel("bg_cl_up")?, begin_down: travel("bg_cl_dn")?, end_up: travel("ed_cl_up")?, end_down: travel("ed_cl_dn")?, step_off: travel("step_off")? })
        }).as_ref()
    }

    pub fn begin(&self, end: End) -> Travel {
        match end {
            End::Bottom => self.begin_up,
            End::Top => self.begin_down,
        }
    }

    /// The end motion at `end`
    pub fn end(&self, end: End) -> Travel {
        match end {
            End::Bottom => self.end_down,
            End::Top => self.end_up,
        }
    }
}

/// The motion a body on a ladder is posed in at `now` and the frame of it (none: by the height of its feet): none while he puts his item
/// away or glides on or off
pub fn pose_of(on: OnLadder, now: f32, clock: bool) -> Option<(&'static str, Option<f32>)> {
    let frame = |start: f32| Some((now - start).max(0.0) * crate::motion::rate(clock));
    match on.phase {
        Phase::Stow { .. } => None,
        Phase::Begin { end, start, .. } => Some((if end == End::Bottom { "bg_cl_up" } else { "bg_cl_dn" }, frame(start))),
        Phase::End { end, start, .. } => Some((if end == End::Top { "ed_cl_up" } else { "ed_cl_dn" }, frame(start))),
        Phase::StepOff { start, .. } => Some(("step_off", frame(start))),
        // The climbing cycle goes by the height of the feet (`climb_frame`)
        phase => climbing_pose(phase, now).then_some((if on.going_up { "cl_up" } else { "cl_dn" }, None)),
    }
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

    #[test]
    fn holding_run_plays_the_climb_motion_one_and_two_thirds_times_as_fast() {
        assert_eq!(speed(false), SPEED);
        assert!((speed(true) / SPEED - 1.0 / 0.6).abs() < 1e-4, "{}", speed(true));
        assert!((speed(true) - 84.1).abs() < 0.3, "{}", speed(true));
        // The cycle's frame follows the height, so a second of running climbs 1/0.6 as many
        // frames as a second of walking
        let frames = |running: bool| climb_frame(speed(running), true, 1000.0);
        assert!((frames(false) - crate::motion::OLD_MOTION_FPS).abs() < 0.01, "{}", frames(false));
        assert!((frames(true) / frames(false) - 1.0 / 0.6).abs() < 1e-3, "{} against {}", frames(true), frames(false));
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

    /// A wall strip 600 long along x at z 0, from y 100 to 800, its foot side +z, the floor at the
    /// foot at 0 and a roof at 300 behind it (z under 0)
    fn strip() -> crate::sht::Wall {
        crate::sht::Wall { flags: 0x5001, bottom: 100.0, top: 800.0, from: [-300.0, 0.0], to: [300.0, 0.0], normal: [0.0, 1.0] }
    }

    fn walled() -> Ladder {
        Ladder::from_wall("wall", &strip(), 180.0, StripMotions::fallback(), true, ground).expect("a ladder")
    }

    #[test]
    fn a_wall_strip_is_a_ladder_of_any_length_climbed_until_its_top_is_127_over_the_feet() {
        let l = walled();
        assert_eq!(l.width, 600.0);
        assert_eq!((l.bottom, l.top), (0.0, 800.0 - 127.0));
        // The roof behind it is the floor stepped off onto
        assert_eq!(l.top_floor, 300.0);
        assert!(l.out[1] > 0.99 && l.out[0].abs() < 1e-6, "{:?}", l.out);
        // A line of the same length is not a ladder by the older rule, a strip with no length is none
        assert!(Ladder::resolve("x_ladder", [600.0, 301.0, 0.0], [0.0, 301.0, 0.0], ground).is_none());
        // A strip with no length is mounted at its one place; one with no foot side has the side to the
        // right of its direction; one with neither has nowhere to stand
        let point = Ladder::from_wall("w", &crate::sht::Wall { to: [-300.0, 0.0], ..strip() }, 180.0, StripMotions::fallback(), true, ground).expect("a point");
        assert_eq!(point.width, 0.0);
        assert_eq!(point.mount_lateral([500.0, 0.0, 30.0]), 0.0);
        let sideless = Ladder::from_wall("w", &crate::sht::Wall { normal: [0.0, 0.0], ..strip() }, 180.0, StripMotions::fallback(), true, ground).expect("a side");
        assert!(sideless.out[1] < -0.99, "{:?}", sideless.out);
        assert!(Ladder::from_wall("w", &crate::sht::Wall { to: [-300.0, 0.0], normal: [0.0, 0.0], ..strip() }, 180.0, StripMotions::fallback(), true, ground).is_none());
    }

    #[test]
    fn a_wall_ladder_is_mounted_where_the_body_stands_along_it_and_not_nearer_an_end_than_its_radius() {
        let l = walled();
        assert_eq!(l.mount_lateral([120.0, 0.0, 30.0]), 120.0);
        assert_eq!(l.mount_lateral([-120.0, 0.0, 30.0]), -120.0);
        // Past an end, or too near it: a radius (36.25) from the end
        assert_eq!(l.mount_lateral([299.0, 0.0, 30.0]), 300.0 - WALL_RADIUS);
        assert_eq!(l.mount_lateral([-900.0, 0.0, 30.0]), -(300.0 - WALL_RADIUS));
        // A strip under two radii long is mounted in the middle
        let short = Ladder::from_wall("w", &crate::sht::Wall { from: [0.0, 0.0], to: [62.0, 0.0], ..strip() }, 180.0, StripMotions::fallback(), true, ground).unwrap();
        assert_eq!(short.mount_lateral([50.0, 0.0, 30.0]), 0.0);
        // A line's ladder is as the older rule has it: wherever along the line
        assert_eq!(ladder().mount_lateral([-30.0, 0.0, 30.0]), 60.0);
    }

    #[test]
    fn a_body_on_a_wall_ladder_hangs_22_and_a_half_out_and_lands_behind_the_top() {
        let l = walled();
        let on = l.stand(150.0, 120.0);
        assert!((on[2] - WALL_STAND).abs() < 1e-4 && (on[0] - 120.0).abs() < 1e-4 && on[1] == 150.0, "{on:?}");
        // Clamped to a radius from the ends; to the highest of the strip, not the end of the climb
        assert!((l.stand(150.0, 900.0)[0] - (300.0 - WALL_RADIUS)).abs() < 1e-3);
        assert_eq!(l.stand(790.0, 0.0)[1], 790.0);
        assert_eq!(l.stand(9999.0, 0.0)[1], 800.0);
        // Off the top it goes 61 ahead of where it hung: 38 behind the strip, onto the roof
        let top = l.exit(End::Top, 0.0);
        assert!((top[2] + (StripMotions::fallback().step_off_ahead - WALL_STAND)).abs() < 1e-3 && top[1] == 300.0, "{top:?}");
        assert!(l.exit(End::Bottom, 0.0)[2] > WALL_STAND && l.exit(End::Bottom, 0.0)[1] == 0.0);
    }

    #[test]
    fn a_use_press_reaches_a_wall_within_54_and_a_quarter_whichever_way_it_looks() {
        let l = walled();
        // On the floor 40 out, facing away: it is the strip's foot, so the bottom
        assert_eq!(l.reachable([0.0, 0.0, 40.0], [0.0, 1.0]).map(|r| r.0), Some(End::Bottom));
        assert_eq!(l.reachable([0.0, 0.0, 40.0], [0.0, -1.0]).map(|r| r.0), Some(End::Bottom));
        // The reach is one and a half body radii from the strip, along it too
        assert!(l.reachable([0.0, 0.0, 54.0], [0.0, -1.0]).is_some());
        assert!(l.reachable([0.0, 0.0, 54.5], [0.0, -1.0]).is_none());
        assert!(l.reachable([300.0 + 40.0, 0.0, 30.0], [0.0, -1.0]).is_some());
        assert!(l.reachable([300.0 + 45.0, 0.0, 40.0], [0.0, -1.0]).is_none());
        // A wide strip is reached wherever the body is along it
        assert!(l.reachable([-250.0, 0.0, 30.0], [0.0, -1.0]).is_some() && l.reachable([250.0, 0.0, 30.0], [0.0, -1.0]).is_some());
        // The foot side only, when the strip reaches over the head
        assert!(l.reachable([0.0, 0.0, -40.0], [0.0, 1.0]).is_none());
        // Standing on the roof (its floor 300, the strip's top 800 over the head): the bottom is
        // refused on the far side, and a strip that ends under the head is mounted from the top
        let low = Ladder::from_wall("low", &crate::sht::Wall { top: 400.0, ..strip() }, 180.0, StripMotions::fallback(), true, ground).unwrap();
        assert_eq!(low.reachable([0.0, 300.0, -40.0], [0.0, 1.0]).map(|r| r.0), Some(End::Top));
        // The spot a walker goes to has the strip within reach even from the 30 short it may stop
        let s = l.mount_spot(End::Bottom);
        assert_eq!(l.reachable([s[0], s[1], s[2] + 30.0], [0.0, -1.0]).map(|r| r.0), Some(End::Bottom));
        let t = low.mount_spot(End::Top);
        assert_eq!(low.reachable([t[0], t[1], t[2] - 30.0], [0.0, 1.0]).map(|r| r.0), Some(End::Top));
        // A line's ladder is walked to at its way off
        assert_eq!(ladder().mount_spot(End::Bottom), ladder().exit(End::Bottom, 0.0));
        // Too far under it, or over it, by height
        assert!(l.reachable([0.0, 900.0, 40.0], [0.0, -1.0]).is_none());
        assert!(l.reachable([0.0, -400.0, 40.0], [0.0, -1.0]).is_none());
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
    // 585 long, along the vine trellis at the back door: the level's file flags that wall strip as
    // a ladder (526 long), but the lines of this older rule are kept to 150 across, so it is not
    // found among them.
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
    fn a_strip_listed_in_two_rooms_is_one_ladder_and_only_one_a_ladder_line_meets_is_linked() {
        use crate::sht::tests::{file_full, wall_record};
        // Two strips 400 apart along z, both climbable; the first is also in the second room's records
        let a = wall_record(0x5001, 0.0, 700.0, [0.0, 0.0, 300.0, 0.0], [0.0, 1.0]);
        let b = wall_record(0x1001, 0.0, 700.0, [0.0, 400.0, 62.0, 400.0], [0.0, 1.0]);
        let bytes = file_full(&[("1", vec![vec![]]), ("2", vec![vec![]])], &[], 0, &[], &[vec![a, b], vec![a]]);
        let sht = crate::sht::parse(&bytes, 0).unwrap();
        assert_eq!(sht.ladder_walls().count(), 3);
        // A line named for a ladder along the first strip (a little off it, longer than it), at the
        // height of its top; none near the second
        let found = from_walls(&sht, 180.0, StripMotions::fallback(), &[[150.0, 650.0, 11.0]], ground);
        assert_eq!((found.ladders.len(), found.merged, found.dropped), (2, 1, 0));
        assert!(found.ladders[0].linked && !found.ladders[1].linked, "{:?}", found.ladders.iter().map(|l| l.linked).collect::<Vec<_>>());
        // A line far along, or at a height the strip does not span, is not at it
        let far = from_walls(&sht, 180.0, StripMotions::fallback(), &[[150.0, 650.0, 200.0], [150.0, 5000.0, 0.0]], ground);
        assert!(far.ladders.iter().all(|l| !l.linked));
    }

    // The travel of the climbing motions comes from the game's motion files: stepping off the top
    // carries the body about 104 up and 61 ahead, and mounting from the top about 104 down
    #[test]
    fn the_step_off_and_the_mount_from_the_top_take_their_travel_from_the_motion_files() {
        if !std::path::Path::new("data/motion").is_dir() {
            return;
        }
        let m = StripMotions::from_files();
        eprintln!("motions: {m:?}");
        for n in ["ed_cl_up", "bg_cl_dn"] {
            let m = crate::sim::characters::load_motion(n).expect("the motion file");
            eprintln!("PROBE {n}: {} frames, travel per frame {:?}", m.frames, m.velocity);
        }
        assert!((m.step_off_ahead - 60.7).abs() < 3.0, "{m:?}");
        // The file's own travel: 104 down over its 80 frames (the original's body is about 84 down
        // after the first 2.5 s of it)
        assert!((m.mount_drop - 104.1).abs() < 1.0, "{m:?}");
        // With no files, the step off keeps its motion's number and the mount takes the body no lower
        assert_eq!(StripMotions::fallback().mount_drop, 0.0);
    }

    /// Every level of the data: the ladders the transition lines give against the wall strips the
    /// level's file flags, printed as a table (run with `--ignored --nocapture`). A line's ladder
    /// and a strip are the same place when the line's middle is within 60 of the strip along the
    /// floor and their heights overlap.
    #[test]
    #[ignore]
    fn the_transition_line_ladders_and_the_wall_strips_of_every_level() {
        let Ok(folders) = std::fs::read_dir("data/map") else { return };
        let mut maps: Vec<std::path::PathBuf> = folders.flatten().flat_map(|f| std::fs::read_dir(f.path()).map(|d| d.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map"))).filter(|p| crate::sht::beside(p).is_some()).collect();
        maps.sort_by_key(|p| p.to_string_lossy().to_lowercase());
        maps.dedup_by_key(|p| p.to_string_lossy().to_lowercase());
        let (mut old_total, mut new_total, mut same_total, mut new_only, mut old_only) = (0, 0, 0, Vec::new(), Vec::new());
        let (mut merged, mut dropped, mut linked) = (0, 0, 0);
        for map in &maps {
            let Ok(level) = crate::map::read(map) else { continue };
            let Ok(sht) = crate::sht::read(map, level.portals.portals.len()) else { continue };
            let world = CollisionWorld::from_map(&level, crate::collision::Params::default());
            let name = map.file_stem().unwrap().to_string_lossy().to_lowercase();
            let old = from_map(&level, &world);
            let found = from_walls(&sht, world.params().height, StripMotions::fallback(), &ladder_lines(&level), |x, z, y| world.ground_at(x, z, y));
            let flagged = sht.ladder_walls().count();
            // Every flagged strip is a ladder, but the ones listed twice and the ones with neither a
            // length nor a foot side
            assert_eq!(found.ladders.len() + found.merged + found.dropped, flagged, "{name}");
            merged += found.merged;
            dropped += found.dropped;
            linked += found.ladders.iter().filter(|l| l.linked).count();
            let new = found.ladders;
            // Where the nearest ladder line is to each strip no line was found to meet
            for n in new.iter().filter(|l| !l.linked) {
                let s = n.strip.unwrap();
                let nearest = ladder_lines(&level).into_iter().map(|at| {
                    let (t, off) = n.offsets(at);
                    let beyond = (t.abs() - n.width / 2.0).max(0.0);
                    ((beyond * beyond + off * off).sqrt(), at[1])
                }).min_by(|a, b| a.0.total_cmp(&b.0));
                eprintln!("TABLE   unlinked: {name} {} strip y {:.0} to {:.0}, nearest ladder line {:?}", n.name, s.low, s.high, nearest);
            }
            let near = |o: &Ladder, n: &Ladder| {
                let (t, off) = n.offsets(o.mid);
                let beyond = (t.abs() - n.width / 2.0).max(0.0);
                let strip = n.strip.unwrap();
                (beyond * beyond + off * off).sqrt() <= 60.0 && o.bottom <= strip.high && o.top >= strip.low
            };
            let same = new.iter().filter(|n| old.iter().any(|o| near(o, n))).count();
            let lonely_new: Vec<_> = new.iter().filter(|n| !old.iter().any(|o| near(o, n))).collect();
            let lonely_old: Vec<_> = old.iter().filter(|o| !new.iter().any(|n| near(o, n))).collect();
            if !old.is_empty() || !new.is_empty() {
                let linked_here = new.iter().filter(|l| l.linked).count();
                eprintln!("TABLE {name}: old {} new {} same {same} new-only {} old-only {} linked {linked_here} player-only {}", old.len(), new.len(), lonely_new.len(), lonely_old.len(), new.len() - linked_here);
            }
            for n in &lonely_new {
                let s = n.strip.unwrap();
                eprintln!("TABLE   new only: {name} {} at ({:.0}, {:.0}) {:.0} long, y {:.0} to {:.0}", n.name, n.mid[0], n.mid[2], n.width, s.low, s.high);
                new_only.push(format!("{name} {:.0} long", n.width));
            }
            for o in &lonely_old {
                eprintln!("TABLE   old only: {name} {} at ({:.0}, {:.0}) {:.0} wide, floors {:.0} to {:.0}", o.name, o.mid[0], o.mid[2], o.width, o.bottom, o.top);
                old_only.push(format!("{name} {}", o.name));
            }
            old_total += old.len();
            new_total += new.len();
            same_total += same;
        }
        eprintln!("TABLE total over {} levels: old {old_total} new {new_total} same {same_total} new-only {} old-only {} linked {linked} player-only {} merged {merged} dropped {dropped}", maps.len(), new_only.len(), old_only.len(), new_total - linked);
        // Every old ladder has a strip at its place, and no flagged strip is lost
        assert!(old_only.is_empty(), "{old_only:?}");
        assert_eq!(new_total + merged + dropped, 99);
        assert!(new_total >= 99 - merged - dropped);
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
