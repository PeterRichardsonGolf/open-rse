//! The team's own room entries (ours): how an elite team goes through a doorway into a room. Each
//! entry is a short script of steps: the stack beside the doorway, a crack of a shut door and a
//! look through it, a hold, a peek, the bang, the flow in, and the hold of the points of
//! domination. Every step has an exit, and the whole entry one more, so that none runs for ever.
//!
//! What starts one:
//! - a room order of the player's (a flashbang, a frag, a breach): the original's room step runs
//!   (the stack, the door, the throw or the charge), and what follows the bang is the entry's
//!   flow. At a shut door the grenade goes through a crack: the door is opened a little and the
//!   throw aimed through the gap, the gap widened a little at a time until a throw has a clear way;
//! - a stack order: the team stacks at the door, cracks it, looks and holds, and the next go code
//!   sends it in with a peek first;
//! - a doorway on the point man's way into a room no one has looked into (and the player does not
//!   stand in): the team's speed picks the kind, Blitz straight in, Normal a look first, Cautious a
//!   shallow entry.
//!
//! A doorway that is not one of the level's door edges is left to the original's room step, and a
//! team that is searching does its doors its own way. The player's hold, and every order of his,
//! end an entry.

use super::super::team::{Spot, room};
use super::super::{Order, Squad, alive, flat};
use super::{Decision, DoorAct};
use crate::door::{counts_shut, crack_amount};
use crate::net::bot::{angle_between, sub, yaw_of};
use crate::plan::{Grenade, RoeSpeed, Step};
use crate::sim::brain::dominate::{domination_spots, in_funnel, sectors};
use crate::sim::brain::entry::{self as rules, DoorFacts, EntryPlan, EntryRole, Family, Gear, RoomFacts};
use crate::sim::tactical::doorway::Doorway;
use crate::sim::tactical::rooms::{DoorEdge, Rooms};
use crate::sim::nav::Grid;
use crate::sim::{HIT_RADIUS, Sim};
use crate::collision::Player;
#[cfg(test)]
use crate::telemetry::AiEvent;

type V3 = [f32; 3];

/// Ours: the longest the team takes to come to its spots of the stack, seconds, before it goes on
/// with those that are there
pub const STACK_WAIT: f32 = 6.0;

/// Ours: how long the look through a cracked door (or an open doorway) lasts, seconds: long
/// enough for a careful eye to sweep the near half of the room
pub const CRACK_LOOK: f32 = 1.5;

/// Ours: how long the peek round the frame lasts before the team goes in, seconds
pub const PEEK_FOR: f32 = 1.0;

/// Ours: how soon after the blast of the team's own grenade (or charge) the first man goes in,
/// seconds: while those inside are still stunned
pub const BANG_GO: f32 = 0.2;

/// Ours: the gap between one entrant and the next, seconds: one man through the frame before
/// the next is in it
pub const FLOW_GAP: f32 = 0.3;

/// Ours: how long the entrants hold their points of domination once all are there, seconds,
/// before the room counts as taken
pub const DOMINATE_HOLD: f32 = 3.0;

/// Ours: the longest an entry runs, seconds, counted from its start (from the blast for a room
/// order, from the go for a held stack); the time held waiting for a go is not counted. A locked
/// door or a member who cannot get to his point then ends it, and the team follows again.
pub const ENTRY_LIMIT: f32 = 20.0;

/// Ours: how near his doorway the point man is when a route entry begins (units): the distance
/// at which the file would pause for a look, which the entry stands in for
pub(super) const ENTRY_NEAR: f32 = crate::sim::brain::watch::PAUSE_AT;

/// Ours: how long the man at the door tries to set the crack before the door counts as one that
/// does not open (locked, or out of his reach), seconds
const CRACK_WAIT: f32 = 2.0;

/// Ours: each try that finds no clear throw through the gap opens the door this many degrees more
const WIDEN_DEGREES: f32 = 10.0;

/// Ours: a sliding door widens by this share of its way a try
const WIDEN_SLIDE: f32 = 0.1;

/// Ours: a throw through the gap counts as clear when nothing a grenade strikes is in its line
/// this far into the room past the doorway (units): past the leaf of a cracked door
const GAP_DEPTH: f32 = 150.0;

/// Ours: how far into the room the point looked at through the gap is (units)
const LOOK_DEPTH: f32 = 150.0;

/// Ours: a door counts as open for the flow at this much of its way
const OPEN_ENOUGH: f32 = 0.9;

/// Ours: an entrant this far into the room is past the funnel (units; the funnel runs 90 in)
const IN_PAST: f32 = 90.0;

/// Ours: the man at the door is given this long to set it moving, seconds, before the next nearest
/// takes it over (he may be busy: turned to a sound, stepping out of a line)
const DOOR_WAIT: f32 = 1.0;

/// Ours: the man who works a door stands at least this far from the doorway's middle (units), out
/// of the leaf's way and with room to face it
const AIM_OFF: f32 = 60.0;

/// The funnel's reach out on the team's side (units), as `in_funnel` has it
const FUNNEL_OUT: f32 = 60.0;

/// Ours: a spot of the stack moved out of the funnel stands this much past its edge (units)
const FUNNEL_CLEAR: f32 = 5.0;

/// Ours: a crack is set when the door is this near its aim
const AT_AIM: f32 = 0.03;

/// Ours: a spot of the entry stands on floor no further than this above or below the doorway's
/// floor (units), and with room for a body
const SPOT_RISE: f32 = 120.0;

/// par+: rainbow_ai
/// A leaf open this share of the way is ajar
const AJAR: f32 = 0.01;

/// Ours: a spot with no floor is pulled toward the doorway in this many tries
const SPOT_TRIES: usize = 4;

/// What makes an entry
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// A room order's bang: what follows it
    Order,
    /// A stack order: crack, look, hold, and the next go
    Stack,
    /// A doorway of the point man's way into a room not looked into
    Route,
    /// A doorway a searching team handed to the planner
    Search,
}

/// Where an entry is
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryStep {
    /// To the spots of the stack beside the doorway
    Stack,
    /// The shut door opened a crack
    Crack,
    /// A look into the room through the crack or the open doorway
    Look,
    /// A lean round the frame from the near spot of the stack
    Peek,
    /// Waiting for the bang of a room order (its own step stacks, opens and throws)
    Bang,
    /// The entrants go in, one after another
    Flow,
    /// The entrants hold their points of domination
    Dominate,
    /// The team holds at the stack until a go code
    Hold,
    Done,
}

/// One entry under way
#[derive(Clone, Debug)]
pub struct Entry {
    /// The door edge it goes through (an index into `Rooms::edges`)
    pub edge: u32,
    pub plan: EntryPlan,
    pub step: EntryStep,
    /// When it began (the blast, for a room order; the go, after a hold), and when its step did
    pub began: f32,
    pub step_began: f32,
    pub why: Why,
    /// The doorway, its normal toward the team's side
    pub frame: Doorway,
    /// The room it goes into, and how far its walls are
    pub room: u32,
    pub traces: crate::sim::tactical::rooms::Traces,
    /// The door worked (cracked, opened), when the doorway has one
    pub door: Option<usize>,
    /// Who works it, and the opening he sets it moving to
    pub aimer: Option<usize>,
    pub opening: f32,
    /// Each member's spot of the stack (none for a member who has none)
    pub stack: Vec<(usize, V3)>,
    /// The entrants, in the order they go in: each one's point and the point he faces
    pub inside: Vec<(usize, V3, V3)>,
    /// When the first entrant went
    pub flow_at: Option<f32>,
    /// The room order's thrower (or the carrier of its charge), whether its grenade was seen in
    /// the air, and when it went off
    pub thrower: Option<usize>,
    pub thrown_seen: bool,
    pub blast: Option<f32>,
    /// When every entrant stood at his point
    pub all_in: Option<f32>,
    /// par+: rainbow_ai
    /// The men a breach found no place for, and whether it found none for anyone
    pub unplaced: Vec<usize>,
    pub no_spot: bool,
    /// Who has made his clear call since (`clearwait`)
    pub clear_said: Vec<usize>,
    /// What the team was told to do when it began (a stack order's door, a route's goal)
    pub order: Order,
    /// The crack of a room order's door would not take: the original's opener opens it
    pub crack_failed: bool,
    /// Since when the man at the door has had its opening to set
    pub aim_since: f32,
    /// The man who owns the opening from the stack until he goes in, and since when (`coverlead`)
    pub cover: Option<usize>,
    pub cover_at: f32,
    /// Whether the man on the opening is in the room: from then on it is no one's to hand on
    pub led: bool,
    /// par+: rainbow_ai
    /// Begun for a plan's walk under `routeentry`, and ended with it
    pub by_route: bool,
    /// The opening has been taken from a man for being slow to it
    pub passed_over: bool,
    /// A breach order's: every man goes through, and the room is held after
    pub breach: bool,
    /// The door's leaf was still swinging open at the last tick
    pub swinging: bool,
    /// A room drill the team's search asked for, not the player or the plan
    pub of_search: bool,
    /// Who was up when it began, whatever his part
    pub party: Vec<usize>,
    /// Where each released man stood a tick ago, to see him pass the doorway
    pub at: Vec<(usize, V3)>,
    /// When the entry was made, and whether its first man through has been timed
    pub born: f32,
    pub timed: bool,
}

/// What the team's entries keep between ticks
#[derive(Default)]
pub(in crate::sim::squad) struct EntryState {
    /// Where the player stood at the last tick, while he heads the file
    head_was: Option<V3>,
    pub running: Option<Entry>,
    /// The edges a route entry went through, or gave up: none is taken twice
    pub(super) done: Vec<u32>,
    /// Each step an entry came to, with when (the newest last), for the debug view and the tests
    pub log: Vec<(f32, u32, EntryStep)>,
    /// par+: rainbow_ai
    /// The doorways' portals a man of the team fell at, and when: its plan does not walk them
    deadly: Vec<(u32, f32)>,
    /// Whether the members' ways are barred from any
    barring: bool,
    /// The room order whose entry has ended, while its step still runs: not begun again
    ended_order: Option<Step>,
    /// Whether the team holds in the Dominate step for the clear calls (the plan waits too)
    pub clear_wait: bool,
    /// For each entry a man went through: the seconds from its start to him
    pub through: Vec<f32>,
}

/// Whether an entry's own time limit applies in `step`: not while the team holds for a go, or a room
/// order's bang is awaited, or (`clear_waits`) the team holds for the clear calls
fn entry_limit_applies(step: EntryStep, clear_waits: bool) -> bool {
    !matches!(step, EntryStep::Hold | EntryStep::Bang) && !(clear_waits && step == EntryStep::Dominate)
}

/// Whether any entrant has crossed the doorway into the room (`depths`: each one's depth past the
/// frame): without one, nothing was cleared
fn crossed_into(depths: &[f32]) -> bool {
    depths.iter().any(|&d| d > 0.0)
}

impl EntryState {
    /// Whether the entry under way is one the team's way called for
    pub(super) fn on_route(&self) -> bool {
        self.running.as_ref().is_some_and(|e| e.why == Why::Route)
    }

    /// Whether the team holds at the stack, waiting for a go code
    pub fn holding(&self) -> bool {
        self.running.as_ref().is_some_and(|e| e.step == EntryStep::Hold)
    }
}

/// What the original's room step does at a shut door: open it its own way (`Original`), wait
/// while the elite team cracks it, throw now (through the gap, at the point given, or at the
/// original's aim when none is), or give the step up with the reason
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::sim::squad) enum DoorWay {
    Original,
    Wait,
    Ready(Option<V3>),
    Skip(&'static str),
}

fn floor_spot(sim: &Sim, p: V3, floor: f32) -> Option<V3> {
    let y = sim.world.ground_at(p[0], p[2], floor + SPOT_RISE).filter(|y| (*y - floor).abs() <= SPOT_RISE)?;
    let spot = [p[0], y, p[2]];
    (sim.world.wall_clearance(&Player::new(spot)) >= 0.0).then_some(spot)
}

/// par+: rainbow_ai
/// The height above a floor at which a place is looked at from the doorway, how far apart two men's places are, and how
/// many rows of places into a room are tried for a man the plan has none for
const SPOT_CHEST: f32 = 100.0;
const SPOT_APART: f32 = 2.0 * HIT_RADIUS;
const SPOT_ROWS: usize = 6;

/// par+: rainbow_ai
/// A place a man may be sent to past the doorway `f` into `room`: a floor with room for a body, in that room, with no wall
/// between it and the doorway and no step or drop on the way there
fn spot_in(sim: &Sim, f: &Doorway, room: u32, p: V3) -> Option<V3> {
    let spot = floor_spot(sim, p, f.centre[1])?;
    let rooms = sim.standing_rooms(spot, None).0;
    if !rooms.is_empty() && !rooms.contains(&room) {
        return None;
    }
    let from = f.inside(HIT_RADIUS);
    let from = [from[0], f.centre[1] + SPOT_CHEST, from[2]];
    let way = [spot[0] - from[0], spot[1] + SPOT_CHEST - from[1], spot[2] - from[2]];
    let len = (way[0] * way[0] + way[1] * way[1] + way[2] * way[2]).sqrt();
    let walled = len >= 1.0 && sim.world.grenade_hit(from, way.map(|v| v / len), len).is_some_and(|h| h.door.is_none() && h.dist < len - 1.0);
    let steps = (len / HIT_RADIUS).ceil().max(1.0) as usize;
    let floored = (1..steps).all(|k| {
        let q: V3 = std::array::from_fn(|i| from[i] + way[i] * k as f32 / steps as f32);
        sim.world.ground_at(q[0], q[2], f.centre[1] + SPOT_RISE).is_some_and(|y| (y - f.centre[1]).abs() <= SPOT_RISE)
    });
    (!walled && floored).then_some(spot)
}

/// par+: rainbow_ai
/// The next best place past the doorway for a man with none, nearest the doorway's line first, apart from those `taken`
fn next_spot(sim: &Sim, f: &Doorway, room: u32, taken: &[V3]) -> Option<V3> {
    (0..SPOT_ROWS).flat_map(|row| [0.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0].map(|col| (row, col))).find_map(|(row, col): (usize, f32)| {
        let p = f.inside(IN_PAST + HIT_RADIUS + SPOT_APART * row as f32);
        let p = [p[0] + f.along[0] * SPOT_APART * col, p[1], p[2] + f.along[2] * SPOT_APART * col];
        spot_in(sim, f, room, p).filter(|&s| taken.iter().all(|&t| flat(s, t) >= SPOT_APART))
    })
}

/// Whether nothing a grenade strikes is between `a` and `b`
fn grenade_clear(sim: &Sim, a: V3, b: V3) -> bool {
    let d = sub(b, a);
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    l < 1.0 || sim.world.grenade_hit(a, d.map(|v| v / l), l).is_none_or(|h| h.dist >= l - 2.0)
}

/// Where a throw from `eye` through the doorway `d` goes with a clear way past the leaf: the
/// original's point on the doorway (`room::aim_point`), tried along the same line on to
/// `GAP_DEPTH` into the room
pub(in crate::sim::squad) fn gap_aim(sim: &Sim, d: &Doorway, eye: V3) -> Option<V3> {
    room::aim_point(d, eye, |a, b| {
        let (da, db) = (d.depth(a), d.depth(b));
        if db - da < 1.0 {
            return false;
        }
        let s = (GAP_DEPTH - da) / (db - da);
        let far = [a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s, a[2] + (b[2] - a[2]) * s];
        grenade_clear(sim, a, far)
    })
}

/// The opening one more try widens `door` to: `WIDEN_DEGREES` more of a swing, `WIDEN_SLIDE` of a slide
fn widened(door: &crate::door::Door, opening: f32) -> f32 {
    let step = match door.motion {
        crate::door::Motion::Swing { angle } => WIDEN_DEGREES.to_radians() / angle.abs().max(1e-6),
        crate::door::Motion::Slide { .. } | crate::door::Motion::Spin { .. } | crate::door::Motion::Loop { .. } => WIDEN_SLIDE,
    };
    (opening + step).min(1.0)
}

/// The points of domination of `plan` on `edge`, each on the floor: one for each entering role,
/// first man first. A point with no floor near the doorway's (stairs beyond it, a drop), no room
/// for a body, or off the walk grid (`grid`, when there is one) is pulled toward the doorway; one that finds none is left out (none), and that man
/// holds at the stack.
pub(in crate::sim::squad) fn inside_spots(sim: &Sim, grid: Option<&Grid>, edge: &DoorEdge, plan: &EntryPlan) -> Vec<Option<(V3, V3)>> {
    let f = &edge.frame;
    let spots: Vec<_> = domination_spots(f, &edge.traces, plan, HIT_RADIUS)
        .into_iter()
        .map(|(feet, face)| {
            let (across, depth) = (f.across(feet), f.depth(feet));
            (0..=SPOT_TRIES).find_map(|k| {
                let t = 1.0 - k as f32 / SPOT_TRIES as f32;
                let a = across.signum() * (f.width * 0.5 + HIT_RADIUS + 1.0 + (across.abs() - f.width * 0.5 - HIT_RADIUS - 1.0).max(0.0) * t);
                let p = f.inside(depth * t);
                let p = [p[0] + f.along[0] * a, p[1], p[2] + f.along[2] * a];
                floor_spot(sim, p, f.centre[1]).filter(|&s| grid.is_none_or(|g| g.attached(&sim.world, s, &sim.standing_rooms(s, None).0))).map(|s| (s, face))
            })
        })
        .collect();
    // A room the walk grid has no point of at all still has its floor: the men are sent in by it, rather than the
    // entry done with no one through the door
    if grid.is_some() && spots.iter().all(Option::is_none) {
        return inside_spots(sim, None, edge, plan);
    }
    spots
}

/// The spots of the stack on `edge` for the members `slots` (in file), the first man on the plan's
/// first side; each on the floor, none for a member with no room
fn stack_layout(sim: &Sim, edge: &DoorEdge, plan: &EntryPlan, slots: &[usize]) -> Vec<(usize, V3)> {
    let d = &edge.frame;
    let n = slots.len();
    let (opener, thrower) = match (n, plan.first_side) {
        (0 | 1, _) => (0, 0),
        (_, crate::sim::tactical::doorway::Side::Plus) => (1, 0),
        (_, crate::sim::tactical::doorway::Side::Minus) => (0, 1),
    };
    let probe = |from: V3, dir: V3, len: f32| sim.world.body_raycast([from[0], from[1] + 60.0, from[2]], dir, len);
    let laid = room::stack_spots(d, edge.swings_toward, n, opener, thrower, probe);
    // A spot is kept out of the funnel, where no one stops: moved along the wall past its edge
    let clear = |p: V3| {
        if !in_funnel(d, p, HIT_RADIUS) || d.depth(p) < -FUNNEL_OUT {
            return p;
        }
        let a = d.across(p);
        let want = a.signum() * (d.width * 0.5 + HIT_RADIUS + FUNNEL_CLEAR);
        [p[0] + d.along[0] * (want - a), p[1], p[2] + d.along[2] * (want - a)]
    };
    slots.iter().zip(laid).filter_map(|(&slot, s)| Some((slot, floor_spot(sim, clear([s?.0[0], d.centre[1], s?.0[2]]), d.centre[1])?))).collect()
}

/// The door edge of a room step's doorway `d` (its normal toward the team) and its doors: one with
/// a door in common, else one in the same place; facing the same way
fn edge_of_doorway(rooms: &Rooms, d: &Doorway, doors: &[usize]) -> Option<u32> {
    let same_way = |e: &DoorEdge| e.frame.normal[0] * d.normal[0] + e.frame.normal[2] * d.normal[2] > 0.5;
    let shares = |e: &DoorEdge| if doors.is_empty() { flat(e.frame.centre, d.centre) < 40.0 } else { e.doors.iter().any(|x| doors.contains(x)) };
    rooms.edges.iter().position(|e| shares(e) && same_way(e)).map(|i| i as u32)
}

/// The door edge of `door` whose team side `feet` is on
fn edge_of_door(rooms: &Rooms, door: usize, feet: V3) -> Option<u32> {
    rooms
        .edges
        .iter()
        .enumerate()
        .filter(|(_, e)| e.doors.contains(&door))
        .min_by(|a, b| a.1.frame.depth(feet).total_cmp(&b.1.frame.depth(feet)))
        .map(|(i, _)| i as u32)
}

/// What the team knows of the room behind `edge`
fn room_facts(sq: &Squad, sim: &Sim, rooms: &Rooms, edge: &DoorEdge, by: usize) -> RoomFacts {
    let record = rooms.room(edge.room);
    let contacts_inside = super::known_threats(sq, by, sim.time).iter().any(|k| sim.standing_rooms(k.at, None).0.contains(&edge.room));
    RoomFacts {
        feed: edge.feed,
        traces: edge.traces,
        area: record.map_or(0.0, |r| r.area),
        open: record.is_some_and(|r| r.open),
        hall: RoomFacts::is_hall(edge.feed, &edge.traces),
        hostages_possible: super::super::search_run::hostages_possible(sim),
        contacts_inside,
    }
}

fn door_facts(sim: &Sim, edge: &DoorEdge) -> DoorFacts {
    let shut = edge.doors.iter().any(|&d| counts_shut(&sim.door_states[d]));
    let locked = edge.doors.iter().any(|d| sim.gadgets.locked.contains(d));
    DoorFacts { hinge: edge.hinge, swings_toward: edge.swings_toward, shut, locked }
}

/// The entry plan for the team at `edge`, and the members it takes, in file (the human counts as
/// the second man when he is near)
fn plan_for(sq: &Squad, sim: &Sim, rooms: &Rooms, edge: &DoorEdge, speed: RoeSpeed, gear: &Gear, human: usize) -> (EntryPlan, Vec<usize>, bool) {
    let up: Vec<usize> = sq.members.iter().map(|m| m.slot).filter(|&s| alive(sim, s)).collect();
    let human_dist = sim.players.get(human).filter(|p| p.active && p.hp > 0.0).map(|p| flat(p.player.pos, edge.frame.centre));
    let second = rules::human_second(human_dist);
    let size = rules::team_size(up.len(), human_dist);
    let by = up.first().copied().unwrap_or(0);
    let plan = rules::entry_plan(size, sq.team.mode, speed, &room_facts(sq, sim, rooms, edge, by), gear, &door_facts(sim, edge));
    (plan, up, second)
}

/// The entrants of `plan` (the AI members' roles, the human's place left out), with their
/// points; the members with no entering role, or no point, are not among them
fn entrants(sim: &Sim, grid: Option<&Grid>, edge: &DoorEdge, plan: &EntryPlan, up: &[usize], human_second: bool) -> Vec<(usize, V3, V3)> {
    let spots = inside_spots(sim, grid, edge, plan);
    // The plan's role index of each AI member: the human holds the second place when he counts
    let index = |k: usize| if human_second && k >= 1 { k + 1 } else { k };
    let f = &edge.frame;
    let mut out: Vec<(usize, V3, V3)> = Vec::new();
    for (k, &slot) in up.iter().enumerate() {
        let i = index(k);
        if !matches!(plan.roles.get(i), Some(EntryRole::First | EntryRole::Second | EntryRole::Third | EntryRole::Fourth)) {
            continue;
        }
        // His role's point; with none, or with a man there already, the next best
        let taken: Vec<V3> = out.iter().map(|o| o.1).collect();
        let own = spots.get(i).copied().flatten().filter(|&(at, _)| taken.iter().all(|&t| flat(at, t) >= SPOT_APART));
        if let Some((at, face)) = own.or_else(|| next_spot(sim, f, edge.room, &taken).map(|at| (at, f.inside(edge.traces.deep)))) {
            out.push((slot, at, face));
        }
    }
    out
}

/// The plan's entrants with the owner of the opening at their head (`entrants`). Where the plan's
/// first point has no floor the man at the head has none, and he takes the first point there is
/// instead of the man it was given.
fn led_by(sim: &Sim, grid: Option<&Grid>, edge: &DoorEdge, plan: &EntryPlan, up: &[usize], human_second: bool, cover: Option<usize>) -> Vec<(usize, V3, V3)> {
    let mut order = up.to_vec();
    let Some(k) = cover.and_then(|c| order.iter().position(|&s| s == c)) else { return entrants(sim, grid, edge, plan, up, human_second) };
    let owner = order.remove(k);
    order.insert(0, owner);
    let mut out = entrants(sim, grid, edge, plan, &order, human_second);
    if let Some(first) = out.first_mut() {
        first.0 = owner;
    }
    out
}

/// Whether a man passed the doorway `d` between its jambs in the tick, from `was` to `now`
fn passed(was: V3, now: V3, d: &Doorway) -> bool {
    d.depth(was) <= 0.0 && d.depth(now) > 0.0 && d.across(now).abs() <= d.width * 0.5
}

/// par+: rainbow_ai
/// Whether a man of the team is down at the entry's doorway, whatever his part, from the crack on
pub(super) fn man_down(sim: &Sim, e: &Entry) -> bool {
    !matches!(e.step, EntryStep::Stack | EntryStep::Done)
        && e.party.iter().any(|&s| !alive(sim, s) && flat(sim.players[s].player.pos, e.frame.centre) <= super::super::team::room::DOORWAY_NEAR)
}

/// Whether someone else has the entry's leaf wider than the entry set it: it counts as open
fn opened_wider(sim: &Sim, e: &Entry) -> bool {
    e.door.is_some_and(|d| sim.door_states[d].target() > e.opening + AT_AIM)
}

/// par+: rainbow_ai
/// How long the man on the opening may stay outside once the flow has begun, seconds: then
/// another takes the opening, and with no other the rest go on
const LEAD_WAIT: f32 = 2.0;

impl Entry {
    /// Whether the flow has released the `n`th man of its file at `now`: in turn, and none past the
    /// man on the opening until he is in
    fn released(&self, n: usize, now: f32) -> bool {
        self.flow_at.is_some_and(|t| {
            let behind_him = n > 0 && !self.led && self.cover.is_some_and(|c| self.inside.first().is_some_and(|i| i.0 == c));
            now >= t + n as f32 * FLOW_GAP && !(behind_him && now - t <= LEAD_WAIT)
        })
    }
}

/// par+: rainbow_ai
/// Whether a team on its plan takes its doorways by the drill (`routeentry`): not while a hostage
/// may be behind one, whom a terrorist that hears the team at a door shoots
pub(super) fn plan_drill(sq: &Squad, sim: &Sim) -> bool {
    sq.switches.routeentry && !super::super::search_run::hostages_possible(sim)
}

/// par+: rainbow_ai
/// The man who works the door and whose place is further from it than the stack's own place at it
/// is given that one, and walks there: from further off his hand does not reach the leaf
fn to_leaf(sim: &Sim, edge: &DoorEdge, e: &mut Entry) {
    let working = matches!(e.step, EntryStep::Crack | EntryStep::Bang) || (e.step == EntryStep::Flow && e.opening >= 1.0);
    let (Some(door), Some(aimer), true) = (e.door, e.aimer, working) else { return };
    let Some(&(_, leaf)) = stack_layout(sim, edge, &e.plan, &[aimer]).first() else { return };
    let at = sim.doors[door].center(0.0);
    let spot = e.stack.iter().find(|x| x.0 == aimer).map_or(sim.players[aimer].player.pos, |x| x.1);
    if flat(spot, at) <= flat(leaf, at) + HIT_RADIUS {
        return;
    }
    match e.stack.iter_mut().find(|x| x.0 == aimer) {
        Some(x) => x.1 = leaf,
        None => e.stack.push((aimer, leaf)),
    }
}

/// par+: rainbow_ai
/// Whether the team walks into the far room of `edge` with no entry: open ground. Under
/// `routeentry` a room with a roof is a room however large, and only one under the sky is open
pub(super) fn walks_through(sq: &Squad, sim: &Sim, rooms: &Rooms, edge: &DoorEdge) -> bool {
    rooms.room(edge.room).is_none_or(|r| r.open && (!plan_drill(sq, sim) || sq.outdoors(sim, &[edge.frame.inside(LOOK_DEPTH)])[0]))
}

/// Each of `slots` with where he stands
fn stood_at(sim: &Sim, slots: &[usize]) -> Vec<(usize, V3)> {
    slots.iter().map(|&s| (s, sim.players[s].player.pos)).collect()
}

/// par+: rainbow_ai
/// The stack as laid, or where no place could be found for anyone, the men where they stand, but
/// for one in the doorway's funnel: they work the door and own the opening from there
fn stack_or_stood(laid: Vec<(usize, V3)>, stood: &[(usize, V3)], d: &Doorway) -> Vec<(usize, V3)> {
    if !laid.is_empty() {
        return laid;
    }
    stood.iter().filter(|x| !in_funnel(d, x.1, HIT_RADIUS) || d.depth(x.1) < -FUNNEL_OUT).copied().collect()
}

/// par+: rainbow_ai
/// The first doorway the way from `feet` through `points` (the plan's) goes into, within the
/// distance an entry begins at: the way planner is not asked for legs as short as a plan's
pub(super) fn doorway_ahead(rooms: &Rooms, feet: V3, points: &[V3]) -> Option<u32> {
    let mut from = feet;
    let mut walked = 0.0;
    for &to in points {
        let through = rooms.edges.iter().enumerate().filter_map(|(i, e)| {
            let (a, b) = (e.frame.depth(from), e.frame.depth(to));
            if a >= 0.0 || b < 0.0 {
                return None;
            }
            let t = a / (a - b);
            let at = [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t, from[2] + (to[2] - from[2]) * t];
            let inside = e.frame.across(at).abs() <= e.frame.width * 0.5 && (at[1] - e.frame.centre[1]).abs() < crate::net::tactics::FLOOR;
            (inside && flat(feet, at) <= ENTRY_NEAR).then_some((t, i as u32))
        });
        if let Some((_, i)) = through.min_by(|a, b| a.0.total_cmp(&b.0)) {
            return Some(i);
        }
        walked += flat(from, to);
        if walked > ENTRY_NEAR {
            break;
        }
        from = to;
    }
    None
}

/// Whether a family goes in
fn enters(f: Family) -> bool {
    matches!(f, Family::Dynamic | Family::ThresholdThenDynamic | Family::ThresholdThenLimited | Family::Limited)
}

/// Whether a family looks first
fn looks(f: Family) -> bool {
    matches!(f, Family::ThresholdOnly | Family::ThresholdThenDynamic | Family::ThresholdThenLimited)
}

/// A plan that goes in, after the player's go: every man that is in it enters, first to fourth
fn going_in(plan: &EntryPlan) -> EntryPlan {
    let roles = (0..plan.roles.len()).map(|i| [EntryRole::First, EntryRole::Second, EntryRole::Third, EntryRole::Fourth].get(i).copied().unwrap_or(EntryRole::Hold)).collect();
    EntryPlan { family: Family::Dynamic, roles, call_for_help: false, ..plan.clone() }
}

fn new_entry(edge: u32, e: &DoorEdge, plan: EntryPlan, step: EntryStep, why: Why, now: f32, order: Order) -> Entry {
    Entry {
        edge, plan, step, began: now, step_began: now, why, frame: e.frame, room: e.room, traces: e.traces, door: e.doors.first().copied(), aimer: None, opening: 0.0,
        stack: Vec::new(), inside: Vec::new(), flow_at: None, thrower: None, thrown_seen: false, blast: None, all_in: None, unplaced: Vec::new(), no_spot: false, clear_said: Vec::new(), order,
        crack_failed: false, aim_since: now, cover: None, cover_at: now, by_route: false, of_search: false, passed_over: false, breach: false, swinging: false, party: Vec::new(), at: Vec::new(), led: false, born: now, timed: false,
    }
}

/// The member of `stack` nearest the leaf of `door` (or the doorway's middle)
fn nearest(stack: &[(usize, V3)], at: V3) -> Option<usize> {
    stack.iter().min_by(|a, b| flat(a.1, at).total_cmp(&flat(b.1, at))).map(|s| s.0)
}

fn set_step(e: &mut Entry, log: &mut Vec<(f32, u32, EntryStep)>, step: EntryStep, now: f32) {
    e.step = step;
    e.step_began = now;
    log.push((now, e.edge, step));
}

/// The team's entry planner this tick, before the members' legs are chosen: an entry begun when
/// something calls for one, the one under way taken on a step, and the spots it puts the members at
pub(super) fn step(sq: &mut Squad, sim: &Sim) {
    let now = sim.time;
    let Some(maps) = sq.tactical.as_ref().map(|t| t.maps.clone()) else { return };
    let Some(st) = sq.elite.as_mut() else { return };
    let human = st.human;
    let mut es = std::mem::take(&mut st.team.entry);
    // A search does its own doors, unless its entries are this planner's (`searchentry`); the
    // player's hold ends an entry; an order he gave since it began does too
    let shut_out = sq.team.search.is_some() && !sq.switches.searchentry;
    let changed = es.running.as_ref().is_some_and(|e| match e.why {
        Why::Stack => !matches!((e.order, sq.order), (Order::Stack { door: a, .. }, Order::Stack { door: b, .. }) if a == b),
        Why::Route => matches!(sq.order, Order::Hold) || std::mem::discriminant(&e.order) != std::mem::discriminant(&sq.order) || plan_waits(sq) || (e.by_route && !sq.switches.routeentry) || gone(sq, sim, human, &e.frame),
        Why::Order => matches!(sq.order, Order::Hold),
        Why::Search => matches!(sq.order, Order::Hold) || sq.team.search.is_none() || !sq.switches.searchentry,
    });
    if shut_out || changed {
        es.running = None;
    }
    if es.ended_order.as_ref().is_some_and(|o| sq.team.room_step().is_none_or(|r| r.step != *o)) {
        es.ended_order = None;
    }
    if !shut_out && sq.order != Order::Hold && es.running.is_none() {
        es.running = begin(sq, sim, &maps.rooms, &es, human);
        if let Some(e) = &es.running {
            es.log.push((now, e.edge, e.step));
            sq.note_team(sim, "Entry", "info", format!("entry at edge {} ({:?}, {:?}) begins with {:?}", e.edge, e.why, e.plan.family, e.step));
        }
    }
    es.head_was = head_player(sq, sim, human).map(|p| p.player.pos);
    if let Some(mut e) = es.running.take() {
        let was = e.step;
        advance(sq, sim, &maps.rooms, &mut e, &mut es.log);
        // How long the first man through took: seen short of the doorway after his release, then
        // past it between its jambs
        if !e.timed && matches!(e.step, EntryStep::Flow | EntryStep::Dominate) {
            for (n, &(slot, ..)) in e.inside.clone().iter().enumerate() {
                if !e.released(n, now) {
                    continue;
                }
                let feet = sim.players[slot].player.pos;
                match e.at.iter_mut().find(|x| x.0 == slot) {
                    Some(x) => {
                        e.timed |= passed(x.1, feet, &e.frame);
                        x.1 = feet;
                    }
                    None => e.at.push((slot, feet)),
                }
            }
            if e.timed {
                es.through.push(now - e.born);
            }
        }
        // par+: rainbow_ai
        // A man down at the doorway of a plan's walk: nobody follows him through it, and the plan
        // goes round it for as long as a search keeps off such a doorway
        if e.by_route && e.step != EntryStep::Done && man_down(sim, &e) {
            es.deadly.push((e.edge, now));
            es.done.push(e.edge);
            sq.note_team(sim, "Entry", "info", format!("entry at edge {}: a man down at the doorway, which is left", e.edge));
        } else if e.step == EntryStep::Done {
            if human == usize::MAX && was == EntryStep::Dominate && e.all_in.is_some() && !sq.switches.clearwait {
                sq.elite_room_clear(sim, e.room, e.inside.iter().map(|s| s.0));
            }
            let crossed = crossed_into(&e.inside.iter().filter(|s| alive(sim, s.0)).map(|s| e.frame.depth(sim.players[s.0].player.pos)).collect::<Vec<_>>());
            if matches!(e.why, Why::Route | Why::Search) && !es.done.contains(&e.edge) {
                es.done.push(e.edge);
            }
            // A breach takes every man through: with a living one still outside it is not done
            let outside: Vec<usize> = sq.members.iter().map(|m| m.slot)
                .filter(|&s| e.breach && alive(sim, s) && (s != human || sq.observing) && (e.unplaced.contains(&s) || e.frame.depth(sim.players[s].player.pos) <= 0.0))
                .collect();
            // Only a room the men went into is held, and only for a player
            if e.breach && outside.is_empty() && e.all_in.is_some() && crossed && human != usize::MAX && !sq.observing {
                sq.hold_room(sim, e.inside.iter().map(|&(slot, at, face)| Spot { slot, at, face, pitch: false }).collect(), e.frame, e.room);
            }
            if e.why == Why::Order {
                es.ended_order = sq.team.room_step().filter(|r| r.order).map(|r| r.step);
            }
            if let Some(st) = sq.elite.as_mut() {
                if !st.team.moving.looked_into.contains(&e.room) {
                    st.team.moving.looked_into.push(e.room);
                }
            }
            // A stack order is carried out: the team follows again
            if e.why == Why::Stack && matches!(sq.order, Order::Stack { .. }) {
                sq.order = Order::Follow;
            }
            if !e.unplaced.is_empty() {
                sq.note_team(sim, "Entry", "info", format!("entry at edge {}: no place in the room for slots {:?}", e.edge, e.unplaced));
            }
            if e.no_spot {
                sq.note_team(sim, "Entry", "skipped", format!("entry at edge {} called off: no place in the room for anyone", e.edge));
            } else if !outside.is_empty() {
                sq.note_team(sim, "Entry", "skipped", format!("entry at edge {} ended after {:.1} s with slots {outside:?} still outside", e.edge, now - e.began));
            } else {
                sq.note_team(sim, "Entry", "done", format!("entry at edge {} done after {:.1} s", e.edge, now - e.began));
            }
        } else {
            es.running = Some(e);
        }
    }
    let kept = es.deadly.len();
    es.deadly.retain(|d| sq.switches.routeentry && now - d.1 < super::super::search::DOOR_FEAR);
    let let_go = es.deadly.len() < kept;
    // (a team that keeps to the player, or sent by his order to walk, goes where he says)
    let deadly: Vec<&DoorEdge> = es.deadly.iter().filter_map(|d| maps.rooms.edges.get(d.0 as usize)).collect();
    let keep: Vec<_> = if !sq.team.follow && !sq.team.player_sent() && sq.team.search.is_none() { deadly.iter().map(|d| d.frame).collect() } else { Vec::new() };
    for m in &mut sq.members {
        m.keep_off.clone_from(&keep);
    }
    if sq.team.search.is_none() && (es.barring || !es.deadly.is_empty()) {
        let portals: Vec<usize> = deadly.iter().filter_map(|d| d.portal).collect();
        let mut barred = vec![false; portals.iter().map(|p| p + 1).max().unwrap_or(0)];
        for p in portals {
            barred[p] = true;
        }
        for n in sq.members.iter_mut().filter_map(|m| m.nav.as_mut()) {
            n.bar(&barred);
        }
        es.barring = !es.deadly.is_empty();
    }
    if let_go {
        sq.members.iter_mut().for_each(look_afresh);
    }
    // The team holds for the clear calls while its entry stands in Dominate under the rule
    es.clear_wait = sq.switches.clearwait && human == usize::MAX && es.running.as_ref().is_some_and(|e| e.step == EntryStep::Dominate && e.all_in.is_some());
    if let Some(st) = sq.elite.as_mut() {
        st.team.entry = es;
    }
}

/// par+: rainbow_ai
/// Ours: a door's entry of the team's own is not for a file whose head is farther than this from the
/// doorway (units): as far as the team already counts a man left behind
const ENTRY_LEFT: f32 = 600.0;

/// par+: rainbow_ai
/// Ours: the player moves away from a doorway when a tick takes him this much farther from it
/// (units): about 60 a second, under a walk
const AWAY_STEP: f32 = 1.0;

/// The player as the head of the file: alive, and not the watched man of a team the AI leads
fn head_player<'a>(sq: &Squad, sim: &'a Sim, human: usize) -> Option<&'a crate::sim::PlayerState> {
    sim.players.get(human).filter(|p| !sq.observing && p.active && p.respawn_at.is_none() && p.hp > 0.0)
}

