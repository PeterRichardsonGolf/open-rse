//! An elite member's legs while he follows: his place in the file, the player's orders and the
//! team's steps. Each follows the one ahead (the player, or a point he was sent to) as the original
//! bot does: waits near him, crouches when he has stood a while, and walks the grid. What differs
//! is where he looks and where he stops. The point man asks the route planner for the way to a far
//! goal (once for each goal, taking the answer when it comes: no one waits on it) and the
//! doorways, corners and stair heads on it become the places the file watches, the last man
//! behind. The file pauses at a doorway into a room no one has looked into, and no one stops in
//! a doorway's funnel. Halted for a while, the file covers all round. Left out: the last man's
//! backing up toward the one ahead while close.

use super::super::{near_follow, Order, POINT_ARRIVE, PURSUIT_MOVED, Pace, RUN_BEYOND, STRAGGLER, Squad, WAIT_WITHIN, alive, arc_yaw, flat, team, wait_yaw};
use super::{Decision, ELITE_SCAN_EVERY, known_threats};
use crate::sim::tactical::sightings::Sense;
use crate::sim::brain::utility::Behaviour;
use crate::net::bot::{horizontal, sub, yaw_of};
use crate::sim::brain::dominate::{halted_arcs, in_funnel};
use crate::sim::brain::perceive::in_view;
use crate::sim::brain::watch::{self, DangerKind, Watch, Watcher};
use crate::sim::characters::Gait;
use crate::sim::tactical::mesh::LinkKind;
use crate::sim::tactical::planner::{PathRequest, PathState};
use crate::sim::tactical::rooms::{self, Rooms};
use crate::sim::{HIT_RADIUS, Sim, dequantize};
use crate::telemetry::{AiEvent, GAP_AT};

type V3 = [f32; 3];

/// Ours: how far ahead of a member's eye the point he looks at is put, when he looks along a
/// direction rather than at something
const LOOK_REACH: f32 = 1000.0;

/// Ours: a goal nearer than this (units across the floor) is no long goal: the point man asks the
/// planner for nothing, as the one he follows is in sight, and keeps no doorways to watch
const LONG_GOAL: f32 = 250.0;

/// Ours: how far into the room from a doorway's middle the place to look at is put (units):
/// deep enough that a man who sees it looks into the room, not at the frame
const LOOK_DEPTH: f32 = 100.0;

/// Ours: a point of the route is passed when the point man is this near it (units)
const PASSED: f32 = 80.0;

/// Ours: how long a doorway's inner point must be in a member's view for the room to count as
/// looked into, seconds
const VIEWED_FOR: f32 = 0.5;

/// Ours: a gap in a member's view of a point shorter than this does not break the spell, seconds
/// (a member looks round every `ELITE_SCAN_EVERY` ticks)
const VIEW_GAP: f32 = 0.2;

/// Ours: a path the planner could not give is asked again after this long, seconds
const RETRY_AFTER: f32 = 1.0;

/// Ours: the file is halted when no one moves, and covers all round once it has been for this
/// long, seconds
const HALTED_FOR: f32 = 2.0;

/// Ours: a member who stops in a doorway's funnel goes to a spot of the stack, and is there when
/// he is this near it (units)
pub(super) const GUARD_ARRIVE: f32 = 30.0;

/// Ours: how near a member must be to a doorway for its funnel to be looked at (units), beyond
/// half its width
const FUNNEL_NEAR: f32 = 160.0;

/// Ours: stuck for this many seconds, the point man asks for his way again
const STUCK_ASKS: u32 = 2;

/// What the file keeps between ticks: the point man's way, the places to watch on it, the rooms
/// looked into, and the pause
#[derive(Default)]
pub(in crate::sim::squad) struct TeamMoves {
    /// The planner's number for the way asked, and the goal it was asked for
    pub route: Option<(u32, [f32; 3])>,
    /// The way answered, which is the one the points came from
    answered: Option<u32>,
    /// Who asked for it
    by: usize,
    /// When a way the planner failed to give may be asked for again
    retry_at: f32,
    /// How many ways were asked for
    pub asked: u32,
    /// Whether the point man was stuck when he last asked
    stuck_asked: bool,
    /// The route ahead as the places to watch have it: where, and what kind of place if it is one
    pub points: Vec<([f32; 3], Option<DangerKind>)>,
    /// For each of `points`, the door edge it is the inside of
    pub edges: Vec<Option<u32>>,
    /// The doors in the doorways of the route, and whether each counted shut when it was answered
    shut: Vec<(usize, bool)>,
    /// The rooms a member's eye has stood in, or whose doorway has had its inner point in view
    pub looked_into: Vec<u32>,
    /// The file pauses until this time, for the room
    pub paused_until: f32,
    pause_room: Option<u32>,
    /// For each room whose doorway is in view: since when it has been, and when it last was
    viewing: Vec<(u32, f32, f32)>,
    /// The places the team had in view, and when it last did
    seen: Vec<([f32; 3], f32)>,
    /// Since when no one has moved
    halted_since: Option<f32>,
}

/// Whether a man holds a post: held by an order, or standing at a spot of a step's (`spot_dist`
/// from it). One still on his way to his spot is not: he fights as he goes.
pub(super) fn holding_post(hold: bool, spot_dist: Option<f32>) -> bool {
    hold || spot_dist.is_some_and(|d| d <= team::SPOT_ARRIVE)
}

/// Ours: farther than this behind the one the file follows, a member comes on past what he only
/// hears: as far as the team already counts a man left behind (units)
/// par+: rainbow_ai
const FAR_BEHIND: f32 = 600.0;

/// Ours: once coming on, he comes until this near, so that the one he follows walking on does not
/// stop and start him at the limit: as near as the team already waits for a straggler (units)
/// par+: rainbow_ai
const CAUGHT_UP: f32 = 300.0;

/// Ours: how long after a round came near him a member far behind still answers it, seconds: about
/// the gap between a shooter's bursts, and a little
/// par+: rainbow_ai
const QUIET: f32 = 3.0;

/// par+: rainbow_ai
/// Whether member `k`, following and left far behind, has nothing to stop for: no terrorist in
/// sight and no round come near him lately. He runs to the one he follows.
pub(super) fn comes(sq: &Squad, sim: &Sim, k: usize) -> bool {
    let m = &sq.members[k];
    sq.elite.as_ref().and_then(|st| st.minds.get(k)).is_some_and(|mind| {
        mind.moving.coming && m.seen.is_empty() && m.target.is_none() && !mind.pinned.held && mind.pinned.near.is_none_or(|t| sim.time - t >= QUIET)
    })
}

