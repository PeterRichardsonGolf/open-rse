//! The original's fight rules, for the operatives and the terrorists alike: how long a character
//! takes to react to a new target, how well it aims, and when its trigger may be pulled. All pure:
//! numbers in, an answer out. Nothing here reads a `Sim`; the callers pass the stats of the
//! actor or `.ter` file they play from, and nothing here is a value of any one game.

use crate::mission::Alertness;
use crate::sht::{CoverPoint, Sht};

/// The original's turn cap for a computer-played character, in degrees a second
pub const TURN_CAP: f32 = 450.0;

/// The longest the reaction pause ever is, in seconds: past it a character fires whatever its delay
const REACTION_CAP: f32 = 1.1;

/// The far limit of the fire gate on the angle error: three times the original's sixty
pub const FIRE_DISTANCE_ERROR: f32 = 180.0;

/// The skill that sets how well a character aims and how fast it reacts: its Assault stat,
/// blending linearly to its Sniper stat as the view zooms from 3 times to 6 times, and its Sniper
/// at 6 or more. `zoom` is tan(F/2)/tan(fov/2): 1 when not zoomed.
pub fn aim_skill(assault: f32, sniper: f32, zoom: f32) -> f32 {
    let t = ((zoom - 3.0) / 3.0).clamp(0.0, 1.0);
    assault + (sniper - assault) * t
}

/// How long the aim target must stay the same before the first shot, in seconds: 0.2 plus up to
/// 0.9 as the skill falls, plus a quarter (Bored) or a half (Ready) of that 0.9, none when Alert,
/// and never over 1.1
pub fn reaction_delay(skill: f32, alert: Alertness) -> f32 {
    let bored_or_ready = match alert {
        Alertness::Bored => 0.25,
        Alertness::Ready => 0.5,
        Alertness::Alert => 0.0,
    };
    (0.2 + (1.0 - skill / 100.0) * 0.9 + bored_or_ready * 0.9).min(REACTION_CAP)
}

/// The aim error the fire gate puts up with, from the Self-control stat: `(degrees, lateral
/// share)`. A calm shooter wants a closer aim.
pub fn fire_tolerance(self_control: f32) -> (f32, f32) {
    let sc = self_control / 100.0;
    (15.0 - 7.0 * sc, 0.15 - 0.14 * sc)
}

/// The fire gate: whether the trigger may be pressed this tick. The aim must be within either
/// tolerance (and the angle within the far limit); the aim target must have stayed the same
/// longer than `delay` (always, once longer than the 1.1 s cap); and the trigger must be
/// automatic or released last tick, so a semi-automatic gun alternates.
pub fn may_fire_now(err_angle: f32, err_lateral: f32, self_control: f32, on_target_for: f32, delay: f32, auto: bool, pressed_last_tick: bool) -> bool {
    let (angle, lateral) = fire_tolerance(self_control);
    let aimed = (err_angle <= angle || err_lateral <= lateral) && err_angle <= FIRE_DISTANCE_ERROR;
    aimed && on_target_for > delay.min(REACTION_CAP) && (auto || !pressed_last_tick)
}

/// Seconds after letting the trigger go before it may be pulled again, by a skill out of 100 (`Sim::held_auto`), as in
/// the original
pub fn pull_wait(skill: f32) -> f32 {
    0.35 - 0.0025 * skill
}

/// The skill's part of the spread, as in the original: 6 at skill 0, 1 at 100. It multiplies the gun's own
/// movement, crouch and per-shot factors.
pub fn spread_scale(skill: f32) -> f32 {
    6.0 - 5.0 * skill / 100.0
}

/// The skill's part of the spread as games before recording version 95 had it: 6 at skill 0, none at 100. Kept so
/// that a scene of then plays as it was made.
pub fn old_spread_scale(skill: f32) -> f32 {
    6.0 - 6.0 * skill / 100.0
}

/// Whether a shooter aims at the head rather than the chest, as in the original: a skill of 75 or more and a spread
/// that has nearly closed, `left2` (the square of the share of its closing still to go) at most 0.2
pub fn aims_at_head(skill: f32, left2: f32) -> bool {
    skill >= 75.0 && left2 <= 0.2
}

/// How long a team crouches and faces a grenade it has seen land, in seconds, before it goes on
pub const LOOK_AT_GRENADE: f32 = 0.3;

/// Whether a character that is not engaging reloads: its magazine is below 15% of full (a
/// shotgun's below full). The caller checks for a spare.
pub fn wants_reload(ammo: u32, magazine: u32, shotgun: bool) -> bool {
    if shotgun { ammo < magazine } else { (ammo as f32) < 0.15 * magazine as f32 }
}

/// How long a team stays Ready with nothing to keep it so, in seconds, before it is Bored again
pub const READY_CALM: f32 = 30.0;

/// How long the "weapons free" window stays open, in seconds, once a terrorist the team has seen
/// has one of its members (or the player) as its aim target
pub const WEAPONS_FREE: f32 = 10.0;

/// How long a character that heard a sound goes on looking toward it, in seconds
pub const LOOK_TIMEOUT: f32 = 4.0;

/// How far a character sees at each alertness, as a share of its full reach
pub fn reach_share(alert: Alertness) -> f32 {
    match alert {
        Alertness::Bored => 0.6,
        Alertness::Ready => 0.8,
        Alertness::Alert => 1.0,
    }
}

/// How far past its reach a character still glimpses something, as a share of the reach
pub const GLIMPSE_SHARE: f32 = 1.75;

/// The team's alertness after this tick. One member seeing a terrorist in full puts the whole
/// team on Alert; a glimpse or a heard threat makes it at least Ready; a team that has been Ready
/// for over `READY_CALM` seconds with nothing new is Bored again. `ready_since` is when it became
/// Ready.
pub fn team_alert(now_level: Alertness, saw_full: bool, glimpsed: bool, heard: bool, ready_since: f32, now: f32) -> Alertness {
    if saw_full {
        return Alertness::Alert;
    }
    if glimpsed || heard {
        return if now_level == Alertness::Bored { Alertness::Ready } else { now_level };
    }
    if now_level == Alertness::Ready && now - ready_since > READY_CALM {
        return Alertness::Bored;
    }
    now_level
}

/// Whether a team's rules of engagement let a member fire. Assault and escort always do; infiltrate
/// only with a suppressed gun; recon never; any of them while the weapons-free window is open.
pub fn may_fire_roe(mode: crate::plan::RoeMode, suppressed: bool, weapons_free: bool) -> bool {
    use crate::plan::RoeMode;
    match mode {
        RoeMode::Engage | RoeMode::Escort => true,
        RoeMode::SilentEngage => suppressed || weapons_free,
        RoeMode::Recon => weapons_free,
    }
}

/// How a team's leader moves on its plan: `(run, crouch)`. It runs at Blitz and in recon at any
/// speed; it crouches when infiltrating at Cautious and in recon at Cautious or Normal.
pub fn gait_original(mode: crate::plan::RoeMode, speed: crate::plan::RoeSpeed) -> (bool, bool) {
    use crate::plan::{RoeMode, RoeSpeed};
    let run = speed == RoeSpeed::Blitz || mode == RoeMode::Recon;
    let crouch = match mode {
        RoeMode::SilentEngage => speed == RoeSpeed::Cautious,
        RoeMode::Recon => matches!(speed, RoeSpeed::Cautious | RoeSpeed::Normal),
        _ => false,
    };
    (run, crouch)
}

/// How long a member waits before it turns to a sound it heard: its lack of Assault, in seconds,
/// times a draw `u` (0 to 1) between 0.8 and 1.2
pub fn look_delay(assault: f32, u: f32) -> f32 {
    (1.0 - assault / 100.0) * (0.8 + 0.4 * u)
}

type V3 = [f32; 3];

// ---- Threat slots ----

/// How long an operative's look toward a heard threat lasts from the sound, in seconds, before its
/// pause from its lack of Assault (`look_delay`) is added
pub const LOOK_OPERATIVE: f32 = 2.0;
/// After a look ends, no new look before a draw from this many to this many seconds on
pub const LOOK_PAUSE: (f32, f32) = (1.0, 5.0);

/// The original's seconds a threat slot is kept: a terrorist's, an operative's, and a faint one's
/// (level 1) for either
pub const MEMORY: f32 = 40.0;
pub const MEMORY_OPERATIVE: f32 = 15.0;
pub const MEMORY_FAINT: f32 = 5.0;
/// How many threat slots a character keeps
pub const SLOTS: usize = 5;
/// A heard threat nearer than this is Immediate (3), farther Distant (2)
pub const AWARE_NEAR: f32 = 2000.0;
/// A threat of the same actor and area within this of a slot's point is that slot's, refreshed
pub const REFRESH: f32 = 50.0;

/// What kind of threat a slot holds, in the original's order: a hint, something heard, someone
/// seen
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SlotType {
    Hint = 1,
    Heard = 2,
    Seen = 3,
}

/// One of a character's threat slots, as the rules read it: what kind, its level (1 to 4; an
/// empty slot counts as level 0), who it is (none for a sound), where, in which (room, area), and
/// how many seconds since it was written
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub ty: SlotType,
    pub level: u8,
    pub who: Option<usize>,
    pub at: V3,
    pub area: Option<(u32, u32)>,
    pub age: f32,
}

/// How sure a character is of a threat, 0 to 4, from its slots and where it stands: the highest
/// of 4 for someone seen now, 3 for someone seen before or a sound (of a level other than 1) within
/// 2000, 2 for such a sound farther off, 1 for a sound of level 1, and a hint's own level
pub fn threat_awareness(slots: &[Option<Slot>], me: V3) -> u8 {
    slots.iter().flatten().map(|s| match s.ty {
        SlotType::Seen if s.age <= 0.0 => 4,
        SlotType::Seen => 3,
        SlotType::Heard if s.level == 1 => 1,
        SlotType::Heard if dist2(s.at, me) < AWARE_NEAR * AWARE_NEAR => 3,
        SlotType::Heard => 2,
        SlotType::Hint => s.level,
    }).max().unwrap_or(0)
}

/// Whether a new threat is the one `slot` holds, to be refreshed there: the same actor (or none
/// for both), the same area, within 50 of its point, and the slot no higher in type or level
pub fn refreshes(slot: &Slot, who: Option<usize>, ty: SlotType, level: u8, at: V3, area: Option<(u32, u32)>) -> bool {
    slot.who == who && slot.age >= 0.0 && slot.level <= level && slot.ty <= ty && slot.area == area && dist2(slot.at, at) < REFRESH * REFRESH
}

/// The slot a new threat is written to: the first one it `refreshes`; else the one with the
/// lowest level (an empty one has 0), the first of them in order, so that even a fainter threat
/// takes the place of a louder one when all are full; only one below level 4 is taken, so with
/// every slot at 4 it is slot 0
pub fn slot_to_write(slots: &[Option<Slot>; SLOTS], who: Option<usize>, ty: SlotType, level: u8, at: V3, area: Option<(u32, u32)>) -> usize {
    if let Some(k) = slots.iter().position(|s| s.is_some_and(|s| refreshes(&s, who, ty, level, at, area))) {
        return k;
    }
    let mut best = (0, 4);
    for (k, s) in slots.iter().enumerate() {
        let level = s.map_or(0, |s| s.level);
        if level < best.1 {
            best = (k, level);
        }
    }
    best.0
}

/// Whether a slot `age` seconds old is forgotten: past 5 seconds at level 1, else past 15 for an
/// operative and 40 for a terrorist; and at once when its actor is gone
pub fn forgotten(age: f32, level: u8, operative: bool, actor_gone: bool) -> bool {
    let keep = if level == 1 {
        MEMORY_FAINT
    } else if operative {
        MEMORY_OPERATIVE
    } else {
        MEMORY
    };
    actor_gone || age > keep
}

/// Whether a team (or a character) that has been Ready for `ready_for` seconds is Bored again:
/// after 30 seconds, and only with nothing in its slots (a threat awareness of 0)
pub fn calms(alert: Alertness, ready_for: f32, threat_awareness: u8) -> bool {
    alert == Alertness::Ready && ready_for > READY_CALM && threat_awareness < 1
}

// ---- Fear ----

/// The fear levels at which a character panics, panics badly, and gives up, as the original has
/// them
pub const FEAR_PANIC: i32 = 10;
pub const FEAR_PANIC_HARD: i32 = 25;
pub const FEAR_SURRENDER: i32 = 50;

/// What a character's fear level comes to by the original's thresholds
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FearBand {
    Calm,
    Panic,
    PanicHard,
    Surrender,
}

pub fn fear_band(level: i32) -> FearBand {
    if level >= FEAR_SURRENDER {
        FearBand::Surrender
    } else if level >= FEAR_PANIC_HARD {
        FearBand::PanicHard
    } else if level >= FEAR_PANIC {
        FearBand::Panic
    } else {
        FearBand::Calm
    }
}

/// A character's fear as the original keeps it, every tick: how much (never below nothing), its
/// level (the whole of it less the character's Self-control), and the health it had when last
/// looked at, so that any loss of health since counts as a hit
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fear {
    pub amount: f32,
    pub level: i32,
    pub hp: Option<f32>,
}

impl Fear {
    /// Whether the character lost health since the last look, noting the health it has now
    pub fn hit_since(&mut self, hp: f32) -> bool {
        let hit = self.hp.is_some_and(|before| hp < before);
        self.hp = Some(hp);
        hit
    }

    /// The end of every update: never below nothing, and the level from it
    fn settle(&mut self, self_control: f32) {
        self.amount = self.amount.max(0.0);
        self.level = (self.amount.trunc() - self_control) as i32;
    }
}

/// An amount between `lo` and `hi` by a draw `u` (0 to 1)
fn between(lo: f32, hi: f32, u: f32) -> f32 {
    lo + (hi - lo) * u
}

/// A terrorist's fear, `dt` on: a hit frightens it by 5 to 100; each terrorist in its sight that
/// went down since the last update (`downed_in_sight`) by 10 to 50; the tick its magazine runs dry
/// as it fires (`dry_fire`) by 5 to 40; each operative it sees (or glimpses) frightens it 2 to 4 a
/// second; each friend near it calms it 1 to 2 a second; and it calms 0.25 to 0.75 a second by
/// itself. `u` draws from 0 to 1: nothing is drawn for a term that is not there, so with no one
/// down and no dry fire the draws are the same as without those terms.
#[allow(clippy::too_many_arguments)]
pub fn terrorist_fear(fear: &mut Fear, hit: bool, enemies: u32, near_friends: u32, downed_in_sight: u32, dry_fire: bool, self_control: f32, dt: f32, u: &mut impl FnMut() -> f32) {
    if hit {
        fear.amount += between(5.0, 100.0, u());
    }
    for _ in 0..downed_in_sight {
        fear.amount += between(10.0, 50.0, u());
    }
    if dry_fire {
        fear.amount += between(5.0, 40.0, u());
    }
    fear.amount -= dt * between(1.0, 2.0, u()) * near_friends as f32;
    fear.amount += dt * between(2.0, 4.0, u()) * enemies as f32;
    fear.amount -= dt * between(0.25, 0.75, u());
    fear.settle(self_control);
}

/// An operative's fear, `dt` on: a hit frightens it by 5 to 50, and anyone anywhere who went down
/// since the last update (`downed_anywhere`) by 0 to 50 each; it calms 1 to 3 a second for each of
/// its team still up (itself among them), 0.005 to 0.05 a second times its team leader's
/// Leadership (`leader_leadership`; none leaves the term out, as before the original's rules), and
/// 1 to 5 a second by itself. `u` draws from 0 to 1: nothing is drawn for a term that is not there.
#[allow(clippy::too_many_arguments)]
pub fn operative_fear(fear: &mut Fear, hit: bool, team_up: u32, downed_anywhere: u32, leader_leadership: Option<f32>, self_control: f32, dt: f32, u: &mut impl FnMut() -> f32) {
    if hit {
        fear.amount += between(5.0, 50.0, u());
    }
    for _ in 0..downed_anywhere {
        fear.amount += between(0.0, 50.0, u());
    }
    let team = between(1.0, 3.0, u()) * team_up as f32;
    let led = leader_leadership.map_or(0.0, |l| between(0.005, 0.05, u()) * l);
    let alone = between(1.0, 5.0, u());
    fear.amount -= dt * (team + led + alone);
    fear.settle(self_control);
}

/// What the original's rules know of an operative from its team: its Stealth and Self-control,
/// its team, its team's alertness when the team keeps one, and its team leader's Leadership,
/// which calms its fear
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Operative {
    pub stealth: f32,
    pub self_control: f32,
    pub team: u32,
    pub alert: Option<Alertness>,
    pub leadership: f32,
}

// ---- The Stealth roll ----

/// The footsteps between two rolls for noise are drawn from this many to this many
pub const STEP_COUNT: (i32, i32) = (5, 15);
/// What a zoomed view adds to the roll for noise
pub const ZOOM_NOISE: f32 = 20.0;

/// What the mover's team's alertness adds to the roll for noise: 15 Alert, nothing Ready, 10
/// less Bored; nothing when the team keeps none
pub fn alert_noise(alert: Option<Alertness>) -> f32 {
    match alert {
        Some(Alertness::Alert) => 15.0,
        Some(Alertness::Bored) => -10.0,
        Some(Alertness::Ready) | None => 0.0,
    }
}

/// Whether a moving character's roll (1 to 100) makes a noise: the roll, with what its team's
/// alertness and a zoomed view add, must come to its Stealth or more
pub fn makes_noise(roll: i32, alert: Option<Alertness>, zoomed: bool, stealth: f32) -> bool {
    roll as f32 + alert_noise(alert) + if zoomed { ZOOM_NOISE } else { 0.0 } - stealth >= 0.0
}

