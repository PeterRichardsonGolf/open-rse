//! Teams: a mission's plan gives each of up to four teams its own operatives, rules of engagement
//! and steps, and the player leads one of them. Every team is a `Squad` (the file of operatives
//! that follows a leader, fights what it sees and finds its own way); a team nobody leads takes
//! its leader's part from its plan, step by step. This file is what makes a squad a team: its
//! mode and speed, its queue of steps, the go codes that release it, and the orders the player
//! gives it, which are steps pushed in front of the plan, as the original does.
//!
//! What is the original's: the four modes
//! (assault, infiltrate, recon, escort) and three speeds (blitz, normal, cautious), cycled with
//! a second between changes for all teams; four go codes that are one global stamp each, so a
//! step that waits for a code is released by a code given in the last five seconds (and, in a
//! game that runs the plan as the original does, by one given since the team set out for it); a
//! team hold flag; the
//! room orders put a plan step at the head of the leader's queue, aimed where the crosshair is;
//! change to the previous or next team. The room steps as the original carries them out
//! ("Room orders: per-member steps"): a grenade room finds the doorway within 350 of its point,
//! stacks the team on both sides of it (`room`), has the member after the thrower open the door,
//! and the thrower throw level through the doorway at nine tenths of full power; a breach has the
//! carrier of a charge put it on the door, go 200 back and set it off; a room clear sends the
//! members to five sectors of the room. What is ours: the routes and the gaits, how long a post
//! is held when no code releases it, what each mode and speed do to what the operatives do, the
//! status words, the time limits that let a step go on when a member cannot do its part, and the
//! room clear after a room order of the player's (a setting).

use std::collections::VecDeque;

use super::*;
use crate::equipment::Class;
use crate::grenade;
use crate::plan::{Grenade, RoeMode, RoeSpeed, Step};

pub mod room;
use room::Doorway;
pub(crate) use crate::sim::tactical::doorway::{leaf_doorway, portal_doorway, swings_toward};

/// How long a go code stays given for a step that waits on it, in seconds: a wait that comes to
/// it within this long after the code was given goes at once; one that comes later waits for it
/// to be given again
pub const GO_CODE_WINDOW: f32 = 5.0;

/// Whether go code `code` lets a step go on at `now`: a step that names none (-1) always goes; one
/// that names a code goes when it was given within `GO_CODE_WINDOW`, or, with `early_counts`, after
/// the team set out for this step (`set_out`; a code given at that very instant is the one that
/// let the last wait go). `codes` holds when each was last given.
/// How near the player's feet come to a point of his own team's plan for it to be passed (3D)
pub const PLAYER_POINT_REACH: f32 = 325.0;

pub fn code_in(codes: &[f32; 4], code: i32, now: f32, set_out: f32, early_counts: bool) -> bool {
    if !(0..4).contains(&code) {
        return true;
    }
    let given = codes[code as usize];
    now - given < GO_CODE_WINDOW || (early_counts && given > set_out)
}

/// A second between one change of mode or speed and the next, as the original holds them off
pub const ROE_COOLDOWN: f32 = 1.0;
/// How close the leader comes to the last point of a route for it to count as reached
const LEG_ARRIVE: f32 = 90.0;
/// How far the leader looks ahead from a route point
const ROUTE_AHEAD: f32 = 150.0;
/// How long a leg may make no headway before the step is given up
const LEG_PATIENCE: f32 = 14.0;
/// A plan leg's point is reached this near across
const LEG_REACHED: f32 = 5.0;
/// ... or this near (a body's radius) when the leader moved this tick and looks this many degrees or more off the way to
/// it: he has passed it
const LEG_PASSED: f32 = 36.25;
const LEG_PASSED_ANGLE: f32 = 120.0;

/// Whether a plan leg's point `p` is reached by a leader at `me` whose view is `view` (unit, x and z), having moved this
/// tick or not: within `LEG_REACHED` across, or within `LEG_PASSED` once he has walked past it and looks away
pub(super) fn leg_arrived(me: V3, view: [f32; 2], moved: bool, p: V3) -> bool {
    let (dx, dz) = (p[0] - me[0], p[2] - me[2]);
    let d = dx.hypot(dz);
    if d <= LEG_REACHED {
        return true;
    }
    if d > LEG_PASSED || !moved {
        return false;
    }
    let cos = (view[0] * dx + view[1] * dz) / d;
    cos <= LEG_PASSED_ANGLE.to_radians().cos()
}

/// What the leader steers at near a plan point with a next one
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Cut {
    /// Not near enough to the point: it stays the goal
    None,
    /// The point is done: the next is the goal
    Next,
    /// The point along the way from it to the next that is the rest of `ROUTE_AHEAD` on
    Carrot(V3),
}

/// The corner cut at point `p` with `next` after it, for a leader at `me`: within `ROUTE_AHEAD` (3D) of `p`, the rest
/// of `ROUTE_AHEAD` is laid along the way from `p` to `next`; the point is done when `next` lies within it, else the
/// leader steers at its end
pub(super) fn corner_cut(me: V3, p: V3, next: V3) -> Cut {
    let near = length(sub(me, p));
    if near > ROUTE_AHEAD {
        return Cut::None;
    }
    let rest = ROUTE_AHEAD - near;
    let way = sub(next, p);
    let d = length(way);
    if d <= rest {
        return Cut::Next;
    }
    Cut::Carrot([0, 1, 2].map(|k| p[k] + way[k] * rest / d))
}
/// A post the player ordered is held until a go code is given, or this long
const ORDER_POST: f32 = 60.0;
/// Seconds to give a step up
const EQUIP_LIMIT: f32 = 6.0;
const SWING_LIMIT: f32 = 3.0;
/// How long the stack may take to form before the step goes on without the members still on
/// their way (ours: the original turns a stuck member's collision with people off for 3.5 s after
/// 5 s and keeps waiting)
const STACK_LIMIT: f32 = 12.0;

/// What an open-and-clear's stack does next
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StackNext {
    /// Keep waiting for the members to come to their spots
    Wait,
    /// Everyone is at a spot: the door is opened from the stack
    Open,
    /// No one could be put at a spot, or not all came in time: the leader walks to the door
    Walk,
}

/// What a stack with `laid` spots does, its members `there` or not, `waited` seconds after it began
fn stack_next(laid: bool, there: bool, waited: f32) -> StackNext {
    if !laid || (!there && waited > STACK_LIMIT) {
        StackNext::Walk
    } else if there {
        StackNext::Open
    } else {
        StackNext::Wait
    }
}
/// How long the opener has to open the door before it is opened for it (ours), and how long after
/// that the door may take to swing before the throw goes anyway
const OPEN_LIMIT: f32 = 5.0;
/// Ours: how much longer than that an elite team may work the door (its crack and the wider tries)
/// before the throw is given up
const ELITE_OPEN_EXTRA: f32 = 15.0;
/// How long after the throw the team waits for the grenade at most when it has not gone off (ours:
/// the original drops the step 2 s after a flashbang, 4 s after a frag; their fuses are 3 s and 4 s)
const BANG_LIMIT: f32 = 8.0;
/// How close a member must stand to its spot to be at it
pub const SPOT_ARRIVE: f32 = 22.0;
/// How far from a point a door may be to be the one a ManipulateObject or a breach with no
/// doorway near means
const DOOR_NEAR: f32 = 650.0;
/// How close to a door the leader stands before it is opened, and how long it waits for it to open
const DOOR_STAND: f32 = 220.0;
const DOOR_OPENS: f32 = 1.2;
/// How long the carrier of a breaching charge may take to put it down, and to go back from it
const PLACE_LIMIT: f32 = 10.0;
const BACK_LIMIT: f32 = 6.0;
/// How long a lock may take to be shot open before the step is given up (ours)
const SHOOT_LIMIT: f32 = 12.0;
/// How long a room clear may take at most for its members to come to their sectors (ours)
const CLEAR_LIMIT: f32 = 15.0;
/// How long a member may have no way to his sector of a room clear before he is let off it
const CLEAR_BLOCKED: f32 = 1.5;
const CLEAR_PORTAL_SPAN: f32 = 400.0;
const CLEAR_SWEEP_SCALE: f32 = 0.9;
const CLEAR_LOOK_TEAM_SIZE: usize = 3;
/// The members hold the room cleared on the player's order till the player is this near its point
const ROOM_HOLD_NEAR: f32 = 400.0;
/// How the leader of a team that is sent walks (see `Gait`)
const ESCORT_NO_FASTER: Gait = Gait::Walk;

/// How the leader of a team that has a plan to follow moves. The speed of a team picks it: our own
/// gaits are a run, a walk and a crouched walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gait {
    Run,
    Walk,
    Crouch,
}

/// The gait a team moves at: blitz runs, normal walks, cautious walks crouched. An escort walks
/// at most, so as not to leave those it brings behind.
pub fn gait_of(mode: RoeMode, speed: RoeSpeed) -> Gait {
    let g = match speed {
        RoeSpeed::Blitz => Gait::Run,
        RoeSpeed::Normal => Gait::Walk,
        RoeSpeed::Cautious => Gait::Crouch,
    };
    if mode == RoeMode::Escort && g == Gait::Run { ESCORT_NO_FASTER } else { g }
}

/// A step in a team's queue, and whether the player ordered it (it runs even when the team
/// follows the player) or the plan gave it
#[derive(Clone, Debug, PartialEq)]
pub struct Queued {
    pub step: Step,
    pub order: bool,
}

/// What a step under way is up to
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// Going to its point
    Go,
    /// At its post, or waiting
    Post,
    /// The thrower takes out the grenade
    Equip,
    /// The thrower holds the throw to wind it up
    Charge,
    /// The throw is under way
    Swing,
    /// The thrower puts the grenade away
    Stow,
    /// The team goes to its spots of the stack at the doorway
    Stack,
    /// The opener opens the door before the room
    Open,
    /// The door is swinging open
    Opening,
    /// The carrier of a breaching charge puts it on the door
    Place,
    /// The carrier goes back from the charge
    Back,
    /// The carrier sets the charge off when its go code says
    Detonate,
    /// Nothing more to do but wait for what was done to take effect
    After,
}

/// How a grenade is thrown: the way the thrower looks, and the point on the doorway it aims at
#[derive(Clone, Copy, Debug, PartialEq)]
struct Aim {
    yaw: f32,
    pitch: f32,
    at: V3,
}

/// Where a step puts a member, and what it faces there
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub slot: usize,
    pub at: V3,
    pub face: V3,
    /// Whether the member also pitches up or down toward `face` (else level)
    pub pitch: bool,
}

/// Body radius used by Snipe placement and spot sweeps
const SNIPE_RADIUS: f32 = 36.25;
/// Flat distance within which a Snipe member counts as placed at his spot (r + 5)
pub(crate) const SNIPE_PLACED: f32 = SNIPE_RADIUS + 5.0;
/// Eye offset above feet, target offset above aim, and hit-near-aim radius for the area sight check
const SNIPE_EYE_UP: f32 = 75.0;
const SNIPE_AIM_UP: f32 = 150.0;
const SNIPE_SEES_NEAR: f32 = 200.0;
/// Seconds between consecutive phases of a Snipe shooter's scan (uniform draw)
pub(crate) const SNIPE_SCAN_WAIT: (f32, f32) = (1.0, 3.0);
/// Seconds between consecutive look-around glances of a Snipe guard once turned (uniform draw)
pub(crate) const SNIPE_GUARD_GLANCE: (f32, f32) = (4.0, 18.0);
/// How near the post (flat) a Snipe's aim point can be and still be the planner's unset aim, which
/// puts it one unit ahead of the post; the file's rounding moves it by up to a tenth
const SNIPE_NO_AIM: f32 = 2.0;
/// Yaw tolerance (degrees) for finishing a turn to face the aim or rear
const SNIPE_TURN_TOL: f32 = 1.0;

/// Max vertical difference (units) between eye and mission object for AI ManipulateObject
const OBJECT_AI_Y: f32 = 200.0;
/// Seconds without arriving before AI ManipulateObject asks for a new route
const OBJECT_AI_REROUTE: f32 = 10.0;

/// One member's Snipe state while the team holds a Snipe post
#[derive(Clone, Debug)]
pub(crate) struct SnipeEntry {
    pub slot: usize,
    pub shooter: bool,
    pub leader_at_post: bool,
    pub assigned: bool,
    pub placed: bool,
    pub at: V3,
    pub face: V3,
    pub done: bool,
    pub sees_area: bool,
    pub scan_phase: i8,
    pub scan_next: f32,
    /// Scope-up flag for a Snipe shooter: true with a target and in scan phases 0..8 (except phase 4 when already zoomed)
    pub raised: bool,
    pub guard_turned: bool,
    pub glance_at: Option<f32>,
    pub glances: u32,
    /// The target this shooter had at the end of the last tick, to report a change
    pub last_target: Option<usize>,
}

/// State of a Snipe post once the team has gathered and built its firing list
#[derive(Clone, Debug)]
pub(crate) struct SnipeState {
    pub base: V3,
    pub post: V3,
    pub aim: V3,
    pub dir: [f32; 2],
    /// The aim was not set: the shooters scan level along `dir` (`aim` is a far point on that line)
    pub level: bool,
    pub entries: Vec<SnipeEntry>,
    pub done: bool,
    pub area_seen: bool,
}

#[derive(Clone, Debug)]
struct Running {
    item: Queued,
    began: f32,
    stage: Stage,
    /// The point being gone to, on the floor
    goal: Option<V3>,
    best: f32,
    best_at: f32,
    /// When it came to the post (or began to wait)
    arrived: Option<f32>,
    until: f32,
    door: Option<usize>,
    /// A room step's doorway, the doors in it, who opens it, and each member's spot
    doorway: Option<Doorway>,
    doors: Vec<usize>,
    opener: Option<usize>,
    spots: Vec<Spot>,
    /// Who throws the grenade (or carries the breaching charge)
    thrower: Option<usize>,
    aim: Option<Aim>,
    /// When the grenade left the hand
    released: Option<f32>,
    /// When a post's go code came (at once when it names none): the step ends the tick after
    came: Option<f32>,
    /// Whether a post's spots were handed to the members
    handed: bool,
    /// Per-member Snipe progress once the firing list is built
    snipe: Option<SnipeState>,
    /// Whether a breach has looked for its doorway, and whether it is a plain one: no charge on
    /// the team (the door is opened) or no doorway (the team goes to the point)
    door_looked: bool,
    plain: bool,
    pressed_at: f32,
    charge_began: f32,
    swung: bool,
    move_from: Option<(usize, V3)>,
    entry_clear: Option<Box<Running>>,
    clear_entry: Option<(u32, V3)>,
    clear_said: Vec<usize>,
}

fn clear_room_at(sim: &Sim, at: V3) -> Option<u32> {
    sim.sht_floor_room(at).or_else(|| {
        sim.level.rooms.locate(at, None).and_then(|i| sim.visibility.number_of(i))
    })
}

fn crossed_room_link(sht: &crate::sht::Sht, from: V3, feet: V3) -> Option<(u32, u32, V3, f32)> {
    let at = sht.area_of(from)?;
    let area = &sht.rooms[at.0].areas[at.1];
    let link = area.links.iter().filter_map(|&i| sht.links.get(i)).find(|link| crate::sht::link_crossed(link, from, feet))?;
    let other = link.ends[usize::from(link.ends[0] == at)];
    let [a, b] = link.line;
    let [x, z] = link.normal;
    Some((sht.rooms[at.0].number()?, sht.rooms[other.0].number()?, [x, 0.0, z], (b[0] - a[0]).hypot(b[1] - a[1])))
}

fn crossed_map_portal(sim: &Sim, from: V3, feet: V3) -> Option<(u32, u32, V3, f32)> {
    let (old, new) = (clear_room_at(sim, from)?, clear_room_at(sim, feet)?);
    if old == new {
        return None;
    }
    let poly = sim.visibility.polygon(sim.visibility.doorway(old, new, from, feet)?);
    let (a, b, span) = poly.iter().flat_map(|a| poly.iter().map(move |b| (*a, *b, flat(*a, *b))))
        .max_by(|a, b| a.2.total_cmp(&b.2))?;
    Some((old, new, [a[2] - b[2], 0.0, b[0] - a[0]], span))
}

fn entered_room(sim: &Sim, from: V3, feet: V3) -> Option<(u32, V3)> {
    let (old, new, normal, span) = match &sim.sht {
        Some(sht) => crossed_room_link(sht, from, feet)?,
        None => crossed_map_portal(sim, from, feet)?,
    };
    if old == new || sim.cleared_rooms.contains(&new) || span <= f32::EPSILON || span > CLEAR_PORTAL_SPAN {
        return None;
    }
    if sim.level.rooms.rooms[sim.visibility.index_of(new)?].flash_space != crate::map::FlashSpace::Enclosed {
        return None;
    }
    let direction = if (feet[0] - from[0]) * normal[0] + (feet[2] - from[2]) * normal[2] < 0.0 { -1.0 } else { 1.0 };
    Some((new, normal.map(|v| v * direction)))
}

fn sees_clear_threat(members: &[Member], sim: &Sim, slot: usize) -> bool {
    members.iter().find(|m| m.slot == slot).is_some_and(|member| {
        let (yaw, all_round) = member.view(sim.time);
        !scan(sim, sim.eye(slot), yaw, all_round).is_empty()
    })
}

fn room_clear_line(slot: usize) -> Said {
    Said { line: Line::Kind(voice::K_CLEAR), speaker: slot, roll: slot as u32, then: None, due: 0.0, idle: false }
}

impl Running {
    fn new(item: Queued, now: f32) -> Running {
        Running { item, began: now, stage: Stage::Go, goal: None, best: f32::INFINITY, best_at: now, arrived: None, until: 0.0, door: None, doorway: None, doors: Vec::new(), opener: None, spots: Vec::new(), thrower: None, aim: None, released: None, came: None, handed: false, door_looked: false, plain: false,
            pressed_at: f32::NEG_INFINITY, charge_began: 0.0, swung: false, move_from: None, entry_clear: None, clear_entry: None, clear_said: Vec::new(), snipe: None }
    }
}

