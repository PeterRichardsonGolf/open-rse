//! An elite member's gun, over whatever his legs do: whom he fights and when he fires. The
//! team shares out the terrorists by how dangerous each is (the one aiming at the team first), and
//! each member fires when his shot can hit, in single shots of a drill (two to the chest, one to
//! the head), going to a burst or full auto only where the moment calls for it, never with a friend
//! or a hostage in the line. With the `targets` part off the pick is the nearest terrorist no one
//! else has; with `fire` off the gate is the original bot's (spread at the target tight, bursts
//! with a rest, the gun's mode as it is). Two differences from the original bot either way: he
//! steps aside from a friend in the line at a walk toward a point beside him, and while fighting
//! he crouches only as the one he follows does (a leader the team's speed has crouch stands).

use super::super::{Aside, keep_aside, POINT_ARRIVE, WAIT_WITHIN, flat, BURST_REST, BURST_ROUNDS, FIRE_SPREAD, FRIEND_RADIUS, Held, LEASH, LOSE_AFTER, Sighting, Squad, alive, can_hit, dist3, friend_blocking, line_open};
use super::{Decision, jitter};
use crate::net::bot::{angle_between, horizontal, pitch_of, sub, yaw_of};
use crate::sim::aim::{self, Pace};
use crate::sim::brain::fire::{self, AimAt, DRILL_STALE, FireChoice, FireSituation, ModeSituation, PAIR_ARC, PAIR_RANGE, PatternSituation, SURPRISE_WINDOW};
use crate::sim::brain::perceive::pass_distance;
use crate::sim::brain::pinned;
use crate::sim::movement::{Movement, ground_speed};
use crate::sim::brain::target::{self, AIMING_CONE, FACING_CONE, Seeker, ThreatView};
use crate::sim::characters::Gait;
use crate::sim::{HIT_RADIUS, Input, PLAYER_HP, Sim};
use crate::weapon::Mode;

type V3 = [f32; 3];

/// Ours: how far a member steps aside, a tick at a time, from a friend in his line of fire
const STEP_ASIDE: f32 = 60.0;

/// Ours: how long a sighting stays in a member's memory for the moment before, seconds
const MEMORY: f32 = 10.0;

/// Ours: how long a member may have a clear shot at the one terrorist the team sees and not fire
/// before another member with a clear shot at him fires too, seconds. Longer than any wait the
/// drill itself holds him for (a reaction, 0.3 at the slowest, and the pause before a fresh drill,
/// 0.56 at the longest), so a man in the rhythm of his drill is never taken for hesitating; short
/// enough that a stall is a second long at most, not a fight.
pub const SECOND_MAN_WAIT: f32 = 0.9;

/// Salt for the drill's waits
const SALT_DRILL: u64 = 0x6472_696c_6c;

/// What a member's gun keeps between ticks
#[derive(Default)]
pub(in crate::sim::squad) struct EngageState {
    /// Rounds in his magazine at the last look, rounds fired in the burst under way, when the
    /// rest between bursts ends and when he last fired
    rounds: u32,
    burst: u32,
    rest_until: f32,
    fired_at: f32,
    /// The terrorist the drill is on, shots fired in it (0 to 3), the shots fired in all (which
    /// seeds each wait), when the next may go, and whether the trigger was down last tick
    npc: Option<usize>,
    shots: u8,
    total: u64,
    next_at: f32,
    pressed: bool,
    /// Since when he has had a clear shot at `npc` and not fired (his rules let it go, the gun in
    /// the mode he wants; the drill's own waits and his aim settling do not count against it)
    clear_since: Option<f32>,
    /// Each terrorist he has had in view: first seen in this spell, last seen
    seen: Vec<(usize, f32, f32)>,
    /// The way he steps aside from friends in his line of fire
    aside: Option<Aside>,
    /// The man he last went at a walk for, and when (`slows_on`)
    slow: Option<(usize, f32)>,
    /// Where the gun is laid for the fire under way, and on whom (none: a place)
    line: Option<(V3, Option<usize>)>,
}

impl EngageState {
    /// Whether the line the gun was last laid along no longer reaches its man's place
    pub(super) fn walled(&self, sim: &Sim, slot: usize) -> bool {
        self.line.is_some_and(|(at, npc)| !can_hit(sim, slot, sim.eye(slot), at, npc.map(crate::sim::Actor::Npc)))
    }

    /// Lays the line of the fire under way at a place: a shooter he does not see
    pub(super) fn lay_on(&mut self, at: V3) {
        self.line = Some((at, None));
    }
}

/// Whether he goes at a walk for the man `npc` at `now`: when he `wants` to, and on from the last time he did so for
/// the same man for `SLOW_HOLD`, so that his pace does not flip as a shot comes and goes
fn slows_on(slow: &mut Option<(usize, f32)>, npc: usize, wants: bool, now: f32) -> bool {
    if wants {
        *slow = Some((npc, now));
    }
    slow.is_some_and(|(at, since)| at == npc && now - since < SLOW_HOLD)
}

/// How long a man who has slowed for a shot stays slow, seconds
const SLOW_HOLD: f32 = 0.5;

/// Note that terrorist `npc` is in view at `now`: a new spell if he was out of it for longer than
/// `SURPRISE_WINDOW`
fn note_seen(seen: &mut Vec<(usize, f32, f32)>, npc: usize, now: f32) {
    match seen.iter_mut().find(|e| e.0 == npc) {
        Some(e) if now - e.2 <= SURPRISE_WINDOW => e.2 = now,
        Some(e) => (e.1, e.2) = (now, now),
        None => seen.push((npc, now, now)),
    }
}

/// Whether he has had terrorist `npc` in view for `SURPRISE_WINDOW` already: the moment before
fn seen_before(seen: &[(usize, f32, f32)], npc: usize, now: f32) -> bool {
    seen.iter().find(|e| e.0 == npc).is_some_and(|e| now - e.1 >= SURPRISE_WINDOW)
}

/// Whether a friend (an operative other than `me`) or a hostage (a character with no mind of his
/// own, standing) is near the line of fire from `eye` to `aim`, `FRIEND_RADIUS` or less at its
/// closest approach over the whole line, but for the last stretch before the target (as the
/// original lets a friend stand just behind it)
pub(super) fn line_blockers(sim: &Sim, me: usize, eye: V3, aim: V3) -> (bool, bool) {
    let (friend, hostage) = in_line(sim, me, eye, aim);
    // An elite member fires through friends: none holds him. A round may go through the man at the target to a hostage
    (friend && !sim.players[me].spares_friends, hostage || sim.hostage_past_target(me, eye, aim, TARGET_SHORT, FRIEND_RADIUS))
}

/// How far short of the target the look along a line of fire stops
const TARGET_SHORT: f32 = 30.0;

