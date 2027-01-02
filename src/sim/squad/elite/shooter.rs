//! The answer to a shooter no one sees (ours: the `shooter` part). The original's operatives
//! learn where such a shooter is only from hearing his shots, look there, and must still see him
//! to fight him. Ours goes on from there:
//!
//! - A member who heard a terrorist's shot, or had one pass close by, keeps where it left the gun
//!   as his look, refreshed by each new shot from about there, in place of the short look at a
//!   heard shot and the turn back.
//! - Not seeing the shooter, he crouches (which lets him see further) and stays where he is, and
//!   fires short bursts at where the shots come from while his bullet reaches it, never with a
//!   teammate or a hostage near the line.
//! - Still unseen a while later, the one of the team nearest it makes one short move toward it,
//!   to see him; the others hold and look.
//!
//! It ends when he sees a terrorist there, or when no shot has come from there for a while. A
//! target he sees, a grenade to get away from, a step of the team's and the player's orders come
//! first; the reaction's step out of the line of fire does not (he holds and answers instead): a team sent somewhere or called back goes, and under a hold no one
//! moves toward the shooter. What he learns comes only from what he heard and what passed by him.
//! With `contact_return_fire` the team's own search sending it somewhere is not such a step: a
//! searching team answers first, and the search waits for it as for a fight.

// par+: rainbow_ai
// Whom a shot turns, and who closes. A shot at the team (one that passes near a member or the
// player they follow) is answered by all who hear it, and takes the place of one only heard. A
// shot only heard, at nobody of the team, is answered by one member, the one who has to turn
// least: the others keep watching what they watched. While the one they follow has a grenade in
// his hand, by nobody. The closing move is made for a shot at the team alone, and never behind a
// player on follow.
// A man with no line to the place looks at it a while and then goes on with what he was doing,
// unless he was shot at himself; the closing move takes only a place with a line, and steps round
// something solid that is near.

use super::super::{BURST_ROUNDS, Order, SHOT_AT_WITHIN, Squad, alive, can_hit, direct_clear, dist3, flat, heard_place};
use super::Decision;
use super::engage::line_blockers;
use super::sense::{TerroristShot, view};
use crate::net::bot::{angle_between, sub, yaw_of};
use crate::plan::RoeMode;
use crate::sim::brain::fire::{self, ModeSituation};
use crate::sim::brain::perceive::{self, pass_distance};
use crate::sim::brain::pinned;
use crate::sim::brain::utility::Behaviour;
use crate::sim::characters::Gait;
use crate::sim::tactical::sightings::MERGE_HEARD;
use crate::sim::{Cause, Event, Sim, TICK, terrorist};
use crate::telemetry::AiEvent;
use crate::weapon::Mode;

type V3 = [f32; 3];

/// Ours: how long, seconds, a member keeps where the shots came from after the last one: twice the
/// original's look at a heard shot, so a shooter who fires every few seconds keeps him on it, and
/// "a few seconds" of quiet ends it
pub const ORIGIN_HOLD: f32 = 4.0;

/// Ours: how long, seconds, the team holds crouched and looking before one member closes: about
/// the time a crouch and a settled look take
pub const ORIGIN_LOOK: f32 = 1.5;

/// Ours: the longest the closing move goes, units (4 m): a few steps, short enough that he is not
/// long in the open walking toward the shooter
pub const CLOSE_STEP: f32 = 400.0;

/// par+: rainbow_ai
/// A place nearer than this, units (6 m), with something solid between: the closing move steps
/// round to a line instead of walking at it
const SIDE_WITHIN: f32 = 600.0;

/// Ours: the closing move never goes nearer the shots' place than this, units (3 m): he moves to
/// see the shooter, not to reach him
const CLOSE_KEEP: f32 = 300.0;

/// Ours: a move shorter than this, units, is not worth making
const CLOSE_LEAST: f32 = 60.0;

/// Ours: on the walk grid, the closing move goes to the grid's place nearest the point it aims
/// for, no further than this from it, units (about a stride)
const CLOSE_NEAR: f32 = 150.0;

