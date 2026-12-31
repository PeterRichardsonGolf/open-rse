//! Reacting to fire from a shooter no one sees, and to a grenade close by. A member hit or shot
//! at by one he does not see steps out of the line and faces the way it came from (or crouches
//! where there is nowhere near to go); one near a live frag runs from it, and one near a flash
//! turns away. The reaction is the legs' `Behaviour::Evade`, an interrupt. With the `react` part
//! off nothing here is read: the member fights and follows as the original bot does.
//!
//! The record already holds where a shot came from (the senses put it there as a contact, which
//! the watches read as a place last known), so nothing is added to it here. Left out: the team's
//! own entry grenade is never run from, which needs the entry planner (not built yet), so no
//! grenade is counted as that.

use super::super::{Squad, alive, dist3, flat};
use super::Decision;
use super::sense::{terrorist_yaw, view as operative_view};
use crate::equipment::Class;
use crate::sim::brain::perceive::in_view;
use crate::sim::brain::react::{self, FLEE_REACH, FUSE_TOO_SHORT, GrenadeView, REACT_SCORE, ReactSituation, Reaction, STEP_OUT, perceives};
use crate::sim::brain::utility::Behaviour;
use crate::sim::characters::Gait;
use crate::sim::tactical::planner::ray_clear;
use crate::sim::{Actor, Sim, Thrown};
use crate::util::unit3;

type V3 = [f32; 3];

/// Ours: a shot or a hit is reacted to for this long, seconds: time to get out of the line and
/// turn to where it came from
const REACT_FOR: f32 = 1.5;

/// Ours: a shot or a hit counts as just now for this long, seconds
const SHOT_FRESH: f32 = 0.5;

/// Ours: the way a shot came from is kept this long, seconds
const DIR_KEPT: f32 = 1.0;

/// Ours: how far ahead (units) the point is that a member turns to look at
const LOOK_REACH: f32 = 1000.0;

/// Ours: a place of the way is reached when the member is this near it (units)
const REACHED: f32 = 30.0;

/// Ours: how long a reaction to a grenade is kept after it was last called for, seconds, so that
/// a member runs on between two looks at it
const KEEP: f32 = 0.25;

/// Ours: when a frag moves this far (units) from where the way away was planned for, the way is
/// planned again
const REPLAN_MOVED: f32 = 100.0;

/// Ours: a member who has run from a frag stays out of its way, standing, while it is within the
/// length of his way away and this much more (units)
const HOLD_PAST: f32 = 100.0;

/// Ours: the candidates for a step out are tried nearest first, no more than this many
const STEP_TRIES: usize = 24;

/// Ours: a frag moving slower than this (units a second) has landed, though it may still roll
const LANDED_SPEED: f32 = 150.0;

/// Ours: how much nearer a frag a way away may pass than where he stands (the grid's own steps)
const NEARER_BY: f32 = 20.0;

/// Whether the frag `t` is a danger to a man standing at `feet`: it has landed, and its blast
/// would reach one of the points of his body a blast tries, past what stops a blast, by the
/// blast's own rules. A frag in the air, or one behind a wall or in the next room, sends no one running.
fn frag_reaches(sim: &Sim, t: &Thrown, slot: usize) -> bool {
    let g = &t.grenade;
    let feet = sim.players[slot].player.pos;
    let landed = g.at_rest || dist3(g.vel, [0.0; 3]) < LANDED_SPEED;
    if !sim.blast_rules {
        return landed && crate::grenade::SAMPLES.iter().any(|up| crate::grenade::clear_between(&sim.world, g.pos, [feet[0], feet[1] + up, feet[2]]));
    }
    let record = t.def.as_deref().map_or("Grenade", |d| d.class_name());
    let least = if sim.real_frags_on() { sim.frag_reach_units() / crate::grenade::UNITS_PER_METER } else { 0.0 };
    let from = sim.frag_judged_from(g.pos);
    landed && sim.blast_walk_to(from, record, t.room, least).reaches(sim, feet, sim.players[slot].current_room) && sim.frag_tries(slot).into_iter().any(|at| sim.frag_clear(record, t.room, from, at))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Flee,
    Step,
    Look,
}

/// What a member's reactions keep between ticks
#[derive(Default)]
pub(in crate::sim::squad) struct ReactState {
    kind: Option<Kind>,
    /// The reaction runs until
    until: f32,
    /// The places he goes to, in order
    path: Vec<V3>,
    /// The point he turns to look at
    face: Option<V3>,
    /// Crouching where he is (no place near was out of the line)
    crouch: bool,
    /// Where a frag was when the way away was planned
    planned_from: V3,
    /// The shot (when it came) he has reacted to
    handled: f32,
}