/// par+: rainbow_ai
/// Ours: a place of a man's way is kept each time he has gone this far (units)
const CAME_STEP: f32 = 50.0;

/// par+: rainbow_ai
/// Ours: how many such places are kept: the last 8 m of his way
const CAME_KEPT: usize = 16;

/// par+: rainbow_ai
/// Ours: the place of his way a rear man looks back at: this far off or further (units)
const REAR_BACK: f32 = 300.0;

/// par+: rainbow_ai
/// Ours: a doorway of his way is looked back at instead when a place kept is this near its middle,
/// and it is at least a body's length from him (units)
const REAR_DOOR: f32 = 100.0;

/// What a member's legs keep between ticks
#[derive(Default)]
pub(in crate::sim::squad) struct MoveState {
    /// The one he follows this tick, if anyone
    pub pace: Option<Pace>,
    /// Whether that is a point he was put or sent to, and how far off it is
    pub point: bool,
    pub dist: f32,
    /// Whether he has been left far behind the head of the file he follows and is not yet up with it
    coming: bool,
    /// Whether the one he follows is crouched
    pub pace_crouched: bool,
    /// When he last pressed use on a door his decision named
    pub door_press: f32,
    /// The spot of a doorway's stack he goes to rather than stop in its funnel
    pub(super) guard: Option<V3>,
    /// Whether an order or a step of the plan holds him at a post (a hold, or a spot of a step's):
    /// he stays there to fight
    pub post: bool,
    /// Which way he steps across a threat's line when he has nowhere to go (1 or -1), as
    /// `step_aside` takes it
    pub strafe: f32,
    /// Whether he is on such a step now (a new one starts on the other side)
    pub strafing: bool,
    /// par+: rainbow_ai
    /// The places of the way he came by, the oldest first (`rearwatch`)
    came: std::collections::VecDeque<V3>,
}

/// par+: rainbow_ai
impl MoveState {
    /// A test's way he came by: the one place `at`
    #[cfg(test)]
    pub(super) fn came_from(&mut self, at: V3) {
        self.came = [at].into();
    }

    /// The way he came by is no longer his: a new round
    pub(super) fn forget_way(&mut self) {
        self.came.clear();
    }
}

/// The place back along the way `came` (oldest first) that a man at `feet` looks at: the nearest
/// doorway of `doors` he came through, else the newest place `REAR_BACK` off or further, else the
/// oldest; none when the way is too short to tell
fn way_back(came: &std::collections::VecDeque<V3>, feet: V3, doors: &[V3]) -> Option<V3> {
    for &at in came.iter().rev() {
        if let Some(&door) = doors.iter().find(|&&d| flat(d, at) <= REAR_DOOR && (d[1] - at[1]).abs() <= REAR_DOOR && flat(d, feet) >= REAR_DOOR) {
            return Some(door);
        }
        if flat(at, feet) >= REAR_BACK {
            return Some(at);
        }
    }
    came.front().copied().filter(|&at| flat(at, feet) >= REAR_DOOR)
}

/// par+: rainbow_ai
/// While the team stands or stacks, its last man looks back the way he came (`rearwatch`), not at
/// the backs of the men ahead. At a door it is the man farthest from it, until the team goes in
/// (`entry::rear_of_stack`). One with a terrorist, a sound, a door or a step of the team's to see
/// to looks at that
pub(super) fn rear_watch(sq: &mut Squad, sim: &Sim, human: usize, decisions: &mut [Decision]) {
    if !sq.switches.rearwatch {
        return;
    }
    let up: Vec<usize> = (0..sq.members.len()).filter(|&k| alive(sim, sq.members[k].slot)).collect();
    let Some(&last) = up.last() else { return };
    let led = sq.order == Order::Follow && sim.players.get(human).is_some_and(|p| p.active && p.respawn_at.is_none());
    let Some(st) = sq.elite.as_ref() else { return };
    let k = match st.team.entry.running.as_ref() {
        None => Some(last),
        Some(e) => {
            let slots: Vec<usize> = up.iter().map(|&k| sq.members[k].slot).collect();
            super::entry::rear_of_stack(sim, e, &slots).and_then(|s| up.iter().copied().find(|&k| sq.members[k].slot == s))
        }
    };
    let Some(k) = k else { return };
    // Not in a stop of his own while others of the file walk on
    let walking = up.iter().any(|&j| decisions.get(j).is_some_and(|d| !d.stop));
    let Some(d) = decisions.get_mut(k) else { return };
    let m = &sq.members[k];
    let slot = m.slot;
    let busy = walking
        || d.legs != Behaviour::Follow
        || d.door.is_some()
        // A post's holder has the post's own looks
        || sq.team.on_post_step()
        || !m.seen.is_empty()
        // A noise has his eyes
        || m.look.is_some()
        || m.listen.is_some_and(|l| l.1 > sim.time)
        // A sector of a room to clear or hold is his
        || sq.team.has_sector(slot)
        || sq.scripts.iter().any(|s| s.slot == slot)
        || sq.team.room_step().and_then(|r| r.thrower) == Some(slot);
    if busy || (up.len() < 2 && !led) {
        return;
    }
    let feet = sim.players[slot].player.pos;
    // Never the doorway he is stacked at, which is where the team is going
    let at_door = st.team.entry.running.as_ref().map(|e| e.frame.centre);
    let doors: Vec<V3> = sq.tactical.as_ref().map_or_else(Vec::new, |t| t.maps.rooms.edges.iter().map(|e| e.frame.centre).filter(|&c| at_door.is_none_or(|a| flat(a, c) > REAR_DOOR)).collect());
    if let Some(at) = st.minds.get(k).and_then(|mind| way_back(&mind.moving.came, feet, &doors)) {
        let eye = sim.eye(slot);
        d.look = Some([at[0], eye[1] + at[1] - feet[1], at[2]]);
    }
}

/// The point `LOOK_REACH` ahead of `eye` along `yaw`
fn ahead(eye: V3, yaw: f32) -> V3 {
    let w = horizontal(yaw);
    [eye[0] + w[0] * LOOK_REACH, eye[1], eye[2] + w[2] * LOOK_REACH]
}

