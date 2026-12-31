//! A team on its plan that spots a terrorist far off stops to fight him (ours). The stop is one more
//! reason for the hold under fire (`pinned`): the two share its time, its still and low men, its go
//! codes kept and its leg's clock waiting. This part says which far terrorist holds the team, when
//! that ends, and when the men leave his line instead.
//! par+: rainbow_ai

use super::super::{Sighting, Squad, alive, dist3, flat};
use super::{Decision, cover, engage, sense};
use crate::plan::RoeSpeed;
use crate::sim::Sim;
use crate::sim::brain::dominate::in_funnel;
use crate::sim::brain::fire::{AT_ONCE, hit_chance, min_chance};
use crate::sim::characters::Gait;
use crate::sim::tactical::planner::{LineAnswer, LineQuery};
use crate::sim::tactical::doorway::Doorway;
use crate::sim::{Event, HIT_RADIUS};
use crate::telemetry::AiEvent;
use std::f32::consts::FRAC_1_SQRT_2;

type V3 = [f32; 3];

/// Ours: the stop ends when the team has fired nothing for this long, seconds
/// par+: rainbow_ai
const NO_SHOT: f32 = 8.0;

/// Ours: how far off a place out of his line may be, units (15 m)
/// par+: rainbow_ai
const LEAVE_WITHIN: f32 = 1500.0;

/// Ours: ground that rises to one side of a man and falls to the other by more than this, and by no
/// more than a step, is stairs or a ramp, units
/// par+: rainbow_ai
const STAIR_RISE: f32 = 5.0;

/// What the team keeps of its stops for far terrorists
#[derive(Default)]
pub(in crate::sim::squad) struct Watch {
    stop: Option<Stop>,
    /// Terrorists who may not stop the team again before a time
    barred: Vec<(usize, f32)>,
    /// The terrorists a leg of the plan (by its point) has stopped for: once each
    legs: Vec<(usize, V3)>,
}

impl Watch {
    /// Whether a stop is under way
    pub(super) fn under_way(&self) -> bool {
        self.stop.is_some()
    }
}

/// A stop under way
#[derive(Clone, Copy)]
pub(super) struct Stop {
    pub npc: usize,
    /// The man who had him first
    by: usize,
    /// Who led the team when it began
    lead: usize,
    since: f32,
    seen_at: f32,
    shot_at: Option<f32>,
    /// Nobody had a fair shot: the men go out of his line
    leaving: bool,
}

/// A man's way out of the line of the terrorist the team stopped for
#[derive(Default)]
pub(in crate::sim::squad) struct Away {
    pub(super) asked: bool,
    pub(super) ask: Option<u32>,
    pub path: Vec<V3>,
}

fn log(sq: &mut Squad, sim: &Sim, stop: Stop, what: &'static str) {
    sq.events.push(AiEvent::FarStop { t: sim.time, slot: stop.by, npc: stop.npc, what });
}

/// Whether member `k` has terrorist `npc` now, far off or near
fn has(sq: &Squad, k: usize, npc: usize) -> bool {
    let m = &sq.members[k];
    let far = sq.elite.as_ref().is_some_and(|st| st.minds[k].sense.far.iter().any(|f| f.noticed && f.npc == npc));
    far || m.seen.contains(&npc) || m.target.is_some_and(|t| t.npc == npc)
}

/// Member `k`'s line to `npc`: a far contact's as last looked along (`far::refresh`), else looked now. The
/// second word: whether it has been looked along at all
fn line_to(sq: &Squad, sim: &Sim, k: usize, npc: usize) -> (Option<Sighting>, bool) {
    let Some(st) = sq.elite.as_ref() else { return (None, true) };
    if sense::target_of(sim, npc).is_none() {
        return (None, true);
    }
    match st.minds[k].sense.far.iter().find(|f| f.noticed && f.npc == npc) {
        Some(f) => (f.line, f.looked.is_some()),
        None => (sense::kept(sim, sq.members[k].slot, &st.marks, sim.eye(sq.members[k].slot), npc), true),
    }
}

/// Whether member `k` is up, has `npc` and a bullet's line to him from where he is
fn sees(sq: &Squad, sim: &Sim, k: usize, npc: usize) -> bool {
    alive(sim, sq.members[k].slot) && has(sq, k, npc) && line_to(sq, sim, k, npc).0.is_some()
}

/// Whether any man of the team could hit `npc` from where he is, stopped and low: rounds in his gun, a
/// bullet's line to him with no teammate and no hostage in it, and the chance the fire rule asks. A line
/// not yet looked along counts as a chance
fn fair_chance(sq: &Squad, sim: &Sim, npc: usize) -> bool {
    let Some(st) = sq.elite.as_ref() else { return false };
    sq.members.iter().enumerate().any(|(k, m)| {
        let p = &sim.players[m.slot];
        if !alive(sim, m.slot) || !has(sq, k, npc) || p.ammo + p.reserve == 0 {
            return false;
        }
        let eye = sim.eye(m.slot);
        let (line, looked) = line_to(sq, sim, k, npc);
        !looked
            || line.is_some_and(|s| {
                let dist = dist3(s.aim, eye);
                engage::in_line(sim, m.slot, eye, s.aim) == (false, false) && hit_chance(engage::still_spread(sim, m.slot, true, dist), HIT_RADIUS) >= min_chance(st.minds[k].skill.nerve)
            })
    })
}

