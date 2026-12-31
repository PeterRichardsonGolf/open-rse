//! The elite team's sight beyond the terrorists' own: under the open sky a man makes a contact further off than
//! today's reach, by the game's difficulty and whether the target stands in the dark. It takes a clear line
//! that lasts, looked for a few times a second, and he fires on it only still and low, or on a post.

use super::super::{Pace, Squad, alive, dist3};
use super::sense::{kept_counting, reach, target_of, terrorist_yaw, view, viewer_factor};
use super::Decision;
use crate::mission::Difficulty;
use crate::sim::brain::perceive::{self, ViewRule};
use crate::sim::squad::Sighting;
use crate::sim::Sim;
use crate::telemetry::AiEvent;

type V3 = [f32; 3];

/// par+: rainbow_ai. No contact further than this
const CAP: f32 = 13000.0;
/// par+: rainbow_ai. A man looks beyond today's reach every this many ticks (a quarter of a second), on a tick of
/// his own by his slot
const LOOK_EVERY: u64 = 15;
/// par+: rainbow_ai. The nearest terrorists in his view he looks for
const MOST: usize = 8;
/// par+: rainbow_ai. The most such sight lines a tick for the whole team; who is left waits for the next
const LINES: usize = 40;
/// par+: rainbow_ai. The seconds a line must stay clear at the far limit
const NOTICE: f32 = 1.0;
/// par+: rainbow_ai. The ticks a noticed contact's line is kept before it is looked along again
const KEEP: u64 = 6;

/// How many times the mission's sight the team makes a contact at, by where the target is
/// par+: rainbow_ai
pub(super) fn multiple(difficulty: Difficulty, outdoors: bool, dark: bool) -> f32 {
    match (outdoors, difficulty, dark) {
        (false, _, _) | (true, Difficulty::Hard, _) => 1.0,
        (true, Difficulty::Easy, false) => 2.0,
        (true, Difficulty::Easy, true) => 1.5,
        (true, Difficulty::Medium, false) => 1.5,
        (true, Difficulty::Medium, true) => 1.25,
    }
}

/// Today's reach and the far one for one man and one target, and what set the far one. `factor` is how he
/// stands and moves times how visible the target is; `sight` the mission's, `today` the team's own reach
/// before that factor. The far clip and the fog's half stop it, and it is never below today's.
pub(super) fn limit(sight: f32, today: f32, factor: f32, mult: f32, clip: f32, fog: f32) -> (f32, f32, &'static str) {
    let from = today * factor;
    let (to, what) = [(CAP, "130m"), (clip, "far_clip"), (fog, "fog")].into_iter().fold((mult * sight * factor, "range"), |a, b| if b.0 < a.0 { b } else { a });
    (from, to.max(from), what)
}

/// The seconds a clear line is needed at `dist`: none at today's reach `from`, `NOTICE` at the limit `to`
pub(super) fn notice_after(dist: f32, from: f32, to: f32) -> f32 {
    ((dist - from) / (to - from).max(1.0)).clamp(0.0, 1.0) * NOTICE
}

/// A terrorist a member has, or is noticing, beyond today's reach
#[derive(Clone, Copy, Debug)]
pub(super) struct Far {
    pub npc: usize,
    pub noticed: bool,
    /// Since when the line has been clear
    since: f32,
    /// Where he would be aimed at, and his floor, at the last look
    pub aim: V3,
    pub floor: f32,
    /// What his bullet reaches of him, as last looked, and on which tick
    pub line: Option<Sighting>,
    pub looked: Option<u64>,
}

/// Whether the terrorist's place is dark: its sky is night's (`Sim::dark_below`) and the light on it low
fn dark(sim: &Sim, feet: V3) -> bool {
    let Some(lights) = sim.lights.as_deref().filter(|_| sim.dark_below > 0.0) else { return false };
    crate::elite_night::light_level(lights.character(sim.room_number([feet[0], feet[1] + 10.0, feet[2]]), [feet[0], feet[1] + 100.0, feet[2]]).tint) < sim.dark_below
}