/// The grenade `t` as a member knows it: where it is, its fuse and the reach of what it does from
/// its file. None for a smoke, which does no harm, and for one whose blast the data does not give.
fn view_of(sim: &Sim, t: &Thrown) -> Option<GrenadeView> {
    let def = t.def.as_deref();
    // A launcher's round goes off as it lands or not at all
    if t.flying.round.is_some() || def.is_some_and(|d| d.is_smoke()) {
        return None;
    }
    let class = def.map_or(Class::Frag, |d| d.class);
    let record = def.map_or("Grenade", |d| d.class_name());
    let zone = &sim.ecm.explosion(record)?.zone;
    let meters = match class {
        Class::Frag if sim.real_frags_on() => sim.frag_reach_units() / crate::grenade::UNITS_PER_METER,
        Class::Frag => react::harm_reach(zone.kill_range, zone.kill_energy, zone.kill_sq, zone.kill_lin, zone.stun_range),
        Class::Flashbang => zone.stunned_range,
    };
    Some(GrenadeView {
        at: t.grenade.pos,
        fuse_left: t.grenade.fuse,
        radius: meters * crate::grenade::UNITS_PER_METER,
        frag: class == Class::Frag,
        flash: class == Class::Flashbang,
        own_entry_frag: false,
    })
}

/// What member `k` does about the grenades he knows of: the reaction that matters most (a run
/// before a turn, the nearer first), if any. A member already running from a frag keeps on to
/// the blast, however little fuse is left.
fn grenade_reaction(sq: &Squad, sim: &Sim, k: usize, running: bool) -> Option<Reaction> {
    let slot = sq.members[k].slot;
    let feet = sim.players[slot].player.pos;
    let eye = sim.eye(slot);
    let facing = sq.elite.as_ref()?.minds[k].gunner.facing().0;
    let view = operative_view(sim);
    let mut best: Option<(u8, f32, Reaction)> = None;
    for t in &sim.thrown {
        let Some(g) = view_of(sim, t) else { continue };
        let d = dist3(feet, g.at);
        let seen = d > react::GRENADE_HEARD && in_view(&view, eye, terrorist_yaw(facing), g.at, 1.0) && sim.own_look(crate::sim::Shooter::Player(slot), eye, g.at, &[]).unwrap_or_else(|| sim.sees_clear(eye, g.at) && sim.own_round_reaches(crate::sim::Shooter::Player(slot), eye, g.at, &[]));
        if !(running && g.frag) && !perceives(d, seen) {
            continue;
        }
        if g.frag && !running && !frag_reaches(sim, t, slot) {
            continue;
        }
        // One already running from a frag knows of it however far he has got, and keeps to the
        // way away until it goes off, however little fuse is left
        let holds = running && g.frag && g.fuse_left > 0.0 && d <= FLEE_REACH * g.radius + HOLD_PAST;
        let own_entry_frag = g.frag && super::entry::own_frag(sq, t.owner, feet);
        let g = GrenadeView { fuse_left: g.fuse_left + if running { FUSE_TOO_SHORT } else { 0.0 }, own_entry_frag, ..g };
        let s = ReactSituation { hit_now: false, shot_at_now: false, sees_shooter: false, from_dir: None, grenade: Some(g), feet };
        let Some(r) = react::react(&s).or(holds.then_some(Reaction::Flee { from: g.at })) else { continue };
        let rank = u8::from(!matches!(r, Reaction::Flee { .. }));
        if best.is_none_or(|b| (rank, d) < (b.0, b.1)) {
            best = Some((rank, d, r));
        }
    }
    best.map(|b| b.2)
}

/// The way from `feet` to run away from `from`: the grid's way to the place farthest from it within
/// `reach` of walking, cut at the first door; with no grid, straight away from it as far as the
/// floor is clear
fn way_away(sq: &Squad, sim: &Sim, feet: V3, from: V3, reach: f32) -> Vec<V3> {
    if let Some(nav) = sq.nav.as_deref() {
        let rooms = sim.standing_rooms(feet, None).0;
        if let Some(way) = nav.grid.away(&sim.world, feet, &rooms, from, reach, &[]) {
            let way: Vec<V3> = way.into_iter().take_while(|(_, door)| door.is_none()).map(|(at, _)| at).collect();
            // A way that goes nearer the frag than he stands (round it, past it) is no way away
            let now = flat(feet, from);
            if way.iter().all(|&at| flat(at, from) >= now - NEARER_BY) {
                return way;
            }
        }
    }
    let away = unit3([feet[0] - from[0], 0.0, feet[2] - from[2]]);
    let away = if away == [0.0; 3] { [1.0, 0.0, 0.0] } else { away };
    for step in [reach, 0.75 * reach, 0.5 * reach, 0.25 * reach] {
        if sim.world.body_raycast([feet[0], feet[1] + 90.0, feet[2]], away, step + 60.0).is_none() {
            let (x, z) = (feet[0] + away[0] * step, feet[2] + away[2] * step);
            if let Some(y) = sim.world.ground_at(x, z, feet[1] + 60.0).filter(|y| (y - feet[1]).abs() < 60.0) {
                return vec![[x, y, z]];
            }
        }
    }
    Vec::new()
}

