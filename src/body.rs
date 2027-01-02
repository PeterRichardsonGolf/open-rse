//! How a player's body is posed for what they are doing: the motion the legs play, what the
//! arms do over it, a peek or a flinch, and the hips' turn toward a side step. The viewer draws
//! it, easing from one pose into the next; the sim shoots at it.

use crate::motion::{Motion, quat_mul};
use crate::sim::idle_life;
use crate::sim::movement::{
    CROUCHED_EMPTY_RELOAD_MOTION, CROUCHED_RELOAD_MOTION, EMPTY_RELOAD_MOTION, Movement, RELOAD_MOTION, Reloading, reload_frame,
};
use crate::sim::peek::Peek;
use crate::skeleton::Skeleton;

/// The motion a man plays while he sets a charge on the ground, whose length is the time it takes
const SET_MOTION: &str = "tac_dn";

pub struct PlayerMotions {
    pub idle: Option<Motion>,
    pub walk: Option<Motion>,
    pub run: Option<Motion>,
    pub back: Option<Motion>,
    pub run_back: Option<Motion>,
    pub left: Option<Motion>,
    pub right: Option<Motion>,
    /// Stepping to the side at a walk
    pub walk_left: Option<Motion>,
    pub walk_right: Option<Motion>,
    pub fire: Option<Motion>,
    /// Firing kneeling, for a set that has a motion of its own for it (a terrorist's); else
    /// the arms play `fire`
    pub crouch_fire: Option<Motion>,
    /// Firing a grenade launcher, standing and crouched
    pub launcher_fire: Option<Motion>,
    pub launcher_crouch_fire: Option<Motion>,
    /// Reloading with rounds left in the magazine, and once it is empty
    pub reload: Option<Motion>,
    pub reload_empty: Option<Motion>,
    /// One shell into a shotgun, played on the arms alone
    pub reload_shell: Option<Motion>,
    pub throw: Option<Motion>,
    /// The motions of a throw by its motion and of its wind-up (`sim::throwing`), by name
    pub throws: Vec<(&'static str, Motion)>,
    /// Crouched: kneeling with the gun up, and moving crouched
    pub crouch_idle: Option<Motion>,
    pub crouch_walk: Option<Motion>,
    pub crouch_run: Option<Motion>,
    pub crouch_back: Option<Motion>,
    pub crouch_left: Option<Motion>,
    pub crouch_right: Option<Motion>,
    pub limp_run: Option<Motion>,
    pub limp_walk: Option<Motion>,
    pub limp_back: Option<Motion>,
    pub limp_left: Option<Motion>,
    pub limp_right: Option<Motion>,
    pub limp_crouch_run: Option<Motion>,
    /// Crouching down from standing, and standing up from crouched
    pub crouch_down: Option<Motion>,
    pub stand_up: Option<Motion>,
    /// Reloading kneeling, with rounds left in the magazine and once it is empty
    pub crouch_reload: Option<Motion>,
    pub crouch_reload_empty: Option<Motion>,
    /// Stepping round in place after turning, standing and crouched
    pub turn: Option<Motion>,
    pub crouch_turn: Option<Motion>,
    /// Peeking round a corner to the left and right (see `sim::peek`), standing and crouched
    pub peek_left: Option<Motion>,
    pub peek_right: Option<Motion>,
    pub crouch_peek_left: Option<Motion>,
    pub crouch_peek_right: Option<Motion>,
    /// Crouching to set a charge or a mine on the ground (see `sim::charges`)
    pub set_charge: Option<Motion>,
}

impl PlayerMotions {
    /// As `get`, for a body that holds a grenade launcher or not: a launcher is fired with motions of its own
    pub fn of(&self, launcher: bool, m: Movement, crouched: bool, limp: bool) -> Option<&Motion> {
        let own = if crouched { &self.launcher_crouch_fire } else { &self.launcher_fire };
        own.as_ref().filter(|_| launcher && m == Movement::Fire).or_else(|| self.get(m, crouched, limp))
    }