/// What a member is made to do this tick, in place of what it would: the throw of a grenade
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Script {
    pub slot: usize,
    pub yaw: f32,
    pub pitch: f32,
    pub grenade: bool,
    pub fire: bool,
    pub gun: bool,
    pub use_key: bool,
}

/// A team's own state: its plan's steps and the rules it is under
#[derive(Clone, Debug)]
pub struct TeamState {
    /// The plan's number for the team
    pub number: u32,
    pub mode: RoeMode,
    pub speed: RoeSpeed,
    /// Whether the team keeps to the player rather than running its plan: only the player's team
    /// has anyone to follow
    pub follow: bool,
    /// The steps still to run, the front first
    pub queue: VecDeque<Queued>,
    /// The plan's steps after its opening rules, kept whole: the waypoint's route
    pub plan: Vec<Step>,
    cur: Option<Running>,
    /// Whether the squad's order is the executor's own, rather than the player's
    owns_order: bool,
    /// How many steps of the plan there were, and how many have been carried out or given up
    pub planned: usize,
    pub finished: usize,
    /// After a room clear of the player's order, the members at their sectors hold them until the
    /// player comes near the room's point (ours, with the room entry setting)
    held: Vec<Spot>,
    /// The doorway of the last room step that found one, and its doors: for the test cards' room lines
    pub room: Option<(Doorway, Vec<usize>)>,
    held_at: V3,
    /// The team's search, while it has one (see `search.rs`)
    pub search: Option<super::search::SearchRun>,
    /// How the team's last search ended (`swept`, `stop`, or what ended it otherwise), until the next begins
    pub search_end: Option<&'static str>,
    /// Whether a search that ended (swept, given up, stopped) keeps the team where it stands, its plan
    /// not running, until the next order
    pub search_hold: bool,
    /// The door whose next open step of ours stacks the team at its doorway first (the player's
    /// open-and-clear order sets it, the step takes it)
    stack_first: Option<usize>,
    /// When the team set out for the wait it is on its way to or waiting at: when its plan began to
    /// run, or the last wait ended. A go code given since then counts for the wait
    /// (`code_in`'s `early_counts`).
    set_out: Option<f32>,
    /// When the go code of the post at the front of the player's plan came (`player_cursor`)
    post_came: Option<f32>,
    /// The slot that led the team when it last ran, to know when the leader has changed
    led_by: Option<usize>,
    /// The point reported while a step is temporarily taken out of `cur` to run it
    event_point: Option<[usize; 2]>,
    /// The health of each of the team, the player who leads it too, at the last tick, and when one
    /// of them was last hit
    pub(super) hps: Vec<(usize, f32)>,
    pub(super) hurt_at: f32,
    pub(super) room_calls: VecDeque<Said>,
    elite_reported_rooms: std::collections::HashSet<u32>,
    /// Rooms an elite team's clear wait finished: `room_clear_calls` puts them in the sim's cleared rooms
    pending_cleared: Vec<u32>,
    /// Each (room, operative) whose clear call an elite team made: a man calls a room once
    elite_called: std::collections::HashSet<(u32, usize)>,
}

impl Default for TeamState {
    fn default() -> TeamState {
        TeamState { number: 0, mode: RoeMode::Engage, speed: RoeSpeed::Normal, follow: true, queue: VecDeque::new(), plan: Vec::new(), cur: None, owns_order: false, planned: 0, finished: 0, held: Vec::new(), held_at: [0.0; 3], room: None, search: None, search_end: None, search_hold: false, stack_first: None, set_out: None, post_came: None, led_by: None, event_point: None, hps: Vec::new(), hurt_at: f32::NEG_INFINITY, room_calls: VecDeque::new(), elite_reported_rooms: Default::default(), pending_cleared: Vec::new(), elite_called: Default::default() }
    }
}

impl TeamState {
    /// The step being carried out, if any
    pub fn current(&self) -> Option<&Step> {
        self.cur.as_ref().map(|r| &r.item.step)
    }

    /// Where the plan is: the index into `plan` of the step under way, else of the next one
    /// (the plan's own steps only: an order of the player's is not the plan)
    pub fn plan_index(&self) -> usize {
        let waiting = self.queue.iter().filter(|q| !q.order).count();
        let started = self.plan.len().saturating_sub(waiting);
        match &self.cur {
            Some(r) if !r.item.order => started.saturating_sub(1),
            _ => started,
        }
    }

    /// The one-based point of the plan's route at or after the step under way, and its total.
    pub fn point_progress(&self) -> [usize; 2] {
        if let Some(point) = self.event_point {
            return point;
        }
        let route = crate::waypoint::route(&self.plan);
        let at = self.plan_index();
        let point = route.iter().position(|p| p.step >= at).map_or(route.len(), |i| i + 1);
        [point, route.len()]
    }

    /// The point the team is going to now, or waits at for its go code (none when the plan is done).
    /// Both HUDs go by the plan's own place, so they always agree.
    pub fn current_point(&self) -> Option<crate::waypoint::Waypoint> {
        let route = crate::waypoint::route(&self.plan);
        self.point_at(&route).map(|i| route[i])
    }

    /// Which of `route` (the plan's) `current_point` is: the first at or after the step under way, but
    /// for a wait the point it belongs to, which the team stands at
    fn point_at(&self, route: &[crate::waypoint::Waypoint]) -> Option<usize> {
        let at = self.plan_index();
        let waits = matches!(self.plan.get(at), Some(Step::WaitFor { .. }));
        let here = if waits { route.iter().rposition(|p| p.step < at && matches!(p.action, Some(crate::waypoint::ActionWord::Wait(_)))) } else { None };
        here.or_else(|| route.iter().position(|p| p.step >= at))
    }

    /// Gives up the point being gone to, as the HUD's waypoint names it, and the plan steps that
    /// belong to it (its action words: a wait, a grenade, an object), so that the team goes on to
    /// the next point. The step under way is dropped if the plan gave it; the player's own
    /// orders stay. False when no point is left.
    pub fn skip_point(&mut self) -> bool {
        let route = crate::waypoint::route(&self.plan);
        let at = self.plan_index();
        let Some(i) = self.point_at(&route) else { return false };
        let end = route.get(i + 1).map_or(self.plan.len(), |p| p.step);
        let mut drop = end.saturating_sub(at);
        if self.cur.as_ref().is_some_and(|r| !r.item.order) {
            self.cur = None;
            self.finished += 1;
            drop = drop.saturating_sub(1);
        }
        let before = self.queue.len();
        let mut left = drop;
        self.queue.retain(|q| {
            if q.order || left == 0 {
                return true;
            }
            left -= 1;
            false
        });
        self.finished += before - self.queue.len();
        self.held.clear();
        true
    }

    /// The player's own team while he leads it: its plan goes on as he walks it, the original's
    /// cursor on the player's list. A point is passed once his feet come within 325 of it (3D);
    /// the mode and speed lines are taken at once; a wait holds until its go code is given (an
    /// unnamed one is dropped); a post is passed the tick after its go code came once he is at it;
    /// a manipulation and a line not understood are dropped (the player works the object himself).
    /// A grenade or a breach is the team's to do: it is returned, without its go code, and passed; a
    /// room clear is only passed. The player's own orders are never touched, and do not hold the
    /// cursor up: it walks the plan's steps behind them.
    pub fn player_cursor(&mut self, feet: V3, codes: &[f32; 4], now: f32, original: bool) -> Vec<Step> {
        let mut handed = Vec::new();
        while let Some(at) = self.queue.iter().position(|q| !q.order) {
            let q = &self.queue[at];
            match &q.step {
                Step::MoveTo { at, .. } => {
                    let d2 = (0..3).map(|k| (at[k] - feet[k]).powi(2)).sum::<f32>();
                    if d2 >= PLAYER_POINT_REACH * PLAYER_POINT_REACH {
                        return handed;
                    }
                }
                Step::Mode(m) => self.mode = *m,
                Step::Speed(s) => self.speed = *s,
                Step::WaitFor { code } => {
                    if (0..4).contains(code) {
                        let since = *self.set_out.get_or_insert(now);
                        if !Squad::released(codes, *code, now, since, since, original) {
                            return handed;
                        }
                    }
                    self.set_out = None;
                }
                Step::ManipulateObject { .. } | Step::Other(_) => {}
                // A post: reached once his feet come within 325 of it, then its go code comes (at
                // once when it names none) and it is passed the tick after
                Step::Cover { at, code, .. } | Step::Defend { at, code } | Step::Snipe { at, code, .. } => {
                    match self.post_came {
                        Some(t) if now > t => self.post_came = None,
                        Some(_) => return handed,
                        None => {
                            let d2 = (0..3).map(|k| (at[k] - feet[k]).powi(2)).sum::<f32>();
                            if d2 >= PLAYER_POINT_REACH * PLAYER_POINT_REACH {
                                return handed;
                            }
                            let since = *self.set_out.get_or_insert(now);
                            if Squad::released(codes, *code, now, since, since, original) {
                                self.post_came = Some(now);
                            }
                            return handed;
                        }
                    }
                    self.set_out = None;
                }
                // Handed over with its go code: the team waits for the code the plan gave the step
                Step::GrenadeRoom { grenade, at, n } => handed.push(Step::GrenadeRoom { grenade: *grenade, n: *n, at: *at }),
                Step::BreachDoor { at, n } => handed.push(Step::BreachDoor { at: *at, n: *n }),
                Step::ClearRoom { .. } => {}
            }
            self.queue.remove(at);
            self.finished += 1;
        }
        handed
    }

    /// Whether a step is under way
    #[cfg(test)]
    pub(super) fn stepping(&self) -> bool {
        self.cur.is_some()
    }

    /// The Snipe state under way, if any
    pub(super) fn snipe(&self) -> Option<&SnipeState> {
        self.cur.as_ref().and_then(|r| r.snipe.as_ref())
    }

    /// Whether the members are held on the spots of a room cleared
    #[cfg(test)]
    pub(super) fn holds_room(&self) -> bool {
        !self.held.is_empty()
    }

    /// Whether a step of an order is under way or waiting to be (the plan's own steps do not count)
    pub(super) fn has_steps(&self) -> bool {
        self.cur.is_some() || self.queue.iter().any(|q| q.order)
    }

    /// The squad's order is no longer the executor's own
    pub(super) fn release_order(&mut self) {
        self.owns_order = false;
    }

    /// The step that is next to run when nothing is
    pub fn next_step(&self) -> Option<&Step> {
        self.queue.front().map(|q| &q.step)
    }

    /// The room step under way (a grenade into a room, a breach), as an elite team's entry reads it
    pub(in crate::sim::squad) fn room_step(&self) -> Option<RoomStep> {
        let r = self.cur.as_ref().filter(|r| matches!(r.item.step, Step::GrenadeRoom { .. } | Step::BreachDoor { .. }))?;
        Some(RoomStep { step: r.item.step.clone(), order: r.item.order, doorway: r.doorway, doors: r.doors.clone(), thrower: r.thrower })
    }
}

/// A room step under way: the step, whether it is an order of the player's, the doorway and its
/// doors once found, and who throws (or carries the charge)
#[derive(Clone, Debug)]
pub(in crate::sim::squad) struct RoomStep {
    pub step: Step,
    pub order: bool,
    pub doorway: Option<Doorway>,
    pub doors: Vec<usize>,
    pub thrower: Option<usize>,
}

/// The words for what a mode is called on the order bar
pub fn mode_name(m: RoeMode) -> &'static str {
    match m {
        RoeMode::Engage => "ASSAULT",
        RoeMode::SilentEngage => "INFILTRATE",
        RoeMode::Recon => "RECON",
        RoeMode::Escort => "ESCORT",
    }
}

pub fn speed_name(s: RoeSpeed) -> &'static str {
    match s {
        RoeSpeed::Blitz => "BLITZ",
        RoeSpeed::Normal => "NORMAL",
        RoeSpeed::Cautious => "CAUTIOUS",
    }
}

/// The mode the cycle comes to after `m`: assault, infiltrate, recon, escort, and round
pub fn next_mode(m: RoeMode) -> RoeMode {
    match m {
        RoeMode::Engage => RoeMode::SilentEngage,
        RoeMode::SilentEngage => RoeMode::Recon,
        RoeMode::Recon => RoeMode::Escort,
        RoeMode::Escort => RoeMode::Engage,
    }
}

/// The speed after `s`: normal, blitz, cautious, and round as the original's key has it
/// (`original`); else blitz, normal, cautious, and round
pub fn next_speed(s: RoeSpeed, original: bool) -> RoeSpeed {
    match (s, original) {
        (RoeSpeed::Normal, true) => RoeSpeed::Blitz,
        (RoeSpeed::Blitz, true) => RoeSpeed::Cautious,
        (RoeSpeed::Cautious, true) => RoeSpeed::Normal,
        (RoeSpeed::Blitz, false) => RoeSpeed::Normal,
        (RoeSpeed::Normal, false) => RoeSpeed::Cautious,
        (RoeSpeed::Cautious, false) => RoeSpeed::Blitz,
    }
}

/// The name of a go code, 0 to 3
pub fn code_name(code: i32) -> &'static str {
    ["ALPHA", "BRAVO", "CHARLIE", "DELTA"].get(code as usize).copied().unwrap_or("NONE")
}

/// The colour the planner gives a team number (by the order of the planner's strings, which is a
/// guess: the plans only number their teams)
pub fn colour(number: u32) -> &'static str {
    ["BLUE", "RED", "GREEN", "GOLD"].get(number as usize).copied().unwrap_or("TEAM")
}

/// The strip's key for a team that is searching: ours, with no entry in the game's string table, so
/// the strip shows the key's own text
pub const SEARCHING_KEY: &str = "SEARCHING";

/// What a step is called in the telemetry
pub fn step_name(s: &Step) -> &'static str {
    match s {
        Step::MoveTo { .. } => "MoveTo",
        Step::Mode(_) => "Mode",
        Step::Speed(_) => "Speed",
        Step::WaitFor { .. } => "WaitFor",
        Step::Cover { .. } => "Cover",
        Step::Defend { .. } => "Defend",
        Step::Snipe { .. } => "Snipe",
        Step::ManipulateObject { .. } => "ManipulateObject",
        Step::GrenadeRoom { .. } => "GrenadeRoom",
        Step::BreachDoor { .. } => "BreachDoor",
        Step::ClearRoom { .. } => "ClearRoom",
        Step::Other(_) => "Other",
    }
}

/// The strip's action words for a team that has members up: the key of the game's list and the go
/// code whose letter is added, from the step under way. Only a move and the rules of engagement
/// (steps with no action of their own) say the team's rule of engagement, and not an escort, whose
/// words depend on something not known here. A team with no step and nothing queued has no
/// waypoint: WAITING. Every other state has no words.
pub fn caption_for(cur: Option<&Step>, queue_empty: bool, mode: RoeMode) -> Option<(&'static str, Option<u8>)> {
    let rule = || match mode {
        RoeMode::Engage => Some(("TEAM_ACTION_ASSAULTING", None)),
        RoeMode::SilentEngage => Some(("TEAM_ACTION_INFILTRATING", None)),
        RoeMode::Recon => Some(("TEAM_ACTION_RECON", None)),
        RoeMode::Escort => None,
    };
    let code = |c: i32| u8::try_from(c).ok().filter(|c| *c < 4);
    match cur {
        Some(Step::WaitFor { code: c }) => code(*c).map(|c| (["TEAM_ACTION_WAITFORA", "TEAM_ACTION_WAITFORB", "TEAM_ACTION_WAITFORC", "TEAM_ACTION_WAITFORD"][c as usize], None)),
        Some(Step::Cover { code: c, .. }) => Some(("TEAM_ACTION_COVERING", code(*c))),
        Some(Step::Defend { code: c, .. }) => Some(("TEAM_ACTION_DEFENDING", code(*c))),
        Some(Step::Snipe { code: c, .. }) => Some(("TEAM_ACTION_SNIPING", code(*c))),
        Some(Step::GrenadeRoom { grenade, n, .. }) => Some((if *grenade == Grenade::Flashbang { "TEAM_ACTION_FLASHBANG" } else { "TEAM_ACTION_GRENADE" }, code(*n))),
        // Which of the game's breach actions ours is, and so whether a go code's letter follows, is not known
        Some(Step::BreachDoor { .. }) => Some(("TEAM_ACTION_BREACHINGDOOR", None)),
        Some(Step::ManipulateObject { .. }) => Some(("TEAM_ACTION_SPECIAL", None)),
        Some(Step::MoveTo { .. } | Step::Mode(_) | Step::Speed(_)) => rule(),
        Some(Step::ClearRoom { .. } | Step::Other(_)) => None,
        None if queue_empty => Some(("TEAM_ACTION_PLANCOMPLETE", None)),
        None => None,
    }
}

/// What one team is doing, for the status report and the telemetry
#[derive(Clone, Debug, PartialEq)]
pub struct TeamLine {
    pub number: u32,
    /// The player's own team
    pub player: bool,
    pub up: usize,
    pub total: usize,
    /// The step under way (or `follow`, `waiting`, `holding`, `out`)
    pub step: String,
    /// The caption the original's team status shows: ASSAULTING, WAIT-A, HOLDING...
    pub action: String,
    /// The string key of the strip's action words, and the go code (0 to 3) whose suffix follows
    /// them; none where the squad's state has no words in the game's list
    pub caption: Option<(&'static str, Option<u8>)>,
    pub mode: RoeMode,
    pub speed: RoeSpeed,
    /// How many steps are still to run
    pub left: usize,
    /// Where its leader stands
    pub at: Option<V3>,
}

impl TeamLine {
    /// One line of the status report
    pub fn report(&self) -> String {
        format!("{}: {}, {}/{} up, {}/{}", colour(self.number), self.action, self.up, self.total, mode_name(self.mode), speed_name(self.speed))
    }
}

/// How many grenades of `kind` `p` carries
fn carried(p: &PlayerState, kind: Grenade) -> u32 {
    if p.gear.items.is_empty() {
        // No kit: the frag grenades the game's loadout counts
        return if kind == Grenade::FragGrenade { p.grenades_left } else { 0 };
    }
    p.gear.items.iter().zip(p.grenade_counts()).filter(|(i, _)| is_kind(&i.def, kind)).map(|(_, n)| n).sum()
}

/// What an order or a plan step needs a member to carry
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    Grenade(Grenade),
}

