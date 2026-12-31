//! The scorer: a measuring stick for how the operatives die, so that changes to their AI can be
//! judged. `rrlab score` plays each mission of a list headless, a scripted bot leading the team
//! (as `sim::squad::diag` does), with a fight log attached (`sim::fightlog`), and judges each
//! operative's death: whether it was avoidable, and how (`Avoidable`).
//!
//! Every rule here is the scorer's own judgement, not the original game's behaviour: each says in
//! a comment what it measures. The classifier is pure: a death, the log and the level in, a
//! verdict out.
//!
//! Who saw whom first is told three ways: by the AI's own sight results in the log, by the
//! game's telemetry (`telemetry::AiWatch`), and by the scorer's own line of sight: each side's
//! own cone, range and eye, as its AI has them, with the scorer's line test (eye to chest or head
//! through the level, as solid as the game has it now). Where the AI and the line disagree beyond
//! the sampling's gap, the death says so.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::collision::CollisionWorld;
use crate::eventlog::{Actor, Line, Passed};
use crate::sim::fightlog::{DeathCause, FightEvent, FightLog};
use crate::sim::squad::{ELITE_SCAN_EVERY, RainbowAi, Switches};
use crate::sim::tactical::cover::CoverMap;
use crate::sim::{Sim, TICK};

type V3 = [f32; 3];

/// Ticks between the scorer's line-of-sight samples (ours: ten a second)
pub const LOS_EVERY: u32 = 6;
/// How far short of either end a face must be to count as in the way (ours: the slack the
/// teammates' own line test takes)
pub const SLACK: f32 = 30.0;
/// How long before a death its fight is looked back over, for who saw whom first (ours)
pub const LOOK_BACK: f32 = 30.0;

/// How an operative's death could have been avoided, as the scorer judges it. Each class is
/// ours, a judgement for measuring the AI, not a rule of the original game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Avoidable {
    /// Killed in the open by a terrorist with a clear line to them, with a spot near enough to
    /// step to that hid them from it and from every terrorist that had a line to them just before,
    /// and long enough in its sight to have run there (`cover_near`)
    ExposedWithCoverNear,
    /// Only with the level's cover map (`classify_with`): killed in the open as above, with a spot
    /// of the scorer's own near, but no scanned cover point within `EXPOSED_COVER_NEAR` of walking
    /// hid from every terrorist that had a line to them. Counted, but not avoidable by cover, so
    /// out of the avoidable rates (`is_avoidable`). Ours.
    ExposedNoCoverNear,
    /// Killed standing in a doorway, the place a room's guns all cover
    InDoorway,
    /// Killed during a reload with a terrorist in their own view
    ReloadingUnderFire,
    /// Killed stepping into the line of a terrorist busy firing at another operative
    CrossedLineOfFire,
    /// Killed from a room no operative had been in, by a terrorist no operative had seen before
    /// it opened fire
    AmbushedFromUnclearedRoom,
    /// Killed by another operative
    FriendlyFire,
}

impl Avoidable {
    pub const ALL: [Avoidable; 7] = [Avoidable::ExposedWithCoverNear, Avoidable::ExposedNoCoverNear, Avoidable::InDoorway, Avoidable::ReloadingUnderFire,
        Avoidable::CrossedLineOfFire, Avoidable::AmbushedFromUnclearedRoom, Avoidable::FriendlyFire];

    /// Whether a death of this class counts toward the avoidable rates. Every class does but
    /// `ExposedNoCoverNear`: that one is counted and shown, but no cover could have saved them.
    pub fn is_avoidable(self) -> bool {
        self != Avoidable::ExposedNoCoverNear
    }