    /// Crouched reloads and throws layer the standing arm motions over kneeling legs.
    pub fn get(&self, m: Movement, crouched: bool, limp: bool) -> Option<&Motion> {
        if let (Movement::Fire, true, Some(fire)) = (m, crouched, &self.crouch_fire) {
            return Some(fire);
        }
        let limping = limp.then(|| match (m, crouched) {
            (Movement::Run, false) => &self.limp_run,
            (Movement::Walk, false) => &self.limp_walk,
            (Movement::Back | Movement::RunBack, false) => &self.limp_back,
            (Movement::StrafeLeft | Movement::WalkLeft, false) => &self.limp_left,
            (Movement::StrafeRight | Movement::WalkRight, false) => &self.limp_right,
            (Movement::Run, true) => &self.limp_crouch_run,
            _ => &None,
        });
        if let Some(Some(motion)) = limping {
            return Some(motion);
        }
        match (m, crouched) {
            (Movement::Idle, false) => &self.idle,
            (Movement::Walk, false) => &self.walk,
            (Movement::Run, false) => &self.run,
            (Movement::Back, false) => &self.back,
            (Movement::RunBack, false) => &self.run_back,
            (Movement::StrafeLeft, false) => &self.left,
            (Movement::StrafeRight, false) => &self.right,
            (Movement::WalkLeft, false) => &self.walk_left,
            (Movement::WalkRight, false) => &self.walk_right,
            (Movement::Idle, true) => &self.crouch_idle,
            (Movement::Walk, true) => &self.crouch_walk,
            (Movement::Run, true) => &self.crouch_run,
            (Movement::Back | Movement::RunBack, true) => &self.crouch_back,
            (Movement::StrafeLeft | Movement::WalkLeft, true) => &self.crouch_left,
            (Movement::StrafeRight | Movement::WalkRight, true) => &self.crouch_right,
            (Movement::Fire, _) => &self.fire,
            (Movement::Reload, _) => &self.reload,
            (Movement::Throw, _) => &self.throw,
        }.as_ref()
    }

    /// The motion that takes a body into a stance: crouching down, or standing up
    pub fn stance_change(&self, crouched: bool) -> Option<&Motion> {
        if crouched { &self.crouch_down } else { &self.stand_up }.as_ref()
    }

    /// The motion the feet step round in after turning in place, standing or crouched
    pub fn turn(&self, crouched: bool) -> Option<&Motion> {
        if crouched { &self.crouch_turn } else { &self.turn }.as_ref()
    }

    /// The motion a peek plays, to the right or left, standing or crouched
    pub fn peek(&self, right: bool, crouched: bool) -> Option<&Motion> {
        match (right, crouched) {
            (false, false) => &self.peek_left,
            (true, false) => &self.peek_right,
            (false, true) => &self.crouch_peek_left,
            (true, true) => &self.crouch_peek_right,
        }.as_ref()
    }

    /// The motion for a reload, as the magazine was, standing or kneeling
    pub fn reload(&self, r: Reloading, crouched: bool) -> Option<&Motion> {
        match (r.empty, crouched) {
            (false, false) => &self.reload,
            (true, false) => &self.reload_empty,
            (false, true) => &self.crouch_reload,
            (true, true) => &self.crouch_reload_empty,
        }.as_ref()
    }
}

impl PlayerMotions {
    /// The player's motions, each the one `pick` gives for its slot (named as in the viewer's
    /// --player-anim) and its default. What is done in place is stood on the floor, whatever
    /// height its motion was made at, so the body does not sink or rise from one into the next;
    /// crouching down stands on its last frame, where it gives way to the kneel.
    pub fn load(skeleton: Option<&Skeleton>, pick: impl Fn(&str, &str) -> Option<Motion>) -> PlayerMotions {
        let planted_at = |slot: &str, default: &str, at_end: bool| pick(slot, default).map(|mut m| {
            if let Some(skel) = skeleton {
                let frame = if at_end { m.frames.saturating_sub(1) as f32 } else { 0.0 };
                skel.plant(&mut m, frame);
            }
            m
        });
        let planted = |slot: &str, default: &str| planted_at(slot, default, false);
        PlayerMotions {
            idle: planted("idle", "up_cyc_mp5k"),
            walk: pick("walk", "tmu_wk2"),
            run: pick("run", "tmu_rn"),
            back: pick("back", "tmu_bk2"),
            run_back: pick("run_back", "wk2_bk"),
            left: pick("left", "tms_l2"),
            right: pick("right", "tms_r2"),
            walk_left: pick("walk_left", "tms_l1"),
            walk_right: pick("walk_right", "tms_r1"),
            fire: planted("fire", "fire_up_mp5k"),
            crouch_fire: None,
            launcher_fire: planted("launcher_fire", "twru_s9"),
            launcher_crouch_fire: planted("launcher_crouch_fire", "twrc_s9"),
            reload: planted("reload", RELOAD_MOTION),
            reload_empty: planted("reload_empty", EMPTY_RELOAD_MOTION),
            reload_shell: pick("reload_shell", "twm_shu_loop"),
            throw: planted("throw", "gr_ov_up"),
            throws: crate::sim::throwing::all_motions().filter_map(|name| Some((name, planted(name, name)?))).collect(),
            // Crouched, as the original's tables have them for a compact weapon
            crouch_idle: planted("crouch_idle", "crouch_arms_mp5k"),
            crouch_walk: pick("crouch_walk", "tmc_fd"),
            crouch_run: pick("crouch_run", "rmc_rn"),
            crouch_back: pick("crouch_back", "tmc_bk"),
            crouch_left: pick("crouch_left", "tmc_lf"),
            crouch_right: pick("crouch_right", "tmc_rt"),
            limp_run: pick("limp_run", "rmu_wrn"),
            limp_walk: pick("limp_walk", "tmu_wwk2"),
            limp_back: pick("limp_back", "tmu_wbk2"),
            limp_left: pick("limp_left", "tmu_wlf1"),
            limp_right: pick("limp_right", "tmu_wrt1"),
            limp_crouch_run: pick("limp_crouch_run", "rmc_wrn"),
            crouch_down: planted_at("crouch_down", "up_cr", true),
            stand_up: planted("stand_up", "cr_up"),
            crouch_reload: planted("crouch_reload", CROUCHED_RELOAD_MOTION),
            crouch_reload_empty: planted("crouch_reload_empty", CROUCHED_EMPTY_RELOAD_MOTION),
            // Stepping round after turning in place, on the legs, as the original's
            turn: planted("turn", "tmu_plf"),
            crouch_turn: planted("crouch_turn", "tmc_plf"),
            // Peeking, as the original's: crouched it also has tac_plf and tac_prt, the same motions
            peek_left: planted("peek_left", "tau_plf"),
            peek_right: planted("peek_right", "tau_prt"),
            crouch_peek_left: planted("crouch_peek_left", "tmac_plf"),
            crouch_peek_right: planted("crouch_peek_right", "tmac_prt"),
            set_charge: planted_at("set_charge", SET_MOTION, true),
        }
    }

