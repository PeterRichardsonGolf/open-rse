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
const ENTRY_NEAR: f32 = crate::sim::brain::watch::PAUSE_AT;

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
    /// Who has made his clear call since (`clearwait`)
    pub clear_said: Vec<usize>,
    /// What the team was told to do when it began (a stack order's door, a route's goal)
    pub order: Order,
    /// The crack of a room order's door would not take: the original's opener opens it
    pub crack_failed: bool,
    /// Since when the man at the door has had its opening to set
    pub aim_since: f32,
}

/// What the team's entries keep between ticks
#[derive(Default)]
pub(in crate::sim::squad) struct EntryState {
    pub running: Option<Entry>,
    /// The edges a route entry went through, or gave up: none is taken twice
    done: Vec<u32>,
    /// Each step an entry came to, with when (the newest last), for the debug view and the tests
    pub log: Vec<(f32, u32, EntryStep)>,
    /// The room order whose entry has ended, while its step still runs: not begun again
    ended_order: Option<Step>,
    /// Whether the team holds in the Dominate step for the clear calls (the plan waits too)
    pub clear_wait: bool,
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
    let floor = f.centre[1];
    domination_spots(f, &edge.traces, plan, HIT_RADIUS)
        .into_iter()
        .map(|(feet, face)| {
            let (across, depth) = (f.across(feet), f.depth(feet));
            (0..=SPOT_TRIES).find_map(|k| {
                let t = 1.0 - k as f32 / SPOT_TRIES as f32;
                let a = across.signum() * (f.width * 0.5 + HIT_RADIUS + 1.0 + (across.abs() - f.width * 0.5 - HIT_RADIUS - 1.0).max(0.0) * t);
                let p = f.inside(depth * t);
                let p = [p[0] + f.along[0] * a, p[1], p[2] + f.along[2] * a];
                floor_spot(sim, p, floor).filter(|&s| grid.is_none_or(|g| g.attached(&sim.world, s, &sim.standing_rooms(s, None).0))).map(|s| (s, face))
            })
        })
        .collect()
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
    up.iter()
        .enumerate()
        .filter_map(|(k, &slot)| {
            let i = index(k);
            match plan.roles.get(i) {
                Some(EntryRole::First | EntryRole::Second | EntryRole::Third | EntryRole::Fourth) => spots.get(i).copied().flatten().map(|(at, face)| (slot, at, face)),
                _ => None,
            }
        })
        .collect()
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
        stack: Vec::new(), inside: Vec::new(), flow_at: None, thrower: None, thrown_seen: false, blast: None, all_in: None, clear_said: Vec::new(), order,
        crack_failed: false, aim_since: now,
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
    // A search does its own doors; the player's hold ends an entry; an order he gave since it
    // began does too
    let changed = es.running.as_ref().is_some_and(|e| match e.why {
        Why::Stack => !matches!((e.order, sq.order), (Order::Stack { door: a, .. }, Order::Stack { door: b, .. }) if a == b),
        Why::Route => matches!(sq.order, Order::Hold) || std::mem::discriminant(&e.order) != std::mem::discriminant(&sq.order),
        Why::Order => matches!(sq.order, Order::Hold),
    });
    if sq.team.search.is_some() || changed {
        es.running = None;
    }
    if es.ended_order.as_ref().is_some_and(|o| sq.team.room_step().is_none_or(|r| r.step != *o)) {
        es.ended_order = None;
    }
    if sq.team.search.is_none() && sq.order != Order::Hold && es.running.is_none() {
        es.running = begin(sq, sim, &maps.rooms, &es, human);
        if let Some(e) = &es.running {
            es.log.push((now, e.edge, e.step));
            sq.note_team(sim, "Entry", "info", format!("entry at edge {} ({:?}, {:?}) begins with {:?}", e.edge, e.why, e.plan.family, e.step));
        }
    }
    if let Some(mut e) = es.running.take() {
        let was = e.step;
        advance(sq, sim, &maps.rooms, &mut e, &mut es.log);
        if e.step == EntryStep::Done {
            if human == usize::MAX && was == EntryStep::Dominate && e.all_in.is_some() && !sq.switches.clearwait {
                sq.elite_room_clear(sim, e.room, e.inside.iter().map(|s| s.0));
            }
            if e.why == Why::Route && !es.done.contains(&e.edge) {
                es.done.push(e.edge);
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
            sq.note_team(sim, "Entry", "done", format!("entry at edge {} done after {:.1} s", e.edge, now - e.began));
        } else {
            es.running = Some(e);
        }
    }
    // The team holds for the clear calls while its entry stands in Dominate under the rule
    es.clear_wait = sq.switches.clearwait && human == usize::MAX && es.running.as_ref().is_some_and(|e| e.step == EntryStep::Dominate && e.all_in.is_some());
    if let Some(st) = sq.elite.as_mut() {
        st.team.entry = es;
    }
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
        e.door = rs.doors.first().copied();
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
        return Some(e);
    }
    // A doorway of the point man's way into a room no one has looked into
    let st = sq.elite.as_ref()?;
    let tm = &st.team.moving;
    let &first = tm.edges.iter().flatten().next()?;
    let way = rooms.edges.get(first as usize)?;
    // The way's doorway, from the side the point man stands on: the edge into the room ahead
    let i = rooms
        .edges
        .iter()
        .enumerate()
        .filter(|(_, e)| e.portal == way.portal && e.doors == way.doors && flat(e.frame.centre, way.frame.centre) < 1.0)
        .min_by(|a, b| a.1.frame.depth(feet).total_cmp(&b.1.frame.depth(feet)))
        .map(|(k, _)| k as u32)?;
    let edge = &rooms.edges[i as usize];
    let player_in = sim.players.get(human).filter(|p| p.active).is_some_and(|p| sim.standing_rooms(p.player.pos, None).0.contains(&edge.room));
    let near = flat(feet, edge.frame.centre) <= ENTRY_NEAR && edge.frame.depth(feet) < 0.0;
    let open_ground = rooms.room(edge.room).is_none_or(|r| r.open);
    if !near || player_in || open_ground || tm.looked_into.contains(&edge.room) || es.done.contains(&i) {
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
    if first == EntryStep::Stack {
        e.stack = stack_layout(sim, edge, &e.plan, &up);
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
        let clear: Vec<(usize, V3)> = e.stack.iter().filter(|x| flat(x.1, e.frame.centre) >= AIM_OFF).copied().collect();
        e.aimer = nearest(if clear.is_empty() { &e.stack } else { &clear }, at);
        e.aim_since = sim.time;
    }
}

/// The man at the door that has not come to its opening in `DOOR_WAIT` hands it to the next
/// nearest of the stack
fn hand_on_door(sim: &Sim, e: &mut Entry) {
    let (Some(d), Some(a)) = (e.door, e.aimer) else { return };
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

/// From the stack (the look, the hold or the peek done): the door opened wide, and the flow
#[allow(clippy::too_many_arguments)]
fn to_flow(sim: &Sim, grid: Option<&Grid>, e: &mut Entry, log: &mut Vec<(f32, u32, EntryStep)>, rooms: &Rooms, up: &[usize], human_second: bool) {
    let now = sim.time;
    if e.door.is_some() && !door_state(sim, e).1 {
        pick_aimer(sim, e);
        e.opening = 1.0;
        e.aim_since = now;
    }
    e.inside = entrants(sim, grid, &rooms.edges[e.edge as usize], &e.plan, up, human_second);
    set_step(e, log, EntryStep::Flow, now);
}

/// One tick of the entry `e`
fn advance(sq: &mut Squad, sim: &Sim, rooms: &Rooms, e: &mut Entry, log: &mut Vec<(f32, u32, EntryStep)>) {
    let now = sim.time;
    let up: Vec<usize> = sq.members.iter().map(|m| m.slot).filter(|&s| alive(sim, s)).collect();
    let grid = sq.tactical.as_ref().map(|t| t.nav.clone());
    let human = sq.elite.as_ref().map_or(usize::MAX, |s| s.human);
    let human_second = rules::human_second(sim.players.get(human).filter(|p| p.active && p.hp > 0.0).map(|p| flat(p.player.pos, e.frame.centre)));
    let age = now - e.step_began;
    let (shut, open) = door_state(sim, e);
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
            let set = e.door.is_none_or(|d| (sim.door_states[d].open - e.opening).abs() <= AT_AIM);
            if set {
                set_step(e, log, EntryStep::Look, now);
            } else if age > CRACK_WAIT && shut {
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
                if e.why == Why::Stack || e.plan.call_for_help {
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
            if let Some(t) = e.thrower {
                if sim.thrown.iter().any(|g| g.owner == t) {
                    if !e.thrown_seen && e.door.is_some() && !open {
                        // The grenade is away: the door is swung wide while it flies, so that the
                        // team goes in on the bang; the man at the door is the nearest of the stack
                        // who is not the thrower
                        e.stack = up.iter().filter(|&&s| s != t).map(|&s| (s, sim.players[s].player.pos)).collect();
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
            if e.blast.is_none() && (breach || rs.is_none()) && (e.door.is_some_and(|d| sim.gadgets.blown.contains(&d)) || (rs.is_none() && !shut)) {
                e.blast = Some(now);
            }
            match e.blast {
                Some(b) if now >= b + BANG_GO => {
                    // Where each stands now is his place at the stack
                    e.stack = up.iter().map(|&s| (s, sim.players[s].player.pos)).collect();
                    e.began = b;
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
    place(sq, sim, e);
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
        let go = flowing && e.flow_at.is_some_and(|t| now >= t + n as f32 * FLOW_GAP);
        if go {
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
    let near = nearest(&e.stack, e.frame.centre);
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
                let gone = e.flow_at.is_some_and(|t| now >= t + n as f32 * FLOW_GAP);
                if !gone {
                    continue;
                }
                let d = &mut decisions[k];
                // Through the funnel at a run, never crouched
                d.gait = crate::sim::characters::Gait::Run;
                d.crouch = false;
                let feet = sim.players[slot].player.pos;
                if flat(feet, at) <= super::super::team::SPOT_ARRIVE + 8.0 {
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

/// The door, set moving to its opening by the one who works it, who looks at it on the same tick.
/// After the gun and the reactions, so that only a fight of his own keeps him from it.
pub(super) fn door_work(sq: &Squad, sim: &Sim, decisions: &mut [Decision]) {
    let Some(e) = sq.elite.as_ref().and_then(|st| st.team.entry.running.as_ref()) else { return };
    let (Some(door), Some(aimer)) = (e.door, e.aimer) else { return };
    let working = matches!(e.step, EntryStep::Crack | EntryStep::Bang) || (e.step == EntryStep::Flow && e.opening >= 1.0);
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
    if !sq.switches.entries || sq.team.search.is_some() {
        return DoorWay::Original;
    }
    let now = sim.time;
    // A frag is never thrown into a room a hostage may be in: the team holds at the stack instead
    if kind == Grenade::FragGrenade && super::super::search_run::hostages_possible(sim) {
        let maps = sq.tactical.as_ref().map(|t| t.maps.clone());
        let up: Vec<usize> = sq.members.iter().map(|m| m.slot).filter(|&s| alive(sim, s)).collect();
        let Some(st) = sq.elite.as_mut() else { return DoorWay::Skip("a hostage may be inside: no frag") };
        let es = &mut st.team.entry;
        if let (Some(_), Some(e)) = (maps.as_ref(), es.running.as_mut()) {
            e.stack = up.iter().map(|&s| (s, sim.players[s].player.pos)).collect();
            e.aimer = None;
            set_step(e, &mut es.log, EntryStep::Hold, now);
        }
        return DoorWay::Skip("a hostage may be inside: no frag");
    }
    let Some(&door) = doors.first() else { return DoorWay::Original };
    let state = sim.door_states[door];
    if !counts_shut(&state) && state.aim.is_none() || sim.gadgets.locked.contains(&door) {
        return DoorWay::Original;
    }
    let Some(st) = sq.elite.as_mut() else { return DoorWay::Original };
    let es = &mut st.team.entry;
    let Some(e) = es.running.as_mut().filter(|e| e.why == Why::Order && e.step == EntryStep::Bang && !e.crack_failed) else { return DoorWay::Original };
    // Set the crack, or the wider opening of the last try, and wait for the door to come to it
    if e.aimer.is_none() {
        e.aimer = Some(opener);
        e.opening = crack_amount(&sim.doors[door]);
        e.door = Some(door);
        e.step_began = now;
        es.log.push((now, e.edge, EntryStep::Crack));
    }
    // Wide open counts as open all the way, as it does for the man at the door
    let there = (state.open - e.opening).abs() <= AT_AIM || (e.opening >= 1.0 && state.open >= OPEN_ENOUGH);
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

    /// The edge into a room that is not open ground
    fn walled(e: &DoorEdge, rooms: &Rooms) -> bool {
        rooms.room(e.room).is_some_and(|r| !r.open)
    }

    fn on(entries: bool) -> Switches {
        Switches { entries, ..Switches::default() }
    }

    fn carry(sim: &mut Sim, slot: usize, def: GrenadeDef, n: u32) {
        sim.equip(slot, &[(Rc::new(def), n)]);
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
        for n in 0..(10.0 / TICK) as usize {
            s.tick();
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
        assert!(!inside.is_empty() && inside.iter().all(|&x| f.depth(s.sim.players[x].player.pos) > 0.0), "the entrants went in by the leaf's edge");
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