    pub fn name(self) -> &'static str {
        match self {
            Avoidable::ExposedWithCoverNear => "exposed_with_cover_near",
            Avoidable::ExposedNoCoverNear => "exposed_no_cover_near",
            Avoidable::InDoorway => "in_doorway",
            Avoidable::ReloadingUnderFire => "reloading_under_fire",
            Avoidable::CrossedLineOfFire => "crossed_line_of_fire",
            Avoidable::AmbushedFromUnclearedRoom => "ambushed_from_uncleared_room",
            Avoidable::FriendlyFire => "friendly_fire",
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Lines through the level

/// How far from `from` toward `to` nothing in the level is in the way (`CollisionWorld::line_hit`)
fn reach(world: &CollisionWorld, from: V3, to: V3) -> f32 {
    let d = crate::util::dist3(from, to);
    if d < 1e-3 {
        return d;
    }
    let dir = [0, 1, 2].map(|k| (to[k] - from[k]) / d);
    world.line_hit(from, dir, d).map_or(d, |h| h.dist)
}

/// Whether the line from `from` to `to` is clear of the level, but for `SLACK` at the far end
fn clear(world: &CollisionWorld, from: V3, to: V3) -> bool {
    reach(world, from, to) >= crate::util::dist3(from, to) - SLACK
}

/// A body's chest and head, standing at `feet`
fn chest_and_head(world: &CollisionWorld, feet: V3, crouched: bool) -> (V3, V3) {
    let h = world.params().body_height(crouched);
    ([feet[0], feet[1] + 0.65 * h, feet[2]], [feet[0], feet[1] + 0.94 * h, feet[2]])
}

/// What the scorer's own trace says of a death by a bullet: the killer's eye to the victim's
/// chest and head, and the killing bullet's path from the eye to where it stopped
#[derive(Clone, Debug, PartialEq)]
pub struct DeathTrace {
    pub eye: V3,
    pub chest: V3,
    pub chest_clear: bool,
    pub head_clear: bool,
    /// The bullet's path: its length, and how far along it a face of the level is, if one is
    /// short of the end by more than `SLACK`
    pub path: f32,
    pub path_blocked_at: Option<f32>,
}

/// The scorer's trace of a death by a bullet, against the level as it stands (none for a blast)
pub fn death_trace(death: &FightEvent, world: &CollisionWorld) -> Option<DeathTrace> {
    let FightEvent::Death { feet, crouched, line: Some(line), .. } = death else { return None };
    let (chest, head) = chest_and_head(world, *feet, *crouched);
    let end = line.end.unwrap_or(chest);
    let path = crate::util::dist3(line.eye, end);
    let along = reach(world, line.eye, end);
    Some(DeathTrace {
        eye: line.eye,
        chest,
        chest_clear: clear(world, line.eye, chest),
        head_clear: clear(world, line.eye, head),
        path,
        path_blocked_at: (along < path - SLACK).then_some(along),
    })
}

/// Whether the killing bullet went through solid geometry: a face of the level lies on its path
/// short of where it stopped. The leaves of the doors the game says this round went through do
/// not count (a round goes through a door when it has the energy); any other leaf does. An engine
/// fault, not the AI's: such a death is left out of the avoidable count. (Ours: the scorer's own
/// trace, `CollisionWorld::line_hit_past`.)
pub fn through_geometry(death: &FightEvent, world: &CollisionWorld) -> bool {
    let FightEvent::Death { line: Some(line), pierced, .. } = death else { return false };
    let Some(end) = line.end else { return false };
    let d = crate::util::dist3(line.eye, end);
    if d < 1e-3 {
        return false;
    }
    let dir = [0, 1, 2].map(|k| (end[k] - line.eye[k]) / d);
    world.line_hit_past(line.eye, dir, d, pierced).is_some_and(|h| h.dist < d - SLACK)
}

/// Whether `death` was avoidable, and how; none when it was not, or cannot be judged (a blast,
/// their own doing, or a bullet through solid geometry, see `through_geometry`). Pure: the death,
/// the log it is in and the level, as it stood when they died.
pub fn classify(death: &FightEvent, log: &FightLog, world: &CollisionWorld) -> Option<Avoidable> {
    classify_with(death, log, world, None)
}

/// How far from where they fell, in walking over the level's grid, a scanned cover point can be
/// for `CoverCheck` to count it (ours: a few steps more than the scorer's own spots, a run of a
/// second or two)
pub const EXPOSED_COVER_NEAR: f32 = 300.0;

/// The level's scanned cover map and the walking over its grid, for `classify_with`: `walk` gives
/// the walking distance to every grid place (by index) from a victim's feet, in the level as given
pub struct CoverCheck<'a> {
    pub map: &'a CoverMap,
    pub walk: &'a dyn Fn(&CollisionWorld, V3) -> Vec<f32>,
}

/// The killer's eye at a death: its bullet's start, or its feet with the standing eye
fn killer_eye(death: &FightEvent, world: &CollisionWorld) -> Option<V3> {
    let FightEvent::Death { killer_feet, line, .. } = death else { return None };
    line.as_ref().map(|l| l.eye).or_else(|| killer_feet.map(|f| [f[0], f[1] + world.params().eye_height, f[2]]))
}

/// The eyes cover must hide from at a death: the killer's, and every other terrorist's whose
/// `Eyes` record is there and that had a clear scorer's line to the victim in the `THREAT_WINDOW`
fn threat_eyes(death: &FightEvent, log: &FightLog, eye: V3) -> Vec<V3> {
    let FightEvent::Death { tick, victim, killer: Some(k), .. } = death else { return Vec::new() };
    let me = Actor::Player(*victim);
    let from = tick.saturating_sub((THREAT_WINDOW / TICK) as u32);
    let mut eyes = vec![eye];
    for e in &log.events {
        let FightEvent::Eyes { tick: t, victim: v, eyes: all } = e else { continue };
        if t != tick || v != victim {
            continue;
        }
        eyes.extend(all.iter().filter(|(i, _)| *i != *k && held_within(log, from, *tick, los_of(Actor::Npc(*i), me))).map(|(_, e)| *e));
    }
    eyes
}

/// Whether a scanned cover point with a wall beside it lay within `EXPOSED_COVER_NEAR` of walking
/// from `feet` and hid a crouched eye from every one of `eyes`, by the scorer's line (`clear`).
/// Points open all round (no wall found beside them) are no cover and skipped.
fn hidden_cover_near(check: &CoverCheck, world: &CollisionWorld, feet: V3, eyes: &[V3]) -> bool {
    let walk = (check.walk)(world, feet);
    let crouched = world.params().eye(true);
    check.map.points.iter().any(|c| {
        let Some(p) = c.probes else { return false };
        p.high | p.low != 0
            && walk.get(c.place as usize).is_some_and(|&w| w <= EXPOSED_COVER_NEAR)
            && eyes.iter().all(|&e| !clear(world, e, [c.at[0], c.at[1] + crouched, c.at[2]]))
    })
}

/// `classify` with the level's cover map: with `Some`, an exposed death keeps its class only when
/// a scanned cover point near by in walking was hidden from the killer and every terrorist with a
/// line to them (`hidden_cover_near`), as well as the scorer's own spot; otherwise the death is
/// `ExposedNoCoverNear`. With `None`, every class is as `classify` gives it.
pub fn classify_with(death: &FightEvent, log: &FightLog, world: &CollisionWorld, cover: Option<&CoverCheck>) -> Option<Avoidable> {
    let FightEvent::Death { tick, victim, killer, cause, feet, reloading, .. } = death else { return None };
    if through_geometry(death, world) {
        return None;
    }
    match cause {
        DeathCause::FriendlyFire => return Some(Avoidable::FriendlyFire),
        DeathCause::Terrorist => {}
        // A blast, or their own doing: no class of ours judges these
        DeathCause::Grenade | DeathCause::Own => return None,
    }
    let k = (*killer)?;
    if *reloading && enemy_in_view(log, *victim, *tick) {
        return Some(Avoidable::ReloadingUnderFire);
    }
    if crossed_line(log, *victim, k, *feet, *tick) {
        return Some(Avoidable::CrossedLineOfFire);
    }
    if ambushed(death, log) == Some(true) {
        return Some(Avoidable::AmbushedFromUnclearedRoom);
    }
    if in_doorway(world, *feet) {
        return Some(Avoidable::InDoorway);
    }
    if cover_near(death, log, world).is_some_and(|c| c.exposed >= c.needed) {
        let near = cover.is_none_or(|ck| killer_eye(death, world).is_some_and(|eye| hidden_cover_near(ck, world, *feet, &threat_eyes(death, log, eye))));
        return Some(if near { Avoidable::ExposedWithCoverNear } else { Avoidable::ExposedNoCoverNear });
    }
    None
}

/// What the log last said of the pair `pick` names, at `tick`: the latest such event's value
fn state_at(log: &FightLog, tick: u32, pick: impl Fn(&FightEvent) -> Option<bool>) -> bool {
    log.events.iter().filter(|e| e.tick() <= tick).filter_map(pick).last().unwrap_or(false)
}

/// Whether what `pick` tells held at any time within [from, to]
fn held_within(log: &FightLog, from: u32, to: u32, pick: impl Fn(&FightEvent) -> Option<bool>) -> bool {
    state_at(log, from, &pick) || log.events.iter().filter(|e| (from..=to).contains(&e.tick())).any(|e| pick(e) == Some(true))
}

/// When what `pick` tells last began to hold without a break up to `tick`, if it holds then
fn held_since(log: &FightLog, tick: u32, pick: impl Fn(&FightEvent) -> Option<bool>) -> Option<u32> {
    let mut since = None;
    for e in log.events.iter().filter(|e| e.tick() <= tick) {
        match pick(e) {
            Some(true) if since.is_none() => since = Some(e.tick()),
            Some(false) => since = None,
            _ => {}
        }
    }
    since
}

/// The scorer's line from `by` to `of`, as a `pick` for the helpers above
fn los_of(by: Actor, of: Actor) -> impl Fn(&FightEvent) -> Option<bool> {
    move |e| match e {
        FightEvent::Los { by: b, of: o, clear, .. } if *b == by && *o == of => Some(*clear),
        _ => None,
    }
}

/// The AI's own sight of `of` by `by` in the log, as a `pick`: `seen` holds; a glimpse is no
/// sight (it only makes a terrorist suspicious) and ends one as `blocked` and `out of view` do
fn ai_seen(by: Actor, of: Actor) -> impl Fn(&FightEvent) -> Option<bool> {
    move |e| match e {
        FightEvent::Sighting { by: b, of: o, sight, .. } if *b == by && *o == of => Some(*sight == "seen"),
        _ => None,
    }
}

/// As `ai_seen`, for a terrorist's glimpses
fn ai_glimpsed(by: Actor, of: Actor) -> impl Fn(&FightEvent) -> Option<bool> {
    move |e| match e {
        FightEvent::Sighting { by: b, of: o, sight, .. } if *b == by && *o == of => Some(*sight == "glimpsed"),
        _ => None,
    }
}

/// ReloadingUnderFire's test (ours): at their death the victim had a terrorist in view, by their
/// own AI's sight or by the scorer's line of sight
fn enemy_in_view(log: &FightLog, victim: usize, tick: u32) -> bool {
    let me = Actor::Player(victim);
    let terrorists: BTreeSet<usize> = log.events.iter().filter_map(|e| match e {
        FightEvent::Sighting { by, of: Actor::Npc(i), .. } | FightEvent::Los { by, of: Actor::Npc(i), .. } if *by == me => Some(*i),
        _ => None,
    }).collect();
    terrorists.into_iter().any(|i| state_at(log, tick, ai_seen(me, Actor::Npc(i))) || state_at(log, tick, los_of(me, Actor::Npc(i))))
}

/// How long before a death a shot at another operative counts for `crossed_line` (ours: 2 s)
const CROSS_WINDOW: f32 = 2.0;
/// How near the line of such a shot the victim's feet must be (ours: about a body's width)
const CROSS_RADIUS: f32 = 60.0;

/// CrossedLineOfFire's test (ours): in the `CROSS_WINDOW` before the death, the killer fired at
/// another operative still standing when it fired, and the victim's feet lay across that shot's
/// line, between the killer and the one it fired at
fn crossed_line(log: &FightLog, victim: usize, killer: usize, feet: V3, tick: u32) -> bool {
    let from = tick.saturating_sub((CROSS_WINDOW / TICK) as u32);
    let fallen = |o: usize, by: u32| log.events.iter().any(|e| matches!(e, FightEvent::Death { victim: v, tick: t, .. } if *v == o && *t < by));
    log.events.iter().filter(|e| (from..=tick).contains(&e.tick())).any(|e| {
        let FightEvent::Shot { shooter: Actor::Npc(k), line: Some(l), tick: shot, .. } = e else { return false };
        let (Some(Actor::Player(o)), Some(to)) = (l.aimed_at, l.chest) else { return false };
        if *k != killer || o == victim || fallen(o, *shot) {
            return false;
        }
        // Along the ground: where the victim stands against the line from the eye to the other
        let (a, b) = ([l.eye[0], l.eye[2]], [to[0], to[2]]);
        let ab = [b[0] - a[0], b[1] - a[1]];
        let len2 = ab[0] * ab[0] + ab[1] * ab[1];
        if len2 < 1.0 {
            return false;
        }
        let ap = [feet[0] - a[0], feet[2] - a[1]];
        let t = (ap[0] * ab[0] + ap[1] * ab[1]) / len2;
        let off = (ap[0] * ab[1] - ap[1] * ab[0]).abs() / len2.sqrt();
        (0.0..1.0).contains(&t) && off <= CROSS_RADIUS
    })
}

/// AmbushedFromUnclearedRoom's test (ours): the room under the killer's feet is one no operative
/// had stood in before the death, and no operative of the victim's own team could have seen the
/// killer in the `LOOK_BACK` before it first fired at one of them (or before the death, if it did
/// not): none had its AI's sight of it, nor a bare line to it (`Open`: whatever way they faced,
/// within the killer's own sight), so how far or wide the team looks does not decide it. None when
/// it cannot be judged ("not measured"): not a terrorist's kill, no room under the killer, or no
/// record of the victim's team (`FightEvent::Team`).
pub fn ambushed(death: &FightEvent, log: &FightLog) -> Option<bool> {
    let FightEvent::Death { tick, victim, killer: Some(killer), cause: DeathCause::Terrorist, killer_room: Some(room), .. } = death else { return None };
    let team: Vec<usize> = log.events.iter().find_map(|e| match e {
        FightEvent::Team { tick: t, victim: v, slots } if t == tick && v == victim => Some(slots.clone()),
        _ => None,
    })?;
    let entered = log.events.iter().any(|e| matches!(e, FightEvent::Room { room: Some(r), tick: t, .. } if r == room && t < tick));
    if entered {
        return Some(false);
    }
    let k = Actor::Npc(*killer);
    let back = (LOOK_BACK / TICK) as u32;
    let opened = log.events.iter().filter(|e| (tick.saturating_sub(back)..=*tick).contains(&e.tick())).find_map(|e| match e {
        FightEvent::Shot { shooter, line: Some(l), tick, .. } if *shooter == k && matches!(l.aimed_at, Some(Actor::Player(s)) if team.contains(&s)) => Some(*tick),
        _ => None,
    }).unwrap_or(*tick);
    let (from, to) = (opened.saturating_sub(back), opened.saturating_sub(1));
    let seen = team.iter().any(|&s| {
        let open = move |e: &FightEvent| match e {
            FightEvent::Open { operative, terrorist, clear, .. } if *operative == s && *terrorist == *killer => Some(*clear),
            _ => None,
        };
        held_within(log, from, to, open) || held_within(log, from, to, ai_seen(Actor::Player(s), k))
    });
    Some(!seen)
}

/// How far from the victim's feet a door's leaf, shut, can be for them to stand in its doorway
/// (ours: about half a door's width)
const DOOR_REACH: f32 = 70.0;
/// The widest gap between two walls that counts as a doorway, and how far each side is looked
/// for a wall (ours: a door's width with room in it for a body)
const DOOR_WIDE: f32 = 180.0;
/// How far ahead and behind the gap the walls must have ended (ours: a wall's thickness and more)
const DOOR_DEPTH: f32 = 60.0;
/// The height above the feet the doorway's walls are looked for at (ours: the waist)
const WAIST: f32 = 90.0;

/// InDoorway's test (ours): the victim stood at a door of the level (by its leaf, shut), or in a
/// gap between two walls no wider than `DOOR_WIDE`, with the walls ended `DOOR_DEPTH` ahead and
/// behind and the way through open (a gap, not a corridor)
fn in_doorway(world: &CollisionWorld, feet: V3) -> bool {
    let at_door = world.doors().any(|d| {
        let c = [0, 1, 2].map(|k| d.origin[k] + d.axes[0][k] * d.center_local[0] + d.axes[1][k] * d.center_local[1] + d.axes[2][k] * d.center_local[2]);
        ((c[0] - feet[0]).powi(2) + (c[2] - feet[2]).powi(2)).sqrt() <= DOOR_REACH && (c[1] - feet[1]).abs() < 200.0
    });
    if at_door {
        return true;
    }
    let waist = [feet[0], feet[1] + WAIST, feet[2]];
    let side = |from: V3, u: V3| world.body_raycast(from, u, DOOR_WIDE);
    let narrow = |from: V3, u: V3| match (side(from, u), side(from, u.map(|c| -c))) {
        (Some(a), Some(b)) => a + b <= DOOR_WIDE,
        _ => false,
    };
    (0..8).any(|k| {
        let yaw = (k as f32 * 22.5).to_radians();
        let u = [yaw.cos(), 0.0, yaw.sin()];
        let v = [-yaw.sin(), 0.0, yaw.cos()];
        narrow(waist, u) && [1.0f32, -1.0].into_iter().all(|s| {
            let w = v.map(|c| c * s);
            let past = [0, 1, 2].map(|i| waist[i] + w[i] * DOOR_DEPTH);
            world.body_raycast(waist, w, DOOR_DEPTH).is_none() && !narrow(past, u)
        })
    })
}

/// How far from where they fell cover is looked for, and in how many directions (ours: two or
/// three steps)
const COVER_RADII: [f32; 3] = [80.0, 160.0, 240.0];
const COVER_BEARINGS: usize = 16;
/// How long before the death a terrorist with a clear line to the victim counts as one the cover
/// must hide them from (ours: 2 s)
pub const THREAT_WINDOW: f32 = 2.0;

/// The cover ExposedWithCoverNear finds: the spot, how far it was, how long the victim had been
/// in the killer's sight before they fell, how long the run to the spot takes, and whether they
/// were firing back at the killer (`engaged`)
#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    pub spot: V3,
    pub distance: f32,
    /// Seconds
    pub exposed: f32,
    pub needed: f32,
    pub engaged: bool,
}

/// How near the killer's eye a shot of the victim's must pass to count as fired at it (ours:
/// about a metre, the width of a person and the aim's wander at fighting range)
const AT_KILLER: f32 = 100.0;

/// Whether operative `victim` fired at the terrorist whose eye was at `eye` in the
/// `THREAT_WINDOW` before `tick`: a shot of theirs whose line passed within `AT_KILLER` of it
fn engaged(log: &FightLog, victim: usize, eye: V3, tick: u32) -> bool {
    let from = tick.saturating_sub((THREAT_WINDOW / TICK) as u32);
    log.events.iter().filter(|e| (from..=tick).contains(&e.tick())).any(|e| {
        let FightEvent::Shot { shooter: Actor::Player(s), eye: muzzle, dir, .. } = e else { return false };
        if *s != victim {
            return false;
        }
        let q = sub3(eye, *muzzle);
        let along = q[0] * dir[0] + q[1] * dir[1] + q[2] * dir[2];
        along > 0.0 && crate::util::dist3(q, dir.map(|c| c * along)) <= AT_KILLER
    })
}

/// ExposedWithCoverNear's test (ours). The killer's eye had a clear line to the victim's chest or
/// head; within `COVER_RADII` of their feet was a spot on their floor they could walk straight to
/// where neither the killer nor any terrorist with a clear scorer's line to them in the
/// `THREAT_WINDOW` before (their eyes as the death's `Eyes` gives them) had a line to the chest or
/// the head; and the killer had had them in sight (its own sight, or the scorer's line) for at
/// least as long as the run there takes, at the game's running speed. The nearest such spot.
pub fn cover_near(death: &FightEvent, log: &FightLog, world: &CollisionWorld) -> Option<Cover> {
    let FightEvent::Death { tick, victim, killer: Some(k), cause: DeathCause::Terrorist, feet, crouched, killer_feet, line, .. } = death else { return None };
    let eye = line.as_ref().map(|l| l.eye).or_else(|| killer_feet.map(|f| [f[0], f[1] + world.params().eye_height, f[2]]))?;
    let (chest, head) = chest_and_head(world, *feet, *crouched);
    if !clear(world, eye, chest) && !clear(world, eye, head) {
        return None;
    }
    let me = Actor::Player(*victim);
    let eyes = threat_eyes(death, log, eye);
    let waist = [feet[0], feet[1] + WAIST, feet[2]];
    let spot = COVER_RADII.into_iter().find_map(|r| (0..COVER_BEARINGS).find_map(|b| {
        let a = (b as f32 * 360.0 / COVER_BEARINGS as f32).to_radians();
        let dir = [a.cos(), 0.0, a.sin()];
        let (x, z) = (feet[0] + dir[0] * r, feet[2] + dir[2] * r);
        let y = world.ground_at(x, z, feet[1] + 60.0).filter(|y| (y - feet[1]).abs() <= 40.0)?;
        if world.body_raycast(waist, dir, r).is_some() {
            return None;
        }
        let (c, h) = chest_and_head(world, [x, y, z], false);
        eyes.iter().all(|&e| !clear(world, e, c) && !clear(world, e, h)).then_some(([x, y, z], r))
    }))?;
    // How long the killer had them: its own sight or the scorer's line, unbroken to the death
    let ter = Actor::Npc(*k);
    let since = [held_since(log, *tick, ai_seen(ter, me)), held_since(log, *tick, los_of(ter, me))].into_iter().flatten().min();
    let exposed = since.map_or(0.0, |s| (tick - s) as f32 * TICK);
    let speed = if *crouched { crate::sim::movement::crouched_speed(crate::sim::movement::Movement::Run) } else { crate::sim::movement::ground_speed(crate::sim::movement::Movement::Run) };
    Some(Cover { spot: spot.0, distance: spot.1, exposed, needed: spot.1 / speed, engaged: engaged(log, *victim, eye, *tick) })
}