    /// Whether the legs run a walk or step cycle. A leaning body that walks (`Sim::lean_move`)
    /// does too: its legs keep the cycle and the lean is layered on the upper body (see `pose`).
    /// Leaning still, the animation says it is not moving and the lean takes the whole body.
    pub fn moving(&self, movement: Movement) -> bool {
        matches!(movement, Movement::Walk | Movement::Run | Movement::Back | Movement::RunBack | Movement::StrafeLeft | Movement::StrafeRight | Movement::WalkLeft | Movement::WalkRight)
    }
}

// Bones driven by the weapon hold rather than the locomotion cycle
pub fn is_arm(name: &str) -> bool {
    matches!(name, "LeftCollar" | "RightCollar" | "LeftUpArm" | "LeftLowArm" | "LeftHand" | "RightUpArm" | "RightLowArm" | "RightHand")
}

pub fn is_upper_body(name: &str) -> bool {
    matches!(name, "Chest" | "LeftCollar" | "RightCollar" | "LeftUpArm" | "LeftLowArm" | "LeftHand"
        | "RightUpArm" | "RightLowArm" | "RightHand" | "Neck" | "Head")
}

/// Lays `motion` at `frame` on the arms of a pose, whatever the rest of the body does
pub fn play_arms(skel: &Skeleton, rotations: &mut [[f32; 4]], motion: &Motion, frame: f32) {
    let (_, played) = motion.sample(frame.min(motion.frames.saturating_sub(1) as f32));
    for b in skel.bones.iter().filter(|b| is_arm(&b.name)) {
        if let (Some(r), Some(a)) = (rotations.get_mut(b.anim_index), played.get(b.anim_index)) {
            *r = *a;
        }
    }
}

/// Lays the arms of the pose `from` on another
pub fn take_arms(skel: &Skeleton, rotations: &mut [[f32; 4]], from: &[[f32; 4]]) {
    for b in skel.bones.iter().filter(|b| is_arm(&b.name)) {
        if let (Some(r), Some(a)) = (rotations.get_mut(b.anim_index), from.get(b.anim_index)) {
            *r = *a;
        }
    }
}

/// Lays `motion` at `frame` on the upper body of a pose, its last frame held
pub fn play_upper(skel: &Skeleton, rotations: &mut [[f32; 4]], motion: &Motion, frame: f32) {
    let (_, played) = motion.sample(frame.min(motion.frames.saturating_sub(1) as f32));
    for b in skel.bones.iter().filter(|b| is_upper_body(&b.name)) {
        if let (Some(r), Some(a)) = (rotations.get_mut(b.anim_index), played.get(b.anim_index)) {
            *r = *a;
        }
    }
}

/// What a body is doing, for `pose`
#[derive(Clone, Copy)]
pub struct Doing<'a> {
    pub movement: Movement,
    /// How far through the movement's motion
    pub frame: f32,
    pub crouched: bool,
    pub limp: bool,
    pub reloading: Option<Reloading>,
    /// The gun is firing, which the arms show whatever the legs do
    pub firing: bool,
    /// A wound's flinch motion and its frame. The original cuts it short when the player moves.
    pub flinch: Option<(&'a Motion, f32)>,
    pub peek: Option<Peek>,
    /// How far the hips are turned toward a side step, in radians (see `movement::hip_turn`)
    pub hip_turn: f32,
    /// Crouching down or standing up, which plays in place, and stepping round after turning in
    /// place: each its motion and how far through it. The viewer keeps the clocks of these.
    pub changing: Option<(&'a Motion, f32)>,
    pub shuffle: Option<(&'a Motion, f32)>,
    /// The time the fire motion and the kneel loop on, in seconds
    pub clock: f32,
    /// The gun in the hands is a grenade launcher
    pub launcher: bool,
    /// The motion a throw plays by its name (`Sim::throw_shown`), none for our one throw
    pub throw: Option<&'static str>,
}

/// A posed body, before it is put in the level
pub struct Pose {
    pub root: [f32; 3],
    pub rotations: Vec<[f32; 4]>,
    /// The arms are firing
    pub aiming: bool,
    /// Peeking, to the right or not
    pub peeking: Option<bool>,
    /// Stepping round after a turn in place
    pub shuffling: bool,
}

/// Lay an idle operative's `shown` motion over `pose`: its arms stay in their carry where it says so, and it blends in from
/// the motion before it
pub fn idle_over<'a>(skel: &Skeleton, pose: &mut Pose, motion: impl Fn(&'static str) -> Option<&'a Motion>, shown: idle_life::Shown) {
    let sample = |name: &'static str, frame: f32, looping: bool| {
        let m = motion(name)?;
        let frames = m.frames.max(1) as f32;
        Some(m.sample(if looping { frame % frames } else { frame.min(frames - 1.0) }))
    };
    let Some((mut root, mut rots)) = sample(shown.motion, shown.frame, shown.looping) else { return };
    if let Some((before, weight)) = shown.from.and_then(|(name, frame, looping, w)| Some((sample(name, frame, looping)?, w))) {
        for (q, b) in rots.iter_mut().zip(&before.1) {
            *q = crate::motion::slerp(*q, *b, weight);
        }
        root[1] += (before.0[1] - root[1]) * weight;
    }
    for b in skel.bones.iter().filter(|b| !(shown.carry_arms && is_arm(&b.name))) {
        if let (Some(r), Some(n)) = (pose.rotations.get_mut(b.anim_index), rots.get(b.anim_index)) {
            *r = *n;
        }
    }
    pose.root[1] = root[1];
}