/// Ours: the closing move is done this near its place, units
const CLOSE_REACHED: f32 = 40.0;

/// Ours: the closing move is given up after this long, seconds, however far it got: twice what a
/// walk of `CLOSE_STEP` takes
const CLOSE_FOR: f32 = 4.0;

/// Ours: the place a round came nearest a man is looked at from this far back along it, units, so
/// that a round stopped by a wall is seen from the side of the wall it came from
/// par+: rainbow_ai
const SHOT_BACK: f32 = 10.0;

/// Ours: the rest between two bursts at a shooter he does not see, seconds: long enough not to
/// empty a magazine at a place, short enough to keep the shooter's head down
const SUPPRESS_REST: f32 = 1.0;

/// What a member's answer to an unseen shooter keeps between ticks
#[derive(Default)]
pub(in crate::sim::squad) struct ShooterState {
    /// Where the shots come from (where they left the gun), and when the last came
    origin: Option<V3>,
    last: f32,
    /// par+: rainbow_ai
    /// Whether a shot from there was at the team: not only heard
    at_us: bool,
    /// Since when he has held it crouched and still, if he has
    low_since: Option<f32>,
    /// par+: rainbow_ai
    /// Since when he has looked there, and whether he has gone back to what he was doing, having
    /// no line to it
    looking_since: Option<f32>,
    left: bool,
    /// Whether the team has made its closing move for this place, and where his own goes and
    /// since when, while he is the one making it
    closed: bool,
    close_to: Option<V3>,
    close_since: f32,
    /// Rounds in the magazine at the last look, rounds fired in the burst under way, and when the
    /// rest after it ends
    rounds: u32,
    burst: u32,
    rest_until: f32,
}

impl ShooterState {
    /// Where the shots he answers come from, if he answers any
    pub fn origin(&self) -> Option<V3> {
        self.origin
    }

    /// par+: rainbow_ai
    /// Whether the place still has him: he answers one and has not gone back to his own doing
    pub fn answering(&self) -> bool {
        self.origin.is_some() && !self.left
    }

    /// Whether he is making the closing move
    pub fn closing(&self) -> bool {
        self.close_to.is_some()
    }

    /// A new place the shots come from, at `now`: the move and the waits begin again; the burst's
    /// count is kept
    fn take(&mut self, at: V3, now: f32) {
        *self = ShooterState { origin: Some(at), last: now, rounds: self.rounds, burst: self.burst, rest_until: self.rest_until, ..ShooterState::default() };
    }

    /// The answer is over; the burst's count is kept
    fn end(&mut self) {
        *self = ShooterState { rounds: self.rounds, burst: self.burst, rest_until: self.rest_until, ..ShooterState::default() };
    }
}

/// par+: rainbow_ai
/// A terrorist's shot of this tick, and who of the team answers it: where it left the gun, whether
/// it was at the team, and for one only heard the one member (by slot) it may turn
#[derive(Clone, Copy)]
pub(super) struct Answer {
    start: V3,
    at_team: bool,
    one: Option<usize>,
}

/// par+: rainbow_ai
/// Whether the shot that left the gun at `start` may turn the man at `slot`: one at the team, or
/// one only heard that is his to answer. A noise that is no shot of this tick's may
pub(super) fn turns(answers: &[Answer], slot: usize, start: V3) -> bool {
    !answers.iter().any(|a| a.start == start && !a.at_team && a.one != Some(slot))
}

/// par+: rainbow_ai
/// Keeps `places` as the record's places of the shots only heard: one at the team takes its own
/// out again
pub(super) fn heard_only(places: &mut Vec<V3>, sim: &Sim, answers: &[Answer]) {
    for a in answers {
        let at = heard_place(sim, a.start).0;
        places.retain(|p| *p != at);
        if !a.at_team {
            places.push(at);
        }
    }
}

/// The player the team follows, if it is a player's: not one it was sent away from
fn player_followed(sq: &Squad, sim: &Sim, human: usize) -> Option<usize> {
    let leads = !sq.observing && matches!(sq.order, Order::Follow | Order::Hold);
    Some(human).filter(|&h| leads && sim.players.get(h).is_some_and(|p| p.active))
}