// ---------------------------------------------------------------------------------------------
// Who saw whom first

/// When each side first had the other in view in the fight that ended in a death, by the AI's own
/// sight (`seen` only) and by the scorer's line of sight (each side's own cone and range, see
/// `watch`), in ticks; none when never within `LOOK_BACK`. `window` is the gap within which two
/// times count as the same: the sampling of the slower of the two that are compared.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FirstSight {
    pub ai_operative: Option<u32>,
    pub ai_terrorist: Option<u32>,
    /// The terrorist's first glimpse of the victim, apart: a glimpse is no sight
    pub ai_terrorist_glimpse: Option<u32>,
    pub los_operative: Option<u32>,
    pub los_terrorist: Option<u32>,
    /// The operative's AI looks round every this many ticks, as it was when they died; 0 for the
    /// lead, a bot whose sight is not logged
    pub operative_period: u32,
    /// A terrorist killed the lead: its AI's answer is then `unknown`
    pub lead: bool,
    /// What the two say differently, if anything
    pub disagreement: Option<String>,
}

/// Which side saw first, from two first times: `operative`, `terrorist`, `tie` (within `window`
/// ticks of each other), or none
fn first_of(operative: Option<u32>, terrorist: Option<u32>, window: u32) -> Option<&'static str> {
    match (operative, terrorist) {
        (None, None) => None,
        (Some(_), None) => Some("operative"),
        (None, Some(_)) => Some("terrorist"),
        (Some(o), Some(t)) if o.abs_diff(t) <= window => Some("tie"),
        (Some(o), Some(t)) if o < t => Some("operative"),
        _ => Some("terrorist"),
    }
}

impl FirstSight {
    /// The tie window for the AI's order: the slower side's look round (a terrorist's is every tick)
    pub fn ai_window(&self) -> u32 {
        self.operative_period.max(1)
    }
    /// The tie window for the scorer's order and for comparing it with the AI's
    pub fn los_window(&self) -> u32 {
        LOS_EVERY.max(self.operative_period)
    }
    pub fn ai_first(&self) -> Option<&'static str> {
        if self.lead {
            return Some("unknown");
        }
        first_of(self.ai_operative, self.ai_terrorist, self.ai_window())
    }
    pub fn los_first(&self) -> Option<&'static str> {
        first_of(self.los_operative, self.los_terrorist, self.los_window())
    }
}

/// The state at `tick` of what the log says of (by, of) with `pick`, and when, within
/// [from, tick], it first held: at `from` if it held then already
fn first_held(log: &FightLog, from: u32, tick: u32, pick: impl Fn(&FightEvent) -> Option<bool>) -> Option<u32> {
    if state_at(log, from.saturating_sub(1), &pick) && from > 0 {
        return Some(from);
    }
    log.events.iter().filter(|e| (from..=tick).contains(&e.tick())).find(|e| pick(e) == Some(true)).map(|e| e.tick())
}

/// Who saw whom first in the fight that ended in `death`: the victim and the terrorist that
/// killed them, over the `LOOK_BACK` before it. `operative_period`: how often the victim's AI
/// looked round when they died, in ticks (a teammate's scan period), or 0 for the lead.
pub fn first_sight(death: &FightEvent, log: &FightLog, operative_period: u32) -> FirstSight {
    let FightEvent::Death { tick, victim, killer: Some(k), cause: DeathCause::Terrorist, .. } = death else { return FirstSight::default() };
    let (op, ter) = (Actor::Player(*victim), Actor::Npc(*k));
    let from = tick.saturating_sub((LOOK_BACK / TICK) as u32);
    let mut s = FirstSight {
        ai_operative: first_held(log, from, *tick, ai_seen(op, ter)),
        ai_terrorist: first_held(log, from, *tick, ai_seen(ter, op)),
        ai_terrorist_glimpse: first_held(log, from, *tick, ai_glimpsed(ter, op)),
        los_operative: first_held(log, from, *tick, los_of(op, ter)),
        los_terrorist: first_held(log, from, *tick, los_of(ter, op)),
        operative_period,
        lead: operative_period == 0,
        disagreement: None,
    };
    let mut why = Vec::new();
    if let (Some(a), Some(l)) = (s.ai_first(), s.los_first()) {
        if a != l && a != "tie" && l != "tie" && a != "unknown" {
            why.push(format!("the AI says the {a} saw first, the line of sight the {l}"));
        }
    }
    // Each side's AI against the scorer's line for that side, beyond the sampling's gap: seeing
    // with no clear line (through what the line test takes as solid), or not seeing along one.
    // The lead's AI is not logged, so its side is not judged.
    let known = !s.lead;
    for (who, ai_t, los_t, window) in [("operative", s.ai_operative, s.los_operative, s.los_window()), ("terrorist", s.ai_terrorist, s.los_terrorist, LOS_EVERY)] {
        if who == "operative" && !known {
            continue;
        }
        match (ai_t, los_t) {
            (Some(a), l) if l.is_none_or(|l| a + window < l) => {
                why.push(format!("the {who}'s AI saw the other at tick {a} with no clear line until {}", l.map_or("its death".to_string(), |l| l.to_string())));
            }
            (a, Some(l)) if a.is_none_or(|a| l + window < a) => {
                why.push(format!("the {who} had a clear line in its view at tick {l} but its AI saw the other only at {}", a.map_or("its death".to_string(), |a| a.to_string())));
            }
            _ => {}
        }
    }
    s.disagreement = (!why.is_empty()).then(|| why.join("; "));
    s
}

// ---------------------------------------------------------------------------------------------
// Playing the missions

/// A mission of the list: a label, and its file in data/mission
#[derive(Clone, Debug, PartialEq)]
pub struct Mission {
    pub label: String,
    pub file: PathBuf,
}

/// The missions listed in `text`: a label and a mission file's name a line; `#` begins a comment
pub fn parse_missions(text: &str) -> Result<Vec<Mission>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut words = line.split_whitespace();
        let (Some(label), Some(file), None) = (words.next(), words.next(), words.next()) else {
            return Err(format!("line {}: expected a label and a mission file, got {line:?}", n + 1));
        };
        out.push(Mission { label: label.to_string(), file: PathBuf::from(file) });
    }
    Ok(out)
}

/// The AI the team plays with
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ai {
    Original,
    Elite,
}

impl Ai {
    /// The squad's own name for it
    pub fn rainbow(self) -> RainbowAi {
        match self {
            Ai::Original => RainbowAi::Original,
            Ai::Elite => RainbowAi::Elite,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Ai::Original => "original",
            Ai::Elite => "elite",
        }
    }
}

/// The rules every mission is scored under: the original's, none of our additions turned on
/// (`mission_game` sets the map, mission and seed over these, and turns respawning and god off)
pub fn rules() -> crate::net::proto::Setup {
    crate::net::lab::demo_setup()
}

/// The rules a report was made under, as JSON: the setup's settings that change the game, and
/// the two `mission_game` sets, and whether the elite team counts the player's senses (`player_senses`,
/// read only under elite)
fn rules_json(s: &crate::net::proto::Setup, player_senses: bool) -> String {
    format!(
        "{{\"difficulty\":{},\"friendly_fire\":{},\"pvp\":{},\"respawn\":false,\"god\":false,\"speed_scale\":{},\"culling\":{},\"climb\":{},\"lean_move\":{},\
\"smoke_cloud\":{},\"doors_stop_blasts\":{},\"corpse_settle\":{},\"death_fall_speed\":{},\"modern_handling\":{},\"corpse_clear\":{},\"doors_open\":{},\"player_senses\":{player_senses}}}",
        text(&format!("{:?}", s.difficulty).to_lowercase()), s.friendly_fire, s.pvp, num(s.speed_scale, 2), s.culling, s.climb, s.lean_move,
        s.smoke_cloud, s.doors_stop_blasts, s.corpse_settle, num(s.death_fall_speed, 2), s.modern_handling, s.corpse_clear, s.doors_open.map_or("null".to_string(), |d| num(d, 2)))
}

/// What a report says it was made with: the AI, the build that played (its commit, as the
/// build was stamped, or `unknown`), how many runs were played at once (which the wall-clock
/// figures depend on), and what the determinism check found
pub struct Made<'a> {
    pub ai: Ai,
    /// Whether the elite team took the player's senses into its record (`Switches::player_senses`)
    pub player_senses: bool,
    pub build: &'a str,
    pub jobs: usize,
    pub determinism: &'a str,
}

/// A mission set up to play: the game, the squad (the lead's team, with the plan's other teams),
/// the bot that leads it and the way it finds, and the slot it plays
pub struct Game {
    pub sim: Sim,
    pub squad: crate::sim::squad::Squad,
    pub lead: crate::net::bot::Bot,
    pub nav: Option<crate::net::tactics::Navigation>,
    pub slot: usize,
    /// How the team looks, as the AI playing it has it: what the scorer's line of sight uses
    pub view: TeamView,
    /// The rules of a game played alone the game was set up under (`live_mission_game`), or none
    /// where the scorer's own setup decides them
    pub rules: Option<crate::recording::Rules>,
}

/// How the operatives' AI looks: a teammate's field either side of where it faces and its sight
/// (degrees, units), how often it looks round (ticks), and the lead bot's skill. The scorer's
/// line of sight for the team is taken with these, so an AI with another view is scored with its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TeamView {
    pub field: f32,
    pub sight: f32,
    pub scan_every: u32,
    pub lead: crate::net::bot::Skill,
    /// Whether the team sees as the elite members do (`perceive::in_view`: all round when close,
    /// and out to the sight scaled by how each target stands and moves and by how the member
    /// himself does) rather than a plain cone
    pub terrorist_rules: bool,
}

impl TeamView {
    /// The view the game's own squad and lead play with
    pub fn original() -> TeamView {
        TeamView { field: crate::sim::squad::FIELD, sight: crate::sim::squad::SIGHT, scan_every: crate::sim::squad::SCAN_EVERY as u32, lead: crate::net::bot::Skill::normal(), terrorist_rules: false }
    }

    /// The view the elite team plays with: the team's own field either side of where it faces and
    /// its sight, as the original squad's, and a look round every `ELITE_SCAN_EVERY` ticks. The
    /// scorer's line of sight for the team is taken by the same rule the team sees by
    /// (`terrorist_rules`).
    pub fn elite(_sim: &Sim) -> TeamView {
        TeamView { field: crate::sim::squad::FIELD, sight: crate::sim::squad::SIGHT, scan_every: ELITE_SCAN_EVERY as u32, lead: crate::net::bot::Skill::normal(), terrorist_rules: true }
    }
}