/// The nearest place within `STEP_OUT` from which the point a thousand units back along `dir` (from
/// the member's eye) cannot be seen, and that a straight walk reaches: where he steps to. None when
/// there is no such place near, or when the place he stands in is out of the line already (then
/// the second is true).
fn step_out_spot(sq: &Squad, sim: &Sim, feet: V3, eye: V3, dir: V3) -> (Option<V3>, bool) {
    let back = [eye[0] + dir[0] * LOOK_REACH, eye[1] + dir[1] * LOOK_REACH, eye[2] + dir[2] * LOOK_REACH];
    if !ray_clear(sim, eye, back) {
        return (None, true);
    }
    let up = [eye[0] - feet[0], eye[1] - feet[1], eye[2] - feet[2]];
    let mut near: Vec<(f32, V3)> = match sq.nav.as_deref() {
        Some(nav) => nav.grid.points().map(|(_, at, _)| at).filter(|at| flat(*at, feet) <= STEP_OUT && (at[1] - feet[1]).abs() < 60.0).map(|at| (flat(at, feet), at)).collect(),
        None => (0..8)
            .flat_map(|a| [STEP_OUT * 0.5, STEP_OUT].map(|r| (a as f32 * 45.0, r)))
            .filter_map(|(deg, r)| {
                let w = crate::net::bot::horizontal(deg);
                let (x, z) = (feet[0] + w[0] * r, feet[2] + w[2] * r);
                let y = sim.world.ground_at(x, z, feet[1] + 60.0).filter(|y| (y - feet[1]).abs() < 60.0)?;
                Some((r, [x, y, z]))
            })
            .collect(),
    };
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (d, at) in near.into_iter().take(STEP_TRIES) {
        let there = [at[0] + up[0], at[1] + up[1], at[2] + up[2]];
        let to = unit3([at[0] - feet[0], 0.0, at[2] - feet[2]]);
        let walkable = d < 1.0 || sim.world.body_raycast([feet[0], feet[1] + 90.0, feet[2]], to, d).is_none();
        if walkable && !ray_clear(sim, there, [there[0] + dir[0] * LOOK_REACH, there[1] + dir[1] * LOOK_REACH, there[2] + dir[2] * LOOK_REACH]) {
            return (Some(at), false);
        }
    }
    (None, false)
}

/// How much member `k` (in the squad's order) wants to get out of a line of fire or away from a
/// grenade: the highest, an interrupt, while there is a reaction to carry out, else nothing. The
/// reaction is planned when it begins, and kept in the member's state for `apply`.
pub(super) fn score(sq: &mut Squad, sim: &Sim, k: usize) -> Option<(Behaviour, f32)> {
    let now = sim.time;
    let slot = sq.members[k].slot;
    let feet = sim.players[slot].player.pos;
    let eye = sim.eye(slot);
    let (kind, planned_from, handled) = {
        let r = &sq.elite.as_ref()?.minds[k].react;
        (r.kind.filter(|_| now < r.until), r.planned_from, r.handled)
    };
    let running = kind == Some(Kind::Flee);
    let reaction = grenade_reaction(sq, sim, k, running);
    match reaction {
        Some(Reaction::Flee { from }) => {
            let replan = kind != Some(Kind::Flee) || flat(from, planned_from) > REPLAN_MOVED;
            let path = if replan { way_away(sq, sim, feet, from, FLEE_REACH * grenade_radius_near(sim, from)) } else { Vec::new() };
            let r = &mut sq.elite.as_mut()?.minds[k].react;
            if replan {
                r.path = path;
                r.planned_from = from;
            }
            (r.kind, r.until, r.face, r.crouch) = (Some(Kind::Flee), now + KEEP, None, false);
            return Some((Behaviour::Evade, REACT_SCORE));
        }
        Some(Reaction::LookAway { from }) => {
            let r = &mut sq.elite.as_mut()?.minds[k].react;
            let away = unit3([eye[0] - from[0], 0.0, eye[2] - from[2]]);
            let away = if away == [0.0; 3] { [1.0, 0.0, 0.0] } else { away };
            (r.kind, r.until, r.path, r.crouch) = (Some(Kind::Look), now + KEEP, Vec::new(), false);
            r.face = Some([eye[0] + away[0] * LOOK_REACH, eye[1], eye[2] + away[2] * LOOK_REACH]);
            return Some((Behaviour::Evade, REACT_SCORE));
        }
        _ => {}
    }
    // A step out already under way is carried out
    if kind == Some(Kind::Step) {
        return Some((Behaviour::Evade, REACT_SCORE));
    }
    let m = &sq.members[k];
    let hit_now = now - m.hurt_at < SHOT_FRESH;
    let mind = &sq.elite.as_ref()?.minds[k];
    let (shot_at, shot_dir) = (mind.sense.shot_at, mind.sense.shot_dir);
    // Seeing him is seeing the man who shot, where that is known
    let sees_shooter = match mind.pinned.from {
        Some(at) => super::shooter::sees_there(sim, &m.seen, at) || m.target.is_some_and(|t| sim.npcs.get(t.npc).is_some_and(|n| flat(n.pos, at) <= crate::sim::tactical::sightings::MERGE_HEARD)),
        None => !m.seen.is_empty() || m.target.is_some(),
    };
    let fresh = shot_at > handled && now - shot_at <= DIR_KEPT;
    let s = ReactSituation {
        hit_now: hit_now && fresh,
        shot_at_now: fresh && now - shot_at < SHOT_FRESH,
        sees_shooter,
        from_dir: shot_dir.filter(|_| fresh),
        grenade: None,
        feet,
    };
    let Some(Reaction::StepOutOfLine { face }) = react::react(&s) else {
        let r = &mut sq.elite.as_mut()?.minds[k].react;
        r.kind = None;
        return None;
    };
    let (spot, covered) = step_out_spot(sq, sim, feet, eye, face);
    let r = &mut sq.elite.as_mut()?.minds[k].react;
    r.kind = Some(Kind::Step);
    r.until = now + REACT_FOR;
    r.handled = shot_at;
    r.path = spot.into_iter().collect();
    r.crouch = spot.is_none() && !covered;
    r.face = Some([eye[0] + face[0] * LOOK_REACH, eye[1] + face[1] * LOOK_REACH, eye[2] + face[2] * LOOK_REACH]);
    Some((Behaviour::Evade, REACT_SCORE))
}