/// Whether the ground about a man, `ground` at an offset from his feet, goes on up to one side and down
/// to the other by steps: `span` is how far to each side is looked at, `step` the most a step rises
pub(super) fn on_stairs(step: f32, span: f32, ground: impl Fn(f32, f32) -> Option<f32>) -> bool {
    let Some(here) = ground(0.0, 0.0) else { return false };
    let steps = |rise: f32| rise.abs() > STAIR_RISE && rise.abs() <= step;
    [(1.0, 0.0), (0.0, 1.0), (FRAC_1_SQRT_2, FRAC_1_SQRT_2), (FRAC_1_SQRT_2, -FRAC_1_SQRT_2)].into_iter().any(|(x, z)| {
        let (Some(ahead), Some(behind)) = (ground(x * span, z * span), ground(-x * span, -z * span)) else { return false };
        let (up, down) = (ahead - here, here - behind);
        steps(up) && steps(down) && up * down > 0.0
    })
}

/// Whether `feet` are in the funnel of one of `doorways`
pub(super) fn in_passage<'a>(mut doorways: impl Iterator<Item = &'a Doorway>, feet: V3) -> bool {
    doorways.any(|d| (feet[1] - d.centre[1]).abs() <= crate::sim::brain::cover::OTHER_FLOOR && in_funnel(d, feet, HIT_RADIUS))
}

/// Whether no man of the team is where it may not stop: on a ladder or a climb, on stairs, or in an
/// open doorway's funnel
fn clear_to_stop(sq: &Squad, sim: &Sim) -> bool {
    let params = sim.world.params();
    sq.members.iter().filter(|m| alive(sim, m.slot)).all(|m| {
        let p = &sim.players[m.slot];
        let feet = p.player.pos;
        let ground = |x: f32, z: f32| sim.world.ground_at(feet[0] + x, feet[2] + z, feet[1] + params.step_up);
        let open = |e: &&crate::sim::tactical::rooms::DoorEdge| !e.doors.iter().any(|&d| sim.door_states.get(d).is_some_and(crate::door::counts_shut));
        p.ladder.is_none()
            && p.climbing.is_none()
            && !on_stairs(params.step_up, 2.0 * HIT_RADIUS, ground)
            && !sq.tactical.as_ref().is_some_and(|t| in_passage(t.maps.rooms.edges.iter().filter(open).map(|e| &e.frame), feet))
    })
}

/// A far contact of a man's own that may stop the team: who has it and which terrorist
fn spotted(sq: &Squad, sim: &Sim) -> Option<(usize, usize)> {
    let st = sq.elite.as_ref()?;
    // A throw, a breach or a fight from near has the team
    let near = sq.members.iter().any(|m| alive(sim, m.slot) && m.target.is_some_and(|t| dist3(t.aim, sim.eye(m.slot)) <= AT_ONCE));
    if near || !sq.spots.is_empty() || !sq.scripts.is_empty() || !clear_to_stop(sq, sim) {
        return None;
    }
    sq.members.iter().enumerate().filter(|(_, m)| alive(sim, m.slot)).find_map(|(k, m)| {
        let barred = |npc: usize| {
            let far = &st.pin.far;
            far.barred.iter().any(|b| b.0 == npc && sim.time < b.1) || far.legs.iter().any(|l| l.0 == npc && Some(l.1) == sq.team.leg_at())
        };
        st.minds[k].sense.far.iter().find(|f| f.noticed && !barred(f.npc) && sense::target_of(sim, f.npc).is_some()).map(|f| (m.slot, f.npc))
    })
}

/// The stop for this tick, before the hold is stepped: the one under way, ended when its terrorist
/// is down or lost, nothing has been fired, or the team may not stop; else one to begin. `leg`:
/// the team walks a leg of its plan and nothing else has it
pub(super) fn watch(sq: &mut Squad, sim: &Sim, leg: bool) -> Option<Stop> {
    let now = sim.time;
    let may = leg && sq.switches.farstop && sq.switches.reach && sq.team.speed != RoeSpeed::Blitz;
    let Some(mut stop) = sq.elite.as_ref()?.pin.far.stop else {
        let (by, npc) = if may { spotted(sq, sim)? } else { return None };
        let lead = sq.members.iter().find(|m| alive(sim, m.slot))?.slot;
        return Some(Stop { npc, by, lead, since: now, seen_at: now, shot_at: None, leaving: false });
    };
    if (0..sq.members.len()).any(|k| alive(sim, sq.members[k].slot) && has(sq, k, stop.npc)) {
        stop.seen_at = now;
    }
    let fallen = !alive(sim, stop.by) || !alive(sim, stop.lead);
    let why = if !may {
        Some("order")
    } else if sense::target_of(sim, stop.npc).is_none() {
        Some("down")
    } else if fallen && !(0..sq.members.len()).any(|k| sees(sq, sim, k, stop.npc)) {
        Some("no_eyes")
    } else if now - stop.seen_at >= super::shooter::ORIGIN_HOLD {
        Some("lost")
    } else if now - stop.shot_at.unwrap_or(stop.since) >= NO_SHOT {
        Some("no_shot")
    } else {
        None
    };
    if let Some(why) = why {
        end(sq, sim, why);
        return None;
    }
    sq.elite.as_mut()?.pin.far.stop = Some(stop);
    Some(stop)
}

