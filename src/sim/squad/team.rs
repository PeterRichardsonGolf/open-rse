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
//! step that waits for a code sees a code given after it began to wait; a team hold flag; the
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

/// A second between one change of mode or speed and the next, as the original holds them off
pub const ROE_COOLDOWN: f32 = 1.0;
/// How close the leader comes to a point of a route for it to count as reached
const LEG_ARRIVE: f32 = 90.0;
/// How long a leg may make no headway before the step is given up
const LEG_PATIENCE: f32 = 14.0;
/// How long a post is held when the step names no go code to release it (ours)
const COVER_DWELL: f32 = 5.0;
const DEFEND_DWELL: f32 = 8.0;
const SNIPE_DWELL: f32 = 3.5;
/// A post the player ordered is held until a go code is given, or this long
const ORDER_POST: f32 = 60.0;
/// Seconds to give a step up
const EQUIP_LIMIT: f32 = 6.0;
const SWING_LIMIT: f32 = 3.0;
/// How long the stack may take to form before the step goes on without the members still on
/// their way (ours: the original turns a stuck member's collision with people off for 3.5 s after
/// 5 s and keeps waiting)
const STACK_LIMIT: f32 = 12.0;
/// How long the opener has to open the door before it is opened for it (ours), and how long after
/// that the door may take to swing before the throw goes anyway
const OPEN_LIMIT: f32 = 5.0;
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
    /// Whether a breach has looked for its doorway, and whether it is a plain one: no charge on
    /// the team (the door is opened) or no doorway (the team goes to the point)
    door_looked: bool,
    plain: bool,
    pressed_at: f32,
    charge_began: f32,
    swung: bool,
}