/// The footsteps a character has left to take before it rolls for noise again. As the original:
/// each step takes one off the count; a step from one surface onto another (the level's surface
/// file's material: two textures of one material are one surface) sets it afresh; when the count
/// is out it rolls, and the count is set again.
///
/// Two rules here are ours, until the original's are known. How the count starts is not known:
/// ours sets it at the first step, so that a walker on a level of one surface still rolls. What
/// a floor the surface file does not list (or a level with no file) does is not known either:
/// ours takes it for no change, and the count runs on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FootCounter {
    pub left: i32,
    /// Whether it has a count yet: not before its first step (ours, see above)
    pub counting: bool,
    /// The last surface it stepped on that the level's file names (a floor the file does not
    /// list is left out: ours, see above)
    pub floor: Option<u32>,
    /// How many rolls it has made, for the record
    pub rolls: u32,
}

impl FootCounter {
    /// A foot set down on `floor` (the surface under it, none where the level's file gives it
    /// none). `draw(lo, hi)` gives a whole number from `lo` to `hi`. Whether it rolls for noise
    /// now.
    pub fn plant(&mut self, floor: Option<u32>, draw: &mut impl FnMut(i32, i32) -> i32) -> bool {
        if !self.counting {
            self.left = draw(STEP_COUNT.0, STEP_COUNT.1);
            self.counting = true;
        } else {
            self.left -= 1;
            if floor.is_some() && self.floor.is_some() && floor != self.floor {
                self.left = draw(STEP_COUNT.0, STEP_COUNT.1);
            }
        }
        if floor.is_some() {
            self.floor = floor;
        }
        if self.counting && self.left <= 0 {
            self.left = draw(STEP_COUNT.0, STEP_COUNT.1);
            self.rolls += 1;
            return true;
        }
        false
    }
}

// ---- Cover ----

/// How far a cover point must be from the threat it covers from, and from the one taking it
pub const COVER_FROM_THREAT: f32 = 250.0;
pub const COVER_FROM_SELF: f32 = 36.25;

/// The search for cover widens by this much each round
pub const COVER_RING: f32 = 750.0;

/// How far the search for cover reaches: going to a sound, and with an empty magazine
pub const COVER_REACH_SOUND: f32 = 5000.0;
pub const COVER_REACH_EMPTY: f32 = 2500.0;

/// A link whose two ends' heights differ by more than this is not searched through
pub const COVER_LINK_STEP: f32 = 175.0;

/// A cover point by its room, its area and its place in the area's list
pub type CoverId = (u32, u32, u16);

/// Whether a threat at `p` lies in the wedge a cover point covers: across the floor, to one side
/// of its first edge and the other side of its second
pub fn in_cover_arc(point: &CoverPoint, p: V3) -> bool {
    let v = [p[0] - point.at[0], p[2] - point.at[2]];
    let cross = |d: [f32; 2]| d[0] * v[1] - d[1] * v[0];
    cross(point.d1) < 0.0 && cross(point.d2) > 0.0
}

fn dist2(a: V3, b: V3) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// Whether a character at `actor` may take cover at `point` from a threat at `p`, as far as the
/// point itself goes: the threat in its wedge, the point more than 250 from the threat and more
/// than 36.25 from the character (who holds it, and the character's last points, are the
/// search's to say)
pub fn cover_accepts(point: &CoverPoint, p: V3, actor: V3) -> bool {
    in_cover_arc(point, p) && dist2(point.at, p) > COVER_FROM_THREAT * COVER_FROM_THREAT
        && dist2(point.at, actor) > COVER_FROM_SELF * COVER_FROM_SELF
}

/// Whether a link's line from `a` to `b` (x, z), its unit normal `n`, comes within `r` of `p`
/// across the floor: `p`'s distance d from the line along the normal is at most `r` and the
/// foot `p - d n` lies within the line's box (on each axis, above its low end and up to its high
/// end); or either end is within `r` of `p`
pub fn link_within(a: [f32; 2], b: [f32; 2], n: [f32; 2], p: [f32; 2], r: f32) -> bool {
    let d = (p[0] - a[0]) * n[0] + (p[1] - a[1]) * n[1];
    let foot = [p[0] - d * n[0], p[1] - d * n[1]];
    let inside = (0..2).all(|k| foot[k] > a[k].min(b[k]) && foot[k] <= a[k].max(b[k]));
    let near = |e: [f32; 2]| (e[0] - p[0]).powi(2) + (e[1] - p[1]).powi(2) <= r * r;
    (d.abs() <= r && inside) || near(a) || near(b)
}

/// What a search for cover is asked: who looks (where it stands, and its area as room and area),
/// the threat `p` it hides from, how far the search may reach, whether it keeps to the areas of
/// its own room, and the last three points it took, which it does not take again
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoverAsk {
    pub actor: V3,
    pub area: (u32, u32),
    pub p: V3,
    pub max: f32,
    pub same_room: bool,
    pub history: [Option<CoverId>; 3],
}

/// Whether a search for cover keeps to its own room: in modes 5, 6 and 7, but not in a panic or a
/// flight (combat states 9 and 10)
pub fn cover_same_room(mode: u8, combat_state: u8) -> bool {
    matches!(mode, 5..=7) && !matches!(combat_state, 9 | 10)
}

/// The room and area under `p`, as the cover search and the threat slots name them (see
/// `Sht::area_of`)
pub fn area_of(sht: &Sht, p: V3) -> Option<(u32, u32)> {
    sht.area_of(p).map(|(r, a)| (r as u32, a as u32))
}

/// The cover point a character takes, the level's `sht` holding the points; `taken` says
/// whether someone alive holds a point. The search goes round by round, the round's reach r
/// being 0, 750, 1500, ... while under `ask.max`: in each, first the character's own area, then
/// (past the first) the area beyond each of its area's links that comes within r of it
/// (`link_within`) and whose ends are no more than 175 apart in height (only areas of its own
/// room when it keeps to its room). In an area it looks at the points of the cells under the
/// square of the character's spot plus and minus r, each cell once in a search, and takes the
/// nearest to the character that the point allows (`cover_accepts`), no one holds and is not one
/// of its last three. The first area with one ends the search.
pub fn find_cover(sht: &Sht, ask: &CoverAsk, taken: impl Fn(CoverId) -> bool) -> Option<CoverId> {
    let (room, area) = (ask.area.0 as usize, ask.area.1 as usize);
    let own = sht.rooms.get(room)?.areas.get(area)?;
    let mut seen = std::collections::HashSet::new();
    let search = |r: f32, (room, area): (usize, usize), seen: &mut std::collections::HashSet<(usize, usize, usize, usize)>| -> Option<CoverId> {
        let a = sht.rooms.get(room)?.areas.get(area)?;
        let (lo, hi) = (a.grid.cell(ask.actor[0] - r, ask.actor[2] - r)?, a.grid.cell(ask.actor[0] + r, ask.actor[2] + r)?);
        let mut best: Option<(f32, CoverId)> = None;
        for i in lo.0..=hi.0 {
            for j in lo.1..=hi.1 {
                if !seen.insert((room, area, i, j)) {
                    continue;
                }
                for &k in a.grid.cover_in(i, j) {
                    let Some(point) = a.cover.get(k as usize) else { continue };
                    let id = (room as u32, area as u32, k);
                    if ask.history.contains(&Some(id)) || !cover_accepts(point, ask.p, ask.actor) || taken(id) {
                        continue;
                    }
                    let d = dist2(point.at, ask.actor);
                    if best.map_or(true, |(b, _)| d < b) {
                        best = Some((d, id));
                    }
                }
            }
        }
        best.map(|(_, id)| id)
    };
    let mut r = 0.0;
    while r < ask.max {
        if let Some(id) = search(r, (room, area), &mut seen) {
            return Some(id);
        }
        if r > 0.0 {
            for link in own.links.iter().filter_map(|&l| sht.links.get(l)) {
                let Some(k) = (0..2).find(|&k| link.ends[k] == (room, area)) else { continue };
                let beyond = link.ends[1 - k];
                if (ask.same_room && beyond.0 != room) || (link.points[0][1] - link.points[1][1]).abs() > COVER_LINK_STEP {
                    continue;
                }
                if !link_within(link.line[0], link.line[1], link.normal, [ask.actor[0], ask.actor[2]], r) {
                    continue;
                }
                if let Some(id) = search(r, beyond, &mut seen) {
                    return Some(id);
                }
            }
        }
        r += COVER_RING;
    }
    None
}

// ---- The heard-threat reaction ----

/// A terrorist team's rules of engagement mode: the original's modes 4 to 7, the terrorists' own
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Investigate,
    Defend,
    Advance,
    TerroristEscort,
}

impl Mode {
    /// The mode of the original's number, none for a mode outside the terrorists' 4 to 7
    pub fn of(number: u8) -> Option<Mode> {
        match number {
            4 => Some(Mode::Investigate),
            5 => Some(Mode::Defend),
            6 => Some(Mode::Advance),
            7 => Some(Mode::TerroristEscort),
            _ => None,
        }
    }

    /// Its number in the original's table of modes
    pub fn number(self) -> u8 {
        match self {
            Mode::Investigate => 4,
            Mode::Defend => 5,
            Mode::Advance => 6,
            Mode::TerroristEscort => 7,
        }
    }
}

/// How fast a team goes about its plan, the rules of engagement's speed word
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pace {
    Cautious,
    #[default]
    Normal,
    Blitz,
}

/// The weight each term of the startle roll is taken at
pub const STARTLE_SHARE: f32 = 0.333;

/// Whether a terrorist startles, `u` a draw from 0 to 100, on the tick its threat awareness rose
/// to `awareness_now` from none or a faint one: a third of 2 (a far threat) or 10 (a near one), a
/// third of 75, 10 or 2 by how alert it was before this tick (Bored, Ready, Alert), and a third of
/// its lack of Self-control (out of 100). Any other awareness never startles.
pub fn startles(u: f32, awareness_now: u8, alert_before: Alertness, self_control: f32) -> bool {
    let b = match awareness_now {
        2 => 2.0,
        3 => 10.0,
        _ => return false,
    };
    let a = match alert_before {
        Alertness::Bored => 75.0,
        Alertness::Ready => 10.0,
        Alertness::Alert => 2.0,
    };
    u <= STARTLE_SHARE * b + STARTLE_SHARE * a + STARTLE_SHARE * (100.0 - self_control)
}

/// A weapon as the startle's motion goes by it: none in its hands, a long arm, or any other
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeaponClass {
    None,
    LongArm,
    Other,
}

impl WeaponClass {
    /// The class of a weapon by its `.wpn` type ("long arm", "compact", "pistol", ...), or of none
    pub fn of(class: Option<&str>) -> WeaponClass {
        match class {
            None => WeaponClass::None,
            Some(c) if c.eq_ignore_ascii_case("long arm") => WeaponClass::LongArm,
            Some(_) => WeaponClass::Other,
        }
    }
}

/// The motion a terrorist startles with: standing, rr_1 with no weapon, rr_2 with a long arm and
/// rr_6 with any other; low (squatting or kneeling) tar_c1 or tar_c2 by a coin; leaning or slouched,
/// rr_6
pub fn startle_motion(standing: bool, posture_lean_or_slouch: bool, weapon: WeaponClass, coin: bool) -> &'static str {
    if posture_lean_or_slouch {
        return "rr_6";
    }
    if !standing {
        return if coin { "tar_c1" } else { "tar_c2" };
    }
    match weapon {
        WeaponClass::None => "rr_1",
        WeaponClass::LongArm => "rr_2",
        WeaponClass::Other => "rr_6",
    }
}

/// Whether a startle with `motion` barks: only the standing ones (rr_1, rr_2, rr_6) do
pub fn startle_barks(motion: &str) -> bool {
    matches!(motion, "rr_1" | "rr_2" | "rr_6")
}

/// Which of the three startle barks a draw `u` (0 to 1) picks, 1 to 3, a third each
pub fn startle_bark(u: f32) -> u32 {
    1 + ((u * 3.0) as u32).min(2)
}

/// The words a `PlaySound` step names, each with the line a terrorist says for it (the file's name
/// without its voice's prefix, see `voice::TerroristVoice::file`); the number of the word is its cue.
/// The first words are a hostage's cues, which no terrorist's voice has a file for: those say nothing.
pub const PLAY_SOUNDS: [(&str, &str); 65] = [
    ("RightBehindYou", ""), ("LeadTheWay", ""), ("AmISafe", ""), ("GetMeOut", ""), ("IllWaitHere", ""), ("IllStayHere", ""),
    ("PleaseDontLeave", ""), ("PleaseDontGo", ""), ("HostageStartle1", ""), ("HostageStartle2", ""), ("HostageScream1", ""),
    ("HostageScream2", ""), ("HostagePanic1", ""), ("HostagePanic2", ""), ("HostagePanic3", ""), ("HostageWound1", ""),
    ("HostageWound2", ""), ("HostageIncap1", ""), ("HostageIncap2", ""),
    ("TerroristYawn1", "ywn1"), ("TerroristYawn2", "ywn2"), ("TerroristCough1", "cgh1"), ("TerroristCough2", "cgh2"),
    ("TerroristStartle1", "strt1"), ("TerroristStartle2", "strt2"), ("TerroristStartle3", "strt3"),
    ("WhatWasThat", "inv1"), ("WhoIsThere", "inv2"), ("Huh", "inv3"), ("Hmmm", "inv4"), ("What", "inv5"),
    ("Intruders", "alrt1"), ("SoundTheAlarm", "alrt2"),
    ("LetsGo", "srch1"), ("ThisWay", "srch2"), ("OverHere", "srch3"), ("WhereAreThey", "srch4"),
    ("Come", "come"), ("Stay", "stay"), ("Hurry", "hurry"),
    ("Excellent", "glt1"), ("OhYeah", "glt2"), ("OneDown", "glt3"), ("Yeah", "ded1"), ("GotHim", "ded2"),
    ("CantTakeIt", "pan1"), ("FallBack", "pan2"), ("RunRun", "pan3"), ("Nooo", "pan4"), ("SmallScream", "pan5"),
    ("ISurrender", "sur1"), ("IGiveUp", "sur2"), ("DontShoot", "sur3"), ("Grenade", "gren1"), ("Run", "gren2"),
    ("TerroristWound1", "wnd1"), ("TerroristWound2", "wnd2"), ("TerroristWound3", "wnd3"),
    ("TerroristIncap1", "inc1"), ("TerroristIncap2", "inc2"), ("TerroristIncap3", "inc3"),
    ("SayGoodbye", "end1"), ("EndOfStory", "end2"), ("YouAskedForIt", "end3"), ("ThisIsIt", "end4"),
];

/// The files of the hostage cues of a `PlaySound` step (cues 0 to 18, the first of `PLAY_SOUNDS`): the template of each, whose
/// second letter is the speaker's voice (`voice::TerroristVoice::hostage_file`). A terrorist who says one says it in a hostage's
/// words with his own voice's letter.
pub const HOSTAGE_CUES: [&str; 19] = [
    "hxh_esc1", "hxh_esc2", "hx_esc1", "hx_esc2", "hxh_sty1", "hxh_sty2", "hx_sty1", "hx_sty2", "hx_strt1", "hx_strt2",
    "hx_scrm1", "hx_scrm2", "hx_pan1", "hx_pan2", "hx_pan3", "hx_wnd1", "hx_wnd2", "hx_inc1", "hx_inc2",
];

/// The line a man says as he nudges a body with his foot (`animation_motion`), by a draw `u` from 0 to 1: one of
/// three, below a third, below two thirds, else
pub fn nudge_bark(u: f32) -> &'static str {
    if u < 0.33 {
        "glt1"
    } else if u < 0.67 {
        "glt2"
    } else {
        "glt3"
    }
}

/// The motions the `PlayAnimation` steps play, to load
pub fn animation_motion_names() -> impl Iterator<Item = &'static str> {
    ANIMATION_MOTIONS.iter().flat_map(|&(_, motions)| motions.iter().copied()).chain(std::iter::once("rr_4"))
}

/// The death reactions a `KillSelf` step names, each at its number (the word is matched in any case;
/// a word the table lacks is the first)
pub const KILL_SELF_WOUNDS: [&str; 12] = [
    "BulletToHeadFront", "BulletToHeadBack", "BulletToHeadLeftSide", "BulletToHeadRightSide",
    "BulletToChestFront", "BulletToChestBack", "BulletToChestLeftSide", "BulletToChestRightSide",
    "ExplosionToChestFront", "ExplosionToChestBack", "ExplosionToChestLeftSide", "ExplosionToChestRightSide",
];

/// Which of `KILL_SELF_WOUNDS` a `KillSelf` word is
pub fn kill_self_wound(word: &str) -> u8 {
    KILL_SELF_WOUNDS.iter().position(|w| w.eq_ignore_ascii_case(word)).unwrap_or(0) as u8
}