/// Looks along the lines to the noticed contacts that are due, the longest unlooked first, for as
/// long as the team's sight lines for the tick last: `used` of them went to looking for contacts
pub(super) fn refresh(sq: &mut Squad, sim: &Sim, used: usize) {
    let ticks = sq.ticks;
    let Some(st) = sq.elite.as_mut() else { return };
    let (marks, minds) = (&st.marks, &mut st.minds);
    let mut due: Vec<(Option<u64>, usize, usize)> = Vec::new();
    for (k, _) in sq.members.iter().enumerate().filter(|(_, m)| alive(sim, m.slot)) {
        due.extend(minds[k].sense.far.iter().enumerate().filter(|(_, f)| f.noticed && f.looked.is_none_or(|t| ticks >= t + KEEP)).map(|(h, f)| (f.looked, k, h)));
    }
    due.sort_unstable();
    let mut cast = used;
    for (_, k, h) in due {
        if cast >= LINES {
            break;
        }
        let eye = sim.eye(sq.members[k].slot);
        let f = &mut minds[k].sense.far[h];
        (f.line, f.looked) = (kept_counting(sim, sq.members[k].slot, marks, eye, f.npc, &mut cast), Some(ticks));
    }
}

/// Lets every far contact go, and the fight with one
pub(super) fn forget(sq: &mut Squad) {
    let Some(st) = sq.elite.as_mut() else { return };
    for (m, mind) in sq.members.iter_mut().zip(&mut st.minds) {
        mind.sense.far.clear();
        mind.sense.far_due = false;
        if let Some(target) = mind.sense.far_target.take() && m.target.is_some_and(|t| t.npc == target) {
            m.target = None;
            mind.gunner.stand_down();
        }
    }
}