/// A run's seed as the game is started with: the run's number put through a splitmix64-style
/// finaliser (ours). The game's own rule sets the low bit of its seed (`seed | 1`), so two runs
/// numbered 2k and 2k+1 would share their terrorists' places and the sim's dice; mixed, they do not.
pub fn mix_seed(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Mission `m` set up as a game played alone sets it up (`Session`), under `rules()`: its set
/// terrorists placed by `seed`, and for a hunt `mission::HUNT_TERRORISTS` random ones started by
/// `seed` as that game starts them (`net::setup::build_sim_hunting`, `mission::place_hunt`), its
/// rules, the plan's insertion point and teams, the team's members, and a bot of `seed` leading in
/// the player's place. The game's data is needed.
pub fn mission_game(m: &Mission, seed: u64) -> Result<Game, String> {
    mission_game_with(m, seed, Ai::Original, Switches::default())
}

/// The elite switches for a run: every part on but those `off` names (`Switches::parse`), and the
/// player's senses as the run's flag has them
pub fn elite_switches(off: &str, player_senses: bool) -> Result<Switches, String> {
    Ok(Switches { player_senses, ..Switches::parse(off)? })
}

/// `mission_game` with the team played by `ai`. Under elite the squad is turned elite with the run's
/// seed (mixed as the game's is) and `off`'s switches, the sim keeps free doors, and each operative
/// has the stats of his plan's actor. `off` is not read under the original.
pub fn mission_game_with(m: &Mission, seed: u64, ai: Ai, off: Switches) -> Result<Game, String> {
    mission_game_brain(m, seed, ai, off, true)
}

/// `m` set up as a game played alone has it, for `rrlab campaign`: the team played by `ai` with
/// `off`'s parts left out, each operative carrying, wearing and called what the plan gives him
/// (`deal`), the teams started by the live start rule, and the sim and the squad going by the rules
/// a game played alone has with the settings as they start (`recording::Rules::live`, kept in
/// `Game::rules`). The run's own seed, headless.
pub fn live_mission_game(m: &Mission, seed: u64, ai: Ai, off: Switches, difficulty: crate::mission::Difficulty) -> Result<Game, String> {
    set_up(m, seed, ai, off, true, Some(difficulty), None)
}

/// `live_mission_game` with the teams on the plan start `plan` makes, given the mission's file and the start rule
pub fn live_mission_game_on(m: &Mission, seed: u64, ai: Ai, off: Switches, difficulty: crate::mission::Difficulty, plan: &PlanStart) -> Result<Game, String> {
    set_up(m, seed, ai, off, true, Some(difficulty), Some(plan))
}

/// `live_mission_game_on` for a hunt asked for `terrorists` of them (`--terrorists`)
pub fn live_hunt_game(m: &Mission, seed: u64, ai: Ai, off: Switches, difficulty: crate::mission::Difficulty, terrorists: usize, plan: &PlanStart) -> Result<Game, String> {
    set_up_asked(m, seed, ai, off, true, Some(difficulty), Some(plan), Some(terrorists))
}

/// The start of a mission's plan, from the mission's file and the start rule
pub type PlanStart<'a> = dyn Fn(&Path, crate::plan::StartRule) -> Option<crate::plan::Start> + 'a;

/// The settings a game played alone starts with, the team played by `ai` with `off`'s parts: the
/// elite brings modern handling unless its `handling` part is off (`Toggles::modern_handling`)
pub fn live_settings(ai: Ai, off: Switches) -> crate::recording::LiveSettings {
    crate::recording::LiveSettings { modern_handling: ai == Ai::Elite && off.handling, ..Default::default() }
}

/// The settings that shape the team as a game played alone starts them, the team played by `ai`
/// with `off`'s parts (`Squad::take_settings`)
pub fn team_settings(ai: Ai, off: Switches) -> crate::sim::squad::TeamSettings {
    crate::sim::squad::TeamSettings::starting(ai.rainbow(), off)
}

/// `mission_game_with`, with `Sim::original_brain` set as `original_brain` says (a live game
/// sets it on, and so does `mission_game_with`)
pub fn mission_game_brain(m: &Mission, seed: u64, ai: Ai, off: Switches, original_brain: bool) -> Result<Game, String> {
    set_up(m, seed, ai, off, original_brain, None, None)
}

/// `mission_game_brain`, or with `live` (the difficulty it is played at) the game
/// `live_mission_game` sets up
fn set_up(m: &Mission, seed: u64, ai: Ai, off: Switches, original_brain: bool, live: Option<crate::mission::Difficulty>, plan: Option<&PlanStart>) -> Result<Game, String> {
    set_up_asked(m, seed, ai, off, original_brain, live, plan, None)
}

#[allow(clippy::too_many_arguments)]
fn set_up_asked(m: &Mission, seed: u64, ai: Ai, off: Switches, original_brain: bool, live: Option<crate::mission::Difficulty>, plan: Option<&PlanStart>, asked: Option<usize>) -> Result<Game, String> {
    use crate::mission;
    let difficulty = live;
    let live = live.is_some();
    let seed = mix_seed(seed);
    let dir = Path::new("data/mission");
    let name = m.file.file_name().ok_or_else(|| format!("{}: no file name", m.file.display()))?.to_string_lossy().to_string();
    let file = crate::util::find_named(dir, &name).ok_or_else(|| format!("{name} is not in data/mission"))?;
    let map = mission::map_of(&file).ok_or_else(|| format!("{}: its level is not in data/map", file.display()))?;
    let model = "data/character/team_hrt/blue_M_a.CRP";
    let setup = crate::net::proto::Setup {
        map: map.display().to_string(), model: model.to_string(), mission: Some(file.display().to_string()), respawn: false, seed,
        difficulty: difficulty.unwrap_or(rules().difficulty),
        ..rules()
    };
    let hunt = mission::kind_of(&file).random_terrorists().then_some(mission::HUNT_TERRORISTS);
    // A live game's terrorists start as a game played alone starts them, at its difficulty and by
    // the live rules (`sim::characters::start_terrorists`), with their roles
    let mut live_roles = None;
    let mut sim = match difficulty {
        Some(d) => crate::net::setup::build_sim_placing(&setup, |path, level, world, c| {
            let mut starts = crate::sim::characters::TerroristStarts { asked, ..crate::sim::characters::TerroristStarts::live(d, &[]) };
            // More than the menu offers takes the uncapped hunt
            starts.hunt.uncapped = asked.is_some_and(|n| n > starts.hunt.most());
            let (npcs, roles) = crate::sim::characters::start_terrorists(path, level, seed, &starts, Vec::new, world, c)?;
            live_roles = Some(roles);
            Ok(npcs)
        }),
        None => crate::net::setup::build_sim_hunting(&setup, hunt),
    }.map_err(|e| format!("{e:#}"))?;
    sim.god = false;
    sim.respawn = false;
    sim.original_brain = original_brain;
    // Where the elite team's far sight counts a place dark, as a game started with its settings has it
    let sky = mission::sky(&map);
    sim.dark_below = crate::elite_night::dark_limit(sky.as_deref(), crate::elite_night::DARK_DEFAULT);
    if crate::elite_night::night_sky(sky.as_deref()) {
        sim.lights = Some(std::rc::Rc::new(crate::lighting::of_level(&map, crate::lighting::DEFAULT_GAMMA)));
    }
    // The scorer's teams side by side at their first place, as before the start in file: the scores
    // these runs are compared with were made so. A live game's by the live start rule.
    let rule = if live && crate::recording::live_plan_execution(&[]) { crate::plan::StartRule::live(seed) } else { crate::plan::StartRule::Before };
    let start = plan.map_or_else(|| mission::insertion_of(&file, rule), |plan| plan(&file, rule));
    let spot = |sim: &Sim, p: V3| [p[0], sim.world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]), p[2]];
    let first = match &start {
        Some(s) => s.spots(|_| None)[s.place],
        None => *crate::levels::find_mission_spawns(&map).first().ok_or("no place to start")?,
    };
    let feet = spot(&sim, first);
    let slot = sim.add_player(feet).ok_or("no room for the lead")?;
    if live {
        sim.players[slot].own = true;
    }
    // The mission's rules, as a game played alone has them
    let roles = match live_roles {
        Some(roles) => roles,
        None => {
            let mut teams = mission::read(&file).map_err(|e| format!("{e:#}"))?;
            // A hunt's teams as the game above started them: the same draws from the same seed
            if let Some(count) = hunt {
                mission::place_hunt(&mut teams, count, sim.level.as_ref(), seed).map_err(|e| format!("{e:#}"))?;
            }
            crate::sim::rules::roles_of(&teams)
        }
    };
    if !roles.is_empty() && roles.len() == sim.npcs.len() {
        let layout = mission::layout(&file);
        let conditions = mission::conditions(&file)?;
        sim.start_rules(crate::sim::rules::MissionRules::new(mission::kind_of(&file), conditions, roles, layout.extraction));
    }
    if live {
        // The player's kit, and the mission's objects for the kits to work on, as a game's start
        // deals them
        crate::deal::player(&mut sim, None, slot, start.as_ref(), None);
        sim.gadgets.objects = crate::gadget::read_objects(&file);
        sim.gadgets.quiet_rooms = mission::quiet_rooms(&file);
        // The ladders and the floors the team's grid crosses, as the live rules have them
        sim.use_live_ladders(&[]);
        sim.set_stair_floor_fix(crate::recording::live_stair_floor_fix(&[]));
    }
    // The team, and the plan's other teams, each running its plan
    let others = start.as_ref().filter(|s| s.teams.iter().any(|t| t.number != s.team));
    let mut starts = vec![feet];
    for t in others.iter().flat_map(|s| &s.teams) {
        starts.push(spot(&sim, t.at));
    }
    let map_name = map.display().to_string();
    let mut squad = crate::sim::squad::Squad::new(Some(crate::net::tactics::Navigation::for_squad_from(&sim, &map_name, &starts)));
    // Room for every team at the team_size setting's size, as a game played alone makes
    sim.make_room_for(crate::shell::roster_page::roster_room().max(start.as_ref().map_or(0, |s| s.men())));
    match &start {
        Some(s) => {
            let wanted = if others.is_some() { s.mates.len() } else { s.crew_now().len() }.min(crate::sim::squad::MAX_TEAM);
            let spots: Vec<V3> = s.spots(|_| None).into_iter().enumerate().filter(|(k, _)| *k != s.place).map(|(_, p)| p).collect();
            squad.enlist_at(&mut sim, slot, &spots, wanted);
        }
        None => {
            let spawns = crate::levels::find_mission_spawns(&map);
            squad.enlist(&mut sim, slot, &spawns, 3);
        }
    }
    // The player's team has its plan whether the plan has other teams or not
    if let Some((s, own)) = start.as_ref().and_then(|s| Some((s, s.own_team()?))) {
        squad.set_plan(s.team, &own.orders, true);
    }
    if let Some(s) = others {
        for plan in s.teams.iter().filter(|t| t.number != s.team) {
            let mut team = squad.sibling();
            team.raise_team(&mut sim, &plan.spots(|_| None), plan.yaw);
            team.set_plan(plan.number, &plan.orders, false);
            squad.add_team(team);
        }
    }
    let nav = Some(crate::net::tactics::Navigation::for_map(&sim, &map_name, None));
    let view = match ai {
        Ai::Original => TeamView::original(),
        Ai::Elite => TeamView::elite(&sim),
    };
    if live {
        // The team's settings as a game played alone gives them (`set_team_ai`)
        squad.take_settings(&team_settings(ai, off), seed);
    }
    if ai == Ai::Elite {
        if !live {
            squad.set_switches(off);
            squad.set_ai(ai.rainbow(), seed);
        }
        sim.free_doors = true;
        // Each operative's stats from the actor of his place in the plan, as the game deals them
        // (a live game's are dealt with its kits below)
        if let Some(s) = start.as_ref().filter(|_| !live) {
            for (slot, look) in operative_looks(s, slot, Some(&squad)) {
                if let Some(actor) = crate::sim::characters::dress_operative(look).1 {
                    squad.set_stats(slot, crate::sim::brain::skill::Stats::of(&actor));
                }
            }
        }
    }
    let mut rules = None;
    if live {
        // Each operative's kit, uniform, name and stats, then the live rules, as a game played
        // alone deals and applies them on its first frame
        let mut dealt = Some(squad);
        crate::deal::team(&mut sim, None, slot, &mut dealt, start.as_ref(), start.as_ref(), start.is_some());
        squad = dealt.ok_or("the squad was not dealt")?;
        let live = crate::recording::Rules::live(&live_settings(ai, off), squad.frees_doors(), &[]);
        live.apply(&mut sim);
        squad.room_entry = live.room_entry;
        rules = Some(live);
    }
    let lead = crate::net::bot::Bot::new(view.lead, seed);
    Ok(Game { sim, squad, lead, nav, slot, view, rules })
}

/// What an operative carries as his game starts: his guns' files, his grenades' names with how
/// many, and the armour he wears
#[derive(Clone, Debug, PartialEq)]
pub struct Carried {
    pub slot: usize,
    pub guns: Vec<String>,
    pub grenades: Vec<(String, u32)>,
    pub armour: crate::gfcm::BodyArmor,
}

/// What each operative carries: the player `me`, then every team's members
pub fn carried(sim: &Sim, squad: &crate::sim::squad::Squad, me: usize) -> Vec<Carried> {
    let slots = std::iter::once(me).chain(squad.teams().flat_map(|t| t.members().iter().map(|m| m.slot)));
    slots.filter_map(|slot| sim.players.get(slot).map(|p| Carried {
        slot,
        guns: p.arms.held.iter().map(|h| h.weapon.file.clone()).collect(),
        grenades: p.gear.items.iter().map(|i| (i.def.name.clone(), i.full)).collect(),
        armour: p.armor,
    })).collect()
}