/// par+: rainbow_ai
/// Whether the one a following file follows has left the doorway `f` behind: the player through or
/// past it, or far from it; an AI leader far from it (he is the point of his own entry, so going
/// through it is the entry)
fn gone(sq: &Squad, sim: &Sim, human: usize, f: &Doorway) -> bool {
    let follows = sq.order == Order::Follow && (sq.team.follow || sq.team.current().is_none()) && sq.team.search.is_none();
    if !follows {
        return false;
    }
    match head_player(sq, sim, human) {
        Some(p) => f.depth(p.player.pos) > 0.0 || flat(p.player.pos, f.centre) > ENTRY_LEFT,
        None => sq.members.iter().find(|m| alive(sim, m.slot)).is_some_and(|m| flat(sim.players[m.slot].player.pos, f.centre) > ENTRY_LEFT),
    }
}

/// par+: rainbow_ai
/// A searching team hands doorway `portal` to the planner: whether an entry began
pub(super) fn ask(sq: &mut Squad, sim: &Sim, portal: u32, door: Option<usize>) -> bool {
    if !sq.switches.searchentry || !sq.switches.entries || sq.order == Order::Hold {
        return false;
    }
    let Some(entry) = asked(sq, sim, portal, door) else { return false };
    let Some(st) = sq.elite.as_mut() else { return false };
    st.team.entry.log.push((sim.time, entry.edge, entry.step));
    let (edge, family, step) = (entry.edge, entry.plan.family, entry.step);
    st.team.entry.running = Some(entry);
    sq.note_team(sim, "Entry", "info", format!("entry at edge {edge} (Search, {family:?}) begins with {step:?}"));
    true
}

/// The entry `ask` would begin, if the planner has one for that doorway
fn asked(sq: &Squad, sim: &Sim, portal: u32, door: Option<usize>) -> Option<Entry> {
    let rooms = &sq.tactical.as_ref()?.maps.rooms;
    let st = sq.elite.as_ref()?;
    let (es, human) = (&st.team.entry, st.human);
    if es.running.is_some() {
        return None;
    }
    let up: Vec<usize> = sq.members.iter().map(|m| m.slot).filter(|&s| alive(sim, s)).collect();
    let feet = sim.players[*up.first()?].player.pos;
    // The doorway's edge from the side the point man stands on
    let (i, edge) = rooms
        .edges
        .iter()
        .enumerate()
        .filter(|(_, e)| e.portal == Some(portal as usize) && door.is_none_or(|d| e.doors.contains(&d)) && e.frame.depth(feet) < 0.0)
        .min_by(|a, b| flat(feet, a.1.frame.centre).total_cmp(&flat(feet, b.1.frame.centre)))
        .map(|(i, e)| (i as u32, e))?;
    let player_in = sim.players.get(human).filter(|p| p.active).is_some_and(|p| sim.standing_rooms(p.player.pos, None).0.contains(&edge.room));
    // As near as the search itself stops to work a doorway
    if flat(feet, edge.frame.centre) > super::super::team::room::DOORWAY_NEAR || player_in || walks_through(sq, sim, rooms, edge) || st.team.moving.looked_into.contains(&edge.room) || es.done.contains(&i) {
        return None;
    }
    let (plan, up, _) = plan_for(sq, sim, rooms, edge, sq.team.speed, &Gear { flash: false, frag: false, breach: false }, human);
    let shut = door.is_some_and(|d| counts_shut(&sim.door_states[d]));
    // A shut door the plan would only look through stays the search's to open
    if plan.family == Family::Hallway || (shut && !enters(plan.family)) {
        return None;
    }
    let first = if plan.family == Family::Dynamic && !shut { EntryStep::Flow } else { EntryStep::Stack };
    let human_second = rules::human_second(sim.players.get(human).filter(|p| p.active && p.hp > 0.0).map(|p| flat(p.player.pos, edge.frame.centre)));
    let mut e = new_entry(i, edge, plan, first, Why::Search, sim.time, sq.order);
    e.door = door;
    if first == EntryStep::Stack {
        e.stack = stack_or_stood(stack_layout(sim, edge, &e.plan, &up), &stood_at(sim, &up), &edge.frame);
    } else {
        e.inside = entrants(sim, sq.tactical.as_ref().map(|t| &t.nav.grid), edge, &e.plan, &up, human_second);
    }
    Some(e)
}

/// A doorway has been let go: a way being looked for was asked for with it barred, and its
/// answer of no way must not give the man's point up
fn look_afresh(m: &mut super::super::Member) {
    if let Some(n) = m.nav.as_mut() {
        n.interrupt();
    }
    (m.pursuit, m.path_wait, m.blocked_since) = (None, 0.0, None);
}

/// Every doorway kept off is let go: its part is switched off, or the elite brain
pub(super) fn lift(sq: &mut Squad) {
    for m in &mut sq.members {
        m.keep_off.clear();
    }
    let Some(es) = sq.elite.as_mut().map(|st| &mut st.team.entry) else { return };
    es.deadly.clear();
    es.clear_wait = false;
    if std::mem::take(&mut es.barring) {
        for n in sq.members.iter_mut().filter_map(|m| m.nav.as_mut()) {
            n.bar(&[]);
        }
        sq.members.iter_mut().for_each(look_afresh);
    }
}

/// Whether the team's step is one it does not walk by: a wait or a post
fn plan_waits(sq: &Squad) -> bool {
    sq.team.current().is_some_and(|s| !matches!(s, Step::MoveTo { .. } | Step::Mode(_) | Step::Speed(_)))
}

/// An entry to begin this tick, if anything calls for one
fn begin(sq: &Squad, sim: &Sim, rooms: &Rooms, es: &EntryState, human: usize) -> Option<Entry> {
    let now = sim.time;
    let up: Vec<usize> = sq.members.iter().map(|m| m.slot).filter(|&s| alive(sim, s)).collect();
    let &lead = up.first()?;
    let feet = sim.players[lead].player.pos;
    // A room order of the player's: its bang
    if let Some(rs) = sq.team.room_step().filter(|r| r.order) {
        if es.ended_order.as_ref() == Some(&rs.step) {
            return None;
        }
        let d = rs.doorway?;
        let i = edge_of_doorway(rooms, &d, &rs.doors)?;
        let edge = &rooms.edges[i as usize];
        let gear = match rs.step {
            Step::GrenadeRoom { grenade: Grenade::Flashbang, .. } => Gear { flash: true, frag: false, breach: false },
            Step::GrenadeRoom { .. } => Gear { flash: false, frag: true, breach: false },
            _ => Gear { flash: false, frag: false, breach: true },
        };
        let (plan, _, _) = plan_for(sq, sim, rooms, edge, RoeSpeed::Blitz, &gear, human);
        let mut e = new_entry(i, edge, plan, EntryStep::Bang, Why::Order, now, sq.order);
        e.thrower = rs.thrower;
        e.breach = matches!(rs.step, Step::BreachDoor { .. });
        e.door = rs.doors.first().copied();
        e.of_search = sq.step_is_searchs();
        return Some(e);
    }
    if sq.team.room_step().is_some() {
        return None;
    }
    // A stack order, once the first is at the door
    if let Order::Stack { door, reached: true, .. } = sq.order {
        let i = edge_of_door(rooms, door, feet)?;
        let edge = &rooms.edges[i as usize];
        let (plan, up, _) = plan_for(sq, sim, rooms, edge, sq.team.speed, &Gear { flash: false, frag: false, breach: false }, human);
        let mut e = new_entry(i, edge, plan, EntryStep::Stack, Why::Stack, now, sq.order);
        e.door = Some(door);
        e.stack = stack_layout(sim, edge, &e.plan, &up);
        if sq.switches.routeentry {
            e.stack = stack_or_stood(e.stack, &stood_at(sim, &up), &edge.frame);
        }
        return Some(e);
    }
    // A searching team's doorways are handed over by its search (`ask`)
    if sq.team.search.is_some() {
        return None;
    }
    // par+: rainbow_ai
    // The player's Go is an order to walk, and the plan's own waits and posts come first
    if plan_waits(sq) || (sq.switches.routeentry && matches!(sq.order, Order::Go { .. }) && sq.team.player_sent()) {
        return None;
    }
    // With a hostage about no leg of the plan is drilled, however its doorway was found
    if sq.switches.routeentry && super::super::search_run::hostages_possible(sim) {
        return None;
    }
    // A doorway of the point man's way into a room no one has looked into
    let st = sq.elite.as_ref()?;
    let tm = &st.team.moving;
    let i = match tm.edges.iter().flatten().next() {
        Some(&first) => {
            let way = rooms.edges.get(first as usize)?;
            // The way's doorway, from the side the point man stands on: the edge into the room ahead
            rooms
                .edges
                .iter()
                .enumerate()
                .filter(|(_, e)| e.portal == way.portal && e.doors == way.doors && flat(e.frame.centre, way.frame.centre) < 1.0)
                .min_by(|a, b| a.1.frame.depth(feet).total_cmp(&b.1.frame.depth(feet)))
                .map(|(k, _)| k as u32)?
        }
        // par+: rainbow_ai
        // A plan's short leg: the doorway it goes through, with men enough to enter by the drill
        None if plan_drill(sq, sim) && up.len() >= 2 => doorway_ahead(rooms, feet, &sq.points_ahead())?,
        None => return None,
    };
    let edge = &rooms.edges[i as usize];
    let player_in = sim.players.get(human).filter(|p| p.active).is_some_and(|p| sim.standing_rooms(p.player.pos, None).0.contains(&edge.room));
    let near = flat(feet, edge.frame.centre) <= ENTRY_NEAR && edge.frame.depth(feet) < 0.0;
    let open_ground = walks_through(sq, sim, rooms, edge);
    // Nor for a doorway the one they follow has left behind, or is walking away from
    let f = &edge.frame;
    let walks_off = sq.order == Order::Follow && head_player(sq, sim, human).zip(es.head_was).is_some_and(|(p, was)| flat(p.player.pos, f.centre) > flat(was, f.centre) + AWAY_STEP);
    if !near || player_in || open_ground || tm.looked_into.contains(&edge.room) || es.done.contains(&i) || gone(sq, sim, human, f) || walks_off {
        return None;
    }
    // A route's entry throws nothing: no one ordered a grenade
    let (plan, up, _) = plan_for(sq, sim, rooms, edge, sq.team.speed, &Gear { flash: false, frag: false, breach: false }, human);
    if plan.family == Family::Hallway {
        return None;
    }
    let first = if plan.family == Family::Dynamic { EntryStep::Flow } else { EntryStep::Stack };
    let human_second = rules::human_second(sim.players.get(human).filter(|p| p.active && p.hp > 0.0).map(|p| flat(p.player.pos, edge.frame.centre)));
    let mut e = new_entry(i, edge, plan, first, Why::Route, now, sq.order);
    e.by_route = sq.switches.routeentry;
    if first == EntryStep::Stack {
        e.stack = stack_layout(sim, edge, &e.plan, &up);
        if sq.switches.routeentry {
            e.stack = stack_or_stood(e.stack, &stood_at(sim, &up), &edge.frame);
        }
    } else {
        e.inside = entrants(sim, sq.tactical.as_ref().map(|t| &t.nav.grid), edge, &e.plan, &up, human_second);
    }
    Some(e)
}

/// The door of the entry, if it has one, as it stands: shut, and open enough to go through
fn door_state(sim: &Sim, e: &Entry) -> (bool, bool) {
    match e.door {
        Some(d) => {
            let s = &sim.door_states[d];
            let blown = sim.gadgets.blown.contains(&d);
            (counts_shut(s) && !blown, blown || s.open >= OPEN_ENOUGH)
        }
        None => (false, true),
    }
}

/// The member who works the door: the one at the stack nearest its leaf
fn pick_aimer(sim: &Sim, e: &mut Entry) {
    if e.aimer.is_none_or(|a| !alive(sim, a)) {
        let at = e.door.map_or(e.frame.centre, |d| sim.doors[d].center(0.0));
        // The owner of the opening works the door only when no one else can
        let others: Vec<(usize, V3)> = e.stack.iter().filter(|x| Some(x.0) != e.cover).copied().collect();
        let pool = if others.is_empty() { &e.stack } else { &others };
        let clear: Vec<(usize, V3)> = pool.iter().filter(|x| flat(x.1, e.frame.centre) >= AIM_OFF).copied().collect();
        e.aimer = nearest(if clear.is_empty() { pool } else { &clear }, at);
        e.aim_since = sim.time;
    }
}