/// The hold's answer for `stop`: taken up or kept, with `leaving` settled, or ended by the cap
pub(super) fn settle(sq: &mut Squad, sim: &Sim, stop: Option<Stop>, holds: bool) -> Option<Stop> {
    let under_way = sq.elite.as_ref()?.pin.far.stop.is_some();
    let mut stop = stop?;
    if !holds {
        if under_way {
            end(sq, sim, "cap");
        }
        return None;
    }
    if !under_way {
        if let (Some(at), Some(st)) = (sq.team.leg_at(), sq.elite.as_mut()) {
            st.pin.far.legs.push((stop.npc, at));
        }
        log(sq, sim, stop, "start");
    }
    // A team that has fired leaves only while he is in its sight: out of it, he is being lost
    let exposed = stop.shot_at.is_none() || (0..sq.members.len()).any(|k| sees(sq, sim, k, stop.npc));
    if !stop.leaving && exposed && !fair_chance(sq, sim, stop.npc) {
        stop.leaving = true;
        log(sq, sim, stop, "leave");
    }
    sq.elite.as_mut()?.pin.far.stop = Some(stop);
    Some(stop)
}

fn end(sq: &mut Squad, sim: &Sim, why: &'static str) {
    let Some(st) = sq.elite.as_mut() else { return };
    let Some(stop) = st.pin.far.stop.take() else { return };
    let now = sim.time;
    st.pin.far.barred.retain(|b| now < b.1);
    st.pin.far.barred.push((stop.npc, now + crate::sim::brain::pinned::HOLD_CAP));
    let asked: Vec<u32> = st.minds.iter_mut().filter_map(|m| std::mem::take(&mut m.pinned.away).ask).collect();
    for id in asked {
        sq.lines.cancel(id);
    }
    log(sq, sim, stop, why);
}

/// Each held man of a team that leaves the line goes to the nearest place out of it, when the cover
/// map has one near; else he stays as he is
pub(super) fn leave(sq: &mut Squad, sim: &Sim) {
    let Some(st) = sq.elite.as_ref() else { return };
    let Some(stop) = st.pin.far.stop.filter(|s| s.leaving) else { return };
    if sq.tactical.is_none() {
        return;
    }
    let Some(n) = sim.npcs.get(stop.npc) else { return };
    let eye = [n.pos[0], n.floor + sim.world.params().eye(false), n.pos[2]];
    for k in 0..sq.members.len() {
        let slot = sq.members[k].slot;
        let feet = sim.players[slot].player.pos;
        let Some(st) = sq.elite.as_mut() else { return };
        let mind = &mut st.minds[k];
        if !mind.pinned.held {
            continue;
        }
        let away = &mut mind.pinned.away;
        while away.path.first().is_some_and(|p| flat(*p, feet) < cover::REACHED) {
            away.path.remove(0);
        }
        if !away.asked {
            let id = sq.lines.ask(LineQuery::Cover { near: feet, within: LEAVE_WITHIN, threats: vec![eye], k: cover::OFFERED });
            (away.asked, away.ask) = (true, Some(id));
        }
        let Some(id) = away.ask else { continue };
        let Some(LineAnswer::Cover(picks)) = sq.lines.take(id) else { continue };
        let path = cover::way_out(sq, sim, feet, &picks, sim.players[slot].player.crouched).unwrap_or_default();
        if let Some(st) = sq.elite.as_mut() {
            let away = &mut st.minds[k].pinned.away;
            (away.ask, away.path) = (None, path);
        }
    }
}

/// Sets a man walking out of the line, if he has a way
pub(super) fn walk(away: &Away, d: &mut Decision) -> bool {
    let Some(&at) = away.path.first() else { return false };
    (d.goal, d.short, d.stop, d.gait, d.crouch) = (Some(at), true, false, Gait::Run, false);
    true
}

/// Where a held man of a stop looks with no one to shoot at
pub(super) fn look(sq: &Squad, sim: &Sim) -> Option<V3> {
    let stop = sq.elite.as_ref()?.pin.far.stop?;
    sense::target_of(sim, stop.npc).map(|t| t.1)
}

/// A round that left the gun of a man of the team keeps its stop going
pub(super) fn note_shots(sq: &mut Squad, sim: &Sim, events: &[Event]) {
    let members = &sq.members;
    if let Some(stop) = sq.elite.as_mut().and_then(|st| st.pin.far.stop.as_mut())
        && events.iter().any(|e| matches!(e, Event::Shot { player, .. } if members.iter().any(|m| m.slot == *player)))
    {
        stop.shot_at = Some(sim.time);
    }
}

#[cfg(test)]
mod tests;