/// Each operative's slot with the plan's look for him, as a game played alone deals them: the
/// player, the team's members in the order of the plan's places then the fill-ins, then each
/// other team's members. Without a squad, only the player's.
pub fn operative_looks<'a>(start: &'a crate::plan::Start, me: usize, squad: Option<&crate::sim::squad::Squad>) -> Vec<(usize, &'a crate::plan::Look)> {
    let mut looks: Vec<(usize, &crate::plan::Look)> = start.looks.get(start.place).map(|l| (me, l)).into_iter().collect();
    looks.extend(squad.iter().flat_map(|q| q.members()).map(|m| m.slot)
        .zip(start.looks.iter().enumerate().filter(|(k, _)| *k != start.place).map(|(_, l)| l).chain(&start.other_looks)));
    for team in squad.iter().flat_map(|sq| sq.teams().skip(1)) {
        let Some(plan) = start.teams.iter().find(|p| p.number == team.team.number) else { continue };
        looks.extend(team.members().iter().map(|m| m.slot).zip(plan.members.iter().map(|op| &op.look)));
    }
    looks
}

/// What the game's telemetry (`telemetry::AiWatch`) said of a death's fight: who knew of the
/// other first when the killer was first met (`member`, `terrorist`, `both`; per terrorist, the
/// first meeting in the run), and whether the member had seen its killer before it died. Every
/// team's members are watched; the lead is not a member, so its deaths have no `saw_first`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Telemetry {
    pub first_contact: Option<&'static str>,
    pub saw_first: Option<bool>,
}

/// An operative's death, as judged
#[derive(Clone, Debug, PartialEq)]
pub struct Judged {
    /// The death in the log (`FightEvent::Death`)
    pub death: FightEvent,
    /// How often the victim's AI looked round when they died (ticks), 0 for the lead
    pub period: u32,
    /// Whether the ambush class could be judged for this death (`ambushed`)
    pub ambush_measured: bool,
    pub avoidable: Option<Avoidable>,
    pub through_geometry: bool,
    pub trace: Option<DeathTrace>,
    /// The cover ExposedWithCoverNear looked at, found or not, with the exposure it weighed
    pub cover: Option<Cover>,
    pub first: FirstSight,
    pub telemetry: Telemetry,
}

/// A mission played
#[derive(Clone, Debug)]
pub struct Played {
    pub log: FightLog,
    /// `won`, `lost`, or `unfinished` (out of time, or no rules to decide it)
    pub outcome: &'static str,
    /// The string-table id of the condition that failed it, when one did
    pub failure: Option<String>,
    pub seconds: f32,
    pub deaths: Vec<Judged>,
    pub terrorists: usize,
    pub terrorists_down: usize,
    /// The time the operatives spent alive, all together, in seconds
    pub operative_seconds: f32,
    /// The time the operatives spent alive while a fight was on (`FIGHT_AFTER`), all together: those
    /// the squad's AI drove, and the lead the bot drove
    pub squad_fight_seconds: f32,
    pub lead_fight_seconds: f32,
    /// How long each tick took by the wall clock, in milliseconds: the whole of it, the lead bot's
    /// and the squad's thinking, the game's tick with the terrorists' and the fight log's writing
    /// (a measure of the machine: it differs from run to run, and is no part of the log)
    pub tick_ms: Vec<f32>,
    /// How long all the squad's AI took each tick by the wall clock, in milliseconds (`ai_ms`): its
    /// decisions (every team's plan, thinking, hearing and calls), the tactical maps' upkeep, and the
    /// planner's and lines' slices. Wall clock too.
    pub squad_ai_ms: Vec<f32>,
    /// How long the tactical maps' upkeep took each tick by the wall clock, in milliseconds; empty
    /// when they were off (`play_with`). Wall clock too.
    pub tactical_ms: Vec<f32>,
    /// Every time a team member was told stuck (`AiEvent::MemberStuck`), over every team
    pub stuck: Vec<Stuck>,
    /// Those events gathered by place (`stuck_clusters`), the room of each centre read from the level
    pub stuck_clusters: Vec<StuckCluster>,
    /// How many times a man stepped aside for another, and how many times a stuck man turned his collision off
    /// (`AiEvent::People`, `Sim::human_collision`)
    pub people: [usize; 2],
}

/// A team member told stuck: when, which slot, where its feet were, how long it had been stuck, and
/// whether it was put back on its path
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stuck {
    pub t: f32,
    pub slot: usize,
    pub at: V3,
    pub secs: f32,
    pub put_back: bool,
}

/// Stuck events within this flat distance of a cluster's first event are one place (a sweep's
/// tooling choice, not a game rule)
pub const STUCK_RADIUS: f32 = 150.0;
/// ... and within this height of it: one floor band (a floor is about two eye heights, 165)
pub const STUCK_BAND: f32 = 150.0;

/// Stuck events gathered into one place
#[derive(Clone, Debug, PartialEq)]
pub struct StuckCluster {
    pub count: usize,
    pub put_back: usize,
    /// The mean of the events' places
    pub centre: V3,
    /// The room whose floor is under the centre, when there is one
    pub room: Option<u32>,
}

/// `events` gathered by place: each event joins the first cluster whose first event is within
/// `STUCK_RADIUS` flat and `STUCK_BAND` high of it, else begins a cluster. Biggest first. `room`
/// names the room under a point.
pub fn stuck_clusters(events: &[Stuck], room: impl Fn(V3) -> Option<u32>) -> Vec<StuckCluster> {
    let mut groups: Vec<(V3, Vec<&Stuck>)> = Vec::new();
    for e in events {
        let near = |first: &V3| ((first[0] - e.at[0]).powi(2) + (first[2] - e.at[2]).powi(2)).sqrt() <= STUCK_RADIUS && (first[1] - e.at[1]).abs() <= STUCK_BAND;
        match groups.iter_mut().find(|(first, _)| near(first)) {
            Some((_, g)) => g.push(e),
            None => groups.push((e.at, vec![e])),
        }
    }
    let mut out: Vec<StuckCluster> = groups.into_iter().map(|(_, g)| {
        let n = g.len() as f32;
        let centre = [0, 1, 2].map(|k| g.iter().map(|e| e.at[k]).sum::<f32>() / n);
        StuckCluster { count: g.len(), put_back: g.iter().filter(|e| e.put_back).count(), centre, room: room(centre) }
    }).collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then(a.centre[0].total_cmp(&b.centre[0])).then(a.centre[2].total_cmp(&b.centre[2])));
    out
}

/// A fight is on (ours): while any operative and any terrorist have a clear scorer's line either
/// way, and for this long after any shot. The headline's exposure is the operatives' time alive
/// while one is on, so a mission that idles after its fight does not dilute it.
pub const FIGHT_AFTER: f32 = 5.0;

/// Plays `game` for at most `seconds`, or until the mission ends or every operative is down,
/// with a fight log attached, the scorer's line of sight and rooms in it, and each death judged
/// as it happens (against the level as it stands then)
pub fn play(game: Game, seconds: f32) -> Played {
    play_with(game, seconds, false)
}

/// `play`, with the tactical maps when `tactical`: the squad builds them at the start, the cover map
/// is scanned whole there (the scorer is offline), and an exposed death keeps its class only when
/// cover was near in it (`classify_with`). Nothing in the game reads the maps, so the fight is the
/// same either way; the upkeep of each tick is timed (`Played::tactical_ms`).
pub fn play_with(game: Game, seconds: f32, tactical: bool) -> Played {
    play_watched(game, seconds, tactical, &mut |_, _, _| {})
}

/// `play_with`, calling `hook` with the game and the squad after each tick's squad thinking (a
/// tool's own sampling of the run, and the go codes its stand-in human presses)
pub fn play_watched(mut game: Game, seconds: f32, tactical: bool, hook: &mut dyn FnMut(&mut Sim, &mut crate::sim::squad::Squad, &[crate::sim::Event])) -> Played {
    let mut cover: Option<(CoverMap, std::rc::Rc<crate::net::tactics::Navigation>)> = None;
    if tactical {
        game.squad.tactical_on = true;
        game.squad.build_tactical(&game.sim, game.slot);
        if let Some(st) = game.squad.tactical() {
            let origin = game.sim.players.get(game.slot).filter(|p| p.active).map(|p| p.player.pos);
            let mut map = CoverMap::candidates(&st.nav.grid, &st.maps.mesh, &st.maps.rooms, origin, &game.sim.world);
            map.scan_all(&game.sim.world, &st.nav.grid);
            cover = Some((map, st.nav.clone()));
        }
    }
    let walk = |world: &CollisionWorld, feet: V3| match &cover {
        Some((_, nav)) => nav.grid.distances(world, feet, &world.floor_rooms(feet), &[]),
        None => Vec::new(),
    };
    let check = cover.as_ref().map(|(map, _)| CoverCheck { map, walk: &walk });
    let sim = &mut game.sim;
    sim.fight_log = Some(FightLog::new());
    let operatives: Vec<usize> = (0..sim.players.len()).filter(|&s| sim.players[s].active).collect();
    let terrorists: Vec<usize> = (0..sim.npcs.len()).filter(|&i| sim.npcs[i].mind.is_some()).collect();
    let mut deaths = Vec::new();
    let mut tick_ms = Vec::new();
    let mut squad_ai_ms = Vec::new();
    let mut tactical_ms = Vec::new();
    game.squad.time_thinking();
    let mut slot = game.slot;
    let mut judged = 0;
    let mut ai_watch = crate::telemetry::AiWatch::default();
    let mut contacts: BTreeMap<usize, &'static str> = BTreeMap::new();
    let mut member_deaths: BTreeMap<usize, bool> = BTreeMap::new();
    let mut stuck: Vec<Stuck> = Vec::new();
    let mut people = [0; 2];
    let mut people_seen = game.squad.events.len();
    let mut fight_until = f32::NEG_INFINITY;
    let mut squad_fight_seconds = 0.0;
    let mut lead_fight_seconds = 0.0;
    for _ in 0..(seconds / TICK).round() as usize {
        let started = std::time::Instant::now();
        let input = game.lead.think(&game.sim, game.nav.as_ref(), slot, &crate::net::client::Frame::default(), crate::net::round::RoundState::default());
        let events = game.squad.tick(&mut game.sim, slot, input);
        // The men's yields and collision-offs of the tick, read once each
        for e in game.squad.events.get(people_seen..).unwrap_or_default() {
            match e {
                crate::telemetry::AiEvent::People { what: "yield", .. } => people[0] += 1,
                crate::telemetry::AiEvent::People { what: "collision_off", .. } => people[1] += 1,
                _ => {}
            }
        }
        people_seen = game.squad.events.len();
        tick_ms.push(started.elapsed().as_secs_f32() * 1000.0);
        squad_ai_ms.push(ai_ms(&game.squad));
        if check.is_some() {
            tactical_ms.push(game.squad.tactical_upkeep().unwrap_or_default().as_secs_f32() * 1000.0);
        }
        // What the telemetry makes of the tick, beside the scorer's own: every team's members
        let mut told = ai_watch.observe(&game.sim, &game.squad, slot, &events);
        for team in game.squad.teams().skip(1) {
            told.extend(ai_watch.observe(&game.sim, team, usize::MAX, &events));
        }
        // The stuck notes each team's squad keeps itself (`told` has only what telemetry reads), each once
        for team in game.squad.teams() {
            for e in &team.events {
                if let crate::telemetry::AiEvent::MemberStuck { t, slot, at, secs, put_back } = e {
                    let (t, slot, at, secs, put_back) = (*t, *slot, *at, *secs, *put_back);
                    if !stuck.iter().rev().take(64).any(|s| s.t == t && s.slot == slot && s.secs == secs && s.put_back == put_back) {
                        stuck.push(Stuck { t, slot, at, secs, put_back });
                    }
                }
            }
        }
        // Who is a teammate (and not the lead) as the tick's deaths happened
        let members: BTreeSet<usize> = game.squad.teams().flat_map(|t| t.members().iter().map(|m| m.slot)).collect();
        // Each team's operatives as the tick's deaths happened: the lead's team has the lead too
        let teams_now: Vec<Vec<usize>> = game.squad.teams().enumerate()
            .map(|(k, t)| t.members().iter().map(|m| m.slot).chain((k == 0).then_some(slot)).collect()).collect();
        for e in told {
            match e {
                crate::telemetry::AiEvent::FirstContact { npc, by, .. } => {
                    contacts.entry(npc).or_insert(by);
                }
                crate::telemetry::AiEvent::MemberDeath { slot, saw_first, .. } => {
                    member_deaths.entry(slot).or_insert(saw_first);
                }
                _ => {}
            }
        }
        if let Some(next) = game.squad.hand_over(&mut game.sim, slot) {
            slot = next;
        }
        hook(&mut game.sim, &mut game.squad, &events);
        let sim = &mut game.sim;
        watch(sim, &game.squad, &game.view, &operatives, &terrorists);
        // Each new death: where every standing terrorist's eye was, then the verdict, against the
        // level as it stands now
        let log = sim.fight_log.as_mut().expect("the fight log");
        let new: Vec<FightEvent> = log.events[judged..].iter().filter(|e| matches!(e, FightEvent::Death { .. })).cloned().collect();
        let shot = log.events[judged..].iter().any(|e| matches!(e, FightEvent::Shot { .. }));
        for d in &new {
            let FightEvent::Death { tick, victim, .. } = d else { continue };
            let eyes = terrorists.iter().filter(|&&i| sim.npcs[i].in_play() && !sim.npcs[i].health.is_dead()).map(|&i| (i, terrorist_eye(&sim.world, &sim.npcs[i]))).collect();
            log.events.push(FightEvent::Eyes { tick: *tick, victim: *victim, eyes });
            if let Some(team) = teams_now.iter().find(|t| t.contains(victim)) {
                log.events.push(FightEvent::Team { tick: *tick, victim: *victim, slots: team.clone() });
            }
        }
        let log = sim.fight_log.as_ref().expect("the fight log");
        for d in new {
            let FightEvent::Death { victim, .. } = &d else { continue };
            let period = if members.contains(victim) { game.view.scan_every } else { 0 };
            deaths.push(Judged {
                period,
                ambush_measured: ambushed(&d, log).is_some(),
                avoidable: classify_with(&d, log, &sim.world, check.as_ref()),
                through_geometry: through_geometry(&d, &sim.world),
                trace: death_trace(&d, &sim.world),
                cover: cover_near(&d, log, &sim.world),
                first: FirstSight::default(),
                telemetry: Telemetry::default(),
                death: d,
            });
        }
        judged = log.events.len();
        // The operatives' time alive while a fight is on
        if shot {
            fight_until = sim.time + FIGHT_AFTER;
        }
        if log.any_line_clear() || sim.time <= fight_until {
            for &s in operatives.iter().filter(|&&s| alive(sim, s)) {
                // Whose time it is: the squad's AI drives its members, the bot the lead
                if members.contains(&s) { squad_fight_seconds += TICK } else { lead_fight_seconds += TICK }
            }
        }
        let ended = sim.rules.as_ref().is_some_and(|r| r.ended.is_some());
        if ended || operatives.iter().all(|&s| !alive(sim, s)) {
            break;
        }
    }
    let sim = &mut game.sim;
    let log = sim.fight_log.take().expect("the fight log");
    // Who saw whom first needs the whole fight before each death, which the log now has
    for d in &mut deaths {
        let FightEvent::Death { victim, killer, .. } = &d.death else { continue };
        d.first = first_sight(&d.death, &log, d.period);
        d.telemetry = Telemetry { first_contact: killer.and_then(|k| contacts.get(&k).copied()), saw_first: member_deaths.get(victim).copied() };
    }
    let failure = sim.mission_status().and_then(|s| s.failure);
    let outcome = match sim.mission_status().map(|s| s.outcome) {
        Some(crate::objectives::Outcome::Complete) => "won",
        Some(crate::objectives::Outcome::Failed(_)) => "lost",
        _ => "unfinished",
    };
    let end = sim.tick_number();
    let died: BTreeMap<usize, u32> = log.events.iter().filter_map(|e| match e {
        FightEvent::Death { tick, victim, .. } => Some((*victim, *tick)),
        _ => None,
    }).collect();
    let operative_seconds = operatives.iter().map(|s| died.get(s).copied().unwrap_or(end) as f32 * TICK).sum();
    Played {
        outcome,
        failure,
        seconds: sim.time,
        deaths,
        terrorists: terrorists.len(),
        terrorists_down: terrorists.iter().filter(|&&i| sim.npcs[i].health.is_dead()).count(),
        operative_seconds,
        squad_fight_seconds,
        lead_fight_seconds,
        tick_ms,
        squad_ai_ms,
        tactical_ms,
        stuck_clusters: stuck_clusters(&stuck, |p| sim.world.floor_room(p)),
        stuck,
        people,
        log,
    }
}