/// The man at the door that has not come to its opening in `DOOR_WAIT` hands it to the next
/// nearest of the stack
fn hand_on_door(sim: &Sim, e: &mut Entry) {
    let (Some(d), Some(a)) = (e.door, e.aimer) else { return };
    // His time counts from the end of his arm's motion at the door (`Sim::operating_door`)
    if sim.door_busy(a) {
        e.aim_since = sim.time;
        return;
    }
    let s = &sim.door_states[d];
    let done = (s.open - e.opening).abs() <= AT_AIM || (e.opening >= 1.0 && s.open >= OPEN_ENOUGH);
    if done || sim.time - e.aim_since < DOOR_WAIT {
        return;
    }
    let at = sim.doors[d].center(0.0);
    let mut others: Vec<(usize, V3)> = e.stack.iter().filter(|x| x.0 != a && alive(sim, x.0)).copied().collect();
    others.sort_by(|x, y| flat(x.1, at).total_cmp(&flat(y.1, at)));
    if let Some(&(next, _)) = others.first() {
        e.aimer = Some(next);
    }
    e.aim_since = sim.time;
}

/// Par+ rainbow_ai: the man who owns the opening. He is the best placed of the stack: one not at
/// the leaf, with a clear line into the room from his spot, then the nearest the doorway, never
/// the man who is to throw, never the player. He keeps it until he is in; one who is hit, down,
/// taken over by the player or still outside `LEAD_WAIT` after the flow began hands it to the next
/// best (for being slow only once an entry). The man at the leaf takes it only when no one else can, and the leaf then passes on. A
/// team of one owns it and works the door too; in a pair the other works the door (`pick_aimer`),
/// and throws.
fn hold_opening(sq: &Squad, sim: &Sim, e: &mut Entry, up: &[usize], human: usize) {
    let flowing = matches!(e.step, EntryStep::Flow | EntryStep::Dominate) && e.flow_at.is_some();
    e.led |= flowing && e.cover.is_some_and(|c| sim.players.get(c).is_some_and(|p| e.frame.depth(p.player.pos) > 0.0));
    if e.led || e.step == EntryStep::Dominate {
        return;
    }
    // Once only: each new owner starts the flow's count again, so one after another would hold the rest outside for ever
    let stalled = !e.passed_over && e.flow_at.is_some_and(|t| sim.time - t > LEAD_WAIT);
    let observing = sq.observing;
    let fit = |s: usize| alive(sim, s) && Some(s) != e.thrower && (s != human || observing);
    let hit = |s: usize| sq.members.iter().any(|m| m.slot == s && m.hurt_at > e.cover_at);
    let now_is = e.cover.filter(|&c| fit(c));
    if now_is.is_some_and(|c| !hit(c) && !stalled) {
        return;
    }
    // Where each stands in the stack; before a room order's bang, where he is now
    let stood: Vec<(usize, V3)> = if e.stack.is_empty() { up.iter().map(|&s| (s, sim.players[s].player.pos)).collect() } else { e.stack.clone() };
    let chest = sim.world.params().body_height(false) * crate::sim::tactical::rooms::CHEST;
    let gap = e.frame.inside(LOOK_DEPTH);
    let gap = [gap[0], gap[1] + chest, gap[2]];
    let best = stood
        .iter()
        .filter(|x| fit(x.0) && Some(x.0) != e.cover)
        .map(|&(s, at)| ((Some(s) == e.aimer, !sim.sees_clear([at[0], at[1] + sim.world.params().eye_height, at[2]], gap)), flat(at, e.frame.centre), s))
        .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map(|x| x.2);
    let next = best.or(now_is);
    if next != e.cover {
        e.passed_over |= stalled;
        e.cover = next;
        e.cover_at = sim.time;
        // The door passes off the new owner
        if e.aimer.is_some() && e.aimer == next {
            e.aimer = None;
        }
    }
}

/// par+: rainbow_ai
/// A breach takes every man through: one the plan has no point for gets the next best place past the doorway. One there
/// is no place for is returned
fn behind_them(sim: &Sim, f: &Doorway, room: u32, deep: f32, inside: &mut Vec<(usize, V3, V3)>, up: &[usize]) -> Vec<usize> {
    let mut left = Vec::new();
    for &slot in up {
        if inside.iter().any(|i| i.0 == slot) {
            continue;
        }
        let taken: Vec<V3> = inside.iter().map(|i| i.1).collect();
        match next_spot(sim, f, room, &taken) {
            Some(at) => inside.push((slot, at, f.inside(deep))),
            None => left.push(slot),
        }
    }
    left
}

/// From the stack (the look, the hold or the peek done): the door opened wide, and the flow
#[allow(clippy::too_many_arguments)]
fn to_flow(sim: &Sim, grid: Option<&Grid>, e: &mut Entry, log: &mut Vec<(f32, u32, EntryStep)>, rooms: &Rooms, up: &[usize], human_second: bool) {
    let now = sim.time;
    if e.door.is_some() && !door_state(sim, e).1 {
        pick_aimer(sim, e);
        e.opening = 1.0;
        e.aim_since = now;
    }
    if e.breach {
        e.plan = going_in(&e.plan);
    }
    e.inside = led_by(sim, grid, &rooms.edges[e.edge as usize], &e.plan, up, human_second, e.cover);
    if e.breach {
        e.unplaced = behind_them(sim, &e.frame, e.room, e.traces.deep, &mut e.inside, up);
    }
    // No place for anyone: the entry is called off, not finished
    e.no_spot = e.inside.is_empty() && !up.is_empty();
    set_step(e, log, if e.no_spot { EntryStep::Done } else { EntryStep::Flow }, now);
}

/// One tick of the entry `e`
fn advance(sq: &mut Squad, sim: &Sim, rooms: &Rooms, e: &mut Entry, log: &mut Vec<(f32, u32, EntryStep)>) {
    let now = sim.time;
    let grid = sq.tactical.as_ref().map(|t| t.nav.clone());
    let human = sq.elite.as_ref().map_or(usize::MAX, |s| s.human);
    // A man the player has taken over is the player's: no entry waits for him
    let taken = |s: usize| s == human && !sq.observing;
    let up: Vec<usize> = sq.members.iter().map(|m| m.slot).filter(|&s| alive(sim, s) && !taken(s)).collect();
    e.inside.retain(|i| !taken(i.0));
    e.stack.retain(|x| !taken(x.0));
    e.aimer = e.aimer.filter(|&a| !taken(a));
    let near = sim.players.get(human).filter(|p| p.active && p.hp > 0.0);
    // In a breach he holds that place only if he goes in with them: in the doorway's funnel or past it
    let goes = |p: &crate::sim::PlayerState| !e.breach || e.frame.depth(p.player.pos) > 0.0 || in_funnel(&e.frame, p.player.pos, HIT_RADIUS);
    let human_second = rules::human_second(near.map(|p| flat(p.player.pos, e.frame.centre))) && near.is_some_and(goes);
    // Par+ rainbow_ai: one man of the stack owns the opening (`hold_opening`)
    if sq.switches.coverlead && (!e.stack.is_empty() || e.step == EntryStep::Bang || sq.switches.routeentry) {
        let was = e.cover;
        hold_opening(sq, sim, e, &up, human);
        // A new owner before the first is in goes in first, and the flow counts from him
        if e.cover != was && e.step == EntryStep::Flow {
            e.flow_at = e.flow_at.map(|_| now);
            e.inside = led_by(sim, grid.as_deref().map(|n| &n.grid), &rooms.edges[e.edge as usize], &e.plan, &up, human_second, e.cover);
            if e.breach {
                e.unplaced = behind_them(sim, &e.frame, e.room, e.traces.deep, &mut e.inside, &up);
            }
        }
    }
    if e.party.is_empty() {
        e.party = sq.members.iter().map(|m| m.slot).filter(|&s| alive(sim, s)).collect();
    }
    if e.step == EntryStep::Crack && opened_wider(sim, e) {
        e.aimer = None;
        set_step(e, log, EntryStep::Look, now);
    }
    let age = now - e.step_began;
    let (shut, open) = door_state(sim, e);
    // A door still being worked whose hand is down or was taken for the opening gets another
    if e.step == EntryStep::Crack || (e.step == EntryStep::Flow && e.opening >= 1.0 && !open) || (e.step == EntryStep::Bang && e.thrown_seen && !open) {
        if e.door.is_some() {
            pick_aimer(sim, e);
        }
    }
    let locked = e.door.is_some_and(|d| sim.gadgets.locked.contains(&d));
    let code_since = |since: f32| sq.go_codes.iter().any(|&c| c >= since);
    // The limit: the time held for a go, and the original step's own time before the bang, are not counted
    if entry_limit_applies(e.step, sq.switches.clearwait && human == usize::MAX) && now - e.began > ENTRY_LIMIT {
        sq.note_team(sim, "Entry", "info", format!("entry at edge {} ended at its {ENTRY_LIMIT:.0} s limit in {:?}", e.edge, e.step));
        set_step(e, log, EntryStep::Done, now);
        return;
    }
    match e.step {
        EntryStep::Stack => {
            let there = e.stack.iter().filter(|s| alive(sim, s.0)).all(|s| flat(sim.players[s.0].player.pos, s.1) <= super::super::team::SPOT_ARRIVE + 8.0);
            if there || age > STACK_WAIT {
                if shut && !locked && (looks(e.plan.family) || e.why == Why::Stack) {
                    pick_aimer(sim, e);
                    e.opening = e.door.map_or(1.0, |d| crack_amount(&sim.doors[d]));
                    e.aim_since = now;
                    set_step(e, log, EntryStep::Crack, now);
                } else if locked && e.why != Why::Stack {
                    set_step(e, log, EntryStep::Done, now);
                } else if looks(e.plan.family) || e.why == Why::Stack {
                    set_step(e, log, EntryStep::Look, now);
                } else {
                    to_flow(sim, grid.as_deref().map(|n| &n.grid), e, log, rooms, &up, human_second);
                }
            }
        }
        EntryStep::Crack => {
            hand_on_door(sim, e);
            // The crack's time likewise counts from the end of his motion
            if e.aimer.is_some_and(|a| sim.door_busy(a)) {
                e.step_began = now;
            }
            let age = now - e.step_began;
            let set = e.door.is_none_or(|d| (sim.door_states[d].open - e.opening).abs() <= AT_AIM);
            // His time counts from when he is at his place, or once the walk there is past its own
            let there = e.stack.iter().find(|x| Some(x.0) == e.aimer).is_none_or(|x| flat(sim.players[x.0].player.pos, x.1) <= super::super::team::SPOT_ARRIVE + 8.0);
            let late = age > CRACK_WAIT && (there || age > CRACK_WAIT + STACK_WAIT);
            if set || (late && !shut) {
                // A leaf left a little open is looked through as it stands
                set_step(e, log, EntryStep::Look, now);
            } else if late {
                // It would not open: a stack holds for the player's word, a route gives it up
                e.aimer = None;
                let next = if e.why == Why::Stack { EntryStep::Hold } else { EntryStep::Done };
                set_step(e, log, next, now);
            }
        }
        EntryStep::Look => {
            if age >= CRACK_LOOK {
                if let Some(st) = sq.elite.as_mut() {
                    if !st.team.moving.looked_into.contains(&e.room) {
                        st.team.moving.looked_into.push(e.room);
                    }
                }
                if e.why == Why::Stack || (e.plan.call_for_help && e.why != Why::Search) {
                    set_step(e, log, EntryStep::Hold, now);
                } else if !enters(e.plan.family) {
                    set_step(e, log, EntryStep::Done, now);
                } else {
                    to_flow(sim, grid.as_deref().map(|n| &n.grid), e, log, rooms, &up, human_second);
                }
            }
        }
        EntryStep::Hold => {
            // The next go code after the hold began sends the team in, with a peek first. A
            // route's hold, which no one ordered, lasts the entry's limit.
            if code_since(e.step_began) {
                e.plan = going_in(&e.plan);
                e.began = now;
                set_step(e, log, EntryStep::Peek, now);
            } else if e.why == Why::Route && now - e.began > ENTRY_LIMIT {
                set_step(e, log, EntryStep::Done, now);
            }
        }
        EntryStep::Peek => {
            if age >= PEEK_FOR {
                to_flow(sim, grid.as_deref().map(|n| &n.grid), e, log, rooms, &up, human_second);
            }
        }
        EntryStep::Bang => {
            let rs = sq.team.room_step().filter(|r| r.order);
            // Until the grenade is away the throw may pass to another: the one before is down, or the step began again
            if !e.thrown_seen
                && let Some(t) = rs.as_ref().and_then(|r| r.thrower)
            {
                e.thrower = Some(t);
            }
            if let Some(t) = e.thrower {
                if sim.thrown.iter().any(|g| g.owner == t) {
                    if !e.thrown_seen && e.door.is_some() && !open {
                        // The grenade is away: the door is swung wide while it flies, so that the
                        // team goes in on the bang; the man at the door is the nearest of the stack
                        // who is not the thrower
                        e.stack = up.iter().filter(|&&s| s != t || (e.cover.is_some() && up.len() == 2)).map(|&s| (s, sim.players[s].player.pos)).collect();
                        e.aimer = None;
                        pick_aimer(sim, e);
                        e.opening = 1.0;
                        e.aim_since = now;
                    }
                    e.thrown_seen = true;
                } else if e.thrown_seen && e.blast.is_none() {
                    e.blast = Some(now);
                }
            }
            if e.thrown_seen {
                hand_on_door(sim, e);
            }
            let breach = rs.as_ref().is_some_and(|r| matches!(r.step, Step::BreachDoor { .. }));
            // A leaf ajar or on its way open is open for what comes next
            let ajar = e.door.is_some_and(|d| sim.door_states[d].open > AJAR || sim.door_states[d].opening);
            if e.blast.is_none() && (breach || rs.is_none()) && (e.door.is_some_and(|d| sim.gadgets.blown.contains(&d)) || (rs.is_none() && (!shut || ajar))) {
                e.blast = Some(now);
            }
            match e.blast {
                // Nobody goes in while another flashbang may still be thrown
                Some(b) if now >= b + BANG_GO && !sq.flash_may_follow(sim) => {
                    // Where each stands now is his place at the stack
                    e.stack = up.iter().map(|&s| (s, sim.players[s].player.pos)).collect();
                    e.began = b;
                    // A grenade order whose step ended with nothing thrown does not leave the team standing
                    // before an open door: they go in and clear the room
                    let called_off = rs.is_none() && !e.thrown_seen && !e.door.is_some_and(|d| sim.gadgets.blown.contains(&d));
                    if called_off && !enters(e.plan.family) {
                        e.plan = going_in(&e.plan);
                    }
                    if enters(e.plan.family) {
                        to_flow(sim, grid.as_deref().map(|n| &n.grid), e, log, rooms, &up, human_second);
                    } else {
                        set_step(e, log, EntryStep::Hold, now);
                    }
                }
                None if rs.is_none() => set_step(e, log, EntryStep::Done, now),
                _ => {}
            }
        }
        EntryStep::Flow => {
            hand_on_door(sim, e);
            if e.flow_at.is_none() && (open || e.stack.is_empty()) {
                e.flow_at = Some(now);
            }
            // At his point; or in the room past the funnel and stuck short of it (a point the
            // walk cannot quite reach): he holds where he is
            let there = |s: &(usize, V3, V3)| {
                let feet = sim.players[s.0].player.pos;
                let stuck = sq.members.iter().find(|m| m.slot == s.0).is_some_and(|m| m.stuck >= 1);
                !alive(sim, s.0) || flat(feet, s.1) <= super::super::team::SPOT_ARRIVE + 8.0 || (stuck && e.frame.depth(feet) > IN_PAST)
            };
            if e.flow_at.is_some() && e.inside.iter().all(there) {
                e.all_in = Some(now);
                set_step(e, log, EntryStep::Dominate, now);
            }
        }
        EntryStep::Dominate => {
            if age >= DOMINATE_HOLD {
                // The team holds for each man's clear call, or the classic limit, before it goes on
                // (`clearwait`; only a team the AI leads makes the call)
                let slots: Vec<usize> = e.inside.iter().map(|s| s.0).collect();
                let depths: Vec<f32> = slots.iter().filter(|&&s| alive(sim, s)).map(|&s| e.frame.depth(sim.players[s].player.pos)).collect();
                // No room is cleared without a crossing: with no one past the doorway the team goes on
                let waits = sq.switches.clearwait && human == usize::MAX && e.all_in.is_some() && crossed_into(&depths);
                if !waits || sq.elite_clear_calls(sim, e.room, &slots, &mut e.clear_said, age - DOMINATE_HOLD) {
                    set_step(e, log, EntryStep::Done, now);
                }
            }
        }
        EntryStep::Done => {}
    }
    to_leaf(sim, &rooms.edges[e.edge as usize], e);
    ask_again(sq, sim, e);
    place(sq, sim, e);
}

/// A way asked for while the leaf swings open can find its far end shut off by it, and a man
/// so refused stands a while before he asks again. Once the leaf has stopped, the men asked in
/// ask again at once
fn ask_again(sq: &mut Squad, sim: &Sim, e: &mut Entry) {
    let swinging = e.door.is_some_and(|d| sim.door_states[d].open < 1.0 && sim.door_states[d].heading_open());
    if std::mem::replace(&mut e.swinging, swinging) && !swinging && matches!(e.step, EntryStep::Flow | EntryStep::Dominate) {
        for m in sq.members.iter_mut().filter(|m| e.inside.iter().any(|i| i.0 == m.slot)) {
            m.path_wait = 0.0;
        }
    }
}

/// The spots the entry puts the members at this tick: the stack's until each man's turn to go in,
/// then his point inside. Before a room order's bang its own step places them.
fn place(sq: &mut Squad, sim: &Sim, e: &Entry) {
    let now = sim.time;
    if matches!(e.step, EntryStep::Bang | EntryStep::Done) {
        return;
    }
    let toward = [e.frame.centre[0], e.frame.centre[1] + 150.0, e.frame.centre[2]];
    let mut mine: Vec<Spot> = Vec::new();
    let flowing = matches!(e.step, EntryStep::Flow | EntryStep::Dominate);
    for (n, &(slot, at, face)) in e.inside.iter().enumerate() {
        let go = flowing && e.released(n, now);
        if go {
            // A point the walk grid does not hold has no way found to it: he is taken to it by the doorway, lined up in
            // front of the opening, then straight through
            let feet = sim.players[slot].player.pos;
            let off_grid = sq.tactical.as_ref().is_some_and(|t| !t.nav.grid.attached(&sim.world, at, &sim.standing_rooms(at, None).0));
            let at = if off_grid && e.frame.depth(feet) < HIT_RADIUS {
                let beside = e.frame.across(feet).abs() > e.frame.width * 0.5 - HIT_RADIUS;
                let by = e.frame.inside(if beside { -FUNNEL_OUT } else { IN_PAST + HIT_RADIUS });
                floor_spot(sim, by, e.frame.centre[1]).unwrap_or(at)
            } else {
                at
            };
            mine.push(Spot { slot, at, face, pitch: false });
        }
    }
    for &(slot, at) in &e.stack {
        if !mine.iter().any(|s| s.slot == slot) {
            mine.push(Spot { slot, at, face: toward, pitch: false });
        }
    }
    // One with no spot of the entry's who stands in the funnel steps back out of it, straight out
    // from the doorway
    if !e.stack.is_empty() {
        for m in &sq.members {
            let feet = sim.players[m.slot].player.pos;
            if mine.iter().any(|s| s.slot == m.slot) || !alive(sim, m.slot) || !in_funnel(&e.frame, feet, HIT_RADIUS) || e.frame.depth(feet) < -FUNNEL_OUT {
                continue;
            }
            let back = e.frame.inside(-(FUNNEL_OUT + HIT_RADIUS + FUNNEL_CLEAR));
            let back = [back[0] + e.frame.along[0] * e.frame.across(feet), back[1], back[2] + e.frame.along[2] * e.frame.across(feet)];
            if let Some(at) = floor_spot(sim, back, e.frame.centre[1]) {
                mine.push(Spot { slot: m.slot, at, face: toward, pitch: false });
            }
        }
    }
    mine.retain(|s| alive(sim, s.slot));
    sq.spots.retain(|s| !mine.iter().any(|m| m.slot == s.slot));
    // Ahead of the step's own, so that a member's own spot is the entry's
    let rest = std::mem::take(&mut sq.spots);
    sq.spots = mine;
    sq.spots.extend(rest);
}

/// Each member's decision for the entry, once the legs are chosen: the man at the door looks at
/// it and sets it moving, the near man looks through the gap and leans round the frame, the
/// entrants run, and those at their points face their sectors
pub(super) fn apply(sq: &mut Squad, sim: &Sim, decisions: &mut [Decision]) {
    let Some(st) = sq.elite.as_ref() else { return };
    let Some(e) = st.team.entry.running.as_ref() else { return };
    let now = sim.time;
    let index = |slot: usize| sq.members.iter().position(|m| m.slot == slot);
    let chest = sim.world.params().body_height(false) * crate::sim::tactical::rooms::CHEST;
    let gap = e.frame.inside(LOOK_DEPTH);
    let gap = [gap[0], gap[1] + chest, gap[2]];
    // The owner of the opening looks through it until he goes in, but for the moment his hands are
    // at the leaf
    let owner = e.cover.filter(|&c| !(e.aimer == Some(c) && matches!(e.step, EntryStep::Crack)));
    let near = owner.or_else(|| nearest(&e.stack, e.frame.centre));
    let waiting = match e.step {
        EntryStep::Stack | EntryStep::Crack | EntryStep::Bang => true,
        EntryStep::Flow => e.inside.iter().position(|i| Some(i.0) == e.cover).map_or(e.flow_at.is_none(), |n| !e.released(n, now)),
        _ => false,
    };
    if waiting && let Some(k) = owner.and_then(index) {
        decisions[k].look = Some(gap);
    }
    match e.step {
        EntryStep::Look | EntryStep::Hold => {
            if let Some(k) = near.and_then(index) {
                decisions[k].look = Some(gap);
            }
        }
        EntryStep::Peek => {
            if let Some(k) = near.and_then(index) {
                let eye = sim.eye(sq.members[k].slot);
                let facing = st.minds[k].gunner.facing().0;
                decisions[k].look = Some(gap);
                decisions[k].peek = if angle_between(facing, yaw_of(sub(gap, eye))) > 0.0 { -1 } else { 1 };
            }
        }
        EntryStep::Flow | EntryStep::Dominate => {
            let spots: Vec<(V3, V3)> = e.inside.iter().map(|s| (s.1, s.2)).collect();
            let arcs = sectors(&spots, &e.frame, &e.traces);
            for (n, &(slot, at, _)) in e.inside.iter().enumerate() {
                let Some(k) = index(slot) else { continue };
                let gone = e.released(n, now);
                if !gone {
                    continue;
                }
                let d = &mut decisions[k];
                // Through the funnel at a run, never crouched
                d.gait = crate::sim::characters::Gait::Run;
                d.crouch = false;
                let feet = sim.players[slot].player.pos;
                // Men are close behind him: no shot slows him before he is at his point
                d.must_run = flat(feet, at) > super::super::team::SPOT_ARRIVE + 8.0;
                if !d.must_run {
                    // At his point he faces the middle of his sector
                    if let Some(&(from, to)) = arcs.get(n) {
                        let mid = from + angle_between(from, to) * 0.5;
                        let eye = sim.eye(slot);
                        let dir = crate::net::bot::horizontal(mid);
                        d.look = Some([eye[0] + dir[0] * 1000.0, eye[1], eye[2] + dir[2] * 1000.0]);
                    }
                }
            }
        }
        _ => {}
    }
}

/// Whether `slot` has a part in the entry `e`, from its stack until its points are held
pub(super) fn has_part(e: &Entry, slot: usize) -> bool {
    e.step != EntryStep::Done && (e.stack.iter().any(|x| x.0 == slot) || e.inside.iter().any(|x| x.0 == slot) || [e.cover, e.aimer, e.thrower].contains(&Some(slot)))
}

/// par+: rainbow_ai
/// Who of a team stacked at the doorway of `e` watches behind it (`rearwatch`): the man farthest
/// from the doorway, of the stack, else of `up`. None once the team is going in, and none when he
/// has a job at the door: on its opening, at its leaf, with the throw or the charge, looking
/// through, or first in
pub(super) fn rear_of_stack(sim: &Sim, e: &Entry, up: &[usize]) -> Option<usize> {
    if matches!(e.step, EntryStep::Peek | EntryStep::Flow | EntryStep::Dominate | EntryStep::Done) {
        return None;
    }
    let stack: Vec<usize> = e.stack.iter().map(|x| x.0).filter(|&s| alive(sim, s)).collect();
    let far = |s: &usize| flat(sim.players[*s].player.pos, e.frame.centre);
    let rear = if stack.is_empty() { up } else { &stack }.iter().copied().max_by(|a, b| far(a).total_cmp(&far(b)))?;
    let jobs = [e.cover, e.aimer, e.thrower, e.inside.first().map(|i| i.0), nearest(&e.stack, e.frame.centre)];
    (!jobs.contains(&Some(rear))).then_some(rear)
}

/// The door, set moving to its opening by the one who works it, who looks at it on the same tick.
/// After the gun and the reactions, so that only a fight of his own keeps him from it.
pub(super) fn door_work(sq: &Squad, sim: &Sim, decisions: &mut [Decision]) {
    let Some(e) = sq.elite.as_ref().and_then(|st| st.team.entry.running.as_ref()) else { return };
    let (Some(door), Some(aimer)) = (e.door, e.aimer) else { return };
    let working = (matches!(e.step, EntryStep::Crack | EntryStep::Bang) || (e.step == EntryStep::Flow && e.opening >= 1.0)) && !opened_wider(sim, e);
    let s = &sim.door_states[door];
    let done = (s.open - e.opening).abs() <= AT_AIM || (e.opening >= 1.0 && s.open >= OPEN_ENOUGH);
    let Some(k) = sq.members.iter().position(|m| m.slot == aimer) else { return };
    let d = &mut decisions[k];
    if working && !done && d.target.is_none() {
        d.look = Some(sim.doors[door].center(0.0));
        d.door = Some(DoorAct::Aim(door, e.opening));
    }
}