impl Need {
    /// How many of it `slot` carries
    fn carried(self, sim: &Sim, slot: usize) -> u32 {
        match self {
            Need::Grenade(kind) => carried(&sim.players[slot], kind),
        }
    }

    /// The members of `up` who carry it: the order's refusal and the step's carrier are the same list
    fn carriers(self, sim: &Sim, up: &[usize]) -> Vec<usize> {
        up.iter().copied().filter(|&s| self.carried(sim, s) > 0).collect()
    }
}

/// Whether a grenade item is of `kind`: the flashbang, or the frag grenade proper (a smoke
/// grenade goes off as a frag does, by its file, but is not one)
fn is_kind(def: &crate::equipment::GrenadeDef, kind: Grenade) -> bool {
    match kind {
        Grenade::Flashbang => def.class == Class::Flashbang,
        Grenade::FragGrenade => def.class == Class::Frag && def.name.eq_ignore_ascii_case("FragGrenade"),
    }
}

/// Whether the grenade in `p`'s hand is of `kind`
fn holding_kind(p: &PlayerState, kind: Grenade) -> bool {
    p.equipped_grenade && if p.gear.items.is_empty() { kind == Grenade::FragGrenade } else { is_kind(&p.gear.def(), kind) }
}

/// A post member's spot (x, z) and the way it faces, as the original lays a Cover's or a Defend's
/// team out about the post: `d` the post's way (x, z, unit), `k` the member's rank among the
/// team's members the player does not play, `m` how many the team counts less a player leader,
/// `leader` for the team's own leader (who stands on the post)
pub(crate) fn post_spot(post: V3, d: [f32; 2], k: usize, m: usize, defend: bool, leader: bool) -> ([f32; 2], [f32; 2]) {
    use std::f32::consts::PI;
    const R: f32 = 36.25;
    const ROW: f32 = 150.0;
    let (px, pz) = (post[0], post[2]);
    let at = if k == 0 {
        if leader { [px, pz] } else { [px - R * d[0] - R * d[1], pz - R * d[1] + R * d[0]] }
    } else {
        let n = k.div_ceil(2) as f32;
        let back = [px - ROW * n * d[0], pz - ROW * n * d[1]];
        let aside = !defend || ((k == 1 || k == 2) && m > 2);
        match (aside, k % 2 == 0) {
            (false, _) => back,
            (true, true) => [back[0] + ROW * n * d[1], back[1] - ROW * n * d[0]],
            (true, false) => [back[0] - ROW * n * d[1], back[1] + ROW * n * d[0]],
        }
    };
    let a = if defend {
        match k {
            0 => 0.0,
            2 => -2.0 * PI / m.max(1) as f32,
            3 => 4.0 * PI / m.max(1) as f32,
            _ => 2.0 * PI / m.max(1) as f32,
        }
    } else {
        let a = PI / (m + 1) as f32;
        if m % 2 == 0 {
            let a = if k % 2 == 0 { -a } else { a };
            if k < 3 { a * 0.5 } else { a }
        } else {
            match k {
                0 => 0.0,
                2 => -a,
                _ => a,
            }
        }
    };
    // d turned about +y by -a
    let (s, c) = (-a).sin_cos();
    (at, [d[0] * c + d[1] * s, -d[0] * s + d[1] * c])
}

/// A point of the floor at or near `at`, as a plan gives it (a little above its floor)
fn floor_of(sim: &Sim, at: V3) -> Option<V3> {
    sim.world.ground_at(at[0], at[2], at[1] + 100.0).map(|y| [at[0], y, at[2]])
}

/// Whether the straight walk from `base` to `at` at `radius` is clear of walls and ledges
fn post_way_clear(sim: &Sim, base: V3, at: V3, radius: f32) -> bool {
    match sim.sht.as_ref() {
        Some(sht) => crate::sim::sweep::sweep_with_radius(sht, base, at, radius).clear(),
        None => true,
    }
}

/// The floor under `p` when it is near `p`'s height, a spot a body fits on
fn spot_floor(sim: &Sim, p: V3) -> Option<V3> {
    let y = sim.world.ground_at(p[0], p[2], p[1] + 100.0).filter(|y| (*y - p[1]).abs() <= 120.0)?;
    let spot = [p[0], y, p[2]];
    (sim.world.wall_clearance(&Player::new(spot)) >= 0.0).then_some(spot)
}

/// Whether nothing a grenade strikes is between `a` and `b`
fn grenade_clear(sim: &Sim, a: V3, b: V3) -> bool {
    let d = sub(b, a);
    let l = length(d);
    l < 1.0 || sim.world.grenade_hit(a, d.map(|v| v / l), l).is_none_or(|h| h.dist >= l - 2.0)
}

/// The doorway a room step at `at` means, as the original finds it: the nearest portal of the level that is a doorway, or door that stands in none; with
/// the doors in it, and its normal toward `team`
fn doorway_near(sim: &Sim, at: V3, team: V3) -> Option<(Doorway, Vec<usize>)> {
    let near = |d: &Doorway| {
        let f = flat(d.centre, at);
        (f <= room::DOORWAY_NEAR && (d.centre[1] - at[1]).abs() < 250.0).then_some(f)
    };
    let mut best: Option<(f32, Doorway, Vec<usize>)> = None;
    let mut consider = |d: Doorway, doors: Vec<usize>| {
        if let Some(f) = near(&d) {
            if best.as_ref().is_none_or(|b| f < b.0) {
                best = Some((f, d, doors));
            }
        }
    };
    for portal in 0..sim.level.portals.portals.len() {
        if let Some(d) = portal_doorway(sim, portal) {
            let doors = sim.doors.iter().enumerate().filter(|(_, x)| x.portal == Some(portal)).map(|(i, _)| i).collect();
            consider(d, doors);
        }
    }
    for i in 0..sim.doors.len() {
        if sim.doors[i].portal.is_none() {
            if let Some(d) = leaf_doorway(sim, i) {
                consider(d, vec![i]);
            }
        }
    }
    best.map(|(_, d, doors)| (d.toward(team), doors))
}

/// What a Snipe's hand-out reads of a member: his primary gun (loaded, held as a sniper rifle),
/// whether his secondary is loaded, and his Sniper skill
#[derive(Clone, Copy, Debug)]
pub(crate) struct SnipeHand {
    pub slot: usize,
    pub primary: Option<(bool, bool)>,
    pub secondary: bool,
    pub skill: i32,
}

/// Who a Snipe lists, in order, and whether each shoots (else he guards). Shooters: the members
/// whose primary is a loaded gun held as a sniper rifle, best Sniper skill first (one goes in
/// ahead of the first listed with less skill); when every member is one, the last of them guards.
/// With none: the same with any loaded primary, then any loaded secondary, a member going in
/// ahead of one with less skill always, at the end only while fewer than one (three members or
/// fewer) or two are listed. Then every other member guards, in the team's order.
pub(crate) fn snipe_list(hands: &[SnipeHand]) -> Vec<(usize, bool)> {
    fn by_skill(list: &mut Vec<SnipeHand>, h: SnipeHand, cap: Option<usize>) {
        match list.iter().position(|o| h.skill > o.skill) {
            Some(i) => list.insert(i, h),
            None if cap.is_none_or(|c| list.len() < c) => list.push(h),
            None => {}
        }
    }
    let m = hands.len();
    let mut list: Vec<SnipeHand> = Vec::new();
    for h in hands.iter().filter(|h| h.primary == Some((true, true))) {
        by_skill(&mut list, *h, None);
    }
    if !list.is_empty() && m > 1 && list.len() == m {
        list.pop();
    }
    if list.is_empty() {
        let cap = if (1..=3).contains(&m) { 1 } else { 2 };
        for h in hands.iter().filter(|h| h.primary.is_some_and(|p| p.0)) {
            by_skill(&mut list, *h, Some(cap));
        }
        if list.is_empty() {
            for h in hands.iter().filter(|h| h.secondary) {
                by_skill(&mut list, *h, Some(cap));
            }
        }
    }
    let mut out: Vec<(usize, bool)> = list.iter().map(|h| (h.slot, true)).collect();
    out.extend(hands.iter().filter(|h| !out.iter().any(|o| o.0 == h.slot)).map(|h| (h.slot, false)).collect::<Vec<_>>());
    out
}

/// A Snipe member's spot on the flat, the `k`th listed: d the unit way from the post to the aim.
/// The first takes the post when he is the leader, else one body back and aside; the others go
/// 100 back for each pair, 270 aside for a shooter or 135 for a guard, alternate sides
pub(crate) fn snipe_spot(post: V3, d: [f32; 2], k: usize, shooter: bool, leader: bool) -> [f32; 2] {
    const R: f32 = 36.25;
    let (px, pz) = (post[0], post[2]);
    if k == 0 {
        return if leader { [px, pz] } else { [px - R * d[0] - R * d[1], pz - R * d[1] + R * d[0]] };
    }
    let n = k.div_ceil(2) as f32;
    let back = [px - 100.0 * n * d[0], pz - 100.0 * n * d[1]];
    let s = if shooter { 270.0 } else { 135.0 };
    if k % 2 == 0 { [back[0] + s * d[1], back[1] - s * d[0]] } else { [back[0] - s * d[1], back[1] + s * d[0]] }
}

/// Whether a Snipe shooter at `shooter_pos` sees the `aim` area: the ray from 75 above his feet
/// to 150 above the aim is clear, or strikes within 200 of the aim
pub(crate) fn snipe_sees_area(sim: &Sim, shooter_pos: V3, aim: V3) -> bool {
    let from = [shooter_pos[0], shooter_pos[1] + SNIPE_EYE_UP, shooter_pos[2]];
    let to = [aim[0], aim[1] + SNIPE_AIM_UP, aim[2]];
    let d = sub(to, from);
    let len = length(d);
    if len < 1e-3 {
        return true;
    }
    let dir = d.map(|v| v / len);
    match sim.world.shot_hit(from, dir, len) {
        None => true,
        Some(hit) => {
            let at = [from[0] + dir[0] * hit.dist, from[1] + dir[1] * hit.dist, from[2] + dir[2] * hit.dist];
            dist3(at, aim) <= SNIPE_SEES_NEAR
        }
    }
}

/// Where a Snipe shooter looks in scan `phase` (-1 or 0..=9) from `eye` toward `aim`:
/// even phases, -1 and 9 look at `aim`; 1 and 5 to one side, 3 and 7 to the other, 1 and 3 up,
/// 5 and 7 down, scaled by D = distance(eye, aim) (0.5 D across and 0.25 D up/down when zoomed,
/// 0.1 D across and 0.1 D up/down otherwise)
pub(crate) fn snipe_scan_point(eye: V3, aim: V3, phase: i8, zoomed: bool) -> V3 {
    let dist = dist3(eye, aim);
    let (fx, fz) = (aim[0] - eye[0], aim[2] - eye[2]);
    let fl = fx.hypot(fz);
    if fl < 1e-4 {
        return aim;
    }
    let right = [-fz / fl, 0.0, fx / fl];
    let (across, vert) = if zoomed { (0.5 * dist, 0.25 * dist) } else { (0.1 * dist, 0.1 * dist) };
    match phase {
        1 => [aim[0] + across * right[0], aim[1] + vert, aim[2] + across * right[2]],
        3 => [aim[0] - across * right[0], aim[1] + vert, aim[2] - across * right[2]],
        5 => [aim[0] + across * right[0], aim[1] - vert, aim[2] + across * right[2]],
        7 => [aim[0] - across * right[0], aim[1] - vert, aim[2] - across * right[2]],
        _ => aim,
    }
}

/// Whether the Snipe shooter's scope-up flag is raised in scan `phase`: on in 0..=8 unless
/// zoomed in phase 4, off in -1 and 9
pub(crate) fn snipe_scan_raised(phase: i8, zoomed: bool) -> bool {
    (0..9).contains(&phase) && !(zoomed && phase == 4)
}

/// Look-around motion played in place by a Rainbow Snipe guard, standing or crouched
pub(crate) fn snipe_guard_motion(crouched: bool) -> &'static str {
    if crouched { "tmo_tw2" } else { "tmib_1" }
}

/// Where a Snipe guard standing at `at` looks: away from `aim` along `post - aim` at eye height
fn snipe_guard_face(at: V3, post: V3, aim: V3, eye: f32) -> V3 {
    [at[0] + post[0] - aim[0], at[1] + eye + post[1] - aim[1], at[2] + post[2] - aim[2]]
}

/// Whether `slot`'s primary gun (the first it carries: the default MP5K when none) has rounds, and
/// whether it is a shotgun
fn primary_gun(sim: &Sim, slot: usize) -> (bool, bool) {
    let p = &sim.players[slot];
    match p.arms.held.first() {
        None => (p.ammo + p.reserve > 0, false),
        Some(h) => {
            let rounds = if p.arms.current == 0 { p.ammo + p.reserve } else { h.ammo + h.reserve };
            (rounds > 0, h.weapon.reload_class.eq_ignore_ascii_case("shotgun"))
        }
    }
}

/// Who shoots a lock: a member whose primary gun is a loaded shotgun. The original takes
/// the one with the highest of a character number (ours: the first in
/// file), and failing a shotgun, one whose primary gun has rounds at all; ours does not, since
/// in the game only a shotgun round breaches a door, and the door is opened as a door is.
pub(super) fn lock_shooter(sim: &Sim, up: &[usize]) -> Option<usize> {
    up.iter().copied().find(|&s| primary_gun(sim, s) == (true, true))
}

/// How many breaching charges `slot` carries
fn charges(sim: &Sim, slot: usize) -> u32 {
    sim.gadgets.loadout_of(slot).map_or(0, |l| l.count(crate::equipment::ItemKind::Charge(crate::equipment::ChargeKind::Breaching)))
}

enum Leg {
    Moving,
    Arrived,
    Failed,
}

enum Flow {
    Running,
    Done(&'static str, String),
}

impl Squad {
    /// Give the squad the plan of team `number`: its first words of engagement apply at once and
    /// its steps wait to be run. `follow` says whether it keeps to a player rather than runs
    /// its plan.
    pub fn set_plan(&mut self, number: u32, orders: &[Step], follow: bool) {
        let mut team = TeamState { number, follow, ..TeamState::default() };
        let mut opening = true;
        for step in orders {
            match step {
                Step::Mode(m) if opening => team.mode = *m,
                Step::Speed(s) if opening => team.speed = *s,
                other => {
                    opening = false;
                    team.plan.push(other.clone());
                    team.queue.push_back(Queued { step: other.clone(), order: false });
                }
            }
        }
        team.planned = team.queue.len();
        self.team = team;
    }

    /// A squad of no one yet, for another team, that shares this one's grid
    pub fn sibling(&self) -> Squad {
        let mut s = Squad::new(None);
        s.nav = self.nav.clone();
        s
    }

    /// Take another team into the mission
    pub fn add_team(&mut self, team: Squad) {
        self.others.push(team);
    }

    /// Every team of the mission, the player's first
    pub fn teams(&self) -> impl Iterator<Item = &Squad> {
        std::iter::once(self).chain(self.others.iter())
    }

    /// The team that has plan number `number`
    pub fn team_numbered(&self, number: u32) -> Option<&Squad> {
        self.teams().find(|t| t.team.number == number)
    }

    pub fn team_numbered_mut(&mut self, number: u32) -> Option<&mut Squad> {
        if self.team.number == number { Some(self) } else { self.others.iter_mut().find(|t| t.team.number == number) }
    }

    /// When each go code was last given (negative infinity if it has not been)
    pub fn go_codes(&self) -> [f32; 4] {
        self.go_codes
    }

    /// Give go code `code` (0 to 3, Alpha to Delta) at the game's time: every team's plan sees it
    pub fn give_go_code(&mut self, sim: &Sim, code: usize) -> &'static str {
        if code > 3 {
            return "No such go code";
        }
        self.go_codes[code] = sim.time;
        self.note_team(sim, "GoCode", "given", code_name(code as i32));
        ["Go code: ALPHA", "Go code: BRAVO", "Go code: CHARLIE", "Go code: DELTA"][code]
    }

    /// The team's rules of engagement
    pub fn mode(&self) -> RoeMode {
        self.team.mode
    }

    pub fn speed(&self) -> RoeSpeed {
        self.team.speed
    }

    /// Whether the team's members are held in place (the team hold flag)
    pub fn holding(&self) -> bool {
        self.order == Order::Hold
    }

    /// Hold team `number` where it is, or let it go on (the team hold flag). False if there is no such team.
    pub fn hold_team(&mut self, number: u32, hold: bool) -> bool {
        let Some(team) = self.team_numbered_mut(number) else { return false };
        match (hold, team.order == Order::Hold) {
            (true, false) => team.order = Order::Hold,
            // The executor sends a team that has a plan on; the rest fall in on whoever leads them
            (false, true) => {
                team.order = Order::Follow;
                team.team.owns_order = false;
            }
            _ => {}
        }
        true
    }

    /// Cycle the team's mode, unless the last change was less than a second ago. Says what to show.
    pub fn cycle_mode(&mut self, now: f32) -> String {
        if now < self.roe_ready {
            return "Wait".to_string();
        }
        self.roe_ready = now + ROE_COOLDOWN;
        self.team.mode = next_mode(self.team.mode);
        format!("Mode: {}", mode_name(self.team.mode))
    }

    /// Cycle the team's speed (see `next_speed` for `original`), under the same hold-off
    pub fn cycle_speed(&mut self, now: f32, original: bool) -> String {
        if now < self.roe_ready {
            return "Wait".to_string();
        }
        self.roe_ready = now + ROE_COOLDOWN;
        self.team.speed = next_speed(self.team.speed, original);
        format!("Speed: {}", speed_name(self.team.speed))
    }

