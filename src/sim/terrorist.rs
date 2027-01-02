//! What a mission's terrorists do about the players: see them, turn to them and fire, through
//! the same spread as players (sim/aim.rs). How they see, aim and when they pull the trigger are
//! the original's (docs/terrorist-ai.md); what is not known of it is left neutral here, and our
//! own rules say so. They take aim at a player only near where they face, and their aim swings
//! across to them, ever faster, before they fire.

use std::rc::Rc;

use crate::mission::{Alertness, Condition, Plan, Reaction, Roe, Speed, Stance, Step};
use crate::plan::Grenade;
use crate::sim::hearing::{self, LOUD, kind};
use crate::sim::characters::Gait;
use crate::sim::aim::{Aim, Gun, Handling, Pace};
use crate::sim::original_ai::{self, SlotType};

pub mod more;
mod post;
mod team;

type V3 = [f32; 3];

/// The normal view angle, the full width, in degrees: the original's 1.8 radians
pub const NORMAL_VIEW: f32 = 1.8 * 180.0 / std::f32::consts::PI;
/// Within this they see a player whichever way they face
pub const CLOSE: f32 = 250.0;
/// How much further than they see in full they glimpse someone
pub const GLIMPSE: f32 = 1.75;
/// Degrees a second they turn: half a turn a second, as every character turns on its keys.
/// Whether the original's terrorists turn by it too is not known for sure, and nothing makes an
/// alert one turn faster.
pub const TURN_RATE: f32 = 180.0;
/// How long a terrorist standing, squatting or kneeling takes to raise its weapon before it can
/// fire, easing from waiting into aiming. The original blends into its weapon's hold over a
/// length it sets at run time: not known; neutral, no wait.
pub const RAISE_SECONDS: f32 = 0.0;
/// The original's motions for standing up with the rifle from leaning and from slouching
pub const RAISE_MOTIONS: [&str; 2] = ["rmt_llup", "rmt_slup"];

/// Which way the `k`th pellet of a shot along `dir` goes: off it by up to `spread`
/// in 100 across and up, `u` (each 0 to 1) saying how far, in each quarter round it in turn so
/// that the pellets spread all round
pub fn pellet(dir: V3, k: u32, spread: f32, u: [f32; 2]) -> V3 {
    let (sx, sy) = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)][(k % 4) as usize];
    let (x, y) = (sx * u[0] * spread, sy * u[1] * spread);
    // Across: level and square to the shot; up: square to both
    let flat = (dir[0] * dir[0] + dir[2] * dir[2]).sqrt();
    let across = if flat > 1e-4 { [dir[2] / flat, 0.0, -dir[0] / flat] } else { [1.0, 0.0, 0.0] };
    let up = [dir[1] * across[2] - dir[2] * across[1], dir[2] * across[0] - dir[0] * across[2], dir[0] * across[1] - dir[1] * across[0]];
    let v = [0, 1, 2].map(|c| dir[c] * 100.0 + across[c] * x + up[c] * y);
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    v.map(|c| c / len)
}

/// The motions a terrorist's arms play with a weapon, each standing and then kneeling
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arms {
    pub hold: [&'static str; 2],
    pub fire: [&'static str; 2],
    pub reload: Option<[&'static str; 2]>,
}

/// One tick of a terrorist's fire mode under `Sim::fire_select`: its gun is set as the option says on its first tick, and from
/// the next its brain presses the fire mode key, every second tick, until the gun is in the mode it wants (auto, else burst,
/// else single), as the brain of an operative the AI plays does. Nothing with no gun or no rounds left.
pub(super) fn select_fire(mind: &mut Mind, weapon: Option<&crate::weapon::Weapon>, starts: super::arms::StartModes, global: super::arms::StartPref) {
    let Some(w) = weapon else { return };
    if mind.fire.is_none() {
        mind.fire = Some(starts.of(w, true, global));
        return;
    }
    let now_in = mind.fire.unwrap_or_default();
    let wants = w.modes.brain_wants(false);
    // (the body takes no press while it switches guns or reloads)
    let press = wants != now_in && !mind.fire_key && mind.reload_until.is_none() && (mind.ammo > 0 || mind.magazines > 0 || mind.loose > 0);
    if press {
        mind.fire = Some(w.modes.cycle(now_in));
    }
    mind.fire_key = press;
}

/// The arms a terrorist's weapon gives it, as the original's tables have them for terrorists:
/// the hold by how the weapon is held, firing by its kind, and the
/// reload by how it reloads
pub fn arms(w: &crate::weapon::Weapon) -> Arms {
    let hold = match w.hold.as_str() {
        "pistol" | "compact" => ["rwru_p1", "rwrc_p1"],
        "subgun" => ["rwru_s1", "rwrc_s1"],
        "long arm" | "sniper" => ["rwru_l1", "rwrc_l1"],
        _ => ["rmr_up", "rmr_cr"],
    };
    let fire = match w.class.as_str() {
        "subgun" => ["rwru_s9", "twrc_s9"],
        "long arm" | "sniper" | "bolt action" => ["rwru_l9", "rwrc_l9"],
        "grenade launcher" => ["rwru_s9", "rwrc_s9"],
        _ => ["rwru_p9", "rwrc_p9"],
    };
    let reload = match w.reload_class.as_str() {
        "pistol" => Some(["ter_pis_mag_change", "mg_w1_cr"]),
        "subgun" => Some(["ter_mag_change", "twm_mp3"]),
        "shotgun" => Some(["twm_shu_loop", "twm_shu_loop"]),
        "bolt action" => Some(["twm_shu", "twm_snc"]),
        _ => None,
    };
    Arms { hold, fire, reload }
}
/// Through walls a sound carries this much of its reach (a guess)
pub const MUFFLED: f32 = 0.5;
/// Seconds a terrorist who heard something keeps its weapon up toward it, and (from recording
/// version 23) how long its walk to see lasts: the original's step for a heard sound is dropped
/// 10 seconds after it was given
pub const HEARD_SECONDS: f32 = 10.0;
/// How fast they walk and run (units a second): the original's rmu_wk2, rmu_wk3 and rmu_wk1
pub const WALK_SPEED: f32 = 244.0;
pub const RUN_SPEED: f32 = 466.0;
pub const CREEP_SPEED: f32 = 166.0;

/// Every motion `Npc::legs` may name, in the order a snapshot numbers them
pub const LEG_MOTIONS: [&str; 24] = [
    "rmu_wk0", "rmu_wk1", "rmu_wk2", "rmu_wk3", "rmu_bk1", "rmu_bk2", "rmu_wrn", "rmu_wwk1", "rmu_wwk2", "rmu_wbk1", "rmu_wbk2",
    "hmu_rn", "hmu_wk1", "hmu_wk2", "hmu_bk1", "hmu_bk2", "tms_l1", "tms_l2", "tms_r1", "tms_r2", "tmu_wlf1", "tmu_wrt1",
    "hmu_rna", "rmc_bk",
];

/// Which way a man walks as he faces: a side step is to his own left or right
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Ahead,
    Back,
    Left,
    Right,
}

/// The motion a terrorist's legs play walking `way` at `gait`. Once a leg has been hit (`wounded`) it is the limping
/// set. Else a side step is the same for every man; ahead, a Bored man walks and creeps at his own even as he panics;
/// else a panicking man has the panic set.
pub fn leg_motion(gait: Gait, way: Way, wounded: bool, bored: bool, panic: bool) -> &'static str {
    use Gait::{Creep, Run, Walk};
    let pick = |limping, panicking, own| if wounded { limping } else if panic { panicking } else { own };
    match (way, gait) {
        (Way::Ahead, Run) => pick("rmu_wrn", "hmu_rn", "rmu_wk3"),
        (Way::Ahead, Walk) if bored && !wounded => "rmu_wk0",
        (Way::Ahead, Creep) if bored && !wounded => "rmu_wk0",
        (Way::Ahead, Walk) => pick("rmu_wwk2", "hmu_wk2", "rmu_wk2"),
        (Way::Ahead, Creep) => pick("rmu_wwk1", "hmu_wk1", "rmu_wk1"),
        (Way::Back, Run) => pick("rmu_wbk2", "hmu_bk2", "rmu_bk2"),
        (Way::Back, Walk) => pick("rmu_wbk2", "hmu_bk2", "rmu_bk1"),
        (Way::Back, Creep) => pick("rmu_wbk1", "hmu_bk1", "rmu_bk1"),
        (Way::Left, _) if wounded => "tmu_wlf1",
        (Way::Right, _) if wounded => "tmu_wrt1",
        (Way::Left, Run) => "tms_l2",
        (Way::Left, _) => "tms_l1",
        (Way::Right, Run) => "tms_r2",
        (Way::Right, _) => "tms_r1",
    }
}

/// The ground speed of each of `LEG_MOTIONS`, by the root travel of the motion's own file
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LegPace([Option<f32>; LEG_MOTIONS.len()]);

impl LegPace {
    /// From how far each motion travels a frame at the base rate. A motion that is missing or has no usable travel has no
    /// speed, and its man walks as with no table; None when not one has a speed
    pub fn from_travel(travel: impl Fn(&str) -> Option<f32>) -> Option<LegPace> {
        let speeds = LEG_MOTIONS.map(|name| travel(name).and_then(travel_speed));
        speeds.iter().any(Option::is_some).then_some(LegPace(speeds))
    }

    /// The speeds of the motions in the game's files
    pub fn load() -> Option<LegPace> {
        // A side step's travel is across the man, the rest ahead or back
        LegPace::from_travel(|name| super::characters::load_motion(name).map(|m| m.velocity[0].abs().max(m.velocity[2].abs())))
    }

    pub fn speed(&self, name: &str) -> Option<f32> {
        LEG_MOTIONS.iter().position(|&m| m == name).and_then(|i| self.0[i])
    }
}

/// The speed of a motion that travels `travel` units a frame at the base rate; None when that is not usable (zero,
/// negative or not a number: a missing or malformed tail reads as zero)
fn travel_speed(travel: f32) -> Option<f32> {
    (travel.is_finite() && travel > 0.0).then(|| travel / MOTION_FRAME_TIME).filter(|s| s.is_finite() && s * crate::sim::TICK >= MIN_STEP)
}

/// How fast a terrorist walks by the motion he plays (`Sim::terrorist_pace`), as the root travel of the motion's own file:
/// a Bored one walks and creeps at `bored`, an alerted one walks at `walk` and creeps at `creep`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkPace {
    pub bored: f32,
    pub walk: f32,
    pub creep: f32,
}

/// The least a man's step in one tick may be for a motion's travel to count: a smaller one would not move a map coordinate of
/// 32-bit precision (they are spaced about 0.004 apart from 32768 on), and the man would play his walk standing still
const MIN_STEP: f32 = 0.01;

/// The time one frame of a walk motion lasts at its base playback rate, in seconds
pub const MOTION_FRAME_TIME: f32 = 0.03;

impl WalkPace {
    /// The speeds of motions that travel `bored`, `walk` and `creep` units a frame at the base rate; None when one has no
    /// usable travel (zero, negative or not a number: a missing or malformed tail reads as zero)
    pub fn from_travel(bored: f32, walk: f32, creep: f32) -> Option<WalkPace> {
        Some(WalkPace { bored: travel_speed(bored)?, walk: travel_speed(walk)?, creep: travel_speed(creep)? })
    }

    /// The speeds of rmu_wk0, rmu_wk2 and rmu_wk1 in the game's files; None when one cannot be read or has no usable travel
    pub fn load() -> Option<WalkPace> {
        let travel = |name: &str| super::characters::load_motion(name).map(|m| m.velocity[2].abs());
        WalkPace::from_travel(travel("rmu_wk0")?, travel("rmu_wk2")?, travel("rmu_wk1")?)
    }
}

/// A noise a terrorist may hear: footsteps, which do not carry through walls, or any other
/// sound
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Noise {
    Footstep,
    Sound,
    /// A door opening or shutting: heard only along the rooms, as far as `hearing::DOOR_REACH`
    Door,
    /// A grenade going off
    Blast,
}

/// How sure a terrorist is of a threat, as the mission's triggers grade it: the
/// worst of the threats it knows of
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Threat {
    #[default]
    None,
    /// It heard something quiet: a door, or footsteps through a wall
    Suspicious,
    /// It heard footsteps or gunfire far off
    Distant,
    /// It heard them near, saw an enemy a while ago, or was shot
    Immediate,
    /// It sees an enemy now
    Deadly,
}

impl Threat {
    /// The threat of the original's threat awareness, 0 (none) to 4 (deadly)
    pub fn of_level(level: u8) -> Threat {
        [Threat::None, Threat::Suspicious, Threat::Distant, Threat::Immediate, Threat::Deadly][level.min(4) as usize]
    }
}

/// A threat a terrorist knows of, and when it last noticed it (the original keeps five)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Known {
    pub sign: Sign,
    /// The player it is, when known
    pub who: Option<usize>,
    pub at: V3,
    pub since: f32,
    /// The original's slot for it (see `Sign::slot`): its type and level, and the (room, area) it
    /// is in, none while the level's areas are not read
    pub ty: SlotType,
    pub level: u8,
    pub area: Option<(u32, u32)>,
    /// Which of the five slots it is in, by the original's rules (`Sim::original_hearing`): the
    /// table is kept in slot order. Without them it is 0 and the table in the order noticed.
    pub slot: u8,
}

impl Known {
    /// A threat of `sign`, in the slot its sign stands for
    pub fn of(sign: Sign, who: Option<usize>, at: V3, since: f32) -> Known {
        let (ty, level) = sign.slot();
        Known { sign, who, at, since, ty, level, area: None, slot: 0 }
    }

    /// The slot as the original's rules read it, at `now`
    pub fn view(&self, now: f32) -> original_ai::Slot {
        original_ai::Slot { ty: self.ty, level: self.level, who: self.who, at: self.at, area: self.area, age: now - self.since }
    }
}

/// How a terrorist came to know of a threat
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Seen,
    Shot,
    Heard,
    /// A door, or footsteps through a wall
    Quiet,
}

impl Sign {
    /// The type and level of the original's threat slot it is kept as. Someone seen is the
    /// original's own (seen, 4). The others stand in until the sounds are heard by the original's
    /// kinds: a heard sound is (heard, 2) and a quiet one (heard, 1), which reads as the same
    /// threat and is forgotten as soon as before; being shot is ours, a hint at 3, as sure as
    /// before.
    pub fn slot(self) -> (SlotType, u8) {
        match self {
            Sign::Seen => (SlotType::Seen, 4),
            Sign::Shot => (SlotType::Hint, 3),
            Sign::Heard => (SlotType::Heard, 2),
            Sign::Quiet => (SlotType::Heard, 1),
        }
    }
}

/// Note a threat in a table of at most five, or that one in it is still there: the same sign and
/// who within 50 units of where it was. With no room for it, the oldest is forgotten. A team keeps
/// its threats this way too.
pub fn remember(known: &mut Vec<Known>, sign: Sign, who: Option<usize>, at: V3, now: f32) {
    let near = |k: &Known| k.sign == sign && k.who == who && super::dist3(k.at, at) < 50.0;
    if let Some(k) = known.iter_mut().find(|k| near(k)) {
        (k.at, k.since) = (at, now);
        return;
    }
    if known.len() >= KNOWN {
        let oldest = (0..known.len()).min_by(|&a, &b| known[a].since.total_cmp(&known[b].since)).unwrap();
        known.remove(oldest);
    }
    known.push(Known::of(sign, who, at, now));
}

/// Note a threat in a table of five slots by the original's rules (`Sim::original_hearing`), the
/// table kept in slot order: in the slot it refreshes, else in the lowest-level slot
/// (`original_ai::slot_to_write`). A refreshed slot is noticed now, at the new place (ours: which
/// of its fields the original rewrites is not known); any other takes the new threat whole.
pub fn remember_slot(known: &mut Vec<Known>, sign: Sign, who: Option<usize>, at: V3, now: f32) {
    let (ty, level) = sign.slot();
    remember_slot_as(known, sign, ty, level, who, at, now);
}

/// As `remember_slot`, for a threat whose slot type and level are given (a sound, by the
/// original's kinds: `hearing::heard`) rather than its sign's
pub fn remember_slot_as(known: &mut Vec<Known>, sign: Sign, ty: SlotType, level: u8, who: Option<usize>, at: V3, now: f32) {
    remember_slot_in(known, sign, ty, level, who, at, None, now);
}

/// As `remember_slot_as`, for a threat in the level's (room, area) `area` (`original_ai::area_of`),
/// which a slot is refreshed only within
#[allow(clippy::too_many_arguments)]
pub fn remember_slot_in(known: &mut Vec<Known>, sign: Sign, ty: SlotType, level: u8, who: Option<usize>, at: V3, area: Option<(u32, u32)>, now: f32) {
    remember_slot_by(false, known, sign, ty, level, who, at, area, now);
}

/// As `remember_slot_in`; with `whole` (`Sim::shared_targets`) a refreshed slot is rewritten whole, as the original's is
#[allow(clippy::too_many_arguments)]
fn remember_slot_by(whole: bool, known: &mut Vec<Known>, sign: Sign, ty: SlotType, level: u8, who: Option<usize>, at: V3, area: Option<(u32, u32)>, now: f32) {
    let new = Known { ty, level, area, ..Known::of(sign, who, at, now) };
    let mut slots = [None; original_ai::SLOTS];
    for k in known.iter() {
        slots[k.slot as usize] = Some(k.view(now));
    }
    let i = original_ai::slot_to_write(&slots, who, new.ty, new.level, at, new.area);
    match known.iter_mut().find(|k| k.slot as usize == i) {
        Some(k) if !whole && original_ai::refreshes(&k.view(now), who, new.ty, new.level, at, new.area) => (k.at, k.since) = (at, now),
        Some(k) => *k = Known { slot: i as u8, ..new },
        None => {
            known.push(Known { slot: i as u8, ..new });
            known.sort_by_key(|k| k.slot);
        }
    }
}

/// Note a threat by the original's rules (`remember_slot`) or by ours (`remember`)
pub fn remember_as(known: &mut Vec<Known>, sign: Sign, who: Option<usize>, at: V3, now: f32, original: bool) {
    if original {
        remember_slot(known, sign, who, at, now);
    } else {
        remember(known, sign, who, at, now);
    }
}

/// Forget the threats of a table kept for long (`original_ai::forgotten`: a faint one after 5
/// seconds, else 40, or 15 kept by an `operative`), and those that are `gone`. Ours kept a quiet
/// threat 5 seconds and any other 40 too.
pub fn forget_old(known: &mut Vec<Known>, now: f32, operative: bool, gone: impl Fn(usize) -> bool) {
    known.retain(|k| !original_ai::forgotten(now - k.since, k.level, operative, k.who.is_some_and(&gone)));
}

/// A threat slot's `who` for a hostage who counts as an enemy (`Sim::hostage_surrender`): this and his character
pub const HOSTAGE_WHO: usize = 1 << 20;
/// The most threats a terrorist keeps track of
const KNOWN: usize = original_ai::SLOTS;
/// Heard nearer than this, a threat is Immediate, else Distant
const NEAR_THREAT: f32 = original_ai::AWARE_NEAR;
/// How near another terrorist it sees stands for the original's fear to count it as a friend near
/// it, which calms it (`Sim::original_terrorists`)
pub const NEAR_FRIEND: f32 = 1000.0;
/// The cries a terrorist that gives up picks from, a third each (re_sur1 to re_sur3)
const SURRENDER_CRIES: u64 = 3;
/// Seconds between a calm or suspicious terrorist's looks for bodies (`Sim::original_terrorists`)
pub const BODY_SCAN_SECONDS: f32 = 2.0;

/// Seconds of nothing new after which a suspicious terrorist is bored again
const CALM_SECONDS: f32 = original_ai::READY_CALM;

/// Where a trigger plan stands by the original's rules
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Armed {
    Armed,
    /// The one set off last
    Fired,
    /// Ruled out for good by a more urgent plan's firing
    Deleted,
}

/// The order a team's trigger plans are tried in: the lowest priority number first, and among
/// equals the one read later first
pub fn trigger_order(priorities: &[u32]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..priorities.len()).collect();
    order.sort_by_key(|&k| (priorities[k], std::cmp::Reverse(k)));
    order
}

/// Each plan's state after plan `k` is set off: the ones less urgent than it (a higher number than
/// its own, or than one less with `only`, `RemoveSamePriorityTriggers`) are deleted for good, the
/// other living ones armed again, and `k` marked fired
pub fn after_firing(states: &[Armed], priorities: &[u32], k: usize, only: bool) -> Vec<Armed> {
    let p = priorities[k] as i64 - only as i64;
    states.iter().enumerate().map(|(j, &s)| {
        if j == k {
            Armed::Fired
        } else if s == Armed::Deleted || priorities[j] as i64 > p {
            Armed::Deleted
        } else {
            Armed::Armed
        }
    }).collect()
}

/// What a team's members are sure of, which its trigger plans go by: which threat levels and
/// which awarenesses (0 none, 1 suspicious, 2 aware) any of them has
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TeamState {
    pub threats: [bool; 5],
    pub awareness: [bool; 3],
    /// The kinds of sound any of them has heard (`hearing::kind`), alarms included
    pub sounds: u8,
    /// By the original's hearing: the kinds of the sounds any of them heard when they last listened
    /// (`hearing::Kind` bits), alarms included, which `by_kind` says the `Sound` words go by
    pub heard: u16,
    pub by_kind: bool,
    /// Seconds since the game began, which `Trigger Time` counts
    pub time: f32,
}

/// A team's orders from its mission: its plan, the plans it turns to when set off, and the
/// mission's zones (their rooms, by zone)
#[derive(Clone, Debug, Default)]
pub struct Orders {
    pub plan: Plan,
    pub reactions: Vec<Reaction>,
    pub zones: std::collections::HashMap<u32, Vec<u32>>,
    /// The mission's objective objects, which `ManipulateObject` works
    pub objects: std::collections::HashMap<String, crate::mission::Objective>,
    /// The throws its team has taken on, by the plan (the trigger plan it turned to, if one) and
    /// the step: one of the team throws each, the rest go on
    pub claimed: std::cell::RefCell<std::collections::HashSet<(Option<usize>, usize)>>,
    /// The team's EngageHostages flag, which any member's `EngageHostagesOn` or `EngageHostagesOff` step sets
    /// (`Sim::hostage_enemy`)
    pub engage_hostages: std::cell::Cell<bool>,
    /// A team of a hunt, whose plan has no steps: its men keep their own places (`Sim::team_follow`)
    pub hunt: bool,
}

/// What the terrorists have done that the rest of the game may want to know of
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    /// Grenades they have thrown
    pub grenades: u32,
    /// The objects they have worked (`ManipulateObject`): its name, who, and when
    pub objects: Vec<(String, usize, f32)>,
    /// How many of those the rules have been told of (see `report_worked_objects`)
    pub reported: usize,
    /// Whether a radio call has set off the alarm (`Trigger Sound Alarm`)
    pub alarm: bool,
}

/// Seconds a terrorist patrolling its zones stays in each room it comes to: ours, for the patrol
/// to the rooms' centres (`Sim::room_centre_patrol`)
pub const ZONE_PAUSE: f32 = 3.0;

/// Where a plan's way sends a terrorist next
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    At(V3),
    /// A room of its zones
    Room(u32),
    /// Where the character it hunts is
    Hunt,
    /// Stand guard where it is this many seconds, then go on
    Guard(f32),
    /// Patrol its zones as the original's do (`Patrol::Zones`), on and on
    Patrol,
}

/// How far apart a team taking cover stands
const COVER_SPACING: f32 = 150.0;
/// Seconds a hunter that got where its prey is waits before it looks for the way again
const HUNT_PAUSE: f32 = 1.0;

/// Where the `k`th of a team takes cover at `at`, watching `watch`: the first at
/// `at`, and the others in a wedge behind it, 150 units back and aside for each two, on
/// alternate sides
pub fn cover_spot(watch: V3, at: V3, k: usize) -> V3 {
    let (dx, dz) = (watch[0] - at[0], watch[2] - at[2]);
    let len = (dx * dx + dz * dz).sqrt().max(1e-3);
    let (dx, dz) = (dx / len, dz / len);
    let m = (k as f32 * 0.5).ceil() * COVER_SPACING;
    let side = if k % 2 == 0 { 1.0 } else { -1.0 };
    [at[0] - m * dx + side * m * dz, at[1], at[2] - m * dz - side * m * dx]
}

/// Which way, in degrees, the `k`th of a team of `n` faces taking cover at `at`, watching
/// `watch`: toward it, fanned out by a share of a half turn
pub fn cover_yaw(watch: V3, at: V3, k: usize, n: usize) -> f32 {
    let toward = (watch[0] - at[0]).atan2(watch[2] - at[2]).to_degrees();
    let a = 180.0 / (n + 1) as f32;
    let turn = if n % 2 == 0 {
        let a = if k < 3 { a * 0.5 } else { a };
        if k % 2 == 0 { -a } else { a }
    } else {
        match k {
            0 => 0.0,
            2 => -a,
            _ => a,
        }
    };
    toward + turn
}
/// How near a post (to defend, to throw from, an object to work) it counts as being at
const POST_NEAR: f32 = 150.0;
/// How near a throw's target an enemy it knows of must be for it to throw at once, seconds it waits
/// at its post for one before it throws anyway, and seconds it takes to wind up a throw (all ours:
/// the data has the steps, in an order, and no conditions)
const THROW_AREA: f32 = 800.0;
const THROW_WAIT: f32 = 4.0;
const THROW_WINDUP: f32 = 1.0;
// A GrenadeLocation step run by `Sim::grenade_location` uses none of the three above; files before
// that rule, and a GrenadeRoom step, keep them

/// Seconds a terrorist speaks on its radio before the others hear the alarm (a guess)
const RADIO_SECONDS: f32 = 2.5;
/// How far from its target a throw may go off for the terrorist to throw it (not under `Sim::grenade_location`)
const THROW_MISS: f32 = 600.0;
/// How near a point on its way it must come before it heads for the next
const ARRIVE: f32 = 30.0;
/// The highest step up it takes walking, from one tick to the next: the original's 61, as the players'
pub(super) const STEP: f32 = 61.0;

/// How far a terrorist hears a player's footsteps at a pace: half as far as the original's
/// sounds carry for an operative with light gear on a hard floor (soundvol.txt's F_TWLEQ and
/// F_TRLEQ), and not through walls; creeping, or still, not at all. A guess, as hearing every
/// step to the sounds' full reach made them far too sharp.
pub fn footstep_reach(pace: Pace) -> f32 {
    match pace {
        Pace::Stopped | Pace::Shuffle => 0.0,
        Pace::Walk => 400.0,
        Pace::WalkFast | Pace::Run => 500.0,
    }
}
/// Seconds before a terrorist looks for a way to what it heard again, and again toward much
/// the same place (it remembers where it found none), unless a door opens or shuts
const ASK_AGAIN: f32 = 1.0;
const ASK_SAME: f32 = 5.0;
const SAME_PLACE: f32 = 500.0;
/// How near a man must stand to where a shot or a step was made to be named for it in the record (engine: a
/// reading of the file, about what he moves in a tick and more)
const MAKER_REACH: f32 = 60.0;

/// The record's word for a sound, by its kind
fn kind_word(h: &hearing::Heard) -> &'static str {
    use hearing::Kind;
    match Kind::first(h.kinds) {
        Some(Kind::Gunfire) => "gunfire",
        Some(Kind::Explosion) => "explosion",
        Some(Kind::Footstep) => "footstep",
        Some(Kind::Door) => "door",
        Some(Kind::BulletHit) => "bullet_hit",
        Some(Kind::Combat) => "combat",
        Some(Kind::Speech) => "speech",
        Some(Kind::Alarm) => "alarm",
        Some(Kind::Landing) => "landing",
        Some(Kind::Environment) => "environment",
        None => "sound",
    }
}

/// How many ways are looked for in a tick, among all of them: the rest wait their turn, so
/// that a shot many hear does not hold up the game (five on rm16 set off within 0.15 seconds)
const SEARCHES_PER_TICK: usize = 1;
/// How long a `TargetActor` step's approach runs, with its target out of sight, before it is made again for where the
/// target is now (if they moved)
const TARGET_APPROACH_SECONDS: f32 = 10.0;
/// How far the target's position may differ on each axis from where the approach was made for it, to count as not moved
const TARGET_MOVED: f32 = 0.0001;
/// How long a SearchAndDestroy step follows its way to the hunted man, him out of sight, before it is made again for where
/// he is now (if he moved), as a `TargetActor` step's approach is (`Sim::hunt_holds`)
pub const HUNT_LOST_SECONDS: f32 = 20.0;
/// Seconds a terrorist takes to draw its sidearm when its own weapon is empty (a guess: the
/// original has no motion for it)
const DRAW_SECONDS: f32 = 1.0;
/// How far a terrorist with nothing left to fire runs, at most, in units of walking
const FLEE_REACH: f32 = 2500.0;
/// Seconds a terrorist waits for someone in its way before it goes on to the next point
const BLOCKED_SECONDS: f32 = 1.0;
/// How fast terrorists too close together are pushed apart, in units a second
const PUSH_SPEED: f32 = 150.0;
/// Seconds they keep to a target they no longer see
pub const FORGET: f32 = 5.0;
/// How near where they face a player must be for them to take aim, in degrees either side:
/// a fifth of the view. Whether the original takes the fifth of a terrorist's own view or of a
/// fixed angle is not settled; ours takes the normal view.
pub const AIM_CONE: f32 = 0.2 * NORMAL_VIEW;

/// A trigger held down (`Sim::held_auto`)
#[derive(Clone, Copy, Debug)]
pub struct Pull {
    /// The square of the share of the spread's closing still to go as the trigger went down: held in full auto, it stays
    pub term: f32,
    pub mode: crate::weapon::Mode,
    /// The rounds fired since the trigger went down
    pub rounds: u32,
    /// The last tick it was down
    pub last: f32,
    /// The spread has started afresh under it: it stays down only while the spread across is within the man's own limit
    pub restarted: bool,
}

impl Pull {
    /// Whether it was down in the tick before the one at `now`, `dt` long. A tick it was not down in, for whatever
    /// reason, ended the hold.
    pub fn down_till(&self, now: f32, dt: f32) -> bool {
        now - self.last < 1.5 * dt
    }
}

/// What a terrorist knows and holds, which only the game's own copy keeps
#[derive(Clone, Debug)]
pub struct Mind {
    /// Under `Sim::team_follow`: the man of his team he walks behind, who is the one right in front of him; none for the
    /// leader, who has the plan
    pub following: Option<usize>,
    /// He has had the team's plan: the next leader takes the rest of it from the last who did
    pub leads: bool,
    /// What he keeps of following (`follow::step`), and when he next looks about as he stands
    pub(in crate::sim) fol: super::squad::follow::State,
    glance_at: Option<f32>,
    /// Under `Sim::terrorist_posts`: the gun in his hands is a sniper's, and his Sniper skill, which order a Snipe
    pub sniper_gun: bool,
    pub sniper_skill: f32,
    /// Under `Sim::terrorist_posts`: the rule is on for him, the post he was handed, and as a leader what he hands each man
    posts_rule: bool,
    /// When a trigger plan last went off for him, and when a follower who found no way may look for one again
    reacted_at: f32,
    follow_after: f32,
    post: Option<post::Post>,
    hand: Vec<(usize, post::Post)>,
    /// A cautious leader's walk since his men last closed up (below none: they are to close up at the point he walks
    /// to), and where he stood the tick before
    pub walked: f32,
    walked_from: Option<V3>,
    /// The post step (its plan, the trigger plan it turned to if one, and the step) the leader has handed to the men
    /// behind, or that was handed to him
    handed: Option<(Option<usize>, usize)>,
    /// The players it has had only the top of the head of in view (`Sim::shown_parts`)
    pub(crate) top: super::shows::TopSeen,
    pub alertness: Alertness,
    /// Their Assault skill, out of 1, which they aim with
    pub skill: f32,
    /// Their Self-control, out of 1, which says when they pull the trigger
    pub self_control: f32,
    /// Their Grenades skill, out of 1, which says how wide their throws spread (`Sim::blast_rules`)
    pub grenades: f32,
    /// The mission's Max LOS Distance
    pub sight: f32,
    /// The player they are after, and when they last saw them
    pub target: Option<usize>,
    pub seen_at: f32,
    pub aim: Aim,
    /// Where their aim points, a unit vector from the eye, while they have a target, and how
    /// long it has been swinging toward them
    pub aim_dir: Option<V3>,
    pub swing: f32,
    /// The nearest thing they last heard, and when
    pub heard: Option<(V3, f32)>,
    /// Where it last looked for a way to something it heard, and when; and where it means
    /// to go and see, how, while it waits its turn to look for the way
    pub asked: Option<(V3, f32)>,
    pub seek: Option<(V3, Gait)>,
    /// When its walk to see what it heard is given up and its plan goes on (`HEARD_SECONDS` after the
    /// sound; only with `Sim::terrorist_doors`)
    pub seek_until: Option<f32>,
    /// The points they are walking to in turn, each with the doorway on the way there (see
    /// `nav::Grid::path`), and how
    pub path: Vec<(V3, Option<u32>)>,
    /// The way a patrol had when it stopped at a new area (`Sim::lost_enemy_zones`), to go on by after
    pub kept_way: Vec<(V3, Option<u32>)>,
    /// The ledge it climbs (`Sim::terrorist_climb`)
    pub climb: Option<crate::ledge::Ledge>,
    /// The way it was turned back on a ladder, and since when it has had no room to get off (as a hostage's)
    pub climb_turned: Option<i32>,
    pub climb_no_room: Option<f32>,
    pub gait: Gait,
    /// Their team, its orders, which of its trigger plans it has turned to (the last of them
    /// leads) and which have gone off
    pub team: usize,
    pub orders: Rc<Orders>,
    pub active: Option<usize>,
    pub fired: Vec<bool>,
    /// By the original's rules (`Sim::original_terrorists`), the state of each trigger plan: armed,
    /// set off (the last), or deleted for good by a more urgent one's firing
    pub trigger: Vec<Armed>,
    /// How sure they are of a threat, from what they know of, and whether they heard gunfire
    /// (`Trigger Sound Combat`)
    pub threat: Threat,
    pub known: Vec<Known>,
    pub heard_gunfire: bool,
    /// How aware they are that something is up (0 none, 1 suspicious, 2 aware), when that was
    /// last raised, and the alertness the mission gave them, which it never falls below
    pub awareness: u8,
    pub aware_at: f32,
    pub start: Alertness,
    /// Where they are on their plan's way: the step, the loop it is in, the step their walking
    /// is for (none when it is to see what they heard), and the speed it set
    pub step: usize,
    pub loop_at: Option<usize>,
    /// Whether its plan's `PlanTrack` runs as a loop of the way there and back (`Sim::track_loops`,
    /// set each tick): it goes by the plan's track route then, when the plan has one
    pub tracks: bool,
    /// Whether its plan runs the steps `Sim::plan_steps` brings (set each tick): without it they are
    /// skipped as before
    pub extras: bool,
    /// Whether its SearchAndDestroy steps run as the original's (`Sim::hunt_holds`, set each tick)
    pub hunt_holds: bool,
    /// The character a `TargetActor` step found, and how its approach goes; with `hunt_holds`, also how a SearchAndDestroy
    /// step's way to the hunted man goes
    pub target_actor: Option<TargetActor>,
    /// The post's step whose walk he gave up: he holds where he stands, also when its post is handed to him afterwards
    pub(super) stays: Option<(Option<usize>, usize)>,
    pub errand: Option<usize>,
    pub speed: Option<f32>,
    /// The zones it patrols, and until when it stays in the room it came to
    pub zones: Vec<u32>,
    pub pause_until: f32,
    pub gun: Gun,
    pub ammo: u32,
    /// Full magazines left
    pub magazines: u32,
    /// Shells out of the magazines of a shotgun that takes one at a time (`Sim::reload_rules`)
    pub loose: u32,
    /// His reload or change of guns under way, by its motions
    pub hands: Option<super::reload::Running>,
    pub magazine: u32,
    /// When its reload ends, and how long it takes
    pub reload_until: Option<f32>,
    pub reload_for: f32,
    pub next_shot: f32,
    /// Its trigger while it is down, and the earliest it may be pulled again (`Sim::held_auto`)
    pub pulled: Option<Pull>,
    pub next_pull: f32,
    /// A stun is on its spread, which starts afresh once it is over (`Sim::spread_by_gait`); and the skill's part and
    /// wounds read as its spread last started
    pub spread_stunned: bool,
    pub spread_read: (f32, bool),
    /// How the gun in its hands is set to fire (`Sim::fire_select`): none until its first tick under the rule, when the gun has
    /// the option's start mode. A terrorist's gun on the safety cannot fire. Not part of the checksum.
    pub fire: Option<crate::weapon::Mode>,
    /// Whether its brain pressed the fire mode key on its last tick (it presses every second tick)
    pub fire_key: bool,
    /// The sidearm it has not yet drawn: which of the characters' weapons it is, its gun, and
    /// its magazine and how many it has
    pub sidearm: Option<(usize, Gun, u32, u32)>,
    /// With nothing left to fire, what it does
    pub spent: Option<Spent>,
    /// Which of its team it is, whether it is where its plan has it hold (cover, or a post to
    /// defend or snipe from: it stays), whether it may fire on hostages, and the character it
    /// is firing on
    pub member: usize,
    pub covering: bool,
    pub engage_hostages: bool,
    pub prey: Option<usize>,
    /// Whom his gun is on (`Sim::shared_targets`), which need not be whom he fights: a player's slot, or `HOSTAGE_WHO` and
    /// a character
    pub gun_on: Option<usize>,
    /// The gun in his hands is a shotgun: with no load left it counts as used up, rounds in it or not
    pub shotgun: bool,
    /// Licensed by its own SearchAndDestroy on a named hostage, begun with its team's EngageHostages flag off, to count a
    /// threat hostage an enemy (`Sim::hostage_enemy`)
    pub hostage_licence: bool,
    /// The SearchAndDestroy step (its plan, the trigger plan it turned to if one, and the step) whose start was last
    /// looked at for the licence: the licence is taken only as the step begins
    pub hunt_begun: Option<(Option<usize>, usize)>,
    /// Since when someone has stood in its way
    pub blocked_since: Option<f32>,
    /// Blinded and deafened by a flashbang until then, and the stance it had before it crouched
    /// against the glare
    pub stunned_until: f32,
    pub stun_stance: Option<Option<Stance>>,
    /// By the original's stun (`Sim::stun_reaction`): how stunned it is (0 not, 1 stunned, 2 dazed), the
    /// game time its level drops, what stunned it, and the grenade it last noticed (the time it goes off)
    pub stun_level: u8,
    pub stun_ends: f32,
    pub stun_source: original_ai::StunSource,
    pub last_grenade: Option<f32>,
    /// Until when it is still escaping a grenade, which it notices no other during (the original's
    /// combat state 10)
    pub escape_until: f32,
    /// A grenade it was told to look at and until when, the stance it had before it crouched to
    /// look, and the grenades its team has looked at already, by where they lie
    pub grenade_look: Option<(V3, f32)>,
    pub grenade_stance: Option<Option<Stance>>,
    pub grenades_seen: Vec<V3>,
    /// The grenades it has shouted at, by where they lie (`Sim::terrorist_barks`): it shouts at each
    /// once, the first time it sees it, whether or not its team has looked at it
    pub grenades_called: Vec<V3>,
    /// The frag grenades and flashbangs it carries (its kit's `ex_frag.eq`, `ex_flash.eq`), and
    /// whether it has a radio
    pub frags: u32,
    pub flashes: u32,
    pub radio: bool,
    /// The step whose post it has got to (the place a throw is from, an object it works)
    pub ready_step: Option<usize>,
    /// How many times it has set out for that post and not got there (held up on the way): the
    /// third time it does the job where it stands
    pub tries: u8,
    /// What it is in the middle of at its post, and since when it has waited there for what
    /// its step is for
    pub doing: Option<Doing>,
    pub wait_since: Option<f32>,
    /// The kinds of sound it has heard (`hearing::kind`)
    pub sounds: u8,
    /// By the original's hearing (`Sim::original_hearing`): the kinds of the sounds it heard when it
    /// last listened (`hearing::Kind` bits), which its team's `Sound` trigger words go by
    pub heard_kinds: u16,
    /// Where it last saw a player, which it goes to when it loses them and its ROE is to close in
    pub last_seen: Option<V3>,
    /// When its aim target last changed: the first shot at a target waits its reaction from then
    /// (`original_ai::reaction_delay`)
    pub on_target_since: f32,
    /// The men newly in his sight that he is noticing, and when the first shot at the target he has was fired, keyed by
    /// `on_target_since` (`Sim::elite_balance`)
    noticing: super::shows::TopSeen,
    first_shot: Option<(f32, f32)>,
    /// Whom the gun was last on, since when he has been a new target, and the spread it had as he became one other than by
    /// the gun's own change (`Sim::elite_balance`)
    clocked: Option<(usize, f32, f32)>,
    /// The point it aims at this tick, and how far it is: the fire gate measures the spread across there
    pub aim_point: Option<V3>,
    pub aim_dist: f32,
    /// Its fear, as the original keeps it (only with `Sim::fear_and_stealth`)
    pub fear: original_ai::Fear,
    /// When it next looks for bodies (`original_terrorists`)
    pub body_scan_at: f32,
    /// By the original's reaction to what it heard (`Sim::heard_reaction`): its steps, the last
    /// running; no new look before `look_pause_until`; its last three cover points and the one it
    /// holds; its team's ROE (the mode's number and the speed); its Aggression (out of 100); and
    /// whether a bullet passed it this tick (a near miss)
    pub heard_steps: Vec<HeardStep>,
    pub look_pause_until: f32,
    pub cover_history: [Option<original_ai::CoverId>; 3],
    pub cover_point: Option<original_ai::CoverId>,
    pub roe: (u8, original_ai::Pace),
    pub aggression: f32,
    /// By the original's fear reactions (`Sim::fear_reactions`): whether its one fear check has
    /// run (the first tick its fear level is above nothing), its panic, the run to cover a near
    /// miss sent it on when it ended its panic, the last three cover points it took (the newest
    /// first)
    pub fear_checked: bool,
    pub panic: Option<Panic>,
    pub cover_run: Option<CoverRun>,
    /// Whether a bullet narrowly missed it since its last tick (set by the bullet test; the panic
    /// and the heard reaction both read it)
    pub near_miss: bool,
    /// The teams its plan's steps have just woken, taken at the end of the tick
    pub woke: Vec<String>,
    /// It was woken after the alarm was set off, which it knows nothing of
    pub missed_alarm: bool,
    /// Its patrol, as the original's (`Sim::patrols_as_original`): the steps of it, the last
    /// running, under its reaction's steps and over its plan's
    pub patrol: Vec<Patrol>,
    /// The state of the steps `Sim::plan_steps_more` brings
    pub more: more::More,
    /// Locked door currently being picked on an OpenDoor step: `(door_index, seconds_left)`
    pub lock_pick: Option<(usize, f32)>,
    /// Locked door already tapped during a plain walk (never picked on plain walk)
    pub tapped_door: Option<usize>,
    /// Under `Sim::fight_on_the_move`: whether he has gone for the enemy he sees, until he loses him; whether he walked at
    /// him in the last think; whether a step that runs has had him run, from when he runs at an enemy; which way his walk's
    /// steps go; and when his run to cover ends
    pub engaged: bool,
    pub walks_in: bool,
    /// Under `Sim::fight_on_the_move`, he is in the one tick after the line to the man he fights broke
    pub(crate) held_over: Option<usize>,
    /// The man it has whom its sighting list held last tick: only he has a tick past the break of the line
    pub(crate) in_list: Option<usize>,
    /// Where and when the fight he walks at his man in began
    pub(crate) engaged_at: Option<(V3, f32, bool)>,
    pub ran: bool,
    pub stride: super::fight::Stride,
    /// Of a side step (`stride`), whether it is to his left
    pub step_left: bool,
    pub cover_ends: f32,
}

/// What a terrorist does for a step, at its post
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Doing {
    /// Winding up a throw, to let go of the grenade at `release`
    Throw { release: f32 },
    /// Working an object until `until`
    Work { until: f32 },
    /// Speaking on its radio until `until`
    Radio { until: f32 },
    /// Playing an animation of its plan until `until`
    Animate { until: f32 },
    /// A GrenadeLocation throw at its post, as the original's (`Sim::grenade_location`)
    Lob(Lob),
}

/// How far a GrenadeLocation throw has got (`Sim::grenade_location`): the step's own marks, the fire it held, its view's
/// pitch, and the throw it set going
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lob {
    /// Fire as it stood the tick before: the power is looked at only once fire was held then
    pub held: bool,
    /// The charge has started: fire was held the tick before while the power was still nothing
    pub started: bool,
    /// It has let go
    pub released: bool,
    /// Its view's pitch, in degrees up
    pub pitch: f32,
    /// The throw under way and its power, from the press until its motion ends
    pub power: Option<f32>,
    /// When the throw was let go
    pub let_go: Option<f32>,
    /// The grenade has left the hand
    pub launched: bool,
    /// The throw's motion and how far it is, from the letting go
    pub swing: Option<crate::sim::Throw>,
}

/// The power at which a GrenadeLocation throw is let go
pub const LOB_POWER: f32 = 0.9;

/// The point a GrenadeLocation thrower whose feet are at `feet` aims at for `target`: over the target, as high above its
/// feet as the target is far from them across the floor, so the throw leaves at about 45 degrees up. The target's own
/// height is not used, and nothing works out the range: how far it goes is the power's alone.
pub fn lob_point(feet: V3, target: V3) -> V3 {
    let across = (target[0] - feet[0]).hypot(target[2] - feet[2]);
    [target[0], feet[1] + across, target[2]]
}

/// A GrenadeLocation thrower's turn toward `at` from its `eye`, each of its yaw and pitch by at most `step` degrees: the
/// new yaw and pitch, and whether it is ready (neither turn was cut)
pub fn lob_turn(yaw: f32, pitch: f32, eye: V3, at: V3, step: f32) -> (f32, f32, bool) {
    let (dx, dy, dz) = (at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]);
    let want_yaw = dx.atan2(dz).to_degrees();
    let want_pitch = dy.atan2(dx.hypot(dz)).to_degrees();
    let yaw_off = (want_yaw - yaw + 540.0).rem_euclid(360.0) - 180.0;
    let pitch_off = want_pitch - pitch;
    let ready = yaw_off.abs() <= step && pitch_off.abs() <= step;
    ((yaw + yaw_off.clamp(-step, step)).rem_euclid(360.0), pitch + pitch_off.clamp(-step, step), ready)
}

/// A GrenadeLocation thrower's fire this tick, from fire `held` the tick before, its `power`, whether its aim is `ready`
/// and whether its charge has `started`: the fire, the charge started, and whether it lets go now. Fire is held until
/// the power, looked at only once fire was held the tick before, is up with the aim on and the charge seen to start.
pub fn lob_fire(held: bool, power: f32, ready: bool, started: bool) -> (bool, bool, bool) {
    if !held {
        (true, started, false)
    } else if power <= 0.0 {
        (true, true, false)
    } else if power >= LOB_POWER && ready && started {
        (false, started, true)
    } else {
        (true, started, false)
    }
}

/// How far a `TargetActor` step has got: whom it found (once, for the plan and step it was found for), the seconds its
/// approach has gone without a sighting, where the target was when the approach was made, and the approach while the
/// target is in sight
#[derive(Clone, Debug)]
pub struct TargetActor {
    pub key: (Option<usize>, usize),
    pub who: usize,
    pub timer: f32,
    pub at: Option<V3>,
    pub aside: Vec<(V3, Option<u32>)>,
}

impl TargetActor {
    /// A tick in which the target is not in sight (`dt` seconds on, the approach `held` if it still has a way to go, the
    /// target now at `at`): the clock runs; the approach goes on for `TARGET_APPROACH_SECONDS`, then it is kept, with the
    /// clock started over, if the target has not moved, else it is to be made again, which is what this says. A way that
    /// has run out is made again at once.
    pub fn advance(&mut self, dt: f32, held: bool, at: V3) -> bool {
        self.advance_for(dt, held, at, TARGET_APPROACH_SECONDS)
    }

    /// As `advance`, the way kept for `seconds` out of sight before it may be made again
    pub fn advance_for(&mut self, dt: f32, held: bool, at: V3, seconds: f32) -> bool {
        self.timer += dt;
        if self.timer <= seconds && held {
            return false;
        }
        if held && !self.moved(at) {
            self.timer = 0.0;
            return false;
        }
        true
    }

    /// Whether the target is not where the approach was made for it
    fn moved(&self, at: V3) -> bool {
        self.at.is_none_or(|a| (0..3).any(|k| (at[k] - a[k]).abs() >= TARGET_MOVED))
    }

    /// The approach has been made again for the target at `at`
    pub fn rebuilt(&mut self, at: V3) {
        self.at = Some(at);
        self.timer = 0.0;
        self.aside.clear();
    }
}

/// The name a character is found by: its name with "Actor" after it, compared as it stands (case, spaces and all)
pub fn actor_key(name: &str) -> String {
    format!("{name}Actor")
}

/// What a plan step does that needs the whole sim: a character says a line (its cue, a number in
/// `original_ai::PLAY_SOUNDS`), a team dies of a wound (the number in `original_ai::KILL_SELF_WOUNDS`), a character plays
/// an animation (its input action, see `original_ai::ANIMATION_NAMES`)
enum PlanAct {
    Say(usize, usize),
    Kill(usize, u8),
    Animate(usize, u8),
    /// A radio call by `caller` to the leader of `team`, who is to answer it
    Call { caller: usize, team: usize },
    /// `by` answered `caller`'s call
    Answered { caller: usize, by: usize },
    /// The caller's report of a problem: every other terrorist with a radio goes to Alert
    RaiseRadios { caller: usize },
    /// `speaker` says a radio line: `near` the copy he hears, `far` the one every other body hears
    Radio { speaker: usize, near: String, far: String },
    /// The escort takes `hostage` into his team
    Take { hostage: usize, by: usize },
    GiveUp(usize),
    /// The escort lets `hostage` go at the end of the walk
    Release { hostage: usize },
}

/// What a terrorist with nothing left to fire does
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spent {
    /// It has to find a way to run
    Out,
    /// It runs from the fight
    Running,
    /// It cowers where it ran to
    Hiding,
    /// The original's way: it stays where it is, with nothing to fire
    Holding,
    /// By the original's rules (`Sim::original_terrorists`), with nothing to fire and someone in
    /// its sight, it gives up: it kneels with its hands up, never fires, aims or walks again, keeps
    /// no fear, and leaves its team. No one but a player aims at it, and it counts as down.
    Surrendered,
}

// ---- The heard-threat reaction (`Sim::heard_reaction`) ----

/// A step of a terrorist's reaction to a threat it knows of without seeing it, as the original's
/// (`Sim::heard_reaction`). They are kept as a stack, `Mind::heard_steps`: the last runs, and when it
/// is done the one under it goes on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HeardStep {
    /// Startled, stopped where it stands, until then
    Startle { until: f32 },
    /// Looking toward `at`, `life` seconds from `stamp` (when the sound was heard); its turn delay
    /// (none before its first tick), and whether it has given its look yet
    Look { at: V3, stamp: f32, life: f32, delay: Option<f32>, looked: bool },
    /// Taking cover from `at`: at the cover point it found (its id, where it is and whether to crouch
    /// there; none: where it stands), once it has looked for one; then a hold or not. `asked` says
    /// whether it has its way to the point. An `escape` is from a grenade it saw: it looks no further
    /// than `COVER_REACH_EMPTY` and not only in its own room.
    Cover { at: V3, point: Option<(original_ai::CoverId, V3, bool)>, searched: bool, hold: bool, asked: bool, escape: bool, near: bool },
    /// Holding its cover since `since`, at least `t` seconds, facing `heading`, low or not; when it
    /// next glances round
    Hold { since: f32, t: f32, heading: f32, crouch: bool, glance_at: f32 },
    /// Fighting from its cover point at the threat at `at`
    EngageFromCover { at: V3, peek: original_ai::Peek, since: f32 },
    /// Going after the threat at `at` in the open since `since`; when it gave its look
    EngageEnemy { at: V3, since: f32, looked: Option<f32>, asked: bool, way: bool },
    /// Going to see `at` (where player `who` is, when it was someone), when it last tested its
    /// line there; the type, level and age of the threat it set out for, as they were then (its
    /// copy does not age)
    Investigate { at: V3, who: Option<usize>, last_test: f32, asked: bool, slot: (SlotType, u8, f32) },
    /// Waiting until `until`, turned to `face`; when it next glances round
    Wait { until: f32, face: Option<V3>, heading: Option<f32>, glance_at: f32 },
}

impl HeardStep {
    /// Whether it is taking cover or holding it, which a call to cover passes over
    fn in_cover(&self) -> bool {
        matches!(self, HeardStep::Cover { .. } | HeardStep::Hold { .. })
    }

    /// Its way somewhere lost (a fight stopped it): it asks for it again
    fn lost_way(&mut self) {
        match self {
            HeardStep::Cover { asked, .. } | HeardStep::EngageEnemy { asked, .. } | HeardStep::Investigate { asked, .. } => *asked = false,
            _ => {}
        }
    }
}

/// How old the slot a patrolling man turns to may be, seconds
const PATROL_SLOT_FRESH: f32 = 3.0;

/// The original's best threat to react to among a terrorist's: ours stands in (the original's
/// choice is not known): the greatest by level and type, the nearest of equals
fn best_threat(known: &[Known], feet: V3) -> Option<usize> {
    (0..known.len()).max_by(|&a, &b| {
        let (ka, kb) = (&known[a], &known[b]);
        (ka.level, ka.ty).cmp(&(kb.level, kb.ty)).then(super::dist3(kb.at, feet).total_cmp(&super::dist3(ka.at, feet)))
    })
}

/// The slot an Investigate step would turn to from its own copy: the best one, when it is in an area of a room of its
/// team's zones and `retargets` against that copy
fn better_slot(step: HeardStep, mind: &Mind, now: f32, in_zones: impl Fn(&Mind, (u32, u32)) -> bool) -> Option<usize> {
    let HeardStep::Investigate { at, who, slot, .. } = step else { return None };
    let slots: Vec<original_ai::Slot> = mind.known.iter().map(|k| k.view(now)).collect();
    let k = original_ai::best_slot(&slots)?;
    let best = slots[k];
    let own = original_ai::Slot { ty: slot.0, level: slot.1, who, at, area: None, age: slot.2 };
    let area = best.area?;
    (original_ai::retargets(&own, &best) && in_zones(mind, area)).then_some(k)
}

/// An Investigate step's turn to a better threat it remembers (`Sim::advance_retarget`), at `now`: the best slot
/// (`original_ai::best_slot`), when it is in an area of a room of its team's zones (`in_zones`) and `retargets` against the
/// step's own copy, is copied in; its line is then tested at once, its way asked for again, and that slot forgotten. None
/// when it keeps its way.
fn retarget(step: HeardStep, mind: &mut Mind, now: f32, in_zones: impl Fn(&Mind, (u32, u32)) -> bool) -> Option<HeardStep> {
    let k = better_slot(step, mind, now, in_zones)?;
    let best = mind.known[k].view(now);
    mind.path.clear();
    mind.known.remove(k);
    Some(HeardStep::Investigate { at: best.at, who: best.who, last_test: f32::NEG_INFINITY, asked: false, slot: (best.ty, best.level, best.age) })
}

/// How long a startle lasts with no motion to play, in seconds (as long as the original's startle motion plays)
const STARTLE_SECONDS: f32 = 2.5;

/// A terrorist's panic, which the fear check starts (`Sim::fear_reactions`): its level (see
/// `original_ai::panic_level`), when it began, what it is doing for it now, and, at level 2,
/// where it runs to (with the cover point there, if any)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panic {
    pub level: u8,
    pub since: f32,
    pub sub: Option<CoverRun>,
    pub spot: Option<(V3, Option<original_ai::CoverId>, bool)>,
}

/// A run to a place, as the original's cover search and its panic have it: where to, the cover
/// point there if it is one, and whether it crouches there; until when the run may go on (a cover
/// run gives up then, a run to a place asks for its way again); and, once there, when it is done
/// and the way it turns to face meanwhile
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoverRun {
    pub to: V3,
    pub point: Option<original_ai::CoverId>,
    pub crouch: bool,
    /// A cover search's run, which ends at its life however far it got; else a run to a place
    pub cover: bool,
    pub until: f32,
    pub there: Option<(f32, Option<f32>)>,
}

/// One tick of a run, for a body at `feet` facing `yaw`, walking `path`: within
/// `original_ai::COVER_ARRIVE` of where it runs to it is there (its way ends), and turns round
/// to face back the way it came if that is a cover point; a cover search's run then waits
/// `original_ai::COVER_WAIT`, and a run to a cover point (ours, `Sim::panic_to_cover`) stays.
/// Whether the run is done: its wait over, or, not there, its time up (a run to a place only once
/// its way has ended).
pub fn run_tick(run: &mut CoverRun, path: &mut Vec<(V3, Option<u32>)>, feet: V3, yaw: f32, now: f32) -> bool {
    if run.there.is_none() && super::dist3(feet, run.to) <= original_ai::COVER_ARRIVE {
        path.clear();
        let face = run.point.map(|_| (yaw + 180.0).rem_euclid(360.0));
        // A cover search's run waits there a while; a run to a cover point stays there; a run to a
        // place is done
        let done = if run.cover { now + original_ai::COVER_WAIT } else if run.point.is_some() { f32::INFINITY } else { now };
        run.there = Some((done, face));
    }
    match run.there {
        Some((done, _)) => now >= done,
        None => now >= run.until && (run.cover || path.is_empty()),
    }
}

/// What a panic's tick came to (`Sim::panic_tick`)
#[derive(Clone, Copy, Debug, PartialEq)]
enum PanicTurn {
    /// It panics on, or was not panicking
    Goes,
    /// Its fear fell below 10
    Ended,
    /// A near miss ended it
    NearMiss,
    /// Its fear reached 50: it gives up
    GivesUp,
}

/// The panic barks of the voice set the terrorists' other cries use: "Can't take it", "Fall
/// back", "Run, run", "Nooo" and a small scream, a fifth each, when the fear check starts a panic
pub const PANIC_BARKS: [&str; 5] = ["English/re_pan1.wav", "English/re_pan2.wav", "English/re_pan3.wav", "English/re_pan4.wav", "English/re_pan5.wav"];

impl Mind {
    pub fn new(alertness: Alertness, skill: f32, self_control: f32, sight: f32, gun: Gun, magazine: u32, magazines: u32) -> Mind {
        Mind {
            top: Default::default(),
            engaged: false, walks_in: false, held_over: None, in_list: None, engaged_at: None, ran: false, stride: Default::default(), step_left: false, cover_ends: f32::INFINITY,
            alertness, skill, self_control, grenades: crate::actor::DEFAULT_SKILL / 100.0, sight, target: None, seen_at: 0.0, aim: Aim::default(), aim_dir: None, swing: 0.0, heard: None, asked: None, seek: None, seek_until: None, path: Vec::new(), gait: Gait::Walk,
            team: 0, orders: Rc::new(Orders::default()), active: None, fired: Vec::new(), trigger: Vec::new(), threat: Threat::None, known: Vec::new(), heard_gunfire: false,
            awareness: 0, aware_at: 0.0, start: alertness,
            step: 0, loop_at: None, tracks: false, extras: false, hunt_holds: false, target_actor: None, errand: None, stays: None, speed: None, zones: Vec::new(), pause_until: 0.0, gun,
            ammo: magazine, magazines: magazines.saturating_sub(1), loose: 0, hands: None, magazine, reload_until: None, reload_for: super::RELOAD_SECONDS, next_shot: 0.0, pulled: None, next_pull: 0.0, spread_stunned: false, spread_read: (0.0, false),
            fire: None, fire_key: false, sidearm: None, spent: None, blocked_since: None, member: 0, sniper_gun: false, sniper_skill: 0.0, posts_rule: false, post: None, hand: Vec::new(), reacted_at: f32::NEG_INFINITY, follow_after: f32::NEG_INFINITY, covering: false, engage_hostages: false, prey: None, gun_on: None, shotgun: false, hostage_licence: false, hunt_begun: None, stunned_until: 0.0, stun_stance: None, stun_level: 0, stun_ends: 0.0, stun_source: original_ai::StunSource::Blast, last_grenade: None, escape_until: 0.0, grenade_look: None, grenade_stance: None, grenades_seen: Vec::new(), grenades_called: Vec::new(),
            frags: 0, flashes: 0, radio: false, ready_step: None, tries: 0, doing: None, wait_since: None, sounds: 0, heard_kinds: 0, last_seen: None, on_target_since: 0.0, noticing: Default::default(), first_shot: None, clocked: None, aim_point: None, aim_dist: 0.0,
            fear: original_ai::Fear::default(),
            body_scan_at: 0.0,
            heard_steps: Vec::new(), look_pause_until: 0.0, kept_way: Vec::new(), climb: None, climb_turned: None, climb_no_room: None, cover_history: [None; 3], cover_point: None,
            roe: crate::mission::TERRORIST_ROE, aggression: 50.0,
            fear_checked: false, panic: None, cover_run: None, near_miss: false, woke: Vec::new(), missed_alarm: false,
            patrol: Vec::new(),
            lock_pick: None,
            tapped_door: None,
            more: more::More::default(),
            following: None, leads: false, fol: Default::default(), glance_at: None, walked: 0.0, walked_from: None, handed: None,
        }
    }

    /// Its team's mode, as the original's reaction goes by it
    pub fn mode(&self) -> original_ai::Mode {
        original_ai::Mode::of(self.roe.0).unwrap_or(original_ai::Mode::Investigate)
    }

    /// Whether its plan has a step left to go on to
    pub fn has_next_step(&self) -> bool {
        // Following a man is a step of its own, which does not end
        self.following.is_some() || self.step < self.route().len()
    }

    /// Whether its plan holds a step at `now`: one left to go on to, or the guard it is standing while the guard's time
    /// runs (its step is passed when the guard starts)
    pub fn plan_holds_step(&self, now: f32) -> bool {
        let guarding = now < self.pause_until && self.step.checked_sub(1).is_some_and(|g| matches!(self.route().get(g), Some(Step::Guard(_))));
        self.has_next_step() || guarding
    }

    /// The way its plan takes it: the track route when it runs tracks as loops and the plan has a
    /// track, else the route
    pub fn route(&self) -> &[Step] {
        // A follower has no steps of the plan
        if self.following.is_some() {
            return &[];
        }
        if let Some(more::Escort { taken: true, walk, .. }) = &self.more.escort {
            return walk;
        }
        let plan = self.plan();
        if let Some(old) = plan.before_89.as_deref().filter(|_| !self.more.on) {
            return old.1.as_deref().filter(|_| self.tracks).unwrap_or(&old.0);
        }
        plan.track_route.as_deref().filter(|_| self.tracks).unwrap_or(&plan.route)
    }

    /// Carrying a sidearm too, `weapon` of the characters' weapons, to draw when its own is empty
    pub fn with_sidearm(mut self, weapon: usize, gun: Gun, magazine: u32, magazines: u32) -> Mind {
        self.sidearm = Some((weapon, gun, magazine, magazines));
        self
    }

    /// Starts his reload, or the change to his other gun, which ends as one: by its motion at `stretch` where there is
    /// one, else after `old` seconds
    pub(super) fn time_reload(&mut self, motion: Option<f32>, stretch: f32, now: f32, old: f32) {
        self.hands = motion.map(|m| super::reload::Running::new(true, m, now, stretch));
        self.reload_for = self.hands.map_or(old, |r| r.seconds());
        self.reload_until = Some(self.hands.map_or(now + old, |r| r.until));
    }

    /// One tick of a reload timed by its motion: its end moves with the stretch of now
    pub(super) fn step_reload(&mut self, now: f32, stretch: f32) {
        let Some(mut run) = self.hands else { return };
        if self.reload_until != Some(run.until) {
            self.hands = None;
            return;
        }
        run.advance(now, stretch);
        (self.reload_until, self.reload_for, self.hands) = (Some(run.until), run.seconds(), Some(run));
    }

    /// One shell into a shotgun, from the magazine it is taking them out of, the next one opened as it runs out
    pub(super) fn load_shell(&mut self) {
        if self.loose == 0 && self.magazines > 0 {
            self.magazines -= 1;
            self.loose = self.magazine;
        }
        if self.loose > 0 && self.ammo < self.magazine {
            self.loose -= 1;
            self.ammo += 1;
        }
    }

    /// Whether nothing he has is left to use (`Sim::hostage_surrender`): no round for his gun (a shotgun: none
    /// outside what it holds), none for a second gun, and no grenade
    pub fn used_up(&self) -> bool {
        self.magazines == 0 && self.loose == 0 && (self.shotgun || self.ammo == 0) && self.sidearm.is_none_or(|s| s.3 == 0) && self.frags == 0 && self.flashes == 0
    }

    /// Whether it has given up (`Spent::Surrendered`)
    pub fn surrendered(&self) -> bool {
        self.spent == Some(Spent::Surrendered)
    }

    /// The run it is on for its panic, or for the near miss that ended its panic
    pub fn running(&self) -> Option<&CoverRun> {
        self.panic.as_ref().and_then(|p| p.sub.as_ref()).or(self.cover_run.as_ref())
    }

    /// Whether its fear reactions have it busy (`Sim::fear_reactions`): panicking, or on the run to
    /// cover after its panic ended. Its plan waits meanwhile.
    pub fn fear_busy(&self) -> bool {
        self.panic.is_some() || self.cover_run.is_some()
    }

    /// Starts a panic at `level`: it leaves what it was doing, its plan's step to be taken up again
    /// from the start when the panic ends
    pub fn start_panic(&mut self, level: u8) {
        // The fear check's panic counts from the game's start (see `original_ai::PANIC_NEAR_MISS`)
        self.panic = Some(Panic { level, since: 0.0, sub: None, spot: None });
        self.cover_run = None;
        (self.target, self.prey, self.aim_dir, self.swing, self.seek, self.seek_until) = (None, None, None, 0.0, None, None);
        (self.errand, self.covering) = (None, false);
        (self.ready_step, self.doing, self.wait_since, self.tries) = (None, None, None, 0);
        self.path.clear();
    }

    /// One of a team, with its orders
    pub fn with_orders(mut self, team: usize, orders: Rc<Orders>) -> Mind {
        self.fired = vec![false; orders.reactions.len()];
        self.trigger = vec![Armed::Armed; orders.reactions.len()];
        self.roe = crate::mission::roe_after(crate::mission::TERRORIST_ROE, &orders.plan);
        (self.team, self.orders) = (team, orders);
        self
    }

    /// A `TargetActor` step's target is in sight: the approach it was on waits where it is
    pub fn park_approach(&mut self) {
        if let Some(t) = self.target_actor.as_mut() {
            if !self.path.is_empty() {
                t.aside = std::mem::take(&mut self.path);
            }
        }
    }

    /// Looks for cover from `at`, for itself alone
    pub fn seek_cover(&mut self, at: V3) {
        push_heard(self, HeardStep::Cover { at, point: None, searched: false, hold: false, asked: false, escape: false, near: false });
    }

    /// Whether it looks for cover or is in it
    pub fn seeks_cover(&self) -> bool {
        self.heard_steps.iter().any(|s| s.in_cover())
    }

    /// Its plan is over, its trigger plans with it: it stays where it is
    pub fn drop_plan(&mut self) {
        let engage = self.orders.engage_hostages.clone();
        self.orders = Rc::new(Orders { zones: self.orders.zones.clone(), objects: self.orders.objects.clone(), engage_hostages: engage, ..Orders::default() });
        (self.active, self.step, self.loop_at, self.errand, self.target_actor) = (None, 0, None, None, None);
        self.fired.clear();
        self.trigger.clear();
        self.path.clear();
        (self.ready_step, self.doing, self.wait_since, self.tries, self.covering) = (None, None, None, 0, false);
    }

    /// Done with the step it was at: on to the next
    pub fn finish_step(&mut self) {
        self.step += 1;
        (self.ready_step, self.doing, self.wait_since, self.tries) = (None, None, None, 0);
    }

    /// The plan it follows now: the trigger plan it last turned to, or its first
    pub fn plan(&self) -> &Plan {
        self.active.and_then(|k| self.orders.reactions.get(k)).map_or(&self.orders.plan, |r| &r.plan)
    }

    /// Turn to the first trigger plan set off that has not gone off yet, by its priority, given
    /// what its `team` is sure of and whether a threat is known to be in a zone. Which, if one.
    /// A threat or awareness condition holds while one of the team is at just that level, as
    /// in the original: a team that goes straight to Deadly skips Immediate.
    /// By the original's rules (`original`), the plans are tried lowest number first and the one read
    /// later first among equals, and a firing deletes the less urgent for good and re-arms the rest
    /// (`trigger_order`, `after_firing`); by ours each goes off once, ties to the first read.
    pub fn react(&mut self, team: TeamState, in_zone: impl Fn(u32) -> bool, original: bool) -> Option<usize> {
        let holds = |c: &Condition| match c {
            Condition::GloballySuspicious => team.awareness[1],
            Condition::GloballyAware => team.awareness[2],
            Condition::SuspiciousThreat => team.threats[Threat::Suspicious as usize],
            Condition::DistantThreat => team.threats[Threat::Distant as usize],
            Condition::ImmediateThreat => team.threats[Threat::Immediate as usize],
            Condition::DeadlyThreat => team.threats[Threat::Deadly as usize],
            Condition::Sound(word) if team.by_kind => team.heard & hearing::Kind::named(word) != 0,
            Condition::Sound(word) => team.sounds & kind::named(word) != 0,
            Condition::Time(t) => team.time >= *t,
            Condition::ThreatInZone(zone) => in_zone(*zone),
        };
        let k = if original {
            let priorities: Vec<u32> = self.orders.reactions.iter().map(|r| r.priority).collect();
            let k = trigger_order(&priorities).into_iter()
                .find(|&k| self.trigger[k] == Armed::Armed && self.orders.reactions[k].when.iter().any(holds))?;
            self.trigger = after_firing(&self.trigger, &priorities, k, self.orders.reactions[k].only);
            k
        } else {
            let k = (0..self.orders.reactions.len())
                .filter(|&k| !self.fired[k] && self.orders.reactions[k].when.iter().any(holds))
                .min_by_key(|&k| self.orders.reactions[k].priority)?;
            self.fired[k] = true;
            k
        };
        self.active = Some(k);
        self.reacted_at = team.time;
        // Some rule out the rest of their priority
        if !original && self.orders.reactions[k].only {
            let p = self.orders.reactions[k].priority;
            for (j, r) in self.orders.reactions.iter().enumerate() {
                self.fired[j] |= r.priority == p;
            }
        }
        // Its ROE words take effect at once, and its reaction to what it heard is dropped but for a
        // startle (both only read with `Sim::heard_reaction`)
        self.roe = crate::mission::roe_after(self.roe, &self.orders.reactions[k].plan);
        self.heard_steps.retain(|s| matches!(s, HeardStep::Startle { .. }));
        self.cover_point = None;
        // and its patrol, which was its old plan's
        self.patrol.clear();
        // A new plan, from its first step
        (self.step, self.loop_at, self.speed, self.covering, self.prey) = (0, None, None, false, None);
        (self.ready_step, self.doing, self.wait_since, self.tries) = (None, None, None, 0);
        if self.errand.take().is_some() {
            self.path.clear();
        }
        Some(k)
    }

    /// Note a threat, or that one it knows of is still there: the same sign within 50 units
    /// of where it was. With no room for it, the oldest is forgotten.
    pub fn know(&mut self, sign: Sign, who: Option<usize>, at: V3, now: f32) {
        remember(&mut self.known, sign, who, at, now);
    }

    /// Note a threat by the original's rules or by ours (see `remember_as`)
    pub fn note(&mut self, sign: Sign, who: Option<usize>, at: V3, now: f32, original: bool) {
        remember_as(&mut self.known, sign, who, at, now, original);
    }

    /// Hit by player `slot`, standing at `from`: it turns on him (ours). By ours it also keeps him
    /// as a threat; by the original's hearing rules (`original`) a hit writes no threat of who
    /// fired, whose place it learns only from the shot's sound.
    pub fn shot_by(&mut self, slot: usize, from: V3, now: f32, original: bool) {
        self.target = Some(slot);
        self.seen_at = now;
        if !original {
            self.know(Sign::Shot, Some(slot), from, now);
        }
    }

    /// Whether `who`, `dist` off and in view, sight reaching `reach`, is a target by now (`Sim::elite_balance`): after the
    /// notice time, or at once if he is in a fight already (`fighting`) or holds his own sighting of the man. The first look
    /// of a viewing gives the time it takes.
    #[allow(clippy::too_many_arguments)]
    fn newly_seen(&mut self, balance: super::brain::balance::Balance, who: usize, dist: f32, reach: f32, fighting: bool, now: f32, dt: f32) -> (bool, Option<f32>) {
        if fighting || self.known.iter().any(|k| k.who == Some(who) && k.sign == Sign::Seen && k.level == Sign::Seen.slot().1) {
            return (true, None);
        }
        let need = balance.notice_after(dist, reach);
        let (noticed, first) = self.noticing.sighted_for(who, need, now, dt);
        (noticed, first.then_some(need))
    }

    /// Since when the gun has been on `who` as a new target, his own change of target or not (a hit turns him on the one who
    /// fired without it), and the spread it must not be under at its first round then
    fn taken(&mut self, who: Option<usize>, now: f32, dt: f32, by_gait: bool) -> (f32, f32) {
        let Some(who) = who else {
            self.clocked = None;
            return (self.on_target_since, 0.0);
        };
        let (since, floor) = match self.clocked {
            Some((w, since, floor)) if w == who => (since, floor),
            // (a change of his own restarts the spread where it does not go by the way of moving: nothing to hold)
            _ => (now, if by_gait || now - self.on_target_since > 0.5 * dt { self.aim.angle } else { 0.0 }),
        };
        self.clocked = Some((who, since, floor));
        if self.on_target_since > since { (self.on_target_since, 0.0) } else { (since, floor) }
    }

    /// Nothing remembered of the player in `slot`, who has left it to another (`Sim::elite_balance`)
    pub fn forget_player(&mut self, slot: usize) {
        self.known.retain(|k| k.who != Some(slot));
        self.noticing.forget(slot);
        self.top.forget(slot);
        if self.target == Some(slot) {
            self.target = None;
        }
        if self.gun_on == Some(slot) {
            self.gun_on = None;
        }
    }

    /// Forget the threats it has not noticed for long, and those that are `gone`
    pub fn forget(&mut self, now: f32, gone: impl Fn(usize) -> bool) {
        forget_old(&mut self.known, now, false, gone);
    }

    /// Each tick: forget what it has kept too long, rate how sure it is of a threat standing at
    /// `feet`, and calm down when it may. By the original's rules (`original`) the rating is the
    /// slots' threat awareness and a Ready one calms only with nothing remembered
    /// (`original_ai::calms`); by ours, it calms after 30 seconds whatever it remembers.
    pub fn keep_memory(&mut self, now: f32, feet: V3, original: bool, gone: impl Fn(usize) -> bool) {
        self.forget(now, gone);
        if original {
            let slots: Vec<Option<original_ai::Slot>> = self.known.iter().map(|k| Some(k.view(now))).collect();
            self.threat = Threat::of_level(original_ai::threat_awareness(&slots, feet));
            if original_ai::calms(self.alertness, now - self.aware_at, self.threat as u8) && (self.start as u8) < 1 {
                self.aware(0, now);
            }
        } else {
            self.calm(now);
            self.threat = self.rate(feet, now);
        }
    }

    /// How sure it is of a threat, standing at `feet`
    pub fn rate(&self, feet: V3, now: f32) -> Threat {
        self.known.iter().map(|k| match k.sign {
            Sign::Seen if k.since >= now => Threat::Deadly,
            Sign::Seen | Sign::Shot => Threat::Immediate,
            Sign::Heard if super::dist3(k.at, feet) < NEAR_THREAT => Threat::Immediate,
            Sign::Heard => Threat::Distant,
            Sign::Quiet => Threat::Suspicious,
        }).max().unwrap_or_default()
    }

    /// Become as aware as `level`, if more so, and as alert: never below
    /// the alertness its mission gave it, and never less than alert once it is
    pub fn aware(&mut self, level: u8, now: f32) {
        let floor = self.start as u8;
        if level > self.awareness && level >= floor {
            self.awareness = level;
        }
        self.aware_at = now;
        if self.alertness != Alertness::Alert && level >= floor {
            self.alertness = [Alertness::Bored, Alertness::Ready, Alertness::Alert][level.min(2) as usize];
        }
    }

    /// Suspicious, with nothing new for a while, it is bored again, though still suspicious
    pub fn calm(&mut self, now: f32) {
        if self.awareness == 1 && now - self.aware_at > CALM_SECONDS && (self.start as u8) < 1 {
            self.aware(0, now);
        }
    }

    /// The next place its plan's way sends it, past the steps that need no walking: patrolling
    /// zones, the room of them `pick` picks. None when it is to stay where it is: guarding a
    /// spot, or at the end of the way.
    pub fn next_place(&mut self, pick: u64) -> Option<Place> {
        self.next_place_as(pick, false)
    }

    /// As `next_place`; with `original_patrols` (`Sim::patrols_as_original`), patrolling zones is
    /// the original's patrol (`Place::Patrol`), with zones or none
    pub fn next_place_as(&mut self, pick: u64, original_patrols: bool) -> Option<Place> {
        let route = self.route().to_vec();
        // Round a loop at most once a tick, in case it has nowhere to go
        let mut looped = false;
        loop {
            match route.get(self.step)? {
                Step::Move(at) => return Some(Place::At(*at)),
                Step::AddZone(z) => self.zones.push(*z),
                Step::ClearZones => self.zones.clear(),
                Step::PatrolZones if original_patrols => return Some(Place::Patrol),
                Step::PatrolZones => {
                    let rooms: Vec<u32> = self.zones.iter().flat_map(|z| self.orders.zones.get(z).cloned().unwrap_or_default()).collect();
                    return (!rooms.is_empty()).then(|| Place::Room(rooms[(pick % rooms.len() as u64) as usize]));
                }
                Step::Loop => self.loop_at = Some(self.step),
                Step::EndLoop => match self.loop_at {
                    Some(start) if !looped => {
                        looped = true;
                        self.step = start;
                    }
                    Some(_) => return None,
                    None => {}
                },
                Step::Speed(v) => self.speed = Some(*v),
                Step::Activate(name) => self.woke.push(name.clone()),
                Step::Guard(seconds) => return Some(Place::Guard(*seconds)),
                // With a post handed to him (`Sim::terrorist_posts`), his spot at it
                Step::Cover { at, .. } | Step::Defend(at) | Step::Snipe { at, .. } if self.posts_rule => return (!self.covering).then(|| Place::At(self.post().map_or(*at, |p| p.spot))),
                // Once there, it stays
                Step::Cover { watch, at } => return (!self.covering).then(|| Place::At(cover_spot(*watch, *at, self.member))),
                Step::Defend(at) | Step::Snipe { at, .. } => return (!self.covering).then_some(Place::At(*at)),
                // To the post, then it does what the step says there: see `Sim::terrorists`
                Step::Throw { from, .. } => return from.filter(|_| self.ready_step != Some(self.step)).map(Place::At),
                Step::Manipulate(name) => {
                    let object = self.orders.objects.get(&name.to_lowercase());
                    return object.filter(|_| self.ready_step != Some(self.step)).map(|o| Place::At(o.at));
                }
                Step::UseRadio => return None,
                // The steps of `Sim::plan_steps` are done where it stands (see `Sim::terrorists`); without it they are passed
                Step::Say(_) | Step::KillTeam(_) | Step::Animate(_) if self.extras => return None,
                // Its approach is its own (see `Sim::terrorists`)
                Step::Target(_) if self.extras => return None,
                Step::CheckIn { .. } | Step::Escort { .. } | Step::Charge(_) | Step::Detonate | Step::Surrender if self.extras && self.more.on => return None,
                Step::Say(_) | Step::KillTeam(_) | Step::Animate(_) | Step::Target(_) => {}
                Step::CheckIn { .. } | Step::Escort { .. } | Step::Charge(_) | Step::Detonate | Step::Surrender => {}
                // Run as the original's, its way to the hunted man is its own (see `Sim::terrorists`)
                Step::Hunt(_) if self.hunt_holds => return None,
                Step::Hunt(_) => return Some(Place::Hunt),
                // The man's own flag (before version 97) and the team's (`Sim::hostage_enemy`)
                Step::EngageHostages(on) => {
                    self.engage_hostages = *on;
                    self.orders.engage_hostages.set(*on);
                }
            }
            self.step += 1;
        }
    }

    /// How it walks its plan's way: at the plan's speed, or the speed a step set
    pub fn plan_gait(&self) -> (Gait, f32) {
        match (self.speed, self.plan().speed) {
            (Some(v), _) if v < 350.0 => (Gait::Creep, v),
            (Some(v), _) if v < 650.0 => (Gait::Walk, v),
            (Some(v), _) => (Gait::Run, v),
            // Cautious creeps, at a plan's pace (`ROE Cautious`, 690 plans)
            (None, Speed::Normal) if self.plan().roe == Roe::Cautious => (Gait::Creep, CREEP_SPEED),
            (None, Speed::Normal) => (Gait::Walk, WALK_SPEED),
            (None, Speed::Blitz) => (Gait::Run, RUN_SPEED),
        }
    }

    /// The speed it walks at when its gait's speed is `speed`: by the motion it plays under `Sim::terrorist_pace` (`pace`),
    /// Bored the bored walk's for a walk and a creep, else the walk's or the creep's own. `eligible` is a terrorist with
    /// healthy legs and a terrorist's kit of motions. A speed a step set (`ChangeSpeed`) and a run are as given.
    pub fn paced(&self, gait: Gait, speed: f32, pace: Option<WalkPace>, eligible: bool) -> f32 {
        let Some(p) = pace.filter(|_| eligible && self.speed.is_none()) else { return speed };
        let bored = self.alertness == Alertness::Bored;
        match gait {
            Gait::Walk => if bored { p.bored } else { p.walk },
            Gait::Creep => if bored { p.bored } else { p.creep },
            Gait::Run => speed,
        }
    }

    /// The speed it walks its way at just now, `npc` being its body, `pace` as `paced` has it and `clock` the sim's
    /// `motion_clock`
    pub fn walk_speed(&self, npc: &crate::sim::characters::Npc, pace: Option<WalkPace>, table: Option<LegPace>, clock: bool) -> f32 {
        let (gait, speed) = match (self.errand, self.gait) {
            (Some(e), _) if e != team::FOLLOWING => self.plan_gait(),
            (_, Gait::Creep) => (Gait::Creep, CREEP_SPEED),
            (_, Gait::Walk) => (Gait::Walk, WALK_SPEED),
            (_, Gait::Run) => (Gait::Run, RUN_SPEED),
        };
        // On water he walks what he would run
        let (gait, speed) = if npc.wading && gait == Gait::Run { (Gait::Walk, WALK_SPEED) } else { (gait, speed) };
        // The gait's own speed goes by the motion clock; one a step set is as given, and `pace` has its own frame time
        let set = self.errand.is_some_and(|e| e != team::FOLLOWING) && self.speed.is_some();
        let speed = if set { speed } else { speed * crate::motion::scale(clock) };
        // With the legs' table (`Sim::terrorist_legs`) he walks and runs at the pace of the motion his legs play
        let own = table.filter(|_| !set && npc.has_terrorist_motions()).and_then(|t| t.speed(self.table_legs(gait, npc.health.leg_wounds > 0)));
        let speed = own.unwrap_or_else(|| self.paced(gait, speed, pace, npc.is_paced()));
        // What he carries and his wounds slow him (`Sim::load_pace`)
        let wounds = if npc.carried.is_some() { npc.health.wounds } else { 0 };
        speed * super::movement::slowdown_sloped(npc.carried, wounds, false, npc.climb.factor())
    }

    /// Takes up how he walks as he faces `yaw` on a way of `way_yaw`
    pub fn face_stride(&mut self, stride: super::fight::Stride, yaw: f32, way_yaw: f32) {
        self.stride = stride;
        // Turned a quarter to the right of his way (yaw grows), he steps to his left
        self.step_left = (yaw - way_yaw).rem_euclid(360.0) < 180.0;
    }

    /// The motion its legs play at `gait` under `Sim::terrorist_legs` (`leg_motion`)
    pub fn table_legs(&self, gait: Gait, wounded: bool) -> &'static str {
        use super::fight::Stride;
        let way = match self.stride {
            Stride::Forward => Way::Ahead,
            Stride::Back => Way::Back,
            Stride::Side if self.step_left => Way::Left,
            Stride::Side => Way::Right,
        };
        leg_motion(gait, way, wounded, self.alertness == Alertness::Bored, self.panic.is_some())
    }

    /// The motion its legs play at `gait` under `Sim::terrorist_pace`, when it walks its way (`on_path`, a terrorist with
    /// healthy legs not stepping aside): Bored rmu_wk0 walking or creeping, else rmu_wk2 for a walk and rmu_wk1 for a
    /// creep. None for a run, for a speed a step set, and where it does not walk its way.
    pub fn legs_at(&self, gait: Gait, on_path: bool) -> Option<&'static str> {
        if !on_path || self.speed.is_some() {
            return None;
        }
        match (gait, self.alertness == Alertness::Bored) {
            (Gait::Run, _) => None,
            (_, true) => Some("rmu_wk0"),
            (Gait::Walk, false) => Some("rmu_wk2"),
            (Gait::Creep, false) => Some("rmu_wk1"),
        }
    }

    /// Whether, and how, its plan sends it to see what it heard: Investigate and Advance go, at
    /// a walk or (Blitz) a run; Cautious creeps; Defend stays put
    pub fn goes_to_see(&self) -> Option<Gait> {
        let plan = self.plan();
        // On its way to defend or snipe from a post it keeps its mind on that, and in the middle of
        // a throw or a job it finishes
        if self.doing.is_some() || matches!(plan.route.get(self.step), Some(Step::Defend(_) | Step::Snipe { .. })) {
            return None;
        }
        match (plan.roe, plan.speed) {
            (Roe::Investigate | Roe::Advance, Speed::Blitz) => Some(Gait::Run),
            (Roe::Investigate | Roe::Advance, Speed::Normal) => Some(Gait::Walk),
            (Roe::Cautious, _) => Some(Gait::Creep),
            _ => None,
        }
    }

    /// How wide and far they see as alert as they are, with the normal view: the cone's
    /// half-angle, in radians, and how far. Bored, Ready and Alert see 0.6, 0.8 and all of the
    /// mission's distance, in that much of the view's half-angle. That a terrorist's view is the
    /// normal one (no scope) is not settled, though nothing is known to change it.
    pub fn view(&self) -> (f32, f32) {
        view_of(self.alertness, if self.stun_level > 0 { self.sight * original_ai::STUN_SIGHT } else { self.sight })
    }

    /// A stun of `level` (1 stunned, 2 dazed) from `source` at `now`, as the original's: it takes the
    /// stronger of its level and the new one, and runs a timer of the new one's length; a weaker stun
    /// leaves what it has. Frightens it not at all.
    pub fn stun(&mut self, level: u8, source: original_ai::StunSource, now: f32) {
        let level = level.min(2);
        if level >= self.stun_level && level > 0 {
            (self.stun_level, self.stun_source, self.stun_ends) = (level, source, now + original_ai::stun_length(source, level));
        }
    }

    /// Whether it is part way through a grenade's throw
    pub fn throwing(&self) -> bool {
        matches!(self.doing, Some(Doing::Throw { .. })) || matches!(self.doing, Some(Doing::Lob(l)) if l.power.is_some())
    }

    /// Its stun at `now`: when the timer runs out it drops a level, and a dazed one that drops is
    /// stunned for the stunned time of its source
    pub fn stun_tick(&mut self, now: f32) {
        while self.stun_level > 0 && now >= self.stun_ends {
            self.stun_level -= 1;
            if self.stun_level > 0 {
                self.stun_ends = now + original_ai::stun_length(self.stun_source, self.stun_level);
            }
        }
    }

    /// Seconds it stays stunned or dazed, by whichever stun it has, or none
    pub fn stunned_for(&self, now: f32) -> Option<f32> {
        if self.stun_level > 0 {
            let more = if self.stun_level == 2 { original_ai::stun_length(self.stun_source, 1) } else { 0.0 };
            Some((self.stun_ends - now).max(0.0) + more)
        } else {
            (now < self.stunned_until).then(|| self.stunned_until - now)
        }
    }

    /// Whether they see a point `to` from their `eye`, facing `yaw` degrees, a target as
    /// `visible` as it is (1 standing still; see `visibility` and `sight_factor`), leaving out
    /// whether anything is in the way. Within `CLOSE` whichever way they face; never further
    /// than they see.
    pub fn could_see(&self, eye: V3, yaw: f32, to: V3, visible: f32) -> bool {
        let (half, range) = self.view();
        sees(half, range, eye, yaw, to, visible)
    }

    /// Whether they pull the trigger now, `dist` from the target: when the spread
    /// there is at most `15 - 7s` units across, `s` their Self-control, or it has nearly closed,
    /// and never over 180. Not before the spread has opened at all.
    pub fn would_fire(&self, dist: f32) -> bool {
        if !self.aim.started {
            return false;
        }
        let across = self.aim.angle * dist;
        let time = self.gun.close * 0.5;
        let left = 1.0 - (self.aim.since / time).min(1.0);
        let s = self.self_control;
        (across <= 15.0 - 7.0 * s || left * left <= 0.15 - 0.14 * s) && across <= 180.0
    }

    /// Whether they aim at a player's head rather than the middle of the body
    /// (`original_ai::aims_at_head`), or with `closed_rule` off (recordings before it) whenever their skill is over 74
    pub fn prefers_head(&self, closed_rule: bool) -> bool {
        if closed_rule { original_ai::aims_at_head(self.skill * 100.0, self.spread_left2()) } else { self.skill > 0.74 }
    }

    /// Whether they may aim at the head this tick, `crouched` or not: by their spread once this tick has opened it
    /// afresh where it does (a new target, or a change of stance), which leaves nothing of its closing
    pub fn head_ok_now(&self, crouched: bool) -> bool {
        let opens = !self.aim.started || self.aim.crouched != crouched;
        !opens && original_ai::aims_at_head(self.skill * 100.0, self.spread_left2())
    }

    /// The square of the share of their spread's closing still to go: 1 just opened or just after a shot, 0 closed
    fn spread_left2(&self) -> f32 {
        // Held in full auto, a shot does not set it back
        if let Some(p) = self.pulled.filter(|p| p.mode == crate::weapon::Mode::Auto) {
            return p.term;
        }
        let time = self.gun.close * 0.5;
        let left = 1.0 - (self.aim.since / time).min(1.0);
        left * left
    }

    /// `would_fire` by the original's one fire gate (`original_ai::may_fire_now`): the same aim
    /// limits, and also the aim target must have stayed the same longer than the reaction pause
    /// for its skill and alertness. Terrorists fire by the gun's own rate, so the trigger is
    /// taken as automatic.
    pub fn would_fire_original(&self, dist: f32, on_target_for: f32) -> bool {
        if !self.aim.started {
            return false;
        }
        let across = self.aim.angle * dist;
        let delay = original_ai::reaction_delay(original_ai::aim_skill(self.skill * 100.0, self.skill * 100.0, 1.0), self.alertness);
        original_ai::may_fire_now(across, self.spread_left2(), self.self_control * 100.0, on_target_for, delay, true, false)
    }

    /// Whether the man it is on has been the same longer than the reaction pause
    pub fn reacted(&self, on_target_for: f32) -> bool {
        on_target_for > original_ai::reaction_delay(original_ai::aim_skill(self.skill * 100.0, self.skill * 100.0, 1.0), self.alertness)
    }

    /// Swing their aim toward `want`, a unit vector from the eye, `dt` on, their body facing
    /// along `facing`. The aim starts where the body faces and swings only while the
    /// target is within `AIM_CONE` of it, ever faster: up to `(1.3 - s) * 10 pi` radians a second,
    /// `s` their Assault skill, over half the gun's close time. Whether it is on them.
    pub fn swing_aim(&mut self, facing: V3, want: V3, dt: f32) -> bool {
        let dir = *self.aim_dir.get_or_insert(facing);
        let dot = |a: V3, b: V3| (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0);
        // Which way across the floor: a player close below is still ahead
        let flat = (want[0] * want[0] + want[2] * want[2]).sqrt().max(1e-6);
        if dot(facing, [want[0] / flat, 0.0, want[2] / flat]) < AIM_CONE.to_radians().cos() {
            return false;
        }
        let ramp = (self.gun.close * 0.5).max(1e-3);
        self.swing = (self.swing + dt).min(ramp);
        let step = self.swing / ramp * (1.3 - self.skill) * 10.0 * std::f32::consts::PI * dt;
        let angle = dot(dir, want).acos();
        if angle <= step.max(1e-4) {
            self.aim_dir = Some(want);
            return true;
        }
        // Along the great circle from where it points toward them
        let t = step / angle;
        let (a, b) = (((1.0 - t) * angle).sin() / angle.sin(), (t * angle).sin() / angle.sin());
        self.aim_dir = Some([0, 1, 2].map(|k| dir[k] * a + want[k] * b));
        false
    }

    /// Their spread, `dt` on, holding the trigger or not, facing `yaw` degrees. Terrorists always
    /// handle their guns as the gun's file has it, whatever the players' handling.
    pub fn step_aim(&mut self, crouched: bool, wounded: bool, trigger: bool, yaw: f32, dt: f32) {
        let gun = self.gun;
        // Stunned or dazed (`stun`), its spread is wider
        let widen = if self.stun_level > 0 { original_ai::STUN_SPREAD } else { 1.0 };
        self.aim.step_by(&gun, &Handling::ORIGINAL, (6.0 - 5.0 * self.skill) * widen, Pace::Stopped, crouched, wounded, trigger, super::quantize(yaw), dt);
    }
}

impl Mind {
    /// `step_aim` by the original's rules for a terrorist's spread (`Sim::spread_by_gait`): it goes by the way he moves,
    /// `pace`; stunned it stands wide open, and starts afresh once the stun is over; a reload holds it at its start; his
    /// skill and wounds are read only as it starts
    pub fn step_aim_by_gait(&mut self, pace: Pace, crouched: bool, wounded: bool, trigger: bool, yaw: f32, dt: f32) {
        let stunned = self.stun_level > 0;
        let over = !stunned && std::mem::take(&mut self.spread_stunned);
        if stunned || over || self.reload_until.is_some() {
            self.aim.reopen();
        }
        if !self.aim.started || pace != self.aim.pace || crouched != self.aim.crouched {
            self.spread_read = (Aim::skill_part(self.skill), wounded);
        }
        let (base, wounded) = self.spread_read;
        let widen = if stunned { original_ai::STUN_SPREAD } else { 1.0 };
        let gun = self.gun;
        self.aim.step_by(&gun, &Handling::ORIGINAL, base * widen, pace, crouched, wounded, trigger, super::quantize(yaw), dt);
    }

    /// A tick of the spread, by the way of moving (`by_gait`, `Sim::spread_by_gait`) or as before it
    #[allow(clippy::too_many_arguments)]
    fn step_spread(&mut self, by_gait: bool, pace: Pace, crouched: bool, wounded: bool, trigger: bool, yaw: f32, dt: f32) {
        if by_gait {
            self.step_aim_by_gait(pace, crouched, wounded, trigger, yaw, dt);
        } else {
            self.step_aim(crouched, wounded, trigger, yaw, dt);
        }
    }

    /// The angle this tick leaves the spread at with the trigger held, the spread itself left as it is
    #[allow(clippy::too_many_arguments)]
    fn angle_after(&mut self, by_gait: bool, pace: Pace, crouched: bool, wounded: bool, yaw: f32, dt: f32) -> f32 {
        let kept = (self.aim, self.spread_read, self.spread_stunned);
        self.step_spread(by_gait, pace, crouched, wounded, true, yaw, dt);
        let angle = self.aim.angle;
        (self.aim, self.spread_read, self.spread_stunned) = kept;
        angle
    }

    /// Lets a held trigger go (`Sim::held_auto`): the next pull waits from now
    fn let_go(&mut self, now: f32) {
        if self.pulled.take().is_some() {
            self.next_pull = now + original_ai::pull_wait(self.skill * 100.0);
        }
    }
}

impl super::Sim {
    /// Stuns terrorist `i` at `level` (1 stunned, 2 dazed) from `source`. By the original's stun
    /// (`stun_reaction`) it keeps acting and a flash plays its one reaction motion, standing or low;
    /// before, it cowered blind for `cower` seconds more than it already had to.
    pub(super) fn stun_terrorist(&mut self, i: usize, level: u8, source: original_ai::StunSource, cower: f32, ev: &mut Vec<super::Event>) {
        let now = self.time;
        let rule = self.stun_reaction;
        let low = kneels(self.npcs[i].stance);
        let Some(m) = self.npcs[i].mind.as_mut() else { return };
        m.spread_stunned = true;
        if !rule {
            m.stunned_until = m.stunned_until.max(now + cower);
            return;
        }
        m.stun(level, source, now);
        let (level, left) = (m.stun_level, m.stunned_for(now).unwrap_or(0.0));
        if source == original_ai::StunSource::Flash {
            if self.effective_flashes {
                m.stunned_until = m.stunned_until.max(now + left);
            }
            self.npcs[i].gesture = Some((original_ai::stun_motion(level.max(1), low), now));
        }
        ev.push(super::Event::Log(format!("t={now:.2} character {i} is {} for {left:.1}s", if level == 2 { "dazed" } else { "stunned" })));
    }

    /// Stuns hostage `i` at `level` (1 stunned, 2 dazed) by a flash (`Sim::hostage_flash`, an addition): for
    /// the lengths a terrorist's flash stun has (a dazed one is stunned after), keeping the longer if
    /// it is stunned already, and playing the stun motion when the characters have it. A hostage has no
    /// mind, so nothing else of the stun (sight, spread) applies to it.
    pub(super) fn stun_hostage(&mut self, i: usize, level: u8, ev: &mut Vec<super::Event>) {
        let now = self.time;
        let src = original_ai::StunSource::Flash;
        let seconds = original_ai::stun_length(src, level) + if level >= 2 { original_ai::stun_length(src, 1) } else { 0.0 };
        let motion = original_ai::stun_motion(level, kneels(self.npcs[i].stance));
        let plays = self.motion_seconds(motion).is_some();
        let n = &mut self.npcs[i];
        n.stunned_until = n.stunned_until.max(now + seconds);
        if plays {
            n.gesture = Some((motion, now));
        }
        ev.push(super::Event::Log(format!("t={now:.2} flashbang {} hostage {i} for {seconds:.1}s", if level >= 2 { "dazed" } else { "stunned" })));
    }

    /// The original's notice of a grenade (`Sim::stun_reaction`): a grenade a player threw, a frag, a
    /// flash or a launcher's, is noticed in the air, the first tick it lies in a terrorist's view
    /// cone within the lesser of its sight and `GRENADE_NOTICE_REACH`, with nothing in the way,
    /// stunned or not (its sight shortened by the stun). The one who notices it makes its whole
    /// team look at where it saw it (`Mind::grenade_look`), and they then take cover from there.
    /// A smoke grenade is never noticed, nor one the terrorists threw, nor one it noticed before.
    /// Those already looking at a grenade or running from one notice nothing new.
    fn notice_grenades(&mut self, now: f32) {
        let params = self.world.params();
        let live: Vec<(f32, V3)> = self.thrown.iter()
            .filter(|t| t.by.slot != usize::MAX && !t.def.as_ref().is_some_and(|d| d.is_smoke()))
            .map(|t| (now + t.grenade.fuse, t.grenade.pos)).collect();
        let mut teams: Vec<usize> = Vec::new();
        let mut looks: Vec<(usize, usize, f32, V3)> = Vec::new();
        for (burst, g) in live {
            for (i, n) in self.npcs.iter().enumerate().filter(|(_, n)| n.in_play() && !n.health.is_dead()) {
                let Some(m) = n.mind.as_ref().filter(|m| !m.surrendered()) else { continue };
                let busy = (self.effective_flashes && now < m.stunned_until) || m.grenade_look.is_some() || now < m.escape_until || m.heard_steps.iter().any(|s| matches!(s, HeardStep::Cover { escape: true, .. }));
                if busy || teams.contains(&m.team) || m.last_grenade.is_some_and(|b| (b - burst).abs() < 0.02) {
                    continue;
                }
                let eye = self.npc_eye(n);
                let rooms = self.line_rooms([n.pos[0], n.floor, n.pos[2]], None);
                let at = [g[0], g[1] + 10.0, g[2]];
                let (half, range) = m.view();
                if in_view(half, range.min(original_ai::GRENADE_NOTICE_REACH), eye, n.yaw, at)
                    && self.own_look(super::Shooter::Character(i), eye, at, &[]).unwrap_or_else(|| self.sees_clear_in(eye, &rooms, at, &self.line_rooms(g, None)) && self.own_round_reaches(super::Shooter::Character(i), eye, at, &[])) {
                    teams.push(m.team);
                    looks.push((i, m.team, burst, g));
                }
            }
        }
        for (noticer, team, burst, g) in looks {
            for (k, n) in self.npcs.iter_mut().enumerate().filter(|(_, n)| n.in_play() && !n.health.is_dead()) {
                if let Some(m) = n.mind.as_mut().filter(|m| m.team == team && !m.surrendered()) {
                    if k == noticer {
                        m.last_grenade = Some(burst);
                    }
                    m.grenade_look = Some((g, now + original_ai::LOOK_AT_GRENADE));
                }
            }
        }
    }

    /// A grenade a player threw that has landed in sight of a terrorist makes its whole team look
    /// at it (`Mind::grenade_look`), once for each grenade
    fn look_at_grenades(&mut self, now: f32) {
        let landed: Vec<V3> = self.thrown.iter().filter(|t| t.by.slot != usize::MAX && t.grenade.at_rest).map(|t| t.grenade.pos).collect();
        for n in self.npcs.iter_mut().filter_map(|n| n.mind.as_mut()) {
            n.grenades_seen.retain(|g| landed.contains(g));
        }
        let params = self.world.params();
        for g in landed {
            let mut teams: Vec<usize> = Vec::new();
            for (i, n) in self.npcs.iter().enumerate().filter(|(_, n)| n.in_play() && !n.health.is_dead()) {
                let Some(m) = n.mind.as_ref() else { continue };
                if m.grenades_seen.contains(&g) || teams.contains(&m.team) || now < m.stunned_until {
                    continue;
                }
                let eye = self.npc_eye(n);
                let rooms = self.line_rooms([n.pos[0], n.floor, n.pos[2]], None);
                let at = [g[0], g[1] + 10.0, g[2]];
                if m.could_see(eye, n.yaw, at, 1.0)
                    && self.own_look(super::Shooter::Character(i), eye, at, &[]).unwrap_or_else(|| self.sees_clear_in(eye, &rooms, at, &self.line_rooms(g, None)) && self.own_round_reaches(super::Shooter::Character(i), eye, at, &[])) {
                    teams.push(m.team);
                }
            }
            for n in self.npcs.iter_mut().filter(|n| n.in_play() && !n.health.is_dead()) {
                if let Some(m) = n.mind.as_mut().filter(|m| teams.contains(&m.team)) {
                    m.grenades_seen.push(g);
                    m.grenade_look = Some((g, now + original_ai::LOOK_AT_GRENADE));
                }
            }
        }
    }

    /// Each terrorist shouts at a grenade the first time he sees it, a coin between his two lines
    /// (`terrorist_barks`): one lying in his view, no further than he sees nor than
    /// `GRENADE_NOTICE_REACH` from his eye, with nothing in the way. He shouts once for each, whoever
    /// threw it, and whether or not his team has looked at it already.
    fn call_grenades(&mut self, ev: &mut Vec<super::Event>) {
        let landed: Vec<V3> = self.thrown.iter().filter(|t| t.grenade.at_rest).map(|t| t.grenade.pos).collect();
        for m in self.npcs.iter_mut().filter_map(|n| n.mind.as_mut()) {
            m.grenades_called.retain(|g| landed.contains(g));
        }
        for (k, g) in landed.into_iter().enumerate() {
            let at = [g[0], g[1] + 10.0, g[2]];
            let mut callers = Vec::new();
            for (i, n) in self.npcs.iter().enumerate().filter(|(_, n)| n.in_play() && !n.health.is_dead()) {
                let Some(m) = n.mind.as_ref().filter(|m| !m.grenades_called.contains(&g)) else { continue };
                let eye = self.npc_eye(n);
                let (half, range) = m.view();
                if in_view(half, range.min(original_ai::GRENADE_NOTICE_REACH), eye, n.yaw, at)
                    && self.own_look(super::Shooter::Character(i), eye, at, &[]).unwrap_or_else(|| {
                        self.sees_clear_in(eye, &self.line_rooms([n.pos[0], n.floor, n.pos[2]], None), at, &self.line_rooms(g, None)) && self.own_round_reaches(super::Shooter::Character(i), eye, at, &[])
                    }) {
                    callers.push(i);
                }
            }
            for i in callers {
                if let Some(m) = self.npcs[i].mind.as_mut() {
                    m.grenades_called.push(g);
                }
                let variant = original_ai::coin_line(self.voice_draw(i, 16 + k as u64));
                self.bark(i, crate::voice::Bark::Grenade, variant, ev);
            }
        }
    }

    /// The shouts of the terrorists whose own tick just made them suspicious or alert
    /// (`terrorist_barks`), from how alert each was `before` it: "what was that" on becoming Ready, a
    /// fifth each of five lines, and the mission's one alarm from a defender becoming Alert, a coin
    /// between two. What a teammate passes on is heard after this, and gives no shout.
    fn alert_cries(&mut self, before: &[Option<Alertness>], ev: &mut Vec<super::Event>) {
        for i in 0..self.npcs.len().min(before.len()) {
            if self.npcs[i].health.is_dead() {
                continue;
            }
            let (Some(was), Some(m)) = (before[i], self.npcs[i].mind.as_ref()) else { continue };
            match original_ai::alert_cry(was, m.alertness, m.mode(), self.alert_called) {
                Some(original_ai::AlertCry::Suspicious) => {
                    let variant = crate::voice::fifth(self.voice_draw(i, 3));
                    self.bark(i, crate::voice::Bark::Investigate, variant, ev);
                }
                Some(original_ai::AlertCry::Alarm) => {
                    self.alert_called = true;
                    let variant = original_ai::coin_line(self.voice_draw(i, 4));
                    self.bark(i, crate::voice::Bark::Alert, variant, ev);
                }
                None => {}
            }
        }
    }

    /// Where the terrorists' walk grid is made from: where they stand, where players come in,
    /// and where they are. `seats_taken`: in a game with seats, one who is not yet at his as the mission loads counts at it
    fn nav_seeds(&self, seats_taken: bool) -> Vec<(V3, Vec<u32>)> {
        let seated = (0..self.players.len().max(if seats_taken { self.seats.len() } else { 0 })).filter_map(|i| {
            let here = self.players.get(i).filter(|p| p.active).map(|p| p.player.pos);
            here.or_else(|| self.seats.get(i).filter(|_| seats_taken).map(|s| s.at))
        });
        let feet = self.npcs.iter().filter(|n| n.mind.is_some()).map(|n| [n.pos[0], n.floor, n.pos[2]])
            .chain(self.spawns.iter().copied())
            .chain(seated);
        feet.map(|f| (f, self.rooms_at(f, None))).collect()
    }

    /// Makes the terrorists' walk grid while the mission loads, not in its first tick
    pub fn ready_nav(&mut self) {
        if self.nav.is_none() && self.npcs.iter().any(|n| n.mind.is_some()) {
            // As the first tick will have the leaves, which says which of them are walls
            self.world.open_leaves = self.open_leaves;
            let seeds = self.nav_seeds(true);
            self.ready_nav = Some(((super::nav::seeded(&self.world, &seeds), self.world.walk_mark(), self.terrorists_climb()), self.terrorist_grid(&seeds)));
        }
    }

    /// Takes the grid `ready_nav` made as the one walked, whatever the first tick would have made one from: its men's
    /// first steps move where it is grown from, which orders its places and no more
    pub(crate) fn walk_the_ready_grid(&mut self) {
        if let Some((_, grid)) = self.ready_nav.take() {
            self.nav = Some(grid);
        }
    }

    /// The grid terrorists walk: under `terrorist_climb` with every ladder of the level and its ledges
    fn terrorist_grid(&self, seeds: &[(V3, Vec<u32>)]) -> super::nav::Grid {
        if self.terrorists_climb() {
            self.climbing_grid(seeds, &self.ladders)
        } else {
            super::nav::Grid::new(&self.world, &self.level, &self.visibility, seeds)
        }
    }

    /// Each armed terrorist hears the `noises` that reach it (where, how far each carries, and
    /// whether through walls),
    /// sees the players it can, turns toward the one it is after, and fires when its spread lets
    /// it; it stops to flinch and reloads when its magazine is empty. Hearing something makes it
    /// alert, and it turns toward it with its weapon up.
    pub fn terrorists(&mut self, dt: f32, noises: &[(V3, f32, Noise)], ev: &mut Vec<super::Event>) {
        // The cheat word that turns the brains off: no one thinks
        if self.cheats.is(crate::cheats::Code::NoBrainer) {
            return;
        }
        // The most any of them looks up or down
        let most_pitch = self.handling_look_limit();
        // Where they can walk, worked out the first time any of them is about
        if self.nav.is_none() && self.npcs.iter().any(|n| n.mind.is_some()) {
            let seeds = self.nav_seeds(false);
            // The one made with the mission, if it was made from what this one would be
            self.nav = Some(match self.ready_nav.take() {
                Some((from, grid)) if from == (super::nav::seeded(&self.world, &seeds), self.world.walk_mark(), self.terrorists_climb()) => grid,
                _ => self.terrorist_grid(&seeds),
            });
        }
        let noise_rooms: Vec<Vec<u32>> = noises.iter().map(|&(at, _, _)| self.line_rooms(at, None)).collect();
        // By the original's hearing: the sounds made since they last listened, each spread over
        // the portals from its room (none for a sound in no room)
        let entries: Vec<(hearing::Heard, Option<u32>, Vec<crate::propagation::Source>)> = if self.original_hearing {
            if self.sound_graph.is_none() {
                self.sound_graph = Some(crate::propagation::Graph::of_map(&self.level));
            }
            let graph = self.sound_graph.as_ref().unwrap();
            let blocked = &self.blocked_portals;
            let closed = |p: usize| blocked.get(p).copied().unwrap_or(false);
            std::mem::take(&mut self.heard).into_iter().map(|h| {
                let room = self.sound_room(h.at);
                let sources = room.map_or(Vec::new(), |r| crate::propagation::spread(graph, h.at, r, h.min, h.max, 1.0, &closed));
                (h, room, sources)
            }).collect()
        } else {
            Vec::new()
        };
        let now = self.time;
        let params = self.world.params();
        let (stand_eye, eyes) = (params.eye_height, *params);
        let player_rooms: Vec<Vec<u32>> = self.players.iter().map(|p| self.line_rooms(p.player.pos, p.current_room)).collect();
        // What each team is sure of, and anyone, sets off their trigger plans. One that has given
        // up is of no team; under `Sim::lost_enemy_zones` what he was sure of then still counts for his, though not what
        // he heard
        let own = self.lost_enemy_zones;
        let mut teams: std::collections::HashMap<usize, TeamState> = std::collections::HashMap::new();
        for m in self.npcs.iter().filter(|n| n.in_play() && !n.health.is_dead()).filter_map(|n| n.mind.as_ref()).filter(|m| own || !m.surrendered()) {
            let t = teams.entry(m.team).or_default();
            t.threats[m.threat as usize] = true;
            t.awareness[m.awareness.min(2) as usize] = true;
            if !m.surrendered() {
                let alarm_heard = self.tally.alarm && !m.missed_alarm;
                t.sounds |= m.sounds | if alarm_heard { kind::ALARM } else { 0 };
                t.heard |= m.heard_kinds | if alarm_heard { hearing::Kind::Alarm.bit() } else { 0 };
            }
            t.by_kind = self.original_hearing;
            t.time = now;
        }
        // Where threats are known to be: by the original's hearing, those heard or seen, not hints. Under
        // `Sim::lost_enemy_zones` each team goes by what its own men know of, and a man who was seen counts where he is now
        let mut threat_rooms: std::collections::HashMap<Option<usize>, std::collections::HashSet<u32>> = std::collections::HashMap::new();
        for m in self.npcs.iter().filter(|n| n.in_play() && !n.health.is_dead()).filter_map(|n| n.mind.as_ref()).filter(|m| own || !m.surrendered()) {
            let rooms = threat_rooms.entry(own.then_some(m.team)).or_default();
            for k in m.known.iter().filter(|k| !self.original_hearing || k.ty >= SlotType::Heard) {
                if own {
                    rooms.extend(self.threat_room(k));
                } else {
                    rooms.extend(self.visibility.player_rooms(&self.level, k.at, None));
                }
            }
        }
        let original = self.original_terrorists;
        for (i, n) in self.npcs.iter_mut().enumerate().filter(|(_, n)| n.in_play() && !n.health.is_dead()) {
            let Some(m) = n.mind.as_mut().filter(|m| !m.surrendered()) else { continue };
            let zones = m.orders.clone();
            let known = threat_rooms.get(&own.then_some(m.team));
            let in_zone = |z: u32| zones.zones.get(&z).is_some_and(|rooms| rooms.iter().any(|r| known.is_some_and(|k| k.contains(r))));
            if let Some(k) = m.react(teams.get(&m.team).copied().unwrap_or_default(), in_zone, original) {
                let r = &m.orders.reactions[k];
                ev.push(super::Event::Log(format!("t={now:.2} character {i} turns to \"{}\": {:?} {:?}", r.name, r.plan.roe, r.plan.speed)));
            }
        }
        // Whether the original's rules hold, once: older recordings play the old ones
        let brain = self.original_brain;
        let turn = if brain { original_ai::TURN_CAP } else { TURN_RATE };
        // And how a GrenadeLocation step runs
        let lob = self.grenade_location;
        // The original's look at a grenade: when one thrown by a player has landed in sight of any
        // terrorist of a team, the whole team crouches and faces it for a moment, once for each
        if brain {
            if self.stun_reaction {
                self.notice_grenades(now);
            } else {
                self.look_at_grenades(now);
            }
        }
        // And each terrorist who sees a grenade for the first time shouts that it is one
        if self.terrorist_barks {
            self.call_grenades(ev);
        }
        // For the record: each noise that woke a man who had heard nothing, and him
        let noting = self.trace_on;
        let mut woke: Vec<(usize, usize)> = Vec::new();
        // And each grenade thrown: by whom, of what kind, from where
        let mut throws: Vec<(usize, String, V3)> = Vec::new();
        let mut searches = SEARCHES_PER_TICK;
        let files = if self.team_follow { self.terrorist_files() } else { Default::default() };
        // With the original's fear: how many players each sees or glimpses this tick
        let fear = self.fear_and_stealth;
        let mut enemies = vec![0u32; self.npcs.len()];
        // With the original's rules too: the friends near each that it sees or glimpses, the
        // terrorists gone down since the last update that each sees, and whether its magazine ran
        // dry as it fired this tick
        let fear_inputs = fear && original;
        let mut near_friends = vec![0u32; self.npcs.len()];
        let mut downed_seen = vec![0u32; self.npcs.len()];
        let mut dry_fire = vec![false; self.npcs.len()];
        let downed: Vec<usize> = if fear_inputs {
            let down = self.down_now();
            self.terrorist_downs.fresh(down).into_iter().filter_map(|a| match a { crate::eventlog::Actor::Npc(k) => Some(k), _ => None }).collect()
        } else {
            Vec::new()
        };
        // Whether a radio call set off the alarm this tick
        let mut alarm = false;
        // What the plan steps of `Sim::plan_steps` do to others, done when each terrorist has had its tick
        let mut acts: Vec<PlanAct> = Vec::new();
        // How aware each makes its team, which it passes on when the tick is done
        let mut spread: Vec<(usize, u8)> = Vec::new();
        // How alert each was before its own tick, for the shout its tick may give (`terrorist_barks`)
        let alert_before_tick: Vec<Option<Alertness>> = self.npcs.iter().map(|n| n.mind.as_ref().map(|m| m.alertness)).collect();
        // The original's reaction to what they heard (`heard_reaction`, which acts only with the
        // original's hearing), unless our walk to see any sound stands in for it
        let react = self.reacts_as_original();
        let original_patrols = self.patrols_as_original();
        // The original's lost aim target (`lost_target`): it needs the original's brain and its
        // reaction to the threats a terrorist remembers, which it hands over to
        let lost_rule = self.lost_target && brain && react;
        // Whom each team's men fight (`Sim::shared_targets`): listed once, at the first man who asks
        let mut claims: Option<std::collections::HashMap<usize, Vec<(usize, usize)>>> = None;
        let mut backing: Vec<(usize, Vec<usize>)> = Vec::new();
        let mut shutting: Vec<(usize, usize)> = Vec::new();
        // The openings that wait for a man's arm (`Sim::operating_door`)
        let mut opening_hands: Vec<(usize, usize)> = Vec::new();
        for i in 0..self.npcs.len() {
            // What the man before did with his tick
            if let (Some(table), Some(p)) = (claims.as_mut(), i.checked_sub(1)) {
                if let Some(team) = self.npcs[p].mind.as_ref().map(|m| m.team) {
                    let those = table.entry(team).or_default();
                    those.retain(|c| c.0 != p);
                    those.extend(claim_of(&self.npcs[p]).map(|c| (p, c.1)));
                }
            }
            let npc = &self.npcs[i];
            // A man of a team not yet woken neither thinks nor moves: what was done to him is kept
            // Nor does one in a fall or landing from it (`airfall`)
            if !npc.in_play() || npc.plunge.holds(self.time) {
                continue;
            }
            let Some(mut mind) = npc.mind.clone() else { continue };
            // A man who took a step aside this tick (`Sim::human_collision`) runs none of his plan's steps: his
            // walk, his patrol and what his step has him do wait
            let stepping = self.human_collision && npc.people.stepped;
            mind.tracks = self.track_loops;
            mind.extras = self.plan_steps;
            mind.hunt_holds = self.hunt_holds;
            mind.more.on = self.plan_steps_more;
            mind.posts_rule = self.terrorist_posts && self.team_follow;
            let file = files.get(&mind.team).map_or(&[][..], Vec::as_slice);
            self.take_place(i, &mut mind, file);
            // Only the first man of the file leads: one who has fallen or given up is out of it, though he keeps the mark
            // for the man behind to find his plan by
            if mind.leads && file.first() == Some(&i) {
                self.lead_file(&mut mind, [npc.pos[0], npc.floor, npc.pos[2]], file);
            }
            // Under `Sim::fire_select` its gun starts as the option says and its brain presses the fire mode key until the
            // gun is in auto, else burst, else single
            if self.fire_select && !npc.health.is_dead() {
                let weapon = npc.weapon.and_then(|w| self.characters.as_ref()?.weapons.get(w)).map(|(_, w)| w);
                select_fire(&mut mind, weapon, self.start_modes, self.start_global);
            }
            // The walk with an escorted hostage is over: he is let go and the escort's step is done
            if !stepping && mind.more.on && let Some(e) = mind.more.escort.take() {
                let over = e.taken && mind.step >= e.walk.len();
                if over || self.npcs.get(e.hostage).is_none_or(|h| h.health.is_dead()) {
                    (mind.step, mind.loop_at) = (e.main_step, e.main_loop);
                    mind.path.clear();
                    mind.finish_step();
                    acts.push(PlanAct::Release { hostage: e.hostage });
                } else {
                    mind.more.escort = Some(e);
                }
            }
            // How sure of a threat it was, and how alert, before this tick (the startle goes by both)
            let (threat_before, alert_before) = (mind.threat as u8, mind.alertness);
            // What it hears this tick, by the original's kinds, is all its trigger plans go by
            mind.heard_kinds = 0;
            // Whether a bullet narrowly missed it since its last tick: the panic reads it here, and the
            // heard reaction later this tick when that rule is on (else it is cleared now)
            let near_miss = std::mem::take(&mut mind.near_miss);
            mind.near_miss = near_miss && self.reacts_as_original();
            if npc.health.is_dead() {
                self.npcs[i].aiming = false;
                // Killed on a ladder or half up a ledge, he drops to the floor under him
                if self.terrorists_climb() {
                    if mind.climb.take().is_some() {
                        self.npcs[i].drop = Some(0.0);
                        self.npcs[i].mind = Some(mind);
                    }
                    self.drop_off_ladder(i, dt);
                }
                continue;
            }
            // In a vehicle's seat: he neither thinks, walks, turns nor shoots
            if npc.seated {
                continue;
            }
            // Given up: it kneels with its hands up, and does nothing else
            if mind.surrendered() {
                let npc = &mut self.npcs[i];
                npc.stance = Some(Stance::Kneel);
                npc.aiming = false;
                npc.walking = false;
                continue;
            }
            // Its stun runs down by the game clock (`Mind::stun`); with `stun_reaction` it is cowed only
            // with `effective_flashes`
            mind.stun_tick(now);
            // On a ladder or a ledge he does nothing but climb
            if self.terrorists_climb() && (npc.ladder.is_some() || mind.climb.is_some()) {
                self.npcs[i].aiming = false;
                self.climbs_on(i, &mut mind, dt, ev);
                self.npcs[i].mind = Some(mind);
                continue;
            }
            // Stunned or dazed (`Sim::bullet_stun`), whatever stunned him: no shot, throw, door, object or
            // change of gun
            // Nor with his hand at a door (`Sim::operating_door`), though he may walk on
            let held = self.bullet_stun && mind.stun_level > 0 || self.door_use(super::doornote::DoorBy::Npc(i)).is_some();
            // Blinded and deafened by a flashbang: it sees and hears nothing, cannot aim or fire,
            // and crouches where it is until it recovers, then is wholly alert. (The original
            // only widens a stunned shooter's spread; the rest is ours.)
            if (!self.stun_reaction || self.effective_flashes) && now < mind.stunned_until {
                let npc = &mut self.npcs[i];
                if mind.stun_stance.is_none() {
                    mind.stun_stance = Some(npc.stance);
                }
                if self.stun_reaction {
                    // It keeps its feet for the stun motion, and loses track of everyone
                    mind.known.clear();
                } else {
                    npc.stance = Some(Stance::Cower);
                }
                npc.aiming = false;
                npc.walking = false;
                (mind.target, mind.aim_dir, mind.seek, mind.heard, mind.swing) = (None, None, None, None, 0.0);
                mind.path.clear();
                if !mind.kept_way.is_empty() {
                    // He may be pushed off the place where he put it by
                    patrol_lost_way(&mut mind);
                }
                if self.spread_by_gait {
                    let wounded = npc.health.hp < crate::combat::Health::new().hp;
                    mind.step_aim_by_gait(Pace::Stopped, kneels(npc.stance), wounded, false, npc.yaw, dt);
                }
                npc.mind = Some(mind);
                continue;
            }
            if let Some(before) = mind.stun_stance.take() {
                self.npcs[i].stance = before;
                mind.aware(2, now);
                spread.push((mind.team, 2));
            }
            // Told to look at a grenade, it crouches and faces it, and does nothing else, until the
            // moment is up
            if let Some((at, until)) = mind.grenade_look.filter(|_| brain) {
                let npc = &mut self.npcs[i];
                if now < until {
                    if mind.grenade_stance.is_none() {
                        mind.grenade_stance = Some(npc.stance);
                    }
                    npc.stance = Some(Stance::Kneel);
                    npc.walking = false;
                    let want = (at[0] - npc.pos[0]).atan2(at[2] - npc.pos[2]).to_degrees();
                    npc.yaw = turn_toward(npc.yaw, want, turn * dt);
                    npc.mind = Some(mind);
                    continue;
                }
                mind.grenade_look = None;
                if let Some(before) = mind.grenade_stance.take() {
                    npc.stance = before;
                }
                // Then it takes cover from where it saw the grenade, if it reacts as the original's
                if self.stun_reaction {
                    mind.escape_until = now + original_ai::COVER_WAIT;
                }
                if self.stun_reaction && react && !mind.heard_steps.iter().any(|s| s.in_cover()) {
                    push_heard(&mut mind, HeardStep::Cover { at, point: None, searched: false, hold: false, asked: false, escape: true, near: false });
                }
            }
            let npc = &self.npcs[i];
            let kneel = kneels(npc.stance);
            let eye = [npc.pos[0], npc.floor + eyes.eye_of(kneel, npc.eye_drop), npc.pos[2]];
            let rooms = self.rooms_at([npc.pos[0], npc.floor, npc.pos[2]], None);
            // The rooms its eyes and ears are in (see `line_rooms`), apart from those it walks by
            let sight_rooms = self.line_rooms([npc.pos[0], npc.floor, npc.pos[2]], None);

            // What it heard that it turns toward: the place and whether it was gunfire or a blast
            let heard_at = if self.original_hearing {
                // By the original's: every sound that reaches it, each as the first of its kinds
                // says (`hearing::heard`); each makes its whole team as aware, and those that
                // write a threat it remembers. It turns toward the greatest threat of those, the
                // nearest of equals (ours: what it does on hearing is not the original's yet), so a
                // shot heard draws it to the shooter rather than to where the bullet struck.
                let ear_room = self.sound_room([npc.pos[0], npc.floor, npc.pos[2]]);
                let mut nearest: Option<(V3, (u8, SlotType), f32, bool)> = None;
                for (k, (h, room, sources)) in entries.iter().enumerate() {
                    if h.by == Some(i) {
                        continue;
                    }
                    let d2 = (0..3).map(|k| (h.at[k] - eye[k]).powi(2)).sum::<f32>();
                    // A sound or an ear in no room is heard within its far range (ours)
                    let (clear, other_room) = match (*room, ear_room) {
                        (Some(r), Some(e)) => {
                            let open = self.heard_in_the_open(h.at, eye, h.max);
                            (open || crate::propagation::heard_through(sources, eye, e).is_some(), !open && r != e)
                        }
                        _ => (d2 <= h.max * h.max, false),
                    };
                    let Some(kind) = hearing::Kind::first(h.kinds) else { continue };
                    // Ours, an enhanced setting: what is not heard along the rooms is heard faintly
                    // through the walls within half its range, but for steps and doors
                    let faint = !clear && self.hear_through_walls && !matches!(kind, hearing::Kind::Footstep | hearing::Kind::Door)
                        && d2 <= (h.max * MUFFLED).powi(2);
                    if !clear && !faint {
                        continue;
                    }
                    mind.heard_kinds |= h.kinds;
                    let enemy = h.side == hearing::Side::Operative;
                    let Some((alert, slot)) = hearing::heard(kind, hearing::Side::Terrorist, enemy, d2, other_room, faint) else { continue };
                    if noting && mind.awareness == 0 && alert > 0 {
                        woke.push((k, i));
                    }
                    mind.aware(alert, now);
                    spread.push((mind.team, alert));
                    if let Some((ty, level)) = slot {
                        // With the original's reaction, a slot knows the level's area it is in
                        let area = if react { self.sht.as_ref().and_then(|s| original_ai::area_of(s, h.at)) } else { None };
                        remember_slot_by(self.shared_targets, &mut mind.known, if level >= 2 { Sign::Heard } else { Sign::Quiet }, ty, level, None, h.at, area, now);
                        if nearest.is_none_or(|n| (level, ty) > n.1 || ((level, ty) == n.1 && d2 < n.2)) {
                            nearest = Some((h.at, (level, ty), d2, matches!(kind, hearing::Kind::Gunfire | hearing::Kind::Explosion)));
                        }
                    }
                }
                nearest.map(|(at, _, _, loud)| (at, loud))
            } else {
                // The nearest noise it hears: in reach, and through walls only half as far, faintly.
                // Not its own.
                let hears = noises.iter().zip(&noise_rooms).filter_map(|(&(at, reach, noise), rooms_there)| {
                    let c = self.carried(noise, at, reach, rooms_there, eye, &sight_rooms)?;
                    Some((at, c.far, reach, noise, c.faint))
                }).min_by(|a, b| a.1.total_cmp(&b.1));
                hears.map(|(at, _, reach, noise, faint)| {
                    if noting && mind.awareness == 0 {
                        if let Some(k) = noises.iter().position(|n| n.0 == at && n.2 == noise) {
                            woke.push((k, i));
                        }
                    }
                    let loud = reach >= LOUD;
                    // What it makes of it: footsteps, gunfire or a blast, or a
                    // quiet sound, as a door is
                    let (aware, sign) = match noise {
                        Noise::Footstep => (1, Sign::Heard),
                        Noise::Sound | Noise::Blast if loud => (if faint { 1 } else { 2 }, Sign::Heard),
                        Noise::Sound | Noise::Blast | Noise::Door => (1, Sign::Quiet),
                    };
                    mind.sounds |= hearing::bit(noise, reach);
                    mind.aware(aware, now);
                    spread.push((mind.team, aware));
                    mind.note(sign, None, at, now, false);
                    (at, loud)
                })
            };
            if let (true, Some((at, loud))) = (react, heard_at) {
                // By the original's reaction: what it does about it is its reaction's (see
                // `react_to_threats`), which goes by the threats it remembers
                mind.heard = Some((at, now));
                mind.heard_gunfire |= loud;
            } else if let Some((at, loud)) = heard_at {
                mind.heard = Some((at, now));
                mind.heard_gunfire |= loud;
                // With no one to fight, it goes to see if its plan says to: unless it is on its
                // way there already. Otherwise it stays put, its weapon up toward it.
                let going = mind.path.last().map(|w| w.0).or(mind.seek.map(|s| s.0)).is_some_and(|end| super::dist3(end, at) < 200.0);
                // Nor when it looked for a way just now, or toward there not long ago
                let asked = mind.asked.is_some_and(|(there, t)| {
                    t >= self.doors_moved && (now - t < ASK_AGAIN || (now - t < ASK_SAME && super::dist3(there, at) < SAME_PLACE))
                });
                // Nor while its fear reactions keep it busy
                if let (None, false, false, Some(gait), false) = (mind.target, going, asked, mind.goes_to_see(), mind.fear_busy()) {
                    mind.asked = Some((at, now));
                    mind.seek = Some((at, gait));
                }
            }
            // Its turn to look for the way there
            if let Some((at, gait)) = mind.seek.filter(|_| mind.target.is_none() && mind.spent.is_none() && mind.heard_steps.is_empty() && !mind.fear_busy() && searches > 0) {
                searches -= 1;
                mind.seek = None;
                mind.gait = gait;
                // Off its plan's way for now: it comes back to the step it left
                mind.errand = None;
                mind.speed = None;
                let feet = [npc.pos[0], npc.floor, npc.pos[2]];
                let there = self.visibility.player_rooms(&self.level, at, None);
                mind.path = self.nav.as_ref().and_then(|g| g.investigate(&self.world, feet, &rooms, at, &there, &self.blocked_portals)).unwrap_or_default();
                mind.seek_until = self.terrorist_doors.then(|| mind.asked.map_or(now, |(_, t)| t) + HEARD_SECONDS);
                if !mind.path.is_empty() {
                    ev.push(super::Event::Log(format!("t={now:.2} character {i} goes to see at ({:.0}, {:.0}, {:.0}), {} legs, {gait:?}", at[0], at[1], at[2], mind.path.len())));
                }
            }

            // Its own weapon empty: it draws its sidearm, or with none it gives up the fight
            let mut draw = None;
            if mind.ammo == 0 && mind.magazines == 0 && mind.loose == 0 && mind.reload_until.is_none() && mind.spent.is_none() && !held {
                if let Some((weapon, gun, magazine, magazines)) = mind.sidearm.take() {
                    // Empty, so that drawing it ends with loading its first magazine
                    (mind.gun, mind.magazine, mind.magazines, mind.ammo) = (gun, magazine, magazines, 0);
                    mind.shotgun = false;
                    // Under `Sim::reload_rules` it lasts as the rifle put away and the pistol drawn do
                    let n = &self.npcs[i];
                    let at = super::arms::Stance { crouched: kneels(n.stance), terrorist: true };
                    let stretch = super::reload::stretch(self.load_pace.then(|| n.load()), n.health.wounds, false, n.walking);
                    let motion = (self.reload_rules && !self.modern_handling).then(|| super::reload::change_seconds(super::arms::Hand::Gun, super::arms::Hand::Gun, at)).flatten();
                    mind.time_reload(motion, stretch, now, DRAW_SECONDS);
                    if self.spread_by_gait {
                        mind.aim.reopen();
                        mind.let_go(now);
                    } else {
                        mind.aim = Aim::default();
                    }
                    draw = Some(weapon);
                    ev.push(super::Event::Log(format!("t={now:.2} character {i} draws its sidearm")));
                } else {
                    // The original has it hold where it is; ours ran off and cowered
                    mind.spent = Some(if brain || original { Spent::Holding } else { Spent::Out });
                    mind.path.clear();
                    mind.seek = None;
                    mind.errand = None;
                    ev.push(super::Event::Log(format!("t={now:.2} character {i} has nothing left to fire")));
                }
            }

            // The players it sees: where it would aim at each, and how far that is. How it
            // stands and moves may change how far it sees (`sight_factor`).
            let running = npc.walking && mind.gait == Gait::Run && !npc.wading;
            let factor = if brain { sight_factor_original(npc.stance, running) } else { sight_factor(npc.stance, running) };
            let mut sees: Vec<(usize, V3, f32)> = Vec::new();
            // Whether he is in a fight already, when a new man takes him no time to notice (`Sim::elite_balance`)
            let fighting = mind.target.is_some() || mind.prey.is_some();
            // With `Sim::closed_head_aim`: each player seen, his head and chest, and whether each shows
            let mut parts: Vec<(usize, V3, V3, bool, bool)> = Vec::new();
            let mut glimpsed = false;
            // The man it has for his one tick past the break of the line, and whether it has one again after such a tick
            let (mut past, mut again) = (None, false);
            // With `lost_target`: those in its sighting list, seen or glimpsed out to `GLIMPSE`
            // times its reach, each with where it would aim at them
            let mut sighted: Vec<(usize, V3)> = Vec::new();
            // For the record only: what its test said of each player this tick
            let mut tested: Vec<(usize, &'static str)> = Vec::new();
            for (slot, p) in self.players.iter().enumerate() {
                if !p.active || !p.controlled || p.respawn_at.is_some() || self.cheats.is_hidden(slot) {
                    continue;
                }
                let feet = p.player.pos;
                let height = self.world.params().body_height(p.player.crouched);
                let at = |up: f32| [feet[0], feet[1] + up * height, feet[2]];
                // Its head if it shoots well, else the middle of its body. With `Sim::closed_head_aim` the part it aims at is
                // chosen later in the tick (`closed_aim_point`); here the chest is where it sees them, the head where only it shows.
                let (head, body) = (at(0.94), at(0.65));
                let (preferred, other) = if !self.closed_head_aim && mind.prefers_head(false) { (head, body) } else { (body, head) };
                let visible = visibility(p.player.crouched, p.aim.pace != Pace::Stopped) * factor;
                let dist = super::dist3(eye, body);
                // The one it is after it sees by the same rule as any other
                let looks = mind.could_see(eye, npc.yaw, body, visible);
                // Only the rooms around the players are solid, so the line goes room to room
                // and a wall a player's bullet stops at, whichever room it is of, hides them too
                let clear = |to: V3| self.sees_by(super::Shooter::Character(i), eye, &sight_rooms, to, &player_rooms[slot]);
                // It sees them when the line to the body or the head is clear. With
                // `aim_at_seen_part` it aims at the part it prefers if that line is clear, else at
                // the other, so that a head over a ledge is aimed at and not the ledge; without it,
                // at the part it prefers whichever it sees.
                // With `Sim::shown_parts` the top of the head alone is enough, once noticed
                let mut top = None;
                // Whether the top of the head shows and is not noticed yet: the notice time runs meanwhile
                let mut waiting = false;
                // Under `Sim::fight_on_the_move` sight is one ray, eye to eye, which any third man breaks: whether the
                // parts of the body show only picks where it aims. Where the elite team's sight counts any part that shows
                // (`Sim::shown_parts`), that holds for the terrorists too
                let one_ray = self.fight_on_the_move && brain && !self.shown_parts;
                // Asked for only where its answer is used: the ray is dear, and most players are out of view
                let ray = std::cell::OnceCell::new();
                let eyes = || *ray.get_or_init(|| {
                    let to = self.eye(slot);
                    clear(to) && !self.third_man(eye, to, super::Actor::Npc(i), super::Actor::Player(slot))
                });
                let mut aim_at = if !looks || (one_ray && !eyes()) {
                    None
                } else if one_ray {
                    [preferred, other].into_iter().find(|&part| clear(part)).or(Some(preferred))
                } else if self.aim_at_seen_part {
                    [preferred, other].into_iter().find(|&part| clear(part)).or_else(|| {
                        if !self.shown_parts {
                            return None;
                        }
                        let shown = super::shows::shown_top(feet, head[1] - feet[1], height, clear)?;
                        top = mind.top.noticed(slot, dist, now).then_some(shown);
                        waiting = top.is_none();
                        top
                    })
                } else {
                    (clear(body) || clear(head)).then_some(preferred)
                };
                // A newly seen man is a target only once noticed (`Sim::elite_balance`)
                let mut noticed = true;
                if let Some(balance) = self.elite_balance.filter(|_| aim_at.is_some() || waiting) {
                    let reach = mind.view().1 * visible;
                    let (by_now, first) = mind.newly_seen(balance, slot, dist, reach, fighting, now, dt);
                    noticed = by_now;
                    if let Some(need) = first {
                        ev.push(super::Event::Log(format!("t={now:.2} character {i} sights player {slot} {dist:.0} units off, sight {reach:.0}: notices in {need:.2}s")));
                    }
                }
                let unnoticed = aim_at.is_some() && !noticed;
                aim_at = aim_at.filter(|_| noticed);
                // The man it fought is aimed at where he is for the one tick after the line to him breaks
                if one_ray && lost_rule && mind.target == Some(slot) {
                    if aim_at.is_some() {
                        again = mind.held_over.take() == Some(slot);
                    } else if mind.in_list == Some(slot) && mind.held_over != Some(slot) {
                        (aim_at, mind.held_over, past) = (Some(preferred), Some(slot), Some(slot));
                    }
                }
                let line = |part: V3| if one_ray { eyes() } else { clear(part) };
                if lost_rule {
                    if let Some(at) = aim_at {
                        sighted.push((slot, at));
                    } else if !looks && mind.could_see(eye, npc.yaw, body, visible * GLIMPSE) && (line(body) || line(head)) {
                        sighted.push((slot, preferred));
                    }
                }
                if let (true, Some(seen_at)) = (self.closed_head_aim, aim_at) {
                    let body_shows = seen_at == body;
                    parts.push((slot, top.unwrap_or(head), body, !body_shows || (self.aim_at_seen_part && clear(head)), body_shows));
                }
                let result = if let Some(aim_at) = aim_at {
                    sees.push((slot, aim_at, dist));
                    "seen"
                } else if unnoticed {
                    "noticing"
                } else if !looks && mind.awareness < 2 && (!glimpsed || self.keeping()) && mind.could_see(eye, npc.yaw, body, visible * GLIMPSE) {
                    // Out to `GLIMPSE` times as far it glimpses them, which makes it suspicious.
                    // The first one glimpsed does that; for the record each player is tested.
                    let this = line(body) || line(head);
                    glimpsed |= this;
                    if this { "glimpsed" } else { "out of view" }
                } else if looks {
                    "blocked"
                } else {
                    "out of view"
                };
                if self.keeping() {
                    // One it is alert to already is not tested for a glimpse above: the record says so all the same
                    let glimpse = result == "out of view" && !looks && mind.could_see(eye, npc.yaw, body, visible * GLIMPSE) && (line(body) || line(head));
                    tested.push((slot, if glimpse { "glimpsed" } else { result }));
                }
                // Every player it sees or glimpses frightens it, whatever it knows already
                if fear && past != Some(slot) && (result == "seen" || result == "noticing" || result == "glimpsed"
                    || (result == "out of view" && !looks && mind.could_see(eye, npc.yaw, body, visible * GLIMPSE) && (line(body) || line(head)))) {
                    enemies[i] += 1;
                }
            }
            // With the original's rules, the other terrorists it sees or glimpses: those up within
            // `NEAR_FRIEND` of it are friends near it, which calm it, and those gone down since the
            // last update (not laid out by the mission) frighten it
            if fear_inputs {
                let feet = [npc.pos[0], npc.floor, npc.pos[2]];
                for (k, o) in self.npcs.iter().enumerate().filter(|&(k, o)| k != i && o.in_play() && (o.terrorist || o.mind.is_some())) {
                    let down = o.health.is_dead();
                    let fresh = down && !o.removed && downed.contains(&k);
                    let at = [o.pos[0], o.floor, o.pos[2]];
                    if (down && !fresh) || (!down && super::dist3(feet, at) > NEAR_FRIEND) {
                        continue;
                    }
                    let body = [o.pos[0], o.floor + 0.65 * self.world.params().body_height(kneels(o.stance)), o.pos[2]];
                    let visible = visibility(kneels(o.stance), o.walking) * factor;
                    if mind.could_see(eye, npc.yaw, body, visible * GLIMPSE) && self.sight_by(super::Shooter::Character(i), eye, &sight_rooms, body, &self.line_rooms(at, None)) {
                        if fresh { downed_seen[i] += 1 } else { near_friends[i] += 1 }
                    }
                }
            }
            // The fight log has what its own test said of each, when that changed
            if let Some(log) = self.fight_log.as_mut() {
                let tick = (now / super::TICK).round() as u32;
                for &(slot, result) in &tested {
                    log.sight(tick, crate::eventlog::Actor::Npc(i), crate::eventlog::Actor::Player(slot), result);
                }
            }
            // A body it sees makes it aware. With the original's rules (`original_terrorists`) it
            // looks every `BODY_SCAN_SECONDS` while it is calm or suspicious, at every downed
            // person the mission did not lay out; our stand-in (`bored_body_notice`) and the old
            // way look each tick at the dead terrorists.
            let body_seen = if self.original_terrorists && !self.bored_body_notice {
                if mind.awareness < 2 && now >= mind.body_scan_at {
                    mind.body_scan_at = now + BODY_SCAN_SECONDS;
                    let in_view = |at: V3, rooms: &[u32]| mind.could_see(eye, npc.yaw, at, factor) && self.sight_by(super::Shooter::Character(i), eye, &sight_rooms, at, rooms);
                    let npc_bodies = self.npcs.iter().enumerate().any(|(k, o)| {
                        k != i && o.in_play() && o.health.is_dead() && !o.removed
                            && in_view([o.pos[0], o.floor + 20.0, o.pos[2]], &self.line_rooms([o.pos[0], o.floor, o.pos[2]], None))
                    });
                    npc_bodies || self.players.iter().enumerate().any(|(slot, p)| {
                        p.active && p.respawn_at.is_some() && in_view([p.player.pos[0], p.player.pos[1] + 20.0, p.player.pos[2]], &player_rooms[slot])
                    })
                } else {
                    false
                }
            } else {
                mind.awareness < 2 && self.npcs.iter().enumerate().any(|(k, o)| {
                    let body = [o.pos[0], o.floor + 20.0, o.pos[2]];
                    k != i && o.in_play() && o.mind.is_some() && o.health.is_dead() && mind.could_see(eye, npc.yaw, body, factor)
                        && self.sight_by(super::Shooter::Character(i), eye, &sight_rooms, body, &self.line_rooms([o.pos[0], o.floor, o.pos[2]], None))
                })
            };
            for (level, so) in [(1, glimpsed), (2, body_seen)] {
                if so {
                    mind.aware(level, now);
                    spread.push((mind.team, level));
                }
            }
            // A hostage who counts as his enemy (`Sim::hostage_surrender`) is a sighting like an operative: each he
            // sees in full makes him and his team alert and takes a threat slot
            let mut prisoners: Vec<(usize, V3, f32)> = Vec::new();
            let mut glimpsed_prisoners: Vec<(usize, V3)> = Vec::new();
            // Whom he fights and whom his gun is on, two choices (`Sim::shared_targets`)
            let share = self.shared_targets && lost_rule;
            if self.hostage_surrender && self.hostage_enemy && brain {
                let flag = mind.orders.engage_hostages.get();
                for (v, o) in self.npcs.iter().enumerate() {
                    let role = self.rules.as_ref().is_none_or(|r| r.roles.get(v) == Some(&super::rules::Role::Hostage));
                    let enemy = o.terrorist_threat && (flag || mind.hostage_licence || o.fair_game);
                    if v == i || o.terrorist || !role || !enemy || !o.in_play() || o.health.is_dead() || o.surrendered() {
                        continue;
                    }
                    let feet = [o.pos[0], o.floor, o.pos[2]];
                    let body = [feet[0], feet[1] + 0.65 * self.world.params().body_height(kneels(o.stance)), feet[2]];
                    if mind.could_see(eye, npc.yaw, body, factor) && self.sees_by(super::Shooter::Character(i), eye, &sight_rooms, body, &self.line_rooms(feet, None)) {
                        let dist = super::dist3(eye, body);
                        if self.elite_balance.is_some_and(|b| !mind.newly_seen(b, HOSTAGE_WHO + v, dist, mind.view().1 * factor, fighting, now, dt).0) {
                            continue;
                        }
                        prisoners.push((v, body, dist));
                        let who = Some(HOSTAGE_WHO + v);
                        if share {
                            // Its slot is taken below, in the sighting list's order
                        } else if react {
                            let area = self.sht.as_ref().and_then(|s| original_ai::area_of(s, feet));
                            let (ty, level) = Sign::Seen.slot();
                            remember_slot_by(self.shared_targets, &mut mind.known, Sign::Seen, ty, level, who, feet, area, now);
                        } else {
                            mind.note(Sign::Seen, who, feet, now, self.original_hearing);
                        }
                        mind.aware(2, now);
                        spread.push((mind.team, 2));
                    } else if share && mind.could_see(eye, npc.yaw, body, factor * GLIMPSE) && self.sees_by(super::Shooter::Character(i), eye, &sight_rooms, body, &self.line_rooms(feet, None)) {
                        glimpsed_prisoners.push((v, body));
                    }
                }
            }
            // Each man seen in full takes a threat slot, not only the one he fights, in the order of the original's sighting
            // list: a team woken later first, then the operatives, the last made first, then the mission's men, the last
            // team first and in it the last man
            if share {
                let npcs = &self.npcs;
                let hostages = |woken: bool| {
                    let mut those: Vec<usize> = prisoners.iter().rev().map(|p| p.0).filter(|&v| npcs[v].woken == woken).collect();
                    // A team woken later stands before one woken earlier
                    those.sort_by(|&a, &b| npcs[b].woken_at.total_cmp(&npcs[a].woken_at));
                    those.into_iter().map(move |v| (HOSTAGE_WHO + v, [npcs[v].pos[0], npcs[v].floor, npcs[v].pos[2]]))
                };
                let operatives = sees.iter().rev().filter(|s| past != Some(s.0)).map(|s| (s.0, self.players[s.0].player.pos));
                for (who, pos) in hostages(true).chain(operatives).chain(hostages(false)) {
                    let area = self.sht.as_ref().and_then(|s| original_ai::area_of(s, pos));
                    let (ty, level) = Sign::Seen.slot();
                    remember_slot_by(true, &mut mind.known, Sign::Seen, ty, level, Some(who), pos, area, now);
                }
            }
            // The sighting list: those seen in full or only glimpsed, where each would be aimed at
            let listed: Vec<(usize, V3)> = sighted.iter().copied()
                .chain(prisoners.iter().map(|p| (HOSTAGE_WHO + p.0, p.1)))
                .chain(glimpsed_prisoners.iter().map(|&(v, at)| (HOSTAGE_WHO + v, at)))
                .collect();
            // The one it is after while it sees them, else the nearest; none when it cannot fight
            let seen = if brain {
                aim_target(&sees, mind.target, eye, npc.yaw)
            } else {
                sees.iter().find(|s| mind.target == Some(s.0)).or_else(|| sees.iter().min_by(|a, b| a.2.total_cmp(&b.2))).copied()
            };
            // With such a hostage in sight the pick is one among both, operatives not preferred
            let seen = if share {
                let foes: Vec<(usize, V3, f32)> = sees.iter().copied().chain(prisoners.iter().map(|&(v, at, d)| (HOSTAGE_WHO + v, at, d))).collect();
                let full: Vec<usize> = foes.iter().map(|f| f.0).collect();
                let slots: Vec<usize> = mind.known.iter().filter(|k| k.sign == Sign::Seen).filter_map(|k| k.who).collect();
                // Whom the others of his team fight at this moment
                let table = claims.get_or_insert_with(|| {
                    let mut table = std::collections::HashMap::<usize, Vec<(usize, usize)>>::new();
                    for (k, o) in self.npcs.iter().enumerate() {
                        if let Some((team, who)) = claim_of(o) {
                            table.entry(team).or_default().push((k, who));
                        }
                    }
                    table
                });
                let claimed: Vec<usize> = table.get(&mind.team).into_iter().flatten().filter(|c| c.0 != i && !self.npcs[c.0].health.is_dead()).map(|c| c.1).collect();
                let last = mind.target.or(mind.prey.map(|v| HOSTAGE_WHO + v));
                let pick = fought_target(&full, &slots, last, &claimed);
                // With none of them in a slot, the gun's own man: with no one seen in full, the one it kept, glimpsed
                let gunned = || gun_target(&foes, &listed, mind.gun_on, eye, npc.yaw)
                    .and_then(|g| listed.iter().find(|l| l.0 == g))
                    .map(|&(who, at)| (who, at, super::dist3(eye, at)));
                foes.iter().find(|f| Some(f.0) == pick).copied().or_else(gunned).or_else(|| aim_target(&foes, None, eye, npc.yaw))
            } else if prisoners.is_empty() {
                seen
            } else {
                let held = mind.target.or(mind.prey.map(|v| HOSTAGE_WHO + v));
                let foes: Vec<(usize, V3, f32)> = sees.iter().copied().chain(prisoners.iter().map(|&(v, at, d)| (HOSTAGE_WHO + v, at, d))).collect();
                aim_target(&foes, held, eye, npc.yaw)
            };
            let picked = seen.filter(|s| s.0 >= HOSTAGE_WHO).map(|s| (s.0 - HOSTAGE_WHO, s.1, s.2));
            let seen = seen.filter(|s| s.0 < HOSTAGE_WHO);
            let threat_at = seen.map(|s| s.1).or(picked.map(|s| s.1)).or(mind.target.and_then(|t| self.players.get(t)).map(|p| p.player.pos)).or(mind.heard.map(|h| h.0));
            // By the original's rules, with nothing left to fire and someone in its sight, it gives
            // up: it kneels with its hands up, shouts that it does, and leaves its team for good.
            // Not while terrorists never give up of their own accord (`Sim::no_surrender`)
            let done = if self.hostage_surrender { mind.used_up() } else { mind.spent == Some(Spent::Holding) };
            if original && !self.no_surrender && done && (seen.is_some() || picked.is_some()) {
                if self.lost_enemy_zones {
                    let feet = [npc.pos[0], npc.floor, npc.pos[2]];
                    self.sensed_before_giving_up(&mut mind, feet, &sees, past, &mut spread);
                }
                self.give_up(i, &mut mind, ev);
                self.npcs[i].mind = Some(mind);
                continue;
            }
            // By the original's fear reactions, its panic's tick: a near miss or its fear falling
            // ends it, its fear rising may make it give up, and while it lasts it runs where its
            // level says and does not fight. A near miss that ends it sends it to cover from where
            // it stands; a run to cover it is on goes on.
            if self.fear_reactions {
                let feet = [npc.pos[0], npc.floor, npc.pos[2]];
                let threat = threat_at.or(mind.known.iter().max_by(|a, b| a.since.total_cmp(&b.since)).map(|k| k.at));
                match self.panic_tick(i, &mut mind, feet, npc.yaw, &rooms, threat, near_miss, &mut searches, ev) {
                    // Its fear would make it give up; while terrorists never give up of their own
                    // accord (`Sim::no_surrender`) its panic only ends
                    PanicTurn::GivesUp if !self.no_surrender => {
                        if self.lost_enemy_zones {
                            self.sensed_before_giving_up(&mut mind, feet, &sees, past, &mut spread);
                        }
                        self.give_up(i, &mut mind, ev);
                        self.npcs[i].mind = Some(mind);
                        continue;
                    }
                    PanicTurn::NearMiss => {
                        mind.aware(2, now);
                        spread.push((mind.team, 2));
                        let run = self.cover_search(i, &mut mind.cover_history, &mut mind.path, feet, &rooms, feet, original_ai::COVER_REACH_SOUND);
                        mind.cover_run = Some(run);
                        ev.push(super::Event::Log(format!("t={now:.2} character {i} is missed narrowly: its panic ends, it takes cover")));
                    }
                    PanicTurn::Ended | PanicTurn::GivesUp => ev.push(super::Event::Log(format!("t={now:.2} character {i}'s panic ends"))),
                    PanicTurn::Goes => {}
                }
                mind.ran |= mind.panic.is_some();
                // On the run to cover after its panic: someone it sees it fights as before
                if mind.panic.is_none() && mind.cover_run.is_some() {
                    let done = seen.is_some() || picked.is_some() || mind.cover_run.as_mut().is_some_and(|r| run_tick(r, &mut mind.path, feet, npc.yaw, now));
                    if done {
                        mind.cover_run = None;
                    }
                }
            }
            let seen = seen.filter(|_| mind.spent.is_none() && mind.panic.is_none());
            let picked = picked.filter(|_| mind.spent.is_none() && mind.panic.is_none());
            if picked.is_some() {
                mind.target = None;
            }
            if mind.spent.is_some() {
                mind.target = None;
            }
            // Who its plan has it hunt, where they are, and whether it sees them to fire on,
            // which it does before anything else
            let hunt_step = mind.step;
            let hunted = match mind.route().get(mind.step).cloned() {
                // With `Sim::hunt_holds` he is looked for again each tick, and his surrender does not end the hunt; the way to
                // him is kept as a `TargetActor` step's approach is
                Some(Step::Hunt(name)) => {
                    let holds = mind.hunt_holds;
                    let found = self.npcs.iter().position(|o| o.name == *name && !o.health.is_dead() && (holds || !o.surrendered()));
                    if let Some(who) = found.filter(|_| holds) {
                        let key = (mind.active, mind.step);
                        if mind.target_actor.as_ref().is_some_and(|t| t.key == key) {
                            mind.target_actor.as_mut().unwrap().who = who;
                        } else {
                            mind.target_actor = Some(TargetActor { key, who, timer: f32::MAX, at: None, aside: Vec::new() });
                        }
                    }
                    found.map(|v| (v, [self.npcs[v].pos[0], self.npcs[v].floor, self.npcs[v].pos[2]]))
                }
                // A target is looked for once, by its name and "Actor" (`actor_key`), and kept: it is not looked for again, nor
                // given up when it falls
                Some(Step::Target(name)) if mind.extras => {
                    let key = (mind.active, mind.step);
                    let kept = mind.target_actor.as_ref().filter(|t| t.key == key).map(|t| t.who);
                    let found = kept.or_else(|| self.npcs.iter().position(|o| actor_key(&o.name) == actor_key(&name) && !o.health.is_dead()));
                    if kept.is_none() {
                        mind.target_actor = found.map(|who| TargetActor { key, who, timer: f32::MAX, at: None, aside: Vec::new() });
                    }
                    found.map(|v| (v, [self.npcs[v].pos[0], self.npcs[v].floor, self.npcs[v].pos[2]]))
                }
                _ => None,
            };
            // A hostage: of a hostage team, and a hostage of the mission's rules when it has them (not a corpse it lays out)
            let hostage = |v: usize| !self.npcs[v].terrorist && self.rules.as_ref().is_none_or(|r| r.roles.get(v) == Some(&super::rules::Role::Hostage));
            // With `Sim::hostage_enemy` a SearchAndDestroy on a named hostage, begun while its team does not engage hostages,
            // licenses it to count a threat hostage an enemy. It is looked at once, as the step begins.
            if matches!(mind.route().get(mind.step), Some(Step::Hunt(_))) {
                let key = (mind.active, mind.step);
                if mind.hunt_begun != Some(key) {
                    mind.hunt_begun = Some(key);
                    if self.hostage_enemy && !mind.hunt_holds && hunted.is_some_and(|(v, _)| hostage(v)) && !mind.orders.engage_hostages.get() {
                        mind.hostage_licence = true;
                    }
                }
            } else {
                mind.hunt_begun = None;
            }
            // Whether the one it hunts is an enemy to fire on: a hostage whose file says it is a terrorist threat, while its
            // team engages hostages or it holds the licence
            let team_flag = mind.orders.engage_hostages.get();
            let is_enemy = |v: usize, licence: bool| hostage(v) && self.npcs[v].terrorist_threat && (team_flag || licence || self.npcs[v].fair_game);
            let enemy = hunted.is_some_and(|(v, _)| is_enemy(v, mind.hostage_licence));
            // A target the plan names is hunted and watched whatever it is. With `Sim::hostage_enemy` it is fired on only if
            // an enemy, the step itself firing nothing; before, only a hostage was fired on, and while the step was the one
            // being run engaging hostages was on for it, whatever the team's flag said
            let on_target = mind.extras && matches!(mind.route().get(mind.step), Some(Step::Target(_)));
            // With `Sim::hunt_holds` the one a SearchAndDestroy step hunts is watched whatever he is, as a target is
            let held_hunt = mind.hunt_holds && matches!(mind.route().get(mind.step), Some(Step::Hunt(_)));
            let fires_on_hunted = if self.hostage_enemy { enemy } else { mind.engage_hostages };
            let sighting = hunted.filter(|&(v, _)| self.npcs[v].in_play() && !self.npcs[v].health.is_dead()).filter(|_| (on_target || held_hunt || fires_on_hunted) && mind.spent.is_none() && mind.panic.is_none()).and_then(|(v, feet)| {
                let body = [feet[0], feet[1] + 0.65 * self.world.params().body_height(kneels(self.npcs[v].stance)), feet[2]];
                // Only a sighting in full counts, not a glimpse
                let seen = mind.could_see(eye, npc.yaw, body, factor) && self.sight_by(super::Shooter::Character(i), eye, &sight_rooms, body, &self.line_rooms(feet, None));
                let dist = super::dist3(eye, body);
                (seen && self.elite_balance.is_none_or(|b| mind.newly_seen(b, HOSTAGE_WHO + v, dist, mind.view().1 * factor, fighting, now, dt).0)).then_some((v, body, dist))
            });
            // With `Sim::hunt_holds` the licence is taken on each full sighting of the hunted hostage while the team's flag
            // is off, and from then on a threat hostage is an enemy to it
            let licensed = held_hunt && self.hostage_enemy && sighting.is_some_and(|(v, _, _)| hostage(v)) && !team_flag;
            let enemy = enemy || (licensed && hunted.is_some_and(|(v, _)| is_enemy(v, true)));
            if licensed {
                mind.hostage_licence = true;
            }
            let prey = sighting.filter(|&(v, _, _)| if self.hostage_enemy { enemy } else { !on_target || !self.npcs[v].terrorist });
            let watched = sighting.filter(|_| on_target || held_hunt);
            // A hostage picked as his enemy he engages at once, with no cover and no search first
            let stepped = prey.map(|p| HOSTAGE_WHO + p.0);
            let prey = prey.or(picked);
            // The gun's man, chosen apart: the one his plan's step has him fire on, else by the sighting list and the aim
            // cone. A change of him starts the aim, the spread and the reaction pause afresh
            let full: Vec<(usize, V3, f32)> = sees.iter().copied().chain(prisoners.iter().map(|&(v, at, d)| (HOSTAGE_WHO + v, at, d))).collect();
            if share {
                let on = stepped.or_else(|| gun_target(&full, &listed, mind.gun_on, eye, npc.yaw))
                    .filter(|_| mind.spent.is_none() && mind.panic.is_none());
                if mind.gun_on != on {
                    if self.spread_by_gait {
                        mind.let_go(now);
                    } else {
                        mind.aim = Aim::default();
                    }
                    (mind.aim_dir, mind.swing, mind.on_target_since, mind.gun_on) = (None, 0.0, now, on);
                }
            } else {
                mind.gun_on = None;
            }
            // Under `Sim::fight_on_the_move` what he does about the enemy in sight: walks at him, goes on with his way, or
            // stands
            let foe = seen.map(|s| self.players[s.0].player.pos).or_else(|| picked.map(|p| [self.npcs[p.0].pos[0], self.npcs[p.0].floor, self.npcs[p.0].pos[2]]));
            let way = if self.fight_on_the_move && brain && react {
                match foe {
                    Some(at) => Some(self.fight_way(i, &mut mind, at, picked.is_some())),
                    // A man his plan has him fire on he fires on where he stands
                    None if prey.is_some() => Some(super::fight::Way::Stand),
                    None => {
                        if std::mem::take(&mut mind.walks_in) {
                            mind.path.clear();
                        }
                        // His man gone, the fight's step goes on under it, to where it began
                        let lost = std::mem::take(&mut mind.engaged);
                        if let Some((at, since, way)) = mind.engaged_at.take().filter(|_| lost) {
                            mind.heard_steps.insert(0, HeardStep::EngageEnemy { at, since, looked: None, asked: false, way });
                        }
                        None
                    }
                }
            } else {
                None
            };
            let npc = &self.npcs[i];
            let moving = matches!(way, Some(super::fight::Way::At | super::fight::Way::Walk));
            let keeps_on = way == Some(super::fight::Way::Walk);
            if let Some(w) = way {
                let npc = &self.npcs[i];
                let feet = [npc.pos[0], npc.floor, npc.pos[2]];
                match (w, foe) {
                    (super::fight::Way::At, Some(at)) => {
                        // A walk cut short stays in its list and goes on after
                        mind.errand = None;
                        patrol_lost_way(&mut mind);
                        (mind.seek, mind.seek_until) = (None, None);
                        // The forward key of the last think, whatever had him press it: his way's too
                        let walking = mind.walks_in || (npc.walking && mind.stride == super::fight::Stride::Forward);
                        let go = super::fight::walks_at(super::dist3(feet, at), walking) && self.way_to_enemy(feet, at);
                        mind.walks_in = go;
                        if go {
                            // The team's first runs at Blitz unless he investigates; the others once a step has had them run
                            let run = if self.team_brain(i, &mind) { mind.roe.1 == original_ai::Pace::Blitz && mind.mode() != original_ai::Mode::Investigate } else { mind.ran };
                            mind.gait = if run { Gait::Run } else { Gait::Walk };
                            mind.path = vec![(at, None)];
                        } else {
                            mind.path.clear();
                        }
                    }
                    (super::fight::Way::Stand, _) if !mind.path.is_empty() => {
                        (mind.errand, mind.walks_in) = (None, false);
                        patrol_lost_way(&mut mind);
                        mind.path.clear();
                    }
                    _ => mind.walks_in = false,
                }
            }
            // With `Sim::hunt_holds` the hunted man in sight stops it whatever else it does: its way waits
            if held_hunt && watched.is_some() && prey.is_none() {
                mind.park_approach();
            }
            // Where it turns to, with no one to fire on
            let mut look: Option<V3> = None;
            if let Some((v, _, _)) = prey {
                if on_target || held_hunt {
                    // The approach waits while the target is in sight
                    mind.park_approach();
                } else if way.is_none() {
                    mind.path.clear();
                }
                if !share && mind.prey != Some(v) {
                    if self.spread_by_gait {
                        mind.let_go(now);
                    } else {
                        mind.aim = Aim::default();
                    }
                    mind.aim_dir = None;
                    mind.swing = 0.0;
                }
            }
            if brain && !share && mind.prey != prey.map(|p| p.0) {
                mind.on_target_since = now;
            }
            mind.prey = prey.map(|p| p.0);
            // How many of its team are left, to spread out in cover
            let team_size = if mind.covering {
                self.npcs.iter().filter(|o| !o.health.is_dead() && o.mind.as_ref().is_some_and(|m| m.team == mind.team)).count()
            } else {
                0
            };
            match seen {
                Some((slot, _, _)) => {
                    // It stops where it is to fight. Seeing them makes it and its team aware. With `Sim::hunt_holds` the
                    // hunt's way waits for after the fight.
                    if way.is_none() {
                        if held_hunt && mind.seek_until.is_none() {
                            mind.park_approach();
                        }
                        mind.path.clear();
                    }
                    let pos = self.players[slot].player.pos;
                    if share || past == Some(slot) {
                        // Its slot was taken above if it was seen in full: a glimpse refreshes none, nor does the tick past
                    } else if react {
                        // With the original's reaction, a slot knows the level's area it is in
                        let area = self.sht.as_ref().and_then(|s| original_ai::area_of(s, pos));
                        let (ty, level) = Sign::Seen.slot();
                        remember_slot_by(self.shared_targets, &mut mind.known, Sign::Seen, ty, level, Some(slot), pos, area, now);
                    } else {
                        mind.note(Sign::Seen, Some(slot), pos, now, self.original_hearing);
                    }
                    if !share && mind.target != Some(slot) {
                        // A new target: its spread opens afresh, and its aim starts again from
                        // where it faces
                        if self.spread_by_gait {
                            mind.let_go(now);
                        } else {
                            mind.aim = Aim::default();
                        }
                        mind.aim_dir = None;
                        mind.swing = 0.0;
                        mind.on_target_since = now;
                    }
                    mind.target = Some(slot);
                    if past != Some(slot) {
                        mind.last_seen = Some(self.players[slot].player.pos);
                        mind.seen_at = now;
                    }
                    // Seen again after it, he is a new man to the gun: the reaction wait starts anew
                    if again {
                        mind.on_target_since = now;
                    }
                    mind.aware(2, now);
                    spread.push((mind.team, 2));
                }
                None if lost_rule => {
                    // It keeps its aim target while it sights it, a glimpse included, inside its aim
                    // cone, and the target lives; it drops it the moment it does not, and its aim goes
                    // back to straight ahead. Its reaction pause starts afresh with the next one.
                    // Under the two choices the gun alone keeps a glimpsed man (above): one it never picked up is let go
                    let kept = !share && mind.target.is_some_and(|t| {
                        self.players.get(t).is_some_and(|p| p.active && p.respawn_at.is_none())
                            && sighted.iter().any(|&(k, at)| k == t && facing(npc.yaw, (at[0] - eye[0]).atan2(at[2] - eye[2]).to_degrees()))
                    });
                    if !kept && mind.target.is_some() {
                        (mind.target, mind.held_over) = (None, None);
                        if !share {
                            mind.aim_dir = None;
                            mind.swing = 0.0;
                            mind.on_target_since = now;
                        }
                    }
                }
                None => {
                    let gone = mind.target.is_some_and(|t| self.players.get(t).is_none_or(|p| !p.active || p.respawn_at.is_some()));
                    if gone || now - mind.seen_at > FORGET {
                        // Closing in on a threat, it goes to where it last saw them (`ROE Advance`)
                        if let (false, true, Some(at), Roe::Advance, Some(gait)) = (gone, mind.target.is_some(), mind.last_seen, mind.plan().roe, mind.goes_to_see()) {
                            mind.seek = Some((at, gait));
                            mind.asked = Some((at, now));
                        }
                        mind.target = None;
                        mind.aim_dir = None;
                        mind.swing = 0.0;
                    }
                }
            }
            mind.in_list = mind.target.filter(|&t| past != Some(t) && sighted.iter().any(|s| s.0 == t));
            let players = &self.players;
            let npcs = &self.npcs;
            mind.keep_memory(now, [npc.pos[0], npc.floor, npc.pos[2]], self.original_hearing, |p| match p.checked_sub(HOSTAGE_WHO) {
                Some(v) => npcs.get(v).is_none_or(|n| n.health.is_dead()),
                None => players.get(p).is_none_or(|p| !p.active || p.respawn_at.is_some()),
            });
            // The original's reaction to the threats it remembers and does not see: a startle, a
            // look, cover and a hold, a walk to see, as its team's mode has it
            if react {
                let feet = [npc.pos[0], npc.floor, npc.pos[2]];
                let ears = Ears { now, dt, eye, feet, rooms: &rooms, sight_rooms: &sight_rooms, fighting: seen.is_some() || prey.is_some(), threat_before, alert_before };
                self.react_to_threats(i, &mut mind, &ears, &mut searches, &mut spread, ev);
            }
            // Its patrol, as the original's: it goes on when there is nothing else to do
            if !stepping && !mind.patrol.is_empty() {
                let npc = &self.npcs[i];
                let feet = [npc.pos[0], npc.floor, npc.pos[2]];
                let heard = !react && mind.heard.is_some_and(|(_, t)| now - t < HEARD_SECONDS);
                let busy = (!keeps_on && (seen.is_some() || prey.is_some() || mind.target.is_some())) || mind.spent.is_some() || mind.doing.is_some()
                    || !mind.heard_steps.is_empty() || mind.seek_until.is_some() || heard;
                self.patrol_tick(i, &mut mind, feet, &rooms, now, busy, &mut searches, ev);
            }
            let npc = &self.npcs[i];
            // With `Sim::stock_ai_rest` the walk to a Defend or Cover post is given once: the men in its way are left to the
            // mover and the step aside, and where the walk ends, on the spot or given up, is where he holds the post
            let post_walk = self.stock_ai_rest && mind.posts_rule && mind.errand == Some(mind.step) && matches!(mind.route().get(mind.step), Some(Step::Cover { .. } | Step::Defend(_) | Step::Snipe { .. }));
            // A walk given up is remembered for its own step alone
            if mind.stays.is_some_and(|k| k != (mind.active, mind.step)) {
                mind.stays = None;
            }
            // How long it takes to get its weapon up, from what it was doing
            let frames = |m: &str| self.characters.as_ref().map_or(RAISE_SECONDS * 30.0, |c| c.frames(m));
            let (_, raise_seconds) = raise(self.npcs[i].stance, frames);
            // Someone else stands on the next point of its way
            let width = 2.0 * self.world.params().radius;
            let on = |feet: V3, at: V3| (feet[1] - at[1]).abs() < 100.0 && ((feet[0] - at[0]).powi(2) + (feet[2] - at[2]).powi(2)).sqrt() < width;
            let taken = !post_walk && mind.path.first().is_some_and(|&(next, _)| {
                self.npcs.iter().enumerate().any(|(k, o)| k != i && o.in_play() && !o.health.is_dead() && on([o.pos[0], o.floor, o.pos[2]], next))
                    || self.players.iter().any(|p| p.active && p.respawn_at.is_none() && on(p.player.pos, next))
            });
            // The others near enough to stand in its way
            let here = [npc.pos[0], npc.floor, npc.pos[2]];
            let others: Vec<V3> = self.npcs.iter().enumerate().filter(|(k, o)| *k != i && o.in_play() && !o.health.is_dead()).map(|(_, o)| [o.pos[0], o.floor, o.pos[2]])
                .chain(self.players.iter().filter(|p| p.active && p.respawn_at.is_none()).map(|p| p.player.pos))
                .filter(|o| (o[1] - here[1]).abs() < 100.0 && ((o[0] - here[0]).powi(2) + (o[2] - here[2]).powi(2)).sqrt() < 4.0 * width)
                .collect();
            // The steps of `Sim::plan_steps_more`: radio calls and their answers, an escort's approach, a breaching charge, giving up
            let hears = !react && mind.heard.is_some_and(|(_, t)| now - t < HEARD_SECONDS) && mind.spent.is_none() && mind.panic.is_none();
            if !stepping && mind.extras && mind.more.on && (mind.target.is_none() || keeps_on) && picked.is_none() && !hears && mind.heard_steps.is_empty() && !mind.fear_busy() && mind.patrol.is_empty() && mind.spent.is_none()
                && mind.step == hunt_step
            {
                let npc = &self.npcs[i];
                let feet = [npc.pos[0], npc.floor, npc.pos[2]];
                self.more_tick(i, &mut mind, feet, &rooms, &mut searches, &mut acts, ev);
            }
            // A follower goes after the man in front when nothing else has him
            if !stepping && mind.following.is_some() && (mind.target.is_none() || keeps_on) && picked.is_none() && !hears && mind.heard_steps.is_empty() && !mind.fear_busy() && mind.patrol.is_empty() && mind.spent.is_none()
                && mind.seek.is_none() && mind.seek_until.is_none() && (mind.path.is_empty() || mind.errand == Some(team::FOLLOWING))
            {
                self.follow_tick(i, &mut mind, file, &rooms, &mut searches);
            }
            // A cautious leader at his point waits for his men before he goes on
            let waits = !stepping && (self.leader_waits(i, &mut mind, file) || self.post_waits(&mind));
            if !stepping && mind.holds_post() && mind.target.is_none() && mind.heard_steps.is_empty() && !mind.fear_busy() && mind.patrol.is_empty() && mind.spent.is_none() {
                self.post_tick(i, &mut mind);
            }
            let post_yaw = self.post_yaw(&mind, [self.npcs[i].pos[0], self.npcs[i].floor, self.npcs[i].pos[2]]).filter(|_| mind.holds_post() && mind.heard_steps.is_empty());
            let rule = self.door_sounds;
            let mut npc = &mut self.npcs[i];
            if let Some(weapon) = draw {
                npc.weapon = Some(weapon);
                // The sidearm in its hands is set by the option, as every gun built is
                mind.fire = None;
            }
            npc.reload = mind.reload_until.map(|t| 1.0 - (t - now) / mind.reload_for.max(1e-3));
            npc.reload_shell = mind.shotgun && self.hands_busy && self.reload_rules && !self.modern_handling;
            // Its weapon up for someone it sees, or toward what it heard; by the original's reaction,
            // while it reacts (ours: when the original raises it then is not known)
            let listening = mind.heard.filter(|&(_, t)| !react && now - t < HEARD_SECONDS && mind.spent.is_none() && mind.panic.is_none());
            // A SearchAndDestroy step run as the original's aims at the one it hunts while it sees him (`Sim::hunt_holds`)
            let aiming = mind.target.is_some() || listening.is_some() || prey.is_some() || !mind.heard_steps.is_empty() || (held_hunt && watched.is_some());
            if aiming && !npc.aiming {
                npc.aim_since = now;
            }
            npc.aiming = aiming;
            let raised = now >= npc.aim_since + raise_seconds;
            // Under `Sim::fight_on_the_move` the raise is the arms' motion alone: a man who leans or slouches fires without it
            let raised = raised || self.fight_on_the_move && brain;
            // With nothing to fire, it runs from the fight, away from where the threat is, and
            // cowers where it gets to
            match mind.spent.filter(|_| mind.panic.is_none()) {
                Some(Spent::Out) if searches > 0 => {
                    searches -= 1;
                    let feet = [npc.pos[0], npc.floor, npc.pos[2]];
                    let threat = threat_at.unwrap_or(feet);
                    mind.path = self.nav.as_ref().and_then(|g| g.away(&self.world, feet, &rooms, threat, FLEE_REACH, &self.blocked_portals)).unwrap_or_default();
                    // Its run is not a walk to see a sound
                    mind.seek_until = None;
                    mind.gait = Gait::Run;
                    mind.spent = Some(if mind.path.is_empty() { Spent::Hiding } else { Spent::Running });
                    ev.push(super::Event::Log(format!("t={now:.2} character {i} runs, {} legs", mind.path.len())));
                }
                Some(Spent::Running) if mind.path.is_empty() => mind.spent = Some(Spent::Hiding),
                Some(Spent::Hiding) => npc.stance = Some(Stance::Cower),
                _ => {}
            }
            // A `TargetActor` step: no one by that name (or down) at the start ends it; the target in sight, it waits and turns
            // to them; out of sight, its approach goes on for `TARGET_APPROACH_SECONDS`, then it is made again for where the
            // target is if they have moved (or it has run out), as one path to their place. A SearchAndDestroy step with
            // `Sim::hunt_holds` goes the same way, its man looked for each tick and ended by his being gone, down or dead,
            // its way kept for `HUNT_LOST_SECONDS`.
            if !stepping && (mind.target.is_none() || keeps_on) && picked.is_none() && listening.is_none() && mind.heard_steps.is_empty() && !mind.fear_busy() && mind.patrol.is_empty() && mind.spent.is_none()
                && mind.step == hunt_step && ((mind.extras && matches!(mind.route().get(mind.step), Some(Step::Target(_)))) || held_hunt)
            {
                let seconds = if held_hunt { HUNT_LOST_SECONDS } else { TARGET_APPROACH_SECONDS };
                match (hunted, watched) {
                    (None, _) => mind.finish_step(),
                    (Some(_), Some((_, body, _))) => {
                        mind.park_approach();
                        look = Some(body);
                    }
                    (Some((_, at)), None) => {
                        if let Some(mut t) = mind.target_actor.take() {
                            if mind.path.is_empty() {
                                mind.path = std::mem::take(&mut t.aside);
                            }
                            // One path, to the target's place; with no search to spare this tick it waits for the next
                            // With `Sim::hunt_holds` a search that found no way is made again only after `ASK_AGAIN`
                            if t.advance_for(dt, !mind.path.is_empty(), at, seconds) && searches > 0 && (!held_hunt || now >= mind.pause_until) {
                                searches -= 1;
                                t.rebuilt(at);
                                mind.path.clear();
                                let feet = [npc.pos[0], npc.floor, npc.pos[2]];
                                let there = self.visibility.player_rooms(&self.level, at, None);
                                let floor = super::nav::Grid::floor(&self.world, at, &there);
                                let there = floor.map(|to| self.world.floor_rooms(to)).unwrap_or(there);
                                if let Some(path) = floor.and_then(|to| self.nav.as_ref()?.path(&self.world, feet, &rooms, to, &there, &self.blocked_portals)) {
                                    mind.path = path;
                                    // Its approach is not a walk to see a sound
                                    mind.seek_until = None;
                                    mind.gait = mind.plan_gait().0;
                                }
                                if held_hunt && mind.path.is_empty() {
                                    mind.pause_until = now + ASK_AGAIN;
                                }
                            }
                            mind.target_actor = Some(t);
                        }
                    }
                }
            }
            // With nothing else to do, it takes its plan's way, a step at a time
            // With nothing left to fire but a grenade he does not give up (`Sim::hostage_surrender`), and his plan's throw is
            // still his to make
            let armed_throw = self.hostage_surrender && mind.spent == Some(Spent::Holding) && mind.frags + mind.flashes > 0 && matches!(mind.route().get(mind.step), Some(Step::Throw { .. }));
            if !stepping && (mind.target.is_none() || keeps_on) && picked.is_none() && listening.is_none() && mind.heard_steps.is_empty() && !mind.fear_busy() && mind.patrol.is_empty() && mind.path.is_empty() && (mind.spent.is_none() || armed_throw) && mind.more.answers.is_empty() && now >= mind.pause_until && searches > 0 && !waits {
                if mind.errand.take() == Some(mind.step) {
                    let here = [npc.pos[0], npc.floor, npc.pos[2]];
                    let near = |at: V3| super::dist3(here, at) < POST_NEAR;
                    // Held up three times on the way to a post, it makes do where it stands
                    let held = |tries: u8| tries >= 3;
                    match mind.route().get(mind.step).cloned() {
                        // Patrolling zones, it stays a while in each room, and goes on to another
                        Some(Step::PatrolZones) => mind.pause_until = now + ZONE_PAUSE,
                        // A post is a walk that ends only there, however often it is cut short
                        Some(Step::Cover { at, .. } | Step::Defend(at) | Step::Snipe { at, .. }) if mind.posts_rule => {
                            mind.covering = post::placed(here, mind.post().map_or(at, |p| p.spot));
                        }
                        // At cover it stays; hunting, it looks again in a while
                        Some(Step::Cover { .. }) => mind.covering = true,
                        Some(Step::Hunt(_)) => mind.pause_until = now + HUNT_PAUSE,
                        // At a post to defend or snipe from it stays; a fight that stopped it on its
                        // way leaves it to look for the way again
                        Some(Step::Defend(at) | Step::Snipe { at, .. }) => {
                            mind.tries += 1;
                            mind.covering = near(at) || held(mind.tries);
                        }
                        // At the post a throw is from, or at the object it works, it does that
                        // Run as the original's, its walk to the post is a MoveTo that ends only there: a walk cut short
                        // (a fight, a startle) is walked again from where it stopped
                        Some(Step::Throw { from: Some(at), .. }) if lob => {
                            if near(at) {
                                mind.ready_step = Some(mind.step);
                            }
                        }
                        Some(Step::Throw { from: Some(at), .. }) => {
                            mind.tries += 1;
                            mind.ready_step = (near(at) || held(mind.tries)).then_some(mind.step);
                        }
                        Some(Step::Manipulate(name)) => {
                            mind.tries += 1;
                            let at = mind.orders.objects.get(&name.to_lowercase()).map(|o| o.at);
                            mind.ready_step = (at.is_none_or(near) || held(mind.tries)).then_some(mind.step);
                        }
                        _ => mind.step += 1,
                    }
                }
                let pick = super::next_rng(&mut self.rng);
                let place = if now >= mind.pause_until { mind.next_place_as(pick, original_patrols) } else { None };
                // Patrolling its zones as the original's do, it stays on that step for good
                if place == Some(Place::Patrol) {
                    mind.patrol.push(Patrol::Zones);
                }
                // A guard stands the seconds its step says, then goes on
                if let Some(Place::Guard(seconds)) = place {
                    mind.pause_until = now + seconds;
                    mind.step += 1;
                }
                // Who it hunts, as found for this step: else it looks next tick
                let hunted = hunted.filter(|_| mind.step == hunt_step);
                let to = place.and_then(|p| match p {
                    Place::At(at) => Some(at),
                    Place::Room(room) => self.visibility.center(room),
                    Place::Hunt => hunted.map(|(_, at)| at),
                    Place::Guard(_) | Place::Patrol => None,
                });
                // Who it hunts is dead: on to the next step
                if place == Some(Place::Hunt) && mind.step == hunt_step && hunted.is_none() {
                    mind.step += 1;
                }
                if let Some(to) = to {
                    searches -= 1;
                    let feet = [npc.pos[0], npc.floor, npc.pos[2]];
                    let there = self.visibility.player_rooms(&self.level, to, None);
                    let floor = super::nav::Grid::floor(&self.world, to, &there);
                    let there = floor.map(|to| self.world.floor_rooms(to)).unwrap_or(there);
                    match floor.and_then(|to| self.nav.as_ref()?.path(&self.world, feet, &rooms, to, &there, &self.blocked_portals)) {
                        Some(path) => {
                            mind.path = path;
                            mind.errand = Some(mind.step);
                            // Its plan's walk is not a walk to see a sound
                            mind.seek_until = None;
                            mind.gait = mind.plan_gait().0;
                        }
                        // No way there: on to the next step, or another room in a while. With no
                        // way to its cover it takes cover where it is.
                        None if matches!(place, Some(Place::Room(_) | Place::Hunt)) => mind.pause_until = now + ASK_AGAIN,
                        // A sniper keeps his spot and looks again
                        None if self.stock_ai_rest && mind.posts_rule && matches!(mind.route().get(mind.step), Some(Step::Snipe { .. })) => mind.pause_until = now + ASK_AGAIN,
                        None if matches!(mind.route().get(mind.step), Some(Step::Cover { .. } | Step::Defend(_) | Step::Snipe { .. })) => mind.hold_here(feet),
                        // With `Sim::grenade_location` no way to its post leaves it where it is, to look for one again in a while
                        None if lob && matches!(mind.route().get(mind.step), Some(Step::Throw { from: Some(_), .. })) => mind.pause_until = now + ASK_AGAIN,
                        // No way to its post or its object: it does the job where it stands
                        None if matches!(mind.route().get(mind.step), Some(Step::Throw { .. } | Step::Manipulate(_))) => mind.ready_step = Some(mind.step),
                        None => mind.step += 1,
                    }
                }
            }
            let shells = self.reload_rules && !self.modern_handling;
            let stretch = super::reload::stretch(self.load_pace.then(|| npc.load()), npc.health.wounds, false, npc.walking);
            mind.step_reload(now, stretch);
            if mind.reload_until.is_some_and(|t| now >= t) {
                if shells && mind.shotgun {
                    mind.load_shell();
                } else {
                    mind.ammo = mind.magazine;
                    mind.magazines -= 1;
                }
                (mind.reload_until, mind.hands) = (None, None);
            }
            // Under `Sim::reload_rules` a shotgun takes one shell at a time, and he asks for the next while it is below
            // full: with someone to fight only once it is empty
            let mut next_shell = false;
            if shells && mind.shotgun && mind.reload_until.is_none() && mind.ammo < mind.magazine && (mind.magazines > 0 || mind.loose > 0)
                && (mind.ammo == 0 || mind.target.is_none()) && mind.spent.is_none() && !held
            {
                let weapon = npc.weapon.and_then(|w| self.characters.as_ref()?.weapons.get(w)).map(|(_, w)| w);
                let motion = super::reload::seconds(weapon.map_or("shotgun", |w| w.reload_class.as_str()), kneels(npc.stance), mind.ammo == 0, true);
                mind.time_reload(motion, stretch, now, super::RELOAD_SECONDS);
                next_shell = true;
            }
            // A flinch stops it; under `Sim::fight_on_the_move` only one of a stunned or dazed man does
            if !matches!(npc.health.state, crate::combat::NpcState::Idle) && (!self.fight_on_the_move || mind.stun_level > 0) {
                // Only a stun or daze lets a held trigger go: flinching without one he keeps it down, with no
                // round owed for the while
                if self.held_auto && mind.stun_level == 0 {
                    if let Some(p) = mind.pulled.as_mut() {
                        p.last = now;
                        mind.next_shot = mind.next_shot.max(now);
                    }
                }
                npc.mind = Some(mind);
                continue;
            }
            // The original gives its walk to a sound up 10 seconds after the sound: the plan goes on
            // A walk that ended by itself has nothing left to give up
            if !stepping && self.terrorist_doors && mind.errand.is_none() && mind.spent.is_none() && mind.seek_until.is_some_and(|t| now >= t || mind.path.is_empty()) {
                mind.seek_until = None;
                if !mind.path.is_empty() {
                    mind.path.clear();
                    ev.push(super::Event::Log(format!("t={now:.2} character {i} gives up its walk to see")));
                }
            }
            // Without a target, walk its way to where it heard something, then turn toward it
            let mut at_door = false;
            if seen.is_some() && !moving {
                mind.lock_pick = None;
            }
            // A man stepping aside runs only that: the step of his plan waits
            if (seen.is_none() || moving) && !mind.path.is_empty() && !stepping {
                if self.terrorists_climb() && self.starts_to_climb(i, &mut mind, dt, ev) {
                    self.npcs[i].aiming = false;
                    self.npcs[i].mind = Some(mind);
                    continue;
                }
                npc = &mut self.npcs[i];
                let (next, doorway) = mind.path[0];
                let (dx, dz) = (next[0] - npc.pos[0], next[2] - npc.pos[2]);
                let left = (dx * dx + dz * dz).sqrt();
                let open_step = doorway.is_some();
                // A door on the way it opens, and waits for, as the original's OpenDoor step does
                // Every leaf of the doorway (a pair of leaves shares one), as a team opens a pair
                let mut leaves: Vec<usize> = doorway.map_or(Vec::new(), |p| (0..self.doors.len()).filter(|&k| self.doors[k].portal == Some(p as usize)).collect());
                // A leg the grid did not mark as a doorway can still cross a shut door that stands
                // inside a room's floor (a sound heard at a door): it opens that door too, rather
                // than walk into its leaf
                if leaves.is_empty() && self.terrorist_doors {
                    let feet = [npc.pos[0], npc.floor, npc.pos[2]];
                    // A part of the level that moves by itself is no door to open: it never stays open, and he stood there for good
                    let moves = |k: usize| self.open_leaves && self.doors[k].anim.is_some();
                    let blocking: Vec<usize> = (0..self.doors.len()).filter(|&k| !moves(k) && self.door_states[k].open < 1.0 && !self.world.door_path_clear(feet, next, k)).collect();
                    let doors = &self.doors;
                    leaves = blocking.iter().flat_map(|&b| (0..doors.len()).filter(move |&k| k == b || (doors[b].portal.is_some() && doors[k].portal == doors[b].portal))).collect();
                    leaves.sort_unstable();
                    leaves.dedup();
                }
                // An open leaf that leaves no way past he shuts first (`door_use::leaf_to_shut`)
                // (One he has had a hand in of late he walks on at: held up, he goes on without that point)
                let across = self.terrorist_doors.then(|| super::door_use::leaf_to_shut(&self.doors, &self.door_states, &self.world, [npc.pos[0], npc.floor, npc.pos[2]], next)).flatten()
                    .filter(|&k| self.door_states[k].open < 1.0 || super::door_use::may_shut(&self.leaf_hands, now, k, super::doornote::DoorBy::Npc(i)));
                // Those he waits at (`Sim::double_doors` lets him by an open leaf of a pair)
                let wanted = super::door_use::wanted(self.double_doors, &self.door_states, &self.world, leaves, [npc.pos[0], npc.floor, npc.pos[2]], next);
                let locked_leaf = if self.locked_doors {
                    wanted.iter().copied().find(|k| !(self.auto_doors && self.doors[*k].auto) && self.gadgets.locked.contains(k) && !self.gadgets.blown.contains(k))
                } else {
                    None
                };
                if held && wanted.iter().any(|&k| self.door_states[k].open < 1.0) {
                    mind.lock_pick = None;
                    at_door = true;
                } else if let Some(k) = across.filter(|_| !held) {
                    mind.lock_pick = None;
                    at_door = true;
                    npc.yaw = turn_toward(npc.yaw, dx.atan2(dz).to_degrees(), turn * dt);
                    shutting.push((i, k));
                } else if let Some(k) = locked_leaf {
                    at_door = true;
                    npc.yaw = turn_toward(npc.yaw, dx.atan2(dz).to_degrees(), turn * dt);
                    if open_step {
                        mind.tapped_door = None;
                        let mut left_s = match mind.lock_pick {
                            Some((door, rem)) if door == k => rem,
                            _ => {
                                if self.door_sounds {
                                    let at = self.doors[k].center(self.door_states[k].open);
                                    let sound = crate::door::LOCKED_SOUND.to_string();
                                    ev.push(super::Event::Sound { name: sound.clone(), at: Some(at), gain: 1.0, by: Some(super::SoundBy::Npc(i)) });
                                    if self.original_hearing {
                                        let (min, max) = self.ranges.get(&sound.to_ascii_lowercase()).copied().unwrap_or(hearing::DOOR_RANGE);
                                        self.heard.push(hearing::Heard { at, min, max, kinds: hearing::Kind::Door.bit(), side: hearing::Side::Terrorist, by: Some(i) });
                                    }
                                }
                                // Under the load rule after his gun is put away
                                let at = super::arms::Stance { crouched: kneels(npc.stance), terrorist: true };
                                let wait = if self.load_pace { super::arms::away_seconds(super::arms::Hand::Gun, at, self.motion_clock) } else { 0.0 };
                                wait + crate::door::pick_seconds(npc.electronics, false)
                            }
                        };
                        left_s -= dt;
                        if left_s <= 0.0 {
                            mind.lock_pick = None;
                            let mut group: Vec<usize> = if self.double_doors { super::door_use::linked(&self.doors, &self.door_states, k) } else { self.doors[k].portal.map_or(Vec::new(), |p| (0..self.doors.len()).filter(|&d| d != k && self.doors[d].portal == Some(p)).collect()) };
                            group.push(k);
                            for d in group {
                                if self.door_sounds {
                                    let at = self.doors[d].center(self.door_states[d].open);
                                    let sound = crate::door::UNLOCK_SOUND.to_string();
                                    ev.push(super::Event::Sound { name: sound.clone(), at: Some(at), gain: 1.0, by: Some(super::SoundBy::Npc(i)) });
                                    if self.original_hearing {
                                        let (min, max) = self.ranges.get(&sound.to_ascii_lowercase()).copied().unwrap_or(hearing::DOOR_RANGE);
                                        self.heard.push(hearing::Heard { at, min, max, kinds: hearing::Kind::Door.bit(), side: hearing::Side::Terrorist, by: Some(i) });
                                    }
                                }
                                self.gadgets.locked.retain(|x| *x != d);
                                self.door_notes.push(now, d, &self.door_states[d], super::doornote::DoorBy::Npc(i), "open");
                                if !self.gadgets.jammed.contains(&d) && !self.gadgets.blown.contains(&d) {
                                    // Under `double_doors` the pick opens each leaf with a press of its own
                                    let opening = if self.double_doors { super::door_use::leaves!(self).toggle(d) } else { self.door_states[d].head(true); Some(true) };
                                    if let Some(sound) = opening.and_then(|opening| super::door_sound_name(&self.doors, rule, self.auto_doors, d, opening)) {
                                        let at = self.doors[d].center(self.door_states[d].open);
                                        ev.push(super::Event::Sound { name: sound.clone(), at: Some(at), gain: 1.0, by: Some(super::SoundBy::Npc(i)) });
                                        if self.original_hearing {
                                            let (min, max) = self.ranges.get(&sound.to_ascii_lowercase()).copied().unwrap_or(hearing::DOOR_RANGE);
                                            self.heard.push(hearing::Heard { at, min, max, kinds: hearing::Kind::Door.bit(), side: hearing::Side::Terrorist, by: Some(i) });
                                        }
                                    }
                                    ev.push(super::Event::Log(format!("t={now:.2} character {i} unlocks and opens door {}", self.doors[d].name)));
                                }
                            }
                        } else {
                            mind.lock_pick = Some((k, left_s));
                        }
                    } else {
                        // Walking into a locked door without an OpenDoor step only taps use and never picks
                        mind.lock_pick = None;
                        if mind.tapped_door != Some(k) {
                            mind.tapped_door = Some(k);
                            if self.door_sounds {
                                let at = self.doors[k].center(self.door_states[k].open);
                                let sound = crate::door::LOCKED_SOUND.to_string();
                                ev.push(super::Event::Sound { name: sound.clone(), at: Some(at), gain: 1.0, by: Some(super::SoundBy::Npc(i)) });
                                if self.original_hearing {
                                    let (min, max) = self.ranges.get(&sound.to_ascii_lowercase()).copied().unwrap_or(hearing::DOOR_RANGE);
                                    self.heard.push(hearing::Heard { at, min, max, kinds: hearing::Kind::Door.bit(), side: hearing::Side::Terrorist, by: Some(i) });
                                }
                            }
                        }
                    }
                } else if wanted.iter().any(|&k| {
                    let auto = self.auto_doors && self.doors[k].auto;
                    self.door_states[k].open < 1.0
                        && !(self.locked_doors && self.gadgets.jammed.contains(&k))
                        && (!auto || self.door_states[k].opening)
                }) {
                    mind.lock_pick = None;
                    mind.tapped_door = None;
                    at_door = true;
                    // A leaf he holds up himself he walks back off, once every man has had his turn
                    if self.double_doors {
                        backing.push((i, wanted.clone()));
                    }
                    for &k in &wanted {
                        if (self.locked_doors && self.gadgets.jammed.contains(&k)) || (self.auto_doors && self.doors[k].auto) {
                            continue;
                        }
                        if self.operating_door {
                            opening_hands.push((i, k));
                            continue;
                        }
                        let turned = if self.door_states[k].wants_opening() { super::door_use::leaves!(self).ai_open(k, Some(super::doornote::DoorBy::Npc(i))) } else { Vec::new() };
                        for (k, opening) in turned {
                            let sound = super::door_sound_name(&self.doors, rule, self.auto_doors, k, opening);
                            let d = &self.doors[k];
                            if let Some(sound) = sound {
                                let at = d.center(self.door_states[k].open);
                                ev.push(super::Event::Sound { name: sound.clone(), at: Some(at), gain: 1.0, by: Some(super::SoundBy::Npc(i)) });
                                // By the original's hearing: a door's noise, the terrorist's (see `Sim::emit_door`)
                                if self.original_hearing {
                                    let (min, max) = self.ranges.get(&sound.to_ascii_lowercase()).copied().unwrap_or(hearing::DOOR_RANGE);
                                    self.heard.push(hearing::Heard { at, min, max, kinds: hearing::Kind::Door.bit(), side: hearing::Side::Terrorist, by: Some(i) });
                                }
                            }
                            ev.push(super::Event::Log(format!("t={now:.2} character {i} {} door {}", if opening { "opens" } else { "shuts" }, d.name)));
                        }
                    }
                    npc.yaw = turn_toward(npc.yaw, dx.atan2(dz).to_degrees(), turn * dt);
                } else if let Some(more) = super::vehicle::walk_round(&self.world.blockers, self.sht.as_ref(), &mut mind.path, npc.touched_vehicle.take(), [npc.pos[0], npc.floor, npc.pos[2]]) {
                    // A plan point inside the vehicle is given up
                    if !more && mind.errand.take() == Some(mind.step) {
                        mind.finish_step();
                    }
                } else if left < ARRIVE || (taken && left < width + ARRIVE) {
                    mind.lock_pick = None;
                    mind.tapped_door = None;
                    mind.path.remove(0);
                } else {
                    let way_yaw = dx.atan2(dz).to_degrees();
                    // Walking on with a man in his aim cone he faces by the bands between his way and the man, but at
                    // Advance Blitz
                    let blitzing = mind.mode() == original_ai::Mode::Advance && mind.roe.1 == original_ai::Pace::Blitz;
                    let aimed_at = threat_at.filter(|_| keeps_on && !blitzing)
                        .map(|to| (to[0] - npc.pos[0]).atan2(to[2] - npc.pos[2]).to_degrees())
                        .filter(|&to| facing(npc.yaw, to));
                    let (want, stride) = aimed_at.map_or((way_yaw, Default::default()), |to| super::fight::walk_facing(way_yaw, to));
                    mind.face_stride(stride, want, way_yaw);
                    npc.yaw = turn_toward(npc.yaw, want, turn * dt);
                    let speed = mind.walk_speed(npc, if self.terrorist_pace { self.pace } else { None }, self.leg_pace.filter(|_| self.terrorist_pace && self.terrorist_legs), self.motion_clock);
                    let speed = npc.pace.walk(speed, mind.gait == Gait::Run && !npc.wading);
                    let step = (speed * dt).min(left);
                    let (x, z) = (npc.pos[0] + dx / left * step, npc.pos[2] + dz / left * step);
                    // Walked as a player walks, its body kept out of the walls and the doors' leaves
                    // against the walls of the rooms it stands in, whatever rooms the operatives are in (`Sim::body_rooms`)
                    let d = [x - npc.pos[0], z - npc.pos[2]];
                    let (to, own_floor) = if self.body_rooms {
                        let (to, floor) = super::Sim::walk_in_own_rooms(&mut self.world, &mut self.applied_rooms, &self.visibility, &self.level, self.sht.as_ref(), self.culling, self.area_floors, self.link_floor, npc, d, dt);
                        (to, Some(floor))
                    } else {
                        {
                            let (to, touched) = super::characters::walk_body(&self.world, npc, d, dt);
                            npc.touched_vehicle = touched;
                            (to, None)
                        }
                    };
                    let (x, z) = (to[0], to[2]);
                    // Not into someone else: closer than a body's width, and nearer than it was
                    let gap = |o: &V3, x: f32, z: f32| ((o[0] - x).powi(2) + (o[2] - z).powi(2)).sqrt();
                    // Held up: the step got it no nearer the point it walks to (a wall slid it aside or back)
                    let stuck = (next[0] - x).hypot(next[2] - z) > left - 0.25 * step;
                    let crowded = !post_walk && others.iter().any(|o| gap(o, x, z) < width && gap(o, x, z) < gap(o, npc.pos[0], npc.pos[2]));
                    if crowded || stuck {
                        // At the end of its way, or held up a while, it goes on without that point
                        let since = *mind.blocked_since.get_or_insert(now);
                        // (the post's walk is given up only as a stuck man's is)
                        let held_up = if post_walk { crate::sim::people::STUCK_NEAR.1 } else { BLOCKED_SECONDS };
                        if (mind.path.len() == 1 && !post_walk) || now - since > held_up {
                            mind.path.remove(0);
                            mind.blocked_since = None;
                        }
                    } else {
                        mind.blocked_since = None;
                    }
                    // Into someone else it does not step; along a wall it slides
                    if !crowded {
                        let from = [npc.pos[0], npc.floor, npc.pos[2]];
                        npc.pos[0] = x;
                        npc.pos[2] = z;
                        let floor = own_floor.unwrap_or_else(|| self.world.ground_at(npc.pos[0], npc.pos[2], npc.floor + STEP)).unwrap_or(npc.floor);
                        npc.pos[1] += floor - npc.floor;
                        npc.floor = floor;
                        if self.body_rooms {
                            super::Sim::advance_body(&self.visibility, &self.level, self.sht.as_ref(), &mut npc.walk_rooms, from, [x, floor, z]);
                        }
                    }
                    // On its feet to walk
                    npc.stance = Some(Stance::Stand);
                }
                // (a sniper walks again, as often as it takes)
                if post_walk && mind.path.is_empty() && !matches!(mind.route().get(mind.step), Some(Step::Snipe { .. })) {
                    mind.errand = None;
                    mind.stays = Some((mind.active, mind.step));
                    mind.hold_here([npc.pos[0], npc.floor, npc.pos[2]]);
                }
            } else if let (None, Some(run)) = (seen, mind.running().filter(|r| r.there.is_some())) {
                // At the end of its run (or with nowhere to run), it crouches if the point says
                // so, and turns the way it faces there
                npc.stance = Some(if run.crouch { Stance::Kneel } else { Stance::Stand });
                if let Some((_, Some(face))) = run.there {
                    npc.yaw = turn_toward(npc.yaw, face, turn * dt);
                }
            } else if let (None, Some((at, _))) = (seen, listening) {
                if ((at[0] - eye[0]).powi(2) + (at[2] - eye[2]).powi(2)).sqrt() > 60.0 {
                    let want = (at[0] - eye[0]).atan2(at[2] - eye[2]).to_degrees();
                    npc.yaw = turn_toward(npc.yaw, want, turn * dt);
                }
            } else if let (None, Some(want)) = (seen, post_yaw) {
                // At the post handed to him, he faces his way
                npc.yaw = turn_toward(npc.yaw, want, turn * dt);
            } else if let (None, Some(Step::Cover { watch, at })) = (seen, mind.route().get(mind.step).filter(|_| mind.covering && !mind.posts_rule && mind.heard_steps.is_empty())) {
                // In cover, it faces what it watches
                npc.yaw = turn_toward(npc.yaw, cover_yaw(*watch, *at, mind.member, team_size), turn * dt);
            } else if let (None, Some(Step::Snipe { watch, at })) = (seen, mind.route().get(mind.step).filter(|_| mind.covering && !mind.posts_rule && mind.heard_steps.is_empty())) {
                // At its post a sniper faces the place it watches
                npc.yaw = turn_toward(npc.yaw, (watch[0] - at[0]).atan2(watch[2] - at[2]).to_degrees(), turn * dt);
            }
            npc.walking = stepping || ((seen.is_none() || moving) && !mind.path.is_empty() && !at_door);
            // On water he walks what he would run
            let gait = if npc.wading && mind.gait == Gait::Run { Gait::Walk } else { mind.gait };
            npc.gait = gait;
            // With `Sim::yield_legs` a man stepping aside keeps the backward legs of his step
            let backing = (stepping && self.yield_legs).then_some(npc.legs);
            npc.legs = if !self.terrorist_pace || self.pace.is_none() {
                None
            } else if self.terrorist_legs && self.leg_pace.is_some_and(|t| t.speed(mind.table_legs(gait, npc.health.leg_wounds > 0)).is_some()) {
                (npc.has_terrorist_motions() && !stepping).then(|| mind.table_legs(gait, npc.health.leg_wounds > 0))
            } else {
                mind.legs_at(gait, npc.is_paced() && !stepping)
            };
            npc.legs = backing.unwrap_or(npc.legs);
            // What its step has it do at its post: throw a grenade, work an object, use its radio
            if !stepping && (mind.spent.is_none() || armed_throw) && mind.heard_steps.is_empty() && !mind.fear_busy() && mind.patrol.is_empty() && mind.path.is_empty() && mind.errand.is_none() && mind.more.answers.is_empty() {
                let hand = [npc.pos[0], npc.floor + stand_eye - 15.0, npc.pos[2]];
                let key = (mind.active, mind.step);
                let bearing = |to: V3| (to[0] - npc.pos[0]).atan2(to[2] - npc.pos[2]).to_degrees();
                match (mind.route().get(mind.step).cloned(), mind.doing) {
                    // A GrenadeLocation run as the original's (`Sim::grenade_location`), each tick at its post: the grenade
                    // taken by name (none ends the step), the aim at the target raised by its distance, fire held until the
                    // power is up with the aim on, and the step over once the throw's motion has played out
                    (Some(Step::Throw { grenade, target, from: Some(_) }), doing) if lob && mind.ready_step == Some(mind.step) => {
                        let have = if grenade == Grenade::Flashbang { mind.flashes } else { mind.frags };
                        let mut l = match doing {
                            Some(Doing::Lob(l)) => l,
                            _ => Lob::default(),
                        };
                        if (seen.is_some() || prey.is_some()) && !armed_throw {
                            // A fight comes first: the step waits under it, its throw where it was, and goes on after it
                        } else if l.released && l.power.is_none() && (l.let_go.is_none() || l.launched) {
                            // Let go, the grenade gone and the throw's motion over
                            mind.finish_step();
                        } else if !l.released && (have == 0 || (doing.is_none() && mind.orders.claimed.borrow().contains(&key))) {
                            // It carries none, or another of its team throws this one
                            ev.push(super::Event::Log(format!("t={now:.2} character {i} leaves the {grenade:?} to its team: {}", if have == 0 { "it has none" } else { "another throws it" })));
                            mind.finish_step();
                        } else {
                            if doing.is_none() {
                                mind.orders.claimed.borrow_mut().insert(key);
                                ev.push(super::Event::Log(format!("t={now:.2} character {i} takes a {grenade:?} for ({:.0}, {:.0}, {:.0})", target[0], target[1], target[2])));
                            }
                            let feet = [npc.pos[0], npc.floor, npc.pos[2]];
                            let eye = [npc.pos[0], npc.floor + eyes.eye_of(kneels(npc.stance), npc.eye_drop), npc.pos[2]];
                            let (yaw, pitch, ready) = lob_turn(npc.yaw, l.pitch, eye, lob_point(feet, target), original_ai::TURN_CAP * dt);
                            (npc.yaw, l.pitch) = (yaw, pitch);
                            // A stun puts the arm down: what was drawn back is not let go, and it starts over after
                            if held && !l.launched {
                                l = Lob { pitch: l.pitch, ..Lob::default() };
                            }
                            let fire = if l.released || held {
                                false
                            } else {
                                let (fire, started, released) = lob_fire(l.held, l.power.unwrap_or(0.0), ready, l.started);
                                (l.started, l.released) = (started, released);
                                fire
                            };
                            // The throw itself, as the player's: pressed, it starts at no power; held, the power grows;
                            // let go, the swing plays and the grenade leaves the hand part of the way in
                            match (fire, l.power, l.let_go) {
                                (true, None, _) => l.power = Some(0.0),
                                (true, Some(p), None) => l.power = Some((p + crate::grenade::POWER_RATE * dt).min(1.0)),
                                (false, Some(_), None) => l.let_go = Some(now),
                                _ => {}
                            }
                            if let (Some(power), Some(start)) = (l.power, l.let_go) {
                                let stretch = super::reload::stretch(self.load_pace.then(|| npc.load()), npc.health.wounds, false, npc.walking);
                                let mut swing = l.swing.unwrap_or_else(|| {
                                    if !self.throw_motion {
                                        return super::Throw::new(start, power);
                                    }
                                    let motion = super::throwing::motion_of(power, kneels(npc.stance), None, npc.has_terrorist_motions());
                                    super::Throw::by_motion(start, power, motion, stretch)
                                });
                                swing.retime(now, stretch);
                                l.swing = Some(swing);
                                let progress = swing.share(now);
                                if !l.launched && progress >= swing.release() {
                                    l.launched = true;
                                    let (yaw, pitch) = (npc.yaw.to_radians(), l.pitch.to_radians());
                                    let dir = [yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos()];
                                    let def = (grenade == Grenade::Flashbang).then(|| Rc::new(crate::equipment::GrenadeDef::flashbang()));
                                    let fuse = if self.blast_rules { crate::grenade::original_fuse_of(def.as_deref()) } else { crate::grenade::fuse_of(def.as_deref()) };
                                    let by = super::Occupant { slot: usize::MAX, joined: 0 };
                                    let thrown = if self.blast_rules {
                                        let dir = super::terrorist_spread(&mut self.rng, dir, mind.grenades, kneels(npc.stance), npc.health.wounds > 0, mind.stunned_for(now).is_some());
                                        crate::grenade::Grenade::by_hand(eye, dir, power, kneels(npc.stance))
                                    } else {
                                        crate::grenade::Grenade::thrown(eye, dir, power, [0.0; 3])
                                    };
                                    throws.push((i, def.as_deref().map_or("FragGrenade", |d| d.class_name()).to_string(), eye));
                                    self.thrown.push(super::Thrown { grenade: thrown.with_fuse(fuse), owner: 0, by, side: None, def, room: None, flying: Default::default() });
                                    if grenade == Grenade::Flashbang { mind.flashes -= 1 } else { mind.frags -= 1 }
                                    self.tally.grenades += 1;
                                    ev.push(super::Event::Log(format!("t={now:.2} character {i} throws a {grenade:?} at ({:.0}, {:.0}, {:.0}) at {:.0}% power from ({:.0}, {:.0}, {:.0}), aimed {:.0} up",
                                        target[0], target[1], target[2], power * 100.0, eye[0], eye[1], eye[2], l.pitch)));
                                }
                                if progress >= 1.0 {
                                    (l.power, l.swing) = (None, None);
                                }
                            }
                            l.held = fire;
                            mind.doing = Some(Doing::Lob(l));
                        }
                    }
                    (Some(Step::Throw { grenade, target, from }), doing) if from.is_none() || mind.ready_step == Some(mind.step) => {
                        let have = if grenade == Grenade::Flashbang { mind.flashes } else { mind.frags };
                        match doing {
                            None if held => {}
                            None if have == 0 || mind.orders.claimed.borrow().contains(&key) => {
                                // It carries none, or another of its team throws this one
                                ev.push(super::Event::Log(format!("t={now:.2} character {i} leaves the {grenade:?} to its team: {}", if have == 0 { "it has none" } else { "another throws it" })));
                                mind.finish_step();
                            }
                            None => {
                                // At its post it throws when a player is in the target's area (the plans
                                // aim at where the defenders are) or it knows of an enemy there, or it is
                                // alert, else after a wait
                                let since = *mind.wait_since.get_or_insert(now);
                                let enemy = mind.known.iter().any(|k| super::dist3(k.at, target) < THROW_AREA)
                                    || self.players.iter().any(|p| p.active && p.controlled && p.respawn_at.is_none() && super::dist3(p.player.pos, target) < THROW_AREA);
                                if enemy || mind.awareness >= 2 || now - since >= THROW_WAIT {
                                    mind.orders.claimed.borrow_mut().insert(key);
                                    mind.doing = Some(Doing::Throw { release: now + THROW_WINDUP });
                                    ev.push(super::Event::Log(format!("t={now:.2} character {i} winds up a {grenade:?} for ({:.0}, {:.0}, {:.0})", target[0], target[1], target[2])));
                                }
                            }
                            Some(Doing::Throw { release }) => {
                                npc.yaw = turn_toward(npc.yaw, bearing(target), turn * dt);
                                if now >= release && !held {
                                    let def = (grenade == Grenade::Flashbang).then(|| Rc::new(crate::equipment::GrenadeDef::flashbang()));
                                    let fuse = if self.blast_rules { crate::grenade::original_fuse_of(def.as_deref()) } else { crate::grenade::fuse_of(def.as_deref()) };
                                    // By the original's rules the hand throws from the eye, less from a kneel
                                    let low = self.blast_rules && kneels(npc.stance);
                                    let solved = if self.blast_rules {
                                        super::lob::solve_original(&self.world, [hand[0], npc.floor + if low { eyes.crouch_eye_height } else { stand_eye }, hand[2]], target, fuse, low)
                                    } else {
                                        super::lob::solve(&self.world, hand, target, fuse)
                                    };
                                    match solved.filter(|l| l.miss < THROW_MISS) {
                                        Some(l) => {
                                            let by = super::Occupant { slot: usize::MAX, joined: 0 };
                                            let thrown = if self.blast_rules {
                                                let dir = super::terrorist_spread(&mut self.rng, l.dir, mind.grenades, low, npc.health.wounds > 0, mind.stunned_for(now).is_some());
                                                crate::grenade::Grenade::by_hand(l.from, dir, l.charge, low)
                                            } else {
                                                crate::grenade::Grenade::thrown(l.from, l.dir, l.charge, [0.0; 3])
                                            };
                                            throws.push((i, def.as_deref().map_or("FragGrenade", |d| d.class_name()).to_string(), eye));
                                            self.thrown.push(super::Thrown { grenade: thrown.with_fuse(fuse), owner: 0, by, side: None, def, room: None, flying: Default::default() });
                                            if grenade == Grenade::Flashbang { mind.flashes -= 1 } else { mind.frags -= 1 }
                                            self.tally.grenades += 1;
                                            ev.push(super::Event::Log(format!("t={now:.2} character {i} throws a {grenade:?} at ({:.0}, {:.0}, {:.0}) at {:.0}% power, to go off {:.0} from it, from ({:.0}, {:.0}, {:.0}) standing at ({:.0}, {:.0}, {:.0}), aimed {:.0} up",
                                                target[0], target[1], target[2], l.charge * 100.0, l.miss, l.from[0], l.from[1], l.from[2], npc.pos[0], npc.floor, npc.pos[2], l.dir[1].asin().to_degrees())));
                                        }
                                        None => ev.push(super::Event::Log(format!("t={now:.2} character {i} cannot get a {grenade:?} to ({:.0}, {:.0}, {:.0})", target[0], target[1], target[2]))),
                                    }
                                    mind.finish_step();
                                }
                            }
                            _ => {}
                        }
                    }
                    (Some(Step::Manipulate(name)), _) if self.gadgets.all_gone(&name) || (self.object_links && self.gadgets.nothing_to_work(&name)) => {
                        mind.doing = None;
                        mind.finish_step();
                    }
                    (Some(Step::Manipulate(name)), doing) => {
                        let object = mind.orders.objects.get(&name.to_lowercase()).cloned();
                        if object.is_none() || mind.ready_step == Some(mind.step) {
                            if let Some(o) = &object {
                                npc.yaw = turn_toward(npc.yaw, bearing(o.at), turn * dt);
                            }
                            match doing {
                                // He leaves off, and starts the work again after
                                _ if held => mind.doing = None,
                                None => {
                                    // With `Sim::object_links` his time is his own, as an operative's
                                    let own = self.gadgets.objects.iter().filter(|_| self.object_links).find(|o| o.name.eq_ignore_ascii_case(&name) && o.workable())
                                        .map(|o| o.work_seconds(npc.demolitions, npc.electronics, npc.demolitions_kit, npc.electronics_kit));
                                    let seconds = own.unwrap_or_else(|| object.as_ref().map_or(4.0, |o| o.seconds));
                                    mind.doing = Some(Doing::Work { until: now + seconds });
                                    ev.push(super::Event::Log(format!("t={now:.2} character {i} works \"{name}\" for {seconds:.0}s")));
                                    // Work that takes no time is done at once
                                    if own.is_some_and(|s| s <= 0.0) {
                                        self.tally.objects.push((name.clone(), i, now));
                                        mind.doing = None;
                                        mind.finish_step();
                                    }
                                }
                                Some(Doing::Work { until }) if now >= until => {
                                    self.tally.objects.push((name.clone(), i, now));
                                    ev.push(super::Event::Log(format!("t={now:.2} character {i} has worked \"{name}\"")));
                                    mind.finish_step();
                                }
                                _ => {}
                            }
                        }
                    }
                    // The steps of `Sim::plan_steps`: a line said, the team's end, an animation played to its end
                    (Some(Step::Say(cue)), _) if mind.extras => {
                        if let Some(cue) = cue {
                            acts.push(PlanAct::Say(i, cue));
                        }
                        mind.finish_step();
                    }
                    (Some(Step::KillTeam(wound)), _) if mind.extras => {
                        acts.push(PlanAct::Kill(mind.team, wound));
                        mind.finish_step();
                    }
                    (Some(Step::Animate(Some(id))), None) if mind.extras => acts.push(PlanAct::Animate(i, id)),
                    (Some(Step::Animate(None)), None) if mind.extras => mind.finish_step(),
                    (Some(Step::Animate(_)), Some(Doing::Animate { until })) if mind.extras => {
                        if now >= until {
                            mind.finish_step();
                        }
                    }
                    (Some(Step::UseRadio), doing) => match doing {
                        None if mind.radio => {
                            mind.doing = Some(Doing::Radio { until: now + RADIO_SECONDS });
                            ev.push(super::Event::Log(format!("t={now:.2} character {i} calls on its radio")));
                        }
                        None => mind.finish_step(),
                        Some(Doing::Radio { until }) if now >= until => {
                            if !self.tally.alarm {
                                self.tally.alarm = true;
                                alarm = true;
                                ev.push(super::Event::Log(format!("t={now:.2} character {i}'s call sets off the alarm")));
                            }
                            mind.finish_step();
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
            // Turn toward the target, swing the aim onto them, and fire when the spread lets it
            let mut fire = None;
            // With `Sim::closed_head_aim` the part of a player it aims at goes by its spread as this tick leaves it, once a new
            // target or a change of stance has opened it, and the fire gate measures the spread across at that part
            let head_ok = mind.head_ok_now(kneel);
            let part_of = |s: (usize, V3, f32)| match parts.iter().find(|p| p.0 == s.0) {
                Some(&(_, head, body, head_shows, body_shows)) => {
                    let (to, may) = closed_aim_point(head, body, head_shows, body_shows, head_ok, self.aim_at_seen_part);
                    // (under the rule the gate does not ask whether the shot's line is clear)
                    (to, super::dist3(eye, to), may || self.fight_on_the_move && brain)
                }
                None => (s.1, s.2, true),
            };
            let aimed = prey.map(|p| (p.1, p.2, true)).or(seen.map(part_of));
            // Under the two choices he turns to the one he fights, and his aim and trigger are on the gun's man, seen in
            // full or, once on him, only glimpsed
            let gun = if share {
                mind.gun_on.and_then(|g| match prey.filter(|p| g == HOSTAGE_WHO + p.0) {
                    Some(p) => Some((p.1, p.2, true)),
                    None => full.iter().find(|s| s.0 == g).map(|&s| part_of(s))
                        .or_else(|| listed.iter().find(|l| l.0 == g).map(|&(_, at)| (at, super::dist3(eye, at), true))),
                })
            } else {
                aimed
            };
            // With `Sim::elite_balance`: since when the gun's man is a new target, and the extra reaction. A row with neither
            // lever leaves the old pause as it is
            let row = self.elite_balance.filter(|b| b.reaction > 0.0 || b.spread > 1.0);
            let extra = row.map_or(0.0, |b| b.reaction);
            let (since, floor) = match row {
                Some(_) => mind.taken(mind.gun_on.or(mind.prey.map(|v| HOSTAGE_WHO + v)).or(mind.target), now, dt, self.spread_by_gait),
                None => (mind.on_target_since, 0.0),
            };
            let wounded = npc.health.hp < crate::combat::Health::new().hp;
            let pace = match (npc.walking, npc.gait) {
                (false, _) => Pace::Stopped,
                (true, Gait::Creep) => Pace::Shuffle,
                (true, Gait::Walk) => Pace::Walk,
                (true, Gait::Run) => Pace::Run,
            };
            // Stepping sideways or backward as he walks (`Sim::fight_on_the_move`), his spread goes by that
            let pace = match (keeps_on && npc.walking, mind.stride, pace) {
                (true, super::fight::Stride::Side, Pace::Walk) => Pace::Shuffle,
                (true, super::fight::Stride::Side, Pace::Run) | (true, super::fight::Stride::Back, Pace::Run) => Pace::WalkFast,
                (_, _, pace) => pace,
            };
            // The way his gun is set, which a trigger held down (`Sim::held_auto`) was pulled with
            let set_to = mind.fire.or_else(|| npc.weapon.and_then(|w| self.characters.as_ref()?.weapons.get(w)).map(|(_, w)| w.modes.fastest())).unwrap_or(crate::weapon::Mode::Auto);
            if let Some(p) = mind.pulled.filter(|p| !p.down_till(now, dt) || p.mode != set_to) {
                mind.pulled = None;
                mind.next_pull = now.min(p.last + dt) + original_ai::pull_wait(mind.skill * 100.0);
            }
            mind.aim_point = None;
            // Walking on, his body faces as his walk has it
            if let Some((to, _, _)) = aimed.or(gun).filter(|_| !(keeps_on && npc.walking)) {
                let want = (to[0] - eye[0]).atan2(to[2] - eye[2]).to_degrees();
                npc.yaw = turn_toward(npc.yaw, want, turn * dt);
            } else if let Some(to) = look.filter(|_| !(keeps_on && npc.walking)) {
                // The target of its plan in sight and not to be fired on: it turns to them
                npc.yaw = turn_toward(npc.yaw, (to[0] - eye[0]).atan2(to[2] - eye[2]).to_degrees(), turn * dt);
            }
            // A change of his way of moving or of stance starts the spread afresh under a held trigger too, and with it the
            // time it has to close
            if self.fight_on_the_move && self.spread_by_gait && mind.aim.started && (pace != mind.aim.pace || kneel != mind.aim.crouched) {
                if let Some(p) = mind.pulled.as_mut() {
                    (p.term, p.restarted) = (1.0, true);
                }
            }
            if let Some((to, dist, may_fire)) = gun {
                (mind.aim_point, mind.aim_dist) = (Some(to), dist);
                let facing = [npc.yaw.to_radians().sin(), 0.0, npc.yaw.to_radians().cos()];
                let d = super::dist3(eye, to).max(1e-3);
                let (want, beyond) = held_aim([0, 1, 2].map(|k| (to[k] - eye[k]) / d), most_pitch);
                let on_target = mind.swing_aim(facing, want, dt) && !beyond;
                let ready = !held && raised && mind.ammo > 0 && mind.reload_until.is_none() && mind.fire != Some(crate::weapon::Mode::Safety);
                // A trigger held down (`Sim::held_auto`): in full auto it stays down until the spread across at him is too
                // wide, a burst goes on to its third round, and a new pull waits. A spread started afresh holds nothing, nor
                // does a man still inside the difficulty's extra reaction.
                let held_on = mind.pulled.filter(|_| mind.aim.started && (extra == 0.0 || now - since >= extra));
                // A held trigger is asked anew as any other: in full auto the reaction pause too, which a man seen again
                // starts afresh
                let waited = !self.fight_on_the_move || if brain { mind.reacted(now - since - extra) } else { extra == 0.0 || now - since >= extra };
                let gate = may_fire && match held_on.map(|p| p.mode) {
                    Some(crate::weapon::Mode::Auto) => waited && {
                        let across = mind.angle_after(self.spread_by_gait, pace, kneel, wounded, npc.yaw, dt) * dist;
                        let own = original_ai::fire_tolerance(mind.self_control * 100.0).0;
                        across <= original_ai::FIRE_DISTANCE_ERROR && (mind.pulled.is_none_or(|p| !p.restarted) || across <= own)
                    },
                    Some(crate::weapon::Mode::Burst) => true,
                    // With `Sim::elite_balance` the difficulty's extra reaction comes after the pause and its cap; a server's
                    // older gate has no pause, and the extra reaction is its whole wait
                    _ => (!self.held_auto || now >= mind.next_pull) && if brain {
                        mind.would_fire_original(dist, now - since - extra)
                    } else {
                        mind.would_fire(dist) && (extra == 0.0 || now - since >= extra)
                    },
                };
                fire = (ready && on_target && gate).then_some(to);
            }
            if self.held_auto {
                let was = mind.pulled.take();
                if fire.is_some() {
                    let term = mind.spread_left2();
                    let held = was.filter(|_| mind.aim.started).unwrap_or(Pull { term, mode: set_to, rounds: 0, last: now, restarted: false });
                    mind.pulled = Some(Pull { last: now, ..held });
                } else if was.is_some() {
                    mind.next_pull = now + original_ai::pull_wait(mind.skill * 100.0);
                }
            }
            // While the extra reaction holds the trigger the spread does not go on closing: the wait buys him no better shot
            if extra > 0.0 && gun.is_some() && now - since <= extra + 0.5 * dt && mind.aim.started && mind.aim.crouched == kneel {
                mind.aim.since -= dt;
            }
            mind.step_spread(self.spread_by_gait, pace, kneel, wounded, fire.is_some(), npc.yaw, dt);
            // The magazine's sound of the gun it starts to reload this tick
            let mut reloads = next_shell.then(|| npc.weapon.and_then(|w| self.characters.as_ref()?.weapons.get(w)).and_then(|(_, w)| w.mag_sound.clone()));
            let reload_stretch = super::reload::stretch(self.load_pace.then(|| npc.load()), npc.health.wounds, false, npc.walking);
            // With the original handling his single shots have no wait but the pull's, and a burst's rounds leave together
            let ruled = self.trigger_rules && self.held_auto && !self.modern_handling;
            let mut rounds = 1;
            let shot = fire.filter(|_| now >= mind.next_shot).map(|to| {
                let weapon = npc.weapon.and_then(|w| self.characters.as_ref()?.weapons.get(w)).map(|(_, w)| w);
                let held_mode = mind.pulled.map(|p| p.mode);
                let whole = ruled && held_mode == Some(crate::weapon::Mode::Burst);
                if whole {
                    rounds = mind.ammo.min(u32::from(super::arms::BURST));
                }
                mind.ammo -= rounds;
                // Held, the rounds go at the gun's own rate from the pull, whatever the ticks
                // (under the held trigger by the gun file's rounds a minute; by the kind of weapon before)
                let interval = weapon.map_or(0.1, |w| if self.held_auto { w.cycle() } else { w.interval() });
                mind.next_shot = if whole || (ruled && held_mode == Some(crate::weapon::Mode::Single)) {
                    now
                } else if mind.pulled.is_some_and(|p| p.rounds > 0) {
                    mind.next_shot + interval
                } else {
                    now + interval
                };
                if let Some(p) = mind.pulled.as_mut() {
                    p.rounds += rounds;
                    // A single shot or a burst lets go with its last round, and any gun with its magazine empty
                    if p.mode == crate::weapon::Mode::Single || (p.mode == crate::weapon::Mode::Burst && p.rounds >= u32::from(super::arms::BURST)) || mind.ammo == 0 {
                        mind.pulled = None;
                        // (a whole burst counts as let go no sooner than its rounds take at the gun's rate)
                        let burst = if whole { f32::from(super::arms::BURST) * interval } else { 0.0 };
                        mind.next_pull = now + burst + original_ai::pull_wait(mind.skill * 100.0);
                    }
                }

                // As long as its weapon's reload motion, else as long as a player's reload
                if mind.ammo == 0 && (mind.magazines > 0 || mind.loose > 0) && mind.reload_until.is_none() {
                    let old = self.characters.as_ref().and_then(|c| c.reload_seconds(npc.weapon, kneel)).unwrap_or(super::RELOAD_SECONDS);
                    let class = weapon.map_or("subgun", |w| w.reload_class.as_str());
                    let motion = (self.reload_rules && !self.modern_handling).then(|| super::reload::seconds(class, kneel, true, true)).flatten();
                    mind.time_reload(motion, reload_stretch, now, old);
                    reloads = Some(weapon.and_then(|w| w.mag_sound.clone()));
                }
                npc.last_shot = now;
                (to, weapon.and_then(|w| w.sound.clone()), weapon.map_or((1, 0.0), |w| (super::loaded_round(self.gunfire.as_ref().filter(|_| self.chosen_ammo), w).1.max(1), w.pellet_spread)))
            });
            // Its magazine ran dry as it fired: that frightens it (the original's rules)
            dry_fire[i] = fear_inputs && shot.is_some() && mind.ammo == 0;
            let npc_pos = npc.pos;
            // By `stock_ai_leftovers` its reload is heard by the others, not by itself
            if let Some(mag) = reloads.filter(|_| self.stock_ai_leftovers) {
                self.reload_noise(npc_pos, mag, hearing::Kind::Combat.bit(), hearing::Side::Terrorist, Some(i));
            }
            if let Some((to, sound, (pellets, spread))) = shot {
                let mut u = [0.0; 3];
                for v in &mut u {
                    *v = (super::next_rng(&mut self.rng) >> 40) as f32 / (1u64 << 24) as f32;
                }
                // With `Sim::elite_balance`: when the first round at the gun's man was, none if this is it. The first round's
                // spread is no narrower than the gun had as a new target took him
                let fired_at = mind.first_shot.filter(|f| f.0 == since).map(|f| f.1);
                if row.is_some() && fired_at.is_none() {
                    mind.aim.angle = mind.aim.angle.max(floor);
                }
                let angle = mind.aim.angle;
                let (mut off, round) = mind.aim.throw(u);
                let mut spreading = 1.0;
                let mut first_round = None;
                // The first shot at a new target goes wider, and so less over the time after it
                if let Some(balance) = row {
                    let first = fired_at.unwrap_or(now);
                    mind.first_shot = Some((since, first));
                    let factor = balance.spread_at(now - first);
                    off *= factor;
                    spreading = factor;
                    if fired_at.is_none() {
                        first_round = Some((super::dist3(eye, to), angle, factor));
                    }
                }
                // Along their aim, which is on the target
                let d = super::dist3(eye, to).max(1e-3);
                let aimed = mind.aim_dir.unwrap_or([0, 1, 2].map(|k| (to[k] - eye[k]) / d));
                let dir = super::deflect(aimed, off, round);
                // The rest of a whole burst leave within the same spread, which then opens for each round
                let mut ways = vec![dir];
                for _ in 1..rounds {
                    let mut u = [0.0; 3];
                    for v in &mut u {
                        *v = (super::next_rng(&mut self.rng) >> 40) as f32 / (1u64 << 24) as f32;
                    }
                    let (off, round) = mind.aim.throw(u);
                    ways.push(super::deflect(aimed, off * spreading, round));
                }
                for _ in 0..rounds {
                    mind.aim.fired();
                }
                if let Some(name) = sound {
                    // By the original's hearing: gunfire, the gun's sound's line or the gunshot's own range
                    let gun = self.range_or(&name, hearing::GUN_RANGE);
                    self.emit(npc_pos, hearing::Kind::Gunfire.bit(), hearing::Side::Terrorist, gun, Some(i));
                    ev.push(super::Event::Sound { name, at: Some(npc_pos), gain: 1.0, by: Some(super::SoundBy::Npc(i)) });
                }
                // Whom the shot is at: the gun's man where he is chosen apart
                let (prey_at, target_at) = match mind.gun_on {
                    Some(g) => (g.checked_sub(HOSTAGE_WHO), Some(g).filter(|&g| g < HOSTAGE_WHO)),
                    None => (mind.prey, mind.target),
                };
                let at = match (prey_at, target_at) {
                    (Some(v), _) => format!("character {v}"),
                    (None, t) => format!("player {}", t.map_or("?".to_string(), |t| t.to_string())),
                };
                if let Some((dist, angle, factor)) = first_round {
                    ev.push(super::Event::Log(format!("t={now:.2} character {i}'s first round at {at}: {dist:.0} units off, spread {angle:.4} x{factor:.2}")));
                }
                for dir in &ways {
                    ev.push(super::Event::Log(format!("t={now:.2} character {i} fires at {at} from ({:.0}, {:.0}, {:.0}) along ({:.2}, {:.2}, {:.2})",
                        eye[0], eye[1], eye[2], dir[0], dir[1], dir[2])));
                }
                if self.keeping() {
                    // Its prey it fires on only as it sees them (`prey` above)
                    self.ai_sight = Some(match (prey_at, target_at) {
                        (Some(v), _) => (Some(crate::eventlog::Actor::Npc(v)), Some("seen")),
                        (None, Some(t)) => (Some(crate::eventlog::Actor::Player(t)), tested.iter().find(|r| r.0 == t).map(|r| r.1)),
                        (None, None) => (None, None),
                    });
                }
                self.npcs[i].mind = Some(mind);
                for &dir in &ways {
                    // A shotgun fires its pellets round the shot
                    for k in 0..pellets {
                        let way = if pellets > 1 {
                            let mut u = [0.0; 2];
                            for v in &mut u {
                                *v = (super::next_rng(&mut self.rng) >> 40) as f32 / (1u64 << 24) as f32;
                            }
                            pellet(dir, k, spread, u)
                        } else {
                            dir
                        };
                        self.bullet(eye, way, super::Shooter::Character(i), ev);
                    }
                }
                self.ai_sight = None;
            } else {
                self.npcs[i].mind = Some(mind);
            }
        }
        if fear {
            self.terrorists_fear(&enemies, &near_friends, &downed_seen, &dry_fire, dt);
            if self.fear_reactions {
                self.fear_checks(ev);
            }
        }
        // Each shouts as its own tick made it suspicious or alert, before its team hears of it
        if self.terrorist_barks {
            self.alert_cries(&alert_before_tick, ev);
        }
        for act in acts {
            match act {
                PlanAct::Say(k, cue) => self.say_line(k, cue, ev),
                PlanAct::Kill(team, wound) => self.kill_team(team, wound, ev),
                PlanAct::Animate(k, id) => self.plan_animation(k, id, ev),
                other => self.more_act(other, ev),
            }
        }
        // The noises that woke someone, each once, in the order they were made
        woke.sort_unstable();
        for heard in woke.chunk_by(|a, b| a.0 == b.0) {
            let men: Vec<usize> = heard.iter().map(|w| w.1).collect();
            let (by, kind, at) = match (entries.get(heard[0].0), noises.get(heard[0].0)) {
                (Some((h, _, _)), _) => (self.maker_of(h), kind_word(h), h.at),
                (None, Some(&(at, _, noise))) => (None, match noise { Noise::Footstep => "footstep", Noise::Sound => "sound", Noise::Door => "door", Noise::Blast => "explosion" }, at),
                (None, None) => continue,
            };
            self.note(crate::eventlog::Trace::Noise { t: now, by, kind, at, woke: men });
        }
        for (i, kind, at) in throws {
            self.note(crate::eventlog::Trace::Grenade { t: now, what: "thrown", by: Some(crate::eventlog::Actor::Npc(i)), kind, at });
        }
        for (team, level) in spread {
            self.make_aware(team, level);
        }
        // An alarm wakes every terrorist in the level
        if alarm {
            for m in self.npcs.iter_mut().filter(|n| n.in_play() && !n.health.is_dead()).filter_map(|n| n.mind.as_mut()).filter(|m| !m.surrendered()) {
                m.aware(2, now);
            }
        }
        for (i, k) in opening_hands {
            self.npc_open(i, k, ev);
        }
        for (i, k) in shutting {
            self.shut_leaf(k, super::doornote::DoorBy::Npc(i), super::SoundBy::Npc(i));
        }
        for (i, leaves) in backing {
            if leaves.iter().any(|&k| self.back_off(i, k, false, dt)) {
                self.npcs[i].walking = true;
            }
        }
        // The teams woken this tick come into play now, after the tick's alarms, and think from the next
        let woke: Vec<(usize, String)> = self.npcs.iter_mut().enumerate()
            .filter_map(|(i, n)| n.mind.as_mut().map(|m| (i, std::mem::take(&mut m.woke))))
            .flat_map(|(i, names)| names.into_iter().map(move |name| (i, name)))
            .collect();
        for (by, name) in woke {
            let asleep = self.npcs.iter().any(|n| n.inactive);
            self.activate_team(&name, by);
            if asleep {
                ev.push(super::Event::Log(format!("t={now:.2} character {by} wakes team \"{name}\"")));
            }
        }
        // With `Sim::human_collision` each man's move meets the others after every move of the tick instead
        if !self.human_collision {
            self.keep_apart(dt);
        }
    }

    /// Who made a noise, for the record: a terrorist's says so; of an operative's shot or step it is the man standing where it
    /// was made. A blast or a door is not where its maker stands: its maker is left unsaid
    fn maker_of(&self, h: &hearing::Heard) -> Option<crate::eventlog::Actor> {
        use crate::eventlog::Actor;
        if let Some(i) = h.by {
            return Some(Actor::Npc(i));
        }
        let own = h.kinds & (hearing::Kind::Gunfire.bit() | hearing::Kind::Footstep.bit()) != 0;
        let away = |slot: usize| {
            let at = self.players[slot].player.pos;
            (at[0] - h.at[0]).hypot(at[2] - h.at[2]) + (at[1] - h.at[1]).abs()
        };
        (own && h.side == hearing::Side::Operative).then(|| {
            (0..self.players.len()).filter(|&s| self.players[s].active).min_by(|&a, &b| away(a).total_cmp(&away(b))).filter(|&s| away(s) < MAKER_REACH).map(Actor::Player)
        })?
    }

    /// The terrorists' fear, `dt` on (`Sim::fear_and_stealth`): a hit frightens them, and so does
    /// each player they see or glimpse (`enemies`, by character); by themselves they calm down.
    /// With the original's rules (`Sim::original_terrorists`) friends near that each sees calm it
    /// (`near`), each terrorist it sees gone down frightens it (`downed`), and so does its magazine
    /// running dry as it fires (`dry`); without them those are nothing. One that has given up
    /// keeps no fear.
    fn terrorists_fear(&mut self, enemies: &[u32], near: &[u32], downed: &[u32], dry: &[bool], dt: f32) {
        let mut rng = self.fear_rng;
        let mut unit = || (super::next_rng(&mut rng) >> 40) as f32 / (1u64 << 24) as f32;
        for (i, n) in self.npcs.iter_mut().enumerate() {
            if !n.in_play() || n.health.is_dead() {
                continue;
            }
            let Some(m) = n.mind.as_mut().filter(|m| !m.surrendered()) else { continue };
            let hit = m.fear.hit_since(n.health.hp);
            let seen = enemies.get(i).copied().unwrap_or(0);
            let (near, downed, dry) = (near.get(i).copied().unwrap_or(0), downed.get(i).copied().unwrap_or(0), dry.get(i).copied().unwrap_or(false));
            original_ai::terrorist_fear(&mut m.fear, hit, seen, near, downed, dry, m.self_control * 100.0, dt, &mut unit);
        }
        self.fear_rng = rng;
    }

    /// The fear check, by the original's fear reactions (`Sim::fear_reactions`): once in each
    /// terrorist's life, the first tick its fear level is above nothing. Below 10 nothing comes of
    /// it, ever; from 10 it panics at level 1, from 25 at level 2, and with one of the five panic
    /// barks; from 50 it gives up.
    fn fear_checks(&mut self, ev: &mut Vec<super::Event>) {
        let now = self.time;
        for i in 0..self.npcs.len() {
            if !self.npcs[i].in_play() || self.npcs[i].health.is_dead() {
                continue;
            }
            let Some(m) = self.npcs[i].mind.as_mut().filter(|m| !m.surrendered() && !m.fear_checked && m.fear.level > 0) else { continue };
            m.fear_checked = true;
            let level = m.fear.level;
            if let Some(panic) = original_ai::panic_level(level) {
                m.start_panic(panic);
                // He lets his cover point go
                if self.stock_ai_rest {
                    m.cover_point = None;
                }
                let roll = (super::next_rng(&mut self.fear_rng) >> 33) % PANIC_BARKS.len() as u64;
                let at = self.npcs[i].pos;
                let name = crate::voice::bark(self.npcs[i].voice, crate::voice::Bark::Panic, roll as usize);
                self.cry_of_fear(i, &name);
                ev.push(super::Event::Sound { name, at: Some(at), gain: 1.0, by: Some(super::SoundBy::Npc(i)) });
                ev.push(super::Event::Log(format!("t={now:.2} character {i} panics at level {panic} (fear level {level})")));
            } else if !self.no_surrender && original_ai::fear_band(level) == original_ai::FearBand::Surrender {
                let mut mind = self.npcs[i].mind.take().unwrap();
                self.give_up(i, &mut mind, ev);
                self.npcs[i].mind = Some(mind);
            }
        }
    }

    /// The one room the threat of slot `k` is in: of a man seen, the room he, or his body, is in now, and none for a
    /// player who has left the game; else the room of the place, as a sound there has it
    fn threat_room(&self, k: &Known) -> Option<u32> {
        let waist = |p: V3| [p[0], p[1] + 50.0, p[2]];
        match k.who.filter(|_| k.ty == SlotType::Seen) {
            Some(who) => match who.checked_sub(HOSTAGE_WHO) {
                Some(v) => {
                    let n = self.npcs.get(v)?;
                    let feet = [n.pos[0], n.floor, n.pos[2]];
                    self.man_room(feet, waist(feet), None)
                }
                None => {
                    let p = self.players.get(who).filter(|p| p.active)?;
                    self.man_room(p.player.pos, waist(p.player.pos), p.current_room)
                }
            },
            None => self.sound_room(k.at),
        }
    }

    /// Where the man a slot knows as `who` now is, a player's slot or `HOSTAGE_WHO` and his character; `at`, where
    /// he was last known, for no one and for one who is down
    pub(crate) fn investigate_goal(&self, who: Option<usize>, at: V3) -> V3 {
        match who {
            Some(w) if w >= HOSTAGE_WHO => self.npcs.get(w - HOSTAGE_WHO).filter(|n| n.in_play() && !n.health.is_dead()).map_or(at, |n| [n.pos[0], n.floor, n.pos[2]]),
            _ => who.and_then(|w| self.players.get(w)).filter(|p| p.active && p.respawn_at.is_none()).map_or(at, |p| p.player.pos),
        }
    }

    /// What the man standing at `feet` has of this tick's sight before he gives up (`Sim::lost_enemy_zones`), the men
    /// in `sees` seen in full: their slots, how sure of a threat he is, and his and his team's alert. His tick ends with
    /// the giving up, so what follows later for the others is done here. `past`: the man he has only for the tick after the
    /// line to him broke, whom he does not see now
    fn sensed_before_giving_up(&self, mind: &mut Mind, feet: V3, sees: &[(usize, V3, f32)], past: Option<usize>, spread: &mut Vec<(usize, u8)>) {
        let now = self.time;
        let mut sure = false;
        for &(slot, ..) in sees.iter().filter(|s| past != Some(s.0)) {
            sure = true;
            let pos = self.players[slot].player.pos;
            if self.reacts_as_original() {
                let area = self.sht.as_ref().and_then(|s| original_ai::area_of(s, pos));
                let (ty, level) = Sign::Seen.slot();
                remember_slot_by(self.shared_targets, &mut mind.known, Sign::Seen, ty, level, Some(slot), pos, area, now);
            } else {
                mind.note(Sign::Seen, Some(slot), pos, now, self.original_hearing);
            }
        }
        if sure {
            mind.aware(2, now);
            spread.push((mind.team, 2));
        }
        let (players, npcs) = (&self.players, &self.npcs);
        mind.keep_memory(now, feet, self.original_hearing, |p| match p.checked_sub(HOSTAGE_WHO) {
            Some(v) => npcs.get(v).is_none_or(|n| n.health.is_dead()),
            None => players.get(p).is_none_or(|p| !p.active || p.respawn_at.is_some()),
        });
    }

    /// It gives up: it kneels with its hands up, shouts that it does, and leaves its team for good
    fn give_up(&mut self, i: usize, mind: &mut Mind, ev: &mut Vec<super::Event>) {
        let now = self.time;
        mind.spent = Some(Spent::Surrendered);
        (mind.target, mind.prey, mind.aim_dir, mind.seek, mind.heard, mind.swing) = (None, None, None, None, None, 0.0);
        mind.gun_on = None;
        (mind.errand, mind.doing, mind.grenade_look) = (None, None, None);
        (mind.panic, mind.cover_run) = (None, None);
        mind.path.clear();
        let roll = (super::next_rng(&mut self.fear_rng) >> 33) % SURRENDER_CRIES;
        let at = self.npcs[i].pos;
        let name = crate::voice::bark(self.npcs[i].voice, crate::voice::Bark::Surrender, roll as usize);
        self.cry_of_fear(i, &name);
        ev.push(super::Event::Sound { name, at: Some(at), gain: 1.0, by: Some(super::SoundBy::Npc(i)) });
        ev.push(super::Event::Log(format!("t={now:.2} character {i} gives up")));
        let npc = &mut self.npcs[i];
        npc.stance = Some(Stance::Kneel);
        npc.aiming = false;
        npc.walking = false;
    }

    /// One tick of a terrorist's panic (`Sim::fear_reactions`), standing at `feet` facing `yaw` in
    /// `rooms`, the threat it knows of last at `threat`, and whether a bullet narrowly missed it.
    /// A near miss once the panic has run `PANIC_NEAR_MISS` ends it, and so does its fear level
    /// falling below 10; from 50 it gives up. Else its level follows its fear (a change drops what
    /// it was doing for it), and with nothing to do it runs: at level 1 to cover from where it
    /// stands, at level 2 to the level's panic point (`original_ai::panic_point`; none: as at
    /// level 1), or with `Sim::panic_to_cover` to the nearest cover away from the threat.
    #[allow(clippy::too_many_arguments)]
    fn panic_tick(&self, i: usize, mind: &mut Mind, feet: V3, yaw: f32, rooms: &[u32], threat: Option<V3>, near_miss: bool, searches: &mut usize, ev: &mut Vec<super::Event>) -> PanicTurn {
        let now = self.time;
        let Some(mut panic) = mind.panic else { return PanicTurn::Goes };
        if near_miss && now - panic.since >= original_ai::PANIC_NEAR_MISS {
            mind.panic = None;
            mind.path.clear();
            return PanicTurn::NearMiss;
        }
        let Some(level) = original_ai::panic_level(mind.fear.level) else {
            mind.panic = None;
            mind.path.clear();
            return if original_ai::fear_band(mind.fear.level) == original_ai::FearBand::Surrender { PanicTurn::GivesUp } else { PanicTurn::Ended };
        };
        if level != panic.level {
            ev.push(super::Event::Log(format!("t={now:.2} character {i}'s panic goes to level {level}")));
            (panic.level, panic.sub, panic.spot) = (level, None, None);
            mind.path.clear();
        }
        if let Some(run) = panic.sub.as_mut() {
            if run_tick(run, &mut mind.path, feet, yaw, now) {
                panic.sub = None;
            }
        }
        if panic.sub.is_none() && *searches > 0 {
            if panic.level == original_ai::PANIC_RUN && panic.spot.is_none() {
                panic.spot = self.panic_spot(i, feet, threat);
            }
            match panic.spot.filter(|_| panic.level == original_ai::PANIC_RUN) {
                // There already: it stays
                Some((to, _, _)) if super::dist3(feet, to) <= original_ai::COVER_ARRIVE => {}
                Some((to, point, crouch)) => {
                    *searches -= 1;
                    mind.path = self.way_to(feet, rooms, to).unwrap_or_default();
                    panic.sub = Some(CoverRun { to, point, crouch, cover: false, until: now + ASK_AGAIN, there: None });
                }
                None => {
                    *searches -= 1;
                    panic.sub = Some(self.cover_search(i, &mut mind.cover_history, &mut mind.path, feet, rooms, feet, original_ai::COVER_REACH_EMPTY));
                }
            }
        }
        // Both of its runs are runs; its run is not a walk to see a sound, nor its plan's
        (mind.gait, mind.errand, mind.seek_until) = (Gait::Run, None, None);
        mind.panic = Some(panic);
        PanicTurn::Goes
    }

    /// Where a terrorist panicking at level 2 at `feet` runs to, and the cover point there if it
    /// is one, and whether it crouches there: the level's panic point, the floor under it; with
    /// `Sim::panic_to_cover` (ours) the nearest cover point that covers it from `threat` and lies
    /// no nearer the threat than it stands, and the panic point only when there is none
    fn panic_spot(&self, i: usize, feet: V3, threat: Option<V3>) -> Option<(V3, Option<original_ai::CoverId>, bool)> {
        let sht = self.sht.as_ref()?;
        let away = threat.filter(|_| self.panic_to_cover).and_then(|p| {
            let area = original_ai::area_of(sht, feet)?;
            let ask = original_ai::CoverAsk { actor: feet, area, p, max: original_ai::COVER_REACH_SOUND, same_room: false, history: [None; 3] };
            let mine = super::dist3(feet, p);
            let nearer = |id| original_ai::cover_point(sht, id).is_none_or(|c| super::dist3(c.at, p) < mine);
            let id = original_ai::find_cover(sht, &ask, |id| self.cover_taken(i, id) || nearer(id))?;
            original_ai::cover_point(sht, id).map(|c| (c.at, Some(id), c.crouch))
        });
        away.or_else(|| original_ai::panic_point(sht).map(|at| (self.floor_under(at), None, false)))
    }

    /// A cover search for a terrorist at `feet` in `rooms`, from a threat at `p`, reaching `max`,
    /// as the original's: the nearest free point it allows, not one of its last three (which the
    /// point found, or none, joins), and the run to it. With none, or no cover points or area
    /// there, it crouches where it stands, facing as it does, and waits.
    pub(super) fn cover_search(&self, i: usize, history: &mut [Option<original_ai::CoverId>; 3], path: &mut Vec<(V3, Option<u32>)>, feet: V3, rooms: &[u32], p: V3, max: f32) -> CoverRun {
        let now = self.time;
        let found = self.sht.as_ref().and_then(|sht| {
            let area = original_ai::area_of(sht, feet)?;
            let ask = original_ai::CoverAsk { actor: feet, area, p, max, same_room: false, history: *history };
            let id = original_ai::find_cover(sht, &ask, |id| self.cover_taken(i, id))?;
            original_ai::cover_point(sht, id).map(|c| (id, c.at, c.crouch))
        });
        *history = [found.map(|f| f.0), history[0], history[1]];
        let until = now + original_ai::COVER_LIFE;
        match found {
            Some((id, at, crouch)) => {
                *path = self.way_to(feet, rooms, at).unwrap_or_default();
                CoverRun { to: at, point: Some(id), crouch, cover: true, until, there: None }
            }
            None => {
                path.clear();
                CoverRun { to: feet, point: None, crouch: true, cover: true, until, there: Some((now + original_ai::COVER_WAIT, None)) }
            }
        }
    }

    /// Whether someone alive other than character `i` runs to or waits at cover point `id`
    fn cover_taken(&self, i: usize, id: original_ai::CoverId) -> bool {
        self.npcs.iter().enumerate().any(|(k, o)| k != i && !o.health.is_dead() && (o.cover_point == Some(id) || o.mind.as_ref().and_then(|m| m.running()).is_some_and(|r| r.point == Some(id))))
    }

    /// The floor under `at`, where a walk there ends (`at` itself where there is none)
    fn floor_under(&self, at: V3) -> V3 {
        let there = self.visibility.player_rooms(&self.level, at, None);
        super::nav::Grid::floor(&self.world, at, &there).unwrap_or(at)
    }

    /// A tick of terrorist `i`'s ladder or ledge climb
    fn climbs_on(&mut self, i: usize, mind: &mut Mind, dt: f32, ev: &mut Vec<super::Event>) {
        if let Some(ledge) = mind.climb.take() {
            mind.climb = self.hostage_climbs_on(i, ledge, dt);
            return;
        }
        let head = mind.path.first().map(|p| p.0);
        if self.walker_on_ladder(i, head, &mut mind.climb_turned, &mut mind.climb_no_room, &mut mind.path, dt, ev) == Some(true) && mind.climb_turned.take().is_some() {
            // The end he gave up is on no way of his now
            mind.path.clear();
        }
    }

    /// Terrorist `i`'s way goes on over a ladder or up a ledge: whether he stands to it or has begun to climb, so takes no
    /// step this tick. A point he walks to first is put at the head of his way
    fn starts_to_climb(&mut self, i: usize, mind: &mut Mind, dt: f32, ev: &mut Vec<super::Event>) -> bool {
        let (next, tag) = mind.path[0];
        // A busy man takes no ladder and no ledge: he stands until he is free
        let busy = self.character_at_work(Some(mind));
        if let Some(ladder) = tag.and_then(super::nav::ladder_of) {
            if busy {
                self.npcs[i].walking = false;
                return true;
            }
            return match self.walker_at_ladder(&mut mind.path, i, ladder, dt, ev) {
                super::rules::AtLadder::Walk(to) => {
                    mind.path.insert(0, (to, None));
                    false
                }
                super::rules::AtLadder::Stays => {
                    self.npcs[i].walking = false;
                    true
                }
            };
        }
        mind.climb = self.walker_starts_climb(i, next, dt);
        if busy && mind.climb.take().is_some() {
            self.npcs[i].walking = false;
            return true;
        }
        if mind.climb.is_some() {
            self.npcs[i].walking = false;
            self.npcs[i].stance = Some(Stance::Stand);
        }
        mind.climb.is_some()
    }

    /// The way from `feet` in `rooms` to the floor under `to`, as a plan's walk finds it
    pub(super) fn way_to(&self, feet: V3, rooms: &[u32], to: V3) -> Option<Vec<(V3, Option<u32>)>> {
        let there = self.visibility.player_rooms(&self.level, to, None);
        let floor = super::nav::Grid::floor(&self.world, to, &there);
        let there = floor.map(|to| self.world.floor_rooms(to)).unwrap_or(there);
        floor.and_then(|to| self.nav.as_ref()?.path(&self.world, feet, rooms, to, &there, &self.blocked_portals))
    }

    /// Makes a team as aware as `level`, as one of it passes on what it knows
    pub fn make_aware(&mut self, team: usize, level: u8) {
        let now = self.time;
        // One that has given up is of no team
        for m in self.npcs.iter_mut().filter(|n| n.in_play() && !n.health.is_dead()).filter_map(|n| n.mind.as_mut()).filter(|m| m.team == team && !m.surrendered()) {
            m.aware(level, now);
        }
    }

    /// Pushes apart terrorists that stand closer than two bodies' width. Teammates walk the
    /// same way, and everyone sent to see a noise walks to the same point. Players and other
    /// characters stay put and push them away too. A push that would take a terrorist into a
    /// wall or off its floor does not happen.
    fn keep_apart(&mut self, dt: f32) {
        let width = 2.0 * self.world.params().radius;
        // Every body: where its feet are, and whether it can be pushed
        let mut bodies: Vec<(V3, bool)> = self.npcs.iter().filter(|n| n.in_play() && !n.health.is_dead())
            .map(|n| ([n.pos[0], n.floor, n.pos[2]], n.mind.is_some())).collect();
        let movers: Vec<usize> = self.npcs.iter().enumerate().filter(|(_, n)| n.in_play() && !n.health.is_dead()).map(|(i, _)| i).collect();
        bodies.extend(self.players.iter().filter(|p| p.active && p.respawn_at.is_none()).map(|p| (p.player.pos, false)));
        let mut push = vec![[0.0f32; 2]; movers.len()];
        for a in 0..bodies.len() {
            for b in a + 1..bodies.len() {
                let ((p, a_moves), (q, b_moves)) = (bodies[a], bodies[b]);
                if (p[1] - q[1]).abs() > 100.0 || !(a_moves || b_moves) {
                    continue;
                }
                let (dx, dz) = (p[0] - q[0], p[2] - q[2]);
                let d = (dx * dx + dz * dz).sqrt();
                if d >= width {
                    continue;
                }
                // Right on top of each other, apart a way of their own
                let (ux, uz) = if d > 1e-3 { (dx / d, dz / d) } else { let t = a as f32 * 2.4; (t.cos(), t.sin()) };
                let share = if a_moves && b_moves { 0.5 } else { 1.0 };
                let by = ((width - d) * share).min(PUSH_SPEED * dt);
                if a_moves {
                    push[a][0] += ux * by;
                    push[a][1] += uz * by;
                }
                if b_moves {
                    push[b][0] -= ux * by;
                    push[b][1] -= uz * by;
                }
            }
        }
        for (k, &i) in movers.iter().enumerate() {
            let [px, pz] = push[k];
            if px == 0.0 && pz == 0.0 {
                continue;
            }
            let n = &self.npcs[i];
            let feet = [n.pos[0] + px, n.floor, n.pos[2] + pz];
            let Some(floor) = self.world.ground_at(feet[0], feet[2], n.floor + STEP).filter(|f| (f - n.floor).abs() <= STEP) else { continue };
            // Not into a wall, nor nearer one it is already in, among the rooms of either spot
            let (from, to) = ([n.pos[0], n.floor, n.pos[2]], [feet[0], floor, feet[2]]);
            let (mut to, mut floor) = (to, floor);
            if self.body_rooms {
                // As the body walks (`Sim::body_rooms`): the push is walked, against the walls and floors of its own rooms,
                // with the walker's radius and the doors' leaves, and counts only where the walk is not held back
                let (walked, at) = super::Sim::walk_in_own_rooms(&mut self.world, &mut self.applied_rooms, &self.visibility, &self.level, self.sht.as_ref(), self.culling, self.area_floors, self.link_floor, &mut self.npcs[i], [px, pz], dt);
                let push_len = px.hypot(pz);
                let along = ((walked[0] - from[0]) * px + (walked[2] - from[2]) * pz) / push_len;
                if along < push_len - 0.01 {
                    continue;
                }
                let Some(at) = at.filter(|f| (f - from[1]).abs() <= STEP) else { continue };
                (to, floor) = ([walked[0], at, walked[2]], at);
                super::Sim::advance_body(&self.visibility, &self.level, self.sht.as_ref(), &mut self.npcs[i].walk_rooms, from, to);
            } else {
                let mut rooms = self.rooms_at(from, None);
                rooms.extend(self.rooms_at(to, None));
                let clearance = |at: V3| rooms.iter().map(|&r| self.world.wall_clearance_in(&crate::collision::Player::new(at), r)).fold(f32::INFINITY, f32::min);
                if clearance(to) < clearance(from).min(0.0) {
                    continue;
                }
            }
            let n = &mut self.npcs[i];
            n.pos[0] = to[0];
            n.pos[2] = to[2];
            n.pos[1] += floor - n.floor;
            n.floor = floor;
        }
    }
}

// ---- The heard-threat reaction (`Sim::heard_reaction`) ----

/// What a terrorist's tick gives its reaction to the threats it remembers (`Sim::react_to_threats`)
struct Ears<'a> {
    now: f32,
    dt: f32,
    eye: V3,
    feet: V3,
    /// The rooms it walks in, and those its eyes are in
    rooms: &'a [u32],
    sight_rooms: &'a [u32],
    /// It has someone to fight this tick
    fighting: bool,
    /// How sure of a threat it was (0 to 4), and how alert, before this tick
    threat_before: u8,
    alert_before: Alertness,
}

/// Push a reaction step for a terrorist: its plan's walk, or the way of the step it was in, is set
/// aside, to be asked for again
fn push_heard(mind: &mut Mind, step: HeardStep) {
    if let Some(s) = mind.heard_steps.last_mut() {
        s.lost_way();
    }
    patrol_lost_way(mind);
    mind.errand = None;
    mind.path.clear();
    mind.heard_steps.push(step);
}

/// Whether a turn to `want` (degrees) is done
fn turned(yaw: f32, want: f32) -> bool {
    ((want - yaw + 540.0).rem_euclid(360.0) - 180.0).abs() < 1.0
}

impl super::Sim {
    /// Whether the terrorists react to what they hear as the original's do: `heard_reaction`, which
    /// acts only with the original's hearing, unless our walk to see any sound
    /// (`walk_to_any_sound`, an enhanced setting) stands in for it
    pub fn reacts_as_original(&self) -> bool {
        self.heard_reaction && self.original_hearing && !self.walk_to_any_sound
    }

    /// A draw from 0 to 1 for the reaction, from the fear's own numbers (`fear_rng`)
    fn reaction_draw(&mut self) -> f32 {
        (super::next_rng(&mut self.fear_rng) >> 40) as f32 / (1u64 << 24) as f32
    }

    /// A draw between `lo` and `hi`
    fn reaction_between(&mut self, (lo, hi): (f32, f32)) -> f32 {
        lo + (hi - lo) * self.reaction_draw()
    }

    /// How long a motion plays, in seconds; none when it is not loaded
    fn motion_seconds(&self, motion: &str) -> Option<f32> {
        self.characters.as_ref().and_then(|c| c.frames_of(motion)).map(|f| f / 30.0)
    }

    /// Character `i` startles where it stands: the motion its posture and weapon give (`original_ai::startle_motion`),
    /// the bark that goes with a standing one, and when the motion ends
    fn startle(&mut self, i: usize, ev: &mut Vec<super::Event>) -> (&'static str, f32) {
        let now = self.time;
        let stance = self.npcs[i].stance;
        let standing = matches!(stance, None | Some(Stance::Stand));
        let lean = matches!(stance, Some(Stance::Lean | Stance::Slouch));
        let class = self.npcs[i].weapon.and_then(|w| self.characters.as_ref()?.weapons.get(w)).map(|(_, w)| w.class.clone());
        let weapon = original_ai::WeaponClass::of(class.as_deref());
        let coin = !standing && !lean && self.reaction_draw() < 0.5;
        let motion = original_ai::startle_motion(standing, lean, weapon, coin);
        let pos = self.npcs[i].pos;
        if original_ai::startle_barks(motion) {
            let variant = original_ai::startle_bark(self.reaction_draw()) as usize - 1;
            let name = crate::voice::bark(self.npcs[i].voice, crate::voice::Bark::Startled, variant);
            self.emit_voice(&name, pos, hearing::Side::Terrorist, Some(i));
            ev.push(super::Event::Sound { name, at: Some(pos), gain: 1.0, by: Some(super::SoundBy::Npc(i)) });
        }
        let until = now + self.motion_seconds(motion).unwrap_or(STARTLE_SECONDS);
        self.npcs[i].gesture = Some((motion, now));
        (motion, until)
    }

    /// `PlayAnimation`: character `i` plays what the input action `id` plays (the startle its posture gives, else the motion
    /// of `original_ai::animation_motion`, which plays nothing where the game has no such file) and its plan waits as
    /// `original_ai::animation_wait` says
    fn plan_animation(&mut self, i: usize, id: u8, ev: &mut Vec<super::Event>) {
        let now = self.time;
        let class = self.npcs[i].weapon.and_then(|w| self.characters.as_ref()?.weapons.get(w)).map(|(_, w)| w.class.clone());
        let weapon = original_ai::WeaponClass::of(class.as_deref());
        let (motion, until) = if id == original_ai::GENERIC_STARTLE {
            let (motion, until) = self.startle(i, ev);
            (Some(motion), until)
        } else {
            let motion = original_ai::animation_motion(id, weapon);
            let seconds = motion.and_then(|m| self.motion_seconds(m));
            if let (Some(motion), Some(_)) = (motion, seconds) {
                self.npcs[i].gesture = Some((motion, now));
            }
            if motion == Some("rr_4") {
                let name = self.npcs[i].voice.file(original_ai::nudge_bark(self.reaction_draw()));
                let pos = self.npcs[i].pos;
                self.emit_voice(&name, pos, hearing::Side::Terrorist, Some(i));
                ev.push(super::Event::Sound { name, at: Some(pos), gain: 1.0, by: Some(super::SoundBy::Npc(i)) });
            }
            use original_ai::AnimationWait as Wait;
            let wait = match original_ai::animation_wait(id, weapon) {
                Wait::Motion(limit) => seconds.map_or(limit, |s| s.min(limit)),
                Wait::Flat(seconds) => seconds,
                // A hand gesture with no motion in the game has nothing to wait for
                Wait::Ends => seconds.unwrap_or(0.0),
                Wait::Update => 0.0,
            };
            (motion, now + wait)
        };
        if let Some(m) = self.npcs[i].mind.as_mut() {
            m.doing = Some(Doing::Animate { until });
        }
        ev.push(super::Event::Log(format!("t={now:.2} character {i} plays its animation {id}: {}", motion.unwrap_or("none"))));
    }

    /// `PlaySound`: character `k` says the line of cue `cue` (a number in `original_ai::PLAY_SOUNDS`) in its own voice,
    /// heard as speech where it stands. The cues of a hostage's lines are said in the hostage's words with the
    /// terrorist's voice, and a file the game lacks plays nothing.
    fn say_line(&mut self, k: usize, cue: usize, ev: &mut Vec<super::Event>) {
        let voice = self.npcs[k].voice;
        let name = match (original_ai::HOSTAGE_CUES.get(cue), original_ai::PLAY_SOUNDS.get(cue)) {
            (Some(template), _) => {
                let name = voice.hostage_file(template);
                if crate::gamedata::resolve(&std::path::Path::new("data/sound").join(&name)).is_none() {
                    return;
                }
                name
            }
            (None, Some((_, line))) => voice.file(line),
            (None, None) => return,
        };
        let at = self.npcs[k].pos;
        self.emit_voice(&name, at, self.side_of(super::SoundBy::Npc(k)), Some(k));
        ev.push(super::Event::Log(format!("t={:.2} character {k} says {name}", self.time)));
        ev.push(super::Event::Sound { name, at: Some(at), gain: 1.0, by: Some(super::SoundBy::Npc(k)) });
    }

    /// By `stock_ai_leftovers` character `i`'s cry as it panics or gives up is speech too, which only a plan's trigger
    /// on speech notices
    fn cry_of_fear(&mut self, i: usize, name: &str) {
        if self.stock_ai_leftovers {
            self.emit_voice(name, self.npcs[i].pos, self.side_of(super::SoundBy::Npc(i)), Some(i));
        }
    }

    /// `KillSelf`: every one of team `team` not already down dies of the wound at number `wound` of
    /// `original_ai::KILL_SELF_WOUNDS`, one who has surrendered too, with no one to have done it: no kill is anyone's, and
    /// the body is one no terrorist is startled by. Each falls as the ordinary pick of its posture and side has it (the
    /// blast falls need a hit of a stronger source than this wound has), and says and sounds nothing.
    pub(crate) fn kill_team(&mut self, team: usize, wound: u8, ev: &mut Vec<super::Event>) {
        let now = self.time;
        let name = original_ai::KILL_SELF_WOUNDS[wound as usize];
        let (part, from) = super::characters::wound_of(name);
        for k in 0..self.npcs.len() {
            if self.npcs[k].health.is_dead() || !self.npcs[k].mind.as_ref().is_some_and(|m| m.team == team) {
                continue;
            }
            let how = self.dying_posture(k);
            let roll = (super::next_rng(&mut self.rng) >> 33) as u32;
            let motion = crate::combat::plan_death_motion(from, roll, how);
            let health = &mut self.npcs[k].health;
            health.hp = 0.0;
            health.state = crate::combat::NpcState::Dead { motion, start: now };
            health.zone = crate::combat::zone_of("", part);
            self.npcs[k].removed = true;
            self.npcs[k].felled_by_enemy |= self.mission_verdicts;
            self.fell(k, from);
            ev.push(super::Event::Log(format!("t={now:.2} character {k} takes its own life: {name}")));
        }
    }

    /// Note the terrorists a bullet from `eye` along `dir`, fired `by`, passes close by (the
    /// original's near miss, `original_ai::near_miss`): those short of the first thing it struck
    /// (the level at `wall`, a character `hit` at its distance, a player at `player`), but for one
    /// it struck. Who passes it is told on its next tick.
    pub(crate) fn note_near_misses(&mut self, eye: V3, dir: V3, by: super::Shooter, wall: Option<f32>, hit: Option<(usize, f32)>, player: Option<f32>) {
        use original_ai::{CLASS_HOSTAGE, CLASS_OPERATIVE, CLASS_TERRORIST};
        let struck = [wall, hit.map(|h| h.1), player].into_iter().flatten().reduce(f32::min);
        let hit = hit.filter(|h| wall.is_none_or(|w| h.1 <= w)).map(|h| h.0);
        let (class, shooter) = match by {
            super::Shooter::Player(_) => (CLASS_OPERATIVE, None),
            super::Shooter::Character(s) => (if self.npcs[s].mind.is_some() { CLASS_TERRORIST } else { CLASS_HOSTAGE }, Some(s)),
        };
        // A hostage is told of it on the next tick of its fright
        if self.hostage_fright {
            for k in 0..self.npcs.len() {
                let n = &self.npcs[k];
                if !self.is_hostage(k) || n.health.is_dead() || n.removed || Some(k) == hit || Some(k) == shooter {
                    continue;
                }
                if original_ai::near_miss(eye, dir, struck, [n.pos[0], n.floor, n.pos[2]], class, CLASS_HOSTAGE) {
                    self.hostage_missed.push(k);
                }
            }
        }
        if !self.reacts_as_original() {
            return;
        }
        for (k, n) in self.npcs.iter_mut().enumerate() {
            if n.health.is_dead() || Some(k) == hit || Some(k) == shooter {
                continue;
            }
            let axis = [n.pos[0], n.floor, n.pos[2]];
            if let Some(m) = n.mind.as_mut().filter(|_| original_ai::near_miss(eye, dir, struck, axis, class, CLASS_TERRORIST)) {
                m.near_miss = true;
            }
        }
    }

    /// Whether character `i`'s gesture still plays at `now`
    pub(super) fn gesturing(&self, i: usize, now: f32) -> bool {
        self.npcs[i].gesture.is_some_and(|(m, start)| now - start < self.motion_seconds(m).unwrap_or(0.0))
    }

    /// The cover point of `id` in the level's `.sht`
    fn cover_of(&self, id: original_ai::CoverId) -> Option<crate::sht::CoverPoint> {
        self.sht.as_ref()?.rooms.get(id.0 as usize)?.areas.get(id.1 as usize)?.cover.get(id.2 as usize).copied()
    }

    /// Whether a threat at `at` is in one of the zones terrorist `mind`'s team patrols
    fn in_team_zones(&self, mind: &Mind, at: V3) -> bool {
        let rooms = self.visibility.player_rooms(&self.level, at, None);
        // A threat with no room has no area, and is never in; a team with no zones has every room as its zone
        if self.team_zones {
            return !rooms.is_empty() && (mind.zones.is_empty() || mind.zones.iter().any(|z| mind.orders.zones.get(z).is_some_and(|rs| rs.iter().any(|r| rooms.contains(r)))));
        }
        mind.zones.iter().any(|z| mind.orders.zones.get(z).is_some_and(|rs| rs.iter().any(|r| rooms.contains(r))))
    }

    /// Whether the (room, area) `area` of the level's `.sht` lies in a room of one of `mind`'s team's zones; with
    /// `team_zones`, a team with no zones has every room as its zone
    fn area_in_team_zones(&self, mind: &Mind, area: (u32, u32)) -> bool {
        if self.team_zones && mind.zones.is_empty() {
            return true;
        }
        mind.zones.iter().any(|z| mind.orders.zones.get(z).is_some_and(|ns| ns.iter().any(|&n| self.sht_room(n) == Some(area.0))))
    }

    /// Whether terrorist `i` is its team's first: no live one of its team comes before it
    fn team_brain(&self, i: usize, mind: &Mind) -> bool {
        !self.npcs.iter().enumerate().any(|(k, n)| {
            k != i && !n.health.is_dead() && n.mind.as_ref().is_some_and(|m| m.team == mind.team && m.member < mind.member)
        })
    }

    /// A way for a reacting terrorist to `to`, at a run, when a search is left this tick. Whether it
    /// asked.
    fn reaction_way(&mut self, mind: &mut Mind, e: &Ears, to: V3, searches: &mut usize) -> bool {
        if *searches == 0 {
            return false;
        }
        *searches -= 1;
        let there = self.visibility.player_rooms(&self.level, to, None);
        let floor = super::nav::Grid::floor(&self.world, to, &there);
        let there = floor.map(|to| self.world.floor_rooms(to)).unwrap_or(there);
        mind.path = floor.and_then(|to| self.nav.as_ref()?.path(&self.world, e.feet, e.rooms, to, &there, &self.blocked_portals)).unwrap_or_default();
        (mind.errand, mind.seek_until, mind.gait, mind.ran) = (None, None, Gait::Run, true);
        true
    }

    /// What terrorist `i` does with the enemy at `at` in sight (`Sim::fight_on_the_move`), by the step of his reaction on
    /// top, or calm or on patrol by his team's mode; one with a hostage picked (`picked`) walks at him
    fn fight_way(&mut self, i: usize, mind: &mut Mind, at: V3, picked: bool) -> super::fight::Way {
        use super::fight::{AtSight, Way};
        if picked || mind.engaged {
            return Way::At;
        }
        let patrolling = match mind.heard_steps.last() {
            // Holding he walks at the man, and goes on holding after
            Some(HeardStep::Hold { .. }) => return Way::At,
            Some(HeardStep::Cover { .. }) => return Way::Walk,
            Some(HeardStep::Investigate { .. } | HeardStep::EngageEnemy { .. }) => {
                mind.engaged_at = Some(match mind.heard_steps.pop() {
                    Some(HeardStep::EngageEnemy { at, since, way, .. }) => (at, since, way),
                    _ => (at, self.time, false),
                });
                (mind.engaged, mind.ran) = (true, true);
                return Way::At;
            }
            Some(HeardStep::Look { .. } | HeardStep::Startle { .. } | HeardStep::EngageFromCover { .. }) => return Way::Stand,
            // Waiting where he went to see, he is on patrol
            Some(HeardStep::Wait { face: Some(_), .. }) => true,
            _ => !mind.patrol.is_empty() || matches!(mind.route().get(mind.step), Some(Step::PatrolZones)),
        };
        // On his post's step he walks to it and fires from it: the post stays under the fight
        if !patrolling && matches!(mind.route().get(mind.step), Some(Step::Defend(_) | Step::Cover { .. } | Step::Snipe { .. })) {
            return if mind.covering && mind.path.is_empty() { Way::Stand } else { Way::Walk };
        }
        let step_left = if self.advance_retarget { mind.plan_holds_step(self.time) } else { mind.has_next_step() };
        // Advancing with nothing left of the plan he goes for the enemy at every speed, Cautious too
        let done_advancing = self.lost_enemy_zones && mind.mode() == original_ai::Mode::Advance && !patrolling && !step_left;
        let pace = if done_advancing { original_ai::Pace::Normal } else { mind.roe.1 };
        let does = super::fight::at_sight(mind.mode(), pace, step_left, patrolling, self.in_team_zones(mind, at));
        match does {
            AtSight::Engage => {
                mind.heard_steps.clear();
                // An escort with a hostage in the team only fires: when the man is gone there is no going after him
                let escorts = self.lost_enemy_zones && mind.mode() == original_ai::Mode::TerroristEscort && self.holds_hostage(i, mind.team);
                (mind.engaged, mind.engaged_at) = (true, (!escorts).then_some((at, self.time, false)));
                Way::At
            }
            AtSight::KeepOn => Way::Walk,
            AtSight::Cover | AtSight::TeamCover => {
                mind.errand = None;
                mind.path.clear();
                patrol_lost_way(mind);
                if does == AtSight::TeamCover {
                    self.go_to_cover(i, mind, at, true, false);
                } else {
                    push_heard(mind, HeardStep::Cover { at, point: None, searched: false, hold: true, asked: false, escape: false, near: false });
                }
                Way::Walk
            }
        }
    }

    /// Whether a living hostage is in terrorist `i`'s team `team`
    fn holds_hostage(&self, i: usize, team: usize) -> bool {
        let ours = |t: usize| t == i || self.npcs.get(t).and_then(|n| n.mind.as_ref()).is_some_and(|m| m.team == team);
        self.rules.as_ref().is_some_and(|r| r.hostages.iter().any(|h| matches!(h.care, super::rules::Care::Taken(t) if ours(t)) && self.npcs.get(h.npc).is_some_and(|n| !n.health.is_dead())))
    }

    /// Whether what he remembers keeps a near miss off a calm man (`Sim::stock_ai_rest`): standing, any slot; on patrol
    /// one with a place in the level, `PATROL_SLOT_FRESH` old at most; on his way to look into a noise, one he would turn
    /// to instead (`better_slot`)
    fn holds_his_mind(&self, mind: &Mind, feet: V3, now: f32) -> bool {
        match mind.heard_steps.last() {
            Some(&step @ HeardStep::Investigate { .. }) => better_slot(step, mind, now, |m, area| self.area_in_team_zones(m, area)).is_some(),
            _ => best_threat(&mind.known, feet).is_some_and(|k| mind.patrol.is_empty() || (mind.known[k].area.is_some() && now - mind.known[k].since <= PATROL_SLOT_FRESH)),
        }
    }

    /// The original's call to cover from `at` (a heard threat, or where it stands after a near
    /// miss), with a hold after or not: from its team's first (`team_brain`) to every one of its
    /// team not taking or holding cover already, from any other to itself only. Each looks for its
    /// own cover point on its next tick.
    fn go_to_cover(&mut self, i: usize, mind: &mut Mind, at: V3, hold: bool, near: bool) {
        let step = HeardStep::Cover { at, point: None, searched: false, hold, asked: false, escape: false, near };
        let brain = self.team_brain(i, mind);
        if !mind.heard_steps.iter().any(|s| s.in_cover()) {
            push_heard(mind, step);
        }
        if brain {
            let team = mind.team;
            for (k, n) in self.npcs.iter_mut().enumerate() {
                if k == i || n.health.is_dead() {
                    continue;
                }
                if let Some(m) = n.mind.as_mut().filter(|m| m.team == team && !m.heard_steps.iter().any(|s| s.in_cover())) {
                    push_heard(m, step);
                }
            }
        }
    }

    /// Terrorist `i`'s reaction to the threats it remembers and does not see, by the original's
    /// rules, each tick: a near miss sends it to cover; with nothing under way it reacts to the
    /// threat it knows best of as its team's mode says (`original_ai::reaction`); on the tick its
    /// threat awareness rises to far or near it may startle; then the step on top of its reaction
    /// runs. A fight it has comes first: its reaction waits.
    fn react_to_threats(&mut self, i: usize, mind: &mut Mind, e: &Ears, searches: &mut usize, spread: &mut Vec<(usize, u8)>, ev: &mut Vec<super::Event>) {
        use original_ai::Next;
        let now = e.now;
        // A bullet of the other side passed it: a hold ends, its team is alert, and it takes cover
        // from where it stands, as its team's mode has it
        if std::mem::take(&mut mind.near_miss) {
            if matches!(mind.heard_steps.last(), Some(HeardStep::Hold { .. })) {
                mind.heard_steps.pop();
                mind.cover_point = None;
            }
            mind.aware(2, now);
            spread.push((mind.team, 2));
            let cover = original_ai::near_miss_cover(mind.mode(), mind.roe.1, if self.advance_retarget { mind.plan_holds_step(now) } else { mind.has_next_step() });
            // With `Sim::stock_ai_rest` a calm man off any post goes by a threat he remembers and can follow, not by the
            // bullet
            let calm = !matches!(mind.route().get(mind.step), Some(Step::Defend(_) | Step::Cover { .. } | Step::Snipe { .. })) && matches!(mind.heard_steps.last(), None | Some(HeardStep::Investigate { .. }));
            let cover = cover.filter(|_| !(self.stock_ai_rest && calm && self.holds_his_mind(mind, e.feet, now)));
            ev.push(super::Event::Log(format!("t={now:.2} character {i} has a bullet pass it: {}", match cover {
                Some(true) => "cover and a hold",
                Some(false) => "cover",
                None => "nothing",
            })));
            if let Some(hold) = cover {
                self.go_to_cover(i, mind, e.feet, hold, self.stock_ai_rest);
            }
        }
        // A fight holds his reaction, but not a run to cover under `Sim::fight_on_the_move`, which he fires from
        let runs_on = self.fight_on_the_move && !mind.engaged && matches!(mind.heard_steps.last(), Some(HeardStep::Cover { .. }));
        if e.fighting && !runs_on {
            if let Some(s) = mind.heard_steps.last_mut() {
                s.lost_way();
            }
            return;
        }
        if mind.spent.is_some() {
            return;
        }
        let stance = self.npcs[i].stance;
        let sitting = matches!(stance, Some(Stance::Sit | Stance::SitInChair));
        // With nothing under way and no one to fight: its reaction to the threat it knows best of
        if mind.holds_post() {
            if let Some(k) = best_threat(&mind.known, e.feet).filter(|_| mind.heard_steps.is_empty() && mind.target.is_none()) {
                self.post_looks(mind, k, sitting);
            }
        } else if mind.heard_steps.is_empty() && mind.target.is_none() {
            if let Some(k) = best_threat(&mind.known, e.feet) {
                let slot = mind.known[k];
                let in_zone = self.in_team_zones(mind, slot.at);
                let paused = now <= mind.look_pause_until;
                let brain = self.team_brain(i, mind);
                // Investigate: only its team's first man reacts, in its zones or outside them
                let others = self.team_zones && mind.mode() == original_ai::Mode::Investigate && !brain;
                let next = if others { Next::Nothing } else { original_ai::reaction(mind.mode(), mind.roe.1, slot.level, if self.advance_retarget { mind.plan_holds_step(now) } else { mind.has_next_step() }, in_zone, brain, false, paused, sitting, self.advance_retarget) };
                match next {
                    Next::Nothing => {}
                    // From when the sound was heard
                    Next::Look(life) => push_heard(mind, HeardStep::Look { at: slot.at, stamp: slot.since, life, delay: None, looked: false }),
                    Next::GoToSound => self.go_to_cover(i, mind, slot.at, true, false),
                    Next::Investigate => {
                        mind.known.remove(k);
                        push_heard(mind, HeardStep::Investigate { at: slot.at, who: slot.who, last_test: f32::NEG_INFINITY, asked: false, slot: (slot.ty, slot.level, now - slot.since) });
                    }
                }
                if next != Next::Nothing {
                    ev.push(super::Event::Log(format!("t={now:.2} character {i} reacts to ({:.0}, {:.0}, {:.0}), level {}: {next:?}", slot.at[0], slot.at[1], slot.at[2], slot.level)));
                }
            }
        }
        // The tick its threat awareness rose to far or near from none or faint, it may startle: not
        // with someone seen, at a post (cover, defend, snipe) or sitting
        let threat_now = mind.threat as u8;
        let seen_slot = mind.known.iter().any(|k| k.ty == SlotType::Seen && k.who.is_some());
        let post = mind.covering && matches!(mind.route().get(mind.step), Some(Step::Cover { .. } | Step::Defend(_) | Step::Snipe { .. }));
        if e.threat_before <= 1 && matches!(threat_now, 2 | 3) && !seen_slot && !post && !sitting {
            let u = 100.0 * self.reaction_draw();
            if original_ai::startles(u, threat_now, e.alert_before, mind.self_control * 100.0) {
                let (motion, until) = self.startle(i, ev);
                push_heard(mind, HeardStep::Startle { until });
                ev.push(super::Event::Log(format!("t={now:.2} character {i} startles: {motion}")));
            }
        }
        let Some(&top) = mind.heard_steps.last() else { return };
        let feet = e.feet;
        let mut yaw = self.npcs[i].yaw;
        let mut stance = stance;
        let step = original_ai::TURN_CAP * e.dt;
        let bearing = |to: V3| (to[0] - feet[0]).atan2(to[2] - feet[2]).to_degrees();
        let low = kneels(stance);
        match top {
            // Stopped where it stands until its startle is over
            HeardStep::Startle { until } => {
                mind.path.clear();
                if now >= until {
                    mind.heard_steps.pop();
                }
            }
            // After its delay it turns to the sound and gives one ready look; it is over by the
            // sound's time, the delay left added, and no new look comes for a while after it
            HeardStep::Look { at, stamp, life, delay, looked } => {
                let delay = match delay {
                    None => original_ai::look_delay(mind.skill * 100.0, self.reaction_draw()),
                    Some(d) => (d - e.dt).max(0.0),
                };
                let mut looked = looked;
                if delay <= 0.0 {
                    let want = bearing(at);
                    yaw = turn_toward(yaw, want, step);
                    if !looked && turned(yaw, want) {
                        let u = self.reaction_draw();
                        self.npcs[i].gesture = Some((original_ai::look_around_motion(Alertness::Ready, low, u), now));
                        looked = true;
                    }
                }
                if original_ai::look_done(now, stamp, life, delay) {
                    mind.heard_steps.pop();
                    mind.look_pause_until = now + self.reaction_between(original_ai::LOOK_PAUSE);
                } else if let Some(top) = mind.heard_steps.last_mut() {
                    *top = HeardStep::Look { at, stamp, life, delay: Some(delay), looked };
                }
            }
            // It looks for a cover point and runs to it, or with none faces the threat low where it
            // stands; there, it holds or not
            HeardStep::Cover { at, point, searched, hold, asked, escape, near } => {
                let mut point = point;
                if !searched {
                    mind.cover_ends = if self.fight_on_the_move { now + super::fight::COVER_RUN } else { f32::INFINITY };
                    let found = self.sht.as_ref().and_then(|sht| {
                        let area = original_ai::area_of(sht, feet)?;
                        let ask = original_ai::CoverAsk {
                            actor: feet, area, p: at, max: if escape { original_ai::COVER_REACH_EMPTY } else { original_ai::COVER_REACH_SOUND },
                            same_room: !escape && original_ai::cover_same_room(mind.roe.0, 3), history: mind.cover_history,
                        };
                        let npcs = &self.npcs;
                        original_ai::find_cover(sht, &ask, |id| npcs.iter().enumerate().any(|(k, n)| k != i && !n.health.is_dead() && n.mind.as_ref().is_some_and(|m| m.cover_point == Some(id))))
                    });
                    point = found.and_then(|id| Some((id, self.cover_of(id)?)) ).map(|(id, p)| (id, p.at, p.crouch));
                    if let Some((id, p, _)) = point {
                        mind.cover_point = Some(id);
                        mind.cover_history = [Some(id), mind.cover_history[0], mind.cover_history[1]];
                        ev.push(super::Event::Log(format!("t={now:.2} character {i} takes cover at ({:.0}, {:.0}, {:.0})", p[0], p[1], p[2])));
                    } else {
                        mind.cover_point = None;
                    }
                }
                let mut asked = asked;
                let mut dropped = false;
                // Whether he stands on his point, and takes its stance
                let on_point = point.is_some_and(|(_, p, _)| super::dist3(feet, p) <= original_ai::COVER_ARRIVE);
                let arrived = match point {
                    Some((_, p, crouch)) => {
                        let there = super::dist3(feet, p) <= original_ai::COVER_ARRIVE;
                        if !asked && !there {
                            asked = self.reaction_way(mind, e, p, searches);
                        }
                        // From a near miss the run that lasts too long is dropped, all of it; on the point he turns back the
                        // way he came
                        if near && !there && now >= mind.cover_ends {
                            (mind.cover_point, dropped) = (None, true);
                            mind.path.clear();
                        }
                        (!dropped && (there || (asked && mind.path.is_empty()) || now >= mind.cover_ends)).then_some((crouch, if near && there { yaw + 180.0 } else { yaw }))
                    }
                    None => {
                        mind.path.clear();
                        stance = Some(Stance::Kneel);
                        let here = (0..3).all(|k| (at[k] - feet[k]).abs() < 1e-4);
                        let want = if here { yaw } else { bearing(at) };
                        yaw = turn_toward(yaw, want, step);
                        turned(yaw, want).then_some((true, want))
                    }
                };
                mind.heard_steps.pop();
                match arrived {
                    Some((crouch, heading)) => {
                        mind.path.clear();
                        // Then it waits, still escaping
                        if escape {
                            mind.escape_until = now + original_ai::COVER_WAIT;
                            mind.heard_steps.push(HeardStep::Wait { until: now + original_ai::COVER_WAIT, face: None, heading: None, glance_at: f32::INFINITY });
                        }
                        if hold {
                            let advance_next = mind.mode() == original_ai::Mode::Advance && mind.has_next_step();
                            let t = original_ai::hold_time(mind.roe.1, mind.fear.amount, mind.self_control * 100.0, mind.aggression, advance_next);
                            mind.heard_steps.push(HeardStep::Hold { since: now, t, heading, crouch, glance_at: now });
                            ev.push(super::Event::Log(format!("t={now:.2} character {i} holds at least {t:.2}s")));
                        } else if near {
                            // With no hold he waits there, turned as he ends, and his plan goes on
                            if on_point {
                                stance = Some(if crouch { Stance::Kneel } else { Stance::Stand });
                            }
                            let until = if self.is_hostage(i) { f32::INFINITY } else { now + original_ai::COVER_WAIT };
                            mind.heard_steps.push(HeardStep::Wait { until, face: None, heading: Some(heading), glance_at: f32::INFINITY });
                        }
                    }
                    None if dropped => {}
                    None => mind.heard_steps.push(HeardStep::Cover { at, point, searched: true, hold, asked, escape, near }),
                }
            }
            // It keeps its heading, low by its point's flag or when off its point, glancing round;
            // a sound heard gets a short look; at its time it hands over, holds on, or stands
            HeardStep::Hold { since, t, heading, crouch, glance_at } => {
                let off = mind.cover_point.and_then(|id| self.cover_of(id)).is_some_and(|p| super::dist3(feet, p.at) > original_ai::HOLD_CROUCH_FAR);
                let low = crouch || off;
                stance = Some(if low { Stance::Kneel } else { Stance::Stand });
                yaw = turn_toward(yaw, heading, step);
                let mut glance_at = glance_at;
                if now >= glance_at && !self.gesturing(i, now) {
                    let u = self.reaction_draw();
                    self.npcs[i].gesture = Some((original_ai::look_around_motion(mind.alertness, low, u), now));
                    glance_at = now + self.reaction_between(original_ai::HOLD_GLANCE);
                }
                let fresh = mind.known.iter().filter(|k| k.since >= now).map(|k| k.at).next();
                let slots: Vec<Option<original_ai::Slot>> = mind.known.iter().map(|k| Some(k.view(now))).collect();
                let room = self.sht.as_ref().and_then(|s| original_ai::area_of(s, feet)).map(|a| a.0);
                let near = original_ai::handover_slot(&slots, feet, room);
                let advance_next = mind.mode() == original_ai::Mode::Advance && mind.has_next_step();
                let paused = now <= mind.look_pause_until;
                mind.heard_steps.pop();
                match original_ai::hold_tick(now - since, t, fresh, paused, advance_next, !mind.known.is_empty(), near) {
                    original_ai::HoldNext::Keep => mind.heard_steps.push(HeardStep::Hold { since, t, heading, crouch, glance_at }),
                    original_ai::HoldNext::Look(at) => {
                        mind.heard_steps.push(HeardStep::Hold { since, t, heading, crouch, glance_at });
                        mind.heard_steps.push(HeardStep::Look { at, stamp: now, life: original_ai::LOOK_SHORT, delay: None, looked: false });
                    }
                    original_ai::HoldNext::Done => {
                        mind.cover_point = None;
                        stance = Some(Stance::Stand);
                        ev.push(super::Event::Log(format!("t={now:.2} character {i} ends its hold")));
                    }
                    original_ai::HoldNext::Handover(k) => {
                        let at = mind.known[k].at;
                        mind.heard_steps.push(HeardStep::EngageFromCover { at, peek: original_ai::Peek::Start, since: now });
                        ev.push(super::Event::Log(format!("t={now:.2} character {i} goes after ({:.0}, {:.0}, {:.0}) from its cover", at[0], at[1], at[2])));
                    }
                }
            }
            // From its cover point it peeks out to a side the walk sweep finds clear (no wall and no
            // ledge on the way); with no point, or no side clear, it goes after the threat in the open.
            // Under the walk sweep's rule of version 102 the sides are taken from its feet, each swept
            // narrower (0.9 of the radius) from the feet, and then on from the side spot as far again
            // along the middle of the wedge, where only a wall stops it
            HeardStep::EngageFromCover { at, peek, since } => {
                let gesturing = self.gesturing(i, now);
                let exact = self.walk_sweep;
                let area = self.npcs[i].walk_rooms.area();
                let narrow = original_ai::PEEK_SWEEP * super::sweep::RADIUS;
                let clear = |point: &crate::sht::CoverPoint, side: V3| {
                    if !exact {
                        return self.walk_sweep(area, feet, side, super::sweep::RADIUS).is_some_and(|w| w.clear());
                    }
                    let Some(sht) = self.sht.as_ref() else { return false };
                    let area = area.or_else(|| sht.area_of(feet));
                    if self.walk_sweep(area, feet, side, narrow) != Some(super::sweep::Sweep::Clear) {
                        return false;
                    }
                    let [dx, dz] = original_ai::wedge_middle(point);
                    let ahead = [side[0] + original_ai::PEEK * dx, side[1], side[2] + original_ai::PEEK * dz];
                    let there = area.map(|a| sht.step_area(a, feet, side));
                    self.walk_sweep(there, side, ahead, narrow) != Some(super::sweep::Sweep::Blocked)
                };
                let next = mind.cover_point.and_then(|id| self.cover_of(id)).map(|point| {
                    let spots = if exact { original_ai::peek_spots_from(&point, feet) } else { original_ai::peek_spots(&point) };
                    original_ai::peek_tick(peek, &point, spots, feet, now, now - since, gesturing, |s| clear(&point, s))
                });
                mind.heard_steps.pop();
                match next {
                    Some(original_ai::PeekNext::Go(peek)) => {
                        match peek {
                            original_ai::Peek::Out(s) | original_ai::Peek::Back(s) if mind.path.is_empty() => {
                                let to = if matches!(peek, original_ai::Peek::Out(_)) { s } else { mind.cover_point.and_then(|id| self.cover_of(id)).map_or(s, |p| p.at) };
                                mind.path = vec![(to, None)];
                            }
                            original_ai::Peek::Look(_) if !gesturing => {
                                let u = self.reaction_draw();
                                self.npcs[i].gesture = Some((original_ai::look_around_motion(Alertness::Ready, low, u), now));
                            }
                            _ => {}
                        }
                        mind.heard_steps.push(HeardStep::EngageFromCover { at, peek, since });
                    }
                    _ => mind.heard_steps.push(HeardStep::EngageEnemy { at, since: now, looked: None, asked: false, way: true }),
                }
            }
            // Under `Sim::lost_enemy_zones` the step has a way of its own or none: a way, to where it goes after a threat
            // from its cover, it runs while 200 or more from there, and in the first 3 s when nearer too; with none it
            // stands until those 3 s are over. It gives no look, and waits only for a look it is giving already, at
            // most 15 s from its start
            HeardStep::EngageEnemy { at, since, looked, asked, way } if self.lost_enemy_zones => {
                let elapsed = now - since;
                let (mut asked, mut way) = (asked, way);
                let far = super::dist3(feet, at) >= original_ai::ENGAGE_NEAR;
                let stays = elapsed <= original_ai::ENGAGE_RUN || way && far;
                if stays && way {
                    if !asked {
                        // Not had in the first 3 s, the search is made all the same: others who ask every tick must
                        // not keep him waiting for ever
                        let mut own = 1;
                        let budget = if elapsed > original_ai::ENGAGE_RUN { &mut own } else { &mut *searches };
                        asked = self.reaction_way(mind, e, at, budget);
                    }
                    // The way is walked once
                    way = !(asked && mind.path.is_empty());
                }
                if !(stays && way) {
                    mind.path.clear();
                }
                let goes_on = elapsed <= original_ai::ENGAGE_RUN || way && far;
                mind.heard_steps.pop();
                let looking = self.gesturing(i, now) && self.npcs[i].gesture.is_some_and(|(m, _)| original_ai::is_look_around(m));
                if goes_on || looking && elapsed <= original_ai::ENGAGE_MAX {
                    mind.heard_steps.push(HeardStep::EngageEnemy { at, since, looked, asked, way });
                }
            }
            // Before it: it runs at the threat while 200 or more from it with a step left of its plan, or for
            // its first 3 s; then gives a ready look, at most 15 s in all
            HeardStep::EngageEnemy { at, since, looked, asked, way } => {
                let elapsed = now - since;
                let far = super::dist3(feet, at) >= original_ai::ENGAGE_NEAR && mind.has_next_step();
                let mut asked = asked;
                let mut looked = looked;
                let mut moving = looked.is_none() && (far || elapsed < original_ai::ENGAGE_RUN);
                if moving && !asked {
                    asked = self.reaction_way(mind, e, at, searches);
                }
                moving &= !(asked && mind.path.is_empty());
                let mut done = false;
                if !moving {
                    mind.path.clear();
                    if looked.is_none() {
                        let u = self.reaction_draw();
                        self.npcs[i].gesture = Some((original_ai::look_around_motion(Alertness::Ready, low, u), now));
                        looked = Some(now);
                    }
                    done = !self.gesturing(i, now);
                }
                mind.heard_steps.pop();
                if !done && elapsed <= original_ai::ENGAGE_MAX {
                    mind.heard_steps.push(HeardStep::EngageEnemy { at, since, looked, asked, way });
                }
            }
            // It runs to see, testing its line there every second: there when in sight, within 200
            // or at the end of its way; then it faces it and waits
            HeardStep::Investigate { at, who, last_test, asked, slot } => {
                let (mut at, mut who, mut last_test, mut asked, mut slot) = (at, who, last_test, asked, slot);
                // With `Sim::advance_retarget` it turns each tick to a better threat it remembers in an area of its team's
                // zones (`retarget`)
                if self.advance_retarget {
                    if let Some(HeardStep::Investigate { at: a, who: w, last_test: l, asked: q, slot: s }) = retarget(top, mind, now, |m, area| self.area_in_team_zones(m, area)) {
                        (at, who, last_test, asked, slot) = (a, w, l, q, s);
                        ev.push(super::Event::Log(format!("t={now:.2} character {i} goes to see ({:.0}, {:.0}, {:.0}) now, level {}", at[0], at[1], at[2], slot.1)));
                    }
                }
                // Under `Sim::lost_enemy_zones` he goes to the place he knows, and turns to the man where he now is only
                // there; before, he went after him
                let live = self.investigate_goal(who, at);
                let goal = if self.lost_enemy_zones { at } else { live };
                let near = super::dist3(feet, goal) < original_ai::INVESTIGATE_NEAR;
                let mut in_sight = false;
                if now - last_test > original_ai::INVESTIGATE_LINE_EVERY {
                    last_test = now;
                    in_sight = self.own_look(super::Shooter::Character(i), e.eye, goal, &[]).unwrap_or_else(|| {
                        self.sight_clear(e.eye, e.sight_rooms, goal, &self.line_rooms(goal, None)) && self.own_round_reaches(super::Shooter::Character(i), e.eye, goal, &[])
                    });
                }
                if !asked && !near && !in_sight {
                    asked = self.reaction_way(mind, e, goal, searches);
                }
                mind.heard_steps.pop();
                if near || in_sight || (asked && mind.path.is_empty()) {
                    mind.path.clear();
                    // Then it patrols: the room of the place it came to see, under its wait, and its
                    // zones for good when nothing else is left to it
                    if self.patrols_as_original() {
                        if mind.heard_steps.is_empty() && mind.patrol.is_empty() && !mind.has_next_step() {
                            mind.patrol.push(Patrol::Zones);
                        }
                        if let Some((room, _)) = self.sht.as_ref().and_then(|s| original_ai::area_of(s, at)) {
                            mind.patrol.push(Patrol::Room { room, started: false });
                        }
                    }
                    let glance_at = now + self.reaction_between(original_ai::WAIT_GLANCE_FIRST);
                    mind.heard_steps.push(HeardStep::Wait { until: now + original_ai::INVESTIGATE_WAIT, face: Some(live), heading: None, glance_at });
                    ev.push(super::Event::Log(format!("t={now:.2} character {i} is there to see ({:.0}, {:.0}, {:.0})", goal[0], goal[1], goal[2])));
                } else {
                    mind.heard_steps.push(HeardStep::Investigate { at, who, last_test, asked, slot });
                }
            }
            // It stands where it is, turned to what it came to see, glancing round, for the wait
            HeardStep::Wait { until, face, heading, glance_at } => {
                mind.path.clear();
                if let Some(to) = face.map(bearing).or(heading) {
                    yaw = turn_toward(yaw, to, step);
                }
                let mut glance_at = glance_at;
                if now >= glance_at && !self.gesturing(i, now) {
                    let u = self.reaction_draw();
                    self.npcs[i].gesture = Some((original_ai::look_around_motion(mind.alertness, low, u), now));
                    glance_at = now + self.reaction_between(original_ai::WAIT_GLANCE);
                }
                mind.heard_steps.pop();
                if now < until {
                    mind.heard_steps.push(HeardStep::Wait { until, face, heading, glance_at });
                }
            }
        }
        let npc = &mut self.npcs[i];
        (npc.yaw, npc.stance) = (yaw, stance);
    }
}

// ---- The patrols (`Sim::patrols_as_original`) ----

/// A step of a terrorist's patrol, as the original's patrols go (`Sim::patrols_as_original`). They
/// are kept as a stack, `Mind::patrol`: the last runs. A step that sends it round puts its parts
/// over itself the first time it runs, and is done when they are; the zones' patrol never is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Patrol {
    /// Round its team's zones for good: whenever nothing is over it, a patrol of each zone, from a
    /// random one; with no zones, of the room it stands in
    Zones,
    /// Round the rooms of zone `zone`, from a random one
    Zone { zone: u32, started: bool },
    /// Round the areas of a room (its place among the level's `.sht` rooms), its own area first
    Room { room: u32, started: bool },
    /// Visits to the path points of an area of a room: how many it has made, and its last three
    /// `stood` is the area he stood in at this step's think before (at first: when the room's patrol began)
    Area { room: u32, area: u32, visits: u32, last: [Option<u32>; 3], stood: Option<(u32, u32)> },
    /// Walking to `to`; whether it has its way there, and whether that is a path found round what blocks the straight way
    MoveTo { to: V3, asked: bool, found: bool },
    /// Standing until `until`, glancing round; when it next glances
    Wait { until: f32, glance_at: f32 },
}

/// The most steps of a patrol gone through in a tick, as the original runs at most ten steps of a
/// plan a tick
const PATROL_STEPS_PER_TICK: usize = 10;

/// A terrorist's patrol walk set aside (something else took it over): it asks for it again, also when it stands at a
/// stop on the way
fn patrol_lost_way(mind: &mut Mind) {
    mind.kept_way.clear();
    if let Some(Patrol::MoveTo { asked, .. }) = mind.patrol.iter_mut().rev().find(|p| !matches!(p, Patrol::Wait { .. })) {
        *asked = false;
    }
}

impl super::Sim {
    /// Whether the terrorists patrol as the original's do: with `heard_reaction`, unless our patrol
    /// to the rooms' centres (`room_centre_patrol`, an enhanced setting) stands in for it
    pub fn patrols_as_original(&self) -> bool {
        self.heard_reaction && !self.room_centre_patrol
    }

    /// The place among the level's `.sht` rooms of the room numbered `number`, as a mission's zones
    /// name rooms
    fn sht_room(&self, number: u32) -> Option<u32> {
        self.sht.as_ref()?.rooms.iter().position(|r| r.number() == Some(number)).map(|r| r as u32)
    }

    /// A patrol's random start among `n`, drawn as the reaction's draws are
    fn patrol_start(&mut self, n: usize) -> usize {
        if n < 2 {
            return 0;
        }
        let u = self.reaction_draw();
        original_ai::draw_start(n, u)
    }

    /// A walk for a patrolling terrorist standing at `feet` in `rooms` to `to`, at its plan's gait.
    /// Whether one was found.
    fn patrol_way(&mut self, mind: &mut Mind, feet: V3, rooms: &[u32], to: V3) -> bool {
        let there = self.visibility.player_rooms(&self.level, to, None);
        let floor = super::nav::Grid::floor(&self.world, to, &there);
        let there = floor.map(|to| self.world.floor_rooms(to)).unwrap_or(there);
        mind.path = floor.and_then(|to| self.nav.as_ref()?.path(&self.world, feet, rooms, to, &there, &self.blocked_portals)).unwrap_or_default();
        (mind.errand, mind.seek_until, mind.gait) = (None, None, mind.plan_gait().0);
        !mind.path.is_empty()
    }

    /// The area terrorist `i`, standing at `feet`, is in
    fn area_under(&self, i: usize, feet: V3) -> Option<(u32, u32)> {
        let followed = self.npcs[i].walk_rooms.area().map(|(r, a)| (r as u32, a as u32));
        followed.or_else(|| self.sht.as_ref().and_then(|s| original_ai::area_of(s, feet)))
    }

    /// Terrorist `i`'s area patrol, each tick it runs (`Sim::lost_enemy_zones`): on his way to a point, unless by a found
    /// path, or waiting on it, a man who is in another area than at the tick before stands 2.5 s, with a look round
    fn stop_at_a_new_area(&mut self, i: usize, mind: &mut Mind, feet: V3, now: f32) {
        if !matches!(mind.patrol.last(), Some(Patrol::MoveTo { .. } | Patrol::Wait { .. })) {
            return;
        }
        let searches = matches!(mind.patrol.last(), Some(Patrol::MoveTo { asked: true, found: true, .. }));
        let here = self.area_under(i, feet);
        let Some(Patrol::Area { stood, .. }) = mind.patrol.iter_mut().rev().find(|p| matches!(p, Patrol::Area { .. })) else { return };
        let moved = here.is_some() && *stood != here;
        *stood = here.or(*stood);
        if moved && !searches {
            // He goes on by the way he had: a new one might lead back over the border he has just crossed
            if !mind.path.is_empty() {
                mind.kept_way = std::mem::take(&mut mind.path);
            }
            let glance_at = now + self.reaction_between(original_ai::WAIT_GLANCE_FIRST);
            mind.patrol.push(Patrol::Wait { until: now + original_ai::PATROL_WAIT, glance_at });
        }
    }

    /// Terrorist `i`'s patrol, standing at `feet` in `rooms`, each tick it has one. When it has
    /// something else to do (`busy`) its walk is set aside, to be asked for again. Else the steps on
    /// top run, up to ten a tick, until one walks or waits:
    /// - the zones' patrol puts a patrol of each of its team's zones over itself, from a random one,
    ///   or with no zones a patrol of the room it stands in (once a tick at most);
    /// - a zone's patrol, a patrol of each of the zone's rooms, from a random one;
    /// - a room's patrol, a patrol of each of the room's areas, from a random one, its own area
    ///   (when it stands in the room) last, so first;
    /// - an area's patrol, until it has made as many visits as the area has path points, four at
    ///   most: a walk to the next point (`original_ai::next_patrol_point`) and over it, when the
    ///   walk sweep finds the way there clear, a wait of 2.5 s;
    /// - a walk, to the point by our walking grid; done when there, or with no way there;
    /// - a wait, standing, glancing round.
    #[allow(clippy::too_many_arguments)]
    fn patrol_tick(&mut self, i: usize, mind: &mut Mind, feet: V3, rooms: &[u32], now: f32, busy: bool, searches: &mut usize, ev: &mut Vec<super::Event>) {
        if busy {
            patrol_lost_way(mind);
            return;
        }
        if self.lost_enemy_zones {
            self.stop_at_a_new_area(i, mind, feet, now);
        }
        let mut refilled = false;
        for _ in 0..PATROL_STEPS_PER_TICK {
            let Some(&top) = mind.patrol.last() else { return };
            match top {
                Patrol::Zones => {
                    // Nothing to patrol by on a level without its file
                    if refilled || self.sht.is_none() {
                        return;
                    }
                    refilled = true;
                    if mind.zones.is_empty() {
                        let Some((room, _)) = self.sht.as_ref().and_then(|s| original_ai::area_of(s, feet)) else { return };
                        mind.patrol.push(Patrol::Room { room, started: false });
                    } else {
                        let zones = mind.zones.clone();
                        let start = self.patrol_start(zones.len());
                        mind.patrol.extend(original_ai::round_from(zones.len(), start).map(|k| Patrol::Zone { zone: zones[k], started: false }));
                    }
                }
                Patrol::Zone { started: true, .. } | Patrol::Room { started: true, .. } => {
                    mind.patrol.pop();
                }
                Patrol::Zone { zone, started: false } => {
                    *mind.patrol.last_mut().unwrap() = Patrol::Zone { zone, started: true };
                    let numbers = mind.orders.zones.get(&zone).cloned().unwrap_or_default();
                    let rooms: Vec<u32> = numbers.into_iter().filter_map(|n| self.sht_room(n)).collect();
                    let start = self.patrol_start(rooms.len());
                    mind.patrol.extend(original_ai::round_from(rooms.len(), start).map(|k| Patrol::Room { room: rooms[k], started: false }));
                }
                Patrol::Room { room, started: false } => {
                    *mind.patrol.last_mut().unwrap() = Patrol::Room { room, started: true };
                    let areas = self.sht.as_ref().and_then(|s| s.rooms.get(room as usize)).map_or(0, |r| r.areas.len());
                    let own = self.sht.as_ref().and_then(|s| original_ai::area_of(s, feet)).filter(|a| a.0 == room).map(|a| a.1 as usize);
                    let start = self.patrol_start(areas);
                    let stood = self.area_under(i, feet);
                    mind.patrol.extend(original_ai::room_patrol_order(areas, start, own).into_iter().map(|a| Patrol::Area { room, area: a as u32, visits: 0, last: [None; 3], stood }));
                    if let Some(name) = self.sht.as_ref().and_then(|s| s.rooms.get(room as usize)).map(|r| r.name.clone()) {
                        ev.push(super::Event::Log(format!("t={now:.2} character {i} patrols room {name}")));
                    }
                }
                Patrol::Area { room, area, visits, last, stood } => {
                    let points: Vec<V3> = self.sht.as_ref().and_then(|s| s.rooms.get(room as usize)?.areas.get(area as usize))
                        .map_or(Vec::new(), |a| a.nodes.iter().map(|n| n.pos).collect());
                    if visits as usize >= original_ai::patrol_visits(points.len()) {
                        mind.patrol.pop();
                        continue;
                    }
                    let start = self.patrol_start(points.len());
                    let Some(k) = original_ai::next_patrol_point(&points, feet, start, &last) else {
                        mind.patrol.pop();
                        continue;
                    };
                    *mind.patrol.last_mut().unwrap() = Patrol::Area { room, area, visits: visits + 1, last: [Some(k as u32), last[0], last[1]], stood };
                    let to = points[k];
                    mind.patrol.push(Patrol::MoveTo { to, asked: false, found: false });
                    // Under the walk sweep's rule of version 102 it waits where the way there is blocked
                    // (a ledge on the way is no block), swept from its own area; before, where it was clear
                    let swept = self.walk_sweep(self.npcs[i].walk_rooms.area(), feet, to, super::sweep::RADIUS);
                    let waits = if self.walk_sweep { swept == Some(super::sweep::Sweep::Blocked) } else { swept.is_some_and(|w| w.clear()) };
                    if waits {
                        let glance_at = now + self.reaction_between(original_ai::WAIT_GLANCE_FIRST);
                        mind.patrol.push(Patrol::Wait { until: now + original_ai::PATROL_WAIT, glance_at });
                    }
                }
                Patrol::MoveTo { to, asked: false, .. } => {
                    mind.kept_way.clear();
                    if *searches == 0 {
                        return;
                    }
                    *searches -= 1;
                    if self.patrol_way(mind, feet, rooms, to) {
                        // The straight way is tried a little narrower than the body, as a walk tries it
                        let found = self.walk_sweep(self.npcs[i].walk_rooms.area(), feet, to, original_ai::PEEK_SWEEP * super::sweep::RADIUS) == Some(super::sweep::Sweep::Blocked);
                        *mind.patrol.last_mut().unwrap() = Patrol::MoveTo { to, asked: true, found };
                        return;
                    }
                    // No way there: on to the next
                    mind.patrol.pop();
                }
                Patrol::MoveTo { asked: true, .. } => {
                    if mind.path.is_empty() {
                        mind.path = std::mem::take(&mut mind.kept_way);
                    }
                    if !mind.path.is_empty() {
                        return;
                    }
                    mind.patrol.pop();
                }
                Patrol::Wait { until, glance_at } => {
                    mind.path.clear();
                    if now >= until {
                        mind.patrol.pop();
                        continue;
                    }
                    let mut glance_at = glance_at;
                    if now >= glance_at && !self.gesturing(i, now) {
                        let u = self.reaction_draw();
                        let low = kneels(self.npcs[i].stance);
                        self.npcs[i].gesture = Some((original_ai::look_around_motion(mind.alertness, low, u), now));
                        glance_at = now + self.reaction_between(original_ai::WAIT_GLANCE);
                    }
                    *mind.patrol.last_mut().unwrap() = Patrol::Wait { until, glance_at };
                    return;
                }
            }
        }
    }
}

impl super::Sim {
    /// A line about each terrorist for the debug dump: where it is and faces, what it knows and
    /// is doing, and whether it could see player `slot` now
    pub fn terrorist_report(&self, slot: usize) -> Vec<String> {
        let now = self.time;
        let params = self.world.params();
        let player = self.players.get(slot).filter(|p| p.active);
        let theirs = player.map(|p| self.line_rooms(p.player.pos, p.current_room)).unwrap_or_default();
        self.npcs.iter().enumerate().filter_map(|(i, n)| {
            let m = n.mind.as_ref()?;
            let feet = [n.pos[0], n.floor, n.pos[2]];
            let rooms = self.line_rooms(feet, None);
            let eye = self.npc_eye(n);
            let mut t = format!("#{i} team {}: ", m.team);
            if n.health.is_dead() {
                t += &format!("dead at ({:.0}, {:.0}, {:.0})", feet[0], feet[1], feet[2]);
                return Some(t);
            }
            let (s, c) = n.yaw.to_radians().sin_cos();
            t += &format!("at ({:.0}, {:.0}, {:.0}) rooms {rooms:?}, yaw {:.0} facing ({s:.2}, 0, {c:.2}), {:?}, hp {:.0} {:?}",
                feet[0], feet[1], feet[2], n.yaw, n.stance, n.health.hp, n.health.state);
            if let Some(p) = player {
                let body = [p.player.pos[0], p.player.pos[1] + 0.65 * params.body_height(p.player.crouched), p.player.pos[2]];
                let head = [p.player.pos[0], p.player.pos[1] + 0.94 * params.body_height(p.player.crouched), p.player.pos[2]];
                let clear = |to| self.sight_by(super::Shooter::Character(i), eye, &rooms, to, &theirs);
                t += &format!("\n    you: {:.0} units away, in its view {}, clear line to body {} head {}",
                    super::dist3(eye, body), m.could_see(eye, n.yaw, body, 1.0), clear(body), clear(head));
            }
            let active = m.active.and_then(|k| m.orders.reactions.get(k)).map_or("its plan", |r| r.name.as_str());
            t += &format!("\n    {:?}, awareness {}, threat {:?}, following {active} ({:?}, {:?}), step {}",
                m.alertness, m.awareness, m.threat, m.plan().roe, m.plan().speed, m.step);
            for k in &m.known {
                t += &format!("\n    knows of {:?} {:?} at ({:.0}, {:.0}, {:.0}) {:.1}s ago", k.sign, k.who, k.at[0], k.at[1], k.at[2], now - k.since);
            }
            t += &format!("\n    target {:?}, last seen {:.1}s ago, aiming {}, ammo {}/{} and {} magazines{}",
                m.target, now - m.seen_at, n.aiming, m.ammo, m.magazine, m.magazines, if m.reload_until.is_some() { ", reloading" } else { "" });
            if m.sidearm.is_some() {
                t += ", and a sidearm";
            }
            if let Some(spent) = m.spent {
                t += &format!(", nothing left to fire ({spent:?})");
            }
            if let Some(left) = m.stunned_for(now) {
                t += &format!(", {} for {left:.1}s more", if m.stun_level == 2 { "DAZED" } else { "STUNNED" });
            }
            if self.fear_and_stealth {
                t += &format!("\n    fear {:.1}, level {} ({:?})", m.fear.amount, m.fear.level, original_ai::fear_band(m.fear.level));
            }
            if self.fear_reactions {
                if let Some(p) = &m.panic {
                    t += &format!(", PANICKING at level {}", p.level);
                }
                if let Some(r) = m.running() {
                    t += &format!(", running to ({:.0}, {:.0}, {:.0}){}", r.to[0], r.to[1], r.to[2], if r.there.is_some() { ", there" } else { "" });
                }
            }
            if let Some((at, when)) = m.heard {
                t += &format!("\n    heard something at ({:.0}, {:.0}, {:.0}) {:.1}s ago", at[0], at[1], at[2], now - when);
            }
            if let Some(&(next, door)) = m.path.first() {
                let end = m.path.last().map_or(next, |w| w.0);
                t += &format!("\n    walking ({:?}) {} points to ({:.0}, {:.0}, {:.0}), next ({:.0}, {:.0}, {:.0}){}",
                    m.gait, m.path.len(), end[0], end[1], end[2], next[0], next[1], next[2],
                    door.map_or(String::new(), |p| format!(" through doorway {}", self.level.portals()[p as usize].name)));
            }
            for line in self.stuck_lines(i) {
                t += "\n";
                t += &line;
            }
            Some(t)
        }).collect()
    }
}

/// How a terrorist waiting in `stance` raises its weapon to aim: with the original's motion for
/// standing up with it, from leaning or slouching, or else easing into aiming over
/// `RAISE_SECONDS`; and how long that takes, by `frames` of each motion
pub fn raise(stance: Option<Stance>, frames: impl Fn(&str) -> f32) -> (Option<&'static str>, f32) {
    let motion = match stance {
        Some(Stance::Lean) => Some(RAISE_MOTIONS[0]),
        Some(Stance::Slouch) => Some(RAISE_MOTIONS[1]),
        _ => None,
    };
    (motion, motion.map_or(RAISE_SECONDS, |m| frames(m) / 30.0))
}

/// How wide and far one sees at `alertness` where the mission's sight is `sight`: the cone's
/// half-angle, in radians, and how far. Bored, Ready and Alert see 0.6, 0.8 and all of the
/// mission's distance, in that much of the normal view's half-angle.
pub fn view_of(alertness: Alertness, sight: f32) -> (f32, f32) {
    let k = match alertness {
        Alertness::Bored => 0.6,
        Alertness::Ready => 0.8,
        Alertness::Alert => 1.0,
    };
    ((k * NORMAL_VIEW / 2.0).to_radians(), sight * k)
}

/// `view_of` through a scope that magnifies `zoom` times: as many times as far, in the alertness's share of the
/// half-angle the scope shows
pub fn view_through(alertness: Alertness, sight: f32, zoom: f32) -> (f32, f32) {
    let (half, range) = view_of(alertness, sight);
    if zoom <= 1.0 {
        return (half, range);
    }
    let normal = (NORMAL_VIEW / 2.0).to_radians();
    (half / normal * (normal.tan() / zoom).atan(), range * zoom)
}

/// Whether a point `to` is in the view of one facing `yaw` degrees from `eye`: no further than
/// `range`, and inside the cone of half-angle `half` however near (no `CLOSE` exception), as the
/// original notices a grenade
pub fn in_view(half: f32, range: f32, eye: V3, yaw: f32, to: V3) -> bool {
    let d = [to[0] - eye[0], to[1] - eye[1], to[2] - eye[2]];
    let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if dist > range || dist < 1e-3 {
        return false;
    }
    let facing = [yaw.to_radians().sin(), 0.0, yaw.to_radians().cos()];
    (d[0] * facing[0] + d[2] * facing[2]) / dist >= half.cos()
}

/// Whether one with the view `half` (half-angle, radians) and `range`, eyes at `eye` facing `yaw`
/// degrees, sees the point `to`, a target as `visible` as it is (the range is multiplied by it),
/// leaving out whether anything is in the way. Within `CLOSE` whichever way they face; never
/// further than the range.
pub fn sees(half: f32, range: f32, eye: V3, yaw: f32, to: V3, visible: f32) -> bool {
    sees_along(half, range, eye, [yaw.to_radians().sin(), 0.0, yaw.to_radians().cos()], to, visible)
}

/// `sees` for one who looks along `look`, a unit vector, which may point up or down
pub fn sees_along(half: f32, range: f32, eye: V3, look: V3, to: V3, visible: f32) -> bool {
    let d = [to[0] - eye[0], to[1] - eye[1], to[2] - eye[2]];
    let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if dist > range * visible {
        return false;
    }
    if dist <= CLOSE {
        return true;
    }
    let along = (d[0] * look[0] + d[1] * look[1] + d[2] * look[2]) / dist.max(1e-6);
    along >= half.cos()
}

/// How visible a player is: 0.7 crouched, else 1, and 1.2 times that while they move. (The
/// original also counts turning on the spot as moving, and dims a character in the dark; ours
/// knows neither here, so a turning player counts as still and everyone as lit.)
pub fn visibility(crouched: bool, moving: bool) -> f32 {
    (if crouched { 0.7 } else { 1.0 }) * if moving { 1.2 } else { 1.0 }
}

/// Where a terrorist aims at a player it sees, with `Sim::closed_head_aim`, and whether it may fire there: the head when
/// it may aim at it (`head_ok`) and, with `aim_at_seen_part` (`seen_part`), the head shows; else the chest, when it
/// shows or without that rule. With the rule, when only the head shows and it may not aim there yet, it holds its aim
/// on the head and does not fire.
pub fn closed_aim_point(head: V3, body: V3, head_shows: bool, body_shows: bool, head_ok: bool, seen_part: bool) -> (V3, bool) {
    if head_ok && (head_shows || !seen_part) {
        (head, true)
    } else if body_shows || !seen_part {
        (body, true)
    } else {
        (head, false)
    }
}

/// How much further a terrorist sees by how it stands and moves. The original sees 1.2 times
/// as far crouched and 0.7 times running, but which of our stances count as its crouching and
/// which of its ways of moving count as running is not known; neutral, 1. It multiplies how
/// visible what it looks at is.
pub fn sight_factor(stance: Option<Stance>, running: bool) -> f32 {
    let _ = (stance, running);
    1.0
}

/// How much further a terrorist sees by how it stands and moves, as the original has it: 1.2
/// times as far in a posture below standing (kneeling, cowering, sitting, squatting), and 0.7
/// times running; both multiply. Its walking gait stays 1 (what the original counts it as is
/// not known). Used only with `Sim::original_brain`; `sight_factor` is for older recordings.
pub fn sight_factor_original(stance: Option<Stance>, running: bool) -> f32 {
    let low = matches!(stance, Some(Stance::Kneel | Stance::Cower | Stance::Sit | Stance::Squat));
    (if low { 1.2 } else { 1.0 }) * if running { 0.7 } else { 1.0 }
}

/// Which of the players a terrorist seen in full takes as its aim target, as the original
/// does: the one it has while it stays inside the aim cone (`AIM_CONE` either side of where it
/// faces, `yaw` degrees), else the nearest inside the cone. With none inside the cone it keeps
/// the one it has, else takes the nearest, so that it turns toward them. `sees` is each player's
/// slot, aim point and distance.
pub fn aim_target(sees: &[(usize, V3, f32)], held: Option<usize>, eye: V3, yaw: f32) -> Option<(usize, V3, f32)> {
    let inside = |s: &&(usize, V3, f32)| facing(yaw, (s.1[0] - eye[0]).atan2(s.1[2] - eye[2]).to_degrees());
    let nearest = |a: &&(usize, V3, f32), b: &&(usize, V3, f32)| a.2.total_cmp(&b.2);
    sees.iter().filter(inside).find(|s| held == Some(s.0))
        .or_else(|| sees.iter().filter(inside).min_by(nearest))
        .or_else(|| sees.iter().find(|s| held == Some(s.0)))
        .or_else(|| sees.iter().min_by(nearest))
        .copied()
}

/// The team of `o` and whom he fights, when he is up and fights someone
fn claim_of(o: &crate::sim::characters::Npc) -> Option<(usize, usize)> {
    let m = o.mind.as_ref().filter(|m| o.in_play() && !o.health.is_dead() && !m.surrendered())?;
    Some((m.team, m.target.or(m.prey.map(|v| HOSTAGE_WHO + v))?))
}

/// Which enemy a terrorist fights, as the original's (`Sim::shared_targets`): `last`, the one he fought, while he sees him
/// in full (`seen`); else the first of his threat slots, in slot order (`slots`), with a man seen in full whom no teammate
/// fights (`claimed`); else the last slot with one seen. Distance is not asked
pub fn fought_target(seen: &[usize], slots: &[usize], last: Option<usize>, claimed: &[usize]) -> Option<usize> {
    let listed = || slots.iter().copied().filter(|w| seen.contains(w));
    last.filter(|w| seen.contains(w)).or_else(|| listed().find(|w| !claimed.contains(w))).or_else(|| listed().last())
}

/// Which man his gun is on, as the original's (`Sim::shared_targets`): the one it is on while he is in the sighting list
/// (`listed`: who and where) and inside the aim cone, else the nearest seen in full (`full`) inside the cone, else no one
pub fn gun_target(full: &[(usize, V3, f32)], listed: &[(usize, V3)], held: Option<usize>, eye: V3, yaw: f32) -> Option<usize> {
    let inside = |at: V3| facing(yaw, (at[0] - eye[0]).atan2(at[2] - eye[2]).to_degrees());
    held.filter(|&w| listed.iter().any(|&(k, at)| k == w && inside(at)))
        .or_else(|| full.iter().filter(|s| inside(s.1)).min_by(|a, b| a.2.total_cmp(&b.2)).map(|s| s.0))
}

/// Whether a stance aims kneeling
pub fn kneels(stance: Option<Stance>) -> bool {
    matches!(stance, Some(Stance::Squat | Stance::Kneel))
}

/// Turn `yaw` toward `want` (degrees) by at most `step`, the long way never
pub fn turn_toward(yaw: f32, want: f32, step: f32) -> f32 {
    let off = (want - yaw + 540.0).rem_euclid(360.0) - 180.0;
    (yaw + off.clamp(-step, step)).rem_euclid(360.0)
}

/// Whether `yaw` is within `AIM_CONE` of `want`, both in degrees
pub fn facing(yaw: f32, want: f32) -> bool {
    ((want - yaw + 540.0).rem_euclid(360.0) - 180.0).abs() <= AIM_CONE
}

/// The unit aim `want` held to `limit` degrees up and down, and whether it had to be
fn held_aim(want: V3, limit: f32) -> (V3, bool) {
    let pitch = want[1].clamp(-1.0, 1.0).asin();
    if limit >= super::FREE_LOOK_LIMIT || pitch.abs() <= limit.to_radians() {
        return (want, false);
    }
    let (sin, cos) = limit.to_radians().copysign(pitch).sin_cos();
    let flat = cos / want[0].hypot(want[2]).max(1e-6);
    ([want[0] * flat, sin, want[2] * flat], true)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sim::aim::MP5K;

    /// A terrorist on its way at `gait`
    pub(crate) fn going(gait: Gait) -> Mind {
        Mind { gait, ..mind(Alertness::Bored) }
    }

    pub(crate) fn mind(alertness: Alertness) -> Mind {
        Mind::new(alertness, 0.25, 0.3, 4000.0, MP5K, 30, 5)
    }

    #[test]
    fn the_normal_view_is_1_8_radians_wide() {
        assert!((NORMAL_VIEW.to_radians() - 1.8).abs() < 1e-5, "{NORMAL_VIEW}");
    }

    #[test]
    fn a_bored_terrorist_sees_0_6_of_the_distance_in_0_6_of_the_cone() {
        // Bored 0.6, Ready 0.8, Alert 1: the cone's half-angle is that much of half the view,
        // and the reach that much of the mission's distance
        for (alertness, k) in [(Alertness::Bored, 0.6), (Alertness::Ready, 0.8), (Alertness::Alert, 1.0)] {
            let (half, range) = mind(alertness).view();
            assert!((half - k * 0.9).abs() < 1e-5, "{alertness:?} {half}");
            assert!((range - k * 4000.0).abs() < 0.5, "{alertness:?} {range}");
        }
        // So a bored one misses what an alert one sees, further off and further aside
        let (bored, alert) = (mind(Alertness::Bored), mind(Alertness::Alert));
        let far = [0.0, 0.0, 3000.0];
        assert!(alert.could_see([0.0; 3], 0.0, far, 1.0) && !bored.could_see([0.0; 3], 0.0, far, 1.0));
        let aside = [1000.0 * 35f32.to_radians().sin(), 0.0, 1000.0 * 35f32.to_radians().cos()];
        assert!(alert.could_see([0.0; 3], 0.0, aside, 1.0) && !bored.could_see([0.0; 3], 0.0, aside, 1.0));
        // Crouched players are seen less far
        assert!(!alert.could_see([0.0; 3], 0.0, [0.0, 0.0, 3000.0], 0.7));
    }

    #[test]
    fn close_by_a_terrorist_sees_whichever_way_it_faces_out_to_250() {
        let m = mind(Alertness::Bored);
        assert!(m.could_see([0.0; 3], 0.0, [0.0, 0.0, -249.0], 1.0));
        assert!(!m.could_see([0.0; 3], 0.0, [0.0, 0.0, -251.0], 1.0));
    }

    #[test]
    fn a_moving_player_is_seen_1_2_times_as_far_and_a_crouched_one_0_7() {
        assert_eq!(visibility(false, false), 1.0);
        assert!((visibility(false, true) - 1.2).abs() < 1e-6);
        assert!((visibility(true, false) - 0.7).abs() < 1e-6);
        assert!((visibility(true, true) - 0.84).abs() < 1e-6);
    }

    #[test]
    fn a_terrorists_own_stance_and_gait_are_neutral_to_its_sight_while_unknown() {
        for stance in [Stance::Kneel, Stance::Cower, Stance::Sit, Stance::Squat, Stance::Stand, Stance::Lean, Stance::SitInChair, Stance::Slouch] {
            for running in [false, true] {
                assert_eq!(sight_factor(Some(stance), running), 1.0, "{stance:?} {running}");
            }
        }
    }

    #[test]
    fn close_by_the_range_still_applies() {
        // Bored, with 300 to see: it sees 180, so a player 200 off is unseen even in front, and
        // one 150 off is seen even behind
        let mut m = mind(Alertness::Bored);
        m.sight = 300.0;
        assert!(!m.could_see([0.0; 3], 0.0, [0.0, 0.0, 200.0], 1.0));
        assert!(!m.could_see([0.0; 3], 0.0, [0.0, 0.0, -200.0], 1.0));
        assert!(m.could_see([0.0; 3], 0.0, [0.0, 0.0, -150.0], 1.0));
    }

    #[test]
    fn a_glimpse_reaches_1_75_times_as_far_as_sight() {
        assert_eq!(GLIMPSE, 1.75);
        // Alert with 4000 to see: seen in full to 4000, glimpsed to 7000
        let m = mind(Alertness::Alert);
        let at = |d: f32| [0.0, 0.0, d];
        assert!(!m.could_see([0.0; 3], 0.0, at(4010.0), 1.0));
        assert!(m.could_see([0.0; 3], 0.0, at(6990.0), GLIMPSE));
        assert!(!m.could_see([0.0; 3], 0.0, at(7010.0), GLIMPSE));
    }

    #[test]
    fn a_tracked_target_out_of_its_view_is_not_kept_in_sight() {
        // It sees the player across the room and takes them as its target
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        wait(&mut sim, 2.0 * crate::sim::TICK);
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target, Some(0));
        // Then it faces away: out of its view, the player is no longer seen, target or not
        let since = sim.time;
        sim.npcs[0].yaw = 0.0;
        wait(&mut sim, 0.5);
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert!(m.seen_at <= since, "seen at {} after {since}", m.seen_at);
    }

    #[test]
    fn an_alert_terrorist_turns_no_faster_than_a_bored_one() {
        // Half a turn a second either way: no faster turn for an alert one is known
        let turned = |alertness| {
            let mut sim = standoff([0.0, 0.0, -230.0], 0.0);
            sim.npcs[0].mind.as_mut().unwrap().alertness = alertness;
            wait(&mut sim, 0.25);
            let yaw = sim.npcs[0].yaw;
            yaw.min(360.0 - yaw)
        };
        let (bored, alert) = (turned(Alertness::Bored), turned(Alertness::Alert));
        assert!(alert <= 0.25 * TURN_RATE + 1.0 && (alert - bored).abs() < 1.0, "{bored} {alert}");
        assert_eq!(TURN_RATE, 180.0);
    }

    #[test]
    fn the_weapon_raise_from_standing_is_neutral_while_unknown() {
        let frames = |_: &str| 36.0;
        assert_eq!(raise(Some(Stance::Stand), frames), (None, 0.0));
        assert_eq!(raise(Some(Stance::Kneel), frames), (None, 0.0));
        // The original's own motions for standing up from leaning and slouching keep their length
        assert_eq!(raise(Some(Stance::Lean), frames), (Some(RAISE_MOTIONS[0]), 36.0 / 30.0));
    }

    #[test]
    fn they_hold_fire_until_the_spread_closes_on_the_target() {
        let mut m = mind(Alertness::Alert);
        m.step_aim(false, false, false, 0.0, 1.0 / 60.0);
        assert!(!m.would_fire(1000.0));
        for _ in 0..60 {
            m.step_aim(false, false, false, 0.0, 1.0 / 60.0);
        }
        assert!(m.would_fire(1000.0));
        // Not at all at the far end of a hall, the spread being too wide there
        assert!(!m.would_fire(40000.0));
    }

    /// A terrorist in the box room at `at`, facing `yaw`, and a player standing still across it
    #[test]
    fn a_threat_is_deadly_while_seen_and_fades_as_the_original_forgets_it() {
        let mut m = mind(Alertness::Bored);
        let feet = [0.0, 0.0, 0.0];
        m.know(Sign::Seen, Some(0), [500.0, 0.0, 0.0], 1.0);
        assert_eq!(m.rate(feet, 1.0), Threat::Deadly);
        // Seen a while ago: Immediate, and forgotten after 40 seconds
        assert_eq!(m.rate(feet, 2.0), Threat::Immediate);
        m.forget(41.0, |_| false);
        assert_eq!(m.rate(feet, 41.0), Threat::Immediate);
        m.forget(41.5, |_| false);
        assert_eq!(m.rate(feet, 41.5), Threat::None);
        // Once the player is gone it is forgotten at once
        m.know(Sign::Seen, Some(0), [500.0, 0.0, 0.0], 50.0);
        m.forget(50.1, |p| p == 0);
        assert!(m.known.is_empty());
        // Heard: Immediate within 2000 units of where it stands, else Distant
        m.know(Sign::Heard, None, [2500.0, 0.0, 0.0], 60.0);
        assert_eq!(m.rate(feet, 60.0), Threat::Distant);
        assert_eq!(m.rate([1000.0, 0.0, 0.0], 60.0), Threat::Immediate);
        // A quiet one is Suspicious, and forgotten after 5 seconds
        let mut m = mind(Alertness::Bored);
        m.know(Sign::Quiet, None, [100.0, 0.0, 0.0], 0.0);
        assert_eq!(m.rate(feet, 0.0), Threat::Suspicious);
        m.forget(5.5, |_| false);
        assert_eq!(m.rate(feet, 5.5), Threat::None);
        // The same threat a little further on is the same one; it keeps five at most
        for k in 0..8 {
            m.know(Sign::Heard, None, [k as f32 * 30.0, 0.0, 0.0], k as f32);
        }
        m.know(Sign::Seen, Some(1), [0.0, 0.0, 900.0], 9.0);
        assert_eq!(m.known.len(), 2);
        for k in 0..6 {
            m.know(Sign::Heard, None, [k as f32 * 1000.0, 0.0, 5000.0], 10.0 + k as f32);
        }
        assert_eq!(m.known.len(), 5);
        assert!(m.known.iter().all(|k| k.since >= 11.0));
    }

    #[test]
    fn with_original_hearing_a_hit_leaves_no_threat_of_the_shooter() {
        for original in [false, true] {
            let mut m = mind(Alertness::Bored);
            m.shot_by(0, [400.0, 0.0, 0.0], 2.0, original);
            // It turns on him either way
            assert_eq!((m.target, m.seen_at), (Some(0), 2.0), "original {original}");
            // Only ours keeps him as a threat
            assert_eq!(m.known.iter().any(|k| k.sign == Sign::Shot && k.who == Some(0)), !original, "original {original}");
        }
    }

    #[test]
    fn with_the_rule_off_memory_is_as_before() {
        let far = |k: usize| [k as f32 * 1000.0, 0.0, 5000.0];
        let feet = [0.0, 0.0, 0.0];
        for original in [false, true] {
            // A full table: a heard step, a quiet sound, three more steps; then another step
            let mut m = mind(Alertness::Bored);
            m.note(Sign::Heard, None, far(0), 0.0, original);
            m.note(Sign::Quiet, None, far(1), 1.0, original);
            for k in 2..5 {
                m.note(Sign::Heard, None, far(k), k as f32, original);
            }
            m.note(Sign::Heard, None, far(9), 4.5, original);
            assert_eq!(m.known.len(), 5);
            let quiet = m.known.iter().any(|k| k.sign == Sign::Quiet);
            let first = m.known.iter().any(|k| k.at == far(0));
            // Without the rule the oldest goes; with it, the lowest level (the quiet one)
            assert_eq!((quiet, first), (!original, original), "original {original}: {:?}", m.known);
            // Each slot's type and level stand for its sign
            assert!(m.known.iter().all(|k| (k.ty, k.level) == k.sign.slot()), "{:?}", m.known);
            // A suspicious one with a step still remembered: without the rule it is bored again
            // after 30 seconds; with it, only once the step is forgotten too
            let mut m = mind(Alertness::Bored);
            m.aware(1, 0.0);
            m.note(Sign::Heard, None, far(3), 0.0, original);
            m.keep_memory(30.5, feet, original, |_| false);
            assert_eq!(m.alertness, if original { Alertness::Ready } else { Alertness::Bored }, "original {original}");
            assert_eq!(m.threat, Threat::Distant);
            m.keep_memory(40.5, feet, original, |_| false);
            assert_eq!((m.alertness, m.threat), (Alertness::Bored, Threat::None), "original {original}");
        }
    }

    #[test]
    fn a_heard_shot_is_remembered_40_seconds_at_any_tick_rate() {
        // A guard alone in the box room, its back to a shot; no one to see
        for dt in [1.0 / 30.0, 1.0 / 240.0] {
            let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
            sim.players[0].active = false;
            sim.original_hearing = true;
            sim.time = 3.0;
            let heard_at = sim.time;
            let mut ev = Vec::new();
            sim.emit([0.0, 50.0, -300.0], hearing::Kind::Gunfire.bit(), hearing::Side::Operative, hearing::GUN_RANGE, None);
            sim.terrorists(dt, &[], &mut ev);
            let slots = |sim: &crate::sim::Sim| sim.npcs[0].mind.as_ref().unwrap().known.iter().map(|k| (k.ty, k.level, k.slot)).collect::<Vec<_>>();
            // Gunfire within 1500 in its own room is a threat of level 3
            assert_eq!(slots(&sim), [(SlotType::Heard, 3, 0)], "dt {dt}");
            let mut forgotten_at = None;
            while sim.time - heard_at < 41.0 {
                sim.time += dt;
                sim.terrorists(dt, &[], &mut ev);
                if forgotten_at.is_none() && slots(&sim).is_empty() {
                    forgotten_at = Some(sim.time - heard_at);
                }
            }
            // Forgotten on the first tick past 40 seconds of game time, whatever the tick
            let t = forgotten_at.expect("never forgotten");
            assert!(t > 40.0 && t <= 40.0 + dt + 1e-3, "dt {dt}: forgotten after {t}");
        }
    }

    /// A sound of `kinds` and `side` at `at`, heard over 300 to 10000 by the original's hearing
    fn sound(at: V3, kinds: u16, side: hearing::Side) -> hearing::Heard {
        hearing::Heard { at, min: 300.0, max: 10000.0, kinds, side, by: None }
    }

    /// A bored guard alone in the box room with the original's hearing, its back to the room, after
    /// it has listened once to `sounds`
    fn listen(sounds: &[hearing::Heard]) -> Mind {
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        sim.players[0].active = false;
        sim.original_hearing = true;
        sim.heard.extend_from_slice(sounds);
        sim.terrorists(crate::sim::TICK, &[], &mut Vec::new());
        sim.npcs[0].mind.clone().unwrap()
    }

    #[test]
    fn a_terrorist_hears_another_terrorists_shot_as_an_alert_but_keeps_no_threat_point() {
        use hearing::{Kind, Side};
        let shot = [0.0, 50.0, -300.0];
        let friend = listen(&[sound(shot, Kind::Gunfire.bit(), Side::Terrorist)]);
        assert_eq!((friend.awareness, friend.alertness), (2, Alertness::Alert));
        assert!(friend.known.is_empty() && friend.heard.is_none(), "{:?}", friend.known);
        // An operative's is a threat where it was fired, level 3 within 1500 in its own room
        let enemy = listen(&[sound(shot, Kind::Gunfire.bit(), Side::Operative)]);
        assert_eq!((enemy.awareness, enemy.alertness), (2, Alertness::Alert));
        assert_eq!(enemy.known.iter().map(|k| (k.ty, k.level, k.at, k.who)).collect::<Vec<_>>(), [(SlotType::Heard, 3, shot, None)]);
        assert_eq!(enemy.heard.map(|h| h.0), Some(shot));
    }

    #[test]
    fn a_noise_that_wakes_a_man_is_noted_once_with_its_maker() {
        use crate::eventlog::{Actor, Trace};
        use hearing::{Kind, Side};
        let noted = |kinds: u16, side: Side, by: Option<usize>, record: bool| {
            let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
            sim.original_hearing = true;
            sim.trace_on = record;
            let at = sim.players[0].player.pos;
            for _ in 0..2 {
                sim.heard.push(hearing::Heard { by, ..sound(at, kinds, side) });
                sim.terrorists(crate::sim::TICK, &[], &mut Vec::new());
            }
            sim.trace.into_iter().filter_map(|t| match t { Trace::Noise { by, kind, woke, .. } => Some((by, kind, woke)), _ => None }).collect::<Vec<_>>()
        };
        // A man of ours is named by where he stands, as the one AI man or player alike
        assert_eq!(noted(Kind::Gunfire.bit(), Side::Operative, None, true), [(Some(Actor::Player(0)), "gunfire", vec![0])]);
        assert_eq!(noted(Kind::Gunfire.bit(), Side::Terrorist, Some(5), true), [(Some(Actor::Npc(5)), "gunfire", vec![0])]);
        // A blast is not where its thrower stands: no name is guessed
        assert_eq!(noted(Kind::Explosion.bit(), Side::Operative, None, true), [(None, "explosion", vec![0])]);
        assert_eq!(noted(Kind::Gunfire.bit(), Side::Operative, None, false), []);
    }

    #[test]
    fn a_door_opened_by_a_terrorist_is_not_heard_by_terrorists() {
        use hearing::{Kind, Side};
        let door = |side| sound([0.0, 50.0, -300.0], Kind::Door.bit(), side);
        let m = listen(&[door(Side::Terrorist)]);
        assert_eq!((m.awareness, m.known.len()), (0, 0));
        assert!(m.heard.is_none());
        // Its trigger plans still have it
        assert_eq!(m.heard_kinds, Kind::Door.bit());
        // An operative's door makes it suspicious, a threat of level 1
        let m = listen(&[door(Side::Operative)]);
        assert_eq!((m.awareness, m.alertness), (1, Alertness::Ready));
        assert_eq!(m.known.iter().map(|k| (k.ty, k.level)).collect::<Vec<_>>(), [(SlotType::Heard, 1)]);
    }

    #[test]
    fn every_noise_of_a_tick_is_heard_not_only_the_nearest() {
        use hearing::{Kind, Side};
        let (step, shot) = ([0.0, 50.0, 100.0], [0.0, 50.0, -300.0]);
        let m = listen(&[sound(step, Kind::Footstep.bit(), Side::Operative), sound(shot, Kind::Gunfire.bit(), Side::Operative)]);
        let mut kept: Vec<(u8, V3)> = m.known.iter().map(|k| (k.level, k.at)).collect();
        kept.sort_by_key(|k| k.0);
        // The step at level 2, the shot at 3; it is as aware as the shot makes it
        assert_eq!(kept, [(2, step), (3, shot)]);
        assert_eq!((m.awareness, m.heard_kinds), (2, Kind::Footstep.bit() | Kind::Gunfire.bit()));
        // It turns toward the greater threat, the shot, though the step is nearer
        assert_eq!(m.heard.map(|h| h.0), Some(shot));
    }

    #[test]
    fn trigger_sound_combat_goes_off_on_a_bounce_not_on_gunfire() {
        use hearing::{Kind, Side};
        let combat = Reaction { name: "Combat".into(), priority: 0, only: false, when: vec![Condition::Sound("Combat".into())], plan: Plan { roe: Roe::Advance, ..Plan::default() } };
        let fires = |heard: u16| with_plans(vec![combat.clone()]).react(TeamState { heard, by_kind: true, ..Default::default() }, |_| false, false).is_some();
        assert!(fires(Kind::Combat.bit()));
        assert!(![Kind::Gunfire, Kind::Explosion, Kind::BulletHit, Kind::Landing].iter().any(|k| fires(k.bit())));
        // A grenade's bounce is Combat, the world's: heard by any side, a threat of level 3 within 750
        let m = listen(&[sound([0.0, 50.0, -300.0], Kind::Combat.bit(), Side::World)]);
        assert_eq!(m.heard_kinds, Kind::Combat.bit());
        assert_eq!((m.awareness, m.known.iter().map(|k| (k.ty, k.level)).collect::<Vec<_>>()), (2, vec![(SlotType::Heard, 3)]));
        // A player's reload is the world's own noise to every ear, but a `Sound Combat` word hears it
        let reload = Kind::Environment.bit() | Kind::Combat.bit() | Kind::Footstep.bit();
        let m = listen(&[sound([0.0, 50.0, -300.0], reload, Side::Operative)]);
        assert_eq!((m.awareness, m.known.len(), m.heard_kinds), (0, 0, reload));
        assert!(fires(m.heard_kinds));
    }

    #[test]
    fn with_the_rule_off_hearing_is_as_before() {
        use hearing::{Kind, Side};
        let shot = ([0.0, 50.0, -300.0], 10_000.0, Noise::Sound);
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        sim.players[0].active = false;
        // Nothing is made to be heard by kind without the rule, and the old noises are heard
        sim.emit(shot.0, Kind::Gunfire.bit(), Side::Operative, hearing::GUN_RANGE, None);
        assert!(sim.heard.is_empty());
        sim.terrorists(crate::sim::TICK, &[shot], &mut Vec::new());
        let m = sim.npcs[0].mind.clone().unwrap();
        assert_eq!((m.awareness, m.sounds, m.heard_kinds), (2, kind::GUNFIRE, 0));
        assert_eq!(m.known.iter().map(|k| (k.sign, k.ty, k.level)).collect::<Vec<_>>(), [(Sign::Heard, SlotType::Heard, 2)]);
        // With it, the old noises are not heard
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        sim.players[0].active = false;
        sim.original_hearing = true;
        sim.terrorists(crate::sim::TICK, &[shot], &mut Vec::new());
        let m = sim.npcs[0].mind.clone().unwrap();
        assert_eq!((m.awareness, m.known.len(), m.sounds), (0, 0, 0));
    }

    #[test]
    fn the_kinds_are_set_by_what_makes_the_sound() {
        use hearing::Kind;
        if !std::path::Path::new("data/kit/gfcm.txt").exists() {
            eprintln!("SKIPPED: no game data");
            return;
        }
        // The player's shot is gunfire, an operative's, where the player stands
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        sim.original_hearing = true;
        let mut fire = crate::sim::Input { run: true, fire: true, ..Default::default() };
        fire.set_look(180.0, 0.0);
        sim.tick(&[fire], crate::sim::TICK);
        let (m, me) = (sim.npcs[0].mind.clone().unwrap(), sim.players[0].player.pos);
        assert_ne!(m.heard_kinds & Kind::Gunfire.bit(), 0, "{:#x}", m.heard_kinds);
        assert!(m.known.iter().any(|k| k.ty == SlotType::Heard && k.level == 3 && super::super::dist3(k.at, me) < 50.0), "{:?}", m.known);
        // A run behind it is footsteps
        let mut sim = standoff([0.0, 0.0, 50.0], 0.0);
        sim.original_hearing = true;
        let mut run = crate::sim::Input { run: true, forward: true, ..Default::default() };
        run.set_look(90.0, 0.0);
        let mut kinds = 0;
        for _ in 0..30 {
            sim.tick(&[run], crate::sim::TICK);
            kinds |= sim.npcs[0].mind.as_ref().unwrap().heard_kinds;
        }
        assert_ne!(kinds & Kind::Footstep.bit(), 0, "{kinds:#x}");
        // A reload is weapon handling, which every ear leaves out
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        sim.original_hearing = true;
        sim.players[0].ammo = 1;
        sim.tick(&[crate::sim::Input { reload: true, ..Default::default() }], crate::sim::TICK);
        let m = sim.npcs[0].mind.clone().unwrap();
        assert_eq!(m.heard_kinds, Kind::Environment.bit() | Kind::Combat.bit() | Kind::Footstep.bit());
        assert_eq!((m.awareness, m.known.len()), (0, 0));
    }

    #[test]
    fn awareness_spreads_through_a_team_and_a_suspicious_one_calms_down() {
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        let mate = sim.npcs[0].clone();
        let other = crate::sim::characters::Npc { mind: mate.mind.clone().map(|m| m.with_orders(1, Rc::new(Orders::default()))), ..mate.clone() };
        sim.npcs.push(mate);
        sim.npcs.push(other);
        sim.make_aware(0, 1);
        let state = |sim: &crate::sim::Sim, k: usize| sim.npcs[k].mind.as_ref().map(|m| (m.awareness, m.alertness)).unwrap();
        assert_eq!([state(&sim, 0), state(&sim, 1), state(&sim, 2)], [(1, Alertness::Ready), (1, Alertness::Ready), (0, Alertness::Bored)]);
        // With nothing new for 30 seconds, it is bored again, though still suspicious
        let m = sim.npcs[0].mind.as_mut().unwrap();
        m.calm(20.0);
        assert_eq!(m.alertness, Alertness::Ready);
        m.calm(31.0);
        assert_eq!((m.awareness, m.alertness), (1, Alertness::Bored));
        // Aware, it is alert for good
        m.aware(2, 40.0);
        m.calm(100.0);
        assert_eq!((m.awareness, m.alertness), (2, Alertness::Alert));
        // One the mission makes ready never falls below it
        let mut m = mind(Alertness::Ready);
        m.aware(1, 0.0);
        m.calm(100.0);
        assert_eq!(m.alertness, Alertness::Ready);
    }

    #[test]
    fn a_threat_trigger_goes_off_only_at_its_own_level() {
        let when = |c: Condition| Reaction { name: "go".into(), priority: 0, only: false, when: vec![c], plan: Plan::default() };
        let mut m = mind(Alertness::Bored).with_orders(0, Rc::new(Orders { reactions: vec![when(Condition::ImmediateThreat)], ..Orders::default() }));
        let mut team = TeamState::default();
        team.threats[Threat::Deadly as usize] = true;
        assert_eq!(m.react(team, |_| false, false), None);
        team.threats[Threat::Immediate as usize] = true;
        assert_eq!(m.react(team, |_| false, false), Some(0));
        let mut m = mind(Alertness::Bored).with_orders(0, Rc::new(Orders { reactions: vec![when(Condition::GloballySuspicious)], ..Orders::default() }));
        let mut team = TeamState::default();
        team.awareness[2] = true;
        assert_eq!(m.react(team, |_| false, false), None);
        team.awareness[1] = true;
        assert_eq!(m.react(team, |_| false, false), Some(0));
    }

    #[test]
    fn a_terrorist_that_sees_a_player_is_sure_of_a_deadly_threat_and_its_team_aware() {
        // Facing the player across the room
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        let mate = crate::sim::characters::Npc { pos: [300.0, 0.0, 300.0], yaw: 0.0, ..sim.npcs[0].clone() };
        sim.npcs.push(mate);
        wait(&mut sim, 2.0 * crate::sim::TICK);
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert_eq!((m.threat, m.awareness, m.alertness, m.target), (Threat::Deadly, 2, Alertness::Alert, Some(0)));
        let mate = sim.npcs[1].mind.as_ref().unwrap();
        assert_eq!((mate.awareness, mate.alertness), (2, Alertness::Alert));
    }

    #[test]
    fn a_terrorist_glimpses_a_player_too_far_to_see_and_grows_suspicious() {
        // It sees 700 units: bored, its view reaches 0.6 of that, 420, short of the player about
        // 650 off, and it glimpses out to 1.75 times that, 735
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        sim.npcs[0].mind.as_mut().unwrap().sight = 700.0;
        wait(&mut sim, 0.5);
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert_eq!((m.awareness, m.alertness, m.target, m.threat), (1, Alertness::Ready, None, Threat::None));
    }

    #[test]
    fn a_terrorist_that_sees_a_dead_one_becomes_aware() {
        let mut sim = standoff([0.0, 0.0, 300.0], 90.0);
        let dead = crate::sim::characters::Npc { pos: [400.0, 0.0, 300.0], ..sim.npcs[0].clone() };
        sim.npcs.push(dead);
        sim.npcs[1].health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: 0.0 };
        wait(&mut sim, 2.0 * crate::sim::TICK);
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert_eq!((m.awareness, m.alertness, m.threat), (2, Alertness::Alert, Threat::None));
    }

    /// The guard from `standoff`, facing +x with a body 400 units on in its view, the original's rules on or off
    fn body_in_view(rule: bool) -> crate::sim::Sim {
        let mut sim = standoff([0.0, 0.0, 300.0], 90.0);
        sim.original_terrorists = rule;
        let dead = crate::sim::characters::Npc { pos: [400.0, 0.0, 300.0], ..sim.npcs[0].clone() };
        sim.npcs.push(dead);
        sim.npcs[1].health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: 0.0 };
        sim
    }

    fn awareness(sim: &crate::sim::Sim) -> u8 {
        sim.npcs[0].mind.as_ref().unwrap().awareness
    }

    #[test]
    fn a_calm_guard_notices_a_body_in_view_within_two_seconds_and_its_team_goes_alert() {
        // The body is laid down after the guard's first look: it waits for the next, 2 s on
        let mut sim = standoff([0.0, 0.0, 300.0], 90.0);
        sim.original_terrorists = true;
        let mate = crate::sim::characters::Npc { pos: [-300.0, 0.0, 300.0], ..sim.npcs[0].clone() };
        sim.npcs.push(mate);
        wait(&mut sim, 0.5);
        let dead = crate::sim::characters::Npc { pos: [400.0, 0.0, 300.0], ..sim.npcs[0].clone() };
        sim.npcs.push(dead);
        sim.npcs[2].health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: 0.0 };
        wait(&mut sim, 1.0);
        assert_eq!(awareness(&sim), 0, "it has not looked yet");
        wait(&mut sim, 1.2);
        assert_eq!(awareness(&sim), 2);
        assert_eq!(sim.npcs[1].mind.as_ref().unwrap().awareness, 2, "its team goes alert");
    }

    #[test]
    fn an_alert_guard_no_longer_scans() {
        let mut sim = body_in_view(true);
        sim.npcs[0].mind.as_mut().unwrap().awareness = 2;
        wait(&mut sim, 3.0);
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().body_scan_at, 0.0);
    }

    #[test]
    fn a_body_laid_out_by_the_mission_is_never_noticed() {
        let mut sim = body_in_view(true);
        sim.npcs[1].removed = true;
        wait(&mut sim, 4.0);
        assert_eq!(awareness(&sim), 0);
    }

    #[test]
    fn a_dead_hostage_and_a_dead_operative_count_as_bodies() {
        let mut sim = body_in_view(true);
        sim.npcs[1].mind = None;
        wait(&mut sim, 2.1);
        assert_eq!(awareness(&sim), 2, "a hostage has no mind");
        let mut sim = body_in_view(true);
        sim.npcs.pop();
        // An operative down, 400 units on in its view
        let slot = sim.add_player([400.0, 0.0, 300.0]).unwrap();
        sim.players[slot].respawn_at = Some(f32::MAX);
        wait(&mut sim, 2.1);
        assert_eq!(awareness(&sim), 2);
    }

    #[test]
    fn a_glimpsed_body_does_not_count() {
        let mut sim = body_in_view(true);
        // Its sight is short: the body at 400 is past what it sees, inside what it glimpses
        sim.npcs[0].mind.as_mut().unwrap().sight = 400.0;
        wait(&mut sim, 4.0);
        assert_eq!(awareness(&sim), 0);
    }

    #[test]
    fn with_the_rule_off_bodies_are_noticed_as_before() {
        let mut sim = body_in_view(false);
        wait(&mut sim, 2.0 * crate::sim::TICK);
        assert_eq!(awareness(&sim), 2);
        // A dead hostage is not noticed that way
        let mut sim = body_in_view(false);
        sim.npcs[1].mind = None;
        wait(&mut sim, 3.0);
        assert_eq!(awareness(&sim), 0);
        // The stand-in keeps the per-tick notice with the rule on
        let mut sim = body_in_view(true);
        sim.bored_body_notice = true;
        wait(&mut sim, 2.0 * crate::sim::TICK);
        assert_eq!(awareness(&sim), 2);
    }

    fn standoff(at: V3, yaw: f32) -> crate::sim::Sim {
        use crate::collision::{CollisionWorld, Params};
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let npc = crate::sim::characters::Npc {
            pos: at, floor: at[1], yaw, stance: Some(Stance::Stand),
            mind: Some(Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3)),
            ..Default::default()
        };
        let mut sim = crate::sim::Sim::new(level, world, config, None, vec![npc]);
        sim.add_player([0.0, 0.0, -350.0]);
        sim
    }

    // A pad player's shot a little wide of a terrorist goes toward his chest with the aim assist
    // on, and stays wide with it off or with a circle too small to reach him. (Hitting him needs
    // his model, which the demo room has not; the shot's line says where it went.)
    #[test]
    fn the_aim_assist_bends_a_near_miss_onto_the_chest() {
        let off_chest = |assist: f32| -> f32 {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            sim.god = true;
            sim.set_assist(0, assist);
            let eye = sim.eye(0);
            let chest = [0.0, crate::sim::assist::CHEST, 300.0];
            let d = [chest[0] - eye[0], chest[1] - eye[1], chest[2] - eye[2]];
            let mut input = crate::sim::Input::default();
            input.set_look(crate::net::bot::yaw_of(d) + 3.0, crate::net::bot::pitch_of(d));
            // Standing still a moment closes the spread
            for _ in 0..(0.5 / crate::sim::TICK) as usize {
                sim.tick(&[input], crate::sim::TICK);
            }
            input.fire = true;
            let shot = sim.tick(&[input], crate::sim::TICK).into_iter().find_map(|e| match e {
                crate::sim::Event::Shot { start, end, .. } => Some((start, end)),
                _ => None,
            });
            let (start, end) = shot.expect("the gun fired");
            let s = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
            let cos = (s[0] * d[0] + s[1] * d[1] + s[2] * d[2]) / (crate::util::dist3(start, end) * crate::util::dist3(eye, chest));
            cos.clamp(-1.0, 1.0).acos().to_degrees()
        };
        let (none, high, low) = (off_chest(0.0), off_chest(crate::sim::assist::capture(3.0, 1.0)), off_chest(crate::sim::assist::capture(1.0, 1.0)));
        assert!(none > 2.0, "unassisted the shot goes wide: {none} degrees");
        assert!(high < 1.0, "assisted it goes to the chest: {high} degrees");
        assert!(low > 2.0, "3 degrees is outside the low setting's circle: {low} degrees");
    }

    // With the gun handling rule on, the shot's assist is the input's own (a recording keeps it): the live setting of the slot
    // changes nothing, and an input with no assist is a shot as aimed, so that a recording replays as it was played
    #[test]
    fn with_gun_handling_the_assist_is_the_inputs_own_and_the_slots_live_setting_is_ignored() {
        let off_chest = |gun_handling: bool, slot_assist: f32, input_assist: u8| -> f32 {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            sim.god = true;
            sim.gun_handling = gun_handling;
            let eye = sim.eye(0);
            let chest = [0.0, crate::sim::assist::CHEST, 300.0];
            let d = [chest[0] - eye[0], chest[1] - eye[1], chest[2] - eye[2]];
            let mut input = crate::sim::Input::default();
            input.set_look(crate::net::bot::yaw_of(d) + 3.0, crate::net::bot::pitch_of(d));
            for _ in 0..(0.5 / crate::sim::TICK) as usize {
                sim.tick(&[input], crate::sim::TICK);
            }
            sim.set_assist(0, slot_assist);
            input.assist = input_assist;
            input.fire = true;
            let shot = sim.tick(&[input], crate::sim::TICK).into_iter().find_map(|e| match e {
                crate::sim::Event::Shot { start, end, .. } => Some((start, end)),
                _ => None,
            });
            let (start, end) = shot.expect("the gun fired");
            let s = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
            let cos = (s[0] * d[0] + s[1] * d[1] + s[2] * d[2]) / (crate::util::dist3(start, end) * crate::util::dist3(eye, chest));
            cos.clamp(-1.0, 1.0).acos().to_degrees()
        };
        let full = crate::sim::assist::quantize(crate::sim::assist::capture(3.0, 1.0));
        let live = crate::sim::assist::capture(3.0, 1.0);
        assert!(off_chest(true, 0.0, full) < 1.0, "the input's assist takes the shot to the chest");
        assert!(off_chest(true, live, 0) > 2.0, "the slot's own setting is not read: the input had none");
        assert!(off_chest(false, live, 0) < 1.0, "without the rule the slot's setting works as it did");
        assert!(off_chest(false, 0.0, full) > 2.0, "and the input's assist is not read");
    }

    // AUTO-TARGETING, on a terrorist 10 degrees beside the look: the shot goes to him. Without it, with a cone that does not
    // reach him, for a dead man or one who gave up, it goes where the player looks.
    #[test]
    fn auto_targeting_takes_the_enemy_beside_the_look_and_the_shot_goes_to_him() {
        let miss = |cone: u8, change: fn(&mut crate::sim::Sim)| -> (f32, bool) {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            sim.god = true;
            change(&mut sim);
            let eye = sim.eye(0);
            let head = sim.npc_eye(&sim.npcs[0]);
            let d = [head[0] - eye[0], head[1] - eye[1], head[2] - eye[2]];
            let mut input = crate::sim::Input { auto: cone, ..Default::default() };
            input.set_look(crate::net::bot::yaw_of(d) + 10.0, crate::net::bot::pitch_of(d));
            for _ in 0..(1.0 / crate::sim::TICK) as usize {
                sim.tick(&[input], crate::sim::TICK);
            }
            let held = sim.players[0].auto_aim.target.is_some();
            input.fire = true;
            let (start, end) = sim.tick(&[input], crate::sim::TICK).into_iter().find_map(|e| match e {
                crate::sim::Event::Shot { start, end, .. } => Some((start, end)),
                _ => None,
            }).expect("the gun fired");
            let s = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
            let cos = (s[0] * d[0] + s[1] * d[1] + s[2] * d[2]) / (crate::util::dist3(start, end) * crate::util::dist3(eye, head));
            (cos.clamp(-1.0, 1.0).acos().to_degrees(), held)
        };
        let (at_him, held) = miss(180, |_| {});
        assert!(at_him < 1.5 && held, "{at_him} degrees off his head");
        for (what, (off, held)) in [
            ("off", miss(0, |_| {})),
            ("a narrow view", miss(60, |_| {})),
            ("a dead man", miss(180, |s| s.npcs[0].health.state = crate::combat::NpcState::Dead { motion: "", start: 0.0 })),
            ("a hostage", miss(180, |s| s.npcs[0].mind = None)),
            ("a man whose team is not yet woken", miss(180, |s| s.npcs[0].inactive = true)),
        ] {
            assert!(off > 8.0 && !held, "{what}: {off} degrees");
        }
    }

    // The target lost, the aim is the look's again at once
    #[test]
    fn auto_targeting_lets_go_of_a_man_out_of_the_cone() {
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        sim.god = true;
        let mut input = crate::sim::Input { auto: 180, ..Default::default() };
        let d = [0.0, 0.0, 1.0];
        input.set_look(crate::net::bot::yaw_of(d) + 10.0, 0.0);
        (0..30).for_each(|_| drop(sim.tick(&[input], crate::sim::TICK)));
        assert!(sim.players[0].auto_aim.target.is_some());
        input.set_look(crate::net::bot::yaw_of(d) + 40.0, 0.0);
        sim.tick(&[input], crate::sim::TICK);
        assert_eq!(sim.players[0].auto_aim.target, None);
    }

    /// Ticks for `seconds` with the player standing still, and when each shot at them was fired
    fn wait(sim: &mut crate::sim::Sim, seconds: f32) -> Vec<f32> {
        let still = crate::sim::Input { run: true, ..Default::default() };
        let mut shots = Vec::new();
        for _ in 0..(seconds / crate::sim::TICK) as usize {
            for e in sim.tick(&[still], crate::sim::TICK) {
                if matches!(e, crate::sim::Event::CharacterShot { .. }) {
                    shots.push(sim.time);
                }
            }
        }
        shots
    }

    // With the record kept, a terrorist's shot, hit and kill say where its eye and the player's chest
    // were, how alert it was, that it saw them this moment, that its sight line was clear, and where
    // the bullet stopped; without the record none of it is worked out
    #[test]
    fn a_terrorists_shots_record_the_line_they_were_fired_along() {
        use crate::eventlog::{Actor, Trace};
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        sim.trace_on = true;
        wait(&mut sim, 8.0);
        let lines: Vec<(&str, &crate::eventlog::Line)> = sim.trace.iter().filter_map(|t| match t {
            Trace::Shot { shooter: Actor::Npc(0), line, .. } => Some(("shot", line.as_deref()?)),
            Trace::Hit { shooter: Actor::Npc(0), line, .. } => Some(("hit", line.as_deref()?)),
            Trace::Kill { killer: Some(Actor::Npc(0)), line, .. } => Some(("kill", line.as_deref()?)),
            _ => None,
        }).collect();
        for kind in ["shot", "hit", "kill"] {
            assert!(lines.iter().any(|(k, _)| *k == kind), "a {kind} with its line: {:?}", sim.trace);
        }
        let eye_height = sim.world.params().eye_height;
        for (kind, line) in &lines {
            assert!((line.eye[2] - 300.0).abs() < 1.0 && (line.eye[1] - eye_height).abs() < 40.0, "{kind}: {line:?}");
            assert_eq!(line.aimed_at, Some(Actor::Player(0)), "{kind}");
            let chest = line.chest.expect("the chest");
            assert!((chest[2] + 350.0).abs() < 60.0 && chest[1] > 60.0 && chest[1] < 140.0, "{kind}: {chest:?}");
            // Its own test of them that tick, not one made again for the record
            assert_eq!((line.alertness.as_deref(), line.awareness, line.knows, line.sight, line.sight_test), (Some("Alert"), Some(2), Some("seen"), Some("clear"), Some("ai")), "{kind}");
        }
        // A shot that struck the player stopped at them
        let (_, struck) = lines.iter().find(|(k, _)| *k == "hit").unwrap();
        assert!(struck.end.is_some_and(|e| (e[2] + 350.0).abs() < 60.0), "{struck:?}");
        // Without the record, no line is worked out, though it fires
        let recorded = || crate::sim::LINES_RECORDED.with(|n| n.get());
        let before = recorded();
        let mut quiet = standoff([0.0, 0.0, 300.0], 180.0);
        assert!(!wait(&mut quiet, 3.0).is_empty(), "it fires");
        assert_eq!(recorded(), before);
        assert!(quiet.trace.is_empty());
        assert!(recorded() == before && sim.ai_sight.is_none() && quiet.ai_sight.is_none());
    }

    // With a fight log attached (and the game's record off), the terrorist's shots, its hits and
    // the player's death are in it with the same line the record has, and its sight test's
    // results are there as they changed
    #[test]
    fn a_fight_log_has_the_shots_sightings_and_death_with_the_records_own_line() {
        use crate::eventlog::{Actor, Trace};
        use crate::sim::fightlog::{DeathCause, FightEvent, FightLog};
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        sim.fight_log = Some(FightLog::new());
        wait(&mut sim, 8.0);
        let log = sim.fight_log.take().unwrap();
        assert!(sim.trace.is_empty(), "the record stays off");
        let shots: Vec<&crate::eventlog::Line> = log.events.iter().filter_map(|e| match e {
            FightEvent::Shot { shooter: Actor::Npc(0), line, .. } => line.as_deref(),
            _ => None,
        }).collect();
        assert!(!shots.is_empty() && shots.iter().all(|l| l.sight == Some("clear") && l.sight_test == Some("ai")), "{shots:?}");
        assert!(log.events.iter().any(|e| matches!(e, FightEvent::Hit { shooter: Actor::Npc(0), victim: Actor::Player(0), .. })));
        assert!(log.events.iter().any(|e| matches!(e, FightEvent::Sighting { by: Actor::Npc(0), of: Actor::Player(0), sight: "seen", .. })));
        let death = log.events.iter().find_map(|e| match e {
            FightEvent::Death { victim: 0, killer, cause, line, .. } => Some((*killer, *cause, line.clone())),
            _ => None,
        });
        let (killer, cause, line) = death.expect("the player's death");
        assert_eq!((killer, cause), (Some(0), DeathCause::Terrorist));
        // The same line the record keeps of the kill
        let mut recorded = standoff([0.0, 0.0, 300.0], 180.0);
        recorded.trace_on = true;
        wait(&mut recorded, 8.0);
        let kill = recorded.trace.iter().find_map(|t| match t {
            Trace::Kill { victim: Actor::Player(0), line, .. } => Some(line.clone()),
            _ => None,
        });
        assert_eq!(kill, Some(line));
    }

    // Review focus: with no fight log and no record, nothing is worked out or kept for them, though
    // the terrorist fires and kills
    #[test]
    fn the_log_costs_nothing_when_off() {
        let recorded = || crate::sim::LINES_RECORDED.with(|n| n.get());
        let before = recorded();
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        assert!(!sim.keeping());
        assert!(!wait(&mut sim, 8.0).is_empty(), "it fires");
        assert!(sim.players[0].respawn_at.is_some() || sim.players[0].hp < 100.0, "and hits");
        assert_eq!(recorded(), before, "no line was worked out");
        assert!(sim.fight_log.is_none() && sim.trace.is_empty() && sim.trace.capacity() == 0);
    }

    #[test]
    fn a_terrorist_facing_a_player_waits_for_its_aim_then_shoots_them() {
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        let shots = wait(&mut sim, 3.0);
        // Not at once: its aim swings onto them, and its spread opens wide when it first sees them
        assert!(shots.first().is_some_and(|&t| t >= RAISE_SECONDS + 2.0 * crate::sim::TICK), "{shots:?}");
        let died = sim.players[0].respawn_at.expect("the player still stands") - crate::sim::RESPAWN_SECONDS;
        // And not at the dead
        assert!(shots.iter().all(|&t| t <= died + crate::sim::TICK), "{shots:?} died at {died}");
    }

    #[test]
    fn terrorists_keep_the_original_spread_under_modern_handling() {
        // The same standoff with the players' handling original and modern: the terrorist's
        // spread is the same, tick by tick, as it sees the player, aims and fires
        let spreads = |modern: bool| -> Vec<u32> {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            sim.god = true;
            sim.modern_handling = modern;
            let still = crate::sim::Input { run: true, ..Default::default() };
            (0..(2.0 / crate::sim::TICK) as usize).map(|_| {
                sim.tick(&[still], crate::sim::TICK);
                sim.npcs[0].mind.as_ref().expect("an armed terrorist").aim.angle.to_bits()
            }).collect()
        };
        let original = spreads(false);
        assert!(original.iter().any(|&a| f32::from_bits(a) > 0.0), "the terrorist never aimed");
        assert_eq!(spreads(true), original);
        // While the player's own spread, walking, is not the same
        let walking = |modern: bool| -> f32 {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            sim.god = true;
            sim.modern_handling = modern;
            let walk = crate::sim::Input { run: true, forward: true, ..Default::default() };
            for _ in 0..30 {
                sim.tick(&[walk], crate::sim::TICK);
            }
            sim.players[0].aim.angle
        };
        assert!(walking(true) < walking(false), "{} against {}", walking(true), walking(false));
    }

    #[test]
    fn a_terrorist_facing_away_does_not_see_a_player_across_the_room() {
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        assert!(wait(&mut sim, 3.0).is_empty());
        assert!(!sim.npcs[0].aiming);
        assert_eq!(sim.players[0].hp, crate::sim::PLAYER_HP);
    }

    #[test]
    fn a_terrorist_turns_round_on_a_player_close_behind_it() {
        let mut sim = standoff([0.0, 0.0, -230.0], 0.0);
        let shots = wait(&mut sim, 3.0);
        assert!(facing(sim.npcs[0].yaw, 180.0), "{}", sim.npcs[0].yaw);
        // A half turn at its rate, near enough, before it takes aim and fires
        assert!(shots.first().is_some_and(|&t| t >= (180.0 - AIM_CONE) / TURN_RATE), "{shots:?}");
    }

    #[test]
    fn a_terrorist_does_not_see_through_the_walls_of_rooms_far_from_the_players() {
        // rm05: a guard in the cabin's room 308 faces the spawn in room 314 through a wall.
        // Only the rooms around the player are solid, so it saw through it and shot them.
        use crate::collision::{CollisionWorld, Params};
        let Ok(level) = crate::map::read(std::path::Path::new("data/map/rm05/rm05.map")) else { return };
        let level = Rc::new(level);
        let world = CollisionWorld::from_map(&level, Params::default());
        let floor = world.ground_at(37789.0, 34346.0, 32877.0).unwrap();
        let npc = crate::sim::characters::Npc {
            pos: [37789.0, floor, 34346.0], floor, yaw: 179.0, stance: Some(Stance::Stand),
            mind: Some(Mind::new(Alertness::Alert, 0.4, 0.3, 4000.0, MP5K, 30, 3)),
            ..Default::default()
        };
        // Seeing neither the body nor the head, it fires at neither, with `aim_at_seen_part` or without
        for rule in [false, true] {
            let world = CollisionWorld::from_map(&level, Params::default());
            let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
            let mut sim = crate::sim::Sim::new(level.clone(), world, config, None, vec![npc.clone()]);
            sim.aim_at_seen_part = rule;
            sim.add_player([37813.4, 32767.0, 33285.3]);
            assert!(wait(&mut sim, 3.0).is_empty(), "rule {rule}");
            assert!(!sim.npcs[0].aiming, "rule {rule}");
        }
    }

    #[test]
    fn a_terrorist_hears_a_player_running_behind_it_and_turns_on_them() {
        let moving = |run: bool| {
            let mut i = crate::sim::Input { run, forward: true, ..Default::default() };
            i.set_look(90.0, 0.0);
            i
        };
        // Walking across the room is not heard
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        for _ in 0..30 {
            sim.tick(&[moving(false)], crate::sim::TICK);
        }
        assert!(sim.npcs[0].mind.as_ref().unwrap().heard.is_none());
        // Running near behind it is
        let mut sim = standoff([0.0, 0.0, 50.0], 0.0);
        for _ in 0..30 {
            sim.tick(&[moving(true)], crate::sim::TICK);
        }
        // Footsteps make it suspicious, and ready
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert!(m.heard.is_some());
        assert_eq!((m.alertness, m.awareness, m.threat), (Alertness::Ready, 1, Threat::Immediate));
        // It turns round, sees them and fires
        let shots = wait(&mut sim, 3.0);
        assert!(!shots.is_empty());
    }

    #[test]
    fn a_terrorist_hears_a_shot_and_turns_toward_it() {
        if !std::path::Path::new("data/kit/gfcm.txt").exists() {
            eprintln!("SKIPPED: no game data");
            return;
        }
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        let mut fire = crate::sim::Input { run: true, fire: true, ..Default::default() };
        fire.set_look(180.0, 0.0);
        sim.tick(&[fire], crate::sim::TICK);
        assert!(sim.npcs[0].mind.as_ref().unwrap().heard.is_some());
        let shots = wait(&mut sim, 3.0);
        assert!(sim.npcs[0].aiming && !shots.is_empty());
    }

    #[test]
    fn a_terrorist_walks_to_what_it_heard_and_stops_there() {
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        let orders = Orders { plan: Plan { roe: Roe::Investigate, ..Plan::default() }, ..Orders::default() };
        let mind = sim.npcs[0].mind.take().unwrap().with_orders(0, Rc::new(orders));
        sim.npcs[0].mind = Some(mind);
        sim.noises.push(([200.0, 50.0, 300.0], 1000.0, Noise::Sound));
        let mut walked = false;
        for _ in 0..60 {
            wait(&mut sim, crate::sim::TICK);
            walked |= sim.npcs[0].walking;
        }
        let n = &sim.npcs[0];
        assert!(walked && !n.walking, "still walking at {:?}", n.pos);
        assert!((n.pos[0] - 200.0).abs() <= 30.0 + 1.0 && (n.pos[2] - 300.0).abs() < 1.0, "{:?}", n.pos);
        assert_eq!(n.stance, Some(Stance::Stand));
    }

    #[test]
    fn a_wall_sound_still_gets_an_investigation_on_the_same_floor() {
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        let orders = Orders { plan: Plan { roe: Roe::Investigate, ..Plan::default() }, ..Orders::default() };
        let mind = sim.npcs[0].mind.take().unwrap().with_orders(0, Rc::new(orders));
        sim.npcs[0].mind = Some(mind);
        sim.noises.push(([499.0, 50.0, 300.0], 1000.0, Noise::Sound));
        for _ in 0..240 { wait(&mut sim, crate::sim::TICK); }
        let n = &sim.npcs[0];
        assert!(n.pos[0] > 400.0, "{:?}", n.pos);
        assert_eq!(n.floor, 0.0);
        assert!(sim.world.wall_clearance(&crate::collision::Player::new([n.pos[0], n.floor, n.pos[2]])) >= -0.5);
    }

    #[test]
    fn a_terrorist_far_from_every_operative_still_stops_at_a_crate_in_its_way() {
        // CR02's snowmobile shed (room 20): a tarp crate, front face at z 27712, its left face at x 21572. Nobody
        // is near the shed, so its room is not one of the rooms made solid for the operatives: the walk must
        // not go through the crate for that
        if !std::path::Path::new("data/map/CR02/cr02.map").exists() { return; }
        let setup = crate::net::proto::Setup { map: "data/map/CR02/cr02.map".to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        sim.add_player([30310.0, 32803.0, 35990.0]).unwrap();
        let from = [21496.7, 32957.0, 27670.0];
        let plan = Plan { route: vec![Step::Move([21980.0, 32957.0, 27780.0])], ..Plan::default() };
        let orders = Orders { plan, ..Orders::default() };
        sim.npcs.push(crate::sim::characters::Npc { pos: from, floor: from[1], yaw: 80.0,
            stance: Some(Stance::Stand), mind: Some(mind(Alertness::Alert).with_orders(0, Rc::new(orders))), ..Default::default() });
        let i = sim.npcs.len() - 1;
        // The level with every room solid, to judge by
        let solid = crate::collision::CollisionWorld::from_level(sim.level.as_ref(), crate::collision::Params::default());
        let mut deepest = (f32::INFINITY, from);
        for _ in 0..(8.0 / crate::sim::TICK) as usize {
            sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
            let n = &sim.npcs[i];
            let clearance = solid.wall_clearance(&crate::collision::Player::new([n.pos[0], n.floor, n.pos[2]]));
            if clearance < deepest.0 {
                deepest = (clearance, n.pos);
            }
        }
        assert!(deepest.0 >= -0.5, "the terrorist walked into the crate: at {:?} its body was {:.1} into a wall", deepest.1, -deepest.0);
    }

    use crate::sim::two_rooms_fixture::{put_up_the_wall, wall_of_a_room_nobody_is_in};

    #[test]
    fn a_terrorist_in_a_room_no_operative_is_in_stops_at_that_rooms_wall() {
        let mut sim = wall_of_a_room_nobody_is_in();
        let plan = Plan { route: vec![Step::Move([0.0, 0.0, 300.0])], ..Plan::default() };
        let orders = Orders { plan, ..Orders::default() };
        let from = [0.0, 0.0, -50.0];
        sim.npcs.push(crate::sim::characters::Npc { pos: from, floor: 0.0, yaw: 0.0,
            stance: Some(Stance::Stand), mind: Some(mind(Alertness::Alert).with_orders(0, Rc::new(orders))), ..Default::default() });
        sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        put_up_the_wall(&mut sim);
        let mut furthest = from[2];
        for _ in 0..(8.0 / crate::sim::TICK) as usize {
            sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
            furthest = furthest.max(sim.npcs[0].pos[2]);
        }
        assert!(furthest > 0.0, "the terrorist did not walk: {furthest}");
        assert!(furthest < 100.0, "the terrorist walked through the wall: z {furthest}");
    }

    #[test]
    fn without_the_body_rooms_rule_a_terrorist_still_walks_through_that_wall_as_in_older_recordings() {
        let mut sim = wall_of_a_room_nobody_is_in();
        sim.body_rooms = false;
        let plan = Plan { route: vec![Step::Move([0.0, 0.0, 300.0])], ..Plan::default() };
        let orders = Orders { plan, ..Orders::default() };
        sim.npcs.push(crate::sim::characters::Npc { pos: [0.0, 0.0, -50.0], floor: 0.0, yaw: 0.0,
            stance: Some(Stance::Stand), mind: Some(mind(Alertness::Alert).with_orders(0, Rc::new(orders))), ..Default::default() });
        sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        put_up_the_wall(&mut sim);
        let mut furthest = -50.0f32;
        for _ in 0..(8.0 / crate::sim::TICK) as usize {
            sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
            furthest = furthest.max(sim.npcs[0].pos[2]);
        }
        assert!(furthest > 200.0, "z {furthest}");
    }

    #[test]
    fn an_operative_the_ai_plays_in_a_room_no_other_operative_is_in_stops_at_that_rooms_wall() {
        let mut sim = wall_of_a_room_nobody_is_in();
        sim.add_player([0.0, 0.0, -50.0]);
        sim.players[1].ai_played = true;
        put_up_the_wall(&mut sim);
        let walk = crate::sim::Input { run: true, forward: true, ..Default::default() };
        let still = crate::sim::Input { run: true, ..Default::default() };
        let mut furthest = -50.0f32;
        for _ in 0..(8.0 / crate::sim::TICK) as usize {
            sim.tick(&[still, walk], crate::sim::TICK);
            furthest = furthest.max(sim.players[1].player.pos[2]);
        }
        assert!(furthest > 0.0, "the operative did not walk: {furthest}");
        assert!(furthest < 100.0, "the operative walked through the wall: z {furthest}");
    }

    /// A terrorist at `from` told to walk to `to`, in a world the wall is put up in once its graph is made
    fn walker_in(mut sim: crate::sim::Sim, from: V3, to: V3) -> crate::sim::Sim {
        let plan = Plan { route: vec![Step::Move(to)], ..Plan::default() };
        let orders = Orders { plan, ..Orders::default() };
        sim.npcs.push(crate::sim::characters::Npc { pos: from, floor: from[1], yaw: 0.0,
            stance: Some(Stance::Stand), mind: Some(mind(Alertness::Alert).with_orders(0, Rc::new(orders))), ..Default::default() });
        sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        put_up_the_wall(&mut sim);
        sim
    }

    fn furthest_walked(sim: &mut crate::sim::Sim, seconds: f32) -> f32 {
        let mut furthest = f32::NEG_INFINITY;
        for _ in 0..(seconds / crate::sim::TICK) as usize {
            sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
            furthest = furthest.max(sim.npcs[0].pos[2]);
        }
        furthest
    }

    /// A terrorist of `alertness` (the mind and the body `tweak` shapes) on a plan to walk far, in a sim with the pace rule `on`
    /// and the speeds `pace` (a bored walk, a walk and a creep): the sim after a second walking, and how far he got
    fn paced_man(alertness: Alertness, on: bool, pace: WalkPace, tweak: impl FnOnce(&mut crate::sim::characters::Npc, &mut Mind)) -> (crate::sim::Sim, f32) {
        let mut sim = crate::sim::two_rooms_fixture::sim([400.0, 0.0, -100.0, 500.0, 300.0, 150.0], 0.0);
        sim.terrorist_pace = on;
        sim.pace = Some(pace);
        let plan = Plan { roe: Roe::Investigate, route: vec![Step::Move([0.0, 0.0, 300.0])], ..Plan::default() };
        let mut npc = crate::sim::characters::Npc { pos: [0.0, 0.0, -50.0], floor: 0.0, yaw: 0.0, terrorist: true, class: crate::equipment::MotionClass::Terrorist, stance: Some(Stance::Stand), ..Default::default() };
        let mut m = mind(alertness).with_orders(0, Rc::new(Orders { plan, ..Orders::default() }));
        tweak(&mut npc, &mut m);
        npc.mind = Some(m);
        sim.npcs.push(npc);
        sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        let start = sim.npcs[0].pos[2];
        for _ in 0..(1.0 / crate::sim::TICK) as usize {
            sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        }
        let got = sim.npcs[0].pos[2] - start;
        (sim, got)
    }

    fn paced_travel(alertness: Alertness, on: bool, pace: WalkPace) -> f32 {
        paced_man(alertness, on, pace, |_, _| {}).1
    }

    const TEST_PACE: WalkPace = WalkPace { bored: 60.0, walk: 120.0, creep: 90.0 };

    #[test]
    fn with_the_pace_rule_a_bored_terrorist_walks_the_bored_motions_speed_and_an_alert_one_the_walks() {
        let bored = paced_travel(Alertness::Bored, true, TEST_PACE);
        let alert = paced_travel(Alertness::Alert, true, TEST_PACE);
        assert!((bored - TEST_PACE.bored).abs() < 8.0, "bored {bored}");
        assert!((alert - TEST_PACE.walk).abs() < 8.0, "alert {alert}");
    }

    // A gait's own speed goes by the motion clock; the pace of the walk motions has its own frame time and does not
    #[test]
    fn a_terrorists_gait_speeds_go_by_the_motion_clock() {
        let npc = crate::sim::characters::Npc::default();
        let mut mind = mind(Alertness::Alert);
        for gait in [Gait::Creep, Gait::Walk, Gait::Run] {
            mind.gait = gait;
            let (old, new) = (mind.walk_speed(&npc, None, None, false), mind.walk_speed(&npc, None, None, true));
            assert!((new / old - (100.0 / 3.0) / 32.55).abs() < 1e-4, "{gait:?} {old} {new}");
        }
    }

    #[test]
    fn without_the_pace_rule_every_walking_terrorist_keeps_the_old_walk_speed() {
        for alertness in [Alertness::Bored, Alertness::Alert] {
            let got = paced_travel(alertness, false, TEST_PACE);
            assert!((got - WALK_SPEED).abs() < 12.0, "{alertness:?} {got}");
        }
    }

    #[test]
    fn the_pace_is_the_root_travel_of_the_walk_motions_in_the_data_at_the_motion_frame_time() {
        let Some(p) = WalkPace::load() else { return };
        let speed = |name: &str| crate::motion::read(std::path::Path::new(&format!("data/motion/{name}.DAM"))).unwrap().velocity[2].abs() / MOTION_FRAME_TIME;
        assert_eq!((p.bored, p.walk, p.creep), (speed("rmu_wk0"), speed("rmu_wk2"), speed("rmu_wk1")));
        assert!(p.bored < p.creep && p.creep < p.walk);
    }

    #[test]
    fn a_motion_with_no_usable_root_travel_leaves_the_rule_without_speeds() {
        let ok = WalkPace::from_travel(4.0, 5.0, 7.5).unwrap();
        assert_eq!((ok.bored, ok.walk, ok.creep), (4.0 / MOTION_FRAME_TIME, 5.0 / MOTION_FRAME_TIME, 7.5 / MOTION_FRAME_TIME));
        // The travel of a motion whose tail is missing or malformed is zero; a bad file may give less or not a number
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(WalkPace::from_travel(bad, 5.0, 7.5), None, "{bad}");
            assert_eq!(WalkPace::from_travel(4.0, bad, 7.5), None, "{bad}");
            assert_eq!(WalkPace::from_travel(4.0, 5.0, bad), None, "{bad}");
        }
    }

    #[test]
    fn a_walking_terrorist_shows_the_motion_of_his_pace() {
        let mut sim = crate::sim::two_rooms_fixture::sim([400.0, 0.0, -100.0, 500.0, 300.0, 150.0], 0.0);
        sim.terrorist_pace = true;
        sim.pace = Some(TEST_PACE);
        for alertness in [Alertness::Bored, Alertness::Alert] {
            let plan = Plan { roe: Roe::Investigate, route: vec![Step::Move([0.0, 0.0, 300.0])], ..Plan::default() };
            sim.npcs.push(crate::sim::characters::Npc { pos: [0.0, 0.0, -50.0], floor: 0.0, yaw: 0.0, terrorist: true, class: crate::equipment::MotionClass::Terrorist,
                stance: Some(Stance::Stand), mind: Some(mind(alertness).with_orders(0, Rc::new(Orders { plan, ..Orders::default() }))), ..Default::default() });
        }
        for _ in 0..10 {
            sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        }
        assert_eq!(sim.npcs.iter().map(|n| n.legs).collect::<Vec<_>>(), [Some("rmu_wk0"), Some("rmu_wk2")]);
        sim.terrorist_pace = false;
        sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        assert_eq!(sim.npcs.iter().map(|n| n.legs).collect::<Vec<_>>(), [None, None]);
    }

    #[test]
    fn an_armed_hostage_keeps_the_old_walk_and_its_own_legs() {
        let (sim, got) = paced_man(Alertness::Bored, true, TEST_PACE, |npc, _| npc.terrorist = false);
        assert!((got - WALK_SPEED).abs() < 12.0, "{got}");
        assert_eq!(sim.npcs[0].legs, None);
    }

    #[test]
    fn a_man_whose_kit_uses_the_hostage_motions_keeps_the_old_walk_and_the_hostage_legs() {
        for class in [crate::equipment::MotionClass::Hostage, crate::equipment::MotionClass::Team] {
            let (sim, got) = paced_man(Alertness::Bored, true, TEST_PACE, |npc, _| npc.class = class);
            assert!((got - WALK_SPEED).abs() < 12.0, "{class:?} {got}");
            assert_eq!(sim.npcs[0].legs, None, "{class:?}");
        }
        let (sim, got) = paced_man(Alertness::Bored, true, TEST_PACE, |npc, _| npc.class = crate::equipment::MotionClass::Terrorist2);
        assert!((got - TEST_PACE.bored).abs() < 8.0 && sim.npcs[0].legs == Some("rmu_wk0"), "{got}");
    }

    #[test]
    fn a_motion_whose_step_in_a_tick_cannot_move_a_map_coordinate_is_no_usable_travel() {
        // At 30000 units from the origin a 32-bit coordinate moves in steps of about 0.002: a step of a thousandth would stand still
        let tiny = 0.001 * MOTION_FRAME_TIME / crate::sim::TICK;
        assert_eq!(WalkPace::from_travel(tiny, 5.0, 7.5), None);
        assert_eq!(WalkPace::from_travel(4.0, tiny, 7.5), None);
        assert_eq!(WalkPace::from_travel(4.0, 5.0, tiny), None);
        let at = 30000.0f32;
        let ok = WalkPace::from_travel(0.5, 0.5, 0.5).unwrap();
        assert!(at + ok.bored * crate::sim::TICK != at);
    }

    #[test]
    fn a_terrorist_with_a_wounded_leg_keeps_the_old_walk() {
        let (sim, got) = paced_man(Alertness::Bored, true, TEST_PACE, |npc, _| npc.health.leg_wounds = 1);
        assert!((got - WALK_SPEED).abs() < 12.0, "{got}");
        assert_eq!(sim.npcs[0].legs, None);
    }

    /// Each motion of `LEG_MOTIONS` at its own speed: 50 units a second and 10 more for each in the list
    fn test_legs() -> LegPace {
        LegPace::from_travel(|name| LEG_MOTIONS.iter().position(|&m| m == name).map(|i| (50.0 + 10.0 * i as f32) * MOTION_FRAME_TIME)).unwrap()
    }

    /// `paced_man` with the legs' table on
    fn table_man(alertness: Alertness, tweak: impl FnOnce(&mut crate::sim::characters::Npc, &mut Mind)) -> (crate::sim::Sim, f32) {
        table_man_by(test_legs(), alertness, tweak)
    }

    /// `table_man` with the table `table`
    fn table_man_by(table: LegPace, alertness: Alertness, tweak: impl FnOnce(&mut crate::sim::characters::Npc, &mut Mind)) -> (crate::sim::Sim, f32) {
        let mut sim = crate::sim::two_rooms_fixture::sim([400.0, 0.0, -100.0, 500.0, 300.0, 150.0], 0.0);
        (sim.terrorist_pace, sim.terrorist_legs) = (true, true);
        (sim.pace, sim.leg_pace) = (Some(TEST_PACE), Some(table));
        let plan = Plan { roe: Roe::Investigate, route: vec![Step::Move([0.0, 0.0, 300.0])], ..Plan::default() };
        let mut npc = crate::sim::characters::Npc { pos: [0.0, 0.0, -50.0], floor: 0.0, yaw: 0.0, terrorist: true, class: crate::equipment::MotionClass::Terrorist, stance: Some(Stance::Stand), ..Default::default() };
        let mut m = mind(alertness).with_orders(0, Rc::new(Orders { plan, ..Orders::default() }));
        tweak(&mut npc, &mut m);
        npc.mind = Some(m);
        sim.npcs.push(npc);
        sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        let start = sim.npcs[0].pos[2];
        for _ in 0..(1.0 / crate::sim::TICK) as usize {
            sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        }
        let got = sim.npcs[0].pos[2] - start;
        (sim, got)
    }

    #[test]
    fn a_terrorists_legs_go_by_gait_wound_boredom_and_panic() {
        use Gait::{Creep, Run, Walk};
        use Way::{Ahead, Back, Left, Right};
        // (gait, way, wounded, bored, panic)
        for (gait, way, wounded, bored, panic, want) in [
            (Run, Ahead, false, false, false, "rmu_wk3"), (Run, Ahead, false, true, false, "rmu_wk3"),
            (Walk, Ahead, false, false, false, "rmu_wk2"), (Walk, Ahead, false, true, false, "rmu_wk0"),
            (Creep, Ahead, false, false, false, "rmu_wk1"), (Creep, Ahead, false, true, false, "rmu_wk0"),
            (Run, Ahead, true, false, false, "rmu_wrn"), (Walk, Ahead, true, false, false, "rmu_wwk2"),
            (Creep, Ahead, true, false, false, "rmu_wwk1"), (Walk, Ahead, true, true, false, "rmu_wwk2"),
            (Run, Ahead, false, false, true, "hmu_rn"), (Walk, Ahead, false, false, true, "hmu_wk2"),
            (Creep, Ahead, false, false, true, "hmu_wk1"), (Walk, Ahead, true, false, true, "rmu_wwk2"),
            // A Bored man who panics walks and creeps as a Bored one, and runs as a panicking one
            (Walk, Ahead, false, true, true, "rmu_wk0"), (Creep, Ahead, false, true, true, "rmu_wk0"),
            (Run, Ahead, false, true, true, "hmu_rn"),
            (Walk, Back, false, false, false, "rmu_bk1"), (Creep, Back, false, true, false, "rmu_bk1"),
            (Run, Back, false, false, false, "rmu_bk2"), (Walk, Back, true, false, false, "rmu_wbk2"),
            (Run, Back, true, false, false, "rmu_wbk2"), (Creep, Back, true, false, false, "rmu_wbk1"),
            (Walk, Back, false, true, true, "hmu_bk2"), (Run, Back, false, false, true, "hmu_bk2"),
            (Creep, Back, false, false, true, "hmu_bk1"),
            (Walk, Left, false, false, false, "tms_l1"), (Creep, Left, false, true, true, "tms_l1"),
            (Run, Left, false, false, false, "tms_l2"), (Walk, Right, false, false, false, "tms_r1"),
            (Run, Right, false, false, false, "tms_r2"), (Walk, Left, true, false, false, "tmu_wlf1"),
            (Run, Right, true, false, false, "tmu_wrt1"),
        ] {
            assert_eq!(leg_motion(gait, way, wounded, bored, panic), want, "{gait:?} {way:?} wounded {wounded} bored {bored} panic {panic}");
            assert!(LEG_MOTIONS.contains(&want), "{want} has no snapshot number");
        }
    }

    #[test]
    fn under_the_legs_table_a_wounded_terrorist_limps_at_the_wounded_motions_pace() {
        for alertness in [Alertness::Bored, Alertness::Alert] {
            let (sim, got) = table_man(alertness, |npc, _| npc.health.leg_wounds = 1);
            assert_eq!(sim.npcs[0].legs, Some("rmu_wwk2"), "{alertness:?}");
            let want = test_legs().speed("rmu_wwk2").unwrap();
            assert!((got - want).abs() < 8.0, "{alertness:?} {got} not {want}");
        }
        let (sim, got) = table_man(Alertness::Alert, |_, _| {});
        assert_eq!(sim.npcs[0].legs, Some("rmu_wk2"));
        assert!((got - test_legs().speed("rmu_wk2").unwrap()).abs() < 8.0, "{got}");
    }

    #[test]
    fn under_the_legs_table_a_run_plays_the_terrorists_own_run() {
        for (leg_wounds, motion) in [(0, "rmu_wk3"), (1, "rmu_wrn")] {
            let (mind, npc) = (mind(Alertness::Alert), crate::sim::characters::Npc { terrorist: true, class: crate::equipment::MotionClass::Terrorist, health: crate::combat::Health { leg_wounds, ..crate::combat::Health::new() }, ..Default::default() });
            let mut mind = mind;
            mind.gait = Gait::Run;
            assert_eq!(mind.walk_speed(&npc, Some(TEST_PACE), Some(test_legs()), false), test_legs().speed(motion).unwrap(), "{motion}");
            assert_eq!(mind.walk_speed(&npc, Some(TEST_PACE), None, false), RUN_SPEED, "without the table");
        }
    }

    #[test]
    fn under_the_legs_table_a_speed_a_step_set_is_kept_and_its_gaits_legs_still_play() {
        let (sim, got) = table_man(Alertness::Bored, |npc, m| {
            npc.health.leg_wounds = 1;
            m.speed = Some(200.0);
        });
        assert_eq!(sim.npcs[0].legs, Some("rmu_wwk1"));
        assert!((got - 200.0).abs() < 12.0, "{got}");
    }

    // Facing a quarter turn to the right of his way he steps to his left, and to the left of it to his right
    #[test]
    fn a_side_step_goes_left_or_right_by_which_way_he_faces() {
        use super::super::fight::{Stride, walk_facing};
        for (aim, want) in [(90.0, "tms_l1"), (-90.0, "tms_r1")] {
            let mut m = mind(Alertness::Alert);
            let (yaw, stride) = walk_facing(0.0, aim);
            assert_eq!(stride, Stride::Side);
            m.face_stride(stride, yaw, 0.0);
            assert_eq!(m.table_legs(Gait::Walk, false), want, "aim {aim}");
        }
    }

    #[test]
    fn every_leg_motion_in_the_games_files_travels() {
        if !std::path::Path::new("data/motion").is_dir() {
            return;
        }
        let pace = LegPace::load().expect("a leg motion is missing or does not travel");
        let walk = WalkPace::load().unwrap();
        for (name, want) in [("rmu_wk0", walk.bored), ("rmu_wk2", walk.walk), ("rmu_wk1", walk.creep)] {
            assert_eq!(pace.speed(name), Some(want), "{name}");
        }
    }

    // A leg clip that is missing, or does not travel, takes only its own row out: the man who would play it walks
    // as with no table, and every other row stands
    #[test]
    fn one_missing_leg_clip_takes_only_its_own_row_out_of_the_table() {
        let speed = |name: &str| 50.0 + 10.0 * LEG_MOTIONS.iter().position(|&m| m == name).unwrap() as f32;
        for bad in [None, Some(0.0)] {
            let table = LegPace::from_travel(|name| if name == "rmu_wk2" { bad } else { Some(speed(name) * MOTION_FRAME_TIME) }).expect("the other rows stand");
            assert_eq!(table.speed("rmu_wk2"), None, "{bad:?}");
            assert!((table.speed("rmu_wk0").unwrap() - speed("rmu_wk0")).abs() < 0.1, "{bad:?}");
            for (alertness, legs, want) in [(Alertness::Ready, "rmu_wk2", TEST_PACE.walk), (Alertness::Bored, "rmu_wk0", speed("rmu_wk0"))] {
                let (sim, got) = table_man_by(table, alertness, |_, _| {});
                assert_eq!(sim.npcs[0].legs, Some(legs), "{bad:?} {alertness:?}");
                assert!((got - want).abs() < 8.0, "{bad:?} {alertness:?}: {got} for {want}");
            }
        }
        assert_eq!(LegPace::from_travel(|_| None), None);
    }

    #[test]
    fn a_step_that_set_a_speed_keeps_its_speed_and_plays_no_pace_legs() {
        for explicit in [166.0, 200.0, 244.0] {
            let (sim_on, on) = paced_man(Alertness::Bored, true, TEST_PACE, |_, m| m.speed = Some(explicit));
            let (_, off) = paced_man(Alertness::Bored, false, TEST_PACE, |_, m| m.speed = Some(explicit));
            assert!((on - off).abs() < 1.0, "{explicit}: {on} against {off}");
            assert_eq!(sim_on.npcs[0].legs, None, "{explicit}");
        }
    }

    #[test]
    fn a_man_stepping_aside_plays_no_walk_legs() {
        let m = mind(Alertness::Bored);
        assert_eq!(m.legs_at(Gait::Walk, true), Some("rmu_wk0"));
        assert_eq!(m.legs_at(Gait::Walk, false), None);
        assert_eq!(m.legs_at(Gait::Run, true), None);
    }

    #[test]
    fn a_body_in_a_cabin_is_not_stopped_by_the_wall_of_an_outdoor_room_that_shares_its_floor() {
        // Room 2 stands far to the side (x 400 to 500) but its floor lies in the same plane across the aisle, and its wall across it
        let sim = crate::sim::two_rooms_fixture::sim([400.0, 0.0, -100.0, 500.0, 300.0, 150.0], 0.0);
        let mut sim = walker_in(sim, [0.0, 0.0, -50.0], [0.0, 0.0, 300.0]);
        let furthest = furthest_walked(&mut sim, 8.0);
        assert!(furthest > 200.0, "the cabin's body was stopped by an outdoor wall: z {furthest}");
    }

    #[test]
    fn a_body_is_not_stopped_by_the_wall_of_a_room_whose_floor_is_twenty_units_above_its_own() {
        let sim = crate::sim::two_rooms_fixture::sim([400.0, 0.0, -100.0, 500.0, 300.0, 150.0], 20.0);
        let mut sim = walker_in(sim, [0.0, 0.0, -50.0], [0.0, 0.0, 300.0]);
        let furthest = furthest_walked(&mut sim, 8.0);
        assert!(furthest > 200.0, "the body was stopped by the wall of a room above: z {furthest}");
    }

    #[test]
    fn a_body_that_crosses_a_link_into_another_room_is_stopped_by_that_rooms_wall_once_it_is_in_it() {
        // From room 1 only, through the doorway at z -100 into room 2, toward its wall. Room 1 has a wall of its own at z 20,
        // beyond the doorway: room 1's walls no longer count for it once it is through
        let mut sim = walker_in(crate::sim::two_rooms_fixture::linked(), [0.0, 0.0, -250.0], [0.0, 0.0, 300.0]);
        sim.world.add_room_wall(1, 20.0, 300.0, 500.0);
        sim.world.set_solid_rooms(sim.applied_rooms.as_deref());
        let furthest = furthest_walked(&mut sim, 10.0);
        assert!(furthest > 40.0 && furthest < 100.0, "z {furthest}: it should come to room 2's wall at z 100 (63.75), through room 1's wall at z 20");
    }

    #[test]
    fn a_body_does_not_enter_a_room_it_has_no_link_to() {
        // Room 2 overlaps the aisle with no doorway to it and its wall across the aisle: the body never comes to be in it
        let sim = crate::sim::two_rooms_fixture::wall_of_a_room_nobody_is_in();
        let mut sim = walker_in(sim, [0.0, 0.0, -250.0], [0.0, 0.0, 300.0]);
        let furthest = furthest_walked(&mut sim, 10.0);
        assert!(furthest > 200.0, "z {furthest}");
        assert_eq!(sim.npcs[0].floor, 0.0);
    }

    #[test]
    fn a_body_does_not_step_up_onto_the_floor_of_a_room_it_is_not_in() {
        // Room 2's floor, 20 up, covers the aisle, and room 2 reaches over it from y 20: the body stays on room 1's floor all the way
        for volume in [[400.0, 0.0, -100.0, 500.0, 300.0, 150.0], [-500.0, 20.0, -100.0, 500.0, 300.0, 150.0]] {
            let sim = crate::sim::two_rooms_fixture::sim(volume, 20.0);
            let mut sim = walker_in(sim, [0.0, 0.0, -50.0], [0.0, 0.0, 300.0]);
            for _ in 0..(8.0 / crate::sim::TICK) as usize {
                sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
                assert_eq!((sim.npcs[0].floor, sim.npcs[0].pos[1]), (0.0, 0.0), "at z {} of {volume:?}", sim.npcs[0].pos[2]);
            }
            assert!(sim.npcs[0].pos[2] > 200.0);
        }
    }

    #[test]
    fn keeping_apart_does_not_push_a_body_nearer_a_wall_than_it_walks() {
        // A still man 20 from a wall's far side of the other: pushed toward the wall, the walker's radius (36.25) keeps it off
        // by more than the player's (30) does
        let mut sim = crate::sim::two_rooms_fixture::wall_of_a_room_nobody_is_in();
        sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        put_up_the_wall(&mut sim);
        let pushed = crate::sim::characters::Npc { pos: [0.0, 0.0, 40.0], floor: 0.0, stance: Some(Stance::Stand), mind: Some(mind(Alertness::Bored)), ..Default::default() };
        let still = crate::sim::characters::Npc { pos: [0.0, 0.0, 20.0], floor: 0.0, stance: Some(Stance::Stand), ..Default::default() };
        sim.npcs.push(pushed);
        sim.npcs.push(still);
        for _ in 0..(2.0 / crate::sim::TICK) as usize {
            sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        }
        let z = sim.npcs[0].pos[2];
        assert!(z > 45.0, "it was not pushed: z {z}");
        assert!(z <= 100.0 - 36.25 + 0.5, "pushed to z {z}, into the walker's clearance of the wall");
    }

    /// The wall's state as the shots and the next man's turn see it: nothing stops at it (hidden), or something does
    fn wall_stops(sim: &crate::sim::Sim) -> bool {
        sim.world.wall_clearance(&crate::collision::Player::new([0.0, 0.0, 95.0])) < 1e6
    }

    #[test]
    fn what_is_solid_is_the_operatives_again_as_soon_as_a_terrorists_walk_is_done() {
        let sim = crate::sim::two_rooms_fixture::wall_of_a_room_nobody_is_in();
        let mut sim = walker_in(sim, [0.0, 0.0, -50.0], [0.0, 0.0, 300.0]);
        // The operatives' set is what is solid between the actors' turns; the wall is not in it
        sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        assert!(!wall_stops(&sim));
        let applied = sim.applied_rooms.clone();
        let mut ev = Vec::new();
        for _ in 0..30 {
            sim.terrorists(crate::sim::TICK, &[], &mut ev);
            assert_eq!(sim.applied_rooms, applied, "the operatives' rooms were not put back");
            assert!(!wall_stops(&sim), "the wall of the walker's room stayed solid for the next actor");
        }
        assert!(sim.npcs[0].pos[2] > -50.0, "it did not walk");
    }

    #[test]
    fn a_body_is_asked_its_rooms_as_a_player_standing_there_is_and_what_is_solid_is_put_back() {
        let mut sim = crate::sim::two_rooms_fixture::wall_of_a_room_nobody_is_in();
        put_up_the_wall(&mut sim);
        sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        assert!(!wall_stops(&sim));
        let applied = sim.applied_rooms.clone();
        let mut state = crate::sim::WalkRooms::default();
        let own = crate::sim::Sim::rooms_of_body(&sim.visibility, &sim.level, &sim.world, None, true, [0.0, 0.0, 50.0], &mut state);
        let before = crate::sim::Sim::enter_rooms(&mut sim.world, &mut sim.applied_rooms, own);
        assert!(wall_stops(&sim), "during the walk the wall of the body's room stops it");
        crate::sim::Sim::leave_rooms(&mut sim.world, &mut sim.applied_rooms, before);
        assert!(!wall_stops(&sim), "right after, it does not");
        assert_eq!(sim.applied_rooms, applied);
    }

    /// How many of the falls of a man killed beside the wall of a room no operative is in end up through that wall (`depth` past what a
    /// pose may poke), the walls all solid to judge by
    fn falls_through_the_wall(rule: bool, corpse_clear: bool, ticks: usize) -> Option<(usize, usize)> {
        let chars = crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc")?;
        let mut sim = crate::sim::two_rooms_fixture::wall_of_a_room_nobody_is_in();
        sim.characters = Some(chars);
        sim.corpse_clear = corpse_clear;
        sim.body_rooms = rule;
        sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        put_up_the_wall(&mut sim);
        let (mut through, mut all) = (0, 0);
        for (k, z) in (0..8).flat_map(|k| [65.0f32, 70.0, 75.0, 80.0].map(|z| (k, z))) {
            for from in [crate::combat::Facing::Front, crate::combat::Facing::Back] {
                let npc = crate::sim::characters::Npc { pos: [0.0, 0.0, z], floor: 0.0, yaw: 45.0 * k as f32, stance: Some(Stance::Stand), mind: Some(mind(Alertness::Bored)), ..Default::default() };
                sim.npcs.push(npc);
                let i = sim.npcs.len() - 1;
                let applied = sim.applied_rooms.clone();
                // Killed as the plan's kills are: its fall motion named, then chosen
                let how = sim.npcs[i].posture();
                sim.npcs[i].health.hp = 0.0;
                sim.npcs[i].health.state = crate::combat::NpcState::Dead { motion: crate::combat::plan_death_motion(from, 3, how), start: 0.0 };
                sim.fell(i, from);
                assert_eq!(sim.applied_rooms, applied, "what is solid was not put back");
                assert!(!wall_stops(&sim));
                // Its fall goes on over the next ticks, its head held off the walls of its own rooms, and none of that
                // leaves them solid after (checked between the actors' turns by the union being put back each tick)
                for _ in 0..ticks {
                    sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
                    assert_eq!(sim.applied_rooms, applied, "what is solid was not put back during the fall");
                    assert!(!wall_stops(&sim));
                }
                // Judged with everything solid
                let mut whole = crate::collision::CollisionWorld::from_level(sim.level.as_ref(), crate::collision::Params::default());
                whole.add_room_wall(2, 100.0, 300.0, 500.0);
                let chars = sim.characters.as_ref().unwrap();
                all += 1;
                let depth = crate::sim::characters::corpse_through_walls(chars, &whole, &sim.npcs[i], 1).map_or(0.0, |(d, _)| d);
                if depth > crate::sim::characters::CORPSE_POKE {
                    through += 1;
                }
            }
        }
        Some((through, all))
    }

    #[test]
    fn a_man_killed_beside_the_wall_of_a_room_no_operative_is_in_is_laid_down_clear_of_it() {
        let (Some((off, _)), Some((on, all))) = (falls_through_the_wall(false, true, 0), falls_through_the_wall(true, true, 0)) else { return };
        assert!(off > 0, "the fixture shows nothing: no fall of {all} goes through the wall with the rule off");
        assert!(on < off, "{on} of {all} falls end through the wall with the rule on, {off} with it off");
    }

    #[test]
    fn keeping_apart_with_the_rule_off_still_pushes_as_far_as_the_players_clearance() {
        // The same still man and the same wall, as an older recording had them: the push stops 30 (the player's radius) off the wall
        let mut sim = crate::sim::two_rooms_fixture::wall_of_a_room_nobody_is_in();
        sim.body_rooms = false;
        sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        put_up_the_wall(&mut sim);
        sim.npcs.push(crate::sim::characters::Npc { pos: [0.0, 0.0, 40.0], floor: 0.0, stance: Some(Stance::Stand), mind: Some(mind(Alertness::Bored)), ..Default::default() });
        sim.npcs.push(crate::sim::characters::Npc { pos: [0.0, 0.0, 20.0], floor: 0.0, stance: Some(Stance::Stand), ..Default::default() });
        for _ in 0..(2.0 / crate::sim::TICK) as usize {
            sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        }
        let z = sim.npcs[0].pos[2];
        assert!(z > 66.0 && z <= 70.5, "pushed to z {z}");
    }

    #[test]
    fn walking_in_its_own_rooms_puts_back_what_was_solid_and_gives_the_floor_of_those_rooms() {
        let mut sim = crate::sim::two_rooms_fixture::sim([400.0, 0.0, -100.0, 500.0, 300.0, 150.0], 20.0);
        put_up_the_wall(&mut sim);
        sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        let applied = sim.applied_rooms.clone();
        let mut npc = crate::sim::characters::Npc { pos: [0.0, 0.0, -50.0], floor: 0.0, stance: Some(Stance::Stand), ..Default::default() };
        let (to, floor) = crate::sim::Sim::walk_in_own_rooms(&mut sim.world, &mut sim.applied_rooms, &sim.visibility, &sim.level, None, true, false, false, &mut npc, [0.0, 4.0], crate::sim::TICK);
        assert_eq!(sim.applied_rooms, applied);
        assert!(!wall_stops(&sim));
        // Room 2's floor, 20 up, holds it up under the operatives' rooms but not under its own
        assert_eq!((to[1], floor), (0.0, Some(0.0)));
        assert_eq!(sim.world.ground_at(0.0, -46.0, 60.0), Some(20.0), "with everything in force the higher floor is there");
    }

    /// A level of the game's data with its `.sht`, nobody in it, under the live game's rules, with `Sim::area_floors` as
    /// `rule` says; None without the data
    fn seam_level(map: &str, rule: bool) -> Option<crate::sim::Sim> {
        if !std::path::Path::new(map).exists() {
            assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and {map} is missing");
            return None;
        }
        let setup = crate::net::proto::Setup { map: map.to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap_or_else(|e| panic!("{map} is there but does not load: {e}"));
        crate::recording::Rules::live(&crate::recording::LiveSettings::default(), false, &[]).apply(&mut sim);
        sim.load_ladder_walls();
        assert!(sim.sht.is_some(), "{map} is there but its .sht is not");
        sim.area_floors = rule;
        Some(sim)
    }

    /// M10's hold, where a link of the storey 460 up runs across the way out: a hostage walking to the stairs passes under it
    /// and climbs them. Without the rule (older recordings) she is refused every step at that line
    #[test]
    fn a_hostage_in_the_hold_of_m10_walks_under_the_link_overhead_and_up_the_stairs() {
        for rule in [false, true] {
            let Some(mut sim) = seam_level("data/map/CL10/CL10.map", true) else { return };
            sim.link_floor = rule;
            let mut npc = crate::sim::characters::Npc { pos: [39906.0, 31397.0, 33331.0], floor: 31397.0, stance: Some(Stance::Stand), ..Default::default() };
            for [x, z] in [[39721.0, 33306.0], [39605.0, 33291.0], [39111.0, 33334.0], [38612.0, 33342.0]] {
                for _ in 0..600 {
                    let (dx, dz) = (x - npc.pos[0], z - npc.pos[2]);
                    let left = dx.hypot(dz);
                    if left < 5.0 {
                        break;
                    }
                    let d = [dx / left * 4.0, dz / left * 4.0];
                    let from = [npc.pos[0], npc.floor, npc.pos[2]];
                    let (to, floor) = crate::sim::Sim::walk_in_own_rooms(&mut sim.world, &mut sim.applied_rooms, &sim.visibility, &sim.level, sim.sht.as_ref(), sim.culling, sim.area_floors, sim.link_floor, &mut npc, d, crate::sim::TICK);
                    let floor = floor.unwrap_or(npc.floor);
                    npc.pos = [to[0], npc.pos[1] + floor - npc.floor, to[2]];
                    npc.floor = floor;
                    crate::sim::Sim::advance_body(&sim.visibility, &sim.level, sim.sht.as_ref(), &mut npc.walk_rooms, from, [to[0], floor, to[2]]);
                }
            }
            let end = [npc.pos[0], npc.floor, npc.pos[2]];
            if rule {
                assert!(end[0] < 38700.0 && end[1] > 31800.0, "not up the stairs: {end:?}");
            } else {
                assert!(end[0] > 39700.0, "walked on without the rule: {end:?}");
            }
        }
    }

    /// M25's hall, at the line where areas (6, 0) and (42, 0) meet: a step aside that ends a hair short of the line, where
    /// rounding leaves a body no floor of its own area, does not put it in the next room. Followed there on this side of the
    /// line, it was refused every step on (its way led over the line it never crossed)
    #[test]
    fn a_step_aside_ending_at_a_rooms_edge_leaves_nobody_in_the_next_room() {
        use crate::sim::people::{Who, Yield};
        let lost = |rule: bool| {
            let mut sim = seam_level("data/map/rm04/rm04.map", true)?;
            sim.follow_floor = rule;
            sim.players.iter_mut().for_each(|p| p.active = false);
            sim.npcs = vec![Default::default(), Default::default()];
            let (a, b) = ([29167.0_f32, 32327.0_f32], [29387.0_f32, 31907.0_f32]);
            let side = |p: V3| (b[0] - a[0]) * (p[2] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
            let mut lost = 0;
            for k in 0..400 {
                let f = 0.3 + 0.4 * k as f32 / 400.0;
                let at = [a[0] + (b[0] - a[0]) * f + 2.4, 32747.0, a[1] + (b[1] - a[1]) * f + 0.9];
                sim.npcs[0] = crate::sim::characters::Npc { pos: at, floor: at[1], stance: Some(Stance::Stand), ..Default::default() };
                sim.npcs[0].walk_rooms.followed = Some(((6, 0), at));
                sim.npcs[1] = crate::sim::characters::Npc { pos: [at[0] + 25.0, at[1], at[2] + 40.0], floor: at[1], yaw: (k % 24) as f32 * 15.0, ..Default::default() };
                sim.npcs[0].people.yielding = Some(Yield { for_whom: Who::Npc(1), since: sim.time });
                sim.npc_yields(&[at, sim.npcs[1].pos], crate::sim::TICK);
                let n = &sim.npcs[0];
                let end = [n.pos[0], n.floor, n.pos[2]];
                lost += usize::from(side(end) > 0.0 && n.walk_rooms.area() != Some((6, 0)));
            }
            Some(lost)
        };
        let Some(before) = lost(false) else { return };
        assert!(before > 0, "no step of the test ends at the edge");
        assert_eq!(lost(true), Some(0));
    }

    /// A body standing at `at` walks `ticks` ticks of `d` each as a terrorist or a hostage walks (`Sim::walk_in_own_rooms`,
    /// its floor and its room moved on after each step as the walkers do): where its feet end
    fn walk_from(sim: &mut crate::sim::Sim, at: V3, d: [f32; 2], ticks: usize) -> V3 {
        let mut npc = crate::sim::characters::Npc { pos: at, floor: at[1], stance: Some(Stance::Stand), ..Default::default() };
        for _ in 0..ticks {
            let from = [npc.pos[0], npc.floor, npc.pos[2]];
            let (to, floor) = crate::sim::Sim::walk_in_own_rooms(&mut sim.world, &mut sim.applied_rooms, &sim.visibility, &sim.level, sim.sht.as_ref(), sim.culling, sim.area_floors, sim.link_floor, &mut npc, d, crate::sim::TICK);
            let floor = floor.unwrap_or(npc.floor);
            npc.pos = [to[0], npc.pos[1] + floor - npc.floor, to[2]];
            npc.floor = floor;
            crate::sim::Sim::advance_body(&sim.visibility, &sim.level, sim.sht.as_ref(), &mut npc.walk_rooms, from, [to[0], floor, to[2]]);
        }
        [npc.pos[0], npc.floor, npc.pos[2]]
    }

    /// On CL02 the jungle path's room 1 meets room 2 a little short of their portal: the faces room 2 keeps start only past
    /// the portal, room 1's floor ends before it, and the `.sht`'s areas meet at their link. A hostage escorted there ran on
    /// the spot for good. Standing on its area's floors, as the original's mover does, it walks on into room 2.
    #[test]
    fn a_hostage_on_cl02s_jungle_path_walks_over_the_seam_of_room_1_and_room_2() {
        let (at, toward): (V3, [f32; 2]) = ([39418.7, 32977.0, 28206.8], [39500.0, 28220.0]);
        let (dx, dz) = (toward[0] - at[0], toward[1] - at[2]);
        let step = RUN_SPEED * crate::sim::TICK / dx.hypot(dz);
        let d = [dx * step, dz * step];
        for rule in [false, true] {
            let Some(mut sim) = seam_level("data/map/Cl02/CL02.map", rule) else { return };
            let end = walk_from(&mut sim, at, d, 30);
            if rule {
                assert!(end[0] > 39460.0 && (end[1] - 32977.0).abs() < 1.0, "held at the seam: {end:?}");
            } else {
                // As an older recording plays it: stopped at the seam
                assert!(end[0] < 39425.0, "the old rule crossed: {end:?}");
            }
        }
    }

    /// The area the walk found a body in is kept as the area it is followed in: one step over CL02's seam leaves the hostage
    /// in room 2's area, with no other move of its room after
    #[test]
    fn the_area_a_walk_ends_in_is_the_area_the_body_is_followed_in() {
        let Some(mut sim) = seam_level("data/map/Cl02/CL02.map", true) else { return };
        let at: V3 = [39421.6, 32977.0, 28207.3];
        let mut npc = crate::sim::characters::Npc { pos: at, floor: at[1], stance: Some(Stance::Stand), ..Default::default() };
        let (to, _) = crate::sim::Sim::walk_in_own_rooms(&mut sim.world, &mut sim.applied_rooms, &sim.visibility, &sim.level, sim.sht.as_ref(), sim.culling, true, sim.link_floor, &mut npc, [7.67, 1.24], crate::sim::TICK);
        let sht = sim.sht.as_ref().unwrap();
        let beyond = sht.area_of([to[0], to[1] + 5.0, to[2]]).expect("a floor where it ended");
        assert!(to[0] > 39425.0, "it did not cross: {to:?}");
        assert_eq!(npc.walk_rooms.area(), Some(beyond), "followed in {:?}, ended over {beyond:?}", npc.walk_rooms.area());
    }

    /// On CL01 a patrolling terrorist was held at the seam of rooms 310 and 312 (at 24654, 32030): no direction in which the
    /// `.sht`'s floors run on and the walls of its own rooms let a body go is refused it under the rule, and the rule before
    /// refuses at least one
    #[test]
    fn a_terrorist_on_cl01_walks_over_the_seam_of_rooms_310_and_312_every_way_its_floors_run() {
        // Its feet on the floor there
        let at: V3 = [24654.0, 33336.9, 32030.0];
        let refused = |rule: bool| -> Option<Vec<usize>> {
            let mut sim = seam_level("data/map/cl01/cl01.map", rule)?;
            let mut out = Vec::new();
            for k in 0..32 {
                let a = (k as f32) * std::f32::consts::TAU / 32.0;
                let d = [a.sin() * 3.0, a.cos() * 3.0];
                // The `.sht`'s floors run on 30 ahead, within a step of the floor here, and the walls of the body's own rooms
                // let it by there (walked with any floor taken)
                let sht = sim.sht.as_ref().unwrap();
                let floors = (1..=10).all(|n| sht.floor_of([at[0] + d[0] * n as f32, at[1] + 5.0, at[2] + d[1] * n as f32]).is_some_and(|(_, y)| (y - at[1]).abs() < crate::sim::nav::STEP));
                let mut npc = crate::sim::characters::Npc { pos: at, floor: at[1], ..Default::default() };
                let own = crate::sim::Sim::rooms_of_body(&sim.visibility, &sim.level, &sim.world, sim.sht.as_ref(), sim.culling, at, &mut npc.walk_rooms);
                let before = crate::sim::Sim::enter_rooms(&mut sim.world, &mut sim.applied_rooms, own);
                let mut body = crate::collision::Player { on_ground: true, ..crate::collision::Player::new(at) };
                for _ in 0..10 {
                    sim.world.step_body_floored(&mut body, d, crate::sim::characters::FALL_RADIUS, &mut (), |s, _, p| Some((s, p[1])));
                }
                crate::sim::Sim::leave_rooms(&mut sim.world, &mut sim.applied_rooms, before);
                let free = body.pos;
                if !floors || (free[0] - at[0]).hypot(free[2] - at[2]) < 20.0 {
                    continue;
                }
                let end = walk_from(&mut sim, at, d, 10);
                if (end[0] - at[0]).hypot(end[2] - at[2]) < 20.0 {
                    out.push(k);
                }
            }
            Some(out)
        };
        let (Some(before), Some(now)) = (refused(false), refused(true)) else { return };
        assert!(!before.is_empty(), "the fixture shows nothing: the rule before refuses no direction");
        assert!(now.is_empty(), "refused under the rule toward the 32nds {now:?}");
    }

    #[test]
    fn two_games_that_differ_only_in_the_room_a_body_walks_in_checksum_apart() {
        let sim = |rule: bool, room: u32| {
            let mut sim = crate::sim::two_rooms_fixture::wall_of_a_room_nobody_is_in();
            sim.body_rooms = rule;
            sim.npcs.push(crate::sim::characters::Npc { pos: [0.0, 0.0, 0.0], floor: 0.0, walk_rooms: crate::sim::WalkRooms { followed: None, room: Some(room) }, ..Default::default() });
            sim
        };
        assert_ne!(sim(true, 1).checksum(), sim(true, 2).checksum());
        // Before the rule the room is no state of the game: an older recording's checksums are as they were
        assert_eq!(sim(false, 1).checksum(), sim(false, 2).checksum());
    }

    #[test]
    fn the_lay_down_of_a_corpse_sees_the_wall_of_the_room_it_is_in() {
        // With the rule on, the clear-of-the-walls lay-down moves falls off the wall; without it nothing does
        let (Some((kept, _)), Some((cleared, all))) = (falls_through_the_wall(true, false, 0), falls_through_the_wall(true, true, 0)) else { return };
        assert!(cleared < kept, "{cleared} of {all} falls end through the wall with the lay-down, {kept} without it");
    }

    #[test]
    fn a_falling_head_is_held_off_the_wall_of_the_room_the_body_is_in_over_the_ticks_of_its_fall() {
        let (Some((off, all)), Some((on, _))) = (falls_through_the_wall(false, false, 90), falls_through_the_wall(true, false, 90)) else { return };
        assert!(on < off, "{on} of {all} bodies lie through the wall after their fall with the rule on, {off} with it off");
    }

    /// A still man 20 behind a man 50 in front of a shut door's leaf (ep04's 902_door01), the front man free to be pushed at it; how far
    /// the front man stands from the leaf's plane after 2 s of keeping apart, with the rule `rule`
    fn pushed_at_a_shut_leaf(rule: bool) -> Option<f32> {
        let path = "data/map/ep04/ep04.map";
        if !std::path::Path::new(path).exists() {
            return None;
        }
        let setup = crate::net::proto::Setup { map: path.to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).ok()?;
        sim.body_rooms = rule;
        let d = sim.doors.iter().position(|d| d.name == "902_door01")?;
        let door = &sim.doors[d];
        let (c, axis) = (door.center(0.0), door.axes[door.thin_axis]);
        let flat = axis[0].hypot(axis[2]);
        let n = [axis[0] / flat, axis[2] / flat];
        let at = |back: f32| [c[0] - n[0] * back, c[2] - n[1] * back];
        let [x, z] = at(50.0);
        let floor = sim.world.ground_at(x, z, c[1] + 40.0)?;
        sim.add_player([0.0, 0.0, 0.0]);
        sim.god = true;
        // Our older rule of pushing the characters apart, which files before `Sim::human_collision` play
        sim.human_collision = false;
        let front = crate::sim::characters::Npc { pos: [x, floor, z], floor, stance: Some(Stance::Stand), mind: Some(mind(Alertness::Bored)), ..Default::default() };
        let [bx, bz] = at(70.0);
        let back = crate::sim::characters::Npc { pos: [bx, floor, bz], floor, stance: Some(Stance::Stand), ..Default::default() };
        sim.npcs.push(front);
        sim.npcs.push(back);
        let still = crate::sim::Input { observer: Some([0.0, 0.0, 0.0]), ..Default::default() };
        for _ in 0..(2.0 / crate::sim::TICK) as usize {
            sim.tick(&[still], crate::sim::TICK);
        }
        let p = sim.npcs[0].pos;
        Some((p[0] - c[0]) * n[0] + (p[2] - c[2]) * n[1])
    }

    #[test]
    fn keeping_apart_does_not_push_a_body_into_a_shut_leaf() {
        let (Some(on), Some(off)) = (pushed_at_a_shut_leaf(true), pushed_at_a_shut_leaf(false)) else { return };
        // The distance along the leaf's thin axis, from the leaf's middle: the leaf is thin, so under the walker's radius is in it
        assert!(on.abs() >= 36.0, "pushed to {on:.1} from the leaf's middle with the rule on ({off:.1} with it off)");
        assert!(off.abs() < on.abs(), "the fixture shows nothing: {off:.1} with the rule off, {on:.1} on");
    }

    #[test]
    fn a_terrorist_investigates_through_a_broken_low_window() {
        if !std::path::Path::new("data/map/rm06/rm06.map").exists() { return; }
        let setup = crate::net::proto::Setup { map: "data/map/rm06/rm06.map".to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        let from = [33220.0, 32767.0, 31460.0];
        let orders = Orders { plan: Plan { roe: Roe::Investigate, ..Plan::default() }, ..Orders::default() };
        sim.npcs.push(crate::sim::characters::Npc { pos: from, floor: from[1], yaw: 0.0,
            stance: Some(Stance::Stand), mind: Some(mind(Alertness::Alert).with_orders(0, Rc::new(orders))), ..Default::default() });
        let pane = sim.panes.iter().position(|p| p.name == "15_glass02").unwrap();
        sim.broken_at[pane] = Some(0.0);
        sim.world.switch_off("15_glass02");
        sim.noises.push(([33220.0, 32817.0, 31620.0], 1000.0, Noise::Sound));
        for _ in 0..600 {
            sim.tick(&[], crate::sim::TICK);
            if sim.npcs[0].pos[2] >= 31580.0 { break; }
        }
        assert!(sim.npcs[0].pos[2] >= 31580.0, "{:?}", sim.npcs[0].pos);
    }

    #[test]
    fn a_defending_terrorist_spooks_but_stays_put_and_its_trigger_plan_sends_it_running() {
        // Defending, it turns its weapon toward a sound but stays where it is
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        sim.noises.push(([200.0, 50.0, 300.0], 1000.0, Noise::Sound));
        wait(&mut sim, 0.5);
        let n = &sim.npcs[0];
        assert!(n.aiming && !n.walking && n.pos == [0.0, 0.0, 300.0]);
        assert_eq!(n.mind.as_ref().unwrap().threat, Threat::Suspicious);
        // Its team's plan says to advance at a run on gunfire near by: it does
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        let rush = Reaction {
            name: "Rush".into(), priority: 0, only: false, when: vec![Condition::ImmediateThreat],
            plan: Plan { roe: Roe::Advance, speed: Speed::Blitz, ..Plan::default() },
        };
        let mind = sim.npcs[0].mind.take().unwrap().with_orders(0, Rc::new(Orders { reactions: vec![rush], ..Orders::default() }));
        sim.npcs[0].mind = Some(mind);
        sim.noises.push(([200.0, 50.0, 300.0], 10000.0, Noise::Sound));
        wait(&mut sim, 2.0 * crate::sim::TICK);
        sim.noises.push(([200.0, 50.0, 300.0], 10000.0, Noise::Sound));
        wait(&mut sim, crate::sim::TICK);
        let (n, m) = (&sim.npcs[0], sim.npcs[0].mind.as_ref().unwrap());
        assert_eq!((m.active, m.plan().roe, m.threat), (Some(0), Roe::Advance, Threat::Immediate));
        assert!(n.walking && n.gait == Gait::Run, "{:?}", n.pos);
    }

    #[test]
    fn a_team_takes_cover_in_a_wedge_behind_its_first() {
        // Watching along +z: the others stand back along -z and aside, in pairs
        let (watch, at) = ([0.0, 0.0, 1000.0], [0.0, 0.0, 0.0]);
        let spots: Vec<V3> = (0..5).map(|k| cover_spot(watch, at, k)).collect();
        assert_eq!(spots, [[0.0, 0.0, 0.0], [-150.0, 0.0, -150.0], [150.0, 0.0, -150.0], [-300.0, 0.0, -300.0], [300.0, 0.0, -300.0]]);
        // Facing what they watch, fanned out
        assert_eq!(cover_yaw(watch, at, 0, 1), 0.0);
        assert_eq!([0, 1, 2].map(|k| cover_yaw(watch, at, k, 3)), [0.0, 45.0, -45.0]);
        assert_eq!([0, 1, 2, 3].map(|k| cover_yaw(watch, at, k, 4)), [-18.0, 18.0, -18.0, 36.0]);
        // In the game, they go there and stay, facing it
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        let plan = Plan { route: vec![Step::Cover { watch: [-400.0, 0.0, -300.0], at: [-200.0, 0.0, 200.0] }, Step::Move([300.0, 0.0, 300.0])], ..Plan::default() };
        let mind = sim.npcs[0].mind.take().unwrap().with_orders(0, Rc::new(Orders { plan, ..Orders::default() }));
        sim.npcs[0].mind = Some(mind);
        away(&mut sim, 4.0);
        let n = &sim.npcs[0];
        assert!(crate::sim::dist3([n.pos[0], 0.0, n.pos[2]], [-200.0, 0.0, 200.0]) <= 31.0 && !n.walking, "{:?}", n.pos);
        let toward = (-200.0f32).atan2(-500.0).to_degrees();
        assert!((n.yaw - toward).rem_euclid(360.0).min((toward - n.yaw).rem_euclid(360.0)) < 1.0, "{} not {toward}", n.yaw);
        assert!(n.mind.as_ref().unwrap().covering);
    }

    /// A gun file of 800 rounds a minute
    const RIFLE: &str = "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"long arm\"\n\"subgun\"\n\"long arm\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n5.70\n7.23\n18.12\n25.86\n44.49\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n";

    /// When the terrorist of `standoff`, `far` from the player, fires in `seconds`, its gun an MP5K with no file (a round
    /// each 0.1 s) on `mode`
    fn rounds_at(far: f32, rule: bool, brain: bool, mode: Option<crate::weapon::Mode>, skill: f32, seconds: f32) -> Vec<f32> {
        let mut sim = standoff([0.0, 0.0, far - 350.0], 180.0);
        (sim.held_auto, sim.original_brain, sim.god) = (rule, brain, true);
        let m = sim.npcs[0].mind.as_mut().unwrap();
        (m.fire, m.skill) = (mode, skill);
        let mut times = Vec::new();
        for _ in 0..(seconds / crate::sim::TICK) as usize {
            if sim.tick(&[crate::sim::Input::default()], crate::sim::TICK).iter().any(|e| matches!(e, crate::sim::Event::Log(l) if l.contains("fires at player 0"))) {
                times.push(sim.time);
            }
        }
        times
    }

    fn gaps_of(times: &[f32]) -> Vec<f32> {
        times.windows(2).map(|w| w[1] - w[0]).collect()
    }

    // Near, the spread across never passes the limit: once he fires he holds the trigger and the magazine goes at the gun's rate
    #[test]
    fn a_full_auto_gun_is_held_down_until_the_magazine_is_empty() {
        for brain in [false, true] {
            let times = rounds_at(500.0, true, brain, None, 0.4, 8.0);
            assert!(times.len() >= 30, "brain {brain}: {times:?}");
            assert!(gaps_of(&times[..30]).iter().all(|&g| g <= 0.1 + crate::sim::TICK + 1e-3), "brain {brain}: {times:?}");
            // The gun's own rate over the run, not the ticks'
            assert!((times[29] - times[0] - 2.9).abs() <= crate::sim::TICK + 1e-3, "brain {brain}: {}", times[29] - times[0]);
            let before = rounds_at(500.0, false, brain, None, 0.4, 8.0);
            assert!(gaps_of(&before).iter().any(|&g| g > 0.3), "brain {brain}: the rule off {before:?}");
        }
    }

    /// The ticks on which the terrorist fires, over `seconds`, with `each` done before every tick
    fn shots_over(sim: &mut crate::sim::Sim, seconds: f32, mut each: impl FnMut(&mut crate::sim::Sim)) -> Vec<f32> {
        let mut times = Vec::new();
        for _ in 0..(seconds / crate::sim::TICK).round() as usize {
            each(sim);
            if sim.tick(&[crate::sim::Input::default()], crate::sim::TICK).iter().any(|e| matches!(e, crate::sim::Event::Log(l) if l.contains("fires at player 0"))) {
                times.push(sim.time);
            }
        }
        times
    }

    /// The terrorist of `standoff`, holding his trigger down
    fn holding(at: V3) -> crate::sim::Sim {
        let mut sim = standoff(at, 180.0);
        (sim.held_auto, sim.original_brain, sim.god) = (true, true, true);
        assert!(shots_over(&mut sim, 1.5, |_| {}).len() >= 5);
        sim
    }

    /// The terrorist's flinch played over `seconds`: the log's rounds in that time
    fn flinching(sim: &mut crate::sim::Sim, seconds: f32) -> Vec<f32> {
        let flinch = |sim: &mut crate::sim::Sim| sim.npcs[0].health.state = crate::combat::NpcState::Reacting { motion: "thwu_bf", start: sim.time };
        let times = shots_over(sim, seconds, flinch);
        sim.npcs[0].health.state = crate::combat::NpcState::Idle;
        times
    }

    fn pull_of(sim: &crate::sim::Sim) -> Option<Pull> {
        sim.npcs[0].mind.as_ref().unwrap().pulled
    }

    // Dazed, the trigger is let go for as long as the daze runs, and after it the rounds come at the gun's rate
    #[test]
    fn a_daze_lets_the_held_trigger_go() {
        let mut sim = holding([0.0, 0.0, 150.0]);
        sim.bullet_stun = true;
        let now = sim.time;
        sim.npcs[0].mind.as_mut().unwrap().stun(2, crate::sim::original_ai::StunSource::Blast, now);
        assert!(flinching(&mut sim, 0.3).is_empty());
        assert!(shots_over(&mut sim, 0.1, |_| {}).is_empty(), "the daze outlasts the flinch");
        assert!(pull_of(&sim).is_none());
        let after = shots_over(&mut sim, 1.5, |_| {});
        assert!(after.len() >= 3 && gaps_of(&after).iter().all(|&g| g >= 0.1 - 1e-3), "{after:?}");
    }

    // Wounded with no stun he flinches and his trigger stays down: the same hold goes on after, no round owed
    #[test]
    fn a_wound_with_no_stun_keeps_the_trigger_down() {
        let mut sim = holding([0.0, 0.0, 150.0]);
        sim.bullet_stun = true;
        let before = pull_of(&sim).expect("held").rounds;
        flinching(&mut sim, 0.6);
        let over = sim.time;
        let after = shots_over(&mut sim, 0.5, |_| {});
        assert!(after.first().is_some_and(|&t| t - over <= 2.0 * crate::sim::TICK), "the same pull goes on: {after:?} from {over}");
        assert!(pull_of(&sim).is_some_and(|p| p.rounds > before), "{before} then {:?}", pull_of(&sim));
        assert!(after.len() >= 4 && gaps_of(&after).iter().all(|&g| g >= 0.1 - crate::sim::TICK - 1e-3), "{after:?}");
    }

    // Blinded by a flash, his spread stands stunned and open: he closes it from there, not from where it was
    #[test]
    fn a_blinding_flash_holds_the_spread_open() {
        let mut sim = gazer(true);
        stand_for(&mut sim, 2.0);
        let settled = spread_of(&sim).angle;
        sim.effective_flashes = true;
        sim.stun_reaction = true;
        let mut ev = Vec::new();
        sim.stun_terrorist(0, 2, crate::sim::original_ai::StunSource::Flash, 1.0, &mut ev);
        stand_for(&mut sim, 0.5);
        let a = spread_of(&sim);
        assert!(a.angle > 4.0 * settled && a.since == 0.0, "{settled} then {a:?}");
    }

    // The gate measures the spread as this tick leaves it: a swing that opens it past the limit holds the round
    #[test]
    fn the_held_gate_reads_the_spread_as_the_tick_leaves_it() {
        let fired_on = |turn: bool| {
            let mut sim = holding([0.0, 0.0, 500.0]);
            let m = sim.npcs[0].mind.as_mut().unwrap();
            (m.aim.angle, m.aim.from, m.aim.since) = (170.0 / 850.0, 170.0 / 850.0, 0.0);
            m.next_shot = sim.time;
            if turn {
                sim.players[0].player.pos = [150.0, 0.0, -336.0];
            }
            !shots_over(&mut sim, crate::sim::TICK, |_| {}).is_empty()
        };
        assert!(fired_on(false), "he holds on where nothing changes");
        assert!(!fired_on(true));
    }

    // Held, the rounds go at the rate of the gun's file, 800 a minute and not the 600 guessed for its kind
    #[test]
    fn a_held_gun_fires_at_the_rate_of_its_file() {
        let rounds = |rule: bool| {
            let mut sim = puppets([0.0, 0.0, 150.0]);
            (sim.held_auto, sim.original_brain, sim.god) = (rule, true, true);
            let times = shots_over(&mut sim, 3.0, |_| {});
            (times[20] - times[0]) / 20.0
        };
        assert!((rounds(true) - 0.075).abs() < 2e-3, "{}", rounds(true));
        assert!(rounds(false) >= 0.099, "{}", rounds(false));
    }

    // Held, the trigger is let go only where the spread across at him passes the limit, far past the one that let him start
    #[test]
    fn a_held_trigger_is_let_go_where_the_spread_grows_too_wide_at_the_man() {
        // The longest wait between rounds after the spread is thrown `across` wide at the man, a second into the burst
        let wait_after = |rule: bool, across: f32| {
            let mut sim = standoff([0.0, 0.0, 500.0], 180.0);
            (sim.held_auto, sim.original_brain, sim.god) = (rule, true, true);
            sim.npcs[0].mind.as_mut().unwrap().skill = 0.4;
            let mut times = Vec::new();
            let mut thrown = None;
            for _ in 0..(2.5 / crate::sim::TICK) as usize {
                if thrown.is_none() && times.first().is_some_and(|&first| sim.time >= first + 1.0) {
                    let aim = &mut sim.npcs[0].mind.as_mut().unwrap().aim;
                    (aim.angle, aim.from, aim.since) = (across / 850.0, across / 850.0, 0.0);
                    thrown = Some(sim.time);
                }
                if sim.tick(&[crate::sim::Input::default()], crate::sim::TICK).iter().any(|e| matches!(e, crate::sim::Event::Log(l) if l.contains("fires at player 0"))) {
                    times.push(sim.time);
                }
            }
            let at = thrown.expect("he fired");
            times.windows(2).filter(|w| w[1] >= at).map(|w| w[1] - w[0]).fold(0.0, f32::max)
        };
        let beat = 0.1 + crate::sim::TICK + 1e-3;
        assert!(wait_after(true, 150.0) <= beat, "held on: {}", wait_after(true, 150.0));
        assert!(wait_after(false, 150.0) > beat, "the rule off stops to aim: {}", wait_after(false, 150.0));
        assert!(wait_after(true, 250.0) > beat, "past the limit he lets go: {}", wait_after(true, 250.0));
    }

    // Single shots: the trigger is up between them, and the next pull waits 0.35 - 0.0025 x skill seconds
    #[test]
    fn a_single_shot_gun_waits_by_the_skill_between_pulls() {
        for (skill, wait) in [(0.0, 0.35), (1.0, 0.1)] {
            let times = rounds_at(150.0, true, true, Some(crate::weapon::Mode::Single), skill, 6.0);
            assert!(times.len() >= 3, "skill {skill}: {times:?}");
            assert!(gaps_of(&times).iter().all(|&g| g >= wait - 1e-3), "skill {skill}: {times:?}");
        }
    }

    #[test]
    fn a_burst_gun_fires_three_rounds_and_lets_go() {
        let times = rounds_at(150.0, true, true, Some(crate::weapon::Mode::Burst), 0.4, 6.0);
        assert!(times.len() >= 7, "{times:?}");
        for (i, g) in gaps_of(&times).into_iter().enumerate() {
            if i % 3 == 2 {
                assert!(g >= 0.25 - 1e-3, "after a burst: {times:?}");
            } else {
                assert!(g <= 0.1 + crate::sim::TICK + 1e-3, "within a burst: {times:?}");
            }
        }
    }

    // A terrorist's burst leaves in one tick, and his next pull waits 3 x 60 / rate from it (0.1 s a round with no gun
    // file) and 0.35 - 0.0025 x skill seconds; with modern handling he keeps the spaced burst
    #[test]
    fn a_terrorists_burst_leaves_in_one_tick_with_the_original_handling_only() {
        let times = |modern: bool| {
            let mut sim = standoff([0.0, 0.0, -200.0], 180.0);
            (sim.held_auto, sim.original_brain, sim.god, sim.trigger_rules, sim.modern_handling) = (true, true, true, true, modern);
            let m = sim.npcs[0].mind.as_mut().unwrap();
            (m.fire, m.skill) = (Some(crate::weapon::Mode::Burst), 0.4);
            let mut times = Vec::new();
            for _ in 0..(6.0 / crate::sim::TICK) as usize {
                let ev = sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
                times.extend(ev.iter().filter(|e| matches!(e, crate::sim::Event::Log(l) if l.contains("fires at player 0"))).map(|_| sim.time));
            }
            times
        };
        let ours = times(false);
        assert!(ours.len() >= 6, "{ours:?}");
        assert!(ours.chunks(3).all(|c| c.len() == 3 && c.iter().all(|&t| t == c[0])), "{ours:?}");
        assert!(ours.chunks(3).map(|c| c[0]).collect::<Vec<_>>().windows(2).all(|w| w[1] - w[0] >= 0.55 - 1e-3), "{ours:?}");
        assert!(gaps_of(&times(true)).iter().all(|&g| g > 1e-3), "modern handling");
    }

    /// The terrorist of `standoff` facing the player and holding fire, the spread's rule as given
    fn gazer(rule: bool) -> crate::sim::Sim {
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        (sim.spread_by_gait, sim.god) = (rule, true);
        sim.npcs[0].mind.as_mut().unwrap().fire = Some(crate::weapon::Mode::Safety);
        sim
    }

    fn spread_of(sim: &crate::sim::Sim) -> Aim {
        sim.npcs[0].mind.as_ref().unwrap().aim
    }

    fn stand_for(sim: &mut crate::sim::Sim, seconds: f32) {
        for _ in 0..(seconds / crate::sim::TICK).ceil() as usize {
            sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        }
    }

    #[test]
    fn a_walking_terrorists_spread_goes_by_his_walk() {
        for rule in [true, false] {
            let mut sim = with_plan(POST, vec![Step::Move([300.0, 0.0, 300.0])], Roe::Advance, &[]);
            sim.spread_by_gait = rule;
            away(&mut sim, 0.8);
            let want = match sim.npcs[0].gait {
                Gait::Creep => Pace::Shuffle,
                Gait::Walk => Pace::Walk,
                Gait::Run => Pace::Run,
            };
            assert!(sim.npcs[0].walking);
            assert_eq!(spread_of(&sim).pace, if rule { want } else { Pace::Stopped }, "rule {rule}");
        }
    }

    #[test]
    fn a_new_target_does_not_start_a_terrorists_spread_afresh() {
        for rule in [true, false] {
            let mut sim = gazer(rule);
            sim.add_player([60.0, 0.0, -350.0]);
            stand_for(&mut sim, 2.0);
            let first = sim.npcs[0].mind.as_ref().unwrap().target.expect("he sees one");
            sim.players[first].active = false;
            stand_for(&mut sim, 0.05);
            assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target, Some(1 - first));
            assert_eq!(spread_of(&sim).since > 0.3, rule, "rule {rule}: {:?}", spread_of(&sim));
        }
    }

    #[test]
    fn a_reload_starts_a_terrorists_spread_afresh() {
        for rule in [true, false] {
            let mut sim = gazer(rule);
            stand_for(&mut sim, 2.0);
            sim.npcs[0].mind.as_mut().unwrap().reload_until = Some(sim.time + 5.0);
            stand_for(&mut sim, 0.5);
            assert_eq!(spread_of(&sim).since == 0.0, rule, "rule {rule}: {:?}", spread_of(&sim));
        }
    }

    // His skill and his wounds are read as the spread starts afresh, not between
    #[test]
    fn a_wound_widens_a_terrorists_spread_only_when_it_starts_afresh() {
        for rule in [true, false] {
            let mut sim = gazer(rule);
            stand_for(&mut sim, 2.0);
            let whole = spread_of(&sim).to;
            sim.npcs[0].health.hp -= 1.0;
            stand_for(&mut sim, 0.1);
            assert_eq!(spread_of(&sim).to == whole, rule, "rule {rule}: {whole} {}", spread_of(&sim).to);
        }
    }

    // Stunned, the spread stands wide open; the stun over, it closes from there
    #[test]
    fn a_stun_holds_the_spread_open_and_it_closes_from_there_after() {
        for rule in [true, false] {
            let mut sim = gazer(rule);
            sim.stun_reaction = true;
            stand_for(&mut sim, 2.0);
            sim.stun_terrorist(0, 1, original_ai::StunSource::Blast, 1.0, &mut Vec::new());
            // A blast's stun is short: looked at while it is on
            stand_for(&mut sim, 0.1);
            let a = spread_of(&sim);
            assert_eq!(a.angle > 0.2 && a.since == 0.0, rule, "rule {rule}: {a:?}");
            for _ in 0..3600 {
                if sim.npcs[0].mind.as_ref().unwrap().stun_level == 0 {
                    break;
                }
                stand_for(&mut sim, crate::sim::TICK);
            }
            stand_for(&mut sim, crate::sim::TICK);
            let a = spread_of(&sim);
            assert_eq!(a.angle > 0.15, rule, "rule {rule}, after: {a:?}");
        }
    }

    // The player's man: each way of moving takes its own factor, and is no louder for it; the modern handling and an elite
    // team's man stay as they were
    #[test]
    fn a_plain_walk_takes_the_walking_factor() {
        let pace = |rule: bool, input: crate::sim::Input, set: fn(&mut crate::sim::Sim)| {
            let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
            (sim.spread_by_gait, sim.god) = (rule, true);
            set(&mut sim);
            sim.tick(&[input], crate::sim::TICK);
            (sim.players[0].aim.pace, sim.step_pace(0))
        };
        use crate::sim::Input;
        let forward = Input { forward: true, ..Default::default() };
        let back = Input { back: true, ..Default::default() };
        let left = Input { left: true, ..Default::default() };
        let run = |i: Input| Input { run: true, ..i };
        // (the keys, the factor, what the steps are heard as)
        for (keys, factor, heard) in [
            (forward, Pace::Walk, Pace::Shuffle),
            (back, Pace::Walk, Pace::Shuffle),
            (Input { left: true, ..forward }, Pace::Walk, Pace::Shuffle),
            (Input { left: true, ..back }, Pace::Walk, Pace::Shuffle),
            (left, Pace::Shuffle, Pace::Shuffle),
            (run(forward), Pace::Run, Pace::Run),
            (run(Input { left: true, ..forward }), Pace::Run, Pace::Run),
            (run(back), Pace::WalkFast, Pace::Shuffle),
            (run(Input { left: true, ..back }), Pace::WalkFast, Pace::Shuffle),
            (run(left), Pace::WalkFast, Pace::Shuffle),
            (Input { crouch: true, ..run(back) }, Pace::Walk, Pace::Shuffle),
        ] {
            assert_eq!(pace(true, keys, |_| {}), (factor, heard), "{keys:?}");
        }
        for walk in [forward, back, run(back), run(left)] {
            assert_eq!(pace(false, walk, |_| {}).0, Pace::Shuffle);
            assert_eq!(pace(true, walk, |s| s.modern_handling = true).0, Pace::Shuffle);
            assert_eq!(pace(true, walk, |s| s.players[0].elite_played = true).0, Pace::Shuffle);
        }
    }

    /// The player's man of `standoff` standing with a settled spread, the spread's rule as given
    fn settled_man(rule: bool) -> crate::sim::Sim {
        let mut sim = gazer(rule);
        stand_for(&mut sim, 2.0);
        sim
    }

    fn man_for(sim: &mut crate::sim::Sim, input: crate::sim::Input, ticks: usize) -> Aim {
        for _ in 0..ticks {
            sim.tick(&[input], crate::sim::TICK);
        }
        sim.players[0].aim
    }

    // From one way of moving to another of the same factor, the spread starts afresh all the same
    #[test]
    fn a_change_of_way_starts_the_mans_spread_afresh() {
        for rule in [true, false] {
            let mut sim = settled_man(rule);
            let left = crate::sim::Input { left: true, ..Default::default() };
            man_for(&mut sim, left, 60);
            let a = man_for(&mut sim, crate::sim::Input { left: false, right: true, ..left }, 1);
            assert_eq!(a.since == 0.0, rule, "rule {rule}: {a:?}");
        }
    }

    // A reload starts it afresh by this rule, `aim_reopens` or not
    #[test]
    fn a_reload_starts_the_mans_spread_afresh() {
        for rule in [true, false] {
            let mut sim = settled_man(rule);
            sim.aim_reopens = false;
            sim.players[0].reload_until = Some(sim.time + 1.0);
            let a = man_for(&mut sim, Default::default(), 30);
            assert_eq!(a.since == 0.0, rule, "rule {rule}: {a:?}");
        }
    }

    // A wounded man of an elite team, taken over: his spread goes on as a wounded man's
    #[test]
    fn a_wounded_elite_man_taken_over_keeps_the_wounds_penalty() {
        let mut sim = settled_man(true);
        let whole = sim.players[0].aim.to;
        sim.players[0].elite_played = true;
        sim.players[0].hp -= 1.0;
        man_for(&mut sim, Default::default(), 6);
        sim.players[0].elite_played = false;
        let a = man_for(&mut sim, Default::default(), 6);
        assert!(a.to > whole, "{whole} {}", a.to);
    }

    // The player's man holds a full auto at the rate of his gun, not at the ticks'
    #[test]
    fn the_mans_held_gun_fires_at_the_rate_of_its_file() {
        let rounds = |rule: bool| {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            (sim.held_auto, sim.god) = (rule, true);
            sim.arm(0, &[(std::rc::Rc::new(crate::weapon::parse(RIFLE).unwrap()), 4)]);
            sim.players[0].ammo = 100;
            sim.npcs[0].mind.as_mut().unwrap().fire = Some(crate::weapon::Mode::Safety);
            stand_for(&mut sim, 1.0);
            let pull = crate::sim::Input { fire: true, ..Default::default() };
            (0..180).filter(|_| sim.tick(&[pull], crate::sim::TICK).iter().any(|e| matches!(e, crate::sim::Event::Shot { player: 0, .. }))).count()
        };
        // 3 s: the first and 800 a minute from there
        assert_eq!(rounds(true), 40);
        assert_eq!(rounds(false), 36);
    }

    // Stunned, his spread stands wide open, whatever stunned him; the stun over, it closes from there
    #[test]
    fn a_stun_holds_the_mans_spread_open_and_it_closes_from_there_after() {
        for rule in [true, false] {
            let mut sim = settled_man(rule);
            sim.players[0].stunned_until = sim.time + 0.5;
            let a = man_for(&mut sim, Default::default(), 20);
            assert_eq!(a.angle > 0.2 && a.since == 0.0, rule, "rule {rule}: {a:?}");
            let a = man_for(&mut sim, Default::default(), 12);
            assert_eq!(a.angle > 0.1, rule, "rule {rule}, after: {a:?}");
            let a = man_for(&mut sim, Default::default(), 60);
            assert!(a.angle < 0.02, "rule {rule}, closed: {a:?}");
        }
    }

    #[test]
    fn a_lean_starts_the_mans_spread_afresh_and_opens_it_more() {
        for rule in [true, false] {
            let mut sim = settled_man(rule);
            let a = man_for(&mut sim, crate::sim::Input { peek_left: true, ..Default::default() }, 1);
            assert_eq!(a.angle >= 0.02, rule, "rule {rule}: {a:?}");
        }
    }

    #[test]
    fn a_wound_widens_the_mans_spread_only_when_it_starts_afresh() {
        for rule in [true, false] {
            let mut sim = settled_man(rule);
            let whole = sim.players[0].aim.to;
            sim.players[0].hp -= 1.0;
            let a = man_for(&mut sim, Default::default(), 6);
            assert_eq!(a.to == whole, rule, "rule {rule}: {whole} {}", a.to);
            let a = man_for(&mut sim, crate::sim::Input { crouch: true, ..Default::default() }, 1);
            assert!(a.to > whole, "rule {rule}: {whole} {}", a.to);
        }
    }


    /// Ticks for `seconds` with the player out of the game, flying free, and the log
    fn away(sim: &mut crate::sim::Sim, seconds: f32) -> Vec<String> {
        let free = crate::sim::Input { observer: Some([0.0, 0.0, -350.0]), ..Default::default() };
        let mut log = Vec::new();
        for _ in 0..(seconds / crate::sim::TICK) as usize {
            log.extend(sim.tick(&[free], crate::sim::TICK).into_iter().filter_map(|e| match e {
                crate::sim::Event::Log(l) => Some(l),
                _ => None,
            }));
        }
        log
    }

    /// A hostage named Hostage1 across the room, and a terrorist that hunts them, firing on them
    /// if `engage`. None without the characters' models.
    fn hunt(engage: bool) -> Option<crate::sim::Sim> {
        hunt_route(vec![Step::EngageHostages(engage), Step::Hunt("Hostage1".into()), Step::Move([-300.0, 0.0, 300.0])])
    }

    /// As `hunt`, with the terrorist following this route
    /// `standoff` with a made-up body for everyone, which needs no game files, and a gun of the file's kind at 800 rounds a
    /// minute in the terrorist's hands
    fn puppets(at: V3) -> crate::sim::Sim {
        let mut chars = crate::sim::characters::limb_tests::solid_puppet();
        chars.weapons.push(("test.wpn".to_string(), crate::weapon::parse(RIFLE).unwrap()));
        (chars.arm_sets, chars.weapon_arms) = (Vec::new(), vec![0]);
        let mut sim = standoff(at, 180.0);
        sim.npcs[0].weapon = Some(0);
        sim.npcs[0].pos = [at[0], at[1] + 100.0, at[2]];
        sim.characters = Some(chars);
        sim
    }

    // A terrorist's bullet wounds another terrorist in its way, and never the man who fired it.
    // Without the rule it flies through the other one
    #[test]
    fn a_terrorists_bullet_hits_another_terrorist_and_never_the_man_who_fired_it() {
        let hit = |rule: bool| {
            let mut sim = puppets([0.0, 0.0, 300.0]);
            sim.terrorist_crossfire = rule;
            let other = crate::sim::characters::Npc { pos: [0.0, sim.npcs[0].pos[1], 0.0], ..sim.npcs[0].clone() };
            sim.npcs.push(other);
            let mut ev = Vec::new();
            for _ in 0..10 {
                // From inside his own body, along the line to the other
                sim.bullet([0.0, 130.0, 300.0], [0.0, 0.0, -1.0], crate::sim::Shooter::Character(0), &mut ev);
            }
            let hurt = |k: usize| sim.npcs[k].health.is_dead() || sim.npcs[k].health.hp < crate::combat::Health::new().hp;
            (hurt(0), hurt(1))
        };
        assert_eq!(hit(true), (false, true), "the other is hurt, the man who fired is not");
        assert_eq!(hit(false), (false, false));
    }

    fn hunt_route(route: Vec<Step>) -> Option<crate::sim::Sim> {
        let Some(mut chars) = crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else {
            assert!(std::env::var_os("RR_REQUIRE_SCENES").is_none_or(|v| v != "1"), "RR_REQUIRE_SCENES=1 and the character files are not there");
            return None;
        };
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        let hostage = crate::sim::characters::Npc { pos: [300.0, 0.0, -300.0], stance: Some(Stance::Stand), name: "Hostage1".into(), ..Default::default() };
        let feet_to_origin = -chars.body(&hostage).0.bounds().0[1];
        sim.npcs.push(crate::sim::characters::Npc { pos: [300.0, feet_to_origin, -300.0], ..hostage });
        sim.npcs[0].weapon = chars.add_weapon("tw_ak47.wpn");
        sim.characters = Some(chars);
        let mind = sim.npcs[0].mind.take().unwrap().with_orders(0, Rc::new(Orders { plan: Plan { route, ..Plan::default() }, ..Orders::default() }));
        sim.npcs[0].mind = Some(mind);
        Some(sim)
    }

    #[test]
    fn a_terrorist_hunts_down_a_hostage_and_goes_on_once_they_are_dead() {
        let Some(mut sim) = hunt(true) else { return };
        let fired = away(&mut sim, 10.0).iter().any(|l| l.contains("fires at character 1"));
        assert!(fired && sim.npcs[1].health.is_dead(), "hostage hp {}", sim.npcs[1].health.hp);
        // Then on to its next step, which it walks
        let (n, m) = (&sim.npcs[0], sim.npcs[0].mind.as_ref().unwrap());
        assert!(m.step >= 2 && crate::sim::dist3([n.pos[0], 0.0, n.pos[2]], [-300.0, 0.0, 300.0]) <= 31.0, "step {} at {:?}", m.step, n.pos);
    }

    #[test]
    fn a_terrorist_never_fires_on_one_that_has_given_up() {
        let Some(mut sim) = hunt(true) else { return };
        let mut gave_up = Mind::new(Alertness::Bored, 0.4, 0.3, 0.0, MP5K, 30, 3);
        gave_up.spent = Some(Spent::Surrendered);
        sim.npcs[1].mind = Some(gave_up);
        let fired = away(&mut sim, 5.0).iter().any(|l| l.contains("fires at character 1"));
        assert!(!fired && !sim.npcs[1].health.is_dead());
    }

    /// As `enemy_hunt` with no step naming the hostage, the original's rules for hostages and giving up on (`Sim::hostage_surrender`)
    pub(super) fn prisoner(route: Vec<Step>, threat: bool) -> Option<crate::sim::Sim> {
        let mut sim = enemy_hunt(route, threat)?;
        (sim.hostage_surrender, sim.original_brain) = (true, true);
        sim.npcs[0].yaw = 165.0;
        sim.players[0].player.pos = [0.0, 0.0, 480.0];
        Some(sim)
    }

    // A hostage who counts as an enemy is a sighting like an operative: the team's flag on, he is fired on with no step
    // that names him, the operatives in the game or not
    #[test]
    fn an_enemy_hostage_is_engaged_on_sight_with_no_step_naming_him() {
        for observer in [true, false] {
            let Some(mut sim) = prisoner(vec![Step::EngageHostages(true), Step::Guard(10000.0)], true) else { return };
            // Far round in a corner behind him
            sim.players[0].player.pos = [-400.0, 0.0, 490.0];
            assert!(fired_on_hostage(&mut sim, 10.0, observer) && sim.npcs[1].health.is_dead(), "observer {observer}");
        }
        // With the rule off the flag alone does nothing
        let Some(mut sim) = prisoner(vec![Step::EngageHostages(true), Step::Guard(10000.0)], true) else { return };
        sim.hostage_surrender = false;
        assert!(!fired_on_hostage(&mut sim, 6.0, true) && !sim.npcs[1].health.is_dead());
        // And one whose file says he is no threat never counts
        let Some(mut sim) = prisoner(vec![Step::EngageHostages(true), Step::Guard(10000.0)], false) else { return };
        assert!(!fired_on_hostage(&mut sim, 6.0, true) && !sim.npcs[1].health.is_dead());
    }

    // The original's plain bug fixed: a hostage who has panicked long enough is engaged with the team's flag off too
    #[test]
    fn a_hostage_long_in_panic_is_engaged_with_the_teams_flag_off() {
        for observer in [true, false] {
            let Some(mut sim) = prisoner(vec![Step::Guard(10000.0)], true) else { return };
            sim.npcs[1].fair_game = true;
            assert!(fired_on_hostage(&mut sim, 10.0, observer) && sim.npcs[1].health.is_dead(), "observer {observer}");
        }
        let Some(mut sim) = prisoner(vec![Step::Guard(10000.0)], true) else { return };
        assert!(!fired_on_hostage(&mut sim, 6.0, true) && !sim.npcs[1].health.is_dead());
    }

    // A full sighting of an enemy hostage makes the whole team alert and gives him a slot, as an operative has
    #[test]
    fn an_enemy_hostage_in_sight_alerts_the_team_and_takes_a_threat_slot() {
        let Some(mut sim) = prisoner(vec![Step::EngageHostages(true), Step::Guard(10000.0)], true) else { return };
        with_teammate(&mut sim, vec![Step::Guard(10000.0)]);
        sim.god = true;
        away(&mut sim, 0.5);
        let (m, mate) = (sim.npcs[0].mind.as_ref().unwrap(), sim.npcs[2].mind.as_ref().unwrap());
        assert_eq!((m.awareness, mate.awareness), (2, 2));
        assert!(m.known.iter().any(|k| k.who == Some(HOSTAGE_WHO + 1) && k.sign == Sign::Seen), "{:?}", m.known);
    }

    // With a grenade left and no round he never gives up, and his plan's throw is still done
    #[test]
    fn an_empty_man_with_a_grenade_left_still_throws_it_at_his_post() {
        for (lob, from) in [(false, None), (false, Some(POST)), (true, Some(POST))] {
            let mut sim = with_plan(POST, vec![Step::Throw { grenade: Grenade::FragGrenade, target: TARGET, from }], Roe::Advance, &[]);
            (sim.hostage_surrender, sim.original_brain, sim.original_terrorists, sim.grenade_location) = (true, true, true, lob);
            sim.god = true;
            let m = sim.npcs[0].mind.as_mut().unwrap();
            (m.ammo, m.magazines, m.awareness) = (0, 0, 2);
            away(&mut sim, 8.0);
            assert_eq!((sim.tally.grenades, sim.npcs[0].surrendered()), (1, false), "lob {lob}, from {from:?}");
        }
    }

    #[test]
    fn a_hostage_who_has_given_up_is_not_engaged() {
        let Some(mut sim) = prisoner(vec![Step::EngageHostages(true), Step::Guard(10000.0)], true) else { return };
        sim.players[0].player.pos = [-400.0, 0.0, 490.0];
        let mut gave_up = Mind::new(Alertness::Bored, 0.4, 0.3, 0.0, MP5K, 30, 3);
        gave_up.spent = Some(Spent::Surrendered);
        sim.npcs[1].mind = Some(gave_up);
        assert!(!fired_on_hostage(&mut sim, 6.0, true) && !sim.npcs[1].health.is_dead());
    }

    #[test]
    fn a_hostage_behind_smoke_is_not_seen() {
        let Some(mut sim) = prisoner(vec![Step::EngageHostages(true), Step::Guard(10000.0)], true) else { return };
        sim.players[0].player.pos = [-400.0, 0.0, 490.0];
        sim.smoke_cloud = true;
        grenade_at(&mut sim, [150.0, 100.0, 0.0], crate::equipment::GrenadeDef::smoke());
        sim.npcs[0].inactive = true;
        away(&mut sim, 3.0);
        sim.npcs[0].inactive = false;
        assert!(!sim.smoke.is_empty());
        assert!(!fired_on_hostage(&mut sim, 4.0, true) && !sim.npcs[1].health.is_dead());
    }

    // A team woken later stands before one woken earlier, whatever their places in the mission
    #[test]
    fn of_two_woken_hostages_the_later_woken_takes_the_first_slot() {
        let Some(mut sim) = prisoner(vec![Step::EngageHostages(true), Step::Guard(10000.0)], true) else { return };
        sim.players[0].player.pos = [-400.0, 0.0, 490.0];
        let mut second = sim.npcs[1].clone();
        second.pos[0] = 200.0;
        second.name = "Hostage2".into();
        sim.npcs.push(second);
        (sim.npcs[1].woken, sim.npcs[1].woken_at) = (true, 5.0);
        (sim.npcs[2].woken, sim.npcs[2].woken_at) = (true, 2.0);
        (sim.original_hearing, sim.heard_reaction, sim.lost_target, sim.shared_targets, sim.god) = (true, true, true, true, true);
        sim.npcs[0].mind.as_ref().unwrap().orders.engage_hostages.set(true);
        away(&mut sim, 0.5);
        let known = &sim.npcs[0].mind.as_ref().unwrap().known;
        assert_eq!(known.iter().map(|k| k.who).collect::<Vec<_>>(), [Some(HOSTAGE_WHO + 1), Some(HOSTAGE_WHO + 2)]);
    }

    #[test]
    fn a_hostage_gone_to_see_is_followed_to_where_he_now_is() {
        let Some(mut sim) = prisoner(vec![Step::Guard(10000.0)], true) else { return };
        let old = [1.0, 2.0, 3.0];
        (sim.npcs[1].pos, sim.npcs[1].floor) = ([100.0, 40.0, 50.0], 3.0);
        assert_eq!(sim.investigate_goal(Some(HOSTAGE_WHO + 1), old), [100.0, 3.0, 50.0]);
        sim.players[0].player.pos = [7.0, 0.0, 8.0];
        assert_eq!(sim.investigate_goal(Some(0), old), [7.0, 0.0, 8.0]);
        assert_eq!(sim.investigate_goal(None, old), old);
    }

    /// The terrorist of `standoff` facing the player, nothing left to fire, under the original's rules with
    /// `Sim::hostage_surrender`
    fn spent_man(tweak: impl FnOnce(&mut Mind)) -> crate::sim::Sim {
        let mut sim = standoff([0.0, 0.0, 0.0], 180.0);
        sim.original_brain = true;
        sim.original_terrorists = true;
        sim.hostage_surrender = true;
        sim.god = true;
        let m = sim.npcs[0].mind.as_mut().unwrap();
        (m.ammo, m.magazines) = (0, 0);
        tweak(m);
        sim
    }

    fn surrenders(mut sim: crate::sim::Sim) -> bool {
        for _ in 0..(3.0 / crate::sim::TICK) as usize {
            sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        }
        sim.npcs[0].surrendered()
    }

    // Nothing left to use and a threat in sight: he gives up. A grenade still carried stops it, and a shotgun's
    // rounds still in the gun do not
    #[test]
    fn a_man_with_nothing_left_to_use_gives_up_and_a_grenade_stops_it() {
        assert!(surrenders(spent_man(|_| {})));
        assert!(!surrenders(spent_man(|m| m.frags = 1)));
        assert!(!surrenders(spent_man(|m| m.flashes = 1)));
        assert!(surrenders(spent_man(|m| (m.shotgun, m.ammo) = (true, 3))), "a shotgun with no round outside the load");
        assert!(!surrenders(spent_man(|m| (m.shotgun, m.ammo, m.magazines) = (true, 0, 1))), "a shotgun with a load left");
        assert!(!spent_man(|m| m.ammo = 3).npcs[0].mind.as_ref().unwrap().used_up(), "a magazine gun with rounds in it");
        assert!(!spent_man(|m| { *m = std::mem::replace(m, Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3)).with_sidearm(0, MP5K, 15, 2); (m.ammo, m.magazines) = (0, 0) }).npcs[0].mind.as_ref().unwrap().used_up(), "a sidearm with magazines");
    }

    #[test]
    fn pellets_spread_round_the_shot_a_quarter_each() {
        let dir = [0.0, 0.0, 1.0];
        assert_eq!(pellet(dir, 0, 2.16, [0.0, 0.0]), dir);
        let ways: Vec<V3> = (0..4).map(|k| pellet(dir, k, 2.16, [1.0, 1.0])).collect();
        // Across is +x for a shot along +z, up is +y: one pellet in each quarter round it
        let quarters: Vec<(bool, bool)> = ways.iter().map(|w| (w[0] > 0.0, w[1] > 0.0)).collect();
        assert_eq!(quarters, [(true, true), (false, true), (false, false), (true, false)]);
        for w in &ways {
            assert!(((w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt() - 1.0).abs() < 1e-5);
            // No further off than the corner of the spread
            let off = w[2].acos().to_degrees();
            assert!(off <= (2.16f32 * 2f32.sqrt() / 100.0).atan().to_degrees() + 1e-3, "{off}");
        }
        // Straight down, it still spreads
        let down = pellet([0.0, -1.0, 0.0], 1, 3.0, [0.5, 0.5]);
        assert!(down[1] < -0.99 && down[0] != 0.0 && down[2] != 0.0, "{down:?}");
    }

    #[test]
    fn a_terrorist_with_a_shotgun_fires_its_pellets() {
        let Some(mut chars) = crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        sim.npcs[0].weapon = chars.add_weapon("pw_shotgun.wpn");
        sim.characters = Some(chars);
        let still = crate::sim::Input { run: true, ..Default::default() };
        let mut volleys = Vec::new();
        for _ in 0..(3.0 / crate::sim::TICK) as usize {
            let ev = sim.tick(&[still], crate::sim::TICK);
            if ev.iter().any(|e| matches!(e, crate::sim::Event::Log(l) if l.contains("fires at"))) {
                volleys.push(ev.iter().filter(|e| matches!(e, crate::sim::Event::CharacterShot { .. })).count());
            }
        }
        assert!(!volleys.is_empty() && volleys.iter().all(|&n| n == 4), "{volleys:?}");
    }

    #[test]
    fn a_hit_on_a_character_says_who_where_and_from_where_for_its_blood() {
        let Some(mut sim) = hunt(true) else { return };
        let free = crate::sim::Input { observer: Some([0.0, 0.0, -350.0]), ..Default::default() };
        let mut hits = Vec::new();
        for _ in 0..(10.0 / crate::sim::TICK) as usize {
            let shooter = sim.npcs[0].pos;
            let ev = sim.tick(&[free], crate::sim::TICK);
            for (k, e) in ev.iter().enumerate() {
                if let crate::sim::Event::BodyHit { npc, zone, from } = *e {
                    // Just before the shot's own event
                    assert!(matches!(ev.get(k + 1), Some(crate::sim::Event::CharacterShot { npc: 0, .. })), "{:?}", ev.get(k + 1));
                    hits.push((npc, zone, from, shooter));
                }
            }
        }
        assert!(!hits.is_empty() && sim.npcs[1].health.is_dead());
        for (npc, zone, from, shooter) in hits {
            assert_eq!(npc, 1);
            assert!((1..=18).contains(&zone), "zone {zone}");
            // Fired from the terrorist
            assert!((from[0] - shooter[0]).hypot(from[2] - shooter[2]) < 60.0, "from {from:?}, the terrorist at {shooter:?}");
        }
    }

    #[test]
    fn a_kneeling_hostage_flinches_and_falls_from_kneeling() {
        let Some(mut sim) = hunt(true) else { return };
        sim.npcs[1].stance = Some(Stance::Kneel);
        let log = away(&mut sim, 10.0);
        let hits: Vec<&String> = log.iter().filter(|l| l.contains("hit character 1")).collect();
        assert!(!hits.is_empty() && sim.npcs[1].health.is_dead(), "{log:?}");
        // Resting in its stance, as a hostage always is, it falls out of it
        let crate::combat::NpcState::Dead { motion, .. } = sim.npcs[1].health.state else { unreachable!() };
        assert!(motion.starts_with("rhd_cr"), "{motion}");
    }

    #[test]
    fn a_terrorist_not_to_fire_on_hostages_goes_to_one_and_waits() {
        let Some(mut sim) = hunt(false) else { return };
        let log = away(&mut sim, 6.0);
        assert!(!log.iter().any(|l| l.contains("fires")) && !sim.npcs[1].health.is_dead(), "{log:?}");
        let (n, h) = (&sim.npcs[0], &sim.npcs[1]);
        assert!(crate::sim::dist3([n.pos[0], 0.0, n.pos[2]], [h.pos[0], 0.0, h.pos[2]]) < 100.0, "{:?}", n.pos);
    }

    #[test]
    fn a_patrol_walks_its_loop_round_and_round_and_a_guard_stays_put() {
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        let route = vec![Step::Loop, Step::Move([200.0, 0.0, 300.0]), Step::Move([-200.0, 0.0, 300.0]), Step::EndLoop];
        let plan = Plan { roe: Roe::Investigate, route, ..Plan::default() };
        let mind = sim.npcs[0].mind.take().unwrap().with_orders(0, Rc::new(Orders { plan, ..Orders::default() }));
        sim.npcs[0].mind = Some(mind);
        // Out one way, back the other, and out again
        let (mut east, mut west, mut turns) = (0.0f32, 0.0f32, 0);
        let mut last = sim.npcs[0].pos[0];
        let mut heading = 0.0f32;
        for _ in 0..(6.0 / crate::sim::TICK) as usize {
            wait(&mut sim, crate::sim::TICK);
            let x = sim.npcs[0].pos[0];
            let now = (x - last).signum();
            if now != 0.0 && heading != 0.0 && now != heading {
                turns += 1;
            }
            heading = if now != 0.0 { now } else { heading };
            (east, west, last) = (east.max(x), west.min(x), x);
        }
        assert!(east > 160.0 && west < -160.0 && turns >= 3, "{east} {west} {turns}");
        assert!(sim.npcs[0].walking && !sim.npcs[0].aiming);
        // A guard goes to its spot, and stays
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        let plan = Plan { route: vec![Step::Move([200.0, 0.0, 300.0]), Step::Guard(10000.0), Step::Move([-200.0, 0.0, 300.0])], ..Plan::default() };
        let mind = sim.npcs[0].mind.take().unwrap().with_orders(0, Rc::new(Orders { plan, ..Orders::default() }));
        sim.npcs[0].mind = Some(mind);
        wait(&mut sim, 3.0);
        assert!((sim.npcs[0].pos[0] - 200.0).abs() <= 31.0 && !sim.npcs[0].walking, "{:?}", sim.npcs[0].pos);
    }

    /// How a terrorist on a plan with a track walks it for these seconds: the x it is at after each
    /// whole tick, from which the legs it goes (to the east or the west) are counted
    fn walk_of_track(tracks: bool, seconds: f32) -> Vec<f32> {
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        sim.track_loops = tracks;
        let (east, west) = ([200.0, 0.0, 300.0], [-200.0, 0.0, 300.0]);
        // What `PlanTrack`, the two moves and `EndTrack` make of each (see `mission::plan`)
        let plan = Plan {
            roe: Roe::Investigate,
            route: vec![Step::Move(east), Step::Move(west)],
            track_route: Some(vec![Step::Move(east), Step::Move(west), Step::Move(west), Step::Loop, Step::Move(east), Step::Move(west), Step::EndLoop]),
            ..Plan::default()
        };
        let mind = sim.npcs[0].mind.take().unwrap().with_orders(0, Rc::new(Orders { plan, ..Orders::default() }));
        sim.npcs[0].mind = Some(mind);
        let mut xs = Vec::new();
        for _ in 0..(seconds / crate::sim::TICK) as usize {
            wait(&mut sim, crate::sim::TICK);
            xs.push(sim.npcs[0].pos[0]);
        }
        xs
    }

    /// The legs a walk of x's makes: how many times it turns between east and west
    fn turns_of(xs: &[f32]) -> usize {
        let mut heading = 0.0f32;
        let mut turns = 0;
        for w in xs.windows(2) {
            let now = (w[1] - w[0]).signum();
            if w[1] != w[0] {
                if heading != 0.0 && now != heading {
                    turns += 1;
                }
                heading = now;
            }
        }
        turns
    }

    #[test]
    fn a_terrorist_on_a_track_walks_it_there_and_back_and_there_again() {
        // With the rule: east, west, east, west, on and on
        let xs = walk_of_track(true, 8.0);
        assert!(xs.iter().cloned().fold(f32::MIN, f32::max) > 160.0 && xs.iter().cloned().fold(f32::MAX, f32::min) < -160.0);
        assert!(turns_of(&xs) >= 3, "{} turns", turns_of(&xs));
        let last_second = &xs[xs.len() - (1.0 / crate::sim::TICK) as usize..];
        assert!(last_second.iter().cloned().fold(f32::MIN, f32::max) - last_second.iter().cloned().fold(f32::MAX, f32::min) > 30.0, "still walking at the end");
        // Without it (a recording from before it) its moves are taken once, and it stops at the last
        let old = walk_of_track(false, 8.0);
        assert_eq!(turns_of(&old), 1, "{} turns", turns_of(&old));
        assert!((old[old.len() - 1] - old[old.len() - 2]).abs() < 0.01 && old[old.len() - 1] < -160.0, "{:?}", old.last());
    }

    #[test]
    fn a_zone_patrol_goes_to_the_rooms_of_its_zones_and_a_threat_in_a_zone_sets_off_its_plan() {
        let zones = [(5, vec![10, 11]), (1, vec![7]), (9, vec![99])].into_iter().collect();
        let plan = Plan { route: vec![Step::AddZone(5), Step::AddZone(1), Step::PatrolZones], ..Plan::default() };
        let search = |priority, only, zone| Reaction {
            name: format!("search {zone}"), priority, only, when: vec![Condition::ThreatInZone(zone)],
            plan: Plan { roe: Roe::Investigate, speed: Speed::Blitz, route: vec![Step::ClearZones, Step::AddZone(zone), Step::PatrolZones], ..Plan::default() },
        };
        let orders = Orders { plan, reactions: vec![search(0, true, 9), search(0, false, 1)], zones, ..Orders::default() };
        let mut m = mind(Alertness::Bored).with_orders(0, Rc::new(orders));
        let rooms: std::collections::HashSet<u32> = (0..20).filter_map(|pick| match m.next_place(pick) {
            Some(Place::Room(r)) => Some(r),
            _ => None,
        }).collect();
        assert_eq!(rooms, [10, 11, 7].into_iter().collect());
        // A threat in zone 9 sets off its search, which rules out the other of its priority
        assert_eq!(m.react(TeamState::default(), |z| z == 9, false), Some(0));
        assert_eq!(m.next_place(3), Some(Place::Room(99)));
        assert_eq!(m.react(TeamState::default(), |z| z == 1, false), None);
    }

    #[test]
    fn a_way_across_a_level_goes_through_doorways_and_up_its_stairs() {
        let Ok(level) = crate::map::read(std::path::Path::new("data/map/rm05/rm05.map")) else { return };
        let vis = crate::visibility::Visibility::new(&level);
        // From the spawn in the cabin to the upper deck at the front
        let (a, b) = ([37813.4, 32817.0, 33285.3], [37607.0, 33170.0, 36478.0]);
        let (ra, rb) = (vis.player_rooms(&level, a, None), vis.player_rooms(&level, b, None));
        let way = vis.path(a, &ra, b, &rb, &[]).expect("a way there");
        assert!(way.len() > 3 && way.last() == Some(&b));
        assert!(way.iter().any(|p| p[1] > 33000.0), "{way:?}");
        // A closed door on the way, and there is none
        let blocked: Vec<bool> = (0..level.portals.portals.len()).map(|_| true).collect();
        assert!(vis.path(a, &ra, b, &rb, &blocked).is_none());
    }

    #[test]
    fn the_walking_grid_takes_a_way_round_the_ships_walls_to_the_deck() {
        // rm02: from the hostage guards' room in the ship's superstructure out to the deck,
        // where a straight line across the deck goes through the superstructure
        use crate::collision::{CollisionWorld, Params};
        let Ok(level) = crate::map::read(std::path::Path::new("data/map/rm02/rm02.map")) else { return };
        let world = CollisionWorld::from_map(&level, Params::default());
        let vis = crate::visibility::Visibility::new(&level);
        let rooms = |p: V3| vis.player_rooms(&level, [p[0], p[1] + 50.0, p[2]], None);
        let (from, to) = ([28906.0, 34567.0, 31008.0], [39295.4, 32767.0, 32056.6]);
        let grid = super::super::nav::Grid::new(&world, &level, &vis, &[(from, rooms(from))]);
        assert!(grid.len() > 1000 && grid.len() < 200_000, "{} places", grid.len());
        let way = grid.path(&world, from, &rooms(from), to, &rooms(to), &[]).expect("a way to the deck");
        // Every leg clear of the walls of the rooms it is in, but doors, which open
        let mut prev = from;
        for &(p, _) in &way {
            let (a, b) = ([prev[0], prev[1] + 80.0, prev[2]], [p[0], p[1] + 80.0, p[2]]);
            let d = super::super::dist3(a, b);
            if d > 1.0 {
                let dir = [0, 1, 2].map(|k| (b[k] - a[k]) / d);
                let legs_rooms: Vec<u32> = [prev, p].iter().flat_map(|&q| rooms(q)).collect();
                if let Some(h) = world.bullet_hit_in(a, dir, d - 1.0, &legs_rooms) {
                    let mat = h.material.and_then(|m| level.materials.materials.get(m)).map_or("?", |m| m.filename.as_str());
                    assert!(mat.to_ascii_lowercase().contains("door"), "{prev:?} -> {p:?} through {mat}");
                }
            }
            prev = p;
        }
    }

    #[test]
    fn a_terrorist_outside_does_not_see_into_a_closed_room_of_the_house() {
        // rm16: the grounds (room 1) hold the whole house, so a player in its room 205 is in
        // room 1 too, and the room's walls once went unseen from outside
        use crate::collision::{CollisionWorld, Params};
        let Ok(level) = crate::map::read(std::path::Path::new("data/map/rm16/rm16.map")) else { return };
        let level = Rc::new(level);
        let world = CollisionWorld::from_map(&level, Params::default());
        let floor = world.ground_at(30098.0, 34276.0, 32979.0).unwrap();
        let npc = crate::sim::characters::Npc {
            pos: [30098.0, floor, 34276.0], floor, yaw: 45.0, stance: Some(Stance::Stand),
            mind: Some(Mind::new(Alertness::Alert, 0.4, 0.3, 4000.0, MP5K, 30, 3)),
            ..Default::default()
        };
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = crate::sim::Sim::new(level, world, config, None, vec![npc]);
        sim.add_player([30828.8, 33167.0, 35006.4]);
        assert!(wait(&mut sim, 3.0).is_empty());
        assert!(sim.npcs[0].mind.as_ref().unwrap().target.is_none());
    }

    #[test]
    fn a_way_into_a_room_with_its_doors_shut_goes_through_a_door() {
        // rm16: room 205, whose doors are shut, from the grounds outside the house
        use crate::collision::{CollisionWorld, Params};
        let Ok(level) = crate::map::read(std::path::Path::new("data/map/rm16/rm16.map")) else { return };
        let world = CollisionWorld::from_map(&level, Params::default());
        let vis = crate::visibility::Visibility::new(&level);
        let rooms = |p: V3| vis.player_rooms(&level, [p[0], p[1] + 50.0, p[2]], None);
        let outside = [30098.0, world.ground_at(30098.0, 34276.0, 32979.0).unwrap(), 34276.0];
        let inside = [30828.8, 33167.0, 35006.4];
        let grid = super::super::nav::Grid::new(&world, &level, &vis, &[(outside, rooms(outside)), (inside, rooms(inside))]);
        let shut: Vec<bool> = level.portals.portals.iter().map(|p| p.name.contains("205")).collect();
        let started = std::time::Instant::now();
        let way = grid.path(&world, outside, &rooms(outside), inside, &rooms(inside), &shut).expect("a way in");
        assert!(started.elapsed().as_millis() < 100, "{:?} over {} places", started.elapsed(), grid.len());
        let doorways: Vec<&str> = way.iter().filter_map(|w| w.1).map(|p| level.portals.portals[p as usize].name.as_str()).collect();
        assert!(doorways.iter().any(|n| n.contains("205")), "{doorways:?}");
        // Nowhere near the grid, there is none
        assert!(grid.path(&world, outside, &rooms(outside), [outside[0] + 100_000.0, outside[1], outside[2]], &[], &shut).is_none());
    }

    /// A terrorist outside rm16's house that goes to see what it hears, facing away from room 205
    fn outside_205() -> Option<crate::sim::Sim> {
        use crate::collision::{CollisionWorld, Params};
        let level = Rc::new(crate::map::read(std::path::Path::new("data/map/rm16/rm16.map")).ok()?);
        let world = CollisionWorld::from_map(&level, Params::default());
        let floor = world.ground_at(30098.0, 34276.0, 32979.0).unwrap();
        let orders = Orders { plan: Plan { roe: Roe::Investigate, ..Plan::default() }, ..Orders::default() };
        let npc = crate::sim::characters::Npc {
            pos: [30098.0, floor, 34276.0], floor, yaw: 225.0, stance: Some(Stance::Stand),
            mind: Some(Mind::new(Alertness::Alert, 0.4, 0.3, 4000.0, MP5K, 30, 3).with_orders(0, Rc::new(orders))),
            ..Default::default()
        };
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = crate::sim::Sim::new(level, world, config, None, vec![npc]);
        sim.add_player([30828.8, 33167.0, 35006.4]);
        // The doors settle shut
        wait(&mut sim, 0.1);
        Some(sim)
    }

    /// cl01's double doors 102_door02 and 102_door03 share a doorway. A terrorist going through it
    /// opened only the first leaf and walked through the other, still shut. Both open, and it never
    /// passes the doorway with a leaf of it shut, nor stands with its body in a leaf.
    #[test]
    fn a_terrorist_opens_both_leaves_of_a_double_door_before_going_through() {
        for rule in [false, true] {
            goes_through_a_double_door(rule, 0.0);
        }
    }

    // A door the player left a quarter open (`Sim::free_doors`) is opened the rest of the way
    #[test]
    fn a_terrorist_opens_a_door_left_part_open_before_going_through() {
        for left_open in [0.1, 0.5, 0.9] {
            goes_through_a_double_door(true, left_open);
        }
    }

    // With the hand on the door (`Sim::operating_door`) he opens it once, the leaves turning together after his motion
    #[test]
    fn a_terrorist_gets_through_a_double_door_after_his_own_motion_and_opens_each_leaf_once() {
        let Some(long) = crate::sim::characters::load_motion("tau_opn").map(|_| 50.0 / crate::motion::MOTION_FPS) else { return };
        let Some((sim, waited)) = goes_through_a_double_door_by(true, 0.0, true) else { return };
        assert!(waited > long && waited < long + 0.1, "he waited {waited} s, his motion is {long}");
        let opened = sim.door_notes.list.iter().filter(|n| n.action == "open" && matches!(sim.doors[n.door].name.as_str(), "102_door02" | "102_door03")).count();
        assert_eq!(opened, 2, "{:?}", sim.door_notes.list);
    }

    fn goes_through_a_double_door(rule: bool, left_open: f32) {
        goes_through_a_double_door_by(rule, left_open, false);
    }

    /// Runs him through; also the seconds from the start of his use of the door to the first leaf's turning
    fn goes_through_a_double_door_by(rule: bool, left_open: f32, hand: bool) -> Option<(crate::sim::Sim, f32)> {
        use crate::collision::{CollisionWorld, Params, Player};
        let Ok(map) = crate::map::read(std::path::Path::new("data/map/cl01/cl01.map")) else { return None };
        let level = Rc::new(map);
        let world = CollisionWorld::from_map(&level, Params::default());
        let (x, z) = (26920.0, 32780.0);
        let floor = world.ground_at(x, z, 32767.0 + 20.0).unwrap();
        let orders = Orders { plan: Plan { roe: Roe::Investigate, ..Plan::default() }, ..Orders::default() };
        let npc = crate::sim::characters::Npc {
            pos: [x, floor, z], floor, yaw: 0.0, stance: Some(Stance::Stand),
            mind: Some(Mind::new(Alertness::Alert, 0.4, 0.3, 4000.0, MP5K, 30, 3).with_orders(0, Rc::new(orders))),
            ..Default::default()
        };
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = crate::sim::Sim::new(level, world, config, None, vec![npc]);
        sim.add_player([23950.0, 32668.0, 33004.0]);
        (sim.double_doors, sim.animated_doors) = (rule, rule);
        (sim.operating_door, sim.motion_clock) = (hand, hand);
        sim.door_notes.on = hand;
        wait(&mut sim, 0.1);
        let pair: Vec<usize> = sim.doors.iter().enumerate().filter(|(_, d)| d.name == "102_door02" || d.name == "102_door03").map(|(i, _)| i).collect();
        assert_eq!(pair.len(), 2);
        assert_eq!(sim.doors[pair[0]].portal, sim.doors[pair[1]].portal);
        if left_open > 0.0 {
            sim.free_doors = true;
            for &k in &pair {
                sim.door_states[k].set_aim(left_open);
            }
            wait(&mut sim, 1.0);
            assert_eq!(sim.door_states[pair[0]].open, left_open);
        }
        let mut ev = Vec::new();
        sim.terrorists(0.1, &[([x, floor + 50.0, 33100.0], 10_000.0, Noise::Sound)], &mut ev);
        assert!(!sim.npcs[0].mind.as_ref().unwrap().path.is_empty(), "no way through the doorway");
        let (mut through, mut worst) = (false, f32::INFINITY);
        let (mut began, mut turned) = (None, None);
        for _ in 0..(20.0 / crate::sim::TICK) as usize {
            wait(&mut sim, crate::sim::TICK);
            if !sim.door_uses.is_empty() {
                began.get_or_insert(sim.time);
            }
            if pair.iter().any(|&k| sim.door_states[k].open > 0.0) {
                turned.get_or_insert(sim.time);
            }
            let n = &sim.npcs[0];
            if (n.pos[2] - 32898.0).abs() < 40.0 {
                assert!(pair.iter().all(|&k| sim.door_states[k].open >= 1.0), "in the doorway at {:?} with a leaf not open: {:?}",
                    n.pos, pair.iter().map(|&k| sim.door_states[k].open).collect::<Vec<_>>());
            }
            through |= n.pos[2] > 32960.0;
            // Walking (a leaf swinging into it as it waits is another matter: the door's)
            if n.walking {
                worst = worst.min(sim.world.wall_clearance(&Player::new([n.pos[0], n.floor, n.pos[2]])));
            }
        }
        assert!(through, "never went through: at {:?}", sim.npcs[0].pos);
        assert!(worst >= -1.0, "walking, its body went {:.0} into a wall or a leaf", -worst);
        let waited = began.zip(turned).map_or(0.0, |(b, t)| t - b);
        Some((sim, waited))
    }

    #[test]
    fn a_terrorist_remembers_it_found_no_way_to_shots_and_does_not_look_at_each() {
        let Some(mut sim) = outside_205() else { return };
        // Somewhere no way goes
        let shot = [130_000.0, 33332.0, 35006.4];
        let asked = |sim: &crate::sim::Sim| sim.npcs[0].mind.as_ref().unwrap().asked.map(|(_, t)| t);
        let mut ev = Vec::new();
        sim.terrorists(0.1, &[(shot, 1e6, Noise::Sound)], &mut ev);
        let first = asked(&sim).expect("looked for a way");
        assert!(sim.npcs[0].mind.as_ref().unwrap().path.is_empty());
        // Ten shots a second from the same place: it does not look again for a while
        for _ in 0..40 {
            sim.time += 0.1;
            sim.terrorists(0.1, &[(shot, 1e6, Noise::Sound)], &mut ev);
        }
        assert_eq!(asked(&sim), Some(first));
        // Later, it does
        sim.time += ASK_SAME;
        sim.terrorists(0.1, &[(shot, 1e6, Noise::Sound)], &mut ev);
        assert!(asked(&sim) > Some(first));
    }

    #[test]
    fn the_debug_dump_says_where_each_terrorist_is_and_whether_it_sees_the_player() {
        let Some(sim) = outside_205() else { return };
        let report = sim.terrorist_report(0);
        assert_eq!(report.len(), 1);
        assert!(report[0].starts_with("#0 team 0: at (30098, "), "{}", report[0]);
        assert!(report[0].contains("clear line to body false head false"), "{}", report[0]);
        assert!(report[0].contains("Alert, awareness 0, threat None"), "{}", report[0]);
        // And what it knows of
        let Some(mut sim) = outside_205() else { return };
        sim.npcs[0].mind.as_mut().unwrap().know(Sign::Heard, None, [1.0, 2.0, 3.0], 0.0);
        sim.time = 1.5;
        let report = sim.terrorist_report(0);
        assert!(report[0].contains("knows of Heard None at (1, 2, 3) 1.5s ago"), "{}", report[0]);
    }

    #[test]
    fn a_terrorist_opens_a_shut_door_to_go_and_see_a_shot() {
        let Some(mut sim) = outside_205() else { return };
        let shut = |sim: &crate::sim::Sim| sim.doors.iter().zip(&sim.door_states)
            .filter(|(d, _)| d.portal.is_some_and(|p| sim.level.portals()[p].name.contains("205")))
            .all(|(_, s)| s.closed());
        assert!(shut(&sim));
        let mut ev = Vec::new();
        sim.terrorists(0.1, &[([30828.8, 33332.0, 35006.4], 10_000.0, Noise::Sound)], &mut ev);
        assert!(!sim.npcs[0].mind.as_ref().unwrap().path.is_empty());
        let mut opened = false;
        for _ in 0..(40.0 / crate::sim::TICK) as usize {
            wait(&mut sim, crate::sim::TICK);
            opened |= !shut(&sim);
            if sim.npcs[0].mind.as_ref().unwrap().target.is_some() {
                break;
            }
        }
        assert!(opened, "no door of 205 opened; at {:?}", sim.npcs[0].pos);
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target, Some(0), "never saw the player; at {:?}", sim.npcs[0].pos);
    }

    #[test]
    fn none_of_rm16s_terrorists_outside_sees_into_the_house() {
        // Well inside the grounds (room 1) but near the wall of room 205, the player was once
        // only in room 1, and three terrorists outside saw them through 205's walls. In room
        // 201, the line from outside stayed in room 1, and missed the walls of the rooms between.
        use crate::collision::{CollisionWorld, Params};
        use crate::mission::{self, Difficulty};
        let map_path = std::path::Path::new("data/map/rm16/rm16.map");
        let Some((file, teams)) = mission::teams(map_path, Difficulty::Easy) else { return };
        let Some(mut chars) = crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let level = Rc::new(crate::map::read(map_path).unwrap());
        let world = CollisionWorld::from_map(&level, Params::default());
        let npcs = crate::sim::characters::place_terrorists(&teams, 7, &mission::setting(&file), &world, &mut chars);
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let sim = crate::sim::Sim::new(level, world, config, None, npcs);
        for (feet, room) in [([30580.2, 33167.0, 34953.0], 205), ([29784.1, 33169.0, 35005.5], 201), ([29810.4, 33169.0, 35125.2], 201)] {
            let theirs = sim.line_rooms(feet, None);
            assert!(theirs.contains(&room), "{theirs:?}");
            for n in sim.npcs.iter().filter(|n| n.mind.is_some()) {
                let (eye, rooms) = ([n.pos[0], n.floor + 160.0, n.pos[2]], sim.line_rooms([n.pos[0], n.floor, n.pos[2]], None));
                for up in [0.65, 0.94] {
                    assert!(!sim.sight_clear(eye, &rooms, [feet[0], feet[1] + up * 180.0, feet[2]], &theirs), "{feet:?} seen from {:?}", n.pos);
                }
            }
        }
    }

    /// On rm02 terrorists walking their plans went through doorways with their feet in the steel
    /// frame: a leg through a doorway was taken as a line, never checked for a body's width.
    /// Each way through those doorways keeps a body clear of the frames.
    #[test]
    fn rm02s_ways_through_doorways_keep_clear_of_the_frames() {
        use crate::collision::{CollisionWorld, Params, Player};
        let Ok(map) = crate::map::read(std::path::Path::new("data/map/rm02/rm02.map")) else { return };
        let level = Rc::new(map);
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        // Where a terrorist stood in a frame, and the way it walked
        let spots = [([28138.0, 33847.0, 31195.0], 148.0f32), ([28548.0, 33487.0, 31535.0], 138.0), ([28677.0, 33127.0, 31263.0], 233.0)];
        let mut sim = crate::sim::Sim::new(level, world, config, None, Vec::new());
        let ends: Vec<(V3, V3, V3)> = spots.iter().map(|&(at, yaw)| {
            let (s, c) = yaw.to_radians().sin_cos();
            let end = |k: f32| {
                let (x, z) = (at[0] + s * 200.0 * k, at[2] + c * 200.0 * k);
                [x, sim.world.ground_at(x, z, at[1] + 60.0).unwrap_or(at[1]), z]
            };
            (at, end(-1.0), end(1.0))
        }).collect();
        let seeds: Vec<(V3, Vec<u32>)> = ends.iter().flat_map(|e| [e.1, e.2]).map(|f| (f, sim.rooms_at(f, None))).collect();
        sim.nav = Some(crate::sim::nav::Grid::new(&sim.world, &sim.level, &sim.visibility, &seeds));
        let mut found = 0;
        for (at, from, to) in ends {
            let grid = sim.nav.as_ref().unwrap();
            let Some(way) = grid.path(&sim.world, from, &sim.rooms_at(from, None), to, &sim.rooms_at(to, None), &sim.blocked_portals) else { continue };
            found += 1;
            let mut points = vec![from];
            points.extend(way.iter().map(|w| w.0));
            for leg in points.windows(2) {
                let (a, b) = (leg[0], leg[1]);
                let n = (crate::sim::dist3(a, b) / 5.0).ceil() as usize;
                for k in 1..n {
                    let t = k as f32 / n as f32;
                    let p = [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t);
                    let Some(y) = sim.world.ground_at(p[0], p[2], p[1] + 60.0) else { continue };
                    let foot = [p[0], y, p[2]];
                    for r in sim.rooms_at(foot, None) {
                        let c = sim.world.structural_clearance_in(&Player::new(foot), r);
                        assert!(c > -3.0, "through {at:?}: {a:?} -> {b:?} into room {r}'s wall by {:.0} at {foot:?}", -c);
                    }
                }
            }
        }
        assert!(found > 0, "no way through any of the doorways");
    }

    #[test]
    fn rm16s_terrorists_ways_into_room_205_keep_clear_of_the_walls() {
        // A terrorist cut across the corner of a wall in room 205: a straight leg between
        // places where a body fits passed too near it. And a leg across rm16's grounds went
        // through the wall of a room inside them, whose walls the grounds' places did not heed.
        use crate::collision::{CollisionWorld, Params};
        use crate::mission::{self, Difficulty};
        let map_path = std::path::Path::new("data/map/rm16/rm16.map");
        let Some((file, teams)) = mission::teams(map_path, Difficulty::Easy) else { return };
        let Some(mut chars) = crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let level = Rc::new(crate::map::read(map_path).unwrap());
        let world = CollisionWorld::from_map(&level, Params::default());
        let npcs = crate::sim::characters::place_terrorists(&teams, 7, &mission::setting(&file), &world, &mut chars);
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = crate::sim::Sim::new(level, world, config, None, npcs);
        let to = [30537.0, 33167.0, 34967.0];
        sim.add_player(to);
        let started = std::time::Instant::now();
        sim.terrorists(0.01, &[], &mut Vec::new());
        eprintln!("the grid took {:?}", started.elapsed());
        let grid = sim.nav.as_ref().unwrap();
        let there = sim.rooms_at(to, None);
        let head = sim.world.params().height;
        for (i, n) in sim.npcs.iter().enumerate() {
            let feet = [n.pos[0], n.floor, n.pos[2]];
            let way = grid.path(&sim.world, feet, &sim.rooms_at(feet, None), to, &there, &sim.blocked_portals).expect("a way");
            // Between the points of the way: the first is near its feet, and the last is the
            // player's, where a player stands
            for leg in way[..way.len() - 1].windows(2) {
                let ((a, _), (b, door)) = (leg[0], leg[1]);
                let n = (crate::sim::dist3(a, b) / 5.0).ceil() as usize;
                for k in 1..n {
                    let t = k as f32 / n as f32;
                    let at = [0, 1, 2].map(|c| a[c] + (b[c] - a[c]) * t);
                    let Some(y) = sim.world.ground_at(at[0], at[2], at[1] + 60.0) else { continue };
                    let foot = [at[0], y, at[2]];
                    for r in sim.rooms_at(foot, None) {
                        let c = sim.world.wall_clearance_in(&crate::collision::Player::new(foot), r);
                        assert!(door.is_some() || c > -3.0, "#{i}: {a:?} -> {b:?} into room {r}'s wall by {:.0} at {foot:?}", -c);
                        // Nothing to walk through overhead, as a table's top
                        let over = sim.world.floors_in(r, foot[0], foot[2]).into_iter().find(|&f| f > foot[1] + 61.0 && f < foot[1] + head);
                        assert!(over.is_none(), "#{i}: {a:?} -> {b:?} under a top of room {r} at {over:?} at {foot:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_shot_many_hear_sets_them_off_one_search_a_tick() {
        // The first shot in rm16 once had five of them look for their ways in the same tick
        use crate::collision::{CollisionWorld, Params};
        use crate::mission::{self, Difficulty};
        let map_path = std::path::Path::new("data/map/rm16/rm16.map");
        let Some((file, teams)) = mission::teams(map_path, Difficulty::Easy) else { return };
        let Some(mut chars) = crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let level = Rc::new(crate::map::read(map_path).unwrap());
        let world = CollisionWorld::from_map(&level, Params::default());
        let npcs = crate::sim::characters::place_terrorists(&teams, 7, &mission::setting(&file), &world, &mut chars);
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = crate::sim::Sim::new(level, world, config, None, npcs);
        let at = [30537.0, 33167.0, 34967.0];
        sim.add_player(at);
        sim.terrorists(crate::sim::TICK, &[], &mut Vec::new());
        let mut went = Vec::new();
        for k in 0..30 {
            let mut ev = Vec::new();
            let shot = [([at[0], at[1] + 150.0, at[2]], 6000.0, Noise::Sound)];
            sim.terrorists(crate::sim::TICK, if k == 0 { &shot } else { &[] }, &mut ev);
            sim.time += crate::sim::TICK;
            let now = ev.iter().filter(|e| matches!(e, crate::sim::Event::Log(l) if l.contains("goes to see"))).count();
            assert!(now <= SEARCHES_PER_TICK, "{now} in tick {k}");
            went.extend(std::iter::repeat_n(k, now));
        }
        assert!(went.len() >= 5, "{went:?}");
    }

    /// The distance across the floor between two characters
    fn apart(sim: &crate::sim::Sim, a: usize, b: usize) -> f32 {
        let (p, q) = (sim.npcs[a].pos, sim.npcs[b].pos);
        ((p[0] - q[0]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
    }

    #[test]
    fn two_terrorists_on_one_spot_step_apart() {
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        sim.npcs.push(sim.npcs[0].clone());
        wait(&mut sim, 1.0);
        assert!(apart(&sim, 0, 1) >= 59.0, "{:?} {:?}", sim.npcs[0].pos, sim.npcs[1].pos);
    }

    #[test]
    fn a_terrorist_on_a_player_steps_off_and_the_player_stays() {
        let mut sim = standoff([0.0, 0.0, -340.0], 180.0);
        sim.god = true;
        wait(&mut sim, 1.0);
        let (n, p) = (sim.npcs[0].pos, sim.players[0].player.pos);
        assert_eq!(p, [0.0, 0.0, -350.0]);
        assert!(((n[0] - p[0]).powi(2) + (n[2] - p[2]).powi(2)).sqrt() >= 59.0, "{n:?}");
    }

    #[test]
    fn terrorists_against_a_wall_step_apart_along_it() {
        let x = crate::demo::WIDTH / 2.0 - 31.0;
        let mut sim = standoff([x, 0.0, 0.0], 270.0);
        sim.npcs.push(sim.npcs[0].clone());
        wait(&mut sim, 1.0);
        assert!(apart(&sim, 0, 1) >= 59.0, "{:?} {:?}", sim.npcs[0].pos, sim.npcs[1].pos);
        for n in &sim.npcs {
            assert!(sim.world.wall_clearance(&crate::collision::Player::new(n.pos)) >= -1.0, "in the wall at {:?}", n.pos);
        }
    }

    #[test]
    fn terrorists_sent_to_one_noise_stand_apart_there() {
        // rm16: the first shot once had ten of them stand inside each other where it was heard
        use crate::collision::{CollisionWorld, Params};
        use crate::mission::{self, Difficulty};
        let map_path = std::path::Path::new("data/map/rm16/rm16.map");
        let Some((file, teams)) = mission::teams(map_path, Difficulty::Easy) else { return };
        let Some(mut chars) = crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let level = Rc::new(crate::map::read(map_path).unwrap());
        let world = CollisionWorld::from_map(&level, Params::default());
        let npcs = crate::sim::characters::place_terrorists(&teams, 7, &mission::setting(&file), &world, &mut chars);
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = crate::sim::Sim::new(level, world, config, None, npcs);
        let at = [30537.0, 33167.0, 34967.0];
        sim.add_player(at);
        sim.god = true;
        wait(&mut sim, 0.1);
        sim.noises.push(([at[0], at[1] + 150.0, at[2]], 6000.0, Noise::Sound));
        wait(&mut sim, 40.0);
        let near: Vec<usize> = (0..sim.npcs.len()).filter(|&i| {
            let p = sim.npcs[i].pos;
            !sim.npcs[i].health.is_dead() && ((p[0] - at[0]).powi(2) + (p[2] - at[2]).powi(2)).sqrt() < 600.0
        }).collect();
        assert!(near.len() >= 4, "only {near:?} came");
        for &i in &near {
            let n = &sim.npcs[i];
            let feet = [n.pos[0], n.floor, n.pos[2]];
            for r in sim.rooms_at(feet, None) {
                let c = sim.world.wall_clearance_in(&crate::collision::Player::new(feet), r);
                assert!(c >= -3.0, "#{i} in room {r}'s wall by {:.0} at {feet:?}", -c);
            }
        }
        for (k, &a) in near.iter().enumerate() {
            for &b in near[k + 1..].iter().filter(|&&b| (sim.npcs[a].floor - sim.npcs[b].floor).abs() < 100.0) {
                assert!(apart(&sim, a, b) >= 55.0, "#{a} and #{b}: {:?} {:?}
{}
{}", sim.npcs[a].pos, sim.npcs[b].pos, sim.terrorist_report(0)[a], sim.terrorist_report(0)[b]);
            }
        }
    }

    #[test]
    fn a_terrorist_out_of_ammo_draws_its_sidearm_and_fights_on() {
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        sim.god = true;
        let m = sim.npcs[0].mind.as_mut().unwrap();
        (m.ammo, m.magazines) = (1, 0);
        *m = m.clone().with_sidearm(7, MP5K, 7, 2);
        let shots = wait(&mut sim, 8.0);
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert_eq!(sim.npcs[0].weapon, Some(7));
        assert!(m.sidearm.is_none());
        // Its last round, then the sidearm's, a draw later
        assert!(shots.len() >= 3, "{shots:?}");
        assert!(shots[1] - shots[0] >= DRAW_SECONDS, "{shots:?}");
    }

    #[test]
    fn a_terrorist_with_nothing_left_runs_from_the_fight_and_cowers() {
        let mut sim = standoff([0.0, 0.0, 0.0], 180.0);
        sim.god = true;
        let m = sim.npcs[0].mind.as_mut().unwrap();
        (m.ammo, m.magazines) = (1, 0);
        let shots = wait(&mut sim, 8.0);
        assert_eq!(shots.len(), 1, "{shots:?}");
        let (n, p) = (&sim.npcs[0], sim.players[0].player.pos);
        assert_eq!(n.mind.as_ref().unwrap().spent, Some(Spent::Hiding));
        assert_eq!(n.stance, Some(Stance::Cower));
        assert!(!n.aiming);
        // From 350 away to the far side of the room
        assert!(((n.pos[0] - p[0]).powi(2) + (n.pos[2] - p[2]).powi(2)).sqrt() > 700.0, "{:?}", n.pos);
    }

    fn flash_at(sim: &mut crate::sim::Sim, at: V3) {
        let by = sim.occupant(0);
        let def = Some(Rc::new(crate::equipment::GrenadeDef::flashbang()));
        sim.thrown.push(crate::sim::Thrown { grenade: crate::grenade::Grenade { pos: at, vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def, room: None, flying: Default::default() });
    }

    #[test]
    fn a_flashbang_stuns_a_terrorist_without_hurting_it_and_it_fights_on_when_it_recovers() {
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        sim.god = true;
        let hp = sim.npcs[0].health.hp;
        flash_at(&mut sim, [0.0, 100.0, 200.0]);
        let first = wait(&mut sim, 0.1);
        let until = sim.npcs[0].mind.as_ref().unwrap().stunned_until;
        assert!(until > sim.time + 3.0, "{until} at {}", sim.time);
        assert_eq!(sim.npcs[0].health.hp, hp);
        assert!(first.is_empty());
        // Blind and crouched, it fires nothing for as long as it is stunned
        let left = until - sim.time - 0.3;
        let during = wait(&mut sim, left);
        assert!(during.is_empty(), "{during:?}");
        assert_eq!((sim.npcs[0].stance, sim.npcs[0].aiming), (Some(Stance::Cower), false));
        assert_eq!(sim.npcs[0].health.hp, hp);
        // Stunned is the cowering rest and not a fall: it is no more hit or dead than it was
        assert!(matches!(sim.npcs[0].health.state, crate::combat::NpcState::Idle), "{:?}", sim.npcs[0].health.state);
        // Then it is on its feet, aware, and shooting
        let after = wait(&mut sim, 6.0);
        assert_eq!(sim.npcs[0].stance, Some(Stance::Stand));
        assert!(!after.is_empty());
        assert_eq!(sim.npcs[0].health.hp, hp);
    }

    // As the original's (`Sim::original_flash`): the room's flash space sets a terrorist's level, so one
    // that faces away within the dazed range of a flash in an enclosed room takes the strong level as one
    // that looks at it does, and in an open one the weak
    #[test]
    fn a_terrorist_facing_away_in_an_enclosed_room_takes_the_strong_flash_and_in_an_open_one_the_weak() {
        let stun = |original: bool, space: crate::map::FlashSpace| -> f32 {
            let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
            sim.god = true;
            sim.original_flash = original;
            let mut map = crate::demo::map();
            map.rooms.rooms[0].flash_space = space;
            sim.level = std::rc::Rc::new(map);
            flash_at(&mut sim, [0.0, 100.0, 100.0]);
            wait(&mut sim, 0.05);
            sim.npcs[0].mind.as_ref().unwrap().stunned_until - sim.time
        };
        use crate::map::FlashSpace::{Enclosed, Open};
        let (strong, weak) = (crate::grenade::STUN_SECONDS, crate::grenade::STUN_SECONDS * crate::grenade::WEAK_SHARE);
        assert!((stun(true, Enclosed) - strong).abs() < 0.2, "{}", stun(true, Enclosed));
        // In an open room one who faces away is weak (the chart, which the old rule ran to the stunned range
        // and made it strong, no longer reaches it)
        assert!((stun(true, Open) - weak).abs() < 0.2, "{}", stun(true, Open));
    }

    // The flash's chart (its stun and wounds, the blast's) reaches only the blast radius, a meter for a
    // flashbang; before, it ran out to the stunned range
    #[test]
    fn a_flashbangs_blast_chart_reaches_a_metre_and_not_the_flash_range() {
        let charted = |original: bool, metres: f32| -> usize {
            let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
            sim.god = true;
            sim.original_flash = original;
            flash_at(&mut sim, [0.0, 100.0, 300.0 - metres * 100.0]);
            let events = sim.tick(&[crate::sim::Input { run: true, ..Default::default() }], crate::sim::TICK);
            events.iter().filter(|e| matches!(e, crate::sim::Event::Log(l) if l.contains("left character"))).count()
        };
        // A few metres off, the chart never runs by the original's rule
        for m in [2.0, 3.0, 4.0, 8.0] {
            assert_eq!(charted(true, m), 0, "{m} m");
        }
        // And by the old one it stunned somewhere in that reach
        assert!([2.0, 3.0, 4.0, 8.0].iter().any(|&m| charted(false, m) > 0));
    }

    #[test]
    fn a_flashbang_out_of_reach_stuns_no_one() {
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        flash_at(&mut sim, [0.0, 100.0, -1500.0]);
        wait(&mut sim, 0.1);
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().stunned_until, 0.0);
    }

    fn grenade_at(sim: &mut crate::sim::Sim, at: V3, def: crate::equipment::GrenadeDef) {
        let by = sim.occupant(0);
        sim.thrown.push(crate::sim::Thrown { grenade: crate::grenade::Grenade { pos: at, vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: Some(Rc::new(def)), room: None, flying: Default::default() });
    }

    /// The game's explosion chart, or the test does not run
    fn game_ecm() -> Option<crate::ecm::Ecm> {
        match crate::ecm::read(std::path::Path::new("data/kit/ecm.txt")) {
            Ok(e) => Some(e),
            Err(e) => {
                eprintln!("SKIPPED: no game data for the explosion chart: {e}");
                None
            }
        }
    }

    /// How many of 60 terrorists, each in a game of its own seed, a frag at `at` kills, and how
    /// many it leaves alive but hurt
    fn frag_results(ecm: &crate::ecm::Ecm, at: V3) -> (usize, usize) {
        let (mut dead, mut hurt) = (0, 0);
        for seed in 0..60 {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            sim.ecm = ecm.clone();
            sim.god = true;
            sim.rng = seed * 7919 + 1;
            grenade_at(&mut sim, at, crate::equipment::GrenadeDef::frag());
            wait(&mut sim, 0.1);
            if sim.npcs[0].health.is_dead() {
                dead += 1;
            } else if sim.npcs[0].health.hp < 100.0 {
                hurt += 1;
            }
        }
        (dead, hurt)
    }

    #[test]
    fn a_frag_rolls_the_models_outcome_for_each_terrorist_by_how_near_it_goes_off() {
        let Some(ecm) = game_ecm() else { return };
        // Right beside him it kills nearly every time (each of its three rolls: 6 in 10 dead
        // at half a metre, and the abdomen and head are as near); 5 m off, a kill is rare
        let near = frag_results(&ecm, [0.0, 100.0, 250.0]);
        let far = frag_results(&ecm, [0.0, 100.0, -200.0]);
        assert!(near.0 >= 50, "{near:?}");
        assert!(far.0 <= 20 && far.0 + far.1 >= 20, "{far:?}");
        assert!(far.0 < near.0);
    }

    #[test]
    fn a_wall_between_the_blast_and_a_terrorist_spares_him_and_the_floor_is_one() {
        let Some(ecm) = game_ecm() else { return };
        // Under the floor, 1.5 m below his feet, the same blast does nothing; above it, kills
        assert_eq!(frag_results(&ecm, [0.0, -150.0, 300.0]), (0, 0));
        assert!(frag_results(&ecm, [0.0, 100.0, 300.0]).0 > 50);
    }

    #[test]
    fn a_frag_leaves_a_terrorist_that_survives_it_stunned() {
        let Some(ecm) = game_ecm() else { return };
        let (mut lived, mut stunned) = (0, 0);
        for seed in 0..40 {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            sim.ecm = ecm.clone();
            sim.god = true;
            sim.rng = seed * 104729 + 1;
            // A hardy one, whom three wounds do not put down
            sim.npcs[0].health = crate::combat::Health::with_limit(crate::gfcm::wound_limit(95, false));
            // 4 m off: the stun chart (within the blast's killing reach) stuns whoever lives
            grenade_at(&mut sim, [0.0, 100.0, -100.0], crate::equipment::GrenadeDef::frag());
            wait(&mut sim, 0.1);
            if !sim.npcs[0].health.is_dead() {
                lived += 1;
                stunned += (sim.npcs[0].mind.as_ref().unwrap().stunned_until > sim.time) as usize;
            }
        }
        assert!(lived >= 3 && stunned == lived, "{stunned} of {lived}");
    }

    #[test]
    fn a_terrorists_blast_that_kills_is_the_enemys_kill_and_an_operatives_is_not() {
        let Some(ecm) = game_ecm() else { return };
        for (terrorist, expect) in [(true, true), (false, false)] {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            sim.ecm = ecm.clone();
            sim.god = true;
            let by = if terrorist { crate::sim::Occupant { slot: usize::MAX, joined: 0 } } else { sim.occupant(0) };
            sim.thrown.push(crate::sim::Thrown { grenade: crate::grenade::Grenade { pos: [0.0, 100.0, 300.0], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: Some(Rc::new(crate::equipment::GrenadeDef::frag())), room: None, flying: Default::default() });
            wait(&mut sim, 0.1);
            assert!(sim.npcs[0].health.is_dead(), "a frag on it kills");
            assert_eq!(sim.npcs[0].felled_by_enemy, expect, "terrorist's blast {terrorist}");
        }
    }

    #[test]
    fn a_flashbang_stuns_a_terrorist_that_looks_at_it_for_the_strong_time() {
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        sim.god = true;
        flash_at(&mut sim, [0.0, 100.0, 100.0]);
        wait(&mut sim, 0.05);
        let left = sim.npcs[0].mind.as_ref().unwrap().stunned_until - sim.time;
        assert!(left > crate::grenade::STUN_SECONDS - 0.2 && left <= crate::grenade::STUN_SECONDS, "{left}");
    }

    // The smoke grenade's class in its file is the frag's, so with the cloud off it goes off as a
    // frag does: the blast, and no cloud
    #[test]
    fn smoke_with_the_cloud_off_goes_off_as_a_frag_does() {
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        sim.god = true;
        assert!(!sim.smoke_cloud, "off by default");
        grenade_at(&mut sim, [0.0, 100.0, 250.0], crate::equipment::GrenadeDef::smoke());
        let events = sim.tick(&[crate::sim::Input { run: true, ..Default::default() }], crate::sim::TICK);
        assert!(events.iter().any(|e| matches!(e, crate::sim::Event::Blast { .. })));
        assert!(!events.iter().any(|e| matches!(e, crate::sim::Event::Smoke { .. })));
        assert!(sim.smoke.is_empty());
    }

    #[test]
    fn smoke_with_the_cloud_on_harms_no_one_and_blocks_sight_through_it() {
        let hp = |sim: &crate::sim::Sim| sim.npcs[0].health.hp;
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        sim.god = true;
        // The cloud is an addition, off unless turned on
        assert!(!sim.smoke_cloud);
        sim.smoke_cloud = true;
        // Between the two, a metre from the terrorist
        grenade_at(&mut sim, [0.0, 100.0, 200.0], crate::equipment::GrenadeDef::smoke());
        let events = sim.tick(&[crate::sim::Input { run: true, ..Default::default() }], crate::sim::TICK);
        assert!(events.iter().any(|e| matches!(e, crate::sim::Event::Smoke { .. })));
        assert!(!events.iter().any(|e| matches!(e, crate::sim::Event::Blast { .. } | crate::sim::Event::Flash { .. })));
        assert_eq!((hp(&sim), sim.smoke.len()), (100.0, 1));
        // The cloud has swelled in a couple of seconds, and the line between their eyes is cut
        wait(&mut sim, crate::grenade::SMOKE_SWELL + 0.2);
        let (eye, theirs) = (sim.eye(0), [0.0, 160.0, 300.0]);
        assert!(sim.bot_sight_reach(eye, theirs) < crate::sim::dist3(eye, theirs) - 30.0);
        assert!(sim.smoke_between(eye, theirs).is_some());
        assert_eq!(hp(&sim), 100.0);
        // It thins away, and sight is clear again
        wait(&mut sim, crate::grenade::SMOKE_SECONDS);
        assert!(sim.smoke.is_empty());
        assert!(sim.bot_sight_reach(eye, theirs) >= crate::sim::dist3(eye, theirs) - 1.0);
    }

    #[test]
    fn a_terrorist_shoots_a_player_across_a_room_but_not_through_smoke() {
        let shots = |cloud: bool| {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            sim.god = true;
            sim.smoke_cloud = cloud;
            if cloud {
                grenade_at(&mut sim, [0.0, 100.0, -25.0], crate::equipment::GrenadeDef::smoke());
            }
            wait(&mut sim, 12.0).len()
        };
        assert!(shots(false) > 0);
        assert_eq!(shots(true), 0);
    }

    #[test]
    fn the_cheat_words_for_the_shadow_and_the_brains_keep_the_terrorists_quiet() {
        let shots = |words: &str, me: usize| {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            sim.god = true;
            sim.apply_cheats(crate::cheats::Line::of_words(words.split_whitespace()), me);
            wait(&mut sim, 12.0).len()
        };
        assert!(shots("", 0) > 0, "it fires without a cheat");
        assert_eq!(shots("theshadowknows", 0), 0, "the man played is not looked for");
        assert!(shots("theshadowknows", 1) > 0, "another man is");
        assert_eq!(shots("teamshadow", 1), 0, "no operative is");
        assert_eq!(shots("nobrainer", 0), 0, "the brains are off");
    }

    #[test]
    fn a_terrorist_sees_a_player_through_a_window_and_fires_through_it() {
        // rm06's low window, 15_glass02, between the two
        use crate::collision::{CollisionWorld, Params};
        let path = std::path::Path::new("data/map/rm06/rm06.map");
        if !path.exists() {
            return;
        }
        let level = Rc::new(crate::map::read(path).unwrap());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let npc = crate::sim::characters::Npc {
            pos: [33220.0, 32767.0, 31460.0], floor: 32767.0, yaw: 0.0, stance: Some(Stance::Stand),
            mind: Some(Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3)),
            ..Default::default()
        };
        let mut sim = crate::sim::Sim::new(level, world, config, None, vec![npc]);
        sim.add_player([33220.0, 32767.0, 31620.0]);
        sim.god = true;
        let pane = sim.panes.iter().position(|p| p.name == "15_glass02").expect("the window");
        assert!(sim.broken_at[pane].is_none());
        assert!(!wait(&mut sim, 6.0).is_empty(), "it fires");
        assert!(sim.broken_at[pane].is_some(), "and its shots break the window");
    }

    #[test]
    fn turning_takes_the_short_way_round() {
        assert_eq!(turn_toward(350.0, 10.0, 5.0), 355.0);
        assert_eq!(turn_toward(10.0, 350.0, 5.0), 5.0);
        assert_eq!(turn_toward(10.0, 12.0, 5.0), 12.0);
        assert!(facing(359.0, 2.0) && !facing(0.0, 90.0));
    }

    // ---- the plan steps beyond walking: guards, posts, grenades, objects, the radio ----

    /// A terrorist at `at` with these steps for a plan and ROE, three frags, a flashbang and a
    /// radio, and the objects the mission has (name, place, seconds)
    /// A man of a team of `mode` at `pace` at `z` on the line to the player, facing him, with `route`, under `original_brain`
    /// rules and `rule` (`Sim::fight_on_the_move`)
    fn fighter(z: f32, mode: original_ai::Mode, pace: original_ai::Pace, route: Vec<Step>, rule: bool) -> crate::sim::Sim {
        let mut sim = with_plan([0.0, 0.0, z], route, Roe::Advance, &[]);
        sim.npcs[0].yaw = 180.0;
        sim.npcs[0].mind.as_mut().unwrap().roe = (mode.number(), pace);
        (sim.original_brain, sim.heard_reaction, sim.original_hearing, sim.lost_target) = (true, true, true, true);
        (sim.shared_targets, sim.spread_by_gait, sim.held_auto, sim.god) = (true, true, true, true);
        sim.advance_retarget = true;
        sim.fight_on_the_move = rule;
        sim
    }

    /// The player is 350 behind the middle: how far the man is from him
    fn off(sim: &crate::sim::Sim) -> f32 {
        crate::sim::dist3(at(sim), sim.players[0].player.pos)
    }

    use original_ai::{Mode as TeamMode, Pace as TeamPace};

    // The tick the line to his man breaks he still has him; in the next he has not
    #[test]
    fn a_terrorist_has_a_lost_man_for_one_tick() {
        for (rule, ticks) in [(true, 1), (false, 0)] {
            let mut sim = fighter(150.0, TeamMode::Defend, TeamPace::Normal, vec![], rule);
            for _ in 0..30 {
                sim.tick(&[Default::default()], crate::sim::TICK);
            }
            assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target, Some(0));
            sim.players[0].player.pos = [0.0, 0.0, -100_000.0];
            for k in 0..=ticks {
                sim.tick(&[Default::default()], crate::sim::TICK);
                assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target.is_some(), k < ticks, "rule {rule}, tick {k}");
            }
        }
    }

    // Sight is one ray from eye to eye: a third man on it breaks it
    #[test]
    fn a_terrorist_does_not_see_through_another_man() {
        for rule in [true, false] {
            let mut sim = fighter(450.0, TeamMode::Defend, TeamPace::Normal, vec![], rule);
            let to = sim.players[0].player.pos;
            let mut between = sim.npcs[0].clone();
            between.mind = None;
            between.pos = [0, 1, 2].map(|k| (between.pos[k] + to[k]) / 2.0);
            sim.npcs.push(between);
            for _ in 0..30 {
                sim.tick(&[Default::default()], crate::sim::TICK);
            }
            assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target.is_none(), rule, "{rule}");
        }
    }

    // Wounded with no stun he walks, looks, aims and fires on through the flinch; dazed he does not
    #[test]
    fn a_wound_with_no_stun_does_not_stop_his_tick() {
        let fired = |rule: bool, daze: bool| {
            let mut sim = fighter(150.0, TeamMode::Defend, TeamPace::Normal, vec![], rule);
            sim.bullet_stun = true;
            if daze {
                let now = sim.time;
                sim.npcs[0].mind.as_mut().unwrap().stun(2, original_ai::StunSource::Blast, now);
            }
            let seconds = if daze { 0.3 } else { 2.0 };
            flinching(&mut sim, seconds).len()
        };
        assert!(fired(true, false) > 3);
        assert_eq!(fired(false, false), 0);
        assert_eq!(fired(true, true), 0);
    }

    // Advancing at Normal or Blitz with a step of its plan left he does not stop for an enemy: he walks on and fires
    #[test]
    fn an_advancing_man_with_a_step_left_walks_on_and_fires() {
        for pace in [TeamPace::Normal, TeamPace::Blitz] {
            for rule in [true, false] {
                let mut sim = fighter(400.0, TeamMode::Advance, pace, vec![Step::Move([400.0, 0.0, 400.0])], rule);
                let shots = shots_over(&mut sim, 1.5, |_| {}).len();
                assert_eq!(at(&sim)[0] > 100.0, rule, "{pace:?} {:?}", at(&sim));
                if !rule {
                    assert!(shots > 0, "with the rule off he stands and fires");
                }
            }
        }
    }

    // ... and the step is not counted done by the sighting
    #[test]
    fn a_fight_does_not_count_the_walk_under_way_as_done() {
        let mut sim = fighter(400.0, TeamMode::Defend, TeamPace::Normal, vec![Step::Move([400.0, 0.0, 400.0]), Step::Guard(1.0)], true);
        shots_over(&mut sim, 1.5, |_| {});
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().step, 0);
    }

    // A walking man fires from the walk, his spread the walk's
    #[test]
    fn a_man_who_walks_at_his_enemy_fires_from_the_walk_with_its_spread() {
        let mut sim = fighter(480.0, TeamMode::Defend, TeamPace::Normal, vec![], true);
        let mut walked = false;
        let shots = shots_over(&mut sim, 2.5, |sim| walked |= sim.npcs[0].walking && spread_of(sim).pace == Pace::Walk);
        assert!(walked && !shots.is_empty(), "{walked} {shots:?}");
    }

    // EliminateThreat walks at him from 500 on and stops within 200; the rule off stands
    #[test]
    fn a_man_walks_at_the_enemy_he_fights_until_200_from_him() {
        for rule in [true, false] {
            let mut sim = fighter(400.0, TeamMode::Defend, TeamPace::Normal, vec![], rule);
            shots_over(&mut sim, 12.0, |_| {});
            let d = off(&sim);
            if rule {
                assert!(d < 200.0 && d > 150.0, "{d}");
            } else {
                assert!((d - 750.0).abs() < 1.0, "{d}");
            }
        }
        // Between 200 and 500 and not walking already, he stands
        let mut sim = fighter(50.0, TeamMode::Defend, TeamPace::Normal, vec![], true);
        shots_over(&mut sim, 2.0, |_| {});
        assert!((off(&sim) - 400.0).abs() < 1.0, "{}", off(&sim));
    }

    // Who walks a leg of his plan when he sees an enemy from 200 to 500 off goes on walking, at him
    #[test]
    fn a_man_on_his_way_walks_at_an_enemy_nearer_than_500() {
        let mut sim = fighter(150.0, TeamMode::Defend, TeamPace::Normal, vec![Step::Move([0.0, 0.0, 50.0]), Step::Move([0.0, 0.0, -60.0])], true);
        let seen_at = sim.players[0].player.pos;
        sim.players[0].player.pos = [0.0, 0.0, -100_000.0];
        for _ in 0..30 {
            sim.tick(&[Default::default()], crate::sim::TICK);
        }
        assert!(sim.npcs[0].walking, "on his way {:?} {:?}", sim.npcs[0].pos, sim.npcs[0].mind.as_ref().map(|m| (m.path.clone(), m.step, m.route().to_vec())));
        let me = at(&sim);
        sim.players[0].player.pos = [me[0], seen_at[1], me[2] - 380.0];
        shots_over(&mut sim, 6.0, |_| {});
        assert!(off(&sim) < 200.0, "{}", off(&sim));
    }

    // At Blitz the team's first man runs, but not when he investigates
    #[test]
    fn the_first_man_runs_at_blitz_but_not_investigating() {
        for (mode, pace, run) in [(TeamMode::Defend, TeamPace::Blitz, true), (TeamMode::Defend, TeamPace::Normal, false), (TeamMode::Investigate, TeamPace::Blitz, false)] {
            let mut sim = fighter(480.0, mode, pace, vec![], true);
            let mut ran = None;
            shots_over(&mut sim, 1.0, |sim| if sim.npcs[0].walking { ran = Some(sim.npcs[0].gait == Gait::Run) });
            assert_eq!(ran, Some(run), "{mode:?} {pace:?}");
        }
    }

    // Cautious, investigating or advancing, he goes to cover from the enemy's place and does not walk at him
    #[test]
    fn a_cautious_man_takes_cover_at_the_sight_and_fires() {
        for mode in [TeamMode::Investigate, TeamMode::Advance] {
            let mut sim = fighter(400.0, mode, TeamPace::Cautious, vec![Step::Move([400.0, 0.0, 400.0])], true);
            let shots = shots_over(&mut sim, 1.5, |_| {});
            let m = sim.npcs[0].mind.as_ref().unwrap();
            assert!(m.heard_steps.iter().any(|s| matches!(s, HeardStep::Hold { .. })), "{mode:?} {:?}", m.heard_steps);
            assert!(!shots.is_empty(), "{mode:?}");
        }
    }

    // A man on his post's step does not leave it for the enemy
    #[test]
    fn a_defender_at_his_post_fires_from_it() {
        let mut sim = fighter(400.0, TeamMode::Defend, TeamPace::Normal, vec![Step::Defend([0.0, 0.0, 400.0])], true);
        let shots = shots_over(&mut sim, 2.0, |_| {});
        assert!(!shots.is_empty() && (off(&sim) - 750.0).abs() < 1.0, "{shots:?} {}", off(&sim));
    }

    // Leaning or slouching he need not get up first
    #[test]
    fn a_leaning_man_fires_without_waiting_to_stand_up() {
        let first = |rule: bool, stance: Stance| {
            let mut sim = fighter(50.0, TeamMode::Defend, TeamPace::Normal, vec![], rule);
            let mut chars = crate::sim::characters::limb_tests::puppet(&[("rmt_llup", 60), ("rmt_slup", 60)]);
            chars.weapons.push(("test.wpn".to_string(), crate::weapon::parse(RIFLE).unwrap()));
            (chars.arm_sets, chars.weapon_arms) = (Vec::new(), vec![0]);
            sim.characters = Some(chars);
            sim.npcs[0].weapon = Some(0);
            sim.npcs[0].stance = Some(stance);
            shots_over(&mut sim, 3.0, |_| {}).first().copied().unwrap()
        };
        for stance in [Stance::Lean, Stance::Slouch] {
            assert!(first(false, stance) >= 2.0, "{}", first(false, stance));
            assert!(first(true, stance) < 1.5, "{}", first(true, stance));
        }
    }

    // A post's step entered with an enemy already in view: he walks on to his post, and fires
    #[test]
    fn a_man_walks_to_his_post_with_an_enemy_in_view() {
        let mut sim = fighter(400.0, TeamMode::Defend, TeamPace::Normal, vec![Step::Defend([0.0, 0.0, 200.0])], true);
        let mut mind = sim.npcs[0].mind.take().unwrap();
        // The step entered with the enemy already in view: no way to the post yet
        assert!(mind.path.is_empty() && !mind.covering);
        let way = sim.fight_way(0, &mut mind, [0.0, 0.0, -350.0], false);
        assert_eq!(way, crate::sim::fight::Way::Walk);
        mind.covering = true;
        assert_eq!(sim.fight_way(0, &mut mind, [0.0, 0.0, -350.0], false), crate::sim::fight::Way::Stand, "at his post");
    }

    // Seen again after the tick without him, the reaction wait starts anew; and every new loss has its own tick
    #[test]
    fn the_extra_tick_is_no_sighting_and_each_loss_has_its_own() {
        use crate::sim::TICK;
        let mut sim = fighter(150.0, TeamMode::Defend, TeamPace::Normal, vec![], true);
        let step = |sim: &mut crate::sim::Sim, gone: bool, seen_at: V3| {
            sim.players[0].player.pos = if gone { [0.0, 0.0, -100_000.0] } else { seen_at };
            sim.tick(&[Default::default()], TICK);
            sim.npcs[0].mind.as_ref().unwrap().target
        };
        let seen_at = sim.players[0].player.pos;
        for _ in 0..30 {
            step(&mut sim, false, seen_at);
        }
        assert_eq!(step(&mut sim, true, seen_at), Some(0));
        assert_eq!(step(&mut sim, false, seen_at), Some(0));
        let since = sim.npcs[0].mind.as_ref().unwrap().on_target_since;
        assert!(sim.time - since < 1.5 * TICK, "the wait did not start anew: {} at {}", since, sim.time);
        // Lost again on the very next tick: that loss has its tick too
        assert_eq!(step(&mut sim, true, seen_at), Some(0));
        assert_eq!(step(&mut sim, true, seen_at), None);
    }

    // A man a hit turned on the one who fired, whom he has not had in his sighting list, gets no tick on him
    #[test]
    fn a_man_never_seen_gets_no_tick_past_the_line() {
        let mut sim = fighter(150.0, TeamMode::Defend, TeamPace::Normal, vec![], true);
        let from = sim.players[0].player.pos;
        sim.players[0].player.pos = [0.0, 0.0, -100_000.0];
        sim.tick(&[Default::default()], crate::sim::TICK);
        let now = sim.time;
        sim.npcs[0].mind.as_mut().unwrap().shot_by(0, from, now, true);
        sim.tick(&[Default::default()], crate::sim::TICK);
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target, None);
    }

    // Dropped and taken again, he has his tick at the next loss, and being in view starts the wait anew only once
    #[test]
    fn a_dropped_man_taken_again_has_his_tick_anew() {
        use crate::sim::TICK;
        let mut sim = fighter(150.0, TeamMode::Defend, TeamPace::Normal, vec![], true);
        let seen_at = sim.players[0].player.pos;
        let step = |sim: &mut crate::sim::Sim, gone: bool| {
            sim.players[0].player.pos = if gone { [0.0, 0.0, -100_000.0] } else { seen_at };
            sim.tick(&[Default::default()], TICK);
            let m = sim.npcs[0].mind.as_ref().unwrap();
            (m.target, m.on_target_since)
        };
        for _ in 0..30 {
            step(&mut sim, false);
        }
        step(&mut sim, true);
        assert_eq!(step(&mut sim, true).0, None);
        step(&mut sim, false);
        assert_eq!(step(&mut sim, true).0, Some(0), "the tick of the new loss");
        for _ in 0..3 {
            step(&mut sim, true);
        }
        let taken = step(&mut sim, false).1;
        assert_eq!(step(&mut sim, false).1, taken, "the wait started anew a second time");
    }

    /// A man holding his trigger down on the player, 750 off, in a fight a second old, by the difficulty's row if any
    fn holding_down(balance: Option<crate::sim::brain::balance::Balance>) -> crate::sim::Sim {
        let mut sim = fighter(400.0, TeamMode::Defend, TeamPace::Normal, vec![Step::Defend([0.0, 0.0, 400.0])], true);
        sim.elite_balance = balance;
        for _ in 0..240 {
            sim.tick(&[Default::default()], crate::sim::TICK);
            if sim.npcs[0].mind.as_ref().unwrap().pulled.is_some_and(|p| p.rounds >= 2) {
                break;
            }
        }
        assert!(sim.npcs[0].mind.as_ref().unwrap().pulled.is_some(), "he holds it");
        sim
    }

    // The gate is asked anew in the held thinks too, the reaction pause among it: with the difficulty's row (the pause
    // after its extra reaction) and without
    #[test]
    fn a_held_trigger_waits_the_reaction_pause_anew() {
        use crate::sim::brain::balance::{Balance, row};
        let late = Balance { notice: 0.0, reaction: 0.2, spread: 1.0, ..row(crate::mission::Difficulty::Medium) };
        for balance in [None, Some(late)] {
            let mut sim = holding_down(balance);
            let extra = balance.map_or(0.0, |b| b.reaction);
            let now = sim.time;
            sim.npcs[0].mind.as_mut().unwrap().on_target_since = now - extra;
            sim.tick(&[Default::default()], crate::sim::TICK);
            assert!(sim.npcs[0].mind.as_ref().unwrap().pulled.is_none(), "extra {extra}: held through the pause");
        }
    }

    // A change of stance starts the spread afresh under the held trigger: it stays down only within his own limit
    #[test]
    fn a_held_trigger_is_let_go_when_the_spread_starts_afresh_too_wide() {
        let mut sim = holding_down(None);
        sim.spread_by_gait = true;
        sim.tick(&[Default::default()], crate::sim::TICK);
        // 0.1 rad at 750 units: 75 across, over any man's limit and under 180
        sim.npcs[0].mind.as_mut().unwrap().aim.angle = 0.1;
        sim.npcs[0].stance = Some(Stance::Kneel);
        sim.tick(&[Default::default()], crate::sim::TICK);
        assert!(sim.npcs[0].mind.as_ref().unwrap().pulled.is_none(), "{:?}", sim.npcs[0].mind.as_ref().unwrap().pulled);
    }

    // With the spread by the way of moving a change of his man leaves the spread as it was: the first round is no tighter
    #[test]
    fn a_change_of_man_keeps_the_spread_of_that_moment_as_the_floor() {
        for by_gait in [true, false] {
            let mut sim = fighter(150.0, TeamMode::Defend, TeamPace::Normal, vec![], true);
            let mind = sim.npcs[0].mind.as_mut().unwrap();
            (mind.aim.angle, mind.on_target_since) = (0.1, 5.0);
            assert_eq!(mind.taken(Some(0), 5.0, crate::sim::TICK, by_gait).1, if by_gait { 0.1 } else { 0.0 });
        }
    }

    // His man gone, his ordinary fight goes on to where the fight began for its first three seconds
    #[test]
    fn a_man_goes_on_to_the_place_of_the_fight_he_has_lost() {
        let mut sim = fighter(400.0, TeamMode::Defend, TeamPace::Normal, vec![], true);
        let seen_at = sim.players[0].player.pos;
        shots_over(&mut sim, 1.0, |_| {});
        sim.players[0].player.pos = [0.0, 0.0, -100_000.0];
        let left = crate::sim::dist3(at(&sim), seen_at);
        shots_over(&mut sim, 1.5, |_| {});
        let now = crate::sim::dist3(at(&sim), seen_at);
        assert!(left - now > 150.0, "{left} {now}");
    }

    // ---- What he does when his man is gone (`lost_enemy_zones`) ----

    /// `fighter` on the move, with the rule `on`
    fn chaser(z: f32, mode: TeamMode, pace: TeamPace, route: Vec<Step>, on: bool) -> crate::sim::Sim {
        let mut sim = fighter(z, mode, pace, route, true);
        sim.lost_enemy_zones = on;
        sim
    }

    /// A game whose terrorist fights on the move, his man in sight from `lost_game`'s places
    fn investigator(on: bool) -> crate::sim::Sim {
        let mut sim = lost_game("Investigate", &[[0.0, 0.0, 300.0]], true);
        (sim.fight_on_the_move, sim.shared_targets, sim.spread_by_gait, sim.held_auto, sim.advance_retarget) = (true, true, true, true, true);
        sim.lost_enemy_zones = on;
        zone_over_seen(&mut sim);
        sim
    }

    /// How a lost fight went
    #[derive(Debug)]
    struct Lost {
        /// When the fight began, and when its step was gone
        began: f32,
        ended: Option<f32>,
        hidden: f32,
        /// How far he went while the step lasted, from a few ticks after the line broke
        moved: f32,
        /// Whether he began a motion at the end of it
        looked: bool,
    }

    /// The player stands where he is for `seen` seconds, then out of sight for `after`
    fn lose(sim: &mut crate::sim::Sim, seen: f32, after: f32) -> Lost {
        let mut began = None;
        for _ in 0..(seen / crate::sim::TICK).round() as usize {
            sim.tick(&[Default::default()], crate::sim::TICK);
            began = began.or(sim.npcs[0].mind.as_ref().unwrap().engaged_at.map(|e| e.1));
        }
        let hidden = sim.time;
        let to = HIDDEN;
        let (mut from, mut ended, mut moved, mut looked) = (None, None, 0.0_f32, false);
        for k in 0..(after / crate::sim::TICK).round() as usize {
            stand_at(sim, to, crate::sim::TICK, |_| {});
            let engaging = steps(sim, 0).iter().any(|s| matches!(s, HeardStep::EngageEnemy { .. }));
            if k == 3 {
                from = Some(at(sim));
            }
            if ended.is_none() {
                if let Some(from) = from.filter(|_| engaging) {
                    moved = moved.max(crate::sim::dist3(at(sim), from));
                }
                if !engaging && !sim.npcs[0].mind.as_ref().unwrap().engaged {
                    ended = Some(sim.time);
                    looked = sim.npcs[0].gesture.is_some_and(|(_, at)| at >= sim.time - 2.0 * crate::sim::TICK);
                }
            }
        }
        Lost { began: began.expect("he never fought"), ended, hidden, moved, looked }
    }

    // Within 3 s of the fight's start he stands till they are over; later the step ends at once. He never walks to where
    // it began, and gives no look at its end
    #[test]
    fn a_lost_man_ends_the_chase_3_seconds_into_the_fight_or_at_once() {
        for seen in [1.0, 5.0] {
            let mut sim = chaser(400.0, TeamMode::Defend, TeamPace::Normal, vec![], true);
            let lost = lose(&mut sim, seen, 6.0);
            let want = (lost.began + 3.0).max(lost.hidden);
            let ended = lost.ended.expect("the step never ended");
            assert!((ended - want).abs() < 4.0 * crate::sim::TICK, "seen {seen}: {lost:?}, wanted {want}");
            assert!(lost.moved < 5.0 && !lost.looked, "seen {seen}: {lost:?}");
        }
    }

    // ... and then an Investigate man in his zones goes to where he last saw him, not to where the fight began
    #[test]
    fn an_investigator_goes_to_the_last_place_he_saw_the_lost_man() {
        let last: V3 = [120.0, 0.0, -350.0];
        for seen in [1.0, 5.0] {
            let mut sim = investigator(true);
            stand_at(&mut sim, SEEN, seen - 0.39, |_| {});
            // (step by step, so it is one man he goes on seeing)
            for x in [last[0] / 3.0, last[0] * 2.0 / 3.0, last[0]] {
                stand_at(&mut sim, [x, 0.0, last[2]], 0.13, |_| {});
            }
            let hidden = sim.time;
            let mut went = None;
            for _ in 0..(6.0 / crate::sim::TICK) as usize {
                sim.players[0].player.pos = HIDDEN;
                for e in sim.tick(&[Default::default()], crate::sim::TICK) {
                    if let crate::sim::Event::Log(l) = e {
                        if went.is_none() && l.contains("reacts to") {
                            went = Some((l, sim.time - hidden));
                        }
                    }
                }
            }
            let (line, after) = went.expect("he never went to see");
            assert!(line.contains("reacts to (120, 0, -350)") && line.ends_with("Investigate"), "seen {seen}: {line}");
            assert!(after < (3.0 - seen).max(0.0) + 0.3, "seen {seen}: {after} after");
        }
    }

    // The place he goes to see is where he knows the man was, not where the man is now: only there he turns to him
    #[test]
    fn a_man_who_goes_to_see_goes_to_the_place_he_knows() {
        let (place, live): (V3, V3) = ([450.0, 0.0, 0.0], [0.0, 0.0, -450.0]);
        for on in [true, false] {
            let mut sim = investigator(on);
            sim.players[0].player.pos = live;
            sim.npcs[0].mind.as_mut().unwrap().heard_steps = vec![HeardStep::Investigate { at: place, who: Some(0), last_test: f32::NEG_INFINITY, asked: false, slot: (SlotType::Seen, 3, 0.0) }];
            sim.players[0].player.pos = live;
            let mut ev = Vec::new();
            sim.time += crate::sim::TICK;
            sim.npcs[0].mind.as_mut().unwrap().sight = 1.0;
            sim.terrorists(crate::sim::TICK, &[], &mut ev);
            let there = ev.iter().find_map(|e| match e {
                crate::sim::Event::Log(l) if l.contains("is there to see") => Some(l.clone()),
                _ => None,
            });
            let want = if on { "(450, 0, 0)" } else { "(0, 0, -450)" };
            assert!(there.as_ref().is_some_and(|l| l.ends_with(want)), "rule {on}: {there:?}");
            assert!(matches!(steps(&sim, 0).last(), Some(HeardStep::Wait { face: Some(f), .. }) if *f == live), "rule {on}: {:?}", steps(&sim, 0));
        }
    }

    // ... a Defend team goes to cover
    #[test]
    fn a_defender_goes_to_cover_from_a_lost_man() {
        for seen in [1.0, 5.0] {
            let mut sim = chaser(400.0, TeamMode::Defend, TeamPace::Normal, vec![], true);
            let lost = lose(&mut sim, seen, 6.0);
            let ended = lost.ended.expect("the step never ended");
            assert!(ended - lost.began < seen.max(3.0) + 0.3, "{lost:?}");
            assert!(matches!(top(&sim, 0), Some("cover" | "hold")), "seen {seen}: {:?}", steps(&sim, 0));
        }
    }

    // ... an Advance man goes on with his plan
    #[test]
    fn an_advancing_man_goes_on_with_his_plan_after_a_lost_man() {
        for on in [true, false] {
            let mut sim = chaser(400.0, TeamMode::Advance, TeamPace::Normal, vec![Step::Move([400.0, 0.0, 400.0])], on);
            sim.players[0].active = false;
            let since = sim.time;
            sim.npcs[0].mind.as_mut().unwrap().heard_steps = vec![HeardStep::EngageEnemy { at: [-400.0, 0.0, 400.0], since, looked: None, asked: false, way: false }];
            shots_over(&mut sim, 2.5, |_| {});
            let during = at(&sim)[0];
            shots_over(&mut sim, 4.0, |_| {});
            if on {
                assert!(during.abs() < 5.0 && at(&sim)[0] > 100.0, "{during} then {:?}", at(&sim));
            } else {
                assert!(during < -5.0, "with the rule off he runs for the place: {during}");
            }
        }
    }

    // Advancing at Cautious with nothing left of the plan he goes for the enemy, as at Normal and Blitz
    #[test]
    fn a_cautious_advance_with_no_plan_left_goes_for_the_enemy() {
        for (on, route, engages) in [(true, vec![], true), (false, vec![], false), (true, vec![Step::Move([400.0, 0.0, 400.0])], false)] {
            let left = !route.is_empty();
            let mut sim = chaser(400.0, TeamMode::Advance, TeamPace::Cautious, route, on);
            let mut fought = false;
            shots_over(&mut sim, 1.0, |s| fought |= s.npcs[0].mind.as_ref().unwrap().engaged);
            assert_eq!(fought, engages, "rule {on}, step left {left}");
        }
    }

    /// A guard with no plan left, across the room from a place he goes after from his cover (further than 3 s of running),
    /// no cover point to peek from
    fn from_cover(on: bool) -> (crate::sim::Sim, V3) {
        let man: V3 = [-450.0, 0.0, 450.0];
        let to: V3 = [450.0, 0.0, -450.0];
        let mut sim = reactors("Defend", &[man], true);
        sim.lost_enemy_zones = on;
        let now = sim.time;
        sim.npcs[0].mind.as_mut().unwrap().heard_steps = vec![HeardStep::EngageFromCover { at: to, peek: original_ai::Peek::Start, since: now }];
        (sim, to)
    }

    // Going after an enemy from his cover he runs until he is within 200 of the place, whatever is left of his plan
    // and however long it has been
    #[test]
    fn a_man_who_goes_after_an_enemy_from_his_cover_arrives() {
        // With no point to peek from the step he goes on with has a way of its own
        let (mut sim, _) = from_cover(true);
        react_for(&mut sim, crate::sim::TICK, crate::sim::TICK, |_| {});
        assert!(matches!(steps(&sim, 0).last(), Some(HeardStep::EngageEnemy { way: true, .. })), "{:?}", steps(&sim, 0));
        for on in [true, false] {
            let (mut sim, to) = from_cover(on);
            let since = sim.time - 10.0;
            sim.npcs[0].mind.as_mut().unwrap().heard_steps = vec![HeardStep::EngageEnemy { at: to, since, looked: None, asked: false, way: true }];
            react_for(&mut sim, 20.0, crate::sim::TICK, |_| {});
            let left = crate::sim::dist3(at(&sim), to);
            assert_eq!(left < original_ai::ENGAGE_NEAR, on, "rule {on}: {left} off");
            assert!(steps(&sim, 0).iter().all(|s| !matches!(s, HeardStep::EngageEnemy { .. })), "{:?}", steps(&sim, 0));
        }
    }

    // The way it has of its own stays with it through a fight
    #[test]
    fn a_fight_on_the_way_does_not_cost_him_the_way() {
        let mut sim = chaser(400.0, TeamMode::Defend, TeamPace::Normal, vec![], true);
        let since = sim.time;
        let to: V3 = [-450.0, 0.0, 450.0];
        sim.npcs[0].mind.as_mut().unwrap().heard_steps = vec![HeardStep::EngageEnemy { at: to, since, looked: None, asked: false, way: true }];
        shots_over(&mut sim, 1.0, |_| {});
        assert!(sim.npcs[0].mind.as_ref().unwrap().engaged);
        let before = crate::sim::dist3(at(&sim), to);
        stand_at(&mut sim, [0.0, 0.0, -100_000.0], 6.0, |_| {});
        let now = crate::sim::dist3(at(&sim), to);
        assert!(now < original_ai::ENGAGE_NEAR, "{before} off, then {now}");
    }

    // With the Elite balance's time to notice the 3 s still run from the start of the fight
    #[test]
    fn the_elite_balance_leaves_the_3_seconds_from_the_start_of_the_fight() {
        use crate::sim::brain::balance::row;
        for balance in [None, Some(row(crate::mission::Difficulty::Easy))] {
            let mut sim = chaser(400.0, TeamMode::Defend, TeamPace::Normal, vec![], true);
            sim.elite_balance = balance;
            let lost = lose(&mut sim, 2.0, 5.0);
            let ended = lost.ended.expect("the step never ended");
            assert!((ended - lost.began - 3.0).abs() < 4.0 * crate::sim::TICK, "{balance:?}: {lost:?}");
        }
    }

    // ---- A zone trigger goes by the team's own men (`lost_enemy_zones`) ----

    /// The guards of `reactors` in the teams `teams`, each with a trigger plan `when`, the zone 9 being the room of `SEEN`;
    /// none sees anyone
    fn triggered(teams: &[usize], when: Condition, on: bool) -> crate::sim::Sim {
        let places: Vec<V3> = (0..teams.len()).map(|k| [200.0 * k as f32, 0.0, 300.0]).collect();
        let mut sim = reactors("Defend", &places, false);
        sim.original_terrorists = true;
        sim.lost_enemy_zones = on;
        let room = sim.visibility.player_rooms(&sim.level, SEEN, None);
        let reaction = Reaction { name: "turn".into(), priority: 0, only: false, when: vec![when], plan: Plan::default() };
        let orders = Rc::new(Orders { reactions: vec![reaction], zones: [(9, room)].into_iter().collect(), ..Orders::default() });
        for (n, &team) in sim.npcs.iter_mut().zip(teams) {
            let mut mind = n.mind.take().unwrap().with_orders(team, orders.clone());
            mind.sight = 1.0;
            n.mind = Some(mind);
        }
        sim
    }

    fn turned_to(sim: &crate::sim::Sim) -> Vec<bool> {
        sim.npcs.iter().map(|n| n.mind.as_ref().unwrap().active.is_some()).collect()
    }

    /// Guard `i` remembers a `sign` of `who` at `at`
    fn knows(sim: &mut crate::sim::Sim, i: usize, sign: Sign, who: Option<usize>, at: V3) {
        let now = sim.time;
        sim.npcs[i].mind.as_mut().unwrap().known.push(Known::of(sign, who, at, now));
    }

    #[test]
    fn a_threat_in_a_zone_is_one_that_a_man_of_the_plans_own_team_knows_of() {
        for on in [true, false] {
            let mut sim = triggered(&[0, 1], Condition::ThreatInZone(9), on);
            knows(&mut sim, 0, Sign::Heard, None, SEEN);
            react_for(&mut sim, 2.0 * crate::sim::TICK, crate::sim::TICK, |_| {});
            assert_eq!(turned_to(&sim), vec![true, !on], "rule {on}");
        }
    }

    // The man seen counts where he is now, not where he was seen
    #[test]
    fn a_man_who_was_seen_counts_in_the_zone_he_is_in_now() {
        let outside: V3 = [0.0, 0.0, -100_000.0];
        for on in [true, false] {
            for (seen_at, now_at, goes) in [(outside, SEEN, on), (SEEN, outside, !on)] {
                let mut sim = triggered(&[0], Condition::ThreatInZone(9), on);
                sim.players[0].active = true;
                sim.players[0].player.pos = now_at;
                knows(&mut sim, 0, Sign::Seen, Some(0), seen_at);
                react_for(&mut sim, 2.0 * crate::sim::TICK, crate::sim::TICK, |_| {});
                assert_eq!(turned_to(&sim), vec![goes], "rule {on}, seen at {seen_at:?}");
            }
        }
    }

    // One who has given up goes on counting with what he was sure of, but not with what he heard just then
    #[test]
    fn what_a_man_who_gave_up_was_sure_of_counts_for_his_team() {
        for on in [true, false] {
            for when in [Condition::DeadlyThreat, Condition::GloballyAware, Condition::ThreatInZone(9)] {
                let mut sim = triggered(&[0, 0], when.clone(), on);
                knows(&mut sim, 0, Sign::Heard, None, SEEN);
                let m = sim.npcs[0].mind.as_mut().unwrap();
                (m.threat, m.awareness, m.spent) = (Threat::Deadly, 2, Some(Spent::Surrendered));
                react_for(&mut sim, 2.0 * crate::sim::TICK, crate::sim::TICK, |_| {});
                assert_eq!(turned_to(&sim), vec![false, on], "rule {on}, {when:?}");
            }
            let mut sim = triggered(&[0, 0], Condition::Sound("gunfire".into()), on);
            let m = sim.npcs[0].mind.as_mut().unwrap();
            (m.sounds, m.heard_kinds, m.spent) = (kind::named("gunfire"), hearing::Kind::named("gunfire"), Some(Spent::Surrendered));
            react_for(&mut sim, 2.0 * crate::sim::TICK, crate::sim::TICK, |_| {});
            assert_eq!(turned_to(&sim), vec![false, false], "rule {on}");
        }
    }

    // ---- Found by the review of the rules above ----

    // Another man who asks for a way every tick takes the one search there is; the man going after a threat from his
    // cover still gets his way, and arrives
    #[test]
    fn a_way_after_a_threat_is_not_waited_for_for_ever() {
        let (hog, man, to): (V3, V3, V3) = ([400.0, 0.0, 400.0], [-450.0, 0.0, 450.0], [450.0, 0.0, -450.0]);
        let mut sim = reactors("Defend", &[hog, man], true);
        sim.lost_enemy_zones = true;
        let since = sim.time;
        sim.npcs[1].mind.as_mut().unwrap().heard_steps = vec![HeardStep::EngageEnemy { at: to, since, looked: None, asked: false, way: true }];
        while sim.time < since + 20.0 {
            sim.npcs[0].mind.as_mut().unwrap().patrol = vec![Patrol::MoveTo { to: [0.0, 0.0, -100_000.0], asked: false, found: false }];
            sim.time += crate::sim::TICK;
            sim.terrorists(crate::sim::TICK, &[], &mut Vec::new());
        }
        let p = sim.npcs[1].pos;
        let left = crate::sim::dist3([p[0], sim.npcs[1].floor, p[2]], to);
        assert!(left < original_ai::ENGAGE_NEAR, "{left} off, {:?}", steps(&sim, 1));
        assert!(steps(&sim, 1).is_empty(), "{:?}", steps(&sim, 1));
    }

    // Stopping at a new area he keeps the way he had, and goes on by it after: no new way is asked, which might lead
    // back over the border he has just crossed
    #[test]
    fn a_patrol_keeps_its_way_over_the_stop_at_a_new_area() {
        let mut sim = patroller(START, vec![Step::PatrolZones], &[], box_sht(&WEST, &EAST, Vec::new(), Vec::new()));
        (sim.walk_sweep, sim.lost_enemy_zones) = (true, true);
        let (mut held, mut kept, mut seen) = (None::<V3>, 0, 0);
        patrol_for(&mut sim, 60.0, |s, _| {
            let stack = patrol(s);
            match (stack.last(), stack.len().checked_sub(2).map(|k| stack[k])) {
                (Some(Patrol::Wait { .. }), Some(Patrol::MoveTo { to, asked, .. })) if held.is_none() && asked => {
                    (held, seen) = (Some(to), seen + 1);
                }
                (Some(Patrol::Wait { .. }), Some(Patrol::MoveTo { asked: false, .. })) => {
                    panic!("the way is dropped for the stop, at {}", s.time);
                }
                (Some(&Patrol::MoveTo { to, asked, .. }), _) if held == Some(to) => {
                    assert!(asked, "asked again at {}", s.time);
                    let way = &s.npcs[0].mind.as_ref().unwrap().path;
                    assert!(!way.is_empty(), "no way at {}", s.time);
                    (held, kept) = (None, kept + 1);
                }
                _ => {}
            }
        });
        assert!(seen >= 1 && kept >= 1, "{seen} stops, {kept} gone on");
    }

    // A man with nothing left to fire who gives up at the first sight has seen the man all the same: he is sure of a
    // deadly threat and alert, and so is his team
    #[test]
    fn a_man_who_gives_up_at_the_first_sight_has_still_seen_the_man() {
        for on in [true, false] {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            (sim.hostage_surrender, sim.original_brain, sim.original_terrorists) = (true, true, true);
            (sim.original_hearing, sim.heard_reaction, sim.lost_enemy_zones) = (true, true, on);
            let mut mate = sim.npcs[0].clone();
            (mate.pos, mate.yaw) = ([400.0, 0.0, 450.0], 0.0);
            mate.mind.as_mut().unwrap().member = 1;
            sim.npcs.push(mate);
            let m = sim.npcs[0].mind.as_mut().unwrap();
            (m.ammo, m.magazines, m.frags, m.flashes) = (0, 0, 0, 0);
            react_for(&mut sim, 1.0, crate::sim::TICK, |_| {});
            assert!(sim.npcs[0].surrendered(), "rule {on}");
            let (m, mate) = (sim.npcs[0].mind.as_ref().unwrap(), sim.npcs[1].mind.as_ref().unwrap());
            assert_eq!(m.threat == Threat::Deadly, on, "rule {on}: {:?}", m.threat);
            assert_eq!((m.awareness, mate.awareness) == (2, 2), on, "rule {on}: {} {}", m.awareness, mate.awareness);
        }
    }

    // A man who gave up goes on counting a man he saw where his body lies, and not at all once that player has left
    #[test]
    fn a_dead_man_counts_where_his_body_lies_and_a_player_who_left_not_at_all() {
        let outside: V3 = [0.0, 0.0, -100_000.0];
        for (left, goes) in [(false, true), (true, false)] {
            let mut sim = triggered(&[0, 0], Condition::ThreatInZone(9), true);
            sim.npcs[1].mind.as_mut().unwrap().spent = Some(Spent::Surrendered);
            knows(&mut sim, 1, Sign::Seen, Some(0), if left { SEEN } else { outside });
            sim.players[0].active = !left;
            sim.players[0].respawn_at = Some(1.0e9);
            sim.players[0].player.pos = SEEN;
            react_for(&mut sim, 2.0 * crate::sim::TICK, crate::sim::TICK, |_| {});
            assert_eq!(turned_to(&sim)[0], goes, "left {left}");
        }
    }

    // A player who takes a slot another had is a new man: nothing remembered of the last one is of him
    #[test]
    fn a_player_who_takes_a_used_slot_is_not_the_man_remembered() {
        for (on, by_slot) in [(true, false), (true, true), (false, false)] {
            let mut sim = reactors("Defend", &[[0.0, 0.0, 300.0]], true);
            sim.lost_enemy_zones = on;
            knows(&mut sim, 0, Sign::Seen, Some(0), SEEN);
            knows(&mut sim, 0, Sign::Heard, None, SEEN);
            let m = sim.npcs[0].mind.as_mut().unwrap();
            (m.target, m.in_list, m.held_over) = (Some(0), Some(0), Some(0));
            sim.players[0].active = false;
            if by_slot {
                sim.activate_slot(0, SEEN);
            } else {
                assert_eq!(sim.add_player(SEEN), Some(0));
            }
            let known: Vec<Option<usize>> = sim.npcs[0].mind.as_ref().unwrap().known.iter().map(|k| k.who).collect();
            assert_eq!(known, if on { vec![None] } else { vec![Some(0), None] }, "rule {on}, by slot {by_slot}");
            let m = sim.npcs[0].mind.as_ref().unwrap();
            assert_eq!((m.target, m.in_list, m.held_over), if on { (None, None, None) } else { (Some(0), Some(0), Some(0)) }, "rule {on}, by slot {by_slot}");
        }
    }

    // Something else that takes over a patrol during its stop at a new area, or a flash that blinds him there, drops the
    // way put by: after it he asks for a way to the same point again, from where he then stands
    #[test]
    fn a_patrol_taken_over_at_its_stop_asks_for_its_way_again() {
        let to: V3 = [300.0, 0.0, 300.0];
        for flashed in [false, true] {
            let mut sim = reactors("Defend", &[[0.0, 0.0, 300.0]], true);
            (sim.lost_enemy_zones, sim.stun_reaction, sim.effective_flashes) = (true, true, true);
            let m = sim.npcs[0].mind.as_mut().unwrap();
            m.patrol = vec![Patrol::MoveTo { to, asked: true, found: false }, Patrol::Wait { until: 1.0e9, glance_at: 1.0e9 }];
            m.kept_way = vec![(to, None)];
            if flashed {
                m.stunned_until = 1.0e9;
                sim.terrorists(crate::sim::TICK, &[], &mut Vec::new());
            } else {
                patrol_lost_way(m);
            }
            let m = sim.npcs[0].mind.as_ref().unwrap();
            assert!(m.kept_way.is_empty(), "flashed {flashed}");
            assert!(matches!(m.patrol[0], Patrol::MoveTo { asked: false, .. }), "flashed {flashed}: {:?}", m.patrol);
        }
    }

    // A man who gives up in the one tick he has past the break of the line has not seen the man anew: he remembers him
    // where he last saw him
    #[test]
    fn a_man_who_gives_up_past_the_line_keeps_the_last_real_sight() {
        let mut sim = fighter(150.0, TeamMode::Defend, TeamPace::Normal, vec![], true);
        (sim.hostage_surrender, sim.original_terrorists, sim.lost_enemy_zones) = (true, true, true);
        for _ in 0..30 {
            sim.tick(&[Default::default()], crate::sim::TICK);
        }
        let away: V3 = [0.0, 0.0, -100_000.0];
        sim.players[0].player.pos = away;
        let m = sim.npcs[0].mind.as_mut().unwrap();
        (m.ammo, m.magazines, m.frags, m.flashes) = (0, 0, 0, 0);
        sim.tick(&[Default::default()], crate::sim::TICK);
        assert!(sim.npcs[0].surrendered());
        let known = &sim.npcs[0].mind.as_ref().unwrap().known;
        assert!(known.iter().any(|k| k.who == Some(0)) && known.iter().all(|k| k.at[2] > -10_000.0), "{known:?}");
    }

    /// The demo room with two rooms more that overlap round (0, 150, 0), room 3 the smaller
    fn overlapping_rooms() -> crate::sim::Sim {
        let mut map = crate::demo::map();
        for (id, volume) in [(2, [-500.0, 0.0, -400.0, 500.0, 300.0, 300.0]), (3, [-500.0, 0.0, -100.0, 500.0, 300.0, 150.0])] {
            let mut room = map.rooms.rooms[0].clone();
            (room.section_id, room.section_name) = (id, id.to_string());
            for b in room.sherman_levels.iter_mut().flat_map(|l| &mut l.tm_with_aabb) {
                b.aabb = volume;
            }
            map.rooms.rooms.push(room);
        }
        let level = Rc::new(map);
        let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = crate::sim::Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 150.0, 0.0]);
        sim
    }

    // A man is in one room, and so is a sound: where rooms overlap, only that one's zone counts
    #[test]
    fn a_threat_is_in_the_zone_of_one_room_where_rooms_overlap() {
        let inside: V3 = [0.0, 150.0, 0.0];
        for (sign, who, zone, on, goes) in [
            (Sign::Seen, Some(0), 2, true, false), (Sign::Seen, Some(0), 3, true, true), (Sign::Seen, Some(0), 2, false, true),
            (Sign::Heard, None, 2, true, false), (Sign::Heard, None, 3, true, true), (Sign::Heard, None, 2, false, true),
        ] {
            let mut sim = overlapping_rooms();
            (sim.original_hearing, sim.heard_reaction, sim.original_terrorists, sim.lost_enemy_zones) = (true, true, true, on);
            sim.players[0].player.pos = inside;
            let reaction = Reaction { name: "turn".into(), priority: 0, only: false, when: vec![Condition::ThreatInZone(9)], plan: Plan::default() };
            let orders = Rc::new(Orders { reactions: vec![reaction], zones: [(9, vec![zone])].into_iter().collect(), ..Orders::default() });
            let mind = Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3).with_orders(0, orders);
            sim.npcs.push(crate::sim::characters::Npc { pos: [0.0, 0.0, 120.0], floor: 0.0, yaw: 0.0, stance: Some(Stance::Stand), mind: Some(mind), ..Default::default() });
            knows(&mut sim, 0, sign, who, inside);
            sim.time += crate::sim::TICK;
            sim.terrorists(crate::sim::TICK, &[], &mut Vec::new());
            assert_eq!(turned_to(&sim), vec![goes], "{sign:?} zone {zone}, rule {on}");
        }
    }

    // The lost-enemy step waits for a look he is giving, and for no other motion
    #[test]
    fn the_lost_enemy_step_waits_for_a_look_only() {
        for (motion, waits) in [("tia_3", true), ("thwu_bf", false)] {
            let mut sim = reactors("Defend", &[[0.0, 0.0, 300.0]], true);
            sim.lost_enemy_zones = true;
            let Some(chars) = crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
            sim.characters = Some(chars);
            sim.time = 10.0;
            sim.npcs[0].mind.as_mut().unwrap().heard_steps = vec![HeardStep::EngageEnemy { at: SEEN, since: 6.0, looked: None, asked: false, way: false }];
            sim.npcs[0].gesture = Some((motion, sim.time));
            react_for(&mut sim, crate::sim::TICK, crate::sim::TICK, |_| {});
            assert!(sim.gesturing(0, sim.time), "{motion} is playing");
            let there = steps(&sim, 0).iter().any(|s| matches!(s, HeardStep::EngageEnemy { .. }));
            assert_eq!(there, waits, "{motion}");
        }
    }

    // With bit 80 off a lost fight and a patrol go as they did before it: he stays on his step and looks, and a patrol
    // crosses into the next area without a stop
    #[test]
    fn with_the_rule_off_a_lost_fight_and_a_patrol_run_as_before() {
        let mut sim = chaser(400.0, TeamMode::Defend, TeamPace::Normal, vec![], false);
        let lost = lose(&mut sim, 1.0, 6.0);
        let ended = lost.ended.expect("the step never ended");
        assert!(lost.looked, "no look at its end: {lost:?}");
        assert!(ended > lost.hidden && lost.moved > 100.0, "he runs to where the fight began: {lost:?}");
        let (crossed, stopped) = crossings(false, Vec::new());
        assert!(crossed >= 2 && stopped == 0, "{crossed} crossings, {stopped} stops");
    }

    // ---- An area patrol stops at a new area (`lost_enemy_zones`) ----

    /// For 60 s: the times a patroller walked into the other half of the box room, and how many of those began a wait
    fn crossings(on: bool, walls: Vec<crate::sht::Wall>) -> (usize, usize) {
        let mut sim = patroller(START, vec![Step::PatrolZones], &[], box_sht(&WEST, &EAST, Vec::new(), walls));
        (sim.walk_sweep, sim.lost_enemy_zones) = (true, on);
        let (mut was, mut crossed, mut stopped) = (at(&sim)[0] > 0.0, 0, 0);
        let mut pending = None;
        patrol_for(&mut sim, 60.0, |s, _| {
            let east = at(s)[0] > 0.0;
            let wait = match patrol(s).last() {
                Some(&Patrol::Wait { until, .. }) => Some(until),
                _ => None,
            };
            if east != was {
                was = east;
                crossed += 1;
                pending = Some(s.time);
            }
            if let (Some(t), Some(until)) = (pending, wait) {
                if (until - t - 2.5).abs() < 3.0 * crate::sim::TICK {
                    stopped += 1;
                }
                pending = None;
            }
            if pending.is_some_and(|t| s.time - t > 2.0 * crate::sim::TICK) {
                pending = None;
            }
        });
        (crossed, stopped)
    }

    #[test]
    fn a_patrol_that_walks_straight_into_another_area_stops_there() {
        let (crossed, stopped) = crossings(true, Vec::new());
        assert!(crossed >= 2 && stopped == crossed, "{crossed} crossings, {stopped} stops");
        let (crossed, stopped) = crossings(false, Vec::new());
        assert!(crossed >= 2 && stopped == 0, "{crossed} crossings, {stopped} stops with the rule off");
    }

    // By a found path, the straight way being blocked, he does not
    #[test]
    fn a_patrol_on_a_found_path_does_not_stop_at_a_new_area() {
        let wall = crate::sht::Wall { flags: 0, bottom: 0.0, top: 300.0, from: [-10.0, -500.0], to: [-10.0, 500.0], normal: [1.0, 0.0] };
        let (crossed, stopped) = crossings(true, vec![wall]);
        assert!(crossed >= 2 && stopped == 0, "{crossed} crossings, {stopped} stops");
    }

    // With the other brain the gun still has to come up
    #[test]
    fn with_the_other_brain_a_leaning_man_still_raises_his_gun() {
        let first = |rule: bool| {
            let mut sim = fighter(50.0, TeamMode::Defend, TeamPace::Normal, vec![], rule);
            sim.original_brain = false;
            let mut chars = crate::sim::characters::limb_tests::puppet(&[("rmt_llup", 60), ("rmt_slup", 60)]);
            chars.weapons.push(("test.wpn".to_string(), crate::weapon::parse(RIFLE).unwrap()));
            (chars.arm_sets, chars.weapon_arms) = (Vec::new(), vec![0]);
            sim.characters = Some(chars);
            sim.npcs[0].weapon = Some(0);
            sim.npcs[0].stance = Some(Stance::Lean);
            shots_over(&mut sim, 8.0, |_| {}).first().copied()
        };
        assert_eq!(first(true), first(false));
        assert!(first(false).is_some_and(|t| t >= 2.0), "{:?}", first(false));
    }

    // ---- A team follows its leader (`team_follow`) ----

    /// A team of the plan `route` at `places`, one man each, with no one in sight and the rule `on`
    fn file_of(places: &[V3], route: Vec<Step>, on: bool) -> crate::sim::Sim {
        let mut sim = with_plan(places[0], route, Roe::Advance, &[]);
        sim.team_follow = on;
        sim.players[0].active = false;
        let template = sim.npcs[0].clone();
        let orders = template.mind.as_ref().unwrap().orders.clone();
        sim.npcs.clear();
        for (k, &at) in places.iter().enumerate() {
            let mut mind = template.mind.clone().unwrap().with_orders(0, orders.clone());
            mind.member = k;
            sim.npcs.push(crate::sim::characters::Npc { pos: at, floor: at[1], mind: Some(mind), ..template.clone() });
        }
        sim
    }

    fn feet_of(sim: &crate::sim::Sim, i: usize) -> V3 {
        [sim.npcs[i].pos[0], sim.npcs[i].floor, sim.npcs[i].pos[2]]
    }

    fn step_of(sim: &crate::sim::Sim, i: usize) -> usize {
        sim.npcs[i].mind.as_ref().unwrap().step
    }

    fn gap(sim: &crate::sim::Sim, a: usize, b: usize) -> f32 {
        let (a, b) = (feet_of(sim, a), feet_of(sim, b));
        (a[0] - b[0]).hypot(a[2] - b[2])
    }

    const FILE: [V3; 3] = [[-300.0, 0.0, 300.0], [-360.0, 0.0, 300.0], [-420.0, 0.0, 300.0]];

    #[test]
    fn only_the_leader_walks_the_plan_and_each_man_follows_the_one_in_front() {
        let route = vec![Step::Move([350.0, 0.0, 300.0]), Step::Move([350.0, 0.0, -100.0])];
        let mut sim = file_of(&FILE, route.clone(), true);
        away(&mut sim, 20.0);
        assert!(crate::sim::dist3(feet_of(&sim, 0), [350.0, 0.0, -100.0]) <= 31.0, "{:?}", feet_of(&sim, 0));
        assert_eq!((step_of(&sim, 0), step_of(&sim, 1), step_of(&sim, 2)), (2, 0, 0));
        // Behind him, stopped within 120 of the man in front, or at the spot beside him
        for k in [1, 2] {
            // (his spot is 120 aside of the man in front for the first, 240 for the second, and he stops within 120 of it)
            assert!(gap(&sim, k, k - 1) <= 365.0 && gap(&sim, k, 0) > 40.0, "man {k}: {} from the man in front", gap(&sim, k, k - 1));
            assert!(!sim.npcs[k].walking, "man {k} still walks");
        }
        // Without the rule each walks the whole plan himself
        let mut sim = file_of(&FILE, route, false);
        away(&mut sim, 20.0);
        assert_eq!((step_of(&sim, 1), step_of(&sim, 2)), (2, 2));
    }

    #[test]
    fn the_next_man_takes_the_rest_of_the_plan_when_the_leader_falls_or_gives_up() {
        let route = vec![Step::Move([0.0, 0.0, 300.0]), Step::Move([0.0, 0.0, -300.0]), Step::Move([350.0, 0.0, -300.0])];
        for gives_up in [false, true] {
            let mut sim = file_of(&FILE, route.clone(), true);
            // Men go round one another, as in a game
            sim.human_collision = true;
            away(&mut sim, 2.0);
            assert_eq!(step_of(&sim, 0), 1, "the leader is on his second point");
            if gives_up {
                sim.npcs[0].mind.as_mut().unwrap().spent = Some(Spent::Surrendered);
            } else {
                sim.npcs[0].health.hp = 0.0;
                sim.npcs[0].health.state = crate::combat::NpcState::Dead { motion: "x", start: 0.0 };
            }
            away(&mut sim, 20.0);
            assert!(crate::sim::dist3(feet_of(&sim, 1), [350.0, 0.0, -300.0]) <= 31.0, "gives up {gives_up}: {:?}", feet_of(&sim, 1));
            assert_eq!(step_of(&sim, 1), 3, "from the step the leader was on");
            assert_eq!(step_of(&sim, 2), 0, "the third follows still");
            assert!(gap(&sim, 2, 1) <= 245.0, "gives up {gives_up}: {} {:?} {:?} walking {} {:?}", gap(&sim, 2, 1), feet_of(&sim, 2), sim.npcs[2].mind.as_ref().map(|m| (m.following, m.errand, m.path.len(), m.fol.side)), sim.npcs[2].walking, sim.npcs[2].health.state);
        }
    }

    #[test]
    fn a_plan_set_off_by_a_trigger_is_the_leaders_too() {
        let mut sim = file_of(&FILE, Vec::new(), true);
        let turn = Reaction { name: "go".to_string(), priority: 1, only: false, when: vec![Condition::Time(1.0)], plan: Plan { roe: Roe::Advance, route: vec![Step::Move([350.0, 0.0, 0.0])], ..Plan::default() } };
        let orders = Rc::new(Orders { reactions: vec![turn], ..Orders::default() });
        for n in &mut sim.npcs {
            let m = n.mind.take().unwrap();
            let k = m.member;
            let mut m = m.with_orders(0, orders.clone());
            m.member = k;
            n.mind = Some(m);
        }
        away(&mut sim, 15.0);
        assert!(crate::sim::dist3(feet_of(&sim, 0), [350.0, 0.0, 0.0]) <= 31.0, "{:?}", feet_of(&sim, 0));
        assert_eq!((step_of(&sim, 0), step_of(&sim, 1)), (1, 0));
        assert!(gap(&sim, 1, 0) <= 245.0 && gap(&sim, 1, 0) > 40.0, "{}", gap(&sim, 1, 0));
    }

    #[test]
    fn a_follower_runs_beyond_400_and_stops_near_the_man_in_front() {
        let mut sim = file_of(&[[350.0, 0.0, 300.0], [-350.0, 0.0, 300.0]], Vec::new(), true);
        away(&mut sim, 0.1);
        assert!(sim.npcs[1].walking && sim.npcs[1].gait == Gait::Run, "{:?}", sim.npcs[1].gait);
        away(&mut sim, 10.0);
        assert!(!sim.npcs[1].walking && gap(&sim, 1, 0) <= 245.0, "{}", gap(&sim, 1, 0));
        // Under 400 behind he walks
        let mut sim = file_of(&[[100.0, 0.0, 300.0], [-200.0, 0.0, 300.0]], Vec::new(), true);
        away(&mut sim, 0.1);
        assert!(sim.npcs[1].walking && sim.npcs[1].gait == Gait::Walk, "{:?}", sim.npcs[1].gait);
    }

    // Behind a man who runs a terrorist runs however near, and without the rule by the distance alone; behind one who walks
    // he walks
    #[test]
    fn a_terrorist_behind_a_running_man_runs_and_an_older_recording_does_not() {
        for (rule, gait, runs) in [(true, Gait::Run, true), (false, Gait::Run, false), (true, Gait::Walk, false)] {
            let mut sim = file_of(&[[100.0, 0.0, 300.0], [-200.0, 0.0, 300.0]], Vec::new(), true);
            sim.followers_run = rule;
            (sim.npcs[0].walking, sim.npcs[0].gait) = (true, gait);
            let files = sim.terrorist_files();
            let file = files.values().next().unwrap().clone();
            let mut mind = sim.npcs[1].mind.take().unwrap();
            (mind.following, mind.fol.following) = (Some(0), Some(0));
            let rooms = sim.visibility.player_rooms(&sim.level, feet_of(&sim, 1), None);
            sim.follow_tick(1, &mut mind, &file, &rooms, &mut 1);
            assert_eq!(mind.gait, if runs { Gait::Run } else { Gait::Walk }, "rule {rule}, leader {gait:?}");
        }
    }

    // A shipped mission with a team of two or more that walks a way: the leader walks it and his men walk behind him
    #[test]
    fn a_shipped_missions_team_walks_behind_its_leader() {
        let (map, mission) = ("data/map/cr03/cr03.map", "data/mission/CR03_DEFMed.mdf");
        if ![map, mission].iter().all(|p| std::path::Path::new(p).exists()) {
            return;
        }
        let setup = crate::net::proto::Setup { map: map.into(), mission: Some(mission.into()), model: "data/character/team_hrt/blue_M_a.CRP".into(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        assert!(sim.team_follow, "a live game has the rule");
        let files = sim.terrorist_files();
        let file = files.values().filter(|f| f.len() >= 2)
            .filter(|f| sim.npcs[f[0]].mind.as_ref().is_some_and(|m| m.orders.plan.route.iter().filter(|s| matches!(s, Step::Move(_))).count() >= 2))
            .min_by_key(|f| f[0]).expect("a team of two that walks").clone();
        let from: Vec<V3> = file.iter().map(|&k| feet_of(&sim, k)).collect();
        away(&mut sim, 60.0);
        let walked: Vec<f32> = file.iter().zip(&from).map(|(&k, &a)| crate::sim::dist3(a, feet_of(&sim, k))).collect();
        let at: Vec<V3> = file.iter().map(|&k| feet_of(&sim, k)).collect();
        println!("steps {:?} walked {walked:?} at {at:?}", file.iter().map(|&k| step_of(&sim, k)).collect::<Vec<_>>());
        assert!(step_of(&sim, file[0]) > 0 && walked[0] > 300.0, "the leader did not walk: {walked:?}");
        for k in 1..file.len() {
            assert_eq!(step_of(&sim, file[k]), 0, "man {k} has steps of his own");
            assert!(gap(&sim, file[k], file[k - 1]) <= 600.0, "man {k} was left {} behind", gap(&sim, file[k], file[k - 1]));
        }
    }

    // One shipped mission each: a team of two or more with a Defend step, and a Snipe team (the shipped ones are one man)
    #[test]
    fn a_shipped_missions_post_teams_take_their_places() {
        for (map, mission, snipe) in [("data/map/cr02/cr02.map", "data/mission/CR02_ASLMed.mdf", false), ("data/map/bt04/bt04.map", "data/mission/BT04_ASLMed.mdf", true)] {
            if ![map, mission].iter().all(|p| std::path::Path::new(p).exists()) {
                continue;
            }
            let setup = crate::net::proto::Setup { map: map.into(), mission: Some(mission.into()), model: "data/character/team_hrt/blue_M_a.CRP".into(), ..crate::net::lab::demo_setup() };
            let mut sim = crate::net::setup::build_sim(&setup).unwrap();
            assert!(sim.terrorist_posts, "a live game has the rule");
            let step = |m: &Mind| m.orders.plan.route.iter().position(|s| if snipe { matches!(s, Step::Snipe { .. }) } else { matches!(s, Step::Defend(_)) });
            let files = sim.terrorist_files();
            let file = files.values().filter(|f| (snipe || f.len() >= 2) && sim.npcs[f[0]].mind.as_ref().is_some_and(|m| step(m).is_some()))
                .min_by_key(|f| f[0]).expect("a team with a post").clone();
            away(&mut sim, 90.0);
            let held: Vec<(V3, bool, bool)> = file.iter().map(|&k| {
                let m = sim.npcs[k].mind.as_ref().unwrap();
                (feet_of(&sim, k), m.holds_post(), m.post().is_some())
            }).collect();
            println!("{mission}: {held:?}");
            assert!(held.iter().all(|h| h.1 && h.2), "{mission}: {held:?}");
        }
    }

    #[test]
    fn a_hunts_men_with_no_steps_do_not_follow() {
        let places = [[350.0, 0.0, 300.0], [-350.0, 0.0, 300.0]];
        let mut sim = file_of(&places, Vec::new(), true);
        for n in &mut sim.npcs {
            let m = n.mind.as_mut().unwrap();
            m.orders = Rc::new(Orders { hunt: true, ..(*m.orders).clone() });
        }
        away(&mut sim, 3.0);
        assert_eq!(feet_of(&sim, 1), places[1]);
    }

    #[test]
    fn a_cautious_leader_waits_at_his_point_for_the_men_behind() {
        let route = vec![Step::Move([0.0, 0.0, 300.0]), Step::Move([350.0, 0.0, 300.0])];
        for cautious in [true, false] {
            let mut sim = file_of(&[[-100.0, 0.0, 300.0], [-450.0, 0.0, -450.0]], route.clone(), true);
            let m = sim.npcs[0].mind.as_mut().unwrap();
            if cautious {
                m.roe.1 = original_ai::Pace::Cautious;
                m.walked = 1599.0;
            }
            let mut waited = false;
            let mut left = false;
            for _ in 0..600 {
                away(&mut sim, 1.0 / 30.0);
                let at_first = crate::sim::dist3(feet_of(&sim, 0), [0.0, 0.0, 300.0]) <= 31.0;
                waited |= at_first && gap(&sim, 1, 0) > 245.0 && !sim.npcs[0].walking;
                if !left && feet_of(&sim, 0)[0] > 40.0 {
                    left = true;
                    assert!(!cautious || gap(&sim, 1, 0) <= 245.0, "he left with his man {} behind", gap(&sim, 1, 0));
                }
            }
            assert!(left, "cautious {cautious}: he never went on");
            assert_eq!(waited, cautious);
        }
    }

    // A terrorist's post (`Sim::terrorist_posts`)

    fn post_file(places: &[V3], route: Vec<Step>) -> crate::sim::Sim {
        let mut sim = file_of(places, route, true);
        sim.terrorist_posts = true;
        // As a live game has it: a walk slides past a man who stands in the way
        sim.human_collision = true;
        sim
    }

    fn yaw_off(yaw: f32, want: f32) -> f32 {
        (yaw - want + 540.0).rem_euclid(360.0) - 180.0
    }

    fn off_spot(sim: &crate::sim::Sim, i: usize, x: f32, z: f32) -> f32 {
        let f = feet_of(sim, i);
        (f[0] - x).hypot(f[2] - z)
    }

    const PLACED: f32 = 41.3;

    #[test]
    fn a_defend_team_stands_behind_its_leader_turned_apart_from_his_look() {
        let mut sim = post_file(&FILE, vec![Step::Defend([0.0, 0.0, 0.0])]);
        away(&mut sim, 25.0);
        assert!(off_spot(&sim, 0, 0.0, 0.0) <= PLACED, "{:?}", feet_of(&sim, 0));
        let look = sim.npcs[0].yaw;
        let (s, c) = look.to_radians().sin_cos();
        let mut sides = [0.0; 3];
        for k in 1..3 {
            let f = feet_of(&sim, k);
            let (back, side) = (f[0] * s + f[2] * c, f[0] * c - f[2] * s);
            assert!((back + 150.0).abs() <= 50.0 && (side.abs() - 150.0).abs() <= 50.0, "man {k}: {back} {side} of look {look}, at {f:?}");
            sides[k] = side;
        }
        assert!(sides[1] * sides[2] < 0.0, "one each side: {sides:?}");
        let turns = [yaw_off(sim.npcs[1].yaw, look), yaw_off(sim.npcs[2].yaw, look)];
        assert!((turns[0].abs() - 120.0).abs() < 2.0 && (turns[1].abs() - 120.0).abs() < 2.0 && turns[0] * turns[1] < 0.0, "{turns:?}");
    }

    #[test]
    fn a_cover_team_fans_about_the_watched_way() {
        let mut sim = post_file(&FILE, vec![Step::Cover { watch: [0.0, 0.0, -400.0], at: [0.0, 0.0, 0.0] }]);
        away(&mut sim, 25.0);
        assert!(off_spot(&sim, 0, 0.0, 0.0) <= PLACED, "{:?}", feet_of(&sim, 0));
        assert!(yaw_off(sim.npcs[0].yaw, 180.0).abs() < 2.0, "{}", sim.npcs[0].yaw);
        for k in 1..3 {
            let f = feet_of(&sim, k);
            assert!((f[2] - 150.0).abs() <= 50.0 && (f[0].abs() - 150.0).abs() <= 50.0, "man {k} at {f:?}");
        }
        assert!(feet_of(&sim, 1)[0] * feet_of(&sim, 2)[0] < 0.0);
        let turns = [yaw_off(sim.npcs[1].yaw, 180.0), yaw_off(sim.npcs[2].yaw, 180.0)];
        assert!((turns[0].abs() - 45.0).abs() < 2.0 && (turns[1].abs() - 45.0).abs() < 2.0 && turns[0] * turns[1] < 0.0, "{turns:?}");
    }

    #[test]
    fn a_man_whose_spot_is_behind_a_wall_stays_where_he_is() {
        let mut sim = post_file(&FILE, vec![Step::Cover { watch: [0.0, 0.0, -400.0], at: [0.0, 0.0, 430.0] }]);
        away(&mut sim, 25.0);
        assert!(off_spot(&sim, 0, 0.0, 430.0) <= PLACED, "{:?}", feet_of(&sim, 0));
        let held: Vec<V3> = (1..3).map(|k| feet_of(&sim, k)).collect();
        away(&mut sim, 5.0);
        for k in 1..3 {
            let m = sim.npcs[k].mind.as_ref().unwrap();
            assert!(m.covering && !sim.npcs[k].walking && crate::sim::dist3(feet_of(&sim, k), held[k - 1]) < 1.0, "man {k} at {:?}", feet_of(&sim, k));
            assert!(feet_of(&sim, k)[2] < 460.0, "man {k} at {:?}", feet_of(&sim, k));
        }
    }

    // With `Sim::stock_ai_rest` a Defend or Cover walk is never given a second time: held up by a wall he holds the post
    // where he stands. A Snipe walks again, and without the rule all of them do
    #[test]
    fn a_defend_or_cover_walk_given_up_is_not_walked_again_and_a_snipes_is() {
        let again = |rule: bool, step: Step| {
            let mut sim = post_file(&[[-300.0, 0.0, 300.0]], vec![step]);
            sim.stock_ai_rest = rule;
            away(&mut sim, 0.3);
            assert!(sim.npcs[0].walking && feet_of(&sim, 0)[0] < -150.0, "on his way, short of where the wall comes");
            // A wall comes down in his way, and goes as soon as he has given the walk up
            let open = std::mem::replace(&mut sim.world, crate::collision::CollisionWorld::floor_with_boxes(0.0, 2000.0, &[([-100.0, 0.0, -2000.0], [-60.0, 250.0, 2000.0])]));
            for _ in 0..(20.0 / crate::sim::TICK) as usize {
                if sim.npcs[0].mind.as_ref().unwrap().path.is_empty() {
                    break;
                }
                away(&mut sim, crate::sim::TICK);
            }
            assert!(sim.npcs[0].mind.as_ref().unwrap().path.is_empty(), "given up");
            sim.world = open;
            let held = feet_of(&sim, 0);
            away(&mut sim, 12.0);
            crate::sim::dist3(feet_of(&sim, 0), held) > 100.0
        };
        let at = [0.0, 0.0, 300.0];
        let watch = [400.0, 0.0, 300.0];
        for step in [Step::Defend(at), Step::Cover { watch, at }] {
            assert!(!again(true, step.clone()), "{step:?}");
            assert!(again(false, step.clone()), "without the rule, {step:?}");
        }
        assert!(again(true, Step::Snipe { watch, at }));
    }

    // With `Sim::stock_ai_rest` a sniper who finds no way to his spot keeps it and looks again
    #[test]
    fn a_sniper_with_no_way_to_his_spot_tries_again() {
        let mut sim = post_file(&[[0.0, 0.0, 300.0]], vec![Step::Snipe { watch: [0.0, 0.0, -400.0], at: [0.0, 0.0, 300.0] }]);
        sim.stock_ai_rest = true;
        away(&mut sim, 3.0);
        let m = sim.npcs[0].mind.as_mut().unwrap();
        // Off the floor: no way there
        m.post.as_mut().expect("handed").spot = [3000.0, 0.0, 3000.0];
        m.covering = false;
        for _ in 0..10 {
            away(&mut sim, 0.5);
            assert_eq!(m_spot(&sim), [3000.0, 0.0, 3000.0], "still his spot");
            assert!(!sim.npcs[0].mind.as_ref().unwrap().covering, "not placed");
        }
    }

    // A startle on the way to a post runs on top of the walk, which goes on after it
    #[test]
    fn a_startled_man_goes_on_to_his_post() {
        let at = [0.0, 0.0, 300.0];
        for step in [Step::Defend(at), Step::Cover { watch: [400.0, 0.0, 300.0], at }] {
            let mut sim = post_file(&[[-300.0, 0.0, 300.0]], vec![step.clone()]);
            (sim.stock_ai_rest, sim.original_hearing, sim.heard_reaction) = (true, true, true);
            away(&mut sim, 0.3);
            assert!(sim.npcs[0].walking, "on his way");
            let until = sim.time + 1.0;
            push_heard(sim.npcs[0].mind.as_mut().unwrap(), HeardStep::Startle { until });
            away(&mut sim, 20.0);
            assert!(off_spot(&sim, 0, 0.0, 300.0) <= PLACED, "{step:?}: {:?}", feet_of(&sim, 0));
        }
    }

    // With `Sim::stock_ai_rest` a sniper whose spot a living man stands on gets to it as a defender does: it walks
    // through him once stuck
    #[test]
    fn a_sniper_gets_to_a_spot_a_living_man_stands_on() {
        let at = [0.0, 0.0, 300.0];
        for step in [Step::Defend(at), Step::Snipe { watch: [400.0, 0.0, 300.0], at }] {
            let mut sim = post_file(&[[-300.0, 0.0, 300.0]], vec![step.clone()]);
            sim.stock_ai_rest = true;
            let body = crate::sim::characters::Npc { pos: at, floor: 0.0, mind: None, ..sim.npcs[0].clone() };
            sim.npcs.push(body);
            away(&mut sim, 20.0);
            assert!(off_spot(&sim, 0, 0.0, 300.0) <= PLACED, "{step:?}: {:?}", feet_of(&sim, 0));
        }
    }

    // A walk given up is remembered for the post's assignment alone: once its step is left, or the follower's copy is
    // taken back, a new hand-out walks again
    #[test]
    fn a_given_up_post_walk_is_forgotten_with_its_assignment() {
        let mut sim = post_file(&[[-300.0, 0.0, 300.0], [-360.0, 0.0, 300.0]], vec![Step::Defend([0.0, 0.0, 300.0])]);
        sim.stock_ai_rest = true;
        sim.npcs[0].mind.as_mut().unwrap().stays = Some((None, 5));
        away(&mut sim, crate::sim::TICK);
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().stays, None, "another step");
        let mut follower = sim.npcs[1].mind.clone().unwrap();
        let key = (follower.active, follower.step);
        (follower.handed, follower.stays) = (Some(key), Some(key));
        sim.take_place(1, &mut follower, &[0, 1]);
        assert_eq!(follower.stays, None, "the copy taken back");
    }

    #[test]
    fn a_defender_looks_around_at_his_post() {
        let mut sim = post_file(&FILE, vec![Step::Defend([0.0, 0.0, 0.0])]);
        away(&mut sim, 8.0);
        let mut looked = [false; 3];
        for _ in 0..(40.0 / crate::sim::TICK) as usize {
            away(&mut sim, crate::sim::TICK);
            for k in 0..3 {
                looked[k] |= sim.npcs[k].gesture.is_some();
            }
        }
        assert_eq!(looked, [true; 3]);
    }

    #[test]
    fn a_lone_defender_turns_about_now_and_then() {
        let mut sim = post_file(&[[0.0, 0.0, 300.0]], vec![Step::Defend([200.0, 0.0, 300.0])]);
        away(&mut sim, 3.0);
        let mut last = sim.npcs[0].yaw;
        let mut turns = Vec::new();
        let (mut time, mut settled) = (0.0, last);
        for _ in 0..(30.0 / 0.5) as usize {
            away(&mut sim, 0.5);
            time += 0.5;
            let yaw = sim.npcs[0].yaw;
            // Once the turn is over
            if yaw_off(yaw, last).abs() < 0.1 && yaw_off(yaw, settled).abs() > 90.0 {
                turns.push((time, yaw_off(yaw, settled).abs()));
                settled = yaw;
            }
            last = yaw;
        }
        assert!(turns.len() >= 3, "{turns:?}");
        assert!(turns.iter().all(|t| (t.1 - 180.0).abs() < 2.0), "{turns:?}");
        assert!(turns.windows(2).all(|w| (2.0..=10.0).contains(&(w[1].0 - w[0].0))), "{turns:?}");
    }

    #[test]
    fn a_walk_to_a_post_cut_short_is_walked_again_however_often() {
        let mut sim = post_file(&[[-300.0, 0.0, 300.0]], vec![Step::Defend([300.0, 0.0, 300.0])]);
        for _ in 0..5 {
            away(&mut sim, 0.4);
            sim.npcs[0].mind.as_mut().unwrap().path.clear();
        }
        assert!(!sim.npcs[0].mind.as_ref().unwrap().covering, "made do at {:?}", at(&sim));
        away(&mut sim, 8.0);
        assert!(off_spot(&sim, 0, 300.0, 300.0) <= PLACED && sim.npcs[0].mind.as_ref().unwrap().covering, "{:?}", at(&sim));
    }

    #[test]
    fn a_snipe_team_moves_one_by_one_to_its_spots_and_the_shooters_scan() {
        let post = [0.0, 0.0, 100.0];
        let mut sim = post_file(&FILE, vec![Step::Snipe { watch: [0.0, 0.0, -400.0], at: post }]);
        for (k, skill) in [(1, 40.0), (2, 60.0)] {
            let m = sim.npcs[k].mind.as_mut().unwrap();
            (m.sniper_gun, m.sniper_skill) = (true, skill);
        }
        // The better sniper first (the post's near side), then the other shooter, then the leader as guard
        let spots = [(2, 36.25, 136.25), (1, 270.0, 200.0), (0, -135.0, 200.0)];
        let mut started = None;
        for _ in 0..(30.0 / crate::sim::TICK) as usize {
            away(&mut sim, crate::sim::TICK);
            let handed = sim.npcs[0].mind.as_ref().unwrap().handed.is_some();
            if handed && started.is_none() {
                started = Some(feet_of(&sim, 1));
            }
            if started.is_some_and(|from| crate::sim::dist3(feet_of(&sim, 1), from) > 60.0) {
                assert!(off_spot(&sim, 2, 36.25, 136.25) <= PLACED, "the second set off before the first was placed: {:?}", feet_of(&sim, 2));
                started = Some([f32::MAX; 3]);
                break;
            }
        }
        away(&mut sim, 15.0);
        for (i, x, z) in spots {
            assert!(off_spot(&sim, i, x, z) <= PLACED, "man {i} at {:?}, not ({x}, {z})", feet_of(&sim, i));
        }
        let (mut most, mut guard) = (0.0f32, 0.0f32);
        for _ in 0..40 {
            away(&mut sim, 0.7);
            most = most.max(yaw_off(sim.npcs[2].yaw, 180.0).abs());
            guard = guard.max(yaw_off(sim.npcs[0].yaw, 0.0).abs());
        }
        assert!((3.0..15.0).contains(&most), "the shooter scans by a tenth of the distance: {most}");
        assert!(guard < 6.0, "the guard looks away from the aim: {guard}");
    }

    #[test]
    fn a_man_at_his_post_looks_once_at_a_sure_fresh_threat_and_at_nothing_less() {
        let turned = |level: u8, rule: bool| {
            let mut sim = post_file(&[[0.0, 0.0, 300.0]], vec![Step::Snipe { watch: [0.0, 0.0, -400.0], at: [0.0, 0.0, 300.0] }]);
            sim.terrorist_posts = rule;
            (sim.original_brain, sim.heard_reaction, sim.original_hearing, sim.lost_target) = (true, true, true, true);
            sim.advance_retarget = true;
            away(&mut sim, 3.0);
            let now = sim.time;
            let m = sim.npcs[0].mind.as_mut().unwrap();
            remember_slot_as(&mut m.known, Sign::Heard, original_ai::SlotType::Heard, level, None, [400.0, 0.0, 300.0], now);
            let before = sim.npcs[0].yaw;
            let mut most = 0.0f32;
            for _ in 0..20 {
                away(&mut sim, 0.1);
                most = most.max(yaw_off(sim.npcs[0].yaw, before).abs());
            }
            most
        };
        assert!(turned(3, true) > 45.0, "{}", turned(3, true));
        assert!(turned(2, true) < 30.0, "{}", turned(2, true));
    }

    fn put_down(sim: &mut crate::sim::Sim, i: usize, gives_up: bool) {
        if gives_up {
            sim.npcs[i].mind.as_mut().unwrap().spent = Some(Spent::Surrendered);
        } else {
            sim.npcs[i].health.hp = 0.0;
            sim.npcs[i].health.state = crate::combat::NpcState::Dead { motion: "x", start: 0.0 };
        }
    }

    // A leader who is down in the tick after he reached his post hands nothing out
    #[test]
    fn a_leader_who_falls_or_gives_up_on_reaching_his_post_hands_nothing_out() {
        for (places, gives_up) in [(1, false), (1, true), (3, false), (3, true)] {
            let mut sim = post_file(&FILE[..places], vec![Step::Defend([0.0, 0.0, 0.0])]);
            let arrived = |sim: &crate::sim::Sim| sim.npcs[0].mind.as_ref().is_some_and(|m| m.covering && m.handed.is_none());
            for _ in 0..(30.0 / crate::sim::TICK) as usize {
                if arrived(&sim) {
                    break;
                }
                away(&mut sim, crate::sim::TICK);
            }
            assert!(arrived(&sim), "{places} {gives_up}");
            put_down(&mut sim, 0, gives_up);
            // He kneels out of the way: a walk does not get past a man who kneels on its very spot
            if gives_up {
                sim.npcs[0].pos = [200.0, 0.0, -200.0];
            }
            away(&mut sim, 25.0);
            assert_eq!(sim.npcs[0].mind.as_ref().unwrap().handed, None, "{places} {gives_up}: the man out of the file handed out");
            if places > 1 {
                assert!(off_spot(&sim, 1, 0.0, 0.0) <= PLACED && sim.npcs[2].mind.as_ref().unwrap().post().is_some(), "{places} {gives_up}: the next man has the post: {:?}", feet_of(&sim, 1));
            }
        }
    }

    // A follower with no way to the man in front does not take every search: another man still sets off
    #[test]
    fn a_follower_with_no_way_leaves_the_search_to_others() {
        let mut sim = file_of(&[[300.0, 0.0, 300.0], [3000.0, 0.0, 3000.0], [-300.0, 0.0, -300.0]], Vec::new(), true);
        let orders = Rc::new(Orders { plan: Plan { roe: Roe::Advance, route: vec![Step::Guard(2.0), Step::Move([300.0, 0.0, -300.0])], ..Plan::default() }, ..Orders::default() });
        let m = sim.npcs[2].mind.take().unwrap().with_orders(1, orders);
        sim.npcs[2].mind = Some(crate::sim::terrorist::Mind { member: 0, ..m });
        away(&mut sim, 6.0);
        assert!(feet_of(&sim, 2)[0] > -200.0, "the other man never set off: {:?}", feet_of(&sim, 2));
    }

    // A trigger set off on the very tick the leader falls is the next man's, not the dead leader's older state
    #[test]
    fn a_trigger_on_the_tick_the_leader_falls_is_not_written_over() {
        let turn = Reaction { name: "go".to_string(), priority: 1, only: false, when: vec![Condition::Sound("Combat".to_string())], plan: Plan { roe: Roe::Advance, route: vec![Step::Move([350.0, 0.0, 0.0])], ..Plan::default() } };
        let mut sim = file_of(&FILE, Vec::new(), true);
        sim.original_hearing = true;
        let orders = Rc::new(Orders { reactions: vec![turn], ..Orders::default() });
        for n in &mut sim.npcs {
            let m = n.mind.take().unwrap();
            let k = m.member;
            let mut m = m.with_orders(0, orders.clone());
            m.member = k;
            n.mind = Some(m);
        }
        away(&mut sim, 1.0);
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().active, None);
        // Heard by the next man alone, and for one tick
        sim.npcs[1].mind.as_mut().unwrap().heard_kinds = hearing::Kind::named("Combat");
        put_down(&mut sim, 0, false);
        away(&mut sim, 15.0);
        assert_eq!(sim.npcs[1].mind.as_ref().unwrap().active, Some(0), "the reaction was lost");
        assert!(crate::sim::dist3(feet_of(&sim, 1), [350.0, 0.0, 0.0]) <= 31.0, "{:?}", feet_of(&sim, 1));
    }

    // The walk with a hostage is the plan's too: the next man goes on with it
    #[test]
    fn the_next_man_goes_on_with_the_walk_with_a_hostage() {
        for gives_up in [false, true] {
            let mut sim = file_of(&FILE[..2], vec![Step::Guard(10000.0), Step::Guard(10000.0), Step::Guard(10000.0)], true);
            sim.plan_steps_more = true;
            sim.human_collision = true;
            // Any body that stands will do for the one taken along
            let mut other = sim.npcs[0].clone();
            (other.pos, other.mind) = ([-300.0, 0.0, -300.0], None);
            sim.npcs.push(other);
            let walk = vec![Step::Move([0.0, 0.0, 300.0]), Step::Move([0.0, 0.0, -200.0])];
            let m = sim.npcs[0].mind.as_mut().unwrap();
            m.more.escort = Some(more::Escort { key: (None, 0), hostage: 2, taken: true, walk, main_step: 0, main_loop: None, next_push: 0.0 });
            m.step = 1;
            away(&mut sim, 0.5);
            put_down(&mut sim, 0, gives_up);
            away(&mut sim, 10.0);
            assert!(sim.npcs[1].mind.as_ref().unwrap().more.escort.is_some() || step_of(&sim, 1) > 0, "gives up {gives_up}");
            assert!(crate::sim::dist3(feet_of(&sim, 1), [0.0, 0.0, -200.0]) <= 31.0, "gives up {gives_up}: {:?}", feet_of(&sim, 1));
        }
    }

    // With no way to the spot he was handed, a man holds where he stands, and asks no more
    #[test]
    fn a_man_with_no_way_to_his_spot_holds_where_he_stands() {
        for step in [Step::Snipe { watch: [0.0, 0.0, -400.0], at: [0.0, 0.0, 300.0] }, Step::Defend([0.0, 0.0, 300.0])] {
            let mut sim = post_file(&[[0.0, 0.0, 300.0]], vec![step]);
            away(&mut sim, 3.0);
            let from = feet_of(&sim, 0);
            let m = sim.npcs[0].mind.as_mut().unwrap();
            m.post.as_mut().expect("handed").spot = [3000.0, 0.0, 3000.0];
            m.covering = false;
            away(&mut sim, 2.0);
            for _ in 0..20 {
                away(&mut sim, crate::sim::TICK);
                let m = sim.npcs[0].mind.as_ref().unwrap();
                assert!(m.holds_post(), "he searches again");
            }
            assert_eq!(m_spot(&sim), from);
        }
    }

    fn m_spot(sim: &crate::sim::Sim) -> V3 {
        sim.npcs[0].mind.as_ref().unwrap().post().unwrap().spot
    }

    fn with_plan(at: V3, route: Vec<Step>, roe: Roe, objects: &[(&str, V3, f32)]) -> crate::sim::Sim {
        let mut sim = standoff(at, 0.0);
        let objects = objects.iter().map(|(n, at, seconds)| (n.to_lowercase(), crate::mission::Objective { kind: "Switch".into(), at: *at, seconds: *seconds })).collect();
        let orders = Orders { plan: Plan { roe, route, ..Plan::default() }, objects, ..Orders::default() };
        let mut mind = sim.npcs[0].mind.take().unwrap().with_orders(0, Rc::new(orders));
        (mind.frags, mind.flashes, mind.radio) = (3, 1, true);
        sim.npcs[0].mind = Some(mind);
        sim
    }

    fn at(sim: &crate::sim::Sim) -> V3 {
        let n = &sim.npcs[0];
        [n.pos[0], n.floor, n.pos[2]]
    }

    #[test]
    fn a_guard_stands_its_seconds_and_then_goes_on() {
        let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::Guard(2.0), Step::Move([300.0, 0.0, 300.0])], Roe::Defend, &[]);
        away(&mut sim, 1.5);
        assert!(at(&sim)[0].abs() < 1.0, "left its post after {:?}", at(&sim));
        away(&mut sim, 4.0);
        assert!((at(&sim)[0] - 300.0).abs() <= 31.0, "{:?}", at(&sim));
    }

    #[test]
    fn a_defender_goes_to_its_post_and_holds_it_where_a_guard_goes_to_see() {
        // ROE Advance goes to see a shot; a Defend step holds its post
        let noise = ([-400.0, 50.0, 300.0], 10000.0, Noise::Sound);
        let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::Defend([200.0, 0.0, 300.0])], Roe::Advance, &[]);
        away(&mut sim, 3.0);
        let post = at(&sim);
        assert!(crate::sim::dist3(post, [200.0, 0.0, 300.0]) <= 31.0 && sim.npcs[0].mind.as_ref().unwrap().covering, "{post:?}");
        sim.noises.push(noise);
        away(&mut sim, 4.0);
        assert!(crate::sim::dist3(at(&sim), post) < 1.0 && !sim.npcs[0].walking, "left its post: {:?}", at(&sim));
        assert!(sim.npcs[0].mind.as_ref().unwrap().awareness >= 1, "it still heard it");
        let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::Guard(10000.0)], Roe::Advance, &[]);
        sim.noises.push(noise);
        away(&mut sim, 4.0);
        assert!(at(&sim)[0] < -100.0, "a guard on Advance goes to see: {:?}", at(&sim));
    }

    #[test]
    fn a_sniper_goes_to_its_post_and_faces_the_place_it_watches() {
        let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::Snipe { watch: [200.0, 0.0, -400.0], at: [200.0, 0.0, 300.0] }], Roe::Advance, &[]);
        away(&mut sim, 4.0);
        let n = &sim.npcs[0];
        assert!(crate::sim::dist3(at(&sim), [200.0, 0.0, 300.0]) <= 31.0 && !n.walking, "{:?}", at(&sim));
        assert!(facing(n.yaw, 180.0), "faces {}", n.yaw);
    }

    const POST: V3 = [0.0, 0.0, 250.0];
    const TARGET: V3 = [0.0, 0.0, -250.0];

    fn thrower(grenade: Grenade) -> crate::sim::Sim {
        with_plan(POST, vec![Step::Throw { grenade, target: TARGET, from: Some(POST) }, Step::Move([300.0, 0.0, 250.0])], Roe::Advance, &[])
    }

    #[test]
    fn a_thrower_waits_at_its_post_then_throws_and_goes_on() {
        let mut sim = thrower(Grenade::FragGrenade);
        away(&mut sim, 3.0);
        assert_eq!((sim.tally.grenades, sim.thrown.len()), (0, 0), "threw with nothing to throw at");
        let log = away(&mut sim, 3.0);
        assert_eq!(sim.tally.grenades, 1, "{log:?}");
        assert!(log.iter().any(|l| l.contains("winds up")) && log.iter().any(|l| l.contains("throws a FragGrenade")), "{log:?}");
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert_eq!((m.frags, m.flashes, m.step), (2, 1, 1), "one frag spent, and on to the next step");
        // On to its next step before the blast, which would hurt it too
        away(&mut sim, 1.5);
        assert!((at(&sim)[0] - 300.0).abs() <= 31.0, "{:?}", at(&sim));
    }

    #[test]
    fn a_terrorists_throw_is_noted_as_his() {
        use crate::eventlog::{Actor, Trace};
        let mut sim = thrower(Grenade::FragGrenade);
        sim.trace_on = true;
        away(&mut sim, 7.0);
        assert!(sim.trace.iter().any(|t| matches!(t, Trace::Grenade { what: "thrown", by: Some(Actor::Npc(0)), .. })), "{:?}", sim.trace);
    }

    #[test]
    fn a_thrower_that_knows_of_an_enemy_near_the_target_throws_at_once() {
        let mut sim = thrower(Grenade::FragGrenade);
        sim.npcs[0].mind.as_mut().unwrap().known.push(Known::of(Sign::Heard, None, [100.0, 0.0, -200.0], 0.0));
        let mut log = away(&mut sim, 2.5);
        assert_eq!(sim.tally.grenades, 1, "{log:?}");
        // It goes off near its target, its frag fuse (4 s) on
        log.extend(away(&mut sim, 3.5));
        let blast = log.iter().find_map(|l| l.split("grenade went off at (").nth(1)).expect("it went off");
        let v: Vec<f32> = blast.split(')').next().unwrap().split(',').map(|n| n.trim().parse().unwrap()).collect();
        assert!(crate::sim::dist3([v[0], v[1], v[2]], TARGET) < 600.0, "{v:?}");
    }

    #[test]
    fn a_flashbang_step_throws_a_flashbang_and_a_terrorist_without_one_leaves_it() {
        let mut sim = thrower(Grenade::Flashbang);
        sim.npcs[0].mind.as_mut().unwrap().known.push(Known::of(Sign::Heard, None, TARGET, 0.0));
        away(&mut sim, 2.5);
        assert!(sim.thrown.first().is_some_and(|t| t.def.as_ref().is_some_and(|d| matches!(d.class, crate::equipment::Class::Flashbang))));
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().flashes, 0);
        // None carried: the step is left to the team, and nothing is thrown
        let mut sim = thrower(Grenade::FragGrenade);
        sim.npcs[0].mind.as_mut().unwrap().frags = 0;
        let log = away(&mut sim, 1.0);
        assert_eq!((sim.tally.grenades, sim.npcs[0].mind.as_ref().unwrap().step), (0, 1));
        assert!(log.iter().any(|l| l.contains("it has none")), "{log:?}");
    }

    /// A plan's thrower at its post with the blast rules on, run until its frag is in the air: the sim and the
    /// grenade as it was first seen
    fn thrown_by_the_rules(skill: f32, seed: u64) -> (crate::sim::Sim, crate::grenade::Grenade) {
        let mut sim = thrower(Grenade::FragGrenade);
        sim.blast_rules = true;
        sim.rng = seed;
        let mind = sim.npcs[0].mind.as_mut().unwrap();
        mind.grenades = skill;
        mind.known.push(Known::of(Sign::Heard, None, [100.0, 0.0, -200.0], 0.0));
        for _ in 0..(6.0 / crate::sim::TICK) as usize {
            sim.tick(&[observing()], crate::sim::TICK);
            if let Some(t) = sim.thrown.first() {
                let g = t.grenade.clone();
                return (sim, g);
            }
        }
        panic!("no throw");
    }

    #[test]
    fn a_plans_throw_is_worked_out_for_the_hands_flight_from_the_eye() {
        let (sim, g) = thrown_by_the_rules(1.0, 7);
        let n = &sim.npcs[0];
        let eye = [n.pos[0], n.floor + sim.world.params().eye_height, n.pos[2]];
        let l = crate::sim::lob::solve_original(&sim.world, eye, TARGET, crate::grenade::ORIGINAL_FRAG_FUSE, false).expect("a throw");
        let speed = (g.vel[0].powi(2) + g.vel[1].powi(2) + g.vel[2].powi(2)).sqrt();
        let up = (g.vel[1] / speed).asin().to_degrees();
        assert!((speed - crate::grenade::throw_speed(l.charge)).abs() < 30.0, "{speed} at charge {}", l.charge);
        assert!((up - l.dir[1].asin().to_degrees()).abs() < 2.0, "{up} against {:?}", l.dir);
        assert!(crate::sim::dist3(g.pos, l.from) < 40.0, "{:?} from {:?}", g.pos, l.from);
    }

    /// One that kneels throws from his kneeling eye, and less hard
    #[test]
    fn a_kneeling_terrorists_plan_throw_leaves_his_kneeling_eye_less_hard() {
        let mut sim = thrower(Grenade::FragGrenade);
        sim.blast_rules = true;
        let mind = sim.npcs[0].mind.as_mut().unwrap();
        mind.grenades = 1.0;
        mind.known.push(Known::of(Sign::Heard, None, [100.0, 0.0, -200.0], 0.0));
        for _ in 0..(6.0 / crate::sim::TICK) as usize {
            sim.npcs[0].stance = Some(Stance::Kneel);
            sim.tick(&[observing()], crate::sim::TICK);
            let Some(t) = sim.thrown.first() else { continue };
            let n = &sim.npcs[0];
            let eye = [n.pos[0], n.floor + sim.world.params().eye_of(true, n.eye_drop), n.pos[2]];
            let l = crate::sim::lob::solve_original(&sim.world, eye, TARGET, crate::grenade::ORIGINAL_FRAG_FUSE, true).expect("a throw");
            let want = crate::grenade::Grenade::by_hand(eye, l.dir, l.charge, true);
            let speed = |v: V3| v.map(|c| c * c).iter().sum::<f32>().sqrt();
            assert!((speed(t.grenade.vel) - speed(want.vel)).abs() < 30.0, "{:?} against {:?}", t.grenade.vel, want.vel);
            assert!(speed(want.vel) < 0.9 * speed(crate::grenade::Grenade::by_hand(eye, l.dir, l.charge, false).vel));
            assert!(crate::sim::dist3(t.grenade.pos, eye) < 40.0, "{:?} from {eye:?}", t.grenade.pos);
            return;
        }
        panic!("no throw");
    }

    #[test]
    fn a_terrorists_throw_spreads_by_the_rules() {
        // The target lies straight back along z, so a throw with no spread goes off it by nothing sideways
        let off: Vec<f32> = (1..=8).map(|seed| {
            let (_, g) = thrown_by_the_rules(0.0, seed * 7919);
            (g.vel[0] / (-g.vel[2])).atan().to_degrees().abs()
        }).collect();
        let most = off.iter().copied().fold(0.0, f32::max);
        assert!(most > 0.2 && most < 16.0, "{off:?}");
    }

    /// The widest a terrorist's throw goes for each skill and state, and that some come near it
    #[test]
    fn a_terrorists_spread_is_as_wide_as_his_skill_stance_wounds_and_stun_have_it() {
        use crate::sim::aim::{Pace, grenade_angle};
        for skill in [0.0, 0.5, 1.0] {
            for state in 0..8 {
                let (kneeling, wounded, stunned) = (state & 1 != 0, state & 2 != 0, state & 4 != 0);
                let widest = grenade_angle(skill, Pace::Stopped, kneeling, wounded, stunned);
                let mut rng = 99;
                let off: Vec<f32> = (0..400).map(|_| {
                    let d = crate::sim::terrorist_spread(&mut rng, [0.0, 0.0, 1.0], skill, kneeling, wounded, stunned);
                    (d[0].hypot(d[1]) / d[2]).atan()
                }).collect();
                let most = off.iter().copied().fold(0.0, f32::max);
                assert!(most <= widest.atan() * 1.001 + 1e-6 && most > widest * 0.9, "{skill} {state}: {most} of {widest}");
            }
        }
        // Eight times the factor, and held as wide as when it has just changed
        assert!(grenade_angle(1.0, Pace::Stopped, false, false, true) > 100.0 * grenade_angle(1.0, Pace::Stopped, false, false, false));
    }

    /// A stunned terrorist's throw goes as wide as his stun has it
    #[test]
    fn a_stunned_terrorists_plan_throw_is_far_wider() {
        let off = |stunned: bool| (1..=6).map(|seed| {
            let mut sim = thrower(Grenade::FragGrenade);
            (sim.blast_rules, sim.stun_reaction, sim.effective_flashes) = (true, true, false);
            sim.rng = seed * 7919;
            let mind = sim.npcs[0].mind.as_mut().unwrap();
            mind.grenades = 1.0;
            mind.known.push(Known::of(Sign::Heard, None, [100.0, 0.0, -200.0], 0.0));
            for _ in 0..(6.0 / crate::sim::TICK) as usize {
                if stunned {
                    let now = sim.time;
                    sim.npcs[0].mind.as_mut().unwrap().stun(1, crate::sim::original_ai::StunSource::Blast, now);
                }
                sim.tick(&[observing()], crate::sim::TICK);
                if let Some(t) = sim.thrown.first() {
                    return (t.grenade.vel[0] / -t.grenade.vel[2]).atan().abs();
                }
            }
            panic!("no throw");
        }).fold(0.0f32, f32::max);
        let (calm, stunned) = (off(false), off(true));
        assert!(stunned > 10.0 * calm.max(1e-4), "{stunned} against {calm}");
    }

    #[test]
    fn one_of_a_team_throws_each_step() {
        let mut sim = thrower(Grenade::FragGrenade);
        // A teammate has taken the throw on
        sim.npcs[0].mind.as_ref().unwrap().orders.claimed.borrow_mut().insert((None, 0));
        let log = away(&mut sim, 1.0);
        assert_eq!((sim.tally.grenades, sim.npcs[0].mind.as_ref().unwrap().step), (0, 1), "{log:?}");
        assert!(log.iter().any(|l| l.contains("another throws it")), "{log:?}");
    }

    #[test]
    fn a_grenade_into_a_room_is_thrown_from_where_the_terrorist_stands() {
        let mut sim = with_plan(POST, vec![Step::Throw { grenade: Grenade::FragGrenade, target: TARGET, from: None }], Roe::Advance, &[]);
        sim.npcs[0].mind.as_mut().unwrap().awareness = 2;
        away(&mut sim, 2.5);
        assert_eq!(sim.tally.grenades, 1);
        assert!(at(&sim)[2] > 200.0, "it threw from where it stood: {:?}", at(&sim));
    }

    /// Where a GrenadeLocation thrower starts: away from its post, so that it walks there first
    const LOB_START: V3 = [-250.0, 0.0, 250.0];

    /// A thrower whose GrenadeLocation step runs as the original's (`Sim::grenade_location`)
    fn lobber(grenade: Grenade) -> crate::sim::Sim {
        lobber_at(grenade, LOB_START, POST)
    }

    /// As `lobber`, starting at `start` and throwing from `from`
    fn lobber_at(grenade: Grenade, start: V3, from: V3) -> crate::sim::Sim {
        let mut sim = with_plan(start, vec![Step::Throw { grenade, target: TARGET, from: Some(from) }, Step::Move([300.0, 0.0, 250.0])], Roe::Advance, &[]);
        sim.grenade_location = true;
        sim
    }

    /// One tick of a lob test with the player playing (`Input::default`), its log lines added to `log`
    fn lob_tick(sim: &mut crate::sim::Sim, log: &mut Vec<String>) {
        log.extend(sim.tick(&[crate::sim::Input::default()], crate::sim::TICK).into_iter().filter_map(|e| match e {
            crate::sim::Event::Log(l) => Some(l),
            _ => None,
        }));
    }

    #[test]
    fn a_grenade_location_walk_cut_short_by_a_fight_goes_on_to_the_post_and_throws_only_there() {
        let mut sim = lobber(Grenade::FragGrenade);
        sim.god = true;
        // A player ahead of its walk, past its post: it sees him on the way and fights
        sim.players[0].player.pos = [450.0, 0.0, 250.0];
        let mut log = Vec::new();
        let mut fought_at = None;
        for _ in 0..(4.0 / crate::sim::TICK) as usize {
            lob_tick(&mut sim, &mut log);
            if sim.npcs[0].mind.as_ref().unwrap().target == Some(0) {
                fought_at = Some(at(&sim));
                break;
            }
        }
        let fought_at = fought_at.unwrap_or_else(|| panic!("never saw the player: {log:?}"));
        assert!(crate::sim::dist3(fought_at, POST) > 100.0, "the fight began at {fought_at:?}, short of its post");
        // A while of fighting, then the player leaves
        for _ in 0..(1.0 / crate::sim::TICK) as usize {
            lob_tick(&mut sim, &mut log);
        }
        assert_eq!(sim.tally.grenades, 0, "threw in the fight: {log:?}");
        sim.remove_player(0);
        let mut thrown_at = None;
        for _ in 0..(8.0 / crate::sim::TICK) as usize {
            lob_tick(&mut sim, &mut log);
            if sim.tally.grenades > 0 {
                thrown_at = Some(at(&sim));
                break;
            }
        }
        let thrown_at = thrown_at.unwrap_or_else(|| panic!("never threw: {log:?}"));
        assert!(crate::sim::dist3(thrown_at, POST) <= 31.0, "threw at {thrown_at:?}, not at its post");
    }

    #[test]
    fn a_grenade_location_waits_under_a_fight_with_no_charge_and_throws_after_it() {
        // At its post with its grenade taken, the player comes into its sight off the way to its target
        let mut sim = lobber_at(Grenade::FragGrenade, POST, POST);
        sim.god = true;
        let mut log = Vec::new();
        for _ in 0..(2.0 / crate::sim::TICK) as usize {
            log.extend(away(&mut sim, crate::sim::TICK));
            if lob_of(&sim).is_some() {
                break;
            }
        }
        assert!(lob_of(&sim).is_some_and(|l| !l.released), "took the grenade: {log:?}");
        // (control comes back where the player is put, not where the view was)
        sim.players[0].last_observer = None;
        sim.players[0].player.pos = [-350.0, 0.0, -350.0];
        let power = |sim: &crate::sim::Sim| lob_of(sim).and_then(|l| l.power);
        let mut seen_ticks = 0;
        let mut first = None;
        for _ in 0..(4.0 / crate::sim::TICK) as usize {
            lob_tick(&mut sim, &mut log);
            if sim.npcs[0].mind.as_ref().unwrap().target == Some(0) {
                seen_ticks += 1;
                let p = power(&sim);
                assert!(first.is_none_or(|f| f == p), "the charge went on in the fight: {first:?} then {p:?}");
                first.get_or_insert(p);
            }
        }
        // It really saw him, and fought: no grenade, the charge held where it was
        assert!(seen_ticks as f32 * crate::sim::TICK > 3.0, "saw him {seen_ticks} ticks: {log:?}");
        assert_eq!(sim.tally.grenades, 0, "{log:?}");
        assert!(power(&sim).is_none_or(|p| p < LOB_POWER), "charged to {:?} in the fight", power(&sim));
        sim.remove_player(0);
        for _ in 0..(6.0 / crate::sim::TICK) as usize {
            lob_tick(&mut sim, &mut log);
            if sim.tally.grenades > 0 {
                break;
            }
        }
        assert_eq!(sim.tally.grenades, 1, "never threw after the fight: {log:?}");
        assert!(facing(sim.npcs[0].yaw, 180.0), "threw toward its target: {}", sim.npcs[0].yaw);
    }

    #[test]
    fn a_grenade_location_with_its_last_grenade_ends_only_once_the_throw_is_over() {
        let mut sim = lobber(Grenade::FragGrenade);
        sim.npcs[0].mind.as_mut().unwrap().frags = 1;
        let run = run_lob(&mut sim, 8.0, observing());
        let let_go = run.ticks.iter().find_map(|t| t.1.and_then(|l| l.let_go)).expect("it let go");
        assert_eq!(sim.tally.grenades, 1, "{:?}", run.log);
        let ended = run.ticks.iter().find(|t| t.2 == 1).expect("the step ended").0;
        assert!(ended >= let_go + crate::sim::THROW_SECONDS - 1e-3, "ended at {ended}, let go at {let_go}");
    }

    #[test]
    fn a_grenade_location_with_no_way_to_its_post_does_not_throw_where_it_stands() {
        // Its post is outside the room: no way there
        let mut sim = lobber_at(Grenade::FragGrenade, LOB_START, [2000.0, 0.0, 250.0]);
        let run = run_lob(&mut sim, 6.0, observing());
        assert_eq!(sim.tally.grenades, 0, "{:?}", run.log);
        assert!(run.ticks.iter().all(|t| t.2 == 0 && t.1.is_none()), "took the grenade or left the step");
    }

    fn lob_of(sim: &crate::sim::Sim) -> Option<Lob> {
        match sim.npcs[0].mind.as_ref().unwrap().doing {
            Some(Doing::Lob(l)) => Some(l),
            _ => None,
        }
    }

    /// What one GrenadeLocation throw did, tick by tick: where it took the grenade, the lob as each tick left it with the
    /// time, the step after each tick, and the log
    struct LobRun {
        took_at: Option<V3>,
        ticks: Vec<(f32, Option<Lob>, usize, u32)>,
        places: Vec<V3>,
        yaws: Vec<f32>,
        log: Vec<String>,
    }

    fn run_lob(sim: &mut crate::sim::Sim, seconds: f32, input: crate::sim::Input) -> LobRun {
        let mut run = LobRun { took_at: None, ticks: Vec::new(), places: Vec::new(), yaws: Vec::new(), log: Vec::new() };
        for _ in 0..(seconds / crate::sim::TICK) as usize {
            run.log.extend(sim.tick(&[input], crate::sim::TICK).into_iter().filter_map(|e| match e {
                crate::sim::Event::Log(l) => Some(l),
                _ => None,
            }));
            let lob = lob_of(sim);
            if lob.is_some() && run.took_at.is_none() {
                run.took_at = Some(at(sim));
            }
            run.ticks.push((sim.time, lob, sim.npcs[0].mind.as_ref().unwrap().step, sim.tally.grenades));
            run.places.push(at(sim));
            run.yaws.push(sim.npcs[0].yaw);
        }
        run
    }

    fn observing() -> crate::sim::Input {
        crate::sim::Input { observer: Some([0.0, 0.0, -350.0]), ..Default::default() }
    }

    #[test]
    fn a_grenade_location_aims_at_the_target_raised_by_its_distance() {
        // The target's own height is not used: the point is as high above the thrower's feet as the target is far
        assert_eq!(lob_point([10.0, 5.0, 20.0], [310.0, -100.0, 420.0]), [310.0, 505.0, 420.0]);
        assert_eq!(lob_point([0.0, 40.0, 0.0], [0.0, 900.0, -250.0]), [0.0, 290.0, -250.0]);
    }

    #[test]
    fn a_grenade_location_turn_answers_ready_only_when_neither_turn_was_cut() {
        let eye = [0.0, 0.0, 0.0];
        // Straight ahead (+z) and level: nothing to turn
        assert_eq!(lob_turn(0.0, 0.0, eye, [0.0, 0.0, 100.0], 7.5), (0.0, 0.0, true));
        // 45 degrees up: the pitch is cut at the step, so not ready
        let (yaw, pitch, ready) = lob_turn(0.0, 0.0, eye, [0.0, 100.0, 100.0], 7.5);
        assert!((yaw, ready) == (0.0, false) && (pitch - 7.5).abs() < 1e-4, "{yaw} {pitch} {ready}");
        // Within a step on both: there, and ready
        let (yaw, pitch, ready) = lob_turn(355.0, 40.0, eye, [0.0, 100.0, 100.0], 7.5);
        assert!(ready && yaw.abs() < 1e-3 && (pitch - 45.0).abs() < 1e-3, "{yaw} {pitch}");
        // The yaw cut alone is not ready either
        let (_, _, ready) = lob_turn(90.0, 45.0, eye, [0.0, 100.0, 100.0], 7.5);
        assert!(!ready);
    }

    #[test]
    fn a_grenade_location_holds_fire_and_lets_go_only_at_its_power_with_the_charge_started_and_the_aim_on() {
        // Fire not held last tick: hold it, whatever the power
        assert_eq!(lob_fire(false, 0.95, true, true), (true, true, false));
        assert_eq!(lob_fire(false, 0.0, true, false), (true, false, false));
        // Held last tick with no power yet: the charge has started
        assert_eq!(lob_fire(true, 0.0, true, false), (true, true, false));
        // Short of the power: held
        assert_eq!(lob_fire(true, 0.89, true, true), (true, true, false));
        // At the power with the aim on and the charge started: let go
        assert_eq!(lob_fire(true, 0.9, true, true), (false, true, true));
        // At the power but the aim not on, or the charge never seen to start: held
        assert_eq!(lob_fire(true, 0.95, false, true), (true, true, false));
        assert_eq!(lob_fire(true, 0.95, true, false), (true, false, false));
    }

    #[test]
    fn a_grenade_location_thrower_walks_to_its_post_and_throws_with_no_one_to_throw_at() {
        let mut sim = lobber(Grenade::FragGrenade);
        assert!(crate::sim::dist3(LOB_START, POST) > 200.0);
        let run = run_lob(&mut sim, 8.0, observing());
        let took = run.took_at.unwrap_or_else(|| panic!("never took the grenade: {:?}", run.log));
        assert!(crate::sim::dist3(took, POST) <= 31.0, "took the grenade before its post: {took:?}");
        assert_eq!(sim.tally.grenades, 1, "{:?}", run.log);
        // No wait for an enemy: the throw leaves once its power is up and the swing reaches the release
        let took_t = run.ticks.iter().find(|t| t.1.is_some()).unwrap().0;
        let thrown_t = run.ticks.iter().find(|t| t.3 == 1).unwrap().0;
        let most = LOB_POWER / crate::grenade::POWER_RATE + crate::sim::THROW_SECONDS * crate::sim::THROW_RELEASE + 4.0 * crate::sim::TICK;
        assert!(thrown_t - took_t <= most, "{} s from the post to the throw", thrown_t - took_t);
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().frags, 2, "one frag spent");
        assert!(run.ticks.iter().any(|t| t.2 == 1), "and on to the next step");
    }

    #[test]
    fn a_low_terrorists_hard_lob_goes_by_his_own_motion() {
        if crate::test_data_missing() {
            return;
        }
        // (crouched, terrorist's motions, leaves after, over after)
        for (crouched, terrorist, leaves, over) in [(true, true, 1.38, 2.58), (false, true, 0.57, 1.14), (true, false, 0.60, 1.47)] {
            let mut sim = lobber(Grenade::FragGrenade);
            sim.throw_motion = true;
            if terrorist {
                sim.npcs[0].class = crate::equipment::MotionClass::Terrorist;
                sim.npcs[0].terrorist = true;
            }
            let (mut let_go, mut thrown, mut ended) = (None, None, None);
            for _ in 0..(10.0 / crate::sim::TICK) as usize {
                if crouched {
                    sim.npcs[0].stance = Some(crate::mission::Stance::Kneel);
                }
                sim.tick(&[observing()], crate::sim::TICK);
                let_go = let_go.or_else(|| lob_of(&sim).and_then(|l| l.let_go));
                if thrown.is_none() && sim.tally.grenades == 1 {
                    thrown = Some(sim.time);
                }
                if ended.is_none() && sim.npcs[0].mind.as_ref().unwrap().step == 1 {
                    ended = Some(sim.time);
                }
            }
            let from = let_go.expect("he let go");
            let got = (thrown.expect("the grenade left") - from, ended.expect("the step ended") - from);
            let on = |got: f32, want: f32| got > want - 0.5 * crate::sim::TICK && got < want + 2.5 * crate::sim::TICK;
            assert!(on(got.0, leaves) && on(got.1, over), "crouched {crouched}: {got:?}, not {leaves} and {over}");
        }
    }

    #[test]
    fn a_grenade_location_lets_go_at_its_power_after_a_held_tick_and_ends_when_the_throw_is_over() {
        let mut sim = lobber(Grenade::FragGrenade);
        let run = run_lob(&mut sim, 8.0, observing());
        let lobs: Vec<(f32, Lob, usize)> = run.ticks.iter().filter_map(|&(t, l, step, _)| Some((t, l?, step))).collect();
        assert!(!lobs.is_empty(), "{:?}", run.log);
        // The first tick only holds fire: its throw starts at no power
        assert!(lobs[0].1.held && !lobs[0].1.started && lobs[0].1.power == Some(0.0), "{:?}", lobs[0]);
        // The tick it lets go: the charge had started and the power was up
        let k = lobs.iter().position(|l| l.1.released).expect("it let go");
        let before = lobs[k - 1].1;
        assert!(before.held && before.started && before.power.is_some_and(|p| p >= LOB_POWER), "{before:?}");
        assert!(lobs[..k].iter().all(|l| l.1.held), "fire held until the release");
        let let_go = lobs[k].1.let_go.expect("its throw let go");
        // The grenade leaves the hand at the swing's release, and the step ends only once the swing is over
        let thrown_t = run.ticks.iter().find(|t| t.3 == 1).unwrap().0;
        assert!(thrown_t >= let_go + crate::sim::THROW_SECONDS * crate::sim::THROW_RELEASE - 1e-3, "{thrown_t} {let_go}");
        let ended = run.ticks.iter().find(|t| t.2 == 1).expect("the step ended").0;
        assert!(ended >= let_go + crate::sim::THROW_SECONDS - 1e-3 && ended <= let_go + crate::sim::THROW_SECONDS + 3.0 * crate::sim::TICK, "{ended} {let_go}");
    }

    #[test]
    fn a_grenade_location_pitch_at_the_throw_is_the_way_to_the_raised_point() {
        let mut sim = lobber(Grenade::FragGrenade);
        let run = run_lob(&mut sim, 8.0, observing());
        let k = run.ticks.iter().position(|t| t.1.is_some_and(|l| l.released)).expect("it let go");
        let lob = run.ticks[k].1.unwrap();
        let feet = run.places[k];
        let eye_y = feet[1] + sim.world.params().eye_height;
        let a = lob_point(feet, TARGET);
        let want = (a[1] - eye_y).atan2(((a[0] - feet[0]).powi(2) + (a[2] - feet[2]).powi(2)).sqrt()).to_degrees();
        assert!((lob.pitch - want).abs() < 0.01, "{} against {want}", lob.pitch);
        assert!(lob.pitch > 30.0 && lob.pitch < 45.0, "{}", lob.pitch);
        assert!(facing(run.yaws[k], 180.0), "faces its target: {}", run.yaws[k]);
    }

    #[test]
    fn a_grenade_location_with_no_grenade_of_its_kind_walks_to_its_post_and_ends_there() {
        let mut sim = lobber(Grenade::FragGrenade);
        sim.npcs[0].mind.as_mut().unwrap().frags = 0;
        let run = run_lob(&mut sim, 8.0, observing());
        assert_eq!(sim.tally.grenades, 0);
        assert!(run.ticks.iter().all(|t| t.1.is_none()), "took no grenade");
        let k = run.ticks.iter().position(|t| t.2 == 1).expect("the step ended");
        assert!(run.log.iter().any(|l| l.contains("it has none")), "{:?}", run.log);
        // It ended at its post, not at its start
        assert!(crate::sim::dist3(run.places[k], POST) <= 31.0, "ended at {:?}", run.places[k]);
    }

    #[test]
    fn a_grenade_location_throws_alike_with_the_player_in_the_game_and_observing() {
        let observed = run_lob(&mut lobber(Grenade::FragGrenade), 8.0, observing());
        let mut sim = lobber(Grenade::FragGrenade);
        sim.god = true;
        // In the game behind it, out of its sight (one in its sight is fought first: see the fight test)
        sim.players[0].player.pos = [-450.0, 0.0, 480.0];
        let played = run_lob(&mut sim, 8.0, crate::sim::Input::default());
        let thrown = |run: &LobRun| run.ticks.iter().find(|t| t.3 == 1).map(|t| t.0);
        assert!(thrown(&observed).is_some() && thrown(&played).is_some(), "{:?}", played.log);
        assert!(sim.players[0].controlled && sim.npcs[0].mind.as_ref().unwrap().target.is_none());
        // A player in the game it does not see neither hurries nor holds the throw
        let took = |run: &LobRun| run.ticks.iter().find(|t| t.1.is_some()).map(|t| t.0).unwrap();
        let wind = |run: &LobRun| thrown(run).unwrap() - took(run);
        assert!((wind(&observed) - wind(&played)).abs() < 1e-3, "{} {}", wind(&observed), wind(&played));
    }

    // An AI man throws as the player does: from his eye, the original's flight and fuse
    #[test]
    fn an_ai_mans_frag_leaves_his_eye_at_the_hands_speed_and_goes_off_two_seconds_after() {
        let mut sim = lobber(Grenade::FragGrenade);
        sim.blast_rules = true;
        let eye_y = sim.world.params().eye_height;
        let (mut thrown_at, mut off_at, mut first) = (None, None, None);
        for tick in 0..(12.0 / crate::sim::TICK) as usize {
            let events = sim.tick(&[observing()], crate::sim::TICK);
            if thrown_at.is_none() {
                if let Some(t) = sim.thrown.first() {
                    (thrown_at, first) = (Some(tick), Some((t.grenade.clone(), sim.npcs[0].pos, sim.npcs[0].floor)));
                }
            }
            if events.iter().any(|e| matches!(e, crate::sim::Event::Blast { .. })) {
                off_at = Some(tick);
                break;
            }
        }
        let (g, pos, floor) = first.expect("it threw");
        assert!((g.pos[1] - floor - eye_y).abs() < 25.0 && ((g.pos[0] - pos[0]).powi(2) + (g.pos[2] - pos[2]).powi(2)).sqrt() < 40.0, "{g:?} {pos:?}");
        let speed = (g.vel[0].powi(2) + g.vel[1].powi(2) + g.vel[2].powi(2)).sqrt();
        assert!((1750.0..1880.0).contains(&speed), "750 + 1230 x 0.9, a tick flown: {speed}");
        let after = (off_at.unwrap() - thrown_at.unwrap()) as f32 * crate::sim::TICK;
        assert!((after - 2.0).abs() < 0.05, "{after}");
    }

    #[test]
    fn a_terrorist_works_the_mission_object_its_step_names_for_the_time_its_file_says() {
        let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::Manipulate("Switch".into()), Step::Move([-200.0, 0.0, 300.0])], Roe::Defend, &[("switch", [200.0, 0.0, 300.0], 2.0)]);
        away(&mut sim, 1.5);
        assert!(sim.tally.objects.is_empty(), "walking to it, then working it for 2 s");
        let log = away(&mut sim, 2.0);
        assert_eq!(sim.tally.objects.iter().map(|o| (o.0.as_str(), o.1)).collect::<Vec<_>>(), [("Switch", 0)], "{log:?}");
        assert!(sim.tally.objects[0].2 >= 2.0);
        away(&mut sim, 5.0);
        assert!(at(&sim)[0] < -150.0, "on to its next step: {:?}", at(&sim));
    }

    /// A guard sent to the object `sw`, as the mission's object list has it, its file's time 30
    fn worker(action: &str, linked: Vec<String>) -> crate::sim::Sim {
        let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::Manipulate("sw".into()), Step::Move([-200.0, 0.0, 300.0])], Roe::Defend, &[("sw", [200.0, 0.0, 300.0], 30.0)]);
        sim.object_links = true;
        sim.objective_objects = true;
        sim.npcs[0].electronics = 50.0;
        let object = |name: &str, action: &str, linked: Vec<String>| crate::gadget::MissionObject { action: action.into(), name: name.into(), model: "x.mso".into(), pos: [200.0, 0.0, 300.0], turn: [0.0, 0.0, 0.0, 1.0], linked, done: false, minimum: Some(2.0), skill: Some(crate::mission::MsoSkill::Electronics), active: true, done_sound: None, destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None };
        sim.gadgets.objects = vec![object("sw", action, linked), object("bomb", "Disarm Bomb", vec![])];
        sim
    }

    /// The seconds from his arrival till `sw` is done
    fn work_time(sim: &mut crate::sim::Sim) -> f32 {
        let mut began = None;
        for _ in 0..(20.0 / crate::sim::TICK) as usize {
            let log = away(sim, crate::sim::TICK);
            if began.is_none() && log.iter().any(|l| l.contains("works \"sw\"") || l.contains("has worked")) {
                began = Some(sim.time);
            }
            if sim.gadgets.objects[0].done {
                return sim.time - began.expect("he began it");
            }
        }
        panic!("never done");
    }

    #[test]
    fn a_terrorists_work_takes_his_skills_time_half_of_it_with_the_kit() {
        for (kit, want) in [(false, 4.0), (true, 2.0)] {
            let mut sim = worker("Deactivate Security", vec![]);
            sim.npcs[0].electronics_kit = kit;
            let took = work_time(&mut sim);
            assert!((took - want).abs() < 0.1, "kit {kit}: {took}");
        }
    }

    #[test]
    fn a_terrorists_switch_takes_no_time_and_lights_the_linked_bombs_fuse() {
        let mut sim = worker("Switch", vec!["bomb".into()]);
        let took = work_time(&mut sim);
        assert!(took <= 2.0 * crate::sim::TICK, "{took}");
        assert_eq!(sim.pending_bombs.len(), 1);
        assert!(!sim.gadgets.objects[1].done);
        let log = away(&mut sim, 5.1);
        assert!(sim.pending_bombs.is_empty() && log.iter().any(|l| l.contains("set off")), "{log:?}");
    }

    #[test]
    fn a_bomb_disarmed_before_the_switch_stays_whole() {
        let mut sim = worker("Switch", vec!["bomb".into()]);
        sim.gadgets.objects[1].done = true;
        let log = away(&mut sim, 12.0);
        assert!(sim.gadgets.objects[0].done && sim.pending_bombs.is_empty(), "{log:?}");
        assert!(!log.iter().any(|l| l.contains("set off")), "{log:?}");
    }

    #[test]
    fn an_object_done_or_not_active_ends_his_step_at_once() {
        for done in [true, false] {
            let mut sim = worker("Deactivate Security", vec![]);
            (sim.gadgets.objects[0].done, sim.gadgets.objects[0].active) = (done, done);
            let log = away(&mut sim, 6.0);
            assert!(!log.iter().any(|l| l.contains("works \"sw\"")), "{log:?}");
            assert!(sim.tally.objects.is_empty() && at(&sim)[0] < -100.0, "done {done}: {:?} {log:?}", at(&sim));
        }
    }

    #[test]
    fn cl10s_guard_working_the_switch_sets_off_the_linked_bomb_and_loses_the_mission() {
        use crate::objectives::{Outcome, VicCond};
        let Ok(text) = std::fs::read("data/mission/VicCond_CL10_HRC.txt") else { return };
        let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::Manipulate("switch".into())], Roe::Defend, &[("switch", [200.0, 0.0, 300.0], 2.0)]);
        let mut switch = crate::gadget::MissionObject { action: "Switch".into(), name: "switch".into(), model: "rigswitch.mso".into(), pos: [200.0, 0.0, 300.0], turn: [0.0, 0.0, 0.0, 1.0], linked: vec!["bomb".into()], done: false, minimum: None, skill: None, active: true, done_sound: None, destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None };
        switch.linked = vec!["bomb".into()];
        let bomb = crate::gadget::MissionObject { action: "[None]".into(), name: "bomb".into(), model: "50galdrum_bomb.mso".into(), pos: [260.0, 0.0, 300.0], turn: [0.0, 0.0, 0.0, 1.0], linked: vec![], done: false, minimum: None, skill: None, active: true, done_sound: None, destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None };
        sim.gadgets.objects = vec![switch, bomb];
        sim.start_rules(crate::sim::rules::MissionRules::new(crate::mission::Kind::HostageRescue, VicCond::parse(&String::from_utf8_lossy(&text)), vec![], None));
        away(&mut sim, 1.0);
        assert_eq!(sim.rules.as_ref().unwrap().tracker.outcome, Outcome::Going);
        away(&mut sim, 5.0);
        assert!(sim.gadgets.objects.iter().all(|o| o.done), "the switch and its bomb are done");
        assert!(matches!(sim.rules.as_ref().unwrap().tracker.outcome, Outcome::Failed(_)), "{:?}", sim.rules.as_ref().unwrap().tracker.outcome);
    }

    /// The events of `seconds` of a game with the player out of the way
    fn away_events(sim: &mut crate::sim::Sim, seconds: f32) -> Vec<crate::sim::Event> {
        let free = crate::sim::Input { observer: Some([0.0, 0.0, -350.0]), ..Default::default() };
        (0..(seconds / crate::sim::TICK) as usize).flat_map(|_| sim.tick(&[free], crate::sim::TICK)).collect()
    }

    fn said_by(events: &[crate::sim::Event], k: usize) -> Vec<String> {
        events.iter().filter_map(|e| match e {
            crate::sim::Event::Sound { name, by: Some(crate::sim::SoundBy::Npc(n)), .. } if *n == k => Some(name.clone()),
            _ => None,
        }).collect()
    }

    // PlaySound: the terrorist says the line its word names, in its own voice, and its plan goes on at once; a
    // hostage's cue, which no terrorist's voice has a file for, and a word the table lacks say nothing; before
    // version 88 the step was dropped
    #[test]
    fn a_plan_sound_is_said_in_the_terrorists_voice_and_the_plan_goes_on() {
        let intruders = crate::mission::Step::Say(original_ai::PLAY_SOUNDS.iter().position(|(n, _)| *n == "Intruders"));
        let say = |route: Vec<Step>, on: bool| {
            let mut sim = with_plan([0.0, 0.0, 300.0], route, Roe::Defend, &[]);
            sim.plan_steps = on;
            let ev = away_events(&mut sim, 1.0);
            (said_by(&ev, 0), sim.npcs[0].mind.as_ref().unwrap().step)
        };
        let (heard, step) = say(vec![intruders.clone(), Step::Guard(10000.0)], true);
        assert_eq!(heard, ["English/re_alrt1.wav"]);
        assert!(step >= 1, "on to its next step: {step}");
        assert_eq!(say(vec![intruders.clone(), Step::Guard(10000.0)], false).0, Vec::<String>::new(), "dropped before version 88");
        for none in [Step::Say(Some(12)), Step::Say(None)] {
            let (heard, step) = say(vec![none, Step::Guard(10000.0)], true);
            assert!(heard.is_empty() && step >= 1, "{heard:?} {step}");
        }
        // The voice of the actor: the second voice has its own files
        let mut sim = with_plan([0.0, 0.0, 300.0], vec![intruders, Step::Guard(10000.0)], Roe::Defend, &[]);
        sim.plan_steps = true;
        sim.npcs[0].voice = crate::voice::TerroristVoice::Second;
        assert_eq!(said_by(&away_events(&mut sim, 1.0), 0), ["t2/t2_alrt1.wav"]);
    }

    /// As `hunt_route`, with the plan's steps run and a hostage fired on only as the is-enemy test allows
    /// (`Sim::hostage_enemy`): the hostage's file says it is a terrorist threat if `threat`
    pub(super) fn enemy_hunt(route: Vec<Step>, threat: bool) -> Option<crate::sim::Sim> {
        let mut sim = hunt_route(route)?;
        sim.plan_steps = true;
        sim.hostage_enemy = true;
        sim.npcs[1].terrorist_threat = threat;
        Some(sim)
    }

    /// Whether the terrorist fired on the hostage in `seconds` of the game, the operatives out of the way (`observer`)
    /// or the player standing in the room, unhurt
    fn fired_on_hostage(sim: &mut crate::sim::Sim, seconds: f32, observer: bool) -> bool {
        sim.god = true;
        let input = if observer { crate::sim::Input { observer: Some([0.0, 0.0, -350.0]), ..Default::default() } } else { crate::sim::Input::default() };
        let mut fired = false;
        for _ in 0..(seconds / crate::sim::TICK) as usize {
            fired |= sim.tick(&[input], crate::sim::TICK).iter().any(|e| matches!(e, crate::sim::Event::Log(l) if l.contains("fires at character 1")));
        }
        fired
    }

    // TargetActor: the terrorist goes for the named hostage and turns to them when it sees them, but fires on them only as
    // the is-enemy test allows (`Sim::hostage_enemy`), not because of the step; it never gives the step up. Before version
    // 97 the step made it fire on them. A name nobody has ends the step at once.
    #[test]
    fn a_targeted_hostage_is_watched_not_fired_on_and_the_step_never_ends() {
        let route = || vec![Step::Target("Hostage1".into()), Step::Move([-300.0, 0.0, 300.0])];
        for observer in [true, false] {
            let Some(mut sim) = enemy_hunt(route(), true) else { return };
            let fired = fired_on_hostage(&mut sim, 10.0, observer);
            let (n, h) = (&sim.npcs[0], &sim.npcs[1]);
            assert!(!fired && !h.health.is_dead(), "observer {observer}: fired {fired}, hostage hp {}", h.health.hp);
            let m = n.mind.as_ref().unwrap();
            assert_eq!((m.step, m.target_actor.as_ref().map(|t| t.who)), (0, Some(1)), "it stays on the step");
            if observer {
                // Turned to the hostage
                let want = (h.pos[0] - n.pos[0]).atan2(h.pos[2] - n.pos[2]).to_degrees();
                let off = (n.yaw - want + 540.0).rem_euclid(360.0) - 180.0;
                assert!(off.abs() < 5.0, "faces {} for {want}", n.yaw);
            }
        }
        // Before version 97 the step had it fire on them
        let Some(mut sim) = hunt_route(route()) else { return };
        sim.plan_steps = true;
        let fired = away(&mut sim, 10.0).iter().any(|l| l.contains("fires at character 1"));
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert!(fired && sim.npcs[1].health.is_dead() && !m.engage_hostages, "fired {fired}, hostage hp {}", sim.npcs[1].health.hp);
        assert_eq!((m.step, m.target_actor.as_ref().map(|t| t.who)), (0, Some(1)), "it stays on the step");
        // Before version 88 the step was dropped: nothing fires on the hostage, and it walks on
        let Some(mut sim) = hunt_route(route()) else { return };
        let fired = away(&mut sim, 10.0).iter().any(|l| l.contains("fires at character 1"));
        assert!(!fired && !sim.npcs[1].health.is_dead());
        // No one by that name: the step ends
        let Some(mut sim) = hunt_route(vec![Step::Target("Nobody".into()), Step::Guard(10000.0)]) else { return };
        sim.plan_steps = true;
        away(&mut sim, 1.0);
        assert!(sim.npcs[0].mind.as_ref().unwrap().step >= 1);
    }

    // KillSelf: the whole team of the terrorist who reaches the step dies of the wound, and another team is not touched;
    // no one is credited, and before version 88 nobody dies
    #[test]
    fn kill_self_kills_the_whole_team_and_no_one_is_credited() {
        let build = |on: bool| {
            let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::KillTeam(original_ai::kill_self_wound("BulletToChestBack")), Step::Guard(10000.0)], Roe::Defend, &[]);
            sim.plan_steps = on;
            let orders = sim.npcs[0].mind.as_ref().unwrap().orders.clone();
            for (k, team) in [(1, 0), (2, 1)] {
                let mut mind = Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3).with_orders(team, orders.clone());
                mind.step = 1;
                sim.npcs.push(crate::sim::characters::Npc { pos: [100.0 * k as f32, 0.0, 300.0], floor: 0.0, stance: Some(Stance::Stand), mind: Some(mind), name: format!("man{k}"), ..Default::default() });
            }
            sim
        };
        let mut sim = build(true);
        let ev = away_events(&mut sim, 1.0);
        let down: Vec<bool> = sim.npcs.iter().map(|n| n.health.is_dead()).collect();
        assert_eq!(down, [true, true, false], "the team of the man at the step, the other team lives");
        let crate::combat::NpcState::Dead { motion, .. } = sim.npcs[1].health.state else { panic!("not dead") };
        assert!(motion.starts_with("hw_bk") || motion.starts_with("thdu_3"), "falls as a shot in the back: {motion}");
        assert!(crate::sim::rules::fallen(&sim).contains("man1"));
        assert_eq!(sim.players[0].kills, 0, "no kill is anyone's");
        assert!(ev.iter().any(|e| matches!(e, crate::sim::Event::Log(l) if l.contains("takes its own life"))));
        let mut sim = build(false);
        away_events(&mut sim, 1.0);
        assert!(sim.npcs.iter().all(|n| !n.health.is_dead()), "dropped before version 88");
        // An explosion's word falls as a shot's does: the blast falls need a stronger hit than this wound is
        let fall = |word: &str| {
            let mut sim = build(true);
            sim.npcs[0].mind = Some(sim.npcs[0].mind.take().unwrap().with_orders(0, Rc::new(Orders { plan: Plan { route: vec![Step::KillTeam(original_ai::kill_self_wound(word))], ..Plan::default() }, ..Orders::default() })));
            away_events(&mut sim, 1.0);
            let crate::combat::NpcState::Dead { motion, .. } = sim.npcs[0].health.state else { panic!("not dead") };
            motion
        };
        assert_eq!(fall("ExplosionToChestFront"), fall("BulletToChestFront"));
        assert!(!fall("ExplosionToChestFront").starts_with("thdu_e"));
    }

    // PlayAnimation: the startle plays through where it stands and the plan waits for it; an action whose motion is not
    // written down, and a word the table lacks, end the step at once
    #[test]
    fn a_plan_animation_plays_once_and_the_plan_waits_for_it() {
        let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::Animate(Some(original_ai::GENERIC_STARTLE)), Step::Guard(10000.0)], Roe::Defend, &[]);
        sim.plan_steps = true;
        away_events(&mut sim, 1.0);
        let (n, m) = (&sim.npcs[0], sim.npcs[0].mind.as_ref().unwrap());
        assert!(n.gesture.is_some() && m.step == 0 && matches!(m.doing, Some(Doing::Animate { .. })), "{:?} step {} {:?}", n.gesture, m.step, m.doing);
        away_events(&mut sim, 3.0);
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert!(m.step >= 1 && m.doing.is_none(), "step {} {:?}", m.step, m.doing);
        // A word the table lacks ends the step at once
        let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::Animate(None), Step::Guard(10000.0)], Roe::Defend, &[]);
        sim.plan_steps = true;
        away_events(&mut sim, 1.0);
        assert!(sim.npcs[0].gesture.is_none() && sim.npcs[0].mind.as_ref().unwrap().step >= 1);
        // Before version 88 the step was dropped
        let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::Animate(Some(original_ai::GENERIC_STARTLE)), Step::Guard(10000.0)], Roe::Defend, &[]);
        away_events(&mut sim, 1.0);
        assert!(sim.npcs[0].gesture.is_none());
    }

    /// Whether the game has this sound file (a path under data/sound)
    fn has_sound(file: &str) -> bool {
        crate::gamedata::resolve(&std::path::Path::new("data/sound").join(file)).is_some()
    }

    // PlaySound of a hostage's cue: a terrorist says it in the hostage's words with his own voice's letter (or the second
    // voice's t2), and a file the game lacks plays nothing: the step still ends
    #[test]
    fn a_hostage_cue_is_said_in_the_hostage_words_with_the_terrorists_voice() {
        use crate::voice::TerroristVoice as V;
        let say = |cue: &str, voice: V| {
            let word = original_ai::PLAY_SOUNDS.iter().position(|(n, _)| *n == cue).unwrap();
            let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::Say(Some(word)), Step::Guard(10000.0)], Roe::Defend, &[]);
            sim.plan_steps = true;
            sim.npcs[0].voice = voice;
            let ev = away_events(&mut sim, 1.0);
            (said_by(&ev, 0), sim.npcs[0].mind.as_ref().unwrap().step)
        };
        for (cue, voice, file) in [("LeadTheWay", V::Usual, "English/heh_esc2.wav"), ("IllWaitHere", V::Usual, "English/heh_sty1.wav"),
                                   ("HostageStartle1", V::Second, "t2/t2_strt1.wav"), ("HostagePanic3", V::Second, "t2/t2_pan3.wav")] {
            let (heard, step) = say(cue, voice);
            let expect: Vec<String> = if has_sound(file) { vec![file.to_string()] } else { Vec::new() };
            assert_eq!(heard, expect, "{cue}");
            assert!(step >= 1, "{cue}: on to its next step: {step}");
        }
        for (cue, voice) in [("AmISafe", V::Usual), ("LeadTheWay", V::Russian), ("HostageScream1", V::Second)] {
            let (heard, step) = say(cue, voice);
            assert!(heard.is_empty() && step >= 1, "{cue}: {heard:?} {step}");
        }
    }

    // The team's EngageHostages flag on: a terrorist fires on the threat hostage it targets or hunts, whoever of the team set
    // the flag, the operatives in the game or not
    #[test]
    fn with_the_teams_engage_hostages_on_a_targeted_threat_hostage_is_fired_on() {
        for observer in [true, false] {
            // Its own step sets the team's flag
            let Some(mut sim) = enemy_hunt(vec![Step::EngageHostages(true), Step::Target("Hostage1".into()), Step::Guard(10000.0)], true) else { return };
            let fired = fired_on_hostage(&mut sim, 10.0, observer);
            assert!(fired && sim.npcs[1].health.is_dead(), "observer {observer}: fired {fired}");
            assert!(sim.npcs[0].mind.as_ref().unwrap().orders.engage_hostages.get(), "the step sets the team's flag");
            // A teammate's own step sets it: the flag is the team's
            let Some(mut sim) = enemy_hunt(vec![Step::Target("Hostage1".into()), Step::Guard(10000.0)], true) else { return };
            with_teammate(&mut sim, vec![Step::EngageHostages(true), Step::Guard(10000.0)]);
            assert!(fired_on_hostage(&mut sim, 10.0, observer) && sim.npcs[1].health.is_dead(), "observer {observer}");
            assert!(!sim.npcs[0].mind.as_ref().unwrap().engage_hostages, "the targeting man ran no EngageHostages step");
        }
        // Off again (EngageHostagesOff), the target is only watched
        let Some(mut sim) = enemy_hunt(vec![Step::EngageHostages(true), Step::EngageHostages(false), Step::Target("Hostage1".into()), Step::Guard(10000.0)], true) else { return };
        assert!(!fired_on_hostage(&mut sim, 10.0, true) && !sim.npcs[1].health.is_dead());
    }

    /// Gives the terrorist (character 0) a teammate (character 2, unarmed, out of the way) of its own team, running
    /// `route` as the team's trigger plan it has turned to
    fn with_teammate(sim: &mut crate::sim::Sim, route: Vec<Step>) {
        let old = sim.npcs[0].mind.as_ref().unwrap().orders.clone();
        let reaction = Reaction { name: "mate".into(), priority: 0, only: false, when: vec![Condition::Time(1.0e9)], plan: Plan { route, ..Plan::default() } };
        let orders = Rc::new(Orders { plan: old.plan.clone(), reactions: vec![reaction], ..Orders::default() });
        let mind = sim.npcs[0].mind.take().unwrap().with_orders(0, orders.clone());
        sim.npcs[0].mind = Some(mind);
        let mut mate = Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3).with_orders(0, orders);
        mate.active = Some(0);
        sim.npcs.push(crate::sim::characters::Npc { pos: [-300.0, sim.npcs[0].pos[1], 300.0], stance: Some(Stance::Stand), mind: Some(mate), ..Default::default() });
    }

    // The licence is taken once, as the SearchAndDestroy begins: begun with the team's flag on, it takes none, so a
    // teammate's EngageHostagesOff while the hunt goes on leaves it not firing
    #[test]
    fn a_hunt_begun_with_the_teams_flag_on_takes_no_hostage_licence_and_stops_firing_when_the_flag_goes_off() {
        let Some(mut sim) = enemy_hunt(vec![Step::EngageHostages(true), Step::Hunt("Hostage1".into()), Step::Guard(10000.0)], true) else { return };
        // The teammate turns the flag off a second in, before the hunter can see the hostage
        with_teammate(&mut sim, vec![Step::Guard(1.0), Step::EngageHostages(false), Step::Guard(10000.0)]);
        sim.npcs[0].mind.as_mut().unwrap().sight = 1.0;
        assert!(!fired_on_hostage(&mut sim, 2.0, true));
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert!(!m.orders.engage_hostages.get() && !m.hostage_licence && m.step == 1, "flag {} licence {} step {}", m.orders.engage_hostages.get(), m.hostage_licence, m.step);
        sim.npcs[0].mind.as_mut().unwrap().sight = 4000.0;
        assert!(!fired_on_hostage(&mut sim, 8.0, true) && !sim.npcs[1].health.is_dead());
        assert!(!sim.npcs[0].mind.as_ref().unwrap().hostage_licence);
        // With the flag on all along it fires
        let Some(mut sim) = enemy_hunt(vec![Step::EngageHostages(true), Step::Hunt("Hostage1".into()), Step::Guard(10000.0)], true) else { return };
        with_teammate(&mut sim, vec![Step::Guard(10000.0)]);
        assert!(fired_on_hostage(&mut sim, 10.0, true));
    }

    // Only a hostage licenses: a SearchAndDestroy on a man of the mission who is no hostage takes no licence
    #[test]
    fn a_hunt_on_a_character_who_is_no_hostage_takes_no_licence() {
        let Some(mut sim) = enemy_hunt(vec![Step::Hunt("Hostage1".into()), Step::Guard(10000.0)], true) else { return };
        // The mission's roles say character 1 is a corpse it lays out, not a hostage
        sim.start_rules(crate::sim::rules::MissionRules::new(crate::mission::Kind::HostageRescue, crate::objectives::VicCond::default(), vec![crate::sim::rules::Role::Terrorist, crate::sim::rules::Role::Corpse], None));
        assert!(!fired_on_hostage(&mut sim, 3.0, true));
        assert!(!sim.npcs[0].mind.as_ref().unwrap().hostage_licence);
    }

    // SearchAndDestroy on a named hostage with the team's flag off licenses the terrorist to fire on them; with the flag on it
    // fires by the flag and takes no licence
    #[test]
    fn a_search_and_destroy_on_a_named_hostage_fires_with_the_teams_flag_off() {
        for observer in [true, false] {
            let Some(mut sim) = enemy_hunt(vec![Step::Hunt("Hostage1".into()), Step::Guard(10000.0)], true) else { return };
            let fired = fired_on_hostage(&mut sim, 10.0, observer);
            let m = sim.npcs[0].mind.as_ref().unwrap();
            assert!(fired && sim.npcs[1].health.is_dead() && m.hostage_licence && !m.orders.engage_hostages.get(), "observer {observer}: fired {fired}");
        }
        let Some(mut sim) = enemy_hunt(vec![Step::EngageHostages(true), Step::Hunt("Hostage1".into()), Step::Guard(10000.0)], true) else { return };
        assert!(fired_on_hostage(&mut sim, 10.0, true));
        assert!(!sim.npcs[0].mind.as_ref().unwrap().hostage_licence);
        // Before version 97 a hunt with engaging hostages off went to them and did not fire
        let Some(mut sim) = hunt(false) else { return };
        sim.plan_steps = true;
        assert!(!fired_on_hostage(&mut sim, 6.0, true) && !sim.npcs[1].health.is_dead());
    }

    // A hostage whose file says it is no terrorist threat is never fired on: not with the team's flag on, not hunted
    #[test]
    fn a_hostage_who_is_no_terrorist_threat_is_never_fired_on() {
        let routes = [
            vec![Step::EngageHostages(true), Step::Target("Hostage1".into()), Step::Guard(10000.0)],
            vec![Step::EngageHostages(true), Step::Hunt("Hostage1".into()), Step::Guard(10000.0)],
            vec![Step::Hunt("Hostage1".into()), Step::Guard(10000.0)],
        ];
        for route in routes {
            for observer in [true, false] {
                let Some(mut sim) = enemy_hunt(route.clone(), false) else { return };
                assert!(!fired_on_hostage(&mut sim, 10.0, observer) && !sim.npcs[1].health.is_dead(), "{route:?} observer {observer}");
            }
        }
    }

    // TargetActor on a character who is not a hostage: the terrorist goes for them and watches them, and does not fire on them
    #[test]
    fn a_targeted_terrorist_is_approached_and_not_fired_on() {
        let Some(mut sim) = hunt_route(vec![Step::Target("Hostage1".into()), Step::Guard(10000.0)]) else { return };
        sim.plan_steps = true;
        sim.npcs[1].terrorist = true;
        let fired = away(&mut sim, 10.0).iter().any(|l| l.contains("fires at character 1"));
        assert!(!fired && !sim.npcs[1].health.is_dead());
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().step, 0, "it stays on the step");
    }

    /// As `enemy_hunt`, with the SearchAndDestroy step run as the original's (`Sim::hunt_holds`)
    fn held_hunt(route: Vec<Step>, threat: bool) -> Option<crate::sim::Sim> {
        let mut sim = enemy_hunt(route, threat)?;
        sim.hunt_holds = true;
        Some(sim)
    }

    // SearchAndDestroy on a hostage who is no enemy (his file says he is no terrorist threat, the team's flag on): the
    // terrorist walks to him, stops where it sees him, turns and aims at him and never fires; the step ends only when he
    // falls. With the player in the room it fights the player, and still never fires on the hostage nor gives the step up.
    #[test]
    fn a_hunted_hostage_who_is_no_enemy_is_watched_from_where_he_is_seen_and_the_hunt_ends_only_when_he_falls() {
        let route = || vec![Step::EngageHostages(true), Step::Hunt("Hostage1".into()), Step::Move([-300.0, 0.0, 300.0])];
        for observer in [true, false] {
            let Some(mut sim) = held_hunt(route(), false) else { return };
            let fired = fired_on_hostage(&mut sim, 4.0, observer);
            let at = sim.npcs[0].pos;
            let fired = fired_on_hostage(&mut sim, 6.0, observer) || fired;
            let (n, h) = (&sim.npcs[0], &sim.npcs[1]);
            assert!(!fired && !h.health.is_dead(), "observer {observer}: fired {fired}, hostage hp {}", h.health.hp);
            assert_eq!(n.mind.as_ref().unwrap().step, 1, "observer {observer}: it stays on the step");
            if !observer {
                continue;
            }
            // It stopped where it saw him, well short of him, and turned and aimed at him
            let flat = |a: V3, b: V3| (a[0] - b[0]).hypot(a[2] - b[2]);
            assert!(flat(at, n.pos) < 1.0 && flat(n.pos, h.pos) > 150.0, "at {:?} then {:?}, the hostage at {:?}", at, n.pos, h.pos);
            let want = (h.pos[0] - n.pos[0]).atan2(h.pos[2] - n.pos[2]).to_degrees();
            let off = (n.yaw - want + 540.0).rem_euclid(360.0) - 180.0;
            assert!(off.abs() < 5.0 && n.aiming, "faces {} for {want}, aiming {}", n.yaw, n.aiming);
            // He falls: the step ends and the next is walked
            sim.npcs[1].health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: 0.0 };
            fired_on_hostage(&mut sim, 1.0, observer);
            assert!(sim.npcs[0].mind.as_ref().unwrap().step >= 2, "step {}", sim.npcs[0].mind.as_ref().unwrap().step);
        }
    }

    // A hunted man who has surrendered is still hunted: the step ends on him gone, down or dead only. Before version 98 his
    // surrender ended it.
    #[test]
    fn a_surrendered_target_ends_the_hunt_only_by_the_older_rule() {
        for (holds, observer) in [(true, true), (true, false), (false, true)] {
            let Some(mut sim) = enemy_hunt(vec![Step::Hunt("Hostage1".into()), Step::Guard(10000.0)], false) else { return };
            sim.hunt_holds = holds;
            let mut gave_up = Mind::new(Alertness::Bored, 0.4, 0.3, 0.0, MP5K, 30, 3);
            gave_up.spent = Some(Spent::Surrendered);
            sim.npcs[1].mind = Some(gave_up);
            fired_on_hostage(&mut sim, 3.0, observer);
            let step = sim.npcs[0].mind.as_ref().unwrap().step;
            assert_eq!(step == 0, holds, "rule {holds}, observer {observer}: step {step}");
        }
    }

    // SearchAndDestroy out of sight: the way to the hunted man is made at once, followed for twenty seconds, then made again
    // if he moved, else kept with the clock started over; a way that has run out is made again
    #[test]
    fn a_hunts_way_is_made_again_after_twenty_seconds_out_of_sight_and_only_if_the_target_moved_or_the_way_ran_out() {
        assert_eq!(HUNT_LOST_SECONDS, 20.0);
        let s = HUNT_LOST_SECONDS;
        let mut t = TargetActor { key: (None, 0), who: 1, timer: f32::MAX, at: None, aside: Vec::new() };
        let (here, there) = ([10.0, 0.0, 20.0], [500.0, 0.0, 20.0]);
        assert!(t.advance_for(0.1, false, here, s), "the first tick makes it");
        t.rebuilt(here);
        assert!(!t.advance_for(10.0, true, there, s) && !t.advance_for(9.9, true, there, s), "under way for twenty seconds: kept, though he moved");
        assert!(t.advance_for(0.2, true, there, s), "past twenty seconds and he moved: made again");
        t.rebuilt(there);
        assert!(!t.advance_for(21.0, true, [500.0, 0.0, 20.00001], s) && t.timer == 0.0, "past twenty seconds and he has not moved: kept, the clock started over");
        assert!(t.advance_for(0.1, false, there, s), "a way that has run out is made again");
    }

    /// Runs the game `seconds`, the player in the room or observing, calling `each` after every tick
    fn run_with(sim: &mut crate::sim::Sim, seconds: f32, observer: bool, mut each: impl FnMut(&mut crate::sim::Sim)) {
        sim.god = true;
        let input = if observer { crate::sim::Input { observer: Some([0.0, 0.0, -350.0]), ..Default::default() } } else { crate::sim::Input::default() };
        for _ in 0..(seconds / crate::sim::TICK) as usize {
            sim.tick(&[input], crate::sim::TICK);
            each(sim);
        }
    }

    fn flat(a: V3, b: V3) -> f32 {
        (a[0] - b[0]).hypot(a[2] - b[2])
    }

    /// The hunter's (character 0's) hunt state: where its way was last made for, and its clock
    fn hunt_state(sim: &crate::sim::Sim) -> (Option<V3>, f32, usize) {
        let m = sim.npcs[0].mind.as_ref().unwrap();
        let t = m.target_actor.as_ref().unwrap();
        (t.at, t.timer, t.aside.len())
    }

    // A hunter whose man stands where no way leads looks again only after a pause, as rr's old hunt did, and leaves the
    // searches of the other ticks to another terrorist, who walks his plan
    #[test]
    fn a_hunt_with_no_way_to_its_man_looks_again_only_after_a_pause_and_leaves_searches_to_others() {
        let Some(mut sim) = held_hunt(vec![Step::EngageHostages(true), Step::Hunt("Hostage1".into()), Step::Guard(10000.0)], false) else { return };
        // The hostage out of the level, where no floor is
        (sim.npcs[1].pos[0], sim.npcs[1].pos[2]) = (5000.0, 5000.0);
        // Two legs: the second needs a search of its own once the first is walked
        let orders = Rc::new(Orders { plan: Plan { route: vec![Step::Move([-300.0, 0.0, -300.0]), Step::Move([300.0, 0.0, -300.0]), Step::Guard(10000.0)], ..Plan::default() }, ..Orders::default() });
        let walker = Mind::new(Alertness::Bored, 0.4, 0.3, 1.0, MP5K, 30, 3).with_orders(1, orders);
        let from = [-300.0, sim.npcs[0].pos[1], 300.0];
        sim.npcs.push(crate::sim::characters::Npc { pos: from, stance: Some(Stance::Stand), mind: Some(walker), ..Default::default() });
        // Each search starts the hunt's clock again: a tick that ends with it at 0 made one
        let (mut searches, mut last) = (0, f32::MAX);
        let mut zero_ticks = 0;
        run_with(&mut sim, 6.0, true, |sim| {
            zero_ticks += (sim.npcs[0].mind.as_ref().unwrap().target_actor.as_ref().map_or(1.0, |t| t.timer) == 0.0) as usize;
            let timer = sim.npcs[0].mind.as_ref().unwrap().target_actor.as_ref().map_or(f32::MAX, |t| t.timer);
            if timer == 0.0 && last != 0.0 || timer < last {
                searches += 1;
            }
            last = timer;
        });
        assert!((1..=7).contains(&searches) && zero_ticks <= 7, "{searches} searches, {zero_ticks} ticks just after one, in 6 s");
        assert!(flat(sim.npcs[2].pos, [300.0, 0.0, -300.0]) < 60.0, "the other terrorist stood at {:?}, short of its second leg's end (from {from:?})", sim.npcs[2].pos);
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().step, 1);
    }

    // The licence is taken on each full sighting of the hunted hostage while the team's flag is off: a hunt begun with the
    // flag on, the flag then turned off, licenses the terrorist when it sees him, and it fires on him (a threat). Before
    // version 98 it was taken only as the hunt began, so it did not fire (see the test above).
    #[test]
    fn a_hunt_takes_the_licence_on_sight_once_the_teams_flag_is_off() {
        let Some(mut sim) = held_hunt(vec![Step::EngageHostages(true), Step::Hunt("Hostage1".into()), Step::Guard(10000.0)], true) else { return };
        with_teammate(&mut sim, vec![Step::Guard(1.0), Step::EngageHostages(false), Step::Guard(10000.0)]);
        sim.npcs[0].mind.as_mut().unwrap().sight = 1.0;
        assert!(!fired_on_hostage(&mut sim, 2.0, true));
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert!(!m.orders.engage_hostages.get() && !m.hostage_licence && m.step == 1, "flag {} licence {} step {}", m.orders.engage_hostages.get(), m.hostage_licence, m.step);
        sim.npcs[0].mind.as_mut().unwrap().sight = 4000.0;
        assert!(fired_on_hostage(&mut sim, 10.0, true) && sim.npcs[1].health.is_dead());
        assert!(sim.npcs[0].mind.as_ref().unwrap().hostage_licence);
    }

    // Out of sight at the start, the hunter walks toward the hostage and stops where it first sees him in full, short of him
    #[test]
    fn a_hunter_walks_until_it_sees_its_man_and_stops_there() {
        let Some(mut sim) = held_hunt(vec![Step::EngageHostages(true), Step::Hunt("Hostage1".into()), Step::Guard(10000.0)], false) else { return };
        // It sees 420 units, bored: the hostage, 670 off, is out of its sight
        sim.npcs[0].mind.as_mut().unwrap().sight = 700.0;
        let start = sim.npcs[0].pos;
        run_with(&mut sim, 4.0, true, |_| {});
        let stop = sim.npcs[0].pos;
        run_with(&mut sim, 4.0, true, |_| {});
        let (n, h) = (&sim.npcs[0], &sim.npcs[1]);
        assert!(flat(start, stop) > 100.0, "it walked from {start:?} to {stop:?}");
        assert!(flat(stop, n.pos) < 1.0, "it stopped at {stop:?}, then stood at {:?}", n.pos);
        assert!((150.0..450.0).contains(&flat(n.pos, h.pos)), "{} from him", flat(n.pos, h.pos));
        assert!(n.aiming && n.mind.as_ref().unwrap().step == 1);
    }

    // Out of sight on its way: the way is kept for twenty seconds though the hunted man moved, made again for where he is
    // after that; if he has not moved it is kept and the clock starts again. The hunter is held where it stands, so its way
    // never runs out.
    #[test]
    fn a_hunters_way_is_made_again_after_twenty_seconds_only_if_its_man_moved() {
        for moved in [true, false] {
            let Some(mut sim) = held_hunt(vec![Step::EngageHostages(true), Step::Hunt("Hostage1".into()), Step::Guard(10000.0)], false) else { return };
            sim.npcs[0].mind.as_mut().unwrap().sight = 1.0;
            let (start, a) = (sim.npcs[0].pos, sim.npcs[1].pos);
            let hold = |sim: &mut crate::sim::Sim| sim.npcs[0].pos = start;
            run_with(&mut sim, 0.5, true, hold);
            assert!(hunt_state(&sim).0.is_some_and(|at| flat(at, a) < 1.0), "made for {:?}", hunt_state(&sim).0);
            if moved {
                (sim.npcs[1].pos[0], sim.npcs[1].pos[2]) = (-300.0, -300.0);
            }
            let b = sim.npcs[1].pos;
            run_with(&mut sim, 19.0, true, hold);
            let (at, _, _) = hunt_state(&sim);
            assert!(at.is_some_and(|at| flat(at, a) < 1.0), "moved {moved}: made again before twenty seconds, for {at:?}");
            assert!(!sim.npcs[0].mind.as_ref().unwrap().path.is_empty());
            run_with(&mut sim, 1.5, true, hold);
            let (at, timer, _) = hunt_state(&sim);
            assert!(at.is_some_and(|at| flat(at, b) < 1.0), "moved {moved}: after twenty seconds made for {at:?}, he is at {b:?}");
            assert!(timer < 2.0, "moved {moved}: the clock at {timer}");
        }
    }

    // In sight its way waits; when the hunted man leaves its sight it goes on with that way, not a new one
    #[test]
    fn a_hunter_goes_on_with_its_waiting_way_when_its_man_leaves_its_sight() {
        let Some(mut sim) = held_hunt(vec![Step::EngageHostages(true), Step::Hunt("Hostage1".into()), Step::Guard(10000.0)], false) else { return };
        sim.npcs[0].mind.as_mut().unwrap().sight = 700.0;
        let a = sim.npcs[1].pos;
        run_with(&mut sim, 5.0, true, |_| {});
        let (at, _, aside) = hunt_state(&sim);
        assert!(at.is_some_and(|at| flat(at, a) < 1.0) && aside > 0, "made for {at:?}, {aside} points waiting");
        let stop = sim.npcs[0].pos;
        // He goes out of its sight, to the far corner
        (sim.npcs[1].pos[0], sim.npcs[1].pos[2]) = (-450.0, 450.0);
        run_with(&mut sim, 1.0, true, |_| {});
        let m = sim.npcs[0].mind.as_ref().unwrap();
        let end = m.path.last().map(|p| p.0);
        assert!(end.is_some_and(|e| flat(e, a) < 60.0), "its way ends at {end:?}, the old place {a:?}");
        assert!(hunt_state(&sim).0.is_some_and(|at| flat(at, a) < 1.0) && flat(stop, sim.npcs[0].pos) > 20.0);
    }

    // A fight with the player keeps the hunt's way waiting; once the player is gone the hunt goes on, and the hunter
    // stops again where it sees the hostage
    #[test]
    fn a_fight_with_the_player_keeps_the_hunts_way_and_the_hunt_goes_on_after() {
        let Some(mut sim) = held_hunt(vec![Step::EngageHostages(true), Step::Hunt("Hostage1".into()), Step::Guard(10000.0)], false) else { return };
        sim.npcs[0].mind.as_mut().unwrap().sight = 700.0;
        run_with(&mut sim, 0.4, true, |_| {});
        assert!(!sim.npcs[0].mind.as_ref().unwrap().path.is_empty(), "under way");
        // The player shows himself in front of it: it sees him and fights
        sim.npcs[0].mind.as_mut().unwrap().sight = 4000.0;
        let n = &sim.npcs[0];
        sim.npcs[0].yaw = (0.0 - n.pos[0]).atan2(-350.0 - n.pos[2]).to_degrees();
        let mut fought = false;
        run_with(&mut sim, 3.0, false, |sim| {
            let m = sim.npcs[0].mind.as_ref().unwrap();
            if m.target.is_some() {
                fought = true;
                assert!(m.target_actor.as_ref().is_some_and(|t| !t.aside.is_empty()) || !m.path.is_empty(), "the hunt's way was dropped in the fight");
            }
        });
        assert!(fought);
        sim.npcs[0].mind.as_mut().unwrap().sight = 700.0;
        run_with(&mut sim, 15.0, true, |_| {});
        let (n, h) = (&sim.npcs[0], &sim.npcs[1]);
        let m = n.mind.as_ref().unwrap();
        assert!(m.target.is_none() && m.step == 1 && !h.health.is_dead());
        // Made alert by the fight it sees as far as its sight goes
        let want = (h.pos[0] - n.pos[0]).atan2(h.pos[2] - n.pos[2]).to_degrees();
        let off = (n.yaw - want + 540.0).rem_euclid(360.0) - 180.0;
        assert!((150.0..700.0).contains(&flat(n.pos, h.pos)) && n.aiming && off.abs() < 5.0, "{} from him, aiming {}, facing {off} off", flat(n.pos, h.pos), n.aiming);
    }

    // A hunter that hears something while on its way, and sees its man in full, still stops where it sees him
    #[test]
    fn a_hunter_that_hears_something_still_stops_where_it_sees_its_man() {
        let Some(mut sim) = held_hunt(vec![Step::EngageHostages(true), Step::Hunt("Hostage1".into()), Step::Guard(10000.0)], false) else { return };
        sim.npcs[0].mind.as_mut().unwrap().sight = 700.0;
        let (start, a) = (sim.npcs[0].pos, sim.npcs[1].pos);
        run_with(&mut sim, 0.5, true, |_| {});
        assert!(!sim.npcs[0].mind.as_ref().unwrap().path.is_empty(), "under way");
        // From now on it hears a sound where the hostage stands, over and over
        run_with(&mut sim, 6.0, true, |sim| {
            let now = sim.time;
            sim.npcs[0].mind.as_mut().unwrap().heard = Some(([a[0], 0.0, a[2]], now));
        });
        let (n, h) = (&sim.npcs[0], &sim.npcs[1]);
        assert!(flat(start, n.pos) > 50.0, "it did not go on: at {:?}", n.pos);
        assert!(flat(n.pos, h.pos) > 150.0, "it walked up to {} from him", flat(n.pos, h.pos));
    }

    // KillSelf: a member who surrendered dies too, a member already down stays as he is, and the bodies are ones no terrorist
    // is startled by (the mission lays corpses out the same way)
    #[test]
    fn kill_self_takes_a_surrendered_member_and_leaves_bodies_that_alarm_no_one() {
        let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::KillTeam(original_ai::kill_self_wound("BulletToChestFront")), Step::Guard(10000.0)], Roe::Defend, &[]);
        sim.plan_steps = true;
        let orders = sim.npcs[0].mind.as_ref().unwrap().orders.clone();
        for k in [1, 2] {
            let mut mind = Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3).with_orders(0, orders.clone());
            mind.step = 1;
            sim.npcs.push(crate::sim::characters::Npc { pos: [100.0 * k as f32, 0.0, 300.0], floor: 0.0, stance: Some(Stance::Stand), mind: Some(mind), name: format!("man{k}"), ..Default::default() });
        }
        sim.npcs[1].mind.as_mut().unwrap().spent = Some(Spent::Surrendered);
        sim.npcs[2].health.hp = 0.0;
        sim.npcs[2].health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: -5.0 };
        away_events(&mut sim, 1.0);
        let fell = |n: &crate::sim::characters::Npc| match n.health.state {
            crate::combat::NpcState::Dead { motion, start } => Some((motion, start)),
            _ => None,
        };
        assert!(fell(&sim.npcs[0]).is_some() && fell(&sim.npcs[1]).is_some(), "the team goes down, a surrendered man with it");
        assert_eq!(fell(&sim.npcs[2]), Some(("thdu_1", -5.0)), "a man already down stays as he is");
        assert!(sim.npcs[0].removed && sim.npcs[1].removed && !sim.npcs[2].removed);
    }

    // PlayAnimation: a reaction with no motion file in the game waits four seconds, as does the one that has no motion at
    // all (a hand checking a body); the others (a salute) go on after one update, the hand gesture whose file is not in the
    // game too
    #[test]
    fn a_plan_animation_waits_as_its_action_does() {
        let step_after = |id: u8, seconds: f32| {
            let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::Animate(Some(id)), Step::Guard(10000.0)], Roe::Defend, &[]);
            sim.plan_steps = true;
            away_events(&mut sim, seconds);
            sim.npcs[0].mind.as_ref().unwrap().step
        };
        for id in [0x4e, 0x4d, 0x47] {
            assert_eq!(step_after(id, 3.0), 0, "action {id:#x} is still at it after 3 s");
            assert!(step_after(id, 5.0) >= 1, "action {id:#x} is done after 5 s");
        }
        for id in [0xad, 0x54] {
            assert!(step_after(id, 0.5) >= 1, "action {id:#x} goes on at once");
        }
    }

    // PlayAnimation with the motions: a hand gesture plays to its end and the plan waits for it, a salute plays out on the
    // body as the plan goes on
    #[test]
    fn a_plan_animation_plays_its_named_motion() {
        let play = |id: u8| {
            let mut sim = hunt_route(vec![Step::Animate(Some(id)), Step::Guard(10000.0)])?;
            sim.plan_steps = true;
            away_events(&mut sim, 0.4);
            let n = &sim.npcs[0];
            Some((n.gesture.map(|g| g.0), n.mind.as_ref().unwrap().step.min(1)))
        };
        if let Some(played) = play(0x55) {
            assert_eq!(played, (Some("rag_2"), 0));
        }
        if let Some(played) = play(0xad) {
            assert_eq!(played, (Some("salute"), 1));
        }
        // The hand gesture with no motion in the game plays nothing and does not hold the plan for ever
        if let Some(played) = play(0x54) {
            assert_eq!(played, (None, 1));
        }
    }

    // TargetActor's approach: made at once for where the target is, kept while it is under way for ten seconds out of sight,
    // made again then if they have moved, else kept with the clock started over; a path that has run out is made again
    #[test]
    fn a_target_approach_is_made_again_as_the_ten_seconds_and_the_target_say() {
        let mut t = TargetActor { key: (None, 0), who: 1, timer: f32::MAX, at: None, aside: Vec::new() };
        let here = [10.0, 0.0, 20.0];
        assert!(t.advance(0.1, false, here), "the first tick makes it");
        t.rebuilt(here);
        assert!(!t.advance(5.0, true, here) && !t.advance(4.0, true, [500.0, 0.0, 20.0]), "under way for ten seconds: not made again, though they moved");
        assert!(t.advance(2.0, true, [500.0, 0.0, 20.0]), "past ten seconds and they moved: made again");
        t.rebuilt([500.0, 0.0, 20.0]);
        assert!(!t.advance(11.0, true, [500.0, 0.0, 20.0]) && t.timer == 0.0, "past ten seconds and they have not: kept, the clock started over");
        assert!(t.advance(0.1, false, [500.0, 0.0, 20.0]), "a path that has run out is made again");
    }

    // TargetActor out of sight: the approach is one path to where the target is, made at once and kept while under way
    #[test]
    fn a_target_out_of_sight_is_approached_by_a_path_to_where_they_are() {
        let Some(mut sim) = hunt_route(vec![Step::Target("Hostage1".into()), Step::Guard(10000.0)]) else { return };
        sim.plan_steps = true;
        sim.npcs[0].mind.as_mut().unwrap().sight = 1.0;
        away(&mut sim, 0.5);
        let hostage = [sim.npcs[1].pos[0], sim.npcs[1].floor, sim.npcs[1].pos[2]];
        let m = sim.npcs[0].mind.as_ref().unwrap();
        let t = m.target_actor.as_ref().unwrap();
        assert_eq!(t.at, Some(hostage));
        assert!(!m.path.is_empty() && t.timer < 1.0 && m.step == 0, "path {} timer {} step {}", m.path.len(), t.timer, m.step);
    }

    #[test]
    fn a_radio_call_sets_off_the_alarm_for_every_team_but_only_from_a_terrorist_with_a_radio() {
        let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::UseRadio, Step::UseRadio], Roe::Defend, &[]);
        away(&mut sim, 1.0);
        assert!(!sim.tally.alarm, "a call takes a moment");
        let log = away(&mut sim, 3.0);
        assert!(sim.tally.alarm && sim.npcs[0].mind.as_ref().unwrap().awareness == 2, "{log:?}");
        assert_eq!(log.iter().filter(|l| l.contains("sets off the alarm")).count(), 1, "the second call adds nothing");
        // With no radio there is no call
        let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::UseRadio], Roe::Defend, &[]);
        sim.npcs[0].mind.as_mut().unwrap().radio = false;
        away(&mut sim, 4.0);
        assert!(!sim.tally.alarm);
        // Another team's plan for an alarm goes off
        let mut m = mind(Alertness::Bored).with_orders(1, Rc::new(Orders {
            reactions: vec![Reaction { name: "Alarm".into(), priority: 0, only: false, when: vec![Condition::Sound("Alarm".into())], plan: Plan { roe: Roe::Advance, ..Plan::default() } }],
            ..Orders::default()
        }));
        assert_eq!(m.react(TeamState::default(), |_| false, false), None);
        assert_eq!(m.react(TeamState { sounds: kind::ALARM, ..Default::default() }, |_| false, false), Some(0));
    }

    #[test]
    fn trigger_plans_go_off_by_time_and_by_each_kind_of_sound_heard() {
        let on = |when: Condition| Reaction { name: "r".into(), priority: 0, only: false, when: vec![when], plan: Plan::default() };
        let fires = |when: Condition, team: TeamState| {
            let mut m = mind(Alertness::Bored).with_orders(0, Rc::new(Orders { reactions: vec![on(when)], ..Orders::default() }));
            m.react(team, |_| false, false).is_some()
        };
        let time = |t| TeamState { time: t, ..Default::default() };
        assert!(!fires(Condition::Time(120.0), time(119.0)) && fires(Condition::Time(120.0), time(120.5)) && fires(Condition::Time(0.0), time(0.0)));
        let heard = |bits| TeamState { sounds: bits, ..Default::default() };
        for (word, bit, other) in [("Gunfire", kind::GUNFIRE, kind::DOOR), ("Door", kind::DOOR, kind::FOOTSTEP), ("Explosion", kind::EXPLOSION, kind::GUNFIRE),
                                   ("Footstep", kind::FOOTSTEP, kind::ALARM), ("Alarm", kind::ALARM, kind::DOOR)] {
            assert!(fires(Condition::Sound(word.into()), heard(bit)), "{word}");
            assert!(!fires(Condition::Sound(word.into()), heard(other)), "{word} by {other}");
        }
        // Combat is gunfire, a blast or a bullet striking
        assert!([kind::GUNFIRE, kind::EXPLOSION, kind::BULLET_HIT].iter().all(|&b| fires(Condition::Sound("Combat".into()), heard(b))));
    }

    fn plan_of(priority: u32, only: bool, when: Condition) -> Reaction {
        Reaction { name: format!("p{priority}"), priority, only, when: vec![when], plan: Plan::default() }
    }

    fn with_plans(reactions: Vec<Reaction>) -> Mind {
        mind(Alertness::Bored).with_orders(0, Rc::new(Orders { reactions, ..Orders::default() }))
    }

    #[test]
    fn trigger_plans_are_tried_lowest_number_first_and_the_later_read_first_among_equals() {
        assert_eq!(trigger_order(&[2, 1, 1, 0, 1]), [3, 4, 2, 1, 0]);
        let team = TeamState { time: 5.0, ..Default::default() };
        let mut m = with_plans(vec![plan_of(1, false, Condition::Time(0.0)), plan_of(1, false, Condition::Time(0.0))]);
        assert_eq!(m.react(team, |_| false, true), Some(1));
        // Ours keeps the first read
        let mut m = with_plans(vec![plan_of(1, false, Condition::Time(0.0)), plan_of(1, false, Condition::Time(0.0))]);
        assert_eq!(m.react(team, |_| false, false), Some(0));
    }

    #[test]
    fn a_firing_deletes_the_less_urgent_plans_for_good_and_re_arms_the_rest() {
        use Armed::{Armed as Ar, Deleted as De, Fired as Fi};
        let pr = [1, 2, 3, 2];
        // Plan 1 (priority 2) fires: 2 (priority 3) is deleted, 0 and its equal 3 are armed
        let after = after_firing(&[Ar; 4], &pr, 1, false);
        assert_eq!(after, [Ar, Fi, De, Ar]);
        // A deleted one stays deleted
        assert_eq!(after_firing(&after, &pr, 0, false), [Fi, De, De, De]);
        // A fired one is armed again by another's firing
        assert_eq!(after_firing(&[Fi, Ar, De, Ar], &pr, 1, false), [Ar, Fi, De, Ar]);
        // In a mind: a less urgent plan fires, a more urgent one then fires too, and the first is gone
        let team = TeamState { time: 5.0, ..Default::default() };
        let mut m = with_plans(vec![plan_of(2, false, Condition::Time(0.0)), plan_of(1, false, Condition::Time(100.0))]);
        assert_eq!(m.react(team, |_| false, true), Some(0));
        let later = TeamState { time: 200.0, ..Default::default() };
        assert_eq!(m.react(later, |_| false, true), Some(1));
        assert_eq!(m.trigger, [De, Fi]);
        assert_eq!(m.react(later, |_| false, true), None);
    }

    #[test]
    fn remove_same_priority_deletes_its_equals_too() {
        use Armed::{Armed as Ar, Deleted as De, Fired as Fi};
        let pr = [2, 2, 1];
        assert_eq!(after_firing(&[Ar; 3], &pr, 0, true), [Fi, De, Ar]);
        assert_eq!(after_firing(&[Ar; 3], &pr, 0, false), [Fi, Ar, Ar]);
    }

    #[test]
    fn with_the_rule_off_trigger_plans_fire_once_as_before() {
        let team = TeamState { time: 5.0, ..Default::default() };
        let mut m = with_plans(vec![plan_of(1, false, Condition::Time(0.0)), plan_of(2, false, Condition::Time(0.0))]);
        let got = [m.react(team, |_| false, false), m.react(team, |_| false, false), m.react(team, |_| false, false)];
        assert_eq!(got, [Some(0), Some(1), None]);
    }

    #[test]
    fn no_shipped_priority_is_negative() {
        let Ok(dir) = std::fs::read_dir("data/mission") else { return };
        for e in dir.flatten().filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("mdf"))) {
            let Ok(text) = std::fs::read(e.path()) else { continue };
            for line in String::from_utf8_lossy(&text).lines() {
                let l = line.trim();
                assert!(!(l.starts_with("Priority") && l[8..].trim().starts_with('-')), "{:?}: {l}", e.path());
            }
        }
    }


    #[test]
    fn a_cautious_plan_creeps_and_a_blitz_runs() {
        let gait = |roe, speed| mind(Alertness::Bored).with_orders(0, Rc::new(Orders { plan: Plan { roe, speed, ..Plan::default() }, ..Orders::default() })).plan_gait();
        assert_eq!(gait(Roe::Cautious, Speed::Normal), (Gait::Creep, CREEP_SPEED));
        assert_eq!(gait(Roe::Advance, Speed::Normal), (Gait::Walk, WALK_SPEED));
        assert_eq!(gait(Roe::Advance, Speed::Blitz), (Gait::Run, RUN_SPEED));
    }

    #[test]
    fn a_terrorist_closing_in_goes_to_where_it_last_saw_a_player_and_a_defender_does_not() {
        let go = |roe| {
            let mut sim = with_plan([0.0, 0.0, 300.0], vec![], roe, &[]);
            let m = sim.npcs[0].mind.as_mut().unwrap();
            (m.target, m.seen_at, m.last_seen) = (Some(0), -10.0, Some([300.0, 0.0, 300.0]));
            away(&mut sim, 3.0);
            at(&sim)[0]
        };
        assert!(go(Roe::Advance) > 100.0);
        assert!(go(Roe::Defend).abs() < 1.0);
    }

    // A door is heard along the rooms to its reach; a gun with a silencer only as far as its own, and
    // only as a stir; one without wakes the terrorist wholly
    #[test]
    fn doors_and_silenced_guns_are_heard_less_far_and_less_surely_than_gunfire() {
        let hear = |noise: (V3, f32, Noise)| {
            let mut sim = standoff([-450.0, 0.0, 0.0], 0.0);
            sim.npcs[0].mind.as_mut().unwrap().awareness = 0;
            sim.noises.push(noise);
            away(&mut sim, 0.1);
            let m = sim.npcs[0].mind.as_ref().unwrap();
            (m.heard.is_some(), m.awareness, m.sounds)
        };
        let at = [450.0, 50.0, 0.0];
        assert_eq!(hear((at, 800.0, Noise::Sound)).0, false, "a silenced gun 900 units off, reach 800");
        assert_eq!(hear((at, 917.0, Noise::Sound)), (true, 1, 0), "reach 917: a stir, no gunfire");
        assert_eq!(hear((at, 10000.0, Noise::Sound)), (true, 2, kind::GUNFIRE), "an unsuppressed one wakes it");
        assert_eq!(hear((at, 1200.0, Noise::Door)), (true, 1, kind::DOOR));
        assert_eq!(hear((at, 800.0, Noise::Door)).0, false);
        assert_eq!(hear((at, 15000.0, Noise::Blast)), (true, 2, kind::EXPLOSION));
    }

    // Black Ops' BT02 defend mission sends its wave's grenadier to a post to throw at the defended
    // room: it waits there, and throws as soon as a player is in that room
    #[test]
    fn a_real_missions_grenadier_throws_when_a_player_comes_into_the_area() {
        let (map, mission) = ("data/map/bt02/bt02.map", "data/mission/BT02_DEFMed.mdf");
        let model = "data/character/team_hrt/blue_M_a.CRP";
        if ![map, mission, model].iter().all(|p| std::path::Path::new(p).exists()) {
            return;
        }
        let setup = crate::net::proto::Setup { map: map.into(), mission: Some(mission.into()), model: model.into(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        // Our older rule, which files before `Sim::grenade_location` play
        sim.grenade_location = false;
        let (i, step, target) = sim.npcs.iter().enumerate().find_map(|(i, n)| {
            let m = n.mind.as_ref()?;
            let k = m.orders.plan.route.iter().position(|s| matches!(s, Step::Throw { grenade: Grenade::FragGrenade, from: Some(_), .. }))?;
            let Step::Throw { target, .. } = m.orders.plan.route[k] else { return None };
            (m.frags > 0).then_some((i, k, target))
        }).expect("a terrorist with a frag to throw from a post");
        // Its plan starts with a long guard: skip to the throw
        sim.npcs[i].mind.as_mut().unwrap().step = step;
        sim.add_player([target[0] + 30000.0, target[1], target[2]]).unwrap();
        // Flying free over the room it is aimed at: no one it sees, until control returns there
        let free = crate::sim::Input { observer: Some([target[0], target[1] + 170.0, target[2] + 60.0]), ..Default::default() };
        let mut log = Vec::new();
        let tick = |sim: &mut crate::sim::Sim, input: crate::sim::Input, log: &mut Vec<String>| {
            log.extend(sim.tick(&[input], crate::sim::TICK).into_iter().filter_map(|e| if let crate::sim::Event::Log(l) = e { Some(l) } else { None }));
        };
        // It walks to its post and waits there
        let mut ticks = 0;
        while sim.npcs[i].mind.as_ref().unwrap().ready_step != Some(step) && ticks < 60 * 30 {
            tick(&mut sim, free, &mut log);
            ticks += 1;
        }
        assert_eq!(sim.npcs[i].mind.as_ref().unwrap().ready_step, Some(step), "never got to its post: {log:?}");
        for _ in 0..(2.0 / crate::sim::TICK) as usize {
            tick(&mut sim, free, &mut log);
        }
        assert_eq!(sim.tally.grenades, 0, "threw with no one to throw at: {log:?}");
        // A player comes into the room it is aimed at: it throws, within its wind-up
        let still = crate::sim::Input::default();
        for _ in 0..(1.6 / crate::sim::TICK) as usize {
            tick(&mut sim, still, &mut log);
        }
        assert_eq!(sim.tally.grenades, 1, "{log:?}");
        // The grenade goes off near where it was aimed
        sim.god = true;
        for _ in 0..(3.5 / crate::sim::TICK) as usize {
            tick(&mut sim, free, &mut log);
        }
        let blast = log.iter().find_map(|l| l.split("grenade went off at (").nth(1)).unwrap_or_else(|| panic!("it never went off: {log:?}"));
        let v: Vec<f32> = blast.split(')').next().unwrap().split(',').map(|n| n.trim().parse().unwrap()).collect();
        let miss = crate::sim::dist3([v[0], v[1], v[2]], target);
        println!("{}", log.iter().filter(|l| l.contains("throws") || l.contains("winds") || l.contains("went off")).cloned().collect::<Vec<_>>().join("\n"));
        assert!(miss < 700.0, "went off {miss:.0} from its target: {v:?}");
    }

    // BT02's hard defence: its lone frag thrower's GrenadeLocation, run as the original's. It walks to the place it throws
    // from and throws there, with no one in the room it is aimed at, as soon as its power is up
    #[test]
    fn a_real_missions_grenade_location_is_thrown_from_its_post_with_no_one_there() {
        let (map, mission) = ("data/map/bt02/bt02.map", "data/mission/BT02_DEFHard.mdf");
        let model = "data/character/team_hrt/blue_M_a.CRP";
        if ![map, mission, model].iter().all(|p| std::path::Path::new(p).exists()) {
            return;
        }
        let setup = crate::net::proto::Setup { map: map.into(), mission: Some(mission.into()), model: model.into(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        assert!(sim.grenade_location, "a live game runs it as the original's");
        let (i, step, target, from) = sim.npcs.iter().enumerate().find_map(|(i, n)| {
            let m = n.mind.as_ref()?;
            let k = m.orders.plan.route.iter().position(|s| matches!(s, Step::Throw { grenade: Grenade::FragGrenade, from: Some(_), .. }))?;
            let Step::Throw { target, from: Some(from), .. } = m.orders.plan.route[k] else { return None };
            (n.name == "Frag" && m.frags > 0).then_some((i, k, target, from))
        }).expect("the frag thrower");
        // Its plan starts with a guard: skip to the throw
        sim.npcs[i].mind.as_mut().unwrap().step = step;
        sim.add_player([target[0] + 30000.0, target[1], target[2]]).unwrap();
        let free = crate::sim::Input { observer: Some([target[0] + 30000.0, target[1] + 170.0, target[2]]), ..Default::default() };
        let mut log = Vec::new();
        let mut took = None;
        for _ in 0..(30.0 / crate::sim::TICK) as usize {
            log.extend(sim.tick(&[free], crate::sim::TICK).into_iter().filter_map(|e| if let crate::sim::Event::Log(l) = e { Some(l) } else { None }));
            let n = &sim.npcs[i];
            if took.is_none() && matches!(n.mind.as_ref().unwrap().doing, Some(Doing::Lob(_))) {
                took = Some(([n.pos[0], n.floor, n.pos[2]], sim.time));
            }
            if sim.tally.grenades > 0 {
                break;
            }
        }
        let (post, took_t) = took.unwrap_or_else(|| panic!("never took the grenade: {log:?}"));
        assert!(((post[0] - from[0]).powi(2) + (post[2] - from[2]).powi(2)).sqrt() <= 31.0, "took it at {post:?}, its post {from:?}");
        assert_eq!(sim.tally.grenades, 1, "{log:?}");
        // (the standing hard throw's 19 frames of 0.03 s, at the most a load stretches them)
        let most = LOB_POWER / crate::grenade::POWER_RATE + 19.0 * 0.03 * 1.4 + 4.0 * crate::sim::TICK;
        assert!(sim.time - took_t <= most, "{} s at its post before it threw", sim.time - took_t);
        println!("{}", log.iter().filter(|l| l.contains("throws") || l.contains("takes")).cloned().collect::<Vec<_>>().join("\n"));
    }

    #[test]
    fn the_games_silenced_weapons_are_quieter_in_its_data_than_the_unsuppressed() {
        let Ok(text) = std::fs::read_to_string("data/sound/soundvol.txt") else { return };
        let reaches = crate::sound::reaches(&text);
        let reach = |wpn: &str| {
            let w = crate::weapon::read(&std::path::Path::new("data/kit").join(wpn)).ok()?;
            reaches.get(&w.sound?.to_ascii_lowercase()).copied()
        };
        let of = |names: [&'static str; 3]| names.into_iter().filter_map(|w| Some((w, reach(w)?))).collect::<Vec<_>>();
        let quiet = of(["tw_9mmsd.wpn", "sw_9mmsd.wpn", "pw_mp5sd.wpn"]);
        let loud = of(["tw_ak47.wpn", "tw_9mm.wpn", "sw_9mm.wpn"]);
        assert!(quiet.iter().all(|(_, r)| *r < 1100.0), "{quiet:?}");
        assert!(loud.iter().all(|(_, r)| *r >= 5000.0), "{loud:?}");
        assert!(!quiet.is_empty() && !loud.is_empty());
    }

    // The terrorist rules that follow the original's one brain (`Sim::original_brain`)

    /// A standoff 650 apart, the terrorist facing the player, the rule on, with its skill and
    /// alertness as given
    fn brain_standoff(at: V3, yaw: f32, skill: f32, alertness: Alertness) -> crate::sim::Sim {
        let mut sim = standoff(at, yaw);
        sim.original_brain = true;
        sim.god = true;
        let m = sim.npcs[0].mind.as_mut().unwrap();
        (m.skill, m.alertness, m.start) = (skill, alertness, alertness);
        sim
    }

    #[test]
    fn a_terrorist_waits_its_reaction_before_the_first_shot() {
        // Skill 50 and Alert: 0.65 s on the target before it may fire
        let mut sim = brain_standoff([0.0, 0.0, 300.0], 180.0, 0.5, Alertness::Alert);
        let shots = wait(&mut sim, 3.0);
        let first = *shots.first().expect("it fired");
        assert!(first >= 0.65, "fired at {first}");
        // The same terrorist with the rule off fires sooner
        let mut old = standoff([0.0, 0.0, 300.0], 180.0);
        old.god = true;
        let m = old.npcs[0].mind.as_mut().unwrap();
        (m.skill, m.alertness, m.start) = (0.5, Alertness::Alert, Alertness::Alert);
        let before = *wait(&mut old, 3.0).first().expect("it fired");
        assert!(before < 0.65, "the old rule fired at {before}");
    }

    #[test]
    fn with_the_closed_head_rule_a_terrorist_aims_at_the_head_only_once_its_spread_has_closed() {
        // The MP5K closes over 0.38 s: 0.25 s on, a third of the way is left (0.12 squared), 0.15 s on, 0.6 (0.37)
        let mind = |skill, since| {
            let mut m = Mind::new(Alertness::Alert, skill, 0.5, 4000.0, MP5K, 30, 3);
            m.aim.started = true;
            m.aim.since = since;
            m
        };
        assert!(mind(0.8, 1.0).prefers_head(true));
        assert!(mind(0.8, 0.25).prefers_head(true));
        assert!(!mind(0.8, 0.15).prefers_head(true));
        // Just after a shot the spread is open again: the chest
        assert!(!mind(0.8, 0.0).prefers_head(true));
        // Below 75 never, however closed
        assert!(!mind(0.745, 1.0).prefers_head(true));
        assert!(mind(0.75, 1.0).prefers_head(true));
        // Without the rule (recordings before it) skill alone decides, as before
        assert!(mind(0.8, 0.0).prefers_head(false));
        assert!(mind(0.745, 1.0).prefers_head(false));
        assert!(!mind(0.74, 1.0).prefers_head(false));
    }

    /// The standoff with a good shot (`skill`) whose spread has settled on the player, and the
    /// player's head and chest and its eye
    fn settled_standoff(skill: f32) -> (crate::sim::Sim, V3, V3, V3) {
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        sim.god = true;
        sim.closed_head_aim = true;
        let m = sim.npcs[0].mind.as_mut().unwrap();
        (m.skill, m.alertness, m.start) = (skill, Alertness::Alert, Alertness::Alert);
        let eye = [0.0, sim.world.params().eye_height, 300.0];
        let feet = sim.players[0].player.pos;
        let h = sim.world.params().body_height(false);
        (sim, eye, [feet[0], feet[1] + 0.94 * h, feet[2]], [feet[0], feet[1] + 0.65 * h, feet[2]])
    }

    fn settle(m: &mut Mind, crouched: bool) {
        m.aim.started = true;
        m.aim.crouched = crouched;
        m.aim.since = 1.0;
    }

    fn one_tick(sim: &mut crate::sim::Sim) {
        sim.tick(&[crate::sim::Input { run: true, ..Default::default() }], crate::sim::TICK);
    }

    fn close_to(a: V3, b: V3) -> bool {
        super::super::dist3(a, b) < 0.5
    }

    /// With the closed head rule, a new target opens the spread on the tick it is taken: the aim
    /// point that tick is the chest, though the spread had closed on the one before
    #[test]
    fn with_the_closed_head_rule_a_new_target_is_aimed_at_by_the_chest_on_the_tick_it_is_taken() {
        let (mut sim, _, head, body) = settled_standoff(0.9);
        let m = sim.npcs[0].mind.as_mut().unwrap();
        settle(m, false);
        m.target = Some(5);
        one_tick(&mut sim);
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert_eq!(m.target, Some(0));
        let at = m.aim_point.expect("an aim point");
        assert!(close_to(at, body) && !close_to(at, head), "{at:?}");
    }

    /// The same when its stance changes under a closed spread: the spread opens this tick, so the
    /// chest
    #[test]
    fn with_the_closed_head_rule_a_change_of_stance_is_aimed_at_by_the_chest_on_its_tick() {
        let (mut sim, _, head, body) = settled_standoff(0.9);
        let m = sim.npcs[0].mind.as_mut().unwrap();
        settle(m, true);
        m.target = Some(0);
        one_tick(&mut sim);
        let at = sim.npcs[0].mind.as_ref().unwrap().aim_point.expect("an aim point");
        assert!(close_to(at, body) && !close_to(at, head), "{at:?}");
        // And standing as its spread did, the head
        let (mut sim, _, head, _) = settled_standoff(0.9);
        let m = sim.npcs[0].mind.as_mut().unwrap();
        settle(m, false);
        m.target = Some(0);
        one_tick(&mut sim);
        let at = sim.npcs[0].mind.as_ref().unwrap().aim_point.expect("an aim point");
        assert!(close_to(at, head), "{at:?}");
    }

    /// The fire gate itself measures the spread across at the head's distance when it aims at the head (nearer the eye
    /// than the chest here). With the spread not yet closed far enough for the time limit, and the spread across at
    /// the head just under 12.9 (its Self-control's limit) though over it at the chest, it fires; just over it at the
    /// head, it holds fire
    #[test]
    fn with_the_closed_head_rule_the_gate_measures_the_spread_across_at_the_head() {
        let fired = |share: f32| {
            let (mut sim, eye, head, body) = settled_standoff(0.9);
            let (to_head, to_body) = (super::super::dist3(eye, head), super::super::dist3(eye, body));
            assert!(to_body > to_head + 1.0);
            let angle = 12.9 / (to_head + share * (to_body - to_head));
            sim.npcs[0].aiming = true;
            sim.npcs[0].aim_since = -100.0;
            let m = sim.npcs[0].mind.as_mut().unwrap();
            settle(m, false);
            // A fifth and a bit of its closing left (0.18 squared): past the time limit of Self-control 30 (0.108),
            // inside the head's (0.2)
            m.aim.since = 0.38 * (1.0 - 0.42);
            m.aim.angle = angle;
            m.target = Some(0);
            m.on_target_since = -100.0;
            let d = super::super::dist3(eye, head);
            m.aim_dir = Some([0, 1, 2].map(|k| (head[k] - eye[k]) / d));
            let shot = sim.tick(&[crate::sim::Input { run: true, ..Default::default() }], crate::sim::TICK)
                .iter().any(|e| matches!(e, crate::sim::Event::CharacterShot { .. }));
            let at = sim.npcs[0].mind.as_ref().unwrap().aim_point.expect("an aim point");
            assert!(close_to(at, head), "it aims at the head");
            shot
        };
        // Under 12.9 at the head, over it at the chest: a shot
        assert!(fired(0.5));
        // Over it at the head too: no shot
        assert!(!fired(-0.01));
    }

    /// The fire gate measures the spread across at the point aimed at: the head's distance when it
    /// aims at the head
    #[test]
    fn with_the_closed_head_rule_the_fire_gate_takes_the_distance_to_the_head_it_aims_at() {
        let (mut sim, eye, head, body) = settled_standoff(0.9);
        let m = sim.npcs[0].mind.as_mut().unwrap();
        settle(m, false);
        m.target = Some(0);
        one_tick(&mut sim);
        let m = sim.npcs[0].mind.as_ref().unwrap();
        let (to_head, to_body) = (super::super::dist3(eye, head), super::super::dist3(eye, body));
        assert!((to_head - to_body).abs() > 1.0);
        assert!((m.aim_dist - to_head).abs() < 0.01, "{} {to_head} {to_body}", m.aim_dist);
    }

    /// cl01's stair with the closed head rule: only the head shows. A poor shot may not aim at the
    /// head, so it sees him and waits, aimed at the head, without firing; a good one fires at the
    /// head once its spread has closed, every shot along a line that reaches him
    #[test]
    fn with_the_closed_head_rule_a_head_over_a_ledge_is_fired_on_only_by_a_good_shot_with_its_spread_closed() {
        for brain in [false, true] {
            let Some((mut sim, eye, head, _)) = stair_head(brain, 0.4, true) else { return };
            sim.closed_head_aim = true;
            let shots = stair_shots(&mut sim, eye, head, 3.0, brain);
            assert!(shots.is_empty(), "a poor shot fired at a head it may not aim at (brain {brain}): {shots:?}");
            let at = sim.npcs[0].mind.as_ref().unwrap().aim_point.expect("an aim point");
            assert!(close_to(at, head), "it waits aimed at the head (brain {brain})");
            let Some((mut sim, eye, head, _)) = stair_head(brain, 0.9, true) else { return };
            sim.closed_head_aim = true;
            let shots = stair_shots(&mut sim, eye, head, 3.0, brain);
            assert!(!shots.is_empty(), "a good shot fired (brain {brain})");
            for (k, (reach, far)) in shots.iter().enumerate() {
                assert!(*reach >= far - 30.0, "shot {} aimed into a face {reach:.0} of {far:.0} away (brain {brain})", k + 1);
            }
        }
    }

    #[test]
    fn the_closed_aim_point_takes_the_head_only_when_it_may() {
        let (head, body) = ([0.0, 2.0, 0.0], [0.0, 1.0, 0.0]);
        // May aim at the head: the head, unless with the seen-part rule only the chest shows
        assert_eq!(closed_aim_point(head, body, true, true, true, true), (head, true));
        assert_eq!(closed_aim_point(head, body, false, true, true, true), (body, true));
        assert_eq!(closed_aim_point(head, body, false, true, true, false), (head, true));
        // May not: the chest, or with only the head showing no shot yet
        assert_eq!(closed_aim_point(head, body, true, true, false, true), (body, true));
        assert_eq!(closed_aim_point(head, body, true, false, false, false), (body, true));
        assert_eq!(closed_aim_point(head, body, true, false, false, true), (head, false));
    }

    #[test]
    fn a_bored_terrorist_waits_longer() {
        // Skill 50: 0.65 s alert, and a quarter of 0.9 more, 0.875 s, bored. (Seeing a player
        // makes a terrorist alert in the game, so the gate is asked of a bored one directly.)
        let ready = |alertness| {
            let mut m = Mind::new(alertness, 0.5, 0.0, 4000.0, MP5K, 30, 3);
            m.aim.started = true;
            m.aim.angle = 0.0;
            m
        };
        let (bored, alert) = (ready(Alertness::Bored), ready(Alertness::Alert));
        assert!(!bored.would_fire_original(100.0, 0.85) && bored.would_fire_original(100.0, 0.9));
        assert!(alert.would_fire_original(100.0, 0.7) && !alert.would_fire_original(100.0, 0.6));
    }

    #[test]
    fn a_new_target_restarts_the_reaction() {
        let mut sim = brain_standoff([0.0, 0.0, 300.0], 180.0, 0.5, Alertness::Alert);
        let far = sim.add_player([0.0, 0.0, -480.0]).unwrap();
        let still = crate::sim::Input { run: true, ..Default::default() };
        let mut wait = |sim: &mut crate::sim::Sim, seconds: f32| {
            let mut shots = Vec::new();
            for _ in 0..(seconds / crate::sim::TICK) as usize {
                for e in sim.tick(&[still, still], crate::sim::TICK) {
                    if matches!(e, crate::sim::Event::CharacterShot { .. }) {
                        shots.push(sim.time);
                    }
                }
            }
            shots
        };
        let shots = wait(&mut sim, 2.0);
        assert!(!shots.is_empty() && sim.npcs[0].mind.as_ref().unwrap().target == Some(0));
        // The nearer player goes: the farther one becomes its target, and it waits again
        sim.players[0].active = false;
        let from = sim.time;
        let shots = wait(&mut sim, 2.0);
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target, Some(far));
        let first = *shots.first().expect("it fired on the second");
        assert!(first - from >= 0.65, "fired {} after the switch", first - from);
    }

    #[test]
    fn a_terrorist_turns_at_the_original_cap() {
        // A half turn to a player close behind it: 450 degrees a second, so round in 0.4 s
        let mut sim = brain_standoff([0.0, 0.0, -230.0], 0.0, 0.5, Alertness::Alert);
        wait(&mut sim, 0.4);
        assert!(facing(sim.npcs[0].yaw, 180.0), "{}", sim.npcs[0].yaw);
        assert_eq!(crate::sim::original_ai::TURN_CAP, 450.0);
    }

    #[test]
    fn a_kneeling_terrorist_sees_further() {
        for stance in [Stance::Kneel, Stance::Cower, Stance::Sit, Stance::Squat] {
            assert!((sight_factor_original(Some(stance), false) - 1.2).abs() < 1e-6, "{stance:?}");
        }
        for stance in [Stance::Stand, Stance::Lean, Stance::SitInChair, Stance::Slouch] {
            assert_eq!(sight_factor_original(Some(stance), false), 1.0, "{stance:?}");
        }
        assert_eq!(sight_factor_original(None, false), 1.0);
        // Running sees 0.7 times as far, and both multiply
        assert!((sight_factor_original(Some(Stance::Stand), true) - 0.7).abs() < 1e-6);
        assert!((sight_factor_original(Some(Stance::Kneel), true) - 0.84).abs() < 1e-6);
        // Alert with 1000 to see, a kneeling one sees a player 1100 away, a standing one does not
        let mut m = mind(Alertness::Alert);
        m.sight = 1000.0;
        assert!(!m.could_see([0.0; 3], 0.0, [0.0, 0.0, 1100.0], sight_factor_original(Some(Stance::Stand), false)));
        assert!(m.could_see([0.0; 3], 0.0, [0.0, 0.0, 1100.0], sight_factor_original(Some(Stance::Kneel), false)));
    }

    #[test]
    fn a_terrorist_keeps_its_target_while_it_stays_in_the_cone() {
        let eye = [0.0; 3];
        // Facing +z (yaw 0): 0 dead ahead 400 off, 1 dead ahead and nearer, 2 off to the side
        // and nearest of all, outside the aim cone
        let ahead_far = (0, [0.0, 0.0, 400.0], 400.0);
        let ahead_near = (1, [0.0, 0.0, 300.0], 300.0);
        let aside = (2, [100.0, 0.0, 0.0], 100.0);
        let pick = |sees: &[(usize, V3, f32)], held| aim_target(sees, held, eye, 0.0).map(|t| t.0);
        // None held: the nearest inside the cone, not the nearer one outside it
        assert_eq!(pick(&[ahead_far, ahead_near, aside], None), Some(1));
        // Held and still inside the cone: kept, though another is nearer
        assert_eq!(pick(&[ahead_far, ahead_near], Some(0)), Some(0));
        // It leaves the cone: the nearest one inside the cone is taken
        let left = (3, [400.0, 0.0, 0.0], 400.0);
        assert_eq!(pick(&[left, ahead_far, ahead_near], Some(3)), Some(1));
        // None inside the cone: it keeps the one it has, else the nearest, to turn toward
        assert_eq!(pick(&[left, aside], Some(3)), Some(3));
        assert_eq!(pick(&[left, aside], None), Some(2));
        assert_eq!(pick(&[], Some(3)), None);
    }

    #[test]
    fn with_the_rule_off_it_holds_its_ground_as_before() {
        let mut sim = brain_standoff([0.0, 0.0, 0.0], 180.0, 0.4, Alertness::Bored);
        assert!(!sim.original_terrorists);
        let m = sim.npcs[0].mind.as_mut().unwrap();
        (m.ammo, m.magazines) = (1, 0);
        let shots = wait(&mut sim, 8.0);
        assert_eq!(shots.len(), 1, "{shots:?}");
        let n = &sim.npcs[0];
        assert_eq!(n.mind.as_ref().unwrap().spent, Some(Spent::Holding));
        assert_ne!(n.stance, Some(Stance::Cower));
        assert!(n.pos[0].hypot(n.pos[2]) < 1.0, "it ran to {:?}", n.pos);
    }

    fn fear_amount(sim: &crate::sim::Sim, i: usize) -> f32 {
        sim.npcs[i].mind.as_ref().unwrap().fear.amount
    }

    #[test]
    fn a_terrorist_that_runs_dry_with_nothing_left_surrenders_kneels_and_never_fires_again() {
        let mut sim = brain_standoff([0.0, 0.0, 0.0], 180.0, 0.4, Alertness::Bored);
        (sim.original_terrorists, sim.fear_and_stealth) = (true, true);
        let m = sim.npcs[0].mind.as_mut().unwrap();
        (m.ammo, m.magazines) = (1, 0);
        let still = crate::sim::Input { run: true, ..Default::default() };
        let (mut shots, mut cries, mut jump, mut given_up) = (0, Vec::new(), None, None);
        for _ in 0..(8.0 / crate::sim::TICK) as usize {
            let before = fear_amount(&sim, 0);
            let mut shot = false;
            for e in sim.tick(&[still], crate::sim::TICK) {
                match e {
                    crate::sim::Event::CharacterShot { .. } => shot = true,
                    crate::sim::Event::Sound { name, .. } if name.contains("_sur") => cries.push(name),
                    _ => {}
                }
            }
            shots += shot as usize;
            // The tick its magazine runs dry as it fires frightens it by 5 to 40
            if shot {
                jump = Some(fear_amount(&sim, 0) - before);
            }
            if given_up.is_none() && sim.npcs[0].surrendered() {
                given_up = Some((sim.time, fear_amount(&sim, 0)));
            }
        }
        assert_eq!(shots, 1);
        let jump = jump.unwrap();
        assert!((4.9..=40.5).contains(&jump), "the dry shot added {jump}");
        let n = &sim.npcs[0];
        assert_eq!(n.mind.as_ref().unwrap().spent, Some(Spent::Surrendered));
        assert_eq!(n.stance, Some(Stance::Kneel));
        assert!(!n.aiming && !n.walking);
        assert!(n.pos[0].hypot(n.pos[2]) < 1.0, "it moved to {:?}", n.pos);
        // One cry as it gives up, one of the three
        assert_eq!(cries.len(), 1, "{cries:?}");
        assert!(["English/re_sur1.wav", "English/re_sur2.wav", "English/re_sur3.wav"].contains(&cries[0].as_str()), "{cries:?}");
        // From then on its fear stands still
        let (at, fear) = given_up.unwrap();
        assert!(at < 2.0, "it gave up at {at}");
        assert_eq!(fear_amount(&sim, 0), fear);
    }

    #[test]
    fn a_terrorist_with_nothing_left_and_no_one_in_sight_holds_until_it_sees_someone() {
        // Facing away from the player, empty: it holds
        let mut sim = brain_standoff([0.0, 0.0, 0.0], 0.0, 0.4, Alertness::Bored);
        sim.original_terrorists = true;
        let m = sim.npcs[0].mind.as_mut().unwrap();
        (m.ammo, m.magazines) = (0, 0);
        wait(&mut sim, 1.0);
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().spent, Some(Spent::Holding));
        // Turned to face him, it gives up
        sim.npcs[0].yaw = 180.0;
        wait(&mut sim, 1.0);
        assert!(sim.npcs[0].surrendered());
    }

    /// The guard from `standoff`, facing +x, with a friend of its team in its view 400 on, both
    /// with the original's rules and fear
    fn friend_in_view() -> crate::sim::Sim {
        let mut sim = standoff([0.0, 0.0, 300.0], 90.0);
        (sim.original_terrorists, sim.fear_and_stealth) = (true, true);
        let mate = crate::sim::characters::Npc { pos: [400.0, 0.0, 300.0], ..sim.npcs[0].clone() };
        sim.npcs.push(mate);
        sim
    }

    #[test]
    fn a_downed_terrorist_in_sight_frightens_by_10_to_50() {
        let mut sim = friend_in_view();
        wait(&mut sim, 0.2);
        let before = fear_amount(&sim, 0);
        sim.npcs[1].health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: sim.time };
        wait(&mut sim, crate::sim::TICK);
        let jump = fear_amount(&sim, 0) - before;
        assert!((9.5..=50.5).contains(&jump), "{jump}");
        // Counted once: the next tick adds no more than calm and the player can
        let before = fear_amount(&sim, 0);
        wait(&mut sim, crate::sim::TICK);
        assert!(fear_amount(&sim, 0) - before < 1.0);
    }

    #[test]
    fn a_laid_out_body_adds_no_fear() {
        let mut sim = friend_in_view();
        wait(&mut sim, 0.2);
        let before = fear_amount(&sim, 0);
        sim.npcs[1].health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: sim.time };
        sim.npcs[1].removed = true;
        wait(&mut sim, crate::sim::TICK);
        assert!(fear_amount(&sim, 0) - before < 1.0, "{} then {}", before, fear_amount(&sim, 0));
    }

    #[test]
    fn a_terrorist_counts_a_friend_it_sees_within_1000_as_near() {
        // Its friend 400 ahead of it, or 400 behind it out of view: a second later the one ahead
        // has calmed it 1 to 2 more. With the rule off the friend counts for nothing.
        let calm = |ahead: bool, rule: bool| {
            let mut sim = friend_in_view();
            sim.original_terrorists = rule;
            sim.npcs[1].pos = [if ahead { 400.0 } else { -400.0 }, 0.0, 300.0];
            sim.npcs[0].mind.as_mut().unwrap().fear.amount = 50.0;
            wait(&mut sim, 1.0);
            fear_amount(&sim, 0)
        };
        let more = calm(false, true) - calm(true, true);
        assert!((0.9..=2.1).contains(&more), "{more}");
        assert_eq!(calm(false, false), calm(true, false));
    }

    #[test]
    fn an_operative_is_frightened_by_anyone_downed() {
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        (sim.original_terrorists, sim.fear_and_stealth) = (true, true);
        sim.god = true;
        wait(&mut sim, 0.5);
        let before = sim.players[0].fear.amount;
        sim.npcs[0].health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: sim.time };
        wait(&mut sim, crate::sim::TICK);
        assert!(sim.players[0].fear.amount > before, "{before} then {}", sim.players[0].fear.amount);
    }

    #[test]
    fn a_surrendered_terrorist_leaves_its_team_and_sets_off_no_trigger_plan() {
        let go = Reaction { name: "go".into(), priority: 0, only: false, when: vec![Condition::GloballyAware], plan: Plan::default() };
        let orders = Rc::new(Orders { reactions: vec![go], ..Orders::default() });
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        sim.original_terrorists = true;
        let m = sim.npcs[0].mind.take().unwrap().with_orders(0, orders.clone());
        sim.npcs[0].mind = Some(m);
        // Its mate faces away from everyone
        let mate = crate::sim::characters::Npc { pos: [400.0, 0.0, 300.0], ..sim.npcs[0].clone() };
        sim.npcs.push(mate);
        // The first has given up, aware as it was
        let m = sim.npcs[0].mind.as_mut().unwrap();
        (m.spent, m.awareness) = (Some(Spent::Surrendered), 2);
        wait(&mut sim, 0.5);
        let (gave_up, mate) = (sim.npcs[0].mind.as_ref().unwrap(), sim.npcs[1].mind.as_ref().unwrap());
        assert_eq!((gave_up.active, mate.active, mate.awareness), (None, None, 0));
        // Its team made aware leaves it as it was
        sim.npcs[0].mind.as_mut().unwrap().awareness = 0;
        sim.make_aware(0, 2);
        assert_eq!((sim.npcs[0].mind.as_ref().unwrap().awareness, sim.npcs[1].mind.as_ref().unwrap().awareness), (0, 2));
        wait(&mut sim, crate::sim::TICK);
        assert_eq!((sim.npcs[0].mind.as_ref().unwrap().active, sim.npcs[1].mind.as_ref().unwrap().active), (None, Some(0)));
    }

    #[test]
    fn a_grenade_in_sight_makes_the_whole_team_look_at_it_first() {
        let look = |brain: bool| {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            sim.original_brain = brain;
            sim.god = true;
            // A second of its team, facing away from the grenade
            let mut other = sim.npcs[0].clone();
            (other.pos, other.yaw) = ([300.0, 0.0, 300.0], 0.0);
            sim.npcs.push(other);
            let at = [0.0, 0.0, 100.0];
            let by = sim.occupant(0);
            sim.thrown.push(crate::sim::Thrown { grenade: crate::grenade::Grenade { pos: at, vel: [0.0; 3], fuse: 5.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: None, room: None, flying: Default::default() });
            let want = (at[0] - 300.0).atan2(at[2] - 300.0).to_degrees();
            let mut kneeling = [false; 2];
            for _ in 0..(0.29 / crate::sim::TICK) as usize {
                sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
                for k in 0..2 {
                    kneeling[k] |= sim.npcs[k].stance == Some(Stance::Kneel);
                }
            }
            let off = ((sim.npcs[1].yaw - want) + 540.0).rem_euclid(360.0) - 180.0;
            for _ in 0..(0.5 / crate::sim::TICK) as usize {
                sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
            }
            (kneeling, off.abs(), sim.npcs.iter().all(|n| n.stance == Some(Stance::Stand)))
        };
        let (kneeling, off, stood) = look(true);
        assert_eq!(kneeling, [true, true], "the whole team crouched");
        assert!(off < 25.0, "the one facing away turned to it: {off}");
        assert!(stood, "and stood again after the moment");
        assert_eq!(look(false).0, [false, false], "the old rule does not");
    }

    // ep04's hunt: a shot fired at a door in room 902 is heard at the door's foot, which the grid
    // puts inside the room's floor; five terrorists from room 110 walked there and stood against
    // the shut leaf, pushing at it, because the leg through it was no doorway
    fn five_to_a_shot_at_a_door(doors: bool, seconds: f32, keep_firing: bool) -> (crate::sim::Sim, Vec<String>) {
        let path = "data/map/ep04/ep04.map";
        let setup = crate::net::proto::Setup { map: path.to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        sim.terrorist_doors = doors;
        // These tests are of the doors: the walk's own speed, as before the pace rule, keeps the time the first man takes to reach one
        sim.terrorist_pace = false;
        // and of each man's own walk, not of a team that walks behind its leader
        sim.team_follow = false;
        // The case as it was set up: at the pace ours moved at before `Sim::motion_clock`
        sim.motion_clock = false;
        let orders = Rc::new(Orders { plan: Plan { roe: Roe::Investigate, ..Plan::default() }, ..Orders::default() });
        for at in [[32142.0, 33140.0], [33452.0, 32994.0], [34892.0, 31874.0], [33662.0, 32804.0], [32572.0, 33364.0]] {
            let floor = sim.world.ground_at(at[0], at[1], 32800.0).unwrap();
            sim.npcs.push(crate::sim::characters::Npc { pos: [at[0], floor, at[1]], floor, yaw: 0.0, stance: Some(Stance::Stand),
                mind: Some(mind(Alertness::Ready).with_orders(0, orders.clone())), ..Default::default() });
        }
        let player = [32009.0, 32417.0, 33573.0];
        sim.add_player(player);
        sim.god = true;
        sim.noises.push(([31800.0, 32417.0, 33400.0], 10000.0, Noise::Sound));
        let still = crate::sim::Input { observer: Some(player), ..Default::default() };
        let mut log = Vec::new();
        sim.door_notes.on = true;
        for n in 0..(seconds / crate::sim::TICK) as usize {
            // A burst of shots: the noise comes again every 5 seconds, as a walk to see lasts 10
            if keep_firing && n > 0 && n % (5.0 / crate::sim::TICK) as usize == 0 {
                sim.noises.push(([31800.0, 32417.0, 33400.0], 10000.0, Noise::Sound));
            }
            log.extend(sim.tick(&[still], crate::sim::TICK).into_iter().filter_map(|e| match e {
                crate::sim::Event::Log(l) => Some(l),
                _ => None,
            }));
        }
        (sim, log)
    }

    #[test]
    fn terrorists_sent_to_a_noise_at_a_shut_door_open_it_and_do_not_pile_against_it() {
        if !std::path::Path::new("data/map/ep04/ep04.map").exists() { return; }
        let (sim, log) = five_to_a_shot_at_a_door(true, 40.0, true);
        assert!(log.iter().any(|l| l.contains("opens door 902_door01")), "{log:#?}");
        assert!(sim.door_notes.list.iter().any(|n| matches!(n.by, crate::sim::doornote::DoorBy::Npc(_)) && n.action == "open" && sim.doors[n.door].name == "902_door01"), "{:?}", sim.door_notes.list);
        let door = sim.doors.iter().position(|d| d.name == "902_door01").unwrap();
        assert!(sim.door_states[door].open > 0.0, "the door stayed shut");
    }

    /// On EW03 the bell room's moving parts stand in the door list. Terrorists whose way crossed one opened it again on every
    /// tick, with its sound each time
    #[test]
    fn a_terrorist_does_not_open_a_moving_part_of_the_level_in_his_way() {
        let Some(mut sim) = seam_level("data/map/EW03/EW03.map", true) else { return };
        let part = sim.doors.iter().position(|d| d.name == "300_door5").unwrap();
        assert!(sim.doors[part].anim.is_some() && sim.doors[part].portal.is_none());
        // Where one of them stood, his way straight on to under the part
        let at: V3 = [34586.0, 34707.0, 33463.0];
        let c = sim.doors[part].center(0.0);
        let next = [c[0] + (c[0] - at[0]) * 0.3, c[1], c[2] + (c[2] - at[2]) * 0.3];
        assert!(!sim.world.door_path_clear(at, next, part), "his way crosses it");
        let mut m = mind(Alertness::Ready);
        m.path = vec![(next, None)];
        sim.npcs.push(crate::sim::characters::Npc { pos: at, floor: at[1], yaw: 33.0, stance: Some(Stance::Stand), mind: Some(m), ..Default::default() });
        sim.add_player([35117.0, 34707.0, 34201.0]);
        let mut opened = 0;
        for _ in 0..(8.0 / crate::sim::TICK) as usize {
            let ev = sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
            opened += ev.iter().filter(|e| matches!(e, crate::sim::Event::Log(l) if l.contains("opens door 300_door5"))).count();
        }
        assert_eq!(opened, 0);
        let end = sim.npcs.last().unwrap().pos;
        assert!((end[0] - at[0]).hypot(end[2] - at[2]) > 50.0, "he stood at it: {end:?}");
    }

    #[test]
    fn terrorists_walked_into_a_shut_door_before_the_rule_of_version_23() {
        if !std::path::Path::new("data/map/ep04/ep04.map").exists() { return; }
        let (sim, log) = five_to_a_shot_at_a_door(false, 40.0, true);
        assert!(!log.iter().any(|l| l.contains("opens door 902_door01")));
        let door = sim.doors.iter().position(|d| d.name == "902_door01").unwrap();
        assert_eq!(sim.door_states[door].open, 0.0);
    }

    // The original drops the step it gives a member that heard a sound 10 seconds after it gave it, and
    // the member's plan goes on (a hunt terrorist has none: it stands). Ours walked as long as its way was
    #[test]
    fn a_walk_to_see_what_was_heard_is_given_up_after_ten_seconds() {
        if !std::path::Path::new("data/map/ep04/ep04.map").exists() { return; }
        let walking = |doors: bool| {
            let (sim, log) = five_to_a_shot_at_a_door(doors, 14.0, false);
            (sim.npcs.iter().filter(|n| n.walking).count(), log.iter().any(|l| l.contains("gives up its walk to see")))
        };
        let (still_walking, gave_up) = walking(true);
        assert_eq!(still_walking, 0, "someone walks on past ten seconds");
        assert!(gave_up, "no one gave up a walk");
        let (old_walking, old_gave_up) = walking(false);
        assert!(old_walking > 0 && !old_gave_up, "before version 23 the walk went on");
    }

    // Fear and the Stealth roll, as the original's (`Sim::fear_and_stealth`)

    fn fear_of(sim: &crate::sim::Sim) -> original_ai::Fear {
        sim.npcs[0].mind.as_ref().unwrap().fear
    }

    #[test]
    fn a_terrorist_that_sees_a_player_grows_afraid_and_one_alone_calms() {
        // Seeing one operative for two seconds: 2 to 4 a second up, 0.25 to 0.75 down
        let mut sim = brain_standoff([0.0, 0.0, 300.0], 180.0, 0.5, Alertness::Alert);
        sim.fear_and_stealth = true;
        wait(&mut sim, 2.0);
        let f = fear_of(&sim);
        assert!((2.4..=7.6).contains(&f.amount), "{f:?}");
        // Its level is that less its Self-control (0.3 of 1 here)
        assert_eq!(f.level, (f.amount.trunc() - 30.0) as i32);
        // Facing away from the player, alone, it calms
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        sim.fear_and_stealth = true;
        sim.npcs[0].mind.as_mut().unwrap().fear.amount = 10.0;
        wait(&mut sim, 2.0);
        let f = fear_of(&sim);
        assert!((8.4..=9.6).contains(&f.amount), "{f:?}");
    }

    #[test]
    fn a_hit_frightens_a_terrorist_by_5_to_100() {
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        sim.fear_and_stealth = true;
        wait(&mut sim, 0.1);
        let before = fear_of(&sim).amount;
        sim.npcs[0].health.hp -= 10.0;
        wait(&mut sim, crate::sim::TICK);
        let up = fear_of(&sim).amount - before;
        assert!((4.9..=100.0).contains(&up), "{up}");
    }

    #[test]
    fn without_the_rule_a_terrorist_keeps_no_fear() {
        let mut sim = brain_standoff([0.0, 0.0, 300.0], 180.0, 0.5, Alertness::Alert);
        let rng = sim.fear_rng;
        sim.npcs[0].health.hp -= 10.0;
        wait(&mut sim, 2.0);
        assert_eq!(fear_of(&sim), original_ai::Fear::default());
        assert_eq!(sim.fear_rng, rng, "the rule's draws are untouched");
        assert!(!sim.terrorist_report(0).iter().any(|l| l.contains("fear")));
        sim.fear_and_stealth = true;
        wait(&mut sim, crate::sim::TICK);
        assert!(sim.terrorist_report(0).iter().any(|l| l.contains("fear")));
    }

    /// A player running to and fro behind a terrorist, 400 units off, with `stealth`: when the
    /// terrorist first heard them, if it did in six seconds
    fn heard_behind(stealth: f32) -> Option<f32> {
        let mut sim = standoff([0.0, 0.0, 50.0], 0.0);
        sim.fear_and_stealth = true;
        sim.players[0].operative = Some(original_ai::Operative { stealth, self_control: 50.0, team: 0, alert: None, leadership: 50.0 });
        for tick in 0..360 {
            let mut i = crate::sim::Input { run: true, forward: true, ..Default::default() };
            i.set_look(if tick / 30 % 2 == 0 { 90.0 } else { -90.0 }, 0.0);
            sim.tick(&[i], crate::sim::TICK);
            if sim.npcs[0].mind.as_ref().unwrap().heard.is_some() {
                return Some(sim.time);
            }
        }
        None
    }

    #[test]
    fn a_player_running_behind_a_terrorist_is_heard_only_when_a_roll_beats_its_stealth() {
        // No Stealth: every roll is a noise, and a roll comes 5 to 15 steps after the first,
        // at four steps a second
        let t = heard_behind(0.0).expect("heard");
        assert!((1.2..=4.1).contains(&t), "heard at {t}");
        // Stealth past any roll: never heard
        assert_eq!(heard_behind(200.0), None);
    }


    /// cl01: a terrorist in the upper hall and a player on the stairs below it. From its eyes the
    /// player's head shows over the edge of the hall's floor, his chest does not. The scene with
    /// the original's brain or ours (`brain`), the terrorist's `skill`, and `aim_at_seen_part` as
    /// `rule`; its eye and the player's head and chest. None without the level's files.
    fn stair_head(brain: bool, skill: f32, rule: bool) -> Option<(crate::sim::Sim, V3, V3, V3)> {
        use crate::collision::{CollisionWorld, Params};
        let map = crate::map::read(std::path::Path::new("data/map/cl01/cl01.map")).ok()?;
        let level = Rc::new(map);
        let world = CollisionWorld::from_map(&level, Params::default());
        let at: V3 = [26262.0, 33677.0, 32058.0];
        let npc = crate::sim::characters::Npc {
            pos: at, floor: at[1], yaw: 268.0, stance: Some(Stance::Stand),
            mind: Some(Mind::new(Alertness::Alert, skill, 0.3, 4000.0, MP5K, 32, 3)),
            ..Default::default()
        };
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = crate::sim::Sim::new(level, world, config, None, vec![npc]);
        sim.original_brain = brain;
        sim.aim_at_seen_part = rule;
        sim.god = true;
        sim.add_player([24845.0, 33477.0, 32019.0]);
        wait(&mut sim, 0.1);
        let params = sim.world.params();
        let eye = [at[0], at[1] + params.eye_height, at[2]];
        let feet = sim.players[0].player.pos;
        let point = |up: f32| [feet[0], feet[1] + up * params.body_height(false), feet[2]];
        let (chest, head) = (point(0.65), point(0.94));
        // The scene is as it should be: the head shows, the chest is behind the floor's edge
        assert!(sim.shot_reach(eye, head) >= super::super::dist3(eye, head) - 1.0, "the head shows");
        assert!(sim.shot_reach(eye, chest) < super::super::dist3(eye, chest) - 100.0, "the chest does not");
        Some((sim, eye, head, chest))
    }

    /// Ticks the stair scene for `seconds`, the terrorist seeing the player throughout, and for each
    /// shot fired how far along its aim (before the spread) a bullet gets, and how far the head is
    fn stair_shots(sim: &mut crate::sim::Sim, eye: V3, head: V3, seconds: f32, brain: bool) -> Vec<(f32, f32)> {
        let still = crate::sim::Input { run: true, ..Default::default() };
        let far = super::super::dist3(eye, head);
        let mut shots = Vec::new();
        for _ in 0..(seconds / crate::sim::TICK) as usize {
            let fired = sim.tick(&[still], crate::sim::TICK).iter().any(|e| matches!(e, crate::sim::Event::CharacterShot { .. }));
            let mind = sim.npcs[0].mind.as_ref().unwrap();
            assert_eq!(mind.target, Some(0), "it sees the player (brain {brain})");
            if fired {
                let aim = mind.aim_dir.expect("an aim");
                let to = [0, 1, 2].map(|k| eye[k] + aim[k] * far);
                shots.push((sim.shot_reach(eye, to), far));
            }
        }
        shots
    }

    /// cl01: a terrorist in the upper hall and a player on the stairs below it. From its eyes the
    /// player's head shows over the edge of the hall's floor, his chest does not. It may see him,
    /// but every shot it fires must leave along a line that reaches him, not into the floor.
    #[test]
    fn a_terrorist_does_not_fire_into_the_floor_at_a_player_whose_head_shows_over_it() {
        for brain in [false, true] {
            let Some((mut sim, eye, head, _)) = stair_head(brain, 0.4, true) else { return };
            let shots = stair_shots(&mut sim, eye, head, 3.0, brain);
            assert!(!shots.is_empty(), "it fired (brain {brain})");
            for (k, (reach, far)) in shots.iter().enumerate() {
                assert!(*reach >= far - 30.0, "shot {} aimed into a face {reach:.0} of {far:.0} away (brain {brain})", k + 1);
            }
        }
    }

    /// The same scene without `aim_at_seen_part`, as every recording before it was made: it still
    /// sees the player by his head and aims at his chest, so its rounds go into the floor. Old
    /// recordings replay so.
    #[test]
    fn without_aim_at_seen_part_a_terrorist_still_fires_into_the_floor_at_a_head_over_it() {
        for brain in [false, true] {
            let Some((mut sim, eye, head, _)) = stair_head(brain, 0.4, false) else { return };
            let shots = stair_shots(&mut sim, eye, head, 3.0, brain);
            assert!(!shots.is_empty(), "it fired (brain {brain})");
            assert!(shots.iter().any(|(reach, far)| *reach < far - 100.0), "no shot into the floor (brain {brain}): {shots:?}");
        }
    }

    /// A terrorist who sees a player whole aims at the part its skill prefers, the head for a good
    /// shot and the body for the rest, with `aim_at_seen_part` or without it
    #[test]
    fn a_terrorist_whose_line_to_the_chest_is_clear_aims_at_the_part_its_skill_prefers() {
        for rule in [false, true] {
            for (skill, wants_head) in [(0.8, true), (0.4, false)] {
                let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
                sim.god = true;
                sim.aim_at_seen_part = rule;
                sim.npcs[0].mind.as_mut().unwrap().skill = skill;
                let eye = [0.0, sim.world.params().eye_height, 300.0];
                let feet = sim.players[0].player.pos;
                let h = sim.world.params().body_height(false);
                let (head, body) = ([feet[0], feet[1] + 0.94 * h, feet[2]], [feet[0], feet[1] + 0.65 * h, feet[2]]);
                let toward = |p: V3, aim: V3| {
                    let d = super::super::dist3(eye, p);
                    (0..3).map(|k| aim[k] * (p[k] - eye[k]) / d).sum::<f32>()
                };
                let still = crate::sim::Input { run: true, ..Default::default() };
                let mut fired = 0;
                for _ in 0..(3.0 / crate::sim::TICK) as usize {
                    let shot = sim.tick(&[still], crate::sim::TICK).iter().any(|e| matches!(e, crate::sim::Event::CharacterShot { .. }));
                    if shot {
                        fired += 1;
                        let aim = sim.npcs[0].mind.as_ref().unwrap().aim_dir.expect("an aim");
                        assert_eq!(toward(head, aim) > toward(body, aim), wants_head, "skill {skill}, rule {rule}");
                    }
                }
                assert!(fired > 0, "skill {skill}, rule {rule}: it never fired");
            }
        }
    }

    // ---- The heard-threat reaction (`heard_reaction`) ----

    /// Guards of the ROE mode `word` alone in the box room, at `places`, all of one team, with the
    /// original's hearing and reaction and no one in sight. `calm` ones are sure of a far threat
    /// already, so they never startle.
    fn reactors(word: &str, places: &[V3], calm: bool) -> crate::sim::Sim {
        let mut sim = standoff(places[0], 0.0);
        sim.players[0].active = false;
        (sim.original_hearing, sim.heard_reaction) = (true, true);
        let mode = crate::mission::MODE_WORDS.iter().position(|w| w.eq_ignore_ascii_case(word)).map(|m| m as u8);
        let orders = Rc::new(Orders { plan: Plan { mode, ..Plan::default() }, ..Orders::default() });
        let template = sim.npcs[0].clone();
        sim.npcs.clear();
        for (k, &at) in places.iter().enumerate() {
            let mut mind = template.mind.clone().unwrap().with_orders(0, orders.clone());
            mind.member = k;
            if calm {
                mind.threat = Threat::Distant;
            }
            sim.npcs.push(crate::sim::characters::Npc { pos: at, floor: at[1], mind: Some(mind), ..template.clone() });
        }
        sim
    }

    /// An operative's shot heard at `at`
    fn shot(sim: &mut crate::sim::Sim, at: V3) {
        sim.heard.push(sound(at, hearing::Kind::Gunfire.bit(), hearing::Side::Operative));
    }

    /// The terrorists' ticks for `seconds`, `dt` apart, calling `each` after every tick
    fn react_for(sim: &mut crate::sim::Sim, seconds: f32, dt: f32, mut each: impl FnMut(&crate::sim::Sim)) {
        let end = sim.time + seconds;
        while sim.time < end - 1e-4 {
            sim.time += dt;
            sim.terrorists(dt, &[], &mut Vec::new());
            each(sim);
        }
    }

    fn steps(sim: &crate::sim::Sim, i: usize) -> Vec<HeardStep> {
        sim.npcs[i].mind.as_ref().unwrap().heard_steps.clone()
    }

    fn top(sim: &crate::sim::Sim, i: usize) -> Option<&'static str> {
        steps(sim, i).last().map(|s| match s {
            HeardStep::Startle { .. } => "startle",
            HeardStep::Look { .. } => "look",
            HeardStep::Cover { .. } => "cover",
            HeardStep::Hold { .. } => "hold",
            HeardStep::EngageFromCover { .. } => "engage from cover",
            HeardStep::EngageEnemy { .. } => "engage",
            HeardStep::Investigate { .. } => "investigate",
            HeardStep::Wait { .. } => "wait",
        })
    }

    /// Far off, outside the box room: a heard shot there is a threat of level 2
    const FAR_SHOT: V3 = [0.0, 50.0, -3000.0];

    #[test]
    fn a_defender_that_hears_a_far_shot_looks_four_seconds_then_takes_cover_and_holds() {
        let mut sim = reactors("Defend", &[[0.0, 0.0, 300.0]], true);
        sim.time = 10.0;
        shot(&mut sim, FAR_SHOT);
        let dt = crate::sim::TICK;
        let mut log = Vec::new();
        react_for(&mut sim, 6.0, dt, |s| log.push((s.time - 10.0, top(s, 0), s.npcs[0].yaw, s.npcs[0].stance)));
        let level = sim.npcs[0].mind.as_ref().unwrap().known[0].level;
        assert_eq!(level, 2);
        // A look from the first tick until 4 s after the sound
        let looked: Vec<f32> = log.iter().filter(|l| l.1 == Some("look")).map(|l| l.0).collect();
        assert!(looked.first().is_some_and(|&t| t <= dt + 1e-3), "{looked:?}");
        let last = *looked.last().unwrap();
        assert!(last > 3.95 && last <= 4.0 + dt + 1e-3, "the look ended {last} s after the sound");
        // It turned to the shot (behind it) while looking, then took cover and held, low, facing it
        let (_, _, yaw, stance) = log.last().unwrap();
        assert_eq!(top(&sim, 0), Some("hold"));
        assert!(turned(*yaw, 180.0), "{yaw}");
        assert_eq!(*stance, Some(Stance::Kneel));
        // Where it stood: with no cover point it crouches in place
        assert_eq!(at(&sim), [0.0, 0.0, 300.0]);
        assert!(log.iter().all(|l| l.1 != Some("engage")));
    }

    #[test]
    fn a_defender_with_a_near_shot_goes_to_cover_at_once() {
        let mut sim = reactors("Defend", &[[0.0, 0.0, 300.0]], true);
        shot(&mut sim, [0.0, 50.0, -300.0]);
        let mut tops = Vec::new();
        react_for(&mut sim, 1.0, crate::sim::TICK, |s| tops.push(top(s, 0)));
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().known[0].level, 3);
        assert_eq!(tops[0], Some("cover"));
        assert!(!tops.contains(&Some("look")), "{tops:?}");
        assert_eq!(tops.last(), Some(&Some("hold")));
    }

    #[test]
    fn an_investigator_outside_its_zones_looks_3_8_seconds_and_never_walks() {
        let mut sim = reactors("Investigate", &[[0.0, 0.0, 300.0]], true);
        sim.time = 10.0;
        shot(&mut sim, [0.0, 50.0, -300.0]);
        let mut log = Vec::new();
        react_for(&mut sim, 20.0, crate::sim::TICK, |s| log.push((s.time - 10.0, top(s, 0), s.npcs[0].walking)));
        let first_end = log.iter().position(|l| l.1 != Some("look")).map(|k| log[k].0).unwrap();
        assert!(first_end > 3.8 && first_end < 3.8 + 2.5 * crate::sim::TICK, "{first_end}");
        assert!(log.iter().all(|l| matches!(l.1, None | Some("look")) && !l.2), "{:?}", log.iter().find(|l| !matches!(l.1, None | Some("look")) || l.2));
        assert_eq!(at(&sim), [0.0, 0.0, 300.0]);
    }

    /// One terrorist of an Advance team at `pace` at (0, 0, 300) facing away from the player, its plan `route`, as `reactors`
    /// has it, with the reaction to what it remembers as the original's or not (`Sim::advance_retarget`)
    fn advancer(pace: original_ai::Pace, route: Vec<Step>, rule: bool) -> crate::sim::Sim {
        let mut sim = reactors("Advance", &[[0.0, 0.0, 300.0]], true);
        sim.advance_retarget = rule;
        let mind = sim.npcs[0].mind.take().unwrap();
        let orders = Rc::new(Orders { plan: Plan { mode: Some(6), pace: Some(pace), route, ..Plan::default() }, ..Orders::default() });
        sim.npcs[0].mind = Some(mind.with_orders(0, orders));
        sim
    }

    /// The whole game's ticks for `seconds`, with the player standing in the room unhurt or watching (`observer`), and the
    /// first character's top step after each
    fn tops_played(sim: &mut crate::sim::Sim, seconds: f32, observer: bool) -> Vec<Option<&'static str>> {
        sim.god = true;
        sim.players[0].active = true;
        let input = if observer { crate::sim::Input { observer: Some([0.0, 0.0, -350.0]), ..Default::default() } } else { crate::sim::Input::default() };
        let mut tops = Vec::new();
        for _ in 0..(seconds / crate::sim::TICK) as usize {
            sim.tick(&[input], crate::sim::TICK);
            tops.push(top(sim, 0));
        }
        tops
    }

    /// Near: a heard shot there is a threat of level 3
    const NEAR_SHOT: V3 = [0.0, 50.0, -300.0];

    #[test]
    fn an_advance_at_normal_or_blitz_with_plan_steps_left_ignores_what_it_remembers() {
        for pace in [original_ai::Pace::Normal, original_ai::Pace::Blitz] {
            for observer in [true, false] {
                for shot_at in [NEAR_SHOT, FAR_SHOT] {
                    let mut sim = advancer(pace, vec![Step::Guard(10000.0)], true);
                    shot(&mut sim, shot_at);
                    let tops = tops_played(&mut sim, 3.0, observer);
                    assert!(!sim.npcs[0].mind.as_ref().unwrap().known.is_empty(), "it heard the shot");
                    assert!(tops.iter().all(|t| t.is_none()), "{pace:?} observer {observer} {shot_at:?}: {tops:?}");
                    assert_eq!(at(&sim), [0.0, 0.0, 300.0]);
                }
                // Without the rule it went to cover
                let mut sim = advancer(pace, vec![Step::Guard(10000.0)], false);
                shot(&mut sim, NEAR_SHOT);
                assert_eq!(tops_played(&mut sim, 0.5, observer)[0], Some("cover"), "{pace:?} observer {observer}");
            }
        }
    }

    #[test]
    fn an_advance_at_normal_with_its_plan_done_goes_to_the_sound_or_looks() {
        for observer in [true, false] {
            let mut sim = advancer(original_ai::Pace::Normal, Vec::new(), true);
            shot(&mut sim, NEAR_SHOT);
            assert_eq!(tops_played(&mut sim, 0.5, observer)[0], Some("cover"), "observer {observer}");
            let mut sim = advancer(original_ai::Pace::Normal, Vec::new(), true);
            shot(&mut sim, FAR_SHOT);
            assert_eq!(tops_played(&mut sim, 0.5, observer)[0], Some("look"), "observer {observer}");
            // Without the rule it did nothing
            let mut sim = advancer(original_ai::Pace::Normal, Vec::new(), false);
            shot(&mut sim, NEAR_SHOT);
            assert!(tops_played(&mut sim, 3.0, observer).iter().all(|t| t.is_none()), "observer {observer}");
        }
    }

    #[test]
    fn an_advance_at_cautious_reacts_as_before() {
        for observer in [true, false] {
            for route in [vec![Step::Guard(10000.0)], Vec::new()] {
                for rule in [true, false] {
                    let mut sim = advancer(original_ai::Pace::Cautious, route.clone(), rule);
                    shot(&mut sim, NEAR_SHOT);
                    assert_eq!(tops_played(&mut sim, 0.5, observer)[0], Some("cover"), "observer {observer} {route:?} rule {rule}");
                    let mut sim = advancer(original_ai::Pace::Cautious, route.clone(), rule);
                    shot(&mut sim, FAR_SHOT);
                    assert_eq!(tops_played(&mut sim, 0.5, observer)[0], Some("look"), "observer {observer} {route:?} rule {rule}");
                }
            }
        }
    }

    /// Where an Investigate step goes: where it was sent, and once there the point it faces as it waits
    const GOAL: V3 = [0.0, 0.0, -300.0];
    const BETTER: V3 = [200.0, 0.0, -200.0];

    /// The box room's investigator of a team with no zones (every room is its zone), going to see `GOAL` for a threat of
    /// (type, level, age) `own`, and remembering a threat at `BETTER` of type `ty` and `level`, `age` seconds old, in an area
    /// or not; with the rule or not
    fn investigating(own: (SlotType, u8, f32), ty: SlotType, level: u8, age: f32, area: bool, rule: bool) -> crate::sim::Sim {
        let mut sim = reactors("Investigate", &[[0.0, 0.0, 300.0]], true);
        (sim.team_zones, sim.advance_retarget) = (true, rule);
        sim.time = 20.0;
        let now = sim.time;
        let m = sim.npcs[0].mind.as_mut().unwrap();
        m.heard_steps.push(HeardStep::Investigate { at: GOAL, who: None, last_test: now, asked: false, slot: own });
        m.known.push(Known { ty, level, area: area.then_some((0, 0)), ..Known::of(Sign::Heard, None, BETTER, now - age) });
        sim
    }

    /// The point the first character's Investigate step goes to, or faces when there, and whether it still remembers
    fn goal_after(sim: &mut crate::sim::Sim, observer: bool) -> (Option<V3>, bool) {
        tops_played(sim, crate::sim::TICK, observer);
        let m = sim.npcs[0].mind.as_ref().unwrap();
        let goal = m.heard_steps.iter().rev().find_map(|s| match *s {
            HeardStep::Investigate { at, .. } => Some(at),
            HeardStep::Wait { face, .. } => face,
            _ => None,
        });
        (goal, !m.known.is_empty())
    }

    #[test]
    fn an_investigator_turns_to_a_threat_more_than_4_5_seconds_fresher() {
        for observer in [true, false] {
            // Fresher by 9 s, though of a lower type and level: it goes there, and forgets it
            let mut sim = investigating((SlotType::Seen, 4, 10.0), SlotType::Heard, 2, 1.0, true, true);
            assert_eq!(goal_after(&mut sim, observer), (Some(BETTER), false), "observer {observer}");
            // Older by 7 s, though of a higher level: it keeps its way
            let mut sim = investigating((SlotType::Heard, 1, 1.0), SlotType::Heard, 4, 8.0, true, true);
            assert_eq!(goal_after(&mut sim, observer), (Some(GOAL), true), "observer {observer}");
            // Without the rule it kept its way
            let mut sim = investigating((SlotType::Seen, 4, 10.0), SlotType::Heard, 2, 1.0, true, false);
            assert_eq!(goal_after(&mut sim, observer), (Some(GOAL), true), "observer {observer}");
        }
    }

    #[test]
    fn within_4_5_seconds_an_investigator_turns_to_a_higher_type_then_a_higher_level_then_a_fresher_threat() {
        // (A seen threat's slot is the sight's to keep, so the types here are a hint and a sound)
        for observer in [true, false] {
            for (own, ty, level, age, turns) in [
                ((SlotType::Hint, 3, 3.0), SlotType::Heard, 2, 5.0, true),
                ((SlotType::Heard, 2, 3.0), SlotType::Hint, 4, 1.0, false),
                ((SlotType::Heard, 2, 3.0), SlotType::Heard, 3, 5.0, true),
                ((SlotType::Heard, 3, 3.0), SlotType::Heard, 2, 1.0, false),
                ((SlotType::Heard, 2, 3.0), SlotType::Heard, 2, 2.0, true),
                ((SlotType::Heard, 2, 3.0), SlotType::Heard, 2, 4.0, false),
            ] {
                let mut sim = investigating(own, ty, level, age, true, true);
                let want = if turns { (Some(BETTER), false) } else { (Some(GOAL), true) };
                assert_eq!(goal_after(&mut sim, observer), want, "{own:?} {ty:?} {level} {age} observer {observer}");
            }
        }
    }

    #[test]
    fn an_investigator_passes_over_a_threat_with_no_area_or_outside_its_zones() {
        for observer in [true, false] {
            let mut sim = investigating((SlotType::Heard, 2, 10.0), SlotType::Heard, 4, 0.5, false, true);
            assert_eq!(goal_after(&mut sim, observer), (Some(GOAL), true), "no area, observer {observer}");
            // Its team's one zone is a room the threat is not in
            let mut sim = investigating((SlotType::Heard, 2, 10.0), SlotType::Heard, 4, 0.5, true, true);
            let m = sim.npcs[0].mind.as_mut().unwrap();
            let mut orders = (*m.orders).clone();
            orders.zones.insert(1, vec![9999]);
            m.orders = Rc::new(orders);
            m.zones = vec![1];
            assert_eq!(goal_after(&mut sim, observer), (Some(GOAL), true), "outside its zones, observer {observer}");
        }
    }

    #[test]
    fn only_a_guard_still_running_counts_as_a_plan_step_held() {
        let with = |route: Vec<Step>| mind(Alertness::Ready).with_orders(0, Rc::new(Orders { plan: Plan { route, ..Plan::default() }, ..Orders::default() }));
        let mut m = with(vec![Step::Guard(5.0)]);
        (m.step, m.pause_until) = (1, 10.0);
        assert!(m.plan_holds_step(9.0) && !m.plan_holds_step(10.0));
        // A hunt's wait before it asks for its way again is no guard
        let mut m = with(vec![Step::Hunt("Nobody".into())]);
        (m.step, m.pause_until) = (1, 10.0);
        assert!(!m.plan_holds_step(9.0));
    }

    #[test]
    fn an_advance_at_normal_with_a_move_under_way_ignores_what_it_remembers() {
        for observer in [true, false] {
            let mut sim = advancer(original_ai::Pace::Normal, vec![Step::Move([300.0, 0.0, 300.0])], true);
            shot(&mut sim, NEAR_SHOT);
            let tops = tops_played(&mut sim, 0.4, observer);
            assert!(sim.npcs[0].mind.as_ref().unwrap().has_next_step(), "still on its way");
            assert!(tops.iter().all(|t| t.is_none()), "observer {observer}: {tops:?}");
            assert!(at(&sim)[0] > 1.0, "it walked on: {:?}", at(&sim));
        }
    }

    #[test]
    fn an_advance_at_normal_whose_last_guard_ran_out_reacts() {
        for observer in [true, false] {
            let mut sim = advancer(original_ai::Pace::Normal, vec![Step::Guard(1.0)], true);
            assert!(tops_played(&mut sim, 2.0, observer).iter().all(|t| t.is_none()));
            shot(&mut sim, NEAR_SHOT);
            assert_eq!(tops_played(&mut sim, 0.5, observer)[0], Some("cover"), "observer {observer}");
        }
    }

    #[test]
    fn an_advance_at_normal_on_its_last_timed_guard_takes_cover_and_holds_on_a_near_miss() {
        for observer in [true, false] {
            for rule in [true, false] {
                let mut sim = advancer(original_ai::Pace::Normal, vec![Step::Guard(10000.0)], rule);
                tops_played(&mut sim, 0.5, observer);
                sim.npcs[0].mind.as_mut().unwrap().near_miss = true;
                tops_played(&mut sim, crate::sim::TICK, observer);
                let held = steps(&sim, 0).iter().any(|s| matches!(s, HeardStep::Cover { hold: true, .. } | HeardStep::Hold { .. }));
                // Without the rule its guard was not a step held: nothing
                assert_eq!(held, rule, "observer {observer} rule {rule}: {:?}", steps(&sim, 0));
            }
        }
    }

    /// A mind going to see `GOAL` for a threat of (type, level, age) `own`, its line tested at `last_test`, with its way
    /// asked for and some of it left, remembering `known` (each in an area)
    fn seeing(own: (SlotType, u8, f32), last_test: f32, known: &[(SlotType, u8, f32, V3)], now: f32) -> (Mind, HeardStep) {
        let mut m = mind(Alertness::Ready);
        m.path = vec![(GOAL, None)];
        for (k, &(ty, level, age, at)) in known.iter().enumerate() {
            m.known.push(Known { ty, level, area: Some((0, 0)), slot: k as u8, ..Known::of(Sign::Heard, None, at, now - age) });
        }
        (m, HeardStep::Investigate { at: GOAL, who: None, last_test, asked: true, slot: own })
    }

    #[test]
    fn a_re_target_picks_the_best_slot_as_the_original_scans_its_table() {
        let anywhere = |_: &Mind, _: (u32, u32)| true;
        // Its step holds a level 2 sound a second old; it remembers a hint and a sound, both level 3: the sound
        let (mut m, step) = seeing((SlotType::Heard, 2, 1.0), 10.0, &[(SlotType::Hint, 3, 1.0, [1.0, 0.0, 0.0]), (SlotType::Heard, 3, 1.0, BETTER)], 10.0);
        assert!(matches!(retarget(step, &mut m, 10.0, anywhere), Some(HeardStep::Investigate { at: BETTER, .. })));
        // Its step holds a level 2 sound 10 s old; it remembers a level 4 sound 20 s old and a level 2 sound heard now:
        // the fresh one
        let (mut m, step) = seeing((SlotType::Heard, 2, 10.0), 10.0, &[(SlotType::Heard, 4, 20.0, [1.0, 0.0, 0.0]), (SlotType::Heard, 2, 0.0, BETTER)], 30.0);
        assert!(matches!(retarget(step, &mut m, 30.0, anywhere), Some(HeardStep::Investigate { at: BETTER, .. })));
        assert_eq!(m.known.len(), 1, "the slot it turned to is forgotten");
        assert_eq!(m.known[0].level, 4);
    }

    #[test]
    fn a_re_target_tests_its_line_at_once_and_asks_for_its_way_again() {
        let (mut m, step) = seeing((SlotType::Heard, 2, 10.0), 10.0, &[(SlotType::Heard, 2, 0.0, BETTER)], 10.0);
        let Some(HeardStep::Investigate { at, last_test, asked, slot, .. }) = retarget(step, &mut m, 10.0, |_, _| true) else { panic!("no re-target") };
        assert_eq!((at, last_test, asked), (BETTER, f32::NEG_INFINITY, false));
        assert_eq!(slot, (SlotType::Heard, 2, 0.0));
        assert!(m.path.is_empty() && m.known.is_empty());
        // Outside its zones: nothing changes
        let (mut m, step) = seeing((SlotType::Heard, 2, 10.0), 10.0, &[(SlotType::Heard, 2, 0.0, BETTER)], 10.0);
        assert!(retarget(step, &mut m, 10.0, |_, _| false).is_none());
        assert!(!m.path.is_empty() && m.known.len() == 1);
    }

    #[test]
    fn a_steps_copy_of_its_threat_does_not_age() {
        // Copied 3 s old at 10 s; 5 s on, a fresh sound of the same type and a lower level is heard: 3 s apart (not 8),
        // so the level decides and it keeps its way
        let (mut m, step) = seeing((SlotType::Heard, 3, 3.0), 10.0, &[], 10.0);
        let mut step = step;
        for t in [11.0, 13.0, 15.0] {
            assert!(retarget(step, &mut m, t, |_, _| true).is_none());
        }
        m.known.push(Known { ty: SlotType::Heard, level: 2, area: Some((0, 0)), ..Known::of(Sign::Heard, None, BETTER, 15.0) });
        assert!(retarget(step, &mut m, 15.0, |_, _| true).is_none());
        // Of the same level, the fresher wins
        m.known[0].level = 3;
        step = retarget(step, &mut m, 15.0, |_, _| true).expect("the fresher");
        assert!(matches!(step, HeardStep::Investigate { at: BETTER, .. }));
    }

    /// Whether the first character's mind tops out in `what` at some tick of 6 s, and its steps then
    fn zoneless_run(members: &[V3], at: V3, team_zones: bool, zones: Option<V3>) -> Vec<Vec<Option<&'static str>>> {
        let mut sim = reactors("Investigate", members, true);
        sim.team_zones = team_zones;
        if let Some(room_at) = zones {
            let room = sim.visibility.player_rooms(&sim.level, room_at, None);
            for n in sim.npcs.iter_mut() {
                let m = n.mind.as_mut().unwrap();
                let mut orders = (*m.orders).clone();
                orders.zones.insert(1, room.clone());
                m.orders = Rc::new(orders);
                m.zones = vec![1];
            }
        }
        shot(&mut sim, at);
        let mut tops = vec![Vec::new(); members.len()];
        react_for(&mut sim, 6.0, crate::sim::TICK, |s| {
            for (k, t) in tops.iter_mut().enumerate() {
                t.push(top(s, k));
            }
        });
        tops
    }

    #[test]
    fn a_team_with_no_zones_walks_to_a_shot_it_hears() {
        let at = [0.0, 50.0, -300.0];
        let tops = zoneless_run(&[[0.0, 0.0, 300.0]], at, true, None);
        assert!(tops[0].contains(&Some("wait")) || tops[0].contains(&Some("investigate")), "{:?}", tops[0]);
        assert!(!tops[0].contains(&Some("look")), "{:?}", tops[0]);
        // Before the rule it only looked
        let old = zoneless_run(&[[0.0, 0.0, 300.0]], at, false, None);
        assert!(old[0].contains(&Some("look")) && !old[0].contains(&Some("investigate")), "{:?}", old[0]);
    }

    #[test]
    fn only_the_first_man_of_an_investigate_team_reacts() {
        let tops = zoneless_run(&[[0.0, 0.0, 300.0], [50.0, 0.0, 300.0]], [0.0, 50.0, -300.0], true, None);
        assert!(tops[1].iter().all(|t| t.is_none()), "{:?}", tops[1]);
        // Outside its zones it does not look either
        let tops = zoneless_run(&[[0.0, 0.0, 300.0], [50.0, 0.0, 300.0]], FAR_SHOT, true, Some([0.0, 50.0, 300.0]));
        assert!(tops[1].iter().all(|t| t.is_none()), "{:?}", tops[1]);
    }

    #[test]
    fn a_team_with_zones_still_looks_for_a_room_outside_them() {
        let tops = zoneless_run(&[[0.0, 0.0, 300.0]], FAR_SHOT, true, Some([0.0, 50.0, 300.0]));
        assert!(tops[0].contains(&Some("look")) && !tops[0].contains(&Some("investigate")), "{:?}", tops[0]);
    }

    #[test]
    fn an_investigator_in_its_zones_goes_to_see_and_waits_four_seconds() {
        let mut sim = reactors("Investigate", &[[0.0, 0.0, 300.0]], true);
        let room = sim.visibility.player_rooms(&sim.level, [0.0, 50.0, -300.0], None);
        let m = sim.npcs[0].mind.as_mut().unwrap();
        let mut orders = (*m.orders).clone();
        orders.zones.insert(1, room);
        m.orders = Rc::new(orders);
        m.zones = vec![1];
        shot(&mut sim, [0.0, 50.0, -300.0]);
        let mut tops = Vec::new();
        react_for(&mut sim, 6.0, crate::sim::TICK, |s| tops.push(top(s, 0)));
        assert_eq!(tops[0], Some("wait"), "in sight from the first tick: it is there to see");
        // The threat it went to see is cleared
        assert!(sim.npcs[0].mind.as_ref().unwrap().known.is_empty());
        let waited = tops.iter().filter(|t| **t == Some("wait")).count() as f32 * crate::sim::TICK;
        assert!((waited - 4.0).abs() < 2.0 * crate::sim::TICK, "{waited}");
        assert!(turned(sim.npcs[0].yaw, 180.0), "{}", sim.npcs[0].yaw);
    }

    #[test]
    fn an_escort_looks_two_seconds_and_never_goes_to_a_heard_sound() {
        for at in [FAR_SHOT, [0.0, 50.0, -300.0]] {
            let mut sim = reactors("TerroristEscort", &[[0.0, 0.0, 300.0]], true);
            sim.time = 10.0;
            shot(&mut sim, at);
            let mut log = Vec::new();
            react_for(&mut sim, 20.0, crate::sim::TICK, |s| log.push((s.time - 10.0, top(s, 0))));
            let first_end = log.iter().position(|l| l.1 != Some("look")).map(|k| log[k].0).unwrap();
            assert!(first_end > 2.0 && first_end < 2.0 + 2.5 * crate::sim::TICK, "{first_end}");
            assert!(log.iter().all(|l| matches!(l.1, None | Some("look"))), "{at:?}");
        }
    }

    #[test]
    fn the_far_holders_stand_up_together_when_the_shot_is_forgotten() {
        for dt in [1.0 / 30.0, 1.0 / 240.0] {
            let mut sim = reactors("Defend", &[[0.0, 0.0, 300.0], [200.0, 0.0, 300.0], [-200.0, 0.0, 300.0]], true);
            sim.time = 10.0;
            shot(&mut sim, FAR_SHOT);
            let mut stood = [None; 3];
            react_for(&mut sim, 45.0, dt, |s| {
                for (k, t) in stood.iter_mut().enumerate() {
                    if t.is_none() && s.time - 10.0 > 10.0 && top(s, k).is_none() {
                        *t = Some(s.time - 10.0);
                    }
                }
            });
            // Each held until the shot was forgotten, 40 s after it was heard (on the first tick),
            // all on the same tick
            let t = stood[0].expect("never stood");
            assert!(t > 40.0 + dt - 1e-3 && t <= 40.0 + 2.0 * dt + 1e-3, "dt {dt}: stood at {t}");
            assert_eq!(stood, [Some(t); 3], "dt {dt}");
            for k in 0..3 {
                assert_eq!(sim.npcs[k].stance, Some(Stance::Stand), "dt {dt}");
            }
        }
    }

    #[test]
    fn a_holder_near_the_shot_with_no_cover_point_holds_its_time_runs_to_the_point_and_holds_again() {
        let mut sim = reactors("Defend", &[[0.0, 0.0, 300.0]], true);
        let point = [0.0, 50.0, -90.0];
        sim.time = 10.0;
        shot(&mut sim, point);
        let t = original_ai::hold_time(original_ai::Pace::Normal, 0.0, 30.0, 50.0, false);
        let mut log = Vec::new();
        react_for(&mut sim, 12.0, crate::sim::TICK, |s| log.push((s.time - 10.0, top(s, 0), at(s))));
        // It held from its first second for its time, then went after the point in the open
        let engaged = log.iter().find(|l| l.1 == Some("engage")).map(|l| l.0).expect("it never went after the point");
        assert!(engaged > t && engaged < t + 1.0, "{engaged} against a hold of {t}");
        assert!(log.iter().filter(|l| l.0 > 1.0 && l.0 < t).all(|l| l.1 == Some("hold")));
        // It ran toward the point, then held again
        let nearest = log.iter().map(|l| super::super::dist3(l.2, [0.0, 0.0, -90.0])).fold(f32::INFINITY, f32::min);
        assert!(nearest < 250.0, "it came no nearer than {nearest}");
        assert_eq!(log.last().unwrap().1, Some("hold"));
    }

    #[test]
    fn a_near_miss_ends_a_hold_and_a_defender_takes_cover_from_where_it_stands() {
        let mut sim = reactors("Defend", &[[0.0, 0.0, 300.0]], true);
        shot(&mut sim, [0.0, 50.0, -300.0]);
        react_for(&mut sim, 3.0, crate::sim::TICK, |_| {});
        let since = |s: &crate::sim::Sim| steps(s, 0).iter().find_map(|h| match h { HeardStep::Hold { since, .. } => Some(*since), _ => None });
        let first = since(&sim).expect("holding");
        // A player's bullet along x, 60 to its side
        let ray = ([-400.0, 60.0, 360.0], [1.0, 0.0, 0.0]);
        sim.note_near_misses(ray.0, ray.1, crate::sim::Shooter::Player(0), None, None, None);
        assert!(sim.npcs[0].mind.as_ref().unwrap().near_miss);
        react_for(&mut sim, 1.0, crate::sim::TICK, |_| {});
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert_eq!((m.near_miss, m.alertness), (false, Alertness::Alert));
        // A new hold, begun at the near miss, where it stands
        assert!(since(&sim).is_some_and(|s| s > first + 2.0), "{:?}", steps(&sim, 0));
        assert_eq!(steps(&sim, 0).len(), 1);
        assert_eq!(at(&sim), [0.0, 0.0, 300.0]);
        // A terrorist's own bullet is no near miss to it
        sim.note_near_misses(ray.0, ray.1, crate::sim::Shooter::Character(0), None, None, None);
        assert!(!sim.npcs[0].mind.as_ref().unwrap().near_miss);
        // An investigator takes cover with no hold after
        let mut sim = reactors("Investigate", &[[0.0, 0.0, 300.0]], true);
        sim.note_near_misses(ray.0, ray.1, crate::sim::Shooter::Player(0), None, None, None);
        react_for(&mut sim, 1.0, crate::sim::TICK, |_| {});
        assert!(steps(&sim, 0).is_empty(), "{:?}", steps(&sim, 0));
    }

    /// A man of the box room with a near miss just passed, one cover point 250 west of him that covers him
    fn missed(mode: &str, rule: bool) -> crate::sim::Sim {
        let mut sim = reactors(mode, &[[0.0, 0.0, -300.0]], true);
        sim.stock_ai_rest = rule;
        sim.fight_on_the_move = true;
        let point = crate::sht::CoverPoint { at: [-250.0, 0.0, -300.0], d1: [-1.0, 1.0], d2: [1.0, 1.0], crouch: false };
        sim.sht = Some(box_sht(&WEST, &EAST, vec![point], Vec::new()));
        // As he arrives: within 40 of the point, facing west
        (sim.npcs[0].pos, sim.npcs[0].yaw) = ([-220.0, 0.0, -300.0], -90.0);
        sim.npcs[0].mind.as_mut().unwrap().near_miss = true;
        sim
    }

    // With `Sim::stock_ai_rest` he arrives from a near miss within 40 of the point and turns back the way he came; without
    // a hold he waits 2 s there, and the plan goes on
    #[test]
    fn a_near_misss_cover_is_held_facing_back_and_without_a_hold_waited_out_two_seconds() {
        for (rule, want) in [(true, 90.0), (false, -90.0)] {
            let mut sim = missed("Defend", rule);
            let m = sim.npcs[0].mind.as_mut().unwrap();
            m.near_miss = false;
            m.cover_point = Some((0, 0, 0));
            m.cover_ends = f32::INFINITY;
            m.heard_steps = vec![HeardStep::Cover { at: [0.0, 0.0, -300.0], point: Some(((0, 0, 0), [-250.0, 0.0, -300.0], false)), searched: true, hold: true, asked: true, escape: false, near: rule }];
            react_for(&mut sim, crate::sim::TICK, crate::sim::TICK, |_| {});
            let heading = steps(&sim, 0).iter().find_map(|h| match h { HeardStep::Hold { heading, .. } => Some(*heading), _ => None }).expect("holding");
            assert!(yaw_off(heading, want).abs() < 3.0, "{rule}: {heading}");
        }
        for rule in [true, false] {
            let mut sim = missed("Investigate", rule);
            let m = sim.npcs[0].mind.as_mut().unwrap();
            m.near_miss = false;
            m.cover_point = Some((0, 0, 0));
            m.cover_ends = f32::INFINITY;
            m.heard_steps = vec![HeardStep::Cover { at: [0.0, 0.0, -300.0], point: Some(((0, 0, 0), [-250.0, 0.0, -300.0], false)), searched: true, hold: false, asked: true, escape: false, near: rule }];
            let mut waited = 0.0;
            react_for(&mut sim, 8.0, crate::sim::TICK, |s| {
                if top(s, 0) == Some("wait") {
                    waited += crate::sim::TICK;
                }
            });
            assert!(steps(&sim, 0).is_empty(), "{rule}: {:?}", steps(&sim, 0));
            if rule {
                assert!((waited - 2.0).abs() < 0.1, "{waited}");
                assert!(yaw_off(sim.npcs[0].yaw, 90.0).abs() < 3.0, "{}", sim.npcs[0].yaw);
            } else {
                assert_eq!(waited, 0.0);
            }
        }
    }

    // With `Sim::stock_ai_rest` a run to cover from a near miss that lasts 10 s is dropped: no point held, no hold, no wait
    #[test]
    fn a_near_misss_run_that_lasts_too_long_is_dropped_without_a_hold() {
        for rule in [true, false] {
            let mut sim = missed("Defend", rule);
            // Still on his way, far from the point, its 10 s run out
            let now = sim.time;
            sim.npcs[0].pos = [0.0, 0.0, -300.0];
            let m = sim.npcs[0].mind.as_mut().unwrap();
            m.near_miss = false;
            m.cover_point = Some((0, 0, 0));
            m.cover_ends = now;
            m.path = vec![([-250.0, 0.0, -300.0], None)];
            m.heard_steps = vec![HeardStep::Cover { at: [0.0, 0.0, -300.0], point: Some(((0, 0, 0), [-250.0, 0.0, -300.0], false)), searched: true, hold: true, asked: true, escape: false, near: rule }];
            react_for(&mut sim, crate::sim::TICK, crate::sim::TICK, |_| {});
            if rule {
                assert!(steps(&sim, 0).is_empty() && sim.npcs[0].mind.as_ref().unwrap().cover_point.is_none(), "{:?}", steps(&sim, 0));
            } else {
                assert_eq!(top(&sim, 0), Some("hold"));
            }
        }
    }

    // With `Sim::stock_ai_rest` a calm man who remembers a threat he can follow goes by it, not by the near miss
    #[test]
    fn a_calm_man_with_a_threat_in_mind_does_not_take_cover_from_a_near_miss() {
        for rule in [true, false] {
            let mut sim = reactors("Defend", &[[0.0, 0.0, 300.0]], true);
            sim.stock_ai_rest = rule;
            sim.time = 10.0;
            shot(&mut sim, FAR_SHOT);
            react_for(&mut sim, 0.1, crate::sim::TICK, |_| {});
            let m = sim.npcs[0].mind.as_mut().unwrap();
            assert!(!m.known.is_empty());
            m.heard_steps.clear();
            m.look_pause_until = 0.0;
            m.near_miss = true;
            react_for(&mut sim, crate::sim::TICK, crate::sim::TICK, |_| {});
            let covering = steps(&sim, 0).iter().any(|h| matches!(h, HeardStep::Cover { .. } | HeardStep::Hold { .. }));
            assert_eq!(covering, !rule, "{rule}: {:?}", steps(&sim, 0));
        }
    }

    // On patrol a fresh slot with a place in the level keeps a near miss off, with nobody behind it too; one with none does
    // not. A man looking into a noise takes cover when nothing he remembers is better
    #[test]
    fn a_near_miss_and_a_remembered_sound_of_nobodys() {
        for (looking, area, covers) in [(true, Some((0, 0)), true), (false, Some((0, 0)), false), (false, None, true)] {
            let mut sim = reactors("Defend", &[[0.0, 0.0, 300.0]], true);
            sim.stock_ai_rest = true;
            sim.time = 10.0;
            shot(&mut sim, FAR_SHOT);
            react_for(&mut sim, 0.1, crate::sim::TICK, |_| {});
            let m = sim.npcs[0].mind.as_mut().unwrap();
            m.heard_steps.clear();
            m.look_pause_until = 0.0;
            m.known.iter_mut().for_each(|k| (k.who, k.area) = (None, area));
            let slot = m.known[0];
            if looking {
                m.heard_steps = vec![HeardStep::Investigate { at: slot.at, who: None, last_test: f32::NEG_INFINITY, asked: false, slot: (slot.ty, slot.level, 0.0) }];
            } else {
                m.patrol = vec![Patrol::Zones];
            }
            m.near_miss = true;
            react_for(&mut sim, crate::sim::TICK, crate::sim::TICK, |_| {});
            let covered = steps(&sim, 0).iter().any(|h| matches!(h, HeardStep::Cover { .. } | HeardStep::Hold { .. }));
            assert_eq!(covered, covers, "looking {looking} area {area:?}: {:?}", steps(&sim, 0));
        }
    }

    // With `Sim::stock_ai_rest` a man who panics lets his cover point go
    #[test]
    fn a_panic_frees_the_cover_point() {
        for rule in [true, false] {
            let mut sim = reactors("Defend", &[[0.0, 0.0, 300.0]], true);
            sim.stock_ai_rest = rule;
            let m = sim.npcs[0].mind.as_mut().unwrap();
            (m.cover_point, m.fear.level, m.fear_checked) = (Some((0, 0, 0)), 10, false);
            sim.fear_checks(&mut Vec::new());
            let m = sim.npcs[0].mind.as_ref().unwrap();
            assert!(m.panic.is_some());
            assert_eq!(m.cover_point.is_none(), rule);
        }
    }

    #[test]
    fn after_a_look_a_second_sound_within_the_pause_sends_it_to_cover_not_to_look() {
        let mut sim = reactors("Defend", &[[0.0, 0.0, 300.0]], true);
        sim.time = 10.0;
        shot(&mut sim, FAR_SHOT);
        react_for(&mut sim, 4.1, crate::sim::TICK, |_| {});
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert!(m.look_pause_until >= sim.time + 0.5 && m.look_pause_until <= sim.time + 5.0, "{} at {}", m.look_pause_until, sim.time);
        // Its cover and hold: a second far sound in the pause gets no look
        shot(&mut sim, [3000.0, 50.0, 300.0]);
        let mut tops = Vec::new();
        react_for(&mut sim, 0.5, crate::sim::TICK, |s| tops.push(top(s, 0)));
        assert!(!tops.contains(&Some("look")), "{tops:?}");
        assert_eq!(tops.last(), Some(&Some("hold")));
    }

    #[test]
    fn the_same_seed_startles_the_same_terrorists() {
        let places: Vec<V3> = (0..8).map(|k| [-350.0 + 100.0 * k as f32, 0.0, 300.0]).collect();
        let startled = |seed: u64| {
            let mut sim = reactors("Defend", &places, false);
            sim.fear_rng = seed;
            shot(&mut sim, FAR_SHOT);
            react_for(&mut sim, crate::sim::TICK, crate::sim::TICK, |_| {});
            (0..places.len()).filter(|&k| steps(&sim, k).iter().any(|s| matches!(s, HeardStep::Startle { .. }))).collect::<Vec<_>>()
        };
        let once = startled(12345);
        assert_eq!(once, startled(12345));
        // Bored before a far shot at Self-control 30: about half startle
        assert!(!once.is_empty() && once.len() < places.len(), "{once:?}");
        // A startled one stands still, its look under its startle, and barks
        let mut sim = reactors("Defend", &places, false);
        sim.fear_rng = 12345;
        shot(&mut sim, FAR_SHOT);
        sim.time += crate::sim::TICK;
        let mut ev = Vec::new();
        sim.terrorists(crate::sim::TICK, &[], &mut ev);
        let k = once[0];
        assert!(matches!(steps(&sim, k)[..], [HeardStep::Look { .. }, HeardStep::Startle { .. }]), "{:?}", steps(&sim, k));
        assert_eq!(sim.npcs[k].gesture.map(|g| g.0), Some("rr_1"));
        assert!(ev.iter().any(|e| matches!(e, crate::sim::Event::Sound { name, by: Some(crate::sim::SoundBy::Npc(n)), .. } if *n == k && name.contains("re_strt"))));
    }

    #[test]
    fn a_trigger_plan_firing_clears_the_hold_but_keeps_a_startle() {
        let react = Reaction { name: "Go".into(), priority: 0, only: false, when: vec![Condition::Time(0.0)], plan: Plan { mode: Some(6), ..Plan::default() } };
        for original in [false, true] {
            let orders = Orders { plan: Plan { mode: Some(5), ..Plan::default() }, reactions: vec![react.clone()], ..Orders::default() };
            let mut m = mind(Alertness::Ready).with_orders(0, Rc::new(orders));
            assert_eq!(m.mode(), original_ai::Mode::Defend);
            let startle = HeardStep::Startle { until: 3.0 };
            m.heard_steps = vec![HeardStep::Hold { since: 0.0, t: 5.0, heading: 0.0, crouch: true, glance_at: 0.0 }, startle];
            m.cover_point = Some((0, 0, 0));
            let team = TeamState { time: 1.0, ..TeamState::default() };
            assert_eq!(m.react(team, |_| false, original), Some(0));
            assert_eq!(m.heard_steps, [startle]);
            assert_eq!(m.cover_point, None);
            // Its ROE words take effect at once
            assert_eq!(m.mode(), original_ai::Mode::Advance);
        }
    }

    #[test]
    fn with_the_walk_to_any_sound_a_terrorist_walks_to_what_it_heard_as_before() {
        let mut sim = reactors("Investigate", &[[0.0, 0.0, 300.0]], true);
        sim.npcs[0].mind.as_mut().unwrap().orders = Rc::new(Orders { plan: Plan { roe: Roe::Investigate, ..Plan::default() }, ..Orders::default() });
        sim.walk_to_any_sound = true;
        sim.heard.push(sound([200.0, 50.0, 300.0], hearing::Kind::Gunfire.bit(), hearing::Side::Operative));
        let mut walked = false;
        react_for(&mut sim, 2.0, crate::sim::TICK, |s| walked |= s.npcs[0].walking);
        assert!(walked);
        assert!(steps(&sim, 0).is_empty());
    }

    // The fear check, panic and giving up from fear (`fear_reactions`)

    fn cover_at(at: V3, d1: [f32; 2], d2: [f32; 2], crouch: bool) -> crate::sht::CoverPoint {
        crate::sht::CoverPoint { at, d1, d2, crouch }
    }

    /// The guard from `standoff` at (0, 0, 300), facing away from the player and seeing no further
    /// than 10 (so no one frightens or calms it but itself), with the original's rules, fear and
    /// fear reactions on, on a flat level of `cover` points whose panic point is `panic`. Its
    /// Self-control is 30.
    fn panicky(cover: Vec<crate::sht::CoverPoint>, panic: Option<V3>) -> crate::sim::Sim {
        let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
        (sim.original_terrorists, sim.original_brain, sim.fear_and_stealth, sim.fear_reactions) = (true, true, true, true);
        sim.npcs[0].mind.as_mut().unwrap().sight = 10.0;
        let second = panic.map(|at| vec![cover_at(at, [-1.0, 1.0], [1.0, 1.0], false)]).unwrap_or_default();
        sim.sht = Some(crate::sht::tests::flat_level(500.0, cover, second));
        sim
    }

    /// Sets its fear so that its fear level is `level`
    fn scare(sim: &mut crate::sim::Sim, level: f32) {
        sim.npcs[0].mind.as_mut().unwrap().fear.amount = 30.0 + level + 0.5;
    }

    fn guard(sim: &crate::sim::Sim) -> &Mind {
        sim.npcs[0].mind.as_ref().unwrap()
    }

    /// Ticks `seconds`: the cries heard (panic barks and surrender cries), the log, and whether it
    /// was ever seen running
    fn panic_run(sim: &mut crate::sim::Sim, seconds: f32) -> (Vec<String>, Vec<String>, bool) {
        let still = crate::sim::Input { run: true, ..Default::default() };
        let (mut cries, mut log, mut ran) = (Vec::new(), Vec::new(), false);
        for _ in 0..(seconds / crate::sim::TICK).round() as usize {
            for e in sim.tick(&[still], crate::sim::TICK) {
                match e {
                    crate::sim::Event::Sound { name, .. } if name.contains("_pan") || name.contains("_sur") => cries.push(name),
                    crate::sim::Event::Log(l) => log.push(l),
                    _ => {}
                }
            }
            ran |= sim.npcs[0].walking && sim.npcs[0].gait == Gait::Run;
        }
        (cries, log, ran)
    }

    // By `stock_ai_leftovers` the panic and surrender cries are speech too, which only a plan's trigger notices
    #[test]
    fn a_panic_and_a_surrender_cry_are_speech_noises() {
        for (rule, level, cry) in [(false, 30.0, "_pan"), (true, 30.0, "_pan"), (false, 60.0, "_sur"), (true, 60.0, "_sur")] {
            let mut sim = panicky(Vec::new(), None);
            (sim.original_hearing, sim.stock_ai_leftovers) = (true, rule);
            sim.ranges.clear();
            scare(&mut sim, level);
            let still = crate::sim::Input { run: true, ..Default::default() };
            let (mut cried, mut speech) = (false, Vec::new());
            for _ in 0..30 {
                cried |= sim.tick(&[still], crate::sim::TICK).iter().any(|e| matches!(e, crate::sim::Event::Sound { name, .. } if name.contains(cry)));
                speech.extend(sim.heard.iter().filter(|h| h.kinds == hearing::Kind::Speech.bit()).map(|h| (h.side, h.by, h.min, h.max)));
                if cried {
                    break;
                }
            }
            assert!(cried, "rule {rule} {cry}");
            let want = if rule { vec![(hearing::Side::Terrorist, Some(0), 300.0, 3000.0)] } else { Vec::new() };
            assert_eq!(speech, want, "rule {rule} {cry}");
        }
    }

    fn flat_dist(sim: &crate::sim::Sim, to: V3) -> f32 {
        (sim.npcs[0].pos[0] - to[0]).hypot(sim.npcs[0].pos[2] - to[2])
    }

    #[test]
    fn the_fear_check_runs_once_at_the_first_crossing() {
        // Not yet above its Self-control: no check
        let mut sim = panicky(vec![], None);
        scare(&mut sim, -5.0);
        panic_run(&mut sim, 0.5);
        assert!(!guard(&sim).fear_checked);
        // First above it at level 5: the check runs and nothing comes of it, then or ever, at 40 too
        scare(&mut sim, 5.0);
        let (cries, _, _) = panic_run(&mut sim, crate::sim::TICK);
        assert!(guard(&sim).fear_checked && guard(&sim).panic.is_none() && cries.is_empty(), "{cries:?}");
        scare(&mut sim, 40.0);
        let (cries, _, _) = panic_run(&mut sim, 1.0);
        assert!(guard(&sim).panic.is_none() && !sim.npcs[0].surrendered() && cries.is_empty(), "{cries:?}");
        // First above it at 15: it panics at level 1, with one bark of the five
        let mut sim = panicky(vec![], None);
        scare(&mut sim, 15.0);
        let (cries, _, _) = panic_run(&mut sim, 1.0);
        assert_eq!(cries.len(), 1, "{cries:?}");
        assert!(PANIC_BARKS.contains(&cries[0].as_str()), "{cries:?}");
        assert_eq!(guard(&sim).panic.map(|p| p.level), Some(1));
        // Without the rule there is no check and no panic
        let mut sim = panicky(vec![], None);
        sim.fear_reactions = false;
        scare(&mut sim, 15.0);
        let (cries, _, _) = panic_run(&mut sim, 1.0);
        assert!(!guard(&sim).fear_checked && guard(&sim).panic.is_none() && cries.is_empty());
    }

    #[test]
    fn the_panic_bark_is_each_of_the_five_by_the_draw() {
        let mut heard = std::collections::HashSet::new();
        for seed in 0..60u64 {
            let mut sim = panicky(vec![], None);
            sim.fear_rng = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
            scare(&mut sim, 15.0);
            let (cries, _, _) = panic_run(&mut sim, 0.2);
            heard.extend(cries);
        }
        assert_eq!(heard.len(), 5, "{heard:?}");
    }

    #[test]
    fn fear_15_panics_to_cover_and_ends_below_10() {
        // A crouching cover point 300 east of it, covering from the west, where it stands
        let point = [300.0, 0.0, 300.0];
        let mut sim = panicky(vec![cover_at(point, [-1.0, -1.0], [-1.0, 1.0], true)], None);
        scare(&mut sim, 15.0);
        let (_, log, ran) = panic_run(&mut sim, 1.5);
        assert!(ran, "it runs there");
        assert!(flat_dist(&sim, point) <= original_ai::COVER_ARRIVE, "{:?} {log:?}", sim.npcs[0].pos);
        assert_eq!(guard(&sim).panic.map(|p| p.level), Some(1));
        assert_eq!(guard(&sim).running().and_then(|r| r.point), Some((0, 0, 0)));
        assert_eq!(guard(&sim).cover_history[0], Some((0, 0, 0)));
        // It crouches there, turned round to face back the way it came
        assert_eq!(sim.npcs[0].stance, Some(Stance::Kneel));
        assert!(sim.npcs[0].yaw.to_radians().sin() < -0.9, "yaw {}", sim.npcs[0].yaw);
        // Its fear below 10: the panic ends (its fear level is read the tick after the change)
        scare(&mut sim, 5.0);
        let (_, log, _) = panic_run(&mut sim, 2.0 * crate::sim::TICK);
        assert!(guard(&sim).panic.is_none() && guard(&sim).running().is_none());
        assert!(log.iter().any(|l| l.contains("panic ends")), "{log:?}");
    }

    #[test]
    fn at_level_1_with_no_cover_it_crouches_where_it_stands_and_searches_again_two_seconds_on() {
        let mut sim = panicky(vec![], None);
        scare(&mut sim, 15.0);
        panic_run(&mut sim, 0.5);
        assert_eq!(sim.npcs[0].stance, Some(Stance::Kneel));
        assert!(flat_dist(&sim, [0.0, 0.0, 300.0]) < 1.0);
        let first = guard(&sim).running().map(|r| r.there.unwrap().0).unwrap();
        panic_run(&mut sim, 2.0);
        let again = guard(&sim).running().map(|r| r.there.unwrap().0).unwrap();
        assert!((again - first - original_ai::COVER_WAIT).abs() < 0.1, "{first} then {again}");
    }

    #[test]
    fn fear_30_walks_to_the_levels_panic_point() {
        let spot = [-300.0, 0.0, -300.0];
        let mut sim = panicky(vec![], Some(spot));
        scare(&mut sim, 30.0);
        let (cries, _, ran) = panic_run(&mut sim, 2.5);
        assert!(ran, "it runs there");
        assert_eq!(cries.len(), 1);
        assert!(flat_dist(&sim, spot) <= original_ai::COVER_ARRIVE, "{:?}", sim.npcs[0].pos);
        assert_eq!(guard(&sim).panic.map(|p| p.level), Some(2));
        // It stays there, on its feet
        panic_run(&mut sim, 2.0);
        assert!(flat_dist(&sim, spot) <= original_ai::COVER_ARRIVE);
        assert!(!sim.npcs[0].walking && sim.npcs[0].stance == Some(Stance::Stand));
        // Every panicking terrorist runs to that same spot: with none, it takes cover as at level 1
        let mut sim = panicky(vec![], None);
        scare(&mut sim, 30.0);
        panic_run(&mut sim, 0.5);
        assert_eq!(guard(&sim).panic.map(|p| p.level), Some(2));
        assert!(flat_dist(&sim, [0.0, 0.0, 300.0]) < 1.0 && sim.npcs[0].stance == Some(Stance::Kneel));
    }

    #[test]
    fn cl01s_panic_point_is_the_one_the_original_ran_to() {
        let path = std::path::Path::new("data/map/cl01/cl01.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let level = crate::map::read(path).expect("cl01 loads");
        let sht = crate::sht::read_with_planes(path, &level).expect("cl01's .sht");
        let p = original_ai::panic_point(&sht).expect("a panic point");
        assert!((p[0] - 24644.3).abs() < 0.5 && (p[1] - 32767.0).abs() < 0.5 && (p[2] - 33177.7).abs() < 0.5, "{p:?}");
    }

    #[test]
    fn with_panic_to_cover_level_2_runs_to_the_nearest_cover_away_from_the_threat() {
        // The threat it heard 750 behind it; a point 100 toward it (nearer the threat: refused) and
        // one further off, both covering from it; the panic point elsewhere
        let south = |at: V3| cover_at(at, [1.0, -1.0], [-1.0, -1.0], true);
        let (near, away, spot) = ([0.0, 0.0, 200.0], [300.0, 0.0, 450.0], [-300.0, 0.0, -300.0]);
        for enhanced in [false, true] {
            let mut sim = panicky(vec![south(near), south(away)], Some(spot));
            sim.panic_to_cover = enhanced;
            sim.npcs[0].mind.as_mut().unwrap().heard = Some(([0.0, 0.0, -450.0], 0.0));
            scare(&mut sim, 30.0);
            panic_run(&mut sim, 2.5);
            let end = if enhanced { away } else { spot };
            assert!(flat_dist(&sim, end) <= original_ai::COVER_ARRIVE, "enhanced {enhanced}: {:?}", sim.npcs[0].pos);
            if enhanced {
                assert_eq!(sim.npcs[0].stance, Some(Stance::Kneel));
            }
        }
    }

    #[test]
    fn fear_50_surrenders() {
        // At the check
        let mut sim = panicky(vec![], None);
        scare(&mut sim, 55.0);
        let (cries, _, _) = panic_run(&mut sim, 0.5);
        assert!(sim.npcs[0].surrendered() && guard(&sim).panic.is_none());
        assert_eq!(sim.npcs[0].stance, Some(Stance::Kneel));
        assert_eq!(cries.len(), 1, "{cries:?}");
        assert!(cries[0].contains("_sur"), "{cries:?}");
        // While it panics
        let mut sim = panicky(vec![], Some([-300.0, 0.0, -300.0]));
        scare(&mut sim, 30.0);
        panic_run(&mut sim, 0.5);
        assert_eq!(guard(&sim).panic.map(|p| p.level), Some(2));
        scare(&mut sim, 60.0);
        let (cries, _, _) = panic_run(&mut sim, 0.2);
        assert!(sim.npcs[0].surrendered() && guard(&sim).panic.is_none() && !sim.npcs[0].walking);
        assert_eq!(cries.len(), 1, "{cries:?}");
        assert!(cries[0].contains("_sur"), "{cries:?}");
    }

    // While terrorists never give up of their own accord (version 93 on), neither fear nor running dry makes one
    // give up; a plan's Surrender step still does
    #[test]
    fn with_no_surrender_no_terrorist_gives_up_of_its_own_accord() {
        // Fear at the check
        let mut sim = panicky(vec![], None);
        sim.no_surrender = true;
        scare(&mut sim, 55.0);
        let (cries, _, _) = panic_run(&mut sim, 0.5);
        assert!(!sim.npcs[0].surrendered() && cries.iter().all(|c| !c.contains("_sur")), "{cries:?}");
        // Fear while it panics: the panic ends instead
        let mut sim = panicky(vec![], Some([-300.0, 0.0, -300.0]));
        sim.no_surrender = true;
        scare(&mut sim, 30.0);
        panic_run(&mut sim, 0.5);
        scare(&mut sim, 60.0);
        let (cries, _, _) = panic_run(&mut sim, 0.2);
        assert!(!sim.npcs[0].surrendered() && cries.iter().all(|c| !c.contains("_sur")), "{cries:?}");
        // Running dry with someone in sight
        let mut sim = brain_standoff([0.0, 0.0, 0.0], 180.0, 0.4, Alertness::Bored);
        (sim.original_terrorists, sim.fear_and_stealth, sim.no_surrender) = (true, true, true);
        let m = sim.npcs[0].mind.as_mut().unwrap();
        (m.ammo, m.magazines) = (1, 0);
        let still = crate::sim::Input { run: true, ..Default::default() };
        for _ in 0..(8.0 / crate::sim::TICK) as usize {
            sim.tick(&[still], crate::sim::TICK);
        }
        assert!(!sim.npcs[0].surrendered());
    }

    #[test]
    fn its_level_follows_its_fear_while_it_panics() {
        let spot = [-300.0, 0.0, -300.0];
        let mut sim = panicky(vec![], Some(spot));
        scare(&mut sim, 15.0);
        panic_run(&mut sim, 0.5);
        assert_eq!(guard(&sim).panic.map(|p| p.level), Some(1));
        // Up to 30: level 2, and off to the panic point, with no second bark
        scare(&mut sim, 30.0);
        let (cries, _, _) = panic_run(&mut sim, 2.5);
        assert_eq!(guard(&sim).panic.map(|p| p.level), Some(2));
        assert!(cries.is_empty(), "{cries:?}");
        assert!(flat_dist(&sim, spot) <= original_ai::COVER_ARRIVE);
    }

    #[test]
    fn a_near_miss_after_4_seconds_ends_a_panic() {
        let spot = [-300.0, 0.0, -300.0];
        let mut sim = panicky(vec![], Some(spot));
        scare(&mut sim, 30.0);
        panic_run(&mut sim, 1.0);
        // The fear check's panic counts from the game's start: a near miss before 4 s of the game
        // leaves it panicking
        sim.npcs[0].mind.as_mut().unwrap().near_miss = true;
        panic_run(&mut sim, crate::sim::TICK);
        assert_eq!(guard(&sim).panic.map(|p| p.level), Some(2));
        panic_run(&mut sim, 3.2);
        assert!(sim.time >= original_ai::PANIC_NEAR_MISS);
        assert_eq!(guard(&sim).panic.map(|p| p.level), Some(2));
        // After it: the panic ends, its team is aware, and it takes cover from where it stands
        // (with no cover point, crouched where it is)
        sim.npcs[0].mind.as_mut().unwrap().near_miss = true;
        let (_, log, _) = panic_run(&mut sim, crate::sim::TICK);
        let m = guard(&sim);
        assert!(m.panic.is_none(), "{log:?}");
        assert_eq!((m.awareness, m.alertness), (2, Alertness::Alert));
        assert!(m.cover_run.is_some_and(|r| r.point.is_none() && r.there.is_some()));
        assert_eq!(sim.npcs[0].stance, Some(Stance::Kneel));
        assert!(log.iter().any(|l| l.contains("missed narrowly")), "{log:?}");
        // Its wait over, the run is done and its plan goes on
        panic_run(&mut sim, original_ai::COVER_WAIT + 0.1);
        assert!(guard(&sim).cover_run.is_none() && guard(&sim).panic.is_none());
    }

    // ---- The patrols (`patrols_as_original`) ----

    /// The box room's own `.sht`: its room "1" of two areas, west (x below 0) and east, with these
    /// path points, joined along x = 0. The west area also has `cover` and `walls`, listed in its
    /// one cell.
    fn box_sht(west: &[V3], east: &[V3], cover: Vec<crate::sht::CoverPoint>, walls: Vec<crate::sht::Wall>) -> crate::sht::Sht {
        use crate::sht::{tests::square, Area, Grid, Link, Node, Room, Sht};
        let mut floor_tris = Vec::new();
        floor_tris.extend(square(-500.0, -500.0, 0.0, 500.0, 0.0));
        floor_tris.extend(square(0.0, -500.0, 500.0, 500.0, 0.0));
        let nodes = |points: &[V3]| points.iter().map(|&pos| Node { pos, edges: Vec::new() }).collect();
        let cells = |x0: f32, cover: usize, walls: usize| Grid {
            min: [x0, -500.0], max: [x0 + 500.0, 500.0], cells: [1, 1],
            cover: vec![(0..cover as u16).collect()], walls: vec![(0..walls as u16).collect()], floors: vec![],
        };
        let west_area = Area { name: "shermanlevel1_0".into(), nodes: nodes(west), links: vec![0], floor_tris: vec![0, 1], grid: cells(-500.0, cover.len(), walls.len()), cover, ..Area::default() };
        let east_area = Area { name: "shermanlevel1_1".into(), nodes: nodes(east), links: vec![0], floor_tris: vec![2, 3], grid: cells(0.0, 0, 0), ..Area::default() };
        let room = Room { cells: [1; 3], name: "1".into(), floor_tris, walls, areas: vec![west_area, east_area], floors: Vec::new(), bounds: [-500.0, -100.0, -500.0, 500.0, 300.0, 500.0] };
        let link = Link { ends: [(0, 0), (0, 1)], nodes: [0, 0], line: [[0.0, -500.0], [0.0, 500.0]], normal: [1.0, 0.0], points: [[-10.0, 0.0, 0.0], [10.0, 0.0, 0.0]], ..Default::default() };
        Sht { rooms: vec![room], links: vec![link] }
    }

    /// Six path points down the west side and the middle of the west area
    const WEST: [V3; 6] = [[-450.0, 0.0, -400.0], [-450.0, 0.0, 0.0], [-450.0, 0.0, 400.0], [-50.0, 0.0, -400.0], [-50.0, 0.0, 0.0], [-50.0, 0.0, 400.0]];
    const EAST: [V3; 2] = [[250.0, 0.0, -300.0], [250.0, 0.0, 300.0]];
    /// Where the patrolling guard starts, in the west area, more than 200 from each of its points
    const START: V3 = [-250.0, 0.0, -150.0];
    /// Two ticks: the first comes to the plan's PatrolZones, the second starts the patrol
    const TWO_TICKS: f32 = 2.0 * crate::sim::TICK;

    /// A bored guard at `at` in the box room with the original's hearing and reaction, alone (no
    /// player about), on the `route`, its team's zones `zones`, the room's `.sht` being `sht`
    fn patroller(at: V3, route: Vec<Step>, zones: &[(u32, Vec<u32>)], sht: crate::sht::Sht) -> crate::sim::Sim {
        let mut sim = standoff(at, 0.0);
        sim.players[0].active = false;
        (sim.original_hearing, sim.heard_reaction) = (true, true);
        let orders = Orders { plan: Plan { route, ..Plan::default() }, zones: zones.iter().cloned().collect(), ..Orders::default() };
        let mind = sim.npcs[0].mind.take().unwrap().with_orders(0, Rc::new(orders));
        sim.npcs[0].mind = Some(mind);
        sim.sht = Some(sht);
        sim
    }

    /// A seed for the draws, its bits spread (a small one draws small numbers first)
    fn spread_seed(k: u64) -> u64 {
        k.wrapping_mul(0x9e37_79b9_7f4a_7c15)
    }

    fn patrol(sim: &crate::sim::Sim) -> Vec<Patrol> {
        sim.npcs[0].mind.as_ref().unwrap().patrol.clone()
    }

    /// The terrorists' ticks for `seconds`, calling `each` after every tick with its events
    fn patrol_for(sim: &mut crate::sim::Sim, seconds: f32, mut each: impl FnMut(&crate::sim::Sim, &[crate::sim::Event])) {
        let end = sim.time + seconds;
        while sim.time < end - 1e-4 {
            sim.time += crate::sim::TICK;
            let mut ev = Vec::new();
            sim.terrorists(crate::sim::TICK, &[], &mut ev);
            each(sim, &ev);
        }
    }

    #[test]
    fn an_area_patrol_visits_up_to_four_points_200_apart_not_its_last_three() {
        for seed in (1..6u64).map(spread_seed) {
            let mut sim = patroller(START, vec![Step::PatrolZones], &[], box_sht(&WEST, &EAST, Vec::new(), Vec::new()));
            sim.fear_rng = seed;
            // Each visit of the first area patrol (its own, the west): the point, and where it stood
            // when it chose it
            let mut visits: Vec<(usize, V3)> = Vec::new();
            let mut before = at(&sim);
            let mut seen = false;
            let mut done = false;
            patrol_for(&mut sim, 60.0, |s, _| {
                if done {
                    return;
                }
                let area = patrol(s).iter().find_map(|p| match p {
                    Patrol::Area { area: 0, visits, last, .. } => Some((*visits, last[0])),
                    _ => None,
                });
                match area {
                    Some((n, Some(k))) if n as usize > visits.len() => visits.push((k as usize, before)),
                    None if seen => done = true,
                    _ => {}
                }
                seen |= area.is_some();
                before = at(s);
            });
            assert!(done, "seed {seed}: the area patrol never ended");
            assert_eq!(visits.len(), 4, "seed {seed}: {visits:?}");
            for (n, &(k, from)) in visits.iter().enumerate() {
                assert!(crate::sim::dist3(WEST[k], from) >= 200.0, "seed {seed}: visit {n} to {k} from {from:?}");
                // None of its last three
                assert!(visits[n.saturating_sub(3)..n].iter().all(|v| v.0 != k), "seed {seed}: {visits:?}");
            }
        }
        // An area of two points gets two visits
        let mut sim = patroller(START, vec![Step::PatrolZones], &[], box_sht(&WEST[..2], &EAST, Vec::new(), Vec::new()));
        let mut most = 0;
        patrol_for(&mut sim, 20.0, |s, _| {
            for p in patrol(s) {
                if let Patrol::Area { area: 0, visits, .. } = p {
                    most = most.max(visits);
                }
            }
        });
        assert_eq!(most, 2);
    }

    #[test]
    fn patrol_room_takes_its_own_area_first_then_the_others_from_a_random_start() {
        let three = |seed: u64| {
            let mut sht = box_sht(&WEST, &EAST, Vec::new(), Vec::new());
            // A third area, with no floor of its own
            let third = crate::sht::Area { name: "shermanlevel1_2".into(), nodes: vec![crate::sht::Node { pos: [400.0, 0.0, 400.0], edges: Vec::new() }], ..crate::sht::Area::default() };
            sht.rooms[0].areas.push(third);
            let mut sim = patroller([250.0, 0.0, 0.0], vec![Step::PatrolZones], &[], sht);
            sim.fear_rng = seed;
            patrol_for(&mut sim, TWO_TICKS, |_, _| {});
            let areas: Vec<u32> = patrol(&sim).iter().filter_map(|p| match p {
                Patrol::Area { area, .. } => Some(*area),
                _ => None,
            }).collect();
            (areas, patrol(&sim))
        };
        let mut orders = std::collections::HashSet::new();
        for seed in (1..20).map(spread_seed) {
            let (areas, stack) = three(seed);
            // Its own (the east, 1) on top, so first; the others round from a start
            assert_eq!(areas.last(), Some(&1), "{stack:?}");
            assert!(areas[..2] == [2, 0] || areas[..2] == [0, 2], "{areas:?}");
            assert_eq!(&stack[..2], &[Patrol::Zones, Patrol::Room { room: 0, started: true }]);
            orders.insert(areas);
        }
        // The start is drawn: both orders come
        assert_eq!(orders.len(), 2, "{orders:?}");
    }

    #[test]
    fn patrol_zones_with_no_zones_patrols_the_room_it_stands_in() {
        let mut sim = patroller(START, vec![Step::PatrolZones], &[], box_sht(&WEST, &EAST, Vec::new(), Vec::new()));
        patrol_for(&mut sim, crate::sim::TICK, |_, _| {});
        assert_eq!(patrol(&sim), [Patrol::Zones]);
        patrol_for(&mut sim, crate::sim::TICK, |_, _| {});
        assert_eq!(&patrol(&sim)[..2], &[Patrol::Zones, Patrol::Room { room: 0, started: true }]);
        // With zones, a zone patrol for each of them, from a random one
        let mut sim = patroller(START, vec![Step::AddZone(3), Step::AddZone(4), Step::PatrolZones], &[(3, vec![1]), (4, vec![1])], box_sht(&WEST, &EAST, Vec::new(), Vec::new()));
        patrol_for(&mut sim, TWO_TICKS, |_, _| {});
        let stack = patrol(&sim);
        assert_eq!(stack[0], Patrol::Zones);
        let zones: Vec<u32> = stack.iter().filter_map(|p| match p {
            Patrol::Zone { zone, .. } => Some(*zone),
            _ => None,
        }).collect();
        assert!(zones == [3, 4] || zones == [4, 3], "{stack:?}");
    }

    #[test]
    fn patrol_zones_never_ends_and_the_step_after_it_is_never_reached() {
        let route = vec![Step::PatrolZones, Step::Move([400.0, 0.0, 400.0])];
        let mut sim = patroller(START, route, &[], box_sht(&WEST, &EAST, Vec::new(), Vec::new()));
        let mut rooms = 0;
        patrol_for(&mut sim, 90.0, |s, ev| {
            rooms += ev.iter().filter(|e| matches!(e, crate::sim::Event::Log(l) if l.contains("patrols room"))).count();
            assert_eq!(s.npcs[0].mind.as_ref().unwrap().step, 0);
            assert_eq!(patrol(s).first(), Some(&Patrol::Zones));
        });
        // Round its room again and again
        assert!(rooms >= 2, "{rooms}");
        assert!(crate::sim::dist3(at(&sim), [400.0, 0.0, 400.0]) > 100.0);
    }

    #[test]
    fn a_wait_is_2_5_seconds_with_a_glance() {
        let mut sim = patroller(START, vec![Step::PatrolZones], &[], box_sht(&WEST[..2], &EAST, Vec::new(), Vec::new()));
        let start = sim.time;
        let mut waits: Vec<(f32, f32, f32)> = Vec::new();
        let mut glances = Vec::new();
        patrol_for(&mut sim, 60.0, |s, _| {
            if let Some(&Patrol::Wait { until, glance_at }) = patrol(s).last() {
                if waits.last().is_none_or(|w| w.1 != until) {
                    waits.push((s.time, until, glance_at));
                }
            }
            if let Some((m, t)) = s.npcs[0].gesture.filter(|g| (g.1 - s.time).abs() < 1e-4) {
                glances.push((t, m));
            }
        });
        assert!(waits.len() >= 4, "{waits:?}");
        // Each 2.5 s from the tick it began, its first glance from 0 to 3 s in
        for &(began, until, first) in &waits {
            assert!((until - began - 2.5).abs() < 1e-3, "{began} {until}");
            assert!(first >= began - 1e-3 && first <= began + 3.0, "{began} {first}");
        }
        // A bored one glances about standing
        assert!(!glances.is_empty() && glances.iter().all(|g| g.1 == "tia_2"), "{glances:?}");
        assert!(glances.iter().all(|g| g.0 > start));
    }

    #[test]
    fn a_patrol_waits_only_where_the_way_to_its_next_point_is_clear() {
        // A wall down the middle of the west area, between every point of its west side and the middle
        let wall = crate::sht::Wall { flags: 0, bottom: 0.0, top: 300.0, from: [-250.0, -500.0], to: [-250.0, 500.0], normal: [1.0, 0.0] };
        let points = [[-450.0, 0.0, -400.0], [-450.0, 0.0, 400.0]];
        let mut sim = patroller([-100.0, 0.0, 0.0], vec![Step::PatrolZones], &[], box_sht(&points, &EAST, Vec::new(), vec![wall]));
        patrol_for(&mut sim, TWO_TICKS, |_, _| {});
        assert!(matches!(patrol(&sim).last(), Some(Patrol::MoveTo { .. })), "{:?}", patrol(&sim));
        // With no wall it waits first
        let mut sim = patroller([-100.0, 0.0, 0.0], vec![Step::PatrolZones], &[], box_sht(&points, &EAST, Vec::new(), Vec::new()));
        patrol_for(&mut sim, TWO_TICKS, |_, _| {});
        assert!(matches!(patrol(&sim).last(), Some(Patrol::Wait { .. })), "{:?}", patrol(&sim));
    }

    #[test]
    fn under_the_walk_sweep_rule_a_patrol_waits_only_where_the_way_to_its_next_point_is_blocked() {
        let points = [[-450.0, 0.0, -400.0], [-450.0, 0.0, 400.0]];
        let strip = |top: f32| crate::sht::Wall { flags: 0, bottom: 0.0, top, from: [-250.0, -500.0], to: [-250.0, 500.0], normal: [1.0, 0.0] };
        for (walls, waits) in [(vec![strip(300.0)], true), (Vec::new(), false), (vec![strip(30.0)], false)] {
            let mut sim = patroller([-100.0, 0.0, 0.0], vec![Step::PatrolZones], &[], box_sht(&points, &EAST, Vec::new(), walls.clone()));
            sim.walk_sweep = true;
            patrol_for(&mut sim, TWO_TICKS, |_, _| {});
            assert_eq!(matches!(patrol(&sim).last(), Some(Patrol::Wait { .. })), waits, "{walls:?}: {:?}", patrol(&sim));
            assert!(patrol(&sim).iter().any(|p| matches!(p, Patrol::MoveTo { .. })), "{:?}", patrol(&sim));
        }
    }

    #[test]
    fn under_the_walk_sweep_rule_a_peek_goes_from_the_feet_to_a_side_then_forward() {
        // A point at (-250, 0) covering the north, the man on it: the first side is east, 150 off the
        // feet (x -100), the other west (x -400)
        let point = crate::sht::CoverPoint { at: [-250.0, 0.0, 0.0], d1: [-1.0, 1.0], d2: [1.0, 1.0], crouch: false };
        let across_side = |top: f32| crate::sht::Wall { flags: 0, bottom: 0.0, top, from: [-175.0, -100.0], to: [-175.0, 100.0], normal: [1.0, 0.0] };
        let across_forward = |top: f32| crate::sht::Wall { flags: 0, bottom: 0.0, top, from: [-160.0, 75.0], to: [-40.0, 75.0], normal: [0.0, 1.0] };
        let peek = |walls: Vec<crate::sht::Wall>| {
            let mut sim = reactors("Defend", &[[-250.0, 0.0, 0.0]], true);
            sim.sht = Some(box_sht(&WEST, &EAST, vec![point], walls));
            sim.walk_sweep = true;
            let now = sim.time;
            let m = sim.npcs[0].mind.as_mut().unwrap();
            m.cover_point = Some((0, 0, 0));
            m.heard_steps = vec![HeardStep::EngageFromCover { at: [-250.0, 0.0, 2000.0], peek: original_ai::Peek::Start, since: now }];
            react_for(&mut sim, crate::sim::TICK, crate::sim::TICK, |_| {});
            match steps(&sim, 0).last().copied() {
                Some(HeardStep::EngageFromCover { peek: original_ai::Peek::Out(s), .. }) => Some(s[0]),
                _ => None,
            }
        };
        assert_eq!(peek(Vec::new()), Some(-100.0));
        // A wall on the side leg, or only a ledge there: the other side
        assert_eq!(peek(vec![across_side(300.0)]), Some(-400.0));
        assert_eq!(peek(vec![across_side(30.0)]), Some(-400.0));
        // A wall on the forward leg stops that side; a ledge there does not
        assert_eq!(peek(vec![across_forward(300.0)]), Some(-400.0));
        assert_eq!(peek(vec![across_forward(30.0)]), Some(-100.0));
    }

    #[test]
    fn with_the_rule_off_zone_patrols_walk_to_room_centres_as_before() {
        let room = |sim: &crate::sim::Sim| sim.visibility.player_rooms(&sim.level, [0.0, 50.0, 0.0], None);
        for (reaction, centre) in [(false, false), (true, true), (true, false)] {
            let mut sim = patroller([300.0, 0.0, 300.0], Vec::new(), &[], box_sht(&WEST, &EAST, Vec::new(), Vec::new()));
            let rooms = room(&sim);
            let m = sim.npcs[0].mind.as_mut().unwrap();
            let mut orders = (*m.orders).clone();
            (orders.plan.route, orders.zones) = (vec![Step::AddZone(1), Step::PatrolZones], [(1, rooms)].into_iter().collect());
            m.orders = Rc::new(orders);
            (sim.heard_reaction, sim.room_centre_patrol) = (reaction, centre);
            let to = sim.visibility.center(room(&sim)[0]).unwrap();
            let mut nearest = f32::INFINITY;
            patrol_for(&mut sim, 4.0, |s, _| nearest = nearest.min(((at(s)[0] - to[0]).powi(2) + (at(s)[2] - to[2]).powi(2)).sqrt()));
            let original = reaction && !centre;
            assert_eq!(patrol(&sim).is_empty(), !original, "{reaction} {centre}");
            if !original {
                assert!(nearest < 31.0, "{reaction} {centre}: came no nearer than {nearest} to {to:?}");
            }
        }
    }

    #[test]
    fn after_going_to_see_it_waits_then_patrols_that_room_and_with_nothing_left_its_zones() {
        for left in [false, true] {
            let mut sim = reactors("Investigate", &[[0.0, 0.0, 300.0]], true);
            sim.sht = Some(box_sht(&WEST, &EAST, Vec::new(), Vec::new()));
            let room = sim.visibility.player_rooms(&sim.level, [0.0, 50.0, -300.0], None);
            let m = sim.npcs[0].mind.as_mut().unwrap();
            let mut orders = (*m.orders).clone();
            orders.zones.insert(1, room);
            // A post to hold, its plan's step left to it
            if left {
                orders.plan.route = vec![Step::Defend([0.0, 0.0, 300.0])];
            }
            m.orders = Rc::new(orders);
            m.zones = vec![1];
            shot(&mut sim, [-250.0, 50.0, -300.0]);
            let mut during = Vec::new();
            react_for(&mut sim, 3.0, crate::sim::TICK, |s| during.push(patrol(s)));
            // Under its wait, the patrol of the room of the place it came to see
            assert_eq!(top(&sim, 0), Some("wait"));
            let want = if left { vec![Patrol::Room { room: 0, started: false }] } else { vec![Patrol::Zones, Patrol::Room { room: 0, started: false }] };
            assert_eq!(patrol(&sim), want, "left {left}");
            react_for(&mut sim, 2.0, crate::sim::TICK, |_| {});
            assert!(top(&sim, 0).is_none());
            assert!(matches!(patrol(&sim).get(if left { 0 } else { 1 }), Some(Patrol::Room { room: 0, started: true })), "{:?}", patrol(&sim));
        }
    }

    #[test]
    fn from_cover_it_peeks_out_to_the_first_side_the_sweep_finds_clear() {
        // A point at (-250, 0) covering the north: its peek spots are 150 west and east of it
        let point = crate::sht::CoverPoint { at: [-250.0, 0.0, 0.0], d1: [-1.0, 1.0], d2: [1.0, 1.0], crouch: false };
        let wall = |x: f32| crate::sht::Wall { flags: 0, bottom: 0.0, top: 300.0, from: [x, -100.0], to: [x, 100.0], normal: [1.0, 0.0] };
        let spots = original_ai::peek_spots(&point);
        let peek = |walls: Vec<crate::sht::Wall>| {
            let mut sim = reactors("Defend", &[[-250.0, 0.0, 0.0]], true);
            sim.sht = Some(box_sht(&WEST, &EAST, vec![point], walls));
            let now = sim.time;
            let m = sim.npcs[0].mind.as_mut().unwrap();
            m.cover_point = Some((0, 0, 0));
            m.heard_steps = vec![HeardStep::EngageFromCover { at: [-250.0, 0.0, 2000.0], peek: original_ai::Peek::Start, since: now }];
            react_for(&mut sim, crate::sim::TICK, crate::sim::TICK, |_| {});
            steps(&sim, 0).last().copied()
        };
        let out = |h: Option<HeardStep>| match h {
            Some(HeardStep::EngageFromCover { peek: original_ai::Peek::Out(s), .. }) => Some(s),
            _ => None,
        };
        assert_eq!(out(peek(Vec::new())), Some(spots[0]));
        // A wall on the first side: the other
        let blocked = if spots[0][0] < -250.0 { -325.0 } else { -175.0 };
        let other = if blocked == -325.0 { -175.0 } else { -325.0 };
        assert_eq!(out(peek(vec![wall(blocked)])), Some(spots[1]));
        // Walls both sides: it goes after the threat in the open
        assert!(matches!(peek(vec![wall(blocked), wall(other)]), Some(HeardStep::EngageEnemy { .. })));
    }

    // Every PatrolZones line of the shipped missions finds rooms with path points in each zone it
    // patrols that the mission gives rooms, in the level's own file. Eight lines patrol a zone their
    // mission gives no rooms: zone 1 of CL07's assault (its mission has no zones) and zone 3 of
    // UO04's (its mission has zones 1 and 2); such a patrol finds no room and stands.
    #[test]
    fn every_shipped_patrol_zones_line_finds_path_points_in_its_rooms() {
        let Ok(dir) = std::fs::read_dir("data/mission") else { return };
        let mut files: Vec<std::path::PathBuf> = dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("mdf"))).collect();
        files.sort();
        let mut levels: std::collections::HashMap<std::path::PathBuf, Option<crate::sht::Sht>> = std::collections::HashMap::new();
        let (mut lines, mut zones, mut no_zones, mut bare, mut undefined) = (0, 0, 0, Vec::new(), Vec::new());
        for path in &files {
            let (Ok(teams), Some(map)) = (crate::mission::read(path), crate::mission::map_of(path)) else { continue };
            let zone_rooms = crate::mission::setting(path).zones;
            let sht = levels.entry(map.clone()).or_insert_with(|| {
                let level = crate::map::read(&map).ok()?;
                crate::sht::read_with_planes(&map, &level).ok()
            });
            let Some(sht) = sht.as_ref() else { continue };
            for team in teams.iter().filter(|t| t.terrorists) {
                for plan in std::iter::once(&team.plan).chain(team.reactions.iter().map(|r| &r.plan)) {
                    let mut added: Vec<u32> = Vec::new();
                    for step in &plan.route {
                        match step {
                            Step::AddZone(z) => added.push(*z),
                            Step::ClearZones => added.clear(),
                            Step::PatrolZones => {
                                lines += 1;
                                no_zones += added.is_empty() as usize;
                                for z in &added {
                                    zones += 1;
                                    let Some(rooms) = zone_rooms.get(z).cloned() else {
                                        undefined.push(format!("{}: zone {z}", path.display()));
                                        continue;
                                    };
                                    let points = rooms.iter().filter_map(|&n| sht.rooms.iter().find(|r| r.number() == Some(n)))
                                        .flat_map(|r| &r.areas).map(|a| a.nodes.len()).sum::<usize>();
                                    if points == 0 {
                                        bare.push(format!("{}: zone {z}, rooms {rooms:?}", path.display()));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        eprintln!("{lines} PatrolZones lines, {zones} zones patrolled, {no_zones} with no zones; zones with no rooms: {undefined:#?}; with no path points: {bare:#?}");
        if lines == 0 {
            return;
        }
        assert!(bare.is_empty(), "{bare:#?}");
        assert_eq!(undefined.len(), 8, "{undefined:#?}");
        assert!(undefined.iter().all(|u| (u.contains("CL07_ASL") && u.ends_with("zone 1")) || (u.contains("UO04_ASL") && u.ends_with("zone 3"))), "{undefined:#?}");
    }

    /// The barks character `k` shouted in these events that hold `part` (`_inv`, `_gren`)
    fn barks_of(ev: Vec<crate::sim::Event>, k: usize, part: &str) -> Vec<String> {
        ev.into_iter().filter_map(|e| match e {
            crate::sim::Event::Sound { name, by: Some(crate::sim::SoundBy::Npc(n)), .. } if n == k && name.contains(part) => Some(name),
            _ => None,
        }).collect()
    }

    fn tick_for(sim: &mut crate::sim::Sim, seconds: f32) -> Vec<crate::sim::Event> {
        let still = crate::sim::Input::default();
        (0..(seconds / crate::sim::TICK).round() as usize).flat_map(|_| sim.tick(&[still], crate::sim::TICK)).collect()
    }

    /// A man running to and fro behind a terrorist who has no eyes for it, for a minute (the Stealth roll lets many
    /// steps go by): whether the terrorist
    /// was made any more aware, by either way of hearing
    fn steps_alert(heard: bool, original_hearing: bool, fear: bool, ai_played: bool) -> bool {
        let mut sim = standoff([0.0, 0.0, -100.0], 180.0);
        (sim.footsteps_heard, sim.original_hearing, sim.fear_and_stealth) = (heard, original_hearing, fear);
        sim.god = true;
        sim.players[0].ai_played = ai_played;
        // He has no eyes for this: what makes him aware is what he hears
        sim.npcs[0].mind.as_mut().unwrap().sight = 1.0;
        (0..120).any(|half| {
            // Running forward, and back the other way: only a forward run is loud enough to be heard
            let input = crate::sim::Input { run: true, forward: true, yaw: if half % 2 == 0 { 0 } else { 0x8000 }, ..Default::default() };
            (0..(0.5 / crate::sim::TICK) as usize).any(|_| {
                sim.tick(&[input], crate::sim::TICK);
                sim.npcs[0].mind.as_ref().unwrap().alertness != Alertness::Bored
            })
        })
    }

    // Without `footsteps_heard` no terrorist hears a step, the player's or an AI man's, by either way of
    // hearing, with the Stealth roll or without it
    #[test]
    fn terrorists_hear_a_mans_footsteps_only_with_the_setting() {
        for original_hearing in [false, true] {
            for fear in [false, true] {
                for ai_played in [false, true] {
                    let what = format!("original hearing {original_hearing}, Stealth roll {fear}, AI man {ai_played}");
                    assert!(steps_alert(true, original_hearing, fear, ai_played), "heard: {what}");
                    assert!(!steps_alert(false, original_hearing, fear, ai_played), "not heard: {what}");
                }
            }
        }
    }

    // The Stealth roll is drawn as ever without `footsteps_heard`, so nothing else in the game changes
    #[test]
    fn the_stealth_rolls_draws_are_the_same_with_the_footsteps_unheard() {
        let draws = |heard: bool| {
            let mut sim = standoff([0.0, 0.0, -100.0], 0.0);
            sim.npcs.clear();
            (sim.footsteps_heard, sim.fear_and_stealth) = (heard, true);
            let start = sim.fear_rng;
            for _ in 0..(6.0 / crate::sim::TICK) as usize {
                sim.tick(&[crate::sim::Input { run: true, forward: true, ..Default::default() }], crate::sim::TICK);
            }
            assert_ne!(sim.fear_rng, start, "a roll was drawn");
            sim.fear_rng
        };
        assert_eq!(draws(true), draws(false));
    }

    // A terrorist whose bullet puts an operative down taunts him half the time, a coin between his
    // two lines, in his own voice; with the rule off he says nothing
    #[test]
    fn a_terrorist_who_shoots_an_operative_down_taunts_him_half_the_time() {
        let taunts = |barks: bool| {
            let (mut down, mut heard) = (0, Vec::new());
            for n in 0..100 {
                let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
                sim.terrorist_barks = barks;
                sim.npcs[0].voice = crate::voice::TerroristVoice::Second;
                sim.time = n as f32 * crate::sim::TICK;
                sim.players[0].hp = 1.0;
                let from = [0.0, 160.0, 300.0];
                let to = sim.eye(0);
                let d = [to[0] - from[0], to[1] - 30.0 - from[1], to[2] - from[2]];
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                let mut ev = Vec::new();
                sim.bullet(from, d.map(|v| v / len), crate::sim::Shooter::Character(0), &mut ev);
                down += usize::from(sim.players[0].respawn_at.is_some());
                heard.extend(barks_of(ev, 0, "_ded"));
            }
            (down, heard)
        };
        let (down, heard) = taunts(true);
        assert!(down >= 90, "the shot put him down {down} times in 100");
        assert!((25..=75).contains(&heard.len()), "{} taunts for {down} downs", heard.len());
        for line in ["t2/t2_ded1.wav", "t2/t2_ded2.wav"] {
            assert!(heard.iter().any(|h| h == line), "{line} never: {heard:?}");
        }
        assert!(heard.iter().all(|h| h.starts_with("t2/t2_ded")), "{heard:?}");
        let (down, heard) = taunts(false);
        assert!(down >= 90 && heard.is_empty(), "{heard:?}");
    }

    // A terrorist shouts at a grenade lying in his view the first time he sees it, once; one
    // behind him says nothing, nor does anyone with the rule off
    #[test]
    fn a_terrorist_shouts_once_at_a_grenade_he_sees() {
        let shouts = |barks: bool, behind: bool| {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            sim.terrorist_barks = barks;
            sim.god = true;
            let at = if behind { [0.0, 0.0, 500.0] } else { [0.0, 0.0, -100.0] };
            let by = sim.occupant(0);
            sim.thrown.push(crate::sim::Thrown { grenade: crate::grenade::Grenade { pos: at, vel: [0.0; 3], fuse: 5.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: None, room: None, flying: Default::default() });
            barks_of(tick_for(&mut sim, 1.0), 0, "_gren")
        };
        let heard = shouts(true, false);
        assert_eq!(heard.len(), 1, "{heard:?}");
        assert!(heard[0] == "English/re_gren1.wav" || heard[0] == "English/re_gren2.wav", "{heard:?}");
        assert!(shouts(true, true).is_empty());
        assert!(shouts(false, false).is_empty());
    }

    // A grenade is noticed only in the view's cone, however near, and no further than 1000 from the
    // eye whatever the sight
    #[test]
    fn a_grenade_is_noticed_in_the_cone_and_within_its_reach() {
        let (half, range) = view_of(Alertness::Alert, 4000.0);
        let reach = range.min(original_ai::GRENADE_NOTICE_REACH);
        let eye = [0.0, 160.0, 0.0];
        assert!(in_view(half, reach, eye, 0.0, [0.0, 10.0, 900.0]));
        assert!(!in_view(half, reach, eye, 0.0, [0.0, 10.0, 1100.0]), "past the reach");
        assert!(!in_view(half, reach, eye, 0.0, [0.0, 10.0, -100.0]), "close behind");
        assert!(!in_view(half, reach, eye, 0.0, [400.0, 10.0, 100.0]), "off to the side");
    }

    // A terrorist whose own ears make him suspicious says "what was that", one of five lines; the
    // teammate he passes it on to says nothing, and a second sound while he is still suspicious
    // gives no second line
    #[test]
    fn a_terrorist_made_suspicious_by_what_he_hears_says_what_was_that() {
        let lines = |barks: bool| {
            let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
            sim.terrorist_barks = barks;
            sim.god = true;
            let mut mate = sim.npcs[0].clone();
            mate.pos = [400.0, 0.0, 300.0];
            sim.npcs.push(mate);
            sim.noises.push(([0.0, 50.0, 200.0], 200.0, Noise::Footstep));
            let first = tick_for(&mut sim, 0.2);
            let alert = [0, 1].map(|k| sim.npcs[k].mind.as_ref().unwrap().alertness);
            sim.noises.push(([0.0, 50.0, 200.0], 200.0, Noise::Footstep));
            let second = tick_for(&mut sim, 0.2);
            (barks_of(first.clone(), 0, "_inv"), barks_of(first, 1, "_inv"), alert, barks_of(second, 0, "_inv"))
        };
        let (his, mates, alert, again) = lines(true);
        assert_eq!(alert, [Alertness::Ready; 2], "both ready, the mate by word");
        assert_eq!(his.len(), 1, "{his:?}");
        assert!(his[0].starts_with("English/re_inv"), "{his:?}");
        assert!(mates.is_empty() && again.is_empty(), "{mates:?} {again:?}");
        assert!(lines(false).0.is_empty());
    }

    // A defender's own perception making him alert calls the mission's one alarm; a second
    // defender alerted the same tick calls nothing, nor does an investigator
    #[test]
    fn the_first_defender_made_alert_calls_the_missions_one_alarm() {
        let alarms = |modes: [u8; 2]| {
            let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
            sim.terrorist_barks = true;
            sim.god = true;
            let mut other = sim.npcs[0].clone();
            other.pos = [400.0, 0.0, 300.0];
            other.mind = other.mind.map(|m| m.with_orders(1, Rc::new(Orders::default())));
            sim.npcs.push(other);
            for (k, mode) in modes.into_iter().enumerate() {
                sim.npcs[k].mind.as_mut().unwrap().roe.0 = mode;
            }
            sim.noises.push(([200.0, 50.0, 300.0], 10000.0, Noise::Sound));
            let ev = tick_for(&mut sim, 0.2);
            let alert = [0, 1].map(|k| sim.npcs[k].mind.as_ref().unwrap().alertness);
            let mut heard = barks_of(ev.clone(), 0, "_alrt");
            heard.extend(barks_of(ev.clone(), 1, "_alrt"));
            (alert, heard, barks_of(ev.clone(), 0, "_inv").len() + barks_of(ev, 1, "_inv").len(), sim.alert_called)
        };
        let (alert, heard, inv, called) = alarms([5, 5]);
        assert_eq!(alert, [Alertness::Alert; 2]);
        assert_eq!(heard.len(), 1, "{heard:?}");
        assert!(called && inv == 0);
        let (alert, heard, _, called) = alarms([4, 4]);
        assert_eq!(alert, [Alertness::Alert; 2]);
        assert!(heard.is_empty() && !called, "{heard:?}");
    }

    // ---- A hunt's drawn rules of engagement ----

    /// The plan of the first of a hunt's random teams (`mission::hunt`, a roster of 40 lines and a
    /// fixed seed) whose drawn rules are `roe`
    fn hunt_plan(roe: Roe) -> Plan {
        let line = "\"Random1Team\" \"a.ter\" \"a.kit\"\n";
        let roster = crate::mission::parse(&format!("BeginTeams\n{}EndTeams\n", line.repeat(40))).unwrap();
        let mut rng = 7u64;
        let teams = crate::mission::hunt(&roster, 40, &mut rng);
        teams.into_iter().find(|t| t.plan.roe == roe).expect("drawn").plan
    }

    /// cl01 with no one in it but a hunt terrorist of the drawn rules `roe` at `from`, a team of its own
    /// with no zones, with `original_hearing`, `heard_reaction` and `team_zones` on; none when the level is not in the data
    fn cl01_hunter(roe: Roe, from: V3) -> Option<crate::sim::Sim> {
        let map = crate::mission::named("cl01_tht", crate::mission::Difficulty::Medium).and_then(|f| crate::mission::map_of(&f))?;
        let setup = crate::net::proto::Setup { map: map.display().to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).ok()?;
        // Its walking graph, for the ways and the cover points
        sim.load_ladder_walls();
        (sim.original_hearing, sim.heard_reaction, sim.team_zones) = (true, true, true);
        for p in sim.players.iter_mut() {
            p.active = false;
        }
        let orders = Rc::new(Orders { plan: hunt_plan(roe), ..Orders::default() });
        sim.npcs.push(crate::sim::characters::Npc { pos: from, floor: from[1], stance: Some(Stance::Stand),
            mind: Some(mind(Alertness::Ready).with_orders(0, orders)), ..Default::default() });
        Some(sim)
    }

    /// An operative's shot heard at `shot_at` on cl01 by its one hunt terrorist, then 12 s of the
    /// game's ticks: the terrorist's nearest to the shot, and whether it ever went to see
    fn cl01_hunt_run(roe: Roe, from: V3, shot_at: V3) -> Option<(f32, bool)> {
        let mut sim = cl01_hunter(roe, from)?;
        shot(&mut sim, shot_at);
        let mut nearest = super::super::dist3(from, shot_at);
        let mut went = false;
        for _ in 0..(12.0 / crate::sim::TICK) as usize {
            sim.tick(&[], crate::sim::TICK);
            nearest = nearest.min(super::super::dist3(at(&sim), shot_at));
            went |= matches!(top(&sim, 0), Some("investigate" | "wait"));
        }
        Some((nearest, went))
    }

    /// Pairs of cl01's walking-graph points on one floor about 1000 apart, where an Investigate hunt
    /// terrorist at the first walks toward a shot at the second (its way there found): its start, the
    /// shot, and how near it came
    fn cl01_hunt_pairs() -> Vec<(V3, V3, f32)> {
        let Some(sim) = cl01_hunter(Roe::Investigate, [0.0; 3]) else { return Vec::new() };
        let nodes: Vec<V3> = sim.sht.as_ref().map(|s| s.rooms.iter().flat_map(|r| r.areas.iter().flat_map(|a| a.nodes.iter().map(|n| n.pos))).collect()).unwrap_or_default();
        let mut found = Vec::new();
        for (tried, &a) in nodes.iter().step_by(7).enumerate() {
            if found.len() >= 2 || tried >= 40 {
                break;
            }
            let Some(&b) = nodes.iter().find(|b| (b[1] - a[1]).abs() < 20.0 && (900.0..1100.0).contains(&super::super::dist3(a, **b))) else { continue };
            let shot_at = [b[0], b[1] + 50.0, b[2]];
            if let Some((nearest, _)) = cl01_hunt_run(Roe::Investigate, a, shot_at) {
                if nearest < super::super::dist3(a, shot_at) - 500.0 {
                    found.push((a, shot_at, nearest));
                }
            }
        }
        found
    }

    // On cl01, a shot about 1000 away: an Investigate hunt terrorist runs to see; a Defend one never
    // goes to the sound, and comes no nearer than 250 to it (a cover point beside it at the most)
    #[test]
    fn a_defend_hunt_terrorist_never_walks_to_a_shot_it_hears_and_an_investigate_one_does() {
        if crate::mission::named("cl01_tht", crate::mission::Difficulty::Medium).is_none() {
            return;
        }
        let pairs = cl01_hunt_pairs();
        assert!(!pairs.is_empty(), "no pair where an investigator walks to the shot");
        for (from, shot_at, came) in pairs {
            let start = super::super::dist3(from, shot_at);
            let (nearest, went) = cl01_hunt_run(Roe::Defend, from, shot_at).unwrap();
            assert!(!went, "the defender went to see the shot at {shot_at:?} from {from:?}");
            assert!(nearest >= 250.0, "the defender came within {nearest} of the shot from {start}");
            assert!(nearest > came + 250.0, "the defender came as near as the investigator: {nearest} against {came}");
        }
    }

    // A Defend hunt terrorist turned alert calls the mission's one alarm; an Investigate one never
    #[test]
    fn a_defend_hunt_terrorist_made_alert_calls_the_missions_one_alarm() {
        let alarms = |roe: Roe| {
            let mut sim = standoff([0.0, 0.0, 300.0], 0.0);
            let orders = Rc::new(Orders { plan: hunt_plan(roe), ..Orders::default() });
            let mut other = sim.npcs[0].clone();
            other.pos = [400.0, 0.0, 300.0];
            sim.npcs.push(other);
            for (k, n) in sim.npcs.iter_mut().enumerate() {
                n.mind = n.mind.take().map(|m| m.with_orders(k, orders.clone()));
            }
            sim.terrorist_barks = true;
            sim.god = true;
            sim.noises.push(([200.0, 50.0, 300.0], 10000.0, Noise::Sound));
            let mut ev = tick_for(&mut sim, 0.2);
            // Another sound later in the mission: no second alarm
            sim.noises.push(([-200.0, 50.0, 300.0], 10000.0, Noise::Sound));
            ev.extend(tick_for(&mut sim, 2.0));
            let alert = [0, 1].map(|k| sim.npcs[k].mind.as_ref().unwrap().alertness);
            let mut heard = barks_of(ev.clone(), 0, "_alrt");
            heard.extend(barks_of(ev, 1, "_alrt"));
            (alert, heard, sim.alert_called)
        };
        let (alert, heard, called) = alarms(Roe::Defend);
        assert_eq!(alert, [Alertness::Alert; 2]);
        assert_eq!(heard.len(), 1, "{heard:?}");
        assert!(called);
        let (alert, heard, called) = alarms(Roe::Investigate);
        assert_eq!(alert, [Alertness::Alert; 2]);
        assert!(heard.is_empty() && !called, "{heard:?}");
    }

    // ---- A lost aim target (`lost_target`) ----

    /// Where the player is seen from the guards, and where he is out of their sight (behind them)
    const SEEN: V3 = [0.0, 0.0, -350.0];
    const HIDDEN: V3 = [400.0, 0.0, 490.0];

    /// Guards of the ROE mode `word` at `places`, one team, facing a player standing at `SEEN`, alert,
    /// with the original's brain and the lost-target rule `rule`
    pub(super) fn lost_game(word: &str, places: &[V3], rule: bool) -> crate::sim::Sim {
        let mut sim = reactors(word, places, true);
        sim.players[0].active = true;
        sim.god = true;
        sim.original_brain = true;
        sim.lost_target = rule;
        for n in &mut sim.npcs {
            n.yaw = 180.0;
            let m = n.mind.as_mut().unwrap();
            (m.alertness, m.awareness) = (Alertness::Alert, 2);
        }
        sim
    }

    /// Ticks `seconds` with the player standing at `to`, calling `each` after every tick
    pub(super) fn stand_at(sim: &mut crate::sim::Sim, to: V3, seconds: f32, mut each: impl FnMut(&crate::sim::Sim)) {
        let still = crate::sim::Input::default();
        for _ in 0..(seconds / crate::sim::TICK).round() as usize {
            sim.players[0].player.pos = to;
            sim.tick(&[still], crate::sim::TICK);
            each(sim);
        }
    }

    /// Puts the guards' zone 1 over the room of `SEEN`
    fn zone_over_seen(sim: &mut crate::sim::Sim) {
        let room = sim.visibility.player_rooms(&sim.level, SEEN, None);
        for n in &mut sim.npcs {
            let m = n.mind.as_mut().unwrap();
            let mut orders = (*m.orders).clone();
            orders.zones.insert(1, room.clone());
            m.orders = Rc::new(orders);
            m.zones = vec![1];
        }
    }

    // Which enemy he fights: the one of last tick while he sees him in full; else the first slot's man no teammate
    // fights, else the last slot's. Distance is not asked
    #[test]
    fn the_enemy_he_fights_is_the_last_one_else_the_first_slot_no_teammate_fights() {
        let seen = [0, 1, 2];
        assert_eq!(fought_target(&seen, &[2, 1, 0], Some(1), &[1]), Some(1), "the one he fought, claimed or not");
        assert_eq!(fought_target(&seen, &[2, 1, 0], None, &[]), Some(2), "the first slot");
        assert_eq!(fought_target(&seen, &[2, 1, 0], None, &[2]), Some(1), "the first no teammate fights");
        assert_eq!(fought_target(&seen, &[2, 1, 0], None, &[0, 1, 2]), Some(0), "all taken: the last slot");
        assert_eq!(fought_target(&[0], &[2, 1, 0], Some(2), &[]), Some(0), "the last one out of sight, and slots of men unseen are passed");
        assert_eq!(fought_target(&[], &[2, 1, 0], Some(2), &[]), None);
    }

    // Which one the gun is on: the held one while listed and inside the aim cone, else the nearest seen in full in the cone
    #[test]
    fn the_gun_stays_on_its_man_in_the_cone_else_takes_the_nearest_there() {
        let eye = [0.0; 3];
        let far = (0, [0.0, 0.0, 500.0], 500.0);
        let near = (1, [10.0, 0.0, 200.0], 200.0);
        let behind = (2, [0.0, 0.0, -100.0], 100.0);
        let full = [far, near, behind];
        let listed = [(0, far.1), (1, near.1), (2, behind.1), (3, [5.0, 0.0, 300.0])];
        assert_eq!(gun_target(&full, &listed, None, eye, 0.0), Some(1));
        assert_eq!(gun_target(&full, &listed, Some(0), eye, 0.0), Some(0));
        assert_eq!(gun_target(&full, &listed, Some(3), eye, 0.0), Some(3), "a glimpsed man is kept");
        assert_eq!(gun_target(&full, &listed, Some(2), eye, 0.0), Some(1), "out of the cone");
        assert_eq!(gun_target(&[behind], &listed, None, eye, 0.0), None, "no one in the cone");
    }

    /// Two guards of one team facing two players in sight, the nearer straight ahead of both
    fn two_on_two(share: bool) -> crate::sim::Sim {
        let mut sim = lost_game("Investigate", &[[-40.0, 0.0, 300.0], [40.0, 0.0, 300.0]], true);
        sim.shared_targets = share;
        let slot = sim.add_player([120.0, 0.0, -420.0]).unwrap();
        sim.players[slot].active = true;
        sim
    }

    // Men new to him in one tick take his slots in the order of the original's sighting list: the operatives, the last
    // made first, then the hostages who count as enemies
    #[test]
    fn enemies_first_seen_together_take_the_slots_operatives_first_the_last_made_first() {
        let mut sim = two_on_two(true);
        stand_at(&mut sim, SEEN, crate::sim::TICK, |_| {});
        let known = &sim.npcs[0].mind.as_ref().unwrap().known;
        assert_eq!(known.iter().map(|k| (k.slot, k.who)).collect::<Vec<_>>(), [(0, Some(1)), (1, Some(0))]);
        let Some(mut sim) = prisoner(vec![Step::EngageHostages(true), Step::Guard(10000.0)], true) else { return };
        (sim.original_hearing, sim.heard_reaction, sim.lost_target, sim.shared_targets) = (true, true, true, true);
        sim.players[0].player.pos = [0.0, 0.0, -350.0];
        sim.god = true;
        // The operative is seen at once, so the step that turns the flag on would never run
        sim.npcs[0].mind.as_ref().unwrap().orders.engage_hostages.set(true);
        for _ in 0..(0.5 / crate::sim::TICK) as usize {
            sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        }
        let known = &sim.npcs[0].mind.as_ref().unwrap().known;
        assert_eq!(known.iter().map(|k| k.who).collect::<Vec<_>>(), [Some(0), Some(HOSTAGE_WHO + 1)]);
    }

    /// The shots at the player in `seconds` with him standing at `to`
    fn shots_at(sim: &mut crate::sim::Sim, to: V3, seconds: f32) -> usize {
        (0..(seconds / crate::sim::TICK) as usize).map(|_| {
            sim.players[0].player.pos = to;
            sim.tick(&[crate::sim::Input::default()], crate::sim::TICK).iter()
                .filter(|e| matches!(e, crate::sim::Event::Log(l) if l.contains("fires at player 0"))).count()
        }).sum()
    }

    // The gun picks a man up only when he is seen in full, but stays on one who becomes a glimpse and goes on firing at
    // him; he is still the one fought
    #[test]
    fn the_gun_goes_on_firing_at_a_man_now_only_glimpsed_and_never_starts_on_one() {
        // It sees 400 in full and glimpses out to 700: 300 off, then 600
        let guard = || {
            let mut sim = lost_game("Investigate", &[[0.0, 0.0, 300.0]], true);
            sim.shared_targets = true;
            sim.npcs[0].mind.as_mut().unwrap().sight = 400.0;
            sim
        };
        let mut sim = guard();
        assert!(shots_at(&mut sim, [0.0, 0.0, 0.0], 1.0) > 0);
        assert!(shots_at(&mut sim, [0.0, 0.0, -300.0], 4.0) > 0, "it stopped firing at the glimpsed man");
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert_eq!((m.gun_on, m.target), (Some(0), Some(0)));
        let mut sim = guard();
        assert_eq!(shots_at(&mut sim, [0.0, 0.0, -300.0], 4.0), 0);
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert_eq!((m.gun_on, m.target), (None, None));
    }

    // The record only: a man it fires on beyond its full sight, with a clear line inside the glimpse, is `glimpsed`,
    // not one `out of view` that it remembers
    #[test]
    fn a_man_fired_on_beyond_full_sight_with_a_clear_line_is_recorded_as_glimpsed() {
        let mut sim = lost_game("Investigate", &[[0.0, 0.0, 300.0]], true);
        sim.shared_targets = true;
        sim.npcs[0].mind.as_mut().unwrap().sight = 400.0;
        assert!(shots_at(&mut sim, [0.0, 0.0, 0.0], 1.0) > 0);
        sim.fight_log = Some(crate::sim::fightlog::FightLog::new());
        assert!(shots_at(&mut sim, [0.0, 0.0, -300.0], 2.0) > 0);
        assert!(sim.npcs[0].mind.as_ref().unwrap().awareness >= 2, "it is alert: the case the record had wrong");
        let log = sim.fight_log.take().unwrap();
        let shots: Vec<_> = log.events.iter().filter_map(|e| match e {
            crate::sim::fightlog::FightEvent::Shot { line, .. } => line.as_deref(),
            _ => None,
        }).collect();
        assert!(!shots.is_empty() && shots.iter().all(|l| l.knows == Some("glimpsed")), "{:?}", shots.iter().map(|l| (l.sight, l.knows)).collect::<Vec<_>>());
    }

    // A team that sees two men shares them out; before the rule both turn on the nearest
    #[test]
    fn two_guards_that_see_two_men_share_them_out() {
        let fought = |sim: &crate::sim::Sim| [0, 1].map(|k| sim.npcs[k].mind.as_ref().unwrap().target);
        let mut sim = two_on_two(true);
        stand_at(&mut sim, SEEN, 0.5, |_| {});
        let [a, b] = fought(&sim);
        assert!(a.is_some() && b.is_some() && a != b, "{a:?} {b:?}");
        // The gun of each is on the nearest inside his cone, whomever he fights
        assert!([0, 1].iter().all(|&k| sim.npcs[k].mind.as_ref().unwrap().gun_on == Some(0)), "both guns on the nearer");
        let mut sim = two_on_two(false);
        stand_at(&mut sim, SEEN, 0.5, |_| {});
        assert_eq!(fought(&sim), [Some(0), Some(0)]);
    }

    #[test]
    fn a_terrorist_that_loses_sight_drops_its_target_and_its_aim_at_once_and_stays_alert() {
        let mut sim = lost_game("Investigate", &[[0.0, 0.0, 300.0]], true);
        stand_at(&mut sim, SEEN, 0.5, |_| {});
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert_eq!(m.target, Some(0));
        assert!(m.aim_dir.is_some());
        // The tick it no longer sights him, its target and its aim are gone
        stand_at(&mut sim, HIDDEN, crate::sim::TICK, |_| {});
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert_eq!((m.target, m.aim_dir), (None, None));
        assert!((m.on_target_since - sim.time).abs() < 1e-3, "its reaction pause starts afresh");
        assert_eq!(m.alertness, Alertness::Alert);
        // It keeps remembering where it saw him
        assert!(m.known.iter().any(|k| k.ty == SlotType::Seen));
        // Without the rule it holds the target five seconds
        let mut sim = lost_game("Investigate", &[[0.0, 0.0, 300.0]], false);
        stand_at(&mut sim, SEEN, 0.5, |_| {});
        stand_at(&mut sim, HIDDEN, 3.0, |_| {});
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target, Some(0));
        stand_at(&mut sim, HIDDEN, 3.0, |_| {});
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target, None);
    }

    #[test]
    fn a_target_only_glimpsed_is_kept_and_one_beyond_the_glimpse_is_dropped() {
        // It sees 400 in full and glimpses out to 700
        let mut sim = lost_game("Investigate", &[[0.0, 0.0, 300.0]], true);
        sim.npcs[0].mind.as_mut().unwrap().sight = 400.0;
        stand_at(&mut sim, [0.0, 0.0, 0.0], 0.5, |_| {});
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target, Some(0));
        let mut dropped = false;
        stand_at(&mut sim, [0.0, 0.0, -300.0], 1.0, |s| dropped |= s.npcs[0].mind.as_ref().unwrap().target.is_none());
        assert!(!dropped, "a glimpse keeps the target");
        stand_at(&mut sim, [0.0, 0.0, -450.0], crate::sim::TICK, |_| {});
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target, None);
    }

    #[test]
    fn a_terrorist_that_sees_its_target_again_waits_a_fresh_reaction_pause() {
        let mut sim = lost_game("Investigate", &[[0.0, 0.0, 300.0]], true);
        stand_at(&mut sim, SEEN, 0.3, |_| {});
        let first = sim.npcs[0].mind.as_ref().unwrap().on_target_since;
        stand_at(&mut sim, HIDDEN, 1.5, |_| {});
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target, None);
        stand_at(&mut sim, SEEN, crate::sim::TICK, |_| {});
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert_eq!(m.target, Some(0));
        assert!(m.on_target_since > first + 1.5, "its pause began at {} (first {first})", m.on_target_since);
        assert!((sim.time - m.on_target_since).abs() < 1e-3);
    }

    #[test]
    fn an_investigator_that_lost_sight_in_its_zone_goes_to_the_last_seen_spot_and_the_others_keep_to_their_plan() {
        let mut sim = lost_game("Investigate", &[[0.0, 0.0, 300.0], [200.0, 0.0, 300.0]], true);
        zone_over_seen(&mut sim);
        stand_at(&mut sim, SEEN, 0.5, |_| {});
        let mut first = None;
        let mut other_busy = false;
        stand_at(&mut sim, HIDDEN, 2.0, |s| {
            if first.is_none() && !steps(s, 0).is_empty() {
                let kept = s.npcs[0].mind.as_ref().unwrap().known.iter().any(|k| k.ty == SlotType::Seen && super::super::dist3(k.at, SEEN) < 1.0);
                first = Some((top(s, 0), kept));
            }
            other_busy |= !steps(s, 1).is_empty();
        });
        // The team's first takes the slot to go and see where he was last seen (in sight from where
        // it stands, so it waits there); the other does nothing and keeps the slot
        let (step, kept) = first.expect("the first went to see");
        assert!(matches!(step, Some("wait" | "investigate")) && !kept, "{step:?} {kept}");
        assert!(!other_busy, "the other kept to its plan");
        assert!(sim.npcs[1].mind.as_ref().unwrap().known.iter().any(|k| k.ty == SlotType::Seen));
    }

    #[test]
    fn a_defender_that_lost_sight_takes_cover_near_the_spot_and_goes_there_after_its_hold() {
        // Last seen 400 from it, within the 500 that has it go there
        let near: V3 = [0.0, 0.0, -100.0];
        let mut sim = lost_game("Defend", &[[0.0, 0.0, 300.0]], true);
        stand_at(&mut sim, near, 0.5, |_| {});
        let t = original_ai::hold_time(original_ai::Pace::Normal, 0.0, 30.0, 50.0, false);
        let lost = sim.time;
        let mut log = Vec::new();
        stand_at(&mut sim, HIDDEN, 12.0, |s| log.push((s.time - lost, top(s, 0))));
        assert!(log.iter().take(3).any(|l| l.1 == Some("cover") || l.1 == Some("hold")), "{:?}", &log[..3]);
        let engaged = log.iter().find(|l| l.1 == Some("engage")).map(|l| l.0).expect("it never went to the spot");
        assert!(engaged > t && engaged < t + 1.5, "{engaged} against a hold of {t}");
        assert!(log.iter().filter(|l| l.0 > 1.0 && l.0 < t).all(|l| l.1 == Some("hold")));
    }

    #[test]
    fn what_it_saw_is_forgotten_forty_seconds_after_it_saw_it_or_when_it_dies() {
        let seen_slot = |s: &crate::sim::Sim| s.npcs[0].mind.as_ref().unwrap().known.iter().any(|k| k.ty == SlotType::Seen);
        let mut sim = lost_game("Investigate", &[[0.0, 0.0, 300.0]], true);
        stand_at(&mut sim, SEEN, 0.5, |_| {});
        stand_at(&mut sim, HIDDEN, 39.0, |_| {});
        assert!(seen_slot(&sim), "still remembered after 39 s");
        stand_at(&mut sim, HIDDEN, 1.5, |_| {});
        assert!(!seen_slot(&sim), "forgotten after 40 s");
        // Dead, it is forgotten at once
        let mut sim = lost_game("Investigate", &[[0.0, 0.0, 300.0]], true);
        stand_at(&mut sim, SEEN, 0.5, |_| {});
        stand_at(&mut sim, HIDDEN, 0.5, |_| {});
        assert!(seen_slot(&sim));
        sim.players[0].respawn_at = Some(sim.time + 100.0);
        stand_at(&mut sim, HIDDEN, 0.2, |_| {});
        assert!(!seen_slot(&sim));
    }

    // ---- The original's stun and grenade escape (`stun_reaction`) ----

    #[test]
    fn a_stun_lasts_its_source_s_time_and_a_dazed_one_is_stunned_after() {
        use original_ai::StunSource::{Blast, Flash};
        // (source, level, [(time since the hit, level then)])
        let cases: [(original_ai::StunSource, u8, Vec<(f32, u8)>); 4] = [
            (Flash, 1, vec![(2.9, 1), (3.0, 0)]),
            (Flash, 2, vec![(1.9, 2), (2.0, 1), (4.9, 1), (5.0, 0)]),
            (Blast, 1, vec![(0.19, 1), (0.2, 0)]),
            (Blast, 2, vec![(0.39, 2), (0.4, 1), (0.59, 1), (0.6, 0)]),
        ];
        for (source, level, expect) in cases {
            let mut m = mind(Alertness::Bored);
            m.stun(level, source, 10.0);
            // Ticks go by the game clock: the level at each time is what it was after the tick. The
            // dazed one's second timer starts at the tick the first ran out, so tick on the second.
            let mut t = 10.0;
            for (after, want) in expect {
                while t < 10.0 + after - 1e-4 {
                    t = (t + 0.01).min(10.0 + after);
                    m.stun_tick(t);
                }
                assert_eq!(m.stun_level, want, "{source:?} {level} at {after}");
            }
        }
        // A weaker stun leaves the stronger one as it is
        let mut m = mind(Alertness::Bored);
        m.stun(2, Flash, 0.0);
        m.stun(1, Blast, 0.1);
        assert_eq!((m.stun_level, m.stun_source), (2, Flash));
        // Its sight is four fifths of what it was
        let (_, far) = m.view();
        let (_, whole) = mind(Alertness::Bored).view();
        assert!((far / whole - 0.8).abs() < 1e-5);
    }

    #[test]
    fn a_stunned_terrorist_keeps_its_plan_and_still_fires_with_a_wider_spread() {
        let run = |stunned: bool| {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            sim.stun_reaction = true;
            sim.god = true;
            if stunned {
                sim.stun_terrorist(0, 1, original_ai::StunSource::Flash, 0.0, &mut Vec::new());
                sim.npcs[0].mind.as_mut().unwrap().stun_ends = 1000.0;
            }
            let shots = wait(&mut sim, 4.0);
            let m = sim.npcs[0].mind.as_ref().unwrap();
            (shots.len(), m.aim.to, m.stun_level, sim.npcs[0].stance)
        };
        let (plain, stunned) = (run(false), run(true));
        assert!(plain.0 > 0 && stunned.0 > 0, "it fires: {} and {} shots", plain.0, stunned.0);
        assert_eq!(stunned.2, 1);
        assert!((stunned.1 / plain.1 - original_ai::STUN_SPREAD).abs() < 1e-3, "{} against {}", stunned.1, plain.1);
        // It did not crouch to cower
        assert_ne!(stunned.3, Some(Stance::Cower));
    }

    // Ours (`Sim::effective_flashes`). A report: a terrorist flashed from close by turned and shot the
    // player dead a second later
    #[test]
    fn with_effective_flashes_a_flashed_terrorist_holds_fire_until_it_wears_off_then_fights() {
        for (level, lasts) in [(1, 3.0), (2, 5.0)] {
            for setting in [false, true] {
                let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
                (sim.stun_reaction, sim.effective_flashes, sim.god) = (true, setting, true);
                assert!(!wait(&mut sim, 3.0).is_empty(), "it fights before the flash");
                sim.stun_terrorist(0, level, original_ai::StunSource::Flash, 0.0, &mut Vec::new());
                let dazed = wait(&mut sim, lasts - 0.1);
                assert_eq!(dazed.is_empty(), setting, "level {level}, setting {setting}: {dazed:?}");
                assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target.is_none(), setting);
                assert_ne!(sim.npcs[0].stance, Some(Stance::Cower), "it keeps its feet for the stun motion");
                assert!(!wait(&mut sim, 4.0).is_empty(), "level {level}, setting {setting}: it fights on after");
            }
        }
        // A blast's stun is no flash
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        (sim.stun_reaction, sim.effective_flashes) = (true, true);
        sim.stun_terrorist(0, 2, original_ai::StunSource::Blast, 0.0, &mut Vec::new());
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().stunned_until, 0.0);
    }

    #[test]
    fn a_flash_plays_one_reaction_motion_standing_or_low_and_adds_no_fear() {
        for (stance, motion) in [(Some(Stance::Stand), "tar_u1"), (Some(Stance::Kneel), "tar_c1")] {
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            sim.stun_reaction = true;
            sim.npcs[0].stance = stance;
            let fear = sim.npcs[0].mind.as_ref().unwrap().fear.amount;
            sim.stun_terrorist(0, 1, original_ai::StunSource::Flash, 0.0, &mut Vec::new());
            assert_eq!(sim.npcs[0].gesture.map(|g| g.0), Some(motion));
            assert_eq!(sim.npcs[0].mind.as_ref().unwrap().fear.amount, fear);
            sim.stun_terrorist(0, 2, original_ai::StunSource::Flash, 0.0, &mut Vec::new());
            assert_eq!(sim.npcs[0].gesture.map(|g| g.0), Some(if motion == "tar_u1" { "tar_u2" } else { "tar_c2" }));
        }
        // A blast plays none of them
        let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
        sim.stun_reaction = true;
        sim.stun_terrorist(0, 2, original_ai::StunSource::Blast, 0.0, &mut Vec::new());
        assert_eq!(sim.npcs[0].gesture, None);
    }

    /// Two of a team in the box room, the first facing a grenade in the air and the second turned
    /// away, with one cover point to the west that covers it, and the original's brain, hearing and stun
    fn escapers(kind: Option<crate::equipment::GrenadeDef>, by_terrorist: bool) -> crate::sim::Sim {
        let mut sim = reactors("Defend", &[[0.0, 0.0, -300.0], [300.0, 0.0, -300.0]], true);
        (sim.original_brain, sim.stun_reaction) = (true, true);
        sim.npcs[0].yaw = 0.0;
        sim.npcs[1].yaw = 180.0;
        let point = crate::sht::CoverPoint { at: [-250.0, 0.0, -300.0], d1: [-1.0, 1.0], d2: [1.0, 1.0], crouch: false };
        sim.sht = Some(box_sht(&WEST, &EAST, vec![point], Vec::new()));
        let mut by = sim.occupant(0);
        if by_terrorist {
            by.slot = usize::MAX;
        }
        sim.thrown.push(crate::sim::Thrown { grenade: crate::grenade::Grenade { pos: [0.0, 100.0, 0.0], vel: [0.0; 3], fuse: 5.0, spin: 0.0, at_rest: false }, owner: 0, by, side: None, def: kind.map(Rc::new), room: None, flying: Default::default() });
        sim
    }

    #[test]
    fn a_grenade_seen_in_the_air_starts_the_teams_look_and_then_its_cover() {
        for kind in [None, Some(crate::equipment::GrenadeDef::frag()), Some(crate::equipment::GrenadeDef::flashbang())] {
            let mut sim = escapers(kind, false);
            // The first tick it is in view, before it has landed
            tick_for(&mut sim, 0.1);
            assert!(sim.thrown.iter().all(|t| !t.grenade.at_rest));
            for k in 0..2 {
                let m = sim.npcs[k].mind.as_ref().unwrap();
                assert!(m.grenade_look.is_some(), "{k} looks");
                assert_eq!(sim.npcs[k].stance, Some(Stance::Kneel), "{k} crouches");
            }
            // Only the one that saw it has it as seen
            assert!(sim.npcs[0].mind.as_ref().unwrap().last_grenade.is_some());
            assert!(sim.npcs[1].mind.as_ref().unwrap().last_grenade.is_none());
            // After the 0.3 s both go for cover, from where the grenade was seen
            tick_for(&mut sim, 0.4);
            for k in 0..2 {
                let m = sim.npcs[k].mind.as_ref().unwrap();
                assert!(m.grenade_look.is_none(), "{k}");
                assert!(m.heard_steps.iter().any(|s| matches!(s, HeardStep::Cover { escape: true, .. })) || m.escape_until > 0.0, "{k}: {:?}", m.heard_steps);
            }
            tick_for(&mut sim, 0.1);
            let m = sim.npcs[0].mind.as_ref().unwrap();
            assert_eq!(m.cover_point, Some((0, 0, 0)), "the point 250 west that covers it");
            // And it goes there
            tick_for(&mut sim, 2.0);
            assert!(sim.npcs[0].pos[0] < -200.0, "{:?}", sim.npcs[0].pos);
        }
    }

    fn now_escape(m: &Mind) -> bool {
        m.escape_until == 0.0 && !m.heard_steps.iter().any(|s| matches!(s, HeardStep::Cover { escape: true, .. }))
    }

    #[test]
    fn smoke_and_a_grenade_of_its_own_side_are_not_noticed() {
        for (kind, by_terrorist) in [(Some(crate::equipment::GrenadeDef::smoke()), false), (Some(crate::equipment::GrenadeDef::frag()), true)] {
            let mut sim = escapers(kind, by_terrorist);
            tick_for(&mut sim, 0.5);
            for k in 0..2 {
                let m = sim.npcs[k].mind.as_ref().unwrap();
                // (Its bounce is a sound it may react to, but it is no grenade it saw)
                assert!(m.grenade_look.is_none() && m.last_grenade.is_none() && now_escape(m), "{k} {by_terrorist}");
            }
        }
    }

    #[test]
    fn a_grenade_outside_its_cone_or_reach_is_not_noticed() {
        // Behind the one that sees
        let mut sim = escapers(Some(crate::equipment::GrenadeDef::frag()), false);
        sim.npcs[0].yaw = 180.0;
        sim.npcs[1].mind = None;
        tick_for(&mut sim, 0.2);
        assert!(sim.npcs[0].mind.as_ref().unwrap().grenade_look.is_none());
        // Further than a thousand
        let mut sim = escapers(Some(crate::equipment::GrenadeDef::frag()), false);
        sim.thrown[0].grenade.pos = [0.0, 100.0, 750.0];
        sim.npcs[1].mind = None;
        tick_for(&mut sim, 0.1);
        assert!(sim.npcs[0].mind.as_ref().unwrap().grenade_look.is_none());
    }

    #[test]
    fn a_stunned_terrorist_still_notices_and_runs_the_escape_and_hears_the_bang() {
        let mut sim = escapers(Some(crate::equipment::GrenadeDef::frag()), false);
        sim.stun_terrorist(0, 2, original_ai::StunSource::Flash, 0.0, &mut Vec::new());
        sim.npcs[0].mind.as_mut().unwrap().stun_ends = 1000.0;
        tick_for(&mut sim, 0.1);
        assert!(sim.npcs[0].mind.as_ref().unwrap().grenade_look.is_some(), "it notices");
        tick_for(&mut sim, 0.4);
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert!(m.heard_steps.iter().any(|s| matches!(s, HeardStep::Cover { escape: true, .. })) || m.escape_until > 0.0, "{:?}", m.heard_steps);
        // A stun clears nothing it has: a sound it heard and the way it walks stay
        let mut sim = escapers(None, false);
        sim.thrown.clear();
        sim.npcs[0].mind.as_mut().unwrap().heard = Some(([0.0, 0.0, 0.0], 1.0));
        sim.npcs[0].mind.as_mut().unwrap().path = vec![([5.0, 0.0, 5.0], None)];
        sim.stun_terrorist(0, 1, original_ai::StunSource::Flash, 0.0, &mut Vec::new());
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert!(m.heard.is_some() && !m.path.is_empty());
        // The bang goes through the heard-sound chain while it is stunned
        sim.heard.push(sound([0.0, 50.0, 0.0], hearing::Kind::Explosion.bit(), hearing::Side::World));
        sim.npcs[0].mind.as_mut().unwrap().stun_ends = 1000.0;
        sim.terrorists(crate::sim::TICK, &[], &mut Vec::new());
        assert_ne!(sim.npcs[0].mind.as_ref().unwrap().heard_kinds & hearing::Kind::Explosion.bit(), 0);
    }

    #[test]
    fn a_terrorists_pick_waits_under_the_load_rule_till_his_gun_is_put_away() {
        let Some(motion) = crate::sim::characters::load_motion("h_w1_up") else {
            eprintln!("SKIPPED: no game data");
            return;
        };
        let left = |on: bool| {
            let mut sim = escapers(None, false);
            sim.thrown.clear();
            sim.locked_doors = true;
            sim.terrorist_doors = true;
            sim.load_pace = on;
            sim.doors.push(crate::door::Door {
                name: "tdoor".into(), model: "tdoor".into(), model_index: 0,
                origin: [0.0, 0.0, 200.0],
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                motion: crate::door::Motion::Swing { angle: std::f32::consts::FRAC_PI_2 },
                seconds: 0.5, open_sound: "none".into(), close_sound: "none".into(),
                portal: Some(0), rooms: vec![], center_local: [0.0, 100.0, 0.0],
                thin_axis: 2, ray_body: crate::door::RayBody::Box, resistance: 0.0,
                attachments: Vec::new(), start_locked: true, auto: false, anim: None, loop_sound: String::new(),
                leaf: Default::default(),
            });
            sim.door_states.push(crate::door::DoorState::default());
            sim.blocked_portals.push(false);
            sim.apply_map_locks();
            sim.npcs.truncate(1);
            sim.npcs[0].pos = [0.0, 100.0, 100.0];
            sim.npcs[0].floor = 0.0;
            sim.npcs[0].electronics = 100.0;
            sim.npcs[0].stance = None;
            sim.npcs[0].mind.as_mut().unwrap().path = vec![([0.0, 0.0, 300.0], Some(0))];
            tick_for(&mut sim, 0.1);
            sim.npcs[0].mind.as_ref().unwrap().lock_pick.expect("he picks").1
        };
        let away = motion.frames as f32 / crate::motion::OLD_MOTION_FPS;
        assert!((left(true) - left(false) - away).abs() < 1e-3, "{} and {}", left(true), left(false));
    }

    // A terrorist stepping aside runs only the step aside (`Sim::human_collision`): the OpenDoor step of his
    // plan waits, and he starts no pick of its lock
    #[test]
    fn a_terrorist_stepping_aside_runs_no_step_of_his_plan() {
        let make = || {
            let mut sim = escapers(None, false);
            sim.thrown.clear();
            sim.locked_doors = true;
            sim.terrorist_doors = true;
            sim.human_collision = true;
            sim.doors.push(crate::door::Door {
                name: "tdoor".into(), model: "tdoor".into(), model_index: 0,
                origin: [0.0, 0.0, 200.0],
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                motion: crate::door::Motion::Swing { angle: std::f32::consts::FRAC_PI_2 },
                seconds: 0.5, open_sound: "none".into(), close_sound: "none".into(),
                portal: Some(0), rooms: vec![], center_local: [0.0, 100.0, 0.0],
                thin_axis: 2, ray_body: crate::door::RayBody::Box, resistance: 0.0,
                attachments: Vec::new(), start_locked: true, auto: false, anim: None, loop_sound: String::new(),
                leaf: Default::default(),
            });
            sim.door_states.push(crate::door::DoorState::default());
            sim.blocked_portals.push(false);
            sim.apply_map_locks();
            sim.npcs.truncate(1);
            sim.npcs[0].pos = [0.0, 100.0, 100.0];
            sim.npcs[0].floor = 0.0;
            sim.npcs[0].electronics = 100.0;
            sim.npcs[0].mind.as_mut().unwrap().path = vec![([0.0, 0.0, 300.0], Some(0))];
            sim
        };
        let mut sim = make();
        tick_for(&mut sim, 0.1);
        assert!(sim.npcs[0].mind.as_ref().unwrap().lock_pick.is_some(), "not stepping aside, he picks");
        let mut sim = make();
        // The man he steps aside for: one with no mind, just behind him
        sim.npcs.push(crate::sim::characters::Npc { pos: [0.0, 0.0, 30.0], floor: 0.0, ..Default::default() });
        sim.npcs[0].people.yielding = Some(crate::sim::people::Yield { for_whom: crate::sim::people::Who::Npc(1), since: sim.time });
        sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        assert!(sim.npcs[0].people.stepped, "he took his step aside");
        assert!(sim.npcs[0].mind.as_ref().unwrap().lock_pick.is_none(), "stepping aside, his plan waits");
    }

    // A terrorist stepping aside runs none of his plan: his UseRadio step waits and raises no alarm. A step aside
    // that is over (its time up) is no step: that tick his plan runs
    #[test]
    fn a_terrorist_stepping_aside_runs_none_of_his_plan_and_one_whose_step_aside_is_over_runs_it() {
        let run_for = |since_back: f32| {
            let mut sim = with_plan([0.0, 0.0, 300.0], vec![Step::UseRadio], Roe::Defend, &[]);
            sim.human_collision = true;
            // The man he steps aside for: one with no mind, just behind him
            let k = sim.npcs.len();
            sim.npcs.push(crate::sim::characters::Npc { pos: [0.0, 0.0, 227.0], floor: 0.0, ..Default::default() });
            let free = crate::sim::Input { observer: Some([0.0, 0.0, -350.0]), ..Default::default() };
            for _ in 0..(4.0 / crate::sim::TICK) as usize {
                sim.npcs[0].people.yielding = Some(crate::sim::people::Yield { for_whom: crate::sim::people::Who::Npc(k), since: sim.time - since_back });
                sim.tick(&[free], crate::sim::TICK);
            }
            sim.tally.alarm
        };
        assert!(!run_for(0.0), "stepping aside, no call");
        assert!(run_for(10.0), "a step aside already over takes no tick");
    }

    // A step aside moves the body as its walk does: the area and room it is followed in move on with it
    #[test]
    fn a_terrorists_step_aside_moves_on_the_room_he_is_followed_in() {
        let mut sim = escapers(None, false);
        sim.thrown.clear();
        sim.human_collision = true;
        sim.body_rooms = true;
        sim.area_floors = true;
        sim.npcs.truncate(1);
        sim.npcs[0].pos = [0.0, 0.0, -300.0];
        sim.npcs[0].floor = 0.0;
        sim.npcs.push(crate::sim::characters::Npc { pos: [0.0, 0.0, -373.0], floor: 0.0, ..Default::default() });
        sim.npcs[0].people.yielding = Some(crate::sim::people::Yield { for_whom: crate::sim::people::Who::Npc(1), since: sim.time });
        let free = crate::sim::Input { observer: Some([0.0, 0.0, -350.0]), ..Default::default() };
        sim.tick(&[free], crate::sim::TICK);
        let n = &sim.npcs[0];
        let p = &sim.players[0];
        assert!((n.pos[0] - 0.0).abs() > 0.1, "he stepped aside: {:?} {:?} player {} {:?} {} {:?} stance {:?}", n.pos, n.people, p.active, p.respawn_at, p.hp, p.player.pos, n.stance);
        let followed = n.walk_rooms.followed.map(|(_, p)| p);
        assert!(followed.is_some_and(|p| (p[0] - n.pos[0]).abs() < 1e-3 && (p[2] - n.pos[2]).abs() < 1e-3), "{followed:?} {:?}", n.pos);
    }

    // Every door of Castle that stands in a doorway: a terrorist whose way leads through it opens it and goes through
    #[test]
    fn a_terrorist_opens_castles_doors_on_his_way_through() {
        let Some(install) = std::env::var_os("RR_LATER_GAME").map(std::path::PathBuf::from) else {
            eprintln!("SKIPPED: no RR_LATER_GAME install");
            return;
        };
        let map = std::path::Path::new("Mods/Origmiss/Map/MP06_Castle/mp_castle.map");
        if !install.join(map).is_file() {
            eprintln!("SKIPPED: no {}", map.display());
            return;
        }
        let level: std::rc::Rc<dyn crate::level::Level> = std::rc::Rc::new(crate::rse::level::LaterLevel::open(&install, map).unwrap());
        let doors = level.doors().len();
        assert_eq!(doors, 5);
        for i in 0..doors {
            // Both ways through, by a doorway step of his route and by a plain walk into the shut leaf
            for (side, by_step) in [(1.0, true), (-1.0, true), (1.0, false), (-1.0, false)] {
                let mut npcs = escapers(None, false).npcs;
                npcs.truncate(1);
                let world = crate::collision::CollisionWorld::from_level(level.as_ref(), crate::collision::Params::default());
                let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
                let mut sim = crate::sim::Sim::new(level.clone(), world, config, None, npcs);
                (sim.double_doors, sim.door_sounds, sim.terrorist_doors, sim.animated_doors) = (true, true, true, true);
                sim.god = true;
                let (middle, normal, portal) = (sim.doors[i].center(0.0), sim.doors[i].normal(), sim.doors[i].portal);
                let at = |d: f32| {
                    let p = [middle[0] + normal[0] * d, middle[1], middle[2] + normal[2] * d];
                    [p[0], sim.world.ground_at(p[0], p[2], p[1]).expect("a floor by the door"), p[2]]
                };
                let (from, to) = (at(100.0 * side), at(-100.0 * side));
                sim.npcs[0].pos = [from[0], from[1] + 100.0, from[2]];
                sim.npcs[0].floor = from[1];
                sim.npcs[0].mind.as_mut().unwrap().path = vec![(to, portal.filter(|_| by_step).map(|p| p as u32))];
                tick_for(&mut sim, 6.0);
                let (n, d) = (&sim.npcs[0], &sim.doors[i]);
                let past = (n.pos[0] - middle[0]) * normal[0] * side + (n.pos[2] - middle[2]) * normal[2] * side;
                eprintln!("DOORS {} side {side} step {by_step}: open {} past {past:.0} from {from:?} at {:?}", d.name, sim.door_states[i].open, n.pos);
                assert!(sim.door_states[i].open > 0.0 && past < 0.0, "{} side {side} step {by_step}", d.name);
            }
        }
    }

    // Where an open leaf leaves less room than a man's width, a man still gets past it, whichever side he comes from
    #[test]
    fn a_terrorist_gets_past_an_open_leaf_that_narrows_his_doorway() {
        let (_, _, narrowed) = crate::sim::later_doors_tests::narrowed_doorways();
        let mut stranded = Vec::new();
        for d in &narrowed {
            for side in [1.0f32, -1.0] {
                let mut sim = crate::sim::later_doors_tests::sim_of(&d.level);
                let mut npcs = escapers(None, false).npcs;
                npcs.truncate(1);
                sim.npcs = npcs;
                sim.terrorist_doors = true;
                for k in 0..sim.doors.len() {
                    sim.door_states[k] = crate::door::DoorState { open: 1.0, opening: true, ..sim.door_states[k] };
                    sim.world.set_door_open(k, 1.0);
                }
                let tangent = [d.normal[2], 0.0, -d.normal[0]];
                let at = |out: f32| {
                    let p = [0, 1, 2].map(|k| d.middle[k] + tangent[k] * d.across + d.normal[k] * out);
                    [p[0], sim.world.ground_at(p[0], p[2], p[1]).expect("a floor by the door"), p[2]]
                };
                let (from, to) = (at(100.0 * side), at(-100.0 * side));
                sim.npcs[0].pos = from;
                sim.npcs[0].floor = from[1];
                // (The way crosses where the leaf stands open, not the doorway it shuts)
                sim.npcs[0].mind.as_mut().unwrap().path = vec![(to, None)];
                tick_for(&mut sim, 15.0);
                let past = (0..3).map(|k| (sim.npcs[0].pos[k] - d.middle[k]) * d.normal[k]).sum::<f32>() * side;
                eprintln!("DOORS terrorist {} side {side}: past {:.0} at {:.0?} door {:?}", d.name, -past, sim.npcs[0].pos, sim.door_states[d.door].open);
                if past > -50.0 {
                    stranded.push((d.name.clone(), side));
                }
            }
        }
        assert!(stranded.is_empty(), "{stranded:?}");
    }

    /// Terrorists on the made-up gap of `later_doors::gap`, each with the one place he walks to, the leaf standing open
    fn at_the_gap(walks: &[([f32; 3], [f32; 3])]) -> crate::sim::Sim {
        let mut sim = crate::sim::later_doors_tests::gap();
        let mut npcs = escapers(None, false).npcs;
        npcs.truncate(walks.len());
        sim.npcs = npcs;
        sim.terrorist_doors = true;
        sim.door_states[0] = crate::door::DoorState { open: 1.0, opening: true, ..sim.door_states[0] };
        sim.world.set_door_open(0, 1.0);
        for (n, &(from, to)) in sim.npcs.iter_mut().zip(walks) {
            n.pos = from;
            n.floor = from[1];
            n.mind.as_mut().unwrap().path = vec![(to, None)];
        }
        sim
    }

    /// Ticks for `seconds`, and how often the leaf was sent the other way
    fn presses(sim: &mut crate::sim::Sim, seconds: f32) -> u32 {
        let (mut turns, mut was) = (0, sim.door_states[0].opening);
        for _ in 0..(seconds / crate::sim::TICK) as usize {
            tick_for(sim, crate::sim::TICK);
            turns += u32::from(sim.door_states[0].opening != was);
            was = sim.door_states[0].opening;
        }
        turns
    }

    // One needs the leaf shut, the other, at right angles to him, needs it open
    #[test]
    fn two_men_who_want_one_leaf_both_ways_do_not_turn_it_for_ever() {
        let mut sim = at_the_gap(&[([50.0, 0.0, 250.0], [50.0, 0.0, -300.0]), ([-200.0, 0.0, 60.0], [300.0, 0.0, 60.0])]);
        let turns = presses(&mut sim, 30.0);
        assert!(turns <= 4, "turned {turns} times");
        assert!(sim.npcs.iter().all(|n| n.mind.as_ref().unwrap().path.is_empty()), "{:?} {:?}", sim.npcs[0].pos, sim.npcs[1].pos);
        assert_eq!(presses(&mut sim, 30.0), 0, "and it is left alone after");
    }

    #[test]
    fn a_man_gives_up_a_leaf_the_player_holds_by_standing_in_its_way() {
        let mut sim = at_the_gap(&[([50.0, 0.0, -250.0], [50.0, 0.0, 300.0])]);
        sim.add_player([50.0, 0.0, 50.0]);
        let turns = presses(&mut sim, 30.0);
        assert!(turns <= 3, "turned {turns} times");
        assert!(sim.npcs[0].mind.as_ref().unwrap().path.is_empty(), "he stands at {:?}", sim.npcs[0].pos);
    }

    #[test]
    fn terrorist_picks_locked_door_on_open_door_step_but_not_on_plain_walk() {
        let make = |doorway: Option<u32>, electronics: f32| {
            let mut sim = escapers(None, false);
            sim.thrown.clear();
            sim.locked_doors = true;
            sim.door_sounds = true;
            sim.terrorist_doors = true;
            sim.doors.push(crate::door::Door {
                name: "tdoor".into(), model: "tdoor".into(), model_index: 0,
                origin: [0.0, 0.0, 200.0],
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                motion: crate::door::Motion::Swing { angle: std::f32::consts::FRAC_PI_2 },
                seconds: 0.5, open_sound: "none".into(), close_sound: "none".into(),
                portal: Some(0), rooms: vec![], center_local: [0.0, 100.0, 0.0],
                thin_axis: 2, ray_body: crate::door::RayBody::Box, resistance: 0.0,
                attachments: Vec::new(), start_locked: true, auto: false, anim: None, loop_sound: String::new(),
                leaf: Default::default(),
            });
            sim.door_states.push(crate::door::DoorState::default());
            sim.blocked_portals.push(false);
            sim.apply_map_locks();
            sim.npcs.truncate(1);
            sim.npcs[0].pos = [0.0, 100.0, 100.0];
            sim.npcs[0].floor = 0.0;
            sim.npcs[0].electronics = electronics;
            sim.npcs[0].mind.as_mut().unwrap().path = vec![([0.0, 0.0, 300.0], doorway)];
            sim
        };

        // OpenDoor step (doorway = Some(0)) with Electronics 100 -> picks in 4.0 s and opens
        let mut sim = make(Some(0), 100.0);
        tick_for(&mut sim, 2.0);
        assert!(sim.gadgets.locked.contains(&0), "still picking at 2 s");
        assert!(!sim.door_states[0].opening);
        tick_for(&mut sim, 2.5);
        assert!(!sim.gadgets.locked.contains(&0), "unlocked after 4 s");
        assert!(sim.door_states[0].opening, "opened once unlocked");

        // Plain walk (doorway = None) bumping a locked door: never picks it
        let mut walk = make(None, 100.0);
        // Make the door leaf block the path so the plain-walk check sees it
        walk.world = crate::collision::CollisionWorld::floor_with_moving_door(
            0.0, 1000.0, &[], ([-60.0, 0.0, 195.0], [60.0, 200.0, 205.0]),
            crate::door::Motion::Swing { angle: std::f32::consts::FRAC_PI_2 },
        );
        tick_for(&mut walk, 5.0);
        assert!(walk.gadgets.locked.contains(&0), "plain walk must never pick a locked door");
        assert!(!walk.door_states[0].opening);
    }

    #[test]
    fn terrorist_walks_onto_touchplate_and_waits_for_automatic_door() {
        let mut sim = escapers(None, false);
        sim.thrown.clear();
        sim.auto_doors = true;
        sim.locked_doors = true;
        sim.door_sounds = true;
        sim.terrorist_doors = true;
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        for k in 0..2 {
            sim.doors.push(crate::door::Door {
                name: format!("01_adoor0{}", k + 1), model: format!("01_adoor0{}", k + 1), model_index: 0,
                origin: [0.0, 0.0, 200.0], axes: id,
                motion: crate::door::Motion::Slide { dir: [0.0, 1.0, 0.0], distance: 125.0 },
                seconds: 1.0, open_sound: "E_dprsop.wav".into(), close_sound: "E_dprscl.wav".into(),
                portal: Some(0), rooms: vec![], center_local: [0.0, 100.0, 0.0],
                thin_axis: 2, ray_body: crate::door::RayBody::Box, resistance: 0.0,
                attachments: Vec::new(), start_locked: false, auto: true, anim: None, loop_sound: String::new(),
                leaf: Default::default(),
            });
            sim.door_states.push(crate::door::DoorState::default());
        }
        sim.blocked_portals.push(true);
        // Touchplate right in front of the door (z in [120, 195]); terrorist starts at z = 50 (off plate)
        sim.touchplates = vec![crate::door::Touchplate {
            name: "01_adtplate01".into(), origin: [0.0, 0.0, 157.5], axes: id,
            min: [-80.0, 0.0, -37.5], max: [80.0, 25.0, 37.5],
            filter: crate::door::TouchFilter::All, doors: vec![0, 1],
        }];
        sim.touchplate_pressed = vec![false];
        sim.npcs.truncate(1);
        sim.npcs[0].pos = [0.0, 100.0, 50.0];
        sim.npcs[0].floor = 0.0;
        sim.npcs[0].mind.as_mut().unwrap().path = vec![([0.0, 0.0, 300.0], Some(0))];

        // First few ticks: terrorist is off plate; must NOT manually force the auto door open
        tick_for(&mut sim, 0.2);
        assert!(!sim.touchplate_pressed[0]);
        assert!(sim.door_states.iter().all(|s| !s.opening), "terrorist must not manually open auto door");
        assert!(sim.npcs[0].pos[2] > 55.0, "terrorist walks toward the plate");

        // Keep ticking: terrorist reaches plate, triggers both leaves via plate, waits while opening, then walks past z = 200
        tick_for(&mut sim, 4.0);
        assert!(sim.npcs[0].pos[2] > 210.0, "terrorist passed through automatic doorway (z={})", sim.npcs[0].pos[2]);
    }
    /// A gun with the flags line `flags` (safety, single, burst, auto)
    fn flagged_gun(flags: &str) -> crate::weapon::Weapon {
        let text = format!("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n{flags}\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n");
        crate::weapon::parse(&text).unwrap()
    }

    #[test]
    fn a_terrorists_gun_starts_as_the_option_says_and_its_brain_presses_the_key_every_second_tick_to_auto_else_burst_else_single() {
        use crate::sim::arms::{StartModes, StartPref};
        use crate::weapon::Mode;
        let safe = StartModes([StartPref::Safety; 4]);
        let walk = |flags: &str, starts: StartModes| {
            let w = flagged_gun(flags);
            let mut m = mind(Alertness::Alert);
            let seen: Vec<(Option<Mode>, bool)> = (0..9).map(|_| { select_fire(&mut m, Some(&w), starts, StartPref::Inherit); (m.fire, m.fire_key) }).collect();
            seen
        };
        let all = walk("1\t1\t1\t1", safe);
        // The first tick sets the gun as the option says and presses nothing; then a press every second tick
        assert_eq!(all[..7], [(Some(Mode::Safety), false), (Some(Mode::Single), true), (Some(Mode::Single), false), (Some(Mode::Burst), true), (Some(Mode::Burst), false), (Some(Mode::Auto), true), (Some(Mode::Auto), false)]);
        assert_eq!(all[8].0, Some(Mode::Auto));
        assert_eq!(walk("1\t1\t1\t0", safe)[8].0, Some(Mode::Burst));
        assert_eq!(walk("1\t1\t0\t0", safe)[8].0, Some(Mode::Single));
        // A gun with the safety only never leaves it: its brain wants single, which it does not have
        assert_eq!(walk("1\t0\t0\t0", safe)[8].0, Some(Mode::Safety));
        // A gun already in the wanted mode is let be
        assert_eq!(walk("1\t1\t1\t1", StartModes([StartPref::Auto; 4])).iter().filter(|(_, key)| *key).count(), 0);
        // No gun, nothing
        let mut m = mind(Alertness::Alert);
        select_fire(&mut m, None, safe, StartPref::Inherit);
        assert_eq!(m.fire, None);
    }

    #[test]
    fn a_terrorist_drawing_its_sidearm_does_not_step_its_mode() {
        use crate::sim::arms::{StartModes, StartPref};
        let w = flagged_gun("1\t1\t1\t1");
        let mut m = mind(Alertness::Alert);
        select_fire(&mut m, Some(&w), StartModes([StartPref::Safety; 4]), StartPref::Inherit);
        // The switch is under way: the body takes no press
        m.reload_until = Some(1.0);
        for _ in 0..6 {
            select_fire(&mut m, Some(&w), StartModes([StartPref::Safety; 4]), StartPref::Inherit);
        }
        assert_eq!((m.fire, m.fire_key), (Some(crate::weapon::Mode::Safety), false));
        m.reload_until = None;
        for _ in 0..2 {
            select_fire(&mut m, Some(&w), StartModes([StartPref::Safety; 4]), StartPref::Inherit);
        }
        assert_ne!(m.fire, Some(crate::weapon::Mode::Safety));
    }

    #[test]
    fn a_sidearm_pending_a_start_mode_sums_apart_from_every_gun_set_and_from_another_pending_mode() {
        use crate::sim::arms::{StartModes, StartPref};
        use crate::weapon::Mode;
        if crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc").is_none() {
            return;
        }
        let sum = |flags: &str, fire: Option<Mode>, pref: StartPref| {
            let mut chars = crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc").unwrap();
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            chars.weapons.push(("tw_test.wpn".to_string(), flagged_gun(flags)));
            sim.npcs[0].weapon = Some(chars.weapons.len() - 1);
            sim.characters = Some(chars);
            sim.fire_select = true;
            sim.start_modes = StartModes([pref; 4]);
            sim.start_global = pref;
            sim.npcs[0].mind.as_mut().unwrap().fire = fire;
            sim.checksum()
        };
        // An auto-capable gun: pending the safety is not in auto already, nor in the safety already
        assert_ne!(sum("1\t1\t1\t1", None, StartPref::Safety), sum("1\t1\t1\t1", Some(Mode::Auto), StartPref::Safety));
        assert_ne!(sum("1\t1\t1\t1", None, StartPref::Safety), sum("1\t1\t1\t1", Some(Mode::Safety), StartPref::Safety));
        // A pistol with the safety and single only: pending the safety and pending single are two states (the next tick sets them
        // to different modes), and neither is a pistol set already
        let pending_safety = sum("1\t1\t0\t0", None, StartPref::Safety);
        let pending_single = sum("1\t1\t0\t0", None, StartPref::Single);
        assert_ne!(pending_safety, pending_single);
        for set in [Mode::Safety, Mode::Single] {
            assert_ne!(pending_safety, sum("1\t1\t0\t0", Some(set), StartPref::Safety), "{set:?}");
            assert_ne!(pending_single, sum("1\t1\t0\t0", Some(set), StartPref::Single), "{set:?}");
        }
    }

    #[test]
    fn a_terrorist_with_no_rounds_does_not_press_the_key() {
        use crate::sim::arms::{StartModes, StartPref};
        let w = flagged_gun("1\t1\t1\t1");
        let mut m = mind(Alertness::Alert);
        (m.ammo, m.magazines) = (0, 0);
        for _ in 0..3 {
            select_fire(&mut m, Some(&w), StartModes([StartPref::Safety; 4]), StartPref::Inherit);
        }
        assert_eq!(m.fire, Some(crate::weapon::Mode::Safety));
    }

    #[test]
    fn under_the_rule_a_terrorists_gun_is_set_from_its_first_tick_and_before_it_none_is() {
        use crate::sim::arms::{StartModes, StartPref};
        for rule in [false, true] {
            let Some(mut chars) = crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
            let mut sim = standoff([0.0, 0.0, 300.0], 180.0);
            chars.weapons.push(("tw_test.wpn".to_string(), flagged_gun("1\t1\t1\t1")));
            sim.npcs[0].weapon = Some(chars.weapons.len() - 1);
            sim.characters = Some(chars);
            sim.fire_select = rule;
            sim.start_modes = StartModes([StartPref::Safety; 4]);
            for _ in 0..20 {
                sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
            }
            let fire = sim.npcs[0].mind.as_ref().unwrap().fire;
            assert_eq!(fire, rule.then_some(crate::weapon::Mode::Auto), "rule {rule}");
        }
    }

    // An aim is held to the look limit, and the man past it is not aimed at
    #[test]
    fn a_terrorists_aim_is_held_to_the_look_limit() {
        for pitch in [75.0f32, -75.0] {
            let want = [0.6 * pitch.to_radians().cos(), pitch.to_radians().sin(), 0.8 * pitch.to_radians().cos()];
            let (held, beyond) = held_aim(want, crate::sim::LOOK_LIMIT);
            assert!(beyond && (held[1].asin().to_degrees() - crate::sim::LOOK_LIMIT.copysign(pitch)).abs() < 0.01, "{held:?}");
            assert!((held[0] * 0.8 - held[2] * 0.6).abs() < 1e-5, "the same bearing: {held:?}");
            assert_eq!(held_aim(want, crate::sim::FREE_LOOK_LIMIT), (want, false));
        }
    }
}


// ---- the four steps of `Sim::plan_steps_more` (recording version 89) ----
#[cfg(test)]
mod more_tests {
    use super::*;
    use crate::sim::aim::MP5K;
    use crate::sim::characters::Npc;

    fn quiet() -> crate::sim::Input {
        crate::sim::Input { observer: Some([0.0, 0.0, -350.0]), ..Default::default() }
    }

    fn run(sim: &mut crate::sim::Sim, seconds: f32) -> Vec<String> {
        let free = quiet();
        let mut log = Vec::new();
        for _ in 0..(seconds / crate::sim::TICK) as usize {
            log.extend(sim.tick(&[free], crate::sim::TICK).into_iter().filter_map(|e| match e {
                crate::sim::Event::Log(l) => Some(l),
                _ => None,
            }));
        }
        log
    }

    /// A terrorist on team 0 following `route`, on a sim with the new steps on
    fn lone(route: Vec<Step>) -> crate::sim::Sim {
        let mut sim = crate::sim::Sim::new(
            std::rc::Rc::new(crate::demo::map()),
            crate::collision::CollisionWorld::from_map(&crate::demo::map(), crate::collision::Params::default()),
            crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true },
            None,
            vec![Npc { pos: [0.0, 0.0, 300.0], floor: 0.0, stance: Some(Stance::Stand), name: "Tango".into(), ..Default::default() }],
        );
        sim.add_player([0.0, 0.0, -350.0]);
        sim.plan_steps = true;
        sim.plan_steps_more = true;
        let mind = Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3).with_orders(0, Rc::new(Orders { plan: Plan { route, ..Plan::default() }, ..Orders::default() }));
        sim.npcs[0].mind = Some(mind);
        sim
    }

    /// Another terrorist, of team `team`, standing at `at` with no plan, and a radio when `radio`
    fn add(sim: &mut crate::sim::Sim, team: usize, at: V3, radio: bool) -> usize {
        let mut mind = Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3).with_orders(team, Rc::new(Orders::default()));
        mind.radio = radio;
        sim.npcs.push(Npc { pos: at, floor: at[1], stance: Some(Stance::Stand), mind: Some(mind), name: format!("T{}", sim.npcs.len()), ..Default::default() });
        sim.npcs.len() - 1
    }

    fn step_of(sim: &crate::sim::Sim, k: usize) -> usize {
        sim.npcs[k].mind.as_ref().unwrap().step
    }

    // Surrender: a terrorist's step gives him up (he kneels, and is out of his team); before version 89 it was dropped
    #[test]
    fn a_surrender_step_gives_the_terrorist_up_and_before_version_89_it_is_dropped() {
        let mut sim = lone(vec![Step::Surrender, Step::Guard(10000.0)]);
        let log = run(&mut sim, 1.0);
        assert!(sim.npcs[0].surrendered() && sim.npcs[0].stance == Some(Stance::Kneel), "{log:?}");
        let mut sim = lone(vec![Step::Surrender, Step::Guard(10000.0)]);
        sim.plan_steps_more = false;
        run(&mut sim, 1.0);
        assert!(!sim.npcs[0].surrendered());
    }

    // A plan's Surrender step is the mission's own data: it still gives him up while terrorists never give up of
    // their own accord
    #[test]
    fn a_surrender_step_still_gives_the_terrorist_up_with_no_surrender() {
        let mut sim = lone(vec![Step::Surrender, Step::Guard(10000.0)]);
        sim.no_surrender = true;
        run(&mut sim, 1.0);
        assert!(sim.npcs[0].surrendered());
    }

    fn radio_pair() -> crate::sim::Sim {
        let mut sim = lone(vec![Step::CheckIn { times: vec![1.0], interval: 30.0 }, Step::Guard(10000.0)]);
        sim.npcs[0].mind.as_mut().unwrap().radio = true;
        add(&mut sim, 1, [300.0, 0.0, 300.0], true);
        add(&mut sim, 2, [-300.0, 0.0, 300.0], true);
        sim
    }

    // RadioCheckIn: at its time the caller calls each other leader with a radio; each answers at the head of his plan within a
    // second or so, and with everyone answered no one is alarmed; the next round is an interval later
    #[test]
    fn a_check_in_calls_each_other_leader_and_they_answer() {
        let mut sim = radio_pair();
        let log = run(&mut sim, 12.0);
        let calls = |t: usize| log.iter().filter(|l| l.contains(&format!("calls team {t}"))).count();
        assert_eq!((calls(1), calls(2)), (1, 1), "{log:?}");
        assert!(log.iter().any(|l| l.contains("character 1 answers")) && log.iter().any(|l| l.contains("character 2 answers")), "{log:?}");
        assert!(!log.iter().any(|l| l.contains("problem")), "{log:?}");
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert_eq!((m.step, m.more.check.as_ref().map(|c| c.state)), (0, Some(0)), "back to the first state, still on the step");
        assert!(m.more.check.as_ref().unwrap().first > 30.0, "next round an interval on");
        // The same with the steps off does nothing
        let mut sim = radio_pair();
        sim.plan_steps_more = false;
        let log = run(&mut sim, 12.0);
        assert!(!log.iter().any(|l| l.contains("calls team")) && step_of(&sim, 0) >= 1, "{log:?}");
    }

    // A leader who never answers is called three times, then given up on: a problem is reported and every radio goes to Alert
    #[test]
    fn a_check_in_with_no_answer_tries_three_times_and_then_raises_every_radio() {
        let mut sim = radio_pair();
        sim.npcs[1].health.hp = 0.0;
        sim.npcs[1].health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: 0.0 };
        let log = run(&mut sim, 40.0);
        assert_eq!(log.iter().filter(|l| l.contains("calls team 1")).count(), 3, "{log:?}");
        assert!(log.iter().any(|l| l.contains("reports a problem")), "{log:?}");
        let m = sim.npcs[2].mind.as_ref().unwrap();
        assert!(m.awareness == 2 && m.alertness == Alertness::Alert, "{} {:?}", m.awareness, m.alertness);
        // The caller is not raised by his own report
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().awareness, 0);
    }

    // A man sure of a deadly threat does not answer, and the caller waits his five seconds
    #[test]
    fn a_man_sure_of_a_deadly_threat_does_not_answer_a_call() {
        let mut sim = radio_pair();
        sim.npcs[1].mind.as_mut().unwrap().known.push(Known::of(Sign::Seen, None, [0.0, 0.0, 0.0], 1.0e6));
        let log = run(&mut sim, 6.0);
        assert!(log.iter().any(|l| l.contains("calls team 1")) && !log.iter().any(|l| l.contains("character 1 answers")), "{log:?}");
    }

    // SetBreachingCharge and DetonateBreachingCharge: the doorway, the carrier's walk and the blast are not built, so both steps
    // end at once and nothing is put down
    #[test]
    fn the_breaching_charge_steps_end_at_once_and_put_nothing_down() {
        for step in [Step::Charge([0.0, 0.0, -240.0]), Step::Detonate] {
            let mut sim = lone(vec![step, Step::Guard(10000.0)]);
            run(&mut sim, 1.0);
            assert!(step_of(&sim, 0) >= 1 && sim.gadgets.placed.is_empty());
        }
    }

    const NO_CONDITIONS: &str = "HUMAN_CLASS_CONDITION TERRORISTS\nDESCRIPTION VC_GEN_KILL_ALL_TERRORISTS\nHAS_BEEN_KILLED 1\nNUMBER ALL\nRESULT NO_RESULT\n";

    /// A terrorist (Tango) with `route` and a hostage (Hostage1) at `hostage`, under the rules of a rescue
    fn escort_sim(route: Vec<Step>, hostage: V3) -> crate::sim::Sim {
        use crate::sim::rules::{MissionRules, Role};
        let mut sim = lone(route);
        sim.npcs.push(Npc { pos: hostage, floor: hostage[1], stance: Some(Stance::Stand), name: "Hostage1".into(), ..Default::default() });
        sim.start_rules(MissionRules::new(crate::mission::Kind::HostageRescue, crate::objectives::VicCond::parse(NO_CONDITIONS), vec![Role::Terrorist, Role::Hostage], None));
        sim
    }

    fn care_of(sim: &crate::sim::Sim) -> crate::sim::rules::Care {
        sim.rules.as_ref().unwrap().hostages[0].care
    }

    // EscortHostage: the terrorist goes to the hostage, takes him into his team within 150, walks the plan inside the step with
    // him following, and lets him go at its end; the plan then goes on
    #[test]
    fn an_escort_takes_the_hostage_along_on_its_walk_and_lets_him_go() {
        use crate::sim::rules::Care;
        let walk = vec![Step::Move([300.0, 0.0, 300.0])];
        let mut sim = escort_sim(vec![Step::Escort { hostage: "Hostage1".into(), walk }, Step::Guard(10000.0)], [-200.0, 0.0, 0.0]);
        let log = run(&mut sim, 0.5);
        assert_eq!(care_of(&sim), Care::Waiting, "{log:?}");
        let mut log = log;
        let mut taken_at = None;
        for t in 0..400 {
            log.extend(run(&mut sim, 0.1));
            if care_of(&sim) == Care::Taken(0) && taken_at.is_none() {
                taken_at = Some(t);
            }
            if step_of(&sim, 0) >= 1 {
                break;
            }
        }
        assert!(taken_at.is_some(), "never taken: {log:?}");
        let n = &sim.npcs[0];
        assert!(crate::sim::dist3([n.pos[0], 0.0, n.pos[2]], [300.0, 0.0, 300.0]) <= 40.0, "walked its walk: {:?}", n.pos);
        assert_eq!(care_of(&sim), Care::Waiting, "let go at the end");
        // He came along: he is by the walk's end, not where he was
        run(&mut sim, 1.0);
        assert!(sim.npcs[1].pos[0] > 100.0, "followed to {:?}", sim.npcs[1].pos);
    }

    // A terrorist stepping aside runs no step of his plan, the end of an escort's walk too: the hostage is not let go
    // and the escort's step not finished while he steps aside
    #[test]
    fn an_escort_stepping_aside_does_not_finish_his_walk() {
        use crate::sim::rules::Care;
        let run_on = |yielding: bool| {
            let walk = vec![Step::Move([300.0, 0.0, 300.0])];
            let mut sim = escort_sim(vec![Step::Escort { hostage: "Hostage1".into(), walk }, Step::Guard(10000.0)], [-200.0, 0.0, 0.0]);
            sim.human_collision = true;
            for _ in 0..800 {
                run(&mut sim, 0.1);
                if care_of(&sim) == Care::Taken(0) {
                    break;
                }
            }
            assert_eq!(care_of(&sim), Care::Taken(0));
            // The walk's last step is done
            sim.npcs[0].mind.as_mut().unwrap().step = 1;
            let k = sim.npcs.len();
            let n = sim.npcs[0].pos;
            sim.npcs.push(crate::sim::characters::Npc { pos: [n[0], 0.0, n[2] - 30.0], floor: 0.0, ..Default::default() });
            if yielding {
                sim.npcs[0].people.yielding = Some(crate::sim::people::Yield { for_whom: crate::sim::people::Who::Npc(k), since: sim.time });
            }
            let free = crate::sim::Input { observer: Some([0.0, 0.0, -350.0]), ..Default::default() };
            sim.tick(&[free], crate::sim::TICK);
            (care_of(&sim), sim.npcs[0].people.stepped)
        };
        let (care, stepped) = run_on(true);
        assert!(stepped && care == Care::Taken(0), "stepping aside, the walk waits: {care:?}");
        assert_eq!(run_on(false).0, Care::Waiting, "not stepping aside, the walk ends");
    }

    // A man who has given up kneels solid where he is: an operative walking into him is held out of his body and he is
    // made to step aside for no one
    #[test]
    fn a_surrendered_terrorist_is_never_made_to_step_aside() {
        let mut sim = lone(vec![Step::Guard(10000.0)]);
        sim.human_collision = true;
        sim.player_bodies = true;
        sim.players[0].own = true;
        sim.npcs[0].pos = [0.0, 0.0, -200.0];
        sim.npcs[0].floor = 0.0;
        sim.npcs[0].mind.as_mut().unwrap().spent = Some(Spent::Surrendered);
        let walk = crate::sim::Input { forward: true, run: true, ..Default::default() };
        let mut lines = Vec::new();
        for _ in 0..(2.0 / crate::sim::TICK) as usize {
            sim.tick(&[walk], crate::sim::TICK);
            lines.extend(sim.people_events.iter().map(|e| e.to_json()));
        }
        assert!(!lines.iter().any(|l| l.contains("\"what\":\"yield\"")), "{lines:?}");
        let n = sim.npcs[0].pos;
        assert!((n[0] - 0.0).abs() < 1e-3 && (n[2] + 200.0).abs() < 1e-3, "he stayed where he knelt: {n:?}");
        let p = sim.players[0].player.pos;
        assert!((p[0] - n[0]).hypot(p[2] - n[2]) >= 2.0 * crate::sim::sweep::RADIUS - 1.0, "held out of his body: {p:?}");
    }

    // With no hostage by that name the step ends at once; before version 89 the walk's steps were the plan's own
    #[test]
    fn an_escort_with_no_such_hostage_ends_at_once_and_before_version_89_walks_its_steps_alone() {
        let mut sim = escort_sim(vec![Step::Escort { hostage: "Nobody".into(), walk: vec![Step::Move([300.0, 0.0, 300.0])] }, Step::Guard(10000.0)], [-200.0, 0.0, 0.0]);
        run(&mut sim, 1.0);
        assert!(step_of(&sim, 0) >= 1);
        // The old way: the route a plan of an older recording has is the walk's steps, the escort itself none
        let old = vec![Step::Move([300.0, 0.0, 300.0])];
        let plan = Plan { route: vec![Step::Escort { hostage: "Hostage1".into(), walk: old.clone() }, Step::Guard(5.0)], before_89: Some(Box::new((old.clone(), None))), ..Plan::default() };
        let mut sim = lone(Vec::new());
        sim.plan_steps_more = false;
        sim.npcs[0].mind = sim.npcs[0].mind.take().map(|m| m.with_orders(0, Rc::new(Orders { plan, ..Orders::default() })));
        run(&mut sim, 0.2);
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert_eq!(m.route(), &old[..]);
    }

    // DetonateBreachingCharge with nothing put down ends at once
    #[test]
    fn a_detonate_step_with_no_charge_down_ends_at_once() {
        let mut sim = lone(vec![Step::Detonate, Step::Guard(10000.0)]);
        run(&mut sim, 1.0);
        assert!(step_of(&sim, 0) >= 1);
    }

    // ---- the radio's lines (`Sim::radio_lines`, recording version 100) ----

    /// Every event of `seconds` of ticks, each with the time it came at
    fn run_events(sim: &mut crate::sim::Sim, seconds: f32, input: crate::sim::Input) -> Vec<(f32, crate::sim::Event)> {
        let mut out = Vec::new();
        for _ in 0..(seconds / crate::sim::TICK).round() as usize {
            let events = sim.tick(&[input], crate::sim::TICK);
            let now = sim.time;
            out.extend(events.into_iter().map(|e| (now, e)));
        }
        out
    }

    /// The radio files of every line, each `seconds(near)` long
    fn files(seconds: impl Fn(&str) -> f32) -> more::RadioFiles {
        more::RadioFiles::from_fn(|near, _far| Some(seconds(near)))
    }

    /// The pair of `radio_pair` with the radio's lines on, each line 2 s long
    fn radio_lines_pair() -> crate::sim::Sim {
        let mut sim = radio_pair();
        sim.radio_lines = true;
        sim.set_radio_files(files(|_| 2.0));
        sim
    }

    /// The sounds of `events`: (time, file, where, by)
    fn sounds(events: &[(f32, crate::sim::Event)]) -> Vec<(f32, String, V3, Option<crate::sim::SoundBy>)> {
        events.iter().filter_map(|(t, e)| match e {
            crate::sim::Event::Sound { name, at: Some(at), by, .. } => Some((*t, name.clone(), *at, *by)),
            _ => None,
        }).collect()
    }

    fn logs(events: &[(f32, crate::sim::Event)]) -> Vec<(f32, String)> {
        events.iter().filter_map(|(t, e)| match e {
            crate::sim::Event::Log(l) => Some((*t, l.clone())),
            _ => None,
        }).collect()
    }

    // A line's file: the template with the voice's letter second (e, r with the mission's Russian flag) and the copy's third
    // (n the speaker's, f everyone else's)
    #[test]
    fn a_radio_lines_file_takes_the_voice_and_the_copy_letters() {
        assert_eq!(more::radio_file("rxn_chk1", false, false), "English/ren_chk1.wav");
        assert_eq!(more::radio_file("rxn_chk1", false, true), "English/ref_chk1.wav");
        assert_eq!(more::radio_file("rxn_imm3", true, false), "English/rrn_imm3.wav");
        assert_eq!(more::radio_file("rxn_imm3", true, true), "English/rrf_imm3.wav");
        assert_eq!(more::RADIO_LINES.len(), 23);
        assert_eq!((more::RADIO_LINES[0], more::RADIO_LINES[9], more::RADIO_LINES[22]), ("rxn_chk1", "rxn_prb2", "rxn_imm3"));
    }

    // The caller's line by its try (chk, urg, rpt, a coin for the first or second of each), its round's end (ok when all
    // answered, else prb), and the answer by the answerer's threat awareness and alert word
    #[test]
    fn the_radio_lines_are_picked_by_try_by_round_and_by_awareness() {
        assert_eq!([more::call_cue(1, false), more::call_cue(1, true), more::call_cue(2, false), more::call_cue(2, true), more::call_cue(3, false), more::call_cue(3, true)], [0, 1, 2, 3, 4, 5]);
        assert_eq!([more::round_end_cue(true, false), more::round_end_cue(true, true), more::round_end_cue(false, false), more::round_end_cue(false, true)], [6, 7, 8, 9]);
        assert_eq!([more::answer_cue(3, 0, 0.1), more::answer_cue(3, 0, 0.5), more::answer_cue(3, 0, 0.9)], [20, 21, 22]);
        assert_eq!([more::answer_cue(2, 0, 0.1), more::answer_cue(2, 0, 0.3), more::answer_cue(2, 0, 0.6), more::answer_cue(2, 0, 0.9)], [16, 17, 18, 19]);
        assert_eq!([more::answer_cue(1, 0, 0.5), more::answer_cue(0, 1, 0.5)], [14, 15]);
        assert_eq!([more::answer_cue(0, 0, 0.1), more::answer_cue(0, 2, 0.3), more::answer_cue(0, 0, 0.6), more::answer_cue(0, 2, 0.9)], [10, 11, 12, 13]);
    }

    // A line lasts its data's bytes over the file's bytes a second
    #[test]
    fn a_wav_lasts_its_data_over_its_byte_rate() {
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36u32 + 44100).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1, 0, 1, 0]);
        wav.extend(22050u32.to_le_bytes());
        wav.extend(44100u32.to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend(22050u32.to_le_bytes());
        let head = wav.len();
        wav.extend(vec![0u8; 22050]);
        assert_eq!(crate::sound::wav_seconds(&wav), Some(0.5));
        assert_eq!(crate::sound::wav_seconds(b"not a wav"), None);
        // A data size past the file's end (or the "unknown" 0xFFFFFFFF) counts only the bytes there
        wav.truncate(head + 11025);
        assert_eq!(crate::sound::wav_seconds(&wav), Some(0.25));
        wav[head - 4..head].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(crate::sound::wav_seconds(&wav), Some(0.25));
    }

    // The radio is at the ear only once more than its second has passed
    #[test]
    fn the_radio_is_at_the_ear_only_after_its_second() {
        assert!(!more::at_ear(2.0, 2.0) && more::at_ear(2.0001, 2.0) && !more::at_ear(1.9, 2.0));
    }

    // The files under data/sound: every line in both voices, near and far, each as long as its near file (here the first
    // check line of each voice). Needs the game's data.
    #[test]
    fn the_radio_lines_are_read_from_the_games_files() {
        if !std::path::Path::new("data/sound").exists() {
            assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and data/sound is missing");
            return;
        }
        let files = more::RadioFiles::load();
        for russian in [false, true] {
            for cue in 0..more::RADIO_LINES.len() {
                let (near, far, seconds) = files.line(russian, cue).unwrap_or_else(|| panic!("cue {cue} russian {russian}"));
                assert!(more::RadioFiles::find(&near).is_some() && more::RadioFiles::find(&far).is_some(), "{near} {far}");
                assert!(seconds > 0.0 && near.contains(if russian { "/rrn_" } else { "/ren_" }) && far.contains(if russian { "/rrf_" } else { "/ref_" }), "{near} {far} {seconds}");
            }
        }
        assert!((files.line(false, 0).unwrap().2 - 0.493).abs() < 0.001, "{:?}", files.line(false, 0));
        assert!((files.line(true, 0).unwrap().2 - 1.086).abs() < 0.001, "{:?}", files.line(true, 0));
    }

    // The round with lines: the radio at the ear a second after it is pressed, the try's line, the call after the line's
    // length, each answer said and waited for, and "ok" at the round's end; the near copy at the speaker, the far copy at
    // everyone else
    #[test]
    fn a_check_in_says_its_line_waits_it_and_then_calls() {
        let mut sim = radio_lines_pair();
        let ev = run_events(&mut sim, 20.0, quiet());
        let said = sounds(&ev);
        let log = logs(&ev);
        // The first line: at the round's time (1.0) plus the radio at the ear (1.0)
        let first = said.iter().find(|s| s.1.starts_with("English/ren_chk")).unwrap_or_else(|| panic!("{said:?}"));
        assert!((first.0 - 2.0).abs() < 0.1 && first.3 == Some(crate::sim::SoundBy::Npc(0)) && first.2 == sim.npcs[0].pos, "{first:?}");
        // The call waits the line's 2 s
        let call = log.iter().find(|l| l.1.contains("calls team 1")).unwrap_or_else(|| panic!("{log:?}"));
        assert!((call.0 - 4.0).abs() < 0.1, "{call:?}");
        // The far copy is played at every other body, the player's too
        let far = more::radio_file(more::RADIO_LINES[more::call_cue(1, first.1.contains("chk2"))], false, true);
        for at in [sim.npcs[1].pos, sim.npcs[2].pos, sim.players[0].player.pos] {
            assert!(said.iter().any(|s| s.1 == far && s.2 == at && (s.0 - first.0).abs() < 1e-4), "{far} at {at:?}: {said:?}");
        }
        assert!(!said.iter().any(|s| s.1 == far && s.2 == sim.npcs[0].pos), "the speaker hears his own copy only");
        // The answers: Bored, no threat: a clear line (rxn_clr), said a second after the call, the answer counted only
        // after its 2 s
        let answered = log.iter().find(|l| l.1.contains("character 1 answers")).unwrap_or_else(|| panic!("{log:?}"));
        let clear = said.iter().find(|s| s.1.starts_with("English/ren_clr") && s.3 == Some(crate::sim::SoundBy::Npc(1))).unwrap_or_else(|| panic!("{said:?}"));
        assert!((clear.0 - (call.0 + 1.0)).abs() < 0.1 && (answered.0 - (clear.0 + 2.0)).abs() < 0.1, "{clear:?} {answered:?}");
        // All answered: "ok", and back to state 0
        assert!(said.iter().any(|s| s.1.starts_with("English/ren_ok") && s.3 == Some(crate::sim::SoundBy::Npc(0))), "{said:?}");
        let m = sim.npcs[0].mind.as_ref().unwrap();
        assert_eq!((m.step, m.more.check.as_ref().map(|c| c.state)), (0, Some(0)));
    }

    // The same round as an observer: the same lines, the far copy still at the player's body
    #[test]
    fn a_check_in_is_heard_alike_by_a_player_in_the_game_and_by_an_observer() {
        let played = crate::sim::Input::default();
        let mut runs = Vec::new();
        for (input, controlled) in [(played, true), (quiet(), false)] {
            let mut sim = radio_lines_pair();
            let ev = run_events(&mut sim, 12.0, input);
            assert_eq!(sim.players[0].controlled, controlled, "the player plays his man, or observes");
            let at = sim.players[0].player.pos;
            let radio: Vec<(u32, String, Option<crate::sim::SoundBy>)> = sounds(&ev).into_iter().filter(|s| s.1.starts_with("English/r"))
                .map(|s| ((s.0 * 60.0).round() as u32, s.1, s.3)).collect();
            assert!(sounds(&ev).iter().any(|s| s.2 == at && s.3 == Some(crate::sim::SoundBy::Player(0)) && s.1.starts_with("English/ref_chk")), "{radio:?}");
            runs.push(radio);
        }
        assert_eq!(runs[0], runs[1], "the same lines, at the same ticks, at the same bodies");
    }

    // A removed body (gone from the level) gets no far copy
    #[test]
    fn a_removed_body_hears_no_radio_line() {
        let mut sim = radio_lines_pair();
        sim.npcs[2].removed = true;
        let ev = run_events(&mut sim, 3.0, quiet());
        let at = sim.npcs[2].pos;
        assert!(sounds(&ev).iter().any(|s| s.1.starts_with("English/ref_chk")));
        assert!(!sounds(&ev).iter().any(|s| s.2 == at && s.1.starts_with("English/r")), "{:?}", sounds(&ev));
    }

    // The game reads its radio lines when it is made, not when a line is first said
    #[test]
    fn a_game_reads_its_radio_lines_when_it_is_made() {
        let sim = lone(Vec::new());
        assert_eq!(sim.radio_files, more::RadioFiles::load());
    }

    // Two calls to one leader within one answer: each gets its own answer, each caller its flag
    #[test]
    fn two_calls_to_one_leader_are_each_answered() {
        for rule in [true, false] {
            let mut sim = lone(vec![Step::Guard(10000.0)]);
            sim.npcs[0].mind.as_mut().unwrap().radio = true;
            add(&mut sim, 1, [300.0, 0.0, 300.0], true);
            add(&mut sim, 2, [-300.0, 0.0, 300.0], true);
            sim.radio_lines = rule;
            sim.set_radio_files(files(|_| 2.0));
            let mut ev = Vec::new();
            sim.more_act(PlanAct::Call { caller: 0, team: 1 }, &mut ev);
            sim.more_act(PlanAct::Call { caller: 2, team: 1 }, &mut ev);
            let log = logs(&run_events(&mut sim, 10.0, quiet()));
            let answered = |k: usize| sim.npcs[k].mind.as_ref().unwrap().more.answered;
            if rule {
                assert!(answered(0) && answered(2), "{log:?}");
                assert!(log.iter().any(|l| l.1.contains("answers the call of character 0")) && log.iter().any(|l| l.1.contains("answers the call of character 2")), "{log:?}");
            } else {
                // Before version 100 the second call took the first's place
                assert!(!answered(0) && answered(2), "{log:?}");
            }
        }
    }

    // The tries go chk, then urg, then rpt, each line waited; given up on, the round ends with prb and every radio on Alert
    #[test]
    fn the_tries_say_chk_then_urg_then_rpt_and_a_problem_at_the_end() {
        let mut sim = radio_lines_pair();
        sim.npcs[1].health.hp = 0.0;
        sim.npcs[1].health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: 0.0 };
        let ev = run_events(&mut sim, 60.0, quiet());
        let mine: Vec<String> = sounds(&ev).into_iter().filter(|s| s.3 == Some(crate::sim::SoundBy::Npc(0)) && s.1.starts_with("English/ren_")).map(|s| s.1[12..15].to_string()).collect();
        assert_eq!(mine.iter().take(4).cloned().collect::<Vec<_>>(), ["chk", "urg", "rpt", "prb"], "{mine:?}");
        assert!(sim.npcs[2].mind.as_ref().unwrap().alertness == Alertness::Alert);
    }

    // Each line is waited for its own length
    #[test]
    fn the_step_waits_each_lines_own_length() {
        for (len, call_at) in [(0.5, 2.5), (3.0, 5.0)] {
            let mut sim = radio_lines_pair();
            sim.set_radio_files(files(|near| if near.contains("chk") { len } else { 2.0 }));
            let ev = run_events(&mut sim, 8.0, quiet());
            let call = logs(&ev).into_iter().find(|l| l.1.contains("calls team 1")).unwrap();
            assert!((call.0 - call_at).abs() < 0.1, "{len}: {call:?}");
        }
    }

    // A line whose file is missing is not said, and nothing waits for it
    #[test]
    fn a_line_with_a_missing_file_is_not_said_and_not_waited() {
        let mut sim = radio_lines_pair();
        sim.set_radio_files(more::RadioFiles::from_fn(|_, _| None));
        let ev = run_events(&mut sim, 3.0, quiet());
        assert!(sounds(&ev).iter().all(|s| !s.1.starts_with("English/r")));
        let call = logs(&ev).into_iter().find(|l| l.1.contains("calls team 1")).unwrap();
        assert!((call.0 - 2.0).abs() < 0.1, "{call:?}");
    }

    // A man with no radio never talks: the caller waits on his step for ever, a called leader never answers
    #[test]
    fn a_man_with_no_radio_never_says_a_line() {
        let mut sim = radio_lines_pair();
        sim.npcs[0].mind.as_mut().unwrap().radio = false;
        let ev = run_events(&mut sim, 20.0, quiet());
        assert!(sounds(&ev).iter().all(|s| !s.1.starts_with("English/r")), "{:?}", sounds(&ev));
        assert_eq!(step_of(&sim, 0), 0);
        let mut sim = radio_lines_pair();
        sim.npcs[1].mind.as_mut().unwrap().radio = false;
        let ev = run_events(&mut sim, 20.0, quiet());
        assert!(!sounds(&ev).iter().any(|s| s.3 == Some(crate::sim::SoundBy::Npc(1)) && s.1.starts_with("English/ren_")));
        assert!(!logs(&ev).iter().any(|l| l.1.contains("character 1 answers")));
    }

    // At threat awareness 3 or 4 the step goes back to state 0 and does nothing else; the next round starts at its first line
    #[test]
    fn a_threat_of_3_or_4_puts_the_round_back_to_its_start() {
        // Seen now (4), or shot at (3)
        for sign in [Sign::Seen, Sign::Shot] {
            let mut sim = radio_lines_pair();
            let ev = run_events(&mut sim, 2.5, quiet());
            assert!(sounds(&ev).iter().any(|s| s.1.starts_with("English/ren_chk")));
            let before = sim.npcs[0].mind.as_ref().unwrap().more.check.clone().unwrap();
            assert_eq!(before.state, 1);
            sim.npcs[0].mind.as_mut().unwrap().known.push(Known::of(sign, None, [0.0, 0.0, 0.0], 1.0e6));
            let ev = run_events(&mut sim, 3.0, quiet());
            let after = sim.npcs[0].mind.as_ref().unwrap().more.check.clone().unwrap();
            // The state goes back to 0, and nothing else changes
            assert_eq!((after.state, after.ear_at, after.line_end, after.attempt), (0, before.ear_at, before.line_end, before.attempt), "{sign:?}");
            assert!(!logs(&ev).iter().any(|l| l.1.contains("calls team")), "the line's call never comes");
            sim.npcs[0].mind.as_mut().unwrap().known.clear();
            let ev = run_events(&mut sim, 3.0, quiet());
            let said: Vec<_> = sounds(&ev).into_iter().filter(|s| s.3 == Some(crate::sim::SoundBy::Npc(0))).collect();
            assert!(said.first().is_some_and(|s| s.1.starts_with("English/ren_chk")), "{sign:?} {said:?}");
        }
    }

    // The step ends only when a round has no one left to call: here every other team is given up on
    #[test]
    fn a_check_in_ends_only_when_no_team_is_left_to_call() {
        let mut sim = lone(vec![Step::CheckIn { times: vec![1.0], interval: 30.0 }, Step::Guard(10000.0)]);
        sim.npcs[0].mind.as_mut().unwrap().radio = true;
        let k = add(&mut sim, 1, [300.0, 0.0, 300.0], true);
        sim.npcs[k].health.hp = 0.0;
        sim.npcs[k].health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: 0.0 };
        sim.radio_lines = true;
        sim.set_radio_files(files(|_| 2.0));
        run_events(&mut sim, 40.0, quiet());
        assert_eq!(step_of(&sim, 0), 0, "still on the step until the next round");
        run_events(&mut sim, 30.0, quiet());
        assert!(step_of(&sim, 0) >= 1, "the next round has no one to call");
    }

    // The answer at awareness 4 waits at the head of his plan, and is said once he is below 4
    #[test]
    fn an_answer_waits_while_the_answerer_is_sure_of_a_deadly_threat() {
        let mut sim = radio_lines_pair();
        let mut called = false;
        for _ in 0..100 {
            called |= logs(&run_events(&mut sim, 0.05, quiet())).iter().any(|l| l.1.contains("calls team 1"));
            if called {
                break;
            }
        }
        assert!(called && !sim.npcs[1].mind.as_ref().unwrap().more.answers.is_empty());
        sim.npcs[1].mind.as_mut().unwrap().known.push(Known::of(Sign::Seen, None, [0.0, 0.0, 0.0], 1.0e6));
        let ev = run_events(&mut sim, 3.0, quiet());
        assert!(!sounds(&ev).iter().any(|s| s.3 == Some(crate::sim::SoundBy::Npc(1))));
        assert!(!sim.npcs[1].mind.as_ref().unwrap().more.answers.is_empty(), "the call stays on his plan");
        sim.npcs[1].mind.as_mut().unwrap().known.clear();
        let ev = run_events(&mut sim, 4.0, quiet());
        assert!(sounds(&ev).iter().any(|s| s.3 == Some(crate::sim::SoundBy::Npc(1)) && s.1.starts_with("English/ren_")), "{:?}", sounds(&ev));
        assert!(logs(&ev).iter().any(|l| l.1.contains("character 1 answers")));
    }

    // The answer copies the answerer's threats to every other man with a radio, each at most level 2
    #[test]
    fn an_answer_copies_the_answerers_threats_at_most_level_2() {
        let mut sim = radio_lines_pair();
        // A threat of level 3 (being shot at), kept for the whole run
        sim.npcs[1].mind.as_mut().unwrap().known.push(Known::of(Sign::Shot, None, [900.0, 0.0, 900.0], 1.0e6));
        let k = add(&mut sim, 3, [0.0, 0.0, 900.0], true);
        let no_radio = add(&mut sim, 4, [0.0, 0.0, -900.0], false);
        let mut copied = None;
        for _ in 0..200 {
            run_events(&mut sim, 0.05, quiet());
            if let Some(c) = sim.npcs[k].mind.as_ref().unwrap().known.iter().find(|c| c.at == [900.0, 0.0, 900.0]) {
                copied = Some(c.clone());
                break;
            }
        }
        let c = copied.expect("the threat is copied");
        assert_eq!(c.level, 2);
        assert!(!sim.npcs[no_radio].mind.as_ref().unwrap().known.iter().any(|c| c.at == [900.0, 0.0, 900.0]));
    }

    // With the rule off (before version 100) nothing is said and the call comes at the ear, as before
    #[test]
    fn without_the_rule_the_check_in_says_nothing_and_calls_at_the_ear() {
        let mut sim = radio_lines_pair();
        sim.radio_lines = false;
        let ev = run_events(&mut sim, 6.0, quiet());
        assert!(sounds(&ev).iter().all(|s| !s.1.starts_with("English/r")));
        let call = logs(&ev).into_iter().find(|l| l.1.contains("calls team 1")).unwrap();
        assert!((call.0 - 2.0).abs() < 0.1, "{call:?}");
    }

}

#[cfg(test)]
mod close_contact;

#[cfg(test)]
mod balance_tests;