/// The room step's hook at a shut door (the Open stage of a grenade into a room, thrown by
/// `thrower`, the door opened by `opener`): what the original's step does now
#[allow(clippy::too_many_arguments)]
pub(super) fn open(sq: &mut Squad, sim: &Sim, d: &Doorway, doors: &[usize], opener: usize, thrower: usize, kind: Grenade) -> DoorWay {
    if !sq.switches.entries || (sq.team.search.is_some() && !sq.switches.searchentry) {
        return DoorWay::Original;
    }
    let now = sim.time;
    // A frag is never thrown into a room a hostage may be in: the team holds at the stack instead
    if kind == Grenade::FragGrenade && super::super::search_run::hostages_possible(sim) {
        let maps = sq.tactical.as_ref().map(|t| t.maps.clone());
        let up: Vec<usize> = sq.members.iter().map(|m| m.slot).filter(|&s| alive(sim, s)).collect();
        let Some(st) = sq.elite.as_mut() else { return DoorWay::Skip("a hostage may be inside: no frag") };
        let es = &mut st.team.entry;
        // An open door is gone through without the frag: no go is waited for there
        let shut = doors.first().is_none_or(|&d| !sim.door_states[d].opening && sim.door_states[d].open <= AJAR);
        if let (Some(_), Some(e), true) = (maps.as_ref(), es.running.as_mut(), shut) {
            e.stack = up.iter().map(|&s| (s, sim.players[s].player.pos)).collect();
            e.aimer = None;
            set_step(e, &mut es.log, EntryStep::Hold, now);
        }
        return DoorWay::Skip("a hostage may be inside: no frag");
    }
    let Some(&door) = doors.first() else { return DoorWay::Original };
    let state = sim.door_states[door];
    // (a leaf heading open with no aim of the team's is in another's hand)
    if !counts_shut(&state) && state.aim.is_none() || state.opening && state.aim.is_none() || sim.gadgets.locked.contains(&door) {
        return DoorWay::Original;
    }
    let Some(st) = sq.elite.as_mut() else { return DoorWay::Original };
    let es = &mut st.team.entry;
    let Some(e) = es.running.as_mut().filter(|e| e.why == Why::Order && e.step == EntryStep::Bang && !e.crack_failed) else { return DoorWay::Original };
    // Set the crack, or the wider opening of the last try, and wait for the door to come to it
    if e.aimer.is_none() {
        // The owner of the opening keeps off the leaf while another can work it, the thrower last;
        // when one man alone is free for both, the leaf comes first
        let other = sq.members.iter().map(|m| m.slot).filter(|&s| alive(sim, s) && Some(s) != e.cover).min_by_key(|&s| s == thrower);
        e.aimer = Some(if e.cover == Some(opener) { other.unwrap_or(opener) } else { opener });
        e.opening = crack_amount(&sim.doors[door]);
        e.door = Some(door);
        e.step_began = now;
        es.log.push((now, e.edge, EntryStep::Crack));
    }
    // Wide open counts as open all the way, as it does for the man at the door
    let there = (state.open - e.opening).abs() <= AT_AIM || (e.opening >= 1.0 && state.open >= OPEN_ENOUGH);
    // The wait for the leaf counts from the end of his arm's motion (`Sim::operating_door`)
    if e.aimer.is_some_and(|a| sim.door_busy(a)) {
        e.step_began = now;
    }
    let mut short = false;
    if !there {
        if now - e.step_began <= CRACK_WAIT {
            return DoorWay::Wait;
        }
        // A door that will not move for the man at it is left to the original's opener
        if counts_shut(&state) && state.open < 0.01 {
            e.aimer = None;
            e.crack_failed = true;
            return DoorWay::Original;
        }
        // One that stopped short of the opening (something in its way) goes no wider for another
        // try: the throw goes through it as it stands
        short = true;
    }
    // Through the gap if a throw has a clear way; else wider, a try at a time
    let eye = sim.eye(thrower);
    if let Some(aim) = gap_aim(sim, d, eye) {
        e.aimer = None;
        return DoorWay::Ready(Some(aim));
    }
    if e.opening >= 1.0 || short {
        e.aimer = None;
        return DoorWay::Ready(None);
    }
    e.opening = widened(&sim.doors[door], e.opening);
    e.step_began = now;
    DoorWay::Wait
}

/// Whether the grenade thrown by `owner` is the team's own, thrown into the room of the entry
/// under way, and `feet` stand on the stack's side of that doorway: then he does not run from it
pub(super) fn own_frag(sq: &Squad, owner: usize, feet: V3) -> bool {
    let Some(e) = sq.elite.as_ref().and_then(|st| st.team.entry.running.as_ref()) else { return false };
    e.why == Why::Order && e.thrower == Some(owner) && e.frame.depth(feet) < 0.0
}