/// Whether a teammate, and whether a hostage, stands in the line from `eye` to `aim`
pub(super) fn in_line(sim: &Sim, me: usize, eye: V3, aim: V3) -> (bool, bool) {
    let dist = dist3(eye, aim);
    if dist < 1.0 {
        return (false, false);
    }
    let end = {
        let k = ((dist - TARGET_SHORT) / dist).max(0.0);
        [0, 1, 2].map(|i| eye[i] + (aim[i] - eye[i]) * k)
    };
    let params = sim.world.params();
    let friend = sim.players.iter().enumerate().any(|(i, p)| {
        i != me && p.active && p.respawn_at.is_none() && p.hp > 0.0 && pass_distance(eye, end, p.player.pos, params.body_height(p.player.crouched)) < FRIEND_RADIUS
    });
    let hostage = sim.npcs.iter().any(|n| n.mind.is_none() && n.in_play() && !n.health.is_dead() && pass_distance(eye, end, [n.pos[0], n.floor, n.pos[2]], params.body_height(false)) < FRIEND_RADIUS);
    (friend, hostage)
}

/// How wide the shots of member `slot` spread at `dist` now, and how wide they would standing
/// still and settled: the gun's own file through the spread's own rule
fn spreads(sim: &Sim, slot: usize, dist: f32) -> (f32, f32) {
    let p = &sim.players[slot];
    (p.aim.angle * dist, still_spread(sim, slot, p.player.crouched, dist))
}

impl Squad {
    /// Whether the fire rules would let the member at `slot` shoot at `aim` from where he stands, as far as its distance goes: his
    /// bullet reaches it, and it is near enough to fire at once or the shot has the chance he asks once he stands settled. Friends
    /// in the line and the rules of engagement are not asked
    pub(in crate::sim::squad) fn fires_from_here(&self, sim: &Sim, slot: usize, npc: usize, aim: V3) -> bool {
        let minds = self.elite.as_ref().map(|st| st.minds.as_slice()).unwrap_or(&[]);
        let Some(mind) = self.members.iter().zip(minds).find(|(m, _)| m.slot == slot).map(|(_, mind)| mind) else { return false };
        let eye = sim.eye(slot);
        let dist = dist3(aim, eye);
        let (across, still_across) = spreads(sim, slot, dist);
        let shot = FireSituation {
            dist, across, still_across, half_width: HIT_RADIUS, clear: can_hit(sim, slot, eye, aim, Some(crate::sim::Actor::Npc(npc))), friend_in_line: false,
            hostage_in_line: false, firsthand: true, roe_holds: false, self_defence: false, moving: true,
        };
        fire::fire(&shot, mind.skill.nerve) != FireChoice::Hold
    }
}

/// How wide at `dist` the spread of the operative at `slot` settles standing still, `crouched` or not
pub(super) fn still_spread(sim: &Sim, slot: usize, crouched: bool, dist: f32) -> f32 {
    let p = &sim.players[slot];
    aim::settled(&p.arms.gun(), sim.handling(), aim::PLAYER_SKILL, Pace::Stopped, crouched, p.hp < PLAYER_HP) * dist
}

/// Whether the gun at `facing` (yaw and pitch, degrees) points within the width of a body of
/// `aim`, `dist` from `eye`
fn on_target(eye: V3, aim: V3, facing: (f32, f32), dist: f32) -> bool {
    let d = sub(aim, eye);
    let off = angle_between(facing.0, yaw_of(d)).abs().max((facing.1 - pitch_of(d)).abs());
    off.to_radians().tan() * dist <= HIT_RADIUS
}

/// The point `dist` from `eye` along a gun facing `facing` (yaw and pitch, degrees)
fn along_gun(eye: V3, facing: (f32, f32), dist: f32) -> V3 {
    let (level, pitch) = (horizontal(facing.0), facing.1.to_radians());
    [eye[0] + level[0] * pitch.cos() * dist, eye[1] + pitch.sin() * dist, eye[2] + level[2] * pitch.cos() * dist]
}

/// Where a member standing at `feet`, his eye at `eye`, his gun facing `yaw`, steps aside to from
/// a friend in his line of fire to `aim`, the friend on the `side` of it that `friend_blocking`
/// gives: square to his gun, away from the friend, unless no bullet from there (or from halfway
/// there) reaches `aim` while one from the other way does: then the other way, rather than behind
/// a wall that hides the target from him. With neither way keeping the shot, away from the friend.
/// Without `keep_shot` (the `fire` part off), always away from the friend, as before.
fn step_aside(sim: &Sim, slot: usize, feet: V3, eye: V3, yaw: f32, aim: V3, side: f32, keep_shot: bool) -> V3 {
    let away = if side > 0.0 { -90.0 } else { 90.0 };
    let keeps = |turn: f32| {
        let way = horizontal(yaw + turn);
        [0.5, 1.0].into_iter().all(|k| {
            let from = [eye[0] + way[0] * STEP_ASIDE * k, eye[1], eye[2] + way[2] * STEP_ASIDE * k];
            let stands = [feet[0] + way[0] * STEP_ASIDE * k, feet[1], feet[2] + way[2] * STEP_ASIDE * k];
            (sim.round_rooms_on() || line_open(sim, from, aim)) && sim.round_would_reach(slot, stands, from, aim)
        })
    };
    let turn = if keep_shot && !keeps(away) && keeps(-away) { -away } else { away };
    let way = horizontal(yaw + turn);
    [feet[0] + way[0] * STEP_ASIDE, feet[1], feet[2] + way[2] * STEP_ASIDE]
}

/// The spread across at `dist` that going at `speed` (a share of a whole run) leaves him, under the spread by speed
fn across_at(sim: &Sim, slot: usize, dist: f32, speed: f32) -> f32 {
    let p = &sim.players[slot];
    let base = p.spread_base.unwrap_or_else(|| aim::Aim::skill_part(aim::PLAYER_SKILL));
    let motion = sim.spread_motion(slot, &Input::default(), speed, Pace::Stopped, p.player.crouched);
    // (a stun is not what he judges a shot by)
    aim::floor_of(&p.arms.gun(), sim.handling(), base, &aim::Motion { stunned: false, ..motion }) * dist
}

/// Whether an engaged man under `push` has nowhere to go: he is stopped by his legs, has no goal,
/// or is at it (`goal_dist`, within `arrive`); never while a funnel guard's spot is still to be
/// reached, which he walks to, firing
fn nowhere_to_go(guarding: bool, stopped: bool, goal_dist: Option<f32>, arrive: f32) -> bool {
    !guarding && (stopped || goal_dist.is_none_or(|g| g <= arrive))
}

/// Whether a body at `feet` can walk to `to`: it fits at each point on the way and the floor under
/// it is continuous (a rise no more than a step, a drop no more than a stair), so that a step
/// aside never meets a wall or leaves a ledge
fn walkable(sim: &Sim, feet: V3, to: V3) -> bool {
    let params = sim.world.params();
    let mut y = feet[1];
    [0.5, 1.0].into_iter().all(|k| {
        let (x, z) = (feet[0] + (to[0] - feet[0]) * k, feet[2] + (to[2] - feet[2]) * k);
        match sim.world.ground_at(x, z, y + params.step_up) {
            Some(floor) if floor >= y - params.step_down => {
                y = floor;
                sim.world.wall_clearance(&crate::collision::Player::new([x, floor, z])) >= 0.0
            }
            _ => false,
        }
    })
}

