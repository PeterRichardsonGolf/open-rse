//! Shooting, hit zones, damage and what characters do when hit.
//!
//! Everything here is plain logic with no rendering, so it can be tested.
//! Positions are in MAP space (Y up). A character is placed with the same
//! transform the viewer draws it with: translate, rotate about Y by `yaw`
//! degrees (so model +Z, the way it faces, points along `(sin yaw, 0, cos
//! yaw)`), then per-axis scale.

use crate::crp::{Crp, Skin};
use crate::skeleton::Skeleton;
use crate::mission::Stance;

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn dot(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[cfg(test)]
thread_local! {
    /// How many triangles the rays of this thread have been tested against (for a test of how much work a measure takes)
    pub static RAY_TESTS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Möller-Trumbore ray/triangle test. `dir` need not be a unit vector; the
/// result is the ray parameter `t` (in units of `dir`). Triangles are hit
/// from either side.
pub fn ray_triangle(origin: V3, dir: V3, a: V3, b: V3, c: V3) -> Option<f32> {
    #[cfg(test)]
    RAY_TESTS.with(|n| n.set(n.get() + 1));
    let e1 = sub(b, a);
    let e2 = sub(c, a);
    let p = cross(dir, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let s = sub(origin, a);
    let u = dot(s, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(dir, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(e2, q) * inv;
    (t > 1e-4).then_some(t)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyPart {
    Head,
    Torso,
    Abdomen,
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
}

/// The body part a skeleton bone belongs to
pub fn body_part(bone: &str) -> BodyPart {
    match bone {
        "Head" | "Neck" => BodyPart::Head,
        "Chest" | "LeftCollar" | "RightCollar" => BodyPart::Torso,
        "LeftUpArm" | "LeftLowArm" | "LeftHand" => BodyPart::LeftArm,
        "RightUpArm" | "RightLowArm" | "RightHand" => BodyPart::RightArm,
        "LeftUpLeg" | "LeftLowLeg" | "LeftFoot" => BodyPart::LeftLeg,
        "RightUpLeg" | "RightLowLeg" | "RightFoot" => BodyPart::RightLeg,
        _ => BodyPart::Abdomen,
    }
}

/// The code the original gives the place a body was hit, 1 to 18: 1 the pelvis, 2 the chest,
/// 3 and 4 the head and neck, then the arm, leg and hand or foot segments (left arm 6 to 8, right
/// arm 10 to 12, left leg 13 to 15, right leg 16 to 18). Which of its codes a collision box gets
/// is not settled: the chest is always 2 here (5 and 9 are the same group), the head 3, the neck 4.
pub fn zone_of(bone: &str, part: BodyPart) -> u8 {
    match (bone, part) {
        (_, BodyPart::Abdomen) => 1,
        (_, BodyPart::Torso) => 2,
        ("Head", _) => 3,
        ("Neck", _) => 4,
        ("LeftUpArm", _) => 6,
        ("LeftLowArm", _) => 7,
        ("LeftHand", _) => 8,
        ("RightUpArm", _) => 10,
        ("RightLowArm", _) => 11,
        ("RightHand", _) => 12,
        ("LeftUpLeg", _) => 13,
        ("LeftLowLeg", _) => 14,
        ("LeftFoot", _) => 15,
        ("RightUpLeg", _) => 16,
        ("RightLowLeg", _) => 17,
        ("RightFoot", _) => 18,
        _ => 0,
    }
}

/// The zone of a hit known only by the part of the body it struck (a player's body has no
/// collision boxes of its own to name a bone): the pelvis, the chest and the head. Which of the
/// limb zones (6 to 18) a limb hit on a player counts as is not settled: a limb is left with no zone
/// (0), so no pool is laid for it. The original does lay pools for limb wounds.
pub fn zone_of_part(part: BodyPart) -> u8 {
    match part {
        BodyPart::Abdomen => 1,
        BodyPart::Torso => 2,
        BodyPart::Head => 3,
        _ => 0,
    }
}

/// The zone a blast kills in: 2, as in the original
pub const BLAST_ZONE: u8 = 2;

/// Health lost for a hit on a body part (a character has 100)
pub fn damage(part: BodyPart) -> f32 {
    match part {
        BodyPart::Head => 100.0,
        BodyPart::Torso => 34.0,
        BodyPart::Abdomen => 34.0,
        BodyPart::LeftArm | BodyPart::RightArm => 15.0,
        BodyPart::LeftLeg | BodyPart::RightLeg => 20.0,
    }
}

/// Which side of a character a shot came from
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Facing {
    Front,
    Back,
    Left,
    Right,
}

/// How a character is placed when it is hit, which says how it flinches and falls: its stance
/// (none for one on its feet, as players are), and whether it is resting in it, not roused
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Posture {
    pub stance: Option<Stance>,
    pub resting: bool,
    /// What the whole pick of a dead man's fall reads besides (`Sim::rainbow_deaths`): none for older recordings' pick
    pub dying: Option<Dying>,
}

/// Who dies, for the pick of his fall
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dying {
    /// An operative, not a terrorist or a hostage
    pub operative: bool,
    /// Whether he was running
    pub running: bool,
}

/// Whether a stance is low: kneeling, cowering or squatting
fn low(stance: Option<Stance>) -> bool {
    matches!(stance, Some(Stance::Kneel | Stance::Cower | Stance::Squat))
}

/// Name of the motion a character flinches with when a hit wounds it, as the original picks it.
/// On its feet, a hit on a limb has that limb's, and any other the one for the side
/// the shot came from. Low, it has the one for the side; sitting, one of its own; in a chair or
/// slouched, none. (Its `thiu_` motions, which fall to the ground, are for being incapacitated.)
pub fn hit_reaction(part: BodyPart, from: Facing, how: Posture) -> Option<&'static str> {
    use BodyPart::*;
    match how.stance {
        Some(Stance::SitInChair | Stance::Slouch) => return None,
        Some(Stance::Sit) => return Some("thws_1"),
        _ if low(how.stance) => return Some(match from {
            Facing::Front => "rhwc_bf",
            Facing::Left => "rhwc_bl",
            Facing::Back => "rhwc_bb",
            Facing::Right => "rhwc_br",
        }),
        _ => {}
    }
    Some(match (part, from) {
        (LeftArm, _) => "thwu_la",
        (RightArm, _) => "thwu_ra",
        (LeftLeg, _) => "thwu_ll",
        (RightLeg, _) => "thwu_rl",
        (_, Facing::Front) => "thwu_bf",
        (_, Facing::Left) => "thwu_bl",
        (_, Facing::Back) => "thwu_bb",
        (_, Facing::Right) => "thwu_br",
    })
}

/// The flinch of a man a bullet's stun leaves dazed, or wounds without stunning him (`Sim::bullet_stun`): as
/// `hit_reaction`, but low the terrorists' motions are their own (`terrorist`) and everyone else has the team's
pub fn stun_flinch(part: BodyPart, from: Facing, how: Posture, terrorist: bool) -> Option<&'static str> {
    let motion = hit_reaction(part, from, how)?;
    Some(match motion {
        "rhwc_bf" if !terrorist => "thwc_bf",
        "rhwc_bl" if !terrorist => "thwc_bl",
        "rhwc_bb" if !terrorist => "thwc_bb",
        "rhwc_br" if !terrorist => "thwc_br",
        m => m,
    })
}

/// Name of the motion a character shot dead falls with, as the original picks one.
/// Resting in a stance, it falls from it by the side the shot came from. Sitting or low, it
/// falls by the side too, `roll` varying some. On its feet, a hit on a limb falls with that
/// limb's, as does one in ten of the others with the one for the part hit and the side; the
/// rest go by the side the shot came from, each side with two motions to vary between by `roll`.
pub fn death_motion(part: BodyPart, from: Facing, roll: u32, how: Posture) -> &'static str {
    death_motion_of(part, from, roll, how, true)
}

/// `death_motion` for one put down whole by a plan's own wound (`KillSelf`): the zone plays no part, and no fall of
/// the incapacitated (thiu_) is taken, whatever the draw
pub fn plan_death_motion(from: Facing, roll: u32, how: Posture) -> &'static str {
    death_motion_of(BodyPart::Torso, from, roll, how, false)
}

/// How a dead man falls, by his posture first: cowering, sitting or low out of that, by the side; on his feet by the side the
/// shot came from, each with motions to vary between by `roll`. A terrorist or a hostage who is low or rests in his stance has
/// falls of his own. The part hit plays no part, and no fall of the wounded (thiu_) is ever one of a dead man. A blast throws
/// those on their feet or low and still, and no one else.
fn dead_motion(from: Facing, roll: u32, how: Posture, who: Dying, blast: bool) -> &'static str {
    let near = matches!(from, Facing::Front | Facing::Left);
    let by_side = |near_one, far_one| if near { near_one } else { far_one };
    match how.stance {
        Some(Stance::Cower) => return by_side("hhd_cw1", "hhd_cw2"),
        Some(Stance::Kneel | Stance::Sit | Stance::Squat) if !who.operative => return by_side("rhd_cr1", "rhd_cr2"),
        Some(Stance::Lean) if how.resting && !who.operative => return by_side("rhd_ll1", "rhd_ll2"),
        Some(Stance::SitInChair) if how.resting && !who.operative => return "rhd_vh3",
        Some(Stance::Slouch) if how.resting && !who.operative => return "rhd_sl1",
        Some(Stance::Sit) => return by_side("thds_2", "thds_1"),
        _ => {}
    }
    if low(how.stance) {
        let coin = |a, b| if roll % 2 == 0 { a } else { b };
        return match (who.running, blast, from) {
            (true, _, Facing::Front | Facing::Back) => coin("thdh_1", "thdh_2"),
            (true, _, Facing::Left) => "thdh_1",
            (true, _, Facing::Right) => "thdh_2",
            (false, true, _) => by_side("thdc_e2", "thdc_e1"),
            (false, false, Facing::Front) => coin("thdc_2", "hw_fr_cr2"),
            (false, false, Facing::Left) => "hw_lf_cr2",
            (false, false, Facing::Back) => coin("thdc_1", "hw_bk_cr2"),
            (false, false, Facing::Right) => "hw_rt_cr2",
        };
    }
    if blast { by_side("thdu_e1", "thdu_e2") } else { standing_fall(from, roll) }
}

fn death_motion_of(part: BodyPart, from: Facing, roll: u32, how: Posture, incapacitated_falls: bool) -> &'static str {
    use BodyPart::*;
    if let Some(who) = how.dying {
        return dead_motion(from, roll, how, who, false);
    }
    let near = matches!(from, Facing::Front | Facing::Left);
    if how.resting {
        match how.stance {
            Some(Stance::Lean) => return if near { "rhd_ll1" } else { "rhd_ll2" },
            Some(Stance::SitInChair) => return "rhd_vh3",
            Some(Stance::Slouch) => return "rhd_sl1",
            Some(Stance::Sit) => return if near { "rhd_cr1" } else { "rhd_cr2" },
            _ if low(how.stance) => return if near { "rhd_cr1" } else { "rhd_cr2" },
            _ => {}
        }
    }
    if how.stance == Some(Stance::Sit) {
        return if near { "thds_2" } else { "thds_1" };
    }
    if low(how.stance) {
        return match from {
            Facing::Front => if roll % 2 == 0 { "thdc_2" } else { "hw_fr_cr2" },
            Facing::Left => "hw_lf_cr2",
            Facing::Back => if roll % 2 == 0 { "thdc_1" } else { "hw_bk_cr2" },
            Facing::Right => "hw_rt_cr2",
        };
    }
    if incapacitated_falls && (matches!(part, LeftArm | RightArm | LeftLeg | RightLeg) || roll % 10 == 0) {
        return fall_motion(part, from);
    }
    standing_fall(from, roll)
}