#[cfg(test)]
mod tests {
    /// A doorway at z = 0 looking into +z, on an open floor with the walls `walls`
    fn a_room_behind(walls: &[(V3, V3)]) -> (Sim, Doorway) {
        let (mut sim, _) = crate::sim::squad::tests::room(1);
        sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, walls);
        (sim, Doorway { centre: [0.0; 3], along: [1.0, 0.0, 0.0], normal: [0.0, 0.0, -1.0], width: 90.0 })
    }

    /// The room the box world's open floor is in
    fn the_room(sim: &Sim) -> u32 {
        sim.standing_rooms([0.0, 0.0, 200.0], None).0.first().copied().unwrap_or(0)
    }

    #[test]
    fn a_place_past_a_wall_is_no_place() {
        let (sim, d) = a_room_behind(&[([150.0, 0.0, 0.0], [170.0, 500.0, 900.0])]);
        assert!(spot_in(&sim, &d, the_room(&sim), [100.0, 0.0, 200.0]).is_some(), "this side of it");
        assert!(spot_in(&sim, &d, the_room(&sim), [300.0, 0.0, 200.0]).is_none(), "past it");
    }

    #[test]
    fn each_man_with_no_point_gets_a_place_of_his_own() {
        let (sim, d) = a_room_behind(&[]);
        let mut inside = Vec::new();
        let left = behind_them(&sim, &d, the_room(&sim), 500.0, &mut inside, &[1, 2, 3, 4, 5]);
        assert!(left.is_empty() && inside.len() == 5, "{inside:?} {left:?}");
        for (k, a) in inside.iter().enumerate() {
            assert!(inside[..k].iter().all(|b| flat(a.1, b.1) >= SPOT_APART), "{inside:?}");
        }
        // Where there is no room for a body, each is told of, none dropped unsaid
        let (sim, d) = a_room_behind(&[([-900.0, 0.0, HIT_RADIUS + 1.0], [900.0, 500.0, HIT_RADIUS + 3.0])]);
        let mut inside = Vec::new();
        assert_eq!(behind_them(&sim, &d, the_room(&sim), 500.0, &mut inside, &[1, 2]), [1, 2]);
    }

    /// An entry into a room that the AI leads (the player is not its player, as when he watches; it
    /// keeps its own maps and planner, which the watched team of a real game does not), run through
    /// `Squad::tick`: when its Dominate began, the clear calls (when, who), when its room was cleared
    fn ai_led_entry(clearwait: bool) -> Option<(Option<f32>, Vec<(f32, usize)>, Option<f32>)> {
        let mut s = at_door("rm05", "13_doormetal02", 3, RoeSpeed::Normal, Switches { clearwait, ..on(true) }, walled, |_| {})?;
        let room = s.edge().room;
        s.squad.observing = true;
        s.go_into(150.0);
        let (mut calls, mut cleared, mut dominate) = (Vec::new(), None, None);
        for _ in 0..(40.0 / TICK) as usize {
            let input: Input = stand(&s.sim);
            s.squad.tick(&mut s.sim, HUMAN, input);
            while let Some(said) = s.squad.take_clear_when_idle(true) {
                calls.push((s.sim.time, said.speaker));
            }
            let log = &s.squad.elite_view().expect("elite").team.entry.log;
            if dominate.is_none() {
                dominate = log.iter().find(|l| l.2 == EntryStep::Dominate).map(|l| l.0);
            }
            if cleared.is_none() && s.sim.cleared_rooms.contains(&room) {
                cleared = Some(s.sim.time);
            }
        }
        println!("clearwait {clearwait}: dominate {dominate:?}, calls {calls:?}, cleared {cleared:?}");
        Some((dominate, calls, cleared))
    }

    // Fix round: the entry holds in Dominate for each man's call, and only then is the room cleared
    #[test]
    fn rv_an_ai_led_entry_holds_for_the_clear_calls_and_then_clears_the_room() {
        let Some((dominate, calls, cleared)) = ai_led_entry(true) else { return };
        let (d, c) = (dominate.expect("the entry reached Dominate"), cleared.expect("the room was never cleared"));
        assert!(c >= d, "cleared at {c}, before the entrants held their points at {d}");
        assert!(!calls.is_empty() && calls.iter().all(|x| x.0 <= c + 0.5), "the calls are made before the team goes on: {calls:?}");
    }

    // Its control: with the part off the entry clears no room
    #[test]
    fn rv_with_clearwait_off_an_entry_clears_no_room() {
        let Some((dominate, _, cleared)) = ai_led_entry(false) else { return };
        assert!(dominate.is_some(), "the entry reached Dominate");
        assert_eq!(cleared, None);
    }

    /// How the team of `at_door` is run: as the player's own squad, as an AI-only team in another's
    /// `others`, or as the team the player watches (`observe`, which moves it to the `others` too)
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Run {
        Own,
        AiOnly,
        Watched,
    }

    /// The steps an entry came to, over 40 s of ticks, for the team run as `run` under `ai`, going
    /// into the room of the door; and whether the team held the maps
    fn run_entry(run: Run, ai: RainbowAi) -> Option<(Vec<EntryStep>, bool)> {
        let mut s = at_door("rm05", "13_doormetal02", 3, RoeSpeed::Normal, on(true), walled, |_| {})?;
        s.go_into(150.0);
        s.squad.set_ai(ai, 3);
        match run {
            Run::Own => {}
            Run::AiOnly | Run::Watched => {
                // The team as the mission gives another team: no maps of its own, no planner asked
                let mut team = std::mem::replace(&mut s.squad, Squad::new(None));
                let mut main = team.sibling();
                team.tactical = None;
                team.planner = crate::sim::tactical::planner::Planner::new();
                team.lines = crate::sim::tactical::planner::Lines::new();
                team.team.number = 2;
                team.set_ai(ai, 3);
                if run == Run::Watched {
                    // The player's own squad is the team; he takes the view of it
                    team.team.number = 1;
                }
                main.set_ai(ai, 3);
                main.set_switches(on(true));
                main.team.number = 1;
                if run == Run::AiOnly {
                    main.members.clear();
                    main.add_team(team);
                } else {
                    // Watching: the squad of the team goes to `others` as `observe` does it
                    main = team;
                    main.set_ai(ai, 3);
                    main.team.number = 1;
                    main.tactical = None;
                }
                s.squad = main;
            }
        }
        if run == Run::Watched {
            assert!(s.squad.observe(&mut s.sim, HUMAN).is_some());
        }
        let mut seen = Vec::new();
        for _ in 0..(40.0 / TICK) as usize {
            s.tick();
            let team = if run == Run::Own { &s.squad } else { s.squad.others.last().expect("another team") };
            if let Some(st) = team.elite_view() {
                seen = st.team.entry.log.iter().map(|l| l.2).collect();
            }
            if run != Run::Own && seen.contains(&EntryStep::Look) {
                break;
            }
        }
        let team = if run == Run::Own { &s.squad } else { s.squad.others.last().unwrap() };
        Some((seen, team.tactical().is_some()))
    }

    #[test]
    fn rv_an_ai_only_team_under_elite_starts_an_entry_as_the_players_team_does() {
        let Some((own, _)) = run_entry(Run::Own, RainbowAi::Elite) else { return };
        assert!(own.contains(&EntryStep::Look), "the player's team went in: {own:?}");
        let (other, maps) = run_entry(Run::AiOnly, RainbowAi::Elite).unwrap();
        assert!(maps, "the team holds the shared maps");
        assert!(other.contains(&EntryStep::Look), "the AI-only team never began an entry: {other:?}");
    }

    #[test]
    fn rv_the_team_watched_under_elite_starts_an_entry_too() {
        let Some((seen, maps)) = run_entry(Run::Watched, RainbowAi::Elite) else { return };
        assert!(maps, "the watched team holds the shared maps");
        assert!(seen.contains(&EntryStep::Look), "the watched team never began an entry: {seen:?}");
    }

    #[test]
    fn rv_under_classic_the_other_teams_get_no_maps_and_no_entry() {
        let Some((seen, maps)) = run_entry(Run::AiOnly, RainbowAi::Original) else { return };
        assert!(!maps && seen.is_empty(), "classic AI-only team: maps {maps}, entry {seen:?}");
    }

    #[test]
    fn rv_the_entry_limit_stops_a_dominate_only_when_no_one_waits_for_the_clear_calls() {
        assert!(entry_limit_applies(EntryStep::Dominate, false));
        assert!(!entry_limit_applies(EntryStep::Dominate, true));
        assert!(!entry_limit_applies(EntryStep::Hold, false));
        assert!(!entry_limit_applies(EntryStep::Bang, false));
        assert!(entry_limit_applies(EntryStep::Flow, true));
    }

    #[test]
    fn rv_a_room_is_cleared_only_after_someone_crossed_into_it() {
        assert!(!crossed_into(&[]));
        assert!(!crossed_into(&[-40.0, -2.0]));
        assert!(crossed_into(&[-40.0, 12.0]));
    }

    use super::super::super::tests::{HUMAN, add_door, level, room as box_room, stand};
    use super::super::super::Navigation;
    use super::super::{RainbowAi, Switches};
    use super::*;
    use crate::net::bot::{angle_between, sub, yaw_of};
    use crate::equipment::GrenadeDef;
    use crate::sim::brain::entry::Bang;
    use crate::sim::{Event, Input, TICK};
    use crate::sim::tactical::doorway::Side;
    use std::rc::Rc;

    struct Scene {
        sim: Sim,
        squad: Squad,
        edge: u32,
        door: usize,
        /// Where each member was put, in the squad's order
        starts: Vec<V3>,
    }

    impl Scene {
        fn edge(&self) -> DoorEdge {
            self.squad.tactical().unwrap().maps.rooms.edges[self.edge as usize].clone()
        }

        fn slots(&self) -> Vec<usize> {
            self.squad.members().iter().map(|m| m.slot).collect()
        }

        /// One tick, the player standing; what the game said
        fn tick(&mut self) -> Vec<Event> {
            let input: Input = stand(&self.sim);
            self.squad.tick(&mut self.sim, HUMAN, input)
        }

        /// The team sent to a point `depth` into the room, as the player's go does
        fn go_into(&mut self, depth: f32) {
            let f = self.edge().frame;
            let point = [1.0, 0.8, 0.6, 1.3, 0.4]
                .iter()
                .find_map(|k| {
                    let p = f.inside(depth * k);
                    floor_near(&self.sim, p, p[1])
                })
                .expect("floor in the room");
            let lead = self.sim.players[self.slots()[0]].player.pos;
            self.squad.front = yaw_of(sub(point, lead));
            self.squad.order = Order::Go { point, reached: false };
        }

        /// The team told to stack at the door, as the player's stack order does
        fn stack(&mut self) {
            let f = self.edge().frame;
            let p = f.inside(-90.0);
            let point = floor_near(&self.sim, p, p[1]).expect("floor at the door");
            self.squad.front = yaw_of(sub(f.centre, point));
            self.squad.order = Order::Stack { door: self.door, point, reached: false };
        }
    }

    fn entries(squad: &Squad) -> &EntryState {
        &squad.elite_view().expect("elite").team.entry
    }

    /// The steps the entries at `edge` came to, in order
    fn steps(squad: &Squad, edge: u32) -> Vec<EntryStep> {
        entries(squad).log.iter().filter(|l| l.1 == edge).map(|l| l.2).collect()
    }

    fn inside_now(inside: &[usize], slot: usize) -> bool {
        inside.contains(&slot)
    }

    /// Whether `want` are among `got` in that order
    fn in_order(got: &[EntryStep], want: &[EntryStep]) -> bool {
        let mut it = got.iter();
        want.iter().all(|w| it.any(|g| g == w))
    }

    /// A spot on the floor at `p` (at the height `y`) or near it, with room for a body
    fn floor_near(sim: &Sim, p: V3, y: f32) -> Option<V3> {
        (0..9).find_map(|k| {
            let (dx, dz) = [(0.0, 0.0), (40.0, 0.0), (-40.0, 0.0), (0.0, 40.0), (0.0, -40.0), (80.0, 0.0), (-80.0, 0.0), (0.0, 80.0), (0.0, -80.0)][k];
            let q = [p[0] + dx, p[1], p[2] + dz];
            let g = sim.world.ground_at(q[0], q[2], y + 60.0).filter(|g| (g - y).abs() < 60.0)?;
            let spot = [q[0], g, q[2]];
            (sim.world.wall_clearance(&Player::new(spot)) >= 0.0).then_some(spot)
        })
    }

    /// `map` without its terrorists: `n` elite members in file on the team's side of the edge of
    /// door `door_name` that `pick` takes, the player well away; the maps built. `tweak` changes the
    /// level before anything is built. None without the data.
    fn at_door(map: &str, door_name: &str, n: usize, speed: RoeSpeed, switches: Switches, pick: impl Fn(&DoorEdge, &Rooms) -> bool, tweak: impl FnOnce(&mut Sim)) -> Option<Scene> {
        let (mut sim, spawns) = level(map)?;
        sim.npcs.retain(|n| n.mind.is_none());
        // Elite frees the doors to stop part open, as a frame under elite does
        sim.free_doors = true;
        let door = sim.doors.iter().position(|d| d.name == door_name).unwrap_or_else(|| panic!("{map} has no door {door_name}"));
        tweak(&mut sim);
        let mut squad = Squad::new(Some(Navigation::for_map(&sim, &format!("data/map/{map}/{map}.map"), None)));
        assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, n).len(), n);
        squad.set_ai(RainbowAi::Elite, 3);
        squad.set_switches(switches);
        squad.team.speed = speed;
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let rooms = &squad.tactical().expect("the maps").maps.rooms;
        let edge = rooms.edges.iter().position(|e| e.doors.contains(&door) && pick(e, rooms)).unwrap_or_else(|| panic!("no edge of {door_name} to take")) as u32;
        let f = rooms.edges[edge as usize].frame;
        let target = rooms.edges[edge as usize].room;
        // The members on the team's side: straight out from the doorway, else along its wall
        let mut places: Vec<V3> = Vec::new();
        let ok = |sim: &Sim, p: V3| f.depth(p) < -30.0 && !sim.standing_rooms(p, None).0.contains(&target);
        for k in 0..12 {
            let out = f.inside(-(220.0 + 70.0 * k as f32));
            for side in [0.0, 1.0, -1.0] {
                let a = side * (f.width * 0.5 + 60.0 + 70.0 * (k % 4) as f32);
                let p = [out[0] + f.along[0] * a, out[1], out[2] + f.along[2] * a];
                let p = if side == 0.0 { p } else { let q = f.inside(-80.0 - 70.0 * (k / 4) as f32); [q[0] + f.along[0] * a, q[1], q[2] + f.along[2] * a] };
                if let Some(at) = floor_near(&sim, p, f.centre[1]).filter(|&at| ok(&sim, at) && places.iter().all(|q| flat(*q, at) >= 60.0)) {
                    places.push(at);
                }
            }
        }
        let mut starts = Vec::new();
        for (k, m) in squad.members().iter().enumerate() {
            let at = *places.get(k).unwrap_or_else(|| panic!("no floor for member {k}: {places:?}"));
            sim.players[m.slot].player = Player::new(at);
            starts.push(at);
        }
        // The player well away, out of the room
        let away = (0..48).find_map(|k| {
            let (yaw, reach) = (k as f32 * 45.0, 800.0 + 300.0 * (k / 8) as f32);
            let w = crate::net::bot::horizontal(yaw);
            let p = [f.centre[0] + w[0] * reach, f.centre[1], f.centre[2] + w[2] * reach];
            floor_near(&sim, p, f.centre[1]).filter(|&at| !sim.standing_rooms(at, None).0.contains(&target))
        });
        match away {
            Some(at) => sim.players[HUMAN].player = Player::new(at),
            None => assert!(flat(sim.players[HUMAN].player.pos, f.centre) > 800.0, "the player is near the door and has nowhere else to go"),
        }
        squad.elite = None;
        squad.order = Order::Hold;
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        squad.order = Order::Follow;
        Some(Scene { sim, squad, edge, door, starts })
    }

    /// `at_door` with the first man at the doorway, the point man's way through it, and the player at
    /// `depth` past it (negative: on the team's side) and `across` along its wall
    fn following(depth: f32, across: f32) -> Option<Scene> {
        let mut s = at_door("rm05", "13_doormetal02", 3, RoeSpeed::Normal, on(true), walled, |_| {})?;
        let f = s.edge().frame;
        let lead = s.slots()[0];
        s.sim.players[lead].player = Player::new(floor_near(&s.sim, f.inside(-120.0), f.centre[1]).expect("floor at the door"));
        put_player(&mut s, depth, across);
        s.squad.elite.as_mut().expect("elite").team.moving.edges = vec![Some(s.edge)];
        Some(s)
    }

    fn put_player(s: &mut Scene, depth: f32, across: f32) {
        let f = s.edge().frame;
        let p = f.inside(depth);
        s.sim.players[HUMAN].player = Player::new([p[0] + f.along[0] * across, p[1], p[2] + f.along[2] * across]);
    }

    fn begun(s: &mut Scene) -> Option<Why> {
        let maps = s.squad.tactical().expect("the maps").maps.clone();
        let st = s.squad.elite.as_ref().expect("elite");
        let (es, human) = (&st.team.entry, st.human);
        let e = begin(&s.squad, &s.sim, &maps.rooms, es, human);
        let why = e.as_ref().map(|e| e.why);
        s.squad.elite.as_mut().expect("elite").team.entry.running = e;
        why
    }

    #[test]
    fn keepup_the_file_stacks_at_no_door_the_one_it_follows_is_past_or_far_from() {
        let Some(mut s) = following(-300.0, 0.0) else { return };
        assert_eq!(begun(&mut s), Some(Why::Route), "with the player behind them they stack");
        for (depth, across, what) in [(40.0, 0.0, "through the doorway"), (80.0, 500.0, "past it"), (-900.0, 0.0, "far from it")] {
            let Some(mut s) = following(depth, across) else { return };
            assert_eq!(begun(&mut s), None, "the player {what}");
        }
    }

    #[test]
    fn keepup_the_file_stacks_at_no_door_the_player_walks_away_from() {
        let Some(mut s) = following(-300.0, 0.0) else { return };
        s.squad.order = Order::Hold;
        s.tick();
        put_player(&mut s, -310.0, 0.0);
        s.tick();
        put_player(&mut s, -320.0, 0.0);
        s.tick();
        s.squad.order = Order::Follow;
        s.squad.elite.as_mut().expect("elite").team.moving.edges = vec![Some(s.edge)];
        put_player(&mut s, -330.0, 0.0);
        assert_eq!(begun(&mut s), None);
    }

    #[test]
    fn keepup_a_doors_entry_ends_as_the_player_goes_on() {
        for (depth, what) in [(40.0, "goes through"), (-900.0, "gets far")] {
            let Some(mut s) = following(-300.0, 0.0) else { return };
            assert_eq!(begun(&mut s), Some(Why::Route));
            s.tick();
            assert!(entries(&s.squad).running.is_some(), "it goes on while he waits");
            put_player(&mut s, depth, 0.0);
            s.tick();
            assert!(entries(&s.squad).running.as_ref().is_none_or(|e| e.why != Why::Route), "he {what}: it runs on");
        }
    }

    // A team the AI leads (the watched team): its leader is the one followed
    #[test]
    fn keepup_an_ai_leaders_entry_ends_when_he_is_far_from_the_door() {
        let Some(mut s) = following(-900.0, 0.0) else { return };
        s.squad.observing = true;
        assert_eq!(begun(&mut s), Some(Why::Route), "the leader is at the door, wherever the player is");
        s.tick();
        assert!(entries(&s.squad).running.is_some());
        let f = s.edge().frame;
        let lead = s.slots()[0];
        s.sim.players[lead].player = Player::new(f.inside(-900.0));
        s.tick();
        assert!(entries(&s.squad).running.as_ref().is_none_or(|e| flat(e.frame.centre, f.centre) > 1.0), "it runs on");
    }

    /// The edge into a room that is not open ground
    fn walled(e: &DoorEdge, rooms: &Rooms) -> bool {
        rooms.room(e.room).is_some_and(|r| !r.open)
    }

    fn on(entries: bool) -> Switches {
        // (with the plan part on, which the scenes of this file were written with)
        Switches { entries, routeentry: true, ..Switches::default() }
    }

    fn carry(sim: &mut Sim, slot: usize, def: GrenadeDef, n: u32) {
        sim.equip(slot, &[(Rc::new(def), n)]);
    }

    // Par+ rainbow_ai: the rear man of a stacked team watches the way it came (`rearwatch`)

    /// Four men told to stack at a door and held there for the go code, and who of them is rearmost
    fn held_at_the_door(rearwatch: bool) -> Option<(Scene, usize, usize)> {
        let mut s = at_door("rm05", "13_doormetal02", 4, RoeSpeed::Normal, Switches { rearwatch, ..on(true) }, walled, |_| {})?;
        s.stack();
        for _ in 0..(20.0 / TICK) as usize {
            s.tick();
        }
        let e = entries(&s.squad).running.clone().expect("an entry");
        assert_eq!(e.step, EntryStep::Hold, "they wait for the go: {:?}", steps(&s.squad, s.edge));
        let far = |x: &&(usize, V3)| flat(s.sim.players[x.0].player.pos, e.frame.centre);
        let rear = e.stack.iter().max_by(|a, b| far(a).total_cmp(&far(b))).expect("a stack").0;
        let k = s.slots().iter().position(|&x| x == rear).unwrap();
        assert!(e.cover != Some(rear) && e.aimer != Some(rear), "the scene's rear man has a job");
        Some((s, k, rear))
    }

    /// How far, in degrees, man `k` faces from where he came from, and from the doorway
    fn faces(s: &Scene, k: usize, slot: usize) -> (f32, f32) {
        let feet = s.sim.players[slot].player.pos;
        let facing = s.squad.elite_view().unwrap().minds()[k].facing().0;
        let off = |at: V3| angle_between(facing, yaw_of(sub(at, feet))).abs();
        (off(s.starts[k]), off(s.edge().frame.centre))
    }

    #[test]
    fn the_rear_man_of_a_stack_watches_the_way_the_team_came() {
        let (Some((on, k, slot)), Some((off, ok, oslot))) = (held_at_the_door(true), held_at_the_door(false)) else { return };
        let (with, without) = (faces(&on, k, slot), faces(&off, ok, oslot));
        println!("rear watch at a stack, degrees from (the way he came, the door): {with:?} with, {without:?} without");
        assert!(with.0 < 25.0, "he does not look back the way he came: {with:?}");
        assert!(without.1 < 25.0 && without.0 > 25.0, "the scene does not test the part: {without:?}");
    }

    #[test]
    fn a_stacks_rear_watch_is_no_one_with_a_job_at_the_door_and_no_one_once_they_go_in() {
        let Some((s, _, rear)) = held_at_the_door(true) else { return };
        let e = entries(&s.squad).running.clone().expect("an entry");
        let up = s.slots();
        assert_eq!(rear_of_stack(&s.sim, &e, &up), Some(rear));
        for job in ["opening", "leaf", "throw", "first in"] {
            let mut e = e.clone();
            match job {
                "opening" => e.cover = Some(rear),
                "leaf" => e.aimer = Some(rear),
                "throw" => e.thrower = Some(rear),
                _ => e.inside.insert(0, (rear, [0.0; 3], [0.0; 3])),
            }
            assert_eq!(rear_of_stack(&s.sim, &e, &up), None, "he has the {job}");
        }
        for step in [EntryStep::Peek, EntryStep::Flow, EntryStep::Dominate, EntryStep::Done] {
            let e = Entry { step, ..e.clone() };
            assert_eq!(rear_of_stack(&s.sim, &e, &up), None, "{step:?}");
        }
    }

    // The go: he turns about and goes in with the others, no later than with the part off
    #[test]
    fn the_rear_watch_does_not_make_the_entry_a_tick_later() {
        // For each man the tick after the go on which he was first through the doorway, and the entry's on which all stood
        let entry = |rearwatch: bool| {
            let (mut s, k_rear, _) = held_at_the_door(rearwatch)?;
            s.squad.go_codes[0] = s.sim.time;
            let f = s.edge().frame;
            let slots = s.slots();
            let (mut through, mut held) = (vec![None; slots.len()], None);
            // Which way the rear man of the stack faced on each tick the men held their points
            let mut dominating = Vec::new();
            for tick in 0..(30.0 / TICK) as usize {
                s.tick();
                for (k, &x) in slots.iter().enumerate() {
                    if through[k].is_none() && f.depth(s.sim.players[x].player.pos) > 0.0 {
                        through[k] = Some(tick);
                    }
                }
                if held.is_none() && steps(&s.squad, s.edge).iter().any(|t| matches!(t, EntryStep::Dominate | EntryStep::Done)) {
                    held = Some(tick);
                }
                if entries(&s.squad).running.as_ref().is_some_and(|e| e.step == EntryStep::Dominate) {
                    dominating.push(s.squad.elite_view().unwrap().minds()[k_rear].facing().0);
                }
            }
            Some((through, held, dominating))
        };
        let (Some(on), Some(off)) = (entry(true), entry(false)) else { return };
        println!("rear watch entry: through {:?} held {:?} with, through {:?} held {:?} without", on.0, on.1, off.0, off.1);
        assert!(off.1.is_some() && off.0.iter().any(Option::is_some), "the scene has no entry: {off:?}");
        for (k, (a, b)) in on.0.iter().zip(&off.0).enumerate() {
            assert!(b.is_none_or(|b| a.is_some_and(|a| a <= b)), "man {k} went in later: {a:?} against {b:?}");
        }
        assert!(on.1.is_some_and(|a| a <= off.1.unwrap()), "the entry was done later: {:?} against {:?}", on.1, off.1);
        // In the room he looks where an entry man looks
        assert!(!off.2.is_empty() && on.2 == off.2, "the rear man held another way at his point: {:?} against {:?}", on.2.last(), off.2.last());
    }

    // A hit far off, its shot from a terrorist behind the door: no man with a part in the entry
    // turns from it
    #[test]
    fn a_stacked_team_is_not_turned_from_its_door_by_a_shot_it_only_hears() {
        let Some((mut s, ..)) = held_at_the_door(true) else { return };
        let f = s.edge().frame;
        let from = f.inside(300.0);
        let from = [from[0], from[1] + 150.0, from[2]];
        let mut npc = super::super::super::tests::terrorist_at([from[0], -50000.0, from[2]]);
        npc.mind.as_mut().unwrap().fire = Some(crate::weapon::Mode::Safety);
        s.sim.npcs.push(npc);
        let n = s.sim.npcs.len() - 1;
        s.sim.reaches.insert("gun.wav".to_string(), 1.0e6);
        // The player, far off, is the man struck
        let away = [f.centre[0] + 5000.0, f.centre[1], f.centre[2]];
        s.sim.players[HUMAN].player = Player::new(away);
        s.sim.npcs[n].floor = from[1] - 150.0;
        s.sim.npcs[n].pos = [from[0], from[1] - 150.0, from[2]];
        let events = [
            Event::OperativeHit { player: HUMAN, zone: 1, from },
            Event::CharacterShot { npc: n, start: from, end: [away[0], away[1] + 120.0, away[2]] },
            Event::Sound { name: "gun.wav".to_string(), at: Some(from), gain: 1.0, by: Some(crate::sim::SoundBy::Npc(n)) },
        ];
        s.squad.elite_after_tick(&s.sim, HUMAN, &events, &Default::default());
        let turned: Vec<usize> = s.squad.elite.as_ref().unwrap().minds.iter().enumerate().filter(|(_, m)| m.sense.alert.is_some()).map(|(k, _)| k).collect();
        assert!(turned.is_empty(), "turned from the door: {turned:?}");
    }

    // An entry that goes from its stack straight in: the rear man turns all the way back while the
    // team looks, and no man goes in later for it
    #[test]
    fn the_rear_watch_does_not_make_an_entry_with_no_hold_a_tick_later() {
        for (n, speed) in [(3, RoeSpeed::Normal), (4, RoeSpeed::Normal)] {
        let entry = |rearwatch: bool| {
            let door = "13_doormetal02";
            let mut s = at_door("rm05", door, n, speed, Switches { rearwatch, ..on(true) }, walled, |sim| {
                let d = sim.doors.iter().position(|d| d.name == door).unwrap();
                sim.door_states[d].open = 1.0;
            })?;
            s.go_into(150.0);
            let f = s.edge().frame;
            let slots = s.slots();
            let (mut through, mut placed) = (vec![None; slots.len()], None);
            let mut back: Vec<f32> = vec![0.0; slots.len()];
            for tick in 0..(30.0 / TICK) as usize {
                // All are at their places at once but the man nearest the door, who is kept off his for two seconds,
                // the man farthest from it standing all that time
                if placed.is_none() {
                    let stack = entries(&s.squad).running.as_ref().filter(|e| e.step == EntryStep::Stack).map(|e| e.stack.clone());
                    if let Some(stack) = stack.filter(|x| x.len() > 1) {
                        let &(late, at) = stack.iter().min_by(|a, b| flat(a.1, f.centre).total_cmp(&flat(b.1, f.centre))).unwrap();
                        for &(slot, at) in stack.iter().filter(|x| x.0 != late) {
                            s.sim.players[slot].player = Player::new(at);
                        }
                        placed = Some((late, at, tick + (2.0 / TICK) as usize));
                    }
                }
                if let Some((late, at, until)) = placed {
                    if tick < until {
                        s.sim.players[late].player = Player::new(floor_near(&s.sim, f.inside(-40.0), f.centre[1]).expect("floor at the door"));
                    } else if tick == until {
                        s.sim.players[late].player = Player::new(at);
                    }
                }
                // The way every man came by is straight away from the door, the most he can have to turn
                for (k, &x) in slots.iter().enumerate() {
                    let at = s.sim.players[x].player.pos;
                    let away = crate::net::bot::sub(at, f.centre);
                    let far = 400.0 / (away[0].hypot(away[2])).max(1.0);
                    s.squad.elite.as_mut().unwrap().minds[k].moving.came_from([at[0] + away[0] * far, at[1], at[2] + away[2] * far]);
                }
                s.tick();
                if entries(&s.squad).running.as_ref().is_some_and(|e| matches!(e.step, EntryStep::Stack | EntryStep::Crack | EntryStep::Look)) {
                    for (k, &x) in slots.iter().enumerate() {
                        let to = crate::net::bot::sub(f.centre, s.sim.players[x].player.pos);
                        let off = crate::net::bot::angle_between(s.squad.elite.as_ref().unwrap().minds[k].facing().0, crate::net::bot::yaw_of([to[0], 0.0, to[2]])).abs();
                        back[k] = back[k].max(off);
                    }
                }
                for (k, &x) in slots.iter().enumerate() {
                    if through[k].is_none() && f.depth(s.sim.players[x].player.pos) > 0.0 {
                        through[k] = Some(tick);
                    }
                }
            }
            let went = steps(&s.squad, s.edge);
            assert!(placed.is_some() && went.contains(&EntryStep::Flow) && !went.contains(&EntryStep::Hold), "no entry with no hold: {went:?}");
            Some((through, back.into_iter().fold(0.0, f32::max)))
        };
        let (Some((on, back)), Some((off, _))) = (entry(true), entry(false)) else { return };
        assert!(back > 150.0, "no man of {n} looked back, so the scene does not test the part: {back}");
        for (k, (a, b)) in on.iter().zip(&off).enumerate() {
            assert!(b.is_none_or(|b| a.is_some_and(|a| a <= b)), "man {k} of {n} went in later: {a:?} against {b:?}");
        }
        }
    }

    // Par+ rainbow_ai: one man owns the opening until he goes in, and goes in first

    /// What a staged entry showed of its opening: the seconds no man of the team stood still facing it,
    /// from the first man at his stack place to the first through it; who went through first; who
    /// owned it (the last to), and who worked the door
    #[derive(Debug, Default)]
    struct Door {
        unwatched: f32,
        first: Option<usize>,
        cover: Option<usize>,
        aimers: Vec<(usize, Option<usize>)>,
    }

    /// Ours, for the scenes: a man has his gun on the gap within this many degrees of the point
    /// looked at through it
    const FACING: f32 = 20.0;
    /// and counts as standing when he moved less than this in the tick (units)
    const STOOD: f32 = 1.0;

    /// Run `s` for `secs` from where it stands, `each` tick first
    fn watch_door(s: &mut Scene, secs: f32, mut each: impl FnMut(&mut Scene)) -> Door {
        let f = s.edge().frame;
        let slots = s.slots();
        let mut out = Door::default();
        let mut placed = false;
        for _ in 0..(secs / TICK) as usize {
            each(s);
            let was: Vec<V3> = slots.iter().map(|&x| s.sim.players[x].player.pos).collect();
            s.tick();
            let Some(e) = entries(&s.squad).running.clone() else {
                if placed { break }
                continue;
            };
            if let Some(c) = e.cover {
                out.cover = Some(c);
            }
            if let (Some(c), Some(a)) = (e.cover, e.aimer) {
                if out.aimers.last() != Some(&(c, Some(a))) {
                    out.aimers.push((c, Some(a)));
                }
            }
            placed |= e.stack.iter().any(|x| flat(s.sim.players[x.0].player.pos, x.1) <= super::super::super::team::SPOT_ARRIVE + 8.0);
            if out.first.is_none() {
                out.first = slots.iter().copied().find(|&x| f.depth(s.sim.players[x].player.pos) > 0.0);
            }
            if out.first.is_some() {
                break;
            }
            let at_leaf = (e.step == EntryStep::Crack).then_some(e.aimer).flatten();
            let facing = s.squad.elite_view().unwrap().minds().iter().filter(|m| Some(m.slot) != at_leaf).any(|m| {
                let feet = s.sim.players[m.slot].player.pos;
                // A man on the move has his eyes on his way, not on the opening
                let stands = slots.iter().position(|&x| x == m.slot).is_some_and(|k| flat(feet, was[k]) < STOOD);
                stands && f.depth(feet) < 0.0 && s.sim.players[m.slot].hp > 0.0 && angle_between(m.facing().0, yaw_of(sub(f.inside(LOOK_DEPTH), feet))).abs() <= FACING
            });
            if placed && !facing {
                out.unwatched += TICK;
            }
        }
        out
    }

    fn lead_on(coverlead: bool) -> Switches {
        Switches { coverlead, ..on(true) }
    }

    /// The team of `n` sent into the room behind `door_name` on `map`, the door open when `open`
    fn entry_scene(map: &str, door_name: &str, n: usize, coverlead: bool, open: bool) -> Option<Scene> {
        let mut s = at_door(map, door_name, n, RoeSpeed::Normal, lead_on(coverlead), walled, |sim| {
            if open {
                let d = sim.doors.iter().position(|d| d.name == door_name).unwrap();
                sim.door_states[d].open = 1.0;
            }
        })?;
        s.go_into(150.0);
        Some(s)
    }

    fn both(name: &str, map: &str, door: &str, open: bool) {
        let mut got = Vec::new();
        for part in [false, true] {
            let Some(mut s) = entry_scene(map, door, 3, part, open) else { return };
            let d = watch_door(&mut s, 25.0, |_| {});
            println!("COVERLEAD {name} {part}: unwatched {:.2} s, first {:?}, owner {:?}, steps {:?}", d.unwatched, d.first, d.cover, steps(&s.squad, s.edge));
            got.push(d);
        }
        let (off, on) = (&got[0], &got[1]);
        assert!(off.cover.is_none(), "no one owns the opening with the part off");
        assert!(on.first.is_some() && on.first == on.cover, "the man on the opening did not go first: {on:?}");
        assert!(on.unwatched < off.unwatched, "the opening went unwatched {:.2} s, {:.2} s without the part", on.unwatched, off.unwatched);
        // Another man is sent to the leaf; the owner takes it only when that man cannot work it
        assert!(on.aimers.first().is_none_or(|a| a.1 != Some(a.0)), "the owner was sent to the door: {:?}", on.aimers);
    }

    /// As deep into the room of `s` (or past it) as a floor is that a man just outside its door sees, when that is
    /// further than a shot fired at once
    fn far_through_the_door(s: &Scene) -> Option<V3> {
        let f = s.edge().frame;
        let eye_at = |p: V3| [p[0], p[1] + 165.0, p[2]];
        let a = eye_at(f.inside(-100.0));
        (20..=50).rev().find_map(|k| {
            let p = floor_near(&s.sim, f.inside(50.0 * k as f32), f.centre[1])?;
            let b = eye_at(p);
            let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
            let dir = [(b[0] - a[0]) / len, (b[1] - a[1]) / len, (b[2] - a[2]) / len];
            s.sim.world.raycast(a, dir, len).is_none().then_some(p)
        })
    }

    /// The first door of these maps with such a place behind it, where the point man goes in with the terrorist there
    /// further off than a shot fired at once: (the map, the door, his time as before the spread by speed, that distance)
    fn long_room() -> Option<(&'static str, String, f32, f32)> {
        for map in ["rm05", "cl01", "rm02", "bt02", "cl02", "cl05"] {
            let Some((sim, _)) = level(map) else { continue };
            for name in sim.doors.iter().map(|d| d.name.clone()).collect::<Vec<_>>() {
                let open = |sim: &mut Sim| {
                    let d = sim.doors.iter().position(|d| d.name == name).unwrap();
                    sim.door_states[d].open = 1.0;
                };
                let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| at_door(map, &name, 4, RoeSpeed::Normal, on(true), walled, open))).ok().flatten();
                if found.is_some_and(|s| far_through_the_door(&s).is_some())
                    && let Some((old, from)) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| point_man_goes_in(map, &name, false))).ok().flatten()
                    && from > crate::sim::brain::fire::AT_ONCE
                {
                    return Some((map, name, old, from));
                }
            }
        }
        None
    }

    /// Under the spread by speed, three behind him, the point man with a terrorist far off in view through the doorway
    /// still runs in: (the seconds from his turn to his point in the room, his distance from the terrorist at that turn)
    fn point_man_goes_in(map: &str, door: &str, by_speed: bool) -> Option<(f32, f32)> {
        let mut s = at_door(map, door, 4, RoeSpeed::Normal, on(true), walled, |sim| {
            (sim.modern_handling, sim.bloom_by_speed) = (true, by_speed);
            let d = sim.doors.iter().position(|d| d.name == door).unwrap();
            sim.door_states[d].open = 1.0;
        })?;
        let f = s.edge().frame;
        let far = far_through_the_door(&s)?;
        let mut w = crate::weapon::read(std::path::Path::new("data/kit/pw_p90sd.wpn")).ok()?;
        w.gun.as_mut().expect("a gun").moving = [0.3, 30.0, 30.0, 30.0, 30.0];
        let w = Rc::new(w);
        for slot in s.slots() {
            s.sim.arm(slot, &[(w.clone(), 3)]);
        }
        s.sim.npcs.push(super::super::super::tests::terrorist_at(far));
        let n = s.sim.npcs.len() - 1;
        s.go_into(150.0);
        let (mut turn, mut from) = (None, 0.0);
        for _ in 0..(30.0 / TICK) as usize {
            s.sim.npcs[n].health = crate::combat::Health::new();
            s.tick();
            let Some(e) = entries(&s.squad).running.clone() else { continue };
            let Some(&(first, point, _)) = e.inside.first() else { continue };
            let feet = s.sim.players[first].player.pos;
            let t0 = *turn.get_or_insert_with(|| {
                from = flat(feet, far);
                s.sim.time
            });
            // Through the doorway and on to his point
            if f.depth(feet) > 0.0 && flat(feet, point) <= super::super::super::team::SPOT_ARRIVE + 8.0 {
                return Some((s.sim.time - t0, from));
            }
        }
        None
    }

    #[test]
    fn the_point_man_runs_in_past_a_far_target_with_the_others_behind_him() {
        let Some((map, door, old, from)) = long_room() else {
            assert!(level("rm05").is_none(), "no door with a long view behind it");
            return;
        };
        let (new, _) = point_man_goes_in(map, &door, true).expect("he goes in");
        println!("point man: {map} {door}: {old:.2} s as before, {new:.2} s by speed, the terrorist {from:.0} off");
        assert!(new <= old + 0.1, "he slowed in the doorway: {new} s, {old} s before");
    }

    #[test]
    fn coverlead_at_a_plain_door_the_man_on_the_opening_goes_in_first() {
        both("plain", "rm05", "13_doormetal02", false);
    }

    #[test]
    fn coverlead_at_an_open_doorway_the_man_on_the_opening_goes_in_first() {
        both("open", "rm05", "13_doormetal02", true);
    }

    /// A door of `map` whose stack of three lies all on one side of it
    fn one_sided(map: &str) -> Option<String> {
        let (sim, _) = level(map)?;
        for name in sim.doors.iter().map(|d| d.name.clone()).collect::<Vec<_>>() {
            let Some(s) = (std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| at_door(map, &name, 3, RoeSpeed::Normal, on(true), walled, |_| {}))).ok().flatten()) else { continue };
            let e = s.edge();
            let plan = EntryPlan { family: Family::Dynamic, bang: Bang::None, crack: false, first_side: Side::Plus, roles: vec![EntryRole::First, EntryRole::Second, EntryRole::Third], call_for_help: false };
            let laid = stack_layout(&s.sim, &e, &plan, &s.slots());
            if laid.len() == 3 && (laid.iter().all(|x| e.frame.across(x.1) > 0.0) || laid.iter().all(|x| e.frame.across(x.1) < 0.0)) && !e.doors.iter().any(|d| s.sim.gadgets.locked.contains(d)) {
                return Some(name);
            }
        }
        None
    }

    #[test]
    fn coverlead_at_a_door_with_room_on_one_side_the_man_on_the_opening_goes_in_first() {
        let found = ["rm05", "cl01", "rm02", "bt02"].into_iter().find_map(|map| Some((map, one_sided(map)?)));
        if level("rm05").is_none() {
            return;
        }
        let (map, door) = found.expect("a door with room on one side only");
        println!("COVERLEAD one side: {map} {door}");
        both("one side", map, &door, false);
    }

    #[test]
    fn coverlead_a_hit_owner_hands_the_opening_to_the_next_man_who_goes_first() {
        let Some(mut s) = entry_scene("rm05", "13_doormetal02", 3, true, false) else { return };
        let mut was = None;
        let d = watch_door(&mut s, 25.0, |s| {
            if was.is_none() && let Some(c) = entries(&s.squad).running.as_ref().and_then(|e| e.cover) {
                s.sim.players[c].hp -= 1.0;
                was = Some(c);
            }
        });
        println!("COVERLEAD handover: {was:?} then {:?}, first {:?}", d.cover, d.first);
        assert!(was.is_some() && d.cover.is_some() && d.cover != was, "no one took over from {was:?}: {d:?}");
        assert_eq!(d.first, d.cover);
    }

    #[test]
    fn coverlead_a_pair_shares_the_door_one_on_the_opening_the_other_at_the_leaf() {
        let Some(mut s) = entry_scene("rm05", "13_doormetal02", 2, true, false) else { return };
        let d = watch_door(&mut s, 25.0, |_| {});
        println!("COVERLEAD pair: {d:?}");
        assert!(d.cover.is_some() && !d.aimers.is_empty());
        assert!(d.aimers.iter().all(|a| a.1 != Some(a.0)), "the owner worked the door: {:?}", d.aimers);
    }

    /// The owner struck as the door is being cracked for him
    fn hit_while_cracking(n: usize) {
        let Some(mut s) = entry_scene("rm05", "13_doormetal02", n, true, false) else { return };
        let mut at_hit = None;
        let d = watch_door(&mut s, 25.0, |s| {
            let Some(e) = entries(&s.squad).running.as_ref() else { return };
            if at_hit.is_none() && e.step == EntryStep::Crack && let (Some(c), Some(a)) = (e.cover, e.aimer) {
                s.sim.players[c].hp -= 1.0;
                at_hit = Some((c, a));
            }
        });
        let got = steps(&s.squad, s.edge);
        println!("COVERLEAD hit while cracking, {n} men: {at_hit:?}, {d:?}, steps {got:?}");
        let (_, cracker) = at_hit.expect("the door was cracked with an owner on it");
        assert!(got.contains(&EntryStep::Flow) && !got.contains(&EntryStep::Hold), "the door was left without a hand: {got:?}");
        assert!(n < 3 || d.cover != Some(cracker), "the man at the leaf was given the opening with another free: {d:?}");
    }

    #[test]
    fn coverlead_an_owner_hit_as_the_door_is_cracked_leaves_it_with_a_hand() {
        hit_while_cracking(3);
        hit_while_cracking(2);
    }

    /// The staged flow's lead while he is still outside: `each` is given him every tick until another
    /// owns the opening. Who it was, and what the door showed
    fn lead_outside(mut each: impl FnMut(&mut Scene, usize)) -> Option<(Scene, Option<usize>, Door)> {
        // Without `routeentry`: under it a man down at the doorway ends the entry, and nothing passes on
        let mut s = at_door("rm05", "13_doormetal02", 3, RoeSpeed::Normal, Switches { routeentry: false, ..lead_on(true) }, walled, |_| {})?;
        s.go_into(150.0);
        let f = s.edge().frame;
        let mut lead = None;
        let d = watch_door(&mut s, 25.0, |s| {
            let Some(e) = entries(&s.squad).running.as_ref() else { return };
            if lead.is_none() && e.flow_at.is_some() && let Some(c) = e.cover && f.depth(s.sim.players[c].player.pos) < -30.0 {
                lead = Some(c);
            }
            if let Some(c) = lead.filter(|_| e.cover == lead) {
                each(s, c);
            }
        });
        Some((s, lead, d))
    }

    #[test]
    fn coverlead_a_lead_who_falls_outside_after_the_flow_began_is_replaced() {
        let Some((_, lead, d)) = lead_outside(|s, c| s.sim.players[c].hp = 0.0) else { return };
        println!("COVERLEAD lead falls outside: {lead:?}, {d:?}");
        assert!(lead.is_some() && d.cover != lead, "no one took over from {lead:?}: {d:?}");
        assert_eq!(d.first, d.cover);
    }

    #[test]
    fn coverlead_a_lead_held_outside_is_not_passed_and_then_replaced() {
        let mut held = None;
        let mut since = 0.0;
        let Some((_, lead, d)) = lead_outside(|s, c| {
            let at = *held.get_or_insert_with(|| {
                since = s.sim.time;
                s.sim.players[c].player.pos
            });
            s.sim.players[c].player = Player::new(at);
        }) else { return };
        println!("COVERLEAD lead held outside: {lead:?}, {d:?}, held since {since}");
        assert!(lead.is_some() && d.cover != lead, "he was not replaced: {d:?}");
        assert_eq!(d.first, d.cover, "another passed him");
    }

    #[test]
    fn coverlead_the_opening_is_taken_for_slowness_only_once() {
        let Some(mut s) = at_door("rm05", "13_doormetal02", 3, RoeSpeed::Normal, Switches { routeentry: false, ..lead_on(true) }, walled, |_| {}) else { return };
        s.go_into(150.0);
        let f = s.edge().frame;
        // The first two to own the opening are held where they stand
        let (mut held, mut changes, mut owner) = (Vec::<(usize, V3)>::new(), 0, None);
        for _ in 0..(25.0 / TICK) as usize {
            s.tick();
            if let Some(e) = entries(&s.squad).running.as_ref().filter(|e| e.flow_at.is_some()) && let Some(c) = e.cover {
                changes += u32::from(owner.is_some_and(|o| o != c));
                owner = Some(c);
                if held.len() < 2 && held.iter().all(|h| h.0 != c) && f.depth(s.sim.players[c].player.pos) < -30.0 {
                    held.push((c, s.sim.players[c].player.pos));
                }
            }
            for &(c, at) in &held {
                s.sim.players[c].player = Player::new(at);
            }
        }
        assert!(changes <= 1, "the opening changed hands {changes} times");
    }

    #[test]
    fn coverlead_a_lead_the_player_takes_over_is_not_waited_for() {
        let Some(mut s) = entry_scene("rm05", "13_doormetal02", 3, true, false) else { return };
        let f = s.edge().frame;
        let mut lead = None;
        for _ in 0..(20.0 / TICK) as usize {
            s.tick();
            let Some(e) = entries(&s.squad).running.as_ref() else { continue };
            if e.flow_at.is_some() && let Some(c) = e.cover && f.depth(s.sim.players[c].player.pos) < -30.0 {
                lead = Some(c);
                break;
            }
        }
        let lead = lead.expect("a flow with its lead outside");
        s.squad.members.retain(|m| m.slot != lead);
        for _ in 0..(8.0 / TICK) as usize {
            let input: Input = stand(&s.sim);
            s.squad.tick(&mut s.sim, lead, input);
            if let Some(e) = entries(&s.squad).running.as_ref() {
                assert!(e.inside.iter().all(|i| i.0 != lead), "the player is still in the entry's file");
                assert!(e.cover != Some(lead));
            }
        }
        let got = steps(&s.squad, s.edge);
        assert!(got.contains(&EntryStep::Dominate), "the entry waited for the player: {got:?}");
    }

    #[test]
    fn coverlead_a_pair_with_the_thrower_first_keeps_the_owner_off_the_leaf() {
        let Some(mut s) = at_door("rm05", "13_doormetal02", 2, RoeSpeed::Normal, lead_on(true), walled, |_| {}) else { return };
        let first = s.slots()[0];
        carry(&mut s.sim, first, GrenadeDef::frag(), 2);
        let at = s.sim.doors[s.door].center(0.0);
        s.squad.push_front(Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at });
        let (mut worked, mut thrower) = (false, None);
        for _ in 0..(30.0 / TICK) as usize {
            s.tick();
            if let Some(e) = entries(&s.squad).running.as_ref() {
                thrower = thrower.or(e.thrower);
                if let (Some(c), Some(a)) = (e.cover, e.aimer) {
                    worked = true;
                    assert_ne!(a, c, "the owner was given the leaf with the other man free to work it (thrower {thrower:?})");
                }
            }
        }
        assert_eq!(thrower, Some(first), "the scene's thrower is not the first in file");
        assert!(worked, "no one worked the leaf");
    }

    // Carried through is a man seen to pass the doorway between its jambs, not one found past it
    #[test]
    fn a_man_is_through_only_when_seen_to_pass_between_the_jambs() {
        let d = Doorway::new([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 100.0).expect("a doorway");
        let at = |depth: f32, across: f32| {
            let p = d.inside(depth);
            [p[0] + d.along[0] * across, p[1], p[2] + d.along[2] * across]
        };
        assert!(passed(at(-20.0, 0.0), at(5.0, 0.0), &d));
        assert!(!passed(at(30.0, 0.0), at(40.0, 0.0), &d), "found past it: he came by another way");
        assert!(!passed(at(-20.0, 240.0), at(5.0, 240.0), &d), "past its line, but beside it");
        assert!(!passed(at(-20.0, 0.0), at(-5.0, 0.0), &d));
    }

    // Par+ rainbow_ai: a team on its plan goes into a room by its entry

    /// Three men of a plan's team before `door_name`, its leg a point just inside the doorway, closer
    /// to every man than the way planner is asked for
    fn plan_scene(map: &str, door_name: &str, routeentry: bool, open: bool, pick: impl Fn(&DoorEdge, &Rooms) -> bool) -> Option<(Scene, V3)> {
        let mut s = at_door(map, door_name, 3, RoeSpeed::Normal, Switches { routeentry, ..on(true) }, pick, |sim| {
            if open {
                let d = sim.doors.iter().position(|d| d.name == door_name).unwrap();
                sim.door_states[d].open = 1.0;
            }
        })?;
        let f = s.edge().frame;
        // The point itself: a shut leaf would move a spot looked for on the floor
        let inn = f.inside(20.0);
        let legs = [Step::MoveTo { at: inn, flag: 1 }];
        s.squad.set_plan(0, &legs, false);
        Some((s, inn))
    }

    fn plan_entry(open: bool) {
        for routeentry in [false, true] {
            let Some((mut s, _)) = plan_scene("rm05", "13_doormetal02", routeentry, open, walled) else { return };
            // The room not looked into before
            let d = watch_door(&mut s, 25.0, |_| {});
            let got = steps(&s.squad, s.edge);
            println!("ROUTEENTRY plan leg, open {open}, {routeentry}: steps {got:?}, first {:?}, owner {:?}", d.first, d.cover);
            if routeentry {
                assert!(got.contains(&EntryStep::Flow), "no entry went in: {got:?}");
                assert_eq!(d.first, d.cover, "the man on the opening did not go first");
            } else {
                assert!(got.is_empty(), "an entry began with the part off: {got:?}");
            }
        }
    }

    #[test]
    fn routeentry_a_plan_leg_into_a_room_through_an_open_door_is_an_entry() {
        plan_entry(true);
    }

    #[test]
    fn routeentry_a_plan_leg_into_a_room_through_a_shut_door_is_an_entry() {
        plan_entry(false);
    }

    /// A door and the edge of it into a room over the open-ground size with a roof on it
    fn roofed_hall(maps: &[&'static str]) -> Option<(&'static str, String)> {
        for &map in maps {
            let (sim, _) = level(map)?;
            for name in sim.doors.iter().map(|d| d.name.clone()).collect::<Vec<_>>() {
                let pick = |e: &DoorEdge, rooms: &Rooms| rooms.room(e.room).is_some_and(|r| r.open && !r.edges.is_empty());
                let Some(s) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| at_door(map, &name, 3, RoeSpeed::Normal, on(true), pick, |_| {}))).ok().flatten() else { continue };
                let e = s.edge();
                if !s.squad.outdoors(&s.sim, &[e.frame.inside(LOOK_DEPTH)])[0] && !e.doors.iter().any(|d| s.sim.gadgets.locked.contains(d)) {
                    return Some((map, name));
                }
            }
        }
        None
    }

    #[test]
    fn routeentry_a_room_under_a_roof_is_a_room_however_large() {
        if level("rm05").is_none() {
            return;
        }
        let (map, door) = roofed_hall(&["rm05", "rm02", "cl01", "bt02", "rm01"]).expect("a large roofed room behind a door");
        let pick = |e: &DoorEdge, rooms: &Rooms| rooms.room(e.room).is_some_and(|r| r.open && !r.edges.is_empty());
        for routeentry in [false, true] {
            let Some(s) = at_door(map, &door, 3, RoeSpeed::Normal, Switches { routeentry, ..on(true) }, pick, |_| {}) else { return };
            let rooms = &s.squad.tactical().unwrap().maps.rooms;
            let got = walks_through(&s.squad, &s.sim, rooms, &s.edge());
            println!("ROUTEENTRY roofed {map} {door}, {routeentry}: walks through {got}");
            assert_eq!(got, !routeentry);
        }
    }

    #[test]
    fn routeentry_a_team_that_keeps_to_the_player_takes_no_doorway_from_the_plan() {
        let Some((mut s, inn)) = plan_scene("rm05", "13_doormetal02", true, false, walled) else { return };
        s.squad.set_plan(0, &[Step::MoveTo { at: inn, flag: 1 }], true);
        watch_door(&mut s, 8.0, |_| {});
        assert!(steps(&s.squad, s.edge).is_empty(), "an entry from a plan no one is running: {:?}", steps(&s.squad, s.edge));
    }

    #[test]
    fn routeentry_the_plan_waits_while_the_entry_stands() {
        let Some((mut s, inn)) = plan_scene("rm05", "13_doormetal02", true, false, walled) else { return };
        let mut held = false;
        for _ in 0..(18.0 / TICK) as usize {
            s.tick();
            if let Some(e) = s.squad.elite.as_mut().and_then(|st| st.team.entry.running.as_mut()) {
                // An entry that stands as long as a route's may
                e.step = EntryStep::Hold;
                held = true;
            }
        }
        assert!(held, "no entry began");
        assert!(matches!(s.squad.team.current(), Some(Step::MoveTo { at, .. }) if flat(*at, inn) < 1.0), "the plan gave up its leg: {:?}", s.squad.team.current());
    }

    // A hostage may be behind any door: a terrorist who hears the drill shoots him
    #[test]
    fn routeentry_with_a_hostage_about_a_plan_team_does_not_stop_to_stack() {
        let Some((mut s, _)) = plan_scene("rm05", "13_doormetal02", true, false, walled) else { return };
        with_a_hostage(&mut s.sim);
        watch_door(&mut s, 12.0, |_| {});
        assert!(steps(&s.squad, s.edge).is_empty(), "the team drilled a door with a hostage about: {:?}", steps(&s.squad, s.edge));
    }

    #[test]
    fn the_players_hand_on_the_door_wins_while_it_is_cracked() {
        let Some((mut s, _)) = plan_scene("rm05", "13_doormetal02", true, false, walled) else { return };
        let mut pressed = None;
        for _ in 0..(20.0 / TICK) as usize {
            s.tick();
            let at_crack = entries(&s.squad).running.as_ref().is_some_and(|e| e.step == EntryStep::Crack);
            if pressed.is_none() && at_crack && s.sim.door_states[s.door].open > 0.0 {
                s.sim.door_states[s.door].head(true);
                pressed = Some(s.sim.time);
            }
            assert!(pressed.is_none() || s.sim.door_states[s.door].target() >= 1.0, "the leaf was turned back to {}", s.sim.door_states[s.door].target());
        }
        assert!(pressed.is_some(), "the door was never cracked");
    }

    /// The team put close before the doorway, the point man nearest
    fn close_up(s: &mut Scene) {
        let f = s.edge().frame;
        for (k, c) in s.slots().into_iter().enumerate() {
            let p = f.inside(-110.0 - 70.0 * k as f32);
            let at = floor_near(&s.sim, p, f.centre[1]).expect("floor before the door");
            s.sim.players[c].player = Player::new(at);
        }
    }

    /// Whether an entry ever began at the scene's doorway in `secs`
    fn drilled(s: &mut Scene, secs: f32) -> bool {
        for _ in 0..(secs / TICK) as usize {
            s.tick();
        }
        !steps(&s.squad, s.edge).is_empty()
    }

    #[test]
    fn routeentry_a_team_waiting_for_a_go_code_drills_no_door_before_it() {
        let Some((mut s, inn)) = plan_scene("rm05", "13_doormetal02", true, false, walled) else { return };
        close_up(&mut s);
        s.squad.set_plan(0, &[Step::WaitFor { code: 0 }, Step::MoveTo { at: inn, flag: 1 }], false);
        assert!(!drilled(&mut s, 10.0), "drilled before the go code: {:?}", steps(&s.squad, s.edge));
        s.squad.give_go_code(&s.sim, 0);
        assert!(drilled(&mut s, 10.0), "no entry after the go code");
    }

    #[test]
    fn routeentry_a_team_on_a_post_stays_on_it() {
        let Some((mut s, inn)) = plan_scene("rm05", "13_doormetal02", true, false, walled) else { return };
        close_up(&mut s);
        let post = s.sim.players[s.slots()[0]].player.pos;
        s.squad.set_plan(0, &[Step::Cover { at: post, watch: inn, code: 0 }, Step::MoveTo { at: inn, flag: 1 }], false);
        assert!(!drilled(&mut s, 10.0), "drilled from its post: {:?}", steps(&s.squad, s.edge));
    }

    // A long leg's doorway comes from the way planner, not from the plan's points
    #[test]
    fn routeentry_with_a_hostage_about_a_long_leg_is_not_drilled_either() {
        for hostage in [false, true] {
            let Some((mut s, _)) = plan_scene("rm05", "13_doormetal02", true, false, walled) else { return };
            close_up(&mut s);
            s.tick();
            if hostage {
                with_a_hostage(&mut s.sim);
            }
            let edge = s.edge;
            let st = s.squad.elite.as_mut().expect("elite");
            st.team.entry = Default::default();
            st.team.moving.edges = vec![Some(edge)];
            st.team.moving.looked_into.clear();
            let maps = s.squad.tactical().expect("the maps").maps.clone();
            let got = begin(&s.squad, &s.sim, &maps.rooms, &EntryState::default(), HUMAN);
            assert_eq!(got.is_some(), !hostage, "hostage {hostage}: {got:?}");
        }
    }

    #[test]
    fn a_team_the_player_sends_past_a_doorway_walks_there() {
        let Some(mut s) = entry_scene("rm05", "13_doormetal02", 3, true, false) else { return };
        s.squad.team.note_player_sent();
        assert!(!drilled(&mut s, 12.0), "drilled on the player's order to go: {:?}", steps(&s.squad, s.edge));
    }

    #[test]
    fn routeentry_switched_off_ends_its_entry() {
        let Some((mut s, _)) = plan_scene("rm05", "13_doormetal02", true, false, walled) else { return };
        for _ in 0..(10.0 / TICK) as usize {
            s.tick();
            if entries(&s.squad).running.is_some() {
                break;
            }
        }
        assert!(entries(&s.squad).running.is_some(), "no entry began");
        s.squad.set_switches(Switches { routeentry: false, ..on(true) });
        s.tick();
        assert!(entries(&s.squad).running.is_none(), "the entry runs on");
    }

    #[test]
    fn a_plans_entry_ends_when_the_team_comes_to_a_wait_or_a_post() {
        for routeentry in [true, false] {
            for post in [false, true] {
                let Some((mut s, inn)) = plan_scene("rm05", "13_doormetal02", true, false, walled) else { return };
                for _ in 0..(10.0 / TICK) as usize {
                    s.tick();
                    if entries(&s.squad).running.is_some() {
                        break;
                    }
                }
                assert!(entries(&s.squad).running.is_some(), "no entry began");
                if !routeentry {
                    // (with the part off an entry of the planner's own way runs on the same road)
                    s.squad.switches.routeentry = false;
                    s.squad.elite.as_mut().expect("elite").team.entry.running.as_mut().expect("running").by_route = false;
                }
                let at = s.sim.players[s.slots()[0]].player.pos;
                let step = if post { Step::Cover { at, watch: inn, code: 0 } } else { Step::WaitFor { code: 0 } };
                s.squad.set_plan(0, &[step], false);
                s.tick();
                s.tick();
                assert!(entries(&s.squad).running.is_none(), "routeentry {routeentry}, post {post}: the entry runs on");
            }
        }
    }

    #[test]
    fn a_man_down_at_a_searchs_bang_ends_it() {
        let Some(mut s) = search_scene(true, 3) else { return };
        s.squad.meet_door_now(&s.sim, s.door);
        let f = s.edge().frame;
        let banging = |s: &Scene| entries(&s.squad).running.as_ref().is_some_and(|e| e.step == EntryStep::Bang);
        for _ in 0..(20.0 / TICK) as usize {
            s.tick();
            if banging(&s) {
                break;
            }
        }
        assert!(banging(&s), "no bang: {:?}", steps(&s.squad, s.edge));
        assert!(entries(&s.squad).running.as_ref().is_some_and(|e| e.why == Why::Order), "not the order's drill");
        let c = s.slots()[1];
        s.sim.players[c].player.pos = f.inside(-60.0);
        s.sim.players[c].hp = 0.0;
        s.tick();
        s.tick();
        for _ in 0..(2.0 / TICK) as usize {
            s.tick();
            assert!(!banging(&s), "the bang runs on at {}", s.sim.time);
        }
    }

    #[test]
    fn a_man_down_in_the_flow_after_a_searchs_bang_ends_it() {
        let Some(mut s) = search_scene(true, 3) else { return };
        s.squad.meet_door_now(&s.sim, s.door);
        let f = s.edge().frame;
        let flowing = |s: &Scene| entries(&s.squad).running.as_ref().is_some_and(|e| e.why == Why::Order && e.step == EntryStep::Flow) && s.squad.team.room_step().is_none();
        for _ in 0..(30.0 / TICK) as usize {
            s.tick();
            if flowing(&s) {
                break;
            }
        }
        assert!(flowing(&s), "no flow past the grenade step: {:?}", steps(&s.squad, s.edge));
        let c = s.slots()[1];
        s.sim.players[c].player.pos = f.inside(-60.0);
        s.sim.players[c].hp = 0.0;
        for _ in 0..3 {
            s.tick();
        }
        assert!(entries(&s.squad).running.is_none(), "the drill runs on");
    }

    #[test]
    fn a_search_ended_by_the_players_order_keeps_the_same_step_he_gave() {
        let Some(mut s) = search_scene(false, 3) else { return };
        s.squad.meet_door_now(&s.sim, s.door);
        let step = s.squad.team.next_step().cloned().expect("the search queued no step");
        // The player's order for the same thing at the same door, then the search's end
        s.squad.push_front(step.clone());
        s.squad.finish_search_by_order(&mut s.sim);
        assert_eq!(s.squad.team.next_step().cloned(), Some(step), "the player's order went with the search's");
    }

    #[test]
    fn switching_the_entries_off_leaves_no_team_waiting_for_clear_calls() {
        let Some(mut s) = entry_scene("rm05", "13_doormetal02", 3, true, false) else { return };
        s.tick();
        s.squad.elite.as_mut().expect("elite").team.entry.clear_wait = true;
        s.squad.set_switches(Switches { entries: false, ..on(true) });
        s.tick();
        assert!(!s.squad.entry_clear_wait(), "the team still waits");
    }

    #[test]
    fn with_routeentry_off_the_players_go_holds_back_no_entry() {
        let Some(mut s) = entry_scene("rm05", "13_doormetal02", 3, true, false) else { return };
        close_up(&mut s);
        s.squad.team.note_player_sent();
        s.tick();
        s.squad.switches.routeentry = false;
        let edge = s.edge;
        let st = s.squad.elite.as_mut().expect("elite");
        st.team.entry = Default::default();
        st.team.moving.edges = vec![Some(edge)];
        st.team.moving.looked_into.clear();
        let maps = s.squad.tactical().expect("the maps").maps.clone();
        assert!(matches!(s.squad.order, Order::Go { .. }), "no order to go");
        assert!(begin(&s.squad, &s.sim, &maps.rooms, &EntryState::default(), HUMAN).is_some(), "the order held the entry back");
    }

    #[test]
    fn parts_switched_off_leave_no_doorway_kept_off() {
        for entries_too in [false, true] {
            let Some((mut s, _)) = plan_scene("rm05", "13_doormetal02", true, false, walled) else { return };
            let edge = s.edge;
            s.tick();
            let now = s.sim.time;
            s.squad.elite.as_mut().expect("elite").team.entry.deadly.push((edge, now));
            s.tick();
            assert!(s.squad.members.iter().all(|m| !m.keep_off.is_empty()), "nothing kept off");
            s.squad.set_switches(Switches { routeentry: false, entries: !entries_too, ..on(true) });
            s.tick();
            assert!(s.squad.members.iter().all(|m| m.keep_off.is_empty()), "entries off {entries_too}: still kept off");
        }
    }

    #[test]
    fn a_plan_team_does_not_follow_a_man_down_at_its_doorway() {
        let Some((mut s, _)) = plan_scene("rm05", "13_doormetal02", true, false, walled) else { return };
        let (f, slots) = (s.edge().frame, s.slots());
        let mut fell = None;
        for _ in 0..(20.0 / TICK) as usize {
            s.tick();
            let flowing = entries(&s.squad).running.as_ref().is_some_and(|e| e.step == EntryStep::Flow);
            if flowing && let Some(&c) = slots.iter().find(|&&c| f.depth(s.sim.players[c].player.pos) > -40.0) {
                s.sim.players[c].hp = 0.0;
                fell = Some(c);
                break;
            }
        }
        let fell = fell.expect("nobody got to the doorway");
        let across = |p: V3| (p[0] - f.centre[0]) * f.along[0] + (p[2] - f.centre[2]) * f.along[2];
        let mut went = Vec::new();
        for _ in 0..(8.0 / TICK) as usize {
            let was: Vec<V3> = slots.iter().map(|&c| s.sim.players[c].player.pos).collect();
            s.tick();
            for (&c, was) in slots.iter().zip(was).filter(|&(&c, _)| c != fell) {
                let now = s.sim.players[c].player.pos;
                if f.depth(was) <= 0.0 && f.depth(now) > 0.0 && across(now).abs() <= f.width * 0.5 {
                    went.push(c);
                }
            }
        }
        assert!(went.is_empty(), "a man followed through the doorway: {went:?}");
        assert!(entries(&s.squad).running.is_none(), "the entry runs on");
    }

    #[test]
    fn a_plan_team_goes_on_after_the_doorway_it_left() {
        left_doorway("13_doormetal02");
        left_doorway("20_doormetal01");
    }

    /// A place of the walk grid that no way leads to from where the team stands
    fn cut_off(s: &Scene) -> V3 {
        let grid = &s.squad.nav.as_ref().expect("a way planner").grid;
        let from = s.sim.players[s.slots()[0]].player.pos;
        let all = || (0..grid.len() as u32).map(|i| (i, grid.at(i)));
        let start = all().min_by(|a, b| flat(a.1, from).total_cmp(&flat(b.1, from)).then((a.1[1] - from[1]).abs().total_cmp(&(b.1[1] - from[1]).abs()))).expect("a grid").0;
        all().filter(|&(i, _)| !grid.joined(start, i)).map(|p| p.1).max_by(|a, b| flat(*a, from).total_cmp(&flat(*b, from))).expect("a place cut off")
    }

    /// The seconds until the team's one leg, to a place with no way to it, is given up; a doorway is
    /// kept off from the start when `bar`
    fn gives_up_after(bar: bool) -> Option<f32> {
        let Some((mut s, _)) = plan_scene("rm05", "13_doormetal02", true, false, walled) else { return None };
        let at = cut_off(&s);
        // Without the level's own file, whose rule for a man stuck against a wall gives a point up sooner
        s.sim.sht = None;
        // As a mission's plan runs
        s.sim.plan_execution = true;
        s.squad.set_plan(0, &[Step::MoveTo { at, flag: 1 }], false);
        if bar {
            let (edge, now) = (s.edge, s.sim.time);
            s.squad.elite.as_mut().unwrap().team.entry.deadly.push((edge, now));
        }
        let began = s.sim.time;
        for _ in 0..(200.0 / TICK) as usize {
            s.tick();
            if s.squad.team.finished == s.squad.team.planned {
                return Some(s.sim.time - began);
            }
        }
        panic!("the point was never given up: {:?}", s.squad.team.current());
    }

    #[test]
    fn a_point_with_no_way_is_given_up_when_no_doorway_is_kept_off() {
        let Some(after) = gives_up_after(false) else { return };
        assert!(after < 30.0, "given up after {after:.1} s");
    }

    #[test]
    fn a_point_with_no_way_is_given_up_when_the_bar_has_lasted_its_time() {
        let Some(after) = gives_up_after(true) else { return };
        let wait = crate::sim::squad::search::DOOR_FEAR;
        assert!(after >= wait - 1.0 && after < wait + 30.0, "given up after {after:.1} s");
    }

    /// A man falls at the doorway of a plan's walk with no other way in: the team stands off it for as
    /// long as such a doorway is kept off, is not put back past it, and then runs its plan out
    fn left_doorway(door: &str) {
        let Some((mut s, inn)) = plan_scene("rm05", door, true, false, walled) else { return };
        let (f, slots) = (s.edge().frame, s.slots());
        let start = s.sim.players[slots[0]].player.pos;
        // A point well past the doorway, so that nobody short of it counts as there
        let room = s.edge().room;
        let inn = [250.0, 200.0, 300.0, 150.0]
            .iter()
            .filter_map(|&d| floor_near(&s.sim, f.inside(d), inn[1]))
            .find(|&p| s.sim.standing_rooms(p, None).0.contains(&room))
            .expect("floor well inside the room");
        // (as a mission's plan runs: a go code given on the way counts)
        s.sim.plan_execution = true;
        s.squad.set_plan(0, &[Step::MoveTo { at: inn, flag: 1 }, Step::WaitFor { code: 0 }, Step::MoveTo { at: start, flag: 1 }], false);
        let mut fell = None;
        for _ in 0..(20.0 / TICK) as usize {
            s.tick();
            let flowing = entries(&s.squad).running.as_ref().is_some_and(|e| e.step == EntryStep::Flow);
            if flowing && let Some(&c) = slots.iter().find(|&&c| f.depth(s.sim.players[c].player.pos) > -40.0) {
                s.sim.players[c].hp = 0.0;
                fell = Some(c);
                break;
            }
        }
        let fell = fell.expect("nobody got to the doorway");
        s.squad.give_go_code(&s.sim, 0);
        let fell_at = s.sim.time;
        let mut through = None;
        for _ in 0..(200.0 / TICK) as usize {
            s.tick();
            if through.is_none() && slots.iter().any(|&c| c != fell && s.sim.standing_rooms(s.sim.players[c].player.pos, None).0.contains(&room)) {
                through = Some(s.sim.time - fell_at);
            }
        }
        let wait = crate::sim::squad::search::DOOR_FEAR;
        assert!(through.is_some_and(|t| t >= wait - 1.0), "{door}: in again after {through:?} s");
        assert_eq!(s.squad.team.finished, s.squad.team.planned, "{door}: the plan did not run out: {:?}", s.squad.team.current());
    }

    #[test]
    fn searchentry_a_man_down_counts_whatever_his_part_and_from_the_crack_on() {
        for step in [EntryStep::Crack, EntryStep::Flow] {
            let Some(mut s) = search_scene(true, 0) else { return };
            s.squad.meet_door_now(&s.sim, s.door);
            let slots = s.slots();
            let mut fell = false;
            for _ in 0..(20.0 / TICK) as usize {
                s.tick();
                let f = s.edge().frame;
                let Some(e) = s.squad.elite.as_mut().and_then(|st| st.team.entry.running.as_mut()).filter(|e| e.step == step) else { continue };
                let &c = slots.iter().min_by(|&&a, &&b| flat(s.sim.players[a].player.pos, f.centre).total_cmp(&flat(s.sim.players[b].player.pos, f.centre))).unwrap();
                // A man of the hallway: neither among those going in nor of the stack
                e.inside.retain(|x| x.0 != c);
                e.stack.retain(|x| x.0 != c);
                s.sim.players[c].hp = 0.0;
                fell = true;
                break;
            }
            assert!(fell, "the entry never came to {step:?}: {:?}", steps(&s.squad, s.edge));
            s.tick();
            s.tick();
            assert!(entries(&s.squad).running.is_none(), "{step:?}: the entry runs on");
        }
    }

    #[test]
    fn a_door_that_stands_wide_of_the_crack_is_looked_through_and_not_waited_on() {
        let Some((mut s, _)) = plan_scene("rm05", "13_doormetal02", true, false, walled) else { return };
        let mut put = false;
        for _ in 0..(20.0 / TICK) as usize {
            s.tick();
            // Someone puts the leaf wide, past the crack, once
            if !put && entries(&s.squad).running.as_ref().is_some_and(|e| e.step == EntryStep::Crack) {
                // (late in the crack: its age must not count against the look)
                let e = s.squad.elite.as_mut().and_then(|st| st.team.entry.running.as_mut()).expect("running");
                e.step_began -= CRACK_LOOK;
                s.sim.door_states[s.door].open = 0.7;
                s.sim.door_states[s.door].set_aim(0.7);
                put = true;
            }
            assert!(!put || s.sim.door_states[s.door].target() >= 0.7, "the leaf was turned back to {}", s.sim.door_states[s.door].target());
        }
        let log = entries(&s.squad).log.clone();
        let at = |step: EntryStep| log.iter().find(|x| x.1 == s.edge && x.2 == step).map(|x| x.0);
        let (crack, look) = (at(EntryStep::Crack).expect("no crack"), at(EntryStep::Look));
        let flow = at(EntryStep::Flow);
        assert!(look.is_some_and(|l| flow.is_none_or(|f| f - l >= CRACK_LOOK - TICK)), "look at {look:?}, in at {flow:?}");
        assert!(look.is_some_and(|l| l - crack < CRACK_WAIT + 1.0), "crack at {crack}, look at {look:?}");
    }

    #[test]
    fn the_man_for_a_shut_door_out_of_its_reach_is_walked_to_the_leaf() {
        let Some((mut s, _)) = plan_scene("rm05", "13_doormetal02", true, false, walled) else { return };
        let mut moved = false;
        for _ in 0..(25.0 / TICK) as usize {
            s.tick();
            let f = s.edge().frame;
            if moved {
                continue;
            }
            if let Some(e) = s.squad.elite.as_mut().and_then(|st| st.team.entry.running.as_mut()) {
                // Every place of the stack well back from the door
                for x in &mut e.stack {
                    let back = f.inside(-320.0);
                    let across = f.across(x.1);
                    x.1 = [back[0] + f.along[0] * across, back[1], back[2] + f.along[2] * across];
                }
                moved = true;
            }
        }
        let got = steps(&s.squad, s.edge);
        assert!(moved, "no entry began");
        assert!(got.contains(&EntryStep::Flow), "the door was given up: {got:?}");
    }

    #[test]
    fn routeentry_an_entry_with_no_place_to_stack_keeps_its_men_where_they_stand() {
        let d = Doorway { centre: [0.0, 0.0, 0.0], normal: [0.0, 0.0, -1.0], along: [1.0, 0.0, 0.0], width: 100.0 };
        let stood = [(1, [200.0, 0.0, -200.0]), (2, [0.0, 0.0, -20.0])];
        // The man in the doorway's funnel is given no place there
        assert_eq!(stack_or_stood(Vec::new(), &stood, &d), vec![(1, [200.0, 0.0, -200.0])]);
        assert_eq!(stack_or_stood(vec![(2, [1.0, 0.0, 1.0])], &stood, &d), vec![(2, [1.0, 0.0, 1.0])]);
    }

    #[test]
    fn coverlead_the_thrower_never_owns_the_opening() {
        for n in [2, 3] {
            let Some(mut s) = at_door("rm05", "13_doormetal02", n, RoeSpeed::Normal, lead_on(true), walled, |_| {}) else { return };
            for slot in s.slots() {
                carry(&mut s.sim, slot, GrenadeDef::frag(), 2);
            }
            let at = s.sim.doors[s.door].center(0.0);
            s.squad.push_front(Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at });
            let (mut owned, mut first) = (0, None);
            let f = s.edge().frame;
            for _ in 0..(30.0 / TICK) as usize {
                s.tick();
                if let Some(e) = entries(&s.squad).running.as_ref() {
                    if let Some(c) = e.cover {
                        owned += 1;
                        assert_ne!(Some(c), e.thrower, "the thrower owns the opening");
                    }
                    if first.is_none() && e.blast.is_some() {
                        first = s.slots().into_iter().find(|&x| f.depth(s.sim.players[x].player.pos) > 0.0).map(|x| (x, e.cover));
                    }
                }
            }
            println!("COVERLEAD frag, {n} men: owned {owned} ticks, first {first:?}");
            assert!(owned > 0, "no one owned the opening");
            assert!(first.is_some_and(|(x, c)| Some(x) == c), "the owner was not first in: {first:?}");
        }
    }

    #[test]
    fn a_normal_entry_cracks_the_door_looks_then_flows_to_the_points() {
        for part in [true, false] {
            let Some(mut s) = at_door("rm05", "13_doormetal02", 3, RoeSpeed::Normal, on(part), walled, |_| {}) else { return };
            let f = s.edge().frame;
            s.go_into(150.0);
            let slots = s.slots();
            let (mut looked, mut flow_at, mut inside, mut funnel, mut past) = (Vec::new(), None, Vec::<usize>::new(), vec![0.0f32; 3], vec![None; 3]);
            for _ in 0..(25.0 / TICK) as usize {
                s.tick();
                let e = entries(&s.squad).running.clone();
                if let Some(e) = &e {
                    if e.step == EntryStep::Look {
                        looked.push(s.sim.door_states[s.door].open);
                    }
                    if flow_at.is_none() && e.flow_at.is_some() {
                        flow_at = e.flow_at;
                        inside = e.inside.iter().map(|i| i.0).collect();
                    }
                }
                if let Some(t0) = flow_at {
                    for (k, &slot) in slots.iter().enumerate() {
                        let feet = s.sim.players[slot].player.pos;
                        // From his own turn to go, a FLOW_GAP after the one ahead
                        let turn = inside.iter().position(|&x| x == slot).map_or(t0, |n| t0 + n as f32 * FLOW_GAP);
                        if e.is_some() && s.sim.time >= turn && in_funnel(&f, feet, HIT_RADIUS) {
                            funnel[k] += TICK;
                        }
                        if past[k].is_none() && f.depth(feet) > 0.0 {
                            past[k] = Some(s.sim.time);
                        }
                    }
                }
            }
            let got = steps(&s.squad, s.edge);
            println!("entries {part}: steps {got:?}, door through the look {:?}, flow at {flow_at:?}, entrants {inside:?} of {slots:?}, past {past:?}, in the funnel {funnel:?}", looked.first());
            if !part {
                assert!(got.is_empty(), "with the part off nothing enters: {got:?}");
                continue;
            }
            assert!(in_order(&got, &[EntryStep::Stack, EntryStep::Crack, EntryStep::Look, EntryStep::Flow, EntryStep::Dominate, EntryStep::Done]), "{got:?}");
            assert!(!looked.is_empty() && looked.iter().all(|o| (0.1..=0.4).contains(o)), "the door through the look: {looked:?}");
            let t0 = flow_at.expect("the flow began");
            assert!(!inside.is_empty(), "someone goes in");
            for &slot in &inside {
                let k = slots.iter().position(|&x| x == slot).unwrap();
                let at = past[k].unwrap_or_else(|| panic!("slot {slot} never went past the frame"));
                assert!(at - t0 <= 3.0, "slot {slot} went past the frame {:.2} s after the flow began", at - t0);
                // Ours: the plan asked for half a second; a run through the doorway on a diagonal to
                // a point along the far wall measures about 0.6 s here, never a stop
                assert!(funnel[k] <= 0.75, "slot {slot} spent {:.2} s in the funnel", funnel[k]);
            }
            // And no one else stands in it
            for (k, &slot) in slots.iter().enumerate() {
                if !inside_now(&inside, slot) {
                    assert!(funnel[k] <= 0.75, "slot {slot}, who does not go in, spent {:.2} s in the funnel", funnel[k]);
                }
            }
        }
    }

    /// What an entry at a shut door showed, for `Sim::operating_door`: seconds are from the scene's start
    #[derive(Debug, Default)]
    struct Hand {
        thrown: Option<(f32, f32)>,
        blast: Option<f32>,
        flow: Option<f32>,
        inside: Vec<(usize, f32)>,
        crack_men: Vec<usize>,
        steps: Vec<EntryStep>,
    }

    /// rm05's door from the side where its leaf swings away from the team (`away`) or at it, with each of three men
    /// carrying `grenade` when given one and the room ordered cleared with it, else the team sent in
    fn hand_entry(map: &str, away: bool, grenade: Option<Grenade>, rule: bool) -> Option<Hand> {
        let (sim, _) = level(map)?;
        let found = (0..sim.doors.len()).find_map(|d| {
            let (name, open) = (sim.doors[d].name.clone(), sim.doors[d].center(1.0));
            let pick = move |e: &DoorEdge, r: &Rooms| walled(e, r) && (e.frame.depth(open) > 0.0) == away;
            let locked = sim.gadgets.locked.contains(&d) || sim.auto_doors && sim.doors[d].auto;
            (!locked)
                .then(|| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| at_door(map, &name, 3, RoeSpeed::Normal, on(true), pick, |sim| (sim.operating_door, sim.motion_clock) = (rule, true)))).ok().flatten())
                .flatten()
        });
        let mut s = found.unwrap_or_else(|| panic!("{map}: no door swinging {}", if away { "away" } else { "at the team" }));
        let f = s.edge().frame;
        match grenade {
            Some(kind) => {
                let def = if kind == Grenade::Flashbang { GrenadeDef::flashbang() } else { GrenadeDef::frag() };
                for slot in s.slots() {
                    carry(&mut s.sim, slot, def.clone(), 2);
                }
                let at = s.sim.doors[s.door].center(0.0);
                s.squad.push_front(Step::GrenadeRoom { grenade: kind, n: -1, at });
            }
            None => s.go_into(150.0),
        }
        let mut got = Hand::default();
        for _ in 0..(30.0 / TICK) as usize {
            let events = s.tick();
            let now = s.sim.time;
            if got.thrown.is_none() && !s.sim.thrown.is_empty() {
                got.thrown = Some((now, s.sim.door_states[s.door].open));
            }
            if got.blast.is_none() && events.iter().any(|e| matches!(e, Event::Blast { .. })) {
                got.blast = Some(now);
            }
            if let Some(e) = entries(&s.squad).running.as_ref() {
                if e.step == EntryStep::Crack && s.sim.door_states[s.door].open == 0.0 {
                    if let Some(a) = e.aimer.filter(|a| got.crack_men.last() != Some(a)) {
                        got.crack_men.push(a);
                    }
                }
                if got.flow.is_none() {
                    got.flow = e.flow_at;
                }
            }
            for slot in s.slots() {
                if f.depth(s.sim.players[slot].player.pos) > 0.0 && !got.inside.iter().any(|i| i.0 == slot) {
                    got.inside.push((slot, now));
                }
            }
        }
        got.steps = steps(&s.squad, s.edge);
        Some(got)
    }

    fn entry_with_the_hand(grenade: Option<Grenade>) {
        let Some(long) = crate::sim::characters::load_motion("tau_dr").map(|_| 17.0 / crate::motion::MOTION_FPS) else { return };
        for away in [true, false] {
            let Some(off) = hand_entry("rm05", away, grenade, false) else { return };
            let Some(on) = hand_entry("rm05", away, grenade, true) else { return };
            assert!(on.crack_men.len() <= 1, "the door passed from man to man: {:?}", on.crack_men);
            assert_eq!(on.inside.len(), off.inside.len(), "as many go in");
            if let Some((_, open)) = on.thrown {
                assert!(open > 0.0, "thrown at a shut leaf");
            }
            assert_eq!(on.thrown.is_some(), off.thrown.is_some());
            assert_eq!(on.blast.is_some(), off.blast.is_some());
            // Later by his motion and no more, but for the walk's own tick or two: the flow, and the two who are in
            // with it (a third comes when he is ready, seconds after)
            assert!(on.flow.zip(off.flow).is_none_or(|(a, b)| a - b <= long + 0.25), "flow {:?}, {:?} without the hand", on.flow, off.flow);
            for (a, b) in on.inside.iter().zip(&off.inside).take(2) {
                assert!(a.1 - b.1 <= long + 0.25, "in at {:.2}, {:.2} without the hand", a.1, b.1);
            }
        }
    }

    #[test]
    fn an_entry_with_a_flashbang_waits_for_the_hand_and_goes_in_as_before() {
        entry_with_the_hand(Some(Grenade::Flashbang));
    }

    #[test]
    fn a_frag_entry_waits_for_the_hand_and_goes_in_as_before() {
        entry_with_the_hand(Some(Grenade::FragGrenade));
    }

    #[test]
    fn an_entry_with_no_grenade_waits_for_the_hand_and_goes_in_as_before() {
        entry_with_the_hand(None);
    }

    #[test]
    fn a_search_goes_through_a_shut_door_with_the_hand_on_it() {
        let Some(mut s) = search_scene(true, 0) else { return };
        (s.sim.operating_door, s.sim.motion_clock) = (true, true);
        s.squad.meet_door_now(&s.sim, s.door);
        let (got, ..) = search_run(&mut s, 30.0);
        assert!(in_order(&got, &[EntryStep::Crack, EntryStep::Flow]), "{got:?}");
        assert!(s.sim.door_states[s.door].open > 0.0);
    }

    #[test]
    fn a_blitz_entry_flows_without_stacking() {
        let Some(mut s) = at_door("rm05", "13_doormetal02", 3, RoeSpeed::Blitz, on(true), walled, |_| {}) else { return };
        let f = s.edge().frame;
        s.go_into(150.0);
        let slots = s.slots();
        let (mut began, mut first_in) = (None, None);
        for _ in 0..(15.0 / TICK) as usize {
            s.tick();
            if began.is_none() && entries(&s.squad).running.is_some() {
                began = Some(s.sim.time);
            }
            if first_in.is_none() && slots.iter().any(|&x| f.depth(s.sim.players[x].player.pos) > 30.0) {
                first_in = Some(s.sim.time);
            }
        }
        let got = steps(&s.squad, s.edge);
        println!("steps {got:?}, began {began:?}, first in {first_in:?}");
        assert_eq!(got.first(), Some(&EntryStep::Flow), "{got:?}");
        assert!(!got.iter().any(|g| matches!(g, EntryStep::Stack | EntryStep::Crack | EntryStep::Look | EntryStep::Hold)), "{got:?}");
        assert!(in_order(&got, &[EntryStep::Flow, EntryStep::Dominate, EntryStep::Done]), "{got:?}");
        let (b, i) = (began.expect("an entry"), first_in.expect("in"));
        assert!(i - b <= 4.0, "the first went in {:.2} s after the entry began", i - b);
    }

    /// The frag order at rm05's stack door, the team stacked beside it; each member carries frags
    fn frag_scene(part: bool, tweak: impl FnOnce(&mut Sim)) -> Option<Scene> {
        let mut s = at_door("rm05", "13_doormetal02", 3, RoeSpeed::Normal, on(part), walled, tweak)?;
        for slot in s.slots() {
            carry(&mut s.sim, slot, GrenadeDef::frag(), 2);
        }
        let at = s.sim.doors[s.door].center(0.0);
        s.squad.push_front(Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at });
        Some(s)
    }

    #[test]
    fn an_order_whose_throw_passes_to_another_man_is_entered_on_his_bang() {
        let Some(mut s) = frag_scene(true, |_| {}) else { return };
        let slots = s.slots();
        let mut handed = None;
        let mut seen = false;
        for _ in 0..(40.0 / TICK) as usize {
            s.tick();
            if handed.is_none()
                && let Some(was) = entries(&s.squad).running.as_ref().and_then(|e| e.thrower)
            {
                // The one who was to throw no longer is
                let to = *slots.iter().find(|&&x| x != was).expect("another man");
                s.squad.team.hand_room_step(to);
                handed = Some(to);
            }
            seen |= entries(&s.squad).running.as_ref().is_some_and(|e| e.thrown_seen && e.thrower == handed);
        }
        assert!(handed.is_some(), "the order was entered");
        assert!(seen, "the entry saw the new man's grenade, to go in on its bang: {:?}", room_words(&s.squad, 0));
    }

    #[test]
    fn a_frag_order_cracks_throws_through_the_gap_and_goes_on_the_bang() {
        for part in [true, false] {
            let Some(mut s) = frag_scene(part, |_| {}) else { return };
            let f = s.edge().frame;
            let slots = s.slots();
            let (mut thrown, mut blast, mut flow, mut first_in, mut at_throw) = (None, None, None, None, Vec::new());
            let mut moved = 0.0f32;
            for _ in 0..(30.0 / TICK) as usize {
                let events = s.tick();
                let now = s.sim.time;
                if thrown.is_none() && !s.sim.thrown.is_empty() {
                    thrown = Some((now, s.sim.door_states[s.door].open));
                    at_throw = slots.iter().map(|&x| s.sim.players[x].player.pos).collect();
                }
                if blast.is_none() {
                    blast = events.iter().find_map(|e| match e { Event::Blast { point, .. } => Some((now, *point)), _ => None });
                }
                if thrown.is_some() && blast.is_none() {
                    for (k, &x) in slots.iter().enumerate() {
                        moved = moved.max(flat(s.sim.players[x].player.pos, at_throw[k]));
                    }
                }
                if part && flow.is_none() && entries(&s.squad).running.as_ref().is_some_and(|e| e.step == EntryStep::Flow) {
                    flow = Some(now);
                }
                if blast.is_some() && first_in.is_none() && slots.iter().any(|&x| f.depth(s.sim.players[x].player.pos) > 0.0) {
                    first_in = Some(now);
                }
                if part && blast.is_some() && first_in.is_none() && ((now / TICK) as u64) % 20 == 0 {
                    if let Some(e) = entries(&s.squad).running.as_ref() {
                        let at: Vec<(i32, i32)> = slots.iter().map(|&x| { let p = s.sim.players[x].player.pos; (f.depth(p) as i32, f.across(p) as i32) }).collect();
                        let to: Vec<(usize, i32, i32)> = e.inside.iter().map(|i| (i.0, f.depth(i.1) as i32, f.across(i.1) as i32)).collect();
                        println!("t {now:.2} {:?} flow {:?} aimer {:?} door {:?} at {at:?} to {to:?}", e.step, e.flow_at, e.aimer, s.sim.door_states[s.door]);
                    }
                }
            }
            let got = if part { steps(&s.squad, s.edge) } else { Vec::new() };
            println!("entries {part}: steps {got:?}, thrown {thrown:?}, blast {blast:?}, flow {flow:?}, first in {first_in:?}, moved before the blast {moved:.0}");
            let (_, opening) = thrown.expect("a frag was thrown");
            let (b, point) = blast.expect("the frag went off");
            assert!(f.depth(point) > 0.0, "it went off in the room: {point:?}");
            if !part {
                // The original's step opens the door wide to throw, and nothing follows the bang
                assert!(opening >= 0.9, "the original threw through a door open {opening:.2}");
                assert!(entries(&s.squad).log.is_empty(), "nothing of elite's follows the original's bang");
                continue;
            }
            assert!(in_order(&got, &[EntryStep::Bang, EntryStep::Crack, EntryStep::Flow]), "{got:?}");
            assert!(opening < 0.9, "thrown through a gap, the door open {opening:.2}");
            let fl = flow.expect("the flow after the bang");
            assert!(fl - b <= 0.5, "the flow began {:.2} s after the blast", fl - b);
            assert!(first_in.is_some_and(|t| t - b <= 1.5), "the first went in at {first_in:?}, the blast at {b:.2}");
            assert!(moved < 60.0, "a stacked member ran from his own team's frag: {moved:.0} off his place");
        }
    }

    /// bt02's door 404_door01 with one member who carries frags, where the owner's run had him
    /// and the player: the door swings only so far before something stops it
    fn bt02_frag_scene() -> Option<Scene> {
        let p1: V3 = [34786.0, 32765.0, 34263.0];
        let mut s = at_door("bt02", "404_door01", 1, RoeSpeed::Normal, on(true), |e, _| e.frame.depth([34786.0, 32765.0, 34263.0]) < 0.0, |_| {})?;
        let slot = s.slots()[0];
        carry(&mut s.sim, slot, GrenadeDef::frag(), 2);
        s.sim.players[slot].player = Player::new(p1);
        s.sim.players[HUMAN].player = Player::new([34842.0, 32767.0, 34386.0]);
        let at = s.sim.doors[s.door].center(0.0);
        s.squad.push_front(Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at });
        Some(s)
    }

    /// The room steps' words since `from` (an index into the squad's events): what and detail
    fn room_words(squad: &Squad, from: usize) -> Vec<(f32, &'static str, String)> {
        squad.events[from..].iter().filter_map(|e| match e { AiEvent::Team { t, step, what, detail, .. } if step == "GrenadeRoom" => Some((*t, *what, detail.clone())), _ => None }).collect()
    }

    /// A report: a frag room order at a door that stopped short of wide open was neither thrown
    /// nor given up, and nothing more was said of it. An ordered frag goes in, or is given up with
    /// its reason said.
    #[test]
    fn a_frag_order_at_a_door_that_stops_short_is_thrown_or_given_up_aloud() {
        let Some(mut s) = bt02_frag_scene() else { return };
        let slot = s.slots()[0];
        let left = s.sim.players[slot].grenades_left;
        let mut blast = None;
        for _ in 0..(25.0 / TICK) as usize {
            let events = s.tick();
            if blast.is_none() && events.iter().any(|e| matches!(e, Event::Blast { .. })) {
                blast = Some(s.sim.time);
            }
        }
        let words = room_words(&s.squad, 0);
        println!("blast {blast:?}, grenades {left} -> {}, door {:?}, said {words:?}", s.sim.players[slot].grenades_left, s.sim.door_states[s.door]);
        let ended = words.iter().find(|w| matches!(w.1, "done" | "skipped"));
        assert!(ended.is_some(), "the frag order neither ended nor said why: {words:?}");
        // The door stops nearly wide open: the frag goes through it as it stands
        assert!(blast.is_some(), "no frag went in: {words:?}");
        assert_ne!(s.squad.line(&s.sim, Some(HUMAN)).step, "GrenadeRoom", "the step is still under way");
    }

    /// A report: a frag room order under way that a breach order replaced came back by itself when
    /// the breach was done. A replaced order is given up, said so, and never comes back.
    #[test]
    fn a_replaced_frag_order_is_given_up_and_never_comes_back() {
        let Some(mut s) = bt02_frag_scene() else { return };
        // The frag step under way, the door still swinging
        for _ in 0..(1.2 / TICK) as usize {
            s.tick();
        }
        assert_eq!(s.squad.line(&s.sim, Some(HUMAN)).step, "GrenadeRoom");
        let from = s.squad.events.len();
        let eye = s.sim.eye(HUMAN);
        let to = sub(s.sim.doors[s.door].center(0.0), eye);
        let said = s.squad.command_aimed(&mut s.sim, HUMAN, super::super::super::Command::TeamBreach, Some((yaw_of(to), crate::net::bot::pitch_of(to))), None);
        assert_eq!(said, "Team: Breach Door");
        let mut steps = Vec::new();
        for _ in 0..(25.0 / TICK) as usize {
            s.tick();
            let step = s.squad.line(&s.sim, Some(HUMAN)).step;
            if steps.last() != Some(&step) {
                steps.push(step);
            }
        }
        let words = room_words(&s.squad, from);
        println!("steps after the breach order {steps:?}, the frag step said {words:?}");
        assert!(words.iter().any(|w| w.1 == "skipped" && w.2.contains("replaced")), "the replaced frag order was not given up aloud: {words:?}");
        assert!(!steps.iter().any(|st| st == "GrenadeRoom"), "the frag order came back: {steps:?}");
        assert!(!words.iter().any(|w| w.1 == "info" && w.2.starts_with("stack")), "the frag order stacked again: {words:?}");
    }

    /// A report: after a frag room order whose frag was called off (someone stood where it would
    /// land), the thrower kept the frag in hand and threw one at every terrorist he fought until he
    /// had none left. A called-off frag is put away and no frag follows, at the door or later.
    #[test]
    fn a_called_off_frag_is_put_away_and_no_frag_follows() {
        let Some(mut s) = frag_scene(true, |_| {}) else { return };
        let f = s.edge().frame;
        // The player stands in the room, where the frag would land
        let inside = [200.0, 150.0, 250.0, 120.0].iter().find_map(|&k| floor_near(&s.sim, f.inside(k), f.centre[1])).expect("floor in the room");
        s.sim.players[HUMAN].player = Player::new(inside);
        let slots = s.slots();
        let left: u32 = slots.iter().map(|&x| s.sim.players[x].grenades_left).sum();
        let (mut called_off, mut foe, mut fought, mut thrown, mut in_hand) = (None, false, false, 0, 0.0f32);
        for _ in 0..(40.0 / TICK) as usize {
            let had: u32 = slots.iter().map(|&x| s.sim.players[x].grenades_left).sum();
            s.tick();
            let now = s.sim.time;
            thrown += (had - slots.iter().map(|&x| s.sim.players[x].grenades_left).sum::<u32>().min(had)) as usize;
            if called_off.is_none() && s.squad.events.iter().any(|e| matches!(e, AiEvent::Team { what: "skipped", detail, .. } if detail.contains("called off"))) {
                called_off = Some(now);
            }
            let Some(t0) = called_off else { continue };
            // Then a terrorist on the team's side of the door, in the open, for the members to fight
            if !foe {
                foe = true;
                let feet = s.sim.players[slots[0]].player.pos;
                let at = [500.0, 700.0, 400.0, 900.0]
                    .iter()
                    .find_map(|&k| floor_near(&s.sim, f.inside(-k), f.centre[1]).filter(|&p| f.depth(p) < -300.0 && s.sim.world.body_raycast([feet[0], feet[1] + 60.0, feet[2]], { let d = sub(p, feet); let l = flat(p, feet).max(1.0); [d[0] / l, 0.0, d[2] / l] }, flat(p, feet)).is_none()))
                    .unwrap_or_else(|| f.inside(-500.0));
                s.sim.npcs.push(super::super::super::tests::terrorist_at(at));
            }
            fought |= s.squad.members().iter().any(|m| m.target().is_some());
            if now > t0 + 1.0 && slots.iter().any(|&x| s.sim.players[x].equipped_grenade) {
                in_hand += TICK;
            }
        }
        let now: u32 = slots.iter().map(|&x| s.sim.players[x].grenades_left).sum();
        println!("called off at {called_off:?}, fought {fought}, frags thrown {thrown}, grenades {left} -> {now}, a grenade in hand {in_hand:.2} s after the call-off");
        assert!(called_off.is_some(), "the frag was not called off: the scene does not test the report");
        assert!(fought, "no member fought the terrorist: the scene does not test the report");
        assert_eq!(thrown, 0, "frags were thrown after the call-off");
        assert_eq!(left, now, "a frag left a hand");
        assert_eq!(in_hand, 0.0, "a member still held a grenade a second after the call-off");
    }

    #[test]
    fn the_aiming_member_looks_at_the_door_the_tick_it_aims() {
        let Some(mut s) = at_door("rm05", "13_doormetal02", 3, RoeSpeed::Normal, on(true), walled, |_| {}) else { return };
        s.stack();
        let crack = crack_amount(&s.sim.doors[s.door]);
        let mut aimed = None;
        for _ in 0..(15.0 / TICK) as usize {
            s.tick();
            let st = s.squad.elite_view().unwrap();
            let Some(e) = st.team.entry.running.as_ref() else { continue };
            if e.step != EntryStep::Crack {
                continue;
            }
            let Some(aimer) = e.aimer else { continue };
            // The tick the aim took: the door has its aim, and the one who set it faces the door
            if aimed.is_none() && s.sim.door_states[s.door].aim.is_some() {
                let k = s.squad.members().iter().position(|m| m.slot == aimer).unwrap();
                let eye = s.sim.eye(aimer);
                let to = yaw_of(sub(s.sim.doors[s.door].center(0.0), eye));
                aimed = Some(angle_between(st.minds()[k].facing().0, to).abs());
            }
        }
        let got = steps(&s.squad, s.edge);
        println!("steps {got:?}, the aimer off the door by {aimed:?} degrees, the door {:?}", s.sim.door_states[s.door]);
        let off = aimed.expect("the door was aimed");
        // The use press's cone: the door is the one ahead of him, so the aim took
        assert!(off < 60.0, "the aimer faced {off:.0} degrees off the door");
        assert!((s.sim.door_states[s.door].open - crack).abs() <= AT_AIM, "the door stands at the crack: {:?}", s.sim.door_states[s.door]);
        assert!(in_order(&got, &[EntryStep::Stack, EntryStep::Crack, EntryStep::Look, EntryStep::Hold]), "{got:?}");
        assert_eq!(s.squad.line(&s.sim, Some(HUMAN)).action, "HOLDING");
    }

    /// A hostage the mission has still to bring out, far off, and a terrorist
    fn with_a_hostage(sim: &mut Sim) {
        use crate::sim::rules::{MissionRules, Role};
        let far = |name: &str, at: V3| crate::sim::Npc { pos: at, floor: at[1], name: name.into(), ..crate::sim::Npc::default() };
        let first = sim.npcs.len();
        sim.npcs.push(super::super::super::tests::terrorist_at([20000.0, 32767.0, 20000.0]));
        sim.npcs.push(far("Hostage1", [20500.0, 32767.0, 20000.0]));
        let mut roles = vec![Role::Corpse; first];
        roles.extend([Role::Terrorist, Role::Hostage]);
        sim.start_rules(MissionRules::new(crate::mission::Kind::Classic, crate::objectives::VicCond::parse(crate::objectives::KILL_ALL), roles, None));
    }

    #[test]
    fn no_frag_when_a_hostage_may_be_inside() {
        for part in [true, false] {
            let Some(mut s) = frag_scene(part, with_a_hostage) else { return };
            let left: Vec<u32> = s.slots().iter().map(|&x| s.sim.players[x].grenades_left).collect();
            let mut blasts = 0;
            let mut held = false;
            for _ in 0..(25.0 / TICK) as usize {
                let events = s.tick();
                blasts += events.iter().filter(|e| matches!(e, Event::Blast { .. })).count();
                held |= s.squad.line(&s.sim, Some(HUMAN)).action == "HOLDING";
            }
            let now: Vec<u32> = s.slots().iter().map(|&x| s.sim.players[x].grenades_left).collect();
            println!("entries {part}: blasts {blasts}, grenades {left:?} -> {now:?}, held {held}");
            if part {
                assert_eq!(blasts, 0, "no frag with a hostage possible");
                assert_eq!(left, now, "no frag left a hand");
                assert!(held, "the team holds at the door for the player's word");
                assert!(s.squad.events.iter().any(|e| matches!(e, AiEvent::Team { what: "skipped", detail, .. } if detail.contains("hostage"))));
            } else {
                assert_eq!(blasts, 1, "the original's step throws its frag");
            }
        }
    }

    #[test]
    fn a_frag_called_off_for_a_hostage_at_an_open_door_is_followed_in() {
        let Some(mut s) = frag_scene(true, with_a_hostage) else { return };
        s.sim.door_states[s.door].open = 1.0;
        s.sim.door_states[s.door].opening = true;
        let (slots, f) = (s.slots(), s.edge().frame);
        let mut inside = false;
        for _ in 0..(25.0 / TICK) as usize {
            s.tick();
            inside |= slots.iter().any(|&x| f.depth(s.sim.players[x].player.pos) > 30.0);
        }
        assert!(s.squad.events.iter().any(|e| matches!(e, AiEvent::Team { what: "skipped", detail, .. } if detail.contains("hostage"))), "{:?}", room_words(&s.squad, 0));
        assert!(inside, "no one waits for a go that is not coming: {:?}", steps(&s.squad, s.edge));
    }

    #[test]
    fn a_pair_holds_and_calls_at_a_big_centre_fed_room() {
        let Some(mut s) = at_door("cl01", "307_door01", 2, RoeSpeed::Normal, on(true), |e, _| e.room == 307, |_| {}) else { return };
        let e = s.edge();
        assert_eq!(e.feed, crate::sim::tactical::rooms::Feed::CentreFed);
        assert!(s.squad.tactical().unwrap().maps.rooms.room(307).unwrap().area > rules::TWO_HOLD_AREA);
        s.go_into(300.0);
        let slots = s.slots();
        let mut went_in = false;
        let mut held = 0;
        for _ in 0..(14.0 / TICK) as usize {
            s.tick();
            went_in |= slots.iter().any(|&x| e.frame.depth(s.sim.players[x].player.pos) > 30.0);
            held += usize::from(s.squad.line(&s.sim, Some(HUMAN)).action == "HOLDING");
        }
        let got = steps(&s.squad, s.edge);
        println!("steps {got:?}, held {held} ticks, said {}", s.squad.said.len());
        assert!(in_order(&got, &[EntryStep::Stack, EntryStep::Look, EntryStep::Hold]), "{got:?}");
        assert!(!went_in, "the pair stayed out of the big room");
        assert!(held > (3.0 / TICK) as usize, "the team's status says HOLDING");
        // No radio line: none of the original's is known for it
        assert!(s.squad.said.is_empty(), "nothing said");
        // The player's go sends them in, with a peek first
        s.squad.give_go_code(&s.sim, 0);
        let mut inside = false;
        for _ in 0..(10.0 / TICK) as usize {
            s.tick();
            inside |= slots.iter().all(|&x| e.frame.depth(s.sim.players[x].player.pos) > 0.0);
        }
        let got = steps(&s.squad, s.edge);
        assert!(in_order(&got, &[EntryStep::Hold, EntryStep::Peek, EntryStep::Flow]), "{got:?}");
        assert!(inside, "after the go both went in");
    }

    #[test]
    fn a_corner_fed_room_sends_the_first_man_to_the_hidden_corner() {
        let Some(mut s) = at_door("rm05", "20_doormetal01", 3, RoeSpeed::Normal, on(true), walled, |_| {}) else { return };
        let e = s.edge();
        let crate::sim::tactical::rooms::Feed::CornerFed { hidden } = e.feed else { panic!("{:?}", e.feed) };
        s.go_into(200.0);
        let (mut first, mut held_at) = (None, None);
        for _ in 0..(25.0 / TICK) as usize {
            s.tick();
            if let Some(r) = entries(&s.squad).running.as_ref() {
                if first.is_none() && !r.inside.is_empty() {
                    first = Some((r.plan.first_side, r.inside[0]));
                }
                if r.step == EntryStep::Dominate {
                    held_at = first.map(|f: (Side, (usize, V3, V3))| s.sim.players[f.1.0].player.pos);
                }
            }
        }
        let got = steps(&s.squad, s.edge);
        let (side, (slot, at, _)) = first.expect("an entry with entrants");
        println!("steps {got:?}, hidden {hidden:?}, first {side:?} slot {slot} to {at:?} ({:.0} across), now at {:.0} across", e.frame.across(at), e.frame.across(s.sim.players[slot].player.pos));
        assert_eq!(side, hidden);
        let sign = if hidden == Side::Plus { 1.0 } else { -1.0 };
        assert!(e.frame.across(at) * sign > e.frame.width * 0.5, "the first man's point is past the doorway's edge on the hidden side");
        let feet = held_at.expect("the room was dominated");
        assert!(e.frame.depth(feet) > 0.0 && e.frame.across(feet) * sign > e.frame.width * 0.5, "he held there: {feet:?}");
    }

    /// The box room's wide door at z = 100 (it stands in no portal, and the box room has no maps)
    fn add_wide_door(sim: &mut Sim, z: f32) {
        add_door(sim, [-45.0, 0.0, z]);
        let d = sim.doors.last_mut().unwrap();
        d.axes = [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]];
        d.center_local = [0.0, 100.0, 45.0];
        let i = sim.doors.len() - 1;
        sim.knobs.resize(sim.doors.len(), None);
        sim.knobs[i] = Some(([-4.0, 95.0, 78.0], [4.0, 105.0, 86.0]));
    }

    #[test]
    fn a_doorway_with_no_edge_falls_back_to_the_original_room_step() {
        let (mut sim, mut squad) = box_room(3);
        add_wide_door(&mut sim, 100.0);
        squad.set_ai(RainbowAi::Elite, 3);
        for m in squad.members() {
            carry(&mut sim, m.slot, GrenadeDef::flashbang(), 2);
        }
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let edged = squad.tactical().is_some_and(|t| t.maps.rooms.edges.iter().any(|e| e.doors.contains(&0)));
        assert!(!edged, "the box room's door has no edge");
        squad.push_front(Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at: [0.0, 0.0, 60.0] });
        let mut flashed = false;
        let mut opened = 0.0f32;
        for _ in 0..(24.0 / TICK) as usize {
            let input = stand(&sim);
            let events = squad.tick(&mut sim, HUMAN, input);
            flashed |= events.iter().any(|e| matches!(e, Event::Flash { .. }));
            opened = opened.max(sim.door_states[0].open);
            assert!(entries(&squad).running.is_none(), "no entry of elite's");
        }
        let info: Vec<String> = squad.events.iter().filter_map(|e| match e { AiEvent::Team { what: "info", detail, .. } => Some(detail.clone()), _ => None }).collect();
        assert!(info.iter().any(|d| d.contains("opened by slot")), "the original's opener opened it: {info:?}");
        assert!(opened >= 0.9, "opened wide, as the original does: {opened}");
        assert!(flashed, "the flashbang went off");
        assert!(entries(&squad).log.is_empty());
    }

    #[test]
    fn every_entry_ends_within_its_limit() {
        // A locked door: the stack holds for the go, and once it is given the entry ends in its time
        let Some(mut s) = at_door("rm05", "13_doormetal02", 3, RoeSpeed::Normal, on(true), walled, |_| {}) else { return };
        s.sim.gadgets.locked.push(s.door);
        s.stack();
        for _ in 0..(12.0 / TICK) as usize {
            s.tick();
        }
        assert!(entries(&s.squad).holding(), "{:?}", steps(&s.squad, s.edge));
        s.squad.give_go_code(&s.sim, 1);
        let go = s.sim.time;
        let mut ended = None;
        for _ in 0..((ENTRY_LIMIT + 4.0) / TICK) as usize {
            s.tick();
            if ended.is_none() && entries(&s.squad).running.is_none() {
                ended = Some(s.sim.time);
            }
        }
        println!("locked: steps {:?}, ended {ended:?} after the go at {go:.1}", steps(&s.squad, s.edge));
        let t = ended.expect("the entry at a locked door ended");
        assert!(t - go <= ENTRY_LIMIT + 0.1, "it ran {:.1} s after the go", t - go);

        // A member who cannot get to his point: put back where he began, every tick
        let Some(mut s) = at_door("rm05", "13_doormetal02", 3, RoeSpeed::Normal, on(true), walled, |_| {}) else { return };
        s.go_into(150.0);
        // The second man, who goes in: the point man still leads to the door
        let stuck = s.slots()[1];
        let back = s.starts[1];
        let (mut began, mut ended) = (None, None);
        for _ in 0..((ENTRY_LIMIT + 15.0) / TICK) as usize {
            s.sim.players[stuck].player = Player::new(back);
            s.tick();
            let running = entries(&s.squad).running.is_some();
            if began.is_none() && running {
                began = Some(s.sim.time);
            }
            if began.is_some() && ended.is_none() && !running {
                ended = Some(s.sim.time);
            }
        }
        println!("stuck: steps {:?}, began {began:?}, ended {ended:?}", steps(&s.squad, s.edge));
        let (b, e) = (began.expect("an entry began"), ended.expect("and ended"));
        assert!(e - b <= ENTRY_LIMIT + STACK_WAIT + CRACK_WAIT + CRACK_LOOK + 0.1, "it ran {:.1} s", e - b);
    }

    #[test]
    fn a_door_with_no_portal_is_entered_by_its_edge() {
        // rm05's stack door, taken out of its portal: its edges are its leaf's
        let leaf = |e: &DoorEdge, _: &Rooms| e.portal.is_none() && e.frame.normal[2] < 0.0;
        let Some(mut s) = at_door("rm05", "13_doormetal02", 3, RoeSpeed::Normal, on(true), leaf, |sim| {
            let d = sim.doors.iter().position(|d| d.name == "13_doormetal02").unwrap();
            sim.doors[d].portal = None;
        }) else { return };
        assert!(s.edge().portal.is_none());
        let f = s.edge().frame;
        s.stack();
        for _ in 0..(12.0 / TICK) as usize {
            s.tick();
        }
        assert!(entries(&s.squad).holding(), "{:?}", steps(&s.squad, s.edge));
        s.squad.give_go_code(&s.sim, 0);
        let mut inside = Vec::new();
        let mut went = std::collections::BTreeSet::new();
        for n in 0..(10.0 / TICK) as usize {
            s.tick();
            went.extend((0..s.sim.players.len()).filter(|&x| f.depth(s.sim.players[x].player.pos) > 0.0));
            if let Some(e) = entries(&s.squad).running.as_ref() {
                inside = e.inside.iter().map(|i| i.0).collect();
                if n % 30 == 0 {
                    let at: Vec<(i32, i32)> = e.inside.iter().map(|i| { let p = s.sim.players[i.0].player.pos; (f.depth(p) as i32, f.across(p) as i32) }).collect();
                    let to: Vec<(i32, i32)> = e.inside.iter().map(|i| (f.depth(i.1) as i32, f.across(i.1) as i32)).collect();
                    println!("t {:.1} {:?} flow {:?} aimer {:?} door {:?} at {at:?} to {to:?}", s.sim.time, e.step, e.flow_at, e.aimer, s.sim.door_states[s.door]);
                }
            }
        }
        let got = steps(&s.squad, s.edge);
        println!("steps {got:?}, entrants {inside:?}");
        assert!(in_order(&got, &[EntryStep::Hold, EntryStep::Peek, EntryStep::Flow]), "{got:?}");
        // (after the entry they follow the player again)
        assert!(!inside.is_empty() && inside.iter().all(|x| went.contains(x)), "the entrants went in by the leaf's edge: {inside:?} {went:?}");
    }

    #[test]
    fn a_stairs_doorway_entry_puts_no_spot_off_the_floor() {
        let path = "data/map/rm02/rm02.map";
        if !std::path::Path::new(path).exists() {
            return;
        }
        let setup = crate::net::proto::Setup { map: path.to_string(), ..crate::net::lab::demo_setup() };
        let sim = crate::net::setup::build_sim(&setup).unwrap();
        let grid = Navigation::for_squad(&sim, path, None).grid;
        let rooms = Rooms::build(&sim, &crate::sim::tactical::mesh::NavMesh::build(&grid));
        let on_floor = |p: V3| sim.world.ground_at(p[0], p[2], p[1] + 5.0).is_some_and(|g| (g - p[1]).abs() < 2.0) && sim.world.wall_clearance(&Player::new(p)) >= 0.0;
        let (mut stairs, mut raw_off, mut spots) = (0, 0, 0);
        for e in &rooms.edges {
            let inner = e.frame.inside(150.0);
            let below = sim.world.ground_at(inner[0], inner[2], e.frame.centre[1] + 200.0);
            if below.is_some_and(|g| (g - e.frame.centre[1]).abs() <= 40.0) {
                continue;
            }
            stairs += 1;
            for first_side in [Side::Minus, Side::Plus] {
                let plan = EntryPlan { family: Family::Dynamic, bang: Bang::None, crack: false, first_side, roles: vec![EntryRole::First, EntryRole::Second, EntryRole::Third, EntryRole::Fourth], call_for_help: false };
                raw_off += domination_spots(&e.frame, &e.traces, &plan, HIT_RADIUS).iter().filter(|s| !on_floor(s.0)).count();
                for (feet, _) in inside_spots(&sim, Some(&grid), e, &plan).into_iter().flatten() {
                    spots += 1;
                    assert!(on_floor(feet), "a spot off the floor at {feet:?}, doorway at {:?}", e.frame.centre);
                    assert!((feet[1] - e.frame.centre[1]).abs() <= SPOT_RISE);
                }
            }
        }
        println!("rm02: {stairs} stairs doorways, {spots} spots on the floor, {raw_off} of the plain points off it");
        assert!(stairs > 0 && spots > 0);
        assert!(raw_off > 0, "the plain points of domination leave the floor somewhere, which the entry's are kept from");
    }

    #[test]
    fn a_searching_team_runs_no_elite_entry() {
        for searching in [false, true] {
            let Some(mut s) = at_door("rm05", "13_doormetal02", 3, RoeSpeed::Normal, on(true), walled, |_| {}) else { return };
            s.go_into(150.0);
            if searching {
                let lead = s.sim.players[s.slots()[0]].player.pos;
                s.squad.team.search = Some(super::super::super::search::SearchRun::new(false, s.squad.team.mode, s.squad.team.speed, lead, s.sim.time));
            }
            for _ in 0..(10.0 / TICK) as usize {
                s.tick();
                if searching {
                    assert!(entries(&s.squad).running.is_none());
                }
            }
            let got = steps(&s.squad, s.edge);
            println!("searching {searching}: steps {got:?}");
            assert_eq!(got.is_empty(), searching, "{got:?}");
        }
    }

    // Par+ rainbow_ai: a searching team's doorway is the planner's

    /// Three men of a searching team before the shut door, with `flash` flashbangs each
    fn search_scene(searchentry: bool, flash: u32) -> Option<Scene> {
        let mut s = at_door("rm05", "13_doormetal02", 3, RoeSpeed::Normal, Switches { searchentry, ..on(true) }, walled, |sim| sim.team_search = true)?;
        for slot in s.slots() {
            carry(&mut s.sim, slot, GrenadeDef::flashbang(), flash);
        }
        s.squad.begin_search(&s.sim, false);
        s.squad.keep_sweep(&s.sim);
        assert!(s.squad.team.search.is_some(), "no search began");
        Some(s)
    }

    /// The steps of the entry's edge after `secs` more, whether the search still holds an entry,
    /// and whether the team still has room steps
    fn search_run(s: &mut Scene, secs: f32) -> (Vec<EntryStep>, bool, bool) {
        for _ in 0..(secs / TICK) as usize {
            s.tick();
        }
        let run = s.squad.team.search.as_ref().expect("the search goes on");
        (steps(&s.squad, s.edge), run.entry.is_some(), s.squad.team.has_steps())
    }

    #[test]
    fn searchentry_a_search_goes_through_a_shut_door_by_the_entry() {
        for searchentry in [false, true] {
            let Some(mut s) = search_scene(searchentry, 0) else { return };
            s.squad.meet_door_now(&s.sim, s.door);
            assert!(s.squad.team.search.as_ref().is_some_and(|r| r.entry.is_some()), "the search met no door");
            assert_eq!(s.squad.team.has_steps(), !searchentry, "the search's own drill");
            let d = watch_door(&mut s, 30.0, |_| {});
            let (got, held, _) = search_run(&mut s, 15.0);
            println!("SEARCHENTRY shut {searchentry}: steps {got:?}, first {:?}, owner {:?}, held {held}", d.first, d.cover);
            if searchentry {
                assert!(got.contains(&EntryStep::Flow), "no entry went in: {got:?}");
                assert!(!got.contains(&EntryStep::Hold), "a searching team waited for a go: {got:?}");
                assert_eq!(d.first, d.cover, "the man on the opening did not go first");
                assert!(!held, "the search still waits");
            } else {
                assert!(got.is_empty(), "an entry began with the part off: {got:?}");
            }
        }
    }

    #[test]
    fn searchentry_a_broken_off_entry_gives_the_doorway_back() {
        let Some(mut s) = search_scene(true, 0) else { return };
        s.squad.meet_door_now(&s.sim, s.door);
        s.tick();
        let e = s.squad.elite.as_mut().and_then(|st| st.team.entry.running.as_mut()).expect("no entry began");
        // Its time limit is past
        e.began -= 100.0;
        let (_, held, steps_left) = search_run(&mut s, 0.5);
        assert!(entries(&s.squad).running.is_none(), "the entry runs on");
        // The doorway is the search's again: it holds one only with steps of its own
        assert!(!held || steps_left, "the search waits on an entry that is gone: {held} {steps_left}");
    }

    #[test]
    fn searchentry_a_man_down_in_the_doorway_stops_the_rest_and_the_doorway_is_left() {
        // Past the doorway's line, and short of it
        man_down_at(0.0);
        man_down_at(-60.0);
    }

    /// The first man of the flow to get deeper than `line` falls there
    fn man_down_at(line: f32) {
        let Some(mut s) = search_scene(true, 0) else { return };
        s.squad.meet_door_now(&s.sim, s.door);
        let (f, slots) = (s.edge().frame, s.slots());
        let mut fell = None;
        for _ in 0..(20.0 / TICK) as usize {
            s.tick();
            let flowing = entries(&s.squad).running.as_ref().is_some_and(|e| e.step == EntryStep::Flow);
            if flowing && let Some(&c) = slots.iter().find(|&&c| f.depth(s.sim.players[c].player.pos) > line) {
                s.sim.players[c].hp = 0.0;
                fell = Some(c);
                break;
            }
        }
        let fell = fell.expect("nobody got to the doorway");
        // Who crosses the doorway's line between its jambs
        let across = |p: V3| (p[0] - f.centre[0]) * f.along[0] + (p[2] - f.centre[2]) * f.along[2];
        let mut went = Vec::new();
        for _ in 0..(8.0 / TICK) as usize {
            let was: Vec<V3> = slots.iter().map(|&c| s.sim.players[c].player.pos).collect();
            s.tick();
            for (&c, was) in slots.iter().zip(was).filter(|&(&c, _)| c != fell) {
                let now = s.sim.players[c].player.pos;
                if f.depth(was) <= 0.0 && f.depth(now) > 0.0 {
                    println!("SEARCHENTRY man {c} crossed {:.0} from the middle of a {:.0} doorway at {:.1} s", across(now), f.width, s.sim.time);
                    if across(now).abs() <= f.width * 0.5 {
                        went.push(c);
                    }
                }
            }
        }
        let portal = s.sim.doors[s.door].portal.expect("a door of a portal") as usize;
        let barred = s.squad.team.search.as_ref().is_some_and(|r| r.barred[portal]);
        println!("SEARCHENTRY man {fell} down: {went:?} went on through, barred {barred}");
        assert!(went.is_empty(), "a man went on through the doorway: {went:?}");
        assert!(barred && entries(&s.squad).running.is_none(), "the doorway was not left");
    }

    #[test]
    fn searchentry_the_players_order_ends_the_entry() {
        let Some(mut s) = search_scene(true, 0) else { return };
        s.squad.meet_door_now(&s.sim, s.door);
        s.tick();
        assert!(entries(&s.squad).running.is_some(), "no entry began");
        s.squad.stop_search(&mut s.sim, true);
        s.tick();
        assert!(entries(&s.squad).running.is_none(), "the entry outlived the search");
    }

    #[test]
    fn searchentry_a_searchs_flashbang_is_thrown_by_the_entry() {
        for searchentry in [false, true] {
            let Some(mut s) = search_scene(searchentry, 3) else { return };
            s.squad.meet_door_now(&s.sim, s.door);
            assert!(matches!(s.squad.team.next_step(), Some(Step::GrenadeRoom { .. })), "no flashbang was called for: {:?}", s.squad.team.next_step());
            let (got, _, _) = search_run(&mut s, 30.0);
            println!("SEARCHENTRY flash {searchentry}: steps {got:?}");
            assert_eq!(got.contains(&EntryStep::Bang), searchentry, "{got:?}");
            if searchentry {
                assert!(got.contains(&EntryStep::Flow), "no one went in on the bang: {got:?}");
            }
        }
    }

    #[test]
    fn searchentry_an_open_doorway_is_handed_to_the_planner() {
        for searchentry in [false, true] {
            let Some(mut s) = search_scene(searchentry, 0) else { return };
            s.sim.door_states[s.door].open = 1.0;
            let portal = s.sim.doors[s.door].portal.expect("a portal") as u32;
            assert_eq!(s.squad.ask_entry(&s.sim, portal, Some(s.door)), searchentry);
        }
    }

    #[test]
    fn with_the_entries_off_a_stack_order_only_stacks() {
        let Some(mut s) = at_door("rm05", "13_doormetal02", 3, RoeSpeed::Normal, on(false), walled, |_| {}) else { return };
        s.stack();
        for _ in 0..(10.0 / TICK) as usize {
            s.tick();
        }
        assert!(entries(&s.squad).log.is_empty());
        assert!(s.sim.door_states[s.door].open < 0.01, "the door stays shut");
    }
}