/// Whether the one the team follows, the player or its first man up, has a grenade in his hand:
/// taken out, wound up or swung back, until it has left it
fn leader_has_grenade(sq: &Squad, sim: &Sim, human: usize) -> bool {
    let lead = player_followed(sq, sim, human).filter(|&h| alive(sim, h));
    let lead = lead.or_else(|| sq.members.iter().map(|m| m.slot).find(|&s| alive(sim, s)));
    lead.is_some_and(|s| sim.players[s].throw.map_or(sim.players[s].equipped_grenade, |t| !t.thrown))
}

/// par+: rainbow_ai
/// Before anyone takes this tick's shots: which were at the team, and for each only heard the one
/// member it may turn: one who answers a place within `MERGE_HEARD` of it already, else of those
/// free to, the one with the least to turn
pub(super) fn who_answers(sq: &Squad, sim: &Sim, human: usize, events: &[Event], shots: &[TerroristShot]) -> Vec<Answer> {
    let Some(st) = sq.elite.as_ref() else { return Vec::new() };
    let now = sim.time;
    let params = sim.world.params();
    // (a man this tick's fire felled was still shot at)
    let standing = |s: usize| alive(sim, s) || events.iter().any(|e| matches!(e, Event::Kill { victim, cause: Cause::Terrorist, .. } if *victim == s));
    let ours: Vec<usize> = sq.members.iter().map(|m| m.slot).chain(player_followed(sq, sim, human)).filter(|&s| standing(s)).collect();
    let busy = |s: usize| sq.spots.iter().any(|p| p.slot == s) || sq.scripts.iter().any(|p| p.slot == s);
    let covering = leader_has_grenade(sq, sim, human);
    shots
        .iter()
        .map(|shot| {
            let at_team = ours.iter().any(|&s| {
                let p = &sim.players[s].player;
                pass_distance(shot.start, shot.end, p.pos, params.body_height(p.crouched)) <= SHOT_AT_WITHIN
            });
            let mut one: Option<(bool, f32, usize)> = None;
            if !at_team && !covering {
                for (k, (m, mind)) in sq.members.iter().zip(&st.minds).enumerate() {
                    let slot = m.slot;
                    if !alive(sim, slot) || m.target.is_some() || busy(slot) || super::react::from_grenade(sq, k) {
                        continue;
                    }
                    let eye = sim.eye(slot);
                    if !shot.noise.is_some_and(|(reach, noise)| sim.hears(noise, shot.start, reach, eye).is_some()) || sees_there(sim, &m.seen, shot.start) {
                        continue;
                    }
                    let s = &mind.shooter;
                    let held = s.origin.filter(|_| now - s.last <= ORIGIN_HOLD);
                    let holds = held.is_some_and(|o| flat(o, shot.start) <= MERGE_HEARD);
                    // One who answers another place keeps to it
                    if held.is_some() && !holds {
                        continue;
                    }
                    let turn = angle_between(mind.gunner.facing().0, yaw_of(sub(shot.start, eye))).abs();
                    if one.is_none_or(|(h, t, _)| (holds && !h) || (holds == h && turn < t)) {
                        one = Some((holds, turn, slot));
                    }
                }
            }
            Answer { start: shot.start, at_team, one: one.map(|o| o.2) }
        })
        .collect()
}