    /// Whether the team keeps to the player: when it stops, it carries on with its plan (and the
    /// step it was at starts again)
    pub fn set_follow(&mut self, follow: bool) {
        if self.team.follow == follow {
            return;
        }
        self.team.follow = follow;
        if follow {
            self.pause_plan();
        }
    }

    /// The player skips the waypoint being gone to. A team running its plan gives the point up and
    /// goes on to the next; one that follows the player gives it up in the plan's cursor that
    /// follows his walk. False when the plan has no
    /// point left.
    pub fn skip_waypoint(&mut self) -> bool {
        if self.team.follow {
            // The plan's cursor, which follows the player's walk, goes on past the point too
            let any = !crate::waypoint::route(&self.team.plan).is_empty();
            if any {
                self.team.skip_point();
            }
            return any;
        }
        let skipped = self.team.skip_point();
        if skipped {
            // Whatever it was doing for the point is let go: the next tick starts the next step
            self.scripts.clear();
        }
        skipped
    }

    /// Put the step under way back at the front of the queue if the plan gave it, and let go of the order
    pub(super) fn pause_plan(&mut self) {
        self.team.set_out = None;
        if self.team.cur.as_ref().is_some_and(|r| !r.item.order) {
            let r = self.team.cur.take().unwrap();
            self.team.queue.push_front(r.item);
        }
        if self.team.cur.is_none() {
            self.team.owns_order = false;
            if self.order != Order::Hold {
                self.order = Order::Follow;
            }
        }
    }

    /// Drop the player's orders: the one under way and those waiting. The plan resumes.
    pub fn cancel_orders(&mut self) {
        if self.team.cur.as_ref().is_some_and(|r| r.item.order) {
            self.team.cur = None;
        }
        self.team.queue.retain(|q| !q.order);
        self.team.held.clear();
        self.scripts.clear();
        if self.team.cur.is_none() {
            self.team.owns_order = false;
        }
        // An order of the player's ends an elite team's entry under way
        self.end_entry();
    }

    /// Put an order at the head of the queue, as the original does: the step under way goes back
    /// behind it to start again, and the plan carries on after
    pub fn push_front(&mut self, step: Step) {
        if let Some(r) = self.team.cur.take() {
            self.team.queue.push_front(r.item);
        }
        self.scripts.clear();
        self.team.queue.push_front(Queued { step, order: true });
        self.team.held.clear();
        // The order takes the squad off whatever it was told to do before
        if self.order != Order::Hold && !self.team.owns_order {
            self.order = Order::Follow;
        }
    }

    /// Whether a room order of the player's is followed by a room clear (the `room_entry` setting):
    /// not under elite, whose own entry follows the bang
    fn room_entry_on(&self) -> bool {
        self.room_entry && self.ai != RainbowAi::Elite
    }

    /// The living members' slots, in file
    pub(super) fn up(&self, sim: &Sim) -> Vec<usize> {
        self.members.iter().map(|m| m.slot).filter(|&s| alive(sim, s)).collect()
    }

    /// The gait the leader is made to keep when it is moving on the executor's orders
    pub(super) fn forced_gait(&self) -> Option<Gait> {
        ((self.team.owns_order || self.team.search.is_some()) && matches!(self.order, Order::Go { .. })).then(|| gait_of(self.team.mode, self.team.speed))
    }

    pub(super) fn note_team(&mut self, sim: &Sim, step: impl Into<String>, what: &'static str, detail: impl Into<String>) {
        self.note_team_number(sim, self.team.number, step, what, detail);
    }

    pub(super) fn note_team_number(&mut self, sim: &Sim, number: u32, step: impl Into<String>, what: &'static str, detail: impl Into<String>) {
        let (point, leader) = self.team_numbered(number).map_or(([0, 0], None), |team| {
            let leader = team.members.iter().map(|m| m.slot).find(|&s| alive(sim, s)).map(|s| sim.players[s].player.pos);
            (team.team.point_progress(), leader)
        });
        self.events.push(AiEvent::Team { t: sim.time, team: number, step: step.into(), what, detail: detail.into(), point, leader });
    }

    fn say(&mut self, sim: &Sim, what: &'static str, step: &Step, detail: impl Into<String>) {
        self.note_team(sim, step_name(step), what, detail);
    }

    /// What this team is doing, as a line of the report. `human` is the player's slot, for the
    /// player's team, whose operative is one of its number.
    pub fn line(&self, sim: &Sim, human: Option<usize>) -> TeamLine {
        let up = self.up(sim).len() + human.is_some_and(|h| alive(sim, h)) as usize;
        let total = self.members.len() + human.is_some() as usize;
        let (step, action) = self.describe(sim, up == 0);
        // A team with no step under way is at its next waypoint (the one the player's team follows
        // the player to): the words are of the step at the front of the queue
        let at_step = self.team.cur.as_ref().map(|r| &r.item.step).or_else(|| self.team.queue.front().map(|q| &q.step));
        let caption = self.team_caption(at_step);
        let at = self.up(sim).first().map(|&s| sim.players[s].player.pos);
        TeamLine { number: self.team.number, player: human.is_some(), up, total, step, action, caption, mode: self.team.mode, speed: self.team.speed, left: self.team.queue.len(), at }
    }

    /// Whether the team is walking on an order of its own that is not a plan step (the player's
    /// move order, or a stack), not yet there
    fn walking(&self) -> bool {
        matches!(self.order, Order::Go { reached: false, .. })
    }

    /// The strip's words: the plan step's, except that a team searching says SEARCHING (our own
    /// word, the game has none for a search) and a team walking on an order outside its plan says
    /// the rule of engagement's move words instead of WAITING
    fn team_caption(&self, at_step: Option<&Step>) -> Option<(&'static str, Option<u8>)> {
        if self.team.search.is_some() {
            return Some((SEARCHING_KEY, None));
        }
        if at_step.is_none() && self.walking() {
            return caption_for(Some(&Step::Speed(self.team.speed)), true, self.team.mode);
        }
        caption_for(at_step, self.team.queue.is_empty(), self.team.mode)
    }

    fn describe(&self, _sim: &Sim, out: bool) -> (String, String) {
        let assault = || match self.team.mode {
            RoeMode::Engage => "ASSAULTING",
            RoeMode::SilentEngage => "INFILTRATING",
            RoeMode::Recon => "RECON",
            RoeMode::Escort => "ESCORTING",
        };
        if out {
            return ("out".to_string(), "OUT OF ACTION".to_string());
        }
        // Held by the player, or an elite team holding at a door for his go
        if self.order == Order::Hold || self.entry_holds() {
            return ("hold".to_string(), "HOLDING".to_string());
        }
        match self.team.cur.as_ref() {
            Some(r) => {
                let name = step_name(&r.item.step).to_string();
                let word = match &r.item.step {
                    Step::MoveTo { .. } => assault().to_string(),
                    Step::WaitFor { code } => format!("WAIT-{}", ["A", "B", "C", "D"].get(*code as usize).copied().unwrap_or("?")),
                    Step::Cover { .. } => "COVERING".to_string(),
                    Step::Defend { .. } => "DEFENDING".to_string(),
                    Step::Snipe { .. } => "SNIPING".to_string(),
                    Step::GrenadeRoom { grenade: Grenade::Flashbang, .. } => "FLASHBANG".to_string(),
                    Step::GrenadeRoom { .. } => "GRENADE".to_string(),
                    Step::BreachDoor { .. } => "BREACHING".to_string(),
                    Step::ManipulateObject { .. } => "SPECIAL".to_string(),
                    _ => assault().to_string(),
                };
                (name, word)
            }
            None if self.team.search.is_some() => ("search".to_string(), "SEARCHING".to_string()),
            None if self.team.follow => ("follow".to_string(), assault().to_string()),
            None if self.team.queue.is_empty() && self.walking() => ("move".to_string(), assault().to_string()),
            None if self.team.queue.is_empty() => ("waiting".to_string(), "WAITING".to_string()),
            None => ("ready".to_string(), assault().to_string()),
        }
    }

    /// Every team's line, the player's first
    pub fn team_lines(&self, sim: &Sim, human: usize) -> Vec<TeamLine> {
        // Watching, the team of the man watched is the first line, as the player's own is in play
        if let Some(at) = self.watched_at(human) {
            let mut own = self.others[at].line(sim, None);
            own.player = true;
            let mut out = vec![own];
            out.extend(self.others.iter().enumerate().filter(|(k, _)| *k != at).map(|(_, t)| t.line(sim, None)));
            return out;
        }
        let mut out = vec![self.line(sim, Some(human))];
        out.extend(self.others.iter().map(|t| t.line(sim, None)));
        out
    }

    /// The status report: a line for each team, the player's first
    pub fn report(&self, sim: &Sim, human: usize) -> Vec<String> {
        self.team_lines(sim, human).iter().map(TeamLine::report).collect()
    }

    // ---- the executor

    /// One tick of this team's executor: carry on with the step under way, and start those that
    /// follow, for as long as they end at once. `human` is the player's slot, for the player's
    /// team.
    pub(super) fn run_team(&mut self, sim: &mut Sim, human: Option<usize>, codes: [f32; 4]) {
        self.scripts.clear();
        self.spots.clear();
        let up = self.up(sim);
        // The player leads the team: its plan goes on as he walks it, whatever the team does (it has
        // fallen, holds, or runs an order of his), but for a step of the plan's own under way
        if let (Some(h), true, false) = (human, self.team.follow, self.team.cur.as_ref().is_some_and(|r| !r.item.order)) {
            let feet = sim.players[h].player.pos;
            let handed = self.team.player_cursor(feet, &codes, sim.time, sim.plan_execution);
            if !up.is_empty() {
                handed.into_iter().rev().for_each(|step| self.push_front(step));
            }
        }
        if up.is_empty() {
            return;
        }
        // Held in place, nothing goes on
        if self.order == Order::Hold {
            return;
        }
        // A team that is searching runs no plan and sends itself nowhere: its search gives the
        // orders, and a step of its own begins only when the search itself puts one in front
        if (self.team.search.is_some() || self.team.search_hold) && self.team.cur.is_none() && !self.team.queue.front().is_some_and(|q| q.order) {
            return;
        }
        let now = sim.time;
        // The member in front is not who it was (the leader fell): the step under way goes on with
        // the new one, its goal, its wait and the time the team set out for it as they were, and
        // only its clock of headway begins again
        if self.team.led_by != Some(up[0]) {
            if sim.leader_carries && self.team.led_by.is_some() {
                if let Some(r) = self.team.cur.as_mut() {
                    r.best = f32::INFINITY;
                    r.best_at = now;
                }
            }
            self.team.led_by = Some(up[0]);
        }
        // The room just cleared is held until the player comes near it, or something else is to be done
        if !self.team.held.is_empty() {
            let near = human.is_some_and(|h| flat(sim.players[h].player.pos, self.team.held_at) < ROOM_HOLD_NEAR);
            if near || self.team.cur.is_some() || self.team.queue.front().is_some_and(|q| q.order || !self.team.follow) {
                self.team.held.clear();
            } else {
                let held: Vec<Spot> = self.team.held.iter().filter(|s| alive(sim, s.slot)).copied().collect();
                self.spots.extend(held);
            }
        }
        for _ in 0..64 {
            if self.team.cur.is_none() {
                // The plan's own steps wait while the team searches or is held by a search
                let held_by_search = self.team.search.is_some() || self.team.search_hold;
                let runnable = self.team.queue.front().is_some_and(|q| q.order || (!self.team.follow && !held_by_search));
                if !runnable {
                    break;
                }
                let item = self.team.queue.pop_front().expect("a front step");
                self.team.set_out.get_or_insert(now);
                self.team.cur = Some(Running::new(item, now));
            }
            self.team.event_point = Some(self.team.point_progress());
            let mut r = self.team.cur.take().expect("a step");
            let step = r.item.step.clone();
            match self.advance_with_clear(sim, &up, &codes, &mut r, human.is_none()) {
                Flow::Running => {
                    self.team.cur = Some(r);
                    self.team.event_point = None;
                    break;
                }
                Flow::Done(what, detail) => {
                    self.team.finished += 1;
                    // The next wait is one the team sets out for from here
                    if matches!(step, Step::WaitFor { .. } | Step::Cover { .. } | Step::Defend { .. } | Step::Snipe { .. } | Step::GrenadeRoom { .. } | Step::BreachDoor { .. }) {
                        self.team.set_out = None;
                    }
                    self.say(sim, what, &step, detail);
                    self.scripts.clear();
                    self.spots.clear();
                    // Ours, a setting: after a room order of the player's that was carried out, the
                    // team goes into the room (the original's step ends here)
                    if let (true, true, "done", Some(d)) = (r.item.order, self.room_entry_on(), what, r.doorway) {
                        if matches!(step, Step::GrenadeRoom { .. } | Step::BreachDoor { .. }) {
                            let at = d.inside(room::CLEAR_REACH);
                            self.team.queue.push_front(Queued { step: Step::ClearRoom { at }, order: true });
                        }
                    }
                    // and holds it till the player comes, rather than walk back out to them
                    if let (true, Some(_), Step::ClearRoom { at }) = (r.item.order, human, &step) {
                        self.team.held = r.spots.clone();
                        self.team.held_at = *at;
                        self.spots.extend(r.spots.iter().copied());
                    }
                }
            }
            self.team.event_point = None;
        }
        if self.team.cur.is_some() {
            self.team.owns_order = true;
        } else if self.team.owns_order && self.team.search.is_none() {
            // Nothing left to run: follow the player again, or stand where the leader is
            self.team.owns_order = false;
            if human.is_some() && self.team.follow {
                self.order = Order::Follow;
                self.hurry_until = now + 8.0;
            } else {
                let at = sim.players[up[0]].player.pos;
                self.order = Order::Go { point: at, reached: true };
            }
        }
    }

    /// A plan's MoveTo leg as the original walks it: the point is reached within `LEG_REACHED`, or passed
    /// (`leg_arrived`); near it, with a MoveTo next whose way from the point is clear, the corner is cut
    /// (`corner_cut`), the leader steering at a point along that way when the floor is there and his own way to it is
    /// clear; a point with no way to it is dropped; no clock gives a leg up
    fn plan_leg(&mut self, sim: &Sim, up: &[usize], r: &mut Running, goal: V3) -> Flow {
        let lead = &sim.players[up[0]];
        let me = lead.player.pos;
        let view = crate::net::bot::horizontal(dequantize(lead.look.0));
        if leg_arrived(me, [view[0], view[2]], lead.moved_speed > 0.0, goal) {
            self.go_reach = None;
            return Flow::Done("done", String::new());
        }
        if self.members.first().is_some_and(|m| m.no_way()) {
            self.go_reach = None;
            return Flow::Done("skipped", "no way to the point".to_string());
        }
        let next = match self.team.queue.front() {
            Some(Queued { step: Step::MoveTo { at, .. }, order: false }) => floor_of(sim, *at),
            _ => None,
        };
        let mut steer = goal;
        if let Some(next) = next {
            let clear = |a: V3, b: V3| sim.sht.as_ref().is_none_or(|sht| crate::sim::sweep::sweep_with_radius(sht, a, b, 0.9 * LEG_PASSED) != crate::sim::sweep::Sweep::Blocked);
            match corner_cut(me, goal, next) {
                Cut::Next if flat(next, goal) < 1e-3 || clear(goal, next) => {
                    self.go_reach = None;
                    return Flow::Done("done", "the corner cut".to_string());
                }
                Cut::Carrot(c) if clear(goal, next) => {
                    if let Some(c) = floor_of(sim, c).filter(|c| clear(me, *c)) {
                        r.goal = Some(c);
                        steer = c;
                    }
                }
                _ => {}
            }
        }
        self.go_reach = Some(LEG_REACHED);
        if !matches!(self.order, Order::Go { point, reached: false } if point == steer) {
            self.front = yaw_of(sub(steer, me));
            self.order = Order::Go { point: steer, reached: false };
        }
        Flow::Running
    }

    /// Where to send the leader: the order and the front, once, so that the squad's own
    /// bookkeeping of arrival does not run
    fn go_to(&mut self, sim: &Sim, up: &[usize], r: &mut Running, goal: V3, radius: f32) -> Leg {
        let now = sim.time;
        // While the entry holds the team for the clear calls, the leg neither arrives nor gives up
        if self.entry_clear_wait() {
            r.best_at = now;
            return Leg::Moving;
        }
        let feet = sim.players[up[0]].player.pos;
        let d = flat(feet, goal);
        if d <= radius && (feet[1] - goal[1]).abs() < 150.0 {
            return Leg::Arrived;
        }
        if d < r.best - 40.0 {
            r.best = d;
            r.best_at = now;
        } else if now - r.best_at > LEG_PATIENCE {
            return Leg::Failed;
        }
        if !matches!(self.order, Order::Go { point, reached: false } if point == goal) {
            self.front = yaw_of(sub(goal, feet));
            self.order = Order::Go { point: goal, reached: false };
        }
        Leg::Moving
    }

    /// Whether the leader can steer on past `point` toward the next point of the plan. Route
    /// points passed this way are never put in front of the team again.
    fn passed_move_point(&self, sim: &Sim, leader: usize, point: V3) -> bool {
        let feet = sim.players[leader].player.pos;
        let to_point = length(sub(point, feet));
        if to_point > ROUTE_AHEAD {
            return false;
        }
        let Some(Queued { step: Step::MoveTo { at: next, .. }, order: false }) = self.team.queue.front() else { return false };
        let Some(next) = floor_of(sim, *next) else { return false };
        if !direct_clear(sim, point, next) {
            return false;
        }
        let d = length(sub(next, point));
        if d < 1.0 {
            return true;
        }
        let reach = (ROUTE_AHEAD - to_point).min(d);
        let carrot = [0, 1, 2].map(|k| point[k] + (next[k] - point[k]) * reach / d);
        direct_clear(sim, feet, carrot)
    }