/// Whether a body walking from `feet` to `to` crosses a line of fire (`lanes`: who fires, from
/// where, to where) of anyone but `me`
fn crosses_a_lane(sim: &Sim, me: usize, feet: V3, to: V3, lanes: &[(usize, V3, V3)]) -> bool {
    let height = sim.world.params().body_height(false);
    lanes.iter().filter(|l| l.0 != me).any(|&(_, from, end)| {
        [0.5, 1.0].into_iter().any(|k| {
            let at = [feet[0] + (to[0] - feet[0]) * k, feet[1] + (to[1] - feet[1]) * k, feet[2] + (to[2] - feet[2]) * k];
            pass_distance(from, end, at, height) < FRIEND_RADIUS
        })
    })
}

/// Where a man with nowhere to go steps across the threat's line: the side he chose, else the
/// other, whichever his body can walk to without crossing a teammate's or the player's line of
/// fire; and the side that gave it. None when neither can.
fn strafe_goal(sim: &Sim, me: usize, feet: V3, eye: V3, yaw: f32, aim: V3, side: f32, keep_shot: bool, lanes: &[(usize, V3, V3)]) -> Option<(V3, f32)> {
    let first = step_aside(sim, me, feet, eye, yaw, aim, side, keep_shot);
    let other = step_aside(sim, me, feet, eye, yaw, aim, -side, false);
    [(first, side), (other, -side)].into_iter().find(|&(to, _)| walkable(sim, feet, to) && !crosses_a_lane(sim, me, feet, to, lanes))
}

/// The terrorists the team sees, each as the team's most dangerous-first rule has them: from
/// what each member sees (`seen`, in the squad's order), where each is aiming and facing against
/// `ops`, the places the operatives stand
fn threat_views(sim: &Sim, ops: &[V3], seen: &[&[Sighting]]) -> Vec<ThreatView> {
    let mut npcs: Vec<usize> = seen.iter().flat_map(|s| s.iter().map(|s| s.npc)).collect();
    npcs.sort_unstable();
    npcs.dedup();
    npcs.into_iter()
        .filter_map(|i| {
            let first = seen.iter().flat_map(|s| s.iter()).find(|s| s.npc == i)?;
            let dist = seen.iter().flat_map(|s| s.iter()).filter(|s| s.npc == i).map(|s| s.dist).fold(f32::MAX, f32::min);
            let n = sim.npcs.get(i)?;
            let faces = |cone: f32| ops.iter().any(|&op| target::faces(n.yaw, n.pos, op, cone));
            Some(ThreatView { contact: i as u32, npc: Some(i), aim: first.aim, dist, firsthand: true, aiming_at_us: n.aiming && faces(AIMING_CONE), facing_us: faces(FACING_CONE) })
        })
        .collect()
}

/// Whether a terrorist among `seen` has his weapon up on the member at `feet`
fn aimed_at(sim: &Sim, seen: &[Sighting], feet: V3) -> bool {
    seen.iter().any(|s| sim.npcs.get(s.npc).is_some_and(|n| n.aiming && target::faces(n.yaw, n.pos, feet, AIMING_CONE)))
}

/// Whether two of `seen` within `PAIR_RANGE` of `eye` lie within `PAIR_ARC` of each other
fn pair_in_one_arc(eye: V3, seen: &[Sighting]) -> bool {
    let bearings: Vec<f32> = seen.iter().filter(|s| s.dist <= PAIR_RANGE).map(|s| yaw_of(sub(s.aim, eye))).collect();
    bearings.iter().enumerate().any(|(i, a)| bearings[i + 1..].iter().any(|b| angle_between(*a, *b).abs() <= PAIR_ARC))
}

/// The rhythm of the original's bursts: rounds in the burst under way, and the rest between. Reads
/// the rounds he fired since last tick off the magazine, and returns them. A single-shot gun
/// is let be.
fn rhythm(e: &mut EngageState, now: f32, ammo: u32, mode: Option<Mode>, fire: &mut bool) -> u32 {
    let fired = e.rounds.saturating_sub(ammo);
    if ammo < e.rounds {
        e.burst += fired;
        e.fired_at = now;
    } else if now - e.fired_at > 0.4 {
        e.burst = 0;
    }
    e.rounds = ammo;
    if e.burst >= BURST_ROUNDS && mode != Some(Mode::Single) {
        e.burst = 0;
        e.rest_until = now + BURST_REST;
    }
    if now < e.rest_until && mode != Some(Mode::Single) {
        *fire = false;
    }
    fired
}