/// After the game's tick: each living member who heard a terrorist's shot (`Sim::hears`, as the
/// senses hear it) or had one pass within `SHOT_AT_WITHIN` of him, and does not see a terrorist
/// where it came from, keeps where it left the gun, if the shot may turn him (`who_answers`). A
/// shot from within `MERGE_HEARD` of the place he keeps refreshes it; one from elsewhere takes its
/// place only if it was at him, if it was at the team and his was only heard, or once the place he
/// keeps is `ORIGIN_HOLD` old.
pub(super) fn note(sq: &mut Squad, sim: &Sim, events: &[Event], shots: &[TerroristShot]) {
    let now = sim.time;
    if shots.is_empty() {
        return;
    }
    let params = sim.world.params();
    let mut began = Vec::new();
    let Some(st) = sq.elite.as_mut() else { return };
    for (k, m) in sq.members.iter().enumerate() {
        // A man this tick's fire felled is heard of by the team all the same
        let felled = !alive(sim, m.slot) && std::mem::take(&mut st.minds[k].pinned.up)
            && events.iter().any(|e| matches!(e, Event::Kill { victim, cause: Cause::Terrorist, .. } if *victim == m.slot));
        if !alive(sim, m.slot) && !felled {
            continue;
        }
        let p = &sim.players[m.slot];
        let eye = sim.eye(m.slot);
        let height = params.body_height(p.player.crouched);
        for shot in shots {
            let at_team = st.answers.iter().any(|a| a.start == shot.start && a.at_team);
            let at_him = pass_distance(shot.start, shot.end, p.player.pos, height) <= SHOT_AT_WITHIN;
            if at_him && came_near_in_the_open(sim, shot.start, shot.end, p.player.pos, height) {
                let pin = &mut st.minds[k].pinned;
                pin.near = Some(now);
                pin.from = Some(shot.start);
                if !sees_there(sim, &m.seen, shot.start) {
                    pin.unseen_at = Some(now);
                }
                if pinned::from_afar(flat(p.player.pos, shot.start)) {
                    pin.at = Some(now);
                    st.pin.fire = Some((now, shot.start));
                }
            }
            if felled {
                continue;
            }
            let s = &mut st.minds[k].shooter;
            let heard = shot.noise.is_some_and(|(reach, noise)| sim.hears(noise, shot.start, reach, eye).is_some());
            if !(at_him || heard) || sees_there(sim, &m.seen, shot.start) || !turns(&st.answers, m.slot, shot.start) {
                continue;
            }
            let held = s.origin.filter(|_| now - s.last <= ORIGIN_HOLD);
            match held {
                Some(o) if flat(o, shot.start) <= MERGE_HEARD => {
                    s.origin = Some(shot.start);
                    s.last = now;
                    s.at_us |= at_team;
                }
                Some(_) if !(at_him || at_team && !s.at_us) => {}
                _ => {
                    if s.origin.is_none() {
                        began.push(m.slot);
                    }
                    s.take(shot.start, now);
                    s.at_us = at_team;
                }
            }
        }
    }
    for slot in began {
        sq.events.push(AiEvent::Behaviour { t: now, slot, what: "shooter" });
    }
}

/// Whether a round from `start` to `end` came near the man standing at `feet` in the open: nothing
/// stands between him and the place it came nearest him
fn came_near_in_the_open(sim: &Sim, start: V3, end: V3, feet: V3, height: f32) -> bool {
    let chest = [feet[0], feet[1] + height * 0.5, feet[2]];
    let way = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    let length = dist3(start, end);
    if length < 1.0 {
        return true;
    }
    let along = (0..3).map(|i| (chest[i] - start[i]) * way[i]).sum::<f32>() / length;
    let at = along.min(length - SHOT_BACK).max(0.0) / length;
    let near = [0, 1, 2].map(|i| start[i] + way[i] * at);
    sim.bot_sight_reach(chest, near) >= dist3(chest, near) - 1.0
}

/// Whether one of the terrorists a member has in view (`seen`, firsthand) stands within
/// `MERGE_HEARD` of `at`, across the floor: then he sees the shooter
pub(super) fn sees_there(sim: &Sim, seen: &[usize], at: V3) -> bool {
    seen.iter().any(|&i| sim.npcs.get(i).is_some_and(|n| !n.health.is_dead() && flat(n.pos, at) <= MERGE_HEARD))
}

/// par+: rainbow_ai
/// Whether the man at `slot`, standing at `at`, would have a bullet's line to `origin`
fn line_from(sim: &Sim, slot: usize, at: V3, origin: V3) -> bool {
    can_hit(sim, slot, sim.eye_at(at, false, None, sim.players[slot].look.0), origin, None)
}