    /// Stand where the leader is, the rest behind it, looking toward `face`
    fn hold_here(&mut self, sim: &Sim, up: &[usize], face: Option<V3>) {
        let feet = sim.players[up[0]].player.pos;
        if let Some(f) = face {
            self.front = yaw_of(sub(f, feet));
        }
        let near = matches!(self.order, Order::Go { point, reached: true } if flat(point, feet) < 30.0);
        if !near {
            self.order = Order::Go { point: feet, reached: true };
        }
    }

    fn advance_with_clear(&mut self, sim: &mut Sim, up: &[usize], codes: &[f32; 4], r: &mut Running, ai_led: bool) -> Flow {
        if ai_led && self.ai == RainbowAi::Original && self.team.search.is_none()
            && matches!(r.item.step, Step::MoveTo { .. })
        {
            let leader = up[0];
            let feet = sim.players[leader].player.pos;
            let before = r.move_from.replace((leader, feet));
            if r.entry_clear.is_none() && matches!(self.team.mode, RoeMode::Engage | RoeMode::SilentEngage)
                && matches!(self.team.speed, RoeSpeed::Blitz | RoeSpeed::Normal)
                && let Some((was, from)) = before && was == leader
                && let Some((room, ahead)) = entered_room(sim, from, feet)
            {
                let step = Step::ClearRoom { at: feet };
                self.say(sim, "info", &step, format!("clearing room {room}"));
                let mut clear = Running::new(Queued { step, order: true }, sim.time);
                clear.clear_entry = Some((room, ahead));
                r.entry_clear = Some(Box::new(clear));
            }
            if let Some(clear) = r.entry_clear.as_mut() {
                let Step::ClearRoom { at } = &clear.item.step else { unreachable!() };
                let at = *at;
                if let Flow::Done(what, detail) = self.clear_room(sim, up, clear, at) {
                    self.say(sim, what, &Step::ClearRoom { at }, detail);
                    r.entry_clear = None;
                    self.spots.clear();
                    r.best = f32::INFINITY;
                    r.best_at = sim.time;
                } else {
                    return Flow::Running;
                }
            }
        } else {
            r.move_from = None;
            r.entry_clear = None;
        }
        self.advance(sim, up, codes, r)
    }

    fn advance(&mut self, sim: &mut Sim, up: &[usize], codes: &[f32; 4], r: &mut Running) -> Flow {
        let now = sim.time;
        let step = r.item.step.clone();
        match step {
            Step::Mode(m) => {
                self.team.mode = m;
                Flow::Done("done", mode_name(m).to_string())
            }
            Step::Speed(s) => {
                self.team.speed = s;
                Flow::Done("done", speed_name(s).to_string())
            }
            Step::Other(line) => Flow::Done("skipped", format!("not understood: {line}")),
            Step::MoveTo { at, .. } => {
                let Some(goal) = r.goal.or_else(|| floor_of(sim, at)) else { return Flow::Done("skipped", "no floor at the point".to_string()) };
                r.goal = Some(goal);
                if sim.plan_execution && !r.item.order {
                    return self.plan_leg(sim, up, r, goal);
                }
                self.go_reach = None;
                match if !r.item.order && self.passed_move_point(sim, up[0], goal) { Leg::Arrived } else { self.go_to(sim, up, r, goal, LEG_ARRIVE) } {
                    Leg::Moving => Flow::Running,
                    Leg::Arrived => Flow::Done("done", String::new()),
                    Leg::Failed => Flow::Done("skipped", "no headway toward the point".to_string()),
                }
            }
            Step::WaitFor { code } => {
                if !(0..4).contains(&code) {
                    // The plans put `WaitFor -1` before a manipulation, and name no code: as the
                    // original has it the team goes on at once (it is not held)
                    return if sim.plan_execution {
                        Flow::Done("done", "no go code named".to_string())
                    } else {
                        Flow::Done("skipped", "no go code named: not waited for".to_string())
                    };
                }
                let since = *r.arrived.get_or_insert(now);
                self.hold_here(sim, up, None);
                if Self::released(codes, code, now, since, self.team.set_out.unwrap_or(since), sim.plan_execution) {
                    Flow::Done("done", code_name(code).to_string())
                } else {
                    Flow::Running
                }
            }
            Step::Cover { at, watch, code } => self.post(sim, up, codes, r, at, Some(watch), code),
            Step::Defend { at, code } => self.post(sim, up, codes, r, at, None, code),
            Step::Snipe { at, target, code } => self.post(sim, up, codes, r, at, Some(target), code),
            Step::GrenadeRoom { grenade, at, n } => self.throw_room(sim, up, codes, r, grenade, at, n),
            Step::BreachDoor { at, n } => self.breach(sim, up, codes, r, at, n),
            Step::ClearRoom { at } => self.clear_room(sim, up, r, at),
            Step::ManipulateObject { name } => {
                if sim.mission_objects {
                    if let Some(oi) = sim.gadgets.objects.iter().position(|o| o.name.eq_ignore_ascii_case(&name)) {
                        return self.work_object(sim, up, r, oi);
                    }
                }
                self.open_door(sim, up, r, DoorWork::Named(name))
            }
        }
    }

    /// Cover, defend and snipe: go to the post, and hold it until a go code releases it, or a
    /// while if none is named
    #[allow(clippy::too_many_arguments)]
    fn post(&mut self, sim: &Sim, up: &[usize], codes: &[f32; 4], r: &mut Running, at: V3, watch: Option<V3>, code: i32) -> Flow {
        let now = sim.time;
        if r.stage == Stage::Go {
            let Some(goal) = r.goal.or_else(|| floor_of(sim, at)) else { return Flow::Done("skipped", "no floor at the post".to_string()) };
            r.goal = Some(goal);
            match self.go_to(sim, up, r, goal, LEG_ARRIVE) {
                Leg::Moving => return Flow::Running,
                Leg::Failed => return Flow::Done("skipped", "no way to the post".to_string()),
                Leg::Arrived => {
                    r.stage = Stage::Post;
                    r.arrived = Some(now);
                }
            }
        }
        self.hold_here(sim, up, watch);
        // An order's post is only held, but a "snipe here" (`snipe_anywhere`) covers what he sees as a plan's Snipe does
        let snipe_here = r.item.order && self.snipe_anywhere && matches!(r.item.step, Step::Snipe { at, target, .. } if flat(at, target) <= SNIPE_NO_AIM);
        if !r.item.order || snipe_here {
            match (r.item.step.clone(), watch) {
                (Step::Snipe { .. }, Some(aim)) => {
                    if !r.handed {
                        self.hand_out_snipe(sim, up, r, at, aim);
                    }
                    self.step_snipe(sim, up, r);
                }
                _ => {
                    if !r.handed {
                        self.hand_out_post(sim, up, r, at, watch);
                    }
                    self.keep_spots(sim, r);
                }
            }
        } else {
            self.keep_spots(sim, r);
        }
        let held = now - r.arrived.unwrap_or(now);
        let since = r.arrived.unwrap_or(now);
        if r.item.order {
            let released = codes.iter().any(|&c| c >= since) || held >= ORDER_POST;
            return if released { Flow::Done("done", format!("held {held:.0} s")) } else { Flow::Running };
        }
        // A plan's post holds no time of its own: its go code comes (at once when it names none,
        // else when the code is in its window) and the step ends the tick after
        if r.came.is_some_and(|t| now > t) {
            return Flow::Done("done", format!("held {held:.0} s"));
        }
        if r.came.is_none() && Self::released(codes, code, now, since, self.team.set_out.unwrap_or(since), sim.plan_execution) {
            r.came = Some(now);
        }
        Flow::Running
    }

    /// A post's spots, once: when the team has gathered (each member within 120, x and z, of the
    /// one ahead of it or of its own follow spot behind that one), each is given its spot about the post (`post_spot`; d toward the watched point, for a Defend the
    /// way the leader looks), snapped to the floor and taken only when the way from the post to it
    /// is clear for a body; a member whose spot is not stays where he is
    fn hand_out_post(&mut self, sim: &Sim, up: &[usize], r: &mut Running, post: V3, watch: Option<V3>) {
        if !Self::gathered(sim, up) {
            return;
        }
        r.handed = true;
        let d = match watch {
            Some(w) => [w[0] - post[0], w[2] - post[2]],
            None => {
                let yaw = dequantize(sim.players[up[0]].look.0).to_radians();
                [-yaw.sin(), yaw.cos()]
            }
        };
        let len = d[0].hypot(d[1]);
        if len < 1e-4 {
            return;
        }
        let d = [d[0] / len, d[1] / len];
        let Some(base) = floor_of(sim, post) else { return };
        let eye = sim.world.params().eye_height;
        let m = up.len();
        let radius = 0.9 * crate::sim::sweep::RADIUS;
        r.spots = up.iter().enumerate().skip(1).filter_map(|(k, &slot)| {
            let (xz, dir) = post_spot(base, d, k, m, watch.is_none(), false);
            let at = spot_floor(sim, [xz[0], base[1], xz[1]])?;
            let clear = post_way_clear(sim, base, at, radius);
            clear.then_some(Spot { slot, at, face: [at[0] + 200.0 * dir[0], at[1] + eye, at[2] + 200.0 * dir[1]], pitch: false })
        }).collect();
    }

    /// Whether the team has gathered: each member within 120, x and z, of the one ahead of it or of
    /// its own follow spot behind that one
    fn gathered(sim: &Sim, up: &[usize]) -> bool {
        up.windows(2).all(|w| {
            let (ahead, me) = (sim.players[w[0]].player.pos, sim.players[w[1]].player.pos);
            let away = flat(me, ahead);
            let spot = if away > 1e-3 { [0, 1, 2].map(|i| ahead[i] + (me[i] - ahead[i]) * super::GAP / away) } else { ahead };
            away <= 120.0 || flat(me, spot) <= 120.0
        })
    }

    /// Build a Snipe's firing list once the team has gathered: members are handed their spots one
    /// by one in list order as each earlier member is placed (`step_snipe`)
    fn hand_out_snipe(&mut self, sim: &Sim, up: &[usize], r: &mut Running, post: V3, aim: V3) {
        if !Self::gathered(sim, up) {
            return;
        }
        r.handed = true;
        let d = [aim[0] - post[0], aim[2] - post[2]];
        let len = d[0].hypot(d[1]);
        let level = len <= SNIPE_NO_AIM;
        // With no aim point he looks the way the post faces: along the planner's one unit, else the way the leader looks
        let d = if len > 1e-4 {
            [d[0] / len, d[1] / len]
        } else {
            let yaw = dequantize(sim.players[up[0]].look.0).to_radians();
            [-yaw.sin(), yaw.cos()]
        };
        let Some(base) = floor_of(sim, post) else { return };
        let eye = sim.world.params().eye_height;
        let aim = if level {
            let from = [base[0], base[1] + eye, base[2]];
            // As far along the level line as the mission lets anyone see (its sight distance), or to the
            // first thing in the way
            let range = sim.world.shot_hit(from, [d[0], 0.0, d[1]], sim.sight).map_or(sim.sight, |h| h.dist.min(sim.sight));
            [from[0] + d[0] * range, from[1], from[2] + d[1] * range]
        } else {
            aim
        };
        let hands: Vec<SnipeHand> = up.iter().map(|&slot| self.snipe_hand(sim, slot)).collect();
        let entries = snipe_list(&hands).into_iter().enumerate().filter_map(|(k, (slot, shooter))| {
            let index = up.iter().position(|&s| s == slot)?;
            let leader_at_post = k == 0 && index == 0;
            let feet = sim.players[slot].player.pos;
            let at = if leader_at_post { feet } else { base };
            let face = if shooter { aim } else { snipe_guard_face(at, post, aim, eye) };
            Some(SnipeEntry {
                slot,
                shooter,
                leader_at_post,
                assigned: leader_at_post,
                placed: leader_at_post,
                at,
                face,
                done: false,
                sees_area: false,
                scan_phase: -1,
                scan_next: 0.0,
                raised: false,
                guard_turned: false,
                glance_at: None,
                glances: 0,
                last_target: None,
            })
        }).collect();
        r.snipe = Some(SnipeState { base, post, aim, dir: d, level, entries, done: false, area_seen: false });
    }

    /// Advance a Snipe post each tick: hand out the next member's spot once every earlier member in
    /// the list is placed (within r + 5 on the flat), run each placed shooter's area-sight check
    /// and 10-phase scan with no target, and run each placed guard's look-around once turned
    fn step_snipe(&mut self, sim: &Sim, up: &[usize], r: &mut Running) {
        let Some(snipe) = r.snipe.as_mut() else {
            self.keep_spots(sim, r);
            return;
        };
        let now = sim.time;
        let eye_h = sim.world.params().eye_height;
        let radius = 0.9 * SNIPE_RADIUS;
        let base = snipe.base;
        let post = snipe.post;
        let aim = snipe.aim;
        let dir = snipe.dir;
        let level = snipe.level;

        // 1. Update placement for every living member already given his spot
        for e in &mut snipe.entries {
            if !alive(sim, e.slot) || !e.assigned {
                continue;
            }
            e.placed = e.leader_at_post || flat(sim.players[e.slot].player.pos, e.at) <= SNIPE_PLACED;
        }

        // 2. Members move in list order: assign the next unassigned member only when every earlier
        // living member is both assigned and placed
        for k in 0..snipe.entries.len() {
            let slot = snipe.entries[k].slot;
            if !alive(sim, slot) {
                continue;
            }
            if !snipe.entries[k].assigned {
                let index = up.iter().position(|&s| s == slot);
                let shooter = snipe.entries[k].shooter;
                let xz = snipe_spot(base, dir, k, shooter, index == Some(0));
                let clear_to = |at: V3| post_way_clear(sim, base, at, radius);
                let at = spot_floor(sim, [xz[0], base[1], xz[1]]).filter(|&at| clear_to(at))
                    .unwrap_or_else(|| index.and_then(|i| i.checked_sub(1)).and_then(|i| up.get(i)).map_or(base, |&s| sim.players[s].player.pos));
                let face = if shooter { aim } else { snipe_guard_face(at, post, aim, eye_h) };
                let e = &mut snipe.entries[k];
                e.at = at;
                e.face = face;
                e.assigned = true;
                e.placed = flat(sim.players[slot].player.pos, at) <= SNIPE_PLACED;
                r.spots.push(Spot { slot, at, face, pitch: shooter });
            }
            if !snipe.entries[k].placed {
                break;
            }
        }

        // 3. Per-member behaviour once placed at his spot
        for e in &mut snipe.entries {
            if !alive(sim, e.slot) || !e.assigned || !e.placed {
                continue;
            }
            let slot = e.slot;
            let member_idx = self.members.iter().position(|m| m.slot == slot);
            let has_target = member_idx.is_some_and(|i| self.members[i].target.is_some());
            // A shooter whose target is gained, changed or lost calls it on that tick, while his team's
            // snipers are held from firing
            if e.shooter {
                let target = member_idx.and_then(|i| self.members[i].target());
                if target != e.last_target && self.snipers_hold {
                    let coin = look_draw(self.seed, sim, slot, 0x51a9_7e90) < 0.5;
                    let then = Line::Kind(crate::voice::sniper_target_kind(target.is_some(), coin));
                    self.said.push(super::Said { line: Line::Kind(crate::voice::sniper_colour_kind(self.team.number)), speaker: slot, roll: slot as u32, then: Some(then), due: 0.0, idle: false });
                }
                e.last_target = target;
            }
            let facing_yaw = member_idx.map_or_else(|| dequantize(sim.players[slot].look.0), |i| self.members[i].gunner.facing().0);
            let eye = sim.eye(slot);
            // Scanning level, his aim is on his own eye's height, whether he stands or crouches
            let aim = if level { [aim[0], eye[1], aim[2]] } else { aim };

            if e.shooter {
                if has_target {
                    e.raised = true;
                } else if !e.done {
                    e.sees_area = snipe_sees_area(sim, sim.players[slot].player.pos, aim);
                    e.done = true;
                    e.face = aim;
                } else {
                    let zoomed = sim.magnification(slot) > 1.0;
                    if e.scan_phase < 0 {
                        e.face = aim;
                        e.raised = false;
                        if angle_between(facing_yaw, yaw_of(sub(aim, eye))).abs() < SNIPE_TURN_TOL {
                            e.scan_phase = 0;
                            let u = look_draw(self.seed, sim, slot, 0x51a9_5ca1);
                            e.scan_next = now + SNIPE_SCAN_WAIT.0 + (SNIPE_SCAN_WAIT.1 - SNIPE_SCAN_WAIT.0) * u;
                            e.face = snipe_scan_point(eye, aim, 0, zoomed);
                            e.raised = snipe_scan_raised(0, zoomed);
                        }
                    } else {
                        if now >= e.scan_next {
                            e.scan_phase = if e.scan_phase >= 9 { 0 } else { e.scan_phase + 1 };
                            let u = look_draw(self.seed, sim, slot, 0x51a9_5ca1);
                            e.scan_next = now + SNIPE_SCAN_WAIT.0 + (SNIPE_SCAN_WAIT.1 - SNIPE_SCAN_WAIT.0) * u;
                        }
                        e.face = snipe_scan_point(eye, aim, e.scan_phase, zoomed);
                        e.raised = snipe_scan_raised(e.scan_phase, zoomed);
                    }
                }
            } else if !has_target {
                let want = yaw_of(sub(e.face, eye));
                if angle_between(facing_yaw, want).abs() < SNIPE_TURN_TOL {
                    e.guard_turned = true;
                    if e.glance_at.is_none_or(|t| now >= t) {
                        let motion = snipe_guard_motion(sim.players[slot].player.crouched);
                        if let Some(i) = member_idx {
                            self.members[i].glance = Some((motion, now));
                        }
                        let u = look_draw(self.seed, sim, slot, 0x51a9_61a0);
                        e.glance_at = Some(now + SNIPE_GUARD_GLANCE.0 + (SNIPE_GUARD_GLANCE.1 - SNIPE_GUARD_GLANCE.0) * u);
                        e.glances += 1;
                    }
                }
            }
        }

        // 4. List-level done/seeing bookkeeping: done when every shooter is done; any shooter done
        // and seeing marks the whole list done
        let any_sees = snipe.entries.iter().any(|e| alive(sim, e.slot) && e.shooter && e.done && e.sees_area);
        let any_shooter = snipe.entries.iter().any(|e| alive(sim, e.slot) && e.shooter);
        let all_shooters_done = any_shooter && snipe.entries.iter().filter(|e| alive(sim, e.slot) && e.shooter).all(|e| e.done);
        snipe.area_seen = any_sees;
        snipe.done = any_sees || all_shooters_done;

        // 5. Sync moving spots' facing from entries and emit spots for this tick (leader at post
        // aims in place without entering `r.spots`; waiting members stay put until their turn)
        for s in &mut r.spots {
            if let Some(e) = snipe.entries.iter().find(|e| e.slot == s.slot) {
                s.face = e.face;
                s.pitch = e.shooter;
            }
        }
        self.spots.extend(r.spots.iter().filter(|s| alive(sim, s.slot)).copied());
        for e in &snipe.entries {
            if !alive(sim, e.slot) {
                continue;
            }
            if e.leader_at_post {
                self.spots.push(Spot { slot: e.slot, at: e.at, face: e.face, pitch: e.shooter });
            } else if !e.assigned {
                self.spots.push(Spot { slot: e.slot, at: sim.players[e.slot].player.pos, face: aim, pitch: false });
            }
        }
    }