/// The 86 words a `PlayAnimation` step names, in runs of consecutive input actions, each
/// run with the action of its first name (the trailing '.' is part of five of them)
pub const ANIMATION_NAMES: [(u8, &[&str]); 5] = [
    (0x46, &[
        "GenericStartle", "ReactGunButtToBackCaptive", "ReactGunButtToFrontCaptive", "ReactFrontalHitToHeadKneeling",
        "ReactBackHitToHeadKneeling"
    ]),
    (0x4c, &[
        "ReactQuickPhoneCallUpright", "ReactNudgingBodyWithFootUpright", "ReactCheckingBodyWithHandUpright"
    ]),
    (0x54, &[
        "TerroristHandGesture1", "TerroristHandGesture2", "TerroristHandGesture3", "TerroristHandGesture4"
    ]),
    (0x65, &[
        "HostageUprightToKneel.", "HostageKneelingToUpright.", "HostageWeightShiftIdleWhileKneeling",
        "HostageIdleUpright1.", "HostageIdleUpright2.", "HostageIdleUpright3.", "TeamMemberHandGesture1",
        "TeamMemberHandGesture2", "TeamMemberHandGesture3", "TeamMemberHandGesture4", "TeamMemberHandGesture5",
        "TeamMemberHandGesture6", "TeamMemberHandGesture7", "TeamMemberHandGesture8", "TeamMemberHandGesture9",
        "TeamMemberHandGesture10", "TeamMemberHandGesture11", "TeamMemberHandGesture12", "TeamMemberIdle1(body)",
        "TeamMemberIdle2(body)", "TeamMemberIdle3(body)", "TeamMemberIdle4(body)", "TeamMemberIdle5(body)",
        "TeamMemberIdle6(body)", "TeamMemberIdle7(body)", "TeamMemberIdle8(body)", "TeamMemberIdle1(arms)",
        "TeamMemberIdle2(arms)", "TeamMemberIdle3(arms)", "TeamMemberIdle4(arms)", "TeamMemberIdle5(arms)",
        "TeamMemberIdle6(arms)"
    ]),
    (0x86, &[
        "TeamMemberIdle8(arms)", "TeamMemberIdle9(arms)", "TeamMemberIdle1(head)", "TeamMemberIdle2(head)",
        "TeamMemberIdle3(head)", "TeamMemberIdle4(head)", "TeamMemberIdleCrouched1", "TeamMemberIdleCrouched2",
        "TerroristIdle1", "TerroristIdle2", "TerroristIdle4", "TerroristIdle5", "TerroristIdle6", "TerroristIdle7",
        "TerroristIdle8", "TerroristIdle9", "TerroristIdle10", "TerroristIdle11", "TerroristIdle(cold)1",
        "TerroristIdle(cold)2", "TerroristIdle(cold)3", "TerroristIdle(cold)4", "TerroristIdle(cold)5",
        "TerroristIdle(cold)6", "TerroristIdleAware1", "TerroristIdleAware2", "TerroristIdleAware3",
        "TerroristIdleAware4", "TerroristLightingCigarette(leaning)", "TerroristSmokingCigarette(leaning)",
        "TerroristExtinguishingCigarette(leaning)", "TerroristDrinking(leaning)", "Terrorist/hostageIdle(crouched)1",
        "Terrorist/hostageIdle(crouched)2", "Terrorist/hostageIdle(crouched)3", "HostageIdle(kneeling)1",
        "HostageIdle(kneeling)2", "HostageIdle(kneeling)3", "SandMan", "Salute", "GunButt", "Threaten"
    ]),
];

/// The words a `PlayAnimation` step names, each with the input action it presses
pub fn animations() -> impl Iterator<Item = (&'static str, u8)> {
    ANIMATION_NAMES.iter().flat_map(|&(first, names)| names.iter().enumerate().map(move |(k, &name)| (name, first + k as u8)))
}

/// The input action a `PlayAnimation` word presses: its name must match exactly
pub fn play_animation(word: &str) -> Option<u8> {
    animations().find(|&(name, _)| name == word).map(|(_, id)| id)
}

/// The motion each input action of `ANIMATION_NAMES` plays, but for the startle (`GENERIC_STARTLE`, the posture's own), in
/// the same runs; the motion files that are not in the game (`rag_1`, `rr_8`, `reaction22`, `tmia_5`, `tib_4`,
/// `hst_kneel_shift`) play nothing
pub const ANIMATION_MOTIONS: [(u8, &[&str]); 5] = [
    (0x47, &[
        "hrc_2", "hrk_1", "hrk_2", "rr_3"
    ]),
    (0x4c, &[
        "rr_5", "rr_8", "reaction22"
    ]),
    (0x54, &[
        "rag_1", "rag_2", "rag_3", "rag_4"
    ]),
    (0x65, &[
        "hmt_upkn", "hmt_knup", "hst_kneel_shift", "hiu_1", "hiu_2", "tib_3", "tag_1", "tag_2", "tag_3", "tag_4",
        "tag_5", "tag_6", "tag_7", "tag_8", "tag_9", "tag_10", "tag_11", "tag_12", "tmib_1", "tmib_2", "tmib_3",
        "tmib_4", "tmib_5", "tmib_6", "tmib_7", "tmib_8", "tmia_1", "tmia_2", "tmia_3", "tmia_4", "tmia_5", "tmia_6"
    ]),
    (0x86, &[
        "tmia_8", "tmia_9", "tmih_1", "tmih_2", "tmih_3", "tmih_4", "tmic_1", "tmic_2", "tib_1", "tib_2", "tib_4",
        "tib_5", "tib_6", "tib_7", "tib_8", "tib_9", "tib_10", "tib_11", "tib_c1", "tib_c2", "tib_c3", "tib_c4",
        "tib_c5", "tib_c6", "tia_1", "tia_2", "tia_3", "tia_4", "til_cig1", "til_cig2", "til_cig3", "til_4", "tic_1",
        "tic_2", "tic_3", "hik_1", "hik_2", "hik_3", "sandman", "salute", "gunbut", "threaten"
    ]),
];

/// The motion an input action plays
fn motion_of(id: u8) -> Option<&'static str> {
    ANIMATION_MOTIONS.iter().find_map(|&(first, motions)| motions.get(id.checked_sub(first)? as usize).copied())
}

/// The motion a `PlayAnimation` action plays for a man holding `weapon`: nudging a body with a foot is `rr_4` (which
/// says a line, see `nudge_bark`) with a gun in hand that is not a long arm, else `rr_8`
pub fn animation_motion(id: u8, weapon: WeaponClass) -> Option<&'static str> {
    let motion = motion_of(id)?;
    Some(if motion == "rr_8" && weapon == WeaponClass::Other { "rr_4" } else { motion })
}

/// How long a `PlayAnimation` step waits once its motion starts
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AnimationWait {
    /// Until the motion ends, at most this many seconds from its start; the whole of it where the game has no such motion
    Motion(f32),
    /// This many seconds whatever plays
    Flat(f32),
    /// Until the motion ends, with no limit
    Ends,
    /// One update: the motion plays out on the body while the plan goes on
    Update,
}

/// The most a reaction waits for its motion, and the wait of those that wait a flat time (`animation_wait`)
pub const REACTION_LIMIT: f32 = 4.0;

/// What a `PlayAnimation` action waits for: the reactions (`ReactGunButtToBackCaptive` and the like) for their motion
/// to end, at most `REACTION_LIMIT`; nudging a body with a foot without a gun, and checking one with a hand, a flat
/// `REACTION_LIMIT`; the hand gestures (`rag_1` to `rag_4`) for their motion to end; the rest one update
pub fn animation_wait(id: u8, weapon: WeaponClass) -> AnimationWait {
    match id {
        0x4d if weapon != WeaponClass::Other => AnimationWait::Flat(REACTION_LIMIT),
        0x4e => AnimationWait::Flat(REACTION_LIMIT),
        0x47..=0x4d => AnimationWait::Motion(REACTION_LIMIT),
        0x54..=0x57 => AnimationWait::Ends,
        _ => AnimationWait::Update,
    }
}

/// The input action `PlayAnimation GenericStartle` presses: the startle
pub const GENERIC_STARTLE: u8 = 0x46;

/// The motions a terrorist startles and glances with, to load
pub const GESTURE_MOTIONS: [&str; 12] = ["rr_1", "rr_2", "rr_6", "tar_c1", "tar_c2", "tar_u1", "tar_u2", "tia_2", "tia_3", "tia_4", "tib_1", "tic_3"];

// ---- Stun ----

/// What stuns a man: a bullet (and, in older recordings, a blast), a flash, or a blast near him
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StunSource {
    #[default]
    Blast,
    Flash,
    /// A blast's own stun, with a flash's times (`Sim::blast_senses`)
    NearBlast,
}

/// How long a stun of `level` (1 stunned, 2 dazed) from `source` lasts before it drops a level, in
/// seconds of game time: a blast 0.2 stunned, 0.4 dazed; a flash 3.0 stunned, 2.0 dazed. A dazed
/// one that runs out is stunned for the stunned time after, so a flash's daze is 5.0 in all, a
/// blast's 0.6.
pub fn stun_length(source: StunSource, level: u8) -> f32 {
    match (source, level) {
        (_, 0) => 0.0,
        (StunSource::Blast, 1) => 0.2,
        (StunSource::Blast, _) => 0.4,
        (StunSource::Flash | StunSource::NearBlast, 1) => 3.0,
        (StunSource::Flash | StunSource::NearBlast, _) => 2.0,
    }
}

/// The motions an operative a flash or a blast stuns plays, standing and low
pub const OPERATIVE_STUN_MOTIONS: [&str; 2] = ["tmar_u", "tmar_c"];

/// How long an operative a strong flash reached stays stunned: the strong level is cut to the
/// stunned one for them, and it lasts this long (the weak level is cut to nothing)
pub const OPERATIVE_STUN_SECONDS: f32 = 1.0;

/// How many times as wide a stunned or dazed terrorist's spread is (it stacks with a wounded one's)
pub const STUN_SPREAD: f32 = 8.0;

/// How much of its sight a stunned or dazed terrorist keeps
pub const STUN_SIGHT: f32 = 0.8;

/// The motion a terrorist plays when a flash stuns (`level` 1) or dazes (2) it, standing or low
pub fn stun_motion(level: u8, low: bool) -> &'static str {
    match (level, low) {
        (1, false) => "tar_u1",
        (1, true) => "tar_c1",
        (_, false) => "tar_u2",
        (_, true) => "tar_c2",
    }
}

// ---- Barks ----

/// How far from a character's eye a grenade may be, at most, for it to notice it, whatever it
/// sees: the original's cap on the distance
pub const GRENADE_NOTICE_REACH: f32 = 1000.0;

/// The shout a terrorist gives when its own perception this tick raises its team's alertness
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertCry {
    /// Ready: "what was that", one of five lines, a fifth each
    Suspicious,
    /// Alert: the mission's one call to arms ("Intruders", "Sound the alarm"), a coin between two
    Alarm,
}

/// Which shout, if any, a terrorist gives when its own tick takes its alertness from `before` to
/// `after`. Becoming Alert gives the alarm, only from a defending team's terrorist and only when no
/// one has called it yet this mission (`alarm_called`); becoming Ready, the suspicious line. One
/// raised by a teammate says nothing (its own tick finds it raised already).
pub fn alert_cry(before: Alertness, after: Alertness, mode: Mode, alarm_called: bool) -> Option<AlertCry> {
    match after {
        Alertness::Alert if before != Alertness::Alert => (mode == Mode::Defend && !alarm_called).then_some(AlertCry::Alarm),
        Alertness::Ready if before != Alertness::Ready => Some(AlertCry::Suspicious),
        _ => None,
    }
}

/// Whether a terrorist who has just shot an operative down taunts him, and with which of his two
/// lines: half the time (`u` below 0.5), then a coin
pub fn kill_taunt(u: f32, coin: f32) -> Option<usize> {
    (u < 0.5).then_some(coin_line(coin))
}

/// Which of two lines a coin `u` (0 to 1) picks: the first below 0.5
pub fn coin_line(u: f32) -> usize {
    usize::from(u >= 0.5)
}

/// How long a terrorist's look toward a sound lasts from the sound, in seconds, by its mode: 4.0
/// defending, 3.8 investigating outside its zones, 2.0 advancing or escorting. Investigating
/// inside its zones it does not look.
pub fn look_life(mode: Mode, in_zone: bool) -> Option<f32> {
    match mode {
        Mode::Defend => Some(4.0),
        Mode::Investigate if !in_zone => Some(3.8),
        Mode::Investigate => None,
        Mode::Advance | Mode::TerroristEscort => Some(LOOK_SHORT),
    }
}

/// The life of the short look: advancing or escorting, and a holder's look at a fresh sound
pub const LOOK_SHORT: f32 = 2.0;

/// Whether a look stamped at `stamp` (when the sound was heard) with `life` seconds is over at
/// `now`, `delay_left` seconds of its turn delay still to count down
pub fn look_done(now: f32, stamp: f32, life: f32, delay_left: f32) -> bool {
    now - stamp > life + delay_left
}

/// What a terrorist with no target does about the threat it knows best of
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Next {
    Nothing,
    /// Look toward it, for this many seconds from the sound
    Look(f32),
    /// Its team takes cover from it
    GoToSound,
    /// Walk there to see (the threat is cleared from its memory)
    Investigate,
}

/// The reaction to a remembered threat of `level` (1 to 4) by the team's `mode` and `pace`:
/// whether its plan has a step to go on to, whether the threat is in one of the team's zones,
/// whether it is the team's first (its brain), and whether it is looking already, in its pause
/// after a look, or sitting.
/// - Investigate: the team's brain goes to see a threat in its zones; outside them it looks
///   3.8 s, unless looking, paused or sitting.
/// - Defend: a threat of level 3 or 4 sends the team to cover at once; else a 4 s look, or, when
///   it may not look, cover.
/// - Advance: as Defend with a 2 s look, but at Normal or Blitz its plan comes first: with a step
///   left of it it does nothing (`advance_waits`, as the original has it); without the rule it
///   does nothing only with nothing left of its plan.
/// - TerroristEscort: level 4 sends it to cover; else a 2 s look, never cover.
#[allow(clippy::too_many_arguments)]
pub fn reaction(mode: Mode, pace: Pace, level: u8, has_next_step: bool, in_zone: bool, team_brain: bool, looking: bool, paused: bool, sitting: bool, advance_waits: bool) -> Next {
    let may_look = !looking && !paused && !sitting;
    let look = Next::Look(look_life(mode, false).unwrap_or(LOOK_SHORT));
    match mode {
        Mode::Investigate if in_zone => {
            if team_brain { Next::Investigate } else { Next::Nothing }
        }
        Mode::Investigate if may_look => look,
        Mode::Investigate => Next::Nothing,
        Mode::Defend if level >= 3 => Next::GoToSound,
        Mode::Defend if may_look => look,
        Mode::Defend => Next::GoToSound,
        Mode::Advance if pace != Pace::Cautious && has_next_step == advance_waits => Next::Nothing,
        Mode::Advance if level >= 3 => Next::GoToSound,
        Mode::Advance if may_look => look,
        Mode::Advance => Next::GoToSound,
        Mode::TerroristEscort if level >= 4 => Next::GoToSound,
        Mode::TerroristEscort if may_look => look,
        Mode::TerroristEscort => Next::Nothing,
    }
}

/// Two remembered threats whose ages are further apart than this, in seconds, are told apart by
/// age alone
pub const RETARGET_AGE_APART: f32 = 4.5;

/// Whether an Investigate step going to see `own` (its copy of the slot, aged as it was when
/// copied) turns to the threat `best` instead: one more than `RETARGET_AGE_APART` fresher does, one
/// more than that older does not; else the higher type, then the higher level, then only a
/// strictly fresher one. All equal: it does not.
/// The best of a character's threat slots, as the original's pick goes: the table walked in order, each slot replacing
/// the best so far when it `retargets` against it, so an earlier slot holds a tie
pub fn best_slot(slots: &[Slot]) -> Option<usize> {
    (0..slots.len()).fold(None, |best, k| match best {
        Some(b) if !retargets(&slots[b], &slots[k]) => Some(b),
        _ => Some(k),
    })
}

pub fn retargets(own: &Slot, best: &Slot) -> bool {
    let d = own.age - best.age;
    if d.abs() > RETARGET_AGE_APART {
        return d > 0.0;
    }
    match (best.ty as u8).cmp(&(own.ty as u8)).then(best.level.cmp(&own.level)) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => d > 0.0,
    }
}

/// How long a terrorist holds its cover at least, in seconds: 2, and 13 times a third each of its
/// pace (1.0 Cautious, 0.55 Normal, 0.1 Blitz), its fear over its Self-control, and its lack of
/// Aggression (stats out of 100). Advancing with a step left of its plan, half that, never under
/// 2. With no Self-control at all the time counts as passed (the original divides by it).
pub fn hold_time(pace: Pace, fear: f32, self_control: f32, aggression: f32, advance_with_next: bool) -> f32 {
    if self_control <= 0.0 {
        return 0.0;
    }
    let speed = match pace {
        Pace::Cautious => 1.0,
        Pace::Normal => 0.55,
        Pace::Blitz => 0.1,
    };
    let t = 2.0 + 13.0 * (STARTLE_SHARE * speed + STARTLE_SHARE * fear / self_control + STARTLE_SHARE * (1.0 - aggression / 100.0));
    if advance_with_next { (t / 2.0).max(2.0) } else { t }
}

/// A holder hands over to a remembered threat within this of it in its own room, or within the
/// second anywhere
pub const HANDOVER_ROOM: f32 = 2000.0;
pub const HANDOVER_NEAR: f32 = 500.0;
/// Further than this from its cover point, a holder crouches
pub const HOLD_CROUCH_FAR: f32 = 60.0;
/// Within this of its cover point, a character that took cover is there
pub const COVER_ARRIVE: f32 = 40.0;
/// A holder glances round every draw from this many to this many seconds
pub const HOLD_GLANCE: (f32, f32) = (2.0, 7.0);