/// The fall of one on his feet shot from `from`
fn standing_fall(from: Facing, roll: u32) -> &'static str {
    // The hw_ motions are the likelier: 3 in 5 from in front or behind, 4 in 5 from a side
    let roll = roll / 10;
    match from {
        Facing::Front => if roll % 5 < 3 { "hw_fr_up2_g" } else { "thdu_1" },
        Facing::Left => if roll % 5 < 4 { "hw_lf_up2_g" } else { "thdu_2" },
        Facing::Back => if roll % 5 < 3 { ["hw_bk_up2_g", "hw_bk_up2"][(roll / 5 % 2) as usize] } else { "thdu_3" },
        Facing::Right => if roll % 5 < 4 { "hw_rt_up2" } else { "thdu_4" },
    }
}

/// The original's falls for being incapacitated (thiu_), which for us is dying too
fn fall_motion(part: BodyPart, from: Facing) -> &'static str {
    use BodyPart::*;
    match (part, from) {
        (LeftArm, _) => "thiu_la",
        (RightArm, _) => "thiu_ra",
        (LeftLeg, _) => "thiu_ll",
        (RightLeg, _) => "thiu_rl",
        (Head, Facing::Back) => "thiu_hb",
        (Head, _) => "thiu_hf",
        (Abdomen, Facing::Front) => "thiu_ab",
        (_, Facing::Left) => "thiu_cl",
        (_, Facing::Back) => "thiu_cb",
        // The original falls back from a shot on the right too, and never plays thiu_cr
        (_, Facing::Front | Facing::Right) => "thiu_cf",
    }
}

/// Name of the motion a character killed by a blast falls with: thdu_e1 for one in front or on
/// the left, and thdu_e2, thrown forward, for one behind or on the right. Low, it is the other
/// way round with thdc_e1 and thdc_e2.
pub fn blast_death_motion(from: Facing, how: Posture) -> &'static str {
    if let Some(who) = how.dying {
        return dead_motion(from, 0, how, who, true);
    }
    let near = matches!(from, Facing::Front | Facing::Left);
    match (low(how.stance), near) {
        (true, true) => "thdc_e2",
        (true, false) => "thdc_e1",
        (false, true) => "thdu_e1",
        (false, false) => "thdu_e2",
    }
}

/// Where a character is and how it is drawn
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub pos: V3,
    pub yaw_deg: f32,
    pub scale: V3,
}

impl Placement {
    /// A world-space point in the character's model space
    pub fn to_local(&self, p: V3) -> V3 {
        let d = sub(p, self.pos);
        let l = self.dir_to_local_unscaled(d);
        [l[0] / self.scale[0], l[1] / self.scale[1], l[2] / self.scale[2]]
    }

    /// A world-space direction (or offset) in model space
    pub fn dir_to_local(&self, d: V3) -> V3 {
        let l = self.dir_to_local_unscaled(d);
        [l[0] / self.scale[0], l[1] / self.scale[1], l[2] / self.scale[2]]
    }

    fn dir_to_local_unscaled(&self, d: V3) -> V3 {
        // Inverse of the draw rotation about Y by `yaw`
        let (s, c) = self.yaw_deg.to_radians().sin_cos();
        [d[0] * c - d[2] * s, d[1], d[0] * s + d[2] * c]
    }