    /// Whether `slot` currently has its Snipe scope-up flag raised
    pub(super) fn snipe_raised(&self, slot: usize) -> bool {
        self.team.cur.as_ref().and_then(|r| r.snipe.as_ref()).is_some_and(|sn| sn.entries.iter().any(|e| e.slot == slot && e.raised))
    }

    /// A member's gun and Sniper skill, as a Snipe's hand-out reads them
    fn snipe_hand(&self, sim: &Sim, slot: usize) -> SnipeHand {
        let p = &sim.players[slot];
        let loaded = |i: usize| p.arms.held.get(i).map(|h| if p.arms.current == i { p.ammo + p.reserve > 0 } else { h.ammo + h.reserve > 0 });
        let primary = match p.arms.held.first() {
            None => Some((p.ammo + p.reserve > 0, false)),
            Some(h) => Some((loaded(0).unwrap_or(false), h.weapon.hold.eq_ignore_ascii_case("sniper"))),
        };
        let skill = self.stats.iter().find(|(s, _)| *s == slot).map_or(0, |(_, st)| st.sniper.round() as i32);
        SnipeHand { slot, primary, secondary: loaded(1).unwrap_or(false), skill }
    }

    /// Put the members at the spots the step gives them, this tick
    fn keep_spots(&mut self, sim: &Sim, r: &Running) {
        self.spots.extend(r.spots.iter().filter(|s| alive(sim, s.slot)).copied());
    }

    /// Whether a room clear is under way and `slot` has not come to its sector (a member without
    /// one counts as not there): such a member does not turn to a sound
    pub(super) fn clearing_off_slot(team: &TeamState, sim: &Sim, slot: usize) -> bool {
        let Some(r) = team.cur.as_ref().and_then(|r| {
            r.entry_clear.as_deref().or_else(|| matches!(r.item.step, Step::ClearRoom { .. }).then_some(r))
        }) else { return false };
        match r.spots.iter().find(|s| s.slot == slot) {
            Some(s) => !Self::at_spots(sim, std::slice::from_ref(s)),
            None => true,
        }
    }

    /// Whether every living member with a spot stands at it
    fn at_spots(sim: &Sim, spots: &[Spot]) -> bool {
        spots.iter().filter(|s| alive(sim, s.slot)).all(|s| {
            let feet = sim.players[s.slot].player.pos;
            flat(feet, s.at) <= SPOT_ARRIVE + 8.0 && (feet[1] - s.at[1]).abs() < 150.0
        })
    }

    /// Whether a step's go code lets it go on at `now`: -1 whenever the team is not held (the hold
    /// stops the executor); 0 to 3 as `original` has it (`code_in`, early codes counted since the
    /// team set out, `set_out`), else once that code is given after `since`
    fn released(codes: &[f32; 4], code: i32, now: f32, since: f32, set_out: f32, original: bool) -> bool {
        if original {
            code_in(codes, code, now, set_out, true)
        } else {
            !(0..4).contains(&code) || codes[code as usize] >= since
        }
    }

    /// Throw a grenade into a room, as the original's GrenadeRoom does: the doorway within 350 of the point; the first member who
    /// carries the grenade throws and the one after him opens; the team stacks on both sides of the
    /// doorway, the opener and the thrower nearest it; once all are there and the go code allows,
    /// the opener opens the door; the thrower aims level at the doorway at eye height, holds the
    /// throw to nine tenths of its power and lets go; the team holds the stack until the bang.
    #[allow(clippy::too_many_arguments)]
    fn throw_room(&mut self, sim: &mut Sim, up: &[usize], codes: &[f32; 4], r: &mut Running, kind: Grenade, at: V3, code: i32) -> Flow {
        let now = sim.time;
        let label = if kind == Grenade::Flashbang { "flashbang" } else { "frag grenade" };
        let step = Step::GrenadeRoom { grenade: kind, n: code, at };
        if r.doorway.is_none() {
            let leader = sim.players[up[0]].player.pos;
            let Some((d, doors)) = doorway_near(sim, at, leader) else {
                return Flow::Done("skipped", format!("no doorway within {:.0} of the point to throw a {label} through", room::DOORWAY_NEAR));
            };
            let carriers = Need::Grenade(kind).carriers(sim, up);
            let Some(&thrower) = carriers.first() else { return Flow::Done("skipped", format!("no one carries a {label}")) };
            let ti = up.iter().position(|&s| s == thrower).unwrap_or(0);
            let oi = if ti + 1 < up.len() { ti + 1 } else { ti };
            let swing = doors.iter().any(|&i| swings_toward(sim, i, &d));
            let probe = |from: V3, dir: V3, len: f32| sim.world.body_raycast([from[0], from[1] + 60.0, from[2]], dir, len);
            let laid = room::stack_spots(&d, swing, up.len(), oi, ti, probe);
            let face = [d.centre[0], d.centre[1] + 150.0, d.centre[2]];
            r.spots = up.iter().zip(laid).filter_map(|(&slot, s)| {
                let (p, _) = s?;
                let at = spot_floor(sim, [p[0], d.centre[1], p[2]])?;
                Some(Spot { slot, at, face, pitch: false })
            }).collect();
            r.thrower = Some(thrower);
            r.opener = Some(up[oi]);
            r.doorway = Some(d);
            r.doors = doors;
            self.team.room = Some((d, r.doors.clone()));
            r.stage = Stage::Stack;
            r.began = now;
            let named: Vec<&str> = r.doors.iter().map(|&i| sim.doors[i].name.as_str()).collect();
            let swings = if swing { ", the door swings out" } else { "" };
            self.say(sim, "info", &step, format!("stack at the doorway {named:?} ({:.0} wide{swings}): thrower slot {thrower}, opener slot {}, {} of {} at spots", d.width, up[oi], r.spots.len(), up.len()));
            // Those with no spot stay where they are
            self.hold_here(sim, up, Some(face));
        }
        let Some(d) = r.doorway else { return Flow::Running };
        let (Some(thrower), Some(opener)) = (r.thrower, r.opener) else { return Flow::Done("skipped", "no thrower".to_string()) };
        if !alive(sim, thrower) {
            return Flow::Done("skipped", "the thrower is down".to_string());
        }
        let opener = if alive(sim, opener) { opener } else { thrower };
        match r.stage {
            Stage::Stack => {
                self.keep_spots(sim, r);
                let there = Self::at_spots(sim, &r.spots);
                if there || now - r.began > STACK_LIMIT {
                    if !there && r.arrived.is_none() {
                        self.say(sim, "info", &step, format!("not every member came to its spot in {STACK_LIMIT:.0} s"));
                    }
                    let since = *r.arrived.get_or_insert(now);
                    if Self::released(codes, code, now, since, self.team.set_out.unwrap_or(since), sim.plan_execution) {
                        r.stage = Stage::Open;
                        r.until = now + OPEN_LIMIT;
                        r.pressed_at = f32::NEG_INFINITY;
                    }
                }
                Flow::Running
            }
            Stage::Open | Stage::Opening => {
                // An elite team may open the door its own way (and the original's opener waits): a
                // crack, and the throw through the gap
                if self.ai == RainbowAi::Elite {
                    match super::elite::entry(self, sim, &d, &r.doors, opener, thrower, kind) {
                        super::elite::DoorWay::Original => {}
                        super::elite::DoorWay::Wait => {
                            // Every wait has an end: a door the team cannot get open for the
                            // throw gives the step up, said so, rather than hold it for ever
                            if now > r.until + ELITE_OPEN_EXTRA {
                                return Flow::Done("skipped", format!("the door was not opened for the {label} in {:.0} s", OPEN_LIMIT + ELITE_OPEN_EXTRA));
                            }
                            self.keep_spots(sim, r);
                            return Flow::Running;
                        }
                        super::elite::DoorWay::Ready(aim) => {
                            r.stage = Stage::Equip;
                            r.until = now + EQUIP_LIMIT;
                            r.pressed_at = f32::NEG_INFINITY;
                            if let Some(at) = aim {
                                r.aim = Some(Aim { yaw: yaw_of(sub(at, sim.eye(thrower))), pitch: 0.0, at });
                            }
                            self.keep_spots(sim, r);
                            return Flow::Running;
                        }
                        super::elite::DoorWay::Skip(why) => return Flow::Done("skipped", why.to_string()),
                    }
                }
                let open = r.doors.iter().all(|&i| sim.door_states[i].open >= 0.9);
                let moving = r.doors.iter().any(|&i| sim.door_states[i].opening);
                if r.doors.is_empty() || open || (moving && now > r.until + OPEN_LIMIT) {
                    r.stage = Stage::Equip;
                    r.until = now + EQUIP_LIMIT;
                    r.pressed_at = f32::NEG_INFINITY;
                    self.keep_spots(sim, r);
                    return Flow::Running;
                }
                if moving {
                    if r.stage == Stage::Open {
                        r.stage = Stage::Opening;
                        let name = r.doors.iter().map(|&i| sim.doors[i].name.clone()).collect::<Vec<_>>().join(", ");
                        self.say(sim, "info", &step, format!("door {name} opened by slot {opener} for the {label}"));
                    }
                    // One leaf opened: a pair goes with it
                    for &i in &r.doors {
                        if !(sim.auto_doors && sim.doors[i].auto) {
                            sim.door_states[i].head(true);
                        }
                    }
                    self.keep_spots(sim, r);
                    return Flow::Running;
                }
                if now > r.until {
                    for &i in &r.doors {
                        if !(sim.auto_doors && sim.doors[i].auto) {
                            sim.door_states[i].head(true);
                        }
                    }
                    self.say(sim, "info", &step, format!("door opened for the opener, slot {opener}: it did not open it in {OPEN_LIMIT:.0} s"));
                    r.stage = Stage::Opening;
                    self.keep_spots(sim, r);
                    return Flow::Running;
                }
                // The opener faces the door from its spot and presses use; out of reach of it, it
                // goes to the door's middle on the team's side first
                let door = r.doors[0];
                let c = sim.doors[door].center(0.0);
                let eye = sim.eye(opener);
                let reach = dist3(eye, c) <= 200.0;
                let mut spots = r.spots.clone();
                if !reach {
                    let use_at = spot_floor(sim, [c[0] + d.normal[0] * 70.0, d.centre[1], c[2] + d.normal[2] * 70.0]).unwrap_or([c[0], d.centre[1], c[2]]);
                    match spots.iter_mut().find(|s| s.slot == opener) {
                        Some(s) => s.at = use_at,
                        None => spots.push(Spot { slot: opener, at: use_at, face: c, pitch: false }),
                    }
                }
                self.spots.extend(spots.iter().filter(|s| alive(sim, s.slot)).copied());
                let standing = spots.iter().find(|s| s.slot == opener).is_none_or(|s| flat(sim.players[opener].player.pos, s.at) <= SPOT_ARRIVE + 8.0);
                if reach && standing {
                    let to = sub(c, eye);
                    let mut script = Script { slot: opener, yaw: yaw_of(to), pitch: crate::net::bot::pitch_of(to), grenade: false, fire: false, gun: false, use_key: false };
                    if now - r.pressed_at >= 0.5 {
                        script.use_key = true;
                        r.pressed_at = now;
                    }
                    self.scripts.push(script);
                }
                Flow::Running
            }
            Stage::Equip | Stage::Charge | Stage::Swing | Stage::Stow => {
                self.keep_spots(sim, r);
                // It lets go from its eye, where its aim at the doorway starts
                sim.players[thrower].throw_from_eye = true;
                let p = &sim.players[thrower];
                // Off its spot, it goes back to it first
                let home = r.spots.iter().find(|s| s.slot == thrower).map(|s| s.at);
                if r.stage == Stage::Equip && home.is_some_and(|h| flat(p.player.pos, h) > room::BACK_TO_SPOT) {
                    r.until = r.until.max(now + 1.0);
                    return Flow::Running;
                }
                let aim = match r.aim {
                    Some(a) => a,
                    None => {
                        let eye = sim.eye(thrower);
                        let to = room::aim_point(&d, eye, |a, b| grenade_clear(sim, a, b)).unwrap_or([d.centre[0], eye[1], d.centre[2]]);
                        let a = Aim { yaw: yaw_of(sub(to, eye)), pitch: 0.0, at: to };
                        r.aim = Some(a);
                        a
                    }
                };
                let mut script = Script { slot: thrower, yaw: aim.yaw, pitch: aim.pitch, grenade: false, fire: false, gun: false, use_key: false };
                match r.stage {
                    Stage::Equip => {
                        if p.equipped_grenade && holding_kind(p, kind) && p.throw.is_none() {
                            // A frag is called off when a teammate is near where it would land
                            if kind == Grenade::FragGrenade {
                                let eye = sim.eye(thrower);
                                let cast = |from: V3, dir: V3, len: f32| sim.world.raycast_hit(from, dir, len).map(|h| (h.dist, h.normal));
                                let landing = room::frag_landing(eye, aim.at, cast);
                                let mates: Vec<(usize, V3)> = (0..sim.players.len()).filter(|&i| i != thrower && sim.players[i].active && alive(sim, i)).map(|i| (i, sim.eye(i))).collect();
                                let eyes: Vec<V3> = mates.iter().map(|m| m.1).collect();
                                if room::frag_unsafe(landing, &eyes, |a, b| grenade_clear(sim, a, b)) {
                                    self.scripts.push(Script { gun: true, ..script });
                                    let (near, off) = mates.iter().map(|&(i, e)| (i, dist3(e, landing))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((thrower, 0.0));
                                    let at = landing.map(|v| v.round());
                                    return Flow::Done("skipped", format!("the frag was called off: slot {near} is {off:.0} from where it would land, {at:?}"));
                                }
                            }
                            r.stage = Stage::Charge;
                            r.charge_began = now;
                            script.fire = true;
                        } else if now > r.until {
                            return Flow::Done("skipped", format!("could not take out a {label}"));
                        } else if now - r.pressed_at >= 0.3 && p.throw.is_none() && p.reload_until.is_none() {
                            script.grenade = true;
                            r.pressed_at = now;
                        }
                    }
                    Stage::Charge => {
                        // Held to nine tenths of the power: the original lets go at a power of 0.9
                        script.fire = true;
                        let held = p.charge_from.map_or(0.0, |from| now - from);
                        if held >= (room::THROW_POWER + 0.02) * grenade::CHARGE_SECONDS {
                            r.stage = Stage::Swing;
                            r.until = now + SWING_LIMIT;
                            script.fire = false;
                        } else if now - r.charge_began > EQUIP_LIMIT {
                            return Flow::Done("skipped", format!("the {label} was not wound up"));
                        }
                    }
                    Stage::Swing => {
                        r.swung |= p.throw.is_some();
                        if r.swung && p.throw.is_none() {
                            r.stage = Stage::Stow;
                            r.pressed_at = f32::NEG_INFINITY;
                        } else if now > r.until {
                            return Flow::Done("skipped", format!("the {label} was not thrown"));
                        }
                    }
                    _ => {
                        if !p.equipped_grenade {
                            r.stage = Stage::After;
                            r.until = r.released.unwrap_or(now) + if kind == Grenade::Flashbang { room::AFTER_FLASH } else { room::AFTER_FRAG };
                        } else if now - r.pressed_at >= 0.3 && p.throw.is_none() {
                            script.gun = true;
                            r.pressed_at = now;
                        }
                    }
                }
                if r.released.is_none() && p.throw.is_some_and(|t| t.thrown) {
                    r.released = Some(now);
                    let power = p.throw.map_or(0.0, |t| t.charge);
                    let eye = sim.eye(thrower);
                    self.say(sim, "info", &step, format!("slot {thrower} threw a {label} at {:.0}% power, level at the doorway: from {:.0} along it and {:.0} out, at {:.0} along it", power * 100.0, d.across(eye), -d.depth(eye), d.across(aim.at)));
                }
                self.scripts.push(script);
                Flow::Running
            }
            Stage::After | Stage::Post => {
                self.keep_spots(sim, r);
                // The original drops the step 2 s after a flashbang (a second before its 3 s fuse is
                // out) and 4 s after a frag; ours holds the stack until the grenade has gone off too
                let live = sim.thrown.iter().any(|t| t.owner == thrower);
                let since = r.released.unwrap_or(r.began);
                if (now >= r.until && !live) || now > since + BANG_LIMIT {
                    Flow::Done("done", format!("a {label} went in"))
                } else {
                    Flow::Running
                }
            }
            _ => Flow::Done("skipped", "lost its place".to_string()),
        }
    }

    /// Breach a door, as the original's BreachDoor does: the doorway within 350 of the point and its
    /// door (none: go to the point); the first member who carries a breaching charge puts it on the
    /// door from beside its handle, goes 200 back from it along the doorway's normal, and once the go
    /// code allows sets it off; the others stay where they are. With no charge on the team, its
    /// ShotgunBreach: a member shoots the lock open (see `shoot_lock`); with no one to shoot, the
    /// door is opened as a door is.
    #[allow(clippy::too_many_arguments)]
    fn breach(&mut self, sim: &mut Sim, up: &[usize], codes: &[f32; 4], r: &mut Running, at: V3, code: i32) -> Flow {
        let now = sim.time;
        let step = Step::BreachDoor { at, n: code };
        if !r.door_looked {
            r.door_looked = true;
            let leader = sim.players[up[0]].player.pos;
            match doorway_near(sim, at, leader) {
                Some((d, doors)) if !doors.is_empty() => {
                    r.doorway = Some(d);
                    r.doors = doors;
                    self.team.room = Some((d, r.doors.clone()));
                    // A search that is breaching a locked door with hostages possible behind it leaves its charges
                    let shotgun_only = self.team.search.as_ref().is_some_and(|s| s.shotgun_only);
                    r.thrower = up.iter().copied().find(|&s| !shotgun_only && charges(sim, s) > 0);
                    if r.thrower.is_none() {
                        r.opener = lock_shooter(sim, up);
                        r.plain = r.opener.is_none();
                        r.stage = Stage::Go;
                        r.began = now;
                        let how = match r.opener {
                            Some(s) => format!("no breaching charge on the team: slot {s} shoots the lock"),
                            None => "no breaching charge and no shotgun on the team: the door is opened".to_string(),
                        };
                        self.say(sim, "info", &step, how);
                    }
                }
                _ => {
                    // No doorway: the original goes to the point
                    let Some(goal) = floor_of(sim, at) else { return Flow::Done("skipped", "no doorway near the point and no floor at it".to_string()) };
                    r.goal = Some(goal);
                    r.plain = true;
                    r.stage = Stage::Post;
                }
            }
        }
        if r.plain {
            if r.stage == Stage::Post {
                let goal = r.goal.unwrap_or(at);
                return match self.go_to(sim, up, r, goal, LEG_ARRIVE) {
                    Leg::Moving => Flow::Running,
                    Leg::Arrived => Flow::Done("done", "no doorway near the point: went to it".to_string()),
                    Leg::Failed => Flow::Done("skipped", "no doorway near the point, and no way to it".to_string()),
                };
            }
            return self.open_door(sim, up, r, DoorWork::Breach(at));
        }
        if let (None, Some(shooter), Some(d)) = (r.thrower, r.opener, r.doorway) {
            return self.shoot_lock(sim, r, d, shooter);
        }
        let (Some(d), Some(carrier)) = (r.doorway, r.thrower) else { return Flow::Done("skipped", "no doorway".to_string()) };
        if !alive(sim, carrier) {
            return Flow::Done("skipped", "the carrier of the charge is down".to_string());
        }
        let door = r.doors[0];
        let c = sim.doors[door].center(0.0);
        match r.stage {
            Stage::Go => {
                // The leader goes to the point first: before the door on the team's side
                let goal = *r.goal.get_or_insert_with(|| {
                    let p = [c[0] + d.normal[0] * 90.0, d.centre[1], c[2] + d.normal[2] * 90.0];
                    spot_floor(sim, p).unwrap_or(p)
                });
                let leader = sim.players[up[0]].player.pos;
                match self.go_to(sim, up, r, goal, LEG_ARRIVE) {
                    Leg::Moving => {}
                    Leg::Failed if flat(leader, c) > 700.0 => return Flow::Done("skipped", "no way to the door".to_string()),
                    Leg::Arrived | Leg::Failed => {
                        self.hold_here(sim, up, Some(c));
                        r.stage = Stage::Place;
                        r.began = now;
                    }
                }
                Flow::Running
            }
            Stage::Place => {
                // Beside the handle: before the leaf's middle on the team's side, within 65 of it
                let use_at = spot_floor(sim, [c[0] + d.normal[0] * 45.0, d.centre[1], c[2] + d.normal[2] * 45.0]).unwrap_or([c[0], d.centre[1], c[2]]);
                self.spots.push(Spot { slot: carrier, at: use_at, face: c, pitch: false });
                let placed = sim.gadgets.placed.iter().any(|p| p.by == carrier && p.door.is_some_and(|i| r.doors.contains(&i)));
                if placed {
                    let feet = sim.players[carrier].player.pos;
                    let back = [feet[0] + d.normal[0] * room::CHARGE_BACK, feet[1], feet[2] + d.normal[2] * room::CHARGE_BACK];
                    r.goal = Some(spot_floor(sim, back).unwrap_or(back));
                    r.stage = Stage::Back;
                    r.began = now;
                    self.say(sim, "info", &step, format!("slot {carrier} set the charge on door {}", sim.doors[door].name));
                    return Flow::Running;
                }
                if now - r.began > PLACE_LIMIT {
                    sim.put_away_gadget(carrier);
                    return Flow::Done("skipped", format!("slot {carrier} could not put the charge on door {}", sim.doors[door].name));
                }
                let feet = sim.players[carrier].player.pos;
                if flat(feet, c) <= room::CHARGE_REACH + 25.0 {
                    let kind = crate::equipment::ItemKind::Charge(crate::equipment::ChargeKind::Breaching);
                    if sim.gadgets.loadout_of(carrier).and_then(|l| l.kind()) != Some(kind) {
                        sim.gadgets.loadout(carrier).select_kind(kind);
                    }
                    let to = sub(c, sim.eye(carrier));
                    self.scripts.push(Script { slot: carrier, yaw: yaw_of(to), pitch: crate::net::bot::pitch_of(to), grenade: false, fire: false, gun: false, use_key: false });
                    sim.gadget_tick(carrier, true, TICK, &mut self.pending);
                }
                Flow::Running
            }
            Stage::Back | Stage::Detonate => {
                let back = r.goal.unwrap_or(sim.players[carrier].player.pos);
                self.spots.push(Spot { slot: carrier, at: back, face: c, pitch: false });
                if r.stage == Stage::Back {
                    if flat(sim.players[carrier].player.pos, back) <= SPOT_ARRIVE + 8.0 || now - r.began > BACK_LIMIT {
                        r.stage = Stage::Detonate;
                        r.arrived = Some(now);
                    }
                    return Flow::Running;
                }
                if !Self::released(codes, code, now, r.arrived.unwrap_or(now), self.team.set_out.unwrap_or(now), sim.plan_execution) {
                    return Flow::Running;
                }
                let off = flat(sim.players[carrier].player.pos, c);
                let set_off = sim.detonate(carrier, &mut self.pending);
                sim.put_away_gadget(carrier);
                r.stage = Stage::After;
                r.until = now + DOOR_OPENS;
                self.say(sim, "info", &step, format!("slot {carrier} set off {set_off} charge(s) from {off:.0} off the door"));
                Flow::Running
            }
            _ => {
                if now >= r.until { Flow::Done("done", format!("door {} breached", sim.doors[door].name)) } else { Flow::Running }
            }
        }
    }

    /// The original's ShotgunBreach: the shooter goes to
    /// within 65 of the door, takes out its primary gun, faces the door's latch and fires, unless a
    /// teammate is in the line (then it waits, and every 4.4 s signals); the step ends when the
    /// door is open. The shotgun fires every other tick (its pump). The door gives as the game's
    /// shotgun rule says: a round on the latch breaches it (`Sim::breach_door`).
    fn shoot_lock(&mut self, sim: &mut Sim, r: &mut Running, d: Doorway, shooter: usize) -> Flow {
        let now = sim.time;
        let step = r.item.step.clone();
        let door = r.doors[0];
        let c = sim.doors[door].center(0.0);
        if r.doors.iter().any(|&i| sim.door_states[i].opening) {
            let name = sim.doors[door].name.clone();
            self.say(sim, "info", &step, format!("slot {shooter} shot the lock of door {name} open"));
            return Flow::Done("done", format!("door {name} shot open"));
        }
        if !alive(sim, shooter) {
            return Flow::Done("skipped", "the one who was to shoot the lock is down".to_string());
        }
        if now - r.began > SHOOT_LIMIT {
            return Flow::Done("skipped", format!("slot {shooter} did not shoot the lock open in {SHOOT_LIMIT:.0} s"));
        }
        // Where the latch is, else the leaf's middle
        let latch = sim.knobs.get(door).copied().flatten().map_or(c, |(lo, hi)| sim.doors[door].place(std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5), 0.0));
        let stand = spot_floor(sim, [latch[0] + d.normal[0] * room::SHOOT_STAND, d.centre[1], latch[2] + d.normal[2] * room::SHOOT_STAND]).unwrap_or([c[0], d.centre[1], c[2]]);
        self.spots.push(Spot { slot: shooter, at: stand, face: latch, pitch: false });
        let feet = sim.players[shooter].player.pos;
        if flat(feet, latch) > room::SHOOT_REACH + 25.0 {
            return Flow::Running;
        }
        // The primary gun in the hand
        if sim.players[shooter].arms.current != 0 && sim.players[shooter].arms.held.len() > 1 {
            sim.players[shooter].switch_gun(now, sim.gun_handling);
        }
        let eye = sim.eye(shooter);
        let to = sub(latch, eye);
        let mut script = Script { slot: shooter, yaw: yaw_of(to), pitch: crate::net::bot::pitch_of(to), grenade: false, fire: false, gun: false, use_key: false };
        if super::friend_blocking(sim, shooter, eye, latch).is_some() {
            if now - r.pressed_at >= room::SHOOT_SIGNAL {
                r.pressed_at = now;
                self.say(sim, "info", &step, format!("slot {shooter} waits: a teammate is in the line of fire"));
            }
        } else {
            script.fire = (now / TICK).round() as u64 % 2 == 0;
        }
        self.scripts.push(script);
        Flow::Running
    }