/// The watches, once each member's legs are decided: the point man's way (asked of the planner
/// and taken when it comes), what the file has looked into, the pause at a doorway, the stops
/// kept out of a doorway's funnel, and where each member looks: a place on the way ahead, behind
/// for the last man, or all round when the file has been still a while. `fill` marks the members
/// whose look is not fixed by a step or a sound.
fn watch_pass(sq: &mut Squad, sim: &Sim, up: &[usize], decisions: &mut [Decision], fill: &[bool], goal0: Option<V3>) {
    let now = sim.time;
    let Some(&k0) = up.first() else { return };
    let maps = sq.tactical.as_ref().map(|t| t.maps.clone());
    let Some(st) = sq.elite.as_mut() else { return };
    // The pause yields to an entry under way, which has its own look
    let entering = st.team.entry.running.is_some();
    let mut tm = std::mem::take(&mut st.team.moving);
    let front = sq.front;
    let speed = sq.team.speed;
    let slot0 = sq.members[k0].slot;
    let feet0 = sim.players[slot0].player.pos;
    let rooms = maps.as_ref().map(|m| &m.rooms);
    let halted = up.iter().all(|&k| decisions[k].stop);
    tm.halted_since = if halted { tm.halted_since.or(Some(now)) } else { None };

    // The point man's way ahead: the places to watch on it
    if let Some(rooms) = rooms {
        route_step(&mut tm, sq, sim, rooms, k0, goal0, now);
    }
    while tm.points.first().is_some_and(|p| flat(feet0, p.0) < PASSED) {
        tm.points.remove(0);
        tm.edges.remove(0);
    }

    // The rooms a member's eye has stood in
    let scan = |sq: &Squad, k: usize| (sq.ticks + k as u64) % ELITE_SCAN_EVERY == 0;
    for &k in up {
        if scan(sq, k) {
            for room in sim.standing_rooms(sim.players[sq.members[k].slot].player.pos, None).0 {
                if !tm.looked_into.contains(&room) {
                    tm.looked_into.push(room);
                }
            }
        }
    }

    // The file pauses at a doorway into a room no one has looked into
    if let (Some(rooms), false) = (rooms, entering) {
        if tm.pause_room.is_some() && now >= tm.paused_until {
            if let Some(room) = tm.pause_room.take() {
                if !tm.looked_into.contains(&room) {
                    tm.looked_into.push(room);
                }
            }
        }
        if now < tm.paused_until {
            decisions[k0].stop = true;
        } else if let Some(&e) = tm.edges.iter().flatten().next() {
            let edge = &rooms.edges[e as usize];
            let dist = flat(feet0, edge.frame.centre);
            if edge.frame.depth(feet0) < 0.0 && watch::pause_at_doorway(dist, tm.looked_into.contains(&edge.room), speed) {
                tm.paused_until = now + watch::PAUSE_FOR;
                tm.pause_room = Some(edge.room);
                decisions[k0].stop = true;
            }
        }
    }

    // No one stops in a doorway's funnel: he goes to a spot of the stack instead
    if let Some(rooms) = rooms {
        for &k in up {
            let feet = sim.players[sq.members[k].slot].player.pos;
            let Some(st) = sq.elite.as_mut() else { return };
            let mut spot = st.minds[k].moving.guard;
            if spot.is_some_and(|s| flat(feet, s) <= GUARD_ARRIVE) || !decisions[k].stop {
                spot = None;
            }
            if spot.is_none() && decisions[k].stop {
                // The leader: the player, and watched or AI-led, the first man up
                let me = sq.members[k].slot;
                let lead = Some(st.human).filter(|&h| !sq.observing && h < sim.players.len()).or_else(|| up.first().map(|&k0| sq.members[k0].slot).filter(|&s| s != me));
                spot = funnel_spot(sim, rooms, feet, lead);
            }
            if let Some(s) = spot {
                let d = &mut decisions[k];
                d.goal = Some(s);
                d.short = true;
                d.stop = false;
                d.crouch = false;
                d.gait = Gait::Walk;
            }
            st.minds[k].moving.guard = spot;
        }
    }

    // The places to watch: contacts first, then what the route holds
    // par+: rainbow_ai
    // A shot only heard is one man's to look at (`shooter`): no sector is turned to its place
    let far = sq.elite.as_ref().map_or(&[][..], |st| &st.heard_only);
    let known: Vec<(V3, f32)> = known_threats(sq, slot0, now).iter().filter(|k| !(k.how == Sense::Heard && far.contains(&k.at))).map(|k| (k.at, k.age)).collect();
    let mut points = watch::danger_points(&tm.points, &known, feet0, now);
    for p in &mut points {
        p.seen_at = tm.seen.iter().find(|s| s.0 == p.at).map_or(f32::NEG_INFINITY, |s| s.1);
    }
    watch::settle(&mut points, now);
    let watchers: Vec<Watcher> = up
        .iter()
        .enumerate()
        .map(|(rank, &k)| {
            let feet = sim.players[sq.members[k].slot].player.pos;
            Watcher { slot: sq.members[k].slot, feet, rank, engaged: sq.members[k].target.is_some(), covering: None, side: arc_yaw(sim, feet, 1, front) - front }
        })
        .collect();
    let watches: Vec<Option<Watch>> = if tm.halted_since.is_some_and(|t| now - t > HALTED_FOR) {
        // Still for a while: all round, the arcs pulled to the places that matter
        let at = watchers.iter().fold([0.0; 3], |a, w| [a[0] + w.feet[0], a[1], a[2] + w.feet[2]]);
        let centre = [at[0] / watchers.len() as f32, feet0[1], at[2] / watchers.len() as f32];
        let bearings: Vec<f32> = points.iter().map(|p| yaw_of(sub(p.at, centre))).collect();
        halted_arcs(up.len(), front, &bearings).into_iter().map(|y| Some(Watch::Yaw(y))).collect()
    } else {
        watch::assign_watches(&watchers, &points, front)
    };

    // Where each looks, and whether a doorway's inner point is in the view of the one who watches it
    let chest = sim.world.params().body_height(false) * rooms::CHEST;
    let view = super::sense::view(sim);
    let mut looked = Vec::new();
    for (rank, &k) in up.iter().enumerate() {
        let (feet, eye) = (sim.players[sq.members[k].slot].player.pos, sim.eye(sq.members[k].slot));
        if fill[k] {
            decisions[k].look = Some(match watches[rank] {
                Some(Watch::Point(p)) => [p[0], p[1] + chest, p[2]],
                Some(Watch::Yaw(y)) => ahead(eye, y),
                None => {
                    let facing = sq.elite.as_ref().map_or(front, |st| st.minds[k].gunner.facing().0);
                    ahead(eye, wait_yaw(sim, sq.wait_arcs, feet, rank, front, facing))
                }
            });
        }
        let Some(Watch::Point(p)) = watches[rank] else { continue };
        if !scan(sq, k) {
            continue;
        }
        let Some(st) = sq.elite.as_ref() else { return };
        let target = [p[0], p[1] + chest, p[2]];
        let clear = in_view(&view, eye, st.minds[k].gunner.facing().0, target, 1.0) && sim.man_in_sight(sq.members[k].slot, eye, target, None, 30.0);
        if !clear {
            continue;
        }
        match tm.seen.iter_mut().find(|s| s.0 == p) {
            Some(s) => s.1 = now,
            None => tm.seen.push((p, now)),
        }
        let room = rooms.and_then(|r| tm.points.iter().zip(&tm.edges).find(|(q, e)| q.0 == p && e.is_some()).and_then(|(_, e)| e.map(|e| r.edges[e as usize].room)));
        if let Some(room) = room {
            match tm.viewing.iter_mut().find(|v| v.0 == room) {
                Some(v) => {
                    if now - v.2 > VIEW_GAP {
                        v.1 = now;
                    }
                    v.2 = now;
                    if v.2 - v.1 >= VIEWED_FOR {
                        looked.push(room);
                    }
                }
                None => tm.viewing.push((room, now, now)),
            }
        }
    }
    for room in looked {
        if !tm.looked_into.contains(&room) {
            tm.looked_into.push(room);
        }
    }
    tm.seen.retain(|s| now - s.1 < 10.0);
    if let Some(st) = sq.elite.as_mut() {
        st.team.moving = tm;
    }
}