    /// A model-space point in world space
    pub fn to_world(&self, p: V3) -> V3 {
        let (s, c) = self.yaw_deg.to_radians().sin_cos();
        let (x, y, z) = (p[0] * self.scale[0], p[1] * self.scale[1], p[2] * self.scale[2]);
        [self.pos[0] + x * c + z * s, self.pos[1] + y, self.pos[2] - x * s + z * c]
    }

    /// Unit vector the character faces, in world space
    pub fn forward(&self) -> V3 {
        let (s, c) = self.yaw_deg.to_radians().sin_cos();
        [s, 0.0, c]
    }

    /// Which side of the character a shot traveling along `dir` hits
    pub fn facing_of_shot(&self, dir: V3) -> Facing {
        let to_attacker = [-dir[0], 0.0, -dir[2]];
        let len = (to_attacker[0] * to_attacker[0] + to_attacker[2] * to_attacker[2]).sqrt();
        if len < 1e-6 {
            return Facing::Front;
        }
        let a = [to_attacker[0] / len, 0.0, to_attacker[2] / len];
        let f = self.forward();
        let ahead = dot(a, f);
        // Model +X is the character's right
        let right = [f[2], 0.0, -f[0]];
        // In front within 45 degrees either way, behind beyond 135, else from a side
        if ahead >= std::f32::consts::FRAC_1_SQRT_2 {
            Facing::Front
        } else if ahead < -std::f32::consts::FRAC_1_SQRT_2 {
            Facing::Back
        } else if dot(a, right) > 0.0 {
            Facing::Right
        } else {
            Facing::Left
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    /// Distance along the (unit) shot direction
    pub distance: f32,
    pub part: BodyPart,
    pub facing: Facing,
    pub point: V3,
    /// Where on the body, as `zone_of` numbers it
    pub zone: u8,
}

/// Cast a shot against a posed character. `verts` are its model-space vertex
/// positions for the current pose; `dir` is a unit vector.
pub fn raycast_character(
    crp: &Crp,
    skeleton: &Skeleton,
    skin: &Skin,
    verts: &[V3],
    place: &Placement,
    origin: V3,
    dir: V3,
) -> Option<Hit> {
    let o = place.to_local(origin);
    let d = place.dir_to_local(dir);
    let mut best: Option<(f32, usize)> = None;
    let mut index = 0;
    for part in &crp.parts {
        for t in &part.triangles {
            let (a, b, c) = (verts[t[0] as usize], verts[t[1] as usize], verts[t[2] as usize]);
            if let Some(dist) = ray_triangle(o, d, a, b, c) {
                if best.map_or(true, |(bd, _)| dist < bd) {
                    best = Some((dist, index));
                }
            }
            index += 1;
        }
    }
    let (distance, tri) = best?;
    let t = *crp.parts.iter().flat_map(|p| &p.triangles).nth(tri)?;
    hit_on(crp, skeleton, skin, verts, place, origin, dir, o, d, distance, t)
}

/// As `raycast_character`, the first hit whose point `counts`: a part of him that does not is passed
/// by, and the same shot goes on to the rest of him
pub fn raycast_character_where(
    crp: &Crp,
    skeleton: &Skeleton,
    skin: &Skin,
    verts: &[V3],
    place: &Placement,
    origin: V3,
    dir: V3,
    mut counts: impl FnMut(V3) -> bool,
) -> Option<Hit> {
    let o = place.to_local(origin);
    let d = place.dir_to_local(dir);
    let mut struck: Vec<(f32, [u32; 3])> = crp.parts.iter().flat_map(|p| &p.triangles)
        .filter_map(|t| ray_triangle(o, d, verts[t[0] as usize], verts[t[1] as usize], verts[t[2] as usize]).map(|at| (at, *t)))
        .collect();
    struck.sort_by(|a, b| a.0.total_cmp(&b.0));
    struck.into_iter().filter_map(|(distance, t)| hit_on(crp, skeleton, skin, verts, place, origin, dir, o, d, distance, t)).find(|h| counts(h.point))
}

/// How far along the unit vector `dir` from `origin` a posed character's surface is struck, and the struck face's
/// unit normal, facing back along the ray: what a thrown grenade bounces off
pub fn raycast_face(crp: &Crp, verts: &[V3], place: &Placement, origin: V3, dir: V3) -> Option<(f32, V3)> {
    let (o, d) = (place.to_local(origin), place.dir_to_local(dir));
    let (distance, t) = crp.parts.iter().flat_map(|p| &p.triangles)
        .filter_map(|t| ray_triangle(o, d, verts[t[0] as usize], verts[t[1] as usize], verts[t[2] as usize]).map(|at| (at, *t)))
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    let [a, b, c] = t.map(|i| place.to_world(verts[i as usize]));
    let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let size = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if size < 1e-6 {
        return None;
    }
    let back = if n[0] * dir[0] + n[1] * dir[1] + n[2] * dir[2] > 0.0 { -1.0 / size } else { 1.0 / size };
    Some((distance, n.map(|k| k * back)))
}

/// How far a triangle's height range is widened when the triangles a level shot can reach are
/// listed, in model units: far more than the rounding of a ray test
const LEVEL_PAD: f32 = 0.5;
/// The height of each band of the list, in model units
const LEVEL_BAND: f32 = 4.0;

/// A posed character's triangles by height, so that a shot that stays level (as the ones that
/// measure a body do) tests only the triangles at its height, not every one. Made once for a pose.
pub struct LevelShots {
    /// The triangles in the order `raycast_character` tests them
    tris: Vec<[u32; 3]>,
    low: f32,
    /// For each band of height, the numbers of the triangles whose height reaches it, in order
    bands: Vec<Vec<u32>>,
}

impl LevelShots {
    pub fn new(crp: &Crp, verts: &[V3]) -> LevelShots {
        let tris: Vec<[u32; 3]> = crp.parts.iter().flat_map(|p| p.triangles.iter().copied()).collect();
        let span = |t: &[u32; 3]| {
            let ys = [verts[t[0] as usize][1], verts[t[1] as usize][1], verts[t[2] as usize][1]];
            (ys[0].min(ys[1]).min(ys[2]) - LEVEL_PAD, ys[0].max(ys[1]).max(ys[2]) + LEVEL_PAD)
        };
        let low = tris.iter().map(|t| span(t).0).fold(f32::MAX, f32::min);
        let high = tris.iter().map(|t| span(t).1).fold(f32::MIN, f32::max);
        let count = if tris.is_empty() { 0 } else { ((high - low) / LEVEL_BAND).floor() as usize + 1 };
        let mut bands = vec![Vec::new(); count];
        for (k, t) in tris.iter().enumerate() {
            let (lo, hi) = span(t);
            let first = ((lo - low) / LEVEL_BAND).floor().max(0.0) as usize;
            let last = (((hi - low) / LEVEL_BAND).floor() as usize).min(count - 1);
            for band in &mut bands[first..=last] {
                band.push(k as u32);
            }
        }
        LevelShots { tris, low, bands }
    }

    /// The triangles a shot level at model height `y` can strike, in `raycast_character`'s order
    fn at(&self, y: f32) -> &[u32] {
        let band = (y - self.low) / LEVEL_BAND;
        if band < 0.0 {
            return &[];
        }
        self.bands.get(band.floor() as usize).map_or(&[], Vec::as_slice)
    }

    /// How many triangles the character has
    pub fn len(&self) -> usize {
        self.tris.len()
    }

    /// How many triangles a shot level at model height `y` tests
    pub fn tested_at(&self, y: f32) -> usize {
        self.at(y).len()
    }
}

/// `raycast_character` with the triangles listed by height (`LevelShots`): the same hit for the
/// same shot. A shot that does not stay level in the model's space goes through every triangle.
pub fn raycast_character_level(
    shots: &LevelShots,
    crp: &Crp,
    skeleton: &Skeleton,
    skin: &Skin,
    verts: &[V3],
    place: &Placement,
    origin: V3,
    dir: V3,
) -> Option<Hit> {
    let o = place.to_local(origin);
    let d = place.dir_to_local(dir);
    if d[1] != 0.0 {
        return raycast_character(crp, skeleton, skin, verts, place, origin, dir);
    }
    let mut best: Option<(f32, u32)> = None;
    for &k in shots.at(o[1]) {
        let t = shots.tris[k as usize];
        let (a, b, c) = (verts[t[0] as usize], verts[t[1] as usize], verts[t[2] as usize]);
        if let Some(dist) = ray_triangle(o, d, a, b, c) {
            if best.map_or(true, |(bd, _)| dist < bd) {
                best = Some((dist, k));
            }
        }
    }
    let (distance, k) = best?;
    hit_on(crp, skeleton, skin, verts, place, origin, dir, o, d, distance, shots.tris[k as usize])
}

/// The hit of a shot (from `origin` along `dir`, `o` and `d` in the model's space) on triangle `t`, `distance` away
fn hit_on(crp: &Crp, skeleton: &Skeleton, skin: &Skin, verts: &[V3], place: &Placement, origin: V3, dir: V3, o: V3, d: V3, distance: f32, t: [u32; 3]) -> Option<Hit> {
    let t = &t;
    let bone = skeleton.bones.get(*skin.bone.get(t[0] as usize)?)?;
    let mut part = body_part(&bone.name);

    // The Hips bone moves the lower torso and the Chest bone only the upper
    // chest and shoulders, with triangles joining them, so split the trunk by
    // the triangle's bind-pose height instead of by its first bone
    if matches!(part, BodyPart::Torso | BodyPart::Abdomen) {
        // Interpolate the bind-pose height at the exact point hit
        let hit_local = [o[0] + d[0] * distance, o[1] + d[1] * distance, o[2] + d[2] * distance];
        let (a, b, c) = (verts[t[0] as usize], verts[t[1] as usize], verts[t[2] as usize]);
        let (u, v, w) = barycentric(hit_local, a, b, c);
        let height = |i: u32| crp.vertices[i as usize][1];
        let at_hit = u * height(t[0]) + v * height(t[1]) + w * height(t[2]);
        if let Some(split) = trunk_split(crp, skeleton, skin) {
            part = if at_hit > split { BodyPart::Torso } else { BodyPart::Abdomen };
        }
    }
    Some(Hit {
        distance,
        part,
        zone: zone_of(&bone.name, part),
        facing: place.facing_of_shot(dir),
        point: [origin[0] + dir[0] * distance, origin[1] + dir[1] * distance, origin[2] + dir[2] * distance],
    })
}

/// Barycentric weights `(a, b, c)` of `p` (assumed on the triangle's plane)
fn barycentric(p: V3, a: V3, b: V3, c: V3) -> (f32, f32, f32) {
    let (v0, v1, v2) = (sub(b, a), sub(c, a), sub(p, a));
    let (d00, d01, d11) = (dot(v0, v0), dot(v0, v1), dot(v1, v1));
    let (d20, d21) = (dot(v2, v0), dot(v2, v1));
    let den = d00 * d11 - d01 * d01;
    if den.abs() < 1e-12 {
        return (1.0, 0.0, 0.0);
    }
    let v = (d11 * d20 - d01 * d21) / den;
    let w = (d00 * d21 - d01 * d20) / den;
    (1.0 - v - w, v, w)
}

/// Bind-pose height dividing the abdomen from the chest: halfway between
/// the top of the Hips bone's vertices and the bottom of the Chest bone's
fn trunk_split(crp: &Crp, skeleton: &Skeleton, skin: &Skin) -> Option<f32> {
    let bone = |name: &str| skeleton.bones.iter().position(|b| b.name == name);
    let (hips, chest) = (bone("Hips")?, bone("Chest")?);
    let mut hips_top = f32::MIN;
    let mut chest_bottom = f32::MAX;
    for (v, &b) in skin.bone.iter().enumerate() {
        let y = crp.vertices[v][1];
        if b == hips { hips_top = hips_top.max(y); }
        if b == chest { chest_bottom = chest_bottom.min(y); }
    }
    (hips_top > f32::MIN && chest_bottom < f32::MAX).then(|| (hips_top + chest_bottom) / 2.0)
}

/// What a character is doing as a result of being shot
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NpcState {
    Idle,
    /// Playing an injury reaction that began at `start` seconds
    Reacting { motion: &'static str, start: f32 },
    /// Dead; the death motion began at `start` and holds its last frame
    Dead { motion: &'static str, start: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitResult {
    Injured,
    Killed,
    /// The target was already dead
    Ignored,
}

#[derive(Clone, Copy, Debug)]
pub struct Health {
    /// 100 whole, less a share for each wound (see `wound`), 0 down
    pub hp: f32,
    pub state: NpcState,
    /// The zone of the hit that killed it (see `zone_of`), 0 while it lives
    pub zone: u8,
    /// How many wounds put them down (see `gfcm::wound_limit`)
    pub limit: u8,
    /// The wounds taken, and of them the ones to a leg
    pub wounds: u8,
    pub leg_wounds: u8,
    /// The stun chart's `wounded` counted: every second one is a wound (`Sim::bullet_stun`)
    pub stun_wounds: u8,
}

/// How much health a bullet takes for what it does (see `gfcm`): a wound's share, all of it for
/// incapacitating or killing, or by the part it struck without the game's chart
pub fn bullet_damage(effect: Option<crate::gfcm::Effect>, part: BodyPart, hp: f32, wound: f32) -> f32 {
    use crate::gfcm::Effect;
    match effect {
        // Ours, kept from before the chart was read: when the game's chart or the ammunition
        // is not there
        None => damage(part),
        Some(Effect::Nothing) => 0.0,
        Some(Effect::Wounded) => wound,
        Some(Effect::Incapacitated | Effect::Dead) => hp,
    }
}

/// What a hit does to someone as the original keeps count: whether it put them down
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Taken {
    Nothing,
    Wound,
    Down,
}

impl Health {
    /// Whole, as someone without an actor file who is not an operative. Their Stamina of 50 is
    /// ours: with no actor file there is none to read.
    pub fn new() -> Self {
        Self::with_limit(crate::gfcm::wound_limit(50, false))
    }

    /// Whole, put down by `limit` wounds
    pub fn with_limit(limit: u32) -> Self {
        Self { hp: 100.0, state: NpcState::Idle, zone: 0, limit: limit.clamp(1, 255) as u8, wounds: 0, leg_wounds: 0, stun_wounds: 0 }
    }

    /// The share of their health a wound takes: all of it in as many wounds as put them down
    pub fn wound(&self) -> f32 {
        100.0 / self.limit.max(1) as f32
    }

    pub fn is_dead(&self) -> bool {
        matches!(self.state, NpcState::Dead { .. })
    }

    /// The original's rule for a result of the chart: a wound adds to the wounds (and the leg
    /// wounds, for one to a leg), and puts them down once there are as many as their limit, 3 to
    /// the legs, or 10 in all; being incapacitated or killed puts them down at once
    fn take(&mut self, effect: crate::gfcm::Effect, leg: bool) -> Taken {
        use crate::gfcm::{Effect, LEG_WOUNDS_TO_FALL, MOST_WOUNDS};
        match effect {
            Effect::Nothing => Taken::Nothing,
            Effect::Incapacitated | Effect::Dead => Taken::Down,
            Effect::Wounded => {
                self.wounds = self.wounds.saturating_add(1);
                if leg {
                    self.leg_wounds = self.leg_wounds.saturating_add(1);
                }
                let (wounds, legs) = (u32::from(self.wounds), u32::from(self.leg_wounds));
                if wounds >= MOST_WOUNDS || wounds >= u32::from(self.limit) || legs >= LEG_WOUNDS_TO_FALL {
                    Taken::Down
                } else {
                    self.hp = 100.0 - self.wound() * wounds as f32;
                    Taken::Wound
                }
            }
        }
    }

    /// Apply a hit at time `now` (seconds) that does what `effect` says (see `take`), or without
    /// the game's chart takes health by the part struck (see `bullet_damage`). `roll` picks
    /// between variants.
    pub fn apply_hit(&mut self, hit: &Hit, effect: Option<crate::gfcm::Effect>, now: f32, roll: u32, how: Posture) -> HitResult {
        if self.is_dead() {
            return HitResult::Ignored;
        }
        let down = match effect {
            Some(effect) => self.take(effect, matches!(hit.part, BodyPart::LeftLeg | BodyPart::RightLeg)) == Taken::Down,
            None => {
                self.hp -= damage(hit.part);
                self.hp <= 0.01
            }
        };
        if down {
            self.hp = 0.0;
            self.state = NpcState::Dead { motion: death_motion(hit.part, hit.facing, roll, how), start: now };
            self.zone = hit.zone;
            HitResult::Killed
        } else {
            if let Some(motion) = hit_reaction(hit.part, hit.facing, how) {
                self.state = NpcState::Reacting { motion, start: now };
            }
            HitResult::Injured
        }
    }
}

impl Health {
    /// Hurt by an explosion that does what `effect` says (see `ecm`), counted as a bullet's is
    /// (see `take`), the blast striking the chest. Nothing at all is `Ignored`.
    pub fn apply_explosion(&mut self, effect: crate::gfcm::Effect, from: Facing, now: f32, how: Posture) -> HitResult {
        if self.is_dead() {
            return HitResult::Ignored;
        }
        let damage = match self.take(effect, false) {
            Taken::Nothing => return HitResult::Ignored,
            // `take` has taken the wound's share already
            Taken::Wound => 0.0,
            Taken::Down => self.hp.max(1.0),
        };
        self.apply_blast(damage, from, now, how)
    }

    /// Hurt by a blast for `damage` health, thrown `from` the side the blast came
    pub fn apply_blast(&mut self, damage: f32, from: Facing, now: f32, how: Posture) -> HitResult {
        if self.is_dead() {
            return HitResult::Ignored;
        }
        self.hp -= damage;
        if self.hp <= 0.0 {
            self.hp = 0.0;
            self.state = NpcState::Dead { motion: blast_death_motion(from, how), start: now };
            self.zone = BLAST_ZONE;
            HitResult::Killed
        } else {
            if let Some(motion) = hit_reaction(BodyPart::Torso, from, how) {
                self.state = NpcState::Reacting { motion, start: now };
            }
            HitResult::Injured
        }
    }
}

impl Default for Health {
    fn default() -> Self { Self::new() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn hit(part: BodyPart) -> Hit {
        Hit { distance: 1.0, part, facing: Facing::Front, point: [0.0; 3], zone: zone_of("", part) }
    }

    #[test]
    fn a_hit_zone_is_the_originals_code_for_the_bone() {
        assert_eq!(zone_of("Hips", BodyPart::Abdomen), 1);
        assert_eq!(zone_of("Chest", BodyPart::Torso), 2);
        assert_eq!(zone_of("LeftCollar", BodyPart::Torso), 2);
        assert_eq!((zone_of("Head", BodyPart::Head), zone_of("Neck", BodyPart::Head)), (3, 4));
        assert_eq!([zone_of("LeftUpArm", BodyPart::LeftArm), zone_of("LeftLowArm", BodyPart::LeftArm), zone_of("LeftHand", BodyPart::LeftArm)], [6, 7, 8]);
        assert_eq!([zone_of("RightUpArm", BodyPart::RightArm), zone_of("RightLowArm", BodyPart::RightArm), zone_of("RightHand", BodyPart::RightArm)], [10, 11, 12]);
        assert_eq!([zone_of("LeftUpLeg", BodyPart::LeftLeg), zone_of("LeftLowLeg", BodyPart::LeftLeg), zone_of("LeftFoot", BodyPart::LeftLeg)], [13, 14, 15]);
        assert_eq!([zone_of("RightUpLeg", BodyPart::RightLeg), zone_of("RightLowLeg", BodyPart::RightLeg), zone_of("RightFoot", BodyPart::RightLeg)], [16, 17, 18]);
    }

    #[test]
    fn the_killing_hits_zone_is_kept_and_a_blast_kills_in_zone_2() {
        let mut h = Health::new();
        let mut shot = hit(BodyPart::Head);
        shot.zone = 3;
        assert_eq!(h.apply_hit(&shot, None, 1.0, 0, Posture::default()), HitResult::Killed);
        assert_eq!(h.zone, 3);
        let mut h = Health::new();
        assert_eq!(h.apply_blast(500.0, Facing::Front, 1.0, Posture::default()), HitResult::Killed);
        assert_eq!(h.zone, BLAST_ZONE);
        // A wound that does not kill leaves none
        let mut h = Health::new();
        let mut arm = hit(BodyPart::LeftArm);
        arm.zone = 7;
        h.apply_hit(&arm, Some(crate::gfcm::Effect::Wounded), 1.0, 0, Posture::default());
        assert_eq!(h.zone, 0);
    }

    #[test]
    fn wounds_put_someone_down_at_their_limit_or_three_to_the_legs() {
        use crate::gfcm::Effect;
        let wound = |h: &mut Health, part| h.apply_hit(&hit(part), Some(Effect::Wounded), 1.0, 0, Posture::default());
        // Put down by one wound: an arm is enough
        let mut h = Health::with_limit(1);
        assert_eq!(wound(&mut h, BodyPart::RightArm), HitResult::Killed);
        // By two: the first leaves half, the second puts them down
        let mut h = Health::with_limit(2);
        assert_eq!(wound(&mut h, BodyPart::LeftArm), HitResult::Injured);
        assert_eq!((h.hp, h.wounds), (50.0, 1));
        assert_eq!(wound(&mut h, BodyPart::Abdomen), HitResult::Killed);
        // Nothing takes nothing
        let mut h = Health::with_limit(2);
        assert_eq!(h.apply_hit(&hit(BodyPart::Torso), Some(Effect::Nothing), 1.0, 0, Posture::default()), HitResult::Injured);
        assert_eq!((h.hp, h.wounds), (100.0, 0));
        // A hardy one falls to the third wound in the legs
        let mut h = Health::with_limit(6);
        assert_eq!(wound(&mut h, BodyPart::LeftLeg), HitResult::Injured);
        assert_eq!(wound(&mut h, BodyPart::RightArm), HitResult::Injured);
        assert_eq!(wound(&mut h, BodyPart::RightLeg), HitResult::Injured);
        assert_eq!(wound(&mut h, BodyPart::LeftLeg), HitResult::Killed);
        assert_eq!((h.wounds, h.leg_wounds), (4, 3));
        // Incapacitated, whatever the wounds
        let mut h = Health::with_limit(6);
        assert_eq!(h.apply_hit(&hit(BodyPart::Abdomen), Some(Effect::Incapacitated), 1.0, 0, Posture::default()), HitResult::Killed);
        // Without the chart, ours by the part
        let mut h = Health::with_limit(6);
        assert_eq!(h.apply_hit(&hit(BodyPart::LeftArm), None, 1.0, 0, Posture::default()), HitResult::Injured);
        assert_eq!(h.hp, 100.0 - damage(BodyPart::LeftArm));
    }

    #[test]
    fn an_explosions_wound_counts_with_the_bullets() {
        use crate::gfcm::Effect;
        let mut h = Health::with_limit(2);
        assert_eq!(h.apply_hit(&hit(BodyPart::LeftArm), Some(Effect::Wounded), 1.0, 0, Posture::default()), HitResult::Injured);
        h.state = NpcState::Idle;
        assert_eq!(h.apply_explosion(Effect::Wounded, Facing::Front, 2.0, Posture::default()), HitResult::Killed);
        assert_eq!(h.zone, BLAST_ZONE);
    }

    #[test]
    fn a_blast_that_does_enough_kills() {
        let mut h = Health::new();
        assert_eq!(h.apply_blast(40.0, Facing::Front, 1.0, Posture::default()), HitResult::Injured);
        assert!(matches!(h.state, NpcState::Reacting { motion: "thwu_bf", .. }));
        assert_eq!(h.apply_blast(100.0, Facing::Back, 2.0, Posture::default()), HitResult::Killed);
        assert_eq!(h.state, NpcState::Dead { motion: "thdu_e2", start: 2.0 });
        assert!(h.is_dead());
        assert_eq!(h.apply_blast(100.0, Facing::Back, 3.0, Posture::default()), HitResult::Ignored);
    }

    #[test]
    fn an_explosion_wounds_by_a_share_and_incapacitates_or_kills_outright() {
        use crate::gfcm::Effect;
        let mut h = Health::new();
        assert_eq!(h.apply_explosion(Effect::Nothing, Facing::Front, 1.0, Posture::default()), HitResult::Ignored);
        assert_eq!(h.hp, 100.0);
        assert_eq!(h.apply_explosion(Effect::Wounded, Facing::Front, 1.0, Posture::default()), HitResult::Injured);
        assert_eq!(h.hp, 100.0 - h.wound());
        assert_eq!(h.apply_explosion(Effect::Incapacitated, Facing::Back, 2.0, Posture::default()), HitResult::Killed);
        assert!(h.is_dead());
        let mut h = Health::new();
        assert_eq!(h.apply_explosion(Effect::Dead, Facing::Back, 2.0, Posture::default()), HitResult::Killed);
    }

    #[test]
    fn ray_hits_a_triangle_from_either_side() {
        let (a, b, c) = ([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]);
        let front = ray_triangle([2.0, 2.0, 5.0], [0.0, 0.0, -1.0], a, b, c);
        let back = ray_triangle([2.0, 2.0, -5.0], [0.0, 0.0, 1.0], a, b, c);
        assert_eq!(front, Some(5.0));
        assert_eq!(back, Some(5.0));
    }

    #[test]
    fn ray_misses_outside_and_behind() {
        let (a, b, c) = ([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]);
        assert_eq!(ray_triangle([8.0, 8.0, 5.0], [0.0, 0.0, -1.0], a, b, c), None);
        assert_eq!(ray_triangle([2.0, 2.0, 5.0], [0.0, 0.0, 1.0], a, b, c), None);
    }

    #[test]
    fn bones_map_to_body_parts() {
        assert_eq!(body_part("Head"), BodyPart::Head);
        assert_eq!(body_part("RightLowArm"), BodyPart::RightArm);
        assert_eq!(body_part("LeftFoot"), BodyPart::LeftLeg);
        assert_eq!(body_part("Hips"), BodyPart::Abdomen);
        assert_eq!(body_part("Chest"), BodyPart::Torso);
    }

    #[test]
    fn placement_round_trips_points() {
        let p = Placement { pos: [100.0, 5.0, -40.0], yaw_deg: 37.0, scale: [1.0, 0.97, 1.2] };
        let local = [3.0, 50.0, -8.0];
        let back = p.to_local(p.to_world(local));
        for k in 0..3 {
            assert!((back[k] - local[k]).abs() < 1e-3, "{back:?}");
        }
    }

    #[test]
    fn forward_matches_the_drawing_rotation() {
        // Model +Z rotated by yaw about Y is (sin yaw, 0, cos yaw)
        let p = Placement { pos: [0.0; 3], yaw_deg: 90.0, scale: [1.0; 3] };
        let w = p.to_world([0.0, 0.0, 1.0]);
        let f = p.forward();
        for k in 0..3 {
            assert!((w[k] - f[k]).abs() < 1e-5, "{w:?} vs {f:?}");
        }
        assert!((f[0] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn shots_are_classified_by_side() {
        let p = Placement { pos: [0.0; 3], yaw_deg: 0.0, scale: [1.0; 3] }; // faces +Z
        // A shot traveling -Z comes from in front of someone facing +Z
        assert_eq!(p.facing_of_shot([0.0, 0.0, -1.0]), Facing::Front);
        assert_eq!(p.facing_of_shot([0.0, 0.0, 1.0]), Facing::Back);
        // Model +X is the character's right: a shot traveling -X comes from the right
        assert_eq!(p.facing_of_shot([-1.0, 0.0, 0.0]), Facing::Right);
        assert_eq!(p.facing_of_shot([1.0, 0.0, 0.0]), Facing::Left);
    }

    #[test]
    fn reaction_and_death_names_exist_as_motions() {
        let dir = Path::new("data/motion");
        if !dir.exists() {
            return;
        }
        let have = |name: &str| std::fs::read_dir(dir).unwrap().flatten().any(|e| {
            e.path().file_stem().is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(name))
        });
        let parts = [BodyPart::Head, BodyPart::Torso, BodyPart::Abdomen, BodyPart::LeftArm,
            BodyPart::RightArm, BodyPart::LeftLeg, BodyPart::RightLeg];
        for part in parts {
            for from in [Facing::Front, Facing::Back, Facing::Left, Facing::Right] {
                let m = hit_reaction(part, from, Posture::default()).unwrap();
                assert!(have(m), "missing reaction motion {m}");
            }
            for roll in 0..100 {
                let m = death_motion(part, from_roll(roll), roll, Posture::default());
                assert!(have(m), "missing death motion {m}");
            }
        }
        for from in [Facing::Front, Facing::Back, Facing::Left, Facing::Right] {
            let m = blast_death_motion(from, Posture::default());
            assert!(have(m), "missing death motion {m}");
        }
    }

    fn from_roll(roll: u32) -> Facing {
        [Facing::Front, Facing::Back, Facing::Left, Facing::Right][(roll % 4) as usize]
    }

    #[test]
    fn a_death_ends_on_the_ground() {
        if !Path::new("data/motion").exists() {
            return;
        }
        let parts = [BodyPart::Head, BodyPart::Torso, BodyPart::Abdomen, BodyPart::LeftArm,
            BodyPart::RightArm, BodyPart::LeftLeg, BodyPart::RightLeg];
        let deaths = parts.iter().flat_map(|&part| (0..400).map(move |roll| death_motion(part, from_roll(roll), roll / 4, Posture::default())))
            .chain([Facing::Front, Facing::Back, Facing::Left, Facing::Right].map(|f| blast_death_motion(f, Posture::default())));
        for name in deaths {
            assert!(crate::sim::characters::REACTION_MOTIONS.contains(&name), "{name} is not loaded");
            // From standing, the hips end up at a fraction of their height
            let m = crate::sim::characters::load_motion(name).unwrap();
            let (standing, last) = (m.keys[0].root[1], m.keys.last().unwrap().root[1]);
            assert!(standing > 80.0 && last < 0.3 * standing, "{name} takes the hips from {standing} to {last}");
        }
    }

    #[test]
    fn a_character_flinches_and_falls_from_its_stance() {
        let sides = [Facing::Front, Facing::Back, Facing::Left, Facing::Right];
        let how = |stance, resting| Posture { stance: Some(stance), resting, dying: None };
        // Kneeling, by the side; sitting, its own; in a chair, not at all
        assert_eq!(sides.map(|f| hit_reaction(BodyPart::LeftArm, f, how(Stance::Kneel, false))), [Some("rhwc_bf"), Some("rhwc_bb"), Some("rhwc_bl"), Some("rhwc_br")]);
        assert_eq!(hit_reaction(BodyPart::Head, Facing::Back, how(Stance::Sit, true)), Some("thws_1"));
        assert_eq!(hit_reaction(BodyPart::Torso, Facing::Front, how(Stance::SitInChair, true)), None);
        assert_eq!(hit_reaction(BodyPart::LeftArm, Facing::Front, how(Stance::Lean, true)), Some("thwu_la"));
        // Resting, it falls out of its stance
        assert_eq!(death_motion(BodyPart::Torso, Facing::Front, 0, how(Stance::Lean, true)), "rhd_ll1");
        assert_eq!(death_motion(BodyPart::Torso, Facing::Back, 0, how(Stance::Squat, true)), "rhd_cr2");
        assert_eq!(death_motion(BodyPart::Torso, Facing::Right, 0, how(Stance::Slouch, true)), "rhd_sl1");
        // Roused, low, by the side; on its feet as before
        assert_eq!(sides.map(|f| death_motion(BodyPart::Torso, f, 1, how(Stance::Kneel, false))), ["hw_fr_cr2", "hw_bk_cr2", "hw_lf_cr2", "hw_rt_cr2"]);
        assert_eq!(death_motion(BodyPart::Torso, Facing::Front, 0, how(Stance::Kneel, false)), "thdc_2");
        assert_eq!(death_motion(BodyPart::Torso, Facing::Front, 3, how(Stance::Lean, false)), death_motion(BodyPart::Torso, Facing::Front, 3, Posture::default()));
        assert_eq!(blast_death_motion(Facing::Front, how(Stance::Cower, false)), "thdc_e2");
        // Every one of them is loaded, and a fall ends lower than it began
        if !Path::new("data/motion").exists() {
            return;
        }
        let stances = Stance::ALL.map(Some).into_iter().chain([None]);
        let mut names: Vec<&str> = Vec::new();
        for stance in stances {
            for resting in [false, true] {
                let how = Posture { stance, resting, dying: None };
                for (k, from) in sides.into_iter().enumerate() {
                    names.extend(hit_reaction(BodyPart::Torso, from, how));
                    names.push(death_motion(BodyPart::Torso, from, k as u32 * 7, how));
                    names.push(death_motion(BodyPart::Torso, from, k as u32 * 7 + 1, how));
                    names.push(blast_death_motion(from, how));
                }
            }
        }
        for name in names {
            assert!(crate::sim::characters::REACTION_MOTIONS.contains(&name), "{name} is not loaded");
            let m = crate::sim::characters::load_motion(name).unwrap();
            if name.starts_with("rhd_cr") || name.starts_with("rhd_ll") || name.ends_with("_cr2") || name.starts_with("thdc") {
                assert!(m.keys.last().unwrap().root[1] < m.keys[0].root[1], "{name} does not fall");
            }
        }
    }

    #[test]
    fn deaths_go_by_where_and_from_where_the_shot_came() {
        // A limb falls with its own every time
        for roll in 0..20 {
            assert_eq!(death_motion(BodyPart::LeftLeg, Facing::Back, roll, Posture::default()), "thiu_ll");
        }
        // Others fall for the part and side one time in ten, and otherwise by side alone
        let picks = |part, from| (0..1000).map(|roll| death_motion(part, from, roll, Posture::default())).collect::<Vec<_>>();
        let front = picks(BodyPart::Torso, Facing::Front);
        assert_eq!(front.iter().filter(|m| **m == "thiu_cf").count(), 100);
        assert_eq!(front.iter().filter(|m| **m == "hw_fr_up2_g").count(), 540);
        assert_eq!(front.iter().filter(|m| **m == "thdu_1").count(), 360);
        let head = picks(BodyPart::Head, Facing::Back);
        assert_eq!(head.iter().filter(|m| **m == "thiu_hb").count(), 100);
        assert!(head.contains(&"hw_bk_up2") && head.contains(&"hw_bk_up2_g") && head.contains(&"thdu_3"));
        assert_eq!(death_motion(BodyPart::Abdomen, Facing::Front, 0, Posture::default()), "thiu_ab");
    }

    #[test]
    fn a_wound_leaves_the_character_on_its_feet() {
        if !Path::new("data/motion").exists() {
            return;
        }
        let parts = [BodyPart::Head, BodyPart::Torso, BodyPart::Abdomen, BodyPart::LeftArm,
            BodyPart::RightArm, BodyPart::LeftLeg, BodyPart::RightLeg];
        for part in parts {
            for from in [Facing::Front, Facing::Back, Facing::Left, Facing::Right] {
                let name = hit_reaction(part, from, Posture::default()).unwrap();
                assert!(crate::sim::characters::REACTION_MOTIONS.contains(&name), "{name} is not loaded");
                // The hips stay near standing height, where a fall to the ground halves it
                let m = crate::sim::characters::load_motion(name).unwrap();
                let standing = m.keys[0].root[1];
                let lowest = m.keys.iter().map(|k| k.root[1]).fold(f32::MAX, f32::min);
                assert!(lowest > 0.8 * standing, "{name} lowers the hips from {standing} to {lowest}");
            }
        }
    }

    #[test]
    fn a_head_shot_kills_outright() {
        let mut h = Health::new();
        assert_eq!(h.apply_hit(&hit(BodyPart::Head), None, 1.0, 0, Posture::default()), HitResult::Killed);
        assert!(h.is_dead());
        assert_eq!(h.state, NpcState::Dead { motion: "thiu_hf", start: 1.0 });
    }

    #[test]
    fn body_shots_injure_then_kill() {
        let mut h = Health::new();
        assert_eq!(h.apply_hit(&hit(BodyPart::Torso), None, 1.0, 0, Posture::default()), HitResult::Injured);
        assert!(matches!(h.state, NpcState::Reacting { motion: "thwu_bf", .. }));
        assert_eq!(h.apply_hit(&hit(BodyPart::Torso), None, 2.0, 0, Posture::default()), HitResult::Injured);
        assert_eq!(h.apply_hit(&hit(BodyPart::Torso), None, 3.0, 1, Posture::default()), HitResult::Killed);
        assert_eq!(h.hp, 0.0);
        assert!(matches!(h.state, NpcState::Dead { motion: "hw_fr_up2_g", .. }));
    }

    #[test]
    fn the_dead_stay_dead() {
        let mut h = Health::new();
        h.apply_hit(&hit(BodyPart::Head), None, 1.0, 0, Posture::default());
        let before = h.state;
        assert_eq!(h.apply_hit(&hit(BodyPart::Torso), None, 5.0, 2, Posture::default()), HitResult::Ignored);
        assert_eq!(h.state, before);
    }

    #[test]
    fn shooting_a_posed_soldier_hits_the_right_part() {
        let Ok(c) = crate::crp::read(Path::new("data/character/team_hrt/Arctic1_H_a.CRP")) else { return };
        let skel = crate::skeleton::read(Path::new("data/character/team_hrt/Arctic1_H_a.SKL")).unwrap();
        let skin = c.skin(&skel).unwrap();
        let hips = skel.bones.iter().find(|b| b.name == "Hips").unwrap().bind_pos;
        let verts = skin.apply(&skel.pose(hips, &vec![[0.0, 0.0, 0.0, 1.0]; 18]));
        // Stand the model at x=500, facing +Z, feet on y=0
        let (min, _) = c.bounds();
        let place = Placement { pos: [500.0, -min[1], 0.0], yaw_deg: 0.0, scale: [1.0; 3] };
        let aim = |height: f32| raycast_character(&c, &skel, &skin, &verts, &place,
            [500.0, height, 300.0], [0.0, 0.0, -1.0]);

        // A shot at the head height of a standing 200-unit character
        let head = aim(190.0).expect("hit at head height");
        assert_eq!(head.part, BodyPart::Head);
        assert_eq!(head.facing, Facing::Front);
        // Chest height
        assert_eq!(aim(150.0).expect("chest hit").part, BodyPart::Torso);
        // Belt height is the abdomen
        assert_eq!(aim(112.0).expect("abdomen hit").part, BodyPart::Abdomen);
        // Shin height
        // (aimed at the right leg, 8 units off the center line)
        let leg = raycast_character(&c, &skel, &skin, &verts, &place, [508.0, 40.0, 300.0], [0.0, 0.0, -1.0])
            .expect("leg hit");
        assert_eq!(leg.part, BodyPart::RightLeg);
        // Way above the head
        assert!(aim(400.0).is_none());
    }

    // The whole pick: by posture, side, running and blast, never a fall of the wounded, whoever dies
    #[test]
    fn the_dead_fall_by_posture_side_running_and_blast() {
        let sides = [Facing::Front, Facing::Left, Facing::Back, Facing::Right];
        let parts = [BodyPart::Head, BodyPart::Torso, BodyPart::Abdomen, BodyPart::LeftArm, BodyPart::RightArm, BodyPart::LeftLeg, BodyPart::RightLeg];
        let how = |stance: Option<Stance>, operative: bool, running: bool| Posture { stance, resting: !operative, dying: Some(Dying { operative, running }) };
        // Every fall the pick has for each side, over all its draws and every part hit
        let picks = |stance, operative, running| sides.map(|f| {
            let mut all: Vec<&str> = parts.iter().flat_map(|&p| (0..200).map(move |roll| death_motion(p, f, roll, how(stance, operative, running)))).collect();
            all.sort_unstable();
            all.dedup();
            all
        });
        let blasts = |stance, operative, running| sides.map(|f| blast_death_motion(f, how(stance, operative, running)));
        let up = [vec!["hw_fr_up2_g", "thdu_1"], vec!["hw_lf_up2_g", "thdu_2"], vec!["hw_bk_up2", "hw_bk_up2_g", "thdu_3"], vec!["hw_rt_up2", "thdu_4"]];
        let near_far = |near: &'static str, far: &'static str| [vec![near], vec![near], vec![far], vec![far]];
        for operative in [true, false] {
            for running in [false, true] {
                for stance in [None, Some(Stance::Stand)] {
                    assert_eq!(picks(stance, operative, running), up);
                    assert_eq!(blasts(stance, operative, running), ["thdu_e1", "thdu_e1", "thdu_e2", "thdu_e2"]);
                }
                assert_eq!(picks(Some(Stance::Cower), operative, running), near_far("hhd_cw1", "hhd_cw2"));
                assert_eq!(blasts(Some(Stance::Cower), operative, running), ["hhd_cw1", "hhd_cw1", "hhd_cw2", "hhd_cw2"]);
            }
        }
        // An operative
        assert_eq!(picks(Some(Stance::Sit), true, false), near_far("thds_2", "thds_1"));
        for low in [Stance::Squat, Stance::Kneel] {
            assert_eq!(picks(Some(low), true, false), [vec!["hw_fr_cr2", "thdc_2"], vec!["hw_lf_cr2"], vec!["hw_bk_cr2", "thdc_1"], vec!["hw_rt_cr2"]]);
            assert_eq!(blasts(Some(low), true, false), ["thdc_e2", "thdc_e2", "thdc_e1", "thdc_e1"]);
            let ran = [vec!["thdh_1", "thdh_2"], vec!["thdh_1"], vec!["thdh_1", "thdh_2"], vec!["thdh_2"]];
            assert_eq!(picks(Some(low), true, true), ran);
            for (k, f) in sides.into_iter().enumerate() {
                assert!(ran[k].contains(&blast_death_motion(f, how(Some(low), true, true))), "a blast is no other fall for one running low");
            }
        }
        // A terrorist or a hostage, low or resting: one pair for all he may be doing
        for low in [Stance::Kneel, Stance::Sit, Stance::Squat] {
            assert_eq!(picks(Some(low), false, false), near_far("rhd_cr1", "rhd_cr2"));
            assert_eq!(blasts(Some(low), false, true), ["rhd_cr1", "rhd_cr1", "rhd_cr2", "rhd_cr2"]);
        }
        assert_eq!(picks(Some(Stance::Lean), false, false), near_far("rhd_ll1", "rhd_ll2"));
        assert_eq!(picks(Some(Stance::SitInChair), false, false), near_far("rhd_vh3", "rhd_vh3"));
        assert_eq!(picks(Some(Stance::Slouch), false, false), near_far("rhd_sl1", "rhd_sl1"));
        // Roused out of a lean he is on his feet
        let roused = Posture { resting: false, ..how(Some(Stance::Lean), false, false) };
        assert_eq!(death_motion(BodyPart::Torso, Facing::Left, 0, roused), "hw_lf_up2_g");
        for m in ["hhd_cw1", "hhd_cw2", "thdh_1", "thdh_2"] {
            assert!(crate::sim::characters::REACTION_MOTIONS.contains(&m), "{m} is not loaded");
        }
        // How often: 3 in 5 from in front, 4 in 5 from a side
        let share = |f, name: &str| (0..1000).filter(|&r| death_motion(BodyPart::LeftArm, f, r, how(None, true, false)) == name).count();
        assert_eq!((share(Facing::Front, "hw_fr_up2_g"), share(Facing::Left, "hw_lf_up2_g"), share(Facing::Right, "hw_rt_up2"), share(Facing::Back, "thdu_3")), (600, 800, 800, 400));
    }

    // A man put down whole by a plan's wound falls by his posture and side with no fall of the incapacitated, whatever the draw
    #[test]
    fn a_plan_wound_never_falls_as_the_incapacitated_do() {
        let up = Posture { stance: None, resting: false, dying: None };
        for from in [Facing::Front, Facing::Left, Facing::Back, Facing::Right] {
            for roll in 0..300 {
                assert!(!plan_death_motion(from, roll, up).starts_with("thiu_"), "{from:?} {roll}");
            }
        }
        assert_eq!(plan_death_motion(Facing::Front, 0, up), "hw_fr_up2_g");
        assert_eq!(plan_death_motion(Facing::Front, 30, up), "thdu_1");
        assert_eq!(plan_death_motion(Facing::Back, 30, up), "thdu_3");
    }
}