    /// Clear a room, as the original's ClearRoom does: up to five sectors
    /// round the room's point (ahead, left, right and the two diagonals, 180 from it, 70 for a team
    /// of one), handed out in file order, each to the next member whose way to it is clear; one
    /// left with none follows the one ahead. It ends 3.5 s after it began once all are at theirs.
    fn clear_room(&mut self, sim: &mut Sim, up: &[usize], r: &mut Running, at: V3) -> Flow {
        let now = sim.time;
        if r.spots.is_empty() && r.stage == Stage::Go {
            let Some(centre) = floor_of(sim, at) else { return Flow::Done("skipped", "no floor at the room's point".to_string()) };
            let from = sim.players[up[0]].player.pos;
            let ahead = r.clear_entry.map_or_else(|| sub(centre, from), |(_, ahead)| ahead);
            let sectors = room::clear_sectors(centre, ahead, up.len() == 1);
            let raised = [centre[0], centre[1] + 60.0, centre[2]];
            let mut free: Vec<V3> = sectors.into_iter().filter_map(|s| {
                let spot = spot_floor(sim, [s[0], centre[1], s[2]])?;
                let to = sub([spot[0], raised[1], spot[2]], raised);
                let l = length(to);
                let clear = match r.clear_entry {
                    Some((room, _)) => clear_room_at(sim, spot) == Some(room)
                        && sim.world.clear_body_sweep(centre, spot, sim.world.params().radius * CLEAR_SWEEP_SCALE),
                    None => l < 1.0 || sim.world.body_raycast(raised, to.map(|v| v / l), l).is_none(),
                };
                clear.then_some(spot)
            }).collect();
            free.reverse();
            r.spots = up.iter().map_while(|&slot| {
                let at = free.pop()?;
                Some(Spot { slot, at, face: [2.0 * at[0] - centre[0], at[1] + 150.0, 2.0 * at[2] - centre[2]], pitch: false })
            }).collect();
            if r.spots.is_empty() {
                // No sector is free: the leader goes to the point and the rest follow
                r.spots.push(Spot { slot: up[0], at: centre, face: [centre[0] + ahead[0], centre[1] + 150.0, centre[2] + ahead[2]], pitch: false });
            }
            r.stage = Stage::Post;
            r.began = now;
            self.say(sim, "info", &Step::ClearRoom { at }, format!("{} of {} to sectors of the room", r.spots.len(), up.len()));
        }
        // A member with no way to his sector (it lies behind a door the search leaves shut, or the
        // grid has no way there) is let off it, as one left with none: he follows the one ahead
        // rather than hold the room's clear up while he stands where he cannot go on
        let blocked: Vec<usize> = self.members.iter().filter(|m| m.blocked_since.is_some_and(|since| now - since >= CLEAR_BLOCKED)).map(|m| m.slot).collect();
        r.spots.retain(|s| !blocked.contains(&s.slot));
        if r.clear_entry.is_some() {
            self.hold_here(sim, up, None);
        }
        self.keep_spots(sim, r);
        let there = Self::at_spots(sim, &r.spots);
        let held = now - r.began;
        if let Some((room, _)) = r.clear_entry {
            let all_said = r.spots.iter().all(|s| !alive(sim, s.slot) || r.clear_said.contains(&s.slot));
            if (there && held >= room::CLEAR_SECONDS && all_said) || held > CLEAR_LIMIT {
                sim.cleared_rooms.insert(room);
                return Flow::Done("done", if there && all_said { "the room is cleared".to_string() } else { format!("not all came to their sectors in {CLEAR_LIMIT:.0} s") });
            }
            return Flow::Running;
        }
        if (there && held >= room::CLEAR_SECONDS) || held > CLEAR_LIMIT {
            Flow::Done("done", if there { "the room is cleared".to_string() } else { format!("not all came to their sectors in {CLEAR_LIMIT:.0} s") })
        } else {
            Flow::Running
        }
    }

    pub(super) fn room_clear_calls(&mut self, sim: &mut Sim, ai_led: bool) {
        // The rooms an elite entry's clear wait finished are cleared
        for room in std::mem::take(&mut self.team.pending_cleared) {
            sim.cleared_rooms.insert(room);
        }
        if !ai_led {
            self.team.room_calls.clear();
            return;
        }
        if self.team.search.is_some() {
            return;
        }
        let elite = self.ai != RainbowAi::Original;
        let Some(r) = self.team.cur.as_mut() else { return };
        let r = match r {
            Running { entry_clear: Some(clear), .. } => clear.as_mut(),
            r => r,
        };
        let Step::ClearRoom { at } = r.item.step else { return };
        // An elite team's own after-entry call and this step share one record of reported rooms:
        // a room already called is not called again, and one this step calls is not called after
        let room = r.clear_entry.map(|(room, _)| room).or_else(|| clear_room_at(sim, at));
        let reported = elite && room.is_some_and(|room| self.team.elite_reported_rooms.contains(&room));
        if reported && r.clear_said.is_empty() && !r.spots.is_empty() {
            r.clear_said.extend(r.spots.iter().map(|s| s.slot));
            return;
        }
        if r.clear_entry.is_some_and(|(room, _)| sim.cleared_rooms.contains(&room)) {
            for spot in &r.spots {
                if !r.clear_said.contains(&spot.slot) {
                    r.clear_said.push(spot.slot);
                }
            }
            return;
        }
        for s in &r.spots {
            if !alive(sim, s.slot) || r.clear_said.contains(&s.slot)
                || !Self::at_spots(sim, std::slice::from_ref(s)) || sees_clear_threat(&self.members, sim, s.slot)
            {
                continue;
            }
            if self.members.len() < CLEAR_LOOK_TEAM_SIZE {
                let p = &mut sim.players[s.slot];
                if p.hit.is_some() || p.gun_trigger || p.reloading(sim.time).is_some() {
                    continue;
                }
                p.room_look = Some((crate::sim::characters::CLEAR_LOOK_MOTIONS[usize::from(p.player.crouched)], sim.time));
            }
            r.clear_said.push(s.slot);
            self.team.room_calls.push_back(room_clear_line(s.slot));
            if let Some(room) = room.filter(|_| elite) {
                self.team.elite_reported_rooms.insert(room);
                self.team.elite_called.insert((room, s.slot));
            }
        }
    }

    /// An elite team in `room` after its entry: each of `slots` who is up, has not called this room
    /// yet and sees no threat (by his own elite sight) makes his clear call now. Whether the team may
    /// go on: every one up has called (or `held`, the time since they came to their points, is past
    /// the classic limit). Then the room is cleared (`room_clear_calls` tells the sim). Each man's
    /// calls are kept apart from the room's completion: a call made before is not made again, and
    /// a man who has not called is waited for, whoever called the rest.
    pub(in crate::sim::squad) fn elite_clear_calls(&mut self, sim: &Sim, room: u32, slots: &[usize], said: &mut Vec<usize>, held: f32) -> bool {
        let up: Vec<usize> = slots.iter().copied().filter(|&slot| alive(sim, slot)).collect();
        for &slot in &up {
            if self.team.elite_called.contains(&(room, slot)) {
                if !said.contains(&slot) {
                    said.push(slot);
                }
                continue;
            }
            let sees = self.members.iter().find(|m| m.slot == slot).is_some_and(|m| !m.seen.is_empty());
            if !said.contains(&slot) && !sees {
                said.push(slot);
                self.team.elite_called.insert((room, slot));
                self.team.room_calls.push_back(room_clear_line(slot));
                self.team.elite_reported_rooms.insert(room);
            }
        }
        let done = up.iter().all(|slot| said.contains(slot)) || held > CLEAR_LIMIT;
        if done {
            self.team.elite_reported_rooms.insert(room);
            if !self.team.pending_cleared.contains(&room) {
                self.team.pending_cleared.push(room);
            }
        }
        done
    }

    pub(in crate::sim::squad) fn elite_room_clear(&mut self, sim: &Sim, room: u32, slots: impl IntoIterator<Item = usize>) {
        if !self.team.elite_reported_rooms.insert(room) {
            return;
        }
        let calls: Vec<usize> = slots.into_iter().filter(|&slot| alive(sim, slot) && !sees_clear_threat(&self.members, sim, slot)).collect();
        for slot in calls {
            self.team.elite_called.insert((room, slot));
            self.team.room_calls.push_back(room_clear_line(slot));
        }
    }