impl Running {
    fn new(item: Queued, now: f32) -> Running {
        Running { item, began: now, stage: Stage::Go, goal: None, best: f32::INFINITY, best_at: now, arrived: None, until: 0.0, door: None, doorway: None, doors: Vec::new(), opener: None, spots: Vec::new(), thrower: None, aim: None, released: None, door_looked: false, plain: false,
            pressed_at: f32::NEG_INFINITY, charge_began: 0.0, swung: false }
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
    /// How many times the player has skipped a waypoint while the team follows them: the HUD's
    /// cursor, which tracks the player along the route, moves on by the difference
    pub skips: u32,
}

impl Default for TeamState {
    fn default() -> TeamState {
        TeamState { number: 0, mode: RoeMode::Engage, speed: RoeSpeed::Normal, follow: true, queue: VecDeque::new(), plan: Vec::new(), cur: None, owns_order: false, planned: 0, finished: 0, held: Vec::new(), held_at: [0.0; 3], room: None, skips: 0 }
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

    /// The point the team is going to now: the first point of the plan's route at or after the step
    /// under way (none when the plan is done)
    pub fn current_point(&self) -> Option<crate::waypoint::Waypoint> {
        let at = self.plan_index();
        crate::waypoint::route(&self.plan).into_iter().find(|p| p.step >= at)
    }

    /// Gives up the point being gone to, as the HUD's waypoint names it, and the plan steps that
    /// belong to it (its action words: a wait, a grenade, an object), so that the team goes on to
    /// the next point. The step under way is dropped if the plan gave it; the player's own
    /// orders stay. False when no point is left.
    pub fn skip_point(&mut self) -> bool {
        let route = crate::waypoint::route(&self.plan);
        let at = self.plan_index();
        let Some(i) = route.iter().position(|p| p.step >= at) else { return false };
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

    /// The step that is next to run when nothing is
    pub fn next_step(&self) -> Option<&Step> {
        self.queue.front().map(|q| &q.step)
    }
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

/// The speed after `s`: blitz, normal, cautious, and round
pub fn next_speed(s: RoeSpeed) -> RoeSpeed {
    match s {
        RoeSpeed::Blitz => RoeSpeed::Normal,
        RoeSpeed::Normal => RoeSpeed::Cautious,
        RoeSpeed::Cautious => RoeSpeed::Blitz,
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

/// A point of the floor at or near `at`, as a plan gives it (a little above its floor)
fn floor_of(sim: &Sim, at: V3) -> Option<V3> {
    sim.world.ground_at(at[0], at[2], at[1] + 100.0).map(|y| [at[0], y, at[2]])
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

/// The doorway a door's leaf stands in when no portal of the level is that doorway: the leaf's
/// width along its run, on the floor below its middle
fn leaf_doorway(sim: &Sim, i: usize) -> Option<Doorway> {
    let d = &sim.doors[i];
    let c = d.center(0.0);
    // A swinging leaf runs along its local z from the hinge, a sliding one along its local -x
    let axis = match d.motion {
        crate::door::Motion::Swing { .. } => 2,
        crate::door::Motion::Slide { .. } => 0,
    };
    let mut edge = d.center_local;
    edge[axis] = 0.0;
    let edge = d.place(edge, 0.0);
    let half = flat(c, edge);
    let along = if half > 1.0 { sub(c, edge) } else { d.axes[axis] };
    let width = if half >= 15.0 { 2.0 * half } else { 90.0 };
    let y = sim.world.ground_at(c[0], c[2], c[1]).unwrap_or(c[1]);
    Doorway::new([c[0], y, c[2]], along, width)
}

/// A portal of the level as a doorway: upright, a door's width to a few metres wide
fn portal_doorway(sim: &Sim, portal: usize) -> Option<Doorway> {
    let poly = sim.visibility.polygon(portal);
    if poly.len() < 3 {
        return None;
    }
    let (lo, hi) = poly.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| (lo.min(p[1]), hi.max(p[1])));
    // The two corners furthest apart across the floor are its ends
    let mut ends = (poly[0], poly[0], 0.0f32);
    for a in poly {
        for b in poly {
            let d = flat(*a, *b);
            if d > ends.2 {
                ends = (*a, *b, d);
            }
        }
    }
    let (a, b, width) = ends;
    if !(40.0..=400.0).contains(&width) || hi - lo < 150.0 {
        return None;
    }
    Doorway::new([(a[0] + b[0]) * 0.5, lo, (a[2] + b[2]) * 0.5], sub(b, a), width)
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

/// Whether door `i` swings out to the side of the doorway `d` faces
fn swings_toward(sim: &Sim, i: usize, d: &Doorway) -> bool {
    let door = &sim.doors[i];
    matches!(door.motion, crate::door::Motion::Swing { .. }) && {
        let moved = sub(door.center(1.0), door.center(0.0));
        moved[0] * d.normal[0] + moved[2] * d.normal[2] > 0.0
    }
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
fn lock_shooter(sim: &Sim, up: &[usize]) -> Option<usize> {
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
        self.events.push(AiEvent::Team { t: sim.time, team: self.team.number, step: "GoCode".to_string(), what: "given", detail: code_name(code as i32).to_string() });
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

    pub fn cycle_speed(&mut self, now: f32) -> String {
        if now < self.roe_ready {
            return "Wait".to_string();
        }
        self.roe_ready = now + ROE_COOLDOWN;
        self.team.speed = next_speed(self.team.speed);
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
    /// goes on to the next; one that follows the player has no point of its own to give up, so the
    /// HUD's cursor, which follows the player along the route, is told (`team.skips`). False when
    /// the plan has no point left.
    pub fn skip_waypoint(&mut self) -> bool {
        if self.team.follow {
            let any = !crate::waypoint::route(&self.team.plan).is_empty();
            self.team.skips += any as u32;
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
    fn pause_plan(&mut self) {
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

    /// The living members' slots, in file
    pub(super) fn up(&self, sim: &Sim) -> Vec<usize> {
        self.members.iter().map(|m| m.slot).filter(|&s| alive(sim, s)).collect()
    }

    /// The gait the leader is made to keep when it is moving on the executor's orders
    pub(super) fn forced_gait(&self) -> Option<Gait> {
        (self.team.owns_order && matches!(self.order, Order::Go { .. })).then(|| gait_of(self.team.mode, self.team.speed))
    }

    fn say(&mut self, now: f32, what: &'static str, step: &Step, detail: impl Into<String>) {
        self.events.push(AiEvent::Team { t: now, team: self.team.number, step: step_name(step).to_string(), what, detail: detail.into() });
    }

    /// What this team is doing, as a line of the report. `human` is the player's slot, for the
    /// player's team, whose operative is one of its number.
    pub fn line(&self, sim: &Sim, human: Option<usize>) -> TeamLine {
        let up = self.up(sim).len() + human.is_some_and(|h| alive(sim, h)) as usize;
        let total = self.members.len() + human.is_some() as usize;
        let (step, action) = self.describe(sim, up == 0);
        let at = self.up(sim).first().map(|&s| sim.players[s].player.pos);
        TeamLine { number: self.team.number, player: human.is_some(), up, total, step, action, mode: self.team.mode, speed: self.team.speed, left: self.team.queue.len(), at }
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
        if self.order == Order::Hold {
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
            None if self.team.follow => ("follow".to_string(), assault().to_string()),
            None if self.team.queue.is_empty() => ("waiting".to_string(), "WAITING".to_string()),
            None => ("ready".to_string(), assault().to_string()),
        }
    }

    /// Every team's line, the player's first
    pub fn team_lines(&self, sim: &Sim, human: usize) -> Vec<TeamLine> {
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
        if up.is_empty() {
            return;
        }
        // Held in place, nothing goes on
        if self.order == Order::Hold {
            return;
        }
        let now = sim.time;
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
                let runnable = self.team.queue.front().is_some_and(|q| q.order || !self.team.follow);
                if !runnable {
                    break;
                }
                let item = self.team.queue.pop_front().expect("a front step");
                self.team.cur = Some(Running::new(item, now));
            }
            let mut r = self.team.cur.take().expect("a step");
            let step = r.item.step.clone();
            match self.advance(sim, &up, &codes, &mut r) {
                Flow::Running => {
                    self.team.cur = Some(r);
                    break;
                }
                Flow::Done(what, detail) => {
                    self.team.finished += 1;
                    self.say(now, what, &step, detail);
                    self.scripts.clear();
                    self.spots.clear();
                    // Ours, a setting: after a room order of the player's that was carried out, the
                    // team goes into the room (the original's step ends here)
                    if let (true, true, "done", Some(d)) = (r.item.order, self.room_entry, what, r.doorway) {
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
        }
        if self.team.cur.is_some() {
            self.team.owns_order = true;
        } else if self.team.owns_order {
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

    /// Where to send the leader: the order and the front, once, so that the squad's own
    /// bookkeeping of arrival does not run
    fn go_to(&mut self, sim: &Sim, up: &[usize], r: &mut Running, goal: V3, radius: f32) -> Leg {
        let now = sim.time;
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
                match self.go_to(sim, up, r, goal, LEG_ARRIVE) {
                    Leg::Moving => Flow::Running,
                    Leg::Arrived => Flow::Done("done", String::new()),
                    Leg::Failed => Flow::Done("skipped", "no headway toward the point".to_string()),
                }
            }
            Step::WaitFor { code } => {
                if !(0..4).contains(&code) {
                    // The plans put `WaitFor -1` before a manipulation, and name no code
                    return Flow::Done("skipped", "no go code named: not waited for".to_string());
                }
                let since = *r.arrived.get_or_insert(now);
                self.hold_here(sim, up, None);
                if codes[code as usize] >= since {
                    Flow::Done("done", code_name(code).to_string())
                } else {
                    Flow::Running
                }
            }
            Step::Cover { at, watch, code } => self.post(sim, up, codes, r, at, Some(watch), code, COVER_DWELL),
            Step::Defend { at, code } => self.post(sim, up, codes, r, at, None, code, DEFEND_DWELL),
            Step::Snipe { at, target, code } => self.post(sim, up, codes, r, at, Some(target), code, SNIPE_DWELL),
            Step::GrenadeRoom { grenade, at, n } => self.throw_room(sim, up, codes, r, grenade, at, n),
            Step::BreachDoor { at, n } => self.breach(sim, up, codes, r, at, n),
            Step::ClearRoom { at } => self.clear_room(sim, up, r, at),
            Step::ManipulateObject { name } => self.open_door(sim, up, r, DoorWork::Named(name)),
        }
    }

    /// Cover, defend and snipe: go to the post, and hold it until a go code releases it, or a
    /// while if none is named
    #[allow(clippy::too_many_arguments)]
    fn post(&mut self, sim: &Sim, up: &[usize], codes: &[f32; 4], r: &mut Running, at: V3, watch: Option<V3>, code: i32, dwell: f32) -> Flow {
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
        let held = now - r.arrived.unwrap_or(now);
        let since = r.arrived.unwrap_or(now);
        let released = if r.item.order {
            codes.iter().any(|&c| c >= since) || held >= ORDER_POST
        } else if (0..4).contains(&code) {
            codes[code as usize] >= since
        } else {
            held >= dwell
        };
        if released { Flow::Done("done", format!("held {held:.0} s")) } else { Flow::Running }
    }

    /// Put the members at the spots the step gives them, this tick
    fn keep_spots(&mut self, sim: &Sim, r: &Running) {
        self.spots.extend(r.spots.iter().filter(|s| alive(sim, s.slot)).copied());
    }

    /// Whether every living member with a spot stands at it
    fn at_spots(sim: &Sim, spots: &[Spot]) -> bool {
        spots.iter().filter(|s| alive(sim, s.slot)).all(|s| {
            let feet = sim.players[s.slot].player.pos;
            flat(feet, s.at) <= SPOT_ARRIVE + 8.0 && (feet[1] - s.at[1]).abs() < 150.0
        })
    }

    /// Whether a step's go code lets it go on: -1 whenever the team is not held (the hold stops
    /// the executor), 0 to 3 once that code is given after `since`
    fn released(codes: &[f32; 4], code: i32, since: f32) -> bool {
        !(0..4).contains(&code) || codes[code as usize] >= since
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
                Some(Spot { slot, at, face })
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
            self.say(now, "info", &step, format!("stack at the doorway {named:?} ({:.0} wide{swings}): thrower slot {thrower}, opener slot {}, {} of {} at spots", d.width, up[oi], r.spots.len(), up.len()));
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
                        self.say(now, "info", &step, format!("not every member came to its spot in {STACK_LIMIT:.0} s"));
                    }
                    let since = *r.arrived.get_or_insert(now);
                    if Self::released(codes, code, since) {
                        r.stage = Stage::Open;
                        r.until = now + OPEN_LIMIT;
                        r.pressed_at = f32::NEG_INFINITY;
                    }
                }
                Flow::Running
            }
            Stage::Open | Stage::Opening => {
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
                        self.say(now, "info", &step, format!("door {name} opened by slot {opener} for the {label}"));
                    }
                    // One leaf opened: a pair goes with it
                    for &i in &r.doors {
                        sim.door_states[i].opening = true;
                    }
                    self.keep_spots(sim, r);
                    return Flow::Running;
                }
                if now > r.until {
                    for &i in &r.doors {
                        sim.door_states[i].opening = true;
                    }
                    self.say(now, "info", &step, format!("door opened for the opener, slot {opener}: it did not open it in {OPEN_LIMIT:.0} s"));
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
                        None => spots.push(Spot { slot: opener, at: use_at, face: c }),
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
                    self.say(now, "info", &step, format!("slot {thrower} threw a {label} at {:.0}% power, level at the doorway: from {:.0} along it and {:.0} out, at {:.0} along it", power * 100.0, d.across(eye), -d.depth(eye), d.across(aim.at)));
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
                    r.thrower = up.iter().copied().find(|&s| charges(sim, s) > 0);
                    if r.thrower.is_none() {
                        r.opener = lock_shooter(sim, up);
                        r.plain = r.opener.is_none();
                        r.stage = Stage::Go;
                        r.began = now;
                        let how = match r.opener {
                            Some(s) => format!("no breaching charge on the team: slot {s} shoots the lock"),
                            None => "no breaching charge and no shotgun on the team: the door is opened".to_string(),
                        };
                        self.say(now, "info", &step, how);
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
                self.spots.push(Spot { slot: carrier, at: use_at, face: c });
                let placed = sim.gadgets.placed.iter().any(|p| p.by == carrier && p.door.is_some_and(|i| r.doors.contains(&i)));
                if placed {
                    let feet = sim.players[carrier].player.pos;
                    let back = [feet[0] + d.normal[0] * room::CHARGE_BACK, feet[1], feet[2] + d.normal[2] * room::CHARGE_BACK];
                    r.goal = Some(spot_floor(sim, back).unwrap_or(back));
                    r.stage = Stage::Back;
                    r.began = now;
                    self.say(now, "info", &step, format!("slot {carrier} set the charge on door {}", sim.doors[door].name));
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
                self.spots.push(Spot { slot: carrier, at: back, face: c });
                if r.stage == Stage::Back {
                    if flat(sim.players[carrier].player.pos, back) <= SPOT_ARRIVE + 8.0 || now - r.began > BACK_LIMIT {
                        r.stage = Stage::Detonate;
                        r.arrived = Some(now);
                    }
                    return Flow::Running;
                }
                if !Self::released(codes, code, r.arrived.unwrap_or(now)) {
                    return Flow::Running;
                }
                let off = flat(sim.players[carrier].player.pos, c);
                let set_off = sim.detonate(carrier, &mut self.pending);
                sim.put_away_gadget(carrier);
                r.stage = Stage::After;
                r.until = now + DOOR_OPENS;
                self.say(now, "info", &step, format!("slot {carrier} set off {set_off} charge(s) from {off:.0} off the door"));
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
            self.say(now, "info", &step, format!("slot {shooter} shot the lock of door {name} open"));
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
        self.spots.push(Spot { slot: shooter, at: stand, face: latch });
        let feet = sim.players[shooter].player.pos;
        if flat(feet, latch) > room::SHOOT_REACH + 25.0 {
            return Flow::Running;
        }
        // The primary gun in the hand
        if sim.players[shooter].arms.current != 0 && sim.players[shooter].arms.held.len() > 1 {
            sim.players[shooter].switch_gun(now);
        }
        let eye = sim.eye(shooter);
        let to = sub(latch, eye);
        let mut script = Script { slot: shooter, yaw: yaw_of(to), pitch: crate::net::bot::pitch_of(to), grenade: false, fire: false, gun: false, use_key: false };
        if super::friend_blocking(sim, shooter, eye, latch).is_some() {
            if now - r.pressed_at >= room::SHOOT_SIGNAL {
                r.pressed_at = now;
                self.say(now, "info", &step, format!("slot {shooter} waits: a teammate is in the line of fire"));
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
            let ahead = sub(centre, from);
            let sectors = room::clear_sectors(centre, ahead, up.len() == 1);
            let raised = [centre[0], centre[1] + 60.0, centre[2]];
            let mut free: Vec<V3> = sectors.into_iter().filter_map(|s| {
                let spot = spot_floor(sim, [s[0], centre[1], s[2]])?;
                let to = sub([spot[0], raised[1], spot[2]], raised);
                let l = length(to);
                (l < 1.0 || sim.world.body_raycast(raised, to.map(|v| v / l), l).is_none()).then_some(spot)
            }).collect();
            free.reverse();
            r.spots = up.iter().map_while(|&slot| {
                let at = free.pop()?;
                Some(Spot { slot, at, face: [2.0 * at[0] - centre[0], at[1] + 150.0, 2.0 * at[2] - centre[2]] })
            }).collect();
            if r.spots.is_empty() {
                // No sector is free: the leader goes to the point and the rest follow
                r.spots.push(Spot { slot: up[0], at: centre, face: [centre[0] + ahead[0], centre[1] + 150.0, centre[2] + ahead[2]] });
            }
            r.stage = Stage::Post;
            r.began = now;
            self.say(now, "info", &Step::ClearRoom { at }, format!("{} of {} to sectors of the room", r.spots.len(), up.len()));
        }
        self.keep_spots(sim, r);
        let there = Self::at_spots(sim, &r.spots);
        let held = now - r.began;
        if (there && held >= room::CLEAR_SECONDS) || held > CLEAR_LIMIT {
            Flow::Done("done", if there { "the room is cleared".to_string() } else { format!("not all came to their sectors in {CLEAR_LIMIT:.0} s") })
        } else {
            Flow::Running
        }
    }

    /// Breach a door, or work a named object that is one: go to it, open it, and wait for it to
    /// swing. The breaching charge is not modelled: the door is simply opened.
    fn open_door(&mut self, sim: &mut Sim, up: &[usize], r: &mut Running, work: DoorWork) -> Flow {
        let now = sim.time;
        let leader = sim.players[up[0]].player.pos;
        if r.door.is_none() && r.stage == Stage::Go {
            let found = match &work {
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
        }
        let Some(door) = r.door else { return Flow::Running };
        match r.stage {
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
                        let state = &mut sim.door_states[door];
                        let note = if state.opening || state.open > 0.0 { "already open" } else { "opened: the breaching charge is not modelled" };
                        state.opening = true;
                        r.stage = Stage::After;
                        r.until = now + DOOR_OPENS;
                        self.say(now, "info", &r.item.step.clone(), format!("door {} {note}", sim.doors[door].name));
                    }
                }
                Flow::Running
            }
            _ => {
                self.hold_here(sim, up, Some(sim.doors[door].center(0.0)));
                if now >= r.until { Flow::Done("done", format!("door {}", sim.doors[door].name)) } else { Flow::Running }
            }
        }
    }

    // ---- the player's orders

    /// The room orders and the posts, as the keys give them: a step of the plan's own words, aimed where the
    /// crosshair is, at the front of the queue. What to show comes back.
    pub(super) fn order_step(&mut self, sim: &mut Sim, human: usize, look: &Look, kind: OrderKind) -> &'static str {
        let up = self.up(sim);
        let Some(&lead) = up.first() else { return "No team" };
        let feet = sim.players[human].player.pos;
        let nav = self.nav.as_deref();
        let step = match kind {
            OrderKind::Flash | OrderKind::Frag => {
                let Some(at) = resolve_go_point(sim, nav, look.eye, look.dir, feet, look.yaw) else { return "Can't go there" };
                let grenade = if kind == OrderKind::Flash { Grenade::Flashbang } else { Grenade::FragGrenade };
                if Need::Grenade(grenade).carriers(sim, &up).is_empty() {
                    return if kind == OrderKind::Flash { "No flashbangs" } else { "No frags" };
                }
                Step::GrenadeRoom { grenade, n: -1, at }
            }
            OrderKind::Breach => {
                let door = door_under_crosshair(sim, look.eye, look.dir)
                    .or_else(|| door_target(look.eye, look.dir, &sim.doors, &sim.door_states))
                    .or_else(|| {
                        let at = resolve_go_point(sim, nav, look.eye, look.dir, feet, look.yaw)?;
                        sim.doors.iter().enumerate().map(|(i, d)| (i, flat(d.center(0.0), at))).filter(|(_, d)| *d <= DOOR_NEAR).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
                    });
                let Some(door) = door else { return "No door" };
                Step::BreachDoor { at: sim.doors[door].center(0.0), n: -1 }
            }
            OrderKind::Snipe | OrderKind::Cover | OrderKind::Defend => {
                let Some(at) = resolve_go_point(sim, nav, look.eye, look.dir, feet, look.yaw) else { return "Can't go there" };
                let post = sim.players[lead].player.pos;
                match kind {
                    // The post is where the leader stands, and the point is what it watches
                    OrderKind::Snipe => Step::Snipe { at: post, target: at, code: -1 },
                    OrderKind::Cover => Step::Cover { at: post, watch: at, code: -1 },
                    _ => Step::Defend { at, code: -1 },
                }
            }
        };
        let what = match kind {
            OrderKind::Flash => "Team: Flashbang Room",
            OrderKind::Frag => "Team: Frag Room",
            OrderKind::Breach => "Team: Breach Door",
            OrderKind::Snipe => "Team: Snipe",
            OrderKind::Cover => "Team: Cover",
            OrderKind::Defend => "Team: Defend",
        };
        self.say(sim.time, "ordered", &step, what);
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
    Cover,
    Defend,
}

#[cfg(test)]
mod tests;