/// The point man's way to his goal: asked of the planner once for each long goal, and kept while
/// the goal stays within `PURSUIT_MOVED` of where it was asked; asked again when a door on it
/// crosses half open, when he is stuck, or when the point man is another. The answer is taken
/// when it comes (nothing waits for it), and its doorways, corners and stair heads become the
/// places to watch; until then the last way's remain.
fn route_step(tm: &mut TeamMoves, sq: &mut Squad, sim: &Sim, rooms: &Rooms, k0: usize, goal0: Option<V3>, now: f32) {
    let slot0 = sq.members[k0].slot;
    let feet0 = sim.players[slot0].player.pos;
    let stuck = sq.members[k0].stuck;
    let drop_route = |tm: &mut TeamMoves, sq: &mut Squad| {
        if let Some((id, _)) = tm.route.take() {
            sq.planner.cancel(id);
        }
        tm.answered = None;
    };
    let Some(goal) = goal0.filter(|g| flat(feet0, *g) > LONG_GOAL) else {
        drop_route(tm, sq);
        tm.points.clear();
        tm.edges.clear();
        return;
    };
    // What makes the way asked for stale
    let doors_changed = tm.shut.iter().any(|&(d, was)| sim.door_states.get(d).is_some_and(|s| crate::door::counts_shut(s) != was));
    let moved = tm.route.is_some_and(|(_, g)| flat(g, goal) >= PURSUIT_MOVED || (g[1] - goal[1]).abs() >= 100.0);
    let stuck_again = stuck >= STUCK_ASKS && !tm.stuck_asked;
    if stuck == 0 {
        tm.stuck_asked = false;
    }
    if tm.route.is_some() && (doors_changed || moved || stuck_again || tm.by != slot0) {        drop_route(tm, sq);
        tm.stuck_asked = stuck_again || tm.stuck_asked;
        tm.shut.clear();
    }
    if tm.route.is_none() && now >= tm.retry_at {
        let id = sq.planner.ask(PathRequest { id: 0, from: feet0, to: goal, by: slot0 });
        tm.route = Some((id, goal));
        tm.answered = None;
        tm.by = slot0;
        tm.asked += 1;
    }
    let Some((id, _)) = tm.route else { return };
    match sq.planner.state(id).clone() {
        PathState::Done(path) | PathState::Closest(path, _) if tm.answered != Some(id) => {
            tm.answered = Some(id);
            tm.points.clear();
            tm.edges.clear();
            tm.shut.clear();
            for p in &path.points {
                let doorway = match p.via {
                    Some(LinkKind::Doorway(portal)) => rooms
                        .edges
                        .iter()
                        .enumerate()
                        .filter(|(_, e)| e.portal == Some(portal as usize))
                        .max_by(|a, b| a.1.frame.depth(p.at).total_cmp(&b.1.frame.depth(p.at)))
                        .map(|(i, e)| (i as u32, e)),
                    _ => None,
                };
                if let Some((i, e)) = doorway {
                    tm.points.push((e.frame.inside(LOOK_DEPTH), Some(DangerKind::Doorway)));
                    tm.edges.push(Some(i));
                    for &d in &e.doors {
                        if let Some(s) = sim.door_states.get(d) {
                            tm.shut.push((d, crate::door::counts_shut(s)));
                        }
                    }
                    continue;
                }
                let kind = match p.via {
                    Some(LinkKind::Ladder { up: true, .. }) => Some(DangerKind::StairHead),
                    _ if p.corner => Some(DangerKind::Corner),
                    _ => None,
                };
                tm.points.push((p.at, kind));
                tm.edges.push(None);
            }
        }
        PathState::Failed => {
            tm.route = None;
            tm.retry_at = now + RETRY_AFTER;
        }
        _ => {}
    }
}

/// Lets go of the point man's way still asked for
pub(super) fn drop_route(sq: &mut Squad) {
    let Some(st) = sq.elite.as_mut() else { return };
    let tm = &mut st.team.moving;
    if let Some((id, _)) = tm.route.take() {
        sq.planner.cancel(id);
    }
    tm.answered = None;
}

/// par+: rainbow_ai
/// The farthest a leader stands from a doorway and his line of sight still counts there
const LEADER_NEAR: f32 = 600.0;

/// Whether `spot` is on the same side of the line `player` looks along (`yaw`, degrees) as `me`
fn own_side(player: V3, yaw: f32, me: V3, spot: V3) -> bool {
    let f = crate::sim::movement::forward(yaw, 0.0);
    let side = |p: V3| (p[0] - player[0]) * -f[2] - (p[2] - player[2]) * f[0];
    side(me) * side(spot) >= 0.0
}