/// All the squad's AI time of the last tick, in milliseconds by the wall clock: its decisions, the
/// upkeep of the tactical maps, and the planner's and lines' slices
pub fn ai_ms(squad: &crate::sim::squad::Squad) -> f32 {
    let (planner, lines) = squad.tactical_planning().unwrap_or_default();
    (squad.thinking().unwrap_or_default() + squad.tactical_upkeep().unwrap_or_default() + planner + lines).as_secs_f32() * 1000.0
}

fn alive(sim: &Sim, slot: usize) -> bool {
    sim.players.get(slot).is_some_and(|p| p.active && p.respawn_at.is_none() && p.hp > 0.0)
}

/// A terrorist's eye, as its own sight test places it
fn terrorist_eye(world: &CollisionWorld, n: &crate::sim::characters::Npc) -> V3 {
    [n.pos[0], n.floor + world.params().eye_of(crate::sim::terrorist::kneels(n.stance), n.eye_drop), n.pos[2]]
}

/// The scorer's own watch over a tick: the room each operative's feet are in, and every
/// `LOS_EVERY` ticks the line of sight each way between each operative and each terrorist
/// standing. Each side looks with its own AI's cone, range and eye, read from the same data the
/// AI reads; only the line test is the scorer's (`CollisionWorld::line_hit`, eye to chest or head):
/// - a terrorist: `Mind::could_see` (its alertness's cone, its mission sight times how visible
///   the operative is, all round within `CLOSE`); a glimpse is no sight;
/// - a teammate: the team's `TeamView` sight and field either side of the way it faces, or all
///   round for a while after it was hit, to the terrorist's chest (as its scan aims);
/// - the lead (a bot): its skill's sight and field either side of where it looks.
/// Beside them, each pair's bare line (`Open`): clear either way, eye to chest or head, whatever
/// way either faces, within the terrorist's own sight.
fn watch(sim: &mut Sim, squad: &crate::sim::squad::Squad, view: &TeamView, operatives: &[usize], terrorists: &[usize]) {
    use crate::net::bot::{angle_between, yaw_of};
    let tick = sim.tick_number();
    let now = sim.time;
    let mut rooms = Vec::new();
    for &s in operatives {
        if alive(sim, s) {
            rooms.push((s, sim.world.floor_room(sim.players[s].player.pos)));
        }
    }
    let mut lines = Vec::new();
    let mut opens = Vec::new();
    if tick % LOS_EVERY == 0 {
        let world = &sim.world;
        let lead_skill = view.lead;
        for &s in operatives {
            let p = &sim.players[s];
            let up = alive(sim, s);
            let eye = sim.eye(s);
            let member = squad.teams().flat_map(|t| t.members().iter()).find(|m| m.slot == s);
            // Its view: the way it faces (a view's yaw), how far either side and how far out, or all round
            let (facing, field, range, all_round) = match member {
                Some(m) => {
                    let (facing, all_round) = m.view(now);
                    (facing, view.field, view.sight, all_round)
                }
                None => (crate::sim::dequantize(p.look.0), lead_skill.field, lead_skill.sight, false),
            };
            let (chest, head) = chest_and_head(world, p.player.pos, p.player.crouched);
            let visible = crate::sim::terrorist::visibility(p.player.crouched, p.aim.pace != crate::sim::aim::Pace::Stopped);
            for &i in terrorists {
                let n = &sim.npcs[i];
                let standing = up && !n.health.is_dead();
                let crouched = crate::sim::terrorist::kneels(n.stance);
                let (n_chest, n_head) = chest_and_head(world, [n.pos[0], n.floor, n.pos[2]], crouched);
                // The operative's look at the terrorist
                let to = sub3(n_chest, eye);
                let d = crate::util::dist3(eye, n_chest);
                let in_sight = if view.terrorist_rules && member.is_some() {
                    // As the elite members look: the team's field and range, scaled by how each
                    // stands and moves, with the terrorists' all-round close range
                    let seen_as = crate::sim::terrorist::visibility(crouched, n.walking);
                    let reach = range * crate::sim::squad::elite_sight_factor(sim, s);
                    d > 1.0 && if all_round {
                        d <= reach * seen_as
                    } else {
                        crate::sim::brain::perceive::in_view(&crate::sim::brain::perceive::operative_view(reach, field), eye, -facing, n_chest, seen_as)
                    }
                } else {
                    d <= range && d > 1.0 && (all_round || angle_between(facing, yaw_of(to)).abs() <= field)
                };
                let mine = standing && in_sight && (clear(world, eye, n_chest) || ((member.is_none() || view.terrorist_rules) && clear(world, eye, n_head)));
                lines.push((Actor::Player(s), Actor::Npc(i), mine));
                // The terrorist's at the operative
                let theirs = standing && n.mind.as_ref().is_some_and(|mind| {
                    let n_eye = terrorist_eye(world, n);
                    let factor = crate::sim::terrorist::sight_factor(n.stance, n.walking && mind.gait == crate::sim::characters::Gait::Run);
                    mind.could_see(n_eye, n.yaw, chest, visible * factor) && (clear(world, n_eye, chest) || clear(world, n_eye, head))
                });
                lines.push((Actor::Npc(i), Actor::Player(s), theirs));
                // The bare line between them
                let open = mine || theirs || (standing && n.mind.as_ref().is_some_and(|mind| {
                    let n_eye = terrorist_eye(world, n);
                    crate::util::dist3(eye, n_chest) <= mind.sight
                        && (clear(world, eye, n_chest) || clear(world, eye, n_head) || clear(world, n_eye, chest) || clear(world, n_eye, head))
                }));
                opens.push((s, i, open));
            }
        }
    }
    let log = sim.fight_log.as_mut().expect("the fight log");
    for (s, room) in rooms {
        log.room(tick, s, room);
    }
    for (by, of, clear) in lines {
        log.line_of_sight(tick, by, of, clear);
    }
    for (s, i, clear) in opens {
        log.open(tick, s, i, clear);
    }
}

fn sub3(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

// ---------------------------------------------------------------------------------------------
// The report

/// A rate's 95% confidence interval: `k` events in `exposure`, the cube-root approximation to the
/// exact Poisson interval
pub fn rate_interval(k: usize, exposure: f32) -> (f32, f32) {
    if exposure <= 0.0 {
        return (f32::NAN, f32::NAN);
    }
    const Z: f32 = 1.959_964;
    let k = k as f32;
    let low = if k == 0.0 { 0.0 } else { k * (1.0 - 1.0 / (9.0 * k) - Z / (3.0 * k.sqrt())).powi(3) };
    let k1 = k + 1.0;
    let high = k1 * (1.0 - 1.0 / (9.0 * k1) + Z / (3.0 * k1.sqrt())).powi(3);
    (low / exposure, high / exposure)
}

/// How many times the runs are drawn again for a bootstrap interval, and the draw's seed (ours:
/// fixed, so the report is the same each time)
pub const BOOTSTRAP: usize = 2000;
pub(crate) const BOOTSTRAP_SEED: u64 = 0x5c0e;

/// A rate per hour over runs, each (events, seconds of exposure): the pooled rate, and its 95%
/// interval by drawing the runs again with replacement (`BOOTSTRAP` times, seeded), which keeps
/// the deaths of a run together as the Poisson interval does not
pub fn bootstrap(runs: &[(usize, f32)]) -> (f32, f32, f32) {
    let rate = |rs: &mut dyn Iterator<Item = (usize, f32)>| {
        let (k, s) = rs.fold((0usize, 0.0f32), |a, r| (a.0 + r.0, a.1 + r.1));
        if s > 0.0 { k as f32 / (s / 3600.0) } else { f32::NAN }
    };
    let point = rate(&mut runs.iter().copied());
    if runs.is_empty() {
        return (f32::NAN, f32::NAN, f32::NAN);
    }
    let mut rng = BOOTSTRAP_SEED;
    let mut draws: Vec<f32> = (0..BOOTSTRAP).map(|_| {
        let n = runs.len();
        let mut pick = (0..n).map(|_| runs[(crate::util::next_rng(&mut rng) >> 33) as usize % n]);
        rate(&mut pick)
    }).filter(|r| r.is_finite()).collect();
    draws.sort_by(f32::total_cmp);
    if draws.is_empty() {
        return (point, f32::NAN, f32::NAN);
    }
    let at = |q: f32| draws[((draws.len() - 1) as f32 * q).round() as usize];
    (point, at(0.025), at(0.975))
}

fn mean(xs: &[f32]) -> f32 {
    if xs.is_empty() { f32::NAN } else { xs.iter().sum::<f32>() / xs.len() as f32 }
}

fn p95(xs: &[f32]) -> f32 {
    if xs.is_empty() {
        return f32::NAN;
    }
    let mut v = xs.to_vec();
    v.sort_by(f32::total_cmp);
    v[((v.len() - 1) as f32 * 0.95).round() as usize]
}

/// A number for JSON: null when it is not one
fn num(x: f32, places: usize) -> String {
    if x.is_finite() { format!("{x:.places$}") } else { "null".to_string() }
}

fn text(s: &str) -> String {
    format!("{s:?}")
}

impl Judged {
    /// Who drove the victim when it died (ours): `squad`, the squad's AI, whose deaths the
    /// headline judges; or `lead_bot`, the scripted bot that stands in for the player as the
    /// team's lead (and takes over the next operative when the lead falls), reported beside it.
    /// The victim's scan period then is 0 for the bot lead.
    pub fn controller(&self) -> &'static str {
        if self.period == 0 { "lead_bot" } else { "squad" }
    }
}