/// How many frames a shell's motion takes to come in over what the arms were doing
const SHELL_BLEND: f32 = 5.0;

/// One shell into a shotgun: `motion`, `progress` of the way through, on both arms from the collar bones out, coming
/// in over its first `SHELL_BLEND` frames
pub fn play_shell(skel: &Skeleton, rotations: &mut [[f32; 4]], motion: &Motion, progress: f32) {
    let last = motion.frames.saturating_sub(1) as f32;
    let frame = progress.clamp(0.0, 1.0) * last;
    let (_, played) = motion.sample(frame);
    let weight = (frame / SHELL_BLEND).min(1.0);
    for b in skel.bones.iter().filter(|b| is_arm(&b.name)) {
        if let (Some(r), Some(a)) = (rotations.get_mut(b.anim_index), played.get(b.anim_index)) {
            *r = crate::motion::slerp(*r, *a, weight);
        }
    }
}

/// Pose a body for what it is doing. None without the motion for it.
pub fn pose(motions: &PlayerMotions, skel: &Skeleton, d: &Doing) -> Option<Pose> {
    // A shell leaves the legs, the chest and the head to the stance or the walk
    if let Some((r, motion)) = d.reloading.filter(|r| r.shell).zip(motions.reload_shell.as_ref()) {
        let movement = if d.movement == Movement::Reload { Movement::Idle } else { d.movement };
        let mut posed = pose(motions, skel, &Doing { reloading: None, firing: false, movement, ..*d })?;
        play_shell(skel, &mut posed.rotations, motion, r.progress);
        return Some(posed);
    }
    let Doing { movement, frame, crouched, limp, reloading, firing, flinch, peek, hip_turn, changing, shuffle, clock, launcher, throw: named } = *d;
    // A throw by its motion plays that one wherever our one throw would
    let named = named.and_then(|n| motions.throws.iter().find(|m| m.0 == n)).map(|m| &m.1);
    let of = |m: Movement, crouched: bool, limp: bool| named.filter(|_| m == Movement::Throw).or_else(|| motions.of(launcher, m, crouched, limp));
    let peeking = peek.filter(|_| flinch.is_none()).and_then(|k| motions.peek(k.right, k.crouched).map(|m| (m, k.frame, k.right)));
    let moving = motions.moving(movement);
    // A lean held while the body walks (`Sim::lean_move`) keeps the legs' cycle, with the lean on
    // the upper body only. Once the key is let go the lean unwinds on the whole body, as it did.
    let lean_walk = peeking.is_some() && moving && peek.is_some_and(|k| !k.returning);
    let reload = reloading.and_then(|r| motions.reload(r, crouched).map(|m| (m, reload_frame(r, crouched, m.frames.max(1) as f32))));
    // Crouched, firing and throwing are done kneeling, by the arms, as they are while the body
    // crouches down or stands up. A reload has a kneeling motion of its own.
    let kneeling = crouched && !moving && movement != Movement::Idle && !(movement == Movement::Reload && reload.is_some());
    let arms_only = kneeling || (changing.is_some() && movement != Movement::Idle);
    // A motion that loops on its own clock, whatever the body's frame
    let looping = |m: &Motion| (clock * 30.0) % m.frames.max(1) as f32;
    // Walking, a flinch plays on the upper body only. On the whole body it would slide.
    let layered = flinch.filter(|_| moving);
    let whole = flinch.filter(|_| !moving);
    let (mot, at) = match (whole, changing, shuffle, movement, reload) {
        (Some(f), ..) => f,
        _ if peeking.is_some() && !lean_walk => peeking.map(|(m, f, _)| (m, f))?,
        _ if layered.is_some() => (of(movement, crouched, limp)?, frame),
        (None, Some(change), ..) => change,
        (None, None, Some(s), ..) => s,
        (None, None, None, Movement::Reload, Some(shown)) => shown,
        _ if kneeling => {
            let knee = motions.of(launcher, Movement::Idle, true, false)?;
            (knee, looping(knee))
        }
        _ => (of(movement, crouched, limp)?, frame),
    };
    let (root, mut rots) = mot.sample(at.min(mot.frames.saturating_sub(1) as f32));
    // A reload keeps the arms busy, so they fire only outside one, and a flinch the same
    let aiming = (firing || movement == Movement::Fire) && reload.is_none() && flinch.is_none();
    // The legs come from the motion, and the upper body is layered over them.
    let shuffling = flinch.is_none() && peeking.is_none() && shuffle.is_some();
    if whole.is_none() && (peeking.is_none() || lean_walk) && (moving || arms_only || shuffling) {
        let fire = motions.of(launcher, Movement::Fire, crouched, false).filter(|_| aiming).map(|m| (m, looping(m)));
        let throw = of(Movement::Throw, crouched, false).filter(|_| (arms_only || shuffling) && movement == Movement::Throw).map(|m| (m, at));
        let flinched = layered.map(|(m, f)| (m, f.min(m.frames.saturating_sub(1) as f32)));
        let leaning = peeking.filter(|_| lean_walk).map(|(m, f, _)| (m, f));
        let upper = leaning.or(flinched).or(reload).or(fire).or(throw).or_else(|| motions.of(launcher, Movement::Idle, crouched, false).map(|hold| (hold, 0.0)));
        if let Some((upper, upper_at)) = upper {
            let (_, hold_rots) = upper.sample(upper_at);
            // The hips of a crouched move pitch well forward of the kneeling hold's. Crouched,
            // the chest keeps its facing from the hold, or the gun would point at the floor.
            // A layered flinch gets the same chest correction.
            let hips = skel.bones.iter().find(|b| b.name == "Hips").map(|b| b.anim_index);
            let (from, to) = match hips.and_then(|h| Some((*hold_rots.get(h)?, *rots.get(h)?))) {
                Some((held, under)) if crouched || changing.is_some() || layered.is_some() || lean_walk => (held, under),
                _ => ([0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0]),
            };
            let undo = [-to[0], -to[1], -to[2], to[3]];
            for b in &skel.bones {
                if is_upper_body(&b.name) {
                    if let (Some(r), Some(h)) = (rots.get_mut(b.anim_index), hold_rots.get(b.anim_index)) {
                        *r = if b.name == "Chest" { quat_mul(undo, quat_mul(from, *h)) } else { *h };
                    }
                }
            }
        }
    }
    // Leaning, the arms alone still reload, fire and throw, from the leaned chest, as the
    // original plays those on the arms
    if let (Some(_), None) = (peeking, flinch) {
        let fire = motions.of(launcher, Movement::Fire, crouched, false).filter(|_| aiming).map(|m| (m, looping(m)));
        let throw = of(Movement::Throw, crouched, false).filter(|_| movement == Movement::Throw).map(|m| (m, frame));
        if let Some((arms, arms_at)) = reload.or(fire).or(throw) {
            let (_, arm_rots) = arms.sample(arms_at);
            for b in skel.bones.iter().filter(|b| is_arm(&b.name)) {
                if let (Some(r), Some(a)) = (rots.get_mut(b.anim_index), arm_rots.get(b.anim_index)) {
                    *r = *a;
                }
            }
        }
    }
    // Going forward or back and to the side, the hips turn toward the way the body goes. The
    // chest turns back as far so the upper body keeps facing the aim. A flinch on the whole
    // body is left as it is.
    let bone = |name: &str| skel.bones.iter().find(|b| b.name == name).map(|b| b.anim_index);
    if let (None, Some(h), Some(c)) = (whole, bone("Hips"), bone("Chest")) {
        if let (Some(&hips), Some(&chest)) = (rots.get(h), rots.get(c)) {
            let inverse = |q: [f32; 4]| [-q[0], -q[1], -q[2], q[3]];
            let q = [0.0, (hip_turn / 2.0).sin(), 0.0, (hip_turn / 2.0).cos()];
            rots[h] = quat_mul(q, hips);
            rots[c] = quat_mul(inverse(hips), quat_mul(inverse(q), quat_mul(hips, chest)));
        }
    }
    Some(Pose { root, rotations: rots, aiming, peeking: peeking.map(|p| p.2), shuffling })
}