/// Where the closing move of the member standing at `feet` goes, toward `origin`: as far as he
/// would need to come to see a still crouched man there once he crouches again, but no more than
/// `CLOSE_STEP` (the whole step when that is near enough already, since then the line is what
/// hides him), and never nearer it than `CLOSE_KEEP`. On the walk grid the grid's place nearest
/// that point, nearer the shots than he is; with no grid the point itself, if he can walk straight
/// to it. Only a place with a line to `origin` is taken; and with `origin` nearer than
/// `SIDE_WITHIN` and no line from where he stands, the walk grid's nearest such place within
/// `CLOSE_STEP`, to whichever side. None when there is no such move.
fn close_goal(sq: &Squad, sim: &Sim, slot: usize, feet: V3, origin: V3) -> Option<V3> {
    let d = flat(feet, origin);
    // par+: rainbow_ai
    if d < SIDE_WITHIN && !line_from(sim, slot, feet, origin) {
        return sq
            .nav
            .as_deref()?
            .grid
            .points()
            .map(|(_, at, _)| at)
            .filter(|at| (at[1] - feet[1]).abs() < 60.0 && flat(*at, feet) <= CLOSE_STEP)
            .filter(|at| line_from(sim, slot, *at, origin))
            .min_by(|a, b| flat(*a, feet).total_cmp(&flat(*b, feet)));
    }
    let reach = view(sim).range * perceive::viewer_factor(true, false, false) * terrorist::visibility(true, false);
    let want = if d > reach { d - reach } else { CLOSE_STEP };
    let step = want.min(CLOSE_STEP).min(d - CLOSE_KEEP);
    if step < CLOSE_LEAST {
        return None;
    }
    let dir = [(origin[0] - feet[0]) / d, 0.0, (origin[2] - feet[2]) / d];
    let aim = [feet[0] + dir[0] * step, feet[1], feet[2] + dir[2] * step];
    match sq.nav.as_deref() {
        Some(nav) => nav
            .grid
            .points()
            .map(|(_, at, _)| at)
            .filter(|at| (at[1] - feet[1]).abs() < 60.0 && flat(*at, aim) <= CLOSE_NEAR && flat(*at, origin) < d - CLOSE_LEAST)
            .filter(|at| line_from(sim, slot, *at, origin))
            .min_by(|a, b| flat(*a, aim).total_cmp(&flat(*b, aim))),
        None => {
            let y = sim.world.ground_at(aim[0], aim[2], feet[1] + 60.0).filter(|y| (y - feet[1]).abs() < 60.0)?;
            let at = [aim[0], y, aim[2]];
            (direct_clear(sim, feet, at) && line_from(sim, slot, at, origin)).then_some(at)
        }
    }
}