#[cfg(test)]
impl ReactState {
    /// For the tests: he is running from a grenade
    pub(super) fn set_fleeing(&mut self) {
        self.kind = Some(Kind::Flee);
    }
}

/// Whether member `k` (in the squad's order) is reacting to a grenade: running from a frag or
/// looking away from a flash
pub(super) fn from_grenade(sq: &Squad, k: usize) -> bool {
    sq.elite.as_ref().and_then(|st| st.minds.get(k)).is_some_and(|m| matches!(m.react.kind, Some(Kind::Flee | Kind::Look)))
}

/// The blast reach of the frag nearest `at` among the thrown ones (units); the way away is as many
/// of them long as `FLEE_REACH` says
fn grenade_radius_near(sim: &Sim, at: V3) -> f32 {
    sim.thrown
        .iter()
        .filter_map(|t| view_of(sim, t))
        .filter(|g| g.frag)
        .min_by(|a, b| dist3(a.at, at).total_cmp(&dist3(b.at, at)))
        .map_or(0.0, |g| g.radius)
}

/// The members whose legs are in `Evade` go where their reaction says, over the walk's decision
/// and the gun's: running along the way away, or to the place out of the line and then turned to
/// where the shot came from, or crouched where he is. One who looks away from a flash stops
/// fighting while he does.
pub(super) fn apply(sq: &mut Squad, sim: &Sim, decisions: &mut [Decision]) {
    for k in 0..sq.members.len() {
        let slot = sq.members[k].slot;
        if !alive(sim, slot) || decisions[k].legs != Behaviour::Evade {
            continue;
        }
        let feet = sim.players[slot].player.pos;
        let Some(r) = sq.elite.as_mut().and_then(|st| st.minds.get_mut(k)).map(|m| &mut m.react) else { continue };
        let Some(kind) = r.kind else { continue };
        while r.path.first().is_some_and(|p| flat(*p, feet) < REACHED) {
            r.path.remove(0);
        }
        let d = &mut decisions[k];
        match kind {
            Kind::Flee | Kind::Step => match r.path.first() {
                Some(&at) => {
                    d.goal = Some(at);
                    d.short = true;
                    d.stop = false;
                    d.gait = Gait::Run;
                    d.crouch = false;
                    d.look = r.face.filter(|_| kind == Kind::Step).or(d.look);
                }
                None if kind == Kind::Step => {
                    // Out of the line: he stands and faces where it came from
                    d.goal = None;
                    d.stop = true;
                    d.crouch = r.crouch;
                    d.look = r.face;
                }
                // At the end of his way (or with none), he stands, rather than go back to it
                None => {
                    d.goal = None;
                    d.stop = true;
                }
            },
            Kind::Look => {
                d.target = None;
                d.fire = false;
                d.goal = None;
                d.stop = true;
                d.look = r.face;
            }
        }
    }
}

#[cfg(test)]
mod tests;