/// Where the middle of a grenade in the hand is from the wrist, in the hand's own axes: along it to the palm, and across
pub const GRENADE_IN_HAND: [f32; 3] = [5.0, -10.0, 0.0];

/// The bone of the hand a man holds a grenade in: the left, but the right while he leans right
pub fn grenade_hand(leans_right: bool) -> &'static str {
    if leans_right { "RightHand" } else { "LeftHand" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::characters::Characters;
    use std::path::Path;
    use crate::sim::movement::Reloading;

    fn doing<'a>(movement: Movement, frame: f32, flinch: Option<(&'a Motion, f32)>) -> Doing<'a> {
        Doing { movement, frame, crouched: false, limp: false, reloading: None, firing: false, flinch, peek: None, hip_turn: 0.0, changing: None, shuffle: None, clock: 0.0, launcher: false, throw: None }
    }

    #[test]
    fn a_grenade_is_held_in_the_left_hand_and_leaning_right_in_the_right() {
        assert_eq!([false, true].map(grenade_hand), ["LeftHand", "RightHand"]);
    }

    #[test]
    fn a_launcher_is_fired_with_its_own_arms_standing_and_crouched() {
        let clip = |name: &str| Motion { name: name.to_string(), frames: 1, key_interval: 1, keys: Vec::new(), velocity: [0.0; 3] };
        let mut motions = PlayerMotions::load(None, |slot, name| (slot.ends_with("fire") || slot == "crouch_idle").then(|| clip(name)));
        let named = |m: &PlayerMotions, launcher, crouched| m.of(launcher, Movement::Fire, crouched, false).map(|m| m.name.clone()).unwrap_or_default();
        assert_eq!([named(&motions, true, false), named(&motions, true, true)], ["twru_s9", "twrc_s9"]);
        assert_eq!([named(&motions, false, false), named(&motions, false, true)], ["fire_up_mp5k"; 2]);
        assert_eq!(motions.of(true, Movement::Idle, true, false).unwrap().name, "crouch_arms_mp5k");
        // Without the game's clip the arms fire as with any gun
        motions.launcher_fire = None;
        assert_eq!(named(&motions, true, false), "fire_up_mp5k");
    }

    fn same(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(&b).map(|(x, y)| x * y).sum::<f32>().abs() > 0.9999
    }

    #[test]
    fn a_wound_flinches_the_upper_body_of_a_walking_player_and_the_whole_body_of_one_standing() {
        let Some(chars) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let (Some(rig), Some(flinch), Some(walk)) = (chars.rig.as_ref(), chars.motions.get("thwu_bf"), chars.player.get(Movement::Walk, false, false)) else { return };
        let skel = &rig.skeleton;
        let bone = |name: &str| skel.bones.iter().find(|b| b.name == name).unwrap().anim_index;
        let (frame, at) = (7.0, 12.0);
        let (_, flinched) = flinch.sample(at);
        let (_, walked) = walk.sample(frame);

        let walking = super::pose(&chars.player, skel, &doing(Movement::Walk, frame, Some((flinch, at)))).unwrap();
        assert!(!walking.aiming);
        for b in &skel.bones {
            let (got, flinch_rot, walk_rot) = (walking.rotations[b.anim_index], flinched[b.anim_index], walked[b.anim_index]);
            match b.name.as_str() {
                "Chest" => {}
                n if is_upper_body(n) => assert_eq!(got, flinch_rot, "{n}"),
                n => assert_eq!(got, walk_rot, "{n}"),
            }
        }
        // The chest keeps the flinch's facing. Its rotation is relative to the hips, so compare it
        // with them applied.
        let (h, c) = (bone("Hips"), bone("Chest"));
        let facing = |hips: [f32; 4], chest: [f32; 4]| quat_mul(hips, chest);
        assert!(same(facing(walking.rotations[h], walking.rotations[c]), facing(flinched[h], flinched[c])));
        assert_ne!(walked[h], flinched[h], "the flinch and the walk should not share hips for this to test anything");

        let standing = super::pose(&chars.player, skel, &doing(Movement::Idle, 0.0, Some((flinch, at)))).unwrap();
        assert_eq!(standing.rotations, flinched);

        let healthy = super::pose(&chars.player, skel, &doing(Movement::Walk, frame, None)).unwrap();
        assert_eq!(healthy.rotations[bone("LeftUpLeg")], walked[bone("LeftUpLeg")]);
    }

    #[test]
    fn a_limping_player_walks_the_wounded_walk_with_a_flinch_over_it() {
        let Some(chars) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let (Some(rig), Some(flinch), Some(healthy), Some(limp)) = (
            chars.rig.as_ref(), chars.motions.get("thwu_bf"), chars.player.get(Movement::Walk, false, false), chars.player.get(Movement::Walk, false, true),
        ) else { return };
        assert!(!std::ptr::eq(healthy, limp));
        let skel = &rig.skeleton;
        let leg = skel.bones.iter().find(|b| b.name == "LeftUpLeg").unwrap().anim_index;
        let (frame, at) = (7.0, 12.0);
        let limping = Doing { limp: true, ..doing(Movement::Walk, frame, None) };
        let walking = super::pose(&chars.player, skel, &limping).unwrap();
        assert_eq!(walking.rotations[leg], limp.sample(frame).1[leg]);
        assert_ne!(walking.rotations[leg], healthy.sample(frame).1[leg]);
        let (_, flinched) = flinch.sample(at);
        let hit = super::pose(&chars.player, skel, &Doing { flinch: Some((flinch, at)), ..limping }).unwrap();
        assert_eq!(hit.rotations[leg], walking.rotations[leg]);
        let arm = skel.bones.iter().find(|b| b.name == "LeftUpArm").unwrap().anim_index;
        assert_eq!(hit.rotations[arm], flinched[arm]);
        assert!(std::ptr::eq(chars.player.get(Movement::Walk, true, true).unwrap(), chars.player.get(Movement::Walk, true, false).unwrap()));
        assert!(!std::ptr::eq(chars.player.get(Movement::Run, true, true).unwrap(), chars.player.get(Movement::Run, true, false).unwrap()));
    }

    /// Leaning and walking (`Sim::lean_move`), the body slid in the lean pose with no legs. The
    /// legs play the cycle that matches the movement and the lean stays on the upper body.
    #[test]
    fn a_leaning_body_that_moves_walks_or_steps_with_the_lean_on_its_upper_body() {
        let Some(chars) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let skel = match chars.rig.as_ref() { Some(r) => &r.skeleton, None => return };
        let bone = |name: &str| skel.bones.iter().find(|b| b.name == name).unwrap().anim_index;
        for right in [false, true] {
            let Some(lean) = chars.player.peek(right, false) else { return };
            let (at, frame) = (lean.frames.saturating_sub(1).min(8) as f32, 7.0);
            let (_, leaned) = lean.sample(at);
            for movement in [Movement::Walk, Movement::StrafeLeft, Movement::StrafeRight] {
                let Some(cycle) = chars.player.get(movement, false, false) else { continue };
                let (_, cycled) = cycle.sample(frame);
                let peek = Some(Peek { right, crouched: false, frame: at, returning: false });
                let pose = super::pose(&chars.player, skel, &Doing { peek, ..doing(movement, frame, None) }).unwrap();
                assert_eq!(pose.peeking, Some(right));
                for b in skel.bones.iter().filter(|b| !is_upper_body(&b.name)) {
                    assert_eq!(pose.rotations[b.anim_index], cycled[b.anim_index], "{:?} {}", movement, b.name);
                }
                for n in ["Neck", "Head"] {
                    assert_eq!(pose.rotations[bone(n)], leaned[bone(n)], "{n}");
                }
                // The chest keeps the lean's facing, whatever the legs' hips do
                let (h, c) = (bone("Hips"), bone("Chest"));
                assert!(same(quat_mul(pose.rotations[h], pose.rotations[c]), quat_mul(leaned[h], leaned[c])));
            }
            // Leaning still, the lean takes the whole body, as it did
            let still = super::pose(&chars.player, skel, &Doing { peek: Some(Peek { right, crouched: false, frame: at, returning: false }), ..doing(Movement::Idle, 0.0, None) }).unwrap();
            assert!(still.rotations.iter().zip(&leaned).all(|(a, b)| same(*a, *b)));
        }
    }

    /// With the lean key let go the body may walk on while the lean unwinds: that plays the
    /// whole-body lean, not the legs.
    #[test]
    fn an_unwinding_lean_keeps_the_whole_body_lean_whatever_the_legs_do() {
        let Some(chars) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let skel = match chars.rig.as_ref() { Some(r) => &r.skeleton, None => return };
        let Some(lean) = chars.player.peek(false, false) else { return };
        let at = lean.frames.saturating_sub(1).min(8) as f32;
        let (_, leaned) = lean.sample(at);
        let peek = Some(Peek { right: false, crouched: false, frame: at, returning: true });
        let pose = super::pose(&chars.player, skel, &Doing { peek, ..doing(Movement::Walk, 7.0, None) }).unwrap();
        assert!(pose.rotations.iter().zip(&leaned).all(|(a, b)| same(*a, *b)));
    }

    #[test]
    fn an_idle_motion_is_laid_over_the_body_and_leaves_the_arms_where_it_says() {
        let Some(chars) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let (Some(rig), Some(look)) = (chars.rig.as_ref(), chars.motions.get("tmib_1")) else { panic!("the game's files have tmib_1") };
        let skel = &rig.skeleton;
        let carried = super::pose(&chars.player, skel, &doing(Movement::Idle, 0.0, None)).unwrap();
        let (_, played) = look.sample(30.0);
        for carry_arms in [true, false] {
            let mut pose = super::pose(&chars.player, skel, &doing(Movement::Idle, 0.0, None)).unwrap();
            let shown = idle_life::Shown { motion: "tmib_1", frame: 30.0, looping: false, carry_arms, from: None };
            idle_over(skel, &mut pose, |m| chars.motions.get(m), shown);
            for b in &skel.bones {
                let want = if carry_arms && is_arm(&b.name) { carried.rotations[b.anim_index] } else { played[b.anim_index] };
                assert!(same(pose.rotations[b.anim_index], want), "{carry_arms} {}", b.name);
            }
        }
    }

    #[test]
    fn a_shell_is_loaded_by_both_arms_alone_standing_crouched_and_walking() {
        let Some(chars) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let (Some(rig), Some(shell)) = (chars.rig.as_ref(), chars.player.reload_shell.as_ref()) else { return };
        let skel = &rig.skeleton;
        let (_, played) = shell.sample(0.5 * (shell.frames - 1) as f32);
        let half = Some(Reloading { progress: 0.5, empty: false, own_pace: true, shell: true });
        for (movement, under, crouched) in [(Movement::Reload, Movement::Idle, false), (Movement::Reload, Movement::Idle, true), (Movement::Walk, Movement::Walk, false), (Movement::Walk, Movement::Walk, true)] {
            let plain = super::pose(&chars.player, skel, &Doing { crouched, ..doing(under, 7.0, None) }).unwrap();
            let loading = super::pose(&chars.player, skel, &Doing { crouched, reloading: half, ..doing(movement, 7.0, None) }).unwrap();
            for b in &skel.bones {
                let want = if is_arm(&b.name) { played[b.anim_index] } else { plain.rotations[b.anim_index] };
                assert!(same(loading.rotations[b.anim_index], want), "{movement:?} crouched {crouched}: {}", b.name);
            }
            assert_eq!(loading.root, plain.root);
        }
        // It comes in over the first five frames
        let first = Some(Reloading { progress: 0.0, empty: false, own_pace: true, shell: true });
        let plain = super::pose(&chars.player, skel, &doing(Movement::Idle, 0.0, None)).unwrap();
        let begun = super::pose(&chars.player, skel, &Doing { reloading: first, ..doing(Movement::Reload, 0.0, None) }).unwrap();
        assert!(begun.rotations.iter().zip(&plain.rotations).all(|(a, b)| same(*a, *b)));
    }
}