/// The rates the report gives, each per fight hour: all avoidable deaths, those besides
/// ExposedWithCoverNear, and ExposedWithCoverNear deaths of victims not firing back
pub const MEASURES: [&str; 3] = ["avoidable", "avoidable_besides_exposed", "exposed_not_engaged"];

/// What the deaths of one controller add up to over runs
#[derive(Default)]
struct Side {
    deaths: usize,
    avoidable: BTreeMap<Avoidable, usize>,
    exposed_engaged: usize,
    exposed_not_engaged: usize,
    /// Deaths the ambush class could be judged for
    ambush_measured: usize,
    flagged: usize,
    fight_seconds: f32,
    /// Each run's counts of the `MEASURES`, and its fight seconds for this controller
    per_run: Vec<([usize; 3], f32)>,
}

impl Side {
    fn add<'a>(&mut self, deaths: impl Iterator<Item = &'a Judged>, fight_seconds: f32) {
        let mut counts = [0usize; 3];
        for d in deaths {
            self.deaths += 1;
            self.flagged += usize::from(d.first.disagreement.is_some());
            self.ambush_measured += usize::from(d.ambush_measured);
            let Some(a) = d.avoidable else { continue };
            *self.avoidable.entry(a).or_default() += 1;
            // Counted by class, but out of the avoidable rates
            if !a.is_avoidable() {
                continue;
            }
            counts[0] += 1;
            if a == Avoidable::ExposedWithCoverNear {
                if d.cover.as_ref().is_some_and(|c| c.engaged) {
                    self.exposed_engaged += 1;
                } else {
                    self.exposed_not_engaged += 1;
                    counts[2] += 1;
                }
            } else {
                counts[1] += 1;
            }
        }
        self.fight_seconds += fight_seconds;
        self.per_run.push((counts, fight_seconds));
    }

    /// The deaths of the classes that count as avoidable (not `ExposedNoCoverNear`)
    fn avoidable_total(&self) -> usize {
        self.avoidable.iter().filter(|(a, _)| a.is_avoidable()).map(|(_, n)| n).sum()
    }

    /// The deaths of no class: not avoidable by any of ours, or not judged
    fn unclassed(&self) -> usize {
        self.deaths - self.avoidable.values().sum::<usize>()
    }

    /// Measure `m`'s rate per fight hour, with its bootstrap interval
    fn rate(&self, m: usize) -> (f32, f32, f32) {
        bootstrap(&self.per_run.iter().map(|r| (r.0[m], r.1)).collect::<Vec<_>>())
    }

    fn json(&self) -> String {
        let classes: Vec<String> = Avoidable::ALL.iter().map(|a| {
            let n = self.avoidable.get(a).copied().unwrap_or(0);
            // Null when no death could be judged for it: `ambush_measured_deaths` says so
            let shown = if *a == Avoidable::AmbushedFromUnclearedRoom && self.ambush_measured == 0 { "null".to_string() } else { n.to_string() };
            format!("{}:{shown}", text(a.name()))
        }).collect();
        let (low, high) = rate_interval(self.avoidable_total(), self.fight_seconds / 3600.0);
        let rates: Vec<String> = MEASURES.iter().enumerate().map(|(m, name)| {
            let (r, lo, hi) = self.rate(m);
            let poisson = if m == 0 { format!(",\"ci95_poisson\":[{},{}]", num(low, 3), num(high, 3)) } else { String::new() };
            format!("\"{name}_per_fight_hour\":{{\"rate\":{},\"ci95_bootstrap\":[{},{}]{poisson}}}", num(r, 3), num(lo, 3), num(hi, 3))
        }).collect();
        format!("{{\"deaths\":{},\"avoidable_deaths\":{},\"avoidable_by_class\":{{{}}},\"unclassed_deaths\":{},\"ambush_measured_deaths\":{},\"exposed_with_cover_near_engaged\":{},\
\"exposed_with_cover_near_not_engaged\":{},\"disagreements\":{},\"fight_hours\":{},{}}}",
            self.deaths, self.avoidable_total(), classes.join(","), self.unclassed(), self.ambush_measured, self.exposed_engaged, self.exposed_not_engaged, self.flagged,
            num(self.fight_seconds / 3600.0, 4), rates.join(","))
    }
}

/// What the runs of a mission add up to: the missions' outcome, and each controller's deaths
#[derive(Default)]
struct Sum {
    runs: usize,
    won: usize,
    lost: usize,
    unfinished: usize,
    through_geometry: usize,
    terrorists: usize,
    terrorists_down: usize,
    operative_seconds: f32,
    squad: Side,
    lead: Side,
    tick_ms: Vec<f32>,
    squad_ai_ms: Vec<f32>,
    tactical_ms: Vec<f32>,
}

impl Sum {
    fn add(&mut self, p: &Played) {
        self.runs += 1;
        match p.outcome {
            "won" => self.won += 1,
            "lost" => self.lost += 1,
            _ => self.unfinished += 1,
        }
        self.through_geometry += p.deaths.iter().filter(|d| d.through_geometry).count();
        self.squad.add(p.deaths.iter().filter(|d| d.controller() == "squad"), p.squad_fight_seconds);
        self.lead.add(p.deaths.iter().filter(|d| d.controller() == "lead_bot"), p.lead_fight_seconds);
        self.terrorists += p.terrorists;
        self.terrorists_down += p.terrorists_down;
        self.operative_seconds += p.operative_seconds;
        self.tick_ms.extend_from_slice(&p.tick_ms);
        self.squad_ai_ms.extend_from_slice(&p.squad_ai_ms);
        self.tactical_ms.extend_from_slice(&p.tactical_ms);
    }

    fn json(&self) -> String {
        format!(
            "{{\"runs\":{},\"missions_won\":{},\"missions_lost\":{},\"missions_unfinished\":{},\"terrorists_down\":{},\"terrorists\":{},\
\"operative_deaths\":{},\"through_geometry\":{},\"operative_hours\":{},\"squad\":{},\"lead_bot\":{},\"tick_ms\":{},\"squad_ai_ms_per_tick\":{},\"tactical_ms\":{}}}",
            self.runs, self.won, self.lost, self.unfinished, self.terrorists_down, self.terrorists, self.squad.deaths + self.lead.deaths, self.through_geometry,
            num(self.operative_seconds / 3600.0, 4), self.squad.json(), self.lead.json(), timing_json(&self.tick_ms), timing_json(&self.squad_ai_ms),
            if self.tactical_ms.is_empty() { "null".to_string() } else { timing_json(&self.tactical_ms) })
    }
}

/// A wall-clock figure's mean, 95th percentile and most, in milliseconds
fn timing_json(ms: &[f32]) -> String {
    format!("{{\"mean\":{},\"p95\":{},\"max\":{}}}", num(mean(ms), 3), num(p95(ms), 3), num(ms.iter().copied().reduce(f32::max).unwrap_or(f32::NAN), 3))
}

/// The report's fields measured by the wall clock, which differ from run to run (everything else
/// is the same for the same build, rules, missions and seeds)
pub const WALL_CLOCK: [&str; 3] = ["tick_ms", "squad_ai_ms_per_tick", "tactical_ms"];

/// The missions' sums, in the list's order
fn sums(runs: &[(Mission, u64, Played)]) -> Vec<(String, Sum)> {
    let mut by: Vec<(String, Sum)> = Vec::new();
    for (m, _, p) in runs {
        match by.iter_mut().find(|(l, _)| *l == m.label) {
            Some((_, s)) => s.add(p),
            None => {
                let mut s = Sum::default();
                s.add(p);
                by.push((m.label.clone(), s));
            }
        }
    }
    by
}

/// The headline (ours): the mean of the missions' rates of measure `m` per fight hour for one
/// controller, each mission weighing the same; its 95% interval by drawing each mission's runs
/// again (seeded) and averaging
fn headline(by: &[(String, Sum)], lead: bool, m: usize) -> (f32, f32, f32) {
    let per: Vec<Vec<(usize, f32)>> = by.iter().map(|(_, s)| {
        let side = if lead { &s.lead } else { &s.squad };
        side.per_run.iter().map(|r| (r.0[m], r.1)).collect()
    }).collect();
    let rate = |rs: &[(usize, f32)]| {
        let (k, s) = rs.iter().fold((0usize, 0.0f32), |a, r| (a.0 + r.0, a.1 + r.1));
        if s > 0.0 { k as f32 / (s / 3600.0) } else { f32::NAN }
    };
    let point = mean(&per.iter().map(|r| rate(r)).collect::<Vec<_>>());
    let mut rng = BOOTSTRAP_SEED;
    let mut draws: Vec<f32> = (0..BOOTSTRAP).map(|_| {
        let rates: Vec<f32> = per.iter().map(|rs| {
            let n = rs.len();
            let drawn: Vec<(usize, f32)> = (0..n).map(|_| rs[(crate::util::next_rng(&mut rng) >> 33) as usize % n]).collect();
            rate(&drawn)
        }).collect();
        mean(&rates)
    }).filter(|r| r.is_finite()).collect();
    draws.sort_by(f32::total_cmp);
    if draws.is_empty() {
        return (point, f32::NAN, f32::NAN);
    }
    let at = |q: f32| draws[((draws.len() - 1) as f32 * q).round() as usize];
    (point, at(0.025), at(0.975))
}

/// A death as a line of the report: who, who drove them, what killed them, the class, and the
/// evidence (the killer's line, the scorer's trace, the bullet's path, the cover weighed, who saw
/// whom first by the AI, by the scorer and by the telemetry)
fn death_json(label: &str, seed: u64, d: &Judged) -> String {
    let FightEvent::Death { tick, victim, killer, cause, reloading, line, .. } = &d.death else { return "null".to_string() };
    let path = line.as_deref().map_or("null".to_string(), |l: &Line| {
        let passed: Vec<String> = l.passed.iter().map(|p| match p {
            Passed::Face { material, dist } => format!("{{\"face\":{},\"dist\":{dist:.0}}}", text(material)),
            Passed::Door { name, open, dist } => format!("{{\"door\":{},\"open\":{open:.2},\"dist\":{dist:.0}}}", text(name)),
        }).collect();
        format!("[{}]", passed.join(","))
    });
    let trace = d.trace.as_ref().map_or("null".to_string(), |t| format!(
        "{{\"chest_clear\":{},\"head_clear\":{},\"path\":{},\"path_blocked_at\":{}}}",
        t.chest_clear, t.head_clear, num(t.path, 0), t.path_blocked_at.map_or("null".to_string(), |b| num(b, 0))));
    let cover = d.cover.as_ref().map_or("null".to_string(), |c| format!(
        "{{\"spot\":[{},{},{}],\"distance\":{},\"exposed_s\":{},\"needed_s\":{},\"engaged\":{}}}",
        num(c.spot[0], 0), num(c.spot[1], 0), num(c.spot[2], 0), num(c.distance, 0), num(c.exposed, 2), num(c.needed, 2), c.engaged));
    let opt = |t: Option<u32>| t.map_or("null".to_string(), |t| t.to_string());
    let f = &d.first;
    format!(
        "{{\"mission\":{},\"seed\":{seed},\"tick\":{tick},\"victim\":\"p{victim}\",\"controller\":\"{}\",\"killer\":{},\"cause\":\"{}\",\"reloading\":{reloading},\"avoidable\":{},\
\"ambush_measured\":{},\"through_geometry\":{},\
\"line\":{},\"trace\":{trace},\"hit_path\":{path},\"cover\":{cover},\"first_sight\":{{\"ai\":{},\"los\":{},\"telemetry_first_contact\":{},\"telemetry_saw_first\":{},\
\"ai_operative\":{},\"ai_terrorist\":{},\"ai_terrorist_glimpse\":{},\"los_operative\":{},\"los_terrorist\":{},\"ai_window\":{},\"los_window\":{},\"disagreement\":{}}}}}",
        text(label), d.controller(), killer.map_or("null".to_string(), |k| k.to_string()), cause.name(), d.avoidable.map_or("null".to_string(), |a| text(a.name())),
        d.ambush_measured, d.through_geometry,
        line.as_deref().map_or("null".to_string(), crate::sim::fightlog::line_json),
        f.ai_first().map_or("null".to_string(), text), f.los_first().map_or("null".to_string(), text),
        d.telemetry.first_contact.map_or("null".to_string(), text), d.telemetry.saw_first.map_or("null".to_string(), |b| b.to_string()),
        opt(f.ai_operative), opt(f.ai_terrorist), opt(f.ai_terrorist_glimpse), opt(f.los_operative), opt(f.los_terrorist), f.ai_window(), f.los_window(),
        f.disagreement.as_deref().map_or("null".to_string(), text))
}