/// Over every member's decision, after the gun's and the reactions': each who keeps where unseen
/// shots come from looks there, crouches and stays where he is, and fires short bursts at it; and
/// once the team has held a place it was shot at from so for `ORIGIN_LOOK`, the one nearest it
/// makes the closing move, unless it follows a player. With a grenade in the leader's hand the
/// places only heard are let go.
pub(super) fn apply(sq: &mut Squad, sim: &Sim, human: usize, decisions: &mut [Decision]) {
    let now = sim.time;
    let tick = (now / TICK).round() as u64;
    let up: Vec<usize> = (0..sq.members.len()).filter(|&k| alive(sim, sq.members[k].slot)).collect();
    let recon = sq.team.mode == RoeMode::Recon;
    let fired_upon = sq.fired_upon(now);
    // A team sent somewhere, or called back, goes: nothing here holds it. With `contact_return_fire`
    // the team's own search is no such order: a searching team under fire from a shooter it does
    // not see answers him first, and its search waits for it (`run_search`)
    let searching = sim.contact_return_fire && sq.team.search.is_some();
    let sent = (matches!(sq.order, Order::Go { reached: false, .. }) && !searching) || matches!(sq.order, Order::Stack { reached: false, .. });
    let on_order = sent || now < sq.hurry_until;
    let holding = sq.order == Order::Hold;
    // par+: rainbow_ai
    let behind_player = sq.order == Order::Follow && player_followed(sq, sim, human).is_some();
    let covering = leader_has_grenade(sq, sim, human);
    let hostages = sim.npcs.iter().any(|n| n.mind.is_none() && n.in_play() && !n.health.is_dead());
    let snipers: Vec<bool> = (0..sq.members.len()).map(|k| sim.fire_select && sq.snipe_shooter(sq.members[k].slot)).collect();
    let busy: Vec<usize> = sq.spots.iter().map(|s| s.slot).chain(sq.scripts.iter().map(|s| s.slot)).collect();
    let grenade: Vec<bool> = (0..sq.members.len()).map(|k| super::react::from_grenade(sq, k)).collect();
    let come: Vec<bool> = (0..sq.members.len()).map(|k| super::moving::comes(sq, sim, k)).collect();
    let mut ended = Vec::new();
    // Who may make the closing move: (where he stands, slot, the member)
    let mut ready: Vec<(f32, usize, usize)> = Vec::new();
    let mut closing = false;
    {
        let Some(st) = sq.elite.as_mut() else { return };
        for &k in &up {
            let m = &sq.members[k];
            let slot = m.slot;
            let feet = sim.players[slot].player.pos;
            let eye = sim.eye(slot);
            let ammo = sim.players[slot].ammo;
            let mind = &mut st.minds[k];
            let held = mind.pinned.held;
            // par+: rainbow_ai
            // Shot at himself he stays low where he is, line or no line
            let under_fire = held || mind.pinned.near.is_some_and(|t| now - t <= ORIGIN_HOLD);
            let s = &mut mind.shooter;
            // The burst's count, read off the magazine every tick
            if ammo < s.rounds {
                s.burst += s.rounds - ammo;
            }
            s.rounds = ammo;
            if s.burst >= BURST_ROUNDS {
                s.burst = 0;
                s.rest_until = now + SUPPRESS_REST;
            }
            let Some(origin) = s.origin else { continue };
            let seen_there = sees_there(sim, &m.seen, origin) || m.target.is_some_and(|t| sim.npcs.get(t.npc).is_some_and(|n| flat(n.pos, origin) <= MERGE_HEARD));
            if now - s.last > ORIGIN_HOLD || seen_there || (covering && !s.at_us) {
                s.end();
                ended.push((slot, mind.held.map_or(Behaviour::Follow, |h| h.what).name()));
                continue;
            }
            // A man held by fire on his plan's leg is not sent: he answers from where he is
            let on_order = on_order && !held;
            // par+: rainbow_ai
            // With no bullet's line to it, standing or crouched, he looks a while and then goes on
            // with what he was doing
            let feet_clear = |crouched: bool| {
                let p = &sim.players[slot];
                let eye = sim.eye_at(feet, crouched, p.peek, p.look.0);
                can_hit(sim, slot, eye, origin, None) && line_blockers(sim, slot, eye, origin) == (false, false)
            };
            let lined = feet_clear(false) || feet_clear(true);
            let since = *s.looking_since.get_or_insert(now);
            let left = !lined && !under_fire && s.close_to.is_none() && now - since >= ORIGIN_LOOK;
            if left != s.left {
                s.left = left;
                s.low_since = None;
                let what = if left { mind.held.map_or(Behaviour::Follow, |h| h.what).name() } else { "shooter" };
                ended.push((slot, what));
            }
            if left {
                // The nearest of the team may still make the closing move for it
                if s.at_us && !behind_player && !s.closed && !holding && m.target.is_none() && !grenade[k] && !on_order && !busy.contains(&slot) && !come[k] {
                    ready.push((flat(feet, origin), slot, k));
                }
                continue;
            }
            let d = &mut decisions[k];
            // par+: rainbow_ai
            // Far behind the one he follows, a shot only heard turns his look and no more
            if come[k] {
                (s.close_to, s.low_since) = (None, None);
                d.look = Some(origin);
                continue;
            }
            if m.target.is_some() || grenade[k] || on_order || busy.contains(&slot) {
                s.close_to = None;
                continue;
            }
            d.look = Some(origin);
            d.goal = None;
            mind.engage.lay_on(origin);
            // The closing move, while he makes it
            if let Some(goal) = s.close_to {
                if holding || behind_player || flat(feet, goal) < CLOSE_REACHED || now - s.close_since > CLOSE_FOR {
                    s.close_to = None;
                    s.low_since = None;
                } else {
                    closing = true;
                    d.goal = Some(goal);
                    d.short = sq.nav.is_none();
                    d.stop = false;
                    d.gait = Gait::Walk;
                    d.crouch = false;
                    continue;
                }
            }
            // Low and still, looking there: but first aside from a friend or a hostage his round
            // could go into
            d.stop = true;
            d.crouch = true;
            super::muzzle::step_off(sim, slot, mind.gunner.facing().0, origin, d);
            let low_since = *s.low_since.get_or_insert(now);
            if s.at_us && !behind_player && !s.closed && !holding && now - low_since >= ORIGIN_LOOK {
                ready.push((flat(feet, origin), slot, k));
            }
            // Short bursts at it, with his bullet reaching it and no friend or hostage near the line
            let dist = dist3(eye, origin);
            let (friend, hostage) = line_blockers(sim, slot, eye, origin);
            if !(can_hit(sim, slot, eye, origin, None) && !friend && !hostage && (!recon || fired_upon)) || ammo == 0 {
                continue;
            }
            let modes = sim.players[slot].arms.weapon().map(|w| w.modes);
            let cur_mode = sim.players[slot].arms.mode();
            if let Some(modes) = modes {
                // The mode is the rule's for suppressing: the place is his own to know (he heard
                // it or was shot at from it), so it counts as firsthand
                d.mode = Some(fire::fire_mode_for(&ModeSituation {
                    threat_dist: dist, seen_before: true, threats_close_in_one_arc: false, suppressing: true, mate_crossing: false, firsthand: true,
                    friend_or_hostage_near_line: false, hostages_possible: hostages, modes,
                }));
                // A Snipe shooter wants single before the suppressing pick
                if snipers[k] && modes.single {
                    d.mode = Some(Mode::Single);
                }
            }
            let ready_mode = d.mode.map_or(true, |w| cur_mode == Some(w));
            let pull = cur_mode == Some(Mode::Auto) || tick % 2 == 0;
            d.fire = ready_mode && now >= s.rest_until && pull && mind.gunner.is_aimed_at(eye, origin);
            if d.fire {
                d.path = "suppression";
            }
        }
    }
    for (slot, what) in ended {
        sq.events.push(AiEvent::Behaviour { t: now, slot, what });
    }
    // The closing move: one member a team, the nearest to the place (ties by slot)
    if closing {
        return;
    }
    ready.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    for (_, slot, k) in ready {
        let feet = sim.players[slot].player.pos;
        let Some(origin) = sq.elite.as_ref().and_then(|st| st.minds[k].shooter.origin) else { continue };
        let goal = close_goal(sq, sim, slot, feet, origin);
        let Some(st) = sq.elite.as_mut() else { return };
        let Some(goal) = goal else {
            // No move for him: the next nearest may have one
            st.minds[k].shooter.closed = true;
            continue;
        };
        for mind in st.minds.iter_mut() {
            if mind.shooter.origin.is_some_and(|o| flat(o, origin) <= MERGE_HEARD) {
                mind.shooter.closed = true;
            }
        }
        let s = &mut st.minds[k].shooter;
        s.close_to = Some(goal);
        s.close_since = now;
        if std::mem::take(&mut s.left) {
            sq.events.push(AiEvent::Behaviour { t: now, slot, what: "shooter" });
        }
        let d = &mut decisions[k];
        d.goal = Some(goal);
        d.short = sq.nav.is_none();
        d.stop = false;
        d.gait = Gait::Walk;
        d.crouch = false;
        d.fire = false;
        break;
    }
}

#[cfg(test)]
mod tests;