/// What a holder does next
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HoldNext {
    Keep,
    /// A short look at a sound heard this tick, at that point
    Look(V3),
    /// Its hold is over: it stands and its plan goes on
    Done,
    /// It goes after the remembered threat in this slot
    Handover(usize),
}

/// A holder's tick, `elapsed` seconds into a hold of at least `t`. Before `t`, a sound heard this
/// tick (`fresh`, its point) gets a short look unless it is in its pause after a look. From `t` on:
/// advancing with a step left of its plan, it is done; a remembered threat near it (`near_slot`,
/// see `handover_slot`) is handed over to; anything else remembered keeps it holding; else done.
pub fn hold_tick(elapsed: f32, t: f32, fresh: Option<V3>, paused: bool, advance_with_next: bool, remembered: bool, near_slot: Option<usize>) -> HoldNext {
    if elapsed < t {
        return match fresh {
            Some(at) if !paused => HoldNext::Look(at),
            _ => HoldNext::Keep,
        };
    }
    if advance_with_next {
        return HoldNext::Done;
    }
    match near_slot {
        Some(k) => HoldNext::Handover(k),
        None if remembered => HoldNext::Keep,
        None => HoldNext::Done,
    }
}

/// The remembered threat a holder at `me`, in the room `my_room` (by the level's areas), hands over
/// to: any slot within 2000 whose area is in its own room, or within 500; the newest, then the
/// nearest
pub fn handover_slot(slots: &[Option<Slot>], me: V3, my_room: Option<u32>) -> Option<usize> {
    let near = |s: &Slot| {
        let d2 = dist2(s.at, me);
        (my_room.is_some() && s.area.map(|a| a.0) == my_room && d2 < HANDOVER_ROOM * HANDOVER_ROOM) || d2 < HANDOVER_NEAR * HANDOVER_NEAR
    };
    slots.iter().enumerate()
        .filter_map(|(k, s)| s.filter(near).map(|s| (k, s)))
        .min_by(|a, b| a.1.age.total_cmp(&b.1.age).then(dist2(a.1.at, me).total_cmp(&dist2(b.1.at, me))))
        .map(|(k, _)| k)
}

/// The classes of character the near miss tells apart: a bullet of one class passing a body of
/// another
pub const CLASS_OPERATIVE: u8 = 3;
pub const CLASS_TERRORIST: u8 = 23;
pub const CLASS_HOSTAGE: u8 = 24;
/// How near a bullet's line must pass a body's upright axis to be a near miss
pub const NEAR_MISS: f32 = 100.0;

/// Whether a bullet fired from `ray_from` along the unit `ray_dir` is a near miss on a body standing
/// on the upright line through `body_axis`: a bullet of another class than the body's, the body
/// ahead of where the ray starts and short of what it struck first (`hit_at`, its distance along
/// the ray, none when nothing), and the ray's line within 100 of the body's upright line (the
/// caller leaves out the body it hit)
pub fn near_miss(ray_from: V3, ray_dir: V3, hit_at: Option<f32>, body_axis: V3, shooter_class: u8, body_class: u8) -> bool {
    if shooter_class == body_class {
        return false;
    }
    let (dx, dz) = (body_axis[0] - ray_from[0], body_axis[2] - ray_from[2]);
    let flat = ray_dir[0] * ray_dir[0] + ray_dir[2] * ray_dir[2];
    // Along the ray to where it passes the upright line nearest, and how far from it
    let (along, d2) = if flat < 1e-9 {
        (dx * ray_dir[0] + (body_axis[1] - ray_from[1]) * ray_dir[1] + dz * ray_dir[2], dx * dx + dz * dz)
    } else {
        let along = (dx * ray_dir[0] + dz * ray_dir[2]) / flat;
        let across = dx * ray_dir[2] - dz * ray_dir[0];
        (along, across * across / flat)
    };
    along > 0.0 && hit_at.is_none_or(|h| along <= h) && d2 < NEAR_MISS * NEAR_MISS
}

/// Where a terrorist's bullet, fired from `start` and ended at `end` (what it struck, or the
/// nearest wall), passes the upright line through `body_axis` when that is a near miss on a
/// body of an operative (`near_miss`, so the body is short of where the bullet ended and a bullet
/// that struck it is no near miss): the point on its path nearest the line. Used for the whiz.
pub fn near_miss_point(start: V3, end: V3, body_axis: V3) -> Option<V3> {
    let d = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len < 1e-3 {
        return None;
    }
    let dir = d.map(|c| c / len);
    if !near_miss(start, dir, Some(len), body_axis, CLASS_TERRORIST, CLASS_OPERATIVE) {
        return None;
    }
    let flat = dir[0] * dir[0] + dir[2] * dir[2];
    let along = if flat < 1e-9 { (body_axis[1] - start[1]) * dir[1] } else { ((body_axis[0] - start[0]) * dir[0] + (body_axis[2] - start[2]) * dir[2]) / flat };
    Some([start[0] + dir[0] * along, start[1] + dir[1] * along, start[2] + dir[2] * along])
}

/// What a near miss has a terrorist do, by its team's mode and pace and whether its plan has a step
/// left: take cover from where it stands, with a hold after (`Some(true)`) or without
/// (`Some(false)`), or nothing. Investigating, and advancing at Cautious: cover, no hold. Defending
/// and escorting: cover and a hold. Advancing at Normal or Blitz: as defending with a step left of
/// its plan, else nothing.
pub fn near_miss_cover(mode: Mode, pace: Pace, has_next_step: bool) -> Option<bool> {
    match mode {
        Mode::Investigate => Some(false),
        Mode::Advance if pace == Pace::Cautious => Some(false),
        Mode::Advance if !has_next_step => None,
        Mode::Advance | Mode::Defend | Mode::TerroristEscort => Some(true),
    }
}

/// The glance a character plays: Bored, tia_2 standing and tic_3 crouched; Ready or Alert,
/// standing, tib_1, tia_3 or tia_4 by the draw `u` (0 to 1) at 40, 52 and 8 in 100, crouched
/// tic_3. Its facing stays put.
pub fn look_around_motion(alert: Alertness, crouched: bool, u: f32) -> &'static str {
    match (alert, crouched) {
        (_, true) => "tic_3",
        (Alertness::Bored, false) => "tia_2",
        _ if u < 0.4 => "tib_1",
        _ if u < 0.92 => "tia_3",
        _ => "tia_4",
    }
}

/// Whether `motion` is one of the looks `look_around_motion` gives
pub fn is_look_around(motion: &str) -> bool {
    matches!(motion, "tic_3" | "tia_2" | "tib_1" | "tia_3" | "tia_4")
}

/// Going to see a threat: it tests its line to it every this many seconds, and is there within the
/// second or in sight; then it waits the third
pub const INVESTIGATE_LINE_EVERY: f32 = 1.0;
pub const INVESTIGATE_NEAR: f32 = 200.0;
pub const INVESTIGATE_WAIT: f32 = 4.0;
/// While waiting, its first glance comes after a draw from the first range, then every draw from
/// the second, in seconds
pub const WAIT_GLANCE_FIRST: (f32, f32) = (0.0, 3.0);
pub const WAIT_GLANCE: (f32, f32) = (3.0, 15.0);

/// Fighting from cover: how far aside it peeks, the timers its peek goes by, and its wait between
/// peeks, in seconds
pub const PEEK: f32 = 150.0;
pub const PEEK_LONG: f32 = 4.0;
pub const PEEK_SHORT: f32 = 2.0;
pub const PEEK_WAIT: f32 = 1.0;
/// Going after a threat in the open: it runs while this far or more from it with a step left of its
/// plan, or for its first seconds; then looks, waiting at most the last
pub const ENGAGE_NEAR: f32 = 200.0;
pub const ENGAGE_RUN: f32 = 3.0;
pub const ENGAGE_MAX: f32 = 15.0;

/// The two places a character in cover at `point` peeks out to: `PEEK` to the left and to the
/// right of the middle of the wedge it covers, across the floor, the left first
pub fn peek_spots(point: &CoverPoint) -> [V3; 2] {
    let unit = |d: [f32; 2]| {
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-6);
        [d[0] / l, d[1] / l]
    };
    let (a, b) = (unit(point.d1), unit(point.d2));
    let mid = unit([a[0] + b[0], a[1] + b[1]]);
    // Left of the middle, turning from it as the wedge turns from its first edge to its second
    let left = [-mid[1], mid[0]];
    let at = point.at;
    [[at[0] + left[0] * PEEK, at[1], at[2] + left[1] * PEEK], [at[0] - left[0] * PEEK, at[1], at[2] - left[1] * PEEK]]
}

/// Where a character fighting from cover is in its peek
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Peek {
    /// About to look for a side to peek out to
    Start,
    /// Stepping out to the peek spot
    Out(V3),
    /// Looking, out at its peek spot, since
    Look(V3),
    /// Stepping back to its point
    Back(V3),
    /// Waiting behind its point until
    Wait(f32),
}

/// What a peek does next: still `Peek` where it is, or with no side to peek out to, go after the
/// threat in the open (`None`)
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PeekNext {
    Go(Peek),
    InTheOpen,
}

/// The two places a character at `feet` in cover at `point` peeks out to, under the walk sweep's
/// rule of version 102: `PEEK` either side of its feet across the middle of the wedge the point
/// covers (its two edges added and made a unit step, `m`), at the feet's height: first the feet
/// plus `PEEK` times (m.z, -m.x), then the feet minus that
pub fn peek_spots_from(point: &CoverPoint, feet: V3) -> [V3; 2] {
    let [dx, dz] = wedge_middle(point);
    [[feet[0] + PEEK * dz, feet[1], feet[2] - PEEK * dx], [feet[0] - PEEK * dz, feet[1], feet[2] + PEEK * dx]]
}

/// The middle of the wedge a cover point covers, under the walk sweep's rule of version 102: its two
/// edges added, as a unit step across the floor (x, z)
pub fn wedge_middle(point: &CoverPoint) -> [f32; 2] {
    let (x, z) = (point.d1[0] + point.d2[0], point.d1[1] + point.d2[1]);
    let l = (x * x + z * z).sqrt().max(1e-6);
    [x / l, z / l]
}

/// How much narrower than a character's radius a peek's side sweeps are, under the walk sweep's rule
/// of version 102
pub const PEEK_SWEEP: f32 = 0.9;

/// One tick of a peek from cover at `point`, `timer` seconds since the peek began: from the start,
/// the first clear one of its two side `spots` (`clear`, in their order); none clear, it goes after
/// the threat in the open. Out at its spot (within 36.25), or after 4 s, it looks; after a look (`looking` no more, or
/// 2 s), it steps back; back at its point (or after 4 s) it waits 1 s and peeks again.
pub fn peek_tick(peek: Peek, point: &CoverPoint, spots: [V3; 2], me: V3, now: f32, timer: f32, looking: bool, clear: impl Fn(V3) -> bool) -> PeekNext {
    let near = |p: V3, r: f32| (p[0] - me[0]).powi(2) + (p[2] - me[2]).powi(2) <= r * r;
    PeekNext::Go(match peek {
        Peek::Start => match spots.into_iter().find(|&s| clear(s)) {
            Some(s) => Peek::Out(s),
            None => return PeekNext::InTheOpen,
        },
        Peek::Out(s) if near(s, COVER_FROM_SELF) || timer > PEEK_LONG => Peek::Look(s),
        Peek::Look(s) if !looking || timer > PEEK_SHORT => Peek::Back(s),
        Peek::Back(_) if near(point.at, COVER_FROM_SELF) || timer > PEEK_LONG => Peek::Wait(now + PEEK_WAIT),
        Peek::Wait(until) if now >= until => Peek::Start,
        other => other,
    })
}

/// The cover point a search found, by its room, area and place in the area's list
pub fn cover_point(sht: &Sht, id: CoverId) -> Option<&CoverPoint> {
    sht.rooms.get(id.0 as usize)?.areas.get(id.1 as usize)?.cover.get(id.2 as usize)
}

/// A cover search gives up a run it has not finished in this many seconds
pub const COVER_LIFE: f32 = 10.0;
/// At the point (or with none found), a character waits this long before its next step
pub const COVER_WAIT: f32 = 2.0;

// ---- Panic ----

/// A panic that has run this many seconds ends at a near miss. The fear check's panic counts from
/// the game's start, so a near miss ends it once the game is that old.
pub const PANIC_NEAR_MISS: f32 = 4.0;

/// The panic levels: at 1 it takes cover from where it stands, at 2 it runs to the level's panic
/// point
pub const PANIC_COVER: u8 = 1;
pub const PANIC_RUN: u8 = 2;

/// The panic level a fear level comes to: none below 10, 1 from 10, 2 from 25; from 50 the
/// character gives up instead (`fear_band`)
pub fn panic_level(level: i32) -> Option<u8> {
    match fear_band(level) {
        FearBand::Panic => Some(PANIC_COVER),
        FearBand::PanicHard => Some(PANIC_RUN),
        FearBand::Calm | FearBand::Surrender => None,
    }
}

/// The level's one panic point, which every terrorist panicking at level 2 runs to: the first
/// cover point of the first area holding any, of the second room of the level's `.sht`. None
/// when that room has none (the panic is then taken as level 1).
pub fn panic_point(sht: &Sht) -> Option<V3> {
    sht.rooms.get(1)?.areas.iter().find(|a| !a.cover.is_empty()).map(|a| a.cover[0].at)
}

// ---- Patrols ----

/// An area patrol visits at most this many of its area's path points
pub const PATROL_VISITS: usize = 4;
/// An area patrol walks on to a point at least this far from where it stands
pub const PATROL_APART: f32 = 200.0;
/// The wait before a patrol's walk when the way there is clear, in seconds; its glances come as
/// a wait's do (`WAIT_GLANCE_FIRST`, then `WAIT_GLANCE`)
pub const PATROL_WAIT: f32 = 2.5;

/// A start among `n` drawn by `u` (0 to 1): 0 to n - 1
pub fn draw_start(n: usize, u: f32) -> usize {
    ((u * n as f32) as usize).min(n.saturating_sub(1))
}

/// The `n` things in the order taken from `start`, going round
pub fn round_from(n: usize, start: usize) -> impl Iterator<Item = usize> {
    (0..n).map(move |k| (start + k) % n.max(1))
}

/// The areas of a room a room patrol pushes an area patrol for, in the order pushed (so the last
/// runs first): round from `start`, every area but the one it stands in (`own`), then that one
pub fn room_patrol_order(areas: usize, start: usize, own: Option<usize>) -> Vec<usize> {
    round_from(areas, start).filter(|&k| Some(k) != own).chain(own.filter(|&k| k < areas)).collect()
}

/// How many of its area's `points` an area patrol visits
pub fn patrol_visits(points: usize) -> usize {
    points.min(PATROL_VISITS)
}