/// The headline's JSON: each measure for the squad's AI, and the bot lead's avoidable rate beside
fn headline_json(by: &[(String, Sum)]) -> String {
    let one = |lead: bool, m: usize| {
        let (r, lo, hi) = headline(by, lead, m);
        format!("{{\"rate\":{},\"ci95_bootstrap\":[{},{}]}}", num(r, 3), num(lo, 3), num(hi, 3))
    };
    let squad: Vec<String> = MEASURES.iter().enumerate().map(|(m, name)| format!("\"{name}_per_fight_hour\":{}", one(false, m))).collect();
    format!("{{\"squad\":{{{}}},\"lead_bot\":{{\"avoidable_per_fight_hour\":{}}},\
\"measure\":\"the mean of the missions' rates, each weighing the same, of the deaths of operatives the squad's AI drove; exposure is the time those operatives were alive while a fight was on. Every class counts as avoidable but exposed_no_cover_near (only with the cover map: exposed, but no cover near hid them), which is counted by class and left out of the rates. The bot lead's (the stand-in for the player) is beside it\"}}",
        squad.join(","), one(true, 0))
}

/// The report of every mission's runs, as JSON: what it was made with (`Made`, and the rules);
/// the headline (the squad's deaths, see `headline_json`); per mission the missions won and lost,
/// terrorists down, and for each controller its deaths, avoidable deaths by class and the
/// `MEASURES` per fight hour (bootstrap and Poisson intervals), disagreements; the time a tick
/// and the squad's thinking took; each run; then every death. Only the `WALL_CLOCK` fields differ
/// between two reports of the same build, rules, missions and seeds.
pub fn report(runs: &[(Mission, u64, Played)], seconds: f32, seeds: usize, made: &Made) -> String {
    let by = sums(runs);
    let mut deaths = Vec::new();
    let mut each = Vec::new();
    for (m, seed, p) in runs {
        each.push(format!("{{\"mission\":{},\"seed\":{seed},\"outcome\":\"{}\",\"failure\":{},\"seconds\":{},\"squad_fight_seconds\":{},\"lead_fight_seconds\":{},\
\"operatives_down\":{},\"terrorists_down\":{},\"terrorists\":{},\"events\":{},\"stuck_events\":[{}],\"stuck_clusters\":[{}]}}",
            text(&m.label), p.outcome, p.failure.as_deref().map_or("null".to_string(), text), num(p.seconds, 1), num(p.squad_fight_seconds, 1), num(p.lead_fight_seconds, 1),
            p.deaths.len(), p.terrorists_down, p.terrorists, p.log.events.len(), stuck_json(&p.stuck), clusters_json(&p.stuck_clusters)));
        deaths.extend(p.deaths.iter().map(|d| death_json(&m.label, *seed, d)));
    }
    let files: BTreeSet<String> = runs.iter().map(|(m, _, _)| format!("{}:{}", text(&m.label), text(&m.file.display().to_string()))).collect();
    let maps: Vec<String> = by.iter().map(|(l, s)| format!("{}:{}", text(l), s.json())).collect();
    let mut total = Sum::default();
    for (_, _, p) in runs {
        total.add(p);
    }
    let wall: Vec<String> = WALL_CLOCK.iter().map(|f| text(f)).collect();
    format!(
        "{{\"ai\":{},\"build\":{},\"rules\":{},\"seeds\":{seeds},\"seconds\":{},\"determinism\":{},\
\"wall_clock\":{{\"fields\":[{}],\"jobs\":{},\"note\":\"these fields are timed by the wall clock, with this many runs played at once: they differ from run to run and between machines; every other field is the same for the same build, rules, missions and seeds\"}},\
\"missions\":{{{}}},\"headline\":{},\"total\":{},\"per_mission\":{{{}}},\"runs\":[\n{}\n],\"deaths\":[\n{}\n]}}\n",
        text(made.ai.name()), text(made.build), rules_json(&rules(), made.player_senses), num(seconds, 0), text(made.determinism), wall.join(","), made.jobs,
        files.into_iter().collect::<Vec<_>>().join(","), headline_json(&by), total.json(), maps.join(","), each.join(",\n"), deaths.join(",\n"))
}

fn stuck_json(events: &[Stuck]) -> String {
    let v: Vec<String> = events.iter().map(|e| format!("{{\"t\":{},\"slot\":{},\"at\":[{},{},{}],\"secs\":{},\"put_back\":{}}}",
        num(e.t, 1), e.slot, num(e.at[0], 1), num(e.at[1], 1), num(e.at[2], 1), num(e.secs, 1), e.put_back)).collect();
    v.join(",")
}

fn clusters_json(clusters: &[StuckCluster]) -> String {
    let v: Vec<String> = clusters.iter().map(|c| format!("{{\"count\":{},\"put_back\":{},\"centre\":[{},{},{}],\"room\":{}}}",
        c.count, c.put_back, num(c.centre[0], 1), num(c.centre[1], 1), num(c.centre[2], 1), c.room.map_or("null".to_string(), |r| r.to_string()))).collect();
    v.join(",")
}

/// What the pass bar reads of one AI's runs: the squad's avoidable rate per fight hour (the
/// headline's) and its bootstrap interval's upper end, the missions lost, and the terrorists down
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarInputs {
    pub avoidable_rate: f32,
    pub ci_hi: f32,
    pub lost: usize,
    pub terrorists_down: usize,
}

/// The bar's inputs from `runs`, as `report` computes them
pub fn bar_inputs(runs: &[(Mission, u64, Played)]) -> BarInputs {
    let by = sums(runs);
    let (avoidable_rate, _, ci_hi) = headline(&by, false, 0);
    BarInputs { avoidable_rate, ci_hi, lost: by.iter().map(|(_, s)| s.lost).sum(), terrorists_down: by.iter().map(|(_, s)| s.terrorists_down).sum() }
}

/// The pass bar's verdict: whether it passed, and a line for each check with its numbers
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub pass: bool,
    pub lines: Vec<String>,
}

/// The elite must cut the squad's avoidable deaths to this share of the original's, or less (ours)
pub const BAR_SHARE: f32 = 0.5;

/// Judges `elite` against `original` (ours): its avoidable rate is at most `BAR_SHARE` of the
/// original's; its rate's 95% bootstrap upper bound is below the original's rate; it loses no more
/// missions; and it brings down no fewer terrorists, so a team that hides does not pass. The time
/// budget is judged apart.
pub fn pass_bar(original: &BarInputs, elite: &BarInputs) -> Verdict {
    let mut lines = Vec::new();
    let mut pass = true;
    let mut check = |ok: bool, what: String| {
        pass &= ok;
        lines.push(format!("{}: {what}", if ok { "pass" } else { "MISS" }));
    };
    check(elite.avoidable_rate <= BAR_SHARE * original.avoidable_rate,
        format!("avoidable deaths per fight hour: elite {:.1} against the original's {:.1}, at most {:.2} of it ({:.2})", elite.avoidable_rate, original.avoidable_rate, BAR_SHARE, BAR_SHARE * original.avoidable_rate));
    check(elite.ci_hi < original.avoidable_rate,
        format!("elite's 95% upper bound {:.1} is below the original's rate {:.1}", elite.ci_hi, original.avoidable_rate));
    check(elite.lost <= original.lost, format!("missions lost: elite {}, the original {}", elite.lost, original.lost));
    check(elite.terrorists_down >= original.terrorists_down, format!("terrorists down: elite {}, the original {}", elite.terrorists_down, original.terrorists_down));
    lines.push("not judged here: the 2 ms budget, which `rrlab --elite-perf` judges".to_string());
    Verdict { pass, lines }
}

/// The report's figures as a table, a row a mission, then the headline
pub fn summary(runs: &[(Mission, u64, Played)]) -> String {
    let by = sums(runs);
    let cell = |(r, lo, hi): (f32, f32, f32)| format!("{r:.1} [{lo:.1}, {hi:.1}]");
    let mut out = format!("{:<10} {:>4} {:>4} {:>4} {:>5} {:>9} | squad: {:>6} {:>5} {:>7} {:>22} {:>20} {:>20} | lead bot: {:>6} {:>22} | {:>4} {:>5} {:>7} {:>6} {:>7} {:>6}\n",
        "mission", "runs", "won", "lost", "unfin", "T down", "deaths", "avoid", "fight-h", "avoid/fight-h (boot)", "w/o exposed", "exposed, not engaged", "deaths", "avoid/fight-h (boot)",
        "thru", "flags", "tick ms", "p95", "ai ms", "p95");
    for (label, s) in &by {
        out.push_str(&format!("{label:<10} {:>4} {:>4} {:>4} {:>5} {:>9} | squad: {:>6} {:>5} {:>7.2} {:>22} {:>20} {:>20} | lead bot: {:>6} {:>22} | {:>4} {:>5} {:>7.2} {:>6.2} {:>7.3} {:>6.3}\n",
            s.runs, s.won, s.lost, s.unfinished, format!("{}/{}", s.terrorists_down, s.terrorists), s.squad.deaths, s.squad.avoidable_total(), s.squad.fight_seconds / 3600.0,
            cell(s.squad.rate(0)), cell(s.squad.rate(1)), cell(s.squad.rate(2)), s.lead.deaths, cell(s.lead.rate(0)),
            s.through_geometry, s.squad.flagged + s.lead.flagged, mean(&s.tick_ms), p95(&s.tick_ms), mean(&s.squad_ai_ms), p95(&s.squad_ai_ms)));
    }
    out.push_str(&format!("headline, the squad's AI (mean of the missions' rates, per fight hour): avoidable {}; without exposed_with_cover_near {}; exposed, not engaged {}\n",
        cell(headline(&by, false, 0)), cell(headline(&by, false, 1)), cell(headline(&by, false, 2))));
    out.push_str(&format!("beside it, the bot lead: avoidable {}\n", cell(headline(&by, true, 0))));
    let mut total = Sum::default();
    for (_, _, p) in runs {
        total.add(p);
    }
    for (name, side) in [("squad", &total.squad), ("lead bot", &total.lead)] {
        let mut classes = format!("{name}, deaths by class (all count as avoidable but exposed_no_cover_near):");
        for a in Avoidable::ALL {
            if a == Avoidable::AmbushedFromUnclearedRoom && side.ambush_measured == 0 {
                classes.push_str(&format!(" {} not measured", a.name()));
            } else {
                classes.push_str(&format!(" {} {}", a.name(), side.avoidable.get(&a).copied().unwrap_or(0)));
            }
        }
        out.push_str(&format!("{classes}; unclassed {}; exposed_with_cover_near {} firing back at the killer, {} not; ambush judged for {} deaths\n",
            side.unclassed(), side.exposed_engaged, side.exposed_not_engaged, side.ambush_measured));
    }
    if !total.tactical_ms.is_empty() {
        out.push_str(&format!("tactical maps upkeep ms a tick: mean {:.3}, p95 {:.3}\n", mean(&total.tactical_ms), p95(&total.tactical_ms)));
    }
    out.pop();
    out
}

#[cfg(test)]
mod tests;
