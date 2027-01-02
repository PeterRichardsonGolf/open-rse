//! par+: rainbow_ai
//! The team working as one: mates look where a man of ours was hit from (`alert`). Its roles,
//! covering a teammate who is down or crossing, and never crossing a teammate's line of fire are
//! not yet: each member still fights and follows by himself.

use super::super::{Squad, alive, dist3, length};
use super::Decision;
use crate::net::bot::sub;
use crate::sim::brain::dominate::in_funnel;
use crate::sim::{Event, HIT_RADIUS, Sim};
use crate::sim::brain::utility::Behaviour;

type V3 = [f32; 3];

/// What the team's roles keep between ticks
#[derive(Default)]
pub(in crate::sim::squad) struct TeamworkState {}

/// The team's roles this tick: none yet
pub(super) fn roles(sq: &mut Squad, sim: &Sim) {
    let _ = (sq, sim);
}

/// How much member `k` (in the squad's order) wants to cover a teammate: nothing yet
pub(super) fn score(sq: &Squad, sim: &Sim, k: usize) -> Option<(Behaviour, f32)> {
    let _ = (sq, sim, k);
    None
}

/// Par+ rainbow_ai: a mate this near the man hit turns whether he has him in view or not (units)
const ALERT_NEAR: f32 = 300.0;
/// Par+ rainbow_ai: further off, out to this, he turns when he has him in view (units)
const ALERT_SEEN: f32 = 900.0;
/// Par+ rainbow_ai: how long he looks, seconds
const ALERT_FOR: f32 = 2.0;
/// par+: rainbow_ai
/// Ours: how far ahead (units) the point is that he turns to look at
const LOOK_REACH: f32 = 1000.0;

/// Whether a man `dist` from the one hit turns, `in_view` or not
fn reached(dist: f32, in_view: bool) -> bool {
    dist <= ALERT_NEAR || (dist <= ALERT_SEEN && in_view)
}

/// par+: rainbow_ai
/// A man of ours was hit, or fell, by a terrorist's round this tick. Each member
/// near him, or a little further off with him in view (and with `rearwatch` whoever hears the
/// shot, however far off), looks a moment where it came from: toward
/// the shooter when the shot can be heard where the member stands, else the way the man was
/// struck. It is a look only, and tells no one where the shooter is. The player's own man is
/// never turned. The man who owns a room entry's opening is turned for no longer than one look:
/// he has it back for as long before he may be turned again.
pub(super) fn alert(sq: &mut Squad, sim: &Sim, human: usize, events: &[Event], shots: &std::cell::OnceCell<Vec<super::sense::TerroristShot>>) {
    let now = sim.time;
    let hits: Vec<(usize, V3, V3)> = events
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let Event::OperativeHit { player, from, .. } = e else { return None };
            // The shot it came with follows it: only a terrorist's counts
            let shot = events[i + 1..].iter().find(|s| matches!(s, Event::Shot { .. } | Event::CharacterShot { .. }))?;
            let Event::CharacterShot { npc, start, .. } = shot else { return None };
            sim.npcs.get(*npc).is_some_and(|n| n.mind.is_some()).then_some((*player, *from, *start))
        })
        .collect();
    if hits.is_empty() {
        return;
    }
    // Matched to their sounds once a tick, for all the teams
    let shots = shots.get_or_init(|| super::sense::terrorist_shots(sim, events, &mut vec![false; events.len()]));
    let holder = sq.elite.as_ref().and_then(|st| st.team.entry.running.as_ref()).and_then(|e| e.cover);
    let observing = sq.observing;
    let rear = sq.switches.rearwatch;
    let chest = sim.world.params().body_height(false) * crate::sim::tactical::rooms::CHEST;
    let Some(st) = sq.elite.as_mut() else { return };
    let answers = &st.answers;
    for (victim, from, start) in hits {
        let Some(feet) = sim.players.get(victim).map(|p| p.player.pos) else { continue };
        let noise = shots.iter().find(|s| s.start == start).and_then(|s| s.noise);
        for (k, m) in sq.members.iter().enumerate() {
            if m.slot == victim || !alive(sim, m.slot) || (m.slot == human && !observing) {
                continue;
            }
            let eye = sim.eye(m.slot);
            let dist = dist3(sim.players[m.slot].player.pos, feet);
            // The sound tells as much to one who hears the shot as the sight of the man struck does (`rearwatch`)
            let heard = noise.is_some_and(|(reach, noise)| sim.hears(noise, start, reach, eye).is_some());
            // Hearing alone turns no man from a doorway he has to see to
            let by_ear = || rear && heard && super::shooter::turns(answers, m.slot, start) && !sq.team.covers_door(m.slot) && !st.team.entry.running.as_ref().is_some_and(|e| super::entry::has_part(e, m.slot));
            if !(reached(dist, dist > ALERT_NEAR && dist <= ALERT_SEEN && sim.sees_clear(eye, [feet[0], feet[1] + chest, feet[2]])) || by_ear()) {
                continue;
            }
            let Some(mind) = st.minds.get_mut(k) else { continue };
            if holder == Some(m.slot) && mind.sense.alert.is_some_and(|a| now < a.1 + ALERT_FOR) {
                continue;
            }
            let to = sub(from, if heard { eye } else { feet });
            let flat = length([to[0], 0.0, to[2]]);
            if flat > 1.0 {
                mind.sense.alert = Some(([to[0] / flat, 0.0, to[2] / flat], now + ALERT_FOR));
            }
        }
    }
}