/// The spot of a doorway's stack nearest `feet`, when he stands in that doorway's funnel
fn funnel_spot(sim: &Sim, rooms: &Rooms, feet: V3, player: Option<usize>) -> Option<V3> {
    // Never a spot the far side of the player's line of sight from him: with none on his own, he stays in the file
    let player = player.and_then(|h| sim.players.get(h)).filter(|p| p.active && p.hp > 0.0);
    let probe = |from: V3, dir: V3, reach: f32| sim.world.body_raycast([from[0], from[1] + 90.0, from[2]], dir, reach);
    let mut best: Option<(f32, V3)> = None;
    for e in &rooms.edges {
        if flat(feet, e.frame.centre) > e.frame.width * 0.5 + FUNNEL_NEAR || (feet[1] - e.frame.centre[1]).abs() > 150.0 || !in_funnel(&e.frame, feet, HIT_RADIUS) {
            continue;
        }
        // A leader far off or on another floor rules out no place
        let player = player.filter(|p| (p.player.pos[1] - e.frame.centre[1]).abs() <= 150.0 && flat(p.player.pos, e.frame.centre) <= LEADER_NEAR);
        for (spot, _) in team::room::stack_spots(&e.frame, e.swings_toward, 4, 0, 1, probe).into_iter().flatten() {
            if player.is_some_and(|p| !own_side(p.player.pos, crate::sim::dequantize(p.look.0), feet, spot)) {
                continue;
            }
            let d = flat(feet, spot);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, spot));
            }
        }
    }
    best.map(|b| b.1)
}