/// Whom each member fights and whether he fires, from what each sees (`seen`, in the squad's
/// order). The members' picks come from the team's rule (`target::assign`), or with the `targets`
/// part off his own while he sees it and no one before him has it, else the nearest not yet taken.
/// Fighting within his leash of where his legs would take him, he stays to fight.
pub(super) fn engage(sq: &mut Squad, sim: &Sim, seen: &[Vec<Sighting>], far: &[Vec<usize>], decisions: &mut [Decision]) {
    let now = sim.time;
    let tick = (now / crate::sim::TICK).round() as u64;
    let recon = sq.team.mode == crate::plan::RoeMode::Recon;
    let up: Vec<usize> = (0..sq.members.len()).filter(|&k| alive(sim, sq.members[k].slot)).collect();
    // A team on recon fires only when fired upon: when one of it was hit just now
    let fired_upon = sq.fired_upon(now);
    let (targets_on, fire_on, seed, push_on) = (sq.switches.targets, sq.switches.fire, sq.seed, sq.switches.push);
    let none: Vec<Sighting> = Vec::new();
    let sees = |k: usize| -> &[Sighting] { seen.get(k).unwrap_or(&none) };
    // The team's pick: each member's target by the most dangerous first
    let assigned: Option<Vec<Option<u32>>> = (targets_on && !up.is_empty()).then(|| {
        let human = sq.elite.as_ref().map_or(usize::MAX, |s| s.human);
        let mut ops: Vec<V3> = up.iter().map(|&k| sim.players[sq.members[k].slot].player.pos).collect();
        if alive(sim, human) {
            ops.push(sim.players[human].player.pos);
        }
        let views = threat_views(sim, &ops, &up.iter().map(|&k| sees(k)).collect::<Vec<_>>());
        let seekers: Vec<Seeker> = up
            .iter()
            .map(|&k| Seeker { slot: sq.members[k].slot, sees: sees(k).iter().map(|s| (s.npc as u32, s.dist)).collect(), current: sq.members[k].target.map(|t| t.npc as u32) })
            .collect();
        target::assign(&seekers, &views)
    });
    // A living hostage in the mission: no full auto
    let hostages = sim.npcs.iter().any(|n| n.mind.is_none() && n.in_play() && !n.health.is_dead());
    // Under the fire rule a Snipe shooter wants single before any tactical pick
    let snipers: Vec<bool> = (0..sq.members.len()).map(|k| sim.fire_select && sq.snipe_shooter(sq.members[k].slot)).collect();
    let Some(st) = sq.elite.as_mut() else { return };
    let marks = &st.marks;
    // The one terrorist the team sees, if it sees only one: a second man fires at no other
    let lone = {
        let mut all: Vec<usize> = seen.iter().flat_map(|s| s.iter().map(|s| s.npc)).collect();
        all.sort_unstable();
        all.dedup();
        (all.len() == 1).then(|| all[0])
    };
    // Who had a clear shot at his terrorist last tick and has not fired, since when
    let waiting: Vec<(usize, usize, f32)> = up.iter().filter_map(|&k| Some((k, st.minds[k].engage.npc?, st.minds[k].engage.clear_since?))).collect();
    // Every line of fire up: each member's to the terrorist he holds, and the player's along his look
    let lanes: Vec<(usize, V3, V3)> = {
        let mut lanes: Vec<(usize, V3, V3)> = up.iter().filter_map(|&k| sq.members[k].target.map(|t| (sq.members[k].slot, sim.eye(sq.members[k].slot), t.aim))).collect();
        let human = st.human;
        if sim.players.get(human).is_some_and(|p| p.active && p.hp > 0.0) && !up.iter().any(|&k| sq.members[k].slot == human) {
            let eye = sim.eye(human);
            let way = horizontal(crate::sim::dequantize(sim.players[human].look.0));
            lanes.push((human, eye, [eye[0] + way[0] * super::super::SIGHT, eye[1], eye[2] + way[2] * super::super::SIGHT]));
        }
        lanes
    };
    let mut taken: Vec<usize> = Vec::new();
    for (at, &k) in up.iter().enumerate() {
        let m = &mut sq.members[k];
        let mind = &mut st.minds[k];
        let seen = sees(k);
        let had_target = m.target.is_some();
        let pick = match &assigned {
            Some(out) => out[at].and_then(|c| seen.iter().find(|s| s.npc == c as usize)),
            None => {
                let keep = m.target.and_then(|t| seen.iter().find(|s| s.npc == t.npc && !taken.contains(&s.npc)));
                keep.or_else(|| seen.iter().filter(|s| !taken.contains(&s.npc)).min_by(|a, b| a.dist.total_cmp(&b.dist)))
                    .or_else(|| m.target.and_then(|t| seen.iter().find(|s| s.npc == t.npc)))
                    .or_else(|| seen.iter().min_by(|a, b| a.dist.total_cmp(&b.dist)))
            }
        };
        match pick {
            Some(s) => {
                taken.push(s.npc);
                m.target = Some(Held { npc: s.npc, aim: s.aim, seen_at: now });
                m.part = marks.of(sim, s.npc).part_of(&sim.npcs[s.npc], s.aim);
            }
            None if m.target.is_some_and(|t| now - t.seen_at > LOSE_AFTER) => {
                m.target = None;
                mind.gunner.stand_down();
            }
            None => {}
        }
        let slot = m.slot;
        let eye = sim.eye(slot);
        let gun_modes = sim.players[slot].arms.weapon().map(|w| w.modes);
        let cur_mode = sim.players[slot].arms.mode();
        for s in seen {
            note_seen(&mut mind.engage.seen, s.npc, now);
        }
        mind.engage.seen.retain(|e| now - e.2 <= MEMORY);
        // The mode he wants: single unless the moment calls for a burst or auto
        let held = m.target;
        // The line is the fire's under way: gone with its burst or its man
        if held.is_none() || sim.players[slot].arms.burst == 0 {
            mind.engage.line = None;
        }
        let chest_line = match held {
            Some(h) if fire_on => line_blockers(sim, slot, eye, h.aim),
            _ => (false, false),
        };
        if fire_on {
            if let Some(modes) = gun_modes {
                let s = held.map(|h| ModeSituation {
                    threat_dist: dist3(h.aim, eye),
                    seen_before: seen_before(&mind.engage.seen, h.npc, now),
                    threats_close_in_one_arc: pair_in_one_arc(eye, seen),
                    suppressing: false,
                    mate_crossing: false,
                    firsthand: true,
                    friend_or_hostage_near_line: chest_line.0 || chest_line.1,
                    hostages_possible: hostages,
                    modes,
                });
                decisions[k].mode = match s {
                    _ if snipers[k] && modes.single => Some(Mode::Single),
                    Some(s) => Some(fire::fire_mode_for(&s)),
                    // With no one to shoot at the brain's own mode stands (the rule has no single for an idle man)
                    None if sim.fire_select => None,
                    None => Some(fire::fire_mode_for(&ModeSituation {
                        threat_dist: f32::MAX, seen_before: true, threats_close_in_one_arc: false, suppressing: false, mate_crossing: false, firsthand: true,
                        friend_or_hostage_near_line: false, hostages_possible: hostages, modes,
                    })),
                };
            }
        }
        let Some(h) = held else {
            mind.engage.slow = None;
            continue;
        };
        // Rounds he fired with no one to fight (at a shooter he did not see) are none of this
        // fight's: its bursts and its drill count from here
        if !had_target {
            mind.engage.rounds = sim.players[slot].ammo;
        }
        let d = &mut decisions[k];
        d.target = Some((h.npc, h.aim));
        // Fighting near where his legs would take him (or sent to a point), he stays
        // (with `push`, an elite man never stops to fight: he fires on the move, below)
        // Held on his plan by fire from afar (`pinned`), he does not push on
        // One beyond today's reach (`far`) moves him nowhere
        let afar = far.get(k).is_some_and(|f| f.contains(&h.npc));
        let push = push_on && !mind.moving.post && !mind.pinned.held && !afar;
        d.path = if push { "push" } else { "fight" };
        d.head_only = sim.npcs.get(h.npc).is_some_and(|n| {
            let chest = marks.of(sim, h.npc).chest_at(n);
            !can_hit(sim, slot, eye, chest, Some(crate::sim::Actor::Npc(h.npc)))
        });
        // Whether his orders take him somewhere this tick, which `push` has him walk to
        let mut on_his_way = false;
        if !push && (mind.moving.point || mind.moving.dist <= LEASH) {
            d.stop = true;
        }
        // Crouched only as the one he follows is: a leader whom the team's speed has crouch
        // stands to fight, where the original bot keeps him crouched
        d.crouch = d.crouch && mind.moving.pace_crouched;
        let ammo = sim.players[slot].ammo;
        let feet = sim.players[slot].player.pos;
        if push {
            // The legs' stop goes too: with somewhere to go he goes there, firing; with nowhere
            // (he is at his place) he steps across the threat's line, a step at a time
            let arrive = if mind.moving.point { POINT_ARRIVE } else { WAIT_WITHIN };
            let guarding = mind.moving.guard.is_some_and(|g| flat(feet, g) > super::moving::GUARD_ARRIVE);
            let nowhere = nowhere_to_go(guarding, d.stop, d.goal.map(|g| flat(feet, g)), arrive);
            d.stop = false;
            let m = &mut mind.moving;
            on_his_way = !nowhere;
            if !nowhere {
                m.strafing = false;
            } else {
                if !m.strafing {
                    (m.strafing, m.strafe) = (true, if m.strafe > 0.0 { -1.0 } else { 1.0 });
                }
                match strafe_goal(sim, slot, feet, eye, mind.gunner.facing().0, h.aim, m.strafe, fire_on, &lanes) {
                    Some((to, side)) => {
                        (d.goal, d.short, d.gait, m.strafe) = (Some(to), true, Gait::Walk, side);
                    }
                    // No way across that his body can walk and no teammate's line crosses: he stands
                    None => (d.stop, m.strafing) = (true, false),
                }
            }
        }
        let moving = !d.stop && d.goal.is_some();
        // A gun set to single shots or bursts fires with each pull: the trigger is let go every
        // other tick, as a hand does
        let pulls = cur_mode.is_some_and(|m| m != Mode::Auto);
        // Aside from a friend in his line to `aim`, to a place that keeps the shot (`step_aside`)
        let side_step = |d: &mut Decision, mind: &super::MemberMind, aim: V3, side: f32| {
            d.goal = Some(step_aside(sim, slot, feet, eye, mind.gunner.facing().0, aim, side, fire_on));
            d.short = true;
            d.stop = false;
            d.aside = true;
            // At a walk, so that it stops as soon as the line is clear
            d.gait = Gait::Walk;
        };
        if !fire_on {
            let mut fire = mind.gunner.shoot_at(sim, slot, h.npc, h.aim).fire;
            // With a friend in the line he holds his fire, and steps aside for a clear shot
            // With somewhere to go he goes on there instead: a step aside is never what holds him from it
            if let Some(side) = keep_aside(&mut mind.engage.aside, friend_blocking(sim, slot, eye, h.aim), feet, now) {
                fire = false;
                if !on_his_way {
                    side_step(d, mind, h.aim, side);
                }
            }
            // He fires only at what his bullet reaches, and only with the spread at the target tight
            let dist = dist3(h.aim, eye);
            fire = fire && can_hit(sim, slot, eye, h.aim, Some(crate::sim::Actor::Npc(h.npc))) && sim.players[slot].aim.angle * dist <= FIRE_SPREAD;
            fire = fire && (!pulls || tick % 2 == 0);
            // Bursts of two or three rounds, with a rest between, not a spray
            rhythm(&mut mind.engage, now, ammo, cur_mode, &mut fire);
            d.fire = fire && (!recon || fired_upon);
            mind.engage.line = Some((h.aim, Some(h.npc)));
            continue;
        }

        // A target the level no longer has (cleared away this tick) is not fired at
        if sim.npcs.get(h.npc).is_none() {
            continue;
        }
        // The drill: a new target begins it afresh, and so does a long pause
        let e = &mut mind.engage;
        if e.npc != Some(h.npc) {
            (e.npc, e.shots, e.next_at, e.pressed) = (Some(h.npc), 0, now + mind.skill.reaction, false);
        } else if e.shots > 0 && now - e.fired_at > DRILL_STALE {
            (e.shots, e.next_at) = (0, now);
        }
        let single = cur_mode == Some(Mode::Single);
        // A second man: the one lone terrorist is his target too, and another man with a clear shot
        // at him has held it for `SECOND_MAN_WAIT` and not fired: he fires now, without the drill's
        // wait of his own
        let covering = lone == Some(h.npc) && waiting.iter().any(|&(j, npc, since)| j != k && npc == h.npc && now - since >= SECOND_MAN_WAIT);
        let drill_at = |e: &EngageState, aim: V3, clear: bool| {
            let rng = jitter(seed, slot, e.total, SALT_DRILL);
            fire::fire_pattern(&PatternSituation { shots_so_far: e.shots, target_up: !sim.npcs[h.npc].health.is_dead(), dist: dist3(aim, eye), clear }, rng)
        };
        // Where this shot goes: the chest, or the head when the drill's turn has come (and he has
        // a head to aim at: one curled up has none)
        let n = &sim.npcs[h.npc];
        let head = marks.of(sim, h.npc).head_at(n);
        let head_at = head.unwrap_or(h.aim);
        let head_clear = head.is_some_and(|p| can_hit(sim, slot, eye, p, Some(crate::sim::Actor::Npc(h.npc))));
        let aim_at = if single && head.is_some() && drill_at(e, head_at, head_clear).aim == AimAt::Head { head_at } else { h.aim };
        if aim_at != h.aim {
            sq.members[k].part = "head";
        }
        mind.engage.line = Some((aim_at, Some(h.npc)));
        let mut g = mind.gunner.shoot_at(sim, slot, h.npc, aim_at).fire;
        // With a friend in the line (an operative) he holds his fire, and steps aside for a clear shot
        let stepping = friend_blocking(sim, slot, eye, aim_at);
        let dist = dist3(aim_at, eye);
        let clear = can_hit(sim, slot, eye, aim_at, Some(crate::sim::Actor::Npc(h.npc)));
        let (friend, hostage) = if aim_at == h.aim { chest_line } else { line_blockers(sim, slot, eye, aim_at) };
        // A man he cannot shoot from where he stands does not hold him from his orders: with somewhere to go he walks there,
        // gun on the target, and takes no step of its own. Only one who fires all the while (no friend holds him) steps.
        let walks_on = afar || on_his_way && !(sim.players[slot].spares_friends && clear && !hostage);
        let aside = keep_aside(&mut mind.engage.aside, stepping, feet, now);
        if let (Some(side), false) = (aside, walks_on) {
            side_step(d, mind, aim_at, side);
        } else if !walks_on {
            // Away from a friend or a hostage pressed against him, whom a round could go into
            // whichever way the gun faces, and aside from a friend his round could go into on the
            // way to the aim: he steps first
            super::muzzle::step_off(sim, slot, mind.gunner.facing().0, aim_at, d);
        }
        let (across, still_across) = spreads(sim, slot, dist);
        let situation = FireSituation {
            dist,
            across,
            still_across,
            half_width: HIT_RADIUS,
            clear,
            friend_in_line: friend || (stepping.is_some() && !sim.players[slot].passes_friends),
            hostage_in_line: hostage,
            firsthand: true,
            roe_holds: recon,
            self_defence: fired_upon || aimed_at(sim, seen, feet),
            moving,
        };
        let mut choice = fire::fire(&situation, mind.skill.nerve);
        // Under the spread by speed a man on the move fires wide, and holds his fire until the spread at the target will do.
        // He goes on with his way at a walk for a shot the run cannot make and a walk can; past one a walk cannot make
        // either he runs on. With no way to go he stands for one a walk cannot make. A run through a doorway, or across under fire from a man he does not see, nothing slows
        let by_speed = sim.spread_by_speed();
        if by_speed {
            let walk_share = if sim.bloom_on_sprint { sim.own_paces(slot).walk } else { ground_speed(Movement::Walk) / ground_speed(Movement::Run) };
            let short_of = |share: f32| fire::slows_for_shot(&situation, across_at(sim, slot, dist, share), mind.skill.nerve);
            let must_run = d.must_run || pinned::under_fire(mind.pinned.unseen_at, now, super::shooter::ORIGIN_HOLD);
            if !on_his_way {
                if !d.aside && short_of(walk_share) {
                    d.stop = true;
                    mind.moving.strafing = false;
                }
            } else if !must_run && d.gait == Gait::Run && slows_on(&mut mind.engage.slow, h.npc, short_of(sim.sprint_share(slot)) && !short_of(walk_share), now) {
                d.gait = Gait::Walk;
            }
        }
        // An elite member who steps aside from a friend fires on the move, not after: he does not
        // stop first, so the step plays while the round goes
        if choice == FireChoice::StopAndFire && stepping.is_some() && sim.players[slot].passes_friends && !by_speed {
            choice = FireChoice::Fire;
        }
        if choice == FireChoice::StopAndFire {
            // He does not stop first under `push`: he fires as he goes
            // (under the spread by speed he goes on too, and fires once his spread will do)
            if push && !by_speed {
                choice = FireChoice::Fire;
            } else if !push {
                d.stop = true;
            }
        }
        // The gun is in the mode he wants (or has no other): else he waits for the press to take
        let ready = decisions[k].mode.map_or(true, |w| cur_mode == Some(w));
        // The round leaves along the gun, which is only near the aim when he may fire: at a corner that can be into the
        // wall. Near enough to fire, he lays it on the clear line; further off, he waits for it to come round
        let along = along_gun(eye, mind.gunner.facing(), dist);
        let mut gun_clear = can_hit(sim, slot, eye, along, Some(crate::sim::Actor::Npc(h.npc)));
        if !gun_clear && ready && choice == FireChoice::Fire && clear && on_target(eye, aim_at, mind.gunner.facing(), dist) {
            let d = sub(aim_at, eye);
            mind.gunner.face_now(yaw_of(d), pitch_of(d));
            gun_clear = true;
        }
        let e = &mut mind.engage;
        let mut fire = ready && choice == FireChoice::Fire && gun_clear;
        // He has a clear shot while his rules let a round go; it counts from when it began until he fires
        let clear = ready && matches!(choice, FireChoice::Fire | FireChoice::StopAndFire) && stepping.is_none();
        e.clear_since = if clear { e.clear_since.or(Some(now)) } else { None };
        if single {
            // One shot at a time, as the drill's waits say, with the trigger let go between
            let fired = rhythm(e, now, ammo, cur_mode, &mut g);
            if fired > 0 {
                e.clear_since = None;
                for _ in 0..fired {
                    e.shots = if e.shots >= 3 { 1 } else { e.shots + 1 };
                    e.total += 1;
                }
                let next = drill_at(e, head_at, head_clear);
                e.next_at = now + next.wait;
            }
            fire = fire && (now >= e.next_at || covering) && on_target(eye, aim_at, mind.gunner.facing(), dist) && !e.pressed;
            e.pressed = fire;
        } else {
            // A burst or full auto, in the original's rhythm
            fire = fire && g && (!pulls || tick % 2 == 0);
            if rhythm(e, now, ammo, cur_mode, &mut fire) > 0 {
                e.clear_since = None;
            }
        }
        decisions[k].fire = fire;
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::tests::{HUMAN, room, stand, terrorist_at};
    use super::super::{RainbowAi, Switches};
    use crate::sim::squad::Member;
    use super::*;
    use crate::sim::{Event, Input, TICK};
    use std::rc::Rc;

    /// A gun with every fire mode, as the MP5's file has it
    fn gun() -> Rc<crate::weapon::Weapon> {
        gun_spreading("1.90\n2.41\n6.04\n8.62\n14.83")
    }

    /// `gun` with these five spread figures
    fn gun_spreading(spread: &str) -> Rc<crate::weapon::Weapon> {
        let text = format!("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n{spread}\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n");
        Rc::new(crate::weapon::parse(&text).unwrap())
    }

    /// The box room with `n` elite members, each carrying `gun()`, and the player too
    fn armed_room(n: usize) -> (Sim, Squad) {
        let (mut sim, mut squad) = room(n);
        sim.arm(HUMAN, &[(gun(), 3)]);
        for m in squad.members() {
            sim.arm(m.slot, &[(gun(), 3)]);
        }
        squad.set_ai(RainbowAi::Elite, 3);
        (sim, squad)
    }

    /// par+: rainbow_ai
    /// A man at a corner: the line to his chest clears the wall by 11 units. The gun may be let off while it is still near
    /// the aim, and a round that leaves then goes into the wall beside him: none is let go unless the gun's own line clears it
    #[test]
    fn no_round_is_let_off_into_the_wall_beside_a_man_at_a_corner() {
        let (mut walls, mut rounds) = (0, 0);
        for seed in 0..30 {
            for side in [1.0, -1.0] {
                let (mut sim, mut squad) = armed_room(1);
                squad.set_ai(RainbowAi::Elite, seed);
                // A gun that hardly scatters, so that where a round ends is where the gun pointed
                sim.arm(squad.members()[0].slot, &[(gun_spreading("0.01\n0.01\n0.01\n0.01\n0.01"), 3)]);
                squad.command(&mut sim, HUMAN, crate::sim::squad::Command::Hold);
                let slot = squad.members()[0].slot;
                let eye = sim.eye(slot);
                let at = [-200.0, 0.0, 480.0];
                let mut npc = terrorist_at(at);
                npc.mind.as_mut().unwrap().fire = Some(crate::weapon::Mode::Safety);
                sim.npcs = vec![npc];
                // The wall stands a little before him: the line from the gun to his middle passes its end by 11 units
                let wall = at[2] - 40.0;
                let edge = eye[0] + (at[0] - eye[0]) * (wall - eye[2]) / (at[2] - eye[2]) + side * 11.0;
                sim.world.add_wall_span(wall, edge.min(edge + side * 400.0), edge.max(edge + side * 400.0), 400.0);
                for _ in 0..240 {
                    let input = stand(&sim);
                    for e in squad.tick(&mut sim, HUMAN, input) {
                        match e {
                            Event::Shot { player, .. } if player == slot => rounds += 1,
                            Event::BulletHit { point, .. } if (point[2] - wall).abs() < 1.0 => walls += 1,
                            _ => {}
                        }
                    }
                }
            }
        }
        println!("corner: {walls} of {rounds} rounds into the wall");
        assert!(rounds >= 60, "he still fires: {rounds} rounds over the 60 scenes");
        assert!(walls == 0, "{walls} of {rounds} rounds into the wall");
    }

    #[test]
    fn the_rounds_an_elite_member_fires_are_logged_with_what_fired_them() {
        let (mut sim, mut squad) = armed_room(1);
        sim.npcs.push(terrorist_at([-200.0, 0.0, 480.0]));
        for _ in 0..120 {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
        }
        let paths: Vec<&str> = squad.events.iter().filter_map(|e| match e { crate::telemetry::AiEvent::Rounds { path, rounds, .. } if *rounds > 0 => Some(*path), _ => None }).collect();
        assert!(!paths.is_empty() && paths.iter().all(|p| matches!(*p, "fight" | "push")), "{paths:?}");
    }

    fn mode_of(sim: &Sim, slot: usize) -> Mode {
        sim.players[slot].arms.mode().expect("armed")
    }

    /// Each tick's (pressed firemode, mode after it) for `slot`, over `ticks` ticks with the player standing
    fn mode_trace(sim: &mut Sim, squad: &mut Squad, slot: usize, ticks: usize) -> Vec<(bool, Mode)> {
        (0..ticks)
            .map(|_| {
                let input = stand(sim);
                squad.tick(sim, HUMAN, input);
                (squad.inputs[slot].firemode, mode_of(sim, slot))
            })
            .collect()
    }

    /// A terrorist at `at` facing the point `to` (a terrorist's yaw), weapon up if `aiming`
    fn facing(at: V3, to: V3, aiming: bool) -> crate::sim::characters::Npc {
        let mut n = terrorist_at(at);
        n.yaw = (to[0] - at[0]).atan2(to[2] - at[2]).to_degrees();
        n.aiming = aiming;
        n
    }

    /// The modes a trace went through, in order, and the ticks each step came on
    fn steps(trace: &[(bool, Mode)]) -> (Vec<Mode>, Vec<usize>) {
        let mut seen = vec![trace[0].1];
        let mut at = Vec::new();
        for (k, w) in trace.windows(2).enumerate() {
            if w[0].1 != w[1].1 {
                seen.push(w[1].1);
                at.push(k + 1);
            }
        }
        (seen, at)
    }

    #[test]
    fn an_elite_member_presses_firemode_to_single_through_the_safety_one_press_every_second_tick() {
        let (mut sim, mut squad) = armed_room(1);
        let slot = squad.members()[0].slot;
        // With a terrorist to shoot at the calm pick is single; the gun starts in its fastest mode, auto: the key's cycle goes on
        // through the safety to single
        sim.npcs.push(terrorist_at([-200.0, 0.0, 480.0]));
        assert_eq!(mode_of(&sim, slot), Mode::Auto);
        let trace = mode_trace(&mut sim, &mut squad, slot, 10);
        let (seen, at) = steps(&trace);
        assert_eq!(seen, [Mode::Auto, Mode::Safety, Mode::Single], "{trace:?}");
        assert!(at[1] - at[0] >= 2, "a press every second tick at most: {trace:?}");
        // From burst, three steps, never on two ticks in a row
        sim.players[slot].arms.held[0].mode = Mode::Burst;
        let mut trace = vec![(false, Mode::Burst)];
        trace.extend(mode_trace(&mut sim, &mut squad, slot, 10));
        let (seen, at) = steps(&trace);
        assert_eq!(seen, [Mode::Burst, Mode::Auto, Mode::Safety, Mode::Single], "{trace:?}");
        assert!(at.windows(2).all(|w| w[1] - w[0] >= 2), "{trace:?}");
    }

    #[test]
    fn an_idle_elite_member_keeps_his_gun_in_the_mode_the_brain_wants() {
        let (mut sim, mut squad) = armed_room(1);
        let slot = squad.members()[0].slot;
        let trace = mode_trace(&mut sim, &mut squad, slot, 20);
        assert!(trace.iter().all(|t| t.1 == Mode::Auto), "{trace:?}");
    }

    #[test]
    fn after_a_takeover_the_freed_slot_is_stepped_to_the_wanted_mode() {
        let (mut sim, mut squad) = armed_room(2);
        sim.npcs.push(terrorist_at([-200.0, 0.0, 480.0]));
        // The player has their gun in burst; they switch to the next member and their old body is a member
        sim.players[HUMAN].arms.held[0].mode = Mode::Burst;
        let to = squad.switch(&mut sim, HUMAN).expect("a member to switch to");
        assert!(squad.members().iter().any(|m| m.slot == HUMAN) && !squad.members().iter().any(|m| m.slot == to));
        assert_eq!(mode_of(&sim, HUMAN), Mode::Burst, "the freed slot keeps the player's mode");
        let mut trace = vec![(false, Mode::Burst)];
        for _ in 0..10 {
            let mut input = Input::default();
            input.set_look(0.0, 0.0);
            squad.tick(&mut sim, to, input);
            trace.push((squad.inputs[HUMAN].firemode, mode_of(&sim, HUMAN)));
        }
        let (seen, at) = steps(&trace);
        assert_eq!(seen, [Mode::Burst, Mode::Auto, Mode::Safety, Mode::Single], "{trace:?}");
        assert!(at.windows(2).all(|w| w[1] - w[0] >= 2), "{trace:?}");
    }

    #[test]
    fn with_fire_off_the_original_rhythm_and_modes_apply() {
        let (mut sim, mut squad) = armed_room(2);
        squad.set_switches(Switches::parse("fire").unwrap());
        sim.npcs.push(terrorist_at([-200.0, 0.0, 300.0]));
        let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
        let (mut shots, mut presses) = (0, 0);
        let mut at: Vec<f32> = Vec::new();
        for _ in 0..(4.0 / TICK) as usize {
            let input = stand(&sim);
            for e in squad.tick(&mut sim, HUMAN, input) {
                if let Event::Shot { player, .. } = e {
                    if player == slots[0] {
                        shots += 1;
                        at.push(sim.time);
                    }
                }
            }
            presses += slots.iter().filter(|&&s| squad.inputs[s].firemode).count();
        }
        // No presses, the gun stays in auto, and its rounds come in bursts with a rest between
        assert_eq!((presses, mode_of(&sim, slots[0])), (0, Mode::Auto));
        assert!(shots > BURST_ROUNDS as usize, "{shots} shots");
        let rests = at.windows(2).filter(|w| w[1] - w[0] > BURST_REST * 0.8).count();
        assert!(rests >= 1, "no rest between bursts: {at:?}");
    }

    #[test]
    fn an_elite_member_shoots_the_terrorist_aiming_at_the_team_first() {
        let (mut sim, mut squad) = armed_room(2);
        let at = sim.players[HUMAN].player.pos;
        // A near one facing away, and a farther one with his gun up on the team
        let near = [-150.0, 0.0, 250.0];
        let far = [250.0, 0.0, 450.0];
        let away = [near[0] * 2.0 - at[0], 0.0, near[2] * 2.0 - at[2]];
        sim.npcs.push(facing(near, away, false));
        sim.npcs.push(facing(far, at, true));
        for _ in 0..(1.5 / TICK) as usize {
            // Their stance is the test's: set again each tick
            sim.npcs[0] = facing(near, away, false);
            sim.npcs[1] = facing(far, at, true);
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
        }
        let targets: Vec<Option<usize>> = squad.members().iter().map(Member::target).collect();
        assert_eq!(targets, [Some(1), Some(1)], "{targets:?}");
    }

    #[test]
    fn a_terrorist_aims_by_his_own_yaw_which_is_a_players_negated() {
        let (mut sim, _squad) = armed_room(1);
        let me = sim.players[HUMAN].player.pos;
        let at = [me[0] - 200.0, 0.0, me[2] + 400.0];
        let see = |sim: &Sim| {
            let s = [Sighting { npc: 0, aim: [at[0], 100.0, at[2]], dist: 450.0, floor: 0.0 }];
            threat_views(sim, &[me], &[&s])
        };
        // Facing the player, weapon up: aiming at us and facing us
        sim.npcs.push(facing(at, me, true));
        let v = see(&sim);
        assert_eq!((v[0].aiming_at_us, v[0].facing_us), (true, true));
        // The same yaw as a player would carry it (negated) is facing the wrong way
        sim.npcs[0].yaw = -sim.npcs[0].yaw;
        let v = see(&sim);
        assert_eq!((v[0].aiming_at_us, v[0].facing_us), (false, false));
        // Weapon down: facing, not aiming
        sim.npcs[0] = facing(at, me, false);
        let v = see(&sim);
        assert_eq!((v[0].aiming_at_us, v[0].facing_us), (false, true));
    }

    #[test]
    fn a_walking_elite_member_fires_at_1500() {
        let (mut sim, squad) = armed_room(1);
        let slot = squad.members()[0].slot;
        // At a run the spread settles wide: the original's gate holds at 1500
        let gun = sim.players[slot].arms.gun();
        sim.players[slot].aim.angle = aim::settled(&gun, sim.handling(), aim::PLAYER_SKILL, Pace::Run, false, false);
        let (across, still_across) = spreads(&sim, slot, 1500.0);
        assert!(across > FIRE_SPREAD, "{across}");
        let s = FireSituation {
            dist: 1500.0, across, still_across, half_width: HIT_RADIUS, clear: true, friend_in_line: false, hostage_in_line: false, firsthand: true,
            roe_holds: false, self_defence: false, moving: true,
        };
        assert_eq!(fire::fire(&s, 0.75), FireChoice::Fire);
    }

    #[test]
    fn a_hostage_in_the_line_holds_fire() {
        let (mut sim, mut squad) = armed_room(1);
        let slot = squad.members()[0].slot;
        let target = [-200.0, 0.0, 300.0];
        sim.npcs.push(terrorist_at(target));
        let eye = sim.eye(slot);
        let aim = [target[0], 0.65 * sim.world.params().body_height(false), target[2]];
        let mid = [(eye[0] + aim[0]) / 2.0, 0.0, (eye[2] + aim[2]) / 2.0];
        assert_eq!(line_blockers(&sim, slot, eye, aim), (false, false));
        // A hostage on the line is a blocker, and one off it is not; a friend the other kind
        let hostage = crate::sim::characters::Npc { pos: mid, floor: 0.0, stance: Some(crate::mission::Stance::Stand), ..Default::default() };
        sim.npcs.push(hostage);
        assert_eq!(line_blockers(&sim, slot, eye, aim), (false, true));
        sim.npcs[1].pos = [mid[0] + 200.0, 0.0, mid[2]];
        assert_eq!(line_blockers(&sim, slot, eye, aim), (false, false));
        sim.npcs[1].pos = mid;
        let other = sim.players[HUMAN].player.pos;
        sim.players[HUMAN].player.pos = [mid[0], other[1], mid[2]];
        assert!(line_blockers(&sim, slot, eye, aim).0);
        sim.players[HUMAN].player.pos = other;
        // With the hostage there he fires nothing; with it gone he does
        let fired = |sim: &mut Sim, squad: &mut Squad| {
            let mut n = 0;
            for _ in 0..(4.0 / TICK) as usize {
                let input = stand(sim);
                n += squad.tick(sim, HUMAN, input).iter().filter(|e| matches!(e, Event::Shot { player, .. } if *player == slot)).count();
            }
            n
        };
        assert_eq!(fired(&mut sim, &mut squad), 0, "he fired with a hostage in the line");
        sim.npcs.truncate(1);
        assert!(fired(&mut sim, &mut squad) > 0, "he never fired with the line clear");
    }

    #[test]
    fn a_close_surprise_gets_a_burst_and_then_single() {
        let (mut sim, mut squad) = armed_room(1);
        let slot = squad.members()[0].slot;
        let eye = sim.eye(slot);
        // A terrorist well inside the surprise range that appears at once
        sim.npcs.push(terrorist_at([eye[0] + 150.0, 0.0, eye[2] + 250.0]));
        let mut modes = Vec::new();
        for _ in 0..(3.0 / TICK) as usize {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            modes.push(mode_of(&sim, slot));
        }
        assert!(modes.contains(&Mode::Burst), "never in burst: {:?}", &modes[..30]);
        assert_eq!(*modes.last().unwrap(), Mode::Single);
    }

    #[test]
    fn a_member_fires_the_drill_in_threes() {
        let (mut sim, mut squad) = armed_room(1);
        // The drill's own waits, measured with him standing (`push` off)
        squad.set_switches(Switches { push: false, ..Switches::default() });
        let slot = squad.members()[0].slot;
        sim.npcs.push(terrorist_at([-200.0, 0.0, 300.0]));
        let mut at: Vec<f32> = Vec::new();
        for _ in 0..(8.0 / TICK) as usize {
            let input = stand(&sim);
            for e in squad.tick(&mut sim, HUMAN, input) {
                if matches!(e, Event::Shot { player, .. } if player == slot) {
                    at.push(sim.time);
                }
            }
        }
        // It is the drill, in single shots: the gun is in single, not the original's auto
        assert_eq!(mode_of(&sim, slot), Mode::Single);
        // (Past the first seconds: a target close at the start gets a burst of its own)
        let later: Vec<f32> = at.iter().copied().filter(|t| *t > 2.0).collect();
        let gaps: Vec<f32> = later.windows(2).map(|w| w[1] - w[0]).collect();
        println!("drill gaps {gaps:?}");
        assert!(gaps.len() >= 6, "{} shots", at.len());
        // After a pause each three are quick, a little slower to the head, then a pause
        let start = (0..3).max_by(|a, b| gaps[*a].total_cmp(&gaps[*b])).unwrap() + 1;
        for three in gaps[start..].chunks(3).filter(|c| c.len() == 3) {
            assert!(three[0] < 0.25 && three[1] < 0.32 && three[2] > three[1] && three[2] > three[0] + 0.1, "{three:?} in {gaps:?}");
        }
    }
}

#[cfg(test)]
mod second_man_tests;

#[cfg(test)]
#[path = "engage/tests/push.rs"]
mod push_tests;