/// The next point an area patrol walks to, standing at `me`: round from `start`, the first of its
/// area's `points` at least `PATROL_APART` from it and not one of its `last` three; none when no
/// point is
pub fn next_patrol_point(points: &[V3], me: V3, start: usize, last: &[Option<u32>; 3]) -> Option<usize> {
    round_from(points.len(), start).find(|&k| dist2(points[k], me) >= PATROL_APART * PATROL_APART && !last.contains(&Some(k as u32)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_patrol_pushes_its_own_area_last_and_the_rest_round_from_its_start() {
        assert_eq!(room_patrol_order(4, 2, Some(3)), [2, 0, 1, 3]);
        assert_eq!(room_patrol_order(4, 3, None), [3, 0, 1, 2]);
        assert_eq!(room_patrol_order(1, 0, Some(0)), [0]);
        assert!(room_patrol_order(0, 0, None).is_empty());
        assert_eq!(draw_start(5, 0.0), 0);
        assert_eq!(draw_start(5, 0.999), 4);
        assert_eq!(draw_start(5, 1.0), 4);
    }

    #[test]
    fn the_next_patrol_point_is_200_away_and_not_one_of_the_last_three() {
        let points: Vec<V3> = (0..6).map(|k| [100.0 * k as f32, 0.0, 0.0]).collect();
        // From 0 round from point 1: 1 is too near, 2 is the first 200 away
        assert_eq!(next_patrol_point(&points, [0.0, 0.0, 0.0], 1, &[None; 3]), Some(2));
        // Unless it was one of the last three
        assert_eq!(next_patrol_point(&points, [0.0, 0.0, 0.0], 1, &[Some(2), Some(3), None]), Some(4));
        // Round past the end
        assert_eq!(next_patrol_point(&points, [500.0, 0.0, 0.0], 4, &[None; 3]), Some(0));
        // Height counts
        assert_eq!(next_patrol_point(&points, [100.0, 200.0, 0.0], 1, &[None; 3]), Some(1));
        // None far enough
        assert_eq!(next_patrol_point(&points[..2], [0.0, 0.0, 0.0], 0, &[None; 3]), None);
        assert_eq!((patrol_visits(2), patrol_visits(9)), (2, 4));
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn the_reaction_delay_follows_skill_and_alertness() {
        assert!(close(reaction_delay(100.0, Alertness::Alert), 0.2));
        assert!(close(reaction_delay(50.0, Alertness::Ready), 1.1));
        assert!(close(reaction_delay(0.0, Alertness::Bored), 1.1));
        assert!(close(reaction_delay(50.0, Alertness::Alert), 0.65));
        // Bored adds a quarter of the 0.9
        assert!(close(reaction_delay(100.0, Alertness::Bored), 0.425));
    }

    #[test]
    fn the_delay_stays_in_its_window_for_any_skill_from_0_to_100() {
        for skill in [0.0, 25.0, 50.0, 75.0, 100.0] {
            for alert in [Alertness::Bored, Alertness::Ready, Alertness::Alert] {
                let d = reaction_delay(skill, alert);
                assert!((0.2 - 1e-4..=1.1 + 1e-4).contains(&d), "{skill} {alert:?} {d}");
            }
        }
    }

    #[test]
    fn a_zoomed_view_aims_by_sniper() {
        assert!(close(aim_skill(40.0, 90.0, 1.0), 40.0));
        assert!(close(aim_skill(40.0, 90.0, 3.0), 40.0));
        assert!(close(aim_skill(40.0, 90.0, 4.5), 65.0));
        assert!(close(aim_skill(40.0, 90.0, 6.0), 90.0));
        assert!(close(aim_skill(40.0, 90.0, 9.0), 90.0));
    }

    #[test]
    fn self_control_narrows_the_fire_tolerance() {
        let (a, l) = fire_tolerance(100.0);
        assert!(close(a, 8.0) && close(l, 0.01));
        let (a, l) = fire_tolerance(0.0);
        assert!(close(a, 15.0) && close(l, 0.15));
    }

    #[test]
    fn the_fire_gate_waits_out_the_delay() {
        assert!(!may_fire_now(1.0, 0.0, 50.0, 0.5, 0.65, true, false));
        assert!(!may_fire_now(1.0, 0.0, 50.0, 0.65, 0.65, true, false));
        assert!(may_fire_now(1.0, 0.0, 50.0, 0.7, 0.65, true, false));
        // Past the cap it fires whatever the delay
        assert!(may_fire_now(1.0, 0.0, 50.0, 1.2, 5.0, true, false));
    }

    #[test]
    fn the_fire_gate_alternates_a_semi_automatic_trigger() {
        assert!(!may_fire_now(1.0, 0.0, 50.0, 1.2, 0.2, false, true));
        assert!(may_fire_now(1.0, 0.0, 50.0, 1.2, 0.2, false, false));
        assert!(may_fire_now(1.0, 0.0, 50.0, 1.2, 0.2, true, true));
    }

    #[test]
    fn the_fire_gate_wants_the_aim_close() {
        // Over the angle tolerance (15 at no self-control) but inside the lateral one
        assert!(may_fire_now(40.0, 0.1, 0.0, 1.2, 0.2, true, false));
        // Over both
        assert!(!may_fire_now(40.0, 0.5, 0.0, 1.2, 0.2, true, false));
        // The far limit holds whatever the lateral share
        assert!(!may_fire_now(181.0, 0.0, 0.0, 1.2, 0.2, true, false));
        assert!(may_fire_now(179.0, 0.0, 0.0, 1.2, 0.2, true, false));
    }

    #[test]
    fn the_spread_scale_is_six_at_no_skill_and_one_at_full() {
        assert!(close(spread_scale(0.0), 6.0));
        assert!(close(spread_scale(65.0), 2.75));
        assert!(close(spread_scale(100.0), 1.0));
    }

    #[test]
    fn the_head_is_aimed_at_only_by_a_good_shot_whose_spread_has_closed() {
        assert!(aims_at_head(75.0, 0.2));
        assert!(aims_at_head(100.0, 0.0));
        // Not below 75, however closed
        assert!(!aims_at_head(74.9, 0.0));
        // Nor while the spread is still closing
        assert!(!aims_at_head(100.0, 0.21));
    }

    #[test]
    fn one_member_seeing_a_terrorist_alerts_the_team() {
        assert_eq!(team_alert(Alertness::Bored, true, false, false, 0.0, 1.0), Alertness::Alert);
        assert_eq!(team_alert(Alertness::Ready, true, true, true, 0.0, 1.0), Alertness::Alert);
        // And an alert team stays so with nothing in sight
        assert_eq!(team_alert(Alertness::Alert, false, false, false, 0.0, 100.0), Alertness::Alert);
    }

    #[test]
    fn a_glimpse_makes_the_team_ready() {
        assert_eq!(team_alert(Alertness::Bored, false, true, false, 0.0, 1.0), Alertness::Ready);
        assert_eq!(team_alert(Alertness::Bored, false, false, true, 0.0, 1.0), Alertness::Ready);
        // It never lowers an alert team
        assert_eq!(team_alert(Alertness::Alert, false, true, false, 0.0, 1.0), Alertness::Alert);
    }

    #[test]
    fn a_ready_team_calms_after_30_seconds() {
        assert_eq!(team_alert(Alertness::Ready, false, false, false, 0.0, 29.0), Alertness::Ready);
        assert_eq!(team_alert(Alertness::Ready, false, false, false, 0.0, 30.5), Alertness::Bored);
        // A glimpse in the meantime keeps it Ready
        assert_eq!(team_alert(Alertness::Ready, false, true, false, 0.0, 31.0), Alertness::Ready);
    }

    #[test]
    fn the_rules_of_engagement_gate_the_trigger() {
        use crate::plan::RoeMode;
        for free in [false, true] {
            assert!(may_fire_roe(RoeMode::Engage, false, free));
            assert!(may_fire_roe(RoeMode::Escort, false, free));
        }
        assert!(!may_fire_roe(RoeMode::SilentEngage, false, false));
        assert!(may_fire_roe(RoeMode::SilentEngage, true, false));
        assert!(may_fire_roe(RoeMode::SilentEngage, false, true));
        assert!(!may_fire_roe(RoeMode::Recon, true, false));
        assert!(may_fire_roe(RoeMode::Recon, false, true));
    }

    #[test]
    fn the_leaders_gait_follows_the_original_table() {
        use crate::plan::{RoeMode, RoeSpeed};
        let table = [
            (RoeMode::Engage, RoeSpeed::Blitz, true, false),
            (RoeMode::Engage, RoeSpeed::Normal, false, false),
            (RoeMode::Engage, RoeSpeed::Cautious, false, false),
            (RoeMode::SilentEngage, RoeSpeed::Blitz, true, false),
            (RoeMode::SilentEngage, RoeSpeed::Normal, false, false),
            (RoeMode::SilentEngage, RoeSpeed::Cautious, false, true),
            (RoeMode::Recon, RoeSpeed::Blitz, true, false),
            (RoeMode::Recon, RoeSpeed::Normal, true, true),
            (RoeMode::Recon, RoeSpeed::Cautious, true, true),
            (RoeMode::Escort, RoeSpeed::Blitz, true, false),
            (RoeMode::Escort, RoeSpeed::Normal, false, false),
            (RoeMode::Escort, RoeSpeed::Cautious, false, false),
        ];
        for (mode, speed, run, crouch) in table {
            assert_eq!(gait_original(mode, speed), (run, crouch), "{mode:?} {speed:?}");
        }
    }

    #[test]
    fn a_look_at_a_sound_comes_after_the_lack_of_assault() {
        assert!(close(look_delay(100.0, 0.5), 0.0));
        assert!(close(look_delay(50.0, 0.0), 0.4) && close(look_delay(50.0, 1.0), 0.6));
        assert!(close(reach_share(Alertness::Bored), 0.6) && close(reach_share(Alertness::Ready), 0.8) && close(reach_share(Alertness::Alert), 1.0));
    }

    // ---- fear ----

    /// Draws that are all `u` (0 to 1)
    fn always(u: f32) -> impl FnMut() -> f32 {
        move || u
    }

    #[test]
    fn a_hit_frightens_a_terrorist_by_5_to_100_and_an_operative_by_5_to_50() {
        for (u, t, o) in [(0.0, 5.0, 5.0), (1.0, 100.0, 50.0), (0.5, 52.5, 27.5)] {
            let mut f = Fear::default();
            terrorist_fear(&mut f, true, 0, 0, 0, false, 50.0, 0.0, &mut always(u));
            assert!(close(f.amount, t), "terrorist {u}: {}", f.amount);
            let mut f = Fear::default();
            operative_fear(&mut f, true, 1, 0, None, 50.0, 0.0, &mut always(u));
            assert!(close(f.amount, o), "operative {u}: {}", f.amount);
        }
    }

    #[test]
    fn a_terrorist_grows_afraid_of_operatives_it_sees_and_calms_alone() {
        // Two operatives seen for a second: up 2 to 4 for each, down 0.25 to 0.75 by itself
        let mut f = Fear { amount: 10.0, ..Fear::default() };
        terrorist_fear(&mut f, false, 2, 0, 0, false, 0.0, 1.0, &mut always(0.0));
        assert!(close(f.amount, 10.0 + 4.0 - 0.25), "{}", f.amount);
        let mut f = Fear { amount: 10.0, ..Fear::default() };
        terrorist_fear(&mut f, false, 2, 0, 0, false, 0.0, 1.0, &mut always(1.0));
        assert!(close(f.amount, 10.0 + 8.0 - 0.75), "{}", f.amount);
        // Alone, it calms 0.25 to 0.75 a second; friends near calm it 1 to 2 a second each
        let mut f = Fear { amount: 10.0, ..Fear::default() };
        terrorist_fear(&mut f, false, 0, 0, 0, false, 0.0, 2.0, &mut always(0.5));
        assert!(close(f.amount, 9.0), "{}", f.amount);
        let mut f = Fear { amount: 10.0, ..Fear::default() };
        terrorist_fear(&mut f, false, 0, 3, 0, false, 0.0, 1.0, &mut always(0.0));
        assert!(close(f.amount, 10.0 - 3.0 - 0.25), "{}", f.amount);
    }

    #[test]
    fn an_operative_calms_by_its_team_and_by_itself() {
        // A team of four for a second: 1 to 3 for each, and 1 to 5 by itself
        let mut f = Fear { amount: 30.0, ..Fear::default() };
        operative_fear(&mut f, false, 4, 0, None, 0.0, 1.0, &mut always(0.0));
        assert!(close(f.amount, 30.0 - 4.0 - 1.0), "{}", f.amount);
        let mut f = Fear { amount: 30.0, ..Fear::default() };
        operative_fear(&mut f, false, 4, 0, None, 0.0, 1.0, &mut always(1.0));
        assert!(close(f.amount, 30.0 - 12.0 - 5.0), "{}", f.amount);
        // Half a second, alone
        let mut f = Fear { amount: 30.0, ..Fear::default() };
        operative_fear(&mut f, false, 1, 0, None, 0.0, 0.5, &mut always(0.5));
        assert!(close(f.amount, 30.0 - 0.5 * (2.0 + 3.0)), "{}", f.amount);
    }

    #[test]
    fn fear_never_falls_below_nothing() {
        let mut f = Fear { amount: 0.5, ..Fear::default() };
        terrorist_fear(&mut f, false, 0, 5, 0, false, 0.0, 1.0, &mut always(1.0));
        assert_eq!(f.amount, 0.0);
        let mut f = Fear { amount: 0.5, ..Fear::default() };
        operative_fear(&mut f, false, 4, 0, None, 0.0, 1.0, &mut always(1.0));
        assert_eq!(f.amount, 0.0);
    }

    #[test]
    fn a_downed_terrorist_in_sight_frightens_by_10_to_50_and_dry_fire_by_5_to_40() {
        // No time passes: only the adds count
        for (u, each, dry) in [(0.0, 10.0, 5.0), (1.0, 50.0, 40.0), (0.5, 30.0, 22.5)] {
            let mut f = Fear::default();
            terrorist_fear(&mut f, false, 0, 0, 2, false, 0.0, 0.0, &mut always(u));
            assert!(close(f.amount, 2.0 * each), "two down, {u}: {}", f.amount);
            let mut f = Fear::default();
            terrorist_fear(&mut f, false, 0, 0, 0, true, 0.0, 0.0, &mut always(u));
            assert!(close(f.amount, dry), "dry fire, {u}: {}", f.amount);
        }
        // Without either, nothing more is drawn than before: three draws for a tick's time
        let mut draws = 0;
        let mut f = Fear::default();
        terrorist_fear(&mut f, false, 1, 1, 0, false, 0.0, 1.0, &mut || { draws += 1; 0.5 });
        assert_eq!(draws, 3);
        let mut draws = 0;
        terrorist_fear(&mut f, true, 1, 1, 2, true, 0.0, 1.0, &mut || { draws += 1; 0.5 });
        assert_eq!(draws, 1 + 2 + 1 + 3);
    }

    #[test]
    fn near_friends_calm_a_terrorist_1_to_2_a_second_each() {
        for (u, each) in [(0.0, 1.0), (1.0, 2.0)] {
            let base = |near| {
                let mut f = Fear { amount: 40.0, ..Fear::default() };
                terrorist_fear(&mut f, false, 0, near, 0, false, 0.0, 1.0, &mut always(u));
                f.amount
            };
            assert!(close(base(0) - base(2), 2.0 * each), "{u}: {} {}", base(0), base(2));
        }
    }

    #[test]
    fn an_operative_is_frightened_0_to_50_by_anyone_downed_and_calmed_by_its_leaders_leadership() {
        // Two down anywhere, no time: 0 to 50 each
        for (u, each) in [(0.0, 0.0), (1.0, 50.0), (0.5, 25.0)] {
            let mut f = Fear::default();
            operative_fear(&mut f, false, 1, 2, None, 0.0, 0.0, &mut always(u));
            assert!(close(f.amount, 2.0 * each), "{u}: {}", f.amount);
        }
        // A second with a leader of Leadership 80: 0.4 to 4 more calm than without one
        for (u, more) in [(0.0, 0.005 * 80.0), (1.0, 0.05 * 80.0)] {
            let calm = |led: Option<f32>| {
                let mut f = Fear { amount: 50.0, ..Fear::default() };
                operative_fear(&mut f, false, 1, 0, led, 0.0, 1.0, &mut always(u));
                f.amount
            };
            assert!(close(calm(None) - calm(Some(80.0)), more), "{u}: {} {}", calm(None), calm(Some(80.0)));
        }
        // Without the leader's term or anyone down, the draws are as before: two
        let mut draws = 0;
        let mut f = Fear::default();
        operative_fear(&mut f, false, 4, 0, None, 0.0, 1.0, &mut || { draws += 1; 0.5 });
        assert_eq!(draws, 2);
    }

    #[test]
    fn the_fear_level_is_the_whole_fear_less_self_control() {
        // As the original keeps it: 58.41 with Self-control 48 is 10
        let mut f = Fear { amount: 58.41, ..Fear::default() };
        terrorist_fear(&mut f, false, 0, 0, 0, false, 48.0, 0.0, &mut always(0.0));
        assert_eq!(f.level, 10);
        // Calm, it is below nothing by its Self-control
        let mut f = Fear::default();
        operative_fear(&mut f, false, 1, 0, None, 90.0, 0.0, &mut always(0.0));
        assert_eq!(f.level, -90);
    }

    #[test]
    fn the_fear_bands_start_at_10_25_and_50() {
        assert_eq!(fear_band(-90), FearBand::Calm);
        assert_eq!(fear_band(9), FearBand::Calm);
        assert_eq!(fear_band(10), FearBand::Panic);
        assert_eq!(fear_band(24), FearBand::Panic);
        assert_eq!(fear_band(25), FearBand::PanicHard);
        assert_eq!(fear_band(49), FearBand::PanicHard);
        assert_eq!(fear_band(50), FearBand::Surrender);
        assert_eq!(fear_band(500), FearBand::Surrender);
    }

    #[test]
    fn a_hit_is_any_loss_of_health_since_the_last_look() {
        let mut f = Fear::default();
        // The first look only notes the health
        assert!(!f.hit_since(100.0));
        assert!(!f.hit_since(100.0));
        assert!(f.hit_since(80.0));
        assert!(!f.hit_since(80.0));
        // Healed (a new life) is no hit
        assert!(!f.hit_since(100.0));
    }

    // ---- the Stealth roll ----

    /// Whole-number draws that are always `n`
    fn whole(n: i32) -> impl FnMut(i32, i32) -> i32 {
        move |lo, hi| n.clamp(lo, hi)
    }

    #[test]
    fn steps_count_down_from_5_to_15_to_each_roll() {
        for n in [5, 9, 15] {
            let mut c = FootCounter::default();
            // The first step on a floor sets the count
            let mut rolls = Vec::new();
            for step in 0..60 {
                if c.plant(Some(3), &mut whole(n)) {
                    rolls.push(step);
                }
            }
            assert_eq!(rolls.first(), Some(&n), "n = {n}: {rolls:?}");
            assert!(rolls.windows(2).all(|w| w[1] - w[0] == n), "n = {n}: {rolls:?}");
            assert_eq!(c.rolls as usize, rolls.len());
        }
    }

    #[test]
    fn the_step_count_is_drawn_from_5_to_15() {
        let mut asked = Vec::new();
        let mut c = FootCounter::default();
        for _ in 0..30 {
            c.plant(Some(1), &mut |lo, hi| { asked.push((lo, hi)); lo });
        }
        assert!(!asked.is_empty() && asked.iter().all(|&r| r == (5, 15)), "{asked:?}");
    }

    #[test]
    fn a_new_floor_sets_the_count_again() {
        let mut c = FootCounter::default();
        let mut rolled = false;
        // Eight steps on one floor, then a new floor each step: the count never runs out
        for _ in 0..8 {
            rolled |= c.plant(Some(1), &mut whole(10));
        }
        for step in 0..40 {
            rolled |= c.plant(Some(2 + step % 2), &mut whole(10));
        }
        assert!(!rolled);
        // A step with no floor under it (a face with no surface) keeps the floor it had
        let mut c = FootCounter::default();
        let mut rolls = 0;
        for step in 0..20 {
            rolls += c.plant(if step % 2 == 0 { Some(1) } else { None }, &mut whole(5)) as u32;
        }
        assert_eq!(rolls, 3, "every 5 steps after the first");
    }

    #[test]
    fn two_textures_of_one_surface_keep_the_count_and_another_surface_sets_it() {
        // The level's surface file: two wood textures, a metal one, and two codes the original
        // counts as one material (concrete)
        let s = crate::stp::Surfaces::parse("a.bmp\tWOD\r\nb.bmp\tWOD\r\nc.bmp\tMET\r\nd.bmp\tSTP\r\ne.bmp\tCON\r\nEnd\r\n");
        let surface = |t: &str| s.material_of(t);
        assert_eq!(surface("a.bmp"), surface("b.bmp"));
        assert_eq!(surface("d.bmp"), surface("e.bmp"));
        assert_ne!(surface("a.bmp"), surface("c.bmp"));
        // Wood, then wood of another texture each step: a roll every 5 steps, as on one texture
        let mut c = FootCounter::default();
        let mut rolls = Vec::new();
        for step in 0..21 {
            if c.plant(surface(if step < 8 || step % 2 == 0 { "a.bmp" } else { "b.bmp" }), &mut whole(5)) {
                rolls.push(step);
            }
        }
        assert_eq!(rolls, vec![5, 10, 15, 20]);
        // Onto metal: the count is set again (to 5, the step before a roll was due)
        assert!(!c.plant(surface("c.bmp"), &mut whole(5)));
        assert_eq!(c.left, 5);
        // Concrete by two codes of one material: no change between them
        let mut c = FootCounter::default();
        let mut rolls = 0;
        for step in 0..20 {
            rolls += c.plant(surface(if step % 2 == 0 { "d.bmp" } else { "e.bmp" }), &mut whole(5)) as u32;
        }
        assert_eq!(rolls, 3);
    }

    #[test]
    fn a_floor_with_no_surface_never_sets_the_count_again() {
        // No surface anywhere (no file, or textures it does not list): the first step starts the
        // count, and it just runs
        let mut c = FootCounter::default();
        let rolls = (0..50).filter(|_| c.plant(None, &mut whole(5))).count();
        assert_eq!(rolls, 9);
        // From a floor with no surface onto one with: no change either
        let mut c = FootCounter::default();
        for _ in 0..3 {
            c.plant(None, &mut whole(5));
        }
        c.plant(Some(2), &mut whole(9));
        assert_eq!(c.left, 2, "counted on, not set again");
        // Between two known surfaces it is
        c.plant(Some(3), &mut whole(9));
        assert_eq!(c.left, 9);
    }

    #[test]
    fn without_steps_no_roll_comes() {
        // Standing still is no step: nothing calls `plant`, and the count waits where it is
        let mut c = FootCounter::default();
        for _ in 0..3 {
            c.plant(Some(1), &mut whole(5));
        }
        let left = c.left;
        assert_eq!(left, 3);
        assert_eq!(c.rolls, 0);
    }

    #[test]
    fn stealth_takes_from_the_roll_and_alertness_and_a_zoom_add_to_it() {
        // 1 to 100 less Stealth: a noise from nothing up
        assert!(makes_noise(50, None, false, 50.0));
        assert!(!makes_noise(49, None, false, 50.0));
        assert!(!makes_noise(100, None, false, 100.5));
        assert!(makes_noise(1, None, false, 0.0));
        // Alert adds 15, Bored takes 10, Ready nothing
        assert!(makes_noise(35, Some(Alertness::Alert), false, 50.0));
        assert!(!makes_noise(34, Some(Alertness::Alert), false, 50.0));
        assert!(!makes_noise(59, Some(Alertness::Bored), false, 50.0));
        assert!(makes_noise(60, Some(Alertness::Bored), false, 50.0));
        assert!(makes_noise(50, Some(Alertness::Ready), false, 50.0) && !makes_noise(49, Some(Alertness::Ready), false, 50.0));
        // A zoomed view adds 20
        assert!(makes_noise(30, None, true, 50.0) && !makes_noise(29, None, true, 50.0));
    }

    // ---- cover ----

    /// A point at (x, z) covering threats to its north (+z): its edges point north-west and
    /// north-east
    fn north(x: f32, z: f32) -> CoverPoint {
        CoverPoint { at: [x, 0.0, z], d1: [-1.0, 1.0], d2: [1.0, 1.0], crouch: false }
    }

    /// An area of `points`, each listed in the cell of its grid that holds it (100-unit cells
    /// over -5000 to 5000), with `links`
    fn area_of_points(points: Vec<CoverPoint>, links: Vec<usize>) -> crate::sht::Area {
        let mut grid = crate::sht::Grid { min: [-5000.0, -5000.0], max: [5000.0, 5000.0], cells: [100, 100], cover: vec![Vec::new(); 10000], walls: Vec::new(), floors: Vec::new() };
        for (k, p) in points.iter().enumerate() {
            let (i, j) = grid.cell(p.at[0], p.at[2]).unwrap();
            grid.cover[i * 100 + j].push(k as u16);
        }
        crate::sht::Area { cover: points, grid, links, ..Default::default() }
    }

    /// A level of rooms, each a list of areas; and links (room, area) to (room, area), each with
    /// its line, its normal, and its ends' heights
    fn cover_sht(rooms: Vec<Vec<crate::sht::Area>>, links: Vec<((usize, usize), (usize, usize), [[f32; 2]; 2], [f32; 2], [f32; 2])>) -> Sht {
        let rooms = rooms.into_iter().map(|areas| crate::sht::Room { areas, ..Default::default() }).collect();
        let links = links.into_iter().map(|(a, b, line, normal, heights)| crate::sht::Link {
            ends: [a, b], nodes: [0, 0], line, normal, points: [[0.0, heights[0], 0.0], [0.0, heights[1], 0.0]], ..Default::default()
        }).collect();
        Sht { rooms, links }
    }

    fn ask(actor: V3, p: V3) -> CoverAsk {
        CoverAsk { actor, area: (0, 0), p, max: COVER_REACH_SOUND, same_room: false, history: [None; 3] }
    }

    #[test]
    fn a_cover_point_covers_threats_inside_the_wedge_of_its_edges() {
        let n = north(0.0, 0.0);
        // Which side of each edge: cross(d1, v) < 0 and cross(d2, v) > 0
        let inside = |p: V3| in_cover_arc(&n, p);
        let cross = |d: [f32; 2], p: V3| d[0] * p[2] - d[1] * p[0];
        for p in [[0.0, 0.0, 500.0], [-300.0, 0.0, 400.0], [300.0, 0.0, 400.0], [0.0, 0.0, -500.0], [600.0, 0.0, 100.0], [-600.0, 0.0, 100.0]] {
            assert_eq!(inside(p), cross(n.d1, p) < 0.0 && cross(n.d2, p) > 0.0, "{p:?}");
        }
        // One wedge, the one between the two edges
        let ins: Vec<bool> = [[0.0, 0.0, 500.0], [0.0, 0.0, -500.0], [600.0, 0.0, 100.0], [-600.0, 0.0, 100.0]].iter().map(|&p| inside(p)).collect();
        assert_eq!(ins.iter().filter(|&&b| b).count(), 1, "{ins:?}");
    }

    #[test]
    fn a_link_is_within_r_by_its_segment_or_an_end() {
        // A slanting link from (0, 0) to (100, 100)
        let (a, b) = ([0.0, 0.0], [100.0, 100.0]);
        let n = [std::f32::consts::FRAC_1_SQRT_2, -std::f32::consts::FRAC_1_SQRT_2];
        // 30 off its middle, along the normal
        let p = [50.0 + 30.0 * n[0], 50.0 + 30.0 * n[1]];
        assert!(link_within(a, b, n, p, 30.5) && !link_within(a, b, n, p, 29.5));
        // On the far side the same
        let q = [50.0 - 30.0 * n[0], 50.0 - 30.0 * n[1]];
        assert!(link_within(a, b, n, q, 30.5) && !link_within(a, b, n, q, 29.5));
        // Past its end along the line: only by the end
        assert!(!link_within(a, b, n, [150.0, 150.0], 70.0) && link_within(a, b, n, [150.0, 150.0], 71.0));
        // A link along x has no width across z: its foot is not above the box's low end, so it
        // is within r only by its ends
        let (a, b, n) = ([0.0, 0.0], [100.0, 0.0], [0.0, 1.0]);
        assert!(!link_within(a, b, n, [50.0, 10.0], 20.0));
        assert!(link_within(a, b, n, [50.0, 10.0], 51.0));
    }

    #[test]
    fn the_first_ring_with_a_point_wins_and_within_it_the_nearest() {
        let threat = [0.0, 0.0, 3000.0];
        let actor = [10.0, 0.0, 10.0];
        // A, 99 off, in the actor's own cell; B, 61 off, in the next cell; C, 500 off; D, in the
        // area beyond the link, 120 off
        let own = area_of_points(vec![north(90.0, 70.0), north(-50.0, 0.0), north(-490.0, 0.0)], vec![0]);
        let beyond = area_of_points(vec![north(100.0, -80.0)], vec![0]);
        let link = ((0, 0), (0, 1), [[0.0, -100.0], [100.0, -100.0]], [0.0, 1.0], [0.0, 0.0]);
        let sht = cover_sht(vec![vec![own, beyond]], vec![link]);
        // The first round looks only in the actor's own cell: A, though B is nearer
        assert_eq!(find_cover(&sht, &ask(actor, threat), |_| false), Some((0, 0, 0)));
        // A held: the next round takes the nearest of its own area's, B; the area beyond is only
        // looked in after its own
        assert_eq!(find_cover(&sht, &ask(actor, threat), |id| id == (0, 0, 0)), Some((0, 0, 1)));
        assert_eq!(find_cover(&sht, &ask(actor, threat), |id| id.2 < 2 && id.1 == 0), Some((0, 0, 2)));
        // With its own area's all held, the area beyond the link
        assert_eq!(find_cover(&sht, &ask(actor, threat), |id| id.1 == 0), Some((0, 1, 0)));
        // A search that may not reach past its first round finds only A
        let near = CoverAsk { max: COVER_RING, ..ask(actor, threat) };
        assert_eq!(find_cover(&sht, &near, |id| id == (0, 0, 0)), None);
        // One that reaches 1500 finds C, 500 off, in its second round; and an area with no grid
        // has none
        let mid = CoverAsk { max: 1500.0, ..ask(actor, threat) };
        assert_eq!(find_cover(&sht, &mid, |id| id.2 < 2 && id.1 == 0), Some((0, 0, 2)));
        let bare = cover_sht(vec![vec![crate::sht::Area { cover: vec![north(90.0, 70.0)], ..Default::default() }]], vec![]);
        assert_eq!(find_cover(&bare, &ask(actor, threat), |_| false), None);
        // An area the level does not have
        assert_eq!(find_cover(&sht, &CoverAsk { area: (3, 0), ..ask(actor, threat) }, |_| false), None);
    }

    #[test]
    fn a_point_taken_or_in_the_history_or_too_near_the_threat_is_refused() {
        let actor = [0.0, 0.0, -100.0];
        let p = [0.0, 0.0, 400.0];
        let one = |point: CoverPoint| cover_sht(vec![vec![area_of_points(vec![point], vec![])]], vec![]);
        let sht = one(north(0.0, 0.0));
        assert_eq!(find_cover(&sht, &ask(actor, p), |_| false), Some((0, 0, 0)));
        // Held by someone alive
        assert_eq!(find_cover(&sht, &ask(actor, p), |_| true), None);
        // One of its last three
        let used = CoverAsk { history: [None, Some((0, 0, 0)), None], ..ask(actor, p) };
        assert_eq!(find_cover(&sht, &used, |_| false), None);
        let other = CoverAsk { history: [Some((0, 0, 1)), Some((1, 0, 0)), Some((0, 1, 0))], ..ask(actor, p) };
        assert_eq!(find_cover(&sht, &other, |_| false), Some((0, 0, 0)));
        // Not more than 250 from the threat, in 3-D
        assert_eq!(find_cover(&sht, &ask(actor, [0.0, 0.0, 250.0]), |_| false), None);
        assert_eq!(find_cover(&sht, &ask(actor, [0.0, 0.0, 251.0]), |_| false), Some((0, 0, 0)));
        assert_eq!(find_cover(&sht, &ask(actor, [0.0, 200.0, 200.0]), |_| false), Some((0, 0, 0)));
        // Not more than 36.25 from the one taking cover
        assert_eq!(find_cover(&sht, &ask([0.0, 0.0, -36.25], p), |_| false), None);
        assert_eq!(find_cover(&sht, &ask([0.0, 0.0, -36.5], p), |_| false), Some((0, 0, 0)));
        // The threat outside its wedge
        assert_eq!(find_cover(&sht, &ask(actor, [0.0, 0.0, -400.0]), |_| false), None);
        assert!(cover_accepts(&north(0.0, 0.0), p, actor) && !cover_accepts(&north(0.0, 0.0), [0.0, 0.0, -400.0], actor));
    }

    #[test]
    fn a_link_whose_ends_differ_by_over_175_is_not_searched() {
        let threat = [0.0, 0.0, 3000.0];
        let actor = [10.0, 0.0, 10.0];
        let level = |heights: [f32; 2], same_room_beyond: bool| {
            let own = area_of_points(vec![], vec![0]);
            let beyond = area_of_points(vec![north(300.0, 0.0)], vec![0]);
            let to = if same_room_beyond { (0, 1) } else { (1, 0) };
            let rooms = if same_room_beyond { vec![vec![own, beyond]] } else { vec![vec![own], vec![beyond]] };
            cover_sht(rooms, vec![((0, 0), to, [[200.0, -50.0], [200.0, 50.0]], [1.0, 0.0], heights)])
        };
        assert_eq!(find_cover(&level([0.0, 175.0], true), &ask(actor, threat), |_| false), Some((0, 1, 0)));
        assert_eq!(find_cover(&level([0.0, 175.5], true), &ask(actor, threat), |_| false), None);
        assert_eq!(find_cover(&level([300.0, 100.0], true), &ask(actor, threat), |_| false), None);
        // Keeping to its own room, the area beyond a link into another room is not searched
        let other = level([0.0, 0.0], false);
        assert_eq!(find_cover(&other, &ask(actor, threat), |_| false), Some((1, 0, 0)));
        assert_eq!(find_cover(&other, &CoverAsk { same_room: true, ..ask(actor, threat) }, |_| false), None);
        assert_eq!(find_cover(&level([0.0, 0.0], true), &CoverAsk { same_room: true, ..ask(actor, threat) }, |_| false), Some((0, 1, 0)));
        // A link out of reach of the round is not searched: a search of only the first round
        // finds nothing beyond
        assert_eq!(find_cover(&level([0.0, 0.0], true), &CoverAsk { max: COVER_RING, ..ask(actor, threat) }, |_| false), None);
    }

    #[test]
    fn a_search_keeps_to_its_room_in_modes_5_to_7_unless_panicking_or_fleeing() {
        assert!(cover_same_room(5, 0) && cover_same_room(6, 3) && cover_same_room(7, 4));
        assert!(!cover_same_room(4, 0) && !cover_same_room(8, 0) && !cover_same_room(6, 9) && !cover_same_room(6, 10));
    }

    // As the original played on cl01, one shot heard by 15 terrorists: eight searched for cover from
    // the shot's point keeping to their rooms (modes 5 to 7, going to the sound). Four ran to a
    // point and held there; four held where they stood: no point, or one within 40, which a
    // character does not walk to.
    #[test]
    fn cover_search_on_cl01_picks_the_points_the_r5_holders_ran_to() {
        let map = std::path::Path::new("data/map/cl01/cl01.map");
        let Ok(level) = crate::map::read(map) else {
            eprintln!("no data: skipped");
            return;
        };
        let sht = crate::sht::read_with_planes(map, &level).unwrap();
        let shot = [27058.4, 33827.0, 32774.0];
        // Where each stood when it searched, and where it held after
        let ran = [
            ([24697.4, 32767.0, 32236.5], [25145.1, 32767.0, 32048.6]),
            ([26716.2, 33336.9, 33404.9], [26815.9, 33336.9, 33397.9]),
            ([26368.1, 32767.0, 33531.8], [26419.7, 32767.0, 33547.3]),
            ([24886.6, 33677.0, 33790.3], [24975.3, 33677.0, 33652.2]),
        ];
        let stayed = [[24568.5, 33336.9, 33442.5], [25872.4, 33677.0, 31876.1], [24849.5, 32767.0, 33177.7], [27187.8, 32767.0, 33288.0]];
        let pick = |at: V3| {
            let area = area_of(&sht, at).unwrap_or_else(|| panic!("no area under {at:?}"));
            let found = find_cover(&sht, &CoverAsk { actor: at, area, p: shot, max: COVER_REACH_SOUND, same_room: true, history: [None; 3] }, |_| false);
            found.map(|(r, a, k)| sht.rooms[r as usize].areas[a as usize].cover[k as usize].at)
        };
        let mut report = Vec::new();
        for (from, held) in ran {
            let got = pick(from);
            let off = got.map(|g| ((g[0] - held[0]).powi(2) + (g[2] - held[2]).powi(2)).sqrt());
            report.push(format!("from {from:?}: {got:?}, {off:?} from where it held"));
            assert!(off.is_some_and(|d| d < 40.0), "{report:?}");
        }
        // None, or one within 40 of it, which it does not move to
        for at in stayed {
            let got = pick(at);
            report.push(format!("stayed at {at:?}: {got:?}"));
            assert!(got.is_none_or(|g| ((g[0] - at[0]).powi(2) + (g[2] - at[2]).powi(2)).sqrt() < 40.0), "{report:?}");
        }
        eprintln!("{report:?}");
    }

    #[test]
    fn a_character_not_engaging_reloads_below_15_percent_or_a_shotgun_below_full() {
        assert!(wants_reload(4, 30, false) && !wants_reload(5, 30, false) && wants_reload(0, 8, false) && !wants_reload(2, 8, false));
        assert!(wants_reload(7, 8, true) && !wants_reload(8, 8, true));
    }

    // ---- Threat slots ----

    fn slot(ty: SlotType, level: u8, who: Option<usize>, at: V3, age: f32) -> Option<Slot> {
        Some(Slot { ty, level, who, at, area: None, age })
    }

    #[test]
    fn threat_awareness_follows_the_slots() {
        let me = [0.0, 0.0, 0.0];
        let one = |s: Option<Slot>| threat_awareness(&[s, None, None, None, None], me);
        assert_eq!(threat_awareness(&[None; SLOTS], me), 0);
        // Seen now, and seen a while ago
        assert_eq!(one(slot(SlotType::Seen, 4, Some(0), [5000.0, 0.0, 0.0], 0.0)), 4);
        assert_eq!(one(slot(SlotType::Seen, 4, Some(0), [5000.0, 0.0, 0.0], 0.1)), 3);
        // Heard: within 2000 (in three dimensions) 3, beyond it 2, whatever the level but 1
        assert_eq!(one(slot(SlotType::Heard, 2, None, [1999.0, 0.0, 0.0], 3.0)), 3);
        assert_eq!(one(slot(SlotType::Heard, 3, None, [2001.0, 0.0, 0.0], 3.0)), 2);
        assert_eq!(one(slot(SlotType::Heard, 2, None, [1500.0, 1500.0, 0.0], 3.0)), 2);
        assert_eq!(one(slot(SlotType::Heard, 1, None, [10.0, 0.0, 0.0], 0.0)), 1);
        // A hint gives its level
        for level in 1..=4 {
            assert_eq!(one(slot(SlotType::Hint, level, None, [10.0, 0.0, 0.0], 0.0)), level);
        }
        // The highest of them, wherever it is in the table
        let table = [slot(SlotType::Heard, 1, None, me, 0.0), None, slot(SlotType::Heard, 2, None, [3000.0, 0.0, 0.0], 1.0), slot(SlotType::Hint, 1, None, me, 0.0), None];
        assert_eq!(threat_awareness(&table, me), 2);
    }

    #[test]
    fn a_full_table_overwrites_its_lowest_level_slot_first_in_order_and_slot_0_when_all_are_4() {
        let at = |k: usize| [k as f32 * 1000.0, 0.0, 0.0];
        let heard = |level: u8, k: usize| slot(SlotType::Heard, level, None, at(k), 1.0);
        let new = [9000.0, 0.0, 9000.0];
        let write = |table: &[Option<Slot>; SLOTS], level: u8| slot_to_write(table, None, SlotType::Heard, level, new, None);
        // An empty slot has level 0, so the first empty one is written first
        assert_eq!(write(&[None; SLOTS], 2), 0);
        assert_eq!(write(&[heard(3, 0), heard(1, 1), None, heard(2, 3), None], 3), 2);
        // A full table: its lowest level, the first of them in order
        assert_eq!(write(&[heard(3, 0), heard(2, 1), heard(3, 2), heard(2, 3), heard(3, 4)], 3), 1);
        assert_eq!(write(&[heard(3, 0), heard(3, 1), heard(1, 2), heard(3, 3), heard(1, 4)], 3), 2);
        // Even a fainter one takes the place of a louder one
        assert_eq!(write(&[heard(3, 0), heard(3, 1), heard(3, 2), heard(3, 3), heard(3, 4)], 1), 0);
        // Only one below 4 is overwritten; all at 4, slot 0
        let seen = |k: usize| slot(SlotType::Seen, 4, Some(k), at(k), 1.0);
        assert_eq!(write(&[seen(0), seen(1), seen(2), seen(3), seen(4)], 2), 0);
        assert_eq!(write(&[seen(0), seen(1), seen(2), heard(3, 3), seen(4)], 2), 3);
    }

    #[test]
    fn a_slot_of_the_same_actor_and_area_within_50_is_refreshed() {
        let p = [1000.0, 0.0, 1000.0];
        let near = [1030.0, 0.0, 1020.0];
        let area = Some((3, 1));
        let fill = |third: Option<Slot>| {
            let mut t = [slot(SlotType::Hint, 1, None, [0.0; 3], 0.5), slot(SlotType::Heard, 1, Some(7), [5000.0; 3], 0.5), None, slot(SlotType::Heard, 1, Some(8), [7000.0; 3], 0.5), slot(SlotType::Heard, 1, None, [9000.0; 3], 0.5)];
            t[2] = third;
            t
        };
        let mine = |ty: SlotType, level: u8, who: Option<usize>| fill(Some(Slot { ty, level, who, at: p, area, age: 2.0 }));
        // The same actor (or none, as a heard shot has) in the same area, within 50 and no
        // higher in type or level: the slot is refreshed, though another is lower
        assert_eq!(slot_to_write(&mine(SlotType::Heard, 2, None), None, SlotType::Heard, 2, near, area), 2);
        assert_eq!(slot_to_write(&mine(SlotType::Heard, 2, Some(4)), Some(4), SlotType::Heard, 3, near, area), 2);
        assert_eq!(slot_to_write(&mine(SlotType::Heard, 2, Some(4)), Some(4), SlotType::Seen, 4, near, area), 2);
        assert!(refreshes(&mine(SlotType::Heard, 2, None)[2].unwrap(), None, SlotType::Heard, 2, near, area));
        // Not so: too far, another actor, another area, a higher level, a higher type; the lowest
        // level is overwritten then (slot 0, the first of the level-1 ones)
        assert_eq!(slot_to_write(&mine(SlotType::Heard, 2, None), None, SlotType::Heard, 2, [1051.0, 0.0, 1000.0], area), 0);
        assert_eq!(slot_to_write(&mine(SlotType::Heard, 2, Some(4)), Some(5), SlotType::Heard, 2, near, area), 0);
        assert_eq!(slot_to_write(&mine(SlotType::Heard, 2, None), None, SlotType::Heard, 2, near, Some((3, 2))), 0);
        assert_eq!(slot_to_write(&mine(SlotType::Heard, 3, None), None, SlotType::Heard, 2, near, area), 0);
        assert_eq!(slot_to_write(&mine(SlotType::Seen, 4, Some(4)), Some(4), SlotType::Heard, 4, near, area), 0);
    }

    #[test]
    fn a_slot_is_forgotten_after_40_seconds_5_at_level_1_15_for_operatives_or_when_its_actor_is_gone() {
        assert_eq!((MEMORY, MEMORY_OPERATIVE, MEMORY_FAINT), (40.0, 15.0, 5.0));
        for level in 2..=4 {
            assert!(!forgotten(40.0, level, false, false) && forgotten(40.01, level, false, false), "level {level}");
            assert!(!forgotten(15.0, level, true, false) && forgotten(15.01, level, true, false), "level {level}");
        }
        for operative in [false, true] {
            assert!(!forgotten(5.0, 1, operative, false) && forgotten(5.01, 1, operative, false));
            // Its actor gone, at once
            assert!(forgotten(0.0, 4, operative, true));
        }
    }

    #[test]
    fn a_ready_team_calms_after_30_seconds_only_with_nothing_remembered() {
        assert!(calms(Alertness::Ready, 30.01, 0));
        assert!(!calms(Alertness::Ready, 30.0, 0));
        // Anything remembered keeps it Ready
        for awareness in 1..=4 {
            assert!(!calms(Alertness::Ready, 100.0, awareness), "{awareness}");
        }
        // Only Ready calms: Alert is for good, and Bored has nowhere to go
        assert!(!calms(Alertness::Alert, 100.0, 0) && !calms(Alertness::Bored, 100.0, 0));
    }

    #[test]
    fn the_startle_odds_follow_awareness_alert_and_self_control() {
        // A third each of 10 (a near threat), 10 (Ready before) and the lack of Self-control
        for (sc, odds) in [(24.0, 31.97), (48.0, 23.98)] {
            assert!(startles(odds - 0.01, 3, Alertness::Ready, sc), "{sc}");
            assert!(!startles(odds + 0.01, 3, Alertness::Ready, sc), "{sc}");
        }
        // A far threat weighs 2, Bored before 75, Alert before 2
        assert!(startles(42.28, 2, Alertness::Bored, 50.0) && !startles(42.30, 2, Alertness::Bored, 50.0));
        assert!(startles(20.64, 3, Alertness::Alert, 50.0) && !startles(20.66, 3, Alertness::Alert, 50.0));
        // Only a rise to a far or near threat rolls
        for aw in [0, 1, 4] {
            assert!(!startles(0.0, aw, Alertness::Bored, 0.0), "{aw}");
        }
    }

    #[test]
    fn the_startle_motion_follows_posture_and_weapon_and_only_standing_ones_bark() {
        assert_eq!(startle_motion(true, false, WeaponClass::None, true), "rr_1");
        assert_eq!(startle_motion(true, false, WeaponClass::LongArm, true), "rr_2");
        assert_eq!(startle_motion(true, false, WeaponClass::Other, false), "rr_6");
        assert_eq!((startle_motion(false, false, WeaponClass::LongArm, true), startle_motion(false, false, WeaponClass::LongArm, false)), ("tar_c1", "tar_c2"));
        assert_eq!(startle_motion(false, true, WeaponClass::None, true), "rr_6");
        assert_eq!(WeaponClass::of(Some("long arm")), WeaponClass::LongArm);
        assert_eq!((WeaponClass::of(Some("pistol")), WeaponClass::of(None)), (WeaponClass::Other, WeaponClass::None));
        for m in ["rr_1", "rr_2", "rr_6"] {
            assert!(startle_barks(m), "{m}");
        }
        assert!(!startle_barks("tar_c1") && !startle_barks("tar_c2"));
        // A third each
        assert_eq!([0.0, 0.33, 0.34, 0.66, 0.67, 0.999].map(startle_bark), [1, 1, 2, 2, 3, 3]);
        for m in ["rr_1", "rr_2", "rr_6", "tar_c1", "tar_c2"] {
            assert!(GESTURE_MOTIONS.contains(&m), "{m}");
        }
    }

    #[test]
    fn a_terrorist_shouts_as_his_own_tick_makes_him_ready_or_alert() {
        use Alertness::{Alert, Bored, Ready};
        assert_eq!(alert_cry(Bored, Ready, Mode::Investigate, false), Some(AlertCry::Suspicious));
        assert_eq!(alert_cry(Bored, Ready, Mode::Defend, true), Some(AlertCry::Suspicious), "the suspicious line has no once-only flag");
        assert_eq!(alert_cry(Ready, Ready, Mode::Defend, false), None);
        // Alert: only a defender, and only the mission's first
        assert_eq!(alert_cry(Bored, Alert, Mode::Defend, false), Some(AlertCry::Alarm));
        assert_eq!(alert_cry(Ready, Alert, Mode::Defend, false), Some(AlertCry::Alarm));
        assert_eq!(alert_cry(Ready, Alert, Mode::Defend, true), None);
        for mode in [Mode::Investigate, Mode::Advance, Mode::TerroristEscort] {
            assert_eq!(alert_cry(Bored, Alert, mode, false), None, "{mode:?}: and no suspicious line on the way");
        }
        assert_eq!(alert_cry(Alert, Alert, Mode::Defend, false), None);
        // Calming down says nothing
        assert_eq!(alert_cry(Ready, Bored, Mode::Defend, false), None);
    }

    #[test]
    fn the_killer_taunts_half_the_time_with_a_coin_between_his_two_lines() {
        assert_eq!(kill_taunt(0.49, 0.2), Some(0));
        assert_eq!(kill_taunt(0.0, 0.5), Some(1));
        assert_eq!(kill_taunt(0.5, 0.2), None);
        assert_eq!([0.0, 0.49, 0.5, 0.99].map(coin_line), [0, 0, 1, 1]);
    }

    #[test]
    fn the_look_counts_from_the_sound_so_a_startle_eats_into_it() {
        // Heard at 52.297; startled until 54.854, when the look first runs and sets its delay
        let (stamp, first) = (52.297f32, 54.854f32);
        let life = look_life(Mode::Defend, false).unwrap();
        let delay = look_delay(48.0, 0.5);
        // The delay counts down from its first run, in game seconds
        let left = |now: f32| (delay - (now - first)).max(0.0);
        let end = (0..100_000).map(|k| first + k as f32 * 0.001).find(|&now| look_done(now, stamp, life, left(now))).unwrap();
        // It ends at the stamp plus its life, or once its delay is spent if that is later: the
        // startle ate into the look
        assert!((end - (stamp + life).max(first + delay)).abs() < 0.01, "{end}");
        assert!(end < first + delay + life, "{end}");
        // Unstartled, a look that first ran at the stamp ends 4 s after it once its delay is spent
        assert!(!look_done(stamp + 4.0, stamp, life, 0.0) && look_done(stamp + 4.01, stamp, life, 0.0));
        assert_eq!([look_life(Mode::Investigate, false), look_life(Mode::Investigate, true), look_life(Mode::Advance, false), look_life(Mode::TerroristEscort, true)], [Some(3.8), None, Some(2.0), Some(2.0)]);
    }

    #[test]
    fn each_mode_reacts_as_the_original_table_says() {
        use Next::*;
        let r = |mode, pace, level, next, zone, brain, paused| reaction(mode, pace, level, next, zone, brain, false, paused, false, false);
        for level in [2, 3, 4] {
            for paused in [false, true] {
                // Investigate: its brain goes to see in its zones; outside it looks unless paused
                assert_eq!(r(Mode::Investigate, Pace::Normal, level, true, true, true, paused), Investigate);
                assert_eq!(r(Mode::Investigate, Pace::Normal, level, true, true, false, paused), Nothing);
                assert_eq!(r(Mode::Investigate, Pace::Normal, level, true, false, true, paused), if paused { Nothing } else { Look(3.8) });
                // Defend: near (3, 4) at once to cover; else a 4 s look, or cover when paused
                let defend = if level >= 3 || paused { GoToSound } else { Look(4.0) };
                for zone in [false, true] {
                    assert_eq!(r(Mode::Defend, Pace::Normal, level, true, zone, true, paused), defend, "{level} {paused} {zone}");
                }
                // Advance: at Normal or Blitz with nothing left of its plan, nothing
                for pace in [Pace::Normal, Pace::Blitz] {
                    assert_eq!(r(Mode::Advance, pace, level, false, false, true, paused), Nothing);
                }
                let advance = if level >= 3 || paused { GoToSound } else { Look(2.0) };
                assert_eq!(r(Mode::Advance, Pace::Normal, level, true, false, true, paused), advance);
                assert_eq!(r(Mode::Advance, Pace::Cautious, level, false, true, false, paused), advance);
                // TerroristEscort: only a threat seen now sends it; else it looks, never goes
                let escort = if level >= 4 { GoToSound } else if paused { Nothing } else { Look(2.0) };
                assert_eq!(r(Mode::TerroristEscort, Pace::Blitz, level, true, false, true, paused), escort);
            }
        }
        // Looking already, or sitting, is as paused
        assert_eq!(reaction(Mode::Defend, Pace::Normal, 2, true, false, true, true, false, false, false), GoToSound);
        assert_eq!(reaction(Mode::Investigate, Pace::Normal, 2, true, false, true, false, false, true, false), Nothing);
        assert_eq!([4, 5, 6, 7, 3, 8].map(Mode::of), [Some(Mode::Investigate), Some(Mode::Defend), Some(Mode::Advance), Some(Mode::TerroristEscort), None, None]);
    }

    #[test]
    fn an_advance_at_normal_or_blitz_lets_its_plan_steps_go_first_with_the_rule() {
        use Next::*;
        let r = |pace, level, next, paused| reaction(Mode::Advance, pace, level, next, false, true, false, paused, false, true);
        for level in [2, 3, 4] {
            for paused in [false, true] {
                let reacts = if level >= 3 || paused { GoToSound } else { Look(2.0) };
                for pace in [Pace::Normal, Pace::Blitz] {
                    // A step left of its plan: no reaction at all
                    assert_eq!(r(pace, level, true, paused), Nothing, "{pace:?} {level} {paused}");
                    // Its plan list empty: the level 3/4 go-to-sound, else the 2 s look
                    assert_eq!(r(pace, level, false, paused), reacts, "{pace:?} {level} {paused}");
                }
                // Cautious: the same with or without steps
                assert_eq!(r(Pace::Cautious, level, true, paused), reacts);
                assert_eq!(r(Pace::Cautious, level, false, paused), reacts);
            }
        }
        // The other modes are as without the rule
        for mode in [Mode::Investigate, Mode::Defend, Mode::TerroristEscort] {
            for next in [false, true] {
                assert_eq!(reaction(mode, Pace::Blitz, 2, next, true, true, false, false, false, true), reaction(mode, Pace::Blitz, 2, next, true, true, false, false, false, false));
            }
        }
    }

    fn kept(ty: SlotType, level: u8, age: f32) -> Slot {
        Slot { ty, level, who: None, at: [0.0; 3], area: Some((0, 0)), age }
    }

    #[test]
    fn the_best_slot_is_the_last_of_the_table_to_beat_the_best_so_far() {
        // A sound of level 4 heard 20 s ago loses to one of level 2 heard now: more than 4.5 s apart, the fresher wins
        assert_eq!(best_slot(&[kept(SlotType::Heard, 4, 20.0), kept(SlotType::Heard, 2, 0.0)]), Some(1));
        assert_eq!(best_slot(&[kept(SlotType::Heard, 2, 0.0), kept(SlotType::Heard, 4, 20.0)]), Some(0));
        // Within 4.5 s the higher type, then the higher level
        assert_eq!(best_slot(&[kept(SlotType::Hint, 3, 1.0), kept(SlotType::Heard, 3, 1.0)]), Some(1));
        assert_eq!(best_slot(&[kept(SlotType::Heard, 3, 1.0), kept(SlotType::Hint, 4, 1.0)]), Some(0));
        assert_eq!(best_slot(&[kept(SlotType::Heard, 2, 1.0), kept(SlotType::Heard, 3, 3.0)]), Some(1));
        // All equal: the first holds
        assert_eq!(best_slot(&[kept(SlotType::Heard, 2, 1.0), kept(SlotType::Heard, 2, 1.0)]), Some(0));
        assert_eq!(best_slot(&[]), None);
    }

    #[test]
    fn a_slot_more_than_4_5_seconds_fresher_retargets_and_one_older_never() {
        let own = kept(SlotType::Seen, 4, 10.0);
        // Fresher by over 4.5 s wins whatever its type and level
        assert!(retargets(&own, &kept(SlotType::Heard, 1, 5.4)));
        // Older by over 4.5 s loses whatever its type and level
        assert!(!retargets(&kept(SlotType::Heard, 1, 1.0), &kept(SlotType::Seen, 4, 5.6)));
        // 4.5 s exactly is within: type and level decide
        assert!(!retargets(&own, &kept(SlotType::Heard, 2, 5.5)));
    }

    #[test]
    fn within_4_5_seconds_the_higher_type_then_level_then_the_fresher_retargets() {
        let own = kept(SlotType::Heard, 2, 3.0);
        // The higher type wins, older or not
        assert!(retargets(&own, &kept(SlotType::Seen, 1, 7.0)));
        assert!(!retargets(&own, &kept(SlotType::Hint, 4, 0.0)));
        // Equal type: the higher level wins
        assert!(retargets(&own, &kept(SlotType::Heard, 3, 7.0)));
        assert!(!retargets(&own, &kept(SlotType::Heard, 1, 0.0)));
        // Equal type and level: only a strictly fresher one
        assert!(retargets(&own, &kept(SlotType::Heard, 2, 2.9)));
        assert!(!retargets(&own, &kept(SlotType::Heard, 2, 3.1)));
        // All equal: no re-target
        assert!(!retargets(&own, &kept(SlotType::Heard, 2, 3.0)));
    }

    #[test]
    fn the_hold_time_at_no_fear_follows_speed_and_aggression() {
        assert!((hold_time(Pace::Cautious, 0.0, 50.0, 0.0, false) - 10.66).abs() < 0.01);
        assert!((hold_time(Pace::Blitz, 0.0, 50.0, 100.0, false) - 2.43).abs() < 0.01);
        // A holder at Normal, Aggression 20, Self-control 24, no fear
        assert!((hold_time(Pace::Normal, 0.0, 24.0, 20.0, false) - 7.845).abs() < 0.01);
        // Fear over Self-control lengthens it
        assert!(hold_time(Pace::Normal, 24.0, 24.0, 20.0, false) > hold_time(Pace::Normal, 0.0, 24.0, 20.0, false) + 4.3);
        // Advancing with a step left, half, never under 2
        assert!((hold_time(Pace::Normal, 0.0, 24.0, 20.0, true) - 7.845 / 2.0).abs() < 0.01);
        assert_eq!(hold_time(Pace::Blitz, 0.0, 50.0, 100.0, true), 2.0);
    }

    #[test]
    fn with_no_self_control_the_hold_time_counts_as_passed() {
        assert_eq!(hold_time(Pace::Cautious, 30.0, 0.0, 0.0, false), 0.0);
        assert_eq!(hold_tick(0.0, hold_time(Pace::Normal, 0.0, 0.0, 50.0, false), None, false, false, false, None), HoldNext::Done);
    }

    #[test]
    fn the_hold_hands_over_to_any_remembered_point_in_its_room_within_2000_or_within_500() {
        let me = [0.0, 0.0, 0.0];
        let at = |x: f32, room: u32, age: f32| Some(Slot { ty: SlotType::Heard, level: 2, who: None, at: [x, 0.0, 0.0], area: Some((room, 0)), age });
        // In its own room within 2000; another room's only within 500; no actor needed
        assert_eq!(handover_slot(&[at(1999.0, 7, 1.0)], me, Some(7)), Some(0));
        assert_eq!(handover_slot(&[at(2001.0, 7, 1.0)], me, Some(7)), None);
        assert_eq!(handover_slot(&[at(1000.0, 8, 1.0)], me, Some(7)), None);
        assert_eq!(handover_slot(&[at(499.0, 8, 1.0)], me, Some(7)), Some(0));
        assert_eq!(handover_slot(&[at(1000.0, 7, 1.0)], me, None), None);
        // The newest, then the nearest
        assert_eq!(handover_slot(&[at(100.0, 7, 5.0), None, at(1500.0, 7, 2.0)], me, Some(7)), Some(2));
        assert_eq!(handover_slot(&[at(400.0, 7, 2.0), at(300.0, 7, 2.0)], me, Some(7)), Some(1));
        // Before the time a fresh sound gets a look unless paused; after it, hand over, hold or stand
        let p = [1.0, 2.0, 3.0];
        assert_eq!(hold_tick(1.0, 5.0, Some(p), false, false, true, Some(0)), HoldNext::Look(p));
        assert_eq!(hold_tick(1.0, 5.0, Some(p), true, false, true, Some(0)), HoldNext::Keep);
        assert_eq!(hold_tick(5.0, 5.0, None, false, false, true, Some(3)), HoldNext::Handover(3));
        assert_eq!(hold_tick(5.0, 5.0, None, false, false, true, None), HoldNext::Keep);
        assert_eq!(hold_tick(5.0, 5.0, None, false, false, false, None), HoldNext::Done);
        assert_eq!(hold_tick(5.0, 5.0, None, false, true, true, Some(0)), HoldNext::Done);
    }

    #[test]
    fn a_near_miss_is_another_classs_bullet_within_100_of_the_axis() {
        let from = [0.0, 100.0, 0.0];
        let dir = [0.0, 0.0, 1.0];
        // The body 1000 ahead, aside by the square roots of squared distances the original counts as near misses
        let past = |d2: f32, shooter: u8, body: u8| near_miss(from, dir, None, [d2.sqrt(), 0.0, 1000.0], shooter, body);
        for d2 in [1568.0, 2254.0, 2707.0, 3458.0, 4650.0, 9705.0] {
            assert!(past(d2, CLASS_OPERATIVE, CLASS_TERRORIST), "{d2}");
            assert!(past(d2, CLASS_TERRORIST, CLASS_OPERATIVE), "{d2}");
        }
        assert!(!past(10001.0, CLASS_OPERATIVE, CLASS_TERRORIST));
        // A bullet of its own class is never a near miss
        assert!(!past(1568.0, CLASS_TERRORIST, CLASS_TERRORIST));
        // Behind the gun, or past what the bullet struck first
        assert!(!near_miss(from, dir, None, [50.0, 0.0, -10.0], CLASS_OPERATIVE, CLASS_TERRORIST));
        assert!(!near_miss(from, dir, Some(900.0), [50.0, 0.0, 1000.0], CLASS_OPERATIVE, CLASS_TERRORIST));
        assert!(near_miss(from, dir, Some(1100.0), [50.0, 0.0, 1000.0], CLASS_OPERATIVE, CLASS_TERRORIST));
        // No height test: a bullet far over the body's head still passes its upright line
        assert!(near_miss(from, [0.0, 0.6, 0.8], None, [60.0, 0.0, 1000.0], CLASS_OPERATIVE, CLASS_TERRORIST));
        // The near miss's cover by mode
        assert_eq!([Mode::Investigate, Mode::Defend, Mode::TerroristEscort].map(|m| near_miss_cover(m, Pace::Normal, false)), [Some(false), Some(true), Some(true)]);
        assert_eq!(near_miss_cover(Mode::Advance, Pace::Cautious, true), Some(false));
        assert_eq!((near_miss_cover(Mode::Advance, Pace::Blitz, true), near_miss_cover(Mode::Advance, Pace::Normal, false)), (Some(true), None));
    }

    #[test]
    fn a_terrorist_bullet_passing_close_whizzes_when_the_setting_is_on() {
        let feet = [0.0, 0.0, 1000.0];
        // Fired along the level from a terrorist's gun, 60 to the side of the player's upright line,
        // ending at a wall 400 past the player
        let start = [60.0, 165.0, 0.0];
        let end = [60.0, 165.0, 1400.0];
        let at = near_miss_point(start, end, feet).expect("a bullet 60 off the line is a near miss");
        assert!((at[2] - 1000.0).abs() < 1.0 && (at[0] - 60.0).abs() < 1.0, "{at:?}");
        // Wide of the near-miss distance: nothing
        assert!(near_miss_point([150.0, 165.0, 0.0], [150.0, 165.0, 1400.0], feet).is_none());
    }

    #[test]
    fn no_whiz_for_a_hit_or_the_players_own_shot() {
        let feet = [0.0, 0.0, 1000.0];
        // A bullet that struck the player ended at the body, short of the line's nearest point
        assert!(near_miss_point([0.0, 165.0, 0.0], [0.0, 165.0, 980.0], feet).is_none());
        // One that struck a wall before reaching the player
        assert!(near_miss_point([60.0, 165.0, 0.0], [60.0, 165.0, 500.0], feet).is_none());
        // A bullet going away from the player
        assert!(near_miss_point([60.0, 165.0, 0.0], [60.0, 165.0, -900.0], feet).is_none());
    }

    #[test]
    fn the_glance_odds_are_40_52_8() {
        let standing = |u: f32| look_around_motion(Alertness::Ready, false, u);
        assert_eq!([0.0, 0.399, 0.4, 0.919, 0.92, 0.999].map(standing), ["tib_1", "tib_1", "tia_3", "tia_3", "tia_4", "tia_4"]);
        assert_eq!(look_around_motion(Alertness::Alert, false, 0.5), "tia_3");
        assert_eq!(look_around_motion(Alertness::Bored, false, 0.1), "tia_2");
        for a in [Alertness::Bored, Alertness::Ready, Alertness::Alert] {
            assert_eq!(look_around_motion(a, true, 0.95), "tic_3");
        }
        for m in ["tia_2", "tia_3", "tia_4", "tib_1", "tic_3"] {
            assert!(GESTURE_MOTIONS.contains(&m), "{m}");
        }
    }

    #[test]
    fn a_peek_looks_left_then_right_and_with_no_side_clear_goes_into_the_open() {
        let point = north(0.0, 0.0);
        let [left, right] = peek_spots(&point);
        assert!((left[0] + 150.0).abs() < 1e-3 && left[2].abs() < 1e-3, "{left:?}");
        assert!((right[0] - 150.0).abs() < 1e-3 && right[2].abs() < 1e-3, "{right:?}");
        let me = point.at;
        assert_eq!(peek_tick(Peek::Start, &point, [left, right], me, 0.0, 0.0, false, |_| false), PeekNext::InTheOpen);
        assert_eq!(peek_tick(Peek::Start, &point, [left, right], me, 0.0, 0.0, false, |_| true), PeekNext::Go(Peek::Out(left)));
        assert_eq!(peek_tick(Peek::Start, &point, [left, right], me, 0.0, 0.0, false, |s| s == right), PeekNext::Go(Peek::Out(right)));
        // Out at its spot it looks; the look over, it steps back; back, it waits 1 s and peeks again
        assert_eq!(peek_tick(Peek::Out(left), &point, [left, right], left, 0.0, 0.5, false, |_| true), PeekNext::Go(Peek::Look(left)));
        assert_eq!(peek_tick(Peek::Look(left), &point, [left, right], left, 0.0, 1.0, true, |_| true), PeekNext::Go(Peek::Look(left)));
        assert_eq!(peek_tick(Peek::Look(left), &point, [left, right], left, 0.0, 1.0, false, |_| true), PeekNext::Go(Peek::Back(left)));
        assert_eq!(peek_tick(Peek::Back(left), &point, [left, right], me, 3.0, 1.5, false, |_| true), PeekNext::Go(Peek::Wait(4.0)));
        assert_eq!(peek_tick(Peek::Wait(4.0), &point, [left, right], me, 3.5, 0.0, false, |_| true), PeekNext::Go(Peek::Wait(4.0)));
        assert_eq!(peek_tick(Peek::Wait(4.0), &point, [left, right], me, 4.0, 0.0, false, |_| true), PeekNext::Go(Peek::Start));
    }

    // ---- panic and near misses ----

    #[test]
    fn the_fear_level_gives_the_panic_level() {
        assert_eq!([0, 9, 10, 24, 25, 49, 50, 80].map(panic_level), [None, None, Some(1), Some(1), Some(2), Some(2), None, None]);
    }

    #[test]
    fn the_panic_point_is_the_first_point_of_the_second_rooms_first_area_with_any() {
        let empty = || area_of_points(vec![], vec![]);
        let elsewhere = || area_of_points(vec![north(5.0, 5.0)], vec![]);
        let first = area_of_points(vec![north(700.0, 20.0), north(-300.0, 0.0)], vec![]);
        let later = area_of_points(vec![north(-900.0, 0.0)], vec![]);
        let sht = cover_sht(vec![vec![elsewhere()], vec![empty(), first, later]], vec![]);
        assert_eq!(panic_point(&sht), Some([700.0, 0.0, 20.0]));
        // The first room's points are never it; a second room without any gives none
        assert_eq!(panic_point(&cover_sht(vec![vec![elsewhere()], vec![empty()]], vec![])), None);
        assert_eq!(panic_point(&cover_sht(vec![vec![elsewhere()]], vec![])), None);
    }

    // PlayAnimation's table: all 86 names, each exact (the trailing dots are part of five), and a word of another case or a
    // name the table lacks is none
    #[test]
    fn the_animation_table_has_all_its_names_exactly() {
        assert_eq!(animations().count(), 86);
        assert_eq!(play_animation("Salute"), Some(0xad));
        assert_eq!(play_animation("HostageKneelingToUpright."), Some(0x66));
        assert_eq!(play_animation("HostageKneelingToUpright"), None);
        assert_eq!(play_animation("salute"), None);
        assert_eq!(play_animation("TeamMemberIdle8(arms)"), Some(0x86));
        assert_eq!(play_animation("TeamMemberIdle7(arms)"), None);
        let mut names: Vec<&str> = animations().map(|a| a.0).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 86);
        for (name, id) in animations() {
            assert!(id == GENERIC_STARTLE || motion_of(id).is_some(), "{name}");
        }
        assert_eq!(animation_motion_names().count(), 86);
    }

    // What an action plays and waits for: nudging a body with a foot is rr_4 with a gun that is not a long arm, else rr_8;
    // the reactions wait for their motion, at most four seconds; two wait four seconds flat; a hand gesture waits for its end
    #[test]
    fn an_animation_plays_its_motion_and_waits_its_way() {
        assert_eq!(animation_motion(0x4d, WeaponClass::Other), Some("rr_4"));
        assert_eq!(animation_motion(0x4d, WeaponClass::LongArm), Some("rr_8"));
        assert_eq!(animation_motion(0x4d, WeaponClass::None), Some("rr_8"));
        assert_eq!(animation_motion(0xad, WeaponClass::None), Some("salute"));
        assert_eq!(animation_motion(0x57, WeaponClass::None), Some("rag_4"));
        assert_eq!(animation_motion(GENERIC_STARTLE, WeaponClass::None), None);
        assert_eq!(animation_wait(0x47, WeaponClass::None), AnimationWait::Motion(4.0));
        assert_eq!(animation_wait(0x4d, WeaponClass::Other), AnimationWait::Motion(4.0));
        assert_eq!(animation_wait(0x4d, WeaponClass::None), AnimationWait::Flat(4.0));
        assert_eq!(animation_wait(0x4e, WeaponClass::None), AnimationWait::Flat(4.0));
        assert_eq!(animation_wait(0x54, WeaponClass::None), AnimationWait::Ends);
        assert_eq!(animation_wait(0x65, WeaponClass::None), AnimationWait::Update);
        assert_eq!(animation_wait(0xaf, WeaponClass::None), AnimationWait::Update);
        assert_eq!([nudge_bark(0.1), nudge_bark(0.5), nudge_bark(0.9)], ["glt1", "glt2", "glt3"]);
    }

    // The hostage cues are the first 19 words of PlaySound's table, each with a template
    #[test]
    fn the_hostage_cues_are_the_first_nineteen_words() {
        assert_eq!(HOSTAGE_CUES.len(), 19);
        assert_eq!(PLAY_SOUNDS[18].0, "HostageIncap2");
        assert_eq!(PLAY_SOUNDS[19].0, "TerroristYawn1");
        assert_eq!(crate::voice::TerroristVoice::Usual.hostage_file(HOSTAGE_CUES[1]), "English/heh_esc2.wav");
        assert_eq!(crate::voice::TerroristVoice::Russian.hostage_file(HOSTAGE_CUES[2]), "English/hr_esc1.wav");
        assert_eq!(crate::voice::TerroristVoice::Second.hostage_file(HOSTAGE_CUES[8]), "t2/t2_strt1.wav");
        assert_eq!(crate::voice::TerroristVoice::Second.hostage_file(HOSTAGE_CUES[4]), "t2/t2h_sty1.wav");
    }
}