/// The look of `alert` over each member's decision, last: none for a man with a target or firing,
/// getting away from a grenade or a shot, leaning round a frame, at a door's leaf, with a grenade
/// or a kit in hand, on a ladder, or in a doorway or on his way in through one
pub(super) fn apply(sq: &mut Squad, sim: &Sim, decisions: &mut [Decision]) {
    let now = sim.time;
    let Some(st) = sq.elite.as_ref() else { return };
    let rooms = sq.tactical.as_ref().map(|t| &t.maps.rooms);
    let entry = st.team.entry.running.as_ref();
    for (k, m) in sq.members.iter().enumerate() {
        let (Some(mind), Some(d)) = (st.minds.get(k), decisions.get_mut(k)) else { continue };
        let Some((dir, _)) = mind.sense.alert.filter(|a| now < a.1) else { continue };
        let slot = m.slot;
        let p = &sim.players[slot];
        let busy = d.target.is_some()
            || d.fire
            || d.legs == Behaviour::Evade
            || d.peek != 0
            || d.door.is_some()
            || p.equipped_grenade
            || p.throw.is_some()
            || p.ladder.is_some()
            || sim.is_working(slot)
            // Answering a shooter whose place he holds his gun on, between its rounds too
            || mind.shooter.origin().is_some_and(|o| d.look == Some(o))
            || sq.scripts.iter().any(|s| s.slot == slot);
        let going_in = entry.is_some_and(|e| matches!(e.step, super::entry::EntryStep::Flow) && e.inside.iter().any(|i| i.0 == slot))
            || rooms.is_some_and(|r| r.edges.iter().any(|e| in_funnel(&e.frame, p.player.pos, HIT_RADIUS)));
        if !busy && !going_in {
            let eye = sim.eye(slot);
            d.glance = Some([eye[0] + dir[0] * LOOK_REACH, eye[1], eye[2] + dir[2] * LOOK_REACH]);
        }
    }
}

/// The guards over every member's decision, last before the keys (a move across a teammate's
/// line of fire waits): none yet
pub(super) fn guard(sq: &Squad, sim: &Sim, decisions: &mut [Decision]) {
    let _ = (sq, sim, decisions);
}

#[cfg(test)]
mod tests;