/// Looks beyond today's reach for every man due a look; the sight lines it cast
pub(super) fn look(sq: &mut Squad, sim: &Sim) -> usize {
    let on = sq.switches.reach && sq.switches.sight && multiple(sim.difficulty, true, false) > 1.0;
    let ticks = sq.ticks;
    let Some(st) = sq.elite.as_ref() else { return 0 };
    // Those left waiting first, then those whose tick it is
    let mut due: Vec<(bool, usize)> = (0..sq.members.len())
        .filter(|&k| on && alive(sim, sq.members[k].slot))
        .filter_map(|k| {
            let waits = st.minds[k].sense.far_due;
            (waits || (ticks + sq.members[k].slot as u64) % LOOK_EVERY == 0).then_some((!waits, k))
        })
        .collect();
    if due.is_empty() {
        return 0;
    }
    due.sort_unstable();
    let targets: Vec<usize> = (0..sim.npcs.len()).filter(|&i| target_of(sim, i).is_some()).collect();
    let feet: Vec<V3> = targets.iter().map(|&i| [sim.npcs[i].pos[0], sim.npcs[i].floor, sim.npcs[i].pos[2]]).collect();
    let outdoors = sq.outdoors(sim, &feet);
    let dim: Vec<bool> = feet.iter().zip(&outdoors).map(|(&at, &out)| out && dark(sim, at)).collect();
    let (logging, now, today) = (sim.fight_log.is_some(), sim.time, reach(sim));
    let half = view(sim).half;
    let Some(st) = sq.elite.as_mut() else { return 0 };
    let (marks, minds) = (&st.marks, &mut st.minds);
    let mut lines = 0;
    for (_, k) in due {
        let m = &sq.members[k];
        let sense = &mut minds[k].sense;
        if lines >= LINES {
            sense.far_due = true;
            continue;
        }
        let facing = terrorist_yaw(minds[k].gunner.facing().0);
        let sense = &mut minds[k].sense;
        let eye = sim.eye(m.slot);
        let factor = viewer_factor(sim, m.slot);
        let cone = ViewRule { half, range: f32::MAX };
        // (distance, terrorist, limit, what set it)
        let mut found: Vec<(f32, usize, f32, f32, &'static str)> = targets
            .iter()
            .enumerate()
            .filter(|&(t, &i)| outdoors[t] && !m.seen.contains(&i))
            .filter_map(|(t, &i)| {
                let (_, at, visible) = target_of(sim, i)?;
                let dist = dist3(eye, at);
                let (from, to, what) = limit(sim.sight, today, factor * visible, multiple(sim.difficulty, true, dim[t]), sim.far_clip, sim.fog_half);
                (dist > from && dist <= to && perceive::in_view(&cone, eye, facing, at, 1.0)).then_some((dist, i, from, to, what))
            })
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        found.truncate(MOST);
        let mut lost: Vec<usize> = Vec::new();
        sense.far.retain(|f| {
            let keep = found.iter().any(|t| t.1 == f.npc);
            if !keep && f.noticed {
                lost.push(f.npc);
            }
            keep
        });
        sense.far_due = false;
        let mine = sim.line_rooms(sim.players[m.slot].player.pos, sim.players[m.slot].current_room);
        for (dist, i, from, to, what) in found {
            let n = &sim.npcs[i];
            let theirs = sim.line_rooms([n.pos[0], n.floor, n.pos[2]], None);
            let mark = marks.of(sim, i);
            let body = mark.chest_at(n);
            if lines >= LINES {
                sense.far_due = true;
                break;
            }
            lines += 1;
            let mut aim = sim.sees_by(crate::sim::Shooter::Player(m.slot), eye, &mine, body, &theirs).then_some(body);
            if aim.is_none() && let Some(head) = mark.head_at(n) {
                if lines >= LINES {
                    sense.far_due = true;
                    break;
                }
                lines += 1;
                aim = sim.sees_by(crate::sim::Shooter::Player(m.slot), eye, &mine, head, &theirs).then_some(if sim.aim_at_seen_part { head } else { body });
            }
            let aim = aim.filter(|&a| !sim.behind_armor(m.slot, i, eye, a));
            let held = sense.far.iter().position(|f| f.npc == i);
            let Some(aim) = aim else {
                if let Some(h) = held {
                    if sense.far.remove(h).noticed {
                        lost.push(i);
                    }
                }
                continue;
            };
            let h = held.unwrap_or_else(|| {
                sense.far.push(Far { npc: i, noticed: false, since: now, aim, floor: n.floor, line: None, looked: None });
                sense.far.len() - 1
            });
            let f = &mut sense.far[h];
            (f.aim, f.floor) = (aim, n.floor);
            // (half a tick's room for the seconds' rounding)
            if !f.noticed && now - f.since >= notice_after(dist, from, to) - crate::sim::TICK / 2.0 {
                f.noticed = true;
                sq.events.push(AiEvent::Sight { t: now, slot: m.slot, npc: i, distance: dist, reach: to, cap: what });
                if logging {
                    sq.sights.push((m.slot, i, true));
                }
            }
        }
        if logging {
            sq.sights.extend(lost.into_iter().map(|i| (m.slot, i, false)));
        }
    }
    lines
}

/// Whether a man may fire on a contact beyond today's reach, by what he is doing and what he decided: still, and
/// low or on a post
/// `held`: the hold will still him after this (`pinned`), so where his legs would go does not count
fn may_fire(sim: &Sim, slot: usize, d: &Decision, post: bool, held: bool) -> bool {
    let p = &sim.players[slot];
    (held || d.stop || d.goal.is_none()) && !Pace::of(sim, p).moving && (p.player.crouched || post)
}

/// Gives each man who may fire on his far contacts those of them his bullet reaches, among what he has `seen`;
/// which they are, member by member. A man who may no longer lets his far target go.
pub(super) fn offer(sq: &mut Squad, sim: &Sim, seen: &mut [Vec<Sighting>], decisions: &[Decision]) -> Vec<Vec<usize>> {
    let mut given = vec![Vec::new(); sq.members.len()];
    let Some(st) = sq.elite.as_mut() else { return given };
    let minds = &mut st.minds;
    for (k, m) in sq.members.iter_mut().enumerate() {
        if !alive(sim, m.slot) {
            continue;
        }
        let mind = &mut minds[k];
        let held = mind.pinned.held && mind.pinned.away.path.is_empty();
        if may_fire(sim, m.slot, &decisions[k], mind.moving.post, held) {
            for f in mind.sense.far.iter().filter(|f| f.noticed) {
                if !seen[k].iter().any(|s| s.npc == f.npc) && target_of(sim, f.npc).is_some() && let Some(s) = f.line {
                    seen[k].push(s);
                    given[k].push(f.npc);
                }
            }
        }
        if let Some(target) = mind.sense.far_target {
            let by_today = seen[k].iter().any(|s| s.npc == target) && !given[k].contains(&target);
            if by_today {
                mind.sense.far_target = None;
            } else if !given[k].contains(&target) && m.target.is_some_and(|t| t.npc == target) && !may_fire(sim, m.slot, &decisions[k], mind.moving.post, held) {
                (m.target, mind.sense.far_target) = (None, None);
                mind.gunner.stand_down();
            }
        }
    }
    given
}

/// After every part has had its say: no round at a far contact from a man who moves or stands in the open
pub(super) fn hold(sq: &mut Squad, sim: &Sim, given: &[Vec<usize>], decisions: &mut [Decision]) {
    let Some(st) = sq.elite.as_mut() else { return };
    for (k, m) in sq.members.iter().enumerate() {
        if !alive(sim, m.slot) {
            continue;
        }
        let mind = &mut st.minds[k];
        let target = decisions[k].target.map(|t| t.0);
        if target.is_some_and(|t| given[k].contains(&t)) {
            mind.sense.far_target = target;
        }
        if mind.sense.far_target.is_some() && target == mind.sense.far_target && !may_fire(sim, m.slot, &decisions[k], mind.moving.post, false) {
            decisions[k].fire = false;
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