/// Where each member following goes and how, as the original's file does: the first after the
/// player (or the point he was sent to), each other after the one ahead; at a spot of a step's, to
/// it. The player's hold keeps them where they are.
pub(super) fn follow(sq: &mut Squad, sim: &Sim, human: usize, decisions: &mut [Decision]) {
    let now = sim.time;
    let leader = sim.players.get(human).filter(|p| p.active && p.respawn_at.is_none());
    if let (Some(p), Order::Follow) = (leader, sq.order) {
        sq.front = dequantize(p.look.0);
    }
    let up: Vec<usize> = (0..sq.members.len()).filter(|&k| alive(sim, sq.members[k].slot)).collect();
    let gait = sq.forced_gait();
    let hurry = now < sq.hurry_until;
    let mut reached = false;
    // With the watches on, the looks are filled in after the loop, and the stops guarded
    let watching = sq.switches.watch;
    let rear = sq.switches.rearwatch;
    let mut goal0 = None;
    let mut fill = vec![false; sq.members.len()];
    // The head of the file: the player while the team follows him, else its first man
    let head = match (leader, sq.order) {
        (Some(p), Order::Follow) => Some(p.player.pos),
        _ => up.first().map(|&k| sim.players[sq.members[k].slot].player.pos),
    };
    let Some(st) = sq.elite.as_mut() else { return };
    for (rank, &k) in up.iter().enumerate() {
        let slot = sq.members[k].slot;
        let feet = sim.players[slot].player.pos;
        let eye = sim.eye(slot);
        // A member a step puts at a spot of its own goes there, and faces what the step says
        let spot = sq.spots.iter().find(|s| s.slot == slot).copied();
        let pace = if let Some(s) = spot {
            Some(Pace::at_point(s.at, yaw_of(sub(s.face, s.at))))
        } else if rank == 0 {
            match sq.order {
                Order::Go { point, .. } | Order::Stack { point, .. } => Some(Pace::at_point(point, sq.front)),
                _ => leader.map(|p| Pace::of(sim, p)),
            }
        } else {
            Some(Pace::of(sim, &sim.players[sq.members[up[rank - 1]].slot]))
        };
        // Sent to a point, the first holds there once it is there; one that is knocked off it,
        // or comes to take its place, goes back
        let hold = spot.is_none() && (pace.is_none() || match sq.order {
            Order::Hold => true,
            Order::Go { reached: true, .. } | Order::Stack { reached: true, .. } => rank == 0 && pace.is_some_and(|p| flat(feet, p.at) <= 3.0 * POINT_ARRIVE),
            _ => false,
        });
        let follower = up.get(rank + 1).map(|&f| (sim.players[sq.members[f].slot].player.pos, sq.members[f].stuck));
        let m = &mut sq.members[k];
        let mind = &mut st.minds[k];
        let (d, dy) = pace.map_or((0.0, 0.0), |p| (flat(feet, p.at), (feet[1] - p.at[1]).abs()));
        let arrive = if spot.is_some() { team::SPOT_ARRIVE } else if pace.is_some_and(|p| p.point) { if rank == 0 { sq.go_reach.unwrap_or(POINT_ARRIVE) } else { POINT_ARRIVE } } else { WAIT_WITHIN };
        m.sent = pace.map(|p| (p.at, arrive));
        let near = near_follow(sim, m, pace, spot.is_some(), d, dy, arrive);
        // Left far behind the one it follows, which is told of once for each time
        let following = !hold && pace.is_some_and(|p| !p.point);
        if following && d > GAP_AT && !m.gap {
            m.gap = true;
            sq.events.push(AiEvent::MemberGap { t: now, slot, distance: d });
        } else if m.gap && (!following || d < GAP_AT * 0.75) {
            m.gap = false;
        }
        if rank == 0 && near && spot.is_none() && matches!(sq.order, Order::Go { reached: false, .. } | Order::Stack { reached: false, .. }) {
            reached = true;
        }
        // It waits for one far behind it only once it has caught up with the one it follows, and
        // not for one that is stuck, which is put right by its own means
        // (a plan's leader on his way waits for nobody: a regroup, a door or a post gathers his men)
        let straggled = !(rank == 0 && sq.go_reach.is_some()) && !hold && spot.is_none() && d <= RUN_BEYOND && follower.is_some_and(|(at, stuck)| flat(feet, at) > STRAGGLER && stuck < 2);
        if pace.is_some_and(|p| p.moving) {
            m.still_since = now;
        }
        m.on_follow = following && spot.is_none() && sq.team.search.is_none();
        let pace_still = pace.is_some_and(|p| !p.moving) && now - m.still_since >= super::super::CROUCH_AFTER;
        // (a team sent somewhere by the player's order is not following him)
        let in_file = m.on_follow && (sq.order == Order::Follow || leader.is_none());
        let behind = head.filter(|_| in_file).map_or(0.0, |h| flat(feet, h));
        // par+: rainbow_ai
        if rear && mind.moving.came.back().is_none_or(|&b| flat(b, feet) >= CAME_STEP) {
            mind.moving.came.push_back(feet);
            if mind.moving.came.len() > CAME_KEPT {
                mind.moving.came.pop_front();
            }
        }
        mind.moving.coming = behind > FAR_BEHIND || mind.moving.coming && behind > CAUGHT_UP;
        mind.moving.pace = pace;
        mind.moving.point = pace.is_none_or(|p| p.point);
        mind.moving.dist = d;
        mind.moving.pace_crouched = pace.is_some_and(|p| p.crouched);
        mind.moving.post = holding_post(hold, spot.map(|s| flat(feet, s.at)));

        if rank == 0 {
            goal0 = pace.map(|p| p.at);
        }
        let dec = &mut decisions[k];
        dec.goal = pace.map(|p| p.at);
        dec.short = false;
        dec.stop = hold || near || straggled;
        if rank == 0 {
            sq.team.leader_waits = straggled && !near;
        }
        // At a spot of a step's it stands, as the original's stack does
        dec.crouch = !hold && spot.is_none() && (pace.is_some_and(|p| p.crouched) || (near && pace_still));
        let walking = pace.is_some_and(|p| p.walking) && d <= RUN_BEYOND && !hurry;
        dec.gait = if walking { Gait::Walk } else { Gait::Run };
        // A leader on its plan keeps the gait its team's mode and speed give
        if let (0, Some((run, crouch)), false) = (rank, gait, dec.stop) {
            dec.gait = if run { Gait::Run } else { Gait::Walk };
            dec.crouch = crouch;
        }
        // Where it looks when nothing else says: what a step's spot faces, a sound it heard, or
        // its arc of the file
        let along = |yaw: f32| -> V3 {
            let w = horizontal(yaw);
            [eye[0] + w[0] * LOOK_REACH, eye[1], eye[2] + w[2] * LOOK_REACH]
        };
        // A look at a shot it heard comes first, and in its pause it keeps its yaw
        let heard_look = if sim.heard_look { m.look_turn(now, eye) } else { None };
        let facing = mind.gunner.facing().0;
        dec.look = Some(match (spot, m.listen.filter(|&(_, until)| until > now)) {
            _ if heard_look.is_some() => along(heard_look.flatten().unwrap_or(facing)),
            (Some(s), _) => {
                let f = s.face;
                if s.pitch { f } else { [f[0], eye[1], f[2]] }
            }
            (None, Some((yaw, _))) => along(yaw),
            (None, None) if watching => {
                fill[k] = true;
                along(sq.front)
            }
            (None, None) => along(wait_yaw(sim, sq.wait_arcs, feet, rank, sq.front, facing)),
        });
    }
    if watching {
        watch_pass(sq, sim, &up, decisions, &fill, goal0);
    }
    // The first came to the point it was sent to: the order is done
    if reached {
        match sq.order {
            Order::Go { point, .. } => {
                sq.order = Order::Go { point, reached: true };
                sq.say_done(now, "go", point);
            }
            Order::Stack { door, point, .. } => {
                sq.order = Order::Stack { door, point, reached: true };
                sq.say_done(now, "stack", point);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::tests::{HUMAN, level, room, run, stand};
    use super::super::{RainbowAi, Switches};
    use super::*;
    use crate::collision::Player;
    use crate::net::client::Frame;
    use crate::sim::squad::{Command, Navigation};
    use crate::sim::tactical::route::Work;
    use crate::sim::TICK;

    /// Three elite members follow the player up the box room, who then stands and looks across it:
    /// how far (degrees) the last man's gun is off the way back down the room
    fn rear_off(switches: Switches) -> f32 {
        let (mut sim, mut squad) = room(3);
        sim.players[HUMAN].player = Player::new([0.0, 0.0, -250.0]);
        for (k, at) in [[0.0, 0.0, -320.0], [0.0, 0.0, -390.0], [0.0, 0.0, -460.0]].into_iter().enumerate() {
            let slot = squad.members()[k].slot;
            sim.players[slot].player = Player::new(at);
        }
        squad.set_ai(RainbowAi::Elite, 5);
        squad.set_switches(switches);
        run(&mut sim, &mut squad, 10.0, |sim| if sim.players[HUMAN].player.pos[2] < 420.0 { crate::sim::squad::tests::walk_to(sim, [0.0, 0.0, 440.0]) } else { stand(sim) }, |_, _| {});
        let across = |sim: &Sim| {
            let mut input = stand(sim);
            input.set_look(90.0, 0.0);
            input
        };
        run(&mut sim, &mut squad, 3.0, across, |_, _| {});
        let last = squad.elite_view().unwrap().minds()[2].facing().0;
        crate::net::bot::angle_between(last, yaw_of([0.0, 0.0, -1.0])).abs()
    }

    /// Three men stopped in file with a way behind the last, as `rear_watch` is given them, each
    /// looking nowhere: what it gives the last man to look at after `tweak`
    fn rear_given(tweak: impl FnOnce(&mut Sim, &mut Squad, &mut [Decision])) -> Option<V3> {
        let (mut sim, mut squad) = room(3);
        squad.set_ai(RainbowAi::Elite, 5);
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        let feet = sim.players[squad.members()[2].slot].player.pos;
        squad.elite.as_mut().unwrap().minds[2].moving.came = [[feet[0], feet[1], feet[2] - 400.0]].into();
        let mut decisions = vec![Decision { legs: Behaviour::Follow, stop: true, ..Decision::default() }; 3];
        tweak(&mut sim, &mut squad, &mut decisions);
        rear_watch(&mut squad, &sim, HUMAN, &mut decisions);
        decisions[2].look
    }

    #[test]
    fn the_rear_man_looks_at_a_sound_he_heard_and_not_behind() {
        assert!(rear_given(|_, _, _| {}).is_some(), "the scene does not test the part");
        let heard = rear_given(|sim, squad, _| squad.members[2].look = Some(crate::sim::squad::heard_look_for_test([0.0, 100.0, 400.0], sim.time)));
        assert_eq!(heard, None);
    }

    #[test]
    fn the_rear_man_with_a_spot_in_a_room_to_clear_watches_his_sector() {
        let held = rear_given(|_, squad, _| {
            let slot = squad.members()[2].slot;
            squad.team.hold_for_test(vec![crate::sim::squad::team::Spot { slot, at: [0.0; 3], face: [0.0; 3], pitch: false }]);
        });
        assert_eq!(held, None);
    }

    #[test]
    fn the_rear_man_does_not_turn_back_while_others_of_the_file_still_walk() {
        assert_eq!(rear_given(|_, _, decisions| decisions[1].stop = false), None);
    }

    #[test]
    fn no_way_the_team_came_is_kept_with_the_rear_watch_off() {
        let kept = |rearwatch: bool| {
            let (mut sim, mut squad) = room(2);
            squad.set_ai(RainbowAi::Elite, 5);
            squad.set_switches(Switches { rearwatch, ..Switches::default() });
            run(&mut sim, &mut squad, 4.0, |sim| crate::sim::squad::tests::walk_to(sim, [0.0, 0.0, 440.0]), |_, _| {});
            squad.elite.as_ref().unwrap().minds.iter().map(|m| m.moving.came.len()).sum::<usize>()
        };
        assert!(kept(true) > 0);
        assert_eq!(kept(false), 0);
    }

    #[test]
    fn a_new_round_forgets_the_way_the_men_came() {
        let (mut sim, mut squad) = room(2);
        squad.set_ai(RainbowAi::Elite, 5);
        run(&mut sim, &mut squad, 4.0, |sim| crate::sim::squad::tests::walk_to(sim, [0.0, 0.0, 440.0]), |_, _| {});
        squad.new_round();
        assert!(squad.elite.as_ref().unwrap().minds.iter().all(|m| m.moving.came.is_empty()));
    }

    #[test]
    fn the_last_man_of_a_standing_team_watches_the_way_it_came() {
        let (on, off) = (rear_off(Switches::default()), rear_off(Switches { rearwatch: false, ..Switches::default() }));
        assert!(off > 45.0, "the scene does not test the part: {off}");
        assert!(on < 30.0, "the last man looks {on} degrees off the way the team came");
    }

    /// rm05 without its terrorists, three elite members following the player at its first spawn,
    /// the maps built; none if the data is not here
    fn rm05_elite(watch: bool) -> Option<(Sim, Squad)> {
        let (mut sim, spawns) = level("rm05")?;
        sim.npcs.retain(|n| n.mind.is_none());
        let mut squad = Squad::new(Some(Navigation::for_map(&sim, "data/map/rm05/rm05.map", None)));
        assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, 3).len(), 3);
        squad.set_ai(RainbowAi::Elite, 3);
        // The entries off: a route entry sends the point man to the stack, a goal of its own
        squad.set_switches(Switches { watch, entries: false, ..Switches::default() });
        run(&mut sim, &mut squad, 0.1, stand, |_, _| {});
        Some((sim, squad))
    }

    /// The level's doorways that have a portal (with doors in them, or without), each with a
    /// spot on the team's side and one in the room, 350 off, on the floor and clear of walls
    fn doorways(sim: &Sim, squad: &Squad, with_doors: bool) -> Vec<(usize, V3, V3)> {
        let Some(t) = squad.tactical() else { return Vec::new() };
        let floor = |p: V3, y: f32| sim.world.ground_at(p[0], p[2], y + 45.0).filter(|g| (g - y).abs() < 30.0).map(|g| [p[0], g, p[2]]);
        t.maps
            .rooms
            .edges
            .iter()
            .enumerate()
            .filter(|(_, e)| e.portal.is_some() && e.doors.is_empty() != with_doors)
            .filter_map(|(i, e)| {
                let outer = floor(e.frame.inside(-350.0), e.frame.centre[1])?;
                let inner = floor(e.frame.inside(350.0), e.frame.centre[1])?;
                (sim.world.wall_clearance(&Player::new(outer)) >= 0.0 && sim.world.wall_clearance(&Player::new(inner)) >= 0.0).then_some((i, outer, inner))
            })
            .collect()
    }

    /// Put the first member at `outer` and the player at `inner`, and the elite state new
    fn stage(sim: &mut Sim, squad: &mut Squad, outer: V3, inner: V3) {
        sim.players[HUMAN].player = Player::new(inner);
        let first = squad.members()[0].slot;
        sim.players[first].player = Player::new(outer);
        squad.elite = None;
    }

    fn moves(squad: &Squad) -> &TeamMoves {
        &squad.elite_view().expect("elite").team.moving
    }

    fn in_a_funnel(squad: &Squad, feet: V3) -> bool {
        squad.tactical().is_some_and(|t| t.maps.rooms.edges.iter().any(|e| in_funnel(&e.frame, feet, HIT_RADIUS)))
    }

    #[test]
    fn a_member_never_stops_in_a_doorway() {
        for watch in [false, true] {
            let Some((mut sim, mut squad)) = rm05_elite(watch) else { return };
            let found = doorways(&sim, &squad, false);
            assert!(!found.is_empty(), "rm05 has an open doorway");
            let (e, outer, inner) = found[0];
            let centre = squad.tactical().unwrap().maps.rooms.edges[e].frame.centre;
            let at = [centre[0], outer[1], centre[2]];
            stage(&mut sim, &mut squad, at, inner);
            assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
            run(&mut sim, &mut squad, 4.0, stand, |_, _| {});
            let feet = sim.players[squad.members()[0].slot].player.pos;
            // With the watches off he stays where the hold found him
            assert_eq!(in_a_funnel(&squad, feet), !watch, "watch {watch}: at {feet:?}, doorway at {centre:?}");
        }
    }

    #[test]
    fn the_file_pauses_at_a_doorway_into_a_room_no_one_has_seen() {
        let Some((mut sim, mut squad)) = rm05_elite(true) else { return };
        let found = doorways(&sim, &squad, false);
        assert!(!found.is_empty(), "rm05 has an open doorway");
        let mut paused = Vec::new();
        for &(e, outer, inner) in found.iter().take(6) {
            stage(&mut sim, &mut squad, outer, inner);
            let mut during = Vec::new();
            run(&mut sim, &mut squad, 6.0, stand, |sim, squad| {
                if moves(squad).paused_until > sim.time {
                    during.push(sim.players[squad.members()[0].slot].player.pos);
                }
            });
            let edge = &squad.tactical().unwrap().maps.rooms.edges[e];
            let first = squad.members()[0].slot;
            let steady = during.len() > 20 && during.first().zip(during.last()).is_some_and(|(a, b)| flat(*a, *b) < 40.0);
            if steady && edge.frame.depth(during[0]) < 0.0 && flat(during[0], edge.frame.centre) <= watch::PAUSE_AT + 40.0 && moves(&squad).looked_into.contains(&edge.room) {
                paused.push(e);
                // And on he goes: the player is reached
                assert!(flat(sim.players[first].player.pos, inner) < 400.0, "he stayed at {:?}", sim.players[first].player.pos);
            }
        }
        assert!(!paused.is_empty(), "no doorway was paused at");
    }

    #[test]
    fn the_point_man_asks_one_path_per_goal_and_reuses_it() {
        let Some((mut sim, mut squad)) = rm05_elite(true) else { return };
        let found = doorways(&sim, &squad, false);
        assert!(!found.is_empty());
        let mut good = 0;
        for &(_, outer, inner) in found.iter().take(4) {
            stage(&mut sim, &mut squad, outer, inner);
            let mut had_points = false;
            run(&mut sim, &mut squad, 8.0, stand, |_, squad| had_points |= !moves(squad).points.is_empty());
            // A start the planner cannot attach is asked again after a second, and is not counted
            if had_points && moves(&squad).retry_at == 0.0 {
                assert_eq!(moves(&squad).asked, 1, "a way answered was asked again");
                good += 1;
            }
        }
        assert!(good > 0, "no way was asked and answered");
    }

    #[test]
    fn a_door_crossing_half_open_cancels_and_reasks_the_path() {
        let Some((mut sim, mut squad)) = rm05_elite(true) else { return };
        let found = doorways(&sim, &squad, true);
        assert!(!found.is_empty(), "rm05 has doors in doorways");
        let mut done = false;
        for &(e, outer, inner) in found.iter().take(6) {
            stage(&mut sim, &mut squad, outer, inner);
            let mut answered = false;
            run(&mut sim, &mut squad, 3.0, stand, |_, squad| answered |= !moves(squad).shut.is_empty());
            if !answered || moves(&squad).asked != 1 {
                continue;
            }
            // A door of the doorway the way crosses goes past half
            let door = squad.tactical().unwrap().maps.rooms.edges[e].doors[0];
            let was = crate::door::counts_shut(&sim.door_states[door]);
            sim.door_states[door].open = if was { 0.8 } else { 0.0 };
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            assert_eq!(moves(&squad).asked, 2, "the way was not asked again");
            done = true;
            break;
        }
        assert!(done, "no way through a door was answered");
    }

    #[test]
    fn a_member_never_waits_on_the_planner() {
        let Some((mut sim, spawns)) = level("rm05") else { return };
        sim.npcs.retain(|n| n.mind.is_none());
        let map = "data/map/rm05/rm05.map";
        let mut squad = Squad::new(Some(Navigation::for_map(&sim, map, None)));
        assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, 3).len(), 3);
        squad.set_ai(RainbowAi::Elite, 3);
        // The planner gets no work at all: no way is ever answered
        squad.planner.per_tick = Work::default();
        let nav = Navigation::for_map(&sim, map, None);
        let mut driver = crate::net::bot::Bot::new(crate::net::bot::Skill::normal(), 5);
        let (mut far, mut frames, mut rooms_seen) = (0usize, 0usize, Vec::new());
        for _ in 0..(60.0 / TICK) as usize {
            let input = driver.think(&sim, Some(&nav), HUMAN, &Frame::default(), crate::net::round::RoundState::default());
            squad.tick(&mut sim, HUMAN, input);
            for r in sim.standing_rooms(sim.players[HUMAN].player.pos, None).0 {
                if !rooms_seen.contains(&r) {
                    rooms_seen.push(r);
                }
            }
            if sim.time < 6.0 {
                continue;
            }
            let mut ahead = sim.players[HUMAN].player.pos;
            let mut worst = 0.0f32;
            for m in squad.members() {
                let at = sim.players[m.slot].player.pos;
                worst = worst.max(flat(at, ahead));
                ahead = at;
            }
            far += usize::from(worst > 800.0);
            frames += 1;
        }
        assert!(rooms_seen.len() >= 3, "the player saw {} rooms", rooms_seen.len());
        assert!(moves(&squad).points.is_empty(), "a way was answered with no work given");
        assert!((far as f32) < frames as f32 * 0.15, "{far} of {frames} frames with a member over 800 behind");
    }

    #[test]
    fn a_finished_go_is_said_once() {
        let (mut sim, mut squad) = room(3);
        squad.set_ai(RainbowAi::Elite, 3);
        let first = squad.members()[0].slot;
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        // Sent to where the first man stands: there at once, and it stays the order
        let point = sim.players[first].player.pos;
        squad.order = Order::Go { point, reached: false };
        squad.events.clear();
        run(&mut sim, &mut squad, 6.0, stand, |_, _| {});
        assert_eq!(squad.order, Order::Go { point, reached: true });
        let done = squad.events.iter().filter(|e| matches!(e, AiEvent::Order { order: "go", done: true, .. })).count();
        assert_eq!(done, 1, "the finished go was logged {done} times");
        // A plan's leg gives the same point again, tick after tick: still the one go
        let said = |squad: &Squad| squad.events.iter().filter(|e| matches!(e, AiEvent::Order { order: "go", done: true, .. })).count();
        for _ in 0..30 {
            squad.order = Order::Go { point, reached: false };
            run(&mut sim, &mut squad, TICK, stand, |_, _| {});
        }
        assert_eq!(said(&squad), 1, "the same go, given again by the plan");
        // The player's own order to go there is a new one
        squad.send_to(&sim, HUMAN, point);
        run(&mut sim, &mut squad, 2.0, stand, |_, _| {});
        assert_eq!(said(&squad), 2);
    }

    #[test]
    fn while_halted_the_arcs_cover_all_round() {
        let (mut sim, mut squad) = room(3);
        squad.set_ai(RainbowAi::Elite, 3);
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
        run(&mut sim, &mut squad, 6.0, stand, |_, _| {});
        let yaws: Vec<f32> = squad.elite_view().unwrap().minds().iter().map(|m| m.facing().0).collect();
        assert_eq!(yaws.len(), 3);
        for i in 0..3 {
            for j in i + 1..3 {
                let gap = crate::net::bot::angle_between(yaws[i], yaws[j]).abs();
                assert!(gap >= 60.0, "members {i} and {j} face {gap:.0} degrees apart: {yaws:?}");
            }
        }
    }

    #[test]
    fn with_the_watches_off_the_looks_are_the_arcs_of_the_file() {
        let (mut sim, mut squad) = room(3);
        squad.set_ai(RainbowAi::Elite, 3);
        squad.set_switches(Switches { watch: false, ..Switches::default() });
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
        run(&mut sim, &mut squad, 6.0, stand, |_, _| {});
        let first = squad.members()[0].slot;
        let want = arc_yaw(&sim, sim.players[first].player.pos, 0, squad.front);
        let got = squad.elite_view().unwrap().minds()[0].facing().0;
        assert!(crate::net::bot::angle_between(got, want).abs() < 5.0, "faces {got}, the arc is {want}");
    }
}

#[cfg(test)]
mod own_side_tests {
    use super::*;

    #[test]
    fn a_stack_spot_across_the_players_line_of_sight_is_not_his() {
        // The player looks along +z from the origin, the man behind him and to one side
        let (player, me) = ([0.0, 0.0, 0.0], [100.0, 0.0, -50.0]);
        let yaw = crate::net::bot::yaw_of([0.0, 0.0, 1.0]);
        assert!(own_side(player, yaw, me, [120.0, 0.0, 200.0]), "his own side");
        assert!(!own_side(player, yaw, me, [-120.0, 0.0, 200.0]), "across the player");
    }
}