    /// AI ManipulateObject on a mission objective object: walk to it (rerouting after 10 s if not
    /// arrived), when within 200 vertical and 125 3D of eye face it and hold use until done,
    /// speaking start and completion lines
    fn work_object(&mut self, sim: &mut Sim, up: &[usize], r: &mut Running, oi: usize) -> Flow {
        let now = sim.time;
        let Some(o) = sim.gadgets.objects.get(oi) else {
            return Flow::Done("skipped", "mission object missing".to_string());
        };
        let (name, action, pos, active, done) = (o.name.clone(), o.action.clone(), o.pos, o.active, o.done);
        let worker = up[0];
        if done {
            if r.stage == Stage::After {
                if let Some(kind) = crate::voice::mission_action_kind(&action, true) {
                    let roll = now.to_bits() ^ worker as u32;
                    self.said.push(super::Said { line: crate::voice::Line::Kind(kind), speaker: worker, roll, then: None, due: 0.0, idle: false });
                }
            }
            return Flow::Done("done", format!("object {name}"));
        }
        if !active {
            return Flow::Done("skipped", format!("object {name} is not active"));
        }
        let eye = sim.eye(worker);
        let in_reach = (eye[1] - pos[1]).abs() < OBJECT_AI_Y && dist3(eye, pos) < crate::sim::gadgets::OBJECT_USE_REACH;
        if in_reach {
            if r.stage != Stage::After {
                r.stage = Stage::After;
                if let Some(kind) = crate::voice::mission_action_kind(&action, false) {
                    let roll = now.to_bits() ^ worker as u32;
                    self.said.push(super::Said { line: crate::voice::Line::Kind(kind), speaker: worker, roll, then: None, due: 0.0, idle: false });
                }
            }
            self.hold_here(sim, up, Some(pos));
            let to = sub(pos, eye);
            let use_key = sim.players[worker].use_holding || !sim.players[worker].was_use;
            self.scripts.push(Script { slot: worker, yaw: yaw_of(to), pitch: crate::net::bot::pitch_of(to), grenade: false, fire: false, gun: false, use_key });
            return Flow::Running;
        }
        if now - r.began >= OBJECT_AI_REROUTE {
            r.began = now;
            if let Some(m) = self.members.iter_mut().find(|m| m.slot == worker) {
                if let Some(n) = m.nav.as_mut() {
                    n.interrupt();
                }
            }
        }
        let goal = r.goal.unwrap_or_else(|| floor_of(sim, pos).unwrap_or(pos));
        r.goal = Some(goal);
        let _ = self.go_to(sim, up, r, goal, SNIPE_PLACED);
        Flow::Running
    }

    /// Breach a door, or work a named object that is one: go to it, open it, and wait for it to
    /// swing. The breaching charge is not modelled: the door is simply opened.
    fn open_door(&mut self, sim: &mut Sim, up: &[usize], r: &mut Running, work: DoorWork) -> Flow {
        let now = sim.time;
        let leader = sim.players[up[0]].player.pos;
        if r.door.is_none() && r.stage == Stage::Go {
            // A search's entry names the door it is at by its index, whatever its name is (or shares)
            let entering = self.team.search.as_ref().and_then(|s| s.entry.as_ref()).map(|e| e.door).filter(|_| matches!(work, DoorWork::Named(_)));
            let found = match &work {
                _ if entering.is_some() => entering,
                DoorWork::Breach(at) => {
                    let mut best: Option<(usize, f32)> = None;
                    for (i, d) in sim.doors.iter().enumerate() {
                        let c = d.center(0.0);
                        let dist = flat(c, *at);
                        if dist <= DOOR_NEAR && (c[1] - at[1]).abs() < 400.0 && best.is_none_or(|(_, b)| dist < b) {
                            best = Some((i, dist));
                        }
                    }
                    best.map(|(i, _)| i)
                }
                DoorWork::Named(name) => {
                    let name = name.to_ascii_lowercase();
                    sim.doors.iter().position(|d| d.name.to_ascii_lowercase().contains(&name))
                }
            };
            let Some(door) = found else {
                return Flow::Done("skipped", match &work {
                    DoorWork::Breach(_) => "no door near the point".to_string(),
                    DoorWork::Named(n) => format!("no object named {n} in the level"),
                });
            };
            r.door = Some(door);
            let stand = door_stack_point(sim, self.nav.as_deref(), door, leader);
            r.goal = Some(stand.unwrap_or(leader));
            // The player's open-and-clear order: the team stacks at the doorway first, as a room step's does
            if self.team.stack_first.take() == Some(door) {
                if let Some((d, doors)) = doorway_near(sim, sim.doors[door].center(0.0), leader) {
                    let ti = 0;
                    let oi = if up.len() > 1 { 1 } else { 0 };
                    let swing = doors.iter().any(|&i| swings_toward(sim, i, &d));
                    let probe = |from: V3, dir: V3, len: f32| sim.world.body_raycast([from[0], from[1] + 60.0, from[2]], dir, len);
                    let laid = room::stack_spots(&d, swing, up.len(), oi, ti, probe);
                    let face = [d.centre[0], d.centre[1] + 150.0, d.centre[2]];
                    r.spots = up.iter().zip(laid).filter_map(|(&slot, s)| {
                        let (p, _) = s?;
                        let at = spot_floor(sim, [p[0], d.centre[1], p[2]])?;
                        Some(Spot { slot, at, face, pitch: false })
                    }).collect();
                    r.doorway = Some(d);
                    r.doors = doors;
                    if r.spots.is_empty() {
                        // No spot could be laid: the leader goes to the door and opens it there
                        self.say(sim, "info", &r.item.step.clone(), format!("no stack spot at the doorway of door {}: the leader goes to the door", sim.doors[door].name));
                    } else {
                        r.stage = Stage::Stack;
                        r.began = now;
                        self.say(sim, "info", &r.item.step.clone(), format!("stack at the doorway of door {} before opening it: {} of {} at spots", sim.doors[door].name, r.spots.len(), up.len()));
                        self.hold_here(sim, up, Some(face));
                    }
                }
            }
        }
        let Some(door) = r.door else { return Flow::Running };
        match r.stage {
            Stage::Stack => {
                self.keep_spots(sim, r);
                match stack_next(!r.spots.is_empty(), Self::at_spots(sim, &r.spots), now - r.began) {
                    StackNext::Wait => {}
                    StackNext::Open => {
                        let doors = if r.doors.is_empty() { vec![door] } else { r.doors.clone() };
                        if sim.locked_doors && doors.iter().any(|&i| sim.gadgets.locked.contains(&i)) {
                            r.stage = Stage::Go;
                        } else {
                            for i in doors {
                                if !(sim.locked_doors && sim.gadgets.jammed.contains(&i)) && !(sim.auto_doors && sim.doors[i].auto) {
                                    sim.door_states[i].head(true);
                                }
                            }
                            r.stage = Stage::After;
                            r.until = now + DOOR_OPENS;
                            self.say(sim, "info", &r.item.step.clone(), format!("door {} opened from the stack", sim.doors[door].name));
                        }
                    }
                    StackNext::Walk => {
                        // The door is opened by someone at it, never from afar
                        r.stage = Stage::Go;
                        self.say(sim, "info", &r.item.step.clone(), format!("not every member came to its spot in {STACK_LIMIT:.0} s: the leader goes to door {}", sim.doors[door].name));
                    }
                }
                Flow::Running
            }
            Stage::Go => {
                let goal = r.goal.unwrap_or(leader);
                let c = sim.doors[door].center(0.0);
                let close = flat(leader, c) <= DOOR_STAND;
                let leg = if close { Leg::Arrived } else { self.go_to(sim, up, r, goal, LEG_ARRIVE) };
                match leg {
                    Leg::Moving => {}
                    Leg::Failed if flat(leader, c) > 700.0 => return Flow::Done("skipped", "no way to the door".to_string()),
                    Leg::Arrived | Leg::Failed => {
                        self.hold_here(sim, up, Some(c));
                        if sim.locked_doors && sim.gadgets.locked.contains(&door) && !sim.gadgets.blown.contains(&door) {
                            let opener = up[0];
                            let eye = sim.eye(opener);
                            let to = sub(c, eye);
                            let use_key = sim.players[opener].use_holding || !sim.players[opener].was_use;
                            self.scripts.push(Script { slot: opener, yaw: yaw_of(to), pitch: crate::net::bot::pitch_of(to), grenade: false, fire: false, gun: false, use_key });
                        } else {
                            let state = &mut sim.door_states[door];
                            let jammed = sim.locked_doors && sim.gadgets.jammed.contains(&door);
                            let auto_door = sim.auto_doors && sim.doors[door].auto;
                            let note = if jammed { "jammed" } else if auto_door { "automatic" } else if state.opening || state.open > 0.0 { "already open" } else { "opened" };
                            if !jammed && !auto_door {
                                state.head(true);
                            }
                            r.stage = Stage::After;
                            r.until = now + DOOR_OPENS;
                            self.say(sim, "info", &r.item.step.clone(), format!("door {} {note}", sim.doors[door].name));
                        }
                    }
                }
                Flow::Running
            }
            _ => {
                self.keep_spots(sim, r);
                self.hold_here(sim, up, Some(sim.doors[door].center(0.0)));
                if now >= r.until { Flow::Done("done", format!("door {}", sim.doors[door].name)) } else { Flow::Running }
            }
        }
    }

    // ---- a search's door entries

    /// What the members of `up` carry that a door entry can use
    pub(super) fn door_gear(&self, sim: &Sim, up: &[usize]) -> super::search::Gear {
        super::search::Gear {
            flash: !Need::Grenade(Grenade::Flashbang).carriers(sim, up).is_empty(),
            frag: !Need::Grenade(Grenade::FragGrenade).carriers(sim, up).is_empty(),
            charge: up.iter().any(|&s| charges(sim, s) > 0),
            shotgun: lock_shooter(sim, up).is_some(),
        }
    }

    /// Where the room behind a door begins, as the room steps work it out: the doorway the door is in,
    /// turned toward the team's leader, and the point inside it a clear is aimed at
    pub(super) fn room_behind(&self, sim: &Sim, up: &[usize], door: usize) -> Option<(Doorway, V3)> {
        let (d, _) = doorway_near(sim, sim.doors[door].center(0.0), sim.players[*up.first()?].player.pos)?;
        Some((d, d.inside(room::CLEAR_REACH)))
    }

    /// Puts the steps of an entry at `door` at the front of the queue, as orders: the one that gets
    /// the team through (an open, a grenade through it, a breach) and then the clear of the room
    /// behind (the setting that adds the clear to a grenade or a breach already does). They are
    /// returned, so that they can be taken away again. None when the door has no doorway to enter by,
    /// or its name would open another door.
    pub(super) fn queue_entry(&mut self, sim: &Sim, up: &[usize], door: usize, entry: super::search::Entry) -> Option<Vec<Step>> {
        use super::search::Entry;
        let c = sim.doors[door].center(0.0);
        let (_, inside) = self.room_behind(sim, up, door)?;
        let first = match entry {
            Entry::Open => {
                // (the step opens the door the entry is at, by its index: see `open_door`)
                Step::ManipulateObject { name: sim.doors[door].name.clone() }
            }
            Entry::Flash => Step::GrenadeRoom { grenade: Grenade::Flashbang, at: c, n: -1 },
            Entry::Frag => Step::GrenadeRoom { grenade: Grenade::FragGrenade, at: c, n: -1 },
            Entry::Breach => Step::BreachDoor { at: c, n: -1 },
            Entry::Barred => return None,
        };
        let steps = vec![first, Step::ClearRoom { at: inside }];
        if !(self.room_entry_on() && entry != Entry::Open) {
            self.team.queue.push_front(Queued { step: steps[1].clone(), order: true });
        }
        self.team.queue.push_front(Queued { step: steps[0].clone(), order: true });
        self.team.held.clear();
        self.team.stack_first = None;
        Some(steps)
    }

    /// The player's smart command on a door: the team stacks at its doorway, opens it and clears the
    /// room behind, as one order that takes the team off what it was doing. None, with nothing
    /// changed, when the door has no doorway to enter by.
    pub(super) fn open_and_clear(&mut self, sim: &Sim, door: usize) -> Option<&'static str> {
        let up = self.up(sim);
        self.room_behind(sim, &up, door)?;
        // As any order of the player's takes the squad off what it was told
        if let Some(r) = self.team.cur.take() {
            self.team.queue.push_front(r.item);
        }
        self.scripts.clear();
        if self.order != Order::Hold && !self.team.owns_order {
            self.order = Order::Follow;
        }
        let steps = self.queue_entry(sim, &up, door, super::search::Entry::Open)?;
        self.team.stack_first = Some(door);
        self.say(sim, "ordered", &steps[0], "Team: Open and Clear");
        Some("Team: Open and Clear")
    }

    /// Takes away the steps of a door entry, `mine`, wherever they are: the one under way, those
    /// queued, and the room held after a clear; what the team was told by them goes too
    pub(super) fn drop_steps(&mut self, mine: &[Step]) {
        if self.team.cur.as_ref().is_some_and(|r| r.item.order && mine.contains(&r.item.step)) {
            self.team.cur = None;
        }
        self.team.queue.retain(|q| !(q.order && mine.contains(&q.step)));
        self.team.held.clear();
        self.scripts.clear();
        self.spots.clear();
    }

    // ---- the player's orders

    /// The room orders and the posts, as the keys give them: a step of the plan's own words, aimed where the
    /// crosshair is, at the front of the queue. What to show comes back.
    pub(super) fn order_step(&mut self, sim: &mut Sim, human: usize, look: &Look, kind: OrderKind) -> &'static str {
        let up = self.up(sim);
        let Some(&lead) = up.first() else { return "No team" };
        let feet = sim.players[human].player.pos;
        let nav = self.nav.as_deref();
        let mut snipe_here = false;
        let step = match kind {
            OrderKind::Flash | OrderKind::Frag => {
                let Some(at) = resolve_go_point(sim, nav, look.eye, look.dir, feet, look.yaw) else { return "Can't go there" };
                // The original's single-player order does not look at what the team carries; with none, the step
                // is skipped when it runs
                let grenade = if kind == OrderKind::Flash { Grenade::Flashbang } else { Grenade::FragGrenade };
                Step::GrenadeRoom { grenade, n: -1, at }
            }
            OrderKind::Breach => {
                let door = door_under_crosshair(sim, look.eye, look.dir)
                    .or_else(|| sim.usable_door(look.eye, look.dir))
                    .or_else(|| {
                        let at = resolve_go_point(sim, nav, look.eye, look.dir, feet, look.yaw)?;
                        sim.doors.iter().enumerate().map(|(i, d)| (i, flat(d.center(0.0), at))).filter(|(_, d)| *d <= DOOR_NEAR).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
                    });
                let Some(door) = door else { return "No door" };
                Step::BreachDoor { at: sim.doors[door].center(0.0), n: -1 }
            }
            OrderKind::Snipe | OrderKind::SnipeHere | OrderKind::Cover | OrderKind::Defend => {
                let post = sim.players[lead].player.pos;
                // Ours (`snipe_anywhere`): a Snipe with no point to aim at is "snipe here", the post taking the unset
                // aim the planner gives, one unit ahead along the way the player looks
                let here = {
                    let flat_look = [look.dir[0], look.dir[2]];
                    let l = flat_look[0].hypot(flat_look[1]);
                    let d = if l > 1e-4 { [flat_look[0] / l, flat_look[1] / l] } else { [0.0, 1.0] };
                    [post[0] + d[0], post[1], post[2] + d[1]]
                };
                let point = resolve_go_point(sim, nav, look.eye, look.dir, feet, look.yaw);
                if kind == OrderKind::SnipeHere && !self.snipe_anywhere {
                    return "Needs the snipe_anywhere setting";
                }
                let (kind, at) = match (kind, point) {
                    (OrderKind::SnipeHere, _) => {
                        snipe_here = true;
                        (OrderKind::Snipe, here)
                    }
                    (OrderKind::Snipe, None) if self.snipe_anywhere => {
                        snipe_here = true;
                        (OrderKind::Snipe, here)
                    }
                    (_, None) => return "Can't go there",
                    (k, Some(at)) => (k, at),
                };
                match kind {
                    // The post is where the leader stands, and the point is what it watches
                    OrderKind::Snipe => Step::Snipe { at: post, target: at, code: -1 },
                    OrderKind::Cover => Step::Cover { at: post, watch: at, code: -1 },
                    _ => Step::Defend { at, code: -1 },
                }
            }
        };
        let what = match kind {
            _ if snipe_here => "Team: Snipe here",
            OrderKind::Flash => "Team: Flashbang Room",
            OrderKind::Frag => "Team: Frag Room",
            OrderKind::Breach => "Team: Breach Door",
            OrderKind::Snipe | OrderKind::SnipeHere => "Team: Snipe",
            OrderKind::Cover => "Team: Cover",
            OrderKind::Defend => "Team: Defend",
        };
        self.say(sim, "ordered", &step, what);
        // Under elite an order of the player's under way that the new one replaces is given up,
        // with its reason, rather than begun again after the new one; its entry ends with it
        if self.ai == RainbowAi::Elite {
            if let Some(r) = self.team.cur.take_if(|r| r.item.order) {
                self.say(sim, "skipped", &r.item.step, format!("replaced by the order {what}"));
            }
            self.end_entry();
        }
        self.push_front(step);
        what
    }
}

/// What a door step works at
enum DoorWork {
    Breach(V3),
    Named(String),
}

/// The orders that put a step in front of the queue
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderKind {
    Flash,
    Frag,
    Breach,
    Snipe,
    /// A Snipe taken where the leader stands with no point to aim at (`snipe_anywhere`)
    SnipeHere,
    Cover,
    Defend,
}

#[cfg(test)]
mod tests;
